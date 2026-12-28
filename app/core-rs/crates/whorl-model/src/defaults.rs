//! Go `Normalize*` / `Default*` 的逐字段移植。时间戳走 [`crate::now_millis`]。

use crate::{
    Account, Extension, LOCAL_OWNER, NetworkState, Quota, Script, SyncState, Window, Workspace,
    account_status, core_type, ext_source, link_engine, location, network, now_millis, on_error,
    os_type, platform, screen_location, search_engine_of, status, touch_device, valid_platform,
    webrtc,
};

/// 默认内核版本（统一 `159.0.8154.113`）。
#[must_use]
pub fn default_core_version(_os: &str) -> &'static str {
    "159.0.8154.113"
}

/// Go `DefaultWindowFingerprint`：三个 OS 分支、所有布尔默认和固定 UA 逐字照抄。
#[must_use]
pub fn default_window_fingerprint(os: &str) -> Window {
    let os = if os.is_empty() { os_type::WINDOWS } else { os };
    let mut w = Window {
        os_type: os.to_string(),
        core_type: core_type::CHROME.to_string(),
        core_version: default_core_version(os).to_string(),
        status: status::IDLE.to_string(),
        screen_location: screen_location::CENTER.to_string(),
        window_width: 1280,
        window_height: 800,
        location_assable: location::ASK.to_string(),
        location: location::AUTO_IP.to_string(),
        audio_switch: true,
        picture_switch: true,
        video_switch: true,
        startup_url: "about:blank".to_string(),
        link_engine: link_engine::GOOGLE.to_string(),
        web_rtc: webrtc::PROXY.to_string(),
        device_cpu: 8,
        device_memory: 8,
        max_touch_points: 0,
        touch_device_type: touch_device::AUTO.to_string(),
        web_gl_switch: true,
        web_gl_random_switch: false,
        device_gpu_accelerate_switch: true,
        canvas_random_switch: true,
        fingerprint_noise: true,
        storage_quota: 10240,
        taskbar_height: 40,
        portable_cookies: true,
        book_sync_switch: true,
        history_sync_switch: true,
        label_sync_switch: true,
        cookie_sync_switch: true,
        password_sync_switch: true,
        db_sync_switch: true,
        storage_sync_switch: true,
        session_sync_switch: true,
        startup_cache_clean_switch: false,
        startup_cookie_clean_switch: false,
        startup_storage_clean_switch: false,
        ..Window::default()
    };
    if os == os_type::WINDOWS {
        w.user_agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
        w.platform_version = "15.0.0".to_string();
    } else if os == os_type::MACOS {
        w.user_agent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
        w.platform_version = "14.5.0".to_string();
        w.window_width = 1440;
        w.window_height = 900;
        w.taskbar_height = 0;
    } else {
        w.user_agent = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36".to_string();
        w.platform_version = "6.5.0".to_string();
        w.taskbar_height = 0;
    }
    w.brand = "Chrome".to_string();
    w.brand_version = "159.0.0.0".to_string();
    w
}

/// Go `Window.NormalizeDefaults`：只补空值，不做合法性判断。
pub fn normalize_window_defaults(w: &mut Window) {
    let now = now_millis();
    if w.created_at == 0 {
        w.created_at = now;
    }
    w.updated_at = now;
    if w.status.is_empty() {
        w.status = status::IDLE.to_string();
    }
    if w.language_view.is_empty() {
        w.language_view = "en-US".to_string();
    }
    if w.timezone.is_empty() {
        w.timezone = "America/New_York".to_string();
    }
    if w.core_version.is_empty() {
        w.core_version = default_core_version(&w.os_type).to_string();
    }
    if w.link_engine.is_empty() {
        w.link_engine = link_engine::GOOGLE.to_string();
    }
    if w.startup_url.is_empty() {
        w.startup_url = search_engine_of(&w.link_engine)
            .map_or("about:blank", |(_, home)| home)
            .to_string();
    }
    if let Some((name, _)) = search_engine_of(&w.link_engine) {
        w.search_engine = name.to_string();
    }
    if w.storage_quota == 0 {
        w.storage_quota = 10240;
    }
    // Go 写的是 `if w.DeviceGPUAccelerateSwitch == false { ... = true }`。
    if !w.device_gpu_accelerate_switch {
        w.device_gpu_accelerate_switch = true;
    }
}

impl Window {
    /// Go `NormalizeDefaults`。
    pub fn normalize_defaults(&mut self) {
        normalize_window_defaults(self);
    }
}

/// Go `DefaultSyncState`。
#[must_use]
pub fn default_sync_state() -> SyncState {
    SyncState {
        master_id: String::new(),
        slave_ids: Vec::new(),
        running: false,
        columns: 3,
        gap: 8,
    }
}

/// 默认网络状态：跟随系统设置，不预置任何中转节点。
///
/// 这是 Rust 独立分发版有意区别于 Go 参照实现的行为：Go 在此填入内置节点 ID，
/// 而独立分发的二进制不携带代理节点信息。自定义节点应在调用 `/network` 时显式给出。
#[must_use]
pub fn default_network_state() -> NetworkState {
    NetworkState {
        mode: network::SYSTEM.to_string(),
        relay: crate::Relay::default(),
        updated_at: String::new(),
    }
}

/// Go `NormalizeAccount`：未知平台归 custom、未知状态归 active。
pub fn normalize_account(a: &mut Account) {
    if !valid_platform(&a.platform) {
        a.platform = platform::CUSTOM.to_string();
    }
    if !matches!(
        a.status.as_str(),
        account_status::ACTIVE | account_status::BANNED | account_status::UNVERIFIED
    ) {
        a.status = account_status::ACTIVE.to_string();
    }
}

/// Go `NormalizeExtension`：来源空按 upload；manifestVersion 非 2/3 归 3。
pub fn normalize_extension(e: &mut Extension) {
    if e.source.is_empty() {
        e.source = ext_source::UPLOAD.to_string();
    }
    if e.manifest_version != 2 && e.manifest_version != 3 {
        e.manifest_version = 3;
    }
}

/// Go `NormalizeScript`：非 continue 一律 stop；超时 <=0 归 10000ms。
pub fn normalize_script(s: &mut Script) {
    if s.on_error != on_error::CONTINUE {
        s.on_error = on_error::STOP.to_string();
    }
    for step in &mut s.steps {
        if step.timeout <= 0 {
            step.timeout = 10000;
        }
    }
}

/// Go `DefaultQuota`：新工作空间 200 窗口 / 50 代理。
#[must_use]
pub fn default_quota(workspace_id: &str) -> Quota {
    Quota {
        workspace_id: workspace_id.to_string(),
        max_windows: 200,
        max_proxies: 50,
        used_windows: 0,
        used_proxies: 0,
    }
}

impl Quota {
    /// Go `Quota.FillUsed`：用量视图现算。
    #[must_use]
    pub fn fill_used(mut self, windows: i64, proxies: i64) -> Self {
        self.used_windows = windows;
        self.used_proxies = proxies;
        self
    }

    /// Go `Quota.Normalize`：0 或负数归默认，用量清零。
    pub fn normalize(&mut self) {
        if self.max_windows <= 0 {
            self.max_windows = 200;
        }
        if self.max_proxies <= 0 {
            self.max_proxies = 50;
        }
        self.used_windows = 0;
        self.used_proxies = 0;
    }
}

impl Workspace {
    /// Go `Workspace.NormalizeDefaults`。
    pub fn normalize_defaults(&mut self) {
        if self.created_at == 0 {
            self.created_at = now_millis();
        }
        if self.owner.is_empty() {
            self.owner = LOCAL_OWNER.to_string();
        }
    }
}
