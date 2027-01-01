//! 内核真源对齐的有效 persona（`EffectivePersona`）与漂移诊断（`validate_kernel_alignment`）。
//!
//! 将 `Window` 存储字段与 `aliasmode-chromium` 的真实运行时行为（以及可选的
//! `--fingerprint-explain` 输出）做统一对齐，消除 `whorl-fpgen` 合成表与内核实际输出的双真源漂移。

use serde::{Deserialize, Serialize};
use whorl_model::Window;

use crate::Opts;
use crate::args::{
    aligned_persona_for, effective_aliasmode_cpu, effective_aliasmode_device_memory,
    host_device_profile, ignored_window_fields_for_aliasmode, platform_name,
};
use crate::explain::NativePersona;

/// 有效 persona 的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PersonaSource {
    /// 来自真实内核 `--fingerprint-explain` 输出。
    KernelExplain,
    /// 宿主设备模式（`--apostate-profile`），内核丢弃 `--fingerprint` 种子派生开关。
    ApostateHostProfile,
    /// 离线按 `aliasmode-chromium` 契约与 `whorl-fpgen` 合成推导。
    #[default]
    OfflineSynthesized,
}

/// 有效 GPU 身份的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuSource {
    /// 来自 `--fingerprint-explain` 报告的真实 GPU/WebGPU 身份。
    KernelExplain,
    /// 显式开启 `hostGpu = true`（`--fingerprint-gpu-host`），直通宿主 GPU。
    HostGpuFlag,
    /// Linux 宿主内核 GPU 直通（`GPU_LINUX_KERNEL_PASS_THROUGH = true`）。
    LinuxHostPassThrough,
    /// `--apostate-profile` 模式丢弃种子派生 GPU，使用宿主 GPU。
    ApostateHostProfile,
    /// 离线合成表（`KERNEL_GPU_*` / `whorl-fpgen`）。
    #[default]
    SyntheticTable,
}

/// 单条字段漂移记录：窗口存储值与内核实际生效值不一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriftField {
    pub field: String,
    pub stored: String,
    pub effective: String,
    pub reason: String,
}

/// 窗口在 `aliasmode-chromium` 下实际会暴露的有效 persona 与漂移诊断。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectivePersona {
    pub source: PersonaSource,
    pub gpu_source: GpuSource,
    /// 是否实际走宿主 GPU 直通（同机多窗口共享同一物理 GPU）。
    pub host_gpu_shared: bool,
    /// 是否处于 `--apostate-profile` 宿主设备模式（丢弃种子派生开关）。
    pub apostate_profile: bool,
    /// 内核是否实际开启 `--fingerprint-noise`。
    pub noise_enabled: bool,
    /// 规范化的 persona 平台名：`windows` / `macos` / `linux`。
    pub platform_persona: String,
    /// 期望的 `navigator.platform`（如 `Win32` / `MacIntel` / `Linux x86_64` / `Linux`）。
    pub platform: String,
    /// 内核实际暴露的 User-Agent。
    pub user_agent: String,
    /// CPU 逻辑核心数（`None` 表示继承宿主/未知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<i64>,
    /// 设备内存 GiB（`None` 表示省略参数由内核继承宿主/未知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_memory: Option<i64>,
    /// 有效 WebGL vendor（宿主直通且无 explain 时为空串，不再伪装合成表）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webgl_vendor: String,
    /// 有效 WebGL renderer / GPU identity（宿主直通且无 explain 时为空串）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webgl_renderer: String,
    pub screen_width: i64,
    pub screen_height: i64,
    pub device_pixel_ratio: f64,
    pub locale: String,
    pub timezone: String,
    /// 存储值与内核实际行为不一致的结构化漂移清单。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drift_fields: Vec<DriftField>,
    /// 被 `aliasmode-chromium` 忽略或存在语义冲突的窗口字段告警。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_fields: Vec<String>,
}

/// 窗口配置与内核契约的完整对齐诊断报告。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelAlignmentReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drift_fields: Vec<DriftField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fpgen_issues: Vec<String>,
    /// 汇总去重后的可读告警列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl KernelAlignmentReport {
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.warnings.is_empty()
            && self.drift_fields.is_empty()
            && self.ignored_fields.is_empty()
            && self.fpgen_issues.is_empty()
    }
}

fn navigator_platform_for(persona: &str) -> &'static str {
    match persona.trim().to_ascii_lowercase().as_str() {
        "macos" | "mac" => "MacIntel",
        "linux" => "Linux x86_64",
        _ => "Win32",
    }
}

fn normalize_persona_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "macos" | "mac" => "macos".to_string(),
        "linux" => "linux".to_string(),
        "windows" | "win" | "win32" => "windows".to_string(),
        other => other.to_string(),
    }
}

/// 将 `Window` 存储字段与 `aliasmode-chromium` 运行时契约及可选 `--fingerprint-explain` 输出对齐。
#[must_use]
pub fn resolve_effective_persona(w: &Window, explain: Option<&NativePersona>) -> EffectivePersona {
    resolve_effective_persona_with_opts(w, None, explain)
}

/// 带可选启动 `Opts`（宿主平台、CPU/内存上限、宿主屏幕、噪声覆盖）的版本。
#[must_use]
pub fn resolve_effective_persona_with_opts(
    w: &Window,
    opts: Option<&Opts>,
    explain: Option<&NativePersona>,
) -> EffectivePersona {
    let exp = whorl_fpgen::expected_for(w);
    let derived_fp = whorl_fpgen::from_window(w);
    let apostate_profile = host_device_profile(w);
    let explain = explain.filter(|p| !p.is_empty());

    let mut drift_fields: Vec<DriftField> = Vec::new();
    let ignored_fields = ignored_window_fields_for_aliasmode(w);

    let stored_persona = platform_name(&w.os_type).to_string();
    let effective_persona = if let Some(np) = explain
        && !np.platform_persona.is_empty()
    {
        normalize_persona_name(&np.platform_persona)
    } else if let Some(o) = opts
        && !o.host_platform.is_empty()
    {
        aligned_persona_for(o).to_string()
    } else {
        stored_persona.clone()
    };

    if effective_persona != stored_persona {
        drift_fields.push(DriftField {
            field: "platform".into(),
            stored: stored_persona.clone(),
            effective: effective_persona.clone(),
            reason: "aliasmode-chromium 按宿主 OS 对齐 persona，忽略跨 OS 声明".into(),
        });
    }

    let platform = if let Some(np) = explain
        && !np.platform_persona.is_empty()
    {
        np.navigator_platform().to_string()
    } else {
        navigator_platform_for(&effective_persona).to_string()
    };

    let linux_passthrough =
        effective_persona == "linux" && whorl_fpgen::GPU_LINUX_KERNEL_PASS_THROUGH;
    let host_gpu_shared = apostate_profile || w.host_gpu || linux_passthrough;

    let source = if explain.is_some() {
        PersonaSource::KernelExplain
    } else if apostate_profile {
        PersonaSource::ApostateHostProfile
    } else {
        PersonaSource::OfflineSynthesized
    };

    // GPU 对齐：优先 explain，其次准确反映 host_gpu / Linux pass-through / apostate-profile，
    // 不在这些直通场景下假装合成表生效。
    let (gpu_source, webgl_vendor, webgl_renderer) = if let Some(np) = explain {
        let renderer = np.webgl_hint().to_string();
        let vendor = np.webgl_vendor.clone();
        if !renderer.is_empty() || !vendor.is_empty() {
            (GpuSource::KernelExplain, vendor, renderer)
        } else if apostate_profile {
            (GpuSource::ApostateHostProfile, String::new(), String::new())
        } else if w.host_gpu {
            (GpuSource::HostGpuFlag, String::new(), String::new())
        } else if linux_passthrough {
            (
                GpuSource::LinuxHostPassThrough,
                String::new(),
                String::new(),
            )
        } else {
            (
                GpuSource::SyntheticTable,
                derived_fp.gpu.vendor.clone(),
                derived_fp.gpu.renderer.clone(),
            )
        }
    } else if apostate_profile {
        (GpuSource::ApostateHostProfile, String::new(), String::new())
    } else if w.host_gpu {
        (GpuSource::HostGpuFlag, String::new(), String::new())
    } else if linux_passthrough {
        (
            GpuSource::LinuxHostPassThrough,
            String::new(),
            String::new(),
        )
    } else {
        (
            GpuSource::SyntheticTable,
            derived_fp.gpu.vendor.clone(),
            derived_fp.gpu.renderer.clone(),
        )
    };

    // 记录 GPU 漂移
    let stored_firm = w.web_gl_firm.trim();
    let stored_ver = w.web_gl_version.trim();
    if let Some(np) = explain {
        let hint = np.webgl_hint();
        if !hint.is_empty()
            && !stored_ver.is_empty()
            && !stored_ver.contains(hint)
            && stored_ver != hint
        {
            drift_fields.push(DriftField {
                field: "webGlVersion".into(),
                stored: stored_ver.to_string(),
                effective: hint.to_string(),
                reason: "内核 --fingerprint-explain 报告的 GPU 与窗口存储的 webGlVersion 不一致"
                    .into(),
            });
        }
        if !np.webgl_vendor.is_empty() && !stored_firm.is_empty() && stored_firm != np.webgl_vendor
        {
            drift_fields.push(DriftField {
                field: "webGlFirm".into(),
                stored: stored_firm.to_string(),
                effective: np.webgl_vendor.clone(),
                reason:
                    "内核 --fingerprint-explain 报告的 WebGL vendor 与窗口存储的 webGlFirm 不一致"
                        .into(),
            });
        }
    } else if apostate_profile {
        if !stored_firm.is_empty() || !stored_ver.is_empty() {
            drift_fields.push(DriftField {
                field: "gpu".into(),
                stored: format!("{stored_firm} / {stored_ver}"),
                effective: "host-gpu (apostate-profile)".into(),
                reason: "--apostate-profile 模式丢弃种子派生与合成 GPU 表，使用宿主 GPU".into(),
            });
        }
    } else if w.host_gpu {
        if !stored_firm.is_empty() || !stored_ver.is_empty() {
            drift_fields.push(DriftField {
                field: "gpu".into(),
                stored: format!("{stored_firm} / {stored_ver}"),
                effective: "host-gpu (--fingerprint-gpu-host)".into(),
                reason:
                    "hostGpu=true 下发 --fingerprint-gpu-host，内核直通宿主 GPU 而非合成 GPU 表"
                        .into(),
            });
        }
    } else if linux_passthrough {
        if !stored_firm.is_empty() || !stored_ver.is_empty() {
            drift_fields.push(DriftField {
                field: "gpu".into(),
                stored: format!("{stored_firm} / {stored_ver}"),
                effective: "host-gpu (linux-pass-through)".into(),
                reason:
                    "Linux 内核启用 GPU 直通（GPU_LINUX_KERNEL_PASS_THROUGH），不会应用合成 GPU 表"
                        .into(),
            });
        }
    } else if (!stored_firm.is_empty() && stored_firm != derived_fp.gpu.vendor)
        || (!stored_ver.is_empty() && stored_ver != derived_fp.gpu.renderer)
    {
        drift_fields.push(DriftField {
            field: "gpu".into(),
            stored: format!("{stored_firm} / {stored_ver}"),
            effective: format!("{} / {}", derived_fp.gpu.vendor, derived_fp.gpu.renderer),
            reason: "aliasmode-chromium 忽略手动 webGlFirm/webGlVersion 覆盖，使用种子派生 GPU"
                .into(),
        });
    }

    // CPU / 内存对齐
    let cpu_cores = if let Some(np) = explain
        && np.cpu_cores > 0
    {
        if exp.cpu_cores > 0 && np.cpu_cores != exp.cpu_cores {
            drift_fields.push(DriftField {
                field: "deviceCpu".into(),
                stored: exp.cpu_cores.to_string(),
                effective: np.cpu_cores.to_string(),
                reason: "内核 --fingerprint-explain 报告的 CPU 核数与窗口声明不一致".into(),
            });
        }
        Some(np.cpu_cores)
    } else if apostate_profile {
        if w.device_cpu > 0 {
            drift_fields.push(DriftField {
                field: "deviceCpu".into(),
                stored: w.device_cpu.to_string(),
                effective: "host".into(),
                reason: "--apostate-profile 模式不下发 --fingerprint-hardware-concurrency，继承宿主 CPU 核数".into(),
            });
        }
        None
    } else if let Some(o) = opts {
        let eff = effective_aliasmode_cpu(exp.cpu_cores, o.host_cpu_cores);
        if let Some(c) = eff
            && c != exp.cpu_cores
        {
            drift_fields.push(DriftField {
                field: "deviceCpu".into(),
                stored: exp.cpu_cores.to_string(),
                effective: c.to_string(),
                reason: "声明 CPU 核数超过宿主逻辑核数，启动时已按宿主上限 clamp".into(),
            });
        }
        eff
    } else if exp.cpu_cores > 0 {
        Some(exp.cpu_cores)
    } else {
        None
    };

    let device_memory = if let Some(np) = explain
        && np.memory_gib > 0
    {
        if exp.device_memory > 0 && np.memory_gib != exp.device_memory {
            drift_fields.push(DriftField {
                field: "deviceMemory".into(),
                stored: exp.device_memory.to_string(),
                effective: np.memory_gib.to_string(),
                reason: "内核 --fingerprint-explain 报告的设备内存与窗口声明不一致".into(),
            });
        }
        Some(np.memory_gib)
    } else if apostate_profile {
        if w.device_memory > 0 {
            drift_fields.push(DriftField {
                field: "deviceMemory".into(),
                stored: w.device_memory.to_string(),
                effective: "host".into(),
                reason: "--apostate-profile 模式不下发 --fingerprint-device-memory，继承宿主内存"
                    .into(),
            });
        }
        None
    } else if let Some(o) = opts {
        let eff = effective_aliasmode_device_memory(exp.device_memory, o.host_memory_bytes);
        if eff.is_none() && exp.device_memory > 0 {
            drift_fields.push(DriftField {
                field: "deviceMemory".into(),
                stored: exp.device_memory.to_string(),
                effective: "host".into(),
                reason:
                    "声明设备内存超过宿主物理内存，已省略 --fingerprint-device-memory 继承宿主值"
                        .into(),
            });
        }
        eff
    } else if exp.device_memory > 0 {
        Some(crate::args::clamp_aliasmode_device_memory(
            exp.device_memory,
        ))
    } else {
        None
    };

    // 无完整 explain 时，与启动命令共用同一套屏幕覆盖及 DPR 规则。
    let launch_screen = opts
        .filter(|_| !apostate_profile)
        .map(|o| crate::args::effective_screen_for_launch(w, &derived_fp, o))
        .unwrap_or((exp.screen_width, exp.screen_height, exp.device_pixel_ratio));
    let (screen_width, screen_height, device_pixel_ratio) = if let Some(np) = explain
        && np.screen_width > 0
        && np.screen_height > 0
    {
        let dpr = np.device_pixel_ratio.unwrap_or(launch_screen.2);
        if np.screen_width != exp.screen_width || np.screen_height != exp.screen_height {
            drift_fields.push(DriftField {
                field: "screen".into(),
                stored: format!("{}x{}", exp.screen_width, exp.screen_height),
                effective: format!("{}x{}", np.screen_width, np.screen_height),
                reason: "内核 --fingerprint-explain 报告的屏幕尺寸与窗口合成值不一致".into(),
            });
        }
        (np.screen_width, np.screen_height, dpr)
    } else if apostate_profile {
        let (sw, sh, _, _, dpr) = opts
            .and_then(|o| o.host_screen)
            .unwrap_or((1920, 1080, 1920, 1040, 1.0));
        if sw != exp.screen_width || sh != exp.screen_height {
            drift_fields.push(DriftField {
                field: "screen".into(),
                stored: format!("{}x{}", exp.screen_width, exp.screen_height),
                effective: format!("{sw}x{sh}"),
                reason: "--apostate-profile 模式使用宿主屏幕几何而非种子派生虚拟屏".into(),
            });
        }
        (sw, sh, dpr)
    } else {
        launch_screen
    };

    // User-Agent 与品牌漂移
    let user_agent = if let Some(np) = explain
        && !np.user_agent.is_empty()
    {
        if !w.user_agent.trim().is_empty() && w.user_agent.trim() != np.user_agent {
            drift_fields.push(DriftField {
                field: "userAgent".into(),
                stored: w.user_agent.trim().to_string(),
                effective: np.user_agent.clone(),
                reason: "内核 --fingerprint-explain 报告的 User-Agent 与窗口存储值不一致".into(),
            });
        }
        np.user_agent.clone()
    } else if w.user_agent_manual {
        let native_ua = whorl_fpgen::derive_user_agent(&effective_persona, "Chrome", "");
        drift_fields.push(DriftField {
            field: "userAgent".into(),
            stored: w.user_agent.trim().to_string(),
            effective: native_ua.clone(),
            reason: "aliasmode-chromium 不会下发手动 User-Agent，内核使用原生 Chrome UA".into(),
        });
        native_ua
    } else {
        exp.user_agent.clone()
    };

    let brand = w.brand.trim();
    if !brand.is_empty() && !brand.eq_ignore_ascii_case("Chrome") {
        drift_fields.push(DriftField {
            field: "brand".into(),
            stored: brand.to_string(),
            effective: "Chrome".into(),
            reason: "aliasmode-chromium 不支持 --fingerprint-brand，仅使用原生 Chrome 品牌".into(),
        });
    }

    if w.max_touch_points > 0
        && (w.max_touch_points_set
            || w.seed == 0
            || w.max_touch_points != derived_fp.max_touch_points)
    {
        drift_fields.push(DriftField {
            field: "maxTouchPoints".into(),
            stored: w.max_touch_points.to_string(),
            effective: "kernel-native".into(),
            reason: "aliasmode-chromium 不接受 --fingerprint-max-touch-points".into(),
        });
    }

    // 噪声开关
    let noise_enabled = if apostate_profile {
        if w.fingerprint_noise {
            drift_fields.push(DriftField {
                field: "fingerprintNoise".into(),
                stored: "true".into(),
                effective: "false".into(),
                reason: "--apostate-profile 模式不会下发 --fingerprint-noise".into(),
            });
        }
        false
    } else {
        opts.map_or(w.fingerprint_noise, |o| o.fingerprint_noise)
    };

    // 语言与时区
    let locale = if let Some(np) = explain
        && !np.locale_application.is_empty()
    {
        if !exp.locale.is_empty() && np.locale_application != exp.locale {
            drift_fields.push(DriftField {
                field: "languageView".into(),
                stored: exp.locale.clone(),
                effective: np.locale_application.clone(),
                reason: "内核 --fingerprint-explain 报告的语言与窗口声明不一致".into(),
            });
        }
        np.locale_application.clone()
    } else {
        exp.locale.clone()
    };

    let timezone = if let Some(np) = explain
        && !np.locale_timezone.is_empty()
    {
        if !exp.timezone.is_empty() && np.locale_timezone != exp.timezone {
            drift_fields.push(DriftField {
                field: "timezone".into(),
                stored: exp.timezone.clone(),
                effective: np.locale_timezone.clone(),
                reason: "内核 --fingerprint-explain 报告的时区与窗口声明不一致".into(),
            });
        }
        np.locale_timezone.clone()
    } else {
        exp.timezone.clone()
    };

    EffectivePersona {
        source,
        gpu_source,
        host_gpu_shared,
        apostate_profile,
        noise_enabled,
        platform_persona: effective_persona,
        platform,
        user_agent,
        cpu_cores,
        device_memory,
        webgl_vendor,
        webgl_renderer,
        screen_width,
        screen_height,
        device_pixel_ratio,
        locale,
        timezone,
        drift_fields,
        ignored_fields,
    }
}

/// 综合 `whorl_fpgen::validate(&fp)`、`ignored_window_fields_for_aliasmode(w)` 与
/// `EffectivePersona.drift_fields`，产出无破坏性的内核对齐诊断报告。
#[must_use]
pub fn validate_kernel_alignment(
    w: &Window,
    explain: Option<&NativePersona>,
) -> KernelAlignmentReport {
    let fp = whorl_fpgen::from_window(w);
    let fpgen_issues = whorl_fpgen::validate(&fp);
    let effective = resolve_effective_persona(w, explain);

    let mut warnings: Vec<String> = Vec::new();
    let mut push_unique = |msg: String| {
        if !msg.is_empty() && !warnings.iter().any(|existing| existing == &msg) {
            warnings.push(msg);
        }
    };

    for item in &effective.ignored_fields {
        push_unique(item.clone());
    }
    for issue in &fpgen_issues {
        push_unique(format!("fpgen：{issue}"));
    }
    // 仅补充 ignored_fields 未覆盖的漂移项（如 explain 偏差、hostGpu / Linux GPU 直通、apostate-profile）。
    for d in &effective.drift_fields {
        let already_covered = matches!(d.field.as_str(), "userAgent" | "brand" | "maxTouchPoints")
            && effective
                .ignored_fields
                .iter()
                .any(|s| s.starts_with(&d.field));
        if already_covered {
            continue;
        }
        if d.field == "gpu"
            && effective
                .ignored_fields
                .iter()
                .any(|s| s.starts_with("webGlFirm"))
        {
            continue;
        }
        push_unique(format!(
            "{}：{}（存储={}，生效={}）",
            d.field, d.reason, d.stored, d.effective
        ));
    }

    KernelAlignmentReport {
        drift_fields: effective.drift_fields,
        ignored_fields: effective.ignored_fields,
        fpgen_issues,
        warnings,
    }
}

/// 便捷入口：直接返回去重后的内核漂移与忽略字段告警列表（无问题时返回空 Vec）。
#[must_use]
pub fn kernel_drift_warnings(w: &Window, explain: Option<&NativePersona>) -> Vec<String> {
    validate_kernel_alignment(w, explain).warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use whorl_model::defaults::default_window_fingerprint;

    fn make_window(os: &str, seed: i64) -> Window {
        let mut w = default_window_fingerprint(os);
        let fp = whorl_fpgen::generate(os, seed);
        whorl_fpgen::apply(&mut w, &fp);
        w
    }

    #[test]
    fn default_windows_and_macos_have_zero_drift_offline() {
        for os in ["windows", "macos"] {
            let w = make_window(os, 880303);
            let eff = resolve_effective_persona(&w, None);
            assert_eq!(eff.source, PersonaSource::OfflineSynthesized);
            assert_eq!(eff.gpu_source, GpuSource::SyntheticTable);
            assert!(!eff.host_gpu_shared);
            assert!(!eff.apostate_profile);
            assert!(eff.noise_enabled);
            assert!(eff.drift_fields.is_empty(), "{os}: {:?}", eff.drift_fields);
            assert!(eff.ignored_fields.is_empty());
            assert!(kernel_drift_warnings(&w, None).is_empty());
        }
    }

    #[test]
    fn host_gpu_flag_clears_synthetic_gpu_and_reports_drift() {
        let mut w = make_window("windows", 880303);
        w.host_gpu = true;

        let eff = resolve_effective_persona(&w, None);
        assert_eq!(eff.gpu_source, GpuSource::HostGpuFlag);
        assert!(eff.host_gpu_shared);
        assert!(eff.webgl_vendor.is_empty());
        assert!(eff.webgl_renderer.is_empty());
        assert!(eff.drift_fields.iter().any(|d| d.field == "gpu"));
        assert!(
            kernel_drift_warnings(&w, None)
                .iter()
                .any(|s| s.contains("hostGpu"))
        );
    }

    #[test]
    fn linux_gpu_passthrough_does_not_pretend_synthetic_gpu_is_active() {
        const { assert!(whorl_fpgen::GPU_LINUX_KERNEL_PASS_THROUGH) };
        let w = make_window("linux", 880303);

        let eff = resolve_effective_persona(&w, None);
        assert_eq!(eff.gpu_source, GpuSource::LinuxHostPassThrough);
        assert!(eff.host_gpu_shared);
        assert!(eff.webgl_vendor.is_empty());
        assert!(eff.webgl_renderer.is_empty());
        assert!(eff.drift_fields.iter().any(|d| d.field == "gpu"));
    }

    #[test]
    fn screen_override_matches_launch_without_explain() {
        let mut w = make_window("windows", 880303);
        w.screen_preset = None;
        let opts = Opts {
            screen_width: 4096,
            screen_height: 2304,
            host_screen: Some((4096, 2304, 4096, 2264, 1.75)),
            ..Opts::default()
        };
        let eff = resolve_effective_persona_with_opts(&w, Some(&opts), None);
        assert_eq!((eff.screen_width, eff.screen_height), (4096, 2304));
        assert!((eff.device_pixel_ratio - 1.75).abs() < 1e-9);
    }

    #[test]
    fn apostate_profile_drops_seeded_persona_flags() {
        let mut w = make_window("windows", 880303);
        w.hide_media_devices = true;

        let opts = Opts {
            host_screen: Some((2560, 1440, 2560, 1400, 1.25)),
            ..Opts::default()
        };

        let eff = resolve_effective_persona_with_opts(&w, Some(&opts), None);
        assert_eq!(eff.source, PersonaSource::ApostateHostProfile);
        assert_eq!(eff.gpu_source, GpuSource::ApostateHostProfile);
        assert!(eff.apostate_profile);
        assert!(eff.host_gpu_shared);
        assert!(!eff.noise_enabled);
        assert_eq!(eff.cpu_cores, None);
        assert_eq!(eff.device_memory, None);
        assert_eq!(eff.screen_width, 2560);
        assert_eq!(eff.screen_height, 1440);
        assert!((eff.device_pixel_ratio - 1.25).abs() < 1e-9);
        assert!(eff.webgl_renderer.is_empty());
        assert!(eff.drift_fields.iter().any(|d| d.field == "gpu"));
        assert!(
            eff.drift_fields
                .iter()
                .any(|d| d.field == "fingerprintNoise")
        );
    }

    #[test]
    fn explain_output_overrides_synthetic_tables_and_surfaces_drift() {
        let w = make_window("windows", 880303);
        let explain = NativePersona {
            chromium: "159.0.8154.113".into(),
            platform_persona: "windows".into(),
            host_platform: "windows".into(),
            seed: 880303,
            webgl_vendor: "Google Inc. (NVIDIA)".into(),
            gpu_identity: "d3d11-nvidia-geforce-rtx-4090".into(),
            webgpu: "NVIDIA GeForce RTX 4090".into(),
            cpu_cores: 16,
            memory_gib: 32,
            screen_width: 2560,
            screen_height: 1440,
            device_pixel_ratio: Some(1.5),
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.8154.113 Safari/537.36".into(),
            locale_application: "fr-FR".into(),
            locale_timezone: "Europe/Paris".into(),
            ..NativePersona::default()
        };

        let eff = resolve_effective_persona(&w, Some(&explain));
        assert_eq!(eff.source, PersonaSource::KernelExplain);
        assert_eq!(eff.gpu_source, GpuSource::KernelExplain);
        assert_eq!(eff.platform, "Win32");
        assert_eq!(eff.cpu_cores, Some(16));
        assert_eq!(eff.device_memory, Some(32));
        assert_eq!(eff.webgl_vendor, "Google Inc. (NVIDIA)");
        assert_eq!(eff.webgl_renderer, "NVIDIA GeForce RTX 4090");
        assert_eq!(eff.screen_width, 2560);
        assert_eq!(eff.screen_height, 1440);
        assert!((eff.device_pixel_ratio - 1.5).abs() < 1e-9);
        assert_eq!(eff.user_agent, explain.user_agent);
        assert_eq!(eff.locale, "fr-FR");
        assert_eq!(eff.timezone, "Europe/Paris");
        assert!(eff.drift_fields.iter().any(|d| d.field == "webGlVersion"));
        assert!(eff.drift_fields.iter().any(|d| d.field == "userAgent"));
    }

    #[test]
    fn validate_kernel_alignment_surfaces_ignored_fields_and_fpgen_issues() {
        let mut w = make_window("windows", 880303);
        w.user_agent_manual = true;
        w.user_agent = "CustomUA/1.0".into();
        w.brand = "Edge".into();
        w.web_gl_random_switch = true;

        let report = validate_kernel_alignment(&w, None);
        assert!(!report.is_clean());
        assert!(
            report
                .ignored_fields
                .iter()
                .any(|s| s.contains("userAgent"))
        );
        assert!(report.ignored_fields.iter().any(|s| s.contains("brand")));
        assert!(
            report
                .ignored_fields
                .iter()
                .any(|s| s.contains("webGlRandomSwitch"))
        );
        assert!(report.warnings.iter().any(|s| s.contains("userAgent")));
        assert!(report.warnings.iter().any(|s| s.contains("brand")));
    }
}
