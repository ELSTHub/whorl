//! Thin Tauri IPC commands aligned with `app/ui/assets/host.js`.
//!
//! Business logic belongs to `whorl serve`; these commands only expose host
//! capabilities: preferences, sidecar status, data directory, versions,
//! auxiliary windows, and the updater check.

use std::path::Path;
use std::process::Command as StdCommand;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_updater::UpdaterExt;

use crate::config::ShellConfig;
use crate::sidecar::ShutdownPolicy;
use crate::state::AppState;
use crate::tray;
use crate::{
    apply_platform_window_chrome, configure_webview_window, with_platform_webview_data_dir,
};

/// Payload returned by `ui_config`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiConfig {
    pub minimize_to_tray: bool,
    pub auto_update: bool,
    pub shell: &'static str,
    pub port: u16,
    pub updater_proxy: Option<String>,
    pub local_api_enabled: bool,
    pub local_api_port: u16,
}

/// Payload accepted by `set_ui_config`, under the IPC key `patch`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SetUiConfig {
    pub minimize_to_tray: Option<bool>,
    pub auto_update: Option<bool>,
    /// `None` when omitted; `Some(Value::Null)` when explicitly `null` (clears the proxy).
    #[serde(default, deserialize_with = "deserialize_patch_value")]
    pub updater_proxy: Option<serde_json::Value>,
    pub local_api_enabled: Option<bool>,
    pub local_api_port: Option<u16>,
}

fn deserialize_patch_value<'de, D>(deserializer: D) -> Result<Option<serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde_json::Value::deserialize(deserializer).map(Some)
}

/// Payload returned by `host_versions`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostVersions {
    pub app: String,
    pub tauri: String,
    pub shell: &'static str,
    pub platform: String,
    pub arch: String,
    pub dev: bool,
}

/// Payload returned by `check_update` and `install_update`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub available: bool,
    pub dev: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Normalizes an optional route argument into a hash route such as `#/sync`.
///
/// Accepts `sync`, `/sync`, `#sync`, `#/sync`, and `#/sync?x=1`. Empty input
/// yields an empty string. Unknown characters are kept as given.
#[must_use]
pub fn normalize_route(raw: Option<&str>) -> String {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let stripped = text.trim_start_matches('#').trim_start_matches('/');
    if stripped.is_empty() {
        return String::new();
    }
    format!("#/{stripped}")
}

/// Builds the `app/ui` entry path with base URL and optional route hash.
///
/// The API key is never placed in the URL; the UI reads it via the `backend_info` IPC.
#[must_use]
pub fn build_ui_entry_path(base_url: &str, route: Option<&str>) -> String {
    let mut path = format!(
        "index.html?mock=0&base={}",
        percent_encode(base_url.trim_end_matches('/'))
    );
    let hash = normalize_route(route);
    if !hash.is_empty() {
        path.push_str(&hash);
    }
    path
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn ui_config_from(cfg: &crate::config::ShellConfig) -> UiConfig {
    UiConfig {
        minimize_to_tray: cfg.minimize_to_tray,
        auto_update: cfg.auto_update,
        shell: "tauri",
        port: 0,
        updater_proxy: cfg.effective_updater_proxy().map(str::to_string),
        local_api_enabled: cfg.local_api_enabled,
        local_api_port: cfg.effective_local_api_port(),
    }
}

const UPDATER_PROXY_SCHEMES: [&str; 4] = ["http", "https", "socks5", "socks5h"];
const EXTERNAL_URL_PREFIX: &str = "https://github.com/ELSTHub/whorl/";

/// Validates an updater proxy URL and returns its trimmed form.
///
/// Allows `http`, `https`, `socks5`, `socks5h` with a non-empty host and no
/// embedded whitespace or control characters.
pub fn validate_updater_proxy(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("更新代理地址不能为空；如需直连请留空或清除该项。".into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("更新代理地址不能包含空白或控制字符。".into());
    }
    let url = tauri::Url::parse(trimmed).map_err(|e| format!("更新代理地址不是合法的 URL：{e}"))?;
    if !UPDATER_PROXY_SCHEMES.contains(&url.scheme()) {
        return Err("更新代理地址协议仅支持 http://、https://、socks5:// 或 socks5h://。".into());
    }
    // Reject `scheme:///path` forms that WHATWG parsing would coerce into a host.
    let authority = trimmed
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let raw_host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if raw_host.is_empty() || raw_host.starts_with(':') || url.host_str().is_none_or(str::is_empty)
    {
        return Err("更新代理地址必须包含有效的主机地址（host）。".into());
    }
    Ok(trimmed.to_string())
}

/// Validates an external URL against the Whorl GitHub Releases whitelist.
pub fn validate_external_url(url: &str) -> Result<(), String> {
    if url.is_empty() {
        return Err("外部链接不能为空。".into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("外部链接不能包含空白或控制字符。".into());
    }
    if !url.starts_with(EXTERNAL_URL_PREFIX) {
        return Err("出于安全考虑，仅允许打开 https://github.com/ELSTHub/whorl/ 下的链接。".into());
    }
    let parsed = tauri::Url::parse(url).map_err(|e| format!("外部链接不是合法的 URL：{e}"))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("github.com") {
        return Err("外部链接必须是 github.com 的 HTTPS 地址。".into());
    }
    Ok(())
}

/// Validates a Local API loopback port (`1024..=65535`).
pub fn validate_local_api_port(port: u16) -> Result<u16, String> {
    if (1024..=65535).contains(&port) {
        Ok(port)
    } else {
        Err("监听端口须在 1024–65535 之间".to_string())
    }
}

/// `ui_config` command.
#[tauri::command]
pub fn ui_config(state: tauri::State<'_, AppState>) -> UiConfig {
    ui_config_from(&state.shell_config())
}

/// `set_ui_config` command.
#[tauri::command]
pub fn set_ui_config<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    patch: SetUiConfig,
) -> Result<UiConfig, String> {
    let mut cfg = state.shell_config();
    if let Some(port) = patch.local_api_port {
        validate_local_api_port(port)?;
    }
    let mut next_proxy = cfg.updater_proxy.clone();
    let mut proxy_changed = false;
    if let Some(raw) = patch.updater_proxy {
        proxy_changed = true;
        match raw {
            serde_json::Value::Null => next_proxy = None,
            serde_json::Value::String(text) if text.trim().is_empty() => next_proxy = None,
            serde_json::Value::String(text) => {
                next_proxy = Some(validate_updater_proxy(&text)?);
            }
            _ => {
                return Err(
                    "更新代理地址 updaterProxy 必须是字符串或 null，留空字符串可清除。".into(),
                );
            }
        }
    }
    let mut changed = false;
    if let Some(value) = patch.minimize_to_tray {
        cfg.minimize_to_tray = value;
        changed = true;
        tray::sync_minimize_check(&app, cfg.minimize_to_tray);
    }
    if let Some(value) = patch.auto_update {
        cfg.auto_update = value;
        changed = true;
    }
    if let Some(value) = patch.local_api_enabled {
        cfg.local_api_enabled = value;
        changed = true;
    }
    if let Some(value) = patch.local_api_port {
        cfg.local_api_port = value;
        changed = true;
    }
    if proxy_changed {
        cfg.updater_proxy = next_proxy;
        changed = true;
    }
    if changed {
        state
            .save_shell_config(&cfg)
            .map_err(|e| format!("save shell config: {e}"))?;
        state
            .sidecar()
            .set_local_api_config(cfg.local_api_enabled, cfg.effective_local_api_port());
    }
    Ok(ui_config_from(&cfg))
}

/// `backend_info` command.
#[tauri::command]
pub async fn backend_info(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let info = state.sidecar().status().await;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

/// `backend_refresh_api_key` command: refreshes the sidecar's in-memory API key cache.
#[tauri::command]
pub async fn backend_refresh_api_key(
    state: tauri::State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let info = state.sidecar().refresh_api_key().await?;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

/// `backend_restart` command: restarts the sidecar and returns fresh backend info.
#[tauri::command]
pub async fn backend_restart(
    state: tauri::State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let sidecar = state.sidecar();
    match sidecar.restart().await {
        Ok(_) => {
            let info = sidecar.status().await;
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        Err(e) => {
            let info = sidecar.status().await;
            let mut value = serde_json::to_value(info).map_err(|err| err.to_string())?;
            if let Some(obj) = value.as_object_mut() {
                obj.insert("error".into(), serde_json::Value::String(e));
            }
            Ok(value)
        }
    }
}

/// `pick_folder` command: opens the native OS directory picker (no Chromium upload prompt).
#[tauri::command]
pub fn pick_folder(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    #[cfg(target_os = "windows")]
    {
        pick_folder_windows(&window)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        Err("pick_folder_unsupported".to_string())
    }
}

#[cfg(target_os = "windows")]
fn pick_folder_windows(window: &tauri::WebviewWindow) -> Result<Option<String>, String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
        SIGDN_FILESYSPATH,
    };
    use windows::core::PCWSTR;

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let guard = ComGuard(hr.is_ok());
        let _ = hr;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("create folder dialog: {e}"))?;
        let opts = dialog
            .GetOptions()
            .map_err(|e| format!("get dialog options: {e}"))?;
        dialog
            .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .map_err(|e| format!("set dialog options: {e}"))?;
        let title: Vec<u16> = "选择扩展目录".encode_utf16().chain(Some(0)).collect();
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| format!("set dialog title: {e}"))?;
        let hwnd = window
            .hwnd()
            .map(|h| HWND(h.0 as *mut _))
            .map_err(|e| format!("get window hwnd: {e}"))?;
        let shown = dialog.Show(Some(hwnd));
        if let Err(e) = shown {
            if e.code().0 as u32 == 0x800704C7 {
                return Ok(None);
            }
            return Err(format!("show folder dialog: {e}"));
        }
        let item: IShellItem = dialog
            .GetResult()
            .map_err(|e| format!("get dialog result: {e}"))?;
        let raw = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("get folder path: {e}"))?;
        if raw.is_null() {
            return Ok(None);
        }
        let len = (0..).take_while(|&i| *raw.0.offset(i) != 0).count();
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(raw.0, len));
        CoTaskMemFree(Some(raw.0 as *const _));
        let _ = guard;
        Ok(Some(path))
    }
}

/// `open_data_dir` command: opens the data directory in the OS file manager.
#[tauri::command]
pub fn open_data_dir(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let dir = state.data_dir();
    std::fs::create_dir_all(dir).map_err(|e| format!("create data dir: {e}"))?;
    open_in_file_manager(dir)
}

fn open_in_file_manager(dir: &Path) -> Result<(), String> {
    let path = dir.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = StdCommand::new("explorer");
        c.arg(&path);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = StdCommand::new("open");
        c.arg(&path);
        c
    };
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = StdCommand::new("xdg-open");
        c.arg(&path);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("open data dir: {e}"))
}

/// `open_external_url` command: opens a whitelisted Whorl GitHub URL in the default browser.
///
/// Uses direct OS process spawning without any shell interpretation.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    validate_external_url(&url)?;
    let mut cmd = external_url_command(&url);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("打开外部浏览器失败：{e}"))
}

fn external_url_command(url: &str) -> StdCommand {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = StdCommand::new("rundll32.exe");
        cmd.arg("url.dll,FileProtocolHandler").arg(url);
        cmd
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = StdCommand::new("open");
        cmd.arg(url);
        cmd
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let mut cmd = StdCommand::new("xdg-open");
        cmd.arg(url);
        cmd
    }
}

/// `host_versions` command.
#[tauri::command]
pub fn host_versions(app: AppHandle) -> HostVersions {
    HostVersions {
        app: app.package_info().version.to_string(),
        tauri: tauri::VERSION.to_string(),
        shell: "tauri",
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        dev: tauri::is_dev(),
    }
}

/// `open_aux_window` command: creates a secondary webview window over `app/ui`.
///
/// Accepts `{}`, `{ route }`, and `{ route, title }`. An empty route opens the
/// default view.
#[tauri::command]
pub async fn open_aux_window<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    route: Option<String>,
    title: Option<String>,
) -> Result<serde_json::Value, String> {
    let info = state.sidecar().status().await;
    let label = state.next_aux_label();
    build_aux_window(
        &app,
        &label,
        &info.base_url,
        route.as_deref(),
        title.as_deref(),
    )
}

/// Opens an auxiliary window off the UI thread.
pub fn create_aux_window<R: Runtime>(
    app: &AppHandle<R>,
    route: Option<&str>,
    title: Option<&str>,
) -> Result<(), String> {
    let label = app.state::<AppState>().next_aux_label();
    let handle = app.clone();
    let route = route.map(str::to_string);
    let title = title.map(str::to_string);
    tauri::async_runtime::spawn(async move {
        let info = handle.state::<AppState>().sidecar().status().await;
        if let Err(e) = build_aux_window(
            &handle,
            &label,
            &info.base_url,
            route.as_deref(),
            title.as_deref(),
        ) {
            tracing::warn!("aux window failed: {e}");
        }
    });
    Ok(())
}

fn build_aux_window<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    base_url: &str,
    route: Option<&str>,
    title: Option<&str>,
) -> Result<serde_json::Value, String> {
    let path = build_ui_entry_path(base_url, route);
    let window_title = title
        .filter(|t| !t.is_empty())
        .map_or_else(|| format!("Whorl 控制窗 {label}"), str::to_string);
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(path.into()))
        .title(window_title)
        .inner_size(640.0, 480.0)
        .min_inner_size(420.0, 320.0);
    let window = with_platform_webview_data_dir(configure_webview_window(builder), app);
    let window = window
        .build()
        .map_err(|e| format!("create aux window: {e}"))?;
    apply_platform_window_chrome(&window);
    Ok(serde_json::json!({
        "label": window.label(),
        "route": normalize_route(route),
    }))
}

/// `window_minimize` command: minimizes the calling window.
#[tauri::command]
pub fn window_minimize(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

/// `window_toggle_maximize` command: toggles maximization and returns the new state.
#[tauri::command]
pub fn window_toggle_maximize(window: tauri::WebviewWindow) -> Result<bool, String> {
    if window.is_maximized().map_err(|e| e.to_string())? {
        window.unmaximize().map_err(|e| e.to_string())?;
    } else {
        window.maximize().map_err(|e| e.to_string())?;
    }
    window.is_maximized().map_err(|e| e.to_string())
}

/// `window_is_maximized` command: reports whether the calling window is maximized.
#[tauri::command]
pub fn window_is_maximized(window: tauri::WebviewWindow) -> Result<bool, String> {
    window.is_maximized().map_err(|e| e.to_string())
}

/// `window_close` command: requests close so the `CloseRequested` policy runs.
#[tauri::command]
pub fn window_close(window: tauri::WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

/// `window_start_dragging` command: starts an OS drag from the custom title bar.
#[tauri::command]
pub fn window_start_dragging(window: tauri::WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

const UPDATE_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);
const UPDATE_DIRECT_RETRY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

fn updater_configured<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.config().plugins.0.get("updater").is_some_and(|v| {
        let pubkey = v.get("pubkey").and_then(|p| p.as_str()).unwrap_or("");
        let endpoints = v
            .get("endpoints")
            .and_then(|e| e.as_array())
            .map_or(0, Vec::len);
        !pubkey.is_empty() && endpoints > 0
    })
}

fn dev_update_status(current: &str) -> UpdateStatus {
    UpdateStatus {
        available: false,
        dev: true,
        current_version: Some(current.to_string()),
        version: None,
        body: Some("当前为开发模式（tauri dev），不提供版本号也不会自动安装更新。".into()),
        reason: Some("dev_mode".into()),
    }
}

/// Formats an error and its `source()` chain without noisy outer wrappers.
///
/// Outer wrappers such as `"error sending request for url (...)"` are dropped when
/// deeper, more specific causes (DNS, connection refused, TLS, timeout, proxy)
/// exist. Duplicate or substring-repeated layers are collapsed. A single-layer
/// error is returned verbatim.
#[must_use]
pub fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut layers: Vec<String> = Vec::new();
    let mut cur = Some(err);
    while let Some(e) = cur {
        let text = e.to_string();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            layers.push(trimmed.to_string());
        }
        cur = e.source();
    }
    if layers.len() <= 1 {
        return layers.into_iter().next().unwrap_or_else(|| err.to_string());
    }
    let specific: Vec<&str> = layers
        .iter()
        .map(String::as_str)
        .filter(|s| !is_wrapper_layer(s))
        .collect();
    let chosen = if specific.is_empty() {
        layers.iter().map(String::as_str).collect::<Vec<_>>()
    } else {
        specific
    };
    let mut out: Vec<&str> = Vec::new();
    for item in chosen {
        if out.iter().any(|kept| kept.contains(item)) {
            continue;
        }
        out.retain(|kept| !item.contains(kept));
        out.push(item);
    }
    out.join(": ")
}

fn is_wrapper_layer(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("error sending request for url")
        || lower == "error sending request"
        || lower.starts_with("error sending request:")
        || lower.starts_with("client error (")
        || lower.starts_with("error trying to connect")
}

/// Parses `scutil --proxy` output into `socks5h://<host>:<port>`.
///
/// Returns `Some` only when neither HTTP nor HTTPS proxy is enabled, `SOCKSEnable`
/// is `1`, `SOCKSProxy` is non-empty, and `SOCKSPort` is in `1..=65535`.
#[must_use]
pub fn parse_macos_scutil_socks_proxy(output: &str) -> Option<String> {
    let mut http_enable = false;
    let mut https_enable = false;
    let mut socks_enable = false;
    let mut socks_host: Option<&str> = None;
    let mut socks_port: Option<u16> = None;

    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "HTTPEnable" => http_enable = value == "1",
            "HTTPSEnable" => https_enable = value == "1",
            "SOCKSEnable" => socks_enable = value == "1",
            "SOCKSProxy" => socks_host = Some(value),
            "SOCKSPort" => socks_port = value.parse::<u16>().ok(),
            _ => {}
        }
    }

    if http_enable || https_enable || !socks_enable {
        return None;
    }
    let host = socks_host.filter(|h| {
        !h.is_empty()
            && !h.contains("://")
            && !h.chars().any(|c| c.is_whitespace() || c.is_control())
    })?;
    let port = socks_port.filter(|p| *p > 0)?;
    Some(format!("socks5h://{host}:{port}"))
}

fn proxy_env_is_set() -> bool {
    const KEYS: [&str; 6] = [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ];
    KEYS.iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

#[cfg(target_os = "macos")]
fn detect_macos_socks_proxy() -> Option<String> {
    let output = StdCommand::new("/usr/sbin/scutil")
        .arg("--proxy")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_macos_scutil_socks_proxy(&String::from_utf8_lossy(&output.stdout))
}

fn build_app_updater<R: Runtime>(
    app: &AppHandle<R>,
    no_proxy: bool,
) -> Result<tauri_plugin_updater::Updater, tauri_plugin_updater::Error> {
    let handle = app.clone();
    let mut builder = app.updater_builder().on_before_exit(move || {
        handle.cleanup_before_exit();
    });
    if no_proxy {
        return builder.no_proxy().build();
    }
    let configured_proxy = app.try_state::<AppState>().and_then(|state| {
        state
            .shell_config()
            .effective_updater_proxy()
            .map(str::to_string)
    });
    if let Some(proxy) = configured_proxy {
        match validate_updater_proxy(&proxy)
            .ok()
            .and_then(|valid| tauri::Url::parse(&valid).ok())
        {
            Some(parsed) => {
                tracing::info!(proxy = %parsed, "updater using configured proxy");
                builder = builder.proxy(parsed);
            }
            None => {
                tracing::warn!(proxy = %proxy, "updater proxy in shell-config is invalid; ignoring");
            }
        }
    } else if !proxy_env_is_set() {
        #[cfg(target_os = "macos")]
        if let Some(socks) = detect_macos_socks_proxy()
            && let Ok(parsed) = tauri::Url::parse(&socks)
        {
            tracing::info!(proxy = %parsed, "updater using macOS system SOCKS proxy");
            builder = builder.proxy(parsed);
        }
    }
    builder.build()
}

async fn check_once(
    updater: &tauri_plugin_updater::Updater,
    timeout: std::time::Duration,
) -> Result<Option<tauri_plugin_updater::Update>, String> {
    match tokio::time::timeout(timeout, updater.check()).await {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(e)) => Err(format_error_chain(&e)),
        Err(_) => Err(format!("request timed out ({}s)", timeout.as_secs())),
    }
}

/// Runs `updater.check()` with a 25s timeout and a 12s direct-connection retry when
/// no explicit `updater_proxy` was configured by the user.
async fn check_for_update<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<Option<tauri_plugin_updater::Update>, String> {
    let has_user_proxy = app
        .try_state::<AppState>()
        .and_then(|s| {
            s.shell_config()
                .effective_updater_proxy()
                .map(str::to_string)
        })
        .is_some();

    let updater = build_app_updater(app, false).map_err(|e| format_error_chain(&e))?;
    match check_once(&updater, UPDATE_CHECK_TIMEOUT).await {
        Ok(found) => Ok(found),
        Err(first_err) if !has_user_proxy => {
            tracing::warn!(error = %first_err, "updater check failed; retrying direct without proxy");
            match build_app_updater(app, true) {
                Ok(direct) => check_once(&direct, UPDATE_DIRECT_RETRY_TIMEOUT).await,
                Err(e) => Err(format_error_chain(&e)),
            }
        }
        Err(first_err) => Err(first_err),
    }
}

/// `check_update` command: checks the updater endpoint, never failing the caller.
#[tauri::command]
pub async fn check_update<R: Runtime>(app: AppHandle<R>) -> UpdateStatus {
    let current = app.package_info().version.to_string();
    if tauri::is_dev() {
        return dev_update_status(&current);
    }
    if !updater_configured(&app) {
        return UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some("updater_not_configured".into()),
        };
    }
    match check_for_update(&app).await {
        Ok(Some(update)) => UpdateStatus {
            available: true,
            dev: false,
            current_version: Some(current),
            version: Some(update.version.clone()),
            body: update.body.clone(),
            reason: None,
        },
        Ok(None) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some("up_to_date".into()),
        },
        Err(reason) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some(format!("check_failed: {reason}")),
        },
    }
}

async fn download_and_install_inner<R: Runtime>(
    app: &AppHandle<R>,
    update: tauri_plugin_updater::Update,
) -> Result<(), String> {
    let version = update.version.clone();
    let _ = app.emit(
        "whorl://update-progress",
        serde_json::json!({ "phase": "downloading", "version": version, "downloaded": 0 }),
    );
    let emit_handle = app.clone();
    let last_emit = std::sync::Mutex::new((
        0u64,
        std::time::Instant::now() - std::time::Duration::from_secs(1),
    ));
    let mut downloaded = 0usize;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk;
                let mut guard = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                if guard.1.elapsed() >= std::time::Duration::from_millis(150) || total.is_some_and(|t| downloaded as u64 >= t) {
                    guard.0 = downloaded as u64;
                    guard.1 = std::time::Instant::now();
                    let _ = emit_handle.emit(
                        "whorl://update-progress",
                        serde_json::json!({ "phase": "downloading", "version": version, "downloaded": downloaded, "total": total }),
                    );
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("下载更新包失败: {e}"))?;

    // Windows 的 install_inner 启动 NSIS 后直接 std::process::exit(0)，不触发 RunEvent::Exit；
    // 因此在安装前显式停掉 sidecar 后端（whorl.exe），避免覆盖安装时文件被占用或残留孤儿后端。
    let _ = app.emit(
        "whorl://update-progress",
        serde_json::json!({ "phase": "installing", "version": version }),
    );
    if let Some(state) = app.try_state::<AppState>() {
        state.set_quitting();
        state.sidecar().shutdown(ShutdownPolicy::Stop).await;
    }
    update
        .install(&bytes)
        .map_err(|e| format!("安装更新包失败: {e}"))?;

    #[cfg(not(windows))]
    app.restart();
    #[allow(unreachable_code)]
    Ok(())
}

/// `install_update` command: downloads, installs and restarts into the new version.
#[tauri::command]
pub async fn install_update<R: Runtime>(app: AppHandle<R>) -> UpdateStatus {
    let current = app.package_info().version.to_string();
    if tauri::is_dev() {
        return dev_update_status(&current);
    }
    if !updater_configured(&app) {
        return UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some("updater_not_configured".into()),
        };
    }
    match check_for_update(&app).await {
        Ok(None) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some("up_to_date".into()),
        },
        Ok(Some(update)) => {
            let ver = update.version.clone();
            let body = update.body.clone();
            match download_and_install_inner(&app, update).await {
                Ok(()) => UpdateStatus {
                    available: false,
                    dev: false,
                    current_version: Some(current),
                    version: Some(ver),
                    body,
                    reason: Some("restarting".into()),
                },
                Err(e) => UpdateStatus {
                    available: true,
                    dev: false,
                    current_version: Some(current),
                    version: Some(ver),
                    body: Some(e.clone()),
                    reason: Some(e),
                },
            }
        }
        Err(reason) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: Some(reason.clone()),
            reason: Some(format!("check_failed: {reason}")),
        },
    }
}

/// Spawns background update check on launch when `auto_update` is enabled.
///
/// Only notifies the UI via `whorl://update-available`; never downloads, installs,
/// or restarts automatically. Never runs in development mode (`tauri dev`).
pub fn spawn_auto_update_if_enabled<R: Runtime>(app: &AppHandle<R>) {
    if tauri::is_dev() {
        return;
    }
    let enabled = app
        .try_state::<AppState>()
        .map(|s| s.shell_config().auto_update)
        .unwrap_or(false);
    if !enabled || !updater_configured(app) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let current = handle.package_info().version.to_string();
        match check_for_update(&handle).await {
            Ok(Some(update)) => {
                let version = update.version.clone();
                tracing::info!(version = %version, "auto update: new version found, notifying UI");
                let _ = handle.emit(
                    "whorl://update-available",
                    serde_json::json!({
                        "version": update.version,
                        "body": update.body,
                        "currentVersion": current,
                    }),
                );
            }
            Ok(None) => tracing::info!("auto update: already up to date"),
            Err(reason) => {
                tracing::warn!(error = %reason, "auto update: check failed");
                let _ = handle.emit(
                    "whorl://update-progress",
                    serde_json::json!({ "phase": "error", "message": reason }),
                );
            }
        }
    });
}

/// Marks a real quit, allows windows to close, and exits the process.
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    state.set_quitting();
    // Aux windows are children of the shell; close them so Destroyed handlers do not
    // treat the main window exit as a minimize-to-tray request.
    for (label, window) in app.webview_windows() {
        if label != "main" {
            let _ = window.destroy();
        }
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.destroy();
    }
    app.exit(0);
}

/// Runs the sidecar exit policy synchronously during `RunEvent::ExitRequested`.
pub fn shutdown_sidecar_on_exit<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let policy = if state.shell_config().stop_backend_on_exit {
        ShutdownPolicy::Stop
    } else {
        ShutdownPolicy::KeepRunning
    };
    let sidecar = state.sidecar();
    tauri::async_runtime::block_on(async move {
        sidecar.shutdown(policy).await;
    });
}

/// Persists a full shell config (used by tests and future settings).
pub fn save_config(state: &AppState, cfg: &ShellConfig) -> std::io::Result<()> {
    state.save_shell_config(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_normalization_accepts_all_common_shapes() {
        assert_eq!(normalize_route(Some("sync")), "#/sync");
        assert_eq!(normalize_route(Some("/sync")), "#/sync");
        assert_eq!(normalize_route(Some("#sync")), "#/sync");
        assert_eq!(normalize_route(Some("#/sync")), "#/sync");
        assert_eq!(normalize_route(Some("  #/sync?env=1  ")), "#/sync?env=1");
    }

    #[test]
    fn route_normalization_empty_forms_yield_empty() {
        assert_eq!(normalize_route(None), "");
        assert_eq!(normalize_route(Some("")), "");
        assert_eq!(normalize_route(Some("   ")), "");
        assert_eq!(normalize_route(Some("#")), "");
        assert_eq!(normalize_route(Some("/")), "");
        assert_eq!(normalize_route(Some("#/")), "");
    }

    #[test]
    fn route_normalization_does_not_double_prefix() {
        assert_eq!(normalize_route(Some("##//windows")), "#/windows");
        assert_eq!(normalize_route(Some("windows/abc")), "#/windows/abc");
    }

    #[test]
    fn ui_entry_path_encodes_query_and_appends_route() {
        let path = build_ui_entry_path("http://127.0.0.1:52800/", Some("sync"));
        assert_eq!(
            path,
            "index.html?mock=0&base=http%3A%2F%2F127.0.0.1%3A52800#/sync"
        );
        assert!(!path.contains("key="));
    }

    #[test]
    fn ui_entry_path_without_route_has_no_hash() {
        let path = build_ui_entry_path("http://127.0.0.1:1", None);
        assert!(!path.contains('#'));
        assert_eq!(path, "index.html?mock=0&base=http%3A%2F%2F127.0.0.1%3A1");
    }

    #[test]
    fn validate_updater_proxy_accepts_supported_schemes_and_trims() {
        for raw in [
            "http://127.0.0.1:7890",
            "https://proxy.example.com:8443",
            "socks5://127.0.0.1:1080",
            "socks5h://127.0.0.1:1080",
            "socks5://user:pass@proxy.example.com:1080",
        ] {
            assert_eq!(validate_updater_proxy(raw), Ok(raw.to_string()));
        }
        assert_eq!(
            validate_updater_proxy("  http://127.0.0.1:7890  "),
            Ok("http://127.0.0.1:7890".to_string())
        );
    }

    #[test]
    fn validate_updater_proxy_rejects_invalid_inputs() {
        for raw in [
            "",
            "   \t\n ",
            "ftp://127.0.0.1:21",
            "file:///tmp/proxy.sock",
            "javascript:alert(1)",
            "not-a-url",
            "http://",
            "http:///path-only",
            "http://:8080",
            "http://user:pass@:8080",
            "socks5://",
            "http://127.0.0.1:7890 extra",
            "http://\n127.0.0.1:7890",
        ] {
            let err = validate_updater_proxy(raw).expect_err(raw);
            assert!(!err.is_empty(), "expected Chinese message for {raw:?}");
        }
    }

    #[test]
    fn validate_external_url_allows_only_whorl_github_https() {
        assert_eq!(
            validate_external_url("https://github.com/ELSTHub/whorl/releases/latest"),
            Ok(())
        );
        assert_eq!(
            validate_external_url("https://github.com/ELSTHub/whorl/releases/tag/v0.1.1"),
            Ok(())
        );
        for bad in [
            "",
            "https://github.com/ELSTHub/whorl",
            "https://github.com/ELSTHub/other/releases",
            "https://github.com/elsthub/whorl/releases/latest",
            "https://github.com.evil.example/ELSTHub/whorl/releases",
            "https://evil.example/?u=https://github.com/ELSTHub/whorl/",
            "http://github.com/ELSTHub/whorl/releases/latest",
            "file://github.com/ELSTHub/whorl/",
            "javascript:alert(1)",
            " https://github.com/ELSTHub/whorl/releases/latest",
            "https://github.com/ELSTHub/whorl/releases/latest\n",
            "https://github.com/ELSTHub/whorl/\t?a=b c",
            "https://github.com/ELSTHub/whorl/\u{7}path",
        ] {
            assert!(
                validate_external_url(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn format_error_chain_unwraps_to_specific_root_cause() {
        use std::fmt;
        #[derive(Debug)]
        struct Layer {
            msg: String,
            source: Option<Box<Layer>>,
        }
        impl fmt::Display for Layer {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.msg)
            }
        }
        impl std::error::Error for Layer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.source
                    .as_deref()
                    .map(|s| s as &(dyn std::error::Error + 'static))
            }
        }

        let single = Layer {
            msg: "connection refused".into(),
            source: None,
        };
        assert_eq!(format_error_chain(&single), "connection refused");

        let chained = Layer {
            msg: "error sending request for url (https://github.com/ELSTHub/whorl/releases/latest/download/latest.json)".into(),
            source: Some(Box::new(Layer {
                msg: "client error (Connect)".into(),
                source: Some(Box::new(Layer {
                    msg: "tcp connect error: Connection refused (os error 111)".into(),
                    source: Some(Box::new(Layer {
                        msg: "Connection refused (os error 111)".into(),
                        source: None,
                    })),
                })),
            })),
        };
        assert_eq!(
            format_error_chain(&chained),
            "tcp connect error: Connection refused (os error 111)"
        );

        let dns = Layer {
            msg: "error sending request for url (https://example.com)".into(),
            source: Some(Box::new(Layer {
                msg: "dns error: failed to lookup address information".into(),
                source: None,
            })),
        };
        assert_eq!(
            format_error_chain(&dns),
            "dns error: failed to lookup address information"
        );
    }

    #[test]
    fn parse_macos_scutil_socks_proxy_cases() {
        let socks_only =
            "<dictionary> {\n  SOCKSEnable : 1\n  SOCKSPort : 7890\n  SOCKSProxy : 127.0.0.1\n}\n";
        assert_eq!(
            parse_macos_scutil_socks_proxy(socks_only),
            Some("socks5h://127.0.0.1:7890".to_string())
        );

        let http_also_on = "HTTPEnable : 1\nHTTPSEnable : 1\nSOCKSEnable : 1\nSOCKSProxy : 127.0.0.1\nSOCKSPort : 7890\n";
        assert_eq!(parse_macos_scutil_socks_proxy(http_also_on), None);

        let http_only_on =
            "HTTPEnable : 1\nSOCKSEnable : 1\nSOCKSProxy : 127.0.0.1\nSOCKSPort : 7890\n";
        assert_eq!(parse_macos_scutil_socks_proxy(http_only_on), None);

        for bad in [
            "SOCKSEnable : 0\nSOCKSProxy : 127.0.0.1\nSOCKSPort : 7890",
            "SOCKSEnable : 1\nSOCKSProxy : \nSOCKSPort : 7890",
            "SOCKSEnable : 1\nSOCKSProxy : 127.0.0.1\nSOCKSPort : 0",
            "SOCKSEnable : 1\nSOCKSProxy : 127.0.0.1\nSOCKSPort : 99999",
            "SOCKSEnable : 1\nSOCKSProxy : 127.0.0.1",
            "SOCKSEnable : 1\nSOCKSPort : 7890",
            "",
        ] {
            assert_eq!(parse_macos_scutil_socks_proxy(bad), None, "input: {bad:?}");
        }
    }

    #[test]
    fn set_ui_config_patch_distinguishes_missing_null_and_string() {
        let omitted: SetUiConfig = serde_json::from_str(r#"{"autoUpdate": true}"#).unwrap();
        assert_eq!(omitted.auto_update, Some(true));
        assert_eq!(omitted.updater_proxy, None);

        let cleared: SetUiConfig = serde_json::from_str(r#"{"updaterProxy": null}"#).unwrap();
        assert_eq!(cleared.updater_proxy, Some(serde_json::Value::Null));

        let set: SetUiConfig = serde_json::from_str(r#"{"updaterProxy":"http://127.0.0.1:7890"}"#)
            .expect("parse patch");
        assert_eq!(
            set.updater_proxy,
            Some(serde_json::Value::String("http://127.0.0.1:7890".into()))
        );
    }

    #[test]
    fn validate_local_api_port_enforces_privileged_port_boundary() {
        for bad in [0, 80, 1023] {
            let err = validate_local_api_port(bad).expect_err("must reject");
            assert!(err.contains("1024"), "expected range hint in {err}");
        }
        for ok in [1024, 52_800, 65535] {
            assert_eq!(validate_local_api_port(ok), Ok(ok));
        }
    }

    #[test]
    fn set_ui_config_patch_parses_local_api_fields() {
        let omitted: SetUiConfig = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(omitted.local_api_enabled, None);
        assert_eq!(omitted.local_api_port, None);

        let patch: SetUiConfig =
            serde_json::from_str(r#"{"localApiEnabled": true, "localApiPort": 52800}"#).unwrap();
        assert_eq!(patch.local_api_enabled, Some(true));
        assert_eq!(patch.local_api_port, Some(52_800));
    }

    #[test]
    fn ui_config_exposes_local_api_fields_in_camel_case() {
        let cfg = crate::config::ShellConfig {
            local_api_enabled: true,
            local_api_port: 53_100,
            ..crate::config::ShellConfig::default()
        };
        let value = serde_json::to_value(ui_config_from(&cfg)).expect("serialize");
        assert_eq!(value["localApiEnabled"], serde_json::json!(true));
        assert_eq!(value["localApiPort"], serde_json::json!(53_100));
    }
}
