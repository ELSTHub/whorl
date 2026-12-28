//! 「禁止切换代理与指纹」锁定守卫：缺省开启，放行网络出口对齐。

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use whorl_model::{NetworkState, Proxy, Window};

use crate::app::App;
use crate::error::{AppError, codes};

pub const PROXY_LOCK_MESSAGE: &str =
    "已开启「禁止切换代理与指纹」，代理修改已被禁用（可在设置中关闭，网络出口对齐不受影响）";
pub const FINGERPRINT_LOCK_MESSAGE: &str =
    "已开启「禁止切换代理与指纹」，指纹切换与重置已被禁用（可在设置中关闭，网络出口对齐不受影响）";

#[must_use]
pub fn is_locked(app: &App) -> bool {
    app.store.settings().lock_proxy_fingerprint()
}

pub fn locked_response(message: &'static str) -> Response {
    AppError::new(
        StatusCode::CONFLICT,
        codes::PROXY_FINGERPRINT_LOCKED,
        message,
    )
    .into_response()
}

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

#[must_use]
pub fn fingerprint_changed(old: &Window, new: &Window) -> bool {
    fingerprint_snapshot(old) != fingerprint_snapshot(new)
}

/// 窗口补丁是否切换代理或改指纹；返回 Err 即拒绝响应。
pub fn check_window_patch(
    app: &App,
    cur: &Window,
    candidate: &Window,
    in_map: &Map<String, Value>,
) -> Result<(), Response> {
    if !app.store.settings().lock_proxy_fingerprint() {
        return Ok(());
    }
    let allow_proxy_change = in_map
        .get("allowProxyChange")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let allow_fingerprint_noise_change = in_map
        .get("allowFingerprintNoiseChange")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !allow_proxy_change && in_map.contains_key("proxyId") && candidate.proxy_id != cur.proxy_id {
        return Err(locked_response(PROXY_LOCK_MESSAGE));
    }
    // 内核能力（隐藏媒体设备 / 宿主 GPU）前端已做二次确认，全局锁定下始终放开；
    // 开启隐藏媒体设备连带的 fingerprint_noise=false 与 screen_preset=None 同步放行。
    // allowFingerprintNoiseChange=true（前端二次确认后携带）只放行 fingerprint_noise 单字段变化，
    // 不影响其他受锁指纹字段；hide_media_devices 与 fingerprint_noise 的互斥仍由 candidate.validate() 拦截。
    let mut candidate_fp = candidate.clone();
    candidate_fp.host_gpu = cur.host_gpu;
    candidate_fp.hide_media_devices = cur.hide_media_devices;
    if candidate.hide_media_devices && !cur.hide_media_devices {
        if !candidate.fingerprint_noise {
            candidate_fp.fingerprint_noise = cur.fingerprint_noise;
        }
        if candidate.screen_preset.is_none() {
            candidate_fp.screen_preset = cur.screen_preset.clone();
        }
    }
    if allow_fingerprint_noise_change {
        candidate_fp.fingerprint_noise = cur.fingerprint_noise;
    }
    if fingerprint_changed(cur, &candidate_fp) {
        return Err(locked_response(FINGERPRINT_LOCK_MESSAGE));
    }
    Ok(())
}

#[must_use]
pub fn network_connection_changed(old: &NetworkState, new: &NetworkState) -> bool {
    old.mode != new.mode || old.relay != new.relay
}
