//! 上游类型与派生函数的唯一别名点（`whorl-model` / `whorl-fpgen` / `whorl-kernel`）。
//!
//! 函数签名里只出现这里的名字；上游 crate 换实现时只改这一处。

pub use whorl_fpgen::{Expected, Fingerprint, GPUAdapterInfo, Voice};
pub use whorl_model::{Proxy, Window};

/// `fpgen.FromWindow`：按窗口的 `(osType, seed)` 重新派生整套指纹。
#[must_use]
pub fn from_window(w: &Window) -> Fingerprint {
    whorl_fpgen::from_window(w)
}

/// `fpgen.ExpectedOf`：窗口显式字段优先，回落 seed 派生值。
#[must_use]
pub fn expected_of(w: &Window, fp: &Fingerprint, tz_offset: i64) -> Expected {
    whorl_fpgen::expected_of(w, fp, tz_offset)
}

/// `fpgen.FontsFor`：完整表或按 seed 抽样（`random=false` 时给全表）。
#[must_use]
pub fn fonts_for(os_type: &str, seed: i64, random: bool) -> Vec<String> {
    whorl_fpgen::fonts_for(os_type, seed, random)
}

/// `fpgen.VoicesFor`：某 OS + locale 下 `getVoices()` 的完整条目。
#[must_use]
pub fn voices_for(os_type: &str, locale: &str) -> Vec<Voice> {
    whorl_fpgen::voices_for(os_type, locale)
}

/// `fpgen.FontFamiliesFor`：去重保序的 CSS font-family 族名。
#[must_use]
pub fn font_families_for(fonts: &[String]) -> Vec<String> {
    whorl_fpgen::font_families_for(fonts)
}

/// `fpgen.WebGPUFormatFor`：`getPreferredCanvasFormat()` 的覆盖值（空串 = 不干预）。
#[must_use]
pub fn web_gpu_format_for(os_type: &str) -> String {
    whorl_fpgen::web_gpu_format_for(os_type)
}

/// `kernel.WindowSize`：实际会传给内核的窗口外框尺寸（已按可用区缩放）。
#[must_use]
pub fn window_size(w: &Window, fp: &Fingerprint) -> (i64, i64) {
    whorl_kernel::window_size(w, fp)
}
