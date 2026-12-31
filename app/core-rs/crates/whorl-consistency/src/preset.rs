//! 高风控抗篡改预设（面向 Google / Outlook / FingerprintJS Pro 等严苛目标）。
//!
//! ## 权衡说明（零篡改单号/高风控模式 vs 多账号种子噪声隔离模式）
//! - **零篡改高风控模式（`high-risk-windows`）**：
//!   - `hostGpu = true`：直接使用宿主原生 GPU，消除 WebGL renderer 与 WebGPU adapter/limits 跨层差异。
//!   - `fingerprintNoise = false`（同时关闭 `canvasRandomSwitch` / `webGlRandomSwitch`）：避免
//!     `aliasmode-chromium 159` 在 `--fingerprint-noise` 下对 `measureText()` 施加非 `1/256 px` 缩放，
//!     通过 Google / Outlook / FingerprintJS Pro 的 `measureText()` 线性与 `fp-tampering` 抗篡改检测。
//!   - `autoTimezoneFromProxy = true` + `location = autoIpMatch`：fail-closed 对齐代理出口时区与地理坐标。
//!   - `webRtc = webRtcProxy`（若原本已设为 `webRtcDisabled` 则保留禁用）：防止 WebRTC ICE 泄漏真实 IP。
//!   - `osType = windows`：对齐 Windows 宿主 persona，避免跨 OS 特征撕裂。
//!   - **代价**：同一台宿主机上多个使用该预设的窗口会共享相同的原生 GPU 与零噪声 Canvas 签名，
//!     适合单号/高价值核心账号或独立宿主机；若同机批量多开需要账号间硬件指纹去重，请改用默认的
//!     **多账号种子噪声模式**（`fingerprintNoise = true` + `hostGpu = false`）。

use serde::{Deserialize, Serialize};
use whorl_model::{Window, location, os_type, webrtc};

/// 高风控 Windows 抗篡改预设的标准名称。
pub const HIGH_RISK_WINDOWS_PRESET: &str = "high-risk-windows";

/// 可复用的高风控指纹预设枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HighRiskPreset {
    /// Windows 高风控抗篡改模式（Google / Outlook）：零噪声 + 原生宿主 GPU + 代理出口 fail-closed 对齐。
    #[serde(rename = "high-risk-windows")]
    WindowsAntiTamper,
}

impl HighRiskPreset {
    /// 按预设名称解析（大小写不敏感，支持常用别名 `high-risk-windows` / `windows-anti-tamper`）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "high-risk-windows" | "windows-anti-tamper" | "high_risk_windows" => {
                Some(Self::WindowsAntiTamper)
            }
            _ => None,
        }
    }

    /// 规范预设名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowsAntiTamper => HIGH_RISK_WINDOWS_PRESET,
        }
    }

    /// 面向用户的权衡说明。
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::WindowsAntiTamper => {
                "Windows 高风控抗篡改预设（Google/Outlook）：hostGpu=true、fingerprintNoise=false（通过 measureText 线性检测）、autoTimezoneFromProxy=true、location=autoIpMatch、WebRTC 防泄漏；适合高价值单号/防篡改优先场景，同机多开需改用默认种子噪声模式"
            }
        }
    }

    /// 将预设写入窗口配置。
    pub fn apply(self, w: &mut Window) {
        match self {
            Self::WindowsAntiTamper => apply_high_risk_windows_preset(w),
        }
    }
}

/// 将 Windows 高风控抗篡改预设应用到窗口（面向 Google / Outlook 等严苛目标）。
///
/// 该模式优先保证全链路零篡改自洽（`measureText()` 线性 + WebGL/WebGPU 原生一致 + 代理出口时区/定位对齐），
/// 权衡点在于同机多窗口共享宿主 GPU/Canvas 特征；批量多账号隔离场景应继续使用默认种子噪声模式。
pub fn apply_high_risk_windows_preset(w: &mut Window) {
    // 1. Windows OS persona 对齐
    let os_changed = w.os_type != os_type::WINDOWS;
    w.os_type = os_type::WINDOWS.to_string();
    if os_changed && !w.user_agent_manual {
        w.user_agent = whorl_fpgen::derive_user_agent(os_type::WINDOWS, &w.brand, &w.brand_version);
    }

    // 2. 宿主原生 GPU（消除 WebGL vs WebGPU limits 跨层不一致）
    w.host_gpu = true;

    // 3. 关闭内核图形/文本噪声（通过 measureText() 线性与 fp-tampering 检测）
    w.fingerprint_noise = false;
    w.canvas_random_switch = false;
    w.web_gl_random_switch = false;

    // 4. 代理出口时区与定位 fail-closed 对齐
    w.set_auto_timezone(true);
    w.location = location::AUTO_IP.to_string();

    // 5. WebRTC 防泄漏策略（保留已显式禁用的 webRtcDisabled，否则强制 webRtcProxy）
    if w.web_rtc != webrtc::DISABLED {
        w.web_rtc = webrtc::PROXY.to_string();
    }

    // 6. 清除会触发 --apostate-profile 互斥模式的字段，避免丢弃 persona 启动参数
    w.allowed_local_fonts.clear();
    w.hide_media_devices = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuditContext, AuditSeverity, audit_window};
    use whorl_model::Proxy;

    #[test]
    fn high_risk_preset_parses_and_applies_expected_values() {
        let preset = HighRiskPreset::parse("high-risk-windows").expect("parse preset");
        assert_eq!(preset, HighRiskPreset::WindowsAntiTamper);
        assert_eq!(preset.as_str(), HIGH_RISK_WINDOWS_PRESET);
        assert!(HighRiskPreset::parse("unknown-preset").is_none());

        let mut w = whorl_model::defaults::default_window_fingerprint("macos");
        w.name = "high-risk-test".to_string();
        w.seed = 998877;
        let fp = whorl_fpgen::generate("macos", w.seed);
        whorl_fpgen::apply(&mut w, &fp);
        w.web_rtc = webrtc::REAL.to_string();
        w.fingerprint_noise = true;
        w.canvas_random_switch = true;
        w.web_gl_random_switch = true;
        w.host_gpu = false;
        w.set_auto_timezone(false);
        w.location = location::ALLOW.to_string();
        w.allowed_local_fonts = vec!["Arial".to_string()];
        w.hide_media_devices = true;

        preset.apply(&mut w);

        assert_eq!(w.os_type, os_type::WINDOWS);
        assert!(w.host_gpu);
        assert!(!w.fingerprint_noise);
        assert!(!w.canvas_random_switch);
        assert!(!w.web_gl_random_switch);
        assert!(w.auto_timezone_on());
        assert_eq!(w.location, location::AUTO_IP);
        assert_eq!(w.web_rtc, webrtc::PROXY);
        assert!(w.allowed_local_fonts.is_empty());
        assert!(!w.hide_media_devices);
        assert!(w.user_agent.contains("Windows NT"));
        assert!(w.validate().is_ok(), "preset window must validate cleanly");
    }

    #[test]
    fn high_risk_preset_preserves_webrtc_disabled() {
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.web_rtc = webrtc::DISABLED.to_string();
        apply_high_risk_windows_preset(&mut w);
        assert_eq!(w.web_rtc, webrtc::DISABLED);
    }

    #[test]
    fn high_risk_preset_passes_strict_high_risk_audit_cleanly() {
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.seed = 123456;
        let fp = whorl_fpgen::generate("windows", w.seed);
        whorl_fpgen::apply(&mut w, &fp);
        apply_high_risk_windows_preset(&mut w);
        w.timezone = "America/Los_Angeles".to_string();
        w.language_view = "en-US".to_string();
        w.geolocation_override = Some([34.0522, -118.2437]);

        let p = Proxy {
            id: "px-la".to_string(),
            exit_ip: "203.0.113.5".to_string(),
            country: "United States".to_string(),
            timezone: "America/Los_Angeles".to_string(),
            ..Proxy::default()
        };
        let report = audit_window(
            &w,
            Some(&p),
            &AuditContext {
                high_risk_target: true,
                ..AuditContext::default()
            },
        );
        assert!(report.passed, "findings: {:?}", report.findings);
        assert_eq!(report.error_count, 0);
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.severity == AuditSeverity::Warning),
            "high-risk preset should emit no warnings when aligned: {:?}",
            report.findings
        );
    }
}
