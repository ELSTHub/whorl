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

use crate::BACKGROUND;
use crate::config::ShellConfig;
use crate::sidecar::ShutdownPolicy;
use crate::state::AppState;
use crate::tray;

/// Payload returned by `ui_config`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiConfig {
    pub minimize_to_tray: bool,
    pub auto_update: bool,
    pub shell: &'static str,
    pub port: u16,
}

/// Payload accepted by `set_ui_config`, under the IPC key `patch`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SetUiConfig {
    pub minimize_to_tray: Option<bool>,
    pub auto_update: Option<bool>,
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
        port: cfg.effective_port(),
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
    if changed {
        state
            .save_shell_config(&cfg)
            .map_err(|e| format!("save shell config: {e}"))?;
    }
    Ok(ui_config_from(&cfg))
}

/// `backend_info` command.
#[tauri::command]
pub async fn backend_info(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let info = state.sidecar().status().await;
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
    let cfg = state.shell_config();
    let info = state.sidecar().status().await;
    let label = state.next_aux_label();
    build_aux_window(
        &app,
        &label,
        &info.base_url,
        cfg.port,
        route.as_deref(),
        title.as_deref(),
    )
}

/// Opens an auxiliary window off the UI thread.
pub fn create_aux_window<R: Runtime>(
    app: &AppHandle<R>,
    route: Option<&str>,
    port: u16,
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
            port,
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
    port: u16,
    route: Option<&str>,
    title: Option<&str>,
) -> Result<serde_json::Value, String> {
    let path = build_ui_entry_path(base_url, route);
    let window_title = title
        .filter(|t| !t.is_empty())
        .map_or_else(|| format!("Whorl 控制窗 {label} :{port}"), str::to_string);
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(path.into()))
        .title(window_title)
        .decorations(false)
        .resizable(true)
        .inner_size(640.0, 480.0)
        .min_inner_size(420.0, 320.0)
        .background_color(BACKGROUND)
        .build()
        .map_err(|e| format!("create aux window: {e}"))?;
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

fn build_app_updater<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<tauri_plugin_updater::Updater, tauri_plugin_updater::Error> {
    let handle = app.clone();
    app.updater_builder()
        .on_before_exit(move || {
            handle.cleanup_before_exit();
        })
        .build()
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
    let updater = match build_app_updater(&app) {
        Ok(u) => u,
        Err(_) => {
            return UpdateStatus {
                available: false,
                dev: false,
                current_version: Some(current),
                version: None,
                body: None,
                reason: Some("updater_not_configured".into()),
            };
        }
    };
    match updater.check().await {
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
        Err(e) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: None,
            reason: Some(format!("check_failed: {e}")),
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
    let updater = match build_app_updater(&app) {
        Ok(u) => u,
        Err(e) => {
            return UpdateStatus {
                available: false,
                dev: false,
                current_version: Some(current),
                version: None,
                body: None,
                reason: Some(format!("check_failed: {e}")),
            };
        }
    };
    match updater.check().await {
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
        Err(e) => UpdateStatus {
            available: false,
            dev: false,
            current_version: Some(current),
            version: None,
            body: Some(e.to_string()),
            reason: Some(format!("check_failed: {e}")),
        },
    }
}

/// Spawns background auto-update check on launch when enabled in `shell-config.json`.
///
/// Never runs in development mode (`tauri::is_dev()` is true for `tauri dev`).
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
        let updater = match build_app_updater(&handle) {
            Ok(u) => u,
            Err(e) => {
                tracing::warn!(error = %e, "auto update: build updater failed");
                return;
            }
        };
        match updater.check().await {
            Ok(Some(update)) => {
                let version = update.version.clone();
                tracing::info!(version = %version, "auto update: new version found, downloading");
                let _ = handle.emit(
                    "whorl://update-progress",
                    serde_json::json!({ "phase": "auto-started", "version": version }),
                );
                if let Err(e) = download_and_install_inner(&handle, update).await {
                    tracing::warn!(error = %e, "auto update failed");
                    let _ = handle.emit(
                        "whorl://update-progress",
                        serde_json::json!({ "phase": "error", "version": version, "message": e }),
                    );
                }
            }
            Ok(None) => tracing::info!("auto update: already up to date"),
            Err(e) => {
                tracing::warn!(error = %e, "auto update: check failed");
                let _ = handle.emit(
                    "whorl://update-progress",
                    serde_json::json!({ "phase": "error", "message": e.to_string() }),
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
}
