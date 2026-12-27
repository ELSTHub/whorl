//! Unix 窗口实现：Linux + DISPLAY + xdotool；macOS 及其他 unix 返回空/不支持。

#[cfg(target_os = "linux")]
use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::process::Command;

use super::{OsWindowInfo, WindowRect};

#[cfg(target_os = "linux")]
fn xdotool(args: &[&str]) -> Option<String> {
    let out = Command::new("xdotool").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "linux")]
fn parse_geometry_output(raw: &str) -> Option<WindowRect> {
    let mut x = None;
    let mut y = None;
    let mut w = None;
    let mut h = None;
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let Ok(n) = v.trim().parse::<i32>() else {
            continue;
        };
        match k.trim() {
            "X" => x = Some(n),
            "Y" => y = Some(n),
            "WIDTH" => w = Some(n),
            "HEIGHT" => h = Some(n),
            _ => {}
        }
    }
    Some(WindowRect {
        left: x?,
        top: y?,
        width: w?,
        height: h?,
    })
}

#[cfg(target_os = "linux")]
fn pid_tree(root_pid: u32) -> HashSet<u32> {
    let mut out = HashSet::new();
    out.insert(root_pid);
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for ent in rd.flatten() {
        let Ok(pid) = ent.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(ent.path().join("stat")) else {
            continue;
        };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        let Some(ppid) = rest.get(1).and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        pairs.push((pid, ppid));
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &(pid, ppid) in &pairs {
            if out.contains(&ppid) && out.insert(pid) {
                changed = true;
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn has_display() -> bool {
    std::env::var("DISPLAY").is_ok_and(|d| !d.trim().is_empty())
}

#[cfg(target_os = "linux")]
pub(super) fn find_top_level_windows_for_pid(root_pid: u32) -> Result<Vec<OsWindowInfo>, String> {
    if !has_display() {
        return Ok(Vec::new());
    }
    let mut out: Vec<OsWindowInfo> = Vec::new();
    for pid in pid_tree(root_pid) {
        let pid_s = pid.to_string();
        let Some(list) = xdotool(&["search", "--onlyvisible", "--pid", &pid_s]) else {
            // xdotool 不存在或该 pid 无窗口：静默跳过。
            continue;
        };
        for line in list.lines() {
            let id_s = line.trim();
            let Ok(handle) = id_s.parse::<u64>() else {
                continue;
            };
            let Some(geom) = xdotool(&["getwindowgeometry", "--shell", id_s]) else {
                continue;
            };
            let Some(rect) = parse_geometry_output(&geom) else {
                continue;
            };
            if rect.width <= 0 || rect.height <= 0 {
                continue;
            }
            let title = xdotool(&["getwindowname", id_s]).unwrap_or_default();
            out.push(OsWindowInfo {
                handle,
                pid,
                title: title.trim().to_string(),
                rect,
                minimized: false,
                maximized: false,
            });
        }
    }
    out.sort_by(|a, b| {
        b.rect
            .area()
            .cmp(&a.rect.area())
            .then(a.handle.cmp(&b.handle))
    });
    Ok(out)
}

#[cfg(target_os = "linux")]
pub(super) fn get_window_rect(handle: u64) -> Result<WindowRect, String> {
    if !has_display() {
        return Err("os window arrange unsupported without DISPLAY".to_string());
    }
    let id_s = handle.to_string();
    let geom = xdotool(&["getwindowgeometry", "--shell", &id_s])
        .ok_or_else(|| format!("xdotool getwindowgeometry failed for handle {handle}"))?;
    parse_geometry_output(&geom)
        .ok_or_else(|| format!("cannot parse xdotool geometry for handle {handle}"))
}

#[cfg(target_os = "linux")]
pub(super) fn set_window_bounds(handle: u64, rect: WindowRect) -> Result<WindowRect, String> {
    if !has_display() {
        return Err("os window arrange unsupported without DISPLAY".to_string());
    }
    let id_s = handle.to_string();
    let x = rect.left.to_string();
    let y = rect.top.to_string();
    let w = rect.width.to_string();
    let h = rect.height.to_string();
    xdotool(&["windowsize", &id_s, &w, &h])
        .ok_or_else(|| format!("xdotool windowsize failed for handle {handle}"))?;
    xdotool(&["windowmove", &id_s, &x, &y])
        .ok_or_else(|| format!("xdotool windowmove failed for handle {handle}"))?;
    get_window_rect(handle)
}

#[cfg(not(target_os = "linux"))]
pub(super) fn find_top_level_windows_for_pid(_root_pid: u32) -> Result<Vec<OsWindowInfo>, String> {
    Ok(Vec::new())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn set_window_bounds(_handle: u64, _rect: WindowRect) -> Result<WindowRect, String> {
    Err("os window arrange unsupported on this platform".to_string())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn get_window_rect(_handle: u64) -> Result<WindowRect, String> {
    Err("os window arrange unsupported on this platform".to_string())
}

#[cfg(target_os = "linux")]
pub(super) fn send_window_to_background(handle: u64) -> Result<(), String> {
    if !has_display() {
        return Err("os window focus control unsupported without DISPLAY".to_string());
    }
    let id_s = handle.to_string();
    xdotool(&["windowminimize", &id_s])
        .map(|_| ())
        .ok_or_else(|| format!("xdotool windowminimize failed for handle {handle}"))
}

#[cfg(target_os = "linux")]
pub(super) fn bring_window_to_front(handle: u64) -> Result<(), String> {
    if !has_display() {
        return Err("os window focus control unsupported without DISPLAY".to_string());
    }
    let id_s = handle.to_string();
    xdotool(&["windowactivate", &id_s])
        .map(|_| ())
        .ok_or_else(|| format!("xdotool windowactivate failed for handle {handle}"))
}

#[cfg(not(target_os = "linux"))]
pub(super) fn send_window_to_background(_handle: u64) -> Result<(), String> {
    Err("os window focus control unsupported on this platform".to_string())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn bring_window_to_front(_handle: u64) -> Result<(), String> {
    Err("os window focus control unsupported on this platform".to_string())
}

pub(super) fn set_window_icon_from_ico(
    _handle: u64,
    _ico_path: &std::path::Path,
) -> Result<(), String> {
    Ok(())
}

pub(super) fn set_all_top_level_windows_icon_for_pid(
    _root_pid: u32,
    _ico_path: &std::path::Path,
) -> (usize, usize) {
    (0, 0)
}

pub(super) fn post_close_windows_for_pid(_root_pid: u32) -> usize {
    0
}

pub(super) fn cursor_monitor_work_area() -> Option<WindowRect> {
    crate::primary_display_geometry().map(|(w, h)| WindowRect {
        left: 0,
        top: 0,
        width: w as i32,
        height: h as i32,
    })
}
