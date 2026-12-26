//! 数据表（与 Go `fpgen.go` / `fonts.go` / `voices.go` 的表逐条一致，顺序不可重排）。

use crate::voices::Voice;

/// CPU/内存成对档位。
pub(crate) const CPU_MEMORY_PAIRS: [(i64, i64); 5] = [(4, 8), (8, 8), (12, 16), (16, 16), (32, 32)];

pub(crate) const CPU_MEMORY_WEIGHTS: [i64; 5] = [20, 35, 15, 20, 10];

/// 屏幕档位：逻辑分辨率（CSS DIP）、权重、DPR（物理像素 = 逻辑像素 × DPR）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenTier {
    pub w: i64,
    pub h: i64,
    pub weight: i64,
    pub dpr: f64,
}

/// 显式屏幕预设规格（面向用户的精简档位，与 seed 随机权重表 `SCREEN_TIERS_*` 解耦）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPresetSpec {
    pub key: &'static str,
    pub width: i64,
    pub height: i64,
    pub device_pixel_ratio: f64,
}

/// 显式可选的屏幕档位（key `"3840x2160"` / `"3840x2160@2"` 保留物理分辨率命名，
/// `width` / `height` 字段存的是对应缩放下的 CSS 逻辑分辨率）。
pub const SCREEN_PRESETS: &[ScreenPresetSpec] = &[
    ScreenPresetSpec {
        key: "1920x1080",
        width: 1920,
        height: 1080,
        device_pixel_ratio: 1.0,
    },
    ScreenPresetSpec {
        key: "2560x1440",
        width: 2560,
        height: 1440,
        device_pixel_ratio: 1.0,
    },
    ScreenPresetSpec {
        key: "2048x1152",
        width: 2048,
        height: 1152,
        device_pixel_ratio: 1.25,
    },
    ScreenPresetSpec {
        key: "3840x2160",
        width: 2560,
        height: 1440,
        device_pixel_ratio: 1.5,
    },
    ScreenPresetSpec {
        key: "3840x2160@2",
        width: 1920,
        height: 1080,
        device_pixel_ratio: 2.0,
    },
];

/// Windows / Linux 桌面随机档位：无 900p / 768p / 1080p 125%，仅 2K / 4K 放大（总权重 100）。
pub const SCREEN_TIERS_DESKTOP: &[ScreenTier] = &[
    ScreenTier {
        w: 1920,
        h: 1080,
        weight: 60,
        dpr: 1.0,
    },
    ScreenTier {
        w: 2560,
        h: 1440,
        weight: 15,
        dpr: 1.0,
    },
    ScreenTier {
        w: 2048,
        h: 1152,
        weight: 15,
        dpr: 1.25,
    },
    ScreenTier {
        w: 2560,
        h: 1440,
        weight: 6,
        dpr: 1.5,
    },
    ScreenTier {
        w: 1920,
        h: 1080,
        weight: 4,
        dpr: 2.0,
    },
];

/// macOS Retina 随机档位（全 DPR 2.0，总权重 100）。
pub const SCREEN_TIERS_MACOS: &[ScreenTier] = &[
    ScreenTier {
        w: 1512,
        h: 982,
        weight: 35,
        dpr: 2.0,
    },
    ScreenTier {
        w: 1728,
        h: 1117,
        weight: 30,
        dpr: 2.0,
    },
    ScreenTier {
        w: 1440,
        h: 900,
        weight: 20,
        dpr: 2.0,
    },
    ScreenTier {
        w: 2560,
        h: 1440,
        weight: 15,
        dpr: 2.0,
    },
];

/// GPU 档位（本包自有的权重表，只给 linux 兜底用；windows/macos 走内核表）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct GpuTier {
    pub(crate) vendor: &'static str,
    pub(crate) renderer: &'static str,
    pub(crate) version: &'static str,
    /// 权重表（内核表覆盖 windows/macos；linux 兜底按等概率 `intn(len)`，本字段保留与 Go 表对齐）。
    #[allow(dead_code)]
    pub(crate) weight: i64,
}

pub(crate) const GPU_WINDOWS: &[GpuTier] = &[
    GpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 26,
    },
    GpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 16,
    },
    GpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce GTX 1660 SUPER Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 10,
    },
    GpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Intel(R) UHD Graphics 630 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 26,
    },
    GpuTier {
        vendor: "Google Inc. (AMD)",
        renderer: "ANGLE (AMD, AMD Radeon RX 6600 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 12,
    },
    GpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 10,
    },
];

pub(crate) const GPU_MACOS: &[GpuTier] = &[
    GpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 30,
    },
    GpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 25,
    },
    GpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 15,
    },
    GpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Pro, Unspecified Version)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 10,
    },
];

pub(crate) const GPU_LINUX: &[GpuTier] = &[
    GpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Mesa Intel(R) UHD Graphics 630 (CFL GT2), OpenGL 4.6)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 40,
    },
    GpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce GTX 1660/PCIe/SSE2 (NVIDIA Corporation), OpenGL 4.6)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 30,
    },
    GpuTier {
        vendor: "Google Inc. (AMD)",
        renderer: "ANGLE (AMD, AMD Radeon RX 6600 (radeonsi, navi23, LLVM 17.0.6, DRM 3.54), OpenGL 4.6)",
        version: "WebGL 1.0 (OpenGL ES 2.0 Chromium)",
        weight: 30,
    },
];

#[allow(clippy::needless_borrow)] // &[T; N] 自动解引用到 &[T]，保持与 Go 返回 slice 的形状一致。
pub(crate) fn gpu_table_for(os_type: &str) -> &'static [GpuTier] {
    match os_type {
        "macos" => &GPU_MACOS,
        "linux" => &GPU_LINUX,
        _ => &GPU_WINDOWS,
    }
}

/// 时区 → 候选 locale（第一位 = 本地主流）。本包唯一的时区→语言真值来源。
#[derive(Debug, Clone, Copy)]
pub(crate) struct TzExpectation {
    pub(crate) timezone: &'static str,
    pub(crate) locales: &'static [&'static str],
}

pub(crate) const TIMEZONE_EXPECTATIONS: &[TzExpectation] = &[
    TzExpectation {
        timezone: "America/New_York",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Chicago",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Denver",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Los_Angeles",
        locales: &["en-US", "es-US", "zh-CN"],
    },
    TzExpectation {
        timezone: "America/Phoenix",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Anchorage",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "America/Toronto",
        locales: &["en-CA", "en-US", "fr-CA"],
    },
    TzExpectation {
        timezone: "America/Vancouver",
        locales: &["en-CA", "en-US", "zh-CN"],
    },
    TzExpectation {
        timezone: "America/Sao_Paulo",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Mexico_City",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Bogota",
        locales: &["es-CO", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Lima",
        locales: &["es-PE", "es-ES"],
    },
    TzExpectation {
        timezone: "Europe/London",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Europe/Dublin",
        locales: &["en-IE", "en-GB"],
    },
    TzExpectation {
        timezone: "Europe/Paris",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Europe/Berlin",
        locales: &["de-DE"],
    },
    TzExpectation {
        timezone: "Europe/Madrid",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "Europe/Rome",
        locales: &["it-IT"],
    },
    TzExpectation {
        timezone: "Europe/Amsterdam",
        locales: &["nl-NL", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Brussels",
        locales: &["nl-BE", "fr-BE", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Zurich",
        locales: &["de-CH", "fr-CH", "it-CH"],
    },
    TzExpectation {
        timezone: "Europe/Stockholm",
        locales: &["sv-SE", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Oslo",
        locales: &["nb-NO", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Helsinki",
        locales: &["fi-FI", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Warsaw",
        locales: &["pl-PL"],
    },
    TzExpectation {
        timezone: "Europe/Prague",
        locales: &["cs-CZ"],
    },
    TzExpectation {
        timezone: "Europe/Vienna",
        locales: &["de-AT"],
    },
    TzExpectation {
        timezone: "Europe/Lisbon",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Europe/Athens",
        locales: &["el-GR"],
    },
    TzExpectation {
        timezone: "Europe/Istanbul",
        locales: &["tr-TR"],
    },
    TzExpectation {
        timezone: "Europe/Moscow",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Kyiv",
        locales: &["uk-UA", "ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Shanghai",
        locales: &["zh-CN"],
    },
    TzExpectation {
        timezone: "Asia/Hong_Kong",
        locales: &["zh-HK", "zh-TW", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Taipei",
        locales: &["zh-TW"],
    },
    TzExpectation {
        timezone: "Asia/Tokyo",
        locales: &["ja-JP"],
    },
    TzExpectation {
        timezone: "Asia/Seoul",
        locales: &["ko-KR"],
    },
    TzExpectation {
        timezone: "Asia/Singapore",
        locales: &["en-SG", "zh-CN", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Kuala_Lumpur",
        locales: &["ms-MY", "en-GB", "zh-CN"],
    },
    TzExpectation {
        timezone: "Asia/Jakarta",
        locales: &["id-ID", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Bangkok",
        locales: &["th-TH", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Ho_Chi_Minh",
        locales: &["vi-VN", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Manila",
        locales: &["en-PH", "en-US", "fil-PH"],
    },
    TzExpectation {
        timezone: "Asia/Kolkata",
        locales: &["en-IN", "hi-IN", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Karachi",
        locales: &["en-PK", "ur-PK", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Dhaka",
        locales: &["bn-BD", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Dubai",
        locales: &["en-AE", "en-GB", "ar-AE"],
    },
    TzExpectation {
        timezone: "Asia/Riyadh",
        locales: &["ar-SA", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Jerusalem",
        locales: &["he-IL", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Kathmandu",
        locales: &["ne-NP", "en-IN"],
    },
    TzExpectation {
        timezone: "Australia/Sydney",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Melbourne",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Auckland",
        locales: &["en-NZ"],
    },
    TzExpectation {
        timezone: "Africa/Cairo",
        locales: &["ar-EG", "en-US"],
    },
    TzExpectation {
        timezone: "Africa/Lagos",
        locales: &["en-NG", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Johannesburg",
        locales: &["en-ZA", "af-ZA"],
    },
    TzExpectation {
        timezone: "Africa/Nairobi",
        locales: &["en-KE", "sw-KE", "en-GB"],
    },
];

/// 扩展时区-语言真值表：覆盖全部非 `Etc/*` 规范 IANA 时区与 UTC，及常见地理别名（不含纯偏移 `Etc/GMT±N`）。
/// 仅供查询与对齐使用；`generate_once` 随机采样仍只走 [`TIMEZONE_EXPECTATIONS`] 原 57 项，保持同 seed 逐位可复现。
pub(crate) const EXTRA_TIMEZONE_EXPECTATIONS: &[TzExpectation] = &[
    TzExpectation {
        timezone: "Africa/Abidjan",
        locales: &["en-CI", "fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Algiers",
        locales: &["ar-DZ", "fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Bissau",
        locales: &["pt-PT", "fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Casablanca",
        locales: &["ar-MA", "fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Ceuta",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "Africa/El_Aaiun",
        locales: &["ar-MA", "es-ES"],
    },
    TzExpectation {
        timezone: "Africa/Juba",
        locales: &["en-US", "ar-EG"],
    },
    TzExpectation {
        timezone: "Africa/Khartoum",
        locales: &["ar-EG", "ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Maputo",
        locales: &["pt-PT", "pt-BR", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Monrovia",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Ndjamena",
        locales: &["fr-FR", "ar-EG"],
    },
    TzExpectation {
        timezone: "Africa/Sao_Tome",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Africa/Tripoli",
        locales: &["ar-EG", "ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Tunis",
        locales: &["ar-EG", "fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Windhoek",
        locales: &["en-ZA", "af-ZA", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Accra",
        locales: &["en-GH", "en-NG", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Addis_Ababa",
        locales: &["am-ET", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Asmara",
        locales: &["am-ET", "ar-EG"],
    },
    TzExpectation {
        timezone: "Africa/Bamako",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Bangui",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Banjul",
        locales: &["en-GB", "en-NG"],
    },
    TzExpectation {
        timezone: "Africa/Blantyre",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Brazzaville",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Bujumbura",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Conakry",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Dakar",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Dar_es_Salaam",
        locales: &["sw-KE", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Djibouti",
        locales: &["fr-FR", "ar-EG"],
    },
    TzExpectation {
        timezone: "Africa/Douala",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Freetown",
        locales: &["en-GB", "en-NG"],
    },
    TzExpectation {
        timezone: "Africa/Gaborone",
        locales: &["en-ZA", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Harare",
        locales: &["en-ZW", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Kampala",
        locales: &["en-UG", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Kigali",
        locales: &["fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Kinshasa",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Libreville",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Lome",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Luanda",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Africa/Lubumbashi",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Lusaka",
        locales: &["en-GB", "en-ZA"],
    },
    TzExpectation {
        timezone: "Africa/Malabo",
        locales: &["es-ES", "fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Maseru",
        locales: &["en-ZA"],
    },
    TzExpectation {
        timezone: "Africa/Mbabane",
        locales: &["en-ZA"],
    },
    TzExpectation {
        timezone: "Africa/Mogadishu",
        locales: &["ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Africa/Niamey",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Nouakchott",
        locales: &["ar-MA", "fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Ouagadougou",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Porto-Novo",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Africa/Timbuktu",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/Detroit",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Boise",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Juneau",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Metlakatla",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Nome",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Yakutat",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Sitka",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Indianapolis",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Knox",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Marengo",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Petersburg",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Tell_City",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Vevay",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Vincennes",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Indiana/Winamac",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Kentucky/Louisville",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Kentucky/Monticello",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/North_Dakota/Beulah",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/North_Dakota/Center",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/North_Dakota/New_Salem",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Menominee",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Adak",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "America/Puerto_Rico",
        locales: &["es-US", "es-MX", "en-US"],
    },
    TzExpectation {
        timezone: "America/Anguilla",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Antigua",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Aruba",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Barbados",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Belize",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Cayman",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Dominica",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Grand_Turk",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Grenada",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Jamaica",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Montserrat",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Nassau",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/St_Kitts",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/St_Lucia",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/St_Thomas",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/St_Vincent",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Tortola",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Virgin",
        locales: &["en-US", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Curacao",
        locales: &["nl-NL", "en-US"],
    },
    TzExpectation {
        timezone: "America/Kralendijk",
        locales: &["nl-NL", "en-US"],
    },
    TzExpectation {
        timezone: "America/Lower_Princes",
        locales: &["en-US", "nl-NL"],
    },
    TzExpectation {
        timezone: "America/Marigot",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/St_Barthelemy",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/Guadeloupe",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/Martinique",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/Cayenne",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "America/Port-au-Prince",
        locales: &["fr-FR", "en-US"],
    },
    TzExpectation {
        timezone: "America/Santo_Domingo",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Havana",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Bahia_Banderas",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Cancun",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Chihuahua",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Ciudad_Juarez",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Hermosillo",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Matamoros",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Mazatlan",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Merida",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Monterrey",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Ojinaga",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Tijuana",
        locales: &["es-MX", "es-ES"],
    },
    TzExpectation {
        timezone: "America/Costa_Rica",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/El_Salvador",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Guatemala",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Managua",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Panama",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Tegucigalpa",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Caracas",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Guayaquil",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/La_Paz",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Asuncion",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Montevideo",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Santiago",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Punta_Arenas",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Coyhaique",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "America/Guyana",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "America/Paramaribo",
        locales: &["nl-NL", "en-US"],
    },
    TzExpectation {
        timezone: "America/Nuuk",
        locales: &["da-DK"],
    },
    TzExpectation {
        timezone: "America/Danmarkshavn",
        locales: &["da-DK"],
    },
    TzExpectation {
        timezone: "America/Scoresbysund",
        locales: &["da-DK"],
    },
    TzExpectation {
        timezone: "America/Thule",
        locales: &["da-DK", "en-GB"],
    },
    TzExpectation {
        timezone: "America/Edmonton",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Halifax",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Moncton",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Regina",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/St_Johns",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Whitehorse",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Yellowknife",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Winnipeg",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Cambridge_Bay",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Inuvik",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Rankin_Inlet",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Resolute",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Glace_Bay",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Goose_Bay",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Rainy_River",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Atikokan",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Blanc-Sablon",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Creston",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Dawson",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Dawson_Creek",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Fort_Nelson",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Swift_Current",
        locales: &["en-CA", "en-US"],
    },
    TzExpectation {
        timezone: "America/Iqaluit",
        locales: &["en-CA", "en-US", "fr-CA"],
    },
    TzExpectation {
        timezone: "America/Pangnirtung",
        locales: &["en-CA", "en-US", "fr-CA"],
    },
    TzExpectation {
        timezone: "America/Miquelon",
        locales: &["fr-CA", "fr-FR"],
    },
    TzExpectation {
        timezone: "America/Argentina/Buenos_Aires",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Catamarca",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Cordoba",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Jujuy",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/La_Rioja",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Mendoza",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Rio_Gallegos",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Salta",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/San_Juan",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/San_Luis",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Tucuman",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Argentina/Ushuaia",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Cordoba",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Catamarca",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Jujuy",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Mendoza",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Rosario",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "America/Araguaina",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Bahia",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Belem",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Boa_Vista",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Campo_Grande",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Cuiaba",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Eirunepe",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Fortaleza",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Maceio",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Manaus",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Noronha",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Porto_Velho",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Recife",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Rio_Branco",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "America/Santarem",
        locales: &["pt-BR"],
    },
    TzExpectation {
        timezone: "Europe/Andorra",
        locales: &["ca-ES", "es-ES", "fr-FR"],
    },
    TzExpectation {
        timezone: "Europe/Astrakhan",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Belfast",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Europe/Belgrade",
        locales: &["sr-RS", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Bratislava",
        locales: &["sk-SK", "cs-CZ"],
    },
    TzExpectation {
        timezone: "Europe/Bucharest",
        locales: &["ro-RO"],
    },
    TzExpectation {
        timezone: "Europe/Budapest",
        locales: &["hu-HU"],
    },
    TzExpectation {
        timezone: "Europe/Chisinau",
        locales: &["ro-RO", "ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Copenhagen",
        locales: &["da-DK"],
    },
    TzExpectation {
        timezone: "Europe/Gibraltar",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Europe/Kaliningrad",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Kirov",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Ljubljana",
        locales: &["sl-SI", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Luxembourg",
        locales: &["fr-FR", "de-DE", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Malta",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Europe/Minsk",
        locales: &["ru-RU", "be-BY"],
    },
    TzExpectation {
        timezone: "Europe/Nicosia",
        locales: &["el-GR", "tr-TR"],
    },
    TzExpectation {
        timezone: "Europe/Riga",
        locales: &["lv-LV", "ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Samara",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Sarajevo",
        locales: &["bs-BA", "sr-RS", "hr-HR"],
    },
    TzExpectation {
        timezone: "Europe/Saratov",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Simferopol",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Skopje",
        locales: &["mk-MK", "sr-RS"],
    },
    TzExpectation {
        timezone: "Europe/Sofia",
        locales: &["bg-BG"],
    },
    TzExpectation {
        timezone: "Europe/Tallinn",
        locales: &["et-EE", "ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Tirane",
        locales: &["sq-AL", "en-US"],
    },
    TzExpectation {
        timezone: "Europe/Tiraspol",
        locales: &["ro-RO", "ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Ulyanovsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Vilnius",
        locales: &["lt-LT", "ru-RU", "pl-PL"],
    },
    TzExpectation {
        timezone: "Europe/Volgograd",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Europe/Zagreb",
        locales: &["hr-HR"],
    },
    TzExpectation {
        timezone: "Atlantic/Azores",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Atlantic/Bermuda",
        locales: &["en-GB", "en-US"],
    },
    TzExpectation {
        timezone: "Atlantic/Canary",
        locales: &["es-ES"],
    },
    TzExpectation {
        timezone: "Atlantic/Cape_Verde",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Atlantic/Faroe",
        locales: &["da-DK", "en-GB"],
    },
    TzExpectation {
        timezone: "Atlantic/Madeira",
        locales: &["pt-PT"],
    },
    TzExpectation {
        timezone: "Atlantic/Reykjavik",
        locales: &["is-IS", "en-GB"],
    },
    TzExpectation {
        timezone: "Atlantic/South_Georgia",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Atlantic/Stanley",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Atlantic/St_Helena",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Atlantic/Jan_Mayen",
        locales: &["nb-NO"],
    },
    TzExpectation {
        timezone: "Arctic/Longyearbyen",
        locales: &["nb-NO"],
    },
    TzExpectation {
        timezone: "Iceland",
        locales: &["is-IS", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Aden",
        locales: &["ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Almaty",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Amman",
        locales: &["ar-JO", "ar-EG", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Anadyr",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Aqtau",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Aqtobe",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Ashgabat",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Atyrau",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Baghdad",
        locales: &["ar-IQ", "ar-EG", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Bahrain",
        locales: &["ar-BH", "ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Baku",
        locales: &["az-AZ", "ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Barnaul",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Beirut",
        locales: &["ar-LB", "fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Bishkek",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Brunei",
        locales: &["ms-MY", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Chita",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Colombo",
        locales: &["en-IN", "hi-IN"],
    },
    TzExpectation {
        timezone: "Asia/Damascus",
        locales: &["ar-SY", "ar-EG"],
    },
    TzExpectation {
        timezone: "Asia/Dili",
        locales: &["pt-PT", "id-ID"],
    },
    TzExpectation {
        timezone: "Asia/Dushanbe",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Famagusta",
        locales: &["tr-TR"],
    },
    TzExpectation {
        timezone: "Asia/Gaza",
        locales: &["ar-EG", "he-IL"],
    },
    TzExpectation {
        timezone: "Asia/Hebron",
        locales: &["ar-EG"],
    },
    TzExpectation {
        timezone: "Asia/Hovd",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Irkutsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Jayapura",
        locales: &["id-ID"],
    },
    TzExpectation {
        timezone: "Asia/Kabul",
        locales: &["fa-IR", "ru-RU", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Kamchatka",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Khandyga",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Krasnoyarsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Kuching",
        locales: &["ms-MY", "en-GB", "zh-CN"],
    },
    TzExpectation {
        timezone: "Asia/Kuwait",
        locales: &["ar-KW", "ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Macau",
        locales: &["zh-HK", "zh-TW", "zh-CN", "pt-PT"],
    },
    TzExpectation {
        timezone: "Asia/Magadan",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Makassar",
        locales: &["id-ID"],
    },
    TzExpectation {
        timezone: "Asia/Muscat",
        locales: &["ar-AE", "ar-SA", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Nicosia",
        locales: &["el-GR", "tr-TR"],
    },
    TzExpectation {
        timezone: "Asia/Novokuznetsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Novosibirsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Omsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Oral",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Phnom_Penh",
        locales: &["en-US", "th-TH"],
    },
    TzExpectation {
        timezone: "Asia/Pontianak",
        locales: &["id-ID"],
    },
    TzExpectation {
        timezone: "Asia/Pyongyang",
        locales: &["ko-KR"],
    },
    TzExpectation {
        timezone: "Asia/Qatar",
        locales: &["ar-QA", "ar-AE", "en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Qostanay",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Qyzylorda",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Sakhalin",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Samarkand",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Srednekolymsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Tashkent",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Tbilisi",
        locales: &["ka-GE", "ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Tehran",
        locales: &["fa-IR", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Thimphu",
        locales: &["en-IN", "hi-IN"],
    },
    TzExpectation {
        timezone: "Asia/Tomsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Ulaanbaatar",
        locales: &["ru-RU", "zh-CN"],
    },
    TzExpectation {
        timezone: "Asia/Urumqi",
        locales: &["zh-CN"],
    },
    TzExpectation {
        timezone: "Asia/Ust-Nera",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Vientiane",
        locales: &["th-TH", "en-US"],
    },
    TzExpectation {
        timezone: "Asia/Vladivostok",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Yakutsk",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Yangon",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Asia/Yekaterinburg",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Yerevan",
        locales: &["hy-AM", "ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Choibalsan",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Asia/Istanbul",
        locales: &["tr-TR"],
    },
    TzExpectation {
        timezone: "Indian/Christmas",
        locales: &["en-AU", "zh-CN"],
    },
    TzExpectation {
        timezone: "Indian/Cocos",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Indian/Mauritius",
        locales: &["en-GB", "fr-FR"],
    },
    TzExpectation {
        timezone: "Indian/Maldives",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Indian/Reunion",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Indian/Mayotte",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Indian/Comoro",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Indian/Antananarivo",
        locales: &["fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Indian/Chagos",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Indian/Kerguelen",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Indian/Mahe",
        locales: &["fr-FR", "en-GB"],
    },
    TzExpectation {
        timezone: "Australia/Brisbane",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Perth",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Adelaide",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Darwin",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Hobart",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Broken_Hill",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Eucla",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Lindeman",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Australia/Lord_Howe",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Antarctica/Casey",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Antarctica/Davis",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Antarctica/Macquarie",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Antarctica/Mawson",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Antarctica/Palmer",
        locales: &["es-ES", "en-GB"],
    },
    TzExpectation {
        timezone: "Antarctica/Rothera",
        locales: &["es-ES", "en-GB"],
    },
    TzExpectation {
        timezone: "Antarctica/Troll",
        locales: &["nb-NO"],
    },
    TzExpectation {
        timezone: "Antarctica/Vostok",
        locales: &["ru-RU"],
    },
    TzExpectation {
        timezone: "Etc/UTC",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Apia",
        locales: &["en-NZ", "en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Bougainville",
        locales: &["en-AU", "en-GB"],
    },
    TzExpectation {
        timezone: "Pacific/Chatham",
        locales: &["en-NZ"],
    },
    TzExpectation {
        timezone: "Pacific/Easter",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Efate",
        locales: &["en-AU", "fr-FR"],
    },
    TzExpectation {
        timezone: "Pacific/Fakaofo",
        locales: &["en-NZ"],
    },
    TzExpectation {
        timezone: "Pacific/Fiji",
        locales: &["en-AU", "en-GB"],
    },
    TzExpectation {
        timezone: "Pacific/Galapagos",
        locales: &["es-ES", "en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Gambier",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Pacific/Guadalcanal",
        locales: &["en-AU", "en-GB"],
    },
    TzExpectation {
        timezone: "Pacific/Guam",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Honolulu",
        locales: &["en-US", "es-US"],
    },
    TzExpectation {
        timezone: "Pacific/Kanton",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Kiritimati",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Kosrae",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Kwajalein",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Marquesas",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Pacific/Nauru",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Niue",
        locales: &["en-NZ"],
    },
    TzExpectation {
        timezone: "Pacific/Norfolk",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Noumea",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Pacific/Pago_Pago",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Palau",
        locales: &["en-US"],
    },
    TzExpectation {
        timezone: "Pacific/Pitcairn",
        locales: &["en-GB"],
    },
    TzExpectation {
        timezone: "Pacific/Port_Moresby",
        locales: &["en-AU", "en-GB"],
    },
    TzExpectation {
        timezone: "Pacific/Rarotonga",
        locales: &["en-NZ"],
    },
    TzExpectation {
        timezone: "Pacific/Tahiti",
        locales: &["fr-FR"],
    },
    TzExpectation {
        timezone: "Pacific/Tarawa",
        locales: &["en-AU"],
    },
    TzExpectation {
        timezone: "Pacific/Tongatapu",
        locales: &["en-NZ", "en-AU"],
    },
];

/// IANA `Link` 别名与 IP 地理服务常见别名 → 规范时区名（来源：IANA tzdb `backward` 与标准链接）。
pub(crate) const TIMEZONE_ALIASES: &[(&str, &str)] = &[
    ("Africa/Accra", "Africa/Abidjan"),
    ("Africa/Addis_Ababa", "Africa/Nairobi"),
    ("Africa/Asmara", "Africa/Nairobi"),
    ("Africa/Asmera", "Africa/Nairobi"),
    ("Africa/Bamako", "Africa/Abidjan"),
    ("Africa/Bangui", "Africa/Lagos"),
    ("Africa/Banjul", "Africa/Abidjan"),
    ("Africa/Blantyre", "Africa/Maputo"),
    ("Africa/Brazzaville", "Africa/Lagos"),
    ("Africa/Bujumbura", "Africa/Maputo"),
    ("Africa/Conakry", "Africa/Abidjan"),
    ("Africa/Dakar", "Africa/Abidjan"),
    ("Africa/Dar_es_Salaam", "Africa/Nairobi"),
    ("Africa/Djibouti", "Africa/Nairobi"),
    ("Africa/Douala", "Africa/Lagos"),
    ("Africa/Freetown", "Africa/Abidjan"),
    ("Africa/Gaborone", "Africa/Maputo"),
    ("Africa/Harare", "Africa/Maputo"),
    ("Africa/Kampala", "Africa/Nairobi"),
    ("Africa/Kigali", "Africa/Maputo"),
    ("Africa/Kinshasa", "Africa/Lagos"),
    ("Africa/Libreville", "Africa/Lagos"),
    ("Africa/Lome", "Africa/Abidjan"),
    ("Africa/Luanda", "Africa/Lagos"),
    ("Africa/Lubumbashi", "Africa/Maputo"),
    ("Africa/Lusaka", "Africa/Maputo"),
    ("Africa/Malabo", "Africa/Lagos"),
    ("Africa/Maseru", "Africa/Johannesburg"),
    ("Africa/Mbabane", "Africa/Johannesburg"),
    ("Africa/Mogadishu", "Africa/Nairobi"),
    ("Africa/Niamey", "Africa/Lagos"),
    ("Africa/Nouakchott", "Africa/Abidjan"),
    ("Africa/Ouagadougou", "Africa/Abidjan"),
    ("Africa/Porto-Novo", "Africa/Lagos"),
    ("Africa/Timbuktu", "Africa/Abidjan"),
    ("America/Anguilla", "America/Puerto_Rico"),
    ("America/Antigua", "America/Puerto_Rico"),
    (
        "America/Argentina/ComodRivadavia",
        "America/Argentina/Catamarca",
    ),
    ("America/Aruba", "America/Puerto_Rico"),
    ("America/Atikokan", "America/Panama"),
    ("America/Atka", "America/Adak"),
    ("America/Blanc-Sablon", "America/Puerto_Rico"),
    ("America/Buenos_Aires", "America/Argentina/Buenos_Aires"),
    ("America/Catamarca", "America/Argentina/Catamarca"),
    ("America/Cayman", "America/Panama"),
    ("America/Coral_Harbour", "America/Panama"),
    ("America/Cordoba", "America/Argentina/Cordoba"),
    ("America/Creston", "America/Phoenix"),
    ("America/Curacao", "America/Puerto_Rico"),
    ("America/Dominica", "America/Puerto_Rico"),
    ("America/Ensenada", "America/Tijuana"),
    ("America/Fort_Wayne", "America/Indiana/Indianapolis"),
    ("America/Godthab", "America/Nuuk"),
    ("America/Grenada", "America/Puerto_Rico"),
    ("America/Guadeloupe", "America/Puerto_Rico"),
    ("America/Indianapolis", "America/Indiana/Indianapolis"),
    ("America/Jujuy", "America/Argentina/Jujuy"),
    ("America/Knox_IN", "America/Indiana/Knox"),
    ("America/Kralendijk", "America/Puerto_Rico"),
    ("America/Louisville", "America/Kentucky/Louisville"),
    ("America/Lower_Princes", "America/Puerto_Rico"),
    ("America/Marigot", "America/Puerto_Rico"),
    ("America/Mendoza", "America/Argentina/Mendoza"),
    ("America/Montreal", "America/Toronto"),
    ("America/Montserrat", "America/Puerto_Rico"),
    ("America/Nassau", "America/Toronto"),
    ("America/Nipigon", "America/Toronto"),
    ("America/Pangnirtung", "America/Iqaluit"),
    ("America/Port_of_Spain", "America/Puerto_Rico"),
    ("America/Porto_Acre", "America/Rio_Branco"),
    ("America/Rainy_River", "America/Winnipeg"),
    ("America/Rosario", "America/Argentina/Cordoba"),
    ("America/Santa_Isabel", "America/Tijuana"),
    ("America/Shiprock", "America/Denver"),
    ("America/St_Barthelemy", "America/Puerto_Rico"),
    ("America/St_Kitts", "America/Puerto_Rico"),
    ("America/St_Lucia", "America/Puerto_Rico"),
    ("America/St_Thomas", "America/Puerto_Rico"),
    ("America/St_Vincent", "America/Puerto_Rico"),
    ("America/Thunder_Bay", "America/Toronto"),
    ("America/Tortola", "America/Puerto_Rico"),
    ("America/Virgin", "America/Puerto_Rico"),
    ("America/Yellowknife", "America/Edmonton"),
    ("Antarctica/DumontDUrville", "Pacific/Port_Moresby"),
    ("Antarctica/McMurdo", "Pacific/Auckland"),
    ("Antarctica/South_Pole", "Pacific/Auckland"),
    ("Antarctica/Syowa", "Asia/Riyadh"),
    ("Arctic/Longyearbyen", "Europe/Berlin"),
    ("Asia/Aden", "Asia/Riyadh"),
    ("Asia/Ashkhabad", "Asia/Ashgabat"),
    ("Asia/Bahrain", "Asia/Qatar"),
    ("Asia/Brunei", "Asia/Kuching"),
    ("Asia/Calcutta", "Asia/Kolkata"),
    ("Asia/Choibalsan", "Asia/Ulaanbaatar"),
    ("Asia/Chongqing", "Asia/Shanghai"),
    ("Asia/Chungking", "Asia/Shanghai"),
    ("Asia/Dacca", "Asia/Dhaka"),
    ("Asia/Harbin", "Asia/Shanghai"),
    ("Asia/Istanbul", "Europe/Istanbul"),
    ("Asia/Kashgar", "Asia/Urumqi"),
    ("Asia/Katmandu", "Asia/Kathmandu"),
    ("Asia/Kuala_Lumpur", "Asia/Singapore"),
    ("Asia/Kuwait", "Asia/Riyadh"),
    ("Asia/Macao", "Asia/Macau"),
    ("Asia/Muscat", "Asia/Dubai"),
    ("Asia/Phnom_Penh", "Asia/Bangkok"),
    ("Asia/Rangoon", "Asia/Yangon"),
    ("Asia/Saigon", "Asia/Ho_Chi_Minh"),
    ("Asia/Tel_Aviv", "Asia/Jerusalem"),
    ("Asia/Thimbu", "Asia/Thimphu"),
    ("Asia/Ujung_Pandang", "Asia/Makassar"),
    ("Asia/Ulan_Bator", "Asia/Ulaanbaatar"),
    ("Asia/Vientiane", "Asia/Bangkok"),
    ("Atlantic/Faeroe", "Atlantic/Faroe"),
    ("Atlantic/Jan_Mayen", "Europe/Berlin"),
    ("Atlantic/Reykjavik", "Africa/Abidjan"),
    ("Atlantic/St_Helena", "Africa/Abidjan"),
    ("Australia/ACT", "Australia/Sydney"),
    ("Australia/Canberra", "Australia/Sydney"),
    ("Australia/Currie", "Australia/Hobart"),
    ("Australia/LHI", "Australia/Lord_Howe"),
    ("Australia/NSW", "Australia/Sydney"),
    ("Australia/North", "Australia/Darwin"),
    ("Australia/Queensland", "Australia/Brisbane"),
    ("Australia/South", "Australia/Adelaide"),
    ("Australia/Tasmania", "Australia/Hobart"),
    ("Australia/Victoria", "Australia/Melbourne"),
    ("Australia/West", "Australia/Perth"),
    ("Australia/Yancowinna", "Australia/Broken_Hill"),
    ("Brazil/Acre", "America/Rio_Branco"),
    ("Brazil/DeNoronha", "America/Noronha"),
    ("Brazil/East", "America/Sao_Paulo"),
    ("Brazil/West", "America/Manaus"),
    ("CET", "Europe/Brussels"),
    ("CST6CDT", "America/Chicago"),
    ("Canada/Atlantic", "America/Halifax"),
    ("Canada/Central", "America/Winnipeg"),
    ("Canada/Eastern", "America/Toronto"),
    ("Canada/Mountain", "America/Edmonton"),
    ("Canada/Newfoundland", "America/St_Johns"),
    ("Canada/Pacific", "America/Vancouver"),
    ("Canada/Saskatchewan", "America/Regina"),
    ("Canada/Yukon", "America/Whitehorse"),
    ("Chile/Continental", "America/Santiago"),
    ("Chile/EasterIsland", "Pacific/Easter"),
    ("Cuba", "America/Havana"),
    ("EET", "Europe/Athens"),
    ("EST", "America/Panama"),
    ("EST5EDT", "America/New_York"),
    ("Egypt", "Africa/Cairo"),
    ("Eire", "Europe/Dublin"),
    ("Etc/GMT", "Etc/UTC"),
    ("Etc/GMT+0", "Etc/UTC"),
    ("Etc/GMT-0", "Etc/UTC"),
    ("Etc/GMT0", "Etc/UTC"),
    ("Etc/Greenwich", "Etc/UTC"),
    ("Etc/UCT", "Etc/UTC"),
    ("Etc/Universal", "Etc/UTC"),
    ("Etc/Zulu", "Etc/UTC"),
    ("Europe/Amsterdam", "Europe/Brussels"),
    ("Europe/Belfast", "Europe/London"),
    ("Europe/Bratislava", "Europe/Prague"),
    ("Europe/Busingen", "Europe/Zurich"),
    ("Europe/Copenhagen", "Europe/Berlin"),
    ("Europe/Guernsey", "Europe/London"),
    ("Europe/Isle_of_Man", "Europe/London"),
    ("Europe/Jersey", "Europe/London"),
    ("Europe/Kiev", "Europe/Kyiv"),
    ("Europe/Ljubljana", "Europe/Belgrade"),
    ("Europe/Luxembourg", "Europe/Brussels"),
    ("Europe/Mariehamn", "Europe/Helsinki"),
    ("Europe/Monaco", "Europe/Paris"),
    ("Europe/Nicosia", "Asia/Nicosia"),
    ("Europe/Oslo", "Europe/Berlin"),
    ("Europe/Podgorica", "Europe/Belgrade"),
    ("Europe/San_Marino", "Europe/Rome"),
    ("Europe/Sarajevo", "Europe/Belgrade"),
    ("Europe/Skopje", "Europe/Belgrade"),
    ("Europe/Stockholm", "Europe/Berlin"),
    ("Europe/Tiraspol", "Europe/Chisinau"),
    ("Europe/Uzhgorod", "Europe/Kyiv"),
    ("Europe/Vaduz", "Europe/Zurich"),
    ("Europe/Vatican", "Europe/Rome"),
    ("Europe/Zagreb", "Europe/Belgrade"),
    ("Europe/Zaporozhye", "Europe/Kyiv"),
    ("GB", "Europe/London"),
    ("GB-Eire", "Europe/London"),
    ("GMT", "Etc/UTC"),
    ("GMT+0", "Etc/UTC"),
    ("GMT-0", "Etc/UTC"),
    ("GMT0", "Etc/UTC"),
    ("Greenwich", "Etc/UTC"),
    ("HST", "Pacific/Honolulu"),
    ("Hongkong", "Asia/Hong_Kong"),
    ("Iceland", "Africa/Abidjan"),
    ("Indian/Antananarivo", "Africa/Nairobi"),
    ("Indian/Christmas", "Asia/Bangkok"),
    ("Indian/Cocos", "Asia/Yangon"),
    ("Indian/Comoro", "Africa/Nairobi"),
    ("Indian/Kerguelen", "Indian/Maldives"),
    ("Indian/Mahe", "Asia/Dubai"),
    ("Indian/Mayotte", "Africa/Nairobi"),
    ("Indian/Reunion", "Asia/Dubai"),
    ("Iran", "Asia/Tehran"),
    ("Israel", "Asia/Jerusalem"),
    ("Jamaica", "America/Jamaica"),
    ("Japan", "Asia/Tokyo"),
    ("Kwajalein", "Pacific/Kwajalein"),
    ("Libya", "Africa/Tripoli"),
    ("MET", "Europe/Brussels"),
    ("MST", "America/Phoenix"),
    ("MST7MDT", "America/Denver"),
    ("Mexico/BajaNorte", "America/Tijuana"),
    ("Mexico/BajaSur", "America/Mazatlan"),
    ("Mexico/General", "America/Mexico_City"),
    ("NZ", "Pacific/Auckland"),
    ("NZ-CHAT", "Pacific/Chatham"),
    ("Navajo", "America/Denver"),
    ("PRC", "Asia/Shanghai"),
    ("PST8PDT", "America/Los_Angeles"),
    ("Pacific/Chuuk", "Pacific/Port_Moresby"),
    ("Pacific/Enderbury", "Pacific/Kanton"),
    ("Pacific/Funafuti", "Pacific/Tarawa"),
    ("Pacific/Johnston", "Pacific/Honolulu"),
    ("Pacific/Majuro", "Pacific/Tarawa"),
    ("Pacific/Midway", "Pacific/Pago_Pago"),
    ("Pacific/Pohnpei", "Pacific/Guadalcanal"),
    ("Pacific/Ponape", "Pacific/Guadalcanal"),
    ("Pacific/Saipan", "Pacific/Guam"),
    ("Pacific/Samoa", "Pacific/Pago_Pago"),
    ("Pacific/Truk", "Pacific/Port_Moresby"),
    ("Pacific/Wake", "Pacific/Tarawa"),
    ("Pacific/Wallis", "Pacific/Tarawa"),
    ("Pacific/Yap", "Pacific/Port_Moresby"),
    ("Poland", "Europe/Warsaw"),
    ("Portugal", "Europe/Lisbon"),
    ("ROC", "Asia/Taipei"),
    ("ROK", "Asia/Seoul"),
    ("Singapore", "Asia/Singapore"),
    ("Turkey", "Europe/Istanbul"),
    ("UCT", "Etc/UTC"),
    ("US/Alaska", "America/Anchorage"),
    ("US/Aleutian", "America/Adak"),
    ("US/Arizona", "America/Phoenix"),
    ("US/Central", "America/Chicago"),
    ("US/East-Indiana", "America/Indiana/Indianapolis"),
    ("US/Eastern", "America/New_York"),
    ("US/Hawaii", "Pacific/Honolulu"),
    ("US/Indiana-Starke", "America/Indiana/Knox"),
    ("US/Michigan", "America/Detroit"),
    ("US/Mountain", "America/Denver"),
    ("US/Pacific", "America/Los_Angeles"),
    ("US/Samoa", "Pacific/Pago_Pago"),
    ("UTC", "Etc/UTC"),
    ("Universal", "Etc/UTC"),
    ("W-SU", "Europe/Moscow"),
    ("WET", "Europe/Lisbon"),
    ("Zulu", "Etc/UTC"),
];

/// 合并原 57 项与扩展项后的完整查询真值表（原 57 项排前面，保持优先级与覆盖计数）。
pub(crate) fn all_timezone_expectations() -> Vec<TzExpectation> {
    let mut out =
        Vec::with_capacity(TIMEZONE_EXPECTATIONS.len() + EXTRA_TIMEZONE_EXPECTATIONS.len());
    out.extend_from_slice(TIMEZONE_EXPECTATIONS);
    out.extend_from_slice(EXTRA_TIMEZONE_EXPECTATIONS);
    out
}
/// 与 [`TIMEZONE_EXPECTATIONS`] 下标对齐的采样权重。
pub(crate) const TIMEZONE_WEIGHTS: &[i64] = &[
    // 美洲
    28, 8, 3, 18, 2, 1, 4, 4, 4, 3, 2, 3, // 欧洲
    10, 1, 6, 8, 4, 3, 3, 2, 2, 2, 1, 1, 2, 1, 2, 2, 1, 2, 6, 2, // 亚洲
    30, 3, 4, 10, 5, 3, 1, 2, 2, 1, 2, 4, 2, 1, 2, 1, 1, 2, // 大洋洲 / 非洲
    3, 1, 1, 2, 1, 2, 1,
];

pub(crate) const WINDOWS_VERSIONS: [&str; 3] = ["10.0.0", "13.0.0", "15.0.0"];
pub(crate) const MACOS_VERSIONS: [&str; 3] = ["13.6.0", "14.5.0", "15.0.0"];
pub(crate) const LINUX_VERSIONS: [&str; 3] = ["6.5.0", "6.8.0", "6.1.0"];

/// 品牌档位：Chrome 无 UA 后缀，Edge/Opera/Vivaldi 各有尾部标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrandTier {
    pub brand: &'static str,
    pub version: &'static str,
    pub ua_suffix: &'static str,
    pub weight: i64,
}

pub const BRAND_TIERS: [BrandTier; 4] = [
    BrandTier {
        brand: "Chrome",
        version: "159.0.0.0",
        ua_suffix: "",
        weight: 70,
    },
    BrandTier {
        brand: "Edge",
        version: "159.0.0.0",
        ua_suffix: " Edg/159.0.0.0",
        weight: 18,
    },
    BrandTier {
        brand: "Opera",
        version: "118.0.0.0",
        ua_suffix: " OPR/118.0.0.0",
        weight: 6,
    },
    BrandTier {
        brand: "Vivaldi",
        version: "6.9.3447.41",
        ua_suffix: " Vivaldi/6.9.3447.41",
        weight: 6,
    },
];

pub(crate) const FONTS_WIN: &[&str] = &[
    "Arial",
    "Arial Black",
    "Bahnschrift",
    "Calibri",
    "Cambria",
    "Cambria Math",
    "Candara",
    "Comic Sans MS",
    "Consolas",
    "Constantia",
    "Corbel",
    "Courier New",
    "Ebrima",
    "Franklin Gothic Medium",
    "Gabriola",
    "Gadugi",
    "Georgia",
    "Impact",
    "Ink Free",
    "Javanese Text",
    "Leelawadee UI",
    "Lucida Console",
    "Lucida Sans Unicode",
    "Malgun Gothic",
    "Marlett",
    "Microsoft Himalaya",
    "Microsoft JhengHei",
    "Microsoft YaHei",
    "MingLiU-ExtB",
    "Mongolian Baiti",
    "MS Gothic",
    "MS Outlook",
    "MV Boli",
    "Myanmar Text",
    "Nirmala UI",
    "Palatino Linotype",
    "Segoe Fluent Icons",
    "Segoe MDL2 Assets",
    "Segoe Print",
    "Segoe Script",
    "Segoe UI",
    "Segoe UI Emoji",
    "SimSun",
    "Sitka",
    "Sylfaen",
    "Symbol",
    "Tahoma",
    "Times New Roman",
    "Trebuchet MS",
    "Verdana",
    "Webdings",
    "Wingdings",
    "Yu Gothic",
    "宋体",
    "微软雅黑",
    "黑体",
];

pub(crate) const FONTS_MAC: &[&str] = &[
    "Al Bayan",
    "American Typewriter",
    "Andale Mono",
    "Apple Chancery",
    "Apple Color Emoji",
    "Apple SD Gothic Neo",
    "Apple Symbols",
    "AppleGothic",
    "AppleMyungjo",
    "Arial",
    "Arial Black",
    "Arial Hebrew",
    "Arial Narrow",
    "Arial Rounded MT Bold",
    "Arial Unicode MS",
    "Avenir",
    "Avenir Next",
    "Baskerville",
    "Big Caslon",
    "Bodoni 72",
    "Brush Script MT",
    "Chalkboard",
    "Chalkduster",
    "Charcoal",
    "Cochin",
    "Comic Sans MS",
    "Copperplate",
    "Courier",
    "Courier New",
    "Didot",
    "Futura",
    "Geneva",
    "Georgia",
    "Gill Sans",
    "Helvetica",
    "Helvetica Neue",
    "Herculanum",
    "Hoefler Text",
    "Impact",
    "Lucida Grande",
    "Luminari",
    "Marker Felt",
    "Menlo",
    "Monaco",
    "Noteworthy",
    "Optima",
    "Palatino",
    "Papyrus",
    "Phosphate",
    "PingFang HK",
    "PingFang SC",
    "Raleway",
    "Rockwell",
    "Savoye LET",
    "SignPainter",
    "Skia",
    "Snell Roundhand",
    "Stereo Gothic",
    "Tahoma",
    "Times",
    "Times New Roman",
    "Trattatello",
    "Trebuchet MS",
    "Verdana",
    "Zapf Dingbats",
    "Zapfino",
];

pub(crate) const FONTS_LINUX: &[&str] = &[
    "Bitstream Vera Sans",
    "Cantarell",
    "DejaVu Sans",
    "DejaVu Sans Mono",
    "DejaVu Serif",
    "Droid Sans Fallback",
    "FreeMono",
    "FreeSans",
    "FreeSerif",
    "Liberation Mono",
    "Liberation Sans",
    "Liberation Serif",
    "Noto Color Emoji",
    "Noto Sans",
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "Noto Sans Mono",
    "Noto Serif",
    "Ubuntu",
    "Ubuntu Mono",
    "WenQuanYi Micro Hei",
];

/// WebGL 常见扩展清单子集。
pub(crate) const WEBGL_EXTENSIONS: &[&str] = &[
    "ANGLE_instanced_arrays",
    "EXT_blend_minmax",
    "EXT_clip_control",
    "EXT_color_buffer_half_float",
    "EXT_depth_clamp",
    "EXT_disjoint_timer_query",
    "EXT_float_blend",
    "EXT_frag_depth",
    "EXT_polygon_offset_clamp",
    "EXT_shader_texture_lod",
    "EXT_texture_compression_bptc",
    "EXT_texture_compression_rgtc",
    "EXT_texture_filter_anisotropic",
    "EXT_texture_mirror_clamp_to_edge",
    "EXT_sRGB",
    "KHR_parallel_shader_compile",
    "OES_element_index_uint",
    "OES_fbo_render_mipmap",
    "OES_standard_derivatives",
    "OES_texture_float",
    "OES_texture_float_linear",
    "OES_texture_half_float",
    "OES_texture_half_float_linear",
    "OES_vertex_array_object",
    "WEBGL_blend_func_extended",
    "WEBGL_color_buffer_float",
    "WEBGL_compressed_texture_s3tc",
    "WEBGL_debug_renderer_info",
    "WEBGL_debug_shaders",
    "WEBGL_depth_texture",
    "WEBGL_draw_buffers",
    "WEBGL_lose_context",
    "WEBGL_multi_draw",
    "WEBGL_polygon_mode",
];

/// 「只属于某个 OS」的字体：拦「Windows 报 PingFang」这类矛盾。
pub(crate) const ALIEN_FONTS: &[(&str, &str)] = &[
    ("DejaVu Sans", "linux"),
    ("DejaVu Serif", "linux"),
    ("DejaVu Sans Mono", "linux"),
    ("Liberation Sans", "linux"),
    ("Liberation Serif", "linux"),
    ("Liberation Mono", "linux"),
    ("Ubuntu", "linux"),
    ("Cantarell", "linux"),
    ("PingFang SC", "macos"),
    ("PingFang HK", "macos"),
    ("Hiragino Sans", "macos"),
    ("Menlo", "macos"),
    ("Monaco", "macos"),
    ("Lucida Grande", "macos"),
    ("Segoe UI", "windows"),
    ("SimSun", "windows"),
    ("Microsoft YaHei", "windows"),
    ("Malgun Gothic", "windows"),
    ("Segoe MDL2 Assets", "windows"),
];

/// `userAgentData.getHighEntropyValues(['fullVersionList'])` 的一条。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct BrandVersion {
    #[serde(default, rename = "brand")]
    pub brand: String,
    #[serde(default, rename = "version")]
    pub version: String,
}

/// 一条语音的 Go `%+v` 形态（Validate 的错误文案用）。
pub(crate) fn voice_plus_v(v: &Voice) -> String {
    format!(
        "{{Name:{} Lang:{} VoiceURI:{} Local:{} Default:{}}}",
        v.name, v.lang, v.voice_uri, v.local, v.default
    )
}
