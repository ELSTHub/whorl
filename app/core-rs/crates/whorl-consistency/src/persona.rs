use serde::{Deserialize, Serialize};

/// Versioned observations of an unmodified Chrome profile on the local machine.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaBaseline {
    pub version: u32,
    pub os: String,
    pub browser: String,
    pub headless: bool,
    pub observed: PersonaObservation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaObservation {
    pub hardware_concurrency: i64,
    pub device_memory_gib: Option<f64>,
    pub screen: PersonaScreen,
    pub webgl_renderer: Option<String>,
    pub webgpu_features: Option<Vec<String>>,
    #[serde(default)]
    pub media_devices: Option<PersonaMediaDevices>,
    #[serde(default)]
    pub geolocation_permission: Option<PersonaPermission>,
    pub font_samples: Vec<String>,
    pub audio_base_latency_seconds: Option<f64>,
    pub voice_languages: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaMediaDevices {
    pub audio_input: u32,
    pub audio_output: u32,
    pub video_input: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PersonaPermission {
    Granted,
    Denied,
    Prompt,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonaScreen {
    pub width: i64,
    pub height: i64,
    pub device_pixel_ratio: f64,
}

impl PersonaObservation {
    /// # Errors
    /// Reject impossible observations before saving or consuming a capture.
    pub fn validate(&self) -> Result<(), String> {
        if self.hardware_concurrency < 1 {
            return Err("Chrome 未报告可用的 CPU 核数".into());
        }
        let screen = &self.screen;
        if screen.width < 1
            || screen.height < 1
            || !screen.device_pixel_ratio.is_finite()
            || screen.device_pixel_ratio <= 0.0
        {
            return Err("Persona 屏幕宽高和像素比必须为正数".into());
        }
        if self
            .device_memory_gib
            .is_some_and(|v| !v.is_finite() || v <= 0.0)
        {
            return Err("Persona 内存档位必须为正数".into());
        }
        if self
            .audio_base_latency_seconds
            .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("Persona 音频延迟无效".into());
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct PersonaHardware {
    pub cpu: i64,
    pub memory_gib: i64,
}

impl PersonaBaseline {
    pub const VERSION: u32 = 1;

    /// A preset key may encode physical pixels rather than CSS dimensions.
    ///
    /// # Errors
    /// An explicit preset must fit the observed logical and physical screen.
    pub fn check_screen_preset(&self, preset: &str) -> Result<(), String> {
        if preset.is_empty() {
            return Ok(());
        }
        let (width, height, dpr) = whorl_fpgen::screen_preset_dims(preset)
            .ok_or_else(|| format!("不支持的屏幕预设 {preset}"))?;
        let screen = &self.observed.screen;
        let fits = |size: i64, limit: i64| {
            size <= limit && size as f64 * dpr <= limit as f64 * screen.device_pixel_ratio
        };
        if !fits(width, screen.width) || !fits(height, screen.height) {
            return Err(format!(
                "屏幕预设 {preset} 超出 Persona 观测范围 {}x{} (DPR {})",
                screen.width, screen.height, screen.device_pixel_ratio
            ));
        }
        Ok(())
    }

    /// Bound a new profile's explicit overrides by Chrome's observations and host limits.
    /// Other observations describe the source machine and are never applied as overrides.
    ///
    /// # Errors
    /// The baseline is incompatible or incomplete, or an explicit override exceeds its limit.
    pub fn hardware_for(
        &self,
        os: &str,
        host_cpu: i64,
        host_memory_bytes: u64,
        requested_cpu: i64,
        requested_memory: i64,
    ) -> Result<PersonaHardware, String> {
        if self.version != Self::VERSION {
            return Err(format!("不支持的 Persona 文件版本 {}", self.version));
        }
        if self.os != os || os != std::env::consts::OS {
            return Err(format!(
                "Persona、目标环境与宿主机系统必须相同（{} / {os} / {}）",
                self.os,
                std::env::consts::OS
            ));
        }
        self.observed.validate()?;
        let max_cpu = self.observed.hardware_concurrency.min(host_cpu).min(128);
        if max_cpu < 1 {
            return Err("无法确定 Persona 或宿主机的 CPU 上限".to_string());
        }
        let Some(observed_memory) = self.observed.device_memory_gib else {
            return Err("Persona 缺少 Chrome 读到的内存档位".to_string());
        };
        let memory_fits = |gib: i64| {
            gib as f64 <= observed_memory && (gib as u64) * (1 << 30) <= host_memory_bytes
        };
        let max_memory = [8, 4, 2, 1]
            .into_iter()
            .find(|&gib| memory_fits(gib))
            .ok_or_else(|| "Persona 或宿主机的可用内存低于 Whorl 支持的 1 GiB 档位".to_string())?;
        let cpu = if requested_cpu == 0 {
            max_cpu
        } else {
            requested_cpu
        };
        if !(1..=max_cpu).contains(&cpu) {
            return Err(format!(
                "CPU 覆盖值 {cpu} 超出 Persona 允许的 1..={max_cpu} 核"
            ));
        }
        let memory_gib = if requested_memory == 0 {
            max_memory
        } else {
            requested_memory
        };
        if !matches!(memory_gib, 1 | 2 | 4 | 8) || memory_gib > max_memory {
            return Err(format!(
                "内存覆盖值 {memory_gib} GiB 不符合 Whorl 档位或超过 Persona 上限 {max_memory} GiB"
            ));
        }
        Ok(PersonaHardware { cpu, memory_gib })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> PersonaBaseline {
        PersonaBaseline {
            version: PersonaBaseline::VERSION,
            os: std::env::consts::OS.into(),
            browser: "Chrome/150".into(),
            headless: false,
            observed: PersonaObservation {
                hardware_concurrency: 6,
                device_memory_gib: Some(8.0),
                screen: PersonaScreen {
                    width: 1920,
                    height: 1080,
                    device_pixel_ratio: 1.0,
                },
                webgl_renderer: None,
                webgpu_features: None,
                media_devices: None,
                geolocation_permission: None,
                font_samples: Vec::new(),
                audio_base_latency_seconds: None,
                voice_languages: Vec::new(),
            },
        }
    }

    #[test]
    fn checks_css_size_and_physical_pixel_budget_independently() {
        let mut baseline = baseline();
        assert!(baseline.check_screen_preset("").is_ok());
        assert!(baseline.check_screen_preset("invalid").is_err());
        assert!(baseline.check_screen_preset("1920x1080").is_ok());
        assert!(baseline.check_screen_preset("3840x2160@2").is_err());
        baseline.observed.screen.device_pixel_ratio = 2.0;
        assert!(baseline.check_screen_preset("3840x2160@2").is_ok());
        assert!(baseline.check_screen_preset("2560x1440").is_err());
        baseline.observed.screen.height = 1079;
        assert!(baseline.check_screen_preset("1920x1080").is_err());
    }

    #[test]
    fn rejects_invalid_capture_values_but_accepts_zero_audio_latency() {
        let mut source = baseline();
        let observed = &mut source.observed;
        observed.audio_base_latency_seconds = Some(0.0);
        assert!(observed.validate().is_ok());
        observed.audio_base_latency_seconds = Some(-0.5);
        assert!(observed.validate().is_err());
        observed.audio_base_latency_seconds = None;
        observed.screen.device_pixel_ratio = f64::NAN;
        assert!(observed.validate().is_err());
        observed.screen.device_pixel_ratio = 1.0;
        observed.screen.width = 0;
        assert!(source.hardware_for(&source.os, 12, 16 << 30, 0, 0).is_err());
    }

    #[test]
    fn narrows_to_both_chrome_observation_and_host_limits() {
        let baseline = baseline();
        let allowed = |cpu, memory| baseline.hardware_for(&baseline.os, 12, 6 << 30, cpu, memory);
        assert_eq!(
            allowed(0, 0).unwrap(),
            PersonaHardware {
                cpu: 6,
                memory_gib: 4
            }
        );
        assert_eq!(
            allowed(2, 2).unwrap(),
            PersonaHardware {
                cpu: 2,
                memory_gib: 2
            }
        );
        assert!(allowed(7, 2).is_err());
        assert!(allowed(2, 8).is_err());
        assert!(allowed(2, 3).is_err());
        assert_eq!(
            baseline
                .hardware_for(&baseline.os, 4, 16 << 30, 0, 0)
                .unwrap()
                .cpu,
            4
        );
    }

    #[test]
    fn rejects_unknown_or_incompatible_baseline() {
        let mut baseline = baseline();
        assert!(baseline.hardware_for("other", 12, 16 << 30, 0, 0).is_err());
        baseline.observed.device_memory_gib = None;
        assert!(
            baseline
                .hardware_for(&baseline.os, 12, 16 << 30, 0, 0)
                .is_err()
        );
        baseline.version += 1;
        assert!(
            baseline
                .hardware_for(&baseline.os, 12, 16 << 30, 0, 0)
                .is_err()
        );
    }
}
