//! 真下载 / 真解压 / 真安装 / 真完整性摘要（Go `internal/kernel/download.go` + `manifest.go` 的三个哈希辅助）。
//!
//! 三条硬规则（与 Go 相同）：
//!  1. 任何字节落盘都先写临时文件，校验（size + sha256）过了才算数；
//!  2. 校验失败一律删临时文件；
//!  3. 替换已安装目录只走 rename，旧目录改名留档再删。
//!
//! Go 的 `ctx context.Context` 用 [`Cancel`]（`AtomicBool`）替代：每个可能阻塞的循环/阶段前查一次，
//! 触发后返回 `KernelError::Canceled`（Go 返回 `context.Canceled`）。

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use zip::read::ZipFile;

use crate::{
    Entry, PLATFORM_WINDOWS, alt_exec_name, exec_name, lookup_dir, parse_version, platform,
};

/// 进度回调（Go `Progress func(done, total int64)`）；`Arc` 便于在 job / 安装流程里共享。
pub type ProgressFn = Arc<dyn Fn(i64, i64) + Send + Sync>;
/// 阶段回调（Go `OnStage func(stage string)`）。
pub type StageFn = Arc<dyn Fn(&str) + Send + Sync>;

/// 单次请求的整体上限：30 分钟。
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// 进度回调的节流字节数：每 1 MiB 回一次。
pub const PROGRESS_EVERY: i64 = 1 << 20;
/// 中间产物的统一前缀。
pub const TMP_PREFIX: &str = ".whorl-";
/// 单个 zip 成员的字节上限（8 GiB，防 zip 炸弹）。
pub const MAX_ZIP_ENTRY_BYTES: u64 = 8 << 30;
/// `IntegrityOf` 的并行哈希线程数上限。
pub const INTEGRITY_WORKERS: usize = 4;
/// 落进安装目录的元数据文件名。
pub const KERNEL_MANIFEST_FILE: &str = "kernel.json";
/// 下载请求的 User-Agent。
pub const FETCH_USER_AGENT: &str = "whorl-kernel-fetch/1";

/// `whorl-kernel` 的错误类型（Go 侧是 `error` / `ErrAlreadyInstalled` / `context.Canceled`）。
///
/// 文案与 Go 逐字一致（含 `expected=` / `got=` 两个字段），server 侧直接写进 job 的 error 字段。
#[derive(Debug, Error)]
pub enum KernelError {
    /// Go `fmt.Errorf("%w: %s", ErrAlreadyInstalled, target)`：上层按变体分支回 409 / 200。
    #[error("kernel: 该版本已安装: {0}")]
    AlreadyInstalled(String),
    /// Go `context.Canceled`。
    #[error("context canceled")]
    Canceled,
    /// `Fetch` 的摘要不符。
    #[error("sha256 不符: expected={expected} got={got}")]
    Verify {
        /// 期望摘要（已 normalize）。
        expected: String,
        /// 实际算出的摘要。
        got: String,
    },
    /// `VerifyFile` 的摘要不匹配。
    #[error("sha256 不匹配: expected={expected} got={got}")]
    VerifyFile {
        /// 期望摘要（已 normalize）。
        expected: String,
        /// 实际算出的摘要。
        got: String,
    },
    /// 其余全部错误（文案与 Go 的 `fmt.Errorf` 逐字一致）。
    #[error("{0}")]
    Other(String),
}

/// 取消标志：Go `ctx context.Context` 的同步替身。
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// 请求取消；之后每个检查点都会返回 `KernelError::Canceled`。
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn check(&self) -> Result<(), KernelError> {
        if self.is_canceled() {
            return Err(KernelError::Canceled);
        }
        Ok(())
    }
}

/// sha256 统一小写并去首尾空白（Go `normalizeSHA`）。
#[must_use]
pub fn normalize_sha256(s: &str) -> String {
    s.trim().to_lowercase()
}

/// 把摘要字节转成小写十六进制。
fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        // 写进 String 不会失败
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// 流式计算文件 sha256（Go `FileSHA256` / `hashFile`）：128 KiB 读缓冲，内存与文件大小无关。
pub fn file_sha256(path: &Path) -> Result<String, KernelError> {
    let file = File::open(path).map_err(|e| {
        KernelError::Other(format!(
            "打开 {} 失败: {}",
            path.display(),
            crate::download::io_err(&e)
        ))
    })?;
    hash_reader(file).map_err(|e| {
        KernelError::Other(format!(
            "读取 {} 失败: {}",
            path.display(),
            crate::download::io_err(&e)
        ))
    })
}

/// 对任意 `Read` 流式算 sha256（128 KiB 缓冲，与 Go 的 `hashFile` 同口径）。
pub fn sha256_reader<R: Read>(mut r: R) -> Result<String, KernelError> {
    hash_reader(&mut r).map_err(|e| KernelError::Other(format!("读取失败: {}", io_err(&e))))
}

fn hash_reader<R: Read>(mut r: R) -> io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        h.update(&buf[..n]);
    }
    Ok(hex_lower(&h.finalize()))
}

/// 流式校验文件 sha256（Go `VerifyFile`）：不匹配时错误里带 expected/got（实际摘要可从
/// [`KernelError::VerifyFile`] 的 `got` 取到）。
pub fn verify_file(path: &Path, want_sha: &str) -> Result<String, KernelError> {
    let want = normalize_sha256(want_sha);
    if want.is_empty() {
        return Err(KernelError::Other("expected sha256 为空".into()));
    }
    let got = file_sha256(path)?;
    if got != want {
        return Err(KernelError::VerifyFile {
            expected: want,
            got,
        });
    }
    Ok(got)
}

/// 本机 `io::Error` 的文案：优先打 `os error N` 形态（Go 的 syscall.Errno 形如 `The system cannot find the file specified.`）。
pub(crate) fn io_err(e: &io::Error) -> String {
    e.to_string()
}

/// 下载选项（Go `FetchOptions`）。
pub struct FetchOptions {
    pub url: String,
    pub sha256: String,
    pub size_bytes: i64,
    pub dest_dir: PathBuf,
    pub client: Option<reqwest::blocking::Client>,
    pub progress: Option<ProgressFn>,
    pub cancel: Option<Arc<Cancel>>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            url: String::new(),
            sha256: String::new(),
            size_bytes: 0,
            dest_dir: PathBuf::new(),
            client: None,
            progress: None,
            cancel: None,
        }
    }
}

impl FetchOptions {
    pub fn new(
        url: impl Into<String>,
        sha256: impl Into<String>,
        dest_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            url: url.into(),
            sha256: sha256.into(),
            dest_dir: dest_dir.into(),
            ..Self::default()
        }
    }
}

/// 下载时的内部取消源：借用调用方标志，或自建一个永不触发的。
fn cancel_of(opt: &FetchOptions) -> &Cancel {
    match &opt.cancel {
        Some(c) => c.as_ref(),
        None => {
            static NEVER: std::sync::OnceLock<Cancel> = std::sync::OnceLock::new();
            NEVER.get_or_init(Cancel::new)
        }
    }
}

/// 默认 HTTP 客户端（Go `&http.Client{Timeout: fetchTimeout}`）。
pub fn default_http_client() -> Result<reqwest::blocking::Client, KernelError> {
    reqwest::blocking::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(|e| KernelError::Other(format!("创建 HTTP 客户端失败: {e}")))
}

/// 流式下载到 `DestDir` 下的临时文件，边写边算 sha256，校验通过后改名成最终文件。
pub fn fetch(opt: &FetchOptions) -> Result<(PathBuf, String), KernelError> {
    if opt.url.trim().is_empty() {
        return Err(KernelError::Other("下载 URL 为空".into()));
    }
    if normalize_sha256(&opt.sha256).is_empty() {
        return Err(KernelError::Other("缺少期望 sha256，拒绝无校验下载".into()));
    }
    if opt.dest_dir.as_os_str().is_empty() {
        return Err(KernelError::Other("下载目录为空".into()));
    }
    fs::create_dir_all(&opt.dest_dir).map_err(|e| {
        KernelError::Other(format!(
            "创建下载目录 {} 失败: {}",
            opt.dest_dir.display(),
            io_err(&e)
        ))
    })?;
    let cancel = cancel_of(opt);
    cancel.check()?;

    let client = match &opt.client {
        Some(c) => c.clone(),
        None => default_http_client()?,
    };
    // reqwest 的同步 Client::get 负责解析 URL；非法 URL 在 send 前由 build 报错，这里只负责构造。
    let req = client
        .get(&opt.url)
        .header(reqwest::header::USER_AGENT, FETCH_USER_AGENT)
        .build()
        .map_err(|e| KernelError::Other(format!("构造请求失败（URL 非法？）{}: {e}", opt.url)))?;
    let mut resp = client
        .execute(req)
        .map_err(|e| KernelError::Other(format!("请求 {} 失败: {e}", opt.url)))?;
    if resp.status().as_u16() != 200 {
        // 读完至多 8 KiB 再丢弃（Go io.Copy(io.Discard, io.LimitReader(resp.Body, 8<<10))）。
        let mut sink = [0u8; 8 << 10];
        let mut left = 8usize;
        while left > 0 {
            match resp.read(&mut sink[..left]) {
                Ok(0) => break,
                Ok(n) => left -= n,
                Err(_) => break,
            }
        }
        return Err(KernelError::Other(format!(
            "下载 {} 返回 HTTP {}",
            opt.url,
            resp.status().as_u16()
        )));
    }
    let mut total = opt.size_bytes;
    if total <= 0
        && let Some(cl) = resp.content_length()
        && cl > 0
    {
        total = i64::try_from(cl).unwrap_or(i64::MAX);
    }

    // 临时文件后缀沿用目标归档的后缀：有些 tar 实现靠文件名后缀选解压器，
    // `.tar.zst` 若被统一改成 `.part` 会丢后缀（解压层按归档名分发，这里保持一致）。
    let suffix = temp_suffix_for(&file_name_of(&opt.url));
    let (tmp_path, mut tmp) =
        create_temp(&opt.dest_dir, &format!("{TMP_PREFIX}fetch-"), &suffix)
            .map_err(|e| KernelError::Other(format!("创建临时文件失败: {}", io_err(&e))))?;
    let result = (|| -> Result<(PathBuf, String), KernelError> {
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        let mut done: i64 = 0;
        let mut last: i64 = 0;
        loop {
            cancel.check()?;
            let n = match resp.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(KernelError::Other(format!(
                        "接收 {} 数据中断（已写 {} 字节）: {e}",
                        opt.url, done
                    )));
                }
            };
            if let Err(e) = tmp.write_all(&buf[..n]) {
                return Err(KernelError::Other(format!(
                    "接收 {} 数据中断（已写 {} 字节）: {e}",
                    opt.url, done
                )));
            }
            h.update(&buf[..n]);
            done += n as i64;
            if total > 0 && done > total {
                return Err(KernelError::Other(format!(
                    "大小不符: expected={} got={}",
                    total, done
                )));
            }
            if let Some(cb) = &opt.progress
                && (done - last >= PROGRESS_EVERY || (total > 0 && done == total))
            {
                last = done;
                cb(done, total);
            }
        }
        if let Some(cb) = &opt.progress
            && done != last
        {
            cb(done, total);
        }
        if let Err(e) = tmp.sync_all() {
            return Err(KernelError::Other(format!("刷盘失败: {}", io_err(&e))));
        }
        // Go 在这里显式 tmp.Close() 并把错误映射成"关闭临时文件失败"；Rust 的 File 只能靠
        // Drop 关闭且不返回错误，sync_all 已经把数据刷到盘上（已知差异）。
        if total > 0 && done != total {
            return Err(KernelError::Other(format!(
                "大小不符: expected={} got={}",
                total, done
            )));
        }
        let got = hex_lower(&h.finalize());
        let want = normalize_sha256(&opt.sha256);
        if got != want {
            return Err(KernelError::Verify {
                expected: want,
                got,
            });
        }
        let final_path = opt.dest_dir.join(file_name_of(&opt.url));
        if let Err(e) = fs::rename(&tmp_path, &final_path) {
            return Err(KernelError::Other(format!("归档改名失败: {}", io_err(&e))));
        }
        Ok((final_path, got))
    })();
    drop(tmp);
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// 临时下载文件的后缀：保留目标归档的完整后缀（如 `.tar.zst`），其他走 `.part`。
/// `kernel_jobs::sweep_stale_artifacts` 只认 `.part`；保留归档后缀的临时文件不一定被
/// 清扫，但它们在 fetch 成功/失败时会被 rename / 删除。
fn temp_suffix_for(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    for ext in [
        ".tar.zst", ".tar.xz", ".tar.gz", ".tzst", ".txz", ".tgz", ".tar", ".zip",
    ] {
        if lower.ends_with(ext) {
            return format!(".part{ext}");
        }
    }
    ".part".to_string()
}

/// 从 URL 取归档文件名，取不到就用平台默认归档名。
#[must_use]
pub fn file_name_of(raw_url: &str) -> String {
    let mut s = raw_url;
    if let Some(i) = s.find(['?', '#']) {
        s = &s[..i];
    }
    s = s.trim_end_matches('/');
    let name = s.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() || name == "." || name == "/" || name.contains(['/', '\\']) {
        return default_archive_name().to_string();
    }
    name.to_string()
}

/// URL 里取不到文件名时的兜底落盘名，按平台给不同后缀（macOS/Linux 的 aliasmode 归档是 `.tar.zst`）。
#[must_use]
pub fn default_archive_name() -> &'static str {
    if platform() == PLATFORM_WINDOWS {
        "kernel-archive.zip"
    } else {
        "kernel-archive.tar.zst"
    }
}

/// 在 `dir` 下新建唯一临时文件，返回 (路径, 句柄)。
pub(crate) fn create_temp(dir: &Path, prefix: &str, suffix: &str) -> io::Result<(PathBuf, File)> {
    for _ in 0..64 {
        let mut rnd = [0u8; 8];
        getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
        let name = format!("{prefix}{}{suffix}", hex_lower(&rnd));
        let path = dir.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "创建唯一临时文件失败",
    ))
}

// ---------------------------------------------------------------------------------------------
// 解压（Go `ExtractArchive` / `prepareExtractDirs` / `finishExtract` / `ExtractTarXZ` /
// `ExtractZip` / `extractZipEntry` / `singleTopDir` / `withinDir`）
// ---------------------------------------------------------------------------------------------

/// 按归档后缀分发到对应解压实现，返回解出的顶层目录（`dest_parent` 的绝对形式拼上唯一顶层目录名）。
///
/// 分发口径只看后缀，不看平台：后缀是"这个文件是什么格式"的客观描述，"能不能解"是引擎的事。
pub fn extract_archive(archive: &Path, dest_parent: &Path) -> Result<PathBuf, KernelError> {
    extract_archive_with(archive, dest_parent, None)
}

/// 同 [`extract_archive`]，带取消标志。
pub fn extract_archive_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
) -> Result<PathBuf, KernelError> {
    let lower = archive.to_string_lossy().to_lowercase();
    if lower.ends_with(".zip") {
        extract_zip_with(archive, dest_parent, cancel)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        extract_tar_zst_with(archive, dest_parent, cancel)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") || lower.ends_with(".tar") {
        extract_tar_xz_with(archive, dest_parent, cancel)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_tar_gz_with(archive, dest_parent, cancel)
    } else {
        Err(KernelError::Other(format!(
            "不认识的归档格式（只支持 .zip / .tar.zst / .tar.xz / .tar.gz）: {}",
            go_base(archive)
        )))
    }
}

/// Go `filepath.Base`：去掉尾部分隔符后取最后一段；空路径是 `.`，纯分隔符是分隔符本身。
fn go_base(p: &Path) -> String {
    let s = p.to_string_lossy();
    let trimmed = s.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return if s.is_empty() {
            ".".to_string()
        } else {
            std::path::MAIN_SEPARATOR.to_string()
        };
    }
    match trimmed.rfind(['/', '\\']) {
        Some(i) => trimmed[i + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

/// 三种解压实现共用的前置：校验归档、建父目录、建临时目录。
///
/// 返回 (临时目录, 父目录绝对路径)；调用方负责决定清理时机。
fn prepare_extract_dirs(
    archive: &Path,
    dest_parent: &Path,
) -> Result<(PathBuf, PathBuf), KernelError> {
    if archive.as_os_str().is_empty() || dest_parent.as_os_str().is_empty() {
        return Err(KernelError::Other(format!(
            "解压参数为空: archive={:?} dest={:?}",
            archive.to_string_lossy(),
            dest_parent.to_string_lossy()
        )));
    }
    match fs::metadata(archive) {
        Err(e) => {
            return Err(KernelError::Other(format!(
                "归档不存在: {}: {}",
                archive.display(),
                io_err(&e)
            )));
        }
        Ok(st) if st.is_dir() => {
            return Err(KernelError::Other(format!(
                "归档路径是目录: {}",
                archive.display()
            )));
        }
        Ok(_) => {}
    }
    fs::create_dir_all(dest_parent)
        .map_err(|e| KernelError::Other(format!("创建解压父目录失败: {}", io_err(&e))))?;
    let parent_abs = std::path::absolute(dest_parent)
        .map_err(|e| KernelError::Other(format!("解析解压父目录失败: {}", io_err(&e))))?;
    let tmp_dir = create_temp_dir(&parent_abs, &format!("{TMP_PREFIX}extract-"))
        .map_err(|e| KernelError::Other(format!("创建解压临时目录失败: {}", io_err(&e))))?;
    Ok((tmp_dir, parent_abs))
}

/// 在 `dir` 下新建唯一临时目录（Go `os.MkdirTemp`）。
fn create_temp_dir(dir: &Path, prefix: &str) -> io::Result<PathBuf> {
    for _ in 0..64 {
        let mut rnd = [0u8; 8];
        getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
        let path = dir.join(format!("{prefix}{}", hex_lower(&rnd)));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "创建唯一临时目录失败",
    ))
}

/// 三种解压实现共用的收尾：要求顶层目录唯一，且 realpath 没逃逸。
///
/// 返回值刻意用**未做 realpath 的** top：调用方（[`install`]）要拿它和 `<kernel_root>/<dir_name>`
/// 做字符串比较与 rename。
fn finish_extract(tmp_dir: &Path, parent_abs: &Path) -> Result<PathBuf, KernelError> {
    let top = single_top_dir(tmp_dir, parent_abs)?;
    let tmp_real = fs::canonicalize(tmp_dir)
        .map_err(|e| KernelError::Other(format!("解析解压临时目录失败: {}", io_err(&e))))?;
    let top_real = fs::canonicalize(&top)
        .map_err(|e| KernelError::Other(format!("解析解压目录失败: {}", io_err(&e))))?;
    if !within_dir(&tmp_real, &top_real) {
        return Err(KernelError::Other(format!(
            "解压目录逃逸出目标父目录: top={} parent={}",
            top_real.display(),
            tmp_real.display()
        )));
    }
    if !within_dir(parent_abs, &top) {
        return Err(KernelError::Other(format!(
            "解压顶层目录不在目标父目录内: {}",
            top.display()
        )));
    }
    Ok(top)
}

/// 用系统 tar 把 `.tar.xz` 解到 `dest_parent` 下的临时目录。
pub fn extract_tar_xz(archive: &Path, dest_parent: &Path) -> Result<PathBuf, KernelError> {
    extract_tar_xz_with(archive, dest_parent, None)
}

/// 同 [`extract_tar_xz`]，带取消标志（取消时 kill 掉 tar 子进程）。
pub fn extract_tar_xz_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
) -> Result<PathBuf, KernelError> {
    extract_tar_with(archive, dest_parent, cancel, "J", ".tar.xz")
}

/// 用系统 tar 把 `.tar.zst` / `.tzst` 解到 `dest_parent` 下的临时目录（GNU tar `--zstd`）。
///
/// aliasmode-chromium 的 linux-x64 预编译包就是 `.tar.zst`；不引新 Cargo 依赖，走系统
/// tar 自带的 zstd 过滤器（GNU tar ≥ 1.31 / bsdtar ≥ 3.3 均支持 `--zstd`）。
pub fn extract_tar_zst(archive: &Path, dest_parent: &Path) -> Result<PathBuf, KernelError> {
    extract_tar_zst_with(archive, dest_parent, None)
}

/// 同 [`extract_tar_zst`]，带取消标志。
pub fn extract_tar_zst_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
) -> Result<PathBuf, KernelError> {
    extract_tar_with(archive, dest_parent, cancel, "--zstd", ".tar.zst")
}

/// 用系统 tar 把 `.tar.gz` / `.tgz` 解到 `dest_parent` 下的临时目录。
pub fn extract_tar_gz(archive: &Path, dest_parent: &Path) -> Result<PathBuf, KernelError> {
    extract_tar_gz_with(archive, dest_parent, None)
}

/// 同 [`extract_tar_gz`]，带取消标志。
pub fn extract_tar_gz_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
) -> Result<PathBuf, KernelError> {
    extract_tar_with(archive, dest_parent, cancel, "z", ".tar.gz")
}

/// 系统 tar 解包的共用实现：`compress_flag` 是 `-x` 后的压缩后缀字母（`J` = xz，`z` = gzip），
/// 或长选项（`--zstd`，此时以 `-xf` 形式调用）。
///
/// 安全口径：落盘前先跑一次只读 `tar -tvf` 列表预检，拒绝 symlink / hardlink / 设备与管道条目
/// 以及绝对路径、盘符路径、`..` 分段（zip slip）；随后 `tar --no-same-owner` 只保留文件属主为
/// 当前用户，`finish_extract` 再要求顶层目录唯一且 realpath 未逃逸。
fn extract_tar_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
    compress_flag: &str,
    label: &str,
) -> Result<PathBuf, KernelError> {
    let (tmp_dir, parent_abs) = prepare_extract_dirs(archive, dest_parent)?;
    let result = (|| -> Result<PathBuf, KernelError> {
        if let Some(c) = cancel {
            c.check()?;
        }
        if let Err(look) = look_path("tar") {
            return Err(KernelError::Other(format!(
                "解压 {label} 需要系统 tar，但 PATH 里找不到它（{look}）：请安装 tar/liblzma（zstd）后重试，或改用 .zip 归档"
            )));
        }
        check_tar_members(archive, compress_flag)?;
        let mut cmd = Command::new("tar");
        cmd.arg("--no-same-owner");
        if compress_flag.starts_with("--") {
            cmd.arg(compress_flag).arg("-xf").arg(archive);
        } else {
            cmd.arg(format!("-x{compress_flag}f")).arg(archive);
        }
        cmd.arg("-C")
            .arg(&tmp_dir)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::version::hide_console(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| KernelError::Other(format!("tar 解压失败: {e}: ")))?;
        let so = child.stdout.take();
        let se = child.stderr.take();
        let h_out = std::thread::spawn(move || read_all(so));
        let h_err = std::thread::spawn(move || read_all(se));
        let status = loop {
            if let Some(c) = cancel
                && c.is_canceled()
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(KernelError::Canceled);
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => {
                    let _ = child.kill();
                    return Err(KernelError::Other(format!("tar 解压失败: {e}: ")));
                }
            }
        };
        let mut combined = h_out.join().unwrap_or_default();
        combined.extend_from_slice(&h_err.join().unwrap_or_default());
        if !status.success() {
            let text = String::from_utf8_lossy(&combined);
            let trimmed = trim_tail_800(text.trim());
            return Err(KernelError::Other(format!(
                "tar 解压失败: {}: {}",
                exit_status_text(&status),
                trimmed
            )));
        }
        finish_extract(&tmp_dir, &parent_abs)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    result
}

/// 解压前只读执行 `tar [压缩参数] -tvf <archive>`（查条目类型首字符）与 `tar [压缩参数] -tf <archive>`
/// （查原始成员名），拒绝链接 / 设备 / 管道条目以及绝对路径、盘符、`..` 分段。
fn check_tar_members(archive: &Path, compress_flag: &str) -> Result<(), KernelError> {
    let run_list = |flag: &str| -> Result<Vec<u8>, KernelError> {
        let mut cmd = Command::new("tar");
        if compress_flag.starts_with("--") {
            cmd.arg(compress_flag);
        } else {
            cmd.arg(format!("-{compress_flag}"));
        }
        cmd.arg(flag).arg(archive);
        cmd.env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::version::hide_console(&mut cmd);
        let out = cmd
            .output()
            .map_err(|e| KernelError::Other(format!("tar 解压失败: {e}: ")))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stderr);
            let trimmed = trim_tail_800(text.trim());
            return Err(KernelError::Other(format!(
                "tar 解压失败: {}: {}",
                exit_status_text(&out.status),
                trimmed
            )));
        }
        Ok(out.stdout)
    };

    // `-tvf` 逐行首字符为权限类型：普通文件 `-` 与目录 `d` 放行，其余（含 `l` symlink、`h` hardlink、
    // `b`/`c` 设备、`p` 管道等）全部拒绝。
    let verbose = run_list("-tvf")?;
    for line in verbose.split(|b| *b == b'\n') {
        let line = trim_ascii_end(line);
        if line.is_empty() {
            continue;
        }
        if line[0] != b'-' && line[0] != b'd' {
            let kind = match line[0] {
                b'l' => "符号链接 symlink",
                b'h' => "硬链接 hardlink",
                b'b' | b'c' => "设备文件",
                b'p' => "命名管道",
                _ => "特殊类型条目",
            };
            return Err(KernelError::Other(format!(
                "tar 归档包含{kind}条目，拒绝解压: {}",
                String::from_utf8_lossy(line)
            )));
        }
    }

    // `-tf` 输出纯成员名（不带 `-tvf` 的权限前缀与 ` -> target` 后缀），逐行核对路径合法性。
    let names = run_list("-tf")?;
    for name in names.split(|b| *b == b'\n') {
        let name = trim_ascii_end(name);
        if name.is_empty() {
            continue;
        }
        check_tar_member_name(&String::from_utf8_lossy(name))?;
    }
    Ok(())
}

fn trim_ascii_end(mut b: &[u8]) -> &[u8] {
    while b.last().is_some_and(|c| matches!(c, b' ' | b'\t' | b'\r')) {
        b = &b[..b.len() - 1];
    }
    b
}

fn check_tar_member_name(name: &str) -> Result<(), KernelError> {
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return Err(KernelError::Other(format!(
            "tar 成员使用绝对路径或含盘符/冒号，拒绝解压: {name}"
        )));
    }
    if name.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(KernelError::Other(format!(
            "tar 成员路径含上级目录，拒绝解压: {name}"
        )));
    }
    Ok(())
}

/// 用 `zip` crate 把 `.zip` 解到 `dest_parent` 下的临时目录。
///
/// 安全口径（每条都对应一种真实归档攻击）：
/// - 拒绝绝对路径与任何含 `..` 的成员名（zip slip）；
/// - 落盘路径必须仍在临时目录内（前缀比较，兜住分隔符变体）；
/// - unix 下恢复普通文件权限（owner 保证可读写，保留原 `+x`），并两阶段创建不逃逸出解压目录的相对符号链接；
///   非 unix 平台跳过符号链接；设备/管道等特殊条目一律跳过；
/// - 单成员声明大小超过 [`MAX_ZIP_ENTRY_BYTES`] 直接拒绝（zip 炸弹）。
pub fn extract_zip(archive: &Path, dest_parent: &Path) -> Result<PathBuf, KernelError> {
    extract_zip_with(archive, dest_parent, None)
}

/// 待创建的符号链接：(链接落盘路径, 链接目标原始字节)。
type PendingSymlink = (PathBuf, Vec<u8>);

/// 同 [`extract_zip`]，带取消标志（每个成员前查一次）。
pub fn extract_zip_with(
    archive: &Path,
    dest_parent: &Path,
    cancel: Option<&Cancel>,
) -> Result<PathBuf, KernelError> {
    let (tmp_dir, parent_abs) = prepare_extract_dirs(archive, dest_parent)?;
    let result = (|| -> Result<PathBuf, KernelError> {
        let file = File::open(archive).map_err(|e| {
            KernelError::Other(format!(
                "打开 zip 失败 {}: {}",
                archive.display(),
                io_err(&e)
            ))
        })?;
        let mut zr = zip::ZipArchive::new(BufReader::new(file))
            .map_err(|e| KernelError::Other(format!("打开 zip 失败 {}: {e}", archive.display())))?;
        let tmp_real = fs::canonicalize(&tmp_dir)
            .map_err(|e| KernelError::Other(format!("解析解压临时目录失败: {}", io_err(&e))))?;
        // 阶段 1：解出目录与普通文件；符号链接先收集，等所有目标文件就位后再建，避免指向未解压条目的顺序问题。
        let mut links: Vec<PendingSymlink> = Vec::new();
        for i in 0..zr.len() {
            if let Some(c) = cancel {
                c.check()?;
            }
            let mut f = zr
                .by_index(i)
                .map_err(|e| KernelError::Other(format!("打开 zip 成员失败: {e}")))?;
            extract_zip_entry(&mut f, &tmp_dir, &tmp_real, &mut links)?;
        }
        // 阶段 2：校验链接目标不逃逸后创建相对符号链接（仅 unix）。
        #[cfg(unix)]
        for (target, raw_target) in &links {
            create_safe_relative_symlink(&tmp_dir, target, raw_target)?;
        }
        #[cfg(not(unix))]
        drop(links);
        finish_extract(&tmp_dir, &parent_abs)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    result
}

#[cfg(unix)]
fn create_safe_relative_symlink(
    tmp_dir: &Path,
    target: &Path,
    raw_target: &[u8],
) -> Result<(), KernelError> {
    const MAX_LINK_TARGET_BYTES: usize = 4096;
    if raw_target.is_empty() || raw_target.len() > MAX_LINK_TARGET_BYTES {
        return Err(KernelError::Other(format!(
            "zip 符号链接目标长度异常（{} 字节），拒绝创建: {}",
            raw_target.len(),
            target.display()
        )));
    }
    let link_target = std::str::from_utf8(raw_target).map_err(|_| {
        KernelError::Other(format!(
            "zip 符号链接目标不是有效 UTF-8，拒绝创建: {}",
            target.display()
        ))
    })?;
    if link_target.is_empty()
        || link_target.contains('\0')
        || link_target.starts_with('/')
        || link_target.starts_with('\\')
    {
        return Err(KernelError::Other(format!(
            "zip 符号链接目标非法（空 / NUL / 绝对路径），拒绝创建: {link_target:?}"
        )));
    }
    let parent = target.parent().ok_or_else(|| {
        KernelError::Other(format!("zip 符号链接没有父目录: {}", target.display()))
    })?;
    let resolved = clean_path(&parent.join(link_target));
    if !within_dir(tmp_dir, &resolved) {
        return Err(KernelError::Other(format!(
            "zip 符号链接目标逃逸出解压目录，拒绝创建: {} -> {link_target}",
            target.display()
        )));
    }
    // 再按真实文件系统逐级解析，杜绝中间路径含已建符号链接时 `..` 穿透出去。
    if let Some(canon) = canonicalize_existing_prefix(&resolved)
        && let Ok(tmp_real) = fs::canonicalize(tmp_dir)
        && !within_dir(&tmp_real, &canon)
    {
        return Err(KernelError::Other(format!(
            "zip 符号链接真实目标逃逸出解压目录，拒绝创建: {} -> {link_target}",
            target.display()
        )));
    }
    fs::create_dir_all(parent).map_err(|e| {
        KernelError::Other(format!(
            "创建符号链接父目录失败 {}: {}",
            parent.display(),
            io_err(&e)
        ))
    })?;
    if fs::symlink_metadata(target).is_ok() {
        fs::remove_file(target).map_err(|e| {
            KernelError::Other(format!(
                "清理已存在的同名条目失败 {}: {}",
                target.display(),
                io_err(&e)
            ))
        })?;
    }
    std::os::unix::fs::symlink(link_target, target).map_err(|e| {
        KernelError::Other(format!(
            "创建符号链接失败 {} -> {link_target}: {}",
            target.display(),
            io_err(&e)
        ))
    })
}

#[cfg(unix)]
fn canonicalize_existing_prefix(p: &Path) -> Option<PathBuf> {
    let mut suffix = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(canon) = fs::canonicalize(cur) {
            let mut out = canon;
            for seg in suffix.iter().rev() {
                out.push(seg);
            }
            return Some(clean_path(&out));
        }
        let name = cur.file_name()?.to_os_string();
        suffix.push(name);
        cur = cur.parent()?;
    }
}

/// 解出单个 zip 成员（目录或普通文件；符号链接进入待建列表），路径与类型都经过校验。
fn extract_zip_entry<R: Read + ?Sized>(
    f: &mut ZipFile<'_, R>,
    tmp_dir: &Path,
    tmp_real: &Path,
    links: &mut Vec<PendingSymlink>,
) -> Result<(), KernelError> {
    // zip 规范要求 "/" 作分隔符，但现实里的归档会混 "\\"；统一成 "/" 再判。
    let orig = f
        .name()
        .map_err(|e| KernelError::Other(format!("读取 zip 成员名失败: {e}")))?
        .into_owned();
    let name = orig.replace('\\', "/");
    if name.is_empty() {
        return Ok(());
    }
    if name.starts_with('/') || (name.len() > 1 && name.as_bytes()[1] == b':') {
        return Err(KernelError::Other(format!(
            "zip 成员使用绝对路径，拒绝解压: {orig}"
        )));
    }
    let clean = clean_slash(&name);
    if clean == "." {
        return Ok(());
    }
    if clean == ".." || clean.starts_with("../") {
        return Err(KernelError::Other(format!(
            "zip 成员路径含上级目录，拒绝解压: {orig}"
        )));
    }
    let target = tmp_dir.join(&clean);
    if !within_dir(tmp_real, &target) && !within_dir(tmp_dir, &target) {
        return Err(KernelError::Other(format!(
            "zip 成员落盘路径逃逸出解压目录: {orig}"
        )));
    }

    let mode = f.unix_mode();
    let is_dir = f.is_dir() || mode.is_some_and(|m| m & 0o170000 == 0o040000);
    if is_dir {
        fs::create_dir_all(&target).map_err(|e| {
            KernelError::Other(format!("创建 zip 目录 {clean} 失败: {}", io_err(&e)))
        })?;
        return Ok(());
    }
    // 符号链接单独收集到阶段 2；设备/管道/FIFO 等特殊类型跳过。
    if let Some(m) = mode {
        let ty = m & 0o170000;
        if ty == 0o120000 {
            #[cfg(unix)]
            {
                if f.size() > 4096 {
                    return Err(KernelError::Other(format!(
                        "zip 符号链接目标超长（>4096 字节），拒绝解压: {orig}"
                    )));
                }
                let mut buf = Vec::with_capacity(f.size().min(4096) as usize);
                (&mut *f).take(4097).read_to_end(&mut buf).map_err(|e| {
                    KernelError::Other(format!("读取符号链接目标失败 {orig}: {}", io_err(&e)))
                })?;
                links.push((target, buf));
            }
            #[cfg(not(unix))]
            let _ = &mut *links;
            return Ok(());
        }
        if ty != 0 && ty != 0o100000 {
            return Ok(());
        }
    }
    let declared = f.size();
    if declared > MAX_ZIP_ENTRY_BYTES {
        return Err(KernelError::Other(format!(
            "zip 成员声明大小异常（{declared} 字节 > {MAX_ZIP_ENTRY_BYTES} 上限），拒绝解压: {orig}"
        )));
    }

    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| KernelError::Other(format!("创建 zip 成员父目录失败: {}", io_err(&e))))?;
    }
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&target)
        .map_err(|e| {
            KernelError::Other(format!("创建 zip 成员文件 {orig} 失败: {}", io_err(&e)))
        })?;
    // LimitReader 是第二道闸：即使声明大小造假，也不会写出上限之外。
    let mut written: u64 = 0;
    let mut buf = vec![0u8; 128 * 1024];
    let mut limited = (&mut *f).take(MAX_ZIP_ENTRY_BYTES);
    loop {
        let n = match limited.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(&target);
                return Err(KernelError::Other(format!(
                    "解出 zip 成员 {orig} 失败（已写 {written} 字节）: {}",
                    io_err(&e)
                )));
            }
        };
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(&target);
            return Err(KernelError::Other(format!(
                "解出 zip 成员 {orig} 失败（已写 {written} 字节）: {}",
                io_err(&e)
            )));
        }
        written += n as u64;
    }
    // Go 在这里显式 out.Close() 并映射成"关闭 zip 成员文件失败"；Rust 只能靠 Drop（已知差异）。
    drop(out);
    #[cfg(unix)]
    if let Some(m) = mode
        && m & 0o170000 == 0o100000
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode((m & 0o777) | 0o600)).map_err(
            |e| KernelError::Other(format!("设置 zip 成员权限失败 {orig}: {}", io_err(&e))),
        )?;
    }
    Ok(())
}

/// 要求解压结果有且只有一个顶层目录（带版本号的 vendor 目录就是这么打的）。
fn single_top_dir(dir: &Path, parent_abs: &Path) -> Result<PathBuf, KernelError> {
    let rd = fs::read_dir(dir)
        .map_err(|e| KernelError::Other(format!("读取解压目录失败: {}", io_err(&e))))?;
    let mut dirs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for ent in rd {
        let ent =
            ent.map_err(|e| KernelError::Other(format!("读取解压目录失败: {}", io_err(&e))))?;
        let name = ent.file_name().to_string_lossy().into_owned();
        if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            dirs.push(name);
        } else {
            files.push(name);
        }
    }
    dirs.sort();
    files.sort();
    if dirs.len() == 1 && files.is_empty() {
        let top = dir.join(&dirs[0]);
        if !within_dir(parent_abs, &top) {
            return Err(KernelError::Other(format!(
                "解压顶层目录不在目标父目录内: {}",
                top.display()
            )));
        }
        return Ok(top);
    }
    Err(KernelError::Other(format!(
        "解压结果顶层必须是唯一目录，实际 dirs={} files={}",
        go_slice(&dirs),
        go_slice(&files)
    )))
}

/// Go `%v` 打 `[]string` 的形态：`[a b c]` / `[]`。
fn go_slice(v: &[String]) -> String {
    format!("[{}]", v.join(" "))
}

/// 判断 child 是否等于 base 或在 base 之下（纯字符串前缀 + 分隔符，不做 realpath）。
#[must_use]
pub fn within_dir(base: &Path, child: &Path) -> bool {
    let b = clean_path(base);
    let c = clean_path(child);
    if b == c {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let bs = b.to_string_lossy();
    let cs = c.to_string_lossy();
    let head = bs.trim_end_matches(sep);
    let mut prefix = String::with_capacity(head.len() + 1);
    prefix.push_str(head);
    prefix.push(sep);
    cs.starts_with(&prefix)
}

/// Go `filepath.Clean` 的等价物：折叠分隔符、消 `.`、按词法消 `..`。
fn clean_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                let can_pop = matches!(out.components().next_back(), Some(Component::Normal(_)));
                if can_pop {
                    out.pop();
                } else if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir) | Some(Component::Prefix(_))
                ) {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Go `path.Clean`（POSIX 词法清理，"/" 分隔）。
fn clean_slash(name: &str) -> String {
    let rooted = name.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in name.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| *l != "..") {
                    parts.pop();
                } else if !rooted {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if rooted {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// Go `exec.LookPath` 的最小实现：Windows 先看当前目录再扫 PATH，并按 PATHEXT 补扩展名。
fn look_path(name: &str) -> Result<PathBuf, String> {
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
            .split(';')
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect()
    } else {
        vec![String::new()]
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        dirs.push(PathBuf::from("."));
    }
    if let Ok(p) = std::env::var("PATH") {
        for d in std::env::split_paths(&p) {
            if !d.as_os_str().is_empty() {
                dirs.push(d);
            }
        }
    }
    for d in dirs {
        for ext in &exts {
            let cand = d.join(format!("{name}{ext}"));
            if let Ok(md) = fs::metadata(&cand)
                && md.is_file()
            {
                return Ok(cand);
            }
        }
    }
    Err(if cfg!(windows) {
        format!("exec: \"{name}\": executable file not found in %PATH%")
    } else {
        format!("exec: \"{name}\": executable file not found in $PATH")
    })
}

fn read_all<R: Read>(mut r: Option<R>) -> Vec<u8> {
    let mut v = Vec::new();
    if let Some(s) = r.as_mut() {
        let _ = s.read_to_end(&mut v);
    }
    v
}

fn exit_status_text(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(c) => format!("exit status {c}"),
        None => "signal: killed".to_string(),
    }
}

/// Go 的 `if len(trimmed) > 800 { trimmed = trimmed[:800] + "…" }`（按字节切，Rust 退到字符边界）。
fn trim_tail_800(s: &str) -> String {
    if s.len() <= 800 {
        return s.to_string();
    }
    let mut cut = 800;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &s[..cut])
}

// ---------------------------------------------------------------------------------------------
// 安装（Go `InstallOptions` / `Result` / `KernelMeta` / `Install` / `writeKernelMeta`）
// ---------------------------------------------------------------------------------------------

/// 一次完整安装（下载 → 校验 → 解压 → 落位）的输入（Go `InstallOptions`）。
#[derive(Default)]
pub struct InstallOptions {
    pub version: String,
    /// 空则取清单里的值。
    pub sha256: String,
    /// 空则取清单里的值。
    pub url: String,
    /// 0 则取清单里的值；清单也没有就用 Content-Length。
    pub size_bytes: i64,
    /// 安装根目录，最终落成 `<kernel_root>/<dir_name>`。
    pub kernel_root: PathBuf,
    /// 目标目录已存在时是否替换。
    pub force: bool,
    pub client: Option<reqwest::blocking::Client>,
    pub on_progress: Option<ProgressFn>,
    pub on_stage: Option<StageFn>,
    /// 归档缓存目录，空则用 `<kernel_root>/.downloads`。
    pub download_dir: PathBuf,
    pub cancel: Option<Arc<Cancel>>,
    /// 外部清单条目（由 `select_entry_for_target` 选出）；Some 时优先于内置清单。
    pub entry: Option<Entry>,
    /// 目标标识（如 `macos-arm64`）；空 = 当前构建目标。
    pub target: String,
    /// 解压目录里主程序的相对路径；空则用条目 `execRelPath` 或按目标探测。
    pub exec_rel_path: String,
}

impl InstallOptions {
    pub fn new(version: impl Into<String>, kernel_root: impl Into<PathBuf>) -> Self {
        Self {
            version: version.into(),
            kernel_root: kernel_root.into(),
            ..Self::default()
        }
    }
}

/// 安装成功的产物描述（Go `Result`；json 名与 Go tag 一致）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallResult {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default, rename = "chromePath")]
    pub chrome_path: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(default, rename = "dirName")]
    pub dir_name: String,
    #[serde(default, rename = "installedAt")]
    pub installed_at: String,
    /// 被替换掉的旧目录（已删除）。
    #[serde(default, rename = "replaced", skip_serializing_if = "String::is_empty")]
    pub replaced: String,
}

/// `kernel.json` 的内容：装完之后"这个目录是什么"的自证（Go `KernelMeta`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelMeta {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(default, rename = "installedAt")]
    pub installed_at: String,
    #[serde(default, rename = "dirName")]
    pub dir_name: String,
    #[serde(default, rename = "url", skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// 内核 flavor（`aliasmode-chromium`）；安装时写入 `kernel.json`，
    /// `detect_flavor_from_path` 读取它。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub flavor: String,
}

/// 执行完整安装。
pub fn install(opt: &InstallOptions) -> Result<InstallResult, KernelError> {
    let target_id = if opt.target.trim().is_empty() {
        crate::current_target()
    } else {
        opt.target.trim()
    }
    .to_string();
    let mut looked = opt.entry.clone();
    if looked.is_none()
        && let Ok(src) = std::env::var(crate::ENV_KERNEL_MANIFEST)
        && !src.trim().is_empty()
    {
        let m = crate::load_manifest_source(&src).map_err(KernelError::Other)?;
        let version = if opt.version.trim().is_empty() {
            None
        } else {
            Some(opt.version.trim())
        };
        looked = crate::select_entry_for_target(&m.entries, version, &target_id).cloned();
    }
    if looked.is_none() && !opt.version.trim().is_empty() {
        looked = crate::select_entry_for_target(
            &crate::manifest_entries(),
            Some(opt.version.trim()),
            &target_id,
        )
        .cloned();
    }
    if looked.is_none() && (opt.url.is_empty() || opt.sha256.is_empty()) {
        return Err(KernelError::Other(format!(
            "清单里没有版本 {:?}，且未显式提供 URL/SHA256",
            opt.version
        )));
    }
    let entry = looked.unwrap_or_default();
    let mut version = opt.version.clone();
    let mut url = opt.url.clone();
    let mut sha256 = opt.sha256.clone();
    let mut size_bytes = opt.size_bytes;
    if version.is_empty() {
        version = entry.version.clone();
    }
    if url.is_empty() {
        url = entry.url.clone();
    }
    if sha256.is_empty() {
        sha256 = entry.sha256.clone();
    }
    if size_bytes <= 0 {
        size_bytes = entry.size_bytes;
    }
    let dir_name = if entry.dir_name.is_empty() {
        format!("kernel-{version}")
    } else {
        entry.dir_name.clone()
    };
    crate::validate_dir_name(&dir_name).map_err(KernelError::Other)?;
    let dir_name = dir_name.trim().to_string();
    let raw_exec_rel = if !opt.exec_rel_path.is_empty() {
        opt.exec_rel_path.as_str()
    } else {
        entry.exec_rel_path.as_str()
    };
    crate::validate_exec_rel_path(raw_exec_rel).map_err(KernelError::Other)?;
    let exec_rel = raw_exec_rel.trim().to_string();
    if opt.kernel_root.as_os_str().is_empty() {
        return Err(KernelError::Other("安装根目录为空".into()));
    }

    let root_abs = std::path::absolute(&opt.kernel_root)
        .map_err(|e| KernelError::Other(format!("解析安装根目录失败: {}", io_err(&e))))?;
    fs::create_dir_all(&root_abs)
        .map_err(|e| KernelError::Other(format!("创建安装根目录失败: {}", io_err(&e))))?;
    let target = root_abs.join(&dir_name);

    // 已存在就不动：正在被运行中的内核使用的目录绝不能原地覆盖。要换请显式 Force。
    match fs::metadata(&target) {
        Ok(st) if st.is_dir() => {
            if !opt.force {
                return Err(KernelError::AlreadyInstalled(
                    target.to_string_lossy().into_owned(),
                ));
            }
        }
        Ok(_) => {
            return Err(KernelError::Other(format!(
                "安装目标已存在且不是目录: {}",
                target.display()
            )));
        }
        Err(_) => {}
    }

    let dl_dir = if opt.download_dir.as_os_str().is_empty() {
        root_abs.join(".downloads")
    } else {
        opt.download_dir.clone()
    };
    let stage = |name: &str| {
        if let Some(cb) = &opt.on_stage {
            cb(name);
        }
    };

    // 1) 下载（或复用缓存里 sha256 已经对得上的归档）
    stage("downloading");
    let mut archive = if entry.archive_name.is_empty() {
        dl_dir.join(file_name_of(&url))
    } else {
        dl_dir.join(&entry.archive_name)
    };
    let mut got_sha = String::new();
    if let Ok(st) = fs::metadata(&archive)
        && !st.is_dir()
        && i64::try_from(st.len()).unwrap_or(i64::MAX) == size_bytes
        && let Ok(sum) = verify_file(&archive, &sha256)
    {
        got_sha = sum;
        if let Some(cb) = &opt.on_progress {
            cb(size_bytes, size_bytes);
        }
    }
    if got_sha.is_empty() {
        let fo = FetchOptions {
            url: url.clone(),
            sha256: sha256.clone(),
            size_bytes,
            dest_dir: dl_dir.clone(),
            client: opt.client.clone(),
            progress: opt.on_progress.clone(),
            cancel: opt.cancel.clone(),
        };
        let (path, sum) = fetch(&fo)?;
        archive = path;
        got_sha = sum;
    }

    // 2) 校验（Fetch 已验过；这里针对"缓存命中"路径保持同一道闸，且是幂等的）
    stage("verifying");
    verify_file(&archive, &sha256)?;

    // 3) 解压到安装根下的临时目录
    stage("extracting");
    let extracted = extract_archive_with(&archive, &root_abs, opt.cancel.as_deref())?;
    // 成功拿走顶层目录后，临时壳目录里已空，清掉它；失败则整目录清理。
    let shell = extracted
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root_abs.clone());
    let result = (|| -> Result<InstallResult, KernelError> {
        let base = extracted
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if base != dir_name {
            return Err(KernelError::Other(format!(
                "解压目录名与清单不符: expected={dir_name} got={base}"
            )));
        }

        // 4) 落位：旧目录改名留档 → 新目录 rename 到目标 → 删旧
        stage("installing");
        let mut replaced = String::new();
        if fs::metadata(&target).is_ok() {
            let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
            let old = PathBuf::from(format!("{}.old-{stamp}", target.display()));
            fs::rename(&target, &old)
                .map_err(|e| KernelError::Other(format!("旧版本目录改名失败: {}", io_err(&e))))?;
            replaced = old.to_string_lossy().into_owned();
        }
        if let Err(e) = fs::rename(&extracted, &target) {
            // 回滚：把旧目录改回来，别让用户既没新内核也没旧内核
            if !replaced.is_empty()
                && let Err(rerr) = fs::rename(&replaced, &target)
            {
                return Err(KernelError::Other(format!(
                    "新目录落位失败({})，且旧目录回滚失败({})，请手工恢复 {}",
                    io_err(&e),
                    io_err(&rerr),
                    replaced
                )));
            }
            return Err(KernelError::Other(format!(
                "新目录落位失败: {}",
                io_err(&e)
            )));
        }
        if !replaced.is_empty()
            && let Err(e) = fs::remove_dir_all(&replaced)
        {
            // 删不掉不算安装失败：新内核已在位，旧目录留个日志提醒即可
            eprintln!("[kernel] 旧目录清理失败（不影响使用）: {replaced}: {e}");
        }
        let _ = fs::remove_file(&shell);
        let _ = fs::remove_dir_all(&dl_dir);

        // 5) 写元数据
        let flavor = crate::manifest_flavor_for(&url, &dir_name).to_string();
        let meta = KernelMeta {
            version: version.clone(),
            sha256: got_sha.clone(),
            size_bytes,
            installed_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            dir_name: dir_name.clone(),
            url: url.clone(),
            flavor,
        };
        write_kernel_meta(&target, &meta)?;
        if cfg!(target_os = "macos") {
            #[cfg(target_os = "macos")]
            clear_macos_quarantine(&target);
        }

        let computed_exe = if !exec_rel.is_empty() {
            exec_rel
                .split(['/', '\\'])
                .filter(|s| !s.is_empty())
                .fold(target.clone(), |p, seg| p.join(seg))
        } else {
            let cands = crate::exec_candidates_for_target(&target_id);
            cands
                .iter()
                .map(|n| target.join(n))
                .find(|p| p.is_file())
                .unwrap_or_else(|| target.join(cands[0]))
        };
        let verified_exe = match fs::metadata(&computed_exe) {
            Ok(st) if st.is_file() && st.len() > 0 => computed_exe,
            _ => crate::find_installed_exec_for(&target_id, &target).ok_or_else(|| {
                KernelError::Other(format!(
                    "内核安装后未找到有效主程序（已检查 {} 与目录 {}）",
                    computed_exe.display(),
                    target.display()
                ))
            })?,
        };

        Ok(InstallResult {
            version: version.clone(),
            dir: target.to_string_lossy().into_owned(),
            chrome_path: verified_exe.to_string_lossy().into_owned(),
            sha256: got_sha.clone(),
            size_bytes,
            dir_name: dir_name.clone(),
            installed_at: go_rfc3339_nano(&Local::now()),
            replaced,
        })
    })();
    let _ = fs::remove_dir_all(&shell);
    result
}

/// macOS：安装后的目录里若有 `.app` bundle（如 `Chromium.app`），尽力跑一次
/// `xattr -cr <app>` 清隔离属性。失败只告警，绝不让安装失败。
#[cfg(target_os = "macos")]
fn clear_macos_quarantine(dir: &Path) {
    let Some(app) = find_app_bundle(dir, 2) else {
        return;
    };
    match Command::new("xattr")
        .arg("-cr")
        .arg(&app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(out) if out.status.success() => {
            tracing::info!(target: "kernel", app = %app.display(), "已清除 macOS 隔离属性（xattr -cr）");
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "[kernel] xattr -cr {} 失败（不影响安装）: {}",
                app.display(),
                stderr.trim()
            );
            tracing::warn!(
                target: "kernel",
                app = %app.display(),
                code = out.status.code().unwrap_or(-1),
                stderr = %stderr.trim(),
                "xattr -cr 失败（不影响安装；首次运行前请手工执行）"
            );
        }
        Err(e) => {
            eprintln!(
                "[kernel] 无法执行 xattr -cr {}（不影响安装）: {e}",
                app.display()
            );
            tracing::warn!(
                target: "kernel",
                app = %app.display(),
                error = %e,
                "无法执行 xattr -cr（不影响安装；首次运行前请手工执行）"
            );
        }
    }
}

/// 在 `dir` 下最多递归 `depth` 层寻找 `.app` 目录。
#[cfg(target_os = "macos")]
fn find_app_bundle(dir: &Path, depth: usize) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && p.extension().is_some_and(|x| x == "app") {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir()
            && let Some(found) = find_app_bundle(&p, depth - 1)
        {
            return Some(found);
        }
    }
    None
}

/// 从内核主程序路径反推内核安装根目录。
///
/// - `.../<root>/Chromium.app/Contents/MacOS/Chromium` → `.../<root>`；
/// - 其他 `<root>/<name>.app/Contents/MacOS/<exe>` 结构 → `<root>`；
/// - 其余 → `exe_path.parent()`（无父目录或为空时 `.`）。
#[must_use]
pub fn kernel_root_dir_from_exec(exe_path: &Path) -> PathBuf {
    let norm = PathBuf::from(exe_path.to_string_lossy().replace('\\', "/"));
    let cleaned = clean_path(&norm);
    let comps: Vec<std::ffi::OsString> = cleaned
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_os_string()),
            _ => None,
        })
        .collect();
    let pop_tail = |n: usize| -> Option<PathBuf> {
        if comps.len() < n {
            return None;
        }
        let mut p = cleaned.clone();
        for _ in 0..n {
            p.pop();
        }
        if p.as_os_str().is_empty() {
            Some(PathBuf::from("."))
        } else {
            Some(p)
        }
    };
    for cand in crate::MACOS_EXEC_CANDIDATES {
        let want: Vec<&str> = cand.split('/').collect();
        if comps.len() >= want.len() {
            let tail = &comps[comps.len() - want.len()..];
            if tail.iter().zip(&want).all(|(a, b)| a == b)
                && let Some(root) = pop_tail(want.len())
            {
                return root;
            }
        }
    }
    // `<root>/<name>.app/Contents/MacOS/<exe>`：末尾 4 段为 `<name>.app` / `Contents` / `MacOS` / `<exe>`。
    if comps.len() >= 5 {
        let n = comps.len();
        let app_name = comps[n - 4].to_string_lossy();
        if app_name.ends_with(".app")
            && app_name.len() > 4
            && comps[n - 3] == "Contents"
            && comps[n - 2] == "MacOS"
            && let Some(root) = pop_tail(4)
        {
            return root;
        }
    }
    exe_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 原子写 `kernel.json`（先临时文件再 rename，避免半截 JSON）。
pub fn write_kernel_meta(dir: &Path, meta: &KernelMeta) -> Result<(), KernelError> {
    let mut b = serde_json::to_string_pretty(meta)
        .map_err(|e| KernelError::Other(format!("序列化 kernel.json 失败: {e}")))?;
    b.push('\n');
    let (tmp_path, mut tmp) =
        create_temp(dir, &format!("{TMP_PREFIX}meta-"), ".json").map_err(|e| {
            KernelError::Other(format!("创建 kernel.json 临时文件失败: {}", io_err(&e)))
        })?;
    if let Err(e) = tmp.write_all(b.as_bytes()) {
        drop(tmp);
        let _ = fs::remove_file(&tmp_path);
        return Err(KernelError::Other(format!(
            "写 kernel.json 失败: {}",
            io_err(&e)
        )));
    }
    if let Err(e) = tmp.sync_all() {
        drop(tmp);
        let _ = fs::remove_file(&tmp_path);
        return Err(KernelError::Other(format!(
            "关闭 kernel.json 失败: {}",
            io_err(&e)
        )));
    }
    drop(tmp);
    if let Err(e) = fs::rename(&tmp_path, dir.join(KERNEL_MANIFEST_FILE)) {
        let _ = fs::remove_file(&tmp_path);
        return Err(KernelError::Other(format!(
            "kernel.json 落盘失败: {}",
            io_err(&e)
        )));
    }
    Ok(())
}

/// Go `time.Time` 的 json 形态（`RFC3339Nano`：小数部分去掉末尾 0，UTC 打 `Z`）。
fn go_rfc3339_nano(dt: &DateTime<Local>) -> String {
    let s = dt.to_rfc3339_opts(SecondsFormat::Nanos, true);
    let Some(dot) = s.find('.') else {
        return s;
    };
    let (head, tail) = s.split_at(dot);
    let frac = &tail[1..];
    let idx = frac.find(['+', '-', 'Z']).unwrap_or(frac.len());
    let (digits, zone) = frac.split_at(idx);
    let trimmed = digits.trim_end_matches('0');
    if trimmed.is_empty() {
        format!("{head}{zone}")
    } else {
        format!("{head}.{trimmed}{zone}")
    }
}

// ---------------------------------------------------------------------------------------------
// 完整性（Go `Integrity` / `IntegrityOf` / `versionFromMeta` / `ExpectedDigest`）
// ---------------------------------------------------------------------------------------------

/// 已安装内核目录的完整性摘要（Go `Integrity`）。
///
/// `digest` 的口径（必须可复现）：目录内所有普通文件按相对路径字节序升序，逐文件算 sha256，
/// 拼成 `"sha256  relpath\n"` 行序列，再对整段取 sha256。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integrity {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub files: i64,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(
        default,
        rename = "chromeSha256",
        skip_serializing_if = "String::is_empty"
    )]
    pub chrome_sha256: String,
    /// 耗时（纳秒；Go `time.Duration` 的 json 编码就是纳秒整数）。
    #[serde(default)]
    pub elapsed: i64,
}

struct Rec {
    rel: String,
    size: i64,
    sum: String,
}

/// 独立计算一个已安装内核目录的完整性摘要（不信任目录里任何既有文件，包括 `kernel.json`）。
pub fn integrity_of(dir: &Path) -> Result<Integrity, KernelError> {
    let start = Instant::now();
    let mut res = Integrity {
        path: dir.to_string_lossy().into_owned(),
        ..Integrity::default()
    };
    if dir.to_string_lossy().trim().is_empty() {
        return Err(KernelError::Other("完整性检查目录为空".into()));
    }
    let st = fs::metadata(dir).map_err(|e| {
        KernelError::Other(format!("内核目录不可读 {}: {}", dir.display(), io_err(&e)))
    })?;
    if !st.is_dir() {
        return Err(KernelError::Other(format!(
            "内核路径不是目录: {}",
            dir.display()
        )));
    }
    let abs_dir = std::path::absolute(dir)
        .map_err(|e| KernelError::Other(format!("解析目录失败: {}", io_err(&e))))?;
    res.path = abs_dir.to_string_lossy().into_owned();

    let mut recs: Vec<Rec> = Vec::new();
    walk_files(&abs_dir, &abs_dir, &mut recs)?;

    // 按相对路径排序后再并发算：结果与并发无关，摘要可复现。
    recs.sort_by(|a, b| a.rel.cmp(&b.rel));

    let todo: Vec<usize> = (0..recs.len())
        .filter(|i| recs[*i].sum.is_empty())
        .collect();
    let next = AtomicUsize::new(0);
    let sums: Mutex<Vec<Option<String>>> = Mutex::new(vec![None; todo.len()]);
    let first_err: Mutex<Option<(usize, String)>> = Mutex::new(None);
    let workers = INTEGRITY_WORKERS.min(todo.len());
    if workers > 0 {
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let k = next.fetch_add(1, Ordering::SeqCst);
                        if k >= todo.len() {
                            break;
                        }
                        let i = todo[k];
                        let p = abs_dir.join(&recs[i].rel);
                        match file_sha256(&p) {
                            Ok(sum) => {
                                if let Ok(mut g) = sums.lock() {
                                    g[k] = Some(sum);
                                }
                            }
                            Err(e) => {
                                if let Ok(mut g) = first_err.lock()
                                    && g.as_ref().is_none_or(|(idx, _)| i < *idx)
                                {
                                    *g = Some((i, e.to_string()));
                                }
                            }
                        }
                    }
                });
            }
        });
    }
    if let Some((_, msg)) = first_err.into_inner().unwrap_or(None) {
        return Err(KernelError::Other(format!(
            "计算 {} 内文件摘要失败: {}",
            abs_dir.display(),
            msg
        )));
    }
    let computed = sums.into_inner().unwrap_or_default();
    for (k, i) in todo.iter().enumerate() {
        if let Some(sum) = computed.get(k).and_then(Clone::clone) {
            recs[*i].sum = sum;
        }
    }

    let mut total = Sha256::new();
    let exec_rel = exec_name();
    let alt_rel = alt_exec_name();
    let mut alt_sha = String::new();
    let mut app_sha = String::new();
    for r in &recs {
        total.update(format!("{}  {}\n", r.sum, r.rel).as_bytes());
        res.size_bytes += r.size;
        if r.rel == exec_rel {
            res.chrome_sha256 = r.sum.clone();
        }
        if r.rel == alt_rel {
            alt_sha = r.sum.clone();
        }
        if crate::MACOS_EXEC_CANDIDATES.contains(&r.rel.as_str()) {
            app_sha = r.sum.clone();
        }
    }
    // 本平台主程序不在时退回另一平台的同名产物，让 ChromeSHA256 与 OK 的判据一致。
    if res.chrome_sha256.is_empty() {
        res.chrome_sha256 = alt_sha;
    }
    if res.chrome_sha256.is_empty() {
        res.chrome_sha256 = app_sha;
    }
    res.files = recs.len() as i64;
    res.digest = hex_lower(&total.finalize());
    res.elapsed = i64::try_from(start.elapsed().as_nanos()).unwrap_or(i64::MAX);

    // ok 的语义：目录里有一个非空的平台主程序（linux chrome / windows chrome.exe /
    // macOS .app 内可执行文件），且至少解出一个文件。
    let mut has_exec = false;
    for name in [exec_rel, alt_rel] {
        if let Ok(md) = fs::metadata(abs_dir.join(name))
            && md.is_file()
            && md.len() > 0
        {
            has_exec = true;
            break;
        }
    }
    if !has_exec {
        for name in crate::MACOS_EXEC_CANDIDATES {
            if let Ok(md) = fs::metadata(abs_dir.join(name))
                && md.is_file()
                && md.len() > 0
            {
                has_exec = true;
                break;
            }
        }
    }
    if has_exec {
        res.ok = true;
        res.version = version_from_meta(&abs_dir);
    }
    Ok(res)
}

fn walk_files(abs_dir: &Path, dir: &Path, out: &mut Vec<Rec>) -> Result<(), KernelError> {
    let rd = fs::read_dir(dir).map_err(|e| {
        KernelError::Other(format!("遍历 {} 失败: {}", abs_dir.display(), io_err(&e)))
    })?;
    for ent in rd {
        let ent = ent.map_err(|e| {
            KernelError::Other(format!("遍历 {} 失败: {}", abs_dir.display(), io_err(&e)))
        })?;
        let p = ent.path();
        let md = fs::symlink_metadata(&p).map_err(|e| {
            KernelError::Other(format!("遍历 {} 失败: {}", abs_dir.display(), io_err(&e)))
        })?;
        let ft = md.file_type();
        if ft.is_dir() {
            walk_files(abs_dir, &p, out)?;
            continue;
        }
        let rel = p
            .strip_prefix(abs_dir)
            .map_err(|e| KernelError::Other(format!("遍历 {} 失败: {}", abs_dir.display(), e)))?
            .to_string_lossy()
            .replace('\\', "/");
        if ft.is_symlink() {
            // 符号链接按"指向的字符串"参与摘要：链接目标被改也算目录被改过。
            let link = fs::read_link(&p).map_err(|e| {
                KernelError::Other(format!("遍历 {} 失败: {}", abs_dir.display(), io_err(&e)))
            })?;
            let link = link.to_string_lossy().into_owned();
            let mut h = Sha256::new();
            h.update(format!("symlink:{link}").as_bytes());
            out.push(Rec {
                rel,
                size: link.len() as i64,
                sum: hex_lower(&h.finalize()),
            });
        } else if ft.is_file() {
            out.push(Rec {
                rel,
                size: i64::try_from(md.len()).unwrap_or(i64::MAX),
                sum: String::new(),
            });
        } else {
            // 设备/管道之类不该出现在内核目录里；出现了就跳过，但摘要里留个标记。
            let mut h = Sha256::new();
            h.update(format!("special:{}", go_mode_string(&md)).as_bytes());
            out.push(Rec {
                rel,
                size: 0,
                sum: hex_lower(&h.finalize()),
            });
        }
    }
    Ok(())
}

/// Go `fs.FileMode.String()` 的近似形态（仅用于"特殊文件"这一罕见分支的摘要标记）。
fn go_mode_string(md: &fs::Metadata) -> String {
    let ft = md.file_type();
    let kind = if ft.is_dir() {
        'd'
    } else if ft.is_symlink() {
        'L'
    } else if ft.is_file() {
        '-'
    } else {
        '?'
    };
    #[cfg(unix)]
    let perm = {
        use std::os::unix::fs::MetadataExt;
        md.mode() & 0o7777
    };
    #[cfg(not(unix))]
    let perm = if md.permissions().readonly() {
        0o444u32
    } else {
        0o666u32
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    s.push(if perm & 0o4000 != 0 { 'u' } else { '-' });
    s.push(if perm & 0o2000 != 0 { 'g' } else { '-' });
    s.push(if perm & 0o1000 != 0 { 't' } else { '-' });
    for shift in [6u32, 3, 0] {
        s.push(if perm & (0o4 << shift) != 0 { 'r' } else { '-' });
        s.push(if perm & (0o2 << shift) != 0 { 'w' } else { '-' });
        s.push(if perm & (0o1 << shift) != 0 { 'x' } else { '-' });
    }
    s
}

/// 读 `kernel.json` 里的版本；没有就用目录名反查清单，再不行从目录名抠。
#[must_use]
pub fn version_from_meta(dir: &Path) -> String {
    if let Ok(b) = fs::read(dir.join(KERNEL_MANIFEST_FILE))
        && let Ok(meta) = serde_json::from_slice::<KernelMeta>(&b)
        && !meta.version.is_empty()
    {
        return meta.version;
    }
    let base = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(e) = lookup_dir(&base) {
        return e.version;
    }
    parse_version(&base)
}

/// 本机已知"正确"摘要的查询入口：目录名有清单条目时返回清单的 sha256（归档摘要，不是目录摘要）。
#[must_use]
pub fn expected_digest(dir_name: &str) -> String {
    lookup_dir(dir_name).map(|e| e.sha256).unwrap_or_default()
}
