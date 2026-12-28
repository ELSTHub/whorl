//! 「禁止切换代理与指纹」锁定守卫的纯模型判定部分（由 `whorl-server::lock_guard` 下沉，供 HTTP API 与 MCP 共用）。
//!
//! 只依赖模型类型，不依赖 HTTP / Store；HTTP 层的 [`crate::lock_guard`] 仍保留完整入口。

use serde_json::{Value, json};

use crate::{NetworkState, Proxy, Window};

/// 代理修改被全局锁拦截时的提示文案。
pub const PROXY_LOCK_MESSAGE: &str =
    "已开启「禁止切换代理与指纹」，代理修改已被禁用（可在设置中关闭，网络出口对齐不受影响）";
/// 指纹修改被全局锁拦截时的提示文案。
pub const FINGERPRINT_LOCK_MESSAGE: &str =
    "已开启「禁止切换代理与指纹」，指纹切换与重置已被禁用（可在设置中关闭，网络出口对齐不受影响）";

fn endpoint_tuple(p: &Proxy) -> (&str, &str, i64, &str, &str, &str) {
    (
        p.protocol.trim(),
        p.host.trim(),
        p.port,
        p.username.trim(),
        p.password.as_str(),
        p.remark.trim(),
    )
}

/// 代理的节点/凭据/备注是否变化；探测回写的时区、延迟、状态不算切换代理。
#[must_use]
pub fn proxy_endpoint_changed(old: &Proxy, new: &Proxy) -> bool {
    endpoint_tuple(old) != endpoint_tuple(new)
}

/// 指纹身份快照：不含时区/语言与窗口尺寸，网络出口对齐与改窗口大小不受影响。
#[must_use]
pub fn fingerprint_snapshot(w: &Window) -> Value {
    json!([
        w.os_type,
        w.os_version,
        w.platform_version,
        w.brand,
        w.brand_version,
        w.user_agent,
        w.device_cpu,
        w.device_memory,
        w.max_touch_points,
        w.touch_device_type,
        w.web_rtc,
        w.web_gl_switch,
        w.web_gl_random_switch,
        w.web_gl_firm,
        w.web_gl_version,
        w.device_gpu_accelerate_switch,
        w.canvas_random_switch,
        w.font_random_switch,
        w.fingerprint_noise,
        w.host_gpu,
        w.allowed_local_fonts,
        w.hide_media_devices,
        w.geolocation_override,
        w.screen_preset,
        w.core_type,
        w.core_version,
        w.seed,
        w.canvas_seed,
        w.cookie_seed,
    ])
}

/// 两个窗口的指纹身份快照是否发生变化。
#[must_use]
pub fn fingerprint_changed(old: &Window, new: &Window) -> bool {
    fingerprint_snapshot(old) != fingerprint_snapshot(new)
}

/// 网络模式或中转节点是否发生变化（系统代理环境变量变化不算连接变更）。
#[must_use]
pub fn network_connection_changed(old: &NetworkState, new: &NetworkState) -> bool {
    old.mode != new.mode || old.relay != new.relay
}
