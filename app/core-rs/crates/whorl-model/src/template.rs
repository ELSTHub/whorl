//! 窗口模板：保存可复用的指纹/环境参数，新建窗口时套用并为每个窗口保留独立随机 seed。
//!
//! 安全边界：模板**绝不**保存 `seed`、`proxyId`、代理凭据、`accountIds`、`status`、
//! `lastExitIp`、`remark`、`seq` 或实例 `id`（模板自身的 `id` 是 `tpl_<hex>`）。

use serde::{Deserialize, Serialize};

use crate::{
    ModelError, Window, core_type, link_engine_valid, location, os_type, valid_iana_timezone,
    webrtc,
};

/// 模板名称最大字符数（按 Unicode 字符计）。
pub const TEMPLATE_NAME_MAX_CHARS: usize = 80;

const SCREEN_PRESET_KEYS: &[&str] = &[
    "1920x1080",
    "2560x1440",
    "2048x1152",
    "3840x2160",
    "3840x2160@2",
];

/// 可复用环境配置模板（只含非敏感环境参数）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowTemplate {
    /// 模板 id（`tpl_<hex>`），与窗口 id 无关。
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub id: String,
    /// 模板名称（必填，trim 后 1..=80 字）。
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub name: String,
    /// 模板说明。
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub description: String,
    /// 创建时间（unix 毫秒）。
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub created_at: i64,
    /// 更新时间（unix 毫秒）。
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub updated_at: i64,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub os_type: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub core_type: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub brand: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_preset: Option<String>,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub window_width: i64,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub window_height: i64,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub device_cpu: i64,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub device_memory: i64,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub language_view: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub timezone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_timezone_from_proxy: Option<bool>,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub web_rtc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint_noise: Option<bool>,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub location: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub link_engine: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub startup_url: String,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub group_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub host_gpu: bool,
    #[serde(default, deserialize_with = "crate::null_as_default")]
    pub hide_media_devices: bool,
    #[serde(default, deserialize_with = "crate::null_to_empty")]
    pub allowed_local_fonts: Vec<String>,
}

impl WindowTemplate {
    /// 全部 json 键（供入参层与读盘归一做大小写不敏感匹配）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "id",
        "name",
        "description",
        "createdAt",
        "updatedAt",
        "osType",
        "coreType",
        "brand",
        "screenPreset",
        "windowWidth",
        "windowHeight",
        "deviceCpu",
        "deviceMemory",
        "languageView",
        "timezone",
        "autoTimezoneFromProxy",
        "webRtc",
        "fingerprintNoise",
        "location",
        "linkEngine",
        "startupUrl",
        "groupId",
        "headless",
        "hostGpu",
        "hideMediaDevices",
        "allowedLocalFonts",
    ];

    /// 从已有窗口提取可复用环境参数（丢弃 id/seed/proxyId/remark/status 等实例身份与敏感信息）。
    #[must_use]
    pub fn from_window(name: &str, description: &str, w: &Window) -> Self {
        Self {
            id: String::new(),
            name: name.to_string(),
            description: description.to_string(),
            created_at: 0,
            updated_at: 0,
            os_type: w.os_type.clone(),
            core_type: w.core_type.clone(),
            brand: w.brand.clone(),
            screen_preset: w.screen_preset.clone(),
            window_width: w.window_width,
            window_height: w.window_height,
            device_cpu: w.device_cpu,
            device_memory: w.device_memory,
            language_view: w.language_view.clone(),
            timezone: w.timezone.clone(),
            auto_timezone_from_proxy: w.auto_timezone_from_proxy,
            web_rtc: w.web_rtc.clone(),
            fingerprint_noise: if w.hide_media_devices || !w.allowed_local_fonts.is_empty() {
                Some(false)
            } else {
                Some(w.fingerprint_noise)
            },
            location: w.location.clone(),
            link_engine: w.link_engine.clone(),
            startup_url: w.startup_url.clone(),
            group_id: w.group_id.clone(),
            headless: w.headless,
            host_gpu: w.host_gpu,
            hide_media_devices: w.hide_media_devices,
            allowed_local_fonts: w.allowed_local_fonts.clone(),
        }
    }

    /// 把模板中的非空 / `Some` 配置覆盖到窗口 `w` 上。
    ///
    /// 始终保留目标窗口的 `id`、`name`、`seed`、`proxy_id`、`remark` 以及窗口序号等身份信息；
    /// 开启 `hide_media_devices`（或存在宿主字体白名单）时与启动补丁规则保持一致：
    /// 自动关闭 `fingerprint_noise` 并在隐藏媒体设备时清空 `screen_preset`，避免模型互斥校验失败。
    pub fn apply_to(&self, w: &mut Window) {
        let keep = (
            w.id.clone(),
            w.name.clone(),
            w.seed,
            w.proxy_id.clone(),
            w.remark.clone(),
            w.seq,
        );

        if !self.os_type.trim().is_empty() {
            w.os_type = self.os_type.trim().to_string();
        }
        if !self.core_type.trim().is_empty() {
            w.core_type = self.core_type.trim().to_string();
        }
        if !self.brand.trim().is_empty() {
            w.brand = self.brand.trim().to_string();
        }
        if let Some(preset) = self
            .screen_preset
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            w.screen_preset = Some(preset.to_string());
        }
        if self.window_width > 0 {
            w.window_width = self.window_width;
        }
        if self.window_height > 0 {
            w.window_height = self.window_height;
        }
        if self.device_cpu > 0 {
            w.device_cpu = self.device_cpu;
        }
        if self.device_memory > 0 {
            w.device_memory = self.device_memory;
        }
        if !self.language_view.trim().is_empty() {
            w.language_view = self.language_view.trim().to_string();
            w.language_manual = true;
        }
        if !self.timezone.trim().is_empty() {
            w.timezone = self.timezone.trim().to_string();
            w.timezone_manual = true;
        }
        if !self.web_rtc.trim().is_empty() {
            w.web_rtc = self.web_rtc.trim().to_string();
        }
        if !self.location.trim().is_empty() {
            w.location = self.location.trim().to_string();
        }
        if !self.link_engine.trim().is_empty() {
            w.link_engine = self.link_engine.trim().to_string();
        }
        if !self.startup_url.trim().is_empty() {
            w.startup_url = self.startup_url.trim().to_string();
        }
        if !self.group_id.trim().is_empty() {
            w.group_id = self.group_id.trim().to_string();
        }
        if self.headless.is_some() {
            w.headless = self.headless;
        }
        w.host_gpu = self.host_gpu;
        w.hide_media_devices = self.hide_media_devices;
        if !self.allowed_local_fonts.is_empty() {
            w.allowed_local_fonts = self.allowed_local_fonts.clone();
        }

        if w.hide_media_devices || !w.allowed_local_fonts.is_empty() {
            w.fingerprint_noise = false;
            if w.hide_media_devices {
                w.screen_preset = None;
            }
        } else if let Some(noise) = self.fingerprint_noise {
            w.fingerprint_noise = noise;
        }

        if let Some(auto) = self.auto_timezone_from_proxy {
            w.set_auto_timezone(auto);
            if auto {
                w.timezone_manual = false;
                w.language_manual = false;
            }
        }

        w.id = keep.0;
        w.name = keep.1;
        w.seed = keep.2;
        w.proxy_id = keep.3;
        w.remark = keep.4;
        w.seq = keep.5;
    }

    /// 校验模板元数据与可复用配置字段的枚举/范围合法性。
    ///
    /// # Errors
    /// 名称空/超长或任一非空配置字段不合法时返回 [`ModelError::Validation`]。
    pub fn validate(&self) -> Result<(), ModelError> {
        let mut errs: Vec<String> = Vec::new();
        let name_len = self.name.trim().chars().count();
        if name_len == 0 {
            errs.push("模板 name 不能为空".to_string());
        } else if name_len > TEMPLATE_NAME_MAX_CHARS {
            errs.push(format!("模板 name 最长 {TEMPLATE_NAME_MAX_CHARS} 个字符"));
        }
        if !self.description.is_empty() && self.description.chars().count() > 500 {
            errs.push("模板 description 最长 500 个字符".to_string());
        }
        if !self.os_type.is_empty()
            && !matches!(
                self.os_type.as_str(),
                os_type::WINDOWS | os_type::MACOS | os_type::LINUX
            )
        {
            errs.push("osType 必须是 windows|macos|linux".to_string());
        }
        if !self.core_type.is_empty()
            && !matches!(
                self.core_type.as_str(),
                core_type::CHROME | core_type::FORWARD | core_type::MINIBLINK
            )
        {
            errs.push("coreType 必须是 chrome|forward|miniblink".to_string());
        }
        if !self.brand.is_empty()
            && !matches!(self.brand.as_str(), "Chrome" | "Edge" | "Opera" | "Vivaldi")
        {
            errs.push("brand 必须是 Chrome|Edge|Opera|Vivaldi".to_string());
        }
        if let Some(preset) = self.screen_preset.as_deref() {
            let p = preset.trim();
            if !p.is_empty() && !SCREEN_PRESET_KEYS.contains(&p) {
                errs.push(format!("screenPreset 取值非法: {p}"));
            }
        }
        if !self.web_rtc.is_empty()
            && !matches!(
                self.web_rtc.as_str(),
                webrtc::PROXY | webrtc::DISABLED | webrtc::REAL
            )
        {
            errs.push("webRtc 必须是 webRtcProxy|webRtcDisabled|webRtcReal".to_string());
        }
        if !self.timezone.is_empty() && !valid_iana_timezone(&self.timezone) {
            errs.push(format!("timezone {:?} 不是合法 IANA 时区", self.timezone));
        }
        if !self.location.is_empty()
            && !matches!(self.location.as_str(), location::AUTO_IP | location::MANUAL)
        {
            errs.push("location 必须是 autoIpMatch|manualLocation".to_string());
        }
        if !self.link_engine.is_empty() && !link_engine_valid(&self.link_engine) {
            errs.push("linkEngine 必须是 linkEngineGoogle|Baidu|Bing|Yandex|Duck".to_string());
        }
        if !self.startup_url.is_empty()
            && !self.startup_url.starts_with("http://")
            && !self.startup_url.starts_with("https://")
            && !self.startup_url.starts_with("about:")
        {
            errs.push("startupUrl 必须是 http(s):// 或 about:".to_string());
        }
        if self.window_width != 0 && !(320..=10000).contains(&self.window_width) {
            errs.push("windowWidth 越界".to_string());
        }
        if self.window_height != 0 && !(240..=10000).contains(&self.window_height) {
            errs.push("windowHeight 越界".to_string());
        }
        if self.device_memory != 0 && !matches!(self.device_memory, 1 | 2 | 4 | 8) {
            errs.push("deviceMemory 只接受 1/2/4/8 档".to_string());
        }
        if self.device_cpu != 0 && !(1..=128).contains(&self.device_cpu) {
            errs.push("deviceCpu 必须在 1..128".to_string());
        }
        if self.allowed_local_fonts.len() > 32
            || self.allowed_local_fonts.iter().any(|name| {
                name.trim() != name
                    || name.is_empty()
                    || name.len() > 128
                    || name.chars().any(char::is_control)
            })
        {
            errs.push(
                "allowedLocalFonts 最多 32 个有效字体家族名称，每项最多 128 字节".to_string(),
            );
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(ModelError::Validation(errs.join("; ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::default_window_fingerprint;

    fn sample_window() -> Window {
        let mut w = default_window_fingerprint("macos");
        w.id = "win_src_0001".to_string();
        w.name = "源窗口".to_string();
        w.seed = 987654321;
        w.proxy_id = "px_secret_1".to_string();
        w.remark = "内部备注".to_string();
        w.status = "running".to_string();
        w.seq = 42;
        w.screen_preset = Some("2560x1440".to_string());
        w.device_cpu = 12;
        w.device_memory = 8;
        w.language_view = "ja-JP".to_string();
        w.timezone = "Asia/Tokyo".to_string();
        w.web_rtc = webrtc::DISABLED.to_string();
        w.fingerprint_noise = true;
        w
    }

    #[test]
    fn json_roundtrip_and_never_contains_sensitive_fields() {
        let mut tpl = WindowTemplate::from_window("  日本店铺模板  ", "标准配置", &sample_window());
        tpl.id = "tpl_abc123".to_string();
        tpl.created_at = 100;
        tpl.updated_at = 200;
        tpl.validate().expect("valid template");

        let v = serde_json::to_value(&tpl).expect("serialize");
        let text = serde_json::to_string(&v).unwrap();
        for forbidden in [
            "\"seed\"",
            "\"proxyId\"",
            "\"proxy\"",
            "\"password\"",
            "\"accountIds\"",
            "\"status\"",
            "\"lastExitIp\"",
            "\"remark\"",
            "\"seq\"",
        ] {
            assert!(
                !text.contains(forbidden),
                "模板 JSON 不应包含敏感字段 {forbidden}: {text}"
            );
        }
        for key in WindowTemplate::JSON_KEYS {
            if !matches!(
                *key,
                "screenPreset" | "autoTimezoneFromProxy" | "fingerprintNoise" | "headless"
            ) {
                assert!(v.get(key).is_some(), "JSON 缺键 {key}");
            }
        }

        let mut upper = serde_json::json!({
            "ID": "tpl_upper", "NAME": "大小写", "OSType": "linux", "WebRTC": "webRtcReal"
        });
        crate::canonicalize_keys(&mut upper, WindowTemplate::JSON_KEYS);
        let decoded: WindowTemplate = serde_json::from_value(upper).expect("decode uppercase keys");
        assert_eq!(decoded.id, "tpl_upper");
        assert_eq!(decoded.name, "大小写");
        assert_eq!(decoded.os_type, "linux");
        assert_eq!(decoded.web_rtc, webrtc::REAL);

        let back: WindowTemplate = serde_json::from_value(v).expect("roundtrip decode");
        assert_eq!(back, tpl);
    }

    #[test]
    fn from_window_drops_identity_and_secrets() {
        let w = sample_window();
        let tpl = WindowTemplate::from_window("模板A", "desc", &w);
        assert_eq!(tpl.id, "");
        assert_eq!(tpl.name, "模板A");
        assert_eq!(tpl.description, "desc");
        assert_eq!(tpl.os_type, "macos");
        assert_eq!(tpl.screen_preset.as_deref(), Some("2560x1440"));
        assert_eq!(tpl.device_cpu, 12);
        assert_eq!(tpl.web_rtc, webrtc::DISABLED);
        assert_eq!(tpl.created_at, 0);
        assert_eq!(tpl.updated_at, 0);
    }

    #[test]
    fn apply_to_preserves_identity_seed_proxy_and_keeps_noise_consistent() {
        let src = sample_window();
        let tpl = WindowTemplate::from_window("模板A", "", &src);
        let mut dst = default_window_fingerprint("windows");
        dst.id = "win_dst_1".to_string();
        dst.name = "新窗口名".to_string();
        dst.seed = 55555;
        dst.proxy_id = "px_dst_9".to_string();
        dst.remark = "目标备注".to_string();

        tpl.apply_to(&mut dst);
        assert_eq!(dst.id, "win_dst_1");
        assert_eq!(dst.name, "新窗口名");
        assert_eq!(dst.seed, 55555);
        assert_eq!(dst.proxy_id, "px_dst_9");
        assert_eq!(dst.remark, "目标备注");
        assert_eq!(dst.os_type, "macos");
        assert_eq!(dst.screen_preset.as_deref(), Some("2560x1440"));
        assert_eq!(dst.device_cpu, 12);
        assert_eq!(dst.language_view, "ja-JP");
        assert_eq!(dst.timezone, "Asia/Tokyo");
        assert_eq!(dst.web_rtc, webrtc::DISABLED);
        assert!(dst.fingerprint_noise);
        dst.validate().expect("applied window must validate");

        // 模板同时带 hideMediaDevices=true 与 fingerprintNoise=true / screenPreset 时自动消解互斥。
        let mut host_tpl = tpl.clone();
        host_tpl.hide_media_devices = true;
        host_tpl.allowed_local_fonts = vec!["Arial".to_string()];
        host_tpl.fingerprint_noise = Some(true);
        host_tpl.apply_to(&mut dst);
        assert!(!dst.fingerprint_noise);
        assert!(dst.screen_preset.is_none());
        assert!(dst.hide_media_devices);
        dst.validate()
            .expect("host media mode window must validate");
        assert_eq!(dst.seed, 55555);
        assert_eq!(dst.proxy_id, "px_dst_9");
    }

    #[test]
    fn apply_to_skips_empty_fields_and_none_options() {
        let tpl = WindowTemplate {
            name: "仅部分字段".to_string(),
            device_cpu: 16,
            ..WindowTemplate::default()
        };
        let mut dst = sample_window();
        let before_tz = dst.timezone.clone();
        tpl.apply_to(&mut dst);
        assert_eq!(dst.device_cpu, 16);
        assert_eq!(dst.timezone, before_tz);
        assert_eq!(dst.os_type, "macos");
    }

    #[test]
    fn validate_rejects_invalid_fields() {
        let base = WindowTemplate {
            name: "合法模板".to_string(),
            ..WindowTemplate::default()
        };
        assert!(base.validate().is_ok());

        let cases: Vec<WindowTemplate> = vec![
            WindowTemplate {
                name: "   ".to_string(),
                ..base.clone()
            },
            WindowTemplate {
                name: "长".repeat(81),
                ..base.clone()
            },
            WindowTemplate {
                os_type: "android".to_string(),
                ..base.clone()
            },
            WindowTemplate {
                web_rtc: "bad-rtc".to_string(),
                ..base.clone()
            },
            WindowTemplate {
                timezone: "Mars/Olympus".to_string(),
                ..base.clone()
            },
            WindowTemplate {
                screen_preset: Some("9999x1".to_string()),
                ..base.clone()
            },
            WindowTemplate {
                device_memory: 16,
                ..base.clone()
            },
            WindowTemplate {
                link_engine: "unknownEngine".to_string(),
                ..base.clone()
            },
        ];
        for c in cases {
            assert!(c.validate().is_err(), "应拦截非法模板: {c:?}");
        }

        let ok_name_80 = WindowTemplate {
            name: "模".repeat(80),
            ..base
        };
        assert!(ok_name_80.validate().is_ok());
    }
}
