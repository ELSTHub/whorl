//! 任务栏 / 菜单栏高度的唯一出口（Go `taskbar.go`）。

use crate::Fingerprint;
use crate::normalize_screen::normalize_screen;
use whorl_model::Window;

/// 窗口没声明任务栏高度时按 OS 取的兜底值：windows 40 / macos 25 / linux 27。
#[must_use]
pub fn taskbar_fallback_for(os_type: &str) -> i64 {
    match os_type {
        "macos" => 25,
        "linux" => 27,
        _ => 40,
    }
}

/// 该 OS 上建议的任务栏高度区间（闭区间）。越出只给 warning，不拒绝。
#[must_use]
pub fn taskbar_range_for(os_type: &str) -> (i64, i64) {
    match os_type {
        "macos" => (20, 30),
        "linux" => (20, 40),
        _ => (30, 60),
    }
}

/// 任务栏高度的唯一计算入口：窗口声明优先，否则 OS 兜底，再按屏幕高度 clamp。
#[must_use]
pub fn taskbar_for(w: &Window, screen_height: i64) -> i64 {
    let mut tb = w.taskbar_height;
    if tb <= 0 {
        tb = taskbar_fallback_for(&w.os_type);
    }
    if tb < 0 {
        tb = 0;
    }
    if screen_height > 0 && tb >= screen_height {
        tb = screen_height - 1;
        if tb < 1 {
            tb = 1;
        }
    }
    tb
}

pub(crate) fn avail_height_for(w: &Window, screen_height: i64) -> i64 {
    if screen_height <= 0 {
        return screen_height;
    }
    let ah = screen_height - taskbar_for(w, screen_height);
    if ah <= 0 { screen_height } else { ah }
}

/// 「这个窗口的屏幕声明」的自洽性检查，只产 warning 不拒绝。
#[must_use]
pub fn screen_warnings(w: &Window, fp: &Fingerprint) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (_, sh, _, _, _) = normalize_screen(
        fp.screen_width,
        fp.screen_height,
        fp.avail_width,
        fp.avail_height,
        fp.device_pixel_ratio,
    );
    let tb = w.taskbar_height;
    if tb < 0 {
        out.push(format!(
            "taskbarHeight={tb} 为负，按 0 处理（回落到 OS 兜底）"
        ));
    }
    if tb >= sh {
        out.push(format!(
            "taskbarHeight({tb}) >= screenHeight({sh})：可用区会塌成 0，实际按 {} 处理",
            sh - 1
        ));
    }
    let effective = taskbar_for(w, sh);
    let (lo, hi) = taskbar_range_for(&w.os_type);
    if effective < lo || effective > hi {
        out.push(format!(
            "{} 的 taskbarHeight={effective} 超出常见区间 {lo}–{hi}（提醒，不拦截）",
            w.os_type
        ));
    }
    out
}
