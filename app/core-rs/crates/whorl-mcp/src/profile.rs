//! 高层指纹参数规格 → Whorl `Window` 的编译、校验与预览。
//!
//! 面向 AI 的参数（`FingerprintSpec`）只暴露语义化概念（seed / OS / CPU / 内存 / 屏幕预设 /
//! 语言 / 时区 / WebRTC / 品牌 / WebGL / 定位 / 内核类型等），由本模块统一映射到模型字段，
//! 再交给 `whorl_fpgen`、`whorl_consistency` 和 `whorl_model::Window::validate` 做与 HTTP
//! `POST /windows` 相同的派生、对齐与校验。
//!
//! 重要约束（如实告知调用方）：`aliasmode-chromium` 命令行层只消费一部分窗口字段（seed、
//! 宿主 OS 对齐、语言、时区、CPU/内存派生值、屏幕预设、噪声开关、WebRTC 策略等）；
//! `userAgent` 等手动覆盖字段在当前参数层不会进入 Chromium 命令行。所有结果都附带真实
//! `launchArgs`（或 MiniBlink 宿主计划）和 `effectiveness` 说明，避免 AI 误判。

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use whorl_model::{Proxy, Window, core_type, location, os_type, webrtc};

/// 高层指纹参数（AI 友好的 camelCase 入参）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FingerprintSpec {
    /// 环境名称；`update_window` 可省略。
    pub name: Option<String>,
    /// 备注（仅本机可见，不参与指纹）。
    pub remark: Option<String>,
    /// 操作系统 persona：`windows`（默认）/ `macos` / `linux`。
    /// 注意 aliasmode 159 强制对齐宿主 OS（跨 OS 会在启动参数里改为宿主平台）。
    pub os_type: Option<String>,
    /// 内核类型：`chrome`（aliasmode-chromium 159，默认）或 `miniblink`（Windows 嵌入式 DLL 兼容内核）。
    pub core_type: Option<String>,
    /// 派生种子（整数，非 0 最佳；不传则随机生成）。
    pub seed: Option<i64>,
    /// 浏览器品牌：`Chrome`（默认）/ `Edge` / `Opera` / `Vivaldi`。
    pub brand: Option<String>,
    /// 品牌版本号，如 `159.0.0.0`；缺省按品牌默认。
    pub brand_version: Option<String>,
    /// 手动 User-Agent（覆盖品牌派生）。注意：当前 aliasmode 参数层不输出 `--user-agent`。
    pub user_agent: Option<String>,
    /// CPU 逻辑核数（1..128）。
    pub cpu_cores: Option<i64>,
    /// 内存 GB 档位：1 / 2 / 4 / 8。
    pub device_memory: Option<i64>,
    /// 屏幕预设档位：`1920x1080` / `2560x1440` / `2048x1152` / `3840x2160` / `3840x2160@2`。
    /// 这是 aliasmode 参数层唯一直接下发的屏幕尺寸来源。
    pub screen_preset: Option<String>,
    /// 窗口外框宽（320..10000，影响启动窗口几何 `--window-size`）。
    pub window_width: Option<i64>,
    /// 窗口外框高（240..10000）。
    pub window_height: Option<i64>,
    /// 屏幕锚点：`TOP_LEFT` / `TOP_RIGHT` / `BOTTOM_LEFT` / `BOTTOM_RIGHT` / `LEFT` / `RIGHT` / `CUSTOM`。
    pub screen_location: Option<String>,
    /// 自定义坐标 X（配合 `screenLocation=CUSTOM`）。
    pub window_x: Option<i64>,
    /// 自定义坐标 Y（配合 `screenLocation=CUSTOM`）。
    pub window_y: Option<i64>,
    /// 语言（如 `en-US`、`zh-CN`、`de-DE`）。不传则按种子/时区派生。
    pub language: Option<String>,
    /// IANA 时区（如 `America/New_York`、`Asia/Shanghai`）。不传则按种子派生（绑定代理时按出口对齐）。
    pub timezone: Option<String>,
    /// 是否自动跟随代理出口调整时区（默认 true；显式给 `timezone` 时默认 false）。
    pub auto_timezone_from_proxy: Option<bool>,
    /// WebRTC 策略：`proxy`（按代理能力，默认）/ `disabled`（禁 UDP 候选）/ `real`（直连候选）。
    pub web_rtc: Option<String>,
    /// 是否开启 `--fingerprint-noise`（aliasmode 原生噪声总开关，默认 true；MiniBlink 不使用该 flag）。
    pub fingerprint_noise: Option<bool>,
    /// 最大触点数（0..10；`touchDevice` 辅助）。
    pub max_touch_points: Option<i64>,
    /// 触控形态：`auto` / `laptop` / `tablet`。
    pub touch_device_type: Option<String>,
    /// 地理定位策略：`ask`（原生询问，默认）/ `autoIp`（跟随代理出口）/ `manual`（手动经纬度）/ `deny`（拒绝）。
    pub location_mode: Option<String>,
    /// 手动纬度（`locationMode=manual` 时使用）。
    pub latitude: Option<f64>,
    /// 手动经度（`locationMode=manual` 时使用）。
    pub longitude: Option<f64>,
    /// WebGL 开关（false 时 `--disable-webgl`）。
    pub web_gl_enabled: Option<bool>,
    /// WebGL vendor 字符串（记录字段；当前参数层不输出 `--fingerprint-webgl-*`）。
    pub web_gl_vendor: Option<String>,
    /// WebGL renderer 字符串（记录字段）。
    pub web_gl_renderer: Option<String>,
    /// 启动页 URL（`https://...` 或 `about:blank`）。
    pub startup_url: Option<String>,
    /// 搜索引擎：`google` / `baidu` / `bing` / `yandex` / `duck`。
    pub search_engine: Option<String>,
    /// 是否无头：`true` / `false` / `null`（跟随全局设置）。
    pub headless: Option<bool>,
    /// 静音（false 时不输出 `--mute-audio`，默认 true 表示正常出声 → 不 mute）。
    pub audio_enabled: Option<bool>,
    /// 图片加载（false 时 `blink-settings imagesEnabled=false`）。
    pub images_enabled: Option<bool>,
    /// 忽略证书错误（仅显式 true 时输出 `--ignore-certificate-errors`）。
    pub ignore_tls_errors: Option<bool>,
    /// 便携 Cookie 开关（记录字段）。
    pub portable_cookies: Option<bool>,
    /// 分组 id 或分组名（不存在时报错，提示先创建分组）。
    pub group: Option<String>,
    /// 绑定的代理 id（与 `proxy` 内联配置二选一）。
    pub proxy_id: Option<String>,
    /// 内联代理参数（提供时自动创建/复用代理记录并绑定）。
    pub proxy: Option<ProxySpec>,
    /// 透传的底层 Window 字段覆盖（仅允许白名单键；在高层字段之后应用）。
    pub extra_fields: Option<MapObject>,
}

/// JSON 对象别名。
pub type MapObject = serde_json::Map<String, Value>;

/// 内联代理规格。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxySpec {
    /// 代理名称（可选，缺省自动生成）。
    pub name: Option<String>,
    /// 协议：`http` / `https` / `socks5` / `socks4`（默认 http）。
    pub protocol: Option<String>,
    /// 代理主机或 IP。
    pub host: String,
    /// 代理端口（1..65535）。
    pub port: i64,
    /// 代理用户名（可选）。
    pub username: Option<String>,
    /// 代理密码（可选；不会出现在任何返回结果里）。
    pub password: Option<String>,
}

/// 参数编译的中间产物（未写盘的 Window + 附属解析信息）。
#[derive(Debug, Clone)]
pub struct CompiledProfile {
    /// 编译后的 Window（已做默认值、对齐和校验；id 在新建时为空，由 Store 分配）。
    pub window: Window,
    /// 要绑定的已存在/新建代理记录（若内联 proxy 则需先写库）。
    pub inline_proxy: Option<ProxySpec>,
    /// 分组名称（若 `group` 给的是名字而非 id）。
    pub group_name_hint: Option<String>,
    /// 非致命提示（如跨 OS persona 在 aliasmode 下会被强制对齐、手动 UA 不进入启动参数等）。
    pub notes: Vec<String>,
}

/// 参数错误：字段名 + 人话原因，便于 AI 自我纠正。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpecError {
    /// 出错的入参字段（如 `deviceMemory`）。
    pub field: String,
    /// 原因。
    pub message: String,
}

impl std::fmt::Display for SpecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for SpecError {}

/// 允许通过 `extraFields` 透传的原生 Window 字段白名单。
///
/// 排除身份/运行时状态字段（id/seq/status/createdAt 等）和已由高层字段专门处理的易错字段，
/// 防止 AI 意外篡改只读状态。
pub const EXTRA_FIELD_ALLOWLIST: &[&str] = &[
    "platformId",
    "pluginId",
    "osVersion",
    "platformVersion",
    "coreVersion",
    "coreType",
    "userAgent",
    "userAgentManual",
    "languageView",
    "languageManual",
    "timezone",
    "timezoneManual",
    "autoTimezoneFromProxy",
    "locationAssable",
    "location",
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
    "deviceTlsErrorIgnoreSwitch",
    "seed",
    "canvasSeed",
    "cookieSeed",
    "clientRectsValue",
    "storageQuota",
    "taskbarHeight",
    "searchEngine",
    "portableCookies",
    "brand",
    "brandVersion",
    "audioSwitch",
    "pictureSwitch",
    "videoSwitch",
    "startupUrl",
    "linkEngine",
    "startupWorkbenchSwitch",
    "startupCacheCleanSwitch",
    "startupCookieCleanSwitch",
    "startupStorageCleanSwitch",
    "portableCookies",
    "headless",
    "screenPreset",
    "windowWidth",
    "windowHeight",
    "windowX",
    "windowY",
    "screenLocation",
];

fn default_brand_version(brand: &str) -> &'static str {
    match brand.trim() {
        "Edge" => "159.0.0.0",
        "Opera" => "118.0.0.0",
        "Vivaldi" => "6.9.3447.41",
        _ => "159.0.0.0",
    }
}

fn map_search_engine(v: &str) -> Option<&'static str> {
    match v.trim().to_ascii_lowercase().as_str() {
        "google" | "linkenginegoogle" => Some("linkEngineGoogle"),
        "baidu" | "linkenginebaidu" => Some("linkEngineBaidu"),
        "bing" | "linkenginebing" => Some("linkEngineBing"),
        "yandex" | "linkengineyandex" => Some("linkEngineYandex"),
        "duck" | "duckduckgo" | "linkengineduck" => Some("linkEngineDuck"),
        _ => None,
    }
}

fn map_webrtc(v: &str) -> Option<&'static str> {
    match v.trim().to_ascii_lowercase().as_str() {
        "proxy" | "webrtcproxy" => Some(webrtc::PROXY),
        "disabled" | "disable" | "block" | "webrtc_disabled" | "webrtcdisabled" => {
            Some(webrtc::DISABLED)
        }
        "real" | "direct" | "realip" | "webrtc_real" | "webrtc-real" => Some(webrtc::REAL),
        _ => None,
    }
}

fn map_location(v: &str) -> Option<(&'static str, &'static str)> {
    match v.trim().to_ascii_lowercase().as_str() {
        "autoip" | "autoipmatch" | "follow_proxy" | "followproxy" => {
            Some((location::ALLOW, location::AUTO_IP))
        }
        "manual" | "manual_location" | "manual_location_fixed" => {
            Some((location::ALLOW, location::MANUAL))
        }
        "ask" | "prompt" => Some((location::ASK, location::AUTO_IP)),
        "deny" | "block" => Some((location::DENY, location::AUTO_IP)),
        _ => None,
    }
}

pub(crate) fn random_seed() -> i64 {
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_ok() {
        let v = u64::from_le_bytes(b);
        // 1..=10_000_000_000 区间，纯正值，避开 0（0 在部分地方表示未指定）。
        return (v % 10_000_000_000) as i64 + 1;
    }
    whorl_model::now_millis().abs() % 10_000_000_000 + 1
}

/// 判断当前 `Window` 是否与传入字段的某个语义等价（用于 `extraFields` 的未知键检查）。
fn valid_extra_key(k: &str) -> bool {
    EXTRA_FIELD_ALLOWLIST.contains(&k) && Window::JSON_KEYS.contains(&k)
}

/// 把高层 `FingerprintSpec` 编译成 `Window`（支持新建或基于已有窗口局部更新）。
///
/// 顺序：基础默认/已有窗口 → seed 指纹派生（`whorl_fpgen::apply`）→ 高层字段映射 →
/// `extraFields` 白名单补丁（复用服务端 `apply_patch` 保证特殊字段逻辑一致）→ 代理查找与
/// 一致性对齐（`whorl_consistency::align`）→ 默认值补全与模型校验。
///
/// # Errors
/// 任一字段非法、代理不存在、分组不存在或模型校验失败时返回 [`SpecError`]。
pub fn compile_profile(
    base: Option<&Window>,
    spec: &FingerprintSpec,
    existing_window_id: Option<&str>,
    proxy_lookup: &dyn Fn(&str) -> Option<Proxy>,
    group_lookup: &dyn Fn(&str) -> Option<whorl_model::Group>,
) -> Result<CompiledProfile, SpecError> {
    let mut notes = Vec::new();
    let mut w = match base {
        Some(b) => b.clone(),
        None => {
            let os = spec.os_type.as_deref().unwrap_or(os_type::WINDOWS);
            whorl_model::defaults::default_window_fingerprint(os)
        }
    };
    if let Some(id) = existing_window_id {
        w.id = id.to_string();
    }

    // 1. OS 与种子：seed 变化或新建时派生基础指纹，保证所有 seed 相关字段自洽。
    if let Some(os) = &spec.os_type {
        let norm = os.trim().to_ascii_lowercase();
        if !matches!(
            norm.as_str(),
            os_type::WINDOWS | os_type::MACOS | os_type::LINUX
        ) {
            return Err(SpecError {
                field: "osType".into(),
                message: format!("必须是 windows|macos|linux，收到 {os:?}"),
            });
        }
        w.os_type = norm;
    }
    let seed_changed = match spec.seed {
        Some(s) => {
            if s == 0 {
                return Err(SpecError {
                    field: "seed".into(),
                    message: "seed 不能为 0（0 表示未指定；请传正整数）".into(),
                });
            }
            w.seed = s;
            true
        }
        None => {
            if base.is_none() {
                w.seed = random_seed();
                true
            } else {
                false
            }
        }
    };
    if seed_changed || base.is_none() {
        let fp = whorl_fpgen::generate(&w.os_type, w.seed);
        let saved_id = w.id.clone();
        let saved_name = w.name.clone();
        let saved_core_type = w.core_type.clone();
        whorl_fpgen::apply(&mut w, &fp);
        w.id = saved_id;
        w.name = saved_name;
        w.core_type = saved_core_type;
    }

    if let Some(name) = &spec.name {
        let n = name.trim();
        if n.is_empty() {
            return Err(SpecError {
                field: "name".into(),
                message: "环境名称不能为空".into(),
            });
        }
        w.name = n.to_string();
    }
    if base.is_none() && w.name.trim().is_empty() {
        w.name = format!("AI-Env-{}", w.seed);
    }
    if let Some(remark) = &spec.remark {
        w.remark = remark.clone();
    }

    // 2. 内核类型（与版本标签同步）。
    if let Some(ct) = &spec.core_type {
        let t = ct.trim().to_ascii_lowercase();
        if !matches!(t.as_str(), core_type::CHROME | core_type::MINIBLINK) {
            return Err(SpecError {
                field: "coreType".into(),
                message:
                    "AI 工具只支持 chrome（aliasmode-chromium）或 miniblink；forward 请用 HTTP API"
                        .into(),
            });
        }
        w.core_type = t;
        w.core_version = if w.core_type == core_type::MINIBLINK {
            "132.20250707.0.0".to_string()
        } else {
            whorl_kernel::default_version().to_string()
        };
    }
    if w.core_type == core_type::MINIBLINK {
        notes.push(
            "MiniBlink 内核：仅 Windows；宿主进程加载 mb132_x64.dll，无 CDP、无 Chrome 扩展，指纹引导脚本在文档就绪后执行。".to_string(),
        );
    }

    // 3. 品牌 / UA / CPU / 内存。
    if let Some(brand) = &spec.brand {
        let b = brand.trim();
        let canonical = match b.to_ascii_lowercase().as_str() {
            "chrome" => "Chrome",
            "edge" => "Edge",
            "opera" => "Opera",
            "vivaldi" => "Vivaldi",
            _ => {
                return Err(SpecError {
                    field: "brand".into(),
                    message: format!("brand 只支持 Chrome / Edge / Opera / Vivaldi，收到 {b:?}"),
                });
            }
        };
        w.brand = canonical.to_string();
        if spec.brand_version.is_none() {
            w.brand_version = default_brand_version(canonical).to_string();
        }
        w.user_agent = whorl_fpgen::derive_user_agent(&w.os_type, &w.brand, &w.brand_version);
        w.user_agent_manual = false;
    }
    if let Some(bv) = &spec.brand_version {
        w.brand_version = bv.trim().to_string();
        if spec.user_agent.is_none() {
            w.user_agent = whorl_fpgen::derive_user_agent(&w.os_type, &w.brand, &w.brand_version);
            w.user_agent_manual = false;
        }
    }
    if let Some(ua) = &spec.user_agent {
        let u = ua.trim();
        if u.is_empty() {
            w.user_agent_manual = false;
            w.user_agent = whorl_fpgen::derive_user_agent(&w.os_type, &w.brand, &w.brand_version);
        } else {
            w.user_agent = u.to_string();
            w.user_agent_manual = true;
        }
        if w.core_type != core_type::MINIBLINK {
            notes.push(
                "userAgent 手动覆盖：当前 aliasmode 参数层不输出 --user-agent，它只保存在环境记录中；需要改变实际下发的 UA 请改 seed 或 brand。".to_string(),
            );
        }
    }
    if let Some(cpu) = spec.cpu_cores {
        if !(1..=128).contains(&cpu) {
            return Err(SpecError {
                field: "cpuCores".into(),
                message: format!("必须在 1..128，收到 {cpu}"),
            });
        }
        w.device_cpu = cpu;
    }
    if let Some(mem) = spec.device_memory {
        if !matches!(mem, 1 | 2 | 4 | 8) {
            return Err(SpecError {
                field: "deviceMemory".into(),
                message: format!("只支持 1 / 2 / 4 / 8 档，收到 {mem}"),
            });
        }
        w.device_memory = mem;
    }

    // 4. 屏幕与窗口几何。
    if let Some(preset) = &spec.screen_preset {
        let k = preset.trim();
        if whorl_fpgen::screen_preset_dims(k).is_none() {
            return Err(SpecError {
                field: "screenPreset".into(),
                message: format!(
                    "屏幕预设 {k:?} 不存在，可选：{}",
                    whorl_fpgen::SCREEN_PRESETS
                        .iter()
                        .map(|s| s.key)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            });
        }
        w.screen_preset = Some(k.to_string());
    }
    if let Some(v) = spec.window_width {
        w.window_width = v;
    }
    if let Some(v) = spec.window_height {
        w.window_height = v;
    }
    if let Some(loc) = &spec.screen_location {
        let l = loc.trim().to_ascii_uppercase();
        let ok = matches!(
            l.as_str(),
            "CENTER"
                | "TOP_LEFT"
                | "TOP_RIGHT"
                | "BOTTOM_LEFT"
                | "BOTTOM_RIGHT"
                | "LEFT"
                | "RIGHT"
                | "CUSTOM"
        );
        if !ok {
            return Err(SpecError {
                field: "screenLocation".into(),
                message: "必须是 CENTER / TOP_LEFT / TOP_RIGHT / BOTTOM_LEFT / BOTTOM_RIGHT / LEFT / RIGHT / CUSTOM".into(),
            });
        }
        w.screen_location = l;
    }
    if let Some(v) = spec.window_x {
        w.window_x = v;
    }
    if let Some(v) = spec.window_y {
        w.window_y = v;
    }

    // 5. 语言与时区（用户显式给时区即视为锁定；显式给语言即视为锁定）。
    if let Some(tz) = &spec.timezone {
        w.timezone = tz.trim().to_string();
        w.timezone_manual = !w.timezone.is_empty();
    }
    if let Some(lang) = &spec.language {
        w.language_view = lang.trim().to_string();
        w.language_manual = !w.language_view.is_empty();
    }
    if let Some(auto) = spec.auto_timezone_from_proxy {
        w.set_auto_timezone(auto);
        if auto {
            w.timezone_manual = false;
        }
    }

    // 6. WebRTC / 噪声 / 触控 / 定位。
    if let Some(wr) = &spec.web_rtc {
        w.web_rtc = map_webrtc(wr)
            .ok_or_else(|| SpecError {
                field: "webRtc".into(),
                message: format!("必须是 proxy / disabled / real，收到 {wr:?}"),
            })?
            .to_string();
    }
    if let Some(noise) = spec.fingerprint_noise {
        w.fingerprint_noise = noise;
    }
    if let Some(tp) = spec.max_touch_points {
        if !(0..=10).contains(&tp) {
            return Err(SpecError {
                field: "maxTouchPoints".into(),
                message: format!("必须在 0..10，收到 {tp}"),
            });
        }
        w.max_touch_points = tp;
    }
    if let Some(td) = &spec.touch_device_type {
        let t = td.trim().to_ascii_lowercase();
        if !matches!(t.as_str(), "auto" | "laptop" | "tablet") {
            return Err(SpecError {
                field: "touchDeviceType".into(),
                message: "必须是 auto / laptop / tablet".into(),
            });
        }
        w.touch_device_type = t;
    }
    if let Some(lm) = &spec.location_mode {
        let (assable, mode) = map_location(lm).ok_or_else(|| SpecError {
            field: "locationMode".into(),
            message: format!("必须是 ask / autoIp / manual / deny，收到 {lm:?}"),
        })?;
        w.location_assable = assable.to_string();
        w.location = mode.to_string();
    }
    if let Some(lat) = spec.latitude {
        if !(-90.0..=90.0).contains(&lat) || !lat.is_finite() {
            return Err(SpecError {
                field: "latitude".into(),
                message: format!("纬度必须在 -90..90，收到 {lat}"),
            });
        }
        w.latitude = lat;
    }
    if let Some(lon) = spec.longitude {
        if !(-180.0..=180.0).contains(&lon) || !lon.is_finite() {
            return Err(SpecError {
                field: "longitude".into(),
                message: format!("经度必须在 -180..180，收到 {lon}"),
            });
        }
        w.longitude = lon;
    }
    if w.location == location::MANUAL && (w.latitude == 0.0 && w.longitude == 0.0) {
        notes.push(
            "locationMode=manual 但经纬度仍为 (0,0)，如需真实坐标请提供 latitude/longitude".into(),
        );
    }

    // 7. WebGL / 启动页 / 搜索 / 开关。
    if let Some(on) = spec.web_gl_enabled {
        w.web_gl_switch = on;
    }
    if let Some(v) = &spec.web_gl_vendor {
        w.web_gl_firm = v.clone();
    }
    if let Some(v) = &spec.web_gl_renderer {
        w.web_gl_version = v.clone();
    }
    if (spec.web_gl_vendor.is_some() || spec.web_gl_renderer.is_some())
        && w.core_type != core_type::MINIBLINK
    {
        notes.push(
            "webGlVendor/webGlRenderer 会保存在环境记录中，但当前 aliasmode 参数层不下发独立 WebGL flag；改 seed 可切换内核 GPU 档位。".to_string(),
        );
    }
    if let Some(u) = &spec.startup_url {
        w.startup_url = u.trim().to_string();
    }
    if let Some(se) = &spec.search_engine {
        w.link_engine = map_search_engine(se)
            .ok_or_else(|| SpecError {
                field: "searchEngine".into(),
                message: format!("必须是 google / baidu / bing / yandex / duck，收到 {se:?}"),
            })?
            .to_string();
    }
    if spec.headless.is_some() {
        w.headless = spec.headless;
    }
    if let Some(on) = spec.audio_enabled {
        w.audio_switch = on;
    }
    if let Some(on) = spec.images_enabled {
        w.picture_switch = on;
    }
    if let Some(on) = spec.ignore_tls_errors {
        w.device_tls_error_ignore_switch = on;
    }
    if let Some(pc) = spec.portable_cookies {
        w.portable_cookies = pc;
    }

    // 8. 分组与代理。
    let mut group_name_hint = None;
    if let Some(g) = &spec.group {
        let q = g.trim();
        if q.is_empty() {
            w.group_id.clear();
        } else if let Some(grp) = group_lookup(q) {
            w.group_id = grp.id;
            group_name_hint = Some(grp.name);
        } else {
            return Err(SpecError {
                field: "group".into(),
                message: format!(
                    "分组 {q:?} 不存在（传 id 或已存在的分组名；可先用 create_group 创建）"
                ),
            });
        }
    }
    let mut inline_proxy: Option<ProxySpec> = None;
    if let Some(pid) = &spec.proxy_id {
        let q = pid.trim();
        if q.is_empty() {
            w.proxy_id.clear();
        } else if let Some(px) = proxy_lookup(q) {
            w.proxy_id = px.id;
        } else {
            return Err(SpecError {
                field: "proxyId".into(),
                message: format!("代理 id {q:?} 不存在"),
            });
        }
    }
    if let Some(ps) = &spec.proxy {
        inline_proxy = Some(ps.clone());
    }

    // 9. extraFields 白名单补丁（复用服务端 apply_patch 的特殊字段语义）。
    if let Some(extra) = &spec.extra_fields {
        let mut normalized = serde_json::Map::new();
        for (k, v) in extra {
            let Some(canon) = canonical_extra_key(k) else {
                return Err(SpecError {
                    field: format!("extraFields.{k}"),
                    message: format!(
                        "不在允许的白名单内。可用字段：{}",
                        Window::JSON_KEYS.join(", ")
                    ),
                });
            };
            if !valid_extra_key(canon) {
                return Err(SpecError {
                    field: format!("extraFields.{k}"),
                    message: format!("字段 {canon} 不允许通过 extraFields 修改"),
                });
            }
            normalized.insert(canon.to_string(), v.clone());
        }
        whorl_launcher::window_patch::apply_patch(&mut w, &normalized);
    }

    w.validate_in_place().map_err(|e| SpecError {
        field: "window".into(),
        message: e.to_string(),
    })?;

    Ok(CompiledProfile {
        window: w,
        inline_proxy,
        group_name_hint,
        notes,
    })
}

fn canonical_extra_key(k: &str) -> Option<&'static str> {
    let kl = k.trim().to_ascii_lowercase();
    Window::JSON_KEYS
        .iter()
        .copied()
        .find(|canon| canon.to_ascii_lowercase() == kl)
}

/// 编译并应用内联代理（新建或复用同名同 host:port 记录），完成一致性对齐与最终校验。
pub fn finalize_with_proxy(
    mut w: Window,
    inline_proxy: Option<ProxySpec>,
    store: &whorl_store::Store,
    persist_proxy: bool,
) -> Result<
    (
        Window,
        Option<Proxy>,
        Option<String>,
        whorl_consistency::AlignResult,
    ),
    SpecError,
> {
    let mut created_proxy_id: Option<String> = None;
    let proxy: Option<Proxy> = if let Some(ps) = inline_proxy {
        // 先按 host/port/protocol/username 找已有代理，避免重复堆积。
        let want_proto = ps
            .protocol
            .as_deref()
            .unwrap_or("http")
            .to_ascii_lowercase();
        let existing = store.list_proxies().into_iter().find(|p| {
            p.host.eq_ignore_ascii_case(ps.host.trim())
                && p.port == ps.port
                && p.protocol.eq_ignore_ascii_case(&want_proto)
        });
        let p = match existing {
            Some(p) => p,
            None => {
                let mut p = Proxy {
                    name: ps
                        .name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| format!("MCP-Proxy-{}:{}", ps.host.trim(), ps.port)),
                    protocol: want_proto,
                    host: ps.host.clone(),
                    port: ps.port,
                    username: ps.username.clone().unwrap_or_default(),
                    password: ps.password.clone().unwrap_or_default(),
                    ..Proxy::default()
                };
                whorl_model::proxyvalidate::validate_proxy(&mut p).map_err(|e| SpecError {
                    field: "proxy".into(),
                    message: e,
                })?;
                if persist_proxy {
                    let saved = store.add_proxy(p).map_err(|e| SpecError {
                        field: "proxy".into(),
                        message: format!("保存代理失败: {e}"),
                    })?;
                    created_proxy_id = Some(saved.id.clone());
                    saved
                } else {
                    p
                }
            }
        };
        Some(p)
    } else if !w.proxy_id.is_empty() {
        store.get_proxy(&w.proxy_id)
    } else {
        None
    };

    if let Some(p) = &proxy {
        if !p.id.is_empty() {
            w.proxy_id = p.id.clone();
        }
    } else if !w.proxy_id.is_empty() {
        return Err(SpecError {
            field: "proxyId".into(),
            message: format!("绑定的代理 {} 不存在", w.proxy_id),
        });
    }

    let align = whorl_consistency::align(&mut w, proxy.as_ref());
    w.normalize_defaults();
    w.validate().map_err(|e| SpecError {
        field: "window".into(),
        message: e.to_string(),
    })?;
    Ok((w, proxy, created_proxy_id, align))
}

/// 解析内联代理（复用已有同 host/port/protocol 记录，或校验并分配新代理 ID，不写盘）。
///
/// 返回 `(resolved_proxy, pending_new_proxy)`：
/// - 复用已有代理时 `pending_new_proxy` 为 `None`；
/// - 需新建代理时 `pending_new_proxy` 为 `Some(p)`（已分配 `px_...` ID，待随窗口一起落盘）。
pub fn prepare_inline_proxy(
    inline_proxy: &ProxySpec,
    store: &whorl_store::Store,
) -> Result<(Proxy, Option<Proxy>), SpecError> {
    let want_proto = inline_proxy
        .protocol
        .as_deref()
        .unwrap_or("http")
        .to_ascii_lowercase();
    if let Some(existing) = store.list_proxies().into_iter().find(|p| {
        p.host.eq_ignore_ascii_case(inline_proxy.host.trim())
            && p.port == inline_proxy.port
            && p.protocol.eq_ignore_ascii_case(&want_proto)
    }) {
        return Ok((existing, None));
    }
    let mut p = Proxy {
        name: inline_proxy
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "MCP-Proxy-{}:{}",
                    inline_proxy.host.trim(),
                    inline_proxy.port
                )
            }),
        protocol: want_proto,
        host: inline_proxy.host.clone(),
        port: inline_proxy.port,
        username: inline_proxy.username.clone().unwrap_or_default(),
        password: inline_proxy.password.clone().unwrap_or_default(),
        ..Proxy::default()
    };
    whorl_model::proxyvalidate::validate_proxy(&mut p).map_err(|e| SpecError {
        field: "proxy".into(),
        message: e,
    })?;
    p.id = whorl_model::new_id("px").map_err(|e| SpecError {
        field: "proxy".into(),
        message: format!("生成代理 ID 失败: {e}"),
    })?;
    Ok((p.clone(), Some(p)))
}

/// 使用已解析好的内联代理（或窗口绑定的 `proxy_id`）完成对齐与校验，不触发任何写盘。
pub fn finalize_window_with_proxy(
    mut w: Window,
    resolved_inline_proxy: Option<&Proxy>,
    store: &whorl_store::Store,
) -> Result<(Window, Option<Proxy>, whorl_consistency::AlignResult), SpecError> {
    let proxy: Option<Proxy> = if let Some(p) = resolved_inline_proxy {
        Some(p.clone())
    } else if !w.proxy_id.is_empty() {
        store.get_proxy(&w.proxy_id)
    } else {
        None
    };

    if let Some(p) = &proxy {
        if !p.id.is_empty() {
            w.proxy_id = p.id.clone();
        }
    } else if !w.proxy_id.is_empty() {
        return Err(SpecError {
            field: "proxyId".into(),
            message: format!("绑定的代理 {} 不存在", w.proxy_id),
        });
    }

    let align = whorl_consistency::align(&mut w, proxy.as_ref());
    w.normalize_defaults();
    w.validate().map_err(|e| SpecError {
        field: "window".into(),
        message: e.to_string(),
    })?;
    Ok((w, proxy, align))
}

/// 计算预览参数：`launchArgs`（真实下发内核命令行）、期望指纹、自洽问题与生效说明。
#[must_use]
pub fn build_preview(w: &Window, proxy: Option<&Proxy>, home: &Path) -> Value {
    let is_mb = w.core_type == core_type::MINIBLINK;
    let exp = whorl_fpgen::expected_for(w);
    let fp = whorl_fpgen::from_window(w);
    let summary = whorl_consistency::summarize(w, proxy);
    let fpgen_problems = whorl_fpgen::validate(&fp);
    let screen_warnings = whorl_fpgen::screen_warnings(w, &fp);

    // 真实启动路径下的 route：走 `whorl_net::plan` 会触网或建 relay；离线预览用 direct/route 纯函数推导：
    // 绑定代理且有 host:port 时按 route.mode 组装 proxy-server；无代理则直连。
    let route = preview_route(proxy);
    let profile_dir = home.join(whorl_launcher::DIR_PROFILES).join(&w.id);
    let (launch_args, launch_bin, host_config_preview) = if is_mb {
        let args = vec![
            "__miniblink-host".to_string(),
            "--config".to_string(),
            profile_dir
                .join("miniblink-host.json")
                .to_string_lossy()
                .into_owned(),
        ];
        (args, "whorl".to_string(), Value::Null)
    } else {
        let opts = whorl_kernel::Opts {
            user_data_dir: profile_dir.clone(),
            headless: w.headless.unwrap_or(true),
            route: Some(route),
            fingerprint_noise: whorl_launcher::resolve_fingerprint_noise(w.fingerprint_noise),
            flavor: whorl_kernel::KernelFlavor::AliasModeChromium,
            ..whorl_kernel::Opts::default()
        };
        let core = whorl_kernel::args(w, proxy, &opts);
        (
            core,
            whorl_launcher::kernelpath::resolve_kernel()
                .to_string_lossy()
                .into_owned(),
            Value::Null,
        )
    };

    json!({
        "kernelFlavor": if is_mb { "miniblink" } else { "aliasmode-chromium" },
        "launchBin": launch_bin,
        "launchArgs": launch_args,
        "launchEnv": if is_mb { json!([]) } else { json!(whorl_kernel::env(w, &whorl_kernel::Opts { user_data_dir: profile_dir, headless: w.headless.unwrap_or(true), flavor: whorl_kernel::KernelFlavor::AliasModeChromium, ..whorl_kernel::Opts::default() })) },
        "expected": exp,
        "screenWarnings": screen_warnings,
        "fingerprintProblems": fpgen_problems,
        "consistency": serde_json::to_value(&summary).unwrap_or(Value::Null),
        "hostConfigPreview": host_config_preview,
    })
}

fn preview_route(proxy: Option<&Proxy>) -> whorl_kernel::Route {
    match proxy {
        Some(p) if !p.host.trim().is_empty() && p.port > 0 => {
            let scheme = match p.protocol.as_str() {
                "https" => "https",
                "socks5" | "socks5h" => "socks5",
                _ => "http",
            };
            whorl_kernel::Route {
                mode: "relay".to_string(),
                proxy_server: format!("{scheme}://{}:{}", p.host.trim(), p.port),
                source: "mcp-preview-proxy".to_string(),
                no_proxy: false,
            }
        }
        _ => whorl_kernel::Route {
            mode: "system".to_string(),
            proxy_server: String::new(),
            source: "mcp-preview-direct".to_string(),
            no_proxy: true,
        },
    }
}

/// 对外的 Window 摘要（隐藏不必要的大段同步字段，保留指纹与标识核心；不泄露代理密码）。
#[must_use]
pub fn window_summary(w: &Window, proxy: Option<&Proxy>) -> Value {
    let exp = whorl_fpgen::expected_for(w);
    json!({
        "id": w.id,
        "seq": w.seq,
        "name": w.name,
        "status": w.status,
        "remark": w.remark,
        "groupId": w.group_id,
        "osType": w.os_type,
        "coreType": w.core_type,
        "coreVersion": w.core_version,
        "seed": w.seed,
        "brand": w.brand,
        "brandVersion": w.brand_version,
        "userAgent": w.user_agent,
        "userAgentManual": w.user_agent_manual,
        "deviceCpu": w.device_cpu,
        "deviceMemory": w.device_memory,
        "screenPreset": w.screen_preset,
        "screen": {
            "width": exp.screen_width,
            "height": exp.screen_height,
            "devicePixelRatio": exp.device_pixel_ratio,
        },
        "windowGeometry": {
            "width": w.window_width,
            "height": w.window_height,
            "screenLocation": w.screen_location,
            "x": w.window_x,
            "y": w.window_y,
        },
        "languageView": w.language_view,
        "languageManual": w.language_manual,
        "timezone": w.timezone,
        "timezoneManual": w.timezone_manual,
        "autoTimezoneFromProxy": w.auto_timezone_on(),
        "webRtc": w.web_rtc,
        "fingerprintNoise": w.fingerprint_noise,
        "maxTouchPoints": w.max_touch_points,
        "touchDeviceType": w.touch_device_type,
        "locationMode": {
            "locationAssable": w.location_assable,
            "location": w.location,
            "latitude": w.latitude,
            "longitude": w.longitude,
        },
        "webGlSwitch": w.web_gl_switch,
        "webGlVendor": w.web_gl_firm,
        "webGlRenderer": w.web_gl_version,
        "headless": w.headless,
        "startupUrl": w.startup_url,
        "linkEngine": w.link_engine,
        "proxy": proxy.map(|p| json!({
            "id": p.id,
            "name": p.name,
            "protocol": p.protocol,
            "host": p.host,
            "port": p.port,
            "hasCredentials": !p.username.is_empty(),
            "timezone": p.timezone,
            "exitIp": p.exit_ip,
        })),
    })
}

/// 代理记录摘要（永不回传 password）。
#[must_use]
pub fn proxy_summary(p: &Proxy) -> Value {
    json!({
        "id": p.id,
        "name": p.name,
        "protocol": p.protocol,
        "host": p.host,
        "port": p.port,
        "hasUsername": !p.username.is_empty(),
        "hasPassword": !p.password.is_empty(),
        "remark": p.remark,
        "timezone": p.timezone,
        "exitIp": p.exit_ip,
        "lastCheckOk": p.last_check_ok,
    })
}

/// 解析窗口引用（支持 id、seq 字符串、唯一前缀、精确名称）。
pub fn resolve_window_ref(store: &whorl_store::Store, reference: &str) -> Result<Window, String> {
    let q = reference.trim();
    if q.is_empty() {
        return Err("请提供窗口 id、seq 或名称".to_string());
    }
    let all = store.list_windows();
    if let Some(w) = all.iter().find(|w| w.id == q) {
        return Ok(w.clone());
    }
    if let Ok(seq) = q.parse::<i64>()
        && let Some(w) = all.iter().find(|w| w.seq == seq)
    {
        return Ok(w.clone());
    }
    let by_name: Vec<&Window> = all.iter().filter(|w| w.name == q).collect();
    if by_name.len() == 1 {
        return Ok(by_name[0].clone());
    }
    let by_prefix: Vec<&Window> = all.iter().filter(|w| w.id.starts_with(q)).collect();
    if by_prefix.len() == 1 {
        return Ok(by_prefix[0].clone());
    }
    Err(format!(
        "找不到唯一匹配的窗口 {q:?}（精确 id / seq / 名称 / 唯一前缀均可）"
    ))
}
