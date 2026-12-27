//! 通过 `--remote-debugging-pipe`（子进程管道 fd 3/4）连接浏览器 CDP，不开放 TCP 调试端口。

use std::io;
use std::time::Duration;

use crate::child::{ChildGuard, ChildSpec};
use crate::error::ProcError;

pub struct PipeSpawned {
    pub to_browser: tokio::fs::File,
    pub from_browser: tokio::fs::File,
    pub guard: ChildGuard,
}

pub async fn spawn_pipe_child(
    spec: ChildSpec,
    mut args: Vec<String>,
    grace: Duration,
) -> Result<PipeSpawned, ProcError> {
    args.push("--remote-debugging-pipe".to_string());
    #[cfg(windows)]
    {
        spawn_pipe_windows(spec, args, grace).await
    }
    #[cfg(unix)]
    {
        spawn_pipe_unix(spec, args, grace).await
    }
}

#[cfg(windows)]
fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.push_str(&"\\".repeat(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.push_str(&"\\".repeat(backslashes));
            backslashes = 0;
            out.push(ch);
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
async fn spawn_pipe_windows(
    spec: ChildSpec,
    args: Vec<String>,
    grace: Duration,
) -> Result<PipeSpawned, ProcError> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW,
        UpdateProcThreadAttribute,
    };
    use windows::core::PCWSTR;

    struct RawH(HANDLE);
    impl RawH {
        fn set_non_inherit(&self) -> io::Result<()> {
            // SAFETY: 句柄由 CreatePipe 创建且本结构持有所有权。
            unsafe {
                windows::Win32::Foundation::SetHandleInformation(
                    self.0,
                    windows::Win32::Foundation::HANDLE_FLAG_INHERIT.0,
                    windows::Win32::Foundation::HANDLE_FLAGS(0),
                )
            }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0 as i32))
        }
        fn into_file(self) -> std::fs::File {
            let h = self.0.0 as RawHandle;
            std::mem::forget(self);
            // SAFETY: 所有权从 RawH 转移给 std::fs::File，句柄不再由 RawH Drop 关闭。
            unsafe { std::fs::File::from_raw_handle(h) }
        }
    }
    impl Drop for RawH {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0.0.is_null() {
                // SAFETY: 有效句柄，仅在此处关闭一次。
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn make_pipe() -> io::Result<(RawH, RawH)> {
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: true.into(),
        };
        let mut r = HANDLE::default();
        let mut w = HANDLE::default();
        // SAFETY: sa 有效，r/w 为可写输出。
        unsafe {
            CreatePipe(&mut r, &mut w, Some(&mut sa), 0)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0 as i32))?;
        }
        Ok((RawH(r), RawH(w)))
    }

    fn handle_ptr(h: HANDLE) -> usize {
        h.0 as usize
    }

    let open_log = |p: &Option<std::path::PathBuf>| -> io::Result<std::fs::File> {
        match p {
            Some(path) => std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(path),
            None => {
                let mut sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: std::ptr::null_mut(),
                    bInheritHandle: true.into(),
                };
                let name: Vec<u16> = "NUL".encode_utf16().chain(std::iter::once(0)).collect();
                // SAFETY: sa 与 name 在调用期间有效。
                let h = unsafe {
                    windows::Win32::Storage::FileSystem::CreateFileW(
                        PCWSTR(name.as_ptr()),
                        0x4000_0000,
                        windows::Win32::Storage::FileSystem::FILE_SHARE_READ
                            | windows::Win32::Storage::FileSystem::FILE_SHARE_WRITE,
                        Some(&mut sa),
                        windows::Win32::Storage::FileSystem::OPEN_EXISTING,
                        windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0 as i32))?;
                // SAFETY: CreateFileW 返回有效句柄，所有权归 File。
                Ok(unsafe {
                    <std::fs::File as std::os::windows::io::FromRawHandle>::from_raw_handle(
                        h.0 as RawHandle,
                    )
                })
            }
        }
    };
    let null_in = {
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: true.into(),
        };
        let name: Vec<u16> = "NUL".encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe {
            windows::Win32::Storage::FileSystem::CreateFileW(
                PCWSTR(name.as_ptr()),
                0x8000_0000,
                windows::Win32::Storage::FileSystem::FILE_SHARE_READ
                    | windows::Win32::Storage::FileSystem::FILE_SHARE_WRITE,
                Some(&mut sa),
                windows::Win32::Storage::FileSystem::OPEN_EXISTING,
                windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|e| ProcError::Spawn(format!("打开 NUL 失败: {e}")))?;
        // SAFETY: CreateFileW 返回有效句柄。
        unsafe {
            <std::fs::File as std::os::windows::io::FromRawHandle>::from_raw_handle(
                h.0 as RawHandle,
            )
        }
    };
    let out_file =
        open_log(&spec.stdout).map_err(|e| ProcError::Spawn(format!("打开内核日志失败: {e}")))?;
    let err_file = if spec.stderr == spec.stdout {
        out_file
            .try_clone()
            .map_err(|e| ProcError::Spawn(format!("克隆日志句柄失败: {e}")))?
    } else {
        open_log(&spec.stderr)
            .map_err(|e| ProcError::Spawn(format!("打开内核错误日志失败: {e}")))?
    };

    // stdin 重定向到 NUL（不能是控制台句柄，否则 GUI 内核异常弹窗风险），
    // stdout/stderr 落日志文件；fd 3/4 留给 CDP 管道，避免管道写满无人读导致内核阻塞。
    let (cdp_in_r, cdp_in_w) =
        make_pipe().map_err(|e| ProcError::Spawn(format!("创建 CDP 输入管道失败: {e}")))?;
    let (cdp_out_r, cdp_out_w) =
        make_pipe().map_err(|e| ProcError::Spawn(format!("创建 CDP 输出管道失败: {e}")))?;

    for h in [&cdp_in_w, &cdp_out_r] {
        h.set_non_inherit()
            .map_err(|e| ProcError::Spawn(format!("设置句柄非继承失败: {e}")))?;
    }

    // CRT 通过 STARTUPINFO.lpReserved2 读取继承的 fd 表：
    // 前 4 字节 int 数量，接着每个 fd 1 字节 flag（0x01=FOPEN），再接着 fd 个 HANDLE。
    let nfd: usize = 5;
    let mut reserved2 = vec![0u8; 4 + nfd + nfd * std::mem::size_of::<usize>()];
    reserved2[..4].copy_from_slice(&(nfd as i32).to_ne_bytes());
    reserved2[4..4 + nfd].fill(0x01);
    let child_handles = [
        HANDLE(null_in.as_raw_handle() as *mut _),
        HANDLE(out_file.as_raw_handle() as *mut _),
        HANDLE(err_file.as_raw_handle() as *mut _),
        cdp_in_r.0,
        cdp_out_w.0,
    ];
    for (i, h) in child_handles.iter().enumerate() {
        let off = 4 + nfd + i * std::mem::size_of::<usize>();
        reserved2[off..off + std::mem::size_of::<usize>()]
            .copy_from_slice(&handle_ptr(*h).to_ne_bytes());
    }

    let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = windows::Win32::System::Threading::STARTUPINFOW_FLAGS(0x0000_0100);
    si.StartupInfo.hStdInput = HANDLE(null_in.as_raw_handle() as *mut _);
    si.StartupInfo.hStdOutput = HANDLE(out_file.as_raw_handle() as *mut _);
    si.StartupInfo.hStdError = HANDLE(err_file.as_raw_handle() as *mut _);
    si.StartupInfo.cbReserved2 = reserved2.len() as u16;
    si.StartupInfo.lpReserved2 = reserved2.as_mut_ptr();

    let mut attr_size: usize = 0;
    // SAFETY: 首次传空指针查询所需缓冲区长度。
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut attr_size) };
    let mut attr_buf = vec![0u8; attr_size.max(64)];
    // SAFETY: attr_buf 长度满足系统要求。
    unsafe {
        InitializeProcThreadAttributeList(
            Some(LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr().cast())),
            1,
            None,
            &mut attr_size,
        )
        .map_err(|e| ProcError::Spawn(format!("InitializeProcThreadAttributeList 失败: {e}")))?;
    }
    struct AttrGuard(Vec<u8>);
    impl Drop for AttrGuard {
        fn drop(&mut self) {
            // SAFETY: 与 InitializeProcThreadAttributeList 配对。
            unsafe {
                DeleteProcThreadAttributeList(LPPROC_THREAD_ATTRIBUTE_LIST(
                    self.0.as_mut_ptr().cast(),
                ));
            }
        }
    }
    let attr_ptr = attr_buf.as_mut_ptr();
    let _attr_guard = AttrGuard(attr_buf);
    let handle_list: Vec<usize> = child_handles.iter().map(|h| handle_ptr(*h)).collect();
    // SAFETY: handle_list 与属性列表缓冲区在 CreateProcessW 返回前保持存活。
    unsafe {
        UpdateProcThreadAttribute(
            LPPROC_THREAD_ATTRIBUTE_LIST(attr_ptr.cast()),
            0,
            usize::try_from(PROC_THREAD_ATTRIBUTE_HANDLE_LIST).unwrap_or(0x20002),
            Some(handle_list.as_ptr().cast()),
            handle_list.len() * std::mem::size_of::<usize>(),
            None,
            None,
        )
        .map_err(|e| ProcError::Spawn(format!("UpdateProcThreadAttribute 失败: {e}")))?;
    }

    let mut cmdline_text = quote_windows_arg(&spec.program);
    for a in &args {
        cmdline_text.push(' ');
        cmdline_text.push_str(&quote_windows_arg(a));
    }
    let mut cmdline: Vec<u16> = cmdline_text
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let env_block: Vec<u16> = if spec.env.is_empty() {
        Vec::new()
    } else {
        let mut out: Vec<u16> = Vec::new();
        for kv in &spec.env {
            out.extend(kv.encode_utf16());
            out.push(0);
        }
        out.push(0);
        out
    };

    let cwd_wide: Vec<u16> = spec.cwd.as_ref().map_or_else(Vec::new, |p| {
        p.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });

    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: 所有入参指针在调用期间有效且可写。
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(windows::core::PWSTR(cmdline.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_NO_WINDOW
                | windows::Win32::System::Threading::CREATE_SUSPENDED,
            if env_block.is_empty() {
                None
            } else {
                Some(env_block.as_ptr().cast())
            },
            if cwd_wide.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(cwd_wide.as_ptr())
            },
            &si as *const STARTUPINFOEXW as *const _,
            &mut pi,
        )
        .map_err(|e| ProcError::Spawn(format!("CreateProcessW 失败: {e}")))?;
        ResumeThread(pi.hThread);
        let _ = CloseHandle(pi.hThread);
    }

    // 父进程关闭子端句柄副本，保证浏览器退出时管道读端能收到 EOF。
    drop((null_in, out_file, err_file, cdp_in_r, cdp_out_w));

    let child_pid = pi.dwProcessId;
    // SAFETY: pi.hProcess 由 CreateProcessW 创建，ChildGuard 不需要该句柄，直接关闭。
    unsafe {
        let _ = CloseHandle(pi.hProcess);
    }

    let guard = ChildGuard::from_external_pid(child_pid, spec.detach, grace);
    Ok(PipeSpawned {
        to_browser: tokio::fs::File::from_std(cdp_in_w.into_file()),
        from_browser: tokio::fs::File::from_std(cdp_out_r.into_file()),
        guard,
    })
}

#[cfg(unix)]
async fn spawn_pipe_unix(
    spec: ChildSpec,
    args: Vec<String>,
    grace: Duration,
) -> Result<PipeSpawned, ProcError> {
    use std::os::unix::io::{FromRawFd, RawFd};
    use std::process::Stdio;
    use tokio::process::Command;
    struct Fd(RawFd);
    impl Drop for Fd {
        fn drop(&mut self) {
            // SAFETY: Fd 独占该文件描述符。
            unsafe { libc::close(self.0) };
        }
    }
    fn pipe_pair() -> io::Result<(Fd, Fd)> {
        let mut fds = [0; 2];
        // SAFETY: fds 指向两个可写 int。
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((Fd(fds[0]), Fd(fds[1])))
    }

    let (cdp_in_r, cdp_in_w) = pipe_pair().map_err(|e| ProcError::Spawn(format!("pipe: {e}")))?;
    let (cdp_out_r, cdp_out_w) = pipe_pair().map_err(|e| ProcError::Spawn(format!("pipe: {e}")))?;

    let to_browser = cdp_in_w.0;
    let from_browser = cdp_out_r.0;
    let log_stdio = |p: &Option<std::path::PathBuf>| -> io::Result<Stdio> {
        match p {
            Some(path) => {
                let f = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(path)?;
                Ok(Stdio::from(f))
            }
            None => Ok(Stdio::null()),
        }
    };
    let mut cmd = Command::new(&spec.program);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(
            log_stdio(&spec.stdout)
                .map_err(|e| ProcError::Spawn(format!("open log stdout: {e}")))?,
        )
        .stderr(
            log_stdio(&spec.stderr)
                .map_err(|e| ProcError::Spawn(format!("open log stderr: {e}")))?,
        );
    let cdp_in_r_fd = cdp_in_r.0;
    let cdp_out_w_fd = cdp_out_w.0;
    if !spec.env.is_empty() {
        cmd.env_clear();
        cmd.envs(spec.env.iter().filter_map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        }));
    }
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    // SAFETY: pre_exec 中只调用 async-signal-safe 的 dup2 / close / setpgid。
    unsafe {
        cmd.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::dup2(cdp_in_r_fd, 3) < 0 || libc::dup2(cdp_out_w_fd, 4) < 0 {
                return Err(io::Error::last_os_error());
            }
            for fd in [cdp_in_r_fd, cdp_out_w_fd] {
                if fd > 4 {
                    libc::close(fd);
                }
            }
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| ProcError::Spawn(e.to_string()))?;
    drop((cdp_in_r, cdp_out_w));
    let pid = child.id().unwrap_or(0);
    drop(child);
    let guard = ChildGuard::from_external_pid(pid, spec.detach, grace);
    std::mem::forget(cdp_in_w);
    std::mem::forget(cdp_out_r);
    // SAFETY: 所有权从 Fd 移交给 std::fs::File。
    let to_file = unsafe { std::fs::File::from_raw_fd(to_browser) };
    let from_file = unsafe { std::fs::File::from_raw_fd(from_browser) };
    Ok(PipeSpawned {
        to_browser: tokio::fs::File::from_std(to_file),
        from_browser: tokio::fs::File::from_std(from_file),
        guard,
    })
}
