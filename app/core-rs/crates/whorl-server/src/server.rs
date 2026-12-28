//! `server.go` 的 handler：/health、/windows CRUD（含 applyPatch）、/settings。

use std::collections::BTreeSet;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use whorl_model::{Proxy, Window, os_type};

use crate::app::SharedApp;
use crate::archive::{
    archive_window_profile, profile_info, remove_profile_dir, sanitize_profile_name,
};
use crate::error::{AppError, codes};
use crate::model_ext::{align, summarize};
use crate::util::{
    decode_struct, json_response, ok, parse_raw_map, path_segment, query_get, raw_bool, raw_i64,
    raw_int, raw_str, raw_strings, read_body, rfc3339_from_millis, val,
};
use crate::wire::proxy_of_window;
use crate::wire::{decorate_one, new_decorator, with_runtime};

pub const DEFAULT_START_PORT: i64 = 9300;
pub const PORT_SPAN: i64 = 100;

// ---- /health ----

/// 未鉴权 `GET /health`：仅返回 `{"ok": true}`，不泄露内核路径、计数或实例数。
pub async fn health(State(_app): State<SharedApp>) -> Response {
    ok(&json!({"ok": true}))
}

// ---- /windows ----

/// Go `normalizeStatusFilter`：只接受 running / idle / error。
pub fn normalize_status_filter(v: &str) -> Option<&'static str> {
    match v.trim().to_ascii_lowercase().as_str() {
        "running" => Some(whorl_model::status::RUNNING),
        "idle" => Some(whorl_model::status::IDLE),
        "error" => Some(whorl_model::status::ERROR),
        _ => None,
    }
}

/// Go `windowMatchesQuery`：name / remark 子串模糊匹配（needle 已小写）。
pub fn window_matches_query(w: &Window, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    w.name.to_lowercase().contains(needle) || w.remark.to_lowercase().contains(needle)
}

/// Go `handleListWindows`。
pub async fn list_windows(State(app): State<SharedApp>, req: Request) -> Response {
    // 单次只读快照（缓存命中时仅一次 metadata 校验 + Arc clone）+ 单次运行态索引，
    // 消除原先 list_windows/list_groups/list_proxies 3 次解密读盘与 200×record_of 查盘。
    let snap = app.store.read_snapshot();
    let mut list = snap.windows.clone();
    whorl_model::sort_windows(&mut list);
    let d = crate::wire::new_decorator_from(&snap);
    let rt = crate::runtime::ListRuntimeIndex::new(&app);
    let mut out: Vec<Value> = list
        .iter()
        .map(|win| Value::Object(rt.apply(d.decorate(win), win)))
        .collect();
    let all = out.len();
    let query = req.uri().query().unwrap_or("");
    let status_v = query_get(query, "status").trim().to_string();
    if !status_v.is_empty() {
        let Some(want) = normalize_status_filter(&status_v) else {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_STATUS,
                format!("status 只支持 running / idle / error（收到 {status_v}）"),
            )
            .into_response();
        };
        out.retain(|v| v.get("status").and_then(Value::as_str) == Some(want));
    }
    let q = query_get(query, "q").trim().to_string();
    if !q.is_empty() {
        let needle = q.to_lowercase();
        out.retain(|v| {
            let name = v.get("name").and_then(Value::as_str).unwrap_or("");
            let remark = v.get("remark").and_then(Value::as_str).unwrap_or("");
            name.to_lowercase().contains(&needle) || remark.to_lowercase().contains(&needle)
        });
    }
    let total = out.len();
    let mut body = String::with_capacity(1024 + total * 1800);
    body.push_str("{\"items\":");
    serialize_array_into(&mut body, &out);
    body.push_str(&format!(
        ",\"total\":{total},\"totalAll\":{all},\"workspace\":\"{}\"}}\n",
        whorl_model::WORKSPACE_DEFAULT_ID
    ));
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body,
    )
        .into_response()
}

/// 直接把对象切片写成紧凑 JSON 数组到预分配缓冲区，避免 `json!` 宏再深拷贝整棵 `Value` 树。
fn serialize_array_into(buf: &mut String, items: &[Value]) {
    use std::fmt::Write as _;
    buf.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        let _ = write!(buf, "{item}");
    }
    buf.push(']');
}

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

/// Go `launchAffectingFields`：按"字段是否出现在补丁里"判定，排序后返回。
pub fn launch_affecting_fields(in_map: &Map<String, Value>) -> Vec<String> {
    let hits: BTreeSet<String> = LAUNCH_FIELD_NAMES
        .iter()
        .filter(|k| in_map.contains_key(**k))
        .map(|k| (*k).to_string())
        .collect();
    hits.into_iter().collect()
}

/// Go `writeWindowCreated`：POST /windows 的 201 响应（?shape=both|single|items）。
pub fn write_window_created(query: &str, views: Vec<Value>) -> Response {
    let shape = query_get(query, "shape").trim().to_ascii_lowercase();
    let total = views.len();
    match shape.as_str() {
        "items" => json_response(
            StatusCode::CREATED,
            &json!({"items": views, "total": total}),
        ),
        "single" => match views.into_iter().next() {
            Some(first) => json_response(StatusCode::CREATED, &first),
            None => json_response(StatusCode::CREATED, &json!({})),
        },
        _ => {
            if let Some(first) = views.first()
                && let Value::Object(mut flat) = first.clone()
            {
                flat.insert("items".into(), Value::Array(views.clone()));
                flat.insert("total".into(), json!(total));
                return json_response(StatusCode::CREATED, &Value::Object(flat));
            }
            json_response(
                StatusCode::CREATED,
                &json!({"items": views, "total": total}),
            )
        }
    }
}

// 使用独立路由，旧服务会拒绝请求，避免忽略 newProxy 后创建直连窗口。
fn window_input(
    body: &[u8],
    with_proxy: bool,
) -> Result<(Map<String, Value>, Option<Proxy>), AppError> {
    let mut fields =
        parse_raw_map(body).map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")))?;
    let input = fields.remove("newProxy");
    if !with_proxy {
        if input.is_some() {
            return Err(AppError::invalid("新代理必须通过 with-proxy 接口保存"));
        }
        return Ok((fields, None));
    }
    if fields.contains_key("proxyId")
        || fields.contains_key("orderedIds")
        || fields.contains_key("names")
        || fields.get("count").is_some_and(|n| n.as_i64() != Some(1))
    {
        return Err(AppError::invalid(
            "新代理只能绑定单个窗口，不能同时指定 proxyId",
        ));
    }
    let Some(Value::Object(input)) = input else {
        return Err(AppError::invalid("newProxy 必须是对象"));
    };
    if input.keys().any(|k| {
        !matches!(
            k.as_str(),
            "name" | "protocol" | "host" | "port" | "username" | "password"
        )
    }) {
        return Err(AppError::invalid("newProxy 包含不支持的字段"));
    }
    let mut proxy: Proxy = serde_json::from_value(Value::Object(input))
        .map_err(|_| AppError::invalid("newProxy 字段或类型错误"))?;
    crate::proxyvalidate::validate_proxy(&mut proxy)
        .map_err(|msg| AppError::new(StatusCode::BAD_REQUEST, codes::INVALID_PROXY, msg))?;
    if proxy.name.is_empty() {
        proxy.name = format!("{}:{}", proxy.host, proxy.port);
    }
    proxy.workspace_id = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
    proxy.id = whorl_model::new_id("px").map_err(|e| AppError::store(e.to_string()))?;
    // 先写入候选字段，使配置锁和重启判定与绑定已有代理共用同一路径。
    fields.insert("proxyId".into(), json!(proxy.id));
    Ok((fields, Some(proxy)))
}

/// Go `handleCreateWindow`（`POST /windows` 与 `POST /windows/batch-create` 共用）。
pub async fn create_window(State(app): State<SharedApp>, req: Request) -> Response {
    let with_proxy = path_segment(req.uri().path(), 1) == "with-proxy";
    let query = req.uri().query().unwrap_or("").to_string();
    let ws = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let (in_map, mut new_proxy) = match window_input(&body, with_proxy) {
        Ok(input) => input,
        Err(e) => return e.into_response(),
    };
    let mut count = raw_int(&in_map, "count", 1);
    if count < 1 {
        count = 1;
    }
    if count > 200 {
        return AppError::bad_request("单次最多创建 200 个").into_response();
    }
    let mut os_val = raw_str(&in_map, "osType");
    if os_val.is_empty() {
        os_val = raw_str(&in_map, "os");
    }
    if os_val.is_empty() {
        os_val = app.store.settings().default_os_type;
    }
    if os_val.is_empty() {
        os_val = os_type::WINDOWS.to_string();
    }
    if !matches!(
        os_val.as_str(),
        os_type::WINDOWS | os_type::MACOS | os_type::LINUX
    ) {
        return AppError::invalid("os/osType 必须是 windows|macos|linux").into_response();
    }

    let names = raw_strings(&in_map, "names");
    let mut prefix = raw_str(&in_map, "name");
    let name_prefix = raw_str(&in_map, "namePrefix");
    // Go：`if namePrefix != "" { prefix = namePrefix } else if prefix == "" { prefix = namePrefix }`
    // —— 后一分支把空串赋成空串是 no-op，等价于只保留前者。
    if !name_prefix.is_empty() {
        prefix = name_prefix.clone();
    }
    let explicit_seed = raw_i64(&in_map, "seed");

    let mut pending: Vec<Window> = Vec::with_capacity(usize::try_from(count).unwrap_or(1));
    let mut aligns: Vec<crate::model_ext::AlignResult> = Vec::with_capacity(pending.capacity());
    for i in 0..count {
        let mut name = prefix.clone();
        if let Some(ref ns) = names {
            if !ns.is_empty() {
                name = if (i as usize) < ns.len() {
                    ns[i as usize].clone()
                } else {
                    ns[ns.len() - 1].clone()
                };
            }
        } else if count > 1 && !prefix.is_empty() {
            name = if !name_prefix.is_empty() {
                format!("{prefix}-{:02}", i + 1)
            } else {
                format!("{prefix} {}", i + 1)
            };
        }
        let mut win = whorl_model::defaults::default_window_fingerprint(&os_val);
        win.name = name.clone();
        win.plugin_id = Vec::new();
        let mut seed = explicit_seed;
        if seed == 0 {
            seed = whorl_model::now_millis() + i * 7919;
            if seed == 0 {
                seed = 10000;
            }
        }
        let fp = whorl_fpgen::generate(&os_val, seed);
        whorl_fpgen::apply(&mut win, &fp);
        apply_patch(&mut win, &in_map);
        if explicit_seed == 0
            && !in_map.contains_key("windowWidth")
            && !in_map.contains_key("windowHeight")
        {
            let (nw, nh) = whorl_fpgen::natural_window_dims(
                seed,
                fp.screen_width,
                fp.screen_height,
                fp.avail_height,
            );
            win.window_width = nw;
            win.window_height = nh;
        }
        if count > 1 && names.is_none() {
            win.name = name;
        }
        let px = new_proxy
            .clone()
            .or_else(|| proxy_of_window(&app.store, &win));
        let al = align(&mut win, px.as_ref());
        win.normalize_defaults();
        if let Err(e) = win.validate_in_place() {
            return AppError::invalid(e.to_string()).into_response();
        }
        win.workspace_id = ws.clone();
        pending.push(win);
        aligns.push(al);
    }

    let mut created: Vec<Window> = Vec::with_capacity(pending.len());
    for w in pending {
        match app.store.add_window_with_proxy(w, new_proxy.take()) {
            Ok(saved) => created.push(saved),
            Err(e) => {
                return AppError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    codes::STORE_ERROR,
                    e.to_string(),
                )
                .into_response();
            }
        }
    }

    let d = new_decorator(&app.store);
    let mut views: Vec<Value> = Vec::with_capacity(created.len());
    for (i, win) in created.iter().enumerate() {
        let dir = app
            .home()
            .join("profiles")
            .join(sanitize_profile_name(&win.id));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!(
                "[whorl] 创建 {}：建 profile 目录失败（导出会退化成空包）: {e}",
                win.id
            );
        }
        let mut v = with_runtime(&app, d.decorate(win), win);
        if let Some(a) = aligns.get(i) {
            v.insert("timezoneAlign".into(), val(a));
            if a.timezone_mismatch {
                v.insert("timezoneMismatch".into(), json!(true));
                v.insert(
                    "timezoneMismatchHint".into(),
                    json!(format!(
                        "窗口时区 {} 与代理出口时区 {} 不一致，且按用户意愿未做覆盖。站点会把它判为 Timezone spoofed；要自动对齐请提交 {{\"timezone\":\"\"}} 让时区交回自动派生。",
                        win.timezone, a.proxy_timezone
                    )),
                );
            }
        }
        views.push(Value::Object(v));
    }
    // autoOpen：每个新建窗口起一个后台任务走同一条 Open 链路（Go `go s.openAsync(v.ID)`）。
    if raw_bool(&in_map, "autoOpen") {
        for v in &views {
            if let Some(id) = v.get("id").and_then(Value::as_str) {
                crate::runtime::spawn_auto_open(&app, id.to_string());
            }
        }
    }
    write_window_created(&query, views)
}

/// Go `handleGetWindow`。
pub async fn get_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let mut v = with_runtime(&app, decorate_one(&app.store, &win), &win);
    let px = proxy_of_window(&app.store, &win);
    let sum = summarize(&win, px.as_ref());
    let mismatch = !sum.timezone_aligned;
    // Go `wire.go` 的 `json:"timezoneMismatch,omitempty"`：只在不自洽时出现。
    // 恒发会让按「字段存在性」判定的调用方（`"timezoneMismatch" in w`）误判。
    if mismatch {
        v.insert("timezoneMismatch".into(), json!(true));
        v.insert(
            "timezoneMismatchHint".into(),
            json!(format!(
                "窗口时区 {} 与代理出口时区 {} 不一致（四线不自洽，站点会判 Timezone spoofed）",
                sum.window_timezone, sum.proxy_timezone
            )),
        );
    }
    ok(&Value::Object(v))
}

/// Go `handleUpdateWindow`：白名单局部更新；校验在改动前的副本上做，通过才落盘。
pub async fn update_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let with_proxy = path_segment(req.uri().path(), 2) == "with-proxy";
    let query = req.uri().query().unwrap_or("").to_string();
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let (in_map, new_proxy) = match window_input(&body, with_proxy) {
        Ok(input) => input,
        Err(e) => return e.into_response(),
    };
    if let Some(Value::Array(arr)) = in_map.get("orderedIds") {
        let mut ordered_ids = Vec::with_capacity(arr.len());
        for v in arr {
            let Some(s) = v.as_str() else {
                return AppError::bad_request("orderedIds 元素必须是窗口 id 字符串")
                    .into_response();
            };
            if !ordered_ids.iter().any(|x: &String| x == s) {
                ordered_ids.push(s.to_string());
            }
        }
        let res = app.store.update(|d| {
            let now = whorl_model::now_millis();
            let mut next = 0i64;
            for oid in &ordered_ids {
                if let Some(w) = d.windows.iter_mut().find(|w| &w.id == oid) {
                    next += 1;
                    w.seq = next;
                    w.updated_at = now;
                }
            }
            let mut rest: Vec<usize> = d
                .windows
                .iter()
                .enumerate()
                .filter(|(_, w)| !ordered_ids.contains(&w.id))
                .map(|(i, _)| i)
                .collect();
            rest.sort_by_key(|&i| d.windows[i].seq);
            for i in rest {
                next += 1;
                d.windows[i].seq = next;
            }
            d.seq = d.seq.max(next);
        });
        if let Err(e) = res {
            return AppError::new(StatusCode::BAD_REQUEST, codes::PATCH_FAILED, e.to_string())
                .into_response();
        }
        let uri = if query.is_empty() {
            "/windows".to_string()
        } else {
            format!("/windows?{query}")
        };
        let req = axum::http::Request::builder()
            .method("GET")
            .uri(uri)
            .body(axum::body::Body::empty())
            .unwrap();
        return list_windows(State(app), req).await;
    }
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    }
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    let Some(cur) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let mut candidate = cur.clone();
    apply_patch(&mut candidate, &in_map);
    candidate.id = cur.id.clone();
    if let Err(e) = candidate.validate() {
        return AppError::invalid(e.to_string()).into_response();
    }
    if let Err(resp) = crate::lock_guard::check_window_patch(&app, &cur, &candidate, &in_map) {
        return resp;
    }
    let px = new_proxy
        .clone()
        .or_else(|| proxy_of_window(&app.store, &candidate));
    let mut align_holder = crate::model_ext::AlignResult::default();
    let patched = app.store.patch_window_with_proxy(&id, new_proxy, |w| {
        apply_patch(w, &in_map);
        align_holder = align(w, px.as_ref());
        w.normalize_defaults();
    });
    let updated = match patched {
        Ok((Some(updated), _)) => updated,
        Ok((None, _)) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
        Err(e) => {
            return AppError::new(StatusCode::BAD_REQUEST, codes::PATCH_FAILED, e.to_string())
                .into_response();
        }
    };
    let mut resp = with_runtime(&app, decorate_one(&app.store, &updated), &updated);
    resp.insert("timezoneAlign".into(), val(&align_holder));
    if align_holder.timezone_mismatch {
        resp.insert("timezoneMismatch".into(), json!(true));
        resp.insert(
            "timezoneMismatchHint".into(),
            json!(format!(
                "窗口时区 {} 与代理出口时区 {} 不一致，且按用户意愿未做覆盖。站点会把它判为 Timezone spoofed；要自动对齐请提交 {{\"timezone\":\"\"}} 让时区交回自动派生。",
                updated.timezone, align_holder.proxy_timezone
            )),
        );
    }
    // 运行中改"会影响启动参数"的字段 → needsRestart（P3）：判据是本进程内存里确有存活实例
    // （Go `s.liveSession(id)` 的 running 分支；这里不触发死会话回收的写盘副作用）。
    let changed = launch_affecting_fields(&in_map);
    if !changed.is_empty() && live_session_running(&app, &id) {
        resp.insert("needsRestart".into(), json!(true));
        resp.insert("changedFields".into(), json!(changed));
        resp.insert(
            "restartHint".into(),
            json!("这些字段只在启动时下发给内核。当前环境正在运行，新值尚未生效；关闭后重新打开（POST /windows/{id}/close → /open）即可应用。"),
        );
    }
    ok(&Value::Object(resp))
}

/// Go `liveSession(id)` 的布尔投影：内存 Session 存在且 pid 存活。
fn live_session_running(app: &SharedApp, id: &str) -> bool {
    app.runtime()
        .session(id)
        .is_some_and(|s| crate::runtime::pid_alive(s.pid))
}

/// Go `handleDeleteWindow`：关进程 → 归档 profile → 删记录 → 删 profile 目录。
pub async fn delete_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    if let Err(e) = crate::runtime::profile_window(&app, &id) {
        return e.into_response();
    }
    // CLI 启动的窗口可能只有磁盘记录。无法确认关闭时不得归档或删除。
    if let Err(e) = app.runtime().close(&id).await
        && !matches!(e, crate::runtime::RuntimeError::WindowNotRunning(_))
    {
        return AppError::new(StatusCode::CONFLICT, "close_failed", e.message()).into_response();
    }
    let home = app.home().to_path_buf();
    let profile_dir = home.join("profiles").join(sanitize_profile_name(&id));
    let mut resp = Map::new();
    resp.insert("deleted".into(), json!(id));
    resp.insert("archived".into(), json!(""));
    resp.insert("profileRemoved".into(), json!(false));
    resp.insert("profileBytes".into(), json!(0));
    let (profile_existed, profile_bytes) = profile_info(&profile_dir);
    resp.insert("profileBytes".into(), json!(profile_bytes));
    match archive_window_profile(&home, &profile_dir) {
        Ok(archived) => {
            if !archived.is_empty() {
                resp.insert("archived".into(), json!(archived));
            }
        }
        Err(e) => {
            tracing::warn!("[whorl] 删除 {id}：归档 profile 失败（继续删除）: {e}");
            resp.insert("archiveError".into(), json!(e));
        }
    }
    match app.store.delete_window(&id) {
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::STORE_ERROR,
                e.to_string(),
            )
            .into_response();
        }
        Ok(false) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
        Ok(true) => {}
    }
    let removed = match remove_profile_dir(&profile_dir) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("[whorl] 删除 {id}：删 profile 目录失败（记录已删）: {e}");
            resp.insert("profileError".into(), json!(e));
            false
        }
    };
    resp.insert("profileRemoved".into(), json!(removed && profile_existed));
    ok(&Value::Object(resp))
}

// ---- /settings ----

/// Go `settingsView`：core 字段（只读）+ UI 偏好（可写）。
pub fn settings_view(app: &SharedApp) -> Value {
    let st = app.store.settings();
    let key = app.current_key();
    let created = st.api_key_created_at;
    let created_json = if created > 0 {
        json!(rfc3339_from_millis(created))
    } else {
        Value::Null
    };
    let api_addr = st.api_addr.clone();
    let kernel_path = app.effective_kernel_path();
    let default_os = if st.default_os_type.is_empty() {
        os_type::WINDOWS.to_string()
    } else {
        st.default_os_type.clone()
    };
    let default_core = if st.default_core.is_empty() {
        whorl_model::core_type::CHROME.to_string()
    } else {
        st.default_core.clone()
    };
    let start_port = if st.start_port == 0 {
        DEFAULT_START_PORT
    } else {
        st.start_port
    };
    json!({
        "lockProxyFingerprint": st.lock_proxy_fingerprint(),
        "developerMode": st.developer_mode,
        "apiAddr": api_addr,
        "kernelPath": kernel_path,
        "kernelUpdate": app.kernel_update_info(),
        "defaultOsType": default_os,
        "defaultCore": default_core,
        "headless": st.headless,
        "display": st.display,
        "startPort": start_port,
        "portSpan": PORT_SPAN,
        "verifyOnOpen": st.verify_on_open,
        "home": app.home().to_string_lossy(),
        "hasApiKey": !key.is_empty(),
        "apiKeyCreatedAt": created_json,
        "theme": st.theme,
        "ipCheckService": st.ip_check_service,
        "cacheDir": st.cache_dir,
        "cleanCycle": st.clean_cycle,
        "diskLimit": st.disk_limit,
        "memoryLimit": st.memory_limit,
        "autoStart": st.auto_start,
        "language": st.language,
        "shortcut": st.shortcut,
        "defaultProxyEnabled": st.default_proxy_enabled,
        "defaultProxyProtocol": if st.default_proxy_protocol.is_empty() { "http" } else { st.default_proxy_protocol.as_str() },
        "defaultProxyHost": st.default_proxy_host,
        "defaultProxyPort": st.default_proxy_port,
        "defaultProxyUsername": st.default_proxy_username,
        "defaultProxyHasPassword": !st.default_proxy_password.is_empty(),
    })
}

/// Go `handleGetSettings`。
pub async fn get_settings(State(app): State<SharedApp>) -> Response {
    ok(&settings_view(&app))
}

/// Go `settingsPatch`：全部用 Option —— 只改传了的字段。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsPatch {
    #[serde(rename = "lockProxyFingerprint")]
    pub lock_proxy_fingerprint: Option<bool>,
    #[serde(rename = "developerMode")]
    pub developer_mode: Option<bool>,
    #[serde(rename = "apiAddr")]
    pub api_addr: Option<String>,
    #[serde(rename = "kernelPath")]
    pub kernel_path: Option<String>,
    #[serde(rename = "defaultOsType")]
    pub default_os_type: Option<String>,
    #[serde(rename = "defaultCore")]
    pub default_core: Option<String>,
    pub headless: Option<bool>,
    pub display: Option<String>,
    #[serde(rename = "startPort")]
    pub start_port: Option<i64>,
    #[serde(rename = "verifyOnOpen")]
    pub verify_on_open: Option<bool>,
    pub theme: Option<String>,
    #[serde(rename = "ipCheckService")]
    pub ip_check_service: Option<String>,
    #[serde(rename = "cacheDir")]
    pub cache_dir: Option<String>,
    #[serde(rename = "cleanCycle")]
    pub clean_cycle: Option<i64>,
    #[serde(rename = "diskLimit")]
    pub disk_limit: Option<i64>,
    #[serde(rename = "memoryLimit")]
    pub memory_limit: Option<i64>,
    #[serde(rename = "autoStart")]
    pub auto_start: Option<bool>,
    pub language: Option<String>,
    pub shortcut: Option<String>,
    #[serde(rename = "defaultProxyEnabled")]
    pub default_proxy_enabled: Option<bool>,
    #[serde(rename = "defaultProxyProtocol")]
    pub default_proxy_protocol: Option<String>,
    #[serde(rename = "defaultProxyHost")]
    pub default_proxy_host: Option<String>,
    #[serde(rename = "defaultProxyPort")]
    pub default_proxy_port: Option<i64>,
    #[serde(rename = "defaultProxyUsername")]
    pub default_proxy_username: Option<String>,
    #[serde(rename = "defaultProxyPassword")]
    pub default_proxy_password: Option<String>,
}

impl SettingsPatch {
    /// 全部 json 键（供大小写不敏感归一 / 未知字段拒绝）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "lockProxyFingerprint",
        "developerMode",
        "apiAddr",
        "kernelPath",
        "defaultOsType",
        "defaultCore",
        "headless",
        "display",
        "startPort",
        "verifyOnOpen",
        "theme",
        "ipCheckService",
        "cacheDir",
        "cleanCycle",
        "diskLimit",
        "memoryLimit",
        "autoStart",
        "language",
        "shortcut",
        "defaultProxyEnabled",
        "defaultProxyProtocol",
        "defaultProxyHost",
        "defaultProxyPort",
        "defaultProxyUsername",
        "defaultProxyPassword",
    ];
}

/// Go `handlePutSettings`：patch 语义；apiKey 不在这里改。
pub async fn put_settings(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: SettingsPatch = match decode_struct(&body, SettingsPatch::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if let Some(ref os_v) = input.default_os_type
        && !matches!(
            os_v.as_str(),
            os_type::WINDOWS | os_type::MACOS | os_type::LINUX
        )
    {
        return AppError::invalid("defaultOsType 必须是 windows|macos|linux").into_response();
    }
    if let Some(ref core_v) = input.default_core
        && !matches!(
            core_v.as_str(),
            whorl_model::core_type::CHROME | whorl_model::core_type::FORWARD
        )
    {
        return AppError::invalid("defaultCore 必须是 chrome|forward").into_response();
    }
    if let Some(sp) = input.start_port
        && !(1..=65535).contains(&sp)
    {
        return AppError::invalid("startPort 必须在 1..65535").into_response();
    }
    let touches_default_proxy = input.default_proxy_protocol.is_some()
        || input.default_proxy_host.is_some()
        || input.default_proxy_port.is_some()
        || input.default_proxy_username.is_some()
        || input.default_proxy_password.is_some();
    if input.default_proxy_enabled == Some(true) || touches_default_proxy {
        let cur = app.store.settings();
        let enabled = input
            .default_proxy_enabled
            .unwrap_or(cur.default_proxy_enabled);
        let proto_raw = input
            .default_proxy_protocol
            .as_deref()
            .unwrap_or(&cur.default_proxy_protocol)
            .trim()
            .to_ascii_lowercase();
        if matches!(proto_raw.as_str(), "socks4" | "socks4a") {
            return AppError::invalid("默认代理协议仅支持 http / https / socks5 / system")
                .into_response();
        }
        if enabled && proto_raw != "system" {
            let mut p = whorl_model::Proxy {
                protocol: input
                    .default_proxy_protocol
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_protocol.clone()),
                host: input
                    .default_proxy_host
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_host.clone()),
                port: input.default_proxy_port.unwrap_or(cur.default_proxy_port),
                username: input
                    .default_proxy_username
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_username.clone()),
                password: input
                    .default_proxy_password
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_password.clone()),
                ..Default::default()
            };
            if let Err(msg) = crate::proxyvalidate::validate_proxy(&mut p) {
                return AppError::invalid(msg).into_response();
            }
            if !p.username.is_empty() && p.protocol == "socks4" {
                return AppError::invalid(
                    "SOCKS4 代理不支持账号密码认证，请改用 SOCKS5 / HTTP / HTTPS",
                )
                .into_response();
            }
        }
    }
    let result = app.store.patch_settings(|st| {
        if let Some(v) = input.lock_proxy_fingerprint {
            st.lock_proxy_fingerprint = Some(v);
        }
        if let Some(v) = input.developer_mode {
            st.developer_mode = v;
        }
        if let Some(v) = &input.api_addr {
            st.api_addr = v.clone();
        }
        if let Some(v) = &input.kernel_path {
            st.kernel_path = v.clone();
        }
        if let Some(v) = &input.default_os_type {
            st.default_os_type = v.clone();
        }
        if let Some(v) = &input.default_core {
            st.default_core = v.clone();
        }
        if let Some(v) = input.headless {
            st.headless = v;
        }
        if let Some(v) = &input.display {
            st.display = v.clone();
        }
        if let Some(v) = input.start_port {
            st.start_port = v;
        }
        if let Some(v) = input.verify_on_open {
            st.verify_on_open = v;
        }
        if let Some(v) = &input.theme {
            st.theme = v.clone();
        }
        if let Some(v) = &input.ip_check_service {
            st.ip_check_service = v.clone();
        }
        if let Some(v) = &input.cache_dir {
            st.cache_dir = v.clone();
        }
        if let Some(v) = input.clean_cycle {
            st.clean_cycle = v;
        }
        if let Some(v) = input.disk_limit {
            st.disk_limit = v;
        }
        if let Some(v) = input.memory_limit {
            st.memory_limit = v;
        }
        if let Some(v) = input.auto_start {
            st.auto_start = v;
        }
        if let Some(v) = &input.language {
            st.language = v.clone();
        }
        if let Some(v) = &input.shortcut {
            st.shortcut = v.clone();
        }
        if let Some(v) = input.default_proxy_enabled {
            st.default_proxy_enabled = v;
        }
        if let Some(v) = &input.default_proxy_protocol {
            let p = v.trim().to_ascii_lowercase();
            st.default_proxy_protocol = if p.is_empty() {
                "http".to_string()
            } else if p == "socks5h" {
                "socks5".to_string()
            } else {
                p
            };
        }
        if let Some(v) = &input.default_proxy_host {
            st.default_proxy_host = v.trim().to_string();
        }
        if let Some(v) = input.default_proxy_port {
            st.default_proxy_port = v;
        }
        if let Some(v) = &input.default_proxy_username {
            st.default_proxy_username = v.clone();
        }
        if let Some(v) = &input.default_proxy_password {
            st.default_proxy_password = v.clone();
        }
        if st.default_proxy_username.is_empty() {
            st.default_proxy_password.clear();
        }
    });
    if let Err(e) = result {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response();
    }
    if let Some(v) = &input.kernel_path {
        app.set_kernel_path(v.clone());
        crate::kernel_jobs::invalidate_integrity();
    }
    ok(&json!({"ok": true, "settings": settings_view(&app)}))
}
