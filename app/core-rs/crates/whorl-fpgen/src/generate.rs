//! `Generate` / `GenerateOnce` / `NextSeed` / `Regenerate`（Go `fpgen.go`）。

use crate::fonts::fonts_for;
use crate::gputable::kernel_gpu_for;
use crate::rng::Rng;
use crate::tables::{
    BRAND_TIERS, CPU_MEMORY_PAIRS, CPU_MEMORY_WEIGHTS, GpuTier, LINUX_VERSIONS, MACOS_VERSIONS,
    SCREEN_TIERS_DESKTOP, SCREEN_TIERS_MACOS, TIMEZONE_EXPECTATIONS, TIMEZONE_WEIGHTS,
    WEBGL_EXTENSIONS, WINDOWS_VERSIONS, gpu_table_for,
};
use crate::taskbar::taskbar_fallback_for;
use crate::validate::validate;
use crate::voices::{voice_names, voices_for};
use crate::webgpu::{web_gpu_adapter_for, web_gpu_available};
use crate::{BrandVersion, Fingerprint, GPUInfo};
use whorl_model::Window;

/// 生成后自检的轮数上限（首轮 + 9 次重采样）。
pub(crate) const MAX_RESAMPLE: i32 = 10;

fn trunc_runes(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn lighting(gpu: &GPUInfo) -> Vec<String> {
    let mut out = vec![
        format!("MAX_TEXTURE_SIZE={}", gpu.max_texture),
        "MAX_VERTEX_UNIFORM_VECTORS=1024".to_string(),
        "MAX_FRAGMENT_UNIFORM_VECTORS=1024".to_string(),
        "MAX_VARYING_VECTORS=30".to_string(),
        "MAX_RENDERBUFFER_SIZE=16384".to_string(),
        "SHADING_LANGUAGE_VERSION=WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 Chromium)".to_string(),
    ];
    out.sort();
    out
}

fn build_platform(fp: &mut Fingerprint, rg: &mut Rng) {
    match fp.os_type.as_str() {
        "windows" => {
            fp.platform = "Win32".into();
            fp.ua_platform = "Windows".into();
            fp.platform_version = rg.pick(&WINDOWS_VERSIONS).to_string();
        }
        "macos" => {
            fp.platform = "MacIntel".into();
            fp.ua_platform = "macOS".into();
            fp.platform_version = rg.pick(&MACOS_VERSIONS).to_string();
        }
        _ => {
            fp.platform = "Linux x86_64".into();
            fp.ua_platform = "Linux".into();
            fp.platform_version = rg.pick(&LINUX_VERSIONS).to_string();
        }
    }
}

fn touch_points_for(fp: &Fingerprint, rg: &mut Rng) -> i64 {
    if fp.os_type != "windows" {
        return 0;
    }
    if fp.screen_width >= 3840 {
        return 0;
    }
    if fp.screen_width > 2560 {
        return 0;
    }
    let denom = if fp.platform_version == "13.0.0" || fp.platform_version == "15.0.0" {
        3
    } else {
        8
    };
    if rg.intn(denom) == 0 { 10 } else { 0 }
}

pub(crate) fn build_ua(fp: &mut Fingerprint, bt: &crate::tables::BrandTier) {
    let head = match fp.os_type.as_str() {
        "windows" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
        "macos" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
        _ => "Mozilla/5.0 (X11; Linux x86_64)",
    };
    fp.user_agent = format!(
        "{head} AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36{}",
        bt.ua_suffix
    );
    fp.full_version_list = vec![
        BrandVersion {
            brand: "Chromium".into(),
            version: "159.0.8154.113".into(),
        },
        BrandVersion {
            brand: "Google Chrome".into(),
            version: "159.0.8154.113".into(),
        },
    ];
    match bt.brand {
        "Edge" => fp.full_version_list.push(BrandVersion {
            brand: "Microsoft Edge".into(),
            version: "159.0.0.0".into(),
        }),
        "Opera" => {
            fp.full_version_list = vec![
                BrandVersion {
                    brand: "Opera".into(),
                    version: "118.0.0.0".into(),
                },
                BrandVersion {
                    brand: "Chromium".into(),
                    version: "159.0.8154.113".into(),
                },
            ];
        }
        "Vivaldi" => {
            fp.full_version_list = vec![
                BrandVersion {
                    brand: "Vivaldi".into(),
                    version: "6.9.3447.41".into(),
                },
                BrandVersion {
                    brand: "Chromium".into(),
                    version: "159.0.8154.113".into(),
                },
            ];
        }
        _ => {}
    }
}

fn gpu_info(vendor: &str, renderer: &str, version: &str) -> GPUInfo {
    GPUInfo {
        vendor: vendor.to_string(),
        renderer: renderer.to_string(),
        version: version.to_string(),
        mirror: trunc_runes(renderer, 8),
        max_texture: 16384,
        extensions: WEBGL_EXTENSIONS.iter().map(|s| (*s).to_string()).collect(),
    }
}

pub(crate) fn generate_once(os_type: &str, seed: i64) -> Fingerprint {
    let os_type = match os_type {
        "windows" | "macos" | "linux" => os_type,
        _ => "windows",
    };
    let seed = if seed == 0 { 10000 } else { seed };
    let mut rg = Rng::new(seed, 0xA1);
    let mut fp = Fingerprint {
        seed,
        os_type: os_type.to_string(),
        ..Fingerprint::default()
    };

    // 1) CPU / 内存成对
    let ci = rg.weighted(&CPU_MEMORY_WEIGHTS);
    fp.cpu_cores = CPU_MEMORY_PAIRS[ci].0;
    fp.memory_gb = CPU_MEMORY_PAIRS[ci].1;
    fp.device_memory = fp.memory_gb.min(8);

    // 2) 屏幕档位 + DPR（macOS 走 Retina 表，Windows / Linux 走桌面表）
    let tiers = if os_type == "macos" {
        SCREEN_TIERS_MACOS
    } else {
        SCREEN_TIERS_DESKTOP
    };
    let sw: Vec<i64> = tiers.iter().map(|s| s.weight).collect();
    let st = tiers[rg.weighted(&sw)];
    fp.screen_width = st.w;
    fp.screen_height = st.h;
    fp.device_pixel_ratio = st.dpr;
    fp.color_depth = 24;
    fp.pixel_depth = 24;

    // 3) 品牌 + 版本
    //
    // 随机生成只出 Chrome：随包内核是 Chromium，并没有 Edge/Opera/Vivaldi 的
    // 品牌专属表面（例如 Edge 的 PDF 查看器挂载方式不同）。随机发非 Chrome 的
    // UA 尾会与内核真实行为分叉：pixelscan 对 Edge UA 会追加 mandatory 的
    // PDF_PLUGIN core test，其 iframe load 回调因拿不到 <embed> 抛错卡死，
    // 最终被 20s watchdog 判成 "Masking detected"。显式覆盖（PUT brand /
    // --fingerprint-brand）仍走 BRAND_TIERS 的全档位，不受这里影响。
    //
    // 仍按原权重表消费一次 RNG，保证同一 seed 后续字段的随机序列不变。
    let bw: Vec<i64> = BRAND_TIERS.iter().map(|b| b.weight).collect();
    let _ = rg.weighted(&bw);
    let bt = &BRAND_TIERS[0];
    fp.brand = bt.brand.to_string();
    fp.brand_version = bt.version.to_string();

    // 4) locale / timezone 成对
    let ti = rg.weighted(TIMEZONE_WEIGHTS);
    fp.timezone = TIMEZONE_EXPECTATIONS[ti].timezone.to_string();
    let cands = TIMEZONE_EXPECTATIONS[ti].locales;
    let mut lc = 0usize;
    if cands.len() > 1 && rg.intn(5) == 0 {
        lc = 1 + rg.intn(cands.len() - 1);
    }
    fp.locale = cands[lc].to_string();

    // 5) 平台 / 版本 / UA
    build_platform(&mut fp, &mut rg);
    build_ua(&mut fp, bt);

    // 6) 可用区
    fp.avail_width = fp.screen_width;
    fp.avail_height = fp.screen_height - taskbar_fallback_for(os_type);

    // 7) 触控点数
    fp.max_touch_points = touch_points_for(&fp, &mut rg);

    // 8) 语言列表
    let base = fp.locale.split('-').next().unwrap_or("").to_string();
    fp.languages = vec![fp.locale.clone(), base.clone()];
    fp.accept_language = format!("{},{}", fp.locale, base);

    // 9) GPU 成对
    if let Some((kv, kr)) = kernel_gpu_for(os_type, seed) {
        fp.gpu = gpu_info(&kv, &kr, "WebGL 1.0 (OpenGL ES 2.0 Chromium)");
    } else {
        let gt: &[GpuTier] = gpu_table_for(os_type);
        let g = &gt[rg.intn(gt.len())];
        fp.gpu = gpu_info(g.vendor, g.renderer, g.version);
    }

    // 10) 三组数组型指纹
    match os_type {
        "windows" => {
            fp.fonts = fonts_for("windows", seed, true);
            fp.voice_list = voices_for("windows", &fp.locale);
        }
        "macos" => {
            fp.fonts = fonts_for("macos", seed, true);
            fp.voice_list = voices_for("macos", &fp.locale);
        }
        _ => {
            fp.fonts = fonts_for("linux", seed, true);
            fp.voice_list = voices_for("linux", &fp.locale);
        }
    }
    fp.speech_voices = voice_names(&fp.voice_list);
    fp.web_gpu = web_gpu_adapter_for(&fp.gpu.vendor, &fp.gpu.renderer);
    fp.web_gpu_on = web_gpu_available(os_type);
    fp.lighting = lighting(&fp.gpu);

    // 11) 注入层种子
    fp.canvas_seed = Rng::new(seed, 0xC1).next() as u32;
    fp.audio_seed = Rng::new(seed, 0xC2).next() as u32;
    fp.rects_seed = Rng::new(seed, 0xC3).next() as u32;
    fp.cookie_seed = format!("{:016x}", Rng::new(seed, 0xC4).next());

    fp
}

/// 由 `(osType, seed)` 确定性地产出一份自洽指纹；有矛盾就换派生 seed 重采样（最多 10 轮）。
#[must_use]
pub fn generate(os_type: &str, seed: i64) -> Fingerprint {
    let seed = if seed == 0 { 10000 } else { seed };
    let mut fp = generate_once(os_type, seed);
    fp.seed = seed;
    let mut problems = validate(&fp);
    let mut round = 1;
    while round < MAX_RESAMPLE && !problems.is_empty() {
        let retry_seed = next_seed(seed + i64::from(round) * 7919);
        let mut cand = generate_once(os_type, retry_seed);
        cand.seed = seed;
        if let Some((kv, kr)) = kernel_gpu_for(os_type, seed) {
            cand.gpu.vendor = kv;
            cand.gpu.mirror = trunc_runes(&kr, 8);
            cand.gpu.renderer = kr;
        }
        let p = validate(&cand);
        if p.len() < problems.len() {
            fp = cand;
            problems = p;
        }
        round += 1;
    }
    fp
}

/// 由当前 seed 派生下一个 seed（splitmix64 走一步）。
#[must_use]
pub fn next_seed(seed: i64) -> i64 {
    let mut r = Rng::new(seed, 0x5EED);
    ((r.next() & 0x7FFF_FFFF) as i64) + 10000
}

/// 保留 osType，换一个新 seed 重新生成整份指纹。
#[must_use]
pub fn regenerate(fp: &Fingerprint) -> Fingerprint {
    generate(&fp.os_type, next_seed(fp.seed))
}

/// 窗口声明的触控形态解析成内核使用的那一档（laptop / tablet）。
#[must_use]
pub fn touch_device_of(w: &Window, fp: &Fingerprint) -> String {
    match w.touch_device_type.as_str() {
        "laptop" | "tablet" => return w.touch_device_type.clone(),
        _ => {}
    }
    let (sw, _, _, _, dpr) = crate::normalize_screen::normalize_screen(
        fp.screen_width,
        fp.screen_height,
        fp.avail_width,
        fp.avail_height,
        fp.device_pixel_ratio,
    );
    let cores = if w.device_cpu != 0 {
        w.device_cpu
    } else {
        fp.cpu_cores
    };
    const TABLET_MAX_LOGICAL_WIDTH: i64 = 1600;
    const TABLET_MAX_CORES: i64 = 4;
    if sw <= TABLET_MAX_LOGICAL_WIDTH && dpr <= 1.0 && cores > 0 && cores <= TABLET_MAX_CORES {
        return "tablet".to_string();
    }
    "laptop".to_string()
}

/// 把生成的指纹写进 Window 的对应字段（保留 ID/Name/布局等用户设定）。
pub fn apply(w: &mut Window, fp: &Fingerprint) {
    w.seed = fp.seed;
    w.os_type = fp.os_type.clone();
    w.user_agent = fp.user_agent.clone();
    w.user_agent_manual = false;
    w.timezone = fp.timezone.clone();
    w.language_view = fp.locale.clone();
    w.device_cpu = fp.cpu_cores;
    w.device_memory = fp.device_memory;
    w.max_touch_points = fp.max_touch_points;
    w.web_gl_firm = fp.gpu.vendor.clone();
    w.web_gl_version = fp.gpu.renderer.clone();
    w.canvas_seed = fp.canvas_seed.to_string();
    w.cookie_seed = fp.cookie_seed.clone();
    w.client_rects_value = (fp.rects_seed % 1000000).to_string();
    w.platform_version = fp.platform_version.clone();
    crate::platformversion::pin_platform_version(w);
    w.brand = fp.brand.clone();
    w.brand_version = fp.brand_version.clone();
}

/// 按 seed 重新派生一整套指纹，再叠加窗口显式声明的屏幕档位（`screenPreset`）覆盖。
#[must_use]
pub fn from_window(w: &Window) -> Fingerprint {
    let mut fp = generate(&w.os_type, w.seed);
    if let Some(dims) = w
        .screen_preset
        .as_deref()
        .and_then(crate::screen_preset_dims)
    {
        let (sw, sh, dpr) = dims;
        fp.screen_width = sw;
        fp.screen_height = sh;
        fp.avail_width = sw;
        fp.avail_height = crate::taskbar::avail_height_for(w, sh);
        fp.device_pixel_ratio = dpr;
    }
    fp
}

/// 自然桌面窗口尺寸派生盐（独立于 `generate` 的 `0xA1`，互不影响 RNG 序列）。
const WINDOW_DIMS_SALT: u64 = 0xD1D7;

/// 派生适合宿主屏幕的自然窗口尺寸 `(width, height)`（8px 对齐，不改 `from_window` / `apply`）。
///
/// 大屏按常见桌面窗口区间 `1160..=1520 × 720..=960` 离散采样，再按 `(screen_w, avail_h)`
/// 安全裁剪：优先留 `64px` 水平边距与 `48px` 垂直边距，空间不足时回落到 `<= screen_w` /
/// `<= avail_h`；在允许空间内尽量不低于 `640x480`。
#[must_use]
pub fn natural_window_dims(seed: i64, screen_w: i64, screen_h: i64, avail_h: i64) -> (i64, i64) {
    let _ = screen_h;
    fn axis_dims(raw_cap: i64, pref_lo: i64, pref_hi: i64, min_dim: i64, rng: &mut Rng) -> i64 {
        // 向下取 8 的倍数，保证上界本身 8px 对齐。
        let hi_cap = raw_cap - raw_cap.rem_euclid(8);
        let hi = pref_hi.min(hi_cap).max(8);
        let lo = if hi >= pref_lo {
            pref_lo
        } else {
            min_dim.min(hi).max(8)
        };
        let steps = ((hi - lo) / 8 + 1) as usize;
        lo + 8 * rng.intn(steps) as i64
    }

    let mut rng = Rng::new(seed, WINDOW_DIMS_SALT);
    // 宽：优先 screen_w - 64；若屏幕窄到放不下 640 最小宽，则放宽到 screen_w。
    let w_cap = if screen_w <= 0 {
        640
    } else if screen_w - 64 >= 640 {
        screen_w - 64
    } else {
        screen_w
    };
    // 高：优先 avail_h - 48；若可用高度矮到放不下 480 最小高，则放宽到 avail_h。
    let h_cap = if avail_h <= 0 {
        480
    } else if avail_h - 48 >= 480 {
        avail_h - 48
    } else {
        avail_h
    };
    let w = axis_dims(w_cap, 1160, 1520, 640, &mut rng);
    let h = axis_dims(h_cap, 720, 960, 480, &mut rng);
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 随机生成（seed 派生）永远只发 Chrome；显式品牌覆盖仍由 `derive_user_agent` 负责。
    #[test]
    fn random_generation_is_always_chrome() {
        for os in ["windows", "macos", "linux"] {
            for seed in 1..=400i64 {
                let fp = generate(os, seed);
                assert_eq!(fp.brand, "Chrome", "{os}/{seed}");
                assert!(
                    !fp.user_agent.contains("Edg/"),
                    "{os}/{seed}: {}",
                    fp.user_agent
                );
                assert!(
                    !fp.user_agent.contains("OPR/"),
                    "{os}/{seed}: {}",
                    fp.user_agent
                );
                assert!(
                    !fp.user_agent.contains("Vivaldi/"),
                    "{os}/{seed}: {}",
                    fp.user_agent
                );
                assert!(
                    fp.full_version_list
                        .iter()
                        .all(|b| b.brand != "Microsoft Edge"),
                    "{os}/{seed}"
                );
            }
        }
        // 显式品牌覆盖不受随机生成策略影响（PUT brand / --fingerprint-brand）。
        assert!(
            crate::derive_user_agent("windows", "Edge", "150.0.0.0").ends_with(" Edg/150.0.0.0")
        );
    }

    #[test]
    fn desktop_seed_screen_tiers_exclude_low_res_and_1080p_scaling() {
        for os in ["windows", "linux"] {
            for seed in 1..=1000i64 {
                let fp = generate(os, seed);
                let (sw, sh, dpr) = (fp.screen_width, fp.screen_height, fp.device_pixel_ratio);
                for (bad_w, bad_h) in [(1536, 864), (1600, 900), (1440, 900), (1366, 768)] {
                    assert_ne!(
                        (sw, sh),
                        (bad_w, bad_h),
                        "{os}/{seed} 不应产出低分或 1080p 缩放档"
                    );
                }
                assert!(
                    SCREEN_TIERS_DESKTOP
                        .iter()
                        .any(|t| t.w == sw && t.h == sh && (t.dpr - dpr).abs() < 1e-9),
                    "{os}/{seed}: {sw}x{sh}@{dpr} 不在桌面档位表"
                );

                let (pw, ph) = (
                    (sw as f64 * dpr + 0.5) as i64,
                    (sh as f64 * dpr + 0.5) as i64,
                );
                if (pw, ph) == (1920, 1080) {
                    assert!(
                        (dpr - 1.0).abs() < 1e-9,
                        "{os}/{seed}: 1080p 物理屏禁止放大，实际 DPR={dpr}"
                    );
                }
                if dpr > 1.0 {
                    assert!(
                        matches!((pw, ph), (2560, 1440) | (3840, 2160)),
                        "{os}/{seed}: DPR={dpr} 只允许物理 2K/4K，实际 {pw}x{ph}"
                    );
                }
                assert!(validate(&fp).is_empty(), "{os}/{seed}: {:?}", validate(&fp));
            }
        }
    }

    #[test]
    fn macos_seed_screen_tiers_are_all_retina() {
        for seed in 1..=200i64 {
            let fp = generate("macos", seed);
            assert!(
                (fp.device_pixel_ratio - 2.0).abs() < 1e-9,
                "macos/{seed}: DPR != 2.0"
            );
            assert!(
                SCREEN_TIERS_MACOS.iter().any(|t| {
                    t.w == fp.screen_width
                        && t.h == fp.screen_height
                        && (t.dpr - fp.device_pixel_ratio).abs() < 1e-9
                }),
                "macos/{seed}: {}x{}@{} 不在 SCREEN_TIERS_MACOS",
                fp.screen_width,
                fp.screen_height,
                fp.device_pixel_ratio
            );
            assert!(
                validate(&fp).is_empty(),
                "macos/{seed}: {:?}",
                validate(&fp)
            );
        }
    }

    #[test]
    fn screen_presets_match_minimal_tiers() {
        assert_eq!(crate::screen_preset_dims("1536x864"), None);
        assert_eq!(
            crate::screen_preset_dims("1920x1080"),
            Some((1920, 1080, 1.0))
        );
        assert_eq!(
            crate::screen_preset_dims("2560x1440"),
            Some((2560, 1440, 1.0))
        );
        assert_eq!(
            crate::screen_preset_dims("2048x1152"),
            Some((2048, 1152, 1.25))
        );
        assert_eq!(
            crate::screen_preset_dims("3840x2160"),
            Some((2560, 1440, 1.5))
        );
        assert_eq!(
            crate::screen_preset_dims("3840x2160@2"),
            Some((1920, 1080, 2.0))
        );
        assert_eq!(crate::SCREEN_PRESETS.len(), 5);
    }

    #[test]
    fn natural_window_dims_is_deterministic_and_diverse() {
        for (sw, sh, ah) in [(1920, 1080, 1040), (2560, 1440, 1400), (1366, 768, 728)] {
            for seed in [1i64, 42, 880303, 1796571029070, -7] {
                let a = natural_window_dims(seed, sw, sh, ah);
                let b = natural_window_dims(seed, sw, sh, ah);
                assert_eq!(a, b, "同 seed 必须确定性一致: {seed}");
            }
            let unique: std::collections::BTreeSet<(i64, i64)> = (1..=128)
                .map(|seed| natural_window_dims(seed, sw, sh, ah))
                .collect();
            assert!(
                unique.len() >= 12,
                "{sw}x{sh} 不同 seed 应产出多种尺寸，实际 {}",
                unique.len()
            );
        }
    }

    #[test]
    fn natural_window_dims_stays_in_bounds_and_8px_aligned() {
        let screens = [
            (3840, 2160, 2120),
            (1920, 1080, 1040),
            (1366, 768, 728),
            (1280, 720, 680),
            (1024, 768, 728),
            (800, 600, 560),
            (700, 520, 480),
            (640, 480, 440),
            (600, 400, 360),
            (480, 320, 280),
        ];
        for (sw, sh, ah) in screens {
            for seed in 0..=512i64 {
                let (w, h) = natural_window_dims(seed, sw, sh, ah);
                assert_eq!(w % 8, 0, "width {w} 未 8px 对齐 ({sw}x{sh})");
                assert_eq!(h % 8, 0, "height {h} 未 8px 对齐 ({sw}x{sh})");
                assert!(w > 0 && h > 0, "尺寸必须为正: {w}x{h}");
                assert!(w <= sw, "width {w} 超出 screen_w {sw} ({sw}x{sh}, ah={ah})");
                assert!(h <= ah, "height {h} 超出 avail_h {ah} ({sw}x{sh}, ah={ah})");
                if sw >= 704 {
                    assert!(
                        w <= sw - 64,
                        "width {w} 未满足 sw-64={} ({sw}x{sh})",
                        sw - 64
                    );
                }
                if ah >= 528 {
                    assert!(
                        h <= ah - 48,
                        "height {h} 未满足 ah-48={} ({sw}x{sh})",
                        ah - 48
                    );
                }
                if sw >= 640 {
                    assert!(w >= 640, "width {w} 低于 640 (sw={sw})");
                }
                if ah >= 480 {
                    assert!(h >= 480, "height {h} 低于 480 (ah={ah})");
                }
                if sw >= 1224 && ah >= 768 {
                    assert!(
                        (1160..=1520).contains(&w),
                        "{sw}x{ah}: w={w} 不在常见宽度区间"
                    );
                    assert!(
                        (720..=960).contains(&h),
                        "{sw}x{ah}: h={h} 不在常见高度区间"
                    );
                }
            }
        }
    }
}
