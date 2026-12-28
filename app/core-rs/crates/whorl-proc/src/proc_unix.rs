//! Unix 进程原语：探活、进程组终止、命令行、进程镜像名与端口归属。
//! Go 参照：sysproc_unix.go / runtime_proc_unix.go。
//!
//! Linux 走 `/proc`（`cmdline` / `exe` / `net/tcp*` + `fd`）；macOS 用 libc 的
//! `sysctl(KERN_PROCARGS2)`、`proc_pidpath` 与 libproc（`proc_listallpids` /
//! `proc_pidinfo` / `proc_pidfdinfo`），两边语义对齐。

use std::time::{Duration, Instant};

#[cfg(not(target_os = "macos"))]
use std::fs;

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

/// 读 `<pid>` 的命令行原始字节（NUL 分隔）。
#[cfg(not(target_os = "macos"))]
pub(crate) fn cmdline_raw(pid: u32) -> Option<Vec<u8>> {
    fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// 读 `<pid>` 的命令行原始字节（NUL 分隔）。
///
/// macOS 用 `sysctl(CTL_KERN, KERN_PROCARGS2, pid)`：返回 `argc`（4 字节原生序）→
/// 可执行路径（NUL 结尾）→ 填充 NUL → `argc` 个 NUL 结尾的 argv 字符串。
/// 这里把 argv 重新拼成与 `/proc/<pid>/cmdline` 相同的 NUL 分隔形态。
#[cfg(target_os = "macos")]
pub(crate) fn cmdline_raw(pid: u32) -> Option<Vec<u8>> {
    let pid_i = libc::c_int::try_from(pid).ok()?;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid_i];
    let mut size: libc::size_t = 0;
    // SAFETY: mib 是有效数组；oldp 为空时 sysctl 只回写所需字节数。
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || size < 8 {
        return None;
    }
    // 内核实际写入可能比首次查询的容量略多，留 16 字节冗余。
    let cap: libc::size_t = size + 16;
    let mut buf = vec![0u8; cap];
    let mut got: libc::size_t = cap;
    // SAFETY: buf 容量为 cap 字节，got 传入的容量与之一致。
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &mut got,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || got < 4 {
        return None;
    }
    let used = got.min(buf.len());
    let argc = u32::from_ne_bytes(buf[0..4].try_into().ok()?);
    if argc == 0 {
        return None;
    }
    // 跳过可执行路径字符串与其后的 NUL 填充，落到 argv[0]。
    let mut pos = 4usize;
    while pos < used && buf[pos] != 0 {
        pos += 1;
    }
    while pos < used && buf[pos] == 0 {
        pos += 1;
    }
    let mut out = Vec::new();
    for _ in 0..argc {
        if pos >= used {
            break;
        }
        let start = pos;
        while pos < used && buf[pos] != 0 {
            pos += 1;
        }
        out.extend_from_slice(&buf[start..pos]);
        out.push(0);
        pos += 1;
    }
    if out.is_empty() { None } else { Some(out) }
}

/// 进程镜像全路径。
///
/// unix 侧对应 Windows 的 `QueryFullProcessImageNameW`：镜像名由内核给出，argv[0] 伪造不了
/// （`exec -a` 只能改 argv[0]，改不了内核记录的镜像路径）。读不到（进程已退出 / 无权限 /
/// 内核线程）→ `None`，调用方按"拿不到镜像名"处理。
///
/// Linux 读 `/proc/<pid>/exe` 符号链接；macOS 调 libproc 的 `proc_pidpath`。
#[cfg(not(target_os = "macos"))]
pub fn process_image_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let link = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let text = link.to_string_lossy().into_owned();
    (!text.is_empty()).then_some(text)
}

/// 进程镜像全路径（macOS：`proc_pidpath`）。
#[cfg(target_os = "macos")]
pub fn process_image_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let pid_i = libc::c_int::try_from(pid).ok()?;
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buf 容量为传入的字节数；成功时返回写入的字节数（不含结尾 NUL）。
    let n = unsafe {
        libc::proc_pidpath(
            pid_i,
            buf.as_mut_ptr().cast(),
            u32::try_from(buf.len()).unwrap_or(u32::MAX),
        )
    };
    if n <= 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&buf[..n as usize])
        .trim_end_matches('\0')
        .to_string();
    (!text.is_empty()).then_some(text)
}

/// 对应 Go `portOwnerPID`：找监听该 TCP 端口的进程 pid。
///
/// Linux：读 `/proc/net/tcp*` 的监听 socket inode，再反查 `/proc/<pid>/fd`。
///
/// 可见性必须与 `proc_windows.rs` 的同名实现一致（`pub`）：`proc_platform.rs` 用
/// `pub use imp::port_owner_pid;` 做门面再导出，Unix 侧若是 `pub(crate)` 会触发
/// E0364（"only public within the crate, and cannot be re-exported outside"），
/// 导致整个 Unix 分支编译失败。
#[cfg(not(target_os = "macos"))]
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

#[cfg(not(target_os = "macos"))]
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

/// macOS 的 `PROC_PIDFDSOCKETINFO`（XNU `bsd/sys/proc_info.h`；libc 未导出）。
#[cfg(target_os = "macos")]
const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
/// `SOCKINFO_TCP`（`socket_info.soi_kind` 的 TCP 分支）。
#[cfg(target_os = "macos")]
const SOCKINFO_TCP: i32 = 2;
/// `TSI_S_LISTEN`（`tcp_sockinfo.tcpsi_state` 的监听态）。
#[cfg(target_os = "macos")]
const TSI_S_LISTEN: i32 = 1;
/// 64 位 Darwin 上 `sizeof(struct socket_fdinfo)` = `proc_fileinfo`(24) + `socket_info`(768)。
/// `socket_info.soi_proto` 联合体取最大成员 `un_sockinfo` = 2*8 + 2*255 对齐到 528。
#[cfg(target_os = "macos")]
const SOCKET_FDINFO_SIZE: usize = 792;
/// `socket_info.soi_kind` 在 `socket_fdinfo` 内的偏移：`proc_fileinfo` 24 + `socket_info` 232。
#[cfg(target_os = "macos")]
const SOCKET_FDINFO_KIND_OFF: usize = 24 + 232;
/// `socket_info.soi_proto`（联合体）在 `socket_fdinfo` 内的偏移：24 + 240。
#[cfg(target_os = "macos")]
const SOCKET_FDINFO_PROTO_OFF: usize = 24 + 240;
/// `tcp_sockinfo.tcpsi_ini` 在联合体起点；`in_sockinfo.insi_lport` 在其内偏移 4。
#[cfg(target_os = "macos")]
const TCP_LPORT_OFF: usize = 4;
/// `tcp_sockinfo.tcpsi_state` 在联合体内的偏移（`in_sockinfo` 80 字节之后）。
#[cfg(target_os = "macos")]
const TCP_STATE_OFF: usize = 80;

/// macOS：libproc 枚举全部 pid，逐个查 fd 的 socket 信息找监听者。
#[cfg(target_os = "macos")]
pub fn port_owner_pid(port: u16) -> Option<u32> {
    if port == 0 {
        return None;
    }
    // SAFETY: 传空缓冲只查询 pid 数量；按返回值分配后再枚举。
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    let mut pids = vec![0i32; usize::try_from(count).ok()? + 16];
    let cap = i32::try_from(pids.len() * std::mem::size_of::<i32>()).ok()?;
    // SAFETY: pids 容量为 cap 字节，返回值是写入的 pid 个数。
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), cap) };
    if got <= 0 {
        return None;
    }
    pids.truncate(usize::try_from(got).ok()?);
    for pid in pids {
        if pid <= 2 {
            continue;
        }
        if mac_pid_listens(pid, port) {
            return u32::try_from(pid).ok();
        }
    }
    None
}

/// macOS：该 pid 是否有一个监听 `port` 的 TCP socket fd。
#[cfg(target_os = "macos")]
fn mac_pid_listens(pid: libc::c_int, port: u16) -> bool {
    use std::mem::size_of;
    // SAFETY: 空缓冲只查询 `PROC_PIDLISTFDS` 所需字节数。
    let need =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if need <= 0 {
        return false;
    }
    let Some(fds_len) = usize::try_from(need)
        .ok()
        .map(|n| n / size_of::<libc::proc_fdinfo>() + 1)
    else {
        return false;
    };
    let mut fds = vec![
        libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        };
        fds_len
    ];
    let Ok(cap) = i32::try_from(fds.len() * size_of::<libc::proc_fdinfo>()) else {
        return false;
    };
    // SAFETY: fds 容量为 cap 字节；返回值为实际写入的字节数。
    let bytes =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), cap) };
    if bytes <= 0 {
        return false;
    }
    let Some(n) = usize::try_from(bytes)
        .ok()
        .map(|b| b / size_of::<libc::proc_fdinfo>())
    else {
        return false;
    };
    let mut buf = [0u8; SOCKET_FDINFO_SIZE];
    for fd in fds.iter().take(n) {
        if fd.proc_fdtype != libc::PROX_FDTYPE_SOCKET as u32 {
            continue;
        }
        // SAFETY: buf 是 SOCKET_FDINFO_SIZE 字节可写缓冲，与内核结构的 sizeof 一致。
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd.proc_fd,
                PROC_PIDFDSOCKETINFO,
                buf.as_mut_ptr().cast(),
                i32::try_from(SOCKET_FDINFO_SIZE).unwrap_or(i32::MAX),
            )
        };
        // 不同 macOS 版本的 socket_fdinfo 尾部可能更短；只要覆盖到 TCP 状态字段即可读。
        let min_len = i32::try_from(SOCKET_FDINFO_PROTO_OFF + TCP_STATE_OFF + 4).unwrap_or(0);
        if got < min_len {
            continue;
        }
        if read_i32(&buf, SOCKET_FDINFO_KIND_OFF) != SOCKINFO_TCP {
            continue;
        }
        let lport = read_i32(&buf, SOCKET_FDINFO_PROTO_OFF + TCP_LPORT_OFF);
        let state = read_i32(&buf, SOCKET_FDINFO_PROTO_OFF + TCP_STATE_OFF);
        // `insi_lport` 是网络字节序（Go 侧同样按 `htons` 解释）。
        let lport_host = u16::from_be((lport & 0xffff) as u16);
        if state == TSI_S_LISTEN && lport_host == port {
            return true;
        }
    }
    false
}

/// 从 `buf[off..off+4]` 按本机字节序读一个 `i32`（越界返回 0）。
#[cfg(target_os = "macos")]
fn read_i32(buf: &[u8], off: usize) -> i32 {
    let Some(bytes) = buf.get(off..off + 4) else {
        return 0;
    };
    let Ok(arr) = <[u8; 4]>::try_from(bytes) else {
        return 0;
    };
    i32::from_ne_bytes(arr)
}

/// 非 Windows 宿主不通过 GDI 读取主屏几何（Unix 由调用方按 `xdpyinfo` 读取 X display）。
#[must_use]
pub fn primary_display_geometry() -> Option<(i64, i64)> {
    None
}

/// Unix 无固定系统级 CSS DPR 查询，使用默认 1920×1080@1 占位。
#[must_use]
pub fn host_screen_css_geometry() -> (i64, i64, i64, i64, f64) {
    (1920, 1080, 1920, 1040, 1.0)
}

/// 解析 Linux `/proc/meminfo` 的 `MemTotal` 行，换算为字节数。
#[cfg(any(not(target_os = "macos"), test))]
fn parse_meminfo_total_bytes(text: &str) -> u64 {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let mut parts = rest.split_whitespace();
            let Some(val) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
                continue;
            };
            let unit = parts.next().unwrap_or("kB");
            let mult = match unit {
                "B" | "b" => 1u64,
                "kB" | "KB" | "KiB" => 1024u64,
                "mB" | "MB" | "MiB" => 1024u64 * 1024,
                "gB" | "GB" | "GiB" => 1024u64 * 1024 * 1024,
                _ => 1024u64,
            };
            return val.saturating_mul(mult);
        }
    }
    0
}

/// 读取宿主机物理内存总字节数（Linux 读 `/proc/meminfo`）；失败返回 0。
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn host_memory_bytes() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .map(|s| parse_meminfo_total_bytes(&s))
        .unwrap_or(0)
}

/// 读取宿主机物理内存总字节数（macOS 调 `sysctl(CTL_HW, HW_MEMSIZE)`）；失败返回 0。
#[cfg(target_os = "macos")]
#[must_use]
pub fn host_memory_bytes() -> u64 {
    let mut mib = [libc::CTL_HW, libc::HW_MEMSIZE];
    let mut mem: u64 = 0;
    let mut len: libc::size_t = std::mem::size_of::<u64>();
    // SAFETY: mib 为有效的 sysctl 键，mem 容量为 size_of::<u64>() 字节，len 与之一致。
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            (&raw mut mem).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r == 0 && len == std::mem::size_of::<u64>() {
        mem
    } else {
        0
    }
}

#[cfg(test)]
mod host_mem_tests {
    use super::parse_meminfo_total_bytes;

    #[test]
    fn parses_linux_memtotal_in_bytes() {
        let sample = "MemTotal:        2021168 kB\nMemFree:          135000 kB\n";
        assert_eq!(parse_meminfo_total_bytes(sample), 2_069_676_032);
        assert_eq!(parse_meminfo_total_bytes("MemFree: 100 kB\n"), 0);
    }
}
