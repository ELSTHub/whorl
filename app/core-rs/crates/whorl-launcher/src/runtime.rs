//! `runtime.json`：磁盘上的运行态记录（Go `runtime.go`）。
//!
//! 记录/文件的序列化形状与读改写，外加跨进程排它锁（`whorl-proc::FileLock`）。
//! 锁顺序固定：先进程内互斥，再锁 `runtime.json.lock`，避免同进程重复加锁死等。

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::{FILE_RUNTIME, LauncherError};

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_empty_s(s: &str) -> bool {
    s.is_empty()
}

/// 一个实例的运行态（Go `RuntimeRecord`）。
///
/// `injection_lost` 是"内核还活着、但注入链已断"的标记；`injection_mode` 是这条记录
/// 启动时的自检结论（extension / fallback），落盘后 serve 重启也能补上。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeRecord {
    /// 窗口 id。
    #[serde(default, rename = "windowId")]
    pub window_id: String,
    /// 内核进程 pid。
    #[serde(default)]
    pub pid: i64,
    /// CDP 端口。
    #[serde(default)]
    pub port: i64,
    /// 内核版本。
    #[serde(default)]
    pub version: String,
    /// 数据目录。
    #[serde(default, rename = "userDataDir")]
    pub user_data_dir: String,
    /// 内核日志路径。
    #[serde(default, rename = "logPath")]
    pub log_path: String,
    /// 是否无头。
    #[serde(default)]
    pub headless: bool,
    /// 启动时刻（unix 毫秒）。
    #[serde(default, rename = "startedAt")]
    pub started_at: i64,
    /// 内核 argv。
    #[serde(default)]
    pub args: Vec<String>,
    /// 内核活着但注入链已断。
    #[serde(default, rename = "injectionLost", skip_serializing_if = "is_false")]
    pub injection_lost: bool,
    /// 启动时的自检结论（extension / fallback）。
    #[serde(default, rename = "injectionMode", skip_serializing_if = "is_empty_s")]
    pub injection_mode: String,
}

/// `runtime.json` 的结构：窗口 id → 记录（Go `runtimeFile`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeFile {
    /// 窗口 id → 运行态。
    #[serde(default)]
    pub sessions: BTreeMap<String, RuntimeRecord>,
}

/// 进程内互斥（Go `runtimeMu`）。
static RUNTIME_MU: Mutex<()> = Mutex::new(());

fn lock_inproc() -> std::sync::MutexGuard<'static, ()> {
    RUNTIME_MU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 持锁执行：先进程内互斥，再跨进程文件锁（Go `runtimeLock`）。
fn with_runtime_lock<T>(
    home: &str,
    f: impl FnOnce() -> Result<T, LauncherError>,
) -> Result<T, LauncherError> {
    let _g = lock_inproc();
    let lock_path = runtime_lock_path(home);
    let file_lock = crate::deps::proc_::FileLock::acquire(&lock_path)
        .map_err(|e| LauncherError::Other(format!("runtime 锁 {} 失败: {e}", lock_path)))?;
    let out = f();
    drop(file_lock);
    out
}

/// `runtime.json` 的路径：`<home>/runtime.json`（Go `runtimePath`）。
#[must_use]
pub fn runtime_path(home: &str) -> String {
    crate::paths::join(&[home, FILE_RUNTIME])
}

/// 跨进程锁文件路径：`runtime.json.lock`（Go `runtimeLockPath`）。
#[must_use]
pub fn runtime_lock_path(home: &str) -> String {
    format!("{}.lock", runtime_path(home))
}

/// 读 runtime.json（Go `readRuntime`）：缺失或坏文件都回落到空表。
#[must_use]
pub fn read_runtime(home: &str) -> RuntimeFile {
    read_runtime_checked(home).unwrap_or_default()
}

// 读改写时只有文件不存在才能从空表开始，否则会覆盖其他窗口的记录。
fn read_runtime_checked(home: &str) -> Result<RuntimeFile, LauncherError> {
    let path = std::path::PathBuf::from(runtime_path(home));
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RuntimeFile::default()),
        Err(e) => return Err(io_err("读 runtime.json", &path, e)),
    };
    serde_json::from_slice(&bytes).map_err(|source| LauncherError::Json {
        op: "解析 runtime.json",
        path,
        source,
    })
}

fn io_err(op: &'static str, path: &std::path::Path, source: std::io::Error) -> LauncherError {
    LauncherError::Io {
        op,
        path: path.to_path_buf(),
        source,
    }
}

/// 把 `rf` 原子写回 runtime.json（Go `writeRuntime`）。调用方必须已持有进程内互斥。
///
/// tmp 用随机后缀（`runtime.json.tmp-<随机十六进制>`）：pid+seq 在 pid 复用、磁盘上又残留
/// 同名 tmp 时，`create_new` 会直接失败；Go 用的是 `os.CreateTemp` 的随机名。
pub fn write_runtime_guarded(home: &str, rf: &RuntimeFile) -> Result<(), LauncherError> {
    use std::io::Write;
    let home_path = std::path::Path::new(home);
    std::fs::create_dir_all(home_path).map_err(|e| io_err("建数据目录", home_path, e))?;
    let mut bytes = serde_json::to_vec_pretty(rf).map_err(|e| LauncherError::Json {
        op: "编码 runtime.json",
        path: std::path::PathBuf::from(runtime_path(home)),
        source: e,
    })?;
    bytes.push(b'\n');
    let tmp = home_path.join(format!("{FILE_RUNTIME}.tmp-{}", random_tmp_suffix()));
    let write_result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, runtime_path(home))
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err("写 runtime.json", &tmp, e));
    }
    Ok(())
}

/// tmp 文件名的随机后缀。
///
/// `RandomState::new()` 每次都从系统熵源播种（OS CSPRNG，进程内再自增），不需要为此给
/// `whorl-launcher` 加依赖；再掺进进程内序号 / pid / 时钟，保证同进程并发写也不撞名。
fn random_tmp_suffix() -> String {
    use std::hash::{BuildHasher, Hasher};
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    format!("{:016x}", hasher.finish())
}

/// 原子写回 runtime.json（Go `writeRuntime`）。内部先取进程内互斥。
pub fn write_runtime(home: &str, rf: &RuntimeFile) -> Result<(), LauncherError> {
    with_runtime_lock(home, || write_runtime_guarded(home, rf))
}

/// Go `putRuntime`：写入/替换一条记录。返回写回后的完整文件内容。
pub fn put_runtime(home: &str, rec: &RuntimeRecord) -> Result<(), LauncherError> {
    with_runtime_lock(home, || {
        let mut rf = read_runtime_checked(home)?;
        rf.sessions.insert(rec.window_id.clone(), rec.clone());
        write_runtime_guarded(home, &rf)
    })
}

/// Go `removeRuntime`：删掉一个窗口的记录并写回。
pub fn remove_runtime(home: &str, window_id: &str) -> Result<(), LauncherError> {
    with_runtime_lock(home, || {
        let mut rf = read_runtime_checked(home)?;
        rf.sessions.remove(window_id);
        write_runtime_guarded(home, &rf)
    })
}

/// 在同一把跨进程锁里校验实例、更新或删除；迟到的退出通知不能覆盖重开的实例。
fn change_current(
    home: &str,
    id: &str,
    pid: i64,
    started_at: Option<i64>,
    replacement: Option<&RuntimeRecord>,
) -> Result<bool, LauncherError> {
    with_runtime_lock(home, || {
        let mut rf = read_runtime_checked(home)?;
        let Some(current) = rf.sessions.get_mut(id) else {
            return Ok(false);
        };
        if current.pid != pid || started_at.is_some_and(|t| current.started_at != t) {
            return Ok(false);
        }
        if let Some(rec) = replacement {
            current.clone_from(rec);
        } else {
            rf.sessions.remove(id);
        }
        write_runtime_guarded(home, &rf)?;
        Ok(true)
    })
}

pub(crate) fn remove_current(
    home: &str,
    id: &str,
    pid: i64,
    started_at: Option<i64>,
) -> Result<bool, LauncherError> {
    change_current(home, id, pid, started_at, None)
}

pub(crate) fn update_current(home: &str, rec: &RuntimeRecord) -> Result<bool, LauncherError> {
    change_current(
        home,
        &rec.window_id,
        rec.pid,
        Some(rec.started_at),
        Some(rec),
    )
}

/// 在启动、关闭和离线文件操作前检查运行记录。
///
/// # Errors
/// 加锁、读取或解析失败时返回错误，避免误判为窗口已关闭。
pub fn checked_record(home: &str, id: &str) -> Result<Option<RuntimeRecord>, LauncherError> {
    with_runtime_lock(home, || Ok(read_runtime_checked(home)?.sessions.remove(id)))
}

/// Go `getRuntime` / `RecordOf`：取单条记录。
#[must_use]
pub fn get_runtime(home: &str, window_id: &str) -> Option<RuntimeRecord> {
    let _g = lock_inproc();
    if let Ok(lock) = crate::deps::proc_::FileLock::acquire(runtime_lock_path(home)) {
        let rec = read_runtime(home).sessions.remove(window_id);
        drop(lock);
        return rec;
    }
    read_runtime(home).sessions.remove(window_id)
}

/// Go `RecordOf` 的别名（CLI/server 判断"是否真的在跑"用）。
#[must_use]
pub fn record_of(home: &str, window_id: &str) -> Option<RuntimeRecord> {
    get_runtime(home, window_id)
}

/// Go `ListRuntime`：返回所有磁盘上的运行态记录（按 windowId 排序，确定性）。
#[must_use]
pub fn list_runtime(home: &str) -> Vec<RuntimeRecord> {
    let _g = lock_inproc();
    if let Ok(lock) = crate::deps::proc_::FileLock::acquire(runtime_lock_path(home)) {
        let out = read_runtime(home).sessions.into_values().collect();
        drop(lock);
        return out;
    }
    read_runtime(home).sessions.into_values().collect()
}

/// Go `PIDAlive`：pid <= 2 一律视为不存活，其余交给平台探活。
#[must_use]
pub fn pid_alive(pid: i64) -> bool {
    if pid <= 2 {
        return false;
    }
    u32::try_from(pid).is_ok_and(crate::deps::proc_::is_alive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn rec(id: &str, pid: i64) -> RuntimeRecord {
        RuntimeRecord {
            window_id: id.to_string(),
            pid,
            port: 9333,
            version: "150.0.7871.186".to_string(),
            user_data_dir: "/h/profiles/win_a".to_string(),
            log_path: "/h/logs/win_a.log".to_string(),
            headless: true,
            started_at: 1_797_000_000_000,
            args: vec!["--headless=new".to_string()],
            injection_lost: false,
            injection_mode: String::new(),
        }
    }

    #[test]
    fn json_field_names_match_go_tags() {
        let v = serde_json::to_value(rec("win_a", 42)).unwrap();
        for key in [
            "windowId",
            "pid",
            "port",
            "version",
            "userDataDir",
            "logPath",
            "headless",
            "startedAt",
            "args",
        ] {
            assert!(v.get(key).is_some(), "缺 json 键 {key}: {v}");
        }
        assert!(
            v.get("injectionLost").is_none(),
            "omitempty 字段为 false 时不输出"
        );
        assert!(
            v.get("injectionMode").is_none(),
            "omitempty 字段为空时不输出"
        );
        let mut r = rec("win_a", 42);
        r.injection_lost = true;
        r.injection_mode = "fallback".to_string();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["injectionLost"], true);
        assert_eq!(v["injectionMode"], "fallback");
        assert_eq!(v, serde_json::to_value(&r).unwrap());
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_empty() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path().to_str().unwrap();
        assert!(read_runtime(h).sessions.is_empty());
        assert!(list_runtime(h).is_empty());
        assert_eq!(get_runtime(h, "win_a"), None);

        std::fs::write(runtime_path(h), b"{not json").unwrap();
        assert!(read_runtime(h).sessions.is_empty());

        // sessions 为 null 也要回落成空表而非 panic
        std::fs::write(runtime_path(h), br#"{"sessions":null}"#).unwrap();
        assert!(read_runtime(h).sessions.is_empty());
    }

    #[test]
    fn mutations_preserve_invalid_runtime() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path().to_str().unwrap();
        std::fs::write(runtime_path(h), b"{bad").unwrap();
        assert!(checked_record(h, "w").is_err());
        assert!(put_runtime(h, &rec("w", 123)).is_err());
        assert!(remove_runtime(h, "w").is_err());
        assert!(remove_current(h, "w", 123, None).is_err());
        assert_eq!(std::fs::read(runtime_path(h)).unwrap(), b"{bad");
    }

    #[test]
    fn put_get_list_remove_roundtrip() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path().to_str().unwrap();
        put_runtime(h, &rec("win_b", 200)).unwrap();
        put_runtime(h, &rec("win_a", 100)).unwrap();

        assert_eq!(get_runtime(h, "win_a"), Some(rec("win_a", 100)));
        assert_eq!(record_of(h, "win_b"), Some(rec("win_b", 200)));
        assert_eq!(record_of(h, "win_x"), None);
        let listed: Vec<String> = list_runtime(h).into_iter().map(|r| r.window_id).collect();
        assert_eq!(listed, vec!["win_a", "win_b"]);

        // 覆盖写
        put_runtime(h, &rec("win_a", 101)).unwrap();
        assert_eq!(get_runtime(h, "win_a").unwrap().pid, 101);
        assert_eq!(list_runtime(h).len(), 2);

        // 文件形状：{"sessions":{...}}，且没有残留临时文件
        let disk: Value = serde_json::from_slice(&std::fs::read(runtime_path(h)).unwrap()).unwrap();
        assert!(disk["sessions"]["win_a"].is_object());
        assert_eq!(disk["sessions"]["win_b"]["pid"], 200);
        let leftovers: Vec<_> = std::fs::read_dir(home.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件: {leftovers:?}");

        remove_runtime(h, "win_a").unwrap();
        assert_eq!(get_runtime(h, "win_a"), None);
        assert_eq!(list_runtime(h).len(), 1);
        // 删除不存在的窗口不报错
        remove_runtime(h, "win_nope").unwrap();
    }

    #[test]
    fn late_cleanup_and_reattach_cannot_change_a_reopened_window() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_str().unwrap();
        let old = rec("w", 42);
        let mut new = old.clone();
        new.started_at += 1;
        put_runtime(home, &new).unwrap();
        assert!(!remove_current(home, "w", old.pid, Some(old.started_at)).unwrap());
        assert!(!update_current(home, &old).unwrap());
        assert_eq!(get_runtime(home, "w").as_ref(), Some(&new));
        assert!(remove_current(home, "w", new.pid, Some(new.started_at)).unwrap());
        assert!(!update_current(home, &old).unwrap());
        assert!(get_runtime(home, "w").is_none());
    }

    #[test]
    fn pid_alive_rejects_init_pids() {
        assert!(!pid_alive(0));
        assert!(!pid_alive(1));
        assert!(!pid_alive(2));
        assert!(!pid_alive(-1));
    }

    #[test]
    fn runtime_paths_are_under_home() {
        let h = if cfg!(windows) { r"C:\h" } else { "/h" };
        assert_eq!(runtime_path(h), crate::paths::join(&[h, "runtime.json"]));
        assert!(runtime_lock_path(h).ends_with("runtime.json.lock"));
    }
}
