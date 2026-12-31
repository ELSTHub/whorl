//! 锚点窗口定位（七锚点）与窗口尺寸约束（Go `anchor.go`）。
//!
//! 屏幕尺寸取指纹（`fpgen::from_window`），窗口尺寸取 Window 字段，任务栏高度优先用
//! `taskbar_height`、否则用 `screen_height - fp.avail_height` 反推。所有分支不返回负值。

use whorl_fpgen::Fingerprint;
use whorl_model::Window;

/// 窗口尺寸缺省值：`window_width`/`window_height` 为 0 时不能输出 0x0。
#[allow(non_upper_case_globals)]
pub const default_window_width: i64 = 1280;
/// 见 [`default_window_width`]。
#[allow(non_upper_case_globals)]
pub const default_window_height: i64 = 800;

fn has_slack(ww: i64, wh: i64, avail_w: i64, _avail_h: i64, tb: i64, sh: i64) -> bool {
    if ww <= 0 || wh <= 0 {
        return false;
    }
    let max_x = avail_w - ww;
    let max_y = sh - wh - tb;
    let mid_y = (sh - wh) / 2;
    if max_x <= 0 || max_y <= 0 || mid_y <= 0 {
        return false;
    }
    max_y != mid_y
}

/// 返回实际会传给内核的窗口尺寸（已按屏幕可用区约束）。
#[must_use]
pub fn window_size(w: &Window, fp: &Fingerprint) -> (i64, i64) {
    let mut ww = w.window_width;
    let mut wh = w.window_height;
    if ww <= 0 {
        ww = default_window_width;
    }
    if wh <= 0 {
        wh = default_window_height;
    }
    let sw = fp.screen_width;
    let sh = fp.screen_height;
    if sw <= 0 || sh <= 0 {
        return (ww, wh);
    }
    let mut tb = w.taskbar_height;
    if tb <= 0 {
        tb = sh - fp.avail_height;
    }
    if tb < 0 {
        tb = 0;
    }
    if tb > sh {
        tb = sh;
    }
    let avail_w = sw;
    let mut avail_h = sh - tb;
    if avail_h <= 0 {
        avail_h = sh;
    }
    if ww <= avail_w && wh <= avail_h && has_slack(ww, wh, avail_w, avail_h, tb, sh) {
        return (ww, wh);
    }
    const SLACK_RATIO: f64 = 0.92;
    let mut allowed_w = (avail_w as f64 * SLACK_RATIO) as i64;
    let mut allowed_h = (avail_h as f64 * SLACK_RATIO) as i64;
    if allowed_w < 64 {
        allowed_w = avail_w;
    }
    if allowed_h < 64 {
        allowed_h = avail_h;
    }
    let scale_w = allowed_w as f64 / ww as f64;
    let scale_h = allowed_h as f64 / wh as f64;
    let mut scale = if scale_h < scale_w { scale_h } else { scale_w };
    if scale > 1.0 {
        scale = 1.0;
    }
    let mut nw = (ww as f64 * scale) as i64;
    let mut nh = (wh as f64 * scale) as i64;
    nw -= nw % 8;
    nh -= nh % 8;
    if nw < 64 {
        nw = 64;
    }
    if nh < 64 {
        nh = 64;
    }
    if nw > avail_w {
        nw = avail_w;
    }
    if nh > avail_h {
        nh = avail_h;
    }
    let mut i = 0;
    while i < 8 && !has_slack(nw, nh, avail_w, avail_h, tb, sh) {
        if nh - 8 >= 64 {
            nh -= 8;
        } else if nw - 8 >= 64 {
            nw -= 8;
        } else {
            break;
        }
        i += 1;
    }
    tracing::info!(
        target: "kernel",
        window_id = %w.id,
        window = %format!("{ww}x{wh}"),
        screen = %format!("{sw}x{sh}"),
        avail = %format!("{avail_w}x{avail_h}"),
        scaled = %format!("{nw}x{nh}"),
        "window-position: 窗口超出屏幕可用区，已缩放"
    );
    (nw, nh)
}

fn clamp0(v: i64) -> i64 {
    if v < 0 { 0 } else { v }
}

/// 按 `screen_location` 算出窗口左上角坐标；未知/空值回落 TOP_LEFT（与历史契约一致），`CENTER` 为居中。
#[must_use]
pub fn window_position(w: &Window, fp: &Fingerprint) -> (i64, i64) {
    let sw = fp.screen_width;
    let sh = fp.screen_height;
    if sw <= 0 || sh <= 0 {
        tracing::warn!(target: "kernel", window_id = %w.id, screen = %format!("{sw}x{sh}"), "window-position: 屏幕尺寸无效，回落 0,0");
        return (0, 0);
    }
    let (ww, wh) = window_size(w, fp);
    let mut tb = w.taskbar_height;
    if tb <= 0 {
        tb = sh - fp.avail_height;
    }
    if tb < 0 {
        tb = 0;
    }
    if tb > sh {
        tb = sh;
    }
    if ww > sw || wh > sh - tb {
        tracing::warn!(target: "kernel", window_id = %w.id, "window-position: 窗口大于屏幕，该轴 clamp 到 0");
    }
    let max_x = (sw - ww).max(0);
    let max_y = (sh - wh - tb).max(0);
    // 垂直居中按「整屏」算：(SH-WH)/2，不扣任务栏。
    let mid_y = ((sh - wh) / 2).max(0);
    let (x, y) = match w.screen_location.as_str() {
        "TOP_LEFT" => (0, 0),
        "TOP_RIGHT" => (max_x, 0),
        "BOTTOM_LEFT" => (0, max_y),
        "BOTTOM_RIGHT" => (max_x, max_y),
        "LEFT" => (0, mid_y),
        "RIGHT" => (max_x, mid_y),
        "CUSTOM" => (clamp0(w.window_x), clamp0(w.window_y)),
        "CENTER" => ((sw - ww).max(0) / 2, mid_y),
        // 未知/空值按历史契约回落 (0,0)；默认居中由 defaults/validate 写入 "CENTER"。
        _ => (0, 0),
    };
    (clamp0(x), clamp0(y))
}

/// 内核启动参数要用的「屏幕 DIP 尺寸 + DPR」：全部走 `ExpectedFor`。
#[must_use]
pub fn screen_for_launch(w: &Window, fp: &Fingerprint) -> (i64, i64, f64) {
    let exp = whorl_fpgen::expected_for(w);
    screen_for_launch_from_expected(&exp, fp)
}

/// 从已计算好的 `Expected` 与 `Fingerprint` 提取内核启动用屏幕参数，避免重复派生指纹。
#[must_use]
pub fn screen_for_launch_from_expected(
    exp: &whorl_fpgen::Expected,
    fp: &Fingerprint,
) -> (i64, i64, f64) {
    let mut sw = exp.screen_width;
    let mut sh = exp.screen_height;
    let mut dpr = exp.device_pixel_ratio;
    if sw <= 0 || sh <= 0 {
        sw = fp.screen_width;
        sh = fp.screen_height;
    }
    if sw <= 0 || sh <= 0 {
        sw = 1920;
        sh = 1080;
    }
    if dpr <= 0.0 {
        dpr = 1.0;
    }
    (sw, sh, dpr)
}

pub(crate) fn go_round(x: f64) -> i64 {
    // Go math.Round：四舍五入到最近整数，.5 远离零。
    x.round() as i64
}

pub(crate) fn go_format_float(x: f64) -> String {
    // Go strconv.FormatFloat(x, 'f', -1, 64)：最短十进制表示，不用指数。
    let s = format!("{x}");
    if let Some(i) = s.find('e') {
        let mantissa = &s[..i];
        let exp: i32 = s[i + 1..].parse().unwrap_or(0);
        let neg = mantissa.starts_with('-');
        let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
        let frac_len = mantissa
            .find('.')
            .map(|p| mantissa.len() - p - 1)
            .unwrap_or(0) as i32;
        let shift = exp - frac_len;
        let mut out = String::new();
        if neg {
            out.push('-');
        }
        if shift >= 0 {
            out.push_str(&digits);
            for _ in 0..shift {
                out.push('0');
            }
        } else {
            let point = digits.len() as i32 + shift;
            if point > 0 {
                out.push_str(&digits[..point as usize]);
                out.push('.');
                out.push_str(&digits[point as usize..]);
            } else {
                out.push_str("0.");
                for _ in 0..(-point) {
                    out.push('0');
                }
                out.push_str(&digits);
            }
        }
        return out;
    }
    s
}

pub(crate) fn format_pair(a: i64, b: i64) -> String {
    format!("{a},{b}")
}
