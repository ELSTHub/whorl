//! Unix 进程原语：探活、进程组终止、/proc 命令行与端口归属。
//! Go 参照：sysproc_unix.go / runtime_proc_unix.go。

use std::fs;
use std::time::{Duration, Instant};

pub(crate) fn process_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // SAFETY: kill(pid, 0) 只做存在性/权限检查，不向目标发送任何信号。
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// 对应 Go `killPID`：先 SIGTERM 进程组与直系，等 grace，再 SIGKILL。
pub(crate) fn kill_pid(pid: u32, grace: Duration) {
    if pid == 0 || pid > i32::MAX as u32 {
        return;
    }
    let p = pid as i32;
    // SAFETY: 同 process_alive；先 ping 一下避免 pid 复用误杀。
    if unsafe { libc::kill(p, 0) } != 0 {
        return;
    }
    // SAFETY: 负 pid = 整个进程组（Setsid / setpgid(0,0) 后 pgid == pid）。
    unsafe {
        let _ = libc::kill(-p, libc::SIGTERM);
        let _ = libc::kill(p, libc::SIGTERM);
    }
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        // SAFETY: 同 process_alive。
        if unsafe { libc::kill(p, 0) } != 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // SAFETY: 同 process_alive；强杀组与直系。
    unsafe {
        let _ = libc::kill(-p, libc::SIGKILL);
        let _ = libc::kill(p, libc::SIGKILL);
    }
}

/// 读 `/proc/<pid>/cmdline` 原始字节（NUL 分隔）。
pub(crate) fn cmdline_raw(pid: u32) -> Option<Vec<u8>> {
    fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// 进程镜像全路径（`/proc/<pid>/exe` 符号链接）。
///
/// unix 侧对应 Windows 的 `QueryFullProcessImageNameW`：镜像名由内核给出，argv[0] 伪造不了
/// （`exec -a` 只能改 argv[0]，改不了 `/proc/<pid>/exe`）。读不到（进程已退出 / 无权限 /
/// 内核线程）→ `None`，调用方按"拿不到镜像名"处理。
pub fn process_image_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let link = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let text = link.to_string_lossy().into_owned();
    (!text.is_empty()).then_some(text)
}

/// 对应 Go `portOwnerPID`：读 /proc/net/tcp* 的监听 socket inode，再反查 /proc/<pid>/fd。
///
/// 可见性必须与 `proc_windows.rs` 的同名实现一致（`pub`）：`proc_platform.rs` 用
/// `pub use imp::port_owner_pid;` 做门面再导出，Unix 侧若是 `pub(crate)` 会触发
/// E0364（"only public within the crate, and cannot be re-exported outside"），
/// 导致整个 Unix 分支编译失败。
pub fn port_owner_pid(port: u16) -> Option<u32> {
    if port == 0 {
        return None;
    }
    let inodes = listening_inodes(port);
    if inodes.is_empty() {
        return None;
    }
    let want: Vec<String> = inodes.iter().map(|i| format!("socket:[{i}]")).collect();
    let entries = fs::read_dir("/proc").ok()?;
    for e in entries.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid <= 2 {
            continue;
        }
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(link) = fs::read_link(fd.path()) else {
                continue;
            };
            let link = link.to_string_lossy();
            if want.iter().any(|w| w == link.as_ref()) {
                return Some(pid);
            }
        }
    }
    None
}

fn listening_inodes(port: u16) -> Vec<String> {
    let mut out = Vec::new();
    for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(content) = fs::read_to_string(f) else {
            continue;
        };
        for line in content.lines().skip(1) {
            let fs: Vec<&str> = line.split_whitespace().collect();
            if fs.len() < 10 {
                continue;
            }
            let Some(i) = fs[1].rfind(':') else {
                continue;
            };
            let Ok(p) = u16::from_str_radix(&fs[1][i + 1..], 16) else {
                continue;
            };
            if p != port || fs[3] != "0A" {
                continue;
            }
            out.push(fs[9].to_string());
        }
    }
    out
}

/// 非 Windows 宿主不通过 GDI 读取主屏几何（Unix 由调用方按 `xdpyinfo` 读取 X display）。
#[must_use]
pub fn primary_display_geometry() -> Option<(i64, i64)> {
    None
}
