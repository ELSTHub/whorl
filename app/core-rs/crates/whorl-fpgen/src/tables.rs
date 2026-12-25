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
