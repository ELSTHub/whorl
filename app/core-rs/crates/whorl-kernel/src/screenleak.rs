//! 有头模式下 CSS 引擎是否泄漏真实分辨率（Go `screenleak.go`）。

use serde::{Deserialize, Serialize};
use whorl_fpgen::Fingerprint;
use whorl_model::Window;

use crate::anchor::{screen_for_launch, screen_for_launch_from_expected};

/// 「有头模式下 CSS 引擎会不会漏真实分辨率」的判定结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadfulScreenLeak {
    #[serde(rename = "expectedWidth")]
    pub expected_w: i64,
    #[serde(rename = "expectedHeight")]
    pub expected_h: i64,
    #[serde(rename = "devicePixelRatio")]
    pub dpr: f64,
    #[serde(rename = "actualWidth")]
    pub actual_w: i64,
    #[serde(rename = "actualHeight")]
    pub actual_h: i64,
    #[serde(rename = "known")]
    pub known: bool,
    #[serde(rename = "leaks")]
    pub leaks: bool,
}

impl std::fmt::Display for HeadfulScreenLeak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.known {
            return write!(
                f,
                "headful 屏幕一致性未知（display 几何读不到；期望 {}x{} @{}）",
                self.expected_w, self.expected_h, self.dpr
            );
        }
        if self.leaks {
            return write!(
                f,
                "headful CSS 泄漏真实分辨率：期望 {}x{} @{}，display 实际 {}x{} —— CSS @media (device-width:{}px) 会命中；需让 X display 等于 {}x{}",
                self.expected_w,
                self.expected_h,
                self.dpr,
                self.actual_w,
                self.actual_h,
                self.actual_w,
                (self.expected_w as f64 * self.dpr + 0.5) as i64,
                (self.expected_h as f64 * self.dpr + 0.5) as i64
            );
        }
        write!(
            f,
            "headful 屏幕一致：{}x{} @{}（display {}x{}）",
            self.expected_w, self.expected_h, self.dpr, self.actual_w, self.actual_h
        )
    }
}

/// 期望的物理像素尺寸（= DIP × DPR），即 display 应有的几何。
#[must_use]
pub fn expected_physical(w: &Window, fp: &Fingerprint) -> (i64, i64) {
    let (sw, sh, dpr) = screen_for_launch(w, fp);
    physical_pixels(sw, sh, dpr)
}

/// 基于已计算好的 `Expected` 与 `Fingerprint` 计算期望物理像素尺寸，避免重复调用 `expected_for`。
#[must_use]
pub fn expected_physical_from_expected(
    exp: &whorl_fpgen::Expected,
    fp: &Fingerprint,
) -> (i64, i64) {
    let (sw, sh, dpr) = screen_for_launch_from_expected(exp, fp);
    physical_pixels(sw, sh, dpr)
}

fn physical_pixels(sw: i64, sh: i64, dpr: f64) -> (i64, i64) {
    (
        (sw as f64 * dpr + 0.5) as i64,
        (sh as f64 * dpr + 0.5) as i64,
    )
}

/// 判定一次有头启动的 CSS 泄漏风险；actual 为 0 或 known=false 时返回 known=false。
#[must_use]
pub fn evaluate_headful_screen(
    w: &Window,
    fp: &Fingerprint,
    actual_w: i64,
    actual_h: i64,
    known: bool,
) -> HeadfulScreenLeak {
    let (sw, sh, dpr) = screen_for_launch(w, fp);
    let mut leak = HeadfulScreenLeak {
        expected_w: sw,
        expected_h: sh,
        dpr,
        actual_w,
        actual_h,
        known,
        leaks: false,
    };
    if !known || actual_w <= 0 || actual_h <= 0 {
        leak.known = false;
        return leak;
    }
    let (pw, ph) = expected_physical(w, fp);
    leak.leaks = actual_w != pw || actual_h != ph;
    leak
}

/// 从 `xdpyinfo` 输出里取第一处 `dimensions: WxH pixels`。
#[must_use]
pub fn parse_xdpyinfo_dimensions(out: &str) -> Option<(i64, i64)> {
    for line in out.split('\n') {
        let t = line.trim();
        if !t.starts_with("dimensions:") {
            continue;
        }
        let fields: Vec<&str> = t.split_whitespace().collect();
        for f in fields.iter().skip(1) {
            let mut dim = *f;
            if let Some(x) = dim.strip_suffix("pixels") {
                dim = x;
            }
            if let Some(x) = dim.strip_suffix("pixel") {
                dim = x;
            }
            let dim = dim.trim();
            let Some(i) = dim.find(['x', 'X']) else {
                continue;
            };
            if i == 0 || i == dim.len() - 1 {
                continue;
            }
            let (Ok(pw), Ok(ph)) = (dim[..i].parse::<i64>(), dim[i + 1..].parse::<i64>()) else {
                continue;
            };
            if pw > 0 && ph > 0 {
                return Some((pw, ph));
            }
        }
    }
    None
}
