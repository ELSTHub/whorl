//! 内核下载任务与目录完整性摘要（Go `kernelapi.go` + `internal/kernel/download.go` 的 server 侧落地）。
//!
//! job 表在进程内保留最近 8 个（终态优先淘汰最老者），同版本并发下载去重；
//! 进度/阶段全部来自真实下载与安装回调。
//!
//! 下载 / 校验 / 解压 / 落位 / 完整性摘要一律交给 `whorl-kernel::download`（[`install`] /
//! [`integrity_of`]）：本模块只保留 server 侧独有的东西——job 状态机、`update_job`、
//! 进度与阶段回调桥接、取消令牌。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Local, SecondsFormat, Utc};
use serde_json::{Value, json};
use whorl_kernel::download::{FETCH_TIMEOUT, TMP_PREFIX};
use whorl_kernel::{
    Cancel, Entry, InstallOptions, InstallResult, KernelError, ProgressFn, StageFn, install,
    integrity_of, lookup_dir,
};

use crate::app::App;

const JOB_KEEP: usize = 8;

/// job 状态常量（与前端契约一致）。
pub mod state {
    pub const RUNNING: &str = "running";
    pub const VERIFYING: &str = "verifying";
    pub const EXTRACTING: &str = "extracting";
    pub const INSTALLING: &str = "installing";
    pub const DONE: &str = "done";
    pub const FAILED: &str = "failed";
}

/// 阶段条的一项。
#[derive(Debug, Clone)]
pub struct JobStage {
    pub name: &'static str,
    pub state: String,
}

/// 一次安装任务的全部可观测状态。
#[derive(Debug, Clone)]
pub struct KernelJob {
    pub id: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: i64,
    pub force: bool,
    pub dir_name: String,
    pub state: String,
    pub downloaded: i64,
    pub total: i64,
    pub computed_sha256: String,
    pub installed_path: String,
    pub chrome_path: String,
    pub error: String,
    pub started_at: chrono::DateTime<Utc>,
    pub finished_at: Option<chrono::DateTime<Utc>>,
    pub stages: Vec<JobStage>,
    /// 取消令牌：与后台安装任务共享。置位后安装在下一次检查点返回 `context canceled`。
    pub cancel: Arc<Cancel>,
    /// 是否在任务内自动切换 kernelPath（升级的延迟切换传 false，由前端切换）。
    pub activate: bool,
    /// 是否已经进入最后落位阶段；进入后禁止取消，避免新旧目录交界被取消打断。
    pub committing: Arc<std::sync::atomic::AtomicBool>,
}

/// 取消请求的三种结果：已请求取消 / 已进入落位不可取消 / 已结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    Cancelled,
    Committing,
    AlreadyFinished,
}

/// 请求取消指定下载任务。尚未进入落位阶段时置位令牌；已进入落位阶段拒绝取消。
pub fn request_cancel(id: &str) -> Option<CancelOutcome> {
    let job = get_job(id)?;
    if is_terminal(&job.state) {
        return Some(CancelOutcome::AlreadyFinished);
    }
    if job.committing.load(std::sync::atomic::Ordering::SeqCst) {
        return Some(CancelOutcome::Committing);
    }
    job.cancel.cancel();
    Some(CancelOutcome::Cancelled)
}

fn rfc3339_nano(t: chrono::DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

impl KernelJob {
    /// Go `(*kernelJob).view`。
    #[must_use]
    pub fn view(&self) -> Value {
        let mut percent = 0.0f64;
        if self.total > 0 {
            percent = self.downloaded as f64 / self.total as f64 * 100.0;
            if percent > 100.0 {
                percent = 100.0;
            }
        }
        let elapsed = self.finished_at.map_or_else(
            || {
                let d = Utc::now() - self.started_at;
                d.num_milliseconds()
            },
            |end| (end - self.started_at).num_milliseconds(),
        );
        let finished_at = match self.finished_at {
            Some(t) => Value::String(rfc3339_nano(t)),
            None => Value::Null,
        };
        let stages: Vec<Value> = self
            .stages
            .iter()
            .map(|s| json!({"name": s.name, "state": s.state}))
            .collect();
        json!({
            "jobId": self.id,
            "version": self.version,
            "state": self.state,
            "downloadedBytes": self.downloaded,
            "totalBytes": self.total,
            "percent": round1(percent),
            "sha256": self.sha256,
            "computedSha256": self.computed_sha256,
            "installedPath": self.installed_path,
            "chromePath": self.chrome_path,
            "dirName": self.dir_name,
            "force": self.force,
            "activate": self.activate,
            "error": self.error,
            "startedAt": rfc3339_nano(self.started_at),
            "finishedAt": finished_at,
            "elapsedMs": elapsed,
            "stages": stages,
        })
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0 + 0.5).trunc() / 10.0
}

struct JobsTable {
    jobs: HashMap<String, KernelJob>,
    order: Vec<String>,
    seq: u64,
    running: HashMap<String, String>,
}

fn jobs() -> &'static Mutex<JobsTable> {
    static JOBS: OnceLock<Mutex<JobsTable>> = OnceLock::new();
    JOBS.get_or_init(|| {
        Mutex::new(JobsTable {
            jobs: HashMap::new(),
            order: Vec::new(),
            seq: 0,
            running: HashMap::new(),
        })
    })
}

fn lock_jobs() -> std::sync::MutexGuard<'static, JobsTable> {
    jobs()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn is_terminal(state: &str) -> bool {
    state == state::DONE || state == state::FAILED
}

/// 新建 job；同版本已有未终结 job 时返回现有 job 快照（created=false）。
pub fn add_job(
    version: &str,
    url: &str,
    sha256: &str,
    size: i64,
    force: bool,
    dir_name: &str,
    activate: bool,
) -> (KernelJob, bool) {
    let mut g = lock_jobs();
    if let Some(id) = g.running.get(version).cloned()
        && let Some(existing) = g.jobs.get(&id)
        && !is_terminal(&existing.state)
    {
        return (existing.clone(), false);
    }
    g.seq += 1;
    let now_ms = whorl_model::now_millis();
    let id = format!("kd{now_ms}-{}", g.seq);
    let job = KernelJob {
        id: id.clone(),
        version: version.to_string(),
        url: url.to_string(),
        sha256: sha256.to_string(),
        size,
        force,
        dir_name: dir_name.to_string(),
        state: state::RUNNING.to_string(),
        downloaded: 0,
        total: 0,
        computed_sha256: String::new(),
        installed_path: String::new(),
        chrome_path: String::new(),
        error: String::new(),
        started_at: Utc::now(),
        finished_at: None,
        stages: vec![
            JobStage {
                name: "download",
                state: state::RUNNING.to_string(),
            },
            JobStage {
                name: "verify",
                state: "pending".to_string(),
            },
            JobStage {
                name: "extract",
                state: "pending".to_string(),
            },
            JobStage {
                name: "install",
                state: "pending".to_string(),
            },
        ],
        cancel: Arc::new(Cancel::new()),
        activate,
        committing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    g.jobs.insert(id.clone(), job.clone());
    g.order.push(id.clone());
    g.running.insert(version.to_string(), id);
    // 淘汰最老的已完成 job，压到 JOB_KEEP 以内。
    while g.jobs.len() > JOB_KEEP {
        let Some(idx) = g
            .order
            .iter()
            .position(|id| g.jobs.get(id).is_some_and(|j| is_terminal(&j.state)))
        else {
            break;
        };
        let victim = g.order.remove(idx);
        if let Some(j) = g.jobs.remove(&victim)
            && g.running.get(&j.version) == Some(&victim)
        {
            g.running.remove(&j.version);
        }
    }
    (job, true)
}

/// 取 job 快照。
pub fn get_job(id: &str) -> Option<KernelJob> {
    lock_jobs().jobs.get(id).cloned()
}

/// job 的取消令牌；job 不在表里（外部直接调 `spawn_kernel_install`）就给一个全新的。
fn job_cancel(id: &str) -> Arc<Cancel> {
    lock_jobs()
        .jobs
        .get(id)
        .map_or_else(|| Arc::new(Cancel::new()), |j| Arc::clone(&j.cancel))
}

/// 取消全部运行中的 job（进程收尾用），返回被取消的个数。
///
/// 令牌置位后，后台安装在下一次检查点（下载每块 / 每个 zip 成员 / tar 轮询）返回
/// `context canceled`，job 走 FAILED 终态，`.part` 与 `.whorl-extract-*` 由安装链路自己清掉。
pub fn cancel_all_jobs() -> usize {
    let g = lock_jobs();
    let mut n = 0usize;
    for j in g.jobs.values() {
        if !is_terminal(&j.state) {
            j.cancel.cancel();
            n += 1;
        }
    }
    n
}

/// 是否有未终结的下载 / 安装 job。
#[must_use]
pub fn has_running_jobs() -> bool {
    lock_jobs().jobs.values().any(|j| !is_terminal(&j.state))
}

fn update_job(id: &str, f: impl FnOnce(&mut KernelJob)) {
    let mut g = lock_jobs();
    if let Some(j) = g.jobs.get_mut(id) {
        f(j);
    }
}

fn finish_job(id: &str, st: &str, err_msg: &str, f: impl FnOnce(&mut KernelJob)) {
    let mut g = lock_jobs();
    let Some(j) = g.jobs.get_mut(id) else {
        return;
    };
    j.state = st.to_string();
    j.error = err_msg.to_string();
    j.finished_at = Some(Utc::now());
    f(j);
    let failed = st == state::FAILED;
    for stage in &mut j.stages {
        if failed && stage.state == state::RUNNING {
            stage.state = state::FAILED.to_string();
        } else if !failed {
            stage.state = state::DONE.to_string();
        }
    }
    let version = j.version.clone();
    if g.running.get(&version) == Some(&id.to_string()) {
        g.running.remove(&version);
    }
}

fn advance_stage(stages: &mut [JobStage], name: &str) {
    let idx = match name {
        "download" | "downloading" => 0usize,
        "verify" | "verifying" => 1,
        "extract" | "extracting" => 2,
        "install" | "installing" => 3,
        _ => return,
    };
    for (i, s) in stages.iter_mut().enumerate() {
        if i < idx {
            s.state = state::DONE.to_string();
        } else if i == idx {
            s.state = state::RUNNING.to_string();
        } else if s.state != state::RUNNING && s.state != state::DONE {
            s.state = "pending".to_string();
        }
    }
}

// ---- 安装实现 ----

/// task 被 drop（runtime 关闭）时置位取消令牌。
///
/// 安装整条链路在 `spawn_blocking` 里跑，task 被 drop 后阻塞线程还在；令牌置位让它在下一个
/// 检查点返回 `Canceled` 并删掉 `.part` / `.whorl-extract-*`（tokio 关 runtime 时会等阻塞线程收尾）。
struct CancelOnDrop(Arc<Cancel>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// 建安装根目录并规范化（与 Go 的 `filepath.Abs` + 实际路径一致）。
fn prepare_root(root: &Path) -> Result<PathBuf, KernelError> {
    fs::create_dir_all(root).map_err(|e| KernelError::Other(format!("创建安装根目录失败: {e}")))?;
    Ok(root.to_path_buf())
}

/// 清掉上一个进程被强杀后留下的下载半成品与解压壳目录。
///
/// 只动 `.whorl-fetch-*.part` / `.whorl-extract-*`，且只删 mtime 早于 [`FETCH_TIMEOUT`] 的：
/// 正在进行的下载/解压（哪怕是另一个 whorl 进程）mtime 都在窗口内，不会被误删。
fn sweep_stale_artifacts(root: &Path) {
    let fetch_prefix = format!("{TMP_PREFIX}fetch-");
    let extract_prefix = format!("{TMP_PREFIX}extract-");
    for (dir, prefix, want_file) in [
        (root.join(".downloads"), fetch_prefix.as_str(), true),
        (root.to_path_buf(), extract_prefix.as_str(), false),
    ] {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            // 临时下载文件后缀可能是 `.part` 或 `.part.tar.zst` / `.part.zip`（fetch 保留归档后缀）。
            let part_like = want_file && (name.ends_with(".part") || name.contains(".part."));
            if !name.starts_with(prefix) || (want_file && !part_like) {
                continue;
            }
            let Ok(md) = ent.metadata() else {
                continue;
            };
            if md.is_dir() == want_file {
                continue;
            }
            let stale = md
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > FETCH_TIMEOUT);
            if !stale {
                continue;
            }
            let p = ent.path();
            if md.is_dir() {
                let _ = fs::remove_dir_all(&p);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

struct StagingGuard {
    dir: PathBuf,
    keep: bool,
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn commit_staging_dir(
    staging_dir: &Path,
    target_root: &Path,
    dir_name: &str,
) -> Result<(PathBuf, Option<PathBuf>), KernelError> {
    let staged = staging_dir.join(dir_name);
    if !staged.is_dir() {
        return Err(KernelError::Other(format!(
            "下载目录不完整：未找到解压后的内核目录 {}",
            staged.display()
        )));
    }
    let target = target_root.join(dir_name);
    let mut backup = None;
    if target.exists() {
        let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
        let mut old = target_root.join(format!("{dir_name}.old-{stamp}"));
        let mut n = 0u32;
        while old.exists() && n < 100 {
            n += 1;
            old = target_root.join(format!("{dir_name}.old-{stamp}-{n}"));
        }
        fs::rename(&target, &old)
            .map_err(|e| KernelError::Other(format!("备份旧内核目录失败: {}", io_err_str(&e))))?;
        backup = Some(old);
    }
    if let Err(e) = fs::rename(&staged, &target) {
        if let Some(old) = &backup {
            let _ = fs::rename(old, &target);
        }
        return Err(KernelError::Other(format!(
            "新内核目录落位失败: {}",
            io_err_str(&e)
        )));
    }
    Ok((target, backup))
}

fn io_err_str(e: &std::io::Error) -> String {
    e.to_string()
}

async fn install_kernel(
    app: &App,
    job_id: &str,
    entry: Entry,
    force: bool,
    cancel: Arc<Cancel>,
    committing: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(InstallResult, Option<PathBuf>), KernelError> {
    let job = job_id.to_string();
    let on_progress: ProgressFn = Arc::new(move |done, total| {
        update_job(&job, |j| {
            j.downloaded = done;
            if total > 0 {
                j.total = total;
            }
        });
    });
    let job = job_id.to_string();
    let on_stage: StageFn = Arc::new(move |name| {
        update_job(&job, |j| {
            let st = match name {
                "downloading" => state::RUNNING,
                "verifying" => state::VERIFYING,
                "extracting" => state::EXTRACTING,
                "installing" => state::INSTALLING,
                _ => return,
            };
            j.state = st.to_string();
            advance_stage(&mut j.stages, name);
        });
    });
    let target_root = prepare_root(&whorl_kernel::kernel_root_dir(app.home()))?;
    if !force {
        let target_dir = target_root.join(&entry.dir_name);
        if target_dir.is_dir() {
            return Err(KernelError::AlreadyInstalled(
                target_dir.to_string_lossy().into_owned(),
            ));
        }
    }
    let sweep = {
        let g = lock_jobs();
        g.jobs
            .values()
            .filter(|j| j.id != job_id && !is_terminal(&j.state))
            .count()
            == 0
    };
    if sweep {
        sweep_stale_artifacts(&target_root);
    }
    // 下载与解压全部落到独立 staging 目录：取消或失败只删 staging，旧内核目录和当前生效路径完全不动。
    let staging = target_root.join(format!(".staging-{job_id}"));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| KernelError::Other(format!("创建暂存目录失败: {e}")))?;
    let mut guard = StagingGuard {
        dir: staging.clone(),
        keep: false,
    };

    let opt = InstallOptions {
        version: entry.version,
        sha256: entry.sha256,
        url: entry.url,
        size_bytes: entry.size_bytes,
        kernel_root: staging.clone(),
        download_dir: staging.join(".downloads"),
        force: true,
        on_progress: Some(on_progress),
        on_stage: Some(on_stage),
        cancel: Some(Arc::clone(&cancel)),
        ..InstallOptions::default()
    };
    let mut res = tokio::task::spawn_blocking(move || install(&opt))
        .await
        .map_err(|e| KernelError::Other(format!("安装任务异常退出: {e}")))??;

    // 与 request_cancel 互斥的落位临界区：抢到 committing 之后不再接受取消。
    {
        let mut g = lock_jobs();
        if let Some(_) = g.jobs.get_mut(job_id)
            && cancel.is_canceled()
        {
            return Err(KernelError::Canceled);
        }
        committing.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(j) = g.jobs.get_mut(job_id) {
            j.committing = Arc::clone(&committing);
        }
    }

    let dir_name = res.dir_name.clone();
    let staging_for_commit = staging.clone();
    let target_for_commit = target_root.clone();
    let (committed_dir, backup_dir) = tokio::task::spawn_blocking(move || {
        commit_staging_dir(&staging_for_commit, &target_for_commit, &dir_name)
    })
    .await
    .map_err(|e| KernelError::Other(format!("落位任务异常退出: {e}")))??;
    guard.keep = true;
    let _ = fs::remove_dir_all(&staging);

    let exe_rel = res
        .chrome_path
        .strip_prefix(&res.dir)
        .map(|s| s.trim_start_matches(['/', '\\']).to_string())
        .unwrap_or_default();
    let verified_exe = committed_dir.join(&exe_rel);
    let chrome_path = if verified_exe.is_file() {
        verified_exe.to_string_lossy().into_owned()
    } else {
        whorl_kernel::find_installed_exec_for(whorl_kernel::platform(), &committed_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if chrome_path.is_empty() {
        rollback_commit(&committed_dir, &backup_dir);
        return Err(KernelError::Other("新内核落位后未找到可执行文件".into()));
    }
    apply_brand_patch_after_install(&committed_dir);

    // staging 落位前已由 install 写好 kernel.json（含 flavor），确认新目录可执行后清理旧内核备份。
    if let Some(backup) = &backup_dir {
        let _ = fs::remove_dir_all(backup);
    }

    res.dir = committed_dir.to_string_lossy().into_owned();
    res.chrome_path = chrome_path;
    res.replaced = backup_dir
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = force;
    Ok((res, backup_dir))
}

fn rollback_commit(target: &Path, backup: &Option<PathBuf>) {
    let Some(old) = backup else {
        let _ = fs::remove_dir_all(target);
        return;
    };
    let _ = fs::rename(target, old.with_extension("failed"));
    let _ = fs::rename(old, target);
}

fn apply_brand_patch_after_install(dir: &Path) {
    let Some(cfg) = whorl_kernel::BrandPatchConfig::from_env() else {
        return;
    };
    match whorl_kernel::apply_brand_patch(dir, &cfg) {
        Ok(rep) if rep.skipped => {
            tracing::debug!(dir = %dir.display(), "内核品牌补丁已应用，跳过重复执行");
        }
        Ok(rep) => {
            tracing::info!(
                dir = %dir.display(),
                brand = %cfg.brand_name,
                files = rep.patched_files.len(),
                strings = rep.strings_replaced,
                "内核安装后品牌补丁完成"
            );
        }
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = %e, "内核品牌补丁失败，保留官方原始 pak");
        }
    }
}

/// 后台跑安装（Go `runKernelInstall`）。
pub fn spawn_kernel_install(app: std::sync::Arc<App>, job_id: String, entry: Entry, force: bool) {
    let activate = lock_jobs().jobs.get(&job_id).is_none_or(|j| j.activate);
    let committing = lock_jobs()
        .jobs
        .get(&job_id)
        .map(|j| Arc::clone(&j.committing))
        .unwrap_or_else(|| Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        finish_job(&job_id, state::FAILED, "创建下载任务失败", |_| {});
        return;
    };
    let cancel = job_cancel(&job_id);
    handle.spawn(async move {
        let _guard = CancelOnDrop(Arc::clone(&cancel));
        match install_kernel(&app, &job_id, entry, force, Arc::clone(&cancel), committing).await {
            Ok((res, _)) => {
                if activate {
                    app.set_kernel_path(&res.chrome_path);
                    let chrome_path_for_store = res.chrome_path.clone();
                    let _ = app
                        .store
                        .patch_settings(|st| st.kernel_path = chrome_path_for_store);
                }
                finish_job(&job_id, state::DONE, "", |j| {
                    j.computed_sha256 = res.sha256.clone();
                    j.installed_path = res.dir.clone();
                    j.chrome_path = res.chrome_path.clone();
                    j.downloaded = res.size_bytes;
                    j.total = res.size_bytes;
                    if j.total <= 0 {
                        j.total = j.size;
                    }
                });
                invalidate_integrity();
            }
            Err(e) => {
                let msg = e.to_string();
                let already = matches!(e, KernelError::AlreadyInstalled(_));
                let dir_name = lock_jobs()
                    .jobs
                    .get(&job_id)
                    .map(|j| j.dir_name.clone())
                    .unwrap_or_default();
                finish_job(&job_id, state::FAILED, &msg, |j| {
                    j.computed_sha256.clear();
                    j.installed_path.clear();
                    j.chrome_path.clear();
                    if already {
                        j.installed_path = whorl_kernel::kernel_root_dir(app.home())
                            .join(&dir_name)
                            .to_string_lossy()
                            .into_owned();
                    }
                });
            }
        }
    });
}

// ---- 完整性摘要 ----

fn integrity_cache() -> &'static Mutex<HashMap<String, (Instant, Value)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 让完整性缓存失效（装完新内核后）。
pub fn invalidate_integrity() {
    let mut g = integrity_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    g.clear();
}

fn compute_integrity(dir: &Path) -> Value {
    let start = Instant::now();
    let checked_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let expected = integrity_expected_digest(
        dir.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
            .as_str(),
    );
    let mut out = serde_json::Map::new();
    out.insert("ok".into(), json!(false));
    out.insert("version".into(), json!(""));
    out.insert("path".into(), json!(dir.to_string_lossy()));
    out.insert("digest".into(), json!(""));
    out.insert("expectedDigest".into(), json!(expected));
    out.insert("chromeSha256".into(), json!(""));
    out.insert("files".into(), json!(0));
    out.insert("sizeBytes".into(), json!(0));
    out.insert("checkedAt".into(), json!(checked_at));
    out.insert("elapsedMs".into(), json!(0));
    out.insert("elapsed".into(), json!(0.0));
    out.insert("error".into(), json!(""));
    out.insert("cached".into(), json!(false));

    let fail = |out: &mut serde_json::Map<String, Value>, msg: String| -> Value {
        let ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
        out.insert("error".into(), json!(msg));
        out.insert("elapsedMs".into(), json!(ms));
        out.insert("elapsed".into(), json!(ms as f64 / 1000.0));
        Value::Object(out.clone())
    };
    let md = match fs::metadata(dir) {
        Ok(m) => m,
        Err(e) => return fail(&mut out, format!("内核目录不可读 {}: {e}", dir.display())),
    };
    if !md.is_dir() {
        return fail(&mut out, format!("内核路径不是目录: {}", dir.display()));
    }
    let abs = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    out.insert("path".into(), json!(abs.to_string_lossy()));
    // 遍历口径（读目录/条目失败一律上抛、符号链接按目标串参与摘要）与并发哈希（4 个 worker
    // 按文件并行 sha256）都在 `whorl_kernel::integrity_of` 里；server 侧不再自己走一遍。
    let res = match integrity_of(&abs) {
        Ok(v) => v,
        Err(e) => return fail(&mut out, e.to_string()),
    };
    let ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
    out.insert("ok".into(), json!(res.ok));
    out.insert("version".into(), json!(res.version));
    out.insert("digest".into(), json!(res.digest));
    out.insert("chromeSha256".into(), json!(res.chrome_sha256));
    out.insert("files".into(), json!(res.files));
    out.insert("sizeBytes".into(), json!(res.size_bytes));
    out.insert("elapsedMs".into(), json!(ms));
    out.insert("elapsed".into(), json!(ms as f64 / 1000.0));
    Value::Object(out)
}

/// Go `kernel.ExpectedDigest`：清单里有该目录名就回归档 sha256。
pub fn integrity_expected_digest(dir_name: &str) -> String {
    lookup_dir(dir_name).map(|e| e.sha256).unwrap_or_default()
}

/// Go `handleKernelIntegrity`：GET 走 60s 缓存，POST（force）强制重算。
pub fn kernel_integrity(exe_path: &str, force: bool) -> Result<Value, String> {
    if exe_path.is_empty() {
        return Err("未配置内核路径（KernelPath 为空）".to_string());
    }
    let mut dir = whorl_kernel::kernel_root_dir_from_exec(Path::new(exe_path));
    if dir.as_os_str().is_empty() {
        dir = PathBuf::from(".");
    }
    if let Ok(abs) = fs::canonicalize(&dir) {
        dir = abs;
    }
    let key = dir.to_string_lossy().into_owned();
    if !force {
        let g = integrity_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, v)) = g.get(&key)
            && at.elapsed() <= Duration::from_secs(60)
        {
            let mut v = v.clone();
            if let Some(m) = v.as_object_mut() {
                m.insert("cached".into(), json!(true));
            }
            return Ok(v);
        }
    }
    let v = compute_integrity(&dir);
    {
        let mut g = integrity_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.insert(key, (Instant::now(), v.clone()));
    }
    Ok(v)
}

/// 供 POST /kernel/download：按清单 version 建 job 并起后台安装。
pub fn start_download(
    app: &std::sync::Arc<App>,
    version: &str,
    force: bool,
    activate: bool,
) -> Option<(KernelJob, bool)> {
    let entry = whorl_kernel::lookup_for(whorl_kernel::platform(), version)?;
    let (job, created) = add_job(
        version,
        &entry.url,
        &entry.sha256,
        entry.size_bytes,
        force,
        &entry.dir_name,
        activate,
    );
    if created {
        spawn_kernel_install(std::sync::Arc::clone(app), job.id.clone(), entry, force);
    }
    Some((job, created))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::SystemTime;

    use whorl_kernel::exec_name;

    /// job 表是进程级全局的：动它的用例串行跑，免得互相取消。
    /// 用 tokio 的异步锁：std 的 `MutexGuard` 跨 `.await` 会被 clippy 判成死锁风险。
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn test_app(home: &Path) -> Arc<App> {
        let store = whorl_store::Store::open(home).expect("store open");
        let key = store.ensure_api_key().expect("api key");
        Arc::new(App::new(crate::Config::new(store, key)))
    }

    /// 本地假 HTTP：把 body 一次发完就关连接。
    fn fake_server(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { break };
                {
                    let Ok(clone) = s.try_clone() else { continue };
                    let mut reader = BufReader::new(clone);
                    let mut line = String::new();
                    while reader.read_line(&mut line).unwrap_or(0) > 0 {
                        if line == "\r\n" || line == "\n" {
                            break;
                        }
                        line.clear();
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
                let _ = s.flush();
            }
        });
        format!("http://{addr}/kernel-1.2.3.4.zip")
    }

    fn zip_fixture(path: &Path, top: &str) {
        let f = fs::File::create(path).expect("create zip");
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in [
            (
                format!("{top}/{}", exec_name()),
                b"kernel-binary\n".as_slice(),
            ),
            (format!("{top}/locales/en.pak"), b"pak\n".as_slice()),
        ] {
            zw.start_file(name, opts).expect("start_file");
            zw.write_all(data).expect("write entry");
        }
        zw.finish().expect("finish zip");
    }

    async fn wait_terminal(id: &str) -> KernelJob {
        for _ in 0..600 {
            if let Some(j) = get_job(id)
                && is_terminal(&j.state)
            {
                return j;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!(
            "job {id} 12 秒内没终结: {:?}",
            get_job(id).map(|j| (j.state, j.error))
        );
    }

    /// 整条安装链路走 `whorl_kernel::install`（blocking 线程里的 reqwest::blocking + zip 解压），
    /// 进度/阶段回调桥接到 job，终态与落盘都对得上。
    #[tokio::test]
    async fn install_via_whorl_kernel_reports_progress_and_finishes() {
        let _serial = SERIAL.lock().await;
        let home = tempfile::tempdir().expect("home");
        let app = test_app(home.path());
        let fixture = home.path().join("fixture.zip");
        zip_fixture(&fixture, "kernel-1.2.3.4");
        let body = fs::read(&fixture).expect("read zip");
        let sum = whorl_kernel::file_sha256(&fixture).expect("sha");
        let size = i64::try_from(body.len()).expect("size");
        let entry = Entry {
            version: "1.2.3.4".into(),
            url: fake_server(body),
            sha256: sum.clone(),
            size_bytes: size,
            dir_name: "kernel-1.2.3.4".into(),
            archive_name: "kernel-1.2.3.4.zip".into(),
            ..Entry::default()
        };
        let (job, created) = add_job(
            &entry.version,
            &entry.url,
            &entry.sha256,
            entry.size_bytes,
            false,
            &entry.dir_name,
            true,
        );
        assert!(created);
        spawn_kernel_install(Arc::clone(&app), job.id.clone(), entry, false);

        let done = wait_terminal(&job.id).await;
        assert_eq!(done.state, state::DONE, "error={}", done.error);
        assert_eq!(done.computed_sha256, sum);
        assert_eq!(done.downloaded, size);
        assert_eq!(done.total, size);
        let dir = PathBuf::from(&done.installed_path);
        assert!(dir.join(exec_name()).is_file());
        assert!(dir.join("locales").join("en.pak").is_file());
        assert!(dir.join("kernel.json").is_file());
        assert_eq!(done.chrome_path, dir.join(exec_name()).to_string_lossy());
        // 中间产物清干净：安装根下只剩内核目录，下载缓存目录整个没了。
        let root = home.path().join("kernel");
        let names: Vec<String> = fs::read_dir(&root)
            .expect("read kernel root")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["kernel-1.2.3.4".to_string()]);
    }

    /// 起跑前就取消：job 以 `context canceled` 收场，磁盘上不留 `.part`。
    #[tokio::test]
    async fn canceled_job_fails_and_leaves_no_temp_files() {
        let _serial = SERIAL.lock().await;
        let home = tempfile::tempdir().expect("home");
        let app = test_app(home.path());
        let entry = Entry {
            version: "1.2.3.4".into(),
            url: "http://127.0.0.1:1/kernel-1.2.3.4.zip".into(),
            sha256: "0".repeat(64),
            size_bytes: 1234,
            dir_name: "kernel-1.2.3.4".into(),
            archive_name: "kernel-1.2.3.4.zip".into(),
            ..Entry::default()
        };
        let (job, _) = add_job(
            &entry.version,
            &entry.url,
            &entry.sha256,
            entry.size_bytes,
            false,
            &entry.dir_name,
            true,
        );
        job.cancel.cancel();
        spawn_kernel_install(Arc::clone(&app), job.id.clone(), entry, false);

        let done = wait_terminal(&job.id).await;
        assert_eq!(done.state, state::FAILED);
        assert_eq!(done.error, "context canceled");
        let dl = home.path().join("kernel").join(".downloads");
        let leftovers: Vec<String> = fs::read_dir(&dl)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert!(leftovers.is_empty(), "取消后不该留临时文件: {leftovers:?}");
        assert!(!home.path().join("kernel").join("kernel-1.2.3.4").exists());
    }

    /// `cancel_all_jobs` 只动运行中的 job。
    #[tokio::test]
    async fn cancel_all_jobs_only_touches_running_jobs() {
        let _serial = SERIAL.lock().await;
        let (a, _) = add_job("t-cancel-a", "u", "s", 1, false, "d", true);
        let (b, _) = add_job("t-cancel-b", "u", "s", 1, false, "d", true);
        assert_eq!(cancel_all_jobs(), 2);
        assert!(a.cancel.is_canceled());
        assert!(b.cancel.is_canceled());
        finish_job(&a.id, state::FAILED, "context canceled", |_| {});
        assert_eq!(cancel_all_jobs(), 1);
    }

    /// 下载中 job 触发 `DELETE /kernel` 的 409 保护，并验证 `has_running_jobs`。
    #[tokio::test]
    async fn delete_kernel_route_409_while_job_running() {
        let _serial = SERIAL.lock().await;
        let home = tempfile::tempdir().expect("home");
        let store = whorl_store::Store::open(home.path()).expect("store open");
        let key = store.ensure_api_key().expect("api key");
        let app = Arc::new(App::new(crate::Config::new(store, key.clone())));
        let router = crate::build_router(app);

        let ver = "t-delete-guard-9.9.9";
        let running_count =
            |g: &JobsTable| g.jobs.values().filter(|j| !is_terminal(&j.state)).count();
        let before = running_count(&lock_jobs());
        let (job, created) = add_job(ver, "u", "s", 1, false, "d", true);
        assert!(created);
        assert!(has_running_jobs());
        assert_eq!(running_count(&lock_jobs()), before + 1);

        use axum::body::Body;
        use axum::http::{Method, Request, StatusCode, header};
        use tower::ServiceExt;
        let req = Request::builder()
            .method(Method::DELETE)
            .uri("/kernel")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::HOST, "127.0.0.1:52800")
            .body(Body::empty())
            .unwrap();
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);

        finish_job(&job.id, state::FAILED, "test cleanup", |_| {});
        assert_eq!(running_count(&lock_jobs()), before);
    }

    /// 清扫只删超时的 `.whorl-fetch-*.part` / `.whorl-extract-*`，缓存归档与新鲜半成品都留着。
    #[test]
    fn sweep_removes_only_stale_whorl_temp_artifacts() {
        let root = tempfile::tempdir().expect("root");
        let dl = root.path().join(".downloads");
        fs::create_dir_all(&dl).expect("mkdir");
        let old = SystemTime::now() - (FETCH_TIMEOUT + Duration::from_secs(60));
        let age = |p: &Path| {
            fs::OpenOptions::new()
                .write(true)
                .open(p)
                .expect("open")
                .set_modified(old)
                .expect("set mtime");
        };
        let stale_part = dl.join(format!("{TMP_PREFIX}fetch-aaa.part"));
        fs::write(&stale_part, b"half").expect("write");
        age(&stale_part);
        let stale_other = dl.join(format!("{TMP_PREFIX}meta-ccc.json"));
        fs::write(&stale_other, b"{}").expect("write");
        age(&stale_other);
        let cached = dl.join("kernel-1.2.3.4.zip");
        fs::write(&cached, b"zip").expect("write");
        age(&cached);
        let fresh_part = dl.join(format!("{TMP_PREFIX}fetch-bbb.part"));
        fs::write(&fresh_part, b"half").expect("write");

        sweep_stale_artifacts(root.path());

        assert!(!stale_part.exists(), "超时的 .part 应被清掉");
        assert!(stale_other.exists(), "只清 fetch-*.part");
        assert!(cached.exists(), "缓存归档不能动");
        assert!(fresh_part.exists(), "正在下载的半成品不能动");

        // 目录 mtime 在 Windows 上没法用 std 改，这一段只在本机是 unix 时跑。
        #[cfg(unix)]
        {
            let stale_dir = root.path().join(format!("{TMP_PREFIX}extract-ddd"));
            fs::create_dir_all(stale_dir.join("top")).expect("mkdir");
            fs::File::open(&stale_dir)
                .expect("open dir")
                .set_modified(old)
                .expect("set mtime");
            let fresh_dir = root.path().join(format!("{TMP_PREFIX}extract-eee"));
            fs::create_dir_all(&fresh_dir).expect("mkdir");
            sweep_stale_artifacts(root.path());
            assert!(!stale_dir.exists(), "超时的解压壳目录应被清掉");
            assert!(fresh_dir.exists(), "正在解压的壳目录不能动");
        }
    }

    /// 慢速下载中途取消：只清 staging 临时目录，旧内核目录与当前 kernelPath 完全不动。
    #[tokio::test]
    async fn cancel_during_download_keeps_old_kernel_and_cleans_staging() {
        let _serial = SERIAL.lock().await;
        let home = tempfile::tempdir().expect("home");
        let app = test_app(home.path());
        let kernel_root = home.path().join("kernel");
        let target_dir = kernel_root.join("kernel-1.2.3.4");
        fs::create_dir_all(&target_dir).unwrap();
        let old_exe = target_dir.join(exec_name());
        fs::write(&old_exe, b"old-kernel-binary").unwrap();
        let old_path = old_exe.to_string_lossy().to_string();
        app.set_kernel_path(&old_path);
        let _ = app
            .store
            .patch_settings(|st| st.kernel_path = old_path.clone());

        let fixture = home.path().join("new.zip");
        zip_fixture(&fixture, "kernel-1.2.3.4");
        let body = fs::read(&fixture).unwrap();
        let total_len = body.len();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 1024];
                let _ = std::io::Read::read(&mut s, &mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n",
                    total_len
                );
                let _ = s.write_all(head.as_bytes());
                let chunk = (total_len / 60).max(1);
                for part in body.chunks(chunk) {
                    if s.write_all(part).and_then(|_| s.flush()).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        });

        let entry = Entry {
            version: "1.2.3.4".into(),
            url: format!("http://{addr}/kernel-1.2.3.4.zip"),
            sha256: whorl_kernel::file_sha256(&fixture).unwrap(),
            size_bytes: total_len as i64,
            dir_name: "kernel-1.2.3.4".into(),
            archive_name: "kernel-1.2.3.4.zip".into(),
            ..Entry::default()
        };
        let (job, created) = add_job(
            "t-cancel-staging-1.2.3.4",
            &entry.url,
            &entry.sha256,
            entry.size_bytes,
            true,
            "kernel-1.2.3.4",
            false,
        );
        assert!(created);
        spawn_kernel_install(Arc::clone(&app), job.id.clone(), entry, true);

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(request_cancel(&job.id), Some(CancelOutcome::Cancelled));
        let done = wait_terminal(&job.id).await;
        assert_eq!(done.state, state::FAILED, "error={}", done.error);
        assert_eq!(done.error, "context canceled");
        server.join().ok();

        assert_eq!(
            fs::read_to_string(&old_exe).unwrap(),
            "old-kernel-binary",
            "取消下载绝不能碰旧内核文件"
        );
        assert_eq!(
            app.store.settings().kernel_path,
            old_path,
            "取消后 kernelPath 不变"
        );
        assert_eq!(app.effective_kernel_path(), old_path);
        let left: Vec<_> = fs::read_dir(&kernel_root)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".staging-"))
            .collect();
        assert!(left.is_empty(), "取消后 staging 目录必须清干净: {left:?}");
        assert_eq!(
            request_cancel(&job.id),
            Some(CancelOutcome::AlreadyFinished)
        );
    }

    /// 下载完成才替换目录；activate=false 时不改当前 kernelPath。
    #[tokio::test]
    async fn deferred_activate_replaces_only_after_full_download() {
        let _serial = SERIAL.lock().await;
        let home = tempfile::tempdir().expect("home");
        let app = test_app(home.path());
        let kernel_root = home.path().join("kernel");
        let target_dir = kernel_root.join("kernel-1.2.3.4");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(target_dir.join(exec_name()), b"old-kernel-binary").unwrap();
        let old_path = target_dir.join(exec_name()).to_string_lossy().to_string();
        app.set_kernel_path(&old_path);
        let _ = app
            .store
            .patch_settings(|st| st.kernel_path = old_path.clone());

        let fixture = home.path().join("new2.zip");
        zip_fixture(&fixture, "kernel-1.2.3.4");
        let body = fs::read(&fixture).unwrap();
        let url = fake_server(body.clone());
        let entry = Entry {
            version: "1.2.3.4".into(),
            url: url.clone(),
            sha256: whorl_kernel::file_sha256(&fixture).unwrap(),
            size_bytes: body.len() as i64,
            dir_name: "kernel-1.2.3.4".into(),
            archive_name: "kernel-1.2.3.4.zip".into(),
            ..Entry::default()
        };
        let (job, _) = add_job(
            "t-deferred-1.2.3.4",
            &entry.url,
            &entry.sha256,
            entry.size_bytes,
            true,
            "kernel-1.2.3.4",
            false,
        );
        spawn_kernel_install(Arc::clone(&app), job.id.clone(), entry, true);
        let done = wait_terminal(&job.id).await;
        assert_eq!(done.state, state::DONE, "error={}", done.error);
        assert_eq!(done.dir_name, "kernel-1.2.3.4");
        assert!(
            done.chrome_path
                .starts_with(&target_dir.to_string_lossy().to_string())
        );
        assert!(
            fs::metadata(target_dir.join("locales").join("en.pak"))
                .unwrap()
                .len()
                > 0
        );
        assert_eq!(
            app.store.settings().kernel_path,
            old_path,
            "activate=false 不应改 kernelPath"
        );
        assert_eq!(app.effective_kernel_path(), old_path);
        let bad_left = fs::read_dir(&kernel_root)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .any(|n| n.contains(".old-") || n.starts_with(".staging-"));
        assert!(!bad_left, "落位完成后不得残留旧备份或 staging 目录");
    }
}
