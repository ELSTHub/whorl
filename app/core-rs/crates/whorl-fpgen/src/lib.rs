//! 种子 → 指纹派生（splitmix64，同 seed 逐位可复现）与期望值 ExpectedOf。
//!
//! Go 参照：`app/core/internal/fpgen/`（fpgen.go / fonts.go / voices.go / webgpu.go /
//! taskbar.go / gputable.go / platformversion.go）。本 crate 的公开入口与 Go 的导出符号一一对应。

mod fonts;
mod generate;
mod gofmt;
mod gputable;
mod normalize_screen;
mod platformversion;
mod rng;
mod tables;
mod taskbar;
mod validate;
mod voices;
mod webgpu;

pub use fonts::{font_families_for, fonts_for};
pub use generate::{
    apply, from_window, generate, natural_window_dims, next_seed, regenerate, touch_device_of,
};
pub use gputable::{
    GPU_LINUX_KERNEL_PASS_THROUGH, KERNEL_GPU_MACOS, KERNEL_GPU_WINDOWS, KernelGpuTier,
    kernel_gpu_for, kernel_gpu_table,
};
pub use platformversion::{
    WINDOWS10_PLATFORM_VERSION, WINDOWS11_DEFAULT_PLATFORM_VERSION, pin_platform_version,
    platform_version_for, platform_version_of,
};
pub use tables::{
    BRAND_TIERS, BrandTier, BrandVersion, SCREEN_PRESETS, SCREEN_TIERS_DESKTOP, SCREEN_TIERS_MACOS,
    ScreenPresetSpec, ScreenTier,
};
pub use taskbar::{screen_warnings, taskbar_fallback_for, taskbar_for, taskbar_range_for};
pub use validate::validate;
pub use voices::{Voice, voice_names, voices_for};
pub use webgpu::{GPUAdapterInfo, web_gpu_adapter_for, web_gpu_available, web_gpu_format_for};

use std::str::FromStr;

use chrono::{Offset, TimeZone};
use serde::{Deserialize, Serialize};

use crate::normalize_screen::normalize_screen;
use crate::tables::BRAND_TIERS as BRANDS;

/// GPU 相关的一组值（内核 150 已删 `--fingerprint-gpu-*`，值靠 JS 注入落地）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GPUInfo {
    #[serde(default, rename = "vendor")]
    pub vendor: String,
    #[serde(default, rename = "renderer")]
    pub renderer: String,
    #[serde(default, rename = "version")]
    pub version: String,
    #[serde(default, rename = "mirror")]
    pub mirror: String,
    #[serde(default, rename = "maxTexture")]
    pub max_texture: i64,
    #[serde(
        default,
        rename = "extensions",
        deserialize_with = "whorl_model::null_to_empty"
    )]
    pub extensions: Vec<String>,
}

/// 一次生成的完整指纹集合（纯数据，落进 `model.Window` 的对应字段）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    #[serde(default)]
    pub seed: i64,
    #[serde(default)]
    pub os_type: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub ua_platform: String,
    #[serde(default)]
    pub platform_version: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub brand_version: String,
    #[serde(default)]
    pub full_version_list: Vec<BrandVersion>,
    #[serde(default)]
    pub cpu_cores: i64,
    #[serde(default)]
    pub memory_gb: i64,
    #[serde(default)]
    pub device_memory: i64,
    #[serde(default)]
    pub screen_width: i64,
    #[serde(default)]
    pub screen_height: i64,
    #[serde(default)]
    pub avail_width: i64,
    #[serde(default)]
    pub avail_height: i64,
    #[serde(default)]
    pub color_depth: i64,
    #[serde(default)]
    pub pixel_depth: i64,
    #[serde(default)]
    pub device_pixel_ratio: f64,
    #[serde(default)]
    pub max_touch_points: i64,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub locale: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub accept_language: String,
    #[serde(default)]
    pub gpu: GPUInfo,
    #[serde(default)]
    pub fonts: Vec<String>,
    #[serde(default)]
    pub speech_voices: Vec<String>,
    #[serde(default)]
    pub voice_list: Vec<Voice>,
    #[serde(default)]
    pub lighting: Vec<String>,
    #[serde(default)]
    pub web_gpu: GPUAdapterInfo,
    #[serde(default)]
    pub web_gpu_on: bool,
    #[serde(default)]
    pub canvas_seed: u32,
    #[serde(default)]
    pub audio_seed: u32,
    #[serde(default)]
    pub rects_seed: u32,
    #[serde(default)]
    pub cookie_seed: String,
}

/// verify 用的期望值：窗口显式声明字段优先，没声明的回落到 seed 派生值。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Expected {
    #[serde(default, rename = "Platform")]
    pub platform: String,
    #[serde(default, rename = "UserAgent")]
    pub user_agent: String,
    #[serde(default, rename = "CPUCores")]
    pub cpu_cores: i64,
    #[serde(default, rename = "DeviceMemory")]
    pub device_memory: i64,
    #[serde(default, rename = "Languages")]
    pub languages: Vec<String>,
    #[serde(default, rename = "Timezone")]
    pub timezone: String,
    #[serde(default, rename = "Locale")]
    pub locale: String,
    #[serde(default, rename = "TZOffset")]
    pub tz_offset: i64,
    #[serde(default, rename = "ScreenWidth")]
    pub screen_width: i64,
    #[serde(default, rename = "ScreenHeight")]
    pub screen_height: i64,
    #[serde(default, rename = "AvailWidth")]
    pub avail_width: i64,
    #[serde(default, rename = "AvailHeight")]
    pub avail_height: i64,
    #[serde(default, rename = "DevicePixelRatio")]
    pub device_pixel_ratio: f64,
    #[serde(default, rename = "MaxTouchPoints")]
    pub max_touch_points: i64,
    #[serde(default, rename = "UAPlatform")]
    pub ua_platform: String,
    #[serde(default, rename = "PlatformVersion")]
    pub platform_version: String,
    #[serde(default, rename = "GPUVendor")]
    pub gpu_vendor: String,
    #[serde(default, rename = "GPURenderer")]
    pub gpu_renderer: String,
    #[serde(default, rename = "Vendor")]
    pub vendor: String,
    #[serde(default, rename = "WebGPUOn")]
    pub web_gpu_on: bool,
    #[serde(default, rename = "WebGPU")]
    pub web_gpu: GPUAdapterInfo,
}

// ---- 时区 / 语言真值表 ----

/// 解析显式屏幕预设键（如 `"1920x1080"`）→ `(width, height, dpr)`；非精简预设返回 `None`。
#[must_use]
pub fn screen_preset_dims(key: &str) -> Option<(i64, i64, f64)> {
    let k = key.trim();
    SCREEN_PRESETS
        .iter()
        .find(|s| s.key == k)
        .map(|s| (s.width, s.height, s.device_pixel_ratio))
}

/// 把 IANA 别名（如 `Asia/Calcutta`）归一化为规范时区名；未知时区原样返回。
#[must_use]
pub fn canonical_timezone_name(tz: &str) -> String {
    let t = tz.trim();
    for (alias, canon) in tables::TIMEZONE_ALIASES {
        if *alias == t {
            return (*canon).to_string();
        }
    }
    t.to_string()
}

fn find_locales_exact(tz: &str) -> Option<Vec<String>> {
    for e in tables::TIMEZONE_EXPECTATIONS {
        if e.timezone == tz {
            return Some(e.locales.iter().map(|s| (*s).to_string()).collect());
        }
    }
    for e in tables::EXTRA_TIMEZONE_EXPECTATIONS {
        if e.timezone == tz {
            return Some(e.locales.iter().map(|s| (*s).to_string()).collect());
        }
    }
    None
}

/// 返回某时区的候选 locale（副本）；支持 IANA 别名，未收录的时区返回空 Vec（= 未覆盖）。
#[must_use]
pub fn expected_locales_for(tz: &str) -> Vec<String> {
    let t = tz.trim();
    if let Some(v) = find_locales_exact(t) {
        return v;
    }
    let canon = canonical_timezone_name(t);
    if canon != t
        && let Some(v) = find_locales_exact(&canon)
    {
        return v;
    }
    Vec::new()
}

/// 判断某个 `(locale, tz)` 组合是否在真值表里。未收录的时区不放行。
#[must_use]
pub fn locale_allowed_for_timezone(locale: &str, tz: &str) -> bool {
    let ok = expected_locales_for(tz);
    if ok.is_empty() {
        return false;
    }
    ok.iter().any(|l| l == locale)
}

/// 返回查询真值表覆盖的时区数与 locale 对总数（含别名展开后的条目）。
#[must_use]
pub fn timezone_coverage() -> (i64, i64) {
    let all = tables::all_timezone_expectations();
    let tz_count = all.len() as i64;
    let pair_count = all.iter().map(|e| e.locales.len() as i64).sum();
    (tz_count, pair_count)
}

// ---- 品牌档位 ----

/// 按品牌名取档位（大小写不敏感）。未知品牌返回 Chrome 档并 ok=false。
#[must_use]
pub fn brand_tier_for(brand: &str) -> (BrandTier, bool) {
    let b = brand.trim();
    for t in BRANDS {
        if t.brand.eq_ignore_ascii_case(b) {
            return (t, true);
        }
    }
    (BRANDS[0], false)
}

/// 某品牌的默认版本号（未知品牌给 Chrome 档）。
#[must_use]
pub fn brand_version_for(brand: &str) -> String {
    brand_tier_for(brand).0.version.to_string()
}

/// 用「当前 osType + 品牌档位」重算一条 UA，不动 seed。
#[must_use]
pub fn derive_user_agent(os_type: &str, brand: &str, brand_version: &str) -> String {
    let (mut t, known) = brand_tier_for(brand);
    if !known {
        t = BRANDS[0];
    }
    let v = brand_version.trim();
    let mut suffix = t.ua_suffix.to_string();
    if !v.is_empty() && !suffix.is_empty() {
        suffix = suffix.replacen(t.version, v, 1);
    }
    t.ua_suffix = "";
    let mut fp = Fingerprint {
        os_type: os_type.to_string(),
        ..Fingerprint::default()
    };
    generate::build_ua(&mut fp, &t);
    fp.user_agent.push_str(&suffix);
    fp.user_agent
}

/// 用「品牌 + 版本」算出 `navigator.userAgentData.brands` 的期望形状。
#[must_use]
pub fn derive_brands(brand: &str, brand_version: &str) -> Vec<BrandVersion> {
    let (mut t, known) = brand_tier_for(brand);
    if !known {
        t = BRANDS[0];
    }
    let mut chromium_major = "159".to_string();
    let v = brand_version.trim();
    if !v.is_empty() && (t.brand == "Chrome" || t.brand == "Edge") {
        chromium_major = match v.find('.') {
            Some(i) if i > 0 => v[..i].to_string(),
            _ => v.to_string(),
        };
    }
    let mut out = vec![
        BrandVersion {
            brand: "Not;A=Brand".into(),
            version: "8".into(),
        },
        BrandVersion {
            brand: "Chromium".into(),
            version: chromium_major.clone(),
        },
    ];
    match t.brand {
        "Edge" => {
            let mut ev = t.version.to_string();
            if !v.is_empty() {
                ev = v.to_string();
            }
            if let Some(i) = ev.find('.')
                && i > 0
            {
                ev = ev[..i].to_string();
            }
            out.push(BrandVersion {
                brand: "Microsoft Edge".into(),
                version: ev,
            });
        }
        "Opera" | "Vivaldi" => {}
        _ => out.push(BrandVersion {
            brand: "Google Chrome".into(),
            version: chromium_major,
        }),
    }
    out
}

// ---- 期望值 ----

fn tz_offset_minutes(window_tz: &str, derived_tz: &str) -> i64 {
    let tz = if window_tz.is_empty() {
        derived_tz
    } else {
        window_tz
    };
    if tz.is_empty() {
        return 0;
    }
    let Ok(zone) = chrono_tz::Tz::from_str(tz) else {
        return 0;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let Some(utc) = chrono::DateTime::from_timestamp(now, 0) else {
        return 0;
    };
    let off = zone
        .offset_from_utc_datetime(&utc.naive_utc())
        .fix()
        .local_minus_utc() as i64;
    if off % 60 != 0 {
        return 0;
    }
    -(off / 60)
}

const FALLBACK_SCREEN_WIDTH: i64 = normalize_screen::FALLBACK_SCREEN_WIDTH;
const FALLBACK_SCREEN_HEIGHT: i64 = normalize_screen::FALLBACK_SCREEN_HEIGHT;

fn first_str(a: &str, b: &str) -> String {
    if !a.is_empty() {
        a.to_string()
    } else {
        b.to_string()
    }
}

fn first_int(a: i64, b: i64) -> i64 {
    if a != 0 { a } else { b }
}

fn platform_for(os_type: &str) -> &'static str {
    match os_type {
        "macos" => "MacIntel",
        "linux" => "Linux x86_64",
        _ => "Win32",
    }
}

fn ua_platform_for(os_type: &str) -> &'static str {
    match os_type {
        "macos" => "macOS",
        "linux" => "Linux",
        _ => "Windows",
    }
}

fn expected_user_agent(w: &whorl_model::Window, fp: &Fingerprint) -> String {
    if w.user_agent_manual {
        return first_str(&w.user_agent, &fp.user_agent);
    }
    let b = w.brand.trim();
    if !b.is_empty() {
        let os = if w.os_type.is_empty() {
            fp.os_type.as_str()
        } else {
            w.os_type.as_str()
        };
        return derive_user_agent(os, b, &w.brand_version);
    }
    first_str(&w.user_agent, &fp.user_agent)
}

/// `ExpectedOf`：Window 显式字段 > seed 派生值。
#[must_use]
pub fn expected_of(w: &whorl_model::Window, fp: &Fingerprint, tz_offset: i64) -> Expected {
    let _ = (FALLBACK_SCREEN_WIDTH, FALLBACK_SCREEN_HEIGHT);
    let mut e = Expected {
        platform: first_str(&fp.platform, ""),
        user_agent: expected_user_agent(w, fp),
        cpu_cores: first_int(w.device_cpu, fp.cpu_cores),
        device_memory: first_int(w.device_memory, fp.device_memory),
        languages: fp.languages.clone(),
        timezone: first_str(&w.timezone, &fp.timezone),
        locale: first_str(&w.language_view, &fp.locale),
        tz_offset,
        max_touch_points: fp.max_touch_points,
        ua_platform: fp.ua_platform.clone(),
        gpu_vendor: first_str(&w.web_gl_firm, &fp.gpu.vendor),
        gpu_renderer: first_str(&w.web_gl_version, &fp.gpu.renderer),
        vendor: "Google Inc.".to_string(),
        web_gpu_on: web_gpu_available(&w.os_type),
        ..Expected::default()
    };
    let (sw, sh, aw, mut ah, dpr) = normalize_screen(
        fp.screen_width,
        fp.screen_height,
        fp.avail_width,
        fp.avail_height,
        fp.device_pixel_ratio,
    );
    // 窗口声明了 taskbarHeight 优先；否则 fp.availHeight 残缺时才按 OS 兜底重算。
    if w.taskbar_height > 0 || fp.avail_height <= 0 || fp.avail_height >= sh {
        ah = taskbar::avail_height_for(w, sh);
    }
    if ah <= 0 || ah >= sh {
        ah = sh - 40;
        if ah <= 0 {
            ah = sh;
        }
    }
    e.screen_width = sw;
    e.screen_height = sh;
    e.avail_width = aw;
    e.avail_height = ah;
    e.device_pixel_ratio = dpr;
    e.platform = platform_for(&w.os_type).to_string();
    e.ua_platform = ua_platform_for(&w.os_type).to_string();
    e.platform_version = first_str(&platform_version_of(w), &fp.platform_version);

    if !w.language_view.is_empty() && w.language_view != fp.locale {
        let mut base = w.language_view.as_str();
        if let Some(i) = base.find('-')
            && i > 0
        {
            base = &base[..i];
        }
        e.languages = vec![w.language_view.clone(), base.to_string()];
    }
    e.web_gpu = web_gpu_adapter_for(&e.gpu_vendor, &e.gpu_renderer);
    if w.seed != 0 || w.max_touch_points != 0 {
        e.max_touch_points = w.max_touch_points;
    } else {
        e.max_touch_points = fp.max_touch_points;
    }
    e
}

/// 读取某个窗口当前期望值的唯一入口：`ExpectedOf(w, FromWindow(w), 时区偏移)`。
#[must_use]
pub fn expected_for(w: &whorl_model::Window) -> Expected {
    let fp = from_window(w);
    let off = tz_offset_minutes(&w.timezone, &fp.timezone);
    expected_of(w, &fp, off)
}

#[cfg(test)]
mod locale_table_tests {
    use super::*;

    #[test]
    fn sampling_pool_stays_at_57_entries() {
        assert_eq!(tables::TIMEZONE_EXPECTATIONS.len(), 57);
        for seed in 1..=500i64 {
            let fp = generate("windows", seed);
            assert!(
                tables::TIMEZONE_EXPECTATIONS
                    .iter()
                    .any(|e| e.timezone == fp.timezone),
                "随机采样时区超出原采样池: {}",
                fp.timezone
            );
        }
    }

    #[test]
    fn covers_all_non_offset_iana_names() {
        for name in chrono_tz::TZ_VARIANTS {
            let s = name.to_string();
            if s.starts_with("Etc/") && s != "Etc/UTC" {
                continue;
            }
            let cands = expected_locales_for(&s);
            assert!(!cands.is_empty(), "时区 {s} 未被真值表覆盖");
            for c in &cands {
                assert!(locale_allowed_for_timezone(c, &s), "({c}, {s}) 应放行");
            }
        }
        assert!(expected_locales_for("Etc/GMT+8").is_empty());
        assert!(!locale_allowed_for_timezone("en-US", "Etc/GMT-5"));
    }

    #[test]
    fn brisbane_and_alias_locales() {
        assert_eq!(expected_locales_for("Australia/Brisbane")[0], "en-AU");
        assert!(locale_allowed_for_timezone("en-AU", "Australia/Brisbane"));
        assert!(!locale_allowed_for_timezone("en-US", "Australia/Brisbane"));
        assert_eq!(canonical_timezone_name("Asia/Calcutta"), "Asia/Kolkata");
        assert_eq!(canonical_timezone_name("Europe/Kiev"), "Europe/Kyiv");
        assert_eq!(canonical_timezone_name("Asia/Saigon"), "Asia/Ho_Chi_Minh");
        assert_eq!(canonical_timezone_name("US/Eastern"), "America/New_York");
        assert_eq!(canonical_timezone_name("UTC"), "Etc/UTC");
        assert!(locale_allowed_for_timezone("en-IN", "Asia/Calcutta"));
        assert!(locale_allowed_for_timezone("tr-TR", "Asia/Istanbul"));
        assert!(locale_allowed_for_timezone("is-IS", "Iceland"));
        assert!(!locale_allowed_for_timezone("fr-FR", "Iceland"));
    }
}
