//! CDP 端口的分配（不是探测）：进程内预留表 + `<home>/ports/<port>.lock` 跨进程锁 +
//! 绑定探测（127.0.0.1 + [::1]）。Go 参照：portalloc.go。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::error::ProcError;
use crate::proc_platform::{is_addr_in_use_error, pid_alive};

/// Go：`DirPorts = "ports"` — 端口预留文件目录（`<home>/ports/<port>.lock`）。
pub const DIR_PORTS: &str = "ports";
/// Go：`DefaultStartPort = 9300`
pub const DEFAULT_START_PORT: u16 = 9300;
/// Go：`DefaultPortSpan = 100`
pub const DEFAULT_PORT_SPAN: u16 = 100;
/// Go：`MaxPort = 65535`（u16 的最大值）
pub const MAX_PORT: u16 = u16::MAX;

fn alloc_mutex() -> &'static Mutex<()> {
    static M: OnceLock<Mutex<()>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(()))
}

fn reserved() -> &'static Mutex<std::collections::HashMap<u16, String>> {
    static R: OnceLock<Mutex<std::collections::HashMap<u16, String>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Go：`portLockPath(home, port)` — `<home>/ports/<port>.lock`。
#[must_use]
pub fn port_lock_path(home: &str, port: u16) -> PathBuf {
    PathBuf::from(home)
        .join(DIR_PORTS)
        .join(format!("{port}.lock"))
}

/// Go：`readPortLock(path)` — 读锁文件里的 `(pid, windowID)`；读不出来返回 `(0, "")`。
#[must_use]
pub fn read_port_lock(path: &std::path::Path) -> (u32, String) {
    let Ok(bytes) = fs::read(path) else {
        return (0, String::new());
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut fields = text.split_whitespace();
    let Some(first) = fields.next() else {
        return (0, String::new());
    };
    let Ok(pid) = first.parse::<u32>() else {
        return (0, String::new());
    };
    let wid = fields.next().unwrap_or_default().to_string();
    (pid, wid)
}

/// 对应 Go `portFree`：试绑 127.0.0.1:p，再试 [::1]:p（v6 失败只在明确 EADDRINUSE 时判占用）。
#[must_use]
pub fn port_free(p: u16) -> bool {
    if !bind_free_v4(p) {
        return false;
    }
    bind_free_v6(p)
}

fn bind_free_v4(p: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], p));
    match TcpListener::bind(addr) {
        Ok(l) => {
            drop(l);
            true
        }
        Err(_) => false,
    }
}

fn bind_free_v6(p: u16) -> bool {
    let addr = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], p));
    match TcpListener::bind(addr) {
        Ok(l) => {
            drop(l);
            true
        }
        Err(e) => !is_addr_in_use_error(&e),
    }
}

/// 对应 Go `claimPortFile`：用 O_CREATE|O_EXCL 原子占锁文件；已存在时读 pid，
/// 活锁 → PortTaken；死锁（残留）→ 清掉重试一次。
pub fn claim_port_file(home: &str, port: u16, window_id: &str) -> Result<(), ProcError> {
    let path = port_lock_path(home, port);
    for _ in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let _ = writeln!(f, "{} {window_id}", std::process::id());
                let _ = f.flush();
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let (pid, wid) = read_port_lock(&path);
                if pid > 2 && pid_alive(pid) {
                    return Err(ProcError::PortTaken);
                }
                let disp = path.display().to_string();
                tracing::info!(path = %disp, pid, window = %wid,
                    "[port] 清理残留锁 {disp}（pid={pid} 窗口={wid:?} 已不存在）");
                if let Err(rerr) = fs::remove_file(&path)
                    && rerr.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(ProcError::StaleLock {
                        path: path.display().to_string(),
                        detail: rerr.to_string(),
                    });
                }
            }
            Err(e) => {
                return Err(ProcError::PortLock {
                    path: path.display().to_string(),
                    detail: e.to_string(),
                });
            }
        }
    }
    Err(ProcError::PortTaken)
}

/// 对应 Go `releasePortFile`：删锁文件，但只在它确实属于 pid 时删。
/// `pid <= 0`（内部传 0）表示无条件清。
pub fn release_port_file(home: &str, port: u16, pid: u32) {
    if home.is_empty() || port == 0 {
        return;
    }
    let path = port_lock_path(home, port);
    let (got, _) = read_port_lock(&path);
    if got == 0 && pid == 0 {
        let _ = fs::remove_file(&path);
        return;
    }
    if pid > 0 && got != pid {
        return;
    }
    let _ = fs::remove_file(&path);
}

/// 一次端口占用的凭据。Release 幂等；Drop 时自动释放（对应 Go 调用方必须 Release 的约定）。
pub struct PortGuard {
    port: u16,
    home: String,
    window_id: String,
    pid: Mutex<u32>,
    released: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for PortGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortGuard")
            .field("port", &self.port)
            .field("home", &self.home)
            .field("window_id", &self.window_id)
            .field("pid", &self.pid())
            .field(
                "released",
                &self.released.load(std::sync::atomic::Ordering::SeqCst),
            )
            .finish()
    }
}

impl PortGuard {
    /// Go：`(*portClaim).Port()`
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Go：`(*portClaim).SetPID(pid)` — 记录这次占用最终落到哪个内核进程上。
    pub fn set_pid(&self, pid: u32) {
        *lock(&self.pid) = pid;
    }

    /// Go：`(*portClaim).PID()`
    #[must_use]
    pub fn pid(&self) -> u32 {
        *lock(&self.pid)
    }

    /// Go：`(*portClaim).Release()` — 清进程内表 + 删锁文件。可重复调用 / 幂等。
    pub fn release(&self) {
        if self
            .released
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        {
            let mut table = lock(reserved());
            if table.get(&self.port).map(String::as_str) == Some(self.window_id.as_str()) {
                table.remove(&self.port);
            }
        }
        release_port_file(&self.home, self.port, std::process::id());
    }
}

impl Drop for PortGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// 对应 Go `allocPort(home, windowID, start, end)`：分配一个端口并真正占住
/// （进程内预留 + 跨进程锁文件 + 绑定探测）。返回的 guard 由调用方保存；
/// 成功之后 `set_pid` 记录内核 pid，close / 失败时 `release`。
pub fn alloc_port(
    home: &str,
    window_id: &str,
    start: Option<u16>,
    end: Option<u16>,
) -> Result<PortGuard, ProcError> {
    let mut start = start.unwrap_or(0);
    let mut end = end.unwrap_or(0);
    // 起点越界（0 / 负数在 Go 里 / > MaxPort）回落默认；u16 上限即 MaxPort，
    // 所以这里只需判 0（类型上不可能 > MAX_PORT）。
    if start == 0 {
        start = DEFAULT_START_PORT;
    }
    if end == 0 || end < start {
        end = start.saturating_add(DEFAULT_PORT_SPAN - 1);
    }
    if home.is_empty() {
        return Err(ProcError::PortHomeRequired);
    }
    let dir = PathBuf::from(home).join(DIR_PORTS);
    if let Err(e) = fs::create_dir_all(&dir) {
        return Err(ProcError::PortDir {
            detail: e.to_string(),
        });
    }
    let _guard = lock(alloc_mutex());
    for p in start..=end {
        if lock(reserved()).contains_key(&p) {
            continue;
        }
        match claim_port_file(home, p, window_id) {
            Ok(()) => {}
            Err(ProcError::PortTaken) => continue,
            Err(e) => return Err(e),
        }
        if !port_free(p) {
            release_port_file(home, p, std::process::id());
            continue;
        }
        lock(reserved()).insert(p, window_id.to_string());
        return Ok(PortGuard {
            port: p,
            home: home.to_string(),
            window_id: window_id.to_string(),
            pid: Mutex::new(0),
            released: std::sync::atomic::AtomicBool::new(false),
        });
    }
    Err(ProcError::PortsExhausted { start, end })
}
