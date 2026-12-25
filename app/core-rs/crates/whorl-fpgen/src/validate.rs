//! `Validate`：指纹里所有内部矛盾项；空切片 = 自洽（Go `fpgen.go`）。

use crate::gofmt::{quote, v_strs};
use crate::tables::{
    ALIEN_FONTS, CPU_MEMORY_PAIRS, SCREEN_TIERS_DESKTOP, SCREEN_TIERS_MACOS, voice_plus_v,
};
use crate::{Fingerprint, expected_locales_for, locale_allowed_for_timezone};

fn cpu_memory_ok(cores: i64, mem_gb: i64) -> bool {
    CPU_MEMORY_PAIRS
        .iter()
        .any(|p| p.0 == cores && p.1 == mem_gb)
}

fn screen_in_tiers(w: i64, h: i64) -> bool {
    SCREEN_TIERS_DESKTOP
        .iter()
        .chain(SCREEN_TIERS_MACOS)
        .any(|s| s.w == w && s.h == h)
}

fn dpr_in_tiers(dpr: f64) -> bool {
    [1.0, 1.25, 1.5, 2.0].contains(&dpr)
}

fn is_hardware_gpu(vendor: &str) -> bool {
    ["NVIDIA", "AMD", "Intel", "Apple"]
        .iter()
        .any(|k| vendor.contains(k))
}

fn primary_subtag(locale: &str) -> &str {
    match locale.find('-') {
        Some(0) | None => locale,
        Some(i) => &locale[..i],
    }
}

fn dup_strings(ss: &[String]) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut dup: Vec<String> = Vec::new();
    for s in ss {
        if seen.contains(&s.as_str()) {
            dup.push(s.clone());
        }
        seen.push(s.as_str());
    }
    dup
}

/// Go `fmt.Sprintf("%g", x)` 的最小复刻（Validate 里只用于 DPR）。
fn go_g(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e6 {
        return format!("{}", x as i64);
    }
    format!("{x}")
}

/// 返回指纹里所有内部矛盾项；空 = 自洽。
#[must_use]
pub fn validate(fp: &Fingerprint) -> Vec<String> {
    let mut bad: Vec<String> = Vec::new();
    macro_rules! add {
        ($($arg:tt)*) => { bad.push(format!($($arg)*)) };
    }

    // 1) OS 必须在白名单里
    if !matches!(fp.os_type.as_str(), "windows" | "macos" | "linux") {
        add!("osType={} 不是 windows|macos|linux", quote(&fp.os_type));
    }

    // 2) CPU / 内存
    if !cpu_memory_ok(fp.cpu_cores, fp.memory_gb) {
        add!(
            "CPU/内存矛盾：{} 核 / {}G 不在档位表内",
            fp.cpu_cores,
            fp.memory_gb
        );
    }
    if fp.device_memory <= 0 {
        add!("deviceMemory={} 非法（必须是 1..8）", fp.device_memory);
    } else if fp.device_memory > 8 {
        add!("deviceMemory={} 超过 Chromium 上限 8", fp.device_memory);
    } else if fp.device_memory > fp.memory_gb {
        add!(
            "deviceMemory={} 大于物理内存 {}G",
            fp.device_memory,
            fp.memory_gb
        );
    }

    // 3) 屏幕
    if !screen_in_tiers(fp.screen_width, fp.screen_height) {
        add!(
            "屏幕 {}x{} 不在真实分辨率档位表",
            fp.screen_width,
            fp.screen_height
        );
    }
    if fp.avail_width <= 0 || fp.avail_height <= 0 {
        add!("可用区 {}x{} 非法", fp.avail_width, fp.avail_height);
    }
    if fp.avail_width > fp.screen_width {
        add!(
            "availWidth({}) > screenWidth({})：可用区不可能比屏幕宽",
            fp.avail_width,
            fp.screen_width
        );
    }
    if fp.avail_height >= fp.screen_height {
        add!(
            "availHeight({}) >= screenHeight({})：没有任务栏/菜单栏差，是头号破绽",
            fp.avail_height,
            fp.screen_height
        );
    }
    if !dpr_in_tiers(fp.device_pixel_ratio) {
        add!(
            "devicePixelRatio={} 不在真实档位（1 / 1.25 / 1.5 / 2）",
            go_g(fp.device_pixel_ratio)
        );
    }
    if fp.screen_width >= 3840 && fp.device_pixel_ratio < 1.5 {
        add!(
            "4K 屏 {}x{} 配 DPR={} 极罕见（Windows 4K 默认 150% 缩放）",
            fp.screen_width,
            fp.screen_height,
            go_g(fp.device_pixel_ratio)
        );
    }

    // 4) timezone ↔ locale
    if fp.timezone.is_empty() {
        add!("timezone 为空");
    } else if fp.locale.is_empty() {
        add!("locale 为空");
    } else if !locale_allowed_for_timezone(&fp.locale, &fp.timezone) {
        let cands = expected_locales_for(&fp.timezone);
        if cands.is_empty() {
            add!(
                "timezone={} 不在时区-语言真值表里（表未覆盖，不能放行）",
                quote(&fp.timezone)
            );
        } else {
            add!(
                "timezone={} 与 locale={} 矛盾（该时区应为 {}）",
                quote(&fp.timezone),
                quote(&fp.locale),
                v_strs(&cands)
            );
        }
    }

    // 5) languages / Accept-Language
    if fp.languages.is_empty() {
        add!("languages 为空");
    } else {
        if fp.languages[0] != fp.locale {
            add!(
                "languages[0]={} 与 locale={} 不一致",
                quote(&fp.languages[0]),
                quote(&fp.locale)
            );
        }
        let base = primary_subtag(&fp.locale);
        if fp.languages.len() > 1 && fp.languages[1] != base {
            add!(
                "languages[1]={} 不是 locale 的主语言 {}",
                quote(&fp.languages[1]),
                quote(base)
            );
        }
        for dup in dup_strings(&fp.languages) {
            add!("languages 有重复项 {}", quote(&dup));
        }
    }
    if !fp.accept_language.is_empty() {
        let mut first = fp.accept_language.as_str();
        if let Some(i) = first.find(',') {
            first = &first[..i];
        }
        if first != fp.locale {
            add!(
                "accept-language 首项 {} 与 locale={} 不一致",
                quote(first),
                quote(&fp.locale)
            );
        }
        if fp.accept_language.contains("q=") {
            add!(
                "accept-language 带了 q 权重（{}）：真实 navigator.languages 不长这样",
                quote(&fp.accept_language)
            );
        }
    }

    // 6) 平台三元组
    match fp.os_type.as_str() {
        "windows" => {
            if fp.platform != "Win32" || fp.ua_platform != "Windows" {
                add!(
                    "windows 却报 platform={} / uaPlatform={}",
                    quote(&fp.platform),
                    quote(&fp.ua_platform)
                );
            }
            if !fp.user_agent.contains("Windows NT") {
                add!("windows 的 UA 不含 Windows NT：{}", fp.user_agent);
            }
        }
        "macos" => {
            if fp.platform != "MacIntel" || fp.ua_platform != "macOS" {
                add!(
                    "macos 却报 platform={} / uaPlatform={}",
                    quote(&fp.platform),
                    quote(&fp.ua_platform)
                );
            }
            if !fp.user_agent.contains("Macintosh") {
                add!("macos 的 UA 不含 Macintosh：{}", fp.user_agent);
            }
        }
        "linux" => {
            if fp.platform != "Linux x86_64" || fp.ua_platform != "Linux" {
                add!(
                    "linux 却报 platform={} / uaPlatform={}",
                    quote(&fp.platform),
                    quote(&fp.ua_platform)
                );
            }
            if !fp.user_agent.contains("X11; Linux") {
                add!("linux 的 UA 不含 X11; Linux：{}", fp.user_agent);
            }
        }
        _ => {}
    }

    // 7) UA 尾部与 brand
    match fp.brand.as_str() {
        "Chrome" => {
            if fp.user_agent.contains("Edg/")
                || fp.user_agent.contains("OPR/")
                || fp.user_agent.contains("Vivaldi/")
            {
                add!("brand=Chrome 但 UA 带其它品牌后缀：{}", fp.user_agent);
            }
        }
        "Edge" => {
            if !fp.user_agent.contains(&format!("Edg/{}", fp.brand_version)) {
                add!("brand=Edge 但 UA 后缀不是 Edg/{}", fp.brand_version);
            }
        }
        "Opera" => {
            if !fp.user_agent.contains(&format!("OPR/{}", fp.brand_version)) {
                add!("brand=Opera 但 UA 后缀不是 OPR/{}", fp.brand_version);
            }
        }
        "Vivaldi" => {
            if !fp
                .user_agent
                .contains(&format!("Vivaldi/{}", fp.brand_version))
            {
                add!("brand=Vivaldi 但 UA 后缀不是 Vivaldi/{}", fp.brand_version);
            }
        }
        _ => add!("未知 brand={}", quote(&fp.brand)),
    }

    // 8) GPU 与 OS
    if fp.gpu.vendor.is_empty() || fp.gpu.renderer.is_empty() {
        add!(
            "GPU vendor/renderer 不成对（vendor={} renderer={}）",
            quote(&fp.gpu.vendor),
            quote(&fp.gpu.renderer)
        );
    } else {
        let r = fp.gpu.renderer.as_str();
        let v = fp.gpu.vendor.as_str();
        let has_apple = r.contains("Apple") || v.contains("Apple");
        let has_d3d = r.contains("Direct3D11");
        let has_metal = r.contains("Metal");
        let has_gl = r.contains("OpenGL");
        match fp.os_type.as_str() {
            "windows" => {
                if has_apple || has_metal {
                    add!("windows 报了 Apple/Metal GPU：{}", r);
                }
                if is_hardware_gpu(v) && !has_d3d {
                    add!("windows 的硬件 GPU 串不带 Direct3D11：{}", r);
                }
            }
            "macos" => {
                if !has_apple {
                    add!("macos 的 GPU 不是 Apple：{}", r);
                }
                if has_d3d {
                    add!("macos 报了 Direct3D11：{}", r);
                }
            }
            "linux" => {
                if has_apple || has_metal || has_d3d {
                    add!("linux 报了 Apple/Metal/D3D11：{}", r);
                }
                if is_hardware_gpu(v) && !has_gl {
                    add!("linux 的硬件 GPU 串不带 OpenGL：{}", r);
                }
            }
            _ => {}
        }
        if fp.gpu.max_texture != 16384 {
            add!(
                "GPU maxTexture={} 不在主流档位（16384）",
                fp.gpu.max_texture
            );
        }
        if fp.gpu.extensions.is_empty() {
            add!("GPU extensions 为空");
        }
    }

    // 9) 触控点
    if fp.max_touch_points != 0 {
        if fp.os_type != "windows" {
            add!(
                "{} 却报 maxTouchPoints={}（非 Windows 触摸设备不常见）",
                fp.os_type,
                fp.max_touch_points
            );
        }
        if !matches!(fp.max_touch_points, 5 | 10) {
            add!(
                "maxTouchPoints={} 不在桌面真实档位（0/5/10）",
                fp.max_touch_points
            );
        }
        if fp.os_type == "windows" && fp.screen_width >= 3840 {
            add!(
                "Windows 4K（{} 宽）却报 maxTouchPoints={}",
                fp.screen_width,
                fp.max_touch_points
            );
        }
    }

    // 10) 数组型指纹
    if fp.fonts.len() < 10 {
        add!("fonts 过少（{}）", fp.fonts.len());
    }
    if fp.speech_voices.len() < 4 {
        add!("speechVoices 过少（{}）", fp.speech_voices.len());
    }
    if fp.lighting.len() < 4 {
        add!("lighting 过少（{}）", fp.lighting.len());
    }
    for f in &fp.fonts {
        if let Some((_, alien)) = ALIEN_FONTS.iter().find(|(name, _)| name == f)
            && *alien != fp.os_type
        {
            add!("fonts 里混进了 {} 专属字体 {}", alien, quote(f));
            break;
        }
    }
    if !fp.voice_list.is_empty() {
        if fp.voice_list[0].lang != fp.locale {
            add!(
                "语音首项 lang={} 与 locale={} 不一致",
                quote(&fp.voice_list[0].lang),
                quote(&fp.locale)
            );
        }
        let mut def = 0;
        for v in &fp.voice_list {
            if v.default {
                def += 1;
            }
            if v.name.is_empty() || v.lang.is_empty() || v.voice_uri.is_empty() {
                add!("语音条目字段不全：{}", voice_plus_v(v));
                break;
            }
        }
        if def != 1 {
            add!("语音 default 条目数={}（必须恰好 1）", def);
        }
        let n = fp.voice_list.len();
        match fp.os_type.as_str() {
            "macos" => {
                if !(8..=12).contains(&n) {
                    add!("macOS 语音数={} 不在 8..12", n);
                }
            }
            "linux" => {
                if !(2..=4).contains(&n) {
                    add!("linux 语音数={} 不在 2..4", n);
                }
            }
            _ => {
                if !(6..=10).contains(&n) {
                    add!("windows 语音数={} 不在 6..10", n);
                }
            }
        }
    }

    // 11) 派生种子
    if fp.cookie_seed.len() != 16 {
        add!("cookieSeed={} 不是 16 位十六进制", quote(&fp.cookie_seed));
    } else if !fp
        .cookie_seed
        .bytes()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        add!("cookieSeed={} 含非十六进制字符", quote(&fp.cookie_seed));
    }
    if fp.seed == 0 {
        add!("seed=0（内核会当成未设置）");
    }

    bad
}
