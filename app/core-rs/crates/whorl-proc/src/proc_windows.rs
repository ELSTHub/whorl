//! Windows 进程原语：探活、杀进程树、命令行读取、TCP 端口归属。
//! Go 参照：sysproc_windows.go / runtime_windows.go / job_windows.go。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::time::Duration;

use windows::Wdk::System::Threading::{
    NtQueryInformationProcess, PROCESSINFOCLASS, ProcessCommandLineInformation,
};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, NTSTATUS, UNICODE_STRING, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::core::PWSTR;

/// 进程存活探测（Windows 专用实现的一部分）：pid <= 2 的过滤在公开 `is_alive` 做。
pub(crate) fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: OpenProcess 只查询权限；失败（不存在/无权）按不存活处理，与 Go 一致。
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return false;
    };
    // SAFETY: h 是有效进程句柄，WaitForSingleObject(0) 不阻塞。
    let ev = unsafe { WaitForSingleObject(h, 0) };
    // SAFETY: h 由本函数打开，使用后关闭。
    let _ = unsafe { CloseHandle(h) };
    ev == WAIT_TIMEOUT
}

/// 对应 Go `aliveHandle`：用 0 超时等一次。
fn alive_handle(h: HANDLE) -> bool {
    // SAFETY: h 为调用方提供的有效句柄。
    unsafe { WaitForSingleObject(h, 0) == WAIT_TIMEOUT }
}

/// 对应 Go `waitHandleExit`：等进程退出最多 d，返回是否已退出。
fn wait_handle_exit(h: HANDLE, d: Duration) -> bool {
    let mut ms = d.as_millis() as u32;
    if ms == 0 {
        ms = 1;
    }
    // SAFETY: h 为有效句柄。
    let ev = unsafe { WaitForSingleObject(h, ms) };
    ev == WAIT_OBJECT_0
}

/// 对应 Go `taskkillBin`：取系统目录下的 taskkill.exe。
fn taskkill_bin() -> String {
    match std::env::var("SystemRoot") {
        Ok(root) if !root.is_empty() => format!("{root}\\System32\\taskkill.exe"),
        _ => "taskkill".to_string(),
    }
}

/// 对应 Go `killPID`：探活 → CTRL_BREAK → 等 grace → taskkill /T /F → TerminateProcess。
pub(crate) fn kill_pid(pid: u32, grace: Duration) {
    if pid == 0 {
        return;
    }
    // SAFETY: OpenProcess 只取终止所需权限；失败（进程已退出）直接返回，避免 pid 复用误杀。
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) })
    else {
        return;
    };
    if !alive_handle(h) {
        // SAFETY: h 由本函数打开。
        let _ = unsafe { CloseHandle(h) };
        return;
    }
    // 软终止：GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid)，目标是 child.rs 里
    // CREATE_NEW_PROCESS_GROUP 建出来的那个控制台进程组（Go sysproc_windows.go:83 同）。
    // 对 GUI 程序（chrome.exe 是 windows-subsystem，通常不挂控制台）基本无效 —— 失败不算错，
    // 真正的关窗需要 WM_CLOSE 或 CDP Browser.close，不在这一层。
    // SAFETY: pid 非 0 且刚由 OpenProcess + alive_handle 校验过存活；只向该进程组广播控制台事件。
    let _ = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) };
    if !wait_handle_exit(h, grace) {
        let mut cmd = std::process::Command::new(taskkill_bin());
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        {
            use std::os::windows::process::CommandExt as _;
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd.output();
        // SAFETY: h 有效且带 PROCESS_TERMINATE。
        let _ = unsafe { TerminateProcess(h, 1) };
        let _ = wait_handle_exit(h, Duration::from_secs(2));
    }
    // SAFETY: h 由本函数打开。
    let _ = unsafe { CloseHandle(h) };
}

/// 对应 Go `processCommandLine`：NtQueryInformationProcess(ProcessCommandLineInformation=60)。
/// 返回 (完整命令行, 是否成功)。
pub(crate) fn process_command_line(pid: u32) -> (String, bool) {
    if pid == 0 {
        return (String::new(), false);
    }
    // Go 用 PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ。
    let access = windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION
        | windows::Win32::System::Threading::PROCESS_VM_READ;
    // SAFETY: 只查询；失败返回 false。
    let Ok(h) = (unsafe { OpenProcess(access, false, pid) }) else {
        return (String::new(), false);
    };
    let class: PROCESSINFOCLASS = ProcessCommandLineInformation;
    // 第一次调用取所需长度（STATUS_INFO_LENGTH_MISMATCH = 0xC0000004）。
    let mut size: u32 = 4;
    let mut placeholder = [0u8; 4];
    // SAFETY: placeholder 至少 4 字节，size 初值为 4；返回长度写入 size。
    let status1: NTSTATUS = unsafe {
        NtQueryInformationProcess(
            h,
            class,
            placeholder.as_mut_ptr().cast(),
            size,
            &raw mut size,
        )
    };
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC0000004u32 as i32;
    if status1.0 != STATUS_INFO_LENGTH_MISMATCH && status1.0 != 0 {
        // SAFETY: h 由本函数打开。
        let _ = unsafe { CloseHandle(h) };
        return (String::new(), false);
    }
    if size == 0 || size > (1 << 20) {
        // SAFETY: h 由本函数打开。
        let _ = unsafe { CloseHandle(h) };
        return (String::new(), false);
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: buf 长度 == size；返回长度写入 size。
    let status2 = unsafe {
        NtQueryInformationProcess(h, class, buf.as_mut_ptr().cast(), size, &raw mut size)
    };
    // SAFETY: h 由本函数打开。
    let _ = unsafe { CloseHandle(h) };
    if status2.0 != 0 {
        return (String::new(), false);
    }
    // UNICODE_STRING 布局：Length(u16), MaximumLength(u16), Buffer(*mut u16)。
    // NtQueryInformationProcess(ProcessCommandLineInformation) 返回的 UNICODE_STRING
    // 的 Buffer 指向**调用方缓冲区内部**（结构体之后），不是目标进程地址，
    // 因此不需要 ReadProcessMemory，直接切片即可（与 Go 的 us.Buffer 用法一致）。
    if buf.len() < std::mem::size_of::<UNICODE_STRING>() {
        return (String::new(), false);
    }
    // SAFETY: buf 长度不小于 UNICODE_STRING；read_unaligned 不要求对齐。
    let us: UNICODE_STRING = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    if us.Length == 0 || us.Buffer.is_null() {
        return (String::new(), false);
    }
    let n = (us.Length as usize) / 2;
    let buffer_ptr = us.Buffer.0 as *const u16;
    let base = buf.as_ptr() as usize;
    let ptr = buffer_ptr as usize;
    let u16_slice = if ptr >= base && ptr + n * 2 <= base + buf.len() {
        // SAFETY: 已确认 [ptr, ptr+n*2) 落在 buf 内，切片生命周期不超过 buf。
        unsafe { std::slice::from_raw_parts(buffer_ptr, n) }
    } else {
        return (String::new(), false);
    };
    let text = OsString::from_wide(u16_slice).to_string_lossy().to_string();
    (text, true)
}

/// 对应 Go `processImageName`（runtime_windows.go）：`QueryFullProcessImageNameW` 取 pid 的
/// 可执行文件全路径（`PROCESS_NAME_WIN32` 形态，形如 `C:\...\chrome.exe`）。
///
/// 选它而不是已有的 `NtQueryInformationProcess` 路径：这条只要 `PROCESS_QUERY_LIMITED_INFORMATION`
/// （不读目标进程内存、不用 `PROCESS_VM_READ`），对"不是本进程起的"进程成功率更高；
/// 镜像名由内核给出，**argv[0] 伪造不了** —— `pid_is_chrome_for` 的第一道判据就靠它。
/// 进程不存在 / 已退出 / 无权 → `None`。
pub fn process_image_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: OpenProcess 只查询权限；失败（不存在/无权/已退出）返回 None。
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return None;
    };
    let name = query_full_process_image_name(h);
    // SAFETY: h 由本函数打开，用完即关（与 process_command_line 同一模式）。
    let _ = unsafe { CloseHandle(h) };
    name
}

/// `QueryFullProcessImageNameW(PROCESS_NAME_WIN32)` 本体（句柄由调用方持有）。
///
/// 先给 1024 个 UTF-16 码元（Go 同）；缓冲区不够（ERROR_INSUFFICIENT_BUFFER）时系统会把
/// 所需长度写回 `size`，按它重试一次。
fn query_full_process_image_name(h: HANDLE) -> Option<String> {
    // HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER = 122)；u32 字面量转 i32 用 cast_signed
    // （写负数字面量可读性差，`as i32` 会再触发 clippy::cast_possible_wrap）。
    const ERROR_INSUFFICIENT_BUFFER: i32 = 0x8007_007Au32.cast_signed();
    let mut cap: u32 = 1024;
    for _ in 0..2 {
        let mut buf = vec![0u16; cap as usize];
        let mut size = cap;
        // SAFETY: buf 有 size 个 u16 可写，PWSTR 指向其首元素；size 是可写的 u32；h 为有效句柄。
        let r = unsafe {
            QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &raw mut size,
            )
        };
        match r {
            Ok(()) => {
                let n = (size as usize).min(buf.len());
                let slice = &buf[..n];
                let end = slice.iter().position(|c| *c == 0).unwrap_or(n);
                let text = OsString::from_wide(&slice[..end])
                    .to_string_lossy()
                    .into_owned();
                return (!text.is_empty()).then_some(text);
            }
            Err(e) if e.code().0 == ERROR_INSUFFICIENT_BUFFER && size > cap && size <= 32768 => {
                cap = size + 1;
            }
            Err(_) => return None,
        }
    }
    None
}

/// 对应 Go `splitWindowsCommandLine`：按 Windows 命令行规则切分参数（引号与反斜杠转义）。
///
/// 逐字节保真（Go 用 `cur.WriteByte(c)`）：分隔符 `"` / `\` / 空格 / TAB 都是 ASCII，
/// 不可能落在 UTF-8 多字节序列中间，所以按字节切完的每一段仍是合法 UTF-8，
/// `from_utf8_lossy` 不会替换任何字符 —— `--user-data-dir=C:\Users\张三\p` 原样返回。
pub fn split_windows_command_line(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut in_quote = false;
    let mut has_token = false;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_quote = !in_quote;
            has_token = true;
        } else if c == b'\\' && i + 1 < bytes.len() {
            if in_quote && bytes[i + 1] == b'"' {
                cur.push(b'"');
                i += 1;
            } else {
                cur.push(c);
            }
            has_token = true;
        } else if (c == b' ' || c == b'\t') && !in_quote {
            if has_token {
                args.push(take_token(&mut cur));
                has_token = false;
            }
        } else {
            cur.push(c);
            has_token = true;
        }
        i += 1;
    }
    if has_token {
        args.push(take_token(&mut cur));
    }
    args
}

fn take_token(cur: &mut Vec<u8>) -> String {
    String::from_utf8_lossy(&std::mem::take(cur)).into_owned()
}

/// 对应 Go `portOwnerPID`：TCP_TABLE_OWNER_PID_LISTENER，先 IPv4 再 IPv6。
pub fn port_owner_pid(port: u16) -> Option<u32> {
    if port == 0 {
        return None;
    }
    if let Some(pid) = owner_pid_for_family(port, 2)
        && pid != 0
    {
        return Some(pid);
    }
    owner_pid_for_family(port, 23).filter(|p| *p != 0)
}

fn ntohs_low16(p: u32) -> u16 {
    (((p & 0xff) as u16) << 8) | (((p >> 8) & 0xff) as u16)
}

/// 对应 Go `cmdlineRaw(pid)` 的 Windows 版：取命令行 → splitWindowsCommandLine →
/// NUL 连接后加尾部 NUL，返回与 Unix `/proc/<pid>/cmdline` 同形态的字节。
pub(crate) fn cmdline_raw(pid: u32) -> Option<Vec<u8>> {
    let (line, ok) = process_command_line(pid);
    if !ok {
        return None;
    }
    let args = split_windows_command_line(&line);
    if args.is_empty() {
        return Some(Vec::new());
    }
    let mut out = args.join("\0").into_bytes();
    out.push(0);
    Some(out)
}

/// family: 2 = AF_INET, 23 = AF_INET6。
fn owner_pid_for_family(port: u16, family: u32) -> Option<u32> {
    let mut size: u32 = 0;
    // SAFETY: 第一次调用传空表只为取所需大小；size 可写。
    let _ = unsafe {
        GetExtendedTcpTable(
            None,
            &raw mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: buf 至少有 size 字节；第二次调用写入表。
    let r = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &raw mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if r != 0 || buf.len() < 4 {
        return None;
    }
    let num = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let base = buf.as_ptr();
    if family == 2 {
        let row_size = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
        for i in 0..num as usize {
            let off = 4 + row_size * i;
            if off + row_size > buf.len() {
                break;
            }
            // SAFETY: off 在 buf 内且按结构布局对齐（MIB_TCPROW_OWNER_PID repr(C)，4 字节对齐）。
            let row =
                unsafe { std::ptr::read_unaligned(base.add(off).cast::<MIB_TCPROW_OWNER_PID>()) };
            if ntohs_low16(row.dwLocalPort) != port {
                continue;
            }
            return Some(row.dwOwningPid);
        }
    } else {
        let row_size = std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>();
        for i in 0..num as usize {
            let off = 4 + row_size * i;
            if off + row_size > buf.len() {
                break;
            }
            // SAFETY: 同 IPv4 分支。
            let row =
                unsafe { std::ptr::read_unaligned(base.add(off).cast::<MIB_TCP6ROW_OWNER_PID>()) };
            if ntohs_low16(row.dwLocalPort) != port {
                continue;
            }
            return Some(row.dwOwningPid);
        }
    }
    None
}

/// 读取 Windows 主显示器的物理像素几何（`EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS)`）。
///
/// 与 Go `displaygeom_windows.go` 同口径：返回物理像素 `(width, height)`；
/// 无可用显示设备或 API 返回失败时返回 `None`，调用方按几何未知（`unknown`）处理。
#[must_use]
pub fn primary_display_geometry() -> Option<(i64, i64)> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    use windows::core::PCWSTR;

    let mut dm = DEVMODEW {
        dmSize: u16::try_from(std::mem::size_of::<DEVMODEW>()).ok()?,
        ..Default::default()
    };
    // SAFETY: dm.dmSize 已初始化为 DEVMODEW 结构体字节大小，PCWSTR::null() 查询主显示器。
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &raw mut dm) };
    if !ok.as_bool() || dm.dmPelsWidth == 0 || dm.dmPelsHeight == 0 {
        return None;
    }
    Some((i64::from(dm.dmPelsWidth), i64::from(dm.dmPelsHeight)))
}

/// 读取主显示器的逻辑（CSS 像素）几何与 DPR：`（宽, 高, 可用宽, 可用高, DPR）`。
#[must_use]
pub fn host_screen_css_geometry() -> (i64, i64, i64, i64, f64) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
        SetThreadDpiAwarenessContext,
    };

    // SAFETY: 临时切换当前线程 DPI 感知上下文并立即恢复，避免系统虚拟化分辨率/DPI。
    unsafe {
        let old_ctx = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hmon: HMONITOR = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut dx = 0u32;
        let mut dy = 0u32;
        let dpr = if !hmon.is_invalid()
            && GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &raw mut dx, &raw mut dy).is_ok()
            && dx > 0
        {
            f64::from(dx) / 96.0
        } else {
            1.0
        };
        let out = match primary_display_geometry() {
            Some((pw, ph)) => {
                use windows::Win32::Foundation::RECT;
                use windows::Win32::UI::WindowsAndMessaging::{
                    SPI_GETWORKAREA, SystemParametersInfoW,
                };
                let mut rc = RECT::default();
                let has_wa = SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some((&raw mut rc).cast()),
                    Default::default(),
                )
                .is_ok();
                let sw = (pw as f64 / dpr).round() as i64;
                let sh = (ph as f64 / dpr).round() as i64;
                let aw = if has_wa {
                    ((rc.right - rc.left) as f64 / dpr).round() as i64
                } else {
                    sw
                };
                let ah = if has_wa {
                    ((rc.bottom - rc.top) as f64 / dpr).round() as i64
                } else {
                    sh
                };
                (sw, sh, aw.max(1), ah.clamp(1, sh), dpr)
            }
            None => (1920, 1080, 1920, 1040, dpr),
        };
        SetThreadDpiAwarenessContext(old_ctx);
        out
    }
}

/// 读取宿主机物理内存总字节数（`GlobalMemoryStatusEx`）；失败返回 0。
#[must_use]
pub fn host_memory_bytes() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut ms = MEMORYSTATUSEX {
        dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
        ..Default::default()
    };
    if ms.dwLength == 0 {
        return 0;
    }
    // SAFETY: ms.dwLength 已初始化为 MEMORYSTATUSEX 结构体字节大小，指针有效且独占。
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut ms) };
    if ok.is_ok() { ms.ullTotalPhys } else { 0 }
}
