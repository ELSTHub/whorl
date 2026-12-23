//! 平台原语的门面：把 Windows / Unix 两套实现统一成同一组函数。

#[cfg(not(windows))]
pub(crate) use crate::job_other::attach_job as attach_job_platform;
#[cfg(windows)]
pub(crate) use crate::job_windows::attach_job as attach_job_platform;
#[cfg(not(windows))]
pub(crate) use crate::proc_unix as imp;
#[cfg(windows)]
pub(crate) use crate::proc_windows as imp;

pub use imp::port_owner_pid;
pub use imp::process_image_name;
pub(crate) use imp::{cmdline_raw, kill_pid, process_alive};

/// 对应 Go `PIDAlive(pid)`：pid <= 2 一律视为不存活，再走平台探活。
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    if pid <= 2 {
        return false;
    }
    process_alive(pid)
}

/// 对应 Go `isAddrInUse(err)`：按错误消息文本判断（Windows 的 WSAEADDRINUSE 文本
/// 为 "Only one usage of each socket address"，Go 的 strings.Contains 匹配不到它——
/// 这里额外识别错误码，避免把"被占用"误判成"无 IPv6"）。
pub(crate) fn is_addr_in_use_error(e: &std::io::Error) -> bool {
    let msg = e.to_string();
    if msg.contains("address already in use") || msg.contains("bind: address already in use") {
        return true;
    }
    #[cfg(windows)]
    {
        if let Some(code) = e.raw_os_error() {
            // WSAEADDRINUSE = 10048, ERROR_ADDRESS_IN_USE (WSA) 同码；ERROR_SHARING_VIOLATION 未必是端口占用，不列。
            if code == 10048 {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::process_image_name;
    use crate::{ChildGuard, ChildSpec};
    use std::time::Duration;

    /// 一个能活够久的子进程：`(可执行文件全路径, 参数)`。
    fn long_running_program() -> (String, Vec<String>) {
        if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
            (
                format!(r"{root}\System32\cmd.exe"),
                vec![
                    "/c".to_string(),
                    "ping".to_string(),
                    "-n".to_string(),
                    "20".to_string(),
                    "127.0.0.1".to_string(),
                ],
            )
        } else {
            ("/bin/sleep".to_string(), vec!["30".to_string()])
        }
    }

    fn file_name_of(path: &str) -> String {
        std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string()
    }

    /// 起一个真进程，断言 `process_image_name` 拿到的就是它的镜像路径（不是 argv[0]）。
    #[tokio::test]
    async fn process_image_name_returns_the_real_image_path() {
        let (program, args) = long_running_program();
        let guard = ChildGuard::spawn(
            ChildSpec::new(program.clone(), args),
            Duration::from_secs(1),
        )
        .await
        .expect("起子进程");
        let pid = guard.pid().expect("子进程必须有 pid");

        let img = process_image_name(pid).expect("活着的进程必须读得到镜像名");
        let want = file_name_of(&program);
        let got = file_name_of(&img);
        assert!(
            if cfg!(windows) {
                got.eq_ignore_ascii_case(&want)
            } else {
                got == want
            },
            "镜像名不对：起了 {program}，读到 {img}"
        );
        assert!(
            std::path::Path::new(&img).is_file(),
            "镜像路径应真实存在: {img}"
        );

        // 本进程：读到的必须是测试二进制自己。
        let me = process_image_name(std::process::id()).expect("本进程必须读得到镜像名");
        let cur = std::env::current_exe().expect("current_exe");
        assert_eq!(
            file_name_of(&me),
            file_name_of(&cur.to_string_lossy()),
            "本进程镜像名应等于 current_exe: {me}"
        );
        drop(guard);
    }

    /// pid 不存在 → None（不存在的 pid 不能被猜成任何镜像）。
    #[test]
    fn process_image_name_is_none_for_missing_pid() {
        assert_eq!(process_image_name(u32::MAX), None);
        assert_eq!(process_image_name(0), None);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::process_image_name;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess,
    };
    use windows::core::{PCWSTR, PWSTR};

    /// argv[0] 撒谎的活进程：镜像名是 `cmd.exe`，命令行 argv[0] 却是 `chrome.exe`。
    ///
    /// `CreateProcessW` 的 `lpApplicationName` 决定镜像、`lpCommandLine` 决定 argv[0]，
    /// 两者可以不一致 —— 这正是 `pid_is_chrome_for` 第一道判据（镜像名优先）要挡的东西。
    #[test]
    fn process_image_name_ignores_a_lying_argv0() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let exe = format!(r"{root}\System32\cmd.exe");
        let app: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
        let mut cmdline: Vec<u16> = "chrome.exe /c ping -n 20 127.0.0.1"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let si = STARTUPINFOW {
            cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: app / cmdline 都是以 NUL 结尾的 UTF-16 缓冲且在调用期间存活；
        // si.cb 已按结构体大小填好，pi 是可写的 PROCESS_INFORMATION。
        let r = unsafe {
            CreateProcessW(
                PCWSTR(app.as_ptr()),
                Some(PWSTR(cmdline.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                PCWSTR::null(),
                &raw const si,
                &raw mut pi,
            )
        };
        assert!(r.is_ok(), "CreateProcessW 失败: {r:?}");
        let pid = pi.dwProcessId;

        // 进程刚起时读可能落空（cmd 还没把命令行铺开），有界重试而不是 sleep 碰运气。
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut img = process_image_name(pid);
        let mut args = crate::cmdline::cmdline(pid);
        while (img.is_none() || args.is_none()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            img = process_image_name(pid);
            args = crate::cmdline::cmdline(pid);
        }

        // SAFETY: 两个句柄都由本次 CreateProcessW 返回；先终止子进程再关闭。
        unsafe {
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }

        let args = args.expect("读命令行");
        assert_eq!(
            args.first().map(String::as_str),
            Some("chrome.exe"),
            "argv[0] 应是伪造的 chrome.exe: {args:?}"
        );
        let img = img.expect("读镜像名");
        let got = std::path::Path::new(&img)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        assert!(
            got.eq_ignore_ascii_case("cmd.exe"),
            "镜像名必须是 cmd.exe（不能跟 argv[0] 走）: {img}"
        );
    }
}
