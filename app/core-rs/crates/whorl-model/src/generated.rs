//! 由 `tools/gen-model.mjs` 从 `app/core/internal/model/*.go` 自动生成 —— 不要手改。
//! 改 Go 模型后重跑生成；`--check` 模式用于确认两边没有漂移。
//!
//! 字段语义：所有字段 `#[serde(default)]`（对应 Go 零值语义：缺键 = 零值），
//! `null` 一律当零值（非 `Option` 字段挂 `null_as_default` / `null_to_empty`），
//! `omitempty` → `skip_serializing_if`。json 名与 Go tag 逐字一致，这是 store 兼容的根。
#![allow(clippy::all)]

use serde::{Deserialize, Serialize};

/// 对应 Go `account.go` 的 `type Account struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Account {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(
        default,
        rename = "platform",
        deserialize_with = "crate::null_as_default"
    )]
    pub platform: String,
    #[serde(
        default,
        rename = "username",
        deserialize_with = "crate::null_as_default"
    )]
    pub username: String,
    #[serde(
        default,
        rename = "password",
        deserialize_with = "crate::null_as_default"
    )]
    pub password: String,
    #[serde(default, rename = "email", deserialize_with = "crate::null_as_default")]
    pub email: String,
    #[serde(default, rename = "phone", deserialize_with = "crate::null_as_default")]
    pub phone: String,
    #[serde(default, rename = "note", deserialize_with = "crate::null_as_default")]
    pub note: String,
    #[serde(
        default,
        rename = "groupId",
        deserialize_with = "crate::null_as_default"
    )]
    pub group_id: String,
    #[serde(
        default,
        rename = "status",
        deserialize_with = "crate::null_as_default"
    )]
    pub status: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: i64,
    #[serde(
        default,
        rename = "lastUsedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub last_used_at: i64,
    #[serde(
        default,
        rename = "windowIds",
        deserialize_with = "crate::null_to_empty"
    )]
    pub window_ids: Vec<String>,
}

impl Account {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "platform",
        "username",
        "password",
        "email",
        "phone",
        "note",
        "groupId",
        "status",
        "createdAt",
        "updatedAt",
        "lastUsedAt",
        "windowIds",
    ];
}

/// 对应 Go `ext.go` 的 `type Extension struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Extension {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(
        default,
        rename = "version",
        deserialize_with = "crate::null_as_default"
    )]
    pub version: String,
    #[serde(
        default,
        rename = "description",
        deserialize_with = "crate::null_as_default"
    )]
    pub description: String,
    #[serde(
        default,
        rename = "manifestVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub manifest_version: i64,
    #[serde(default, rename = "path", deserialize_with = "crate::null_as_default")]
    pub path: String,
    #[serde(
        default,
        rename = "source",
        deserialize_with = "crate::null_as_default"
    )]
    pub source: String,
    #[serde(
        default,
        rename = "sourceUrl",
        deserialize_with = "crate::null_as_default"
    )]
    pub source_url: String,
    #[serde(
        default,
        rename = "enabled",
        deserialize_with = "crate::null_as_default"
    )]
    pub enabled: bool,
    #[serde(
        default,
        rename = "sizeBytes",
        deserialize_with = "crate::null_as_default"
    )]
    pub size_bytes: i64,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "iconUrl",
        deserialize_with = "crate::null_as_default"
    )]
    pub icon_url: String,
    #[serde(
        default,
        rename = "originPath",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub origin_path: String,
    #[serde(
        default,
        rename = "crxId",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub crx_id: String,
}

impl Extension {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "name",
        "version",
        "description",
        "manifestVersion",
        "path",
        "source",
        "sourceUrl",
        "enabled",
        "sizeBytes",
        "createdAt",
        "iconUrl",
        "originPath",
        "crxId",
    ];
}

/// 对应 Go `model.go` 的 `type Window struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Window {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "seq", deserialize_with = "crate::null_as_default")]
    pub seq: i64,
    #[serde(
        default,
        rename = "pinned",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub pinned: bool,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: i64,
    #[serde(
        default,
        rename = "lastOpenAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub last_open_at: i64,
    #[serde(
        default,
        rename = "status",
        deserialize_with = "crate::null_as_default"
    )]
    pub status: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(
        default,
        rename = "groupId",
        deserialize_with = "crate::null_as_default"
    )]
    pub group_id: String,
    #[serde(
        default,
        rename = "remark",
        deserialize_with = "crate::null_as_default"
    )]
    pub remark: String,
    #[serde(
        default,
        rename = "teamId",
        deserialize_with = "crate::null_as_default"
    )]
    pub team_id: String,
    #[serde(
        default,
        rename = "ownerUserId",
        deserialize_with = "crate::null_as_default"
    )]
    pub owner_user_id: String,
    #[serde(
        default,
        rename = "workspaceId",
        deserialize_with = "crate::null_as_default"
    )]
    pub workspace_id: String,
    #[serde(
        default,
        rename = "proxyId",
        deserialize_with = "crate::null_as_default"
    )]
    pub proxy_id: String,
    #[serde(
        default,
        rename = "platformId",
        deserialize_with = "crate::null_as_default"
    )]
    pub platform_id: String,
    #[serde(
        default,
        rename = "pluginId",
        deserialize_with = "crate::null_to_empty"
    )]
    pub plugin_id: Vec<String>,
    #[serde(
        default,
        rename = "pluginAll",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub plugin_all: bool,
    #[serde(
        default,
        rename = "languageView",
        deserialize_with = "crate::null_as_default"
    )]
    pub language_view: String,
    #[serde(
        default,
        rename = "timezone",
        deserialize_with = "crate::null_as_default"
    )]
    pub timezone: String,
    #[serde(
        default,
        rename = "timezoneManual",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub timezone_manual: bool,
    #[serde(
        default,
        rename = "languageManual",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub language_manual: bool,
    #[serde(
        default,
        rename = "autoTimezoneFromProxy",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_timezone_from_proxy: Option<bool>,
    #[serde(
        default,
        rename = "screenLocation",
        deserialize_with = "crate::null_as_default"
    )]
    pub screen_location: String,
    #[serde(
        default,
        rename = "windowWidth",
        deserialize_with = "crate::null_as_default"
    )]
    pub window_width: i64,
    #[serde(
        default,
        rename = "windowHeight",
        deserialize_with = "crate::null_as_default"
    )]
    pub window_height: i64,
    #[serde(
        default,
        rename = "windowX",
        deserialize_with = "crate::null_as_default"
    )]
    pub window_x: i64,
    #[serde(
        default,
        rename = "windowY",
        deserialize_with = "crate::null_as_default"
    )]
    pub window_y: i64,
    #[serde(
        default,
        rename = "locationAssable",
        deserialize_with = "crate::null_as_default"
    )]
    pub location_assable: String,
    #[serde(
        default,
        rename = "location",
        deserialize_with = "crate::null_as_default"
    )]
    pub location: String,
    #[serde(
        default,
        rename = "longitude",
        skip_serializing_if = "crate::is_zero_f64",
        deserialize_with = "crate::null_as_default"
    )]
    pub longitude: f64,
    #[serde(
        default,
        rename = "latitude",
        skip_serializing_if = "crate::is_zero_f64",
        deserialize_with = "crate::null_as_default"
    )]
    pub latitude: f64,
    #[serde(
        default,
        rename = "audioSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub audio_switch: bool,
    #[serde(
        default,
        rename = "pictureSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub picture_switch: bool,
    #[serde(
        default,
        rename = "videoSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub video_switch: bool,
    #[serde(
        default,
        rename = "startupUrl",
        deserialize_with = "crate::null_as_default"
    )]
    pub startup_url: String,
    #[serde(
        default,
        rename = "linkEngine",
        deserialize_with = "crate::null_as_default"
    )]
    pub link_engine: String,
    #[serde(
        default,
        rename = "startupWorkbenchSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub startup_workbench_switch: bool,
    #[serde(
        default,
        rename = "bookSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub book_sync_switch: bool,
    #[serde(
        default,
        rename = "historySyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub history_sync_switch: bool,
    #[serde(
        default,
        rename = "labelSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub label_sync_switch: bool,
    #[serde(
        default,
        rename = "cookieSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub cookie_sync_switch: bool,
    #[serde(
        default,
        rename = "passwordSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub password_sync_switch: bool,
    #[serde(
        default,
        rename = "dbSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub db_sync_switch: bool,
    #[serde(
        default,
        rename = "storageSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub storage_sync_switch: bool,
    #[serde(
        default,
        rename = "sessionSyncSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub session_sync_switch: bool,
    #[serde(
        default,
        rename = "startupCacheCleanSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub startup_cache_clean_switch: bool,
    #[serde(
        default,
        rename = "startupCookieCleanSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub startup_cookie_clean_switch: bool,
    #[serde(
        default,
        rename = "startupStorageCleanSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub startup_storage_clean_switch: bool,
    #[serde(
        default,
        rename = "ipLocationPauseSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub ip_location_pause_switch: bool,
    #[serde(
        default,
        rename = "ipChangeNoticeSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub ip_change_notice_switch: bool,
    #[serde(
        default,
        rename = "osType",
        deserialize_with = "crate::null_as_default"
    )]
    pub os_type: String,
    #[serde(
        default,
        rename = "osVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub os_version: String,
    #[serde(
        default,
        rename = "coreVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub core_version: String,
    #[serde(
        default,
        rename = "coreType",
        deserialize_with = "crate::null_as_default"
    )]
    pub core_type: String,
    #[serde(
        default,
        rename = "userAgent",
        deserialize_with = "crate::null_as_default"
    )]
    pub user_agent: String,
    #[serde(
        default,
        rename = "userAgentManual",
        deserialize_with = "crate::null_as_default"
    )]
    pub user_agent_manual: bool,
    #[serde(
        default,
        rename = "webRtc",
        deserialize_with = "crate::null_as_default"
    )]
    pub web_rtc: String,
    #[serde(
        default,
        rename = "deviceCpu",
        deserialize_with = "crate::null_as_default"
    )]
    pub device_cpu: i64,
    #[serde(
        default,
        rename = "deviceMemory",
        deserialize_with = "crate::null_as_default"
    )]
    pub device_memory: i64,
    #[serde(
        default,
        rename = "maxTouchPoints",
        deserialize_with = "crate::null_as_default"
    )]
    pub max_touch_points: i64,
    #[serde(skip)]
    pub max_touch_points_set: bool,
    #[serde(
        default,
        rename = "touchDeviceType",
        deserialize_with = "crate::null_as_default"
    )]
    pub touch_device_type: String,
    #[serde(
        default,
        rename = "webGlSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub web_gl_switch: bool,
    #[serde(
        default,
        rename = "webGlRandomSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub web_gl_random_switch: bool,
    #[serde(
        default,
        rename = "webGlFirm",
        deserialize_with = "crate::null_as_default"
    )]
    pub web_gl_firm: String,
    #[serde(
        default,
        rename = "webGlVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub web_gl_version: String,
    #[serde(
        default,
        rename = "deviceGpuAccelerateSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub device_gpu_accelerate_switch: bool,
    #[serde(
        default,
        rename = "canvasRandomSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub canvas_random_switch: bool,
    #[serde(
        default,
        rename = "fontRandomSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub font_random_switch: bool,
    #[serde(
        default,
        rename = "fingerprintNoise",
        deserialize_with = "crate::null_as_default"
    )]
    pub fingerprint_noise: bool,
    #[serde(
        default,
        rename = "hostGpu",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub host_gpu: bool,
    #[serde(
        default,
        rename = "geolocationOverride",
        skip_serializing_if = "Option::is_none"
    )]
    pub geolocation_override: Option<[f64; 2]>,
    #[serde(
        default,
        rename = "allowedLocalFonts",
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::null_to_empty"
    )]
    pub allowed_local_fonts: Vec<String>,
    #[serde(
        default,
        rename = "hideMediaDevices",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub hide_media_devices: bool,
    #[serde(
        default,
        rename = "deviceTlsErrorIgnoreSwitch",
        deserialize_with = "crate::null_as_default"
    )]
    pub device_tls_error_ignore_switch: bool,
    #[serde(default, rename = "seed", deserialize_with = "crate::null_as_default")]
    pub seed: i64,
    #[serde(
        default,
        rename = "canvasSeed",
        deserialize_with = "crate::null_as_default"
    )]
    pub canvas_seed: String,
    #[serde(
        default,
        rename = "cookieSeed",
        deserialize_with = "crate::null_as_default"
    )]
    pub cookie_seed: String,
    #[serde(
        default,
        rename = "clientRectsValue",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub client_rects_value: String,
    #[serde(
        default,
        rename = "storageQuota",
        deserialize_with = "crate::null_as_default"
    )]
    pub storage_quota: i64,
    #[serde(
        default,
        rename = "taskbarHeight",
        deserialize_with = "crate::null_as_default"
    )]
    pub taskbar_height: i64,
    #[serde(
        default,
        rename = "searchEngine",
        deserialize_with = "crate::null_as_default"
    )]
    pub search_engine: String,
    #[serde(
        default,
        rename = "portableCookies",
        deserialize_with = "crate::null_as_default"
    )]
    pub portable_cookies: bool,
    #[serde(
        default,
        rename = "platformVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub platform_version: String,
    #[serde(default, rename = "brand", deserialize_with = "crate::null_as_default")]
    pub brand: String,
    #[serde(
        default,
        rename = "brandVersion",
        deserialize_with = "crate::null_as_default"
    )]
    pub brand_version: String,
    /// 逐窗口显示模式覆盖：`None`（缺省 / null）= 跟随全局 `settings.headless`，`Some(v)` = 本窗口固定。
    #[serde(default, rename = "headless", skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    /// 显式屏幕档位（如 `"1920x1080"`）：`None`（缺省 / null）= 按 `seed` 派生屏幕尺寸与 DPR。
    #[serde(
        default,
        rename = "screenPreset",
        skip_serializing_if = "Option::is_none"
    )]
    pub screen_preset: Option<String>,
    /// 软删除时间戳（Unix 毫秒）；0 表示正常窗口，> 0 表示位于回收站中。
    #[serde(
        default,
        rename = "deletedAt",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub deleted_at: i64,
}

impl Window {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "seq",
        "pinned",
        "createdAt",
        "updatedAt",
        "lastOpenAt",
        "status",
        "name",
        "groupId",
        "remark",
        "teamId",
        "ownerUserId",
        "workspaceId",
        "proxyId",
        "platformId",
        "pluginId",
        "pluginAll",
        "languageView",
        "timezone",
        "timezoneManual",
        "languageManual",
        "autoTimezoneFromProxy",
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
        "bookSyncSwitch",
        "historySyncSwitch",
        "labelSyncSwitch",
        "cookieSyncSwitch",
        "passwordSyncSwitch",
        "dbSyncSwitch",
        "storageSyncSwitch",
        "sessionSyncSwitch",
        "startupCacheCleanSwitch",
        "startupCookieCleanSwitch",
        "startupStorageCleanSwitch",
        "ipLocationPauseSwitch",
        "ipChangeNoticeSwitch",
        "osType",
        "osVersion",
        "coreVersion",
        "coreType",
        "userAgent",
        "userAgentManual",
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
        "geolocationOverride",
        "allowedLocalFonts",
        "hideMediaDevices",
        "deviceTlsErrorIgnoreSwitch",
        "seed",
        "canvasSeed",
        "cookieSeed",
        "clientRectsValue",
        "storageQuota",
        "taskbarHeight",
        "searchEngine",
        "portableCookies",
        "platformVersion",
        "brand",
        "brandVersion",
        "headless",
        "screenPreset",
        "deletedAt",
    ];
}

/// 对应 Go `model.go` 的 `type Proxy struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Proxy {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(
        default,
        rename = "protocol",
        deserialize_with = "crate::null_as_default"
    )]
    pub protocol: String,
    #[serde(default, rename = "host", deserialize_with = "crate::null_as_default")]
    pub host: String,
    #[serde(default, rename = "port", deserialize_with = "crate::null_as_default")]
    pub port: i64,
    #[serde(
        default,
        rename = "username",
        deserialize_with = "crate::null_as_default"
    )]
    pub username: String,
    #[serde(
        default,
        rename = "password",
        deserialize_with = "crate::null_as_default"
    )]
    pub password: String,
    #[serde(
        default,
        rename = "remark",
        deserialize_with = "crate::null_as_default"
    )]
    pub remark: String,
    #[serde(
        default,
        rename = "workspaceId",
        deserialize_with = "crate::null_as_default"
    )]
    pub workspace_id: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: i64,
    #[serde(
        default,
        rename = "lastCheckAt",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub last_check_at: i64,
    #[serde(
        default,
        rename = "lastCheckOk",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub last_check_ok: bool,
    #[serde(
        default,
        rename = "exitIp",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub exit_ip: String,
    #[serde(
        default,
        rename = "country",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub country: String,
    #[serde(
        default,
        rename = "region",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub region: String,
    #[serde(
        default,
        rename = "city",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub city: String,
    #[serde(
        default,
        rename = "timezone",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub timezone: String,
    #[serde(
        default,
        rename = "isp",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub isp: String,
    #[serde(
        default,
        rename = "lat",
        skip_serializing_if = "crate::is_zero_f64",
        deserialize_with = "crate::null_as_default"
    )]
    pub lat: f64,
    #[serde(
        default,
        rename = "lon",
        skip_serializing_if = "crate::is_zero_f64",
        deserialize_with = "crate::null_as_default"
    )]
    pub lon: f64,
    #[serde(
        default,
        rename = "latencyMs",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub latency_ms: i64,
    #[serde(
        default,
        rename = "lastError",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub last_error: String,
}

impl Proxy {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "name",
        "protocol",
        "host",
        "port",
        "username",
        "password",
        "remark",
        "workspaceId",
        "createdAt",
        "updatedAt",
        "lastCheckAt",
        "lastCheckOk",
        "exitIp",
        "country",
        "region",
        "city",
        "timezone",
        "isp",
        "lat",
        "lon",
        "latencyMs",
        "lastError",
    ];
}

/// 对应 Go `model.go` 的 `type Group struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Group {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(default, rename = "color", deserialize_with = "crate::null_as_default")]
    pub color: String,
    #[serde(
        default,
        rename = "workspaceId",
        deserialize_with = "crate::null_as_default"
    )]
    pub workspace_id: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: i64,
}

impl Group {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "name",
        "color",
        "workspaceId",
        "createdAt",
        "updatedAt",
    ];
}

/// 对应 Go `model.go` 的 `type Settings struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(
        default,
        rename = "lockProxyFingerprint",
        skip_serializing_if = "Option::is_none"
    )]
    pub lock_proxy_fingerprint: Option<bool>,
    #[serde(
        default,
        rename = "developerMode",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub developer_mode: bool,
    #[serde(
        default,
        rename = "apiKey",
        deserialize_with = "crate::null_as_default"
    )]
    pub api_key: String,
    #[serde(
        default,
        rename = "apiAddr",
        deserialize_with = "crate::null_as_default"
    )]
    pub api_addr: String,
    #[serde(
        default,
        rename = "kernelPath",
        deserialize_with = "crate::null_as_default"
    )]
    pub kernel_path: String,
    #[serde(
        default,
        rename = "defaultOsType",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_os_type: String,
    #[serde(
        default,
        rename = "defaultCore",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_core: String,
    #[serde(
        default,
        rename = "headless",
        deserialize_with = "crate::null_as_default"
    )]
    pub headless: bool,
    #[serde(
        default,
        rename = "display",
        deserialize_with = "crate::null_as_default"
    )]
    pub display: String,
    #[serde(
        default,
        rename = "startPort",
        deserialize_with = "crate::null_as_default"
    )]
    pub start_port: i64,
    #[serde(
        default,
        rename = "verifyOnOpen",
        deserialize_with = "crate::null_as_default"
    )]
    pub verify_on_open: bool,
    #[serde(
        default,
        rename = "apiKeyCreatedAt",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub api_key_created_at: i64,
    #[serde(
        default,
        rename = "apiKeyLastUsedAt",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub api_key_last_used_at: i64,
    #[serde(
        default,
        rename = "theme",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub theme: String,
    #[serde(
        default,
        rename = "ipCheckService",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub ip_check_service: String,
    #[serde(
        default,
        rename = "cacheDir",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub cache_dir: String,
    #[serde(
        default,
        rename = "cleanCycle",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub clean_cycle: i64,
    #[serde(
        default,
        rename = "diskLimit",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub disk_limit: i64,
    #[serde(
        default,
        rename = "memoryLimit",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub memory_limit: i64,
    #[serde(
        default,
        rename = "autoStart",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub auto_start: bool,
    #[serde(
        default,
        rename = "language",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub language: String,
    #[serde(
        default,
        rename = "shortcut",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub shortcut: String,
    #[serde(
        default,
        rename = "defaultProxyEnabled",
        skip_serializing_if = "crate::is_false",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_enabled: bool,
    #[serde(
        default,
        rename = "defaultProxyProtocol",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_protocol: String,
    #[serde(
        default,
        rename = "defaultProxyHost",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_host: String,
    #[serde(
        default,
        rename = "defaultProxyPort",
        skip_serializing_if = "crate::is_zero_i64",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_port: i64,
    #[serde(
        default,
        rename = "defaultProxyUsername",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_username: String,
    #[serde(
        default,
        rename = "defaultProxyPassword",
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::null_as_default"
    )]
    pub default_proxy_password: String,
}

impl Settings {
    /// 禁止切换代理与指纹：缺省（None）视为开启。
    #[must_use]
    pub fn lock_proxy_fingerprint(&self) -> bool {
        self.lock_proxy_fingerprint.unwrap_or(true)
    }

    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "lockProxyFingerprint",
        "developerMode",
        "apiKey",
        "apiAddr",
        "kernelPath",
        "defaultOsType",
        "defaultCore",
        "headless",
        "display",
        "startPort",
        "verifyOnOpen",
        "apiKeyCreatedAt",
        "apiKeyLastUsedAt",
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

/// 对应 Go `model.go` 的 `type SyncState struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SyncState {
    #[serde(
        default,
        rename = "masterId",
        deserialize_with = "crate::null_as_default"
    )]
    pub master_id: String,
    #[serde(
        default,
        rename = "slaveIds",
        deserialize_with = "crate::null_to_empty"
    )]
    pub slave_ids: Vec<String>,
    #[serde(
        default,
        rename = "running",
        deserialize_with = "crate::null_as_default"
    )]
    pub running: bool,
    #[serde(
        default,
        rename = "columns",
        deserialize_with = "crate::null_as_default"
    )]
    pub columns: i64,
    #[serde(default, rename = "gap", deserialize_with = "crate::null_as_default")]
    pub gap: i64,
}

impl SyncState {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] =
        &["masterId", "slaveIds", "running", "columns", "gap"];
}

/// 对应 Go `model.go` 的 `type Relay struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Relay {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "host", deserialize_with = "crate::null_as_default")]
    pub host: String,
    #[serde(default, rename = "port", deserialize_with = "crate::null_as_default")]
    pub port: i64,
    #[serde(
        default,
        rename = "protocol",
        deserialize_with = "crate::null_as_default"
    )]
    pub protocol: String,
    #[serde(
        default,
        rename = "username",
        deserialize_with = "crate::null_as_default"
    )]
    pub username: String,
    #[serde(
        default,
        rename = "password",
        deserialize_with = "crate::null_as_default"
    )]
    pub password: String,
}

/// 由 `crate::relay_from_value` 解码：对应 Go `Relay.UnmarshalJSON` 的多形态输入。
impl<'de> Deserialize<'de> for Relay {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        crate::relay_from_value(&v).map_err(serde::de::Error::custom)
    }
}

impl Relay {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] =
        &["id", "host", "port", "protocol", "username", "password"];
}

/// 对应 Go `model.go` 的 `type NetworkState struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NetworkState {
    #[serde(default, rename = "mode", deserialize_with = "crate::null_as_default")]
    pub mode: String,
    #[serde(default, rename = "relay", deserialize_with = "crate::null_as_default")]
    pub relay: Relay,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: String,
}

impl NetworkState {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &["mode", "relay", "updatedAt"];
}

/// 对应 Go `rpa.go` 的 `type Step struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Step {
    #[serde(
        default,
        rename = "action",
        deserialize_with = "crate::null_as_default"
    )]
    pub action: String,
    #[serde(
        default,
        rename = "selector",
        deserialize_with = "crate::null_as_default"
    )]
    pub selector: String,
    #[serde(default, rename = "value", deserialize_with = "crate::null_as_default")]
    pub value: String,
    #[serde(default, rename = "url", deserialize_with = "crate::null_as_default")]
    pub url: String,
    #[serde(
        default,
        rename = "timeout",
        deserialize_with = "crate::null_as_default"
    )]
    pub timeout: i64,
}

impl Step {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] =
        &["action", "selector", "value", "url", "timeout"];
}

/// 对应 Go `rpa.go` 的 `type Script struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Script {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(
        default,
        rename = "description",
        deserialize_with = "crate::null_as_default"
    )]
    pub description: String,
    #[serde(default, rename = "steps", deserialize_with = "crate::null_to_empty")]
    pub steps: Vec<Step>,
    #[serde(
        default,
        rename = "onError",
        deserialize_with = "crate::null_as_default"
    )]
    pub on_error: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub updated_at: i64,
}

impl Script {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "name",
        "description",
        "steps",
        "onError",
        "createdAt",
        "updatedAt",
    ];
}

/// 对应 Go `rpa.go` 的 `type LogEntry struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LogEntry {
    #[serde(default, rename = "seq", deserialize_with = "crate::null_as_default")]
    pub seq: i64,
    #[serde(default, rename = "at", deserialize_with = "crate::null_as_default")]
    pub at: i64,
    #[serde(
        default,
        rename = "stepIndex",
        deserialize_with = "crate::null_as_default"
    )]
    pub step_index: i64,
    #[serde(
        default,
        rename = "action",
        deserialize_with = "crate::null_as_default"
    )]
    pub action: String,
    #[serde(default, rename = "ok", deserialize_with = "crate::null_as_default")]
    pub ok: bool,
    #[serde(
        default,
        rename = "message",
        deserialize_with = "crate::null_as_default"
    )]
    pub message: String,
    #[serde(default, rename = "value", deserialize_with = "crate::null_as_default")]
    pub value: String,
}

impl LogEntry {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] =
        &["seq", "at", "stepIndex", "action", "ok", "message", "value"];
}

/// 对应 Go `rpa.go` 的 `type Run struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Run {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(
        default,
        rename = "scriptId",
        deserialize_with = "crate::null_as_default"
    )]
    pub script_id: String,
    #[serde(
        default,
        rename = "windowId",
        deserialize_with = "crate::null_as_default"
    )]
    pub window_id: String,
    #[serde(
        default,
        rename = "status",
        deserialize_with = "crate::null_as_default"
    )]
    pub status: String,
    #[serde(default, rename = "logs", deserialize_with = "crate::null_to_empty")]
    pub logs: Vec<LogEntry>,
    #[serde(
        default,
        rename = "startedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub started_at: i64,
    #[serde(
        default,
        rename = "endedAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub ended_at: i64,
    #[serde(default, rename = "error", deserialize_with = "crate::null_as_default")]
    pub error: String,
}

impl Run {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "scriptId",
        "windowId",
        "status",
        "logs",
        "startedAt",
        "endedAt",
        "error",
    ];
}

/// 对应 Go `workspace.go` 的 `type Workspace struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(default, rename = "owner", deserialize_with = "crate::null_as_default")]
    pub owner: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
}

impl Workspace {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &["id", "name", "owner", "createdAt"];
}

/// 对应 Go `workspace.go` 的 `type Member struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Member {
    #[serde(default, rename = "id", deserialize_with = "crate::null_as_default")]
    pub id: String,
    #[serde(
        default,
        rename = "workspaceId",
        deserialize_with = "crate::null_as_default"
    )]
    pub workspace_id: String,
    #[serde(default, rename = "name", deserialize_with = "crate::null_as_default")]
    pub name: String,
    #[serde(default, rename = "role", deserialize_with = "crate::null_as_default")]
    pub role: String,
    #[serde(
        default,
        rename = "createdAt",
        deserialize_with = "crate::null_as_default"
    )]
    pub created_at: i64,
}

impl Member {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] =
        &["id", "workspaceId", "name", "role", "createdAt"];
}

/// 对应 Go `workspace.go` 的 `type Quota struct`。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Quota {
    #[serde(
        default,
        rename = "workspaceId",
        deserialize_with = "crate::null_as_default"
    )]
    pub workspace_id: String,
    #[serde(
        default,
        rename = "maxWindows",
        deserialize_with = "crate::null_as_default"
    )]
    pub max_windows: i64,
    #[serde(
        default,
        rename = "maxProxies",
        deserialize_with = "crate::null_as_default"
    )]
    pub max_proxies: i64,
    #[serde(
        default,
        rename = "usedWindows",
        deserialize_with = "crate::null_as_default"
    )]
    pub used_windows: i64,
    #[serde(
        default,
        rename = "usedProxies",
        deserialize_with = "crate::null_as_default"
    )]
    pub used_proxies: i64,
}

impl Quota {
    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "workspaceId",
        "maxWindows",
        "maxProxies",
        "usedWindows",
        "usedProxies",
    ];
}
