//! 跨层指纹自洽性评估器（纯安全 Rust，零额外依赖）。
//!
//! 覆盖高风控站点（Google / Outlook 等）常用的五组跨层一致性对账：
//! 1. WebGL1 / WebGL2 ↔ WebGPU 厂商与架构一致性
//! 2. Client Hints HTTP 请求头 ↔ JS `navigator.userAgentData` / `navigator.userAgent` 一致性
//! 3. 时区 ↔ Intl ↔ `Date.getTimezoneOffset` ↔ `navigator.languages` ↔ `speechSynthesis.getVoices`
//! 4. 跨源 iframe 与顶层页面关键指纹字段一致性

use serde::{Deserialize, Serialize};

use crate::report::Item;

/// WebGL1 / WebGL2 上下文采集信息。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebGlSummary {
    pub vendor: Option<String>,
    pub renderer: Option<String>,
    pub max_texture_size: Option<i64>,
    pub max_renderbuffer_size: Option<i64>,
    pub error: Option<String>,
}

/// WebGPU `GPUAdapterInfo` 与关键限制摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebGpuSummary {
    pub available: bool,
    pub vendor: Option<String>,
    pub architecture: Option<String>,
    pub device: Option<String>,
    pub description: Option<String>,
    pub max_texture_dimension_2d: Option<i64>,
    #[serde(default)]
    pub features: Vec<String>,
    pub error: Option<String>,
}

/// 从 WebGL vendor/renderer 或 WebGPU vendor/architecture/description 归一化出 GPU 厂商家族。
#[must_use]
pub fn classify_gpu_vendor(text: &str) -> &'static str {
    let lower = text.to_ascii_lowercase();
    if lower.is_empty() {
        return "unknown";
    }
    if lower.contains("swiftshader")
        || lower.contains("llvmpipe")
        || lower.contains("lavapipe")
        || lower.contains("microsoft basic render")
        || lower.contains("mesa offscreen")
        || lower.contains("software")
        || has_word(&lower, "warp")
    {
        return "software";
    }
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("quadro")
        || lower.contains("tesla")
        || has_word(&lower, "rtx")
        || has_word(&lower, "gtx")
        || lower.contains("turing")
        || lower.contains("ampere")
        || lower.contains("blackwell")
        || lower.contains("pascal")
        || lower.contains("maxwell")
        || has_word(&lower, "ada")
        || has_word(&lower, "hopper")
    {
        return "nvidia";
    }
    if lower.contains("radeon")
        || lower.contains("rdna")
        || lower.contains("polaris")
        || lower.contains("vega")
        || has_word(&lower, "amd")
        || has_word(&lower, "ati")
        || has_word(&lower, "gcn")
    {
        return "amd";
    }
    if lower.contains("intel")
        || lower.contains("iris")
        || lower.contains("uhd graphics")
        || lower.contains("hd graphics")
        || has_word(&lower, "uhd")
        || has_word(&lower, "arc")
        || lower.contains("gen-")
    {
        return "intel";
    }
    if lower.contains("apple") {
        return "apple";
    }
    if lower.contains("qualcomm") || lower.contains("adreno") {
        return "qualcomm";
    }
    if lower.contains("mali") || has_word(&lower, "arm") {
        return "arm";
    }
    "unknown"
}

fn has_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nbytes = needle.as_bytes();
    if nbytes.is_empty() || nbytes.len() > bytes.len() {
        return false;
    }
    for i in 0..=bytes.len() - nbytes.len() {
        if &bytes[i..i + nbytes.len()] == nbytes {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok =
                i + nbytes.len() == bytes.len() || !bytes[i + nbytes.len()].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

/// 评估 WebGL1 / WebGL2 与 WebGPU 跨层一致性。
#[must_use]
pub fn evaluate_webgl_webgpu_consistency(
    webgl1: &WebGlSummary,
    webgl2: Option<&WebGlSummary>,
    webgpu: &WebGpuSummary,
) -> Item {
    let mut issues: Vec<String> = Vec::new();

    if let Some(gl2) = webgl2
        && gl2.error.is_none()
        && webgl1.error.is_none()
    {
        if webgl1.vendor != gl2.vendor {
            issues.push(format!(
                "WebGL1/WebGL2 vendor mismatch: gl1={:?} gl2={:?}",
                webgl1.vendor, gl2.vendor
            ));
        }
        if webgl1.renderer != gl2.renderer {
            issues.push(format!(
                "WebGL1/WebGL2 renderer mismatch: gl1={:?} gl2={:?}",
                webgl1.renderer, gl2.renderer
            ));
        }
        if let (Some(t1), Some(t2)) = (webgl1.max_texture_size, gl2.max_texture_size)
            && t1 != t2
        {
            issues.push(format!(
                "WebGL1/WebGL2 MAX_TEXTURE_SIZE mismatch: gl1={t1} gl2={t2}"
            ));
        }
    }

    let gl_combined = format!(
        "{} {}",
        webgl1.vendor.as_deref().unwrap_or(""),
        webgl1.renderer.as_deref().unwrap_or("")
    );
    let gl_family = classify_gpu_vendor(&gl_combined);

    let gpu_combined = format!(
        "{} {} {} {}",
        webgpu.vendor.as_deref().unwrap_or(""),
        webgpu.architecture.as_deref().unwrap_or(""),
        webgpu.device.as_deref().unwrap_or(""),
        webgpu.description.as_deref().unwrap_or("")
    );
    let gpu_family = classify_gpu_vendor(&gpu_combined);

    if webgpu.available
        && webgpu.error.is_none()
        && gl_family != "unknown"
        && gpu_family != "unknown"
        && gl_family != gpu_family
    {
        issues.push(format!(
            "WebGL vendor family ({gl_family}) contradicts WebGPU adapter ({gpu_family}): gl={:?}, gpu_vendor={:?}, gpu_arch={:?}",
            webgl1.renderer, webgpu.vendor, webgpu.architecture
        ));
    }

    let detail = if !issues.is_empty() {
        issues.join(" | ")
    } else if !webgpu.available {
        format!(
            "webgl-family={gl_family}, webgpu unavailable ({})",
            webgpu.error.as_deref().unwrap_or("no adapter")
        )
    } else {
        format!(
            "webgl-family={gl_family}, webgpu-family={gpu_family} (vendor={}, arch={}) consistent",
            webgpu.vendor.as_deref().unwrap_or(""),
            webgpu.architecture.as_deref().unwrap_or("")
        )
    };

    Item {
        id: "webgl.webgpu.consistency".to_string(),
        ok: issues.is_empty(),
        detail,
    }
}

/// 单个 UA-CH 品牌条目（如 `("Chromium", "159")`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandVersion {
    pub brand: String,
    pub version: String,
}

/// 服务端捕获到的 Client Hints 与 UA HTTP 请求头。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpClientHints {
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub sec_ch_ua: Option<String>,
    pub sec_ch_ua_mobile: Option<String>,
    pub sec_ch_ua_platform: Option<String>,
    pub sec_ch_ua_platform_version: Option<String>,
    pub sec_ch_ua_arch: Option<String>,
    pub sec_ch_ua_model: Option<String>,
    pub sec_ch_ua_full_version_list: Option<String>,
}

/// JS 侧 `navigator.userAgentData` + `getHighEntropyValues(...)` 读回结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsUserAgentData {
    pub user_agent: String,
    pub mobile: Option<bool>,
    pub platform: Option<String>,
    pub platform_version: Option<String>,
    pub architecture: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub brands: Vec<BrandVersion>,
    #[serde(default)]
    pub full_version_list: Vec<BrandVersion>,
}

/// 去掉 RFC 8941 Structured Field 字符串两端的双引号并反转义 `\"` / `\\`。
#[must_use]
pub fn unquote_sf_string(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 解析 `Sec-CH-UA` / `Sec-CH-UA-Full-Version-List` 头部为有序的 `(brand, version)` 列表。
#[must_use]
pub fn parse_sec_ch_ua_brands(header: &str) -> Vec<BrandVersion> {
    let mut out = Vec::new();
    let mut in_quotes = false;
    let mut escaped = false;
    let mut start = 0usize;
    let mut parts: Vec<&str> = Vec::new();

    for (idx, ch) in header.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                parts.push(&header[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= header.len() {
        parts.push(&header[start..]);
    }

    for part in parts {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((brand_part, rest)) = p.split_once(';') {
            let brand = unquote_sf_string(brand_part);
            let mut version = String::new();
            for param in rest.split(';') {
                let param = param.trim();
                if let Some(v) = param.strip_prefix("v=") {
                    version = unquote_sf_string(v);
                    break;
                }
            }
            if !brand.is_empty() {
                out.push(BrandVersion { brand, version });
            }
        }
    }
    out
}

fn extract_chrome_major_from_ua(ua: &str) -> Option<&str> {
    let idx = ua.find("Chrome/")?;
    let rest = &ua[idx + "Chrome/".len()..];
    let major = rest.split('.').next()?;
    if !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit()) {
        Some(major)
    } else {
        None
    }
}

/// 评估 HTTP `Sec-CH-UA-*` / `User-Agent` 与 JS `navigator.userAgentData` / `navigator.userAgent` 一致性。
#[must_use]
pub fn evaluate_client_hints_parity(http: &HttpClientHints, js: &JsUserAgentData) -> Item {
    let mut issues: Vec<String> = Vec::new();

    if http
        .user_agent
        .as_deref()
        .is_none_or(|ua| ua.trim().is_empty())
    {
        issues.push("HTTP capture unavailable: missing User-Agent".into());
    }
    if let Some(http_ua) = http.user_agent.as_deref()
        && !http_ua.is_empty()
        && !js.user_agent.is_empty()
        && http_ua != js.user_agent
    {
        issues.push(format!(
            "User-Agent HTTP vs JS mismatch: http={http_ua:?} js={:?}",
            js.user_agent
        ));
    }

    if let (Some(h_plat), Some(j_plat)) =
        (http.sec_ch_ua_platform.as_deref(), js.platform.as_deref())
    {
        let hp = unquote_sf_string(h_plat);
        if hp != j_plat {
            issues.push(format!(
                "Sec-CH-UA-Platform mismatch: http={hp:?} js={j_plat:?}"
            ));
        }
    }

    if let (Some(h_pv), Some(j_pv)) = (
        http.sec_ch_ua_platform_version.as_deref(),
        js.platform_version.as_deref(),
    ) {
        let hpv = unquote_sf_string(h_pv);
        if hpv != j_pv {
            issues.push(format!(
                "Sec-CH-UA-Platform-Version mismatch: http={hpv:?} js={j_pv:?}"
            ));
        }
    }

    if let (Some(h_arch), Some(j_arch)) =
        (http.sec_ch_ua_arch.as_deref(), js.architecture.as_deref())
    {
        let ha = unquote_sf_string(h_arch);
        if ha != j_arch {
            issues.push(format!(
                "Sec-CH-UA-Arch mismatch: http={ha:?} js={j_arch:?}"
            ));
        }
    }

    if let (Some(h_model), Some(j_model)) = (http.sec_ch_ua_model.as_deref(), js.model.as_deref()) {
        let hm = unquote_sf_string(h_model);
        if hm != j_model {
            issues.push(format!(
                "Sec-CH-UA-Model mismatch: http={hm:?} js={j_model:?}"
            ));
        }
    }

    if let (Some(h_mob), Some(j_mob)) = (http.sec_ch_ua_mobile.as_deref(), js.mobile) {
        let expected = if j_mob { "?1" } else { "?0" };
        if h_mob.trim() != expected {
            issues.push(format!(
                "Sec-CH-UA-Mobile mismatch: http={:?} js={expected:?}",
                h_mob.trim()
            ));
        }
    }

    if let Some(h_ua) = http.sec_ch_ua.as_deref()
        && !js.brands.is_empty()
    {
        let parsed = parse_sec_ch_ua_brands(h_ua);
        if parsed != js.brands {
            issues.push(format!(
                "Sec-CH-UA brands mismatch: http={parsed:?} js={:?}",
                js.brands
            ));
        }
    }

    if let Some(h_fvl) = http.sec_ch_ua_full_version_list.as_deref()
        && !js.full_version_list.is_empty()
    {
        let parsed = parse_sec_ch_ua_brands(h_fvl);
        if parsed != js.full_version_list {
            issues.push(format!(
                "Sec-CH-UA-Full-Version-List mismatch: http={parsed:?} js={:?}",
                js.full_version_list
            ));
        }
    }

    // Cross-check UA Chrome major version vs Chromium brand version
    if let Some(ua_major) = extract_chrome_major_from_ua(&js.user_agent)
        && let Some(chromium_brand) = js
            .brands
            .iter()
            .find(|b| b.brand == "Chromium" || b.brand == "Google Chrome")
        && !chromium_brand.version.is_empty()
        && chromium_brand.version != ua_major
    {
        issues.push(format!(
            "UA Chrome/{ua_major} contradicts userAgentData brand {}={}",
            chromium_brand.brand, chromium_brand.version
        ));
    }

    // Cross-check UA OS vs userAgentData.platform
    if let Some(plat) = js.platform.as_deref()
        && !plat.is_empty()
        && !js.user_agent.is_empty()
    {
        let ua_lower = js.user_agent.to_ascii_lowercase();
        let p_lower = plat.to_ascii_lowercase();
        let os_conflict = (ua_lower.contains("windows") && p_lower != "windows")
            || ((ua_lower.contains("mac os x") || ua_lower.contains("macintosh"))
                && p_lower != "macos")
            || (ua_lower.contains("linux") && !ua_lower.contains("android") && p_lower != "linux");
        if os_conflict {
            issues.push(format!(
                "navigator.userAgent OS contradicts userAgentData.platform={plat:?}"
            ));
        }
    }

    let detail = if issues.is_empty() {
        format!(
            "HTTP Client Hints & User-Agent agree with JS userAgentData (platform={}, arch={})",
            js.platform.as_deref().unwrap_or("n/a"),
            js.architecture.as_deref().unwrap_or("n/a")
        )
    } else {
        issues.join(" | ")
    };

    Item {
        id: "clienthints.parity".to_string(),
        ok: issues.is_empty(),
        detail,
    }
}

/// 单个 `speechSynthesis.getVoices()` 采样。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSample {
    pub name: String,
    pub lang: String,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub local_service: bool,
}

/// 时区 / 语言 / Intl / 语音跨层检查输入。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocaleTimezoneInput {
    pub ua_os: String,
    pub intl_time_zone: String,
    pub intl_locale: String,
    pub date_timezone_offset: i32,
    pub expected_timezone_offset: Option<i32>,
    pub navigator_language: String,
    #[serde(default)]
    pub navigator_languages: Vec<String>,
    pub http_accept_language: Option<String>,
    #[serde(default)]
    pub voices: Vec<VoiceSample>,
}

fn primary_lang(tag: &str) -> String {
    tag.trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// 评估 Timezone ↔ Intl ↔ Languages ↔ Voices 跨层自洽性。
#[must_use]
pub fn evaluate_locale_timezone_consistency(input: &LocaleTimezoneInput) -> Item {
    let mut issues: Vec<String> = Vec::new();

    if input.intl_time_zone.trim().is_empty() {
        issues.push("Intl timeZone is empty".to_string());
    }

    if let Some(expected) = input.expected_timezone_offset
        && (input.date_timezone_offset - expected).abs() > 1
    {
        issues.push(format!(
            "Date.getTimezoneOffset()={} contradicts Intl timeZone {} (expected offset={expected})",
            input.date_timezone_offset, input.intl_time_zone
        ));
    }

    let nav_primary = primary_lang(&input.navigator_language);
    let intl_primary = primary_lang(&input.intl_locale);

    if let Some(first_lang) = input.navigator_languages.first()
        && !input.navigator_language.is_empty()
        && !first_lang.eq_ignore_ascii_case(&input.navigator_language)
    {
        issues.push(format!(
            "navigator.language={:?} differs from navigator.languages[0]={first_lang:?}",
            input.navigator_language
        ));
    }

    if !nav_primary.is_empty() && !intl_primary.is_empty() && nav_primary != intl_primary {
        issues.push(format!(
            "Intl locale {:?} (primary={intl_primary}) contradicts navigator.language {:?} (primary={nav_primary})",
            input.intl_locale, input.navigator_language
        ));
    }

    if let Some(al) = input.http_accept_language.as_deref() {
        let first_al = al
            .split(',')
            .next()
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let al_primary = primary_lang(first_al);
        if !al_primary.is_empty() && !nav_primary.is_empty() && al_primary != nav_primary {
            issues.push(format!(
                "HTTP Accept-Language primary={al_primary:?} contradicts navigator.language primary={nav_primary:?}"
            ));
        }
    }

    if !input.voices.is_empty() {
        let os = input.ua_os.to_ascii_lowercase();
        let has_ms_voice = input
            .voices
            .iter()
            .any(|v| v.name.to_ascii_lowercase().starts_with("microsoft "));
        let has_apple_voice = input
            .voices
            .iter()
            .any(|v| v.name.to_ascii_lowercase().contains("com.apple."));

        if os == "macos" && has_ms_voice {
            issues.push("macOS UA but speechSynthesis exposes Microsoft SAPI voices".to_string());
        } else if os == "linux" && (has_ms_voice || has_apple_voice) {
            issues.push(
                "Linux UA but speechSynthesis exposes Windows/macOS platform voices".to_string(),
            );
        } else if os == "windows" && has_apple_voice {
            issues.push("Windows UA but speechSynthesis exposes Apple voices".to_string());
        }

        if !nav_primary.is_empty() {
            let any_matching_lang = input
                .voices
                .iter()
                .any(|v| primary_lang(&v.lang) == nav_primary);
            if !any_matching_lang {
                issues.push(format!(
                    "none of {} speechSynthesis voices match navigator.language primary={nav_primary:?}",
                    input.voices.len()
                ));
            }
        }
    }

    let detail = if issues.is_empty() {
        format!(
            "tz={} (offset={}), intlLocale={}, navLang={}, voices={}",
            input.intl_time_zone,
            input.date_timezone_offset,
            input.intl_locale,
            input.navigator_language,
            input.voices.len()
        )
    } else {
        issues.join(" | ")
    };

    Item {
        id: "locale.timezone.consistency".to_string(),
        ok: issues.is_empty(),
        detail,
    }
}

/// 跨源 iframe 与顶层页的关键属性快照。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossOriginSnapshot {
    pub origin: String,
    pub user_agent: String,
    pub platform: String,
    pub language: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub hardware_concurrency: Option<i64>,
    pub time_zone: String,
    pub locale: String,
    pub tz_offset: i32,
    pub screen_width: i64,
    pub screen_height: i64,
    pub device_pixel_ratio: f64,
    pub ua_ch_platform: Option<String>,
    pub ua_ch_platform_version: Option<String>,
    pub webgl1_renderer: Option<String>,
    pub webgl2_renderer: Option<String>,
}

/// 评估跨源 iframe 与顶层页面的一致性。
#[must_use]
pub fn evaluate_cross_origin_iframe_consistency(
    top: &CrossOriginSnapshot,
    frame: &CrossOriginSnapshot,
) -> Item {
    let mut issues: Vec<String> = Vec::new();

    if !top.origin.is_empty() && !frame.origin.is_empty() && top.origin == frame.origin {
        issues.push(format!(
            "cross-origin iframe was not isolated: same origin {}",
            top.origin
        ));
    }
    if top.user_agent != frame.user_agent {
        issues.push(format!(
            "UA mismatch: top={:?} xorigin={:?}",
            top.user_agent, frame.user_agent
        ));
    }
    if top.platform != frame.platform {
        issues.push(format!(
            "platform mismatch: top={:?} xorigin={:?}",
            top.platform, frame.platform
        ));
    }
    if top.language != frame.language || top.languages != frame.languages {
        issues.push(format!(
            "languages mismatch: top={:?}/{:?} xorigin={:?}/{:?}",
            top.language, top.languages, frame.language, frame.languages
        ));
    }
    if top.hardware_concurrency != frame.hardware_concurrency {
        issues.push(format!(
            "hardwareConcurrency mismatch: top={:?} xorigin={:?}",
            top.hardware_concurrency, frame.hardware_concurrency
        ));
    }
    if top.time_zone != frame.time_zone || top.tz_offset != frame.tz_offset {
        issues.push(format!(
            "timezone mismatch: top={}/{} xorigin={}/{}",
            top.time_zone, top.tz_offset, frame.time_zone, frame.tz_offset
        ));
    }
    if top.locale != frame.locale {
        issues.push(format!(
            "Intl locale mismatch: top={:?} xorigin={:?}",
            top.locale, frame.locale
        ));
    }
    if top.screen_width != frame.screen_width
        || top.screen_height != frame.screen_height
        || (top.device_pixel_ratio - frame.device_pixel_ratio).abs() > 0.001
    {
        issues.push(format!(
            "screen/dpr mismatch: top={}x{}@{} xorigin={}x{}@{}",
            top.screen_width,
            top.screen_height,
            top.device_pixel_ratio,
            frame.screen_width,
            frame.screen_height,
            frame.device_pixel_ratio
        ));
    }
    if top.ua_ch_platform != frame.ua_ch_platform
        || top.ua_ch_platform_version != frame.ua_ch_platform_version
    {
        issues.push(format!(
            "UA-CH mismatch: top={:?}/{:?} xorigin={:?}/{:?}",
            top.ua_ch_platform,
            top.ua_ch_platform_version,
            frame.ua_ch_platform,
            frame.ua_ch_platform_version
        ));
    }
    if top.webgl1_renderer != frame.webgl1_renderer {
        issues.push(format!(
            "WebGL1 renderer mismatch: top={:?} xorigin={:?}",
            top.webgl1_renderer, frame.webgl1_renderer
        ));
    }
    if top.webgl2_renderer != frame.webgl2_renderer {
        issues.push(format!(
            "WebGL2 renderer mismatch: top={:?} xorigin={:?}",
            top.webgl2_renderer, frame.webgl2_renderer
        ));
    }

    let detail = if issues.is_empty() {
        format!(
            "cross-origin iframe ({} vs {}) matches navigator/UA-CH/timezone/screen/WebGL1+2",
            top.origin, frame.origin
        )
    } else {
        issues.join(" | ")
    };

    Item {
        id: "iframe.crossorigin.consistency".to_string(),
        ok: issues.is_empty(),
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_vendor_classification_covers_major_vendors() {
        assert_eq!(
            classify_gpu_vendor(
                "Google Inc. (NVIDIA) ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11)"
            ),
            "nvidia"
        );
        assert_eq!(classify_gpu_vendor("nvidia turing"), "nvidia");
        assert_eq!(
            classify_gpu_vendor("ANGLE (AMD, AMD Radeon RX 7800 XT)"),
            "amd"
        );
        assert_eq!(classify_gpu_vendor("amd rdna-3"), "amd");
        assert_eq!(
            classify_gpu_vendor("ANGLE (Intel, Intel(R) UHD Graphics 770)"),
            "intel"
        );
        assert_eq!(classify_gpu_vendor("apple metal-3"), "apple");
        assert_eq!(classify_gpu_vendor("Google SwiftShader"), "software");
        assert_eq!(classify_gpu_vendor("unknown custom"), "unknown");
    }

    #[test]
    fn webgl_webgpu_consistency_detects_spoofed_gpu_and_gl2_mismatch() {
        let gl1 = WebGlSummary {
            vendor: Some("Google Inc. (NVIDIA)".into()),
            renderer: Some("ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11)".into()),
            max_texture_size: Some(16384),
            max_renderbuffer_size: Some(16384),
            error: None,
        };
        let gl2 = gl1.clone();
        let gpu_ok = WebGpuSummary {
            available: true,
            vendor: Some("nvidia".into()),
            architecture: Some("ada".into()),
            ..WebGpuSummary::default()
        };
        let item = evaluate_webgl_webgpu_consistency(&gl1, Some(&gl2), &gpu_ok);
        assert!(item.ok, "{}", item.detail);

        // Spoofed WebGL (NVIDIA) leaking host Intel WebGPU adapter
        let gpu_leak = WebGpuSummary {
            available: true,
            vendor: Some("intel".into()),
            architecture: Some("gen-12lp".into()),
            ..WebGpuSummary::default()
        };
        let item = evaluate_webgl_webgpu_consistency(&gl1, Some(&gl2), &gpu_leak);
        assert!(!item.ok);
        assert!(item.detail.contains("contradicts"), "{}", item.detail);

        // WebGL1 vs WebGL2 mismatch
        let mut gl2_bad = gl1.clone();
        gl2_bad.renderer = Some("ANGLE (Intel, Intel(R) UHD Graphics 630)".into());
        let item = evaluate_webgl_webgpu_consistency(&gl1, Some(&gl2_bad), &gpu_ok);
        assert!(!item.ok);
        assert!(
            item.detail.contains("WebGL1/WebGL2 renderer mismatch"),
            "{}",
            item.detail
        );

        // WebGPU unavailable should not false-positive
        let gpu_none = WebGpuSummary {
            available: false,
            error: Some("no adapter".into()),
            ..WebGpuSummary::default()
        };
        let item = evaluate_webgl_webgpu_consistency(&gl1, Some(&gl2), &gpu_none);
        assert!(item.ok, "{}", item.detail);
    }

    #[test]
    fn client_hints_parity_detects_http_vs_js_drift() {
        let http = HttpClientHints {
            user_agent: Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".into()),
            accept_language: Some("en-US,en;q=0.9".into()),
            sec_ch_ua: Some(r#""Chromium";v="159", "Google Chrome";v="159""#.into()),
            sec_ch_ua_mobile: Some("?0".into()),
            sec_ch_ua_platform: Some(r#""Windows""#.into()),
            sec_ch_ua_platform_version: Some(r#""15.0.0""#.into()),
            sec_ch_ua_arch: Some(r#""x86""#.into()),
            sec_ch_ua_model: Some(r#""""#.into()),
            sec_ch_ua_full_version_list: Some(
                r#""Chromium";v="159.0.8154.113", "Google Chrome";v="159.0.8154.113""#.into(),
            ),
        };
        let js = JsUserAgentData {
            user_agent: http.user_agent.clone().unwrap(),
            mobile: Some(false),
            platform: Some("Windows".into()),
            platform_version: Some("15.0.0".into()),
            architecture: Some("x86".into()),
            model: Some(String::new()),
            brands: vec![
                BrandVersion {
                    brand: "Chromium".into(),
                    version: "159".into(),
                },
                BrandVersion {
                    brand: "Google Chrome".into(),
                    version: "159".into(),
                },
            ],
            full_version_list: vec![
                BrandVersion {
                    brand: "Chromium".into(),
                    version: "159.0.8154.113".into(),
                },
                BrandVersion {
                    brand: "Google Chrome".into(),
                    version: "159.0.8154.113".into(),
                },
            ],
        };
        let missing = evaluate_client_hints_parity(&HttpClientHints::default(), &js);
        assert!(!missing.ok);
        assert!(missing.detail.contains("HTTP capture unavailable"));

        let ok = evaluate_client_hints_parity(&http, &js);
        assert!(ok.ok, "{}", ok.detail);

        // Platform version mismatch
        let mut bad_http = http.clone();
        bad_http.sec_ch_ua_platform_version = Some(r#""10.0.0""#.into());
        let bad = evaluate_client_hints_parity(&bad_http, &js);
        assert!(!bad.ok);
        assert!(bad.detail.contains("Sec-CH-UA-Platform-Version"));

        // Brand list mismatch
        let mut bad_js = js.clone();
        bad_js.brands[0].version = "140".into();
        let bad2 = evaluate_client_hints_parity(&http, &bad_js);
        assert!(!bad2.ok);
        assert!(bad2.detail.contains("Sec-CH-UA brands mismatch"));
    }

    #[test]
    fn locale_timezone_consistency_detects_offset_locale_and_voice_contradictions() {
        let base = LocaleTimezoneInput {
            ua_os: "windows".into(),
            intl_time_zone: "America/New_York".into(),
            intl_locale: "en-US".into(),
            date_timezone_offset: 300,
            expected_timezone_offset: Some(300),
            navigator_language: "en-US".into(),
            navigator_languages: vec!["en-US".into(), "en".into()],
            http_accept_language: Some("en-US,en;q=0.9".into()),
            voices: vec![VoiceSample {
                name: "Microsoft David - English (United States)".into(),
                lang: "en-US".into(),
                default: true,
                local_service: true,
            }],
        };
        assert!(evaluate_locale_timezone_consistency(&base).ok);

        // Date.getTimezoneOffset leaks host UTC+8 (-480) while Intl claims America/New_York (+300)
        let mut tz_leak = base.clone();
        tz_leak.date_timezone_offset = -480;
        let r = evaluate_locale_timezone_consistency(&tz_leak);
        assert!(!r.ok);
        assert!(r.detail.contains("Date.getTimezoneOffset"));

        // Intl locale contradicts navigator.language
        let mut loc_bad = base.clone();
        loc_bad.intl_locale = "zh-CN".into();
        let r = evaluate_locale_timezone_consistency(&loc_bad);
        assert!(!r.ok);
        assert!(r.detail.contains("Intl locale"));

        // macOS UA with Microsoft SAPI voices
        let mut voice_os_bad = base.clone();
        voice_os_bad.ua_os = "macos".into();
        let r = evaluate_locale_timezone_consistency(&voice_os_bad);
        assert!(!r.ok);
        assert!(r.detail.contains("Microsoft SAPI"));

        // Voices exist but none match navigator.language
        let mut voice_lang_bad = base.clone();
        voice_lang_bad.navigator_language = "ja-JP".into();
        voice_lang_bad.navigator_languages = vec!["ja-JP".into(), "ja".into()];
        voice_lang_bad.intl_locale = "ja-JP".into();
        voice_lang_bad.http_accept_language = Some("ja-JP,ja;q=0.9".into());
        let r = evaluate_locale_timezone_consistency(&voice_lang_bad);
        assert!(!r.ok);
        assert!(r.detail.contains("speechSynthesis voices match"));
    }

    #[test]
    fn cross_origin_iframe_consistency_detects_origin_and_field_drift() {
        let top = CrossOriginSnapshot {
            origin: "http://127.0.0.1:40001".into(),
            user_agent: "Mozilla/5.0 Chrome/159.0.0.0".into(),
            platform: "Win32".into(),
            language: "en-US".into(),
            languages: vec!["en-US".into(), "en".into()],
            hardware_concurrency: Some(8),
            time_zone: "America/New_York".into(),
            locale: "en-US".into(),
            tz_offset: 300,
            screen_width: 1920,
            screen_height: 1080,
            device_pixel_ratio: 1.0,
            ua_ch_platform: Some("Windows".into()),
            ua_ch_platform_version: Some("15.0.0".into()),
            webgl1_renderer: Some("ANGLE (NVIDIA, RTX 4070)".into()),
            webgl2_renderer: Some("ANGLE (NVIDIA, RTX 4070)".into()),
        };
        let mut frame = top.clone();
        frame.origin = "http://127.0.0.1:40002".into();
        assert!(evaluate_cross_origin_iframe_consistency(&top, &frame).ok);

        // Same origin fails isolation check
        assert!(!evaluate_cross_origin_iframe_consistency(&top, &top).ok);

        // WebGL2 renderer drift in cross-origin iframe
        let mut bad = frame.clone();
        bad.webgl2_renderer = Some("ANGLE (Intel, UHD 770)".into());
        let r = evaluate_cross_origin_iframe_consistency(&top, &bad);
        assert!(!r.ok);
        assert!(r.detail.contains("WebGL2 renderer mismatch"));
    }
}
