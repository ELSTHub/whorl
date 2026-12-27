//! Windows 原生窗口实现：`EnumWindows` / `GetWindowRect` / `SetWindowPos`。

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOP, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed, LR_LOADFROMFILE, LoadImageW, PostMessageW,
    SMTO_ABORTIFHUNG, SW_RESTORE, SW_SHOW, SW_SHOWMINNOACTIVE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetForegroundWindow, SetWindowPos, ShowWindow,
    WM_CLOSE, WM_SETICON, WS_EX_TOOLWINDOW,
};
use windows::core::PCWSTR;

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
    // 后台子进程（如 serve 拉起的浏览器）默认受 Windows 前台锁限制，SetForegroundWindow
    // 会被系统吞掉导致管理 UI 仍压在顶层。绑定到当前前台窗口线程与目标窗口线程的输入队列后切换。
    let cur_tid = unsafe { GetCurrentThreadId() };
    let fg_hwnd = unsafe { GetForegroundWindow() };
    let fg_tid = if fg_hwnd.0.is_null() {
        0
    } else {
        unsafe { GetWindowThreadProcessId(fg_hwnd, None) }
    };
    let target_tid = unsafe { GetWindowThreadProcessId(hwnd, None) };

    let mut attached = Vec::new();
    for tid in [fg_tid, target_tid] {
        if tid != 0 && tid != cur_tid && !attached.contains(&tid) {
            // SAFETY: tid 来自系统有效顶层窗口线程；本函数返回前逐一解绑。
            if unsafe { AttachThreadInput(cur_tid, tid, true) }.as_bool() {
                attached.push(tid);
            }
        }
    }

    // SAFETY: hwnd 已验证有效，恢复窗口并提升到非置顶 Z 序顶部。
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }

    for tid in attached {
        // SAFETY: 只解绑上面成功绑定过的线程 id。
        unsafe {
            let _ = AttachThreadInput(cur_tid, tid, false);
        }
    }
    Ok(())
}

/// 进程级 HICON 缓存：按 `.ico` 路径只加载一次大/小图标并长期驻留，
/// 防止 `WM_SETICON` 传给外部浏览器窗口的图标句柄被过早释放。
fn cached_icon_handles(ico_path: &Path) -> Result<(isize, isize), String> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (isize, isize)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = ico_path.to_path_buf();
    if let Ok(guard) = cache.lock()
        && let Some(&pair) = guard.get(&key)
    {
        return Ok(pair);
    }

    let wide: Vec<u16> = ico_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // 直接加载 256×256 大图标与 64×64 小图标，避免无 DPI manifest 时 GetSystemMetrics 返回 32px/16px 导致任务栏模糊。
    const BIG_ICON_PX: i32 = 256;
    const SMALL_ICON_PX: i32 = 64;
    // SAFETY: wide 为以 0 结尾的 UTF-16 路径；LR_LOADFROMFILE 从磁盘加载多尺寸 .ico 文件。
    let big = unsafe {
        LoadImageW(
            None,
            PCWSTR(wide.as_ptr()),
            IMAGE_ICON,
            BIG_ICON_PX,
            BIG_ICON_PX,
            LR_LOADFROMFILE,
        )
    }
    .map_err(|e| format!("LoadImageW(big) failed for {}: {e}", ico_path.display()))?;
    // SAFETY: 同上，加载 64×64 清晰小图标；失败时回退复用 big。
    let small = unsafe {
        LoadImageW(
            None,
            PCWSTR(wide.as_ptr()),
            IMAGE_ICON,
            SMALL_ICON_PX,
            SMALL_ICON_PX,
            LR_LOADFROMFILE,
        )
    }
    .unwrap_or(big);

    let pair = (big.0 as isize, small.0 as isize);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, pair);
    }
    Ok(pair)
}

pub(super) fn set_window_icon_from_ico(handle: u64, ico_path: &Path) -> Result<(), String> {
    let hwnd = hwnd_of(handle);
    // SAFETY: 只读句柄有效性。
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("window handle {handle} is no longer valid"));
    }
    let (big, small) = cached_icon_handles(ico_path)?;
    // ICON_SMALL2 = 2（Windows 任务栏/Alt-Tab 备用小图标槽位）
    const ICON_SMALL2: usize = 2;
    let mut res = 0usize;
    // SAFETY: hwnd 已由 IsWindow 校验有效，SendMessageTimeoutW 带 SMTO_ABORTIFHUNG 与 500ms 超时不阻塞。
    unsafe {
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(big),
            SMTO_ABORTIFHUNG,
            500,
            Some(&raw mut res),
        );
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_SMALL as usize),
            LPARAM(small),
            SMTO_ABORTIFHUNG,
            500,
            Some(&raw mut res),
        );
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_SETICON,
            WPARAM(ICON_SMALL2),
            LPARAM(small),
            SMTO_ABORTIFHUNG,
            500,
            Some(&raw mut res),
        );
    }
    Ok(())
}

struct AllTopLevelCtx {
    pids: HashSet<u32>,
    out: Vec<(u64, bool)>,
}

unsafe extern "system" fn enum_all_top_level_proc(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows::core::BOOL {
    // SAFETY: lparam 是调用栈上 AllTopLevelCtx 的指针，仅在 EnumWindows 期间有效。
    let ctx = unsafe { &mut *(lparam.0 as *mut AllTopLevelCtx) };
    // 跳过子对话框与工具浮窗，只针对顶层应用主窗口（包含尚未 ShowWindow 的隐藏主窗）。
    // SAFETY: hwnd 有效。
    if unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
        return windows::core::BOOL(1);
    }
    // SAFETY: hwnd 有效，只读扩展样式。
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if (ex as u32) & WS_EX_TOOLWINDOW.0 != 0 {
        return windows::core::BOOL(1);
    }
    let mut pid: u32 = 0;
    // SAFETY: hwnd 有效，pid 可写。
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if !ctx.pids.contains(&pid) {
        return windows::core::BOOL(1);
    }
    // SAFETY: hwnd 有效，只读可见状态。
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    ctx.out.push((handle_of(hwnd), visible));
    windows::core::BOOL(1)
}

pub(super) fn set_all_top_level_windows_icon_for_pid(
    root_pid: u32,
    ico_path: &Path,
) -> (usize, usize) {
    let mut ctx = AllTopLevelCtx {
        pids: pid_tree(root_pid),
        out: Vec::new(),
    };
    // SAFETY: ctx 在 EnumWindows 返回前一直存活。
    let _ = unsafe {
        EnumWindows(
            Some(enum_all_top_level_proc),
            LPARAM((&raw mut ctx) as isize),
        )
    };
    let mut total = 0usize;
    let mut visible_count = 0usize;
    for (handle, visible) in ctx.out {
        if set_window_icon_from_ico(handle, ico_path).is_ok() {
            total += 1;
            if visible {
                visible_count += 1;
            }
        }
    }
    (total, visible_count)
}

pub(super) fn post_close_windows_for_pid(root_pid: u32) -> usize {
    let Ok(wins) = find_top_level_windows_for_pid(root_pid) else {
        return 0;
    };
    let mut sent = 0usize;
    for win in wins {
        let hwnd = hwnd_of(win.handle);
        // SAFETY: hwnd 来自刚枚举的顶层窗口；PostMessageW 异步投递 WM_CLOSE，不阻塞也不死锁。
        if unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok() {
            sent += 1;
        }
    }
    sent
}

pub(super) fn cursor_monitor_work_area() -> Option<WindowRect> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT::default();
    // SAFETY: pt 为可写 POINT。
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return None;
    }
    // SAFETY: 指针有效。
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: mi 已初始化 cbSize。
    if !unsafe { GetMonitorInfoW(hm, &raw mut mi) }.as_bool() {
        return None;
    }
    let w = &mi.rcWork;
    let width = w.right - w.left;
    let height = w.bottom - w.top;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(WindowRect {
        left: w.left,
        top: w.top,
        width,
        height,
    })
}
