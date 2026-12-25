//! Windows 原生窗口实现：`EnumWindows` / `GetWindowRect` / `SetWindowPos`。

use std::collections::HashSet;
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_BOTTOM,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, SW_RESTORE, SW_SHOWMINNOACTIVE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
    WS_EX_TOOLWINDOW,
};

use super::{OsWindowInfo, WindowRect};

fn hwnd_of(handle: u64) -> HWND {
    HWND(handle as usize as *mut c_void)
}

fn handle_of(hwnd: HWND) -> u64 {
    hwnd.0 as usize as u64
}

/// `root_pid` 及其子孙进程的 pid 集合（Toolhelp 快照）。
fn pid_tree(root_pid: u32) -> HashSet<u32> {
    // SAFETY: 只读进程快照；失败时至少保留 root_pid。
    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => h,
        Err(_) => return super::expand_pid_tree(root_pid, &[]),
    };
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: entry 已初始化 dwSize，snap 是有效句柄。
    let mut ok = unsafe { Process32FirstW(snap, &raw mut entry) }.is_ok();
    while ok {
        pairs.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: 同 Process32FirstW。
        ok = unsafe { Process32NextW(snap, &raw mut entry) }.is_ok();
    }
    // SAFETY: snap 由本函数创建。
    let _ = unsafe { CloseHandle(snap) };
    super::expand_pid_tree(root_pid, &pairs)
}

struct EnumCtx {
    pids: HashSet<u32>,
    out: Vec<OsWindowInfo>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    // SAFETY: lparam 是本函数栈上 EnumCtx 的指针，仅在 EnumWindows 调用期间有效。
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
    collect_window(ctx, hwnd);
    windows::core::BOOL(1)
}

fn collect_window(ctx: &mut EnumCtx, hwnd: HWND) {
    // SAFETY: hwnd 由 EnumWindows 传入，调用期间有效。
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return;
    }
    // 有 owner 的是对话框/弹出层，不是环境主窗口。
    // SAFETY: hwnd 有效；无 owner 时 GetWindow 返回 Err。
    if unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
        return;
    }
    // SAFETY: hwnd 有效，只读扩展样式。
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if (ex as u32) & WS_EX_TOOLWINDOW.0 != 0 {
        return;
    }
    let mut pid: u32 = 0;
    // SAFETY: hwnd 有效，pid 可写。
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if !ctx.pids.contains(&pid) {
        return;
    }
    let Some(rect) = window_rect(hwnd) else {
        return;
    };
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let title = window_title(hwnd);
    // SAFETY: hwnd 有效，只读状态位。
    let minimized = unsafe { IsIconic(hwnd) }.as_bool();
    // SAFETY: hwnd 有效，只读状态位。
    let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
    ctx.out.push(OsWindowInfo {
        handle: handle_of(hwnd),
        pid,
        title,
        rect,
        minimized,
        maximized,
    });
}

fn window_rect(hwnd: HWND) -> Option<WindowRect> {
    let mut r = RECT::default();
    // SAFETY: hwnd 有效，r 可写。
    unsafe { GetWindowRect(hwnd, &raw mut r) }.ok()?;
    Some(WindowRect {
        left: r.left,
        top: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    })
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: hwnd 有效，只读文本长度。
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let cap = usize::try_from(len).unwrap_or(0).saturating_add(1);
    let mut buf = vec![0u16; cap];
    // SAFETY: buf 有 cap 个 u16 可写，hwnd 有效。
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    let n = usize::try_from(n).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

pub(super) fn find_top_level_windows_for_pid(root_pid: u32) -> Result<Vec<OsWindowInfo>, String> {
    let mut ctx = EnumCtx {
        pids: pid_tree(root_pid),
        out: Vec::new(),
    };
    // SAFETY: ctx 在 EnumWindows 返回前一直存活，回调只在本次调用内被调用。
    let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM((&raw mut ctx) as isize)) };
    ctx.out.sort_by(|a, b| {
        b.rect
            .area()
            .cmp(&a.rect.area())
            .then(a.handle.cmp(&b.handle))
    });
    Ok(ctx.out)
}

pub(super) fn get_window_rect(handle: u64) -> Result<WindowRect, String> {
    let hwnd = hwnd_of(handle);
    // SAFETY: 只读句柄有效性。
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("window handle {handle} is no longer valid"));
    }
    window_rect(hwnd).ok_or_else(|| format!("GetWindowRect failed for handle {handle}"))
}

pub(super) fn set_window_bounds(handle: u64, rect: WindowRect) -> Result<WindowRect, String> {
    let hwnd = hwnd_of(handle);
    // SAFETY: 只读句柄有效性。
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("window handle {handle} is no longer valid"));
    }
    // SAFETY: hwnd 有效，只读状态位。
    let iconic = unsafe { IsIconic(hwnd) }.as_bool();
    // SAFETY: hwnd 有效，只读状态位。
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    if iconic || zoomed {
        // SAFETY: hwnd 有效；恢复非最小化/最大化后 SetWindowPos 才能生效。
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    // SAFETY: hwnd 有效，SetWindowPos 参数为合法窗口坐标。
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.width,
            rect.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| format!("SetWindowPos failed for handle {handle}: {e}"))?;
    window_rect(hwnd).ok_or_else(|| format!("GetWindowRect readback failed for handle {handle}"))
}

pub(super) fn send_window_to_background(handle: u64) -> Result<(), String> {
    let hwnd = hwnd_of(handle);
    // SAFETY: 只读句柄有效性。
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("window handle {handle} is no longer valid"));
    }
    // SAFETY: hwnd 已由 IsWindow 校验有效；最小化且不抢占前台焦点。
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWMINNOACTIVE) };
    // SAFETY: hwnd 已由 IsWindow 校验有效；仅调整 Z-order 到底部且不移动、不缩放、不激活。
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| format!("SetWindowPos(HWND_BOTTOM) failed for handle {handle}: {e}"))
}

pub(super) fn bring_window_to_front(handle: u64) -> Result<(), String> {
    let hwnd = hwnd_of(handle);
    // SAFETY: 只读句柄有效性。
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("window handle {handle} is no longer valid"));
    }
    // SAFETY: hwnd 有效，只读最小化状态位。
    if unsafe { IsIconic(hwnd) }.as_bool() {
        // SAFETY: hwnd 有效，恢复最小化窗口以便置前显示。
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    // SAFETY: hwnd 有效，尝试提升到 Z-order 顶部（受系统前台锁限制时 best-effort）。
    let _ = unsafe { BringWindowToTop(hwnd) };
    // SAFETY: hwnd 有效，请求将窗口切为前台。
    let _ = unsafe { SetForegroundWindow(hwnd) };
    Ok(())
}
