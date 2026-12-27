//! 写入口校验：Go `Window.Validate` / `Workspace.Validate` 的逐字移植。
//!
//! [`Window::validate_in_place`] 保留 Go 的回填副作用；[`Window::validate`] 只校验，
//! 在副本上走同一套逻辑，绝不改调用方的值。错误用 `"; "` 拼接，一次返回全部字段错误。

use crate::{
    LOCAL_OWNER, ModelError, WORKSPACE_DEFAULT_ID, Window, Workspace, core_type, link_engine_valid,
    location, os_type, screen_location, touch_device, valid_iana_timezone, webrtc,
};

fn is_valid_os_type(v: &str) -> bool {
    matches!(v, os_type::WINDOWS | os_type::MACOS | os_type::LINUX)
}

fn is_valid_screen_location(v: &str) -> bool {
    matches!(
        v,
        screen_location::CENTER
            | screen_location::TOP_LEFT
            | screen_location::TOP_RIGHT
            | screen_location::BOTTOM_LEFT
            | screen_location::BOTTOM_RIGHT
            | screen_location::LEFT
            | screen_location::RIGHT
            | screen_location::CUSTOM
    )
}

fn is_valid_location_assable(v: &str) -> bool {
    matches!(v, location::DENY | location::ASK | location::ALLOW)
}

fn is_valid_location(v: &str) -> bool {
    matches!(v, location::AUTO_IP | location::MANUAL)
}

fn is_valid_web_rtc(v: &str) -> bool {
    matches!(v, webrtc::PROXY | webrtc::DISABLED | webrtc::REAL)
}

fn is_valid_core_type(v: &str) -> bool {
    matches!(
        v,
        core_type::CHROME | core_type::FORWARD | core_type::MINIBLINK
    )
}

fn is_valid_touch_device(v: &str) -> bool {
    matches!(
        v,
        touch_device::AUTO | touch_device::LAPTOP | touch_device::TABLET
    )
}

impl Window {
    /// 纯校验：与 Go `Validate` 同判据，但不回填任何字段。
    ///
    /// # Errors
    /// 任一字段不合法时返回 [`ModelError::Validation`]，文案为所有错误的 `"; "` 拼接。
    pub fn validate(&self) -> Result<(), ModelError> {
        let mut probe = self.clone();
        probe.validate_in_place()
    }

    /// Go `Validate` 原样：回填空枚举默认值（osType/screenLocation/locationAssable/
    /// location/webRtc/coreType），再聚合校验。
    ///
    /// # Errors
    /// 任一字段不合法时返回 [`ModelError::Validation`]，此时已回填的默认值保留。
    pub fn validate_in_place(&mut self) -> Result<(), ModelError> {
        let mut errs: Vec<String> = Vec::new();
        if self.name.trim().is_empty() {
            errs.push("name 不能为空".to_string());
        }
        if self.os_type.is_empty() {
            self.os_type = os_type::WINDOWS.to_string();
        }
        if !is_valid_os_type(&self.os_type) {
            errs.push("osType 必须是 windows|macos|linux".to_string());
        }
        if self.screen_location.is_empty() {
            self.screen_location = screen_location::CENTER.to_string();
        }
        if !is_valid_screen_location(&self.screen_location) {
            errs.push("screenLocation 取值非法".to_string());
        }
        if self.location_assable.is_empty() {
            self.location_assable = location::ASK.to_string();
        }
        if !is_valid_location_assable(&self.location_assable) {
            errs.push("locationAssable 必须是 deny|ask|allow".to_string());
        }
        if self.location.is_empty() {
            self.location = location::AUTO_IP.to_string();
        }
        if !is_valid_location(&self.location) {
            errs.push("location 必须是 autoIpMatch|manualLocation".to_string());
        }
        if let Some(point) = self.geolocation_override
            && !location::valid_coordinates(point)
        {
            errs.push("geolocationOverride 要求有效经纬度 [纬度, 经度]".to_string());
        }
        if self.web_rtc.is_empty() {
            self.web_rtc = webrtc::PROXY.to_string();
        }
        if !is_valid_web_rtc(&self.web_rtc) {
            errs.push("webRtc 必须是 webRtcProxy|webRtcDisabled|webRtcReal".to_string());
        }
        if self.core_type.is_empty() {
            self.core_type = core_type::CHROME.to_string();
        }
        if !is_valid_core_type(&self.core_type) {
            errs.push("coreType 必须是 chrome|forward|miniblink".to_string());
        }
        if self.core_type == core_type::MINIBLINK
            && (self.host_gpu
                || self.geolocation_override.is_some()
                || !self.allowed_local_fonts.is_empty()
                || self.hide_media_devices)
        {
            errs.push(
                "hostGpu、geolocationOverride、allowedLocalFonts 和 hideMediaDevices 需要 Chromium 内核".to_string(),
            );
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
        if (!self.allowed_local_fonts.is_empty() || self.hide_media_devices)
            && (self.fingerprint_noise || self.screen_preset.is_some())
        {
            errs.push(
                "字体允许列表和媒体设备隐藏使用宿主设备配置，不能与噪声或屏幕预设同时使用"
                    .to_string(),
            );
        }
        if self.device_memory != 0 && !matches!(self.device_memory, 1 | 2 | 4 | 8) {
            errs.push(
                "deviceMemory 只接受 1/2/4/8 档（navigator.deviceMemory 规范上限为 8）".to_string(),
            );
        }
        if self.device_cpu != 0 && !(1..=128).contains(&self.device_cpu) {
            errs.push("deviceCpu 必须在 1..128".to_string());
        }
        if !(0..=10).contains(&self.max_touch_points) {
            errs.push("maxTouchPoints 必须在 0..10".to_string());
        }
        if !self.touch_device_type.is_empty() && !is_valid_touch_device(&self.touch_device_type) {
            errs.push("touchDeviceType 必须是 auto|laptop|tablet（留空 = auto）".to_string());
        }
        if self.taskbar_height < 0 {
            errs.push("taskbarHeight 不能为负（0 = 由 fpgen 按 OS 兜底）".to_string());
        }
        if self.window_width != 0 && !(320..=10000).contains(&self.window_width) {
            errs.push("windowWidth 越界".to_string());
        }
        if self.window_height != 0 && !(240..=10000).contains(&self.window_height) {
            errs.push("windowHeight 越界".to_string());
        }
        if !self.startup_url.is_empty()
            && !self.startup_url.starts_with("http://")
            && !self.startup_url.starts_with("https://")
            && !self.startup_url.starts_with("about:")
        {
            errs.push("startupUrl 必须是 http(s):// 或 about:".to_string());
        }
        if !self.link_engine.is_empty() && !link_engine_valid(&self.link_engine) {
            errs.push("linkEngine 必须是 linkEngineGoogle|Baidu|Bing|Yandex|Duck".to_string());
        }
        if !self.timezone.is_empty() && !valid_iana_timezone(&self.timezone) {
            // Go: fmt.Sprintf("timezone %q 不是合法 IANA 时区", w.Timezone)
            let quoted = serde_json::to_string(&self.timezone)
                .unwrap_or_else(|_| format!("{:?}", self.timezone));
            errs.push(format!("timezone {quoted} 不是合法 IANA 时区"));
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(ModelError::Validation(errs.join("; ")))
        }
    }
}

impl Workspace {
    /// 纯校验：trim 后的名字与 owner 默认值只在副本里生效。
    ///
    /// # Errors
    /// 名字为空或按 Unicode 字符计超过 64 个时返回 [`ModelError::Validation`]。
    pub fn validate(&self) -> Result<(), ModelError> {
        let mut probe = self.clone();
        probe.validate_in_place()
    }

    /// Go `Workspace.Validate`：先 `Name = strings.TrimSpace(Name)`，空则报错，超过
    /// 64 个 Unicode 字符报错，然后空 Owner 回填 `local`。
    ///
    /// # Errors
    /// 与 [`Workspace::validate`] 相同，错误文案逐字对应 Go。
    pub fn validate_in_place(&mut self) -> Result<(), ModelError> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err(ModelError::Validation("name 不能为空".to_string()));
        }
        if self.name.chars().count() > 64 {
            return Err(ModelError::Validation("name 最长 64 个字符".to_string()));
        }
        if self.owner.is_empty() {
            self.owner = LOCAL_OWNER.to_string();
        }
        let _default_hint = self.id == WORKSPACE_DEFAULT_ID;
        Ok(())
    }
}

/// 置顶优先，再按 `seq` 升序稳定排序。
pub fn sort_windows(ws: &mut [Window]) {
    ws.sort_by_key(|w| (!w.pinned, w.seq));
}
