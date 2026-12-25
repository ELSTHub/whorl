//! 跨平台 OS 原生窗口能力：枚举、读取位置、移动/缩放。
//!
//! Windows 走 `user32` 原生 API（`windows` crate，不启动 PowerShell）；
//! Linux 走 `xdotool`（无 DISPLAY 或无 xdotool 时静默返回空）；其他平台降级为空/不支持。

/// 窗口矩形（屏幕物理像素，左上角为原点）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl WindowRect {
    /// 面积为负时按 0 算，用于主窗口优先排序。
    #[must_use]
    pub fn area(&self) -> i64 {
        i64::from(self.width.max(0)) * i64::from(self.height.max(0))
    }
}

/// 一个可见顶层 OS 窗口的摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsWindowInfo {
    pub handle: u64,
    pub pid: u32,
    pub title: String,
    pub rect: WindowRect,
    pub minimized: bool,
    pub maximized: bool,
}

/// 两阶段不动点传播：从 `root` 出发，沿 `(pid, ppid)` 关系扩展到全部子孙 pid。
///
/// 与快照顺序无关；`ppid == pid` 或互指环路在已访问集合上收敛，不会死循环。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn expand_pid_tree(root: u32, pairs: &[(u32, u32)]) -> std::collections::HashSet<u32> {
    let mut out = std::collections::HashSet::new();
    out.insert(root);
    let mut changed = true;
    while changed {
        changed = false;
        for &(pid, ppid) in pairs {
            if out.contains(&ppid) && out.insert(pid) {
                changed = true;
            }
        }
    }
    out
}

#[cfg(windows)]
#[path = "window_windows.rs"]
mod imp;

#[cfg(not(windows))]
#[path = "window_unix.rs"]
mod imp;

/// 查找属于 `root_pid`（含其子孙进程）的可见顶层窗口，按面积降序排列。
///
/// 无图形环境 / 平台不支持时返回 `Ok(vec![])`。
///
/// # Errors
/// Windows 上 API 调用失败时返回错误文案；Linux 上仅当 xdotool 可执行但输出无法解析时报错。
pub fn find_top_level_windows_for_pid(root_pid: u32) -> Result<Vec<OsWindowInfo>, String> {
    if root_pid == 0 {
        return Ok(Vec::new());
    }
    imp::find_top_level_windows_for_pid(root_pid)
}

/// 设置窗口位置与尺寸，先恢复最小化/最大化，再读回实际矩形。
///
/// # Errors
/// 平台不支持、句柄无效或系统调用失败时返回错误文案。
pub fn set_window_bounds(handle: u64, rect: WindowRect) -> Result<WindowRect, String> {
    if handle == 0 {
        return Err("invalid os window handle 0".to_string());
    }
    imp::set_window_bounds(handle, rect)
}

/// 读取窗口当前位置与尺寸。
///
/// # Errors
/// 平台不支持、句柄无效或系统调用失败时返回错误文案。
pub fn get_window_rect(handle: u64) -> Result<WindowRect, String> {
    if handle == 0 {
        return Err("invalid os window handle 0".to_string());
    }
    imp::get_window_rect(handle)
}

/// 将窗口置到后台且不抢占焦点（无焦点后台化）。
///
/// # Errors
/// 平台不支持、句柄无效或系统调用失败时返回错误文案。
pub fn send_window_to_background(handle: u64) -> Result<(), String> {
    if handle == 0 {
        return Err("invalid os window handle 0".to_string());
    }
    imp::send_window_to_background(handle)
}

/// 将窗口带到前台（HITL 人工接管提示）。
///
/// # Errors
/// 平台不支持、句柄无效或系统调用失败时返回错误文案。
pub fn bring_window_to_front(handle: u64) -> Result<(), String> {
    if handle == 0 {
        return Err("invalid os window handle 0".to_string());
    }
    imp::bring_window_to_front(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_pid_tree_handles_out_of_order_descendants_and_cycles() {
        // 孙进程排在父进程之前（Toolhelp 快照可能出现的顺序）。
        let pairs = [(30, 20), (20, 10), (40, 30), (99, 80)];
        let got = expand_pid_tree(10, &pairs);
        for pid in [10u32, 20, 30, 40] {
            assert!(got.contains(&pid), "missing pid {pid}");
        }
        assert!(!got.contains(&99), "unrelated subtree leaked");
        assert_eq!(got.len(), 4);

        // 自环与互指环路不会死循环。
        let cyclic = [(10, 10), (11, 12), (12, 11), (13, 10)];
        let got = expand_pid_tree(11, &cyclic);
        assert!(got.contains(&11) && got.contains(&12));
        assert!(!got.contains(&10) && !got.contains(&13));
        assert_eq!(got.len(), 2);
        let self_loop = expand_pid_tree(10, &cyclic);
        assert!(self_loop.contains(&10) && self_loop.contains(&13));
        assert!(
            !self_loop.contains(&11),
            "self loop must not leak into other cycle"
        );
    }

    #[test]
    fn pid_zero_returns_empty_without_platform_calls() {
        assert_eq!(find_top_level_windows_for_pid(0).unwrap(), Vec::new());
    }

    #[test]
    fn invalid_handle_is_rejected() {
        let r = WindowRect {
            left: 0,
            top: 0,
            width: 100,
            height: 100,
        };
        assert!(set_window_bounds(0, r).is_err());
        assert!(get_window_rect(0).is_err());
    }

    #[test]
    fn area_clamps_negative_dimensions() {
        let r = WindowRect {
            left: 10,
            top: 20,
            width: -5,
            height: 30,
        };
        assert_eq!(r.area(), 0);
        assert_eq!(
            WindowRect {
                width: 3,
                height: 4,
                ..Default::default()
            }
            .area(),
            12
        );
    }

    #[test]
    fn find_for_current_process_is_safe_and_sorted() {
        let pid = std::process::id();
        let wins = find_top_level_windows_for_pid(pid).expect("find must not fail");
        for pair in wins.windows(2) {
            assert!(
                pair[0].rect.area() >= pair[1].rect.area(),
                "windows not sorted by area descending"
            );
        }
    }

    #[test]
    fn nonexistent_handle_returns_err() {
        let h = u64::MAX - 1;
        assert!(get_window_rect(h).is_err());
        let r = WindowRect {
            left: 1,
            top: 2,
            width: 300,
            height: 200,
        };
        assert!(set_window_bounds(h, r).is_err());
    }
}
