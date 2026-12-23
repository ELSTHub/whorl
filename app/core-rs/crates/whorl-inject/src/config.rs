//! 注入配置：`InjectConfig`（Go `inject.Config`）、`BuildConfig` 系列、逐字节兼容的 JSON 编码。

use serde::{Deserialize, Serialize};

use crate::backend::{self, Expected, Fingerprint, GPUAdapterInfo, Proxy, Voice, Window};
use crate::gofmt::{self, field_bool, field_int, field_str, field_u32};
use crate::hash::{hash3, rand_hex6, session_salt as random_session_salt};
use crate::timezone::offset_for_timezone_at;

/// 退化标记名（脚本没带 `markerKey` 时用它；名字中性，不带产品名）。
pub const DEFAULT_MARKER_KEY: &str = "__fpv1__";

/// 一次启动时已知的「代理出口经纬度」三态。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GeoPoint {
    /// 纬度。
    pub lat: f64,
    /// 经度。
    pub lon: f64,
    /// 是否拿到坐标（false = 不编造）。
    pub ok: bool,
}

/// 注入脚本的入参（Go `inject.Config`；字段顺序 = Go 结构体顺序 = JSON 键序）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InjectConfig {
    /// `navigator.platform`。
    pub platform: String,
    /// `navigator.userAgent`。
    pub user_agent: String,
    /// `navigator.vendor`。
    pub vendor: String,
    /// `navigator.appVersion`。
    pub app_version: String,
    /// `navigator.hardwareConcurrency`。
    pub hardware_concurrency: i64,
    /// `navigator.deviceMemory`。
    pub device_memory: i64,
    /// `navigator.languages`。
    pub languages: Vec<String>,
    /// `navigator.language`。
    pub language: String,
    /// `navigator.maxTouchPoints`。
    pub max_touch_points: i64,
    /// `screen.width`。
    pub screen_width: i64,
    /// `screen.height`。
    pub screen_height: i64,
    /// `screen.availWidth`。
    pub avail_width: i64,
    /// `screen.availHeight`。
    pub avail_height: i64,
    /// `screen.colorDepth`。
    pub color_depth: i64,
    /// `screen.pixelDepth`。
    pub pixel_depth: i64,
    /// `devicePixelRatio`。
    pub device_pixel_ratio: f64,
    /// `outerWidth`（窗口外框，与 `--window-size` 同源）。
    pub outer_width: i64,
    /// `outerHeight`。
    pub outer_height: i64,
    /// 目标时区名。
    pub timezone: String,
    /// 兜底偏移（JS `getTimezoneOffset()` 语义，分钟）。
    pub timezone_offset: i64,
    /// 非空 = 时区非法，脚本跳过 Date hook（`omitempty`）。
    #[serde(rename = "timezoneInvalid", skip_serializing_if = "String::is_empty")]
    pub timezone_invalid: String,
    /// WebGL `UNMASKED_VENDOR_WEBGL`。
    pub gpu_vendor: String,
    /// WebGL `UNMASKED_RENDERER_WEBGL`。
    pub gpu_renderer: String,
    /// canvas 噪声种子。
    pub canvas_seed: u32,
    /// audio 噪声种子。
    pub audio_seed: u32,
    /// clientRects 种子。
    pub rects_seed: u32,
    /// 每会话一次性随机盐（只进 canvas 噪声的哈希）。
    pub session_salt: u32,
    /// `canvasRandomSwitch`：每次读都抖。
    pub canvas_noise: bool,
    /// WebGL 开关。
    #[serde(rename = "webglOn")]
    pub web_gl_on: bool,
    /// audio 开关。
    pub audio_on: bool,
    /// clientRects 开关。
    pub rects_on: bool,
    /// `strip` | `rewrite` | `block` | `off`。
    #[serde(rename = "webRtcMode")]
    pub web_rtc_mode: String,
    /// 代理出口 IP（rewrite 模式回填）。
    #[serde(rename = "webRtcIp")]
    pub web_rtc_ip: String,
    /// 字体名数组。
    pub fonts: Vec<String>,
    /// 语音名数组。
    pub speech_voices: Vec<String>,
    /// `getVoices()` 完整条目。
    pub speech_voice_list: Vec<Voice>,
    /// `navigator.gpu` 存在性。
    #[serde(rename = "webGpuOn")]
    pub web_gpu_on: bool,
    /// `requestAdapter().info`。
    #[serde(rename = "webGpuInfo")]
    pub web_gpu_info: GPUAdapterInfo,
    /// `getPreferredCanvasFormat()` 覆盖值（空 = 原生）。
    pub web_gpu_format: String,
    /// `document.fonts.check()` 判定族名集合。
    pub font_families: Vec<String>,
    /// 字体列表是否为随机抽样。
    pub font_random: bool,
    /// `storage.estimate().quota` 字节。
    pub storage_quota_bytes: i64,
    /// `storage.estimate().usage` 字节。
    pub storage_usage_bytes: i64,
    /// 是否启用 storage 补丁。
    pub storage_estimate_on: bool,
    /// `permissions.query({name:'geolocation'}).state`。
    pub geo_state: String,
    /// 成功回调纬度。
    pub geo_lat: f64,
    /// 成功回调经度。
    pub geo_lon: f64,
    /// 是否有可用坐标。
    pub geo_valid: bool,
    /// 本次脚本的已注入标记名。
    pub marker_key: String,
    /// 调用栈身份标记（`//# sourceURL`）。
    pub source_tag: String,
}

impl InjectConfig {
    /// 序列化成 Go `json.Marshal(cfg)` 的逐字节形态（字段顺序 = 结构体声明顺序）。
    ///
    /// 浮点 NaN/Inf 时返回 `None`（Go 会报 `unsupported value`；调用方按 Go 的
    /// `ScriptForGeo` 兜底写成 `{}`）。
    #[must_use]
    pub fn to_json(&self) -> Option<String> {
        let mut o = String::with_capacity(4096);
        o.push('{');
        field_str(&mut o, "platform", &self.platform);
        o.push(',');
        field_str(&mut o, "userAgent", &self.user_agent);
        o.push(',');
        field_str(&mut o, "vendor", &self.vendor);
        o.push(',');
        field_str(&mut o, "appVersion", &self.app_version);
        o.push(',');
        field_int(&mut o, "hardwareConcurrency", self.hardware_concurrency);
        o.push(',');
        field_int(&mut o, "deviceMemory", self.device_memory);
        o.push(',');
        write_key(&mut o, "languages");
        gofmt::write_str_slice(&mut o, Some(&self.languages));
        o.push(',');
        field_str(&mut o, "language", &self.language);
        o.push(',');
        field_int(&mut o, "maxTouchPoints", self.max_touch_points);
        o.push(',');
        field_int(&mut o, "screenWidth", self.screen_width);
        o.push(',');
        field_int(&mut o, "screenHeight", self.screen_height);
        o.push(',');
        field_int(&mut o, "availWidth", self.avail_width);
        o.push(',');
        field_int(&mut o, "availHeight", self.avail_height);
        o.push(',');
        field_int(&mut o, "colorDepth", self.color_depth);
        o.push(',');
        field_int(&mut o, "pixelDepth", self.pixel_depth);
        o.push(',');
        write_key(&mut o, "devicePixelRatio");
        if !gofmt::write_float(&mut o, self.device_pixel_ratio) {
            return None;
        }
        o.push(',');
        field_int(&mut o, "outerWidth", self.outer_width);
        o.push(',');
        field_int(&mut o, "outerHeight", self.outer_height);
        o.push(',');
        field_str(&mut o, "timezone", &self.timezone);
        o.push(',');
        field_int(&mut o, "timezoneOffset", self.timezone_offset);
        if !self.timezone_invalid.is_empty() {
            o.push(',');
            field_str(&mut o, "timezoneInvalid", &self.timezone_invalid);
        }
        o.push(',');
        field_str(&mut o, "gpuVendor", &self.gpu_vendor);
        o.push(',');
        field_str(&mut o, "gpuRenderer", &self.gpu_renderer);
        o.push(',');
        field_u32(&mut o, "canvasSeed", self.canvas_seed);
        o.push(',');
        field_u32(&mut o, "audioSeed", self.audio_seed);
        o.push(',');
        field_u32(&mut o, "rectsSeed", self.rects_seed);
        o.push(',');
        field_u32(&mut o, "sessionSalt", self.session_salt);
        o.push(',');
        field_bool(&mut o, "canvasNoise", self.canvas_noise);
        o.push(',');
        field_bool(&mut o, "webglOn", self.web_gl_on);
        o.push(',');
        field_bool(&mut o, "audioOn", self.audio_on);
        o.push(',');
        field_bool(&mut o, "rectsOn", self.rects_on);
        o.push(',');
        field_str(&mut o, "webRtcMode", &self.web_rtc_mode);
        o.push(',');
        field_str(&mut o, "webRtcIp", &self.web_rtc_ip);
        o.push(',');
        write_key(&mut o, "fonts");
        gofmt::write_str_slice(&mut o, Some(&self.fonts));
        o.push(',');
        write_key(&mut o, "speechVoices");
        gofmt::write_str_slice(&mut o, Some(&self.speech_voices));
        o.push(',');
        write_key(&mut o, "speechVoiceList");
        o.push('[');
        for (i, v) in self.speech_voice_list.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push('{');
            field_str(&mut o, "name", &v.name);
            o.push(',');
            field_str(&mut o, "lang", &v.lang);
            o.push(',');
            field_str(&mut o, "voiceURI", &v.voice_uri);
            o.push(',');
            field_bool(&mut o, "localService", v.local);
            o.push(',');
            field_bool(&mut o, "default", v.default);
            o.push('}');
        }
        o.push(']');
        o.push(',');
        field_bool(&mut o, "webGpuOn", self.web_gpu_on);
        o.push(',');
        write_key(&mut o, "webGpuInfo");
        write_adapter(&mut o, &self.web_gpu_info);
        o.push(',');
        field_str(&mut o, "webGpuFormat", &self.web_gpu_format);
        o.push(',');
        write_key(&mut o, "fontFamilies");
        gofmt::write_str_slice(&mut o, Some(&self.font_families));
        o.push(',');
        field_bool(&mut o, "fontRandom", self.font_random);
        o.push(',');
        field_int(&mut o, "storageQuotaBytes", self.storage_quota_bytes);
        o.push(',');
        field_int(&mut o, "storageUsageBytes", self.storage_usage_bytes);
        o.push(',');
        field_bool(&mut o, "storageEstimateOn", self.storage_estimate_on);
        o.push(',');
        field_str(&mut o, "geoState", &self.geo_state);
        o.push(',');
        write_key(&mut o, "geoLat");
        if !gofmt::write_float(&mut o, self.geo_lat) {
            return None;
        }
        o.push(',');
        write_key(&mut o, "geoLon");
        if !gofmt::write_float(&mut o, self.geo_lon) {
            return None;
        }
        o.push(',');
        field_bool(&mut o, "geoValid", self.geo_valid);
        o.push(',');
        field_str(&mut o, "markerKey", &self.marker_key);
        o.push(',');
        field_str(&mut o, "sourceTag", &self.source_tag);
        o.push('}');
        Some(o)
    }
}

fn write_key(o: &mut String, key: &str) {
    gofmt::write_string(o, key);
    o.push(':');
}

fn write_adapter(o: &mut String, a: &GPUAdapterInfo) {
    o.push('{');
    field_str(o, "vendor", &a.vendor);
    o.push(',');
    field_str(o, "architecture", &a.architecture);
    o.push(',');
    field_str(o, "device", &a.device);
    o.push(',');
    field_str(o, "description", &a.description);
    o.push('}');
}

/// `GeoPointOf`：从代理记录取出口坐标；没代理 / 检测失败 / (0,0) 都返回 `ok=false`。
#[must_use]
pub fn geo_point_of(px: Option<&Proxy>) -> GeoPoint {
    let Some(px) = px else {
        return GeoPoint::default();
    };
    if !px.last_check_ok {
        return GeoPoint::default();
    }
    if px.lat == 0.0 && px.lon == 0.0 {
        return GeoPoint::default();
    }
    GeoPoint {
        lat: px.lat,
        lon: px.lon,
        ok: true,
    }
}

fn geo_state_of(assable: &str) -> String {
    match assable {
        whorl_model::location::DENY => "denied".to_string(),
        whorl_model::location::ALLOW => "granted".to_string(),
        _ => "prompt".to_string(),
    }
}

fn voices_for_config(w: &Window, fp: &Fingerprint) -> Vec<Voice> {
    let mut locale = w.language_view.clone();
    if locale.is_empty() {
        locale = fp.locale.clone();
    }
    if locale == fp.locale && !fp.voice_list.is_empty() {
        return fp.voice_list.clone();
    }
    backend::voices_for(&w.os_type, &locale)
}

fn fonts_for_config(w: &Window, fp: &Fingerprint) -> Vec<String> {
    if w.font_random_switch && !fp.fonts.is_empty() {
        return fp.fonts.clone();
    }
    backend::fonts_for(&w.os_type, fp.seed, false)
}

/// 会话盐：`canvasRandomSwitch` 关 → 0；开 → 随机（非 0）。
#[must_use]
pub fn session_salt_for(w: &Window) -> u32 {
    if !w.canvas_random_switch {
        return 0;
    }
    random_session_salt()
}

/// `storageEstimateFor`：按窗口声明算 `navigator.storage.estimate()` 的两个字节值。
#[must_use]
pub fn storage_estimate_for(w: &Window, fp: &Fingerprint) -> (i64, i64, bool) {
    let mb = if w.storage_quota <= 0 {
        10240
    } else {
        w.storage_quota
    };
    let quota = mb.saturating_mul(1024).saturating_mul(1024);
    let mut seed = fp.seed as u32;
    if seed == 0 {
        seed = w.seed as u32;
    }
    let pct = 3 + i64::from(hash3(seed, 0x5354_4f52u32 as i32, 0, 0) % 5);
    let mut usage = quota.saturating_mul(pct).saturating_add(50) / 100;
    if usage <= 0 {
        usage = 1;
        if usage <= 0 {
            usage = 1;
        }
    }
    (quota, usage, true)
}

/// 组装配置的公共实现；`marker_key/source_tag/salt` 由调用方决定（显式或随机）。
#[allow(clippy::too_many_arguments)]
fn assemble(
    w: &Window,
    fp: &Fingerprint,
    proxy_exit_ip: &str,
    proxy_geo: GeoPoint,
    now_unix: i64,
    marker_key: String,
    source_tag: String,
    salt: u32,
) -> InjectConfig {
    // 屏幕值一律走 `ExpectedOf(p, fp, 0)` 的同一份兜底（不在这里另写一份）。
    let exp0: Expected = backend::expected_of(w, fp, 0);
    let (ww, hh) = (exp0.screen_width, exp0.screen_height);
    let (avail_w, avail_h) = (exp0.avail_width, exp0.avail_height);
    let dpr = exp0.device_pixel_ratio;
    // outer* 与 `--window-size` 同源。
    let (ow, oh) = backend::window_size(w, fp);
    let mut vendor = "Google Inc.".to_string();
    let mut app_version = "5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
    if w.os_type == whorl_model::os_type::MACOS {
        app_version = "5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
    } else if w.os_type == whorl_model::os_type::LINUX {
        app_version = "5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
    }
    if !w.web_gl_switch {
        vendor = String::new();
    }
    let mut tz_name = w.timezone.clone();
    if tz_name.is_empty() {
        tz_name = fp.timezone.clone();
    }
    let (tz_offset, tz_invalid) = match offset_for_timezone_at(&tz_name, now_unix) {
        Ok(v) => (v, String::new()),
        Err(e) => (0, e.to_string()),
    };
    let exp: Expected = backend::expected_of(w, fp, tz_offset);
    let mut langs = exp.languages.clone();
    if langs.is_empty() {
        langs = vec!["en-US".to_string(), "en".to_string()];
    }
    let mut mode = "strip";
    match w.web_rtc.as_str() {
        whorl_model::webrtc::DISABLED => mode = "block",
        whorl_model::webrtc::REAL => mode = "off",
        whorl_model::webrtc::PROXY => mode = "strip",
        _ => {}
    }
    if mode != "off" && !proxy_exit_ip.is_empty() && w.web_rtc == whorl_model::webrtc::PROXY {
        mode = "rewrite";
    }
    let mut geo = GeoPoint::default();
    match w.location.as_str() {
        whorl_model::location::MANUAL => {
            if w.latitude != 0.0 || w.longitude != 0.0 {
                geo = GeoPoint {
                    lat: w.latitude,
                    lon: w.longitude,
                    ok: true,
                };
            }
        }
        whorl_model::location::AUTO_IP => {
            geo = proxy_geo;
        }
        _ => {}
    }
    let (quota_bytes, usage_bytes, estimate_on) = storage_estimate_for(w, fp);
    let voice_list = voices_for_config(w, fp);
    let font_families = backend::font_families_for(&fonts_for_config(w, fp));
    InjectConfig {
        platform: exp.platform.clone(),
        user_agent: exp.user_agent.clone(),
        vendor,
        app_version,
        hardware_concurrency: exp.cpu_cores,
        device_memory: exp.device_memory,
        languages: langs.clone(),
        language: langs.first().cloned().unwrap_or_default(),
        max_touch_points: exp.max_touch_points,
        screen_width: ww,
        screen_height: hh,
        avail_width: avail_w,
        avail_height: avail_h,
        color_depth: 24,
        pixel_depth: 24,
        device_pixel_ratio: dpr,
        outer_width: ow,
        outer_height: oh,
        timezone: exp.timezone.clone(),
        timezone_offset: tz_offset,
        timezone_invalid: tz_invalid,
        gpu_vendor: exp.gpu_vendor.clone(),
        gpu_renderer: exp.gpu_renderer.clone(),
        canvas_seed: fp.canvas_seed,
        audio_seed: fp.audio_seed,
        rects_seed: fp.rects_seed,
        session_salt: salt,
        canvas_noise: w.canvas_random_switch,
        web_gl_on: w.web_gl_switch,
        audio_on: true,
        rects_on: true,
        web_rtc_mode: mode.to_string(),
        web_rtc_ip: proxy_exit_ip.to_string(),
        fonts: fp.fonts.clone(),
        speech_voices: fp.speech_voices.clone(),
        speech_voice_list: voice_list,
        web_gpu_on: exp.web_gpu_on,
        web_gpu_info: exp.web_gpu.clone(),
        web_gpu_format: backend::web_gpu_format_for(&w.os_type),
        font_families,
        font_random: w.font_random_switch,
        storage_quota_bytes: quota_bytes,
        storage_usage_bytes: usage_bytes,
        storage_estimate_on: estimate_on,
        geo_state: geo_state_of(&w.location_assable),
        geo_lat: geo.lat,
        geo_lon: geo.lon,
        geo_valid: geo.ok,
        marker_key,
        source_tag,
    }
}

/// Go `BuildConfigWithGeo(..., now)`：全部随机值留空、由 [`render_with_marker`] 钉死，
/// 时区偏移用显式 `now`（unix 秒）保证 DST 状态可复现。
#[must_use]
pub fn config_for_geo(
    w: &Window,
    fp: &Fingerprint,
    proxy_exit_ip: &str,
    proxy_geo: GeoPoint,
    now: i64,
) -> InjectConfig {
    assemble(
        w,
        fp,
        proxy_exit_ip,
        proxy_geo,
        now,
        String::new(),
        String::new(),
        0,
    )
}

/// Go `BuildConfig(p, fp, exitIP)` 的确定性变体：无经纬度、显式 `now`。
#[must_use]
pub fn config_for(w: &Window, fp: &Fingerprint, now: i64) -> InjectConfig {
    config_for_geo(w, fp, "", GeoPoint::default(), now)
}

/// Go `BuildConfigWithGeo`：真实时钟 + 随机 markerKey / sourceTag / 会话盐。
#[must_use]
pub fn build_config_with_geo(
    w: &Window,
    fp: &Fingerprint,
    proxy_exit_ip: &str,
    proxy_geo: GeoPoint,
) -> InjectConfig {
    let now = unix_now();
    let salt = session_salt_for(w);
    let marker_key = new_marker_key();
    let source_tag = format!("nxsrc-{}", rand_hex6());
    assemble(
        w,
        fp,
        proxy_exit_ip,
        proxy_geo,
        now,
        marker_key,
        source_tag,
        salt,
    )
}

/// Go `BuildConfig(p, fp, exitIP)`。
#[must_use]
pub fn build_config(w: &Window, fp: &Fingerprint, proxy_exit_ip: &str) -> InjectConfig {
    build_config_with_geo(w, fp, proxy_exit_ip, GeoPoint::default())
}

/// 当前 unix 秒。
fn unix_now() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Go `NewMarkerKey`：`_nx` + 12 位十六进制。
#[must_use]
pub fn new_marker_key() -> String {
    format!("_nx{}", rand_hex6())
}
