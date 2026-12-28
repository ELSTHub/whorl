//! 「禁止切换代理与指纹」锁定守卫：缺省开启，放行网络出口对齐。
//!
//! 纯模型判定（常量、快照、`fingerprint_changed` / `proxy_endpoint_changed` /
//! `network_connection_changed`）由 `whorl_model::lock` 提供并在此重导出，
//! HTTP 层再补上 `App` 状态与 `Response` 构造。

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};
use whorl_model::Window;

pub use whorl_model::lock::{
    FINGERPRINT_LOCK_MESSAGE, PROXY_LOCK_MESSAGE, fingerprint_changed, fingerprint_snapshot,
    network_connection_changed, proxy_endpoint_changed,
};

use crate::app::App;
use crate::error::{AppError, codes};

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
