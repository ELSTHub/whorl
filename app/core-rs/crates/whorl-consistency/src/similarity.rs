//! 跨窗口指纹相似度检查：识别同 seed 或共享维度过多的窗口对（防关联风控）。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use whorl_kernel::{GpuSource, NativePersona, resolve_effective_persona};
use whorl_model::Window;

/// 默认相似度告警阈值（`score >= threshold` 判为高风险）。
pub const DEFAULT_SIMILARITY_THRESHOLD: f64 = 0.85;

/// 一对窗口的相似度结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairSimilarity {
    pub window_a: String,
    pub window_b: String,
    pub score: f64,
    pub same_seed: bool,
    pub shared_axes: Vec<String>,
    /// 内核实际共享表面提示（如宿主 GPU 直通、双窗口未开 `--fingerprint-noise`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_surface_notes: Vec<String>,
}

/// 一组窗口的相似度检查汇总。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FingerprintSimilarityReport {
    pub total_windows: usize,
    pub checked_pairs: usize,
    pub threshold: f64,
    pub high_risk_pairs: Vec<PairSimilarity>,
    pub max_similarity: f64,
}

const W_PLATFORM: u32 = 10;
const W_GPU: u32 = 25;
const W_SCREEN: u32 = 20;
const W_CPU_MEMORY: u32 = 15;
const W_TIMEZONE_LOCALE: u32 = 15;
const W_WINDOW_SIZE: u32 = 10;
const W_WEBRTC: u32 = 5;
const W_NO_NOISE_BONUS: u32 = 10;
const W_TOTAL: u32 =
    W_PLATFORM + W_GPU + W_SCREEN + W_CPU_MEMORY + W_TIMEZONE_LOCALE + W_WINDOW_SIZE + W_WEBRTC;

fn non_zero_or(v: i64, fallback: i64) -> i64 {
    if v > 0 { v } else { fallback }
}

/// 窗口在内核有效态下的比对快照（优先 `--fingerprint-explain`，其次准确反映宿主直通与噪声开关）。
struct EffectiveProfile {
    platform: String,
    gpu_vendor: String,
    gpu_renderer: String,
    uses_host_gpu: bool,
    uses_explain_gpu: bool,
    screen_width: i64,
    screen_height: i64,
    device_pixel_ratio: f64,
    cpu_cores: Option<i64>,
    device_memory: Option<i64>,
    timezone: String,
    locale: String,
    noise_enabled: bool,
}

impl EffectiveProfile {
    fn from_window(w: &Window, explain: Option<&NativePersona>) -> Self {
        let exp = whorl_fpgen::expected_for(w);
        let eff = resolve_effective_persona(w, explain);
        let uses_explain_gpu = eff.gpu_source == GpuSource::KernelExplain;
        let uses_host_gpu = eff.host_gpu_shared;
        // 无 explain 且非宿主 GPU 直通时，保留 expected_for 的 GPU 串，兼容历史显式 webGlFirm/webGlVersion 用例；
        // 有 explain 时以内核报告为唯一真源；宿主直通（hostGpu / Linux pass-through / apostate-profile）清掉合成表。
        let (gpu_vendor, gpu_renderer) = if uses_explain_gpu {
            (eff.webgl_vendor, eff.webgl_renderer)
        } else if uses_host_gpu {
            (String::new(), String::new())
        } else {
            (exp.gpu_vendor, exp.gpu_renderer)
        };
        Self {
            platform: eff.platform,
            gpu_vendor,
            gpu_renderer,
            uses_host_gpu,
            uses_explain_gpu,
            screen_width: eff.screen_width,
            screen_height: eff.screen_height,
            device_pixel_ratio: eff.device_pixel_ratio,
            cpu_cores: eff.cpu_cores,
            device_memory: eff.device_memory,
            timezone: eff.timezone,
            locale: eff.locale,
            noise_enabled: eff.noise_enabled,
        }
    }
}

fn compare_pair(
    a: &Window,
    pa: &EffectiveProfile,
    b: &Window,
    pb: &EffectiveProfile,
) -> (f64, bool, Vec<String>, Vec<String>) {
    let mut shared_surface_notes = Vec::new();
    let both_host_gpu = pa.uses_host_gpu && pb.uses_host_gpu;
    let both_no_noise = !pa.noise_enabled && !pb.noise_enabled;
    if both_host_gpu {
        shared_surface_notes.push(
            "双窗口均使用宿主 GPU 直通（hostGpu / Linux pass-through / apostate-profile），同机 WebGL/WebGPU 硬件签名一致"
                .to_string(),
        );
    }
    if both_no_noise {
        shared_surface_notes.push(
            "双窗口均未开启 --fingerprint-noise，同机 Canvas/Audio/Rects 签名一致".to_string(),
        );
    }

    let same_seed = a.seed != 0 && a.seed == b.seed;
    if same_seed {
        return (1.0, true, vec!["seed".to_string()], shared_surface_notes);
    }

    let mut matched: u32 = 0;
    let mut shared_axes = Vec::new();
    let record = |weight: u32, ok: bool, axis: &str, axes: &mut Vec<String>| {
        if ok {
            axes.push(axis.to_string());
            weight
        } else {
            0
        }
    };

    matched += record(
        W_PLATFORM,
        pa.platform == pb.platform,
        "platform",
        &mut shared_axes,
    );

    let gpu_same = if pa.uses_explain_gpu && pb.uses_explain_gpu {
        pa.gpu_vendor == pb.gpu_vendor && pa.gpu_renderer == pb.gpu_renderer
    } else if both_host_gpu {
        true
    } else if pa.uses_host_gpu != pb.uses_host_gpu {
        false
    } else {
        pa.gpu_vendor == pb.gpu_vendor && pa.gpu_renderer == pb.gpu_renderer
    };
    matched += record(W_GPU, gpu_same, "gpu", &mut shared_axes);

    matched += record(
        W_SCREEN,
        pa.screen_width == pb.screen_width
            && pa.screen_height == pb.screen_height
            && (pa.device_pixel_ratio - pb.device_pixel_ratio).abs() < 1e-9,
        "screen",
        &mut shared_axes,
    );
    matched += record(
        W_CPU_MEMORY,
        pa.cpu_cores == pb.cpu_cores && pa.device_memory == pb.device_memory,
        "cpuMemory",
        &mut shared_axes,
    );
    matched += record(
        W_TIMEZONE_LOCALE,
        pa.timezone == pb.timezone && pa.locale == pb.locale,
        "timezoneLocale",
        &mut shared_axes,
    );
    let aw = non_zero_or(a.window_width, 1280);
    let ah = non_zero_or(a.window_height, 800);
    let bw = non_zero_or(b.window_width, 1280);
    let bh = non_zero_or(b.window_height, 800);
    matched += record(
        W_WINDOW_SIZE,
        aw == bw && ah == bh,
        "windowSize",
        &mut shared_axes,
    );
    matched += record(W_WEBRTC, a.web_rtc == b.web_rtc, "webRtc", &mut shared_axes);

    if both_no_noise {
        shared_axes.push("noNoise".to_string());
        matched = (matched + W_NO_NOISE_BONUS).min(W_TOTAL);
    }

    (
        f64::from(matched) / f64::from(W_TOTAL),
        false,
        shared_axes,
        shared_surface_notes,
    )
}

/// 对所有 `(i < j)` 窗口对计算相似度，返回 `same_seed || score >= threshold` 的高风险对。
///
/// `high_risk_pairs` 按 `score` 降序、再按窗口 ID（`window_a`、`window_b`）升序稳定排序。
#[must_use]
pub fn check_window_similarity(windows: &[Window], threshold: f64) -> FingerprintSimilarityReport {
    check_window_similarity_with_explain(windows, &HashMap::new(), threshold)
}

/// 带 `--fingerprint-explain` 快照映射（`window_id -> NativePersona`）的相似度检查。
///
/// 提供快照的窗口直接按内核报告的真实 persona 维度比对；未提供快照的窗口按离线内核有效态比对。
#[must_use]
pub fn check_window_similarity_with_explain(
    windows: &[Window],
    explains: &HashMap<String, NativePersona>,
    threshold: f64,
) -> FingerprintSimilarityReport {
    let total_windows = windows.len();
    if total_windows < 2 {
        return FingerprintSimilarityReport {
            total_windows,
            checked_pairs: 0,
            threshold,
            high_risk_pairs: Vec::new(),
            max_similarity: 0.0,
        };
    }

    let profiles: Vec<EffectiveProfile> = windows
        .iter()
        .map(|w| EffectiveProfile::from_window(w, explains.get(&w.id)))
        .collect();
    let mut checked_pairs = 0usize;
    let mut max_similarity: f64 = 0.0;
    let mut high_risk_pairs: Vec<PairSimilarity> = Vec::new();

    for i in 0..total_windows {
        for j in (i + 1)..total_windows {
            checked_pairs += 1;
            let (score, same_seed, shared_axes, shared_surface_notes) =
                compare_pair(&windows[i], &profiles[i], &windows[j], &profiles[j]);
            if score > max_similarity {
                max_similarity = score;
            }
            if same_seed || score >= threshold {
                high_risk_pairs.push(PairSimilarity {
                    window_a: windows[i].id.clone(),
                    window_b: windows[j].id.clone(),
                    score,
                    same_seed,
                    shared_axes,
                    shared_surface_notes,
                });
            }
        }
    }

    high_risk_pairs.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.window_a.cmp(&b.window_a))
            .then_with(|| a.window_b.cmp(&b.window_b))
    });

    FingerprintSimilarityReport {
        total_windows,
        checked_pairs,
        threshold,
        high_risk_pairs,
        max_similarity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whorl_model::defaults::default_window_fingerprint;

    fn win(id: &str, seed: i64) -> Window {
        let mut w = default_window_fingerprint("windows");
        w.id = id.to_string();
        w.seed = seed;
        w
    }

    #[test]
    fn zero_or_one_window_has_no_pairs() {
        let empty = check_window_similarity(&[], DEFAULT_SIMILARITY_THRESHOLD);
        assert_eq!(empty.total_windows, 0);
        assert_eq!(empty.checked_pairs, 0);
        assert!((empty.threshold - DEFAULT_SIMILARITY_THRESHOLD).abs() < 1e-12);
        assert!(empty.high_risk_pairs.is_empty());
        assert_eq!(empty.max_similarity, 0.0);

        let one = check_window_similarity(&[win("only", 1001)], DEFAULT_SIMILARITY_THRESHOLD);
        assert_eq!(one.total_windows, 1);
        assert_eq!(one.checked_pairs, 0);
        assert!(one.high_risk_pairs.is_empty());
        assert_eq!(one.max_similarity, 0.0);
    }

    #[test]
    fn same_seed_scores_one_and_always_high_risk() {
        let a = win("w-a", 424242);
        let b = win("w-b", 424242);
        // threshold 高于 1.0 时，same_seed 依然必须进高风险。
        let report = check_window_similarity(&[a, b], 1.5);
        assert_eq!(report.checked_pairs, 1);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert_eq!(pair.window_a, "w-a");
        assert_eq!(pair.window_b, "w-b");
        assert_eq!(pair.score, 1.0);
        assert!(pair.same_seed);
        assert!(pair.shared_axes.iter().any(|s| s == "seed"));
        assert_eq!(report.max_similarity, 1.0);
    }

    #[test]
    fn identical_fields_with_different_seeds_trigger_warning() {
        let mut a = win("w-1", 1001);
        let mut b = win("w-2", 2002);
        // 显式声明全部指纹维度（GPU、屏幕预设、CPU/内存、时区/语言），让两窗口仅 seed 不同。
        a.web_gl_firm = "Google Inc. (NVIDIA)".into();
        a.web_gl_version =
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)".into();
        b.web_gl_firm = a.web_gl_firm.clone();
        b.web_gl_version = a.web_gl_version.clone();
        for w in [&mut a, &mut b] {
            w.screen_preset = Some("1920x1080".into());
            w.device_cpu = 8;
            w.device_memory = 8;
            w.timezone = "Asia/Tokyo".into();
            w.language_view = "ja-JP".into();
            w.window_width = 1440;
            w.window_height = 900;
            w.web_rtc = "webRtcProxy".into();
        }

        let report = check_window_similarity(&[a, b], DEFAULT_SIMILARITY_THRESHOLD);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert!(!pair.same_seed);
        assert!(
            pair.score >= DEFAULT_SIMILARITY_THRESHOLD,
            "score={}",
            pair.score
        );
        assert!(!pair.shared_axes.is_empty());
    }

    #[test]
    fn diverse_seed_windows_stay_below_threshold() {
        let timezones = [
            ("Asia/Tokyo", "ja-JP"),
            ("America/New_York", "en-US"),
            ("Europe/London", "en-GB"),
            ("Australia/Sydney", "en-AU"),
            ("Europe/Berlin", "de-DE"),
            ("Asia/Shanghai", "zh-CN"),
        ];
        let presets = [
            "1920x1080",
            "2560x1440",
            "2048x1152",
            "3840x2160",
            "3840x2160@2",
        ];
        let cpus = [4, 8, 12, 16, 32];
        let mems = [4, 8, 16, 16, 32];
        let web_rtcs = ["webRtcProxy", "webRtcDisabled", "webRtcReal"];
        let windows: Vec<Window> = (0..12usize)
            .map(|idx| {
                let seed = (idx as i64 + 1) * 977 + 13;
                let mut w = win(&format!("w-{idx:02}"), seed);
                // 用自然窗口派生尺寸 + 差异化显式维度构造一组真正多样化的窗口。
                let (ww, wh) = whorl_fpgen::natural_window_dims(seed, 1920, 1080, 1040);
                w.window_width = ww;
                w.window_height = wh;
                w.screen_preset = Some(presets[idx % presets.len()].to_string());
                w.device_cpu = cpus[idx % cpus.len()];
                w.device_memory = mems[idx % mems.len()];
                w.timezone = timezones[idx % timezones.len()].0.into();
                w.language_view = timezones[idx % timezones.len()].1.into();
                w.web_rtc = web_rtcs[idx % web_rtcs.len()].to_string();
                w
            })
            .collect();
        let report = check_window_similarity(&windows, DEFAULT_SIMILARITY_THRESHOLD);
        assert_eq!(report.total_windows, 12);
        assert_eq!(report.checked_pairs, 12 * 11 / 2);
        assert!(
            report.high_risk_pairs.is_empty(),
            "多样化窗口不应误报: {:?} (max={})",
            report.high_risk_pairs,
            report.max_similarity
        );
        assert!(report.max_similarity < DEFAULT_SIMILARITY_THRESHOLD);
    }

    #[test]
    fn high_risk_pairs_sorted_by_score_desc_then_id_asc() {
        // (b-win, a-win) 与 (d-win, c-win) 都是同 seed 的 1.0 对；window_a 取输入下标 i 的 ID。
        let w1 = win("b-win", 11);
        let w2 = win("a-win", 11);
        let w3 = win("d-win", 22);
        let w4 = win("c-win", 22);
        let all = vec![w3, w2, w4, w1];
        let report = check_window_similarity(&all, DEFAULT_SIMILARITY_THRESHOLD);
        let pairs: Vec<(String, String)> = report
            .high_risk_pairs
            .iter()
            .map(|p| (p.window_a.clone(), p.window_b.clone()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("a-win".to_string(), "b-win".to_string()),
                ("d-win".to_string(), "c-win".to_string()),
            ]
        );

        // 一对非 same_seed 但全维度相同的 score=1.0 对 + 一对同 seed 对：同分按 (window_a, window_b) 升序。
        let mut m1 = win("a-1", 1001);
        let mut m2 = win("a-2", 2002);
        for w in [&mut m1, &mut m2] {
            w.screen_preset = Some("1920x1080".into());
            w.device_cpu = 8;
            w.device_memory = 8;
            w.timezone = "Asia/Tokyo".into();
            w.language_view = "ja-JP".into();
            w.web_gl_firm = "Google Inc. (NVIDIA)".into();
            w.web_gl_version =
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)".into();
            w.window_width = 1440;
            w.window_height = 900;
            w.web_rtc = "webRtcProxy".into();
        }
        let mixed = check_window_similarity(
            &[
                m1,
                m2,
                win("s-win", 99),
                win("t-win", 99),
                win("z-win", 500),
                win("u-win", 500),
            ],
            DEFAULT_SIMILARITY_THRESHOLD,
        );
        assert_eq!(mixed.high_risk_pairs.len(), 3);
        let ordered_ids: Vec<&str> = mixed
            .high_risk_pairs
            .iter()
            .map(|p| p.window_a.as_str())
            .collect();
        assert_eq!(ordered_ids, vec!["a-1", "s-win", "z-win"]);
        assert!(mixed.high_risk_pairs.iter().all(|p| p.score == 1.0));
    }

    #[test]
    fn zero_seed_pair_does_not_trigger_same_seed_and_uses_precomputed_fingerprint() {
        let mut a = win("z-a", 0);
        let mut b = win("z-b", 0);
        a.screen_preset = Some("1920x1080".into());
        a.device_cpu = 8;
        a.device_memory = 8;
        a.timezone = "Asia/Tokyo".into();
        a.language_view = "ja-JP".into();
        a.window_width = 1440;
        a.window_height = 900;
        a.web_rtc = "webRtcProxy".into();

        b.screen_preset = Some("2560x1440".into());
        b.device_cpu = 16;
        b.device_memory = 4;
        b.timezone = "America/New_York".into();
        b.language_view = "en-US".into();
        b.window_width = 1280;
        b.window_height = 800;
        b.web_rtc = "webRtcDisabled".into();

        let report = check_window_similarity(&[a, b], 0.0);
        assert_eq!(report.checked_pairs, 1);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert!(!pair.same_seed, "seed == 0 must not trigger same_seed");
        assert!(!pair.shared_axes.iter().any(|s| s == "seed"));
        assert!(
            pair.score < 1.0,
            "expected partial score, got {}",
            pair.score
        );
    }

    #[test]
    fn duplicate_seeds_and_mixed_thresholds_match_pairwise_rules() {
        let mut a = win("w-a", 101);
        let mut b = win("w-b", 101);
        let mut c = win("w-c", 202);
        let mut d = win("w-d", 0);

        for w in [&mut a, &mut b, &mut c, &mut d] {
            w.web_gl_firm = "Google Inc. (NVIDIA)".into();
            w.web_gl_version =
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)".into();
            w.screen_preset = Some("1920x1080".into());
            w.device_cpu = 8;
            w.device_memory = 8;
            w.timezone = "Asia/Tokyo".into();
            w.language_view = "ja-JP".into();
            w.window_width = 1440;
            w.window_height = 900;
            w.web_rtc = "webRtcProxy".into();
        }
        // Make w-c differ on GPU and screen (45 points) so score against w-a/w-b/w-d is 0.55.
        c.web_gl_firm = "Google Inc. (AMD)".into();
        c.web_gl_version = "ANGLE (AMD, AMD Radeon RX 7900 Direct3D11 vs_5_0 ps_5_0, D3D11)".into();
        c.screen_preset = Some("2560x1440".into());

        let windows = vec![a, b, c, d];

        // Threshold > 1.0: only same-seed non-zero pair (w-a, w-b) is included.
        let strict = check_window_similarity(&windows, 1.2);
        assert_eq!(strict.checked_pairs, 6);
        assert_eq!(strict.high_risk_pairs.len(), 1);
        assert_eq!(strict.high_risk_pairs[0].window_a, "w-a");
        assert_eq!(strict.high_risk_pairs[0].window_b, "w-b");
        assert!(strict.high_risk_pairs[0].same_seed);
        assert_eq!(strict.high_risk_pairs[0].shared_axes, vec!["seed"]);

        // Threshold 0.60: excludes 0.55 pairs involving w-c, includes 1.0 pairs (w-a,w-b), (w-a,w-d), (w-b,w-d).
        let mid = check_window_similarity(&windows, 0.60);
        assert_eq!(mid.high_risk_pairs.len(), 3);
        let mid_ids: Vec<(&str, &str, bool)> = mid
            .high_risk_pairs
            .iter()
            .map(|p| (p.window_a.as_str(), p.window_b.as_str(), p.same_seed))
            .collect();
        assert_eq!(
            mid_ids,
            vec![
                ("w-a", "w-b", true),
                ("w-a", "w-d", false),
                ("w-b", "w-d", false),
            ]
        );

        // Threshold 0.50: includes all 6 pairs, and each pair matches fresh pairwise EffectiveProfile scoring.
        let loose = check_window_similarity(&windows, 0.50);
        assert_eq!(loose.high_risk_pairs.len(), 6);
        for pair in &loose.high_risk_pairs {
            let wa = windows.iter().find(|w| w.id == pair.window_a).unwrap();
            let wb = windows.iter().find(|w| w.id == pair.window_b).unwrap();
            let pa = EffectiveProfile::from_window(wa, None);
            let pb = EffectiveProfile::from_window(wb, None);
            let (expected_score, expected_same_seed, expected_axes, expected_notes) =
                compare_pair(wa, &pa, wb, &pb);
            assert_eq!(pair.score, expected_score);
            assert_eq!(pair.same_seed, expected_same_seed);
            assert_eq!(pair.shared_axes, expected_axes);
            assert_eq!(pair.shared_surface_notes, expected_notes);
        }
    }

    #[test]
    fn host_gpu_true_recognizes_shared_host_gpu_despite_different_synthetic_strings() {
        let mut a = win("h-a", 1001);
        let mut b = win("h-b", 2002);
        a.host_gpu = true;
        b.host_gpu = true;
        a.web_gl_firm = "Google Inc. (NVIDIA)".into();
        a.web_gl_version = "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Direct3D11, D3D11)".into();
        b.web_gl_firm = "Google Inc. (AMD)".into();
        b.web_gl_version = "ANGLE (AMD, AMD Radeon RX 7900 Direct3D11, D3D11)".into();

        let report = check_window_similarity(&[a, b], 0.0);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert!(
            pair.shared_axes.iter().any(|s| s == "gpu"),
            "host_gpu=true pair should share gpu axis: {:?}",
            pair.shared_axes
        );
        assert!(
            pair.shared_surface_notes
                .iter()
                .any(|s| s.contains("hostGpu")),
            "expected hostGpu shared surface note: {:?}",
            pair.shared_surface_notes
        );
    }

    #[test]
    fn linux_gpu_passthrough_recognizes_shared_host_gpu() {
        let mut a = default_window_fingerprint("linux");
        a.id = "lin-a".into();
        a.seed = 1001;
        a.web_gl_firm = "Intel".into();
        a.web_gl_version = "Mesa Intel(R) UHD Graphics 630".into();

        let mut b = default_window_fingerprint("linux");
        b.id = "lin-b".into();
        b.seed = 2002;
        b.web_gl_firm = "AMD".into();
        b.web_gl_version = "AMD Radeon RX 6700 XT (radeonsi)".into();

        let report = check_window_similarity(&[a, b], 0.0);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert!(
            pair.shared_axes.iter().any(|s| s == "gpu"),
            "Linux pass-through windows must share gpu axis: {:?}",
            pair.shared_axes
        );
        assert!(!pair.shared_surface_notes.is_empty());
    }

    #[test]
    fn zero_noise_pair_factors_into_similarity_and_adds_shared_surface_note() {
        let mut a = win("n-a", 1001);
        let mut b = win("n-b", 2002);
        a.screen_preset = Some("1920x1080".into());
        b.screen_preset = Some("2560x1440".into());
        a.device_cpu = 4;
        b.device_cpu = 16;
        a.timezone = "Asia/Tokyo".into();
        a.language_view = "ja-JP".into();
        b.timezone = "America/New_York".into();
        b.language_view = "en-US".into();

        let noisy = check_window_similarity(&[a.clone(), b.clone()], 0.0);
        let noisy_score = noisy.high_risk_pairs[0].score;

        a.fingerprint_noise = false;
        b.fingerprint_noise = false;
        let quiet = check_window_similarity(&[a, b], 0.0);
        let quiet_pair = &quiet.high_risk_pairs[0];
        assert!(
            quiet_pair.score > noisy_score,
            "zero-noise pair should score higher than noisy pair ({} vs {})",
            quiet_pair.score,
            noisy_score
        );
        assert!(quiet_pair.shared_axes.iter().any(|s| s == "noNoise"));
        assert!(
            quiet_pair
                .shared_surface_notes
                .iter()
                .any(|s| s.contains("--fingerprint-noise"))
        );
    }

    #[test]
    fn explain_snapshots_override_synthetic_fields_in_similarity() {
        let mut a = win("e-a", 1001);
        let mut b = win("e-b", 2002);
        // Synthetic fields differ widely...
        a.web_gl_firm = "Google Inc. (NVIDIA)".into();
        a.web_gl_version = "ANGLE (NVIDIA, RTX 4060)".into();
        a.screen_preset = Some("1920x1080".into());
        a.device_cpu = 4;
        a.device_memory = 4;

        b.web_gl_firm = "Google Inc. (AMD)".into();
        b.web_gl_version = "ANGLE (AMD, RX 7900)".into();
        b.screen_preset = Some("2560x1440".into());
        b.device_cpu = 16;
        b.device_memory = 16;

        // ...but --fingerprint-explain reports identical runtime personas!
        let explain = NativePersona {
            chromium: "159.0.8154.113".into(),
            platform_persona: "windows".into(),
            webgl_vendor: "Google Inc. (Intel)".into(),
            webgpu: "Intel(R) Iris(R) Xe Graphics".into(),
            cpu_cores: 8,
            memory_gib: 8,
            screen_width: 1920,
            screen_height: 1080,
            device_pixel_ratio: Some(1.0),
            locale_application: "en-US".into(),
            locale_timezone: "America/New_York".into(),
            ..NativePersona::default()
        };
        let mut explains = HashMap::new();
        explains.insert("e-a".to_string(), explain.clone());
        explains.insert("e-b".to_string(), explain);

        let report =
            check_window_similarity_with_explain(&[a, b], &explains, DEFAULT_SIMILARITY_THRESHOLD);
        assert_eq!(report.high_risk_pairs.len(), 1);
        let pair = &report.high_risk_pairs[0];
        assert!(pair.shared_axes.iter().any(|s| s == "gpu"));
        assert!(pair.shared_axes.iter().any(|s| s == "screen"));
        assert!(pair.shared_axes.iter().any(|s| s == "cpuMemory"));
        assert!(pair.shared_axes.iter().any(|s| s == "timezoneLocale"));
        assert!(pair.score >= DEFAULT_SIMILARITY_THRESHOLD);
    }
}
