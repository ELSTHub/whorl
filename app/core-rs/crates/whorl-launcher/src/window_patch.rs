//! Window 补丁写入与启动字段清单（由 `whorl-server::server` 的 Go `applyPatch` / `launchFieldNames` 下沉，供 HTTP API 与 MCP 共用）。
//!
//! 仅依赖模型 / fpgen / kernel / miniblink，不依赖 HTTP、存储或运行时。

use serde_json::{Map, Value};
use whorl_model::Window;

// ---- applyPatch（server.go:999） ----

fn set_str(in_map: &Map<String, Value>, key: &str, dst: &mut String) {
    if let Some(raw) = in_map.get(key)
        && let Some(v) = json_string(raw)
    {
        *dst = v;
    }
}

fn json_string(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some(String::new()),
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn set_int(in_map: &Map<String, Value>, key: &str, dst: &mut i64) {
    if let Some(raw) = in_map.get(key)
        && let Some(v) = json_int(raw)
    {
        *dst = v;
    }
}

fn json_int(v: &Value) -> Option<i64> {
    match v {
        Value::Null => Some(0),
        Value::Number(n) => n.as_i64(),
        _ => None,
    }
}

fn set_float(in_map: &Map<String, Value>, key: &str, dst: &mut f64) {
    if let Some(raw) = in_map.get(key)
        && let Some(v) = json_float(raw)
    {
        *dst = v;
    }
}

fn json_float(v: &Value) -> Option<f64> {
    match v {
        Value::Null => Some(0.0),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn set_bool(in_map: &Map<String, Value>, key: &str, dst: &mut bool) {
    if let Some(raw) = in_map.get(key)
        && let Some(v) = json_bool(raw)
    {
        *dst = v;
    }
}

fn json_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Null => Some(false),
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

/// Go `uaInputsIn`：报告这次补丁是否触碰了 UA 的输入（brand / brandVersion / osType /
/// platformVersion / osVersion）—— 判据是"字段出现在补丁里"。
fn ua_inputs_in(in_map: &Map<String, Value>) -> (Vec<&'static str>, bool) {
    const KEYS: [&str; 5] = [
        "brand",
        "brandVersion",
        "osType",
        "platformVersion",
        "osVersion",
    ];
    let hit: Vec<&'static str> = KEYS
        .into_iter()
        .filter(|k| in_map.contains_key(*k))
        .collect();
    let any = !hit.is_empty();
    (hit, any)
}

/// Go `applyPatch`：把 JSON 补丁逐字段写进 Window（白名单；id/seq/createdAt 不可改）。
pub fn apply_patch(w: &mut Window, in_map: &Map<String, Value>) {
    set_bool(in_map, "pinned", &mut w.pinned);
    set_str(in_map, "name", &mut w.name);
    set_str(in_map, "groupId", &mut w.group_id);
    set_str(in_map, "remark", &mut w.remark);
    set_str(in_map, "teamId", &mut w.team_id);
    set_str(in_map, "ownerUserId", &mut w.owner_user_id);
    set_str(in_map, "proxyId", &mut w.proxy_id);
    set_str(in_map, "platformId", &mut w.platform_id);
    let explicit_lang_manual = in_map.get("languageManual").and_then(Value::as_bool);
    if let Some(raw) = in_map.get("languageView")
        && let Some(v) = json_string(raw)
    {
        w.language_manual = explicit_lang_manual.unwrap_or(!v.trim().is_empty());
        w.language_view = v;
    }
    if let Some(b) = explicit_lang_manual {
        w.language_manual = b;
    }
    let explicit_tz_manual = in_map.get("timezoneManual").and_then(Value::as_bool);
    if let Some(raw) = in_map.get("timezone")
        && let Some(v) = json_string(raw)
    {
        w.timezone_manual = explicit_tz_manual.unwrap_or(!v.trim().is_empty());
        w.timezone = v;
    }
    if let Some(b) = explicit_tz_manual {
        w.timezone_manual = b;
    }
    if in_map.get("autoTimezoneFromProxy").and_then(Value::as_bool) == Some(true) {
        if explicit_tz_manual != Some(true) {
            w.timezone_manual = false;
        }
        if explicit_lang_manual != Some(true) {
            w.language_manual = false;
        }
    }
    set_str(in_map, "screenLocation", &mut w.screen_location);
    set_str(in_map, "locationAssable", &mut w.location_assable);
    set_str(in_map, "location", &mut w.location);
    set_float(in_map, "longitude", &mut w.longitude);
    set_float(in_map, "latitude", &mut w.latitude);
    if let Some(raw) = in_map.get("pluginId")
        && let Ok(v) = serde_json::from_value::<Option<Vec<String>>>(raw.clone())
    {
        w.plugin_id = v.unwrap_or_default();
    }
    if let Some(raw) = in_map.get("pluginAll")
        && let Some(v) = raw.as_bool()
    {
        w.plugin_all = v;
    }
    set_str(in_map, "startupUrl", &mut w.startup_url);
    set_str(in_map, "linkEngine", &mut w.link_engine);
    set_str(in_map, "searchEngine", &mut w.search_engine);
    set_str(in_map, "osType", &mut w.os_type);
    set_str(in_map, "osVersion", &mut w.os_version);
    // 内核类型与版本联动：MiniBlink 的版本标签是 DLL 文件版本（132.x），与 Chromium 的四个点号
    // 版本（159.0.8154.34）不是一套体系。规则：
    // 1. 显式给了 coreVersion → 尊重用户输入；
    // 2. 没显式给、且 coreType 发生了变化 → 跟随新内核的默认版本（切换内核自动换版本）；
    // 3. 没显式给、coreType 未变、但记录里的版本还是另一套内核的旧默认值 → 纠正为新内核默认版本
    //    （兼容修复前保存的 `coreType=miniblink` + `159.0.8154.34` 记录）；
    // 4. 其余情况保持原版本（不覆盖用户自定义版本）。
    let chrome_core_version = whorl_kernel::default_version();
    let prev_core_type = w.core_type.clone();
    let explicit_core_version = in_map
        .get("coreVersion")
        .and_then(json_string)
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    set_str(in_map, "coreVersion", &mut w.core_version);
    set_str(in_map, "coreType", &mut w.core_type);
    if !explicit_core_version {
        let type_changed = prev_core_type != w.core_type;
        let stale_foreign_default = match w.core_type.as_str() {
            whorl_model::core_type::MINIBLINK => w.core_version == chrome_core_version,
            _ => w.core_version == whorl_miniblink::MINIBLINK_VERSION,
        };
        if type_changed || w.core_version.is_empty() || stale_foreign_default {
            w.core_version = if w.core_type == whorl_model::core_type::MINIBLINK {
                whorl_miniblink::MINIBLINK_VERSION.to_string()
            } else {
                chrome_core_version.to_string()
            };
        }
    }
    if let Some(raw) = in_map.get("userAgent")
        && let Some(v) = json_string(raw)
    {
        if v.trim().is_empty() {
            w.user_agent_manual = false;
            w.user_agent = whorl_fpgen::derive_user_agent(&w.os_type, &w.brand, &w.brand_version);
        } else {
            w.user_agent = v;
            w.user_agent_manual = true;
        }
    }
    set_str(in_map, "webRtc", &mut w.web_rtc);
    set_str(in_map, "webGlFirm", &mut w.web_gl_firm);
    set_str(in_map, "webGlVersion", &mut w.web_gl_version);
    set_str(in_map, "canvasSeed", &mut w.canvas_seed);
    set_str(in_map, "cookieSeed", &mut w.cookie_seed);
    set_str(in_map, "platformVersion", &mut w.platform_version);
    if !in_map.contains_key("platformVersion")
        && (in_map.contains_key("osVersion") || in_map.contains_key("osType"))
    {
        whorl_fpgen::pin_platform_version(w);
    }
    set_str(in_map, "brand", &mut w.brand);
    set_str(in_map, "brandVersion", &mut w.brand_version);
    if ua_inputs_in(in_map).1 && !w.user_agent_manual {
        w.user_agent = whorl_fpgen::derive_user_agent(&w.os_type, &w.brand, &w.brand_version);
    }

    set_int(in_map, "windowWidth", &mut w.window_width);
    set_int(in_map, "windowHeight", &mut w.window_height);
    set_int(in_map, "windowX", &mut w.window_x);
    set_int(in_map, "windowY", &mut w.window_y);
    set_int(in_map, "deviceCpu", &mut w.device_cpu);
    set_int(in_map, "deviceMemory", &mut w.device_memory);
    set_int(in_map, "maxTouchPoints", &mut w.max_touch_points);
    set_str(in_map, "touchDeviceType", &mut w.touch_device_type);
    set_int(in_map, "storageQuota", &mut w.storage_quota);
    set_int(in_map, "taskbarHeight", &mut w.taskbar_height);
    set_int(in_map, "seed", &mut w.seed);
    set_int(in_map, "lastOpenAt", &mut w.last_open_at);
    if let Some(raw) = in_map.get("status")
        && let Some(v) = json_string(raw)
    {
        match v.as_str() {
            "idle" | "stopped" => w.status = whorl_model::status::IDLE.to_string(),
            "error" => w.status = whorl_model::status::ERROR.to_string(),
            _ => {}
        }
    }

    set_bool(in_map, "audioSwitch", &mut w.audio_switch);
    set_bool(in_map, "pictureSwitch", &mut w.picture_switch);
    set_bool(in_map, "videoSwitch", &mut w.video_switch);
    set_bool(
        in_map,
        "startupWorkbenchSwitch",
        &mut w.startup_workbench_switch,
    );
    set_bool(in_map, "bookSyncSwitch", &mut w.book_sync_switch);
    set_bool(in_map, "historySyncSwitch", &mut w.history_sync_switch);
    set_bool(in_map, "labelSyncSwitch", &mut w.label_sync_switch);
    set_bool(in_map, "cookieSyncSwitch", &mut w.cookie_sync_switch);
    set_bool(in_map, "passwordSyncSwitch", &mut w.password_sync_switch);
    set_bool(in_map, "dbSyncSwitch", &mut w.db_sync_switch);
    set_bool(in_map, "storageSyncSwitch", &mut w.storage_sync_switch);
    set_bool(in_map, "sessionSyncSwitch", &mut w.session_sync_switch);
    set_bool(
        in_map,
        "startupCacheCleanSwitch",
        &mut w.startup_cache_clean_switch,
    );
    set_bool(
        in_map,
        "startupCookieCleanSwitch",
        &mut w.startup_cookie_clean_switch,
    );
    set_bool(
        in_map,
        "startupStorageCleanSwitch",
        &mut w.startup_storage_clean_switch,
    );
    set_bool(
        in_map,
        "ipLocationPauseSwitch",
        &mut w.ip_location_pause_switch,
    );
    set_bool(
        in_map,
        "ipChangeNoticeSwitch",
        &mut w.ip_change_notice_switch,
    );
    set_bool(in_map, "webGlSwitch", &mut w.web_gl_switch);
    set_bool(in_map, "webGlRandomSwitch", &mut w.web_gl_random_switch);
    set_bool(
        in_map,
        "deviceGpuAccelerateSwitch",
        &mut w.device_gpu_accelerate_switch,
    );
    set_bool(in_map, "canvasRandomSwitch", &mut w.canvas_random_switch);
    set_bool(in_map, "fontRandomSwitch", &mut w.font_random_switch);
    set_bool(in_map, "fingerprintNoise", &mut w.fingerprint_noise);
    set_bool(in_map, "hostGpu", &mut w.host_gpu);
    if let Some(fonts) = raw_strings(in_map, "allowedLocalFonts") {
        w.allowed_local_fonts = fonts;
    }
    set_bool(in_map, "hideMediaDevices", &mut w.hide_media_devices);
    if (in_map.contains_key("allowedLocalFonts") || in_map.contains_key("hideMediaDevices"))
        && (!w.allowed_local_fonts.is_empty() || w.hide_media_devices)
        && !in_map.contains_key("fingerprintNoise")
    {
        w.fingerprint_noise = false;
    }
    if let Some(value) = in_map.get("geolocationOverride")
        && let Ok(point) = serde_json::from_value::<Option<[f64; 2]>>(value.clone())
    {
        w.geolocation_override = point;
    }
    set_bool(
        in_map,
        "deviceTlsErrorIgnoreSwitch",
        &mut w.device_tls_error_ignore_switch,
    );
    set_bool(in_map, "portableCookies", &mut w.portable_cookies);
    if let Some(raw) = in_map.get("headless") {
        match raw {
            Value::Null => w.headless = None,
            Value::Bool(b) => w.headless = Some(*b),
            _ => {}
        }
    }
    if let Some(raw) = in_map.get("screenPreset") {
        match raw {
            Value::Null => w.screen_preset = None,
            Value::String(s) => {
                let k = s.trim();
                w.screen_preset = if k.is_empty() {
                    None
                } else if whorl_fpgen::screen_preset_dims(k).is_some() {
                    Some(k.to_string())
                } else {
                    w.screen_preset.clone()
                };
            }
            _ => {}
        }
    }
    if in_map.contains_key("autoTimezoneFromProxy") {
        w.set_auto_timezone(raw_bool(in_map, "autoTimezoneFromProxy"));
    }
}

/// Go `launchFieldNames`：会影响内核启动参数的字段。
pub const LAUNCH_FIELD_NAMES: [&str; 58] = [
    "osType",
    "osVersion",
    "platformVersion",
    "brand",
    "brandVersion",
    "userAgent",
    "languageView",
    "timezone",
    "webRtc",
    "deviceCpu",
    "deviceMemory",
    "maxTouchPoints",
    "touchDeviceType",
    "webGlSwitch",
    "webGlRandomSwitch",
    "webGlFirm",
    "webGlVersion",
    "deviceGpuAccelerateSwitch",
    "canvasRandomSwitch",
    "fontRandomSwitch",
    "fingerprintNoise",
    "hostGpu",
    "allowedLocalFonts",
    "hideMediaDevices",
    "geolocationOverride",
    "deviceTlsErrorIgnoreSwitch",
    "seed",
    "canvasSeed",
    "cookieSeed",
    "screenLocation",
    "windowWidth",
    "windowHeight",
    "windowX",
    "windowY",
    "locationAssable",
    "location",
    "longitude",
    "latitude",
    "audioSwitch",
    "pictureSwitch",
    "videoSwitch",
    "startupUrl",
    "linkEngine",
    "startupWorkbenchSwitch",
    "coreType",
    "coreVersion",
    "storageQuota",
    "taskbarHeight",
    "searchEngine",
    "portableCookies",
    "pluginId",
    "proxyId",
    "startupCacheCleanSwitch",
    "startupCookieCleanSwitch",
    "startupStorageCleanSwitch",
    "headless",
    "screenPreset",
    "languageManual",
];

/// `rawBool`：取布尔，缺失或类型不符给 `false`。
pub fn raw_bool(m: &Map<String, Value>, key: &str) -> bool {
    match m.get(key) {
        Some(Value::Bool(b)) => *b,
        _ => false,
    }
}

/// `rawStrings`：取 `[]string`；任何元素不是字符串即整体当没填（`None`）。
/// `null` 元素按 Go 语义变成空串。
pub fn raw_strings(m: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    let Some(Value::Array(arr)) = m.get(key) else {
        return None;
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match item {
            Value::String(s) => out.push(s.clone()),
            Value::Null => out.push(String::new()),
            _ => return None,
        }
    }
    Some(out)
}
