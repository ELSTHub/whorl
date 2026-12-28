//! 进程与平台原语：带 Job Object / 进程组的子进程、端口分配、文件锁、pid 存活探测。
//!
//! Go 参照：`app/core/internal/launcher/` 的 job_*.go / sysproc_*.go / filelock_*.go /
//! extlock*.go / portalloc.go / runtime_proc_unix.go / runtime_windows.go。

#![allow(unsafe_code)]

mod cdp_pipe;
mod child;
mod cmdline;
mod dir_lock;
#[cfg(not(windows))]
mod dir_lock_unix;
#[cfg(windows)]
mod dir_lock_windows;
mod error;
mod filelock;
#[cfg(not(windows))]
mod filelock_unix;
#[cfg(windows)]
mod filelock_windows;
#[cfg(not(windows))]
mod job_other;
#[cfg(windows)]
mod job_windows;
pub mod local_ipc;
mod portalloc;
mod proc_platform;
#[cfg(not(windows))]
mod proc_unix;
#[cfg(windows)]
mod proc_windows;
pub mod window;

#[cfg(not(windows))]
use dir_lock_unix as dir_lock_platform;
#[cfg(windows)]
use dir_lock_windows as dir_lock_platform;
#[cfg(not(windows))]
use filelock_unix as filelock_platform;
#[cfg(windows)]
use filelock_windows as filelock_platform;
#[cfg(windows)]
pub use proc_windows::split_windows_command_line;

pub use cdp_pipe::{PipeSpawned, spawn_pipe_child};
pub use child::{ChildGuard, ChildSpec};
pub use cmdline::{cmdline, cmdline_raw_vec, parse_cmdline};
pub use dir_lock::DirLock;
pub use error::ProcError;
pub use filelock::FileLock;
pub use portalloc::{
    DEFAULT_PORT_SPAN, DEFAULT_START_PORT, DIR_PORTS, MAX_PORT, PortGuard, alloc_port,
    claim_port_file, port_free, port_lock_path, read_port_lock, release_port_file,
};
pub use proc_platform::pid_alive;
pub use proc_platform::port_owner_pid;
pub use proc_platform::process_image_name;
#[cfg(not(windows))]
pub use proc_unix::{host_memory_bytes, host_screen_css_geometry, primary_display_geometry};
#[cfg(windows)]
pub use proc_windows::{host_memory_bytes, host_screen_css_geometry, primary_display_geometry};

/// 宿主机逻辑 CPU 核心数（失败返回 0，表示不限）。
#[must_use]
pub fn host_cpu_cores() -> i64 {
    std::thread::available_parallelism()
        .ok()
        .and_then(|n| i64::try_from(n.get()).ok())
        .unwrap_or(0)
}

/// 对应 Go `PIDAlive(pid int) bool`：pid <= 2 一律不存活。
#[inline]
#[must_use]
pub fn is_alive(pid: u32) -> bool {
    pid_alive(pid)
}

/// 当前进程 pid。
#[inline]
#[must_use]
pub fn current_pid() -> u32 {
    std::process::id()
}
