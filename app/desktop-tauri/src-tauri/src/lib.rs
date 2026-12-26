//! Whorl desktop shell: a thin Tauri v2 host.
//!
//! The shell owns only five host capabilities: sidecar lifecycle, native tray,
//! shell preference persistence, IPC commands aligned with `app/ui/assets/host.js`,
//! and the updater check. All business logic stays in `whorl serve`.

pub mod commands;
pub mod config;
pub mod migration;
pub mod sidecar;
pub mod state;
pub mod tray;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::{AppHandle, Manager, RunEvent, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::commands::build_ui_entry_path;
use crate::config::config_path;
use crate::sidecar::{Sidecar, dev_core_rs_dir, dir_is_writable, resolve_binary};
use crate::state::AppState;

const MAIN_WINDOW_LABEL: &str = "main";
const TARGET_TRIPLE: &str = env!("WHORL_TARGET_TRIPLE");
pub(crate) const BACKGROUND: tauri::window::Color = tauri::window::Color(248, 249, 255, 255);

/// Resolves the sidecar binary from the environment and executable location.
#[must_use]
pub fn locate_sidecar_binary() -> Option<PathBuf> {
    let env_bin = std::env::var_os("WHORL_BIN").map(PathBuf::from);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let dev_dir = dev_core_rs_dir(&exe_dir);
    resolve_binary(
        env_bin.as_deref(),
        &exe_dir,
        TARGET_TRIPLE,
        std::env::consts::OS,
        dev_dir.as_deref(),
        |p| p.is_file(),
    )
}

/// Resolves the backend data directory using `WHORL_HOME` or standard locations.
#[must_use]
pub fn locate_data_dir() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe
        .as_deref()
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    let whorl_home = std::env::var_os("WHORL_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    locate_data_dir_with_probe(&exe_dir, whorl_home.as_deref(), || {
        dir_is_writable(&exe_dir)
    })
}

/// Resolves the data directory, touching the disk writability probe only when Windows install-dir
/// fallback is actually reachable (no `WHORL_HOME`, no `whorl.portable`, no dev `repo_root`).
fn locate_data_dir_with_probe<F: FnOnce() -> bool>(
    exe_dir: &Path,
    whorl_home: Option<&Path>,
    probe_writable: F,
) -> PathBuf {
    let repo_root = exe_dir.ancestors().find(|anc| {
        anc.join("start.sh").is_file()
            && anc.join("app").join("core-rs").join("Cargo.toml").is_file()
    });
    let env = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
    };
    let needs_probe = std::env::consts::OS == "windows"
        && whorl_home.is_none()
        && !exe_dir.join("whorl.portable").is_file()
        && repo_root.is_none();
    let exe_dir_writable = needs_probe && probe_writable();
    sidecar::resolve_data_dir_with_writable(
        whorl_home,
        exe_dir,
        repo_root,
        env("LOCALAPPDATA").as_deref(),
        env("HOME").or_else(|| env("USERPROFILE")).as_deref(),
        env("XDG_DATA_HOME").as_deref(),
        std::env::consts::OS,
        exe_dir_writable,
    )
}

fn configure_webview_window<R: Runtime>(
    builder: WebviewWindowBuilder<'_, R, tauri::AppHandle<R>>,
) -> WebviewWindowBuilder<'_, R, tauri::AppHandle<R>> {
    let builder = builder.resizable(true).background_color(BACKGROUND);
    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(16.0, 24.0));
    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);
    builder
}

#[cfg(target_os = "windows")]
pub(crate) fn apply_windows_rounded_corners<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    if let Ok(hwnd) = window.hwnd() {
        let pref = DWMWCP_ROUND as u32;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd.0 as _,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&pref as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

pub(crate) fn apply_platform_window_chrome<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    #[cfg(windows)]
    apply_windows_rounded_corners(window);
    #[cfg(not(windows))]
    let _ = window;
}

/// Sets the WebView2 data directory under `<data_dir>/webview` on Windows.
pub(crate) fn with_platform_webview_data_dir<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
    app: &M,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(windows)]
    {
        let data_dir = app.state::<AppState>().data_dir().join("webview");
        builder.data_directory(data_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        builder
    }
}

fn spawn_main_window<R: Runtime>(app: &AppHandle<R>, entry: &str) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App(entry.into()))
        .title("Whorl")
        .inner_size(1280.0, 820.0)
        .min_inner_size(1024.0, 640.0);
    let builder = with_platform_webview_data_dir(configure_webview_window(builder), app);
    let window = builder.build()?;
    apply_platform_window_chrome(&window);
    let _ = window.set_focus();
    Ok(())
}

/// Applies the main-window close policy: minimize to tray or exit.
///
/// Returns `true` when the close request was intercepted.
#[must_use]
pub fn handle_close_request<R: Runtime>(
    window: &tauri::Window<R>,
    api: &tauri::CloseRequestApi,
) -> bool {
    if window.label() != MAIN_WINDOW_LABEL {
        return false;
    }
    let state = window.try_state::<AppState>();
    let Some(state) = state else {
        return false;
    };
    if state.is_quitting() {
        return false;
    }
    if state.shell_config().minimize_to_tray {
        api.prevent_close();
        let _ = window.hide();
        return true;
    }
    state.set_quitting();
    let app = window.app_handle();
    for (label, aux) in app.webview_windows() {
        if label != MAIN_WINDOW_LABEL {
            let _ = aux.destroy();
        }
    }
    false
}

/// Starts the sidecar in the background, then opens the main window on the UI thread.
fn start_backend_and_open_main<R: Runtime>(app: AppHandle<R>, sidecar: Arc<Sidecar>) {
    tauri::async_runtime::spawn(async move {
        let base_url = match sidecar.start().await {
            Ok(info) => info.base_url,
            Err(e) => {
                tracing::warn!("sidecar start failed: {e}");
                sidecar.base_url().to_string()
            }
        };
        let entry = build_ui_entry_path(&base_url, None);
        let window_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Err(e) = spawn_main_window(&window_handle, &entry) {
                tracing::error!("main window failed: {e}");
            }
        });
    });
}

/// One-shot upgrade migration into `<install>\data` on Windows install-dir setups.
///
/// Runs before `config::load_from` and `Sidecar` construction so `shell-config.json`
/// and `main-store.json` are read from their new locations. Skips `WHORL_HOME`,
/// dev repos (`tauri dev`), and fallback `%LOCALAPPDATA%\Whorl` targets.
#[cfg(windows)]
fn run_windows_legacy_migration<R: Runtime>(
    app: &tauri::App<R>,
    data_dir: &Path,
    config_dir: &Path,
) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let is_dev_repo = exe_dir.ancestors().any(|anc| {
        anc.join("start.sh").is_file()
            && anc.join("app").join("core-rs").join("Cargo.toml").is_file()
    });
    let whorl_home = std::env::var_os("WHORL_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    if !migration::should_run_windows_install_migration(
        std::env::consts::OS,
        whorl_home.as_deref(),
        &exe_dir,
        is_dev_repo,
        data_dir,
    ) {
        return;
    }

    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    let legacy_config_dir = app.path().app_config_dir().ok();
    let legacy_webview_dir = local_app_data
        .as_ref()
        .map(|p| p.join("io.whorl.desktop").join("EBWebView"));
    let report = match local_app_data.as_ref().map(|p| p.join("Whorl")) {
        Some(legacy_data_dir) => migration::migrate_legacy_data(
            &legacy_data_dir,
            legacy_config_dir.as_deref(),
            legacy_webview_dir.as_deref(),
            data_dir,
            config_dir,
        ),
        None => {
            let mut report = migration::MigrationReport::default();
            report
                .warnings
                .push("LOCALAPPDATA is unset; skipped legacy data dir lookup".to_string());
            report
        }
    };

    if report.migrated || report.config_migrated {
        tracing::info!(
            entries = report.entries.len(),
            config_migrated = report.config_migrated,
            freed_bytes = report.freed_bytes,
            target = %data_dir.display(),
            "windows legacy data migration completed"
        );
    }
    for warning in &report.warnings {
        tracing::warn!(warning = %warning, "windows legacy migration warning");
    }
}

/// Builds and runs the Tauri application.
///
/// # Errors
/// Propagates application construction errors from Tauri.
pub fn run() -> tauri::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::ui_config,
            commands::set_ui_config,
            commands::backend_info,
            commands::backend_restart,
            commands::open_data_dir,
            commands::host_versions,
            commands::open_aux_window,
            commands::check_update,
            commands::install_update,
            commands::open_external_url,
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_is_maximized,
            commands::window_close,
            commands::window_start_dragging,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = locate_data_dir();
            #[cfg(windows)]
            let config_dir = data_dir.join("shell-config");
            #[cfg(not(windows))]
            let config_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| data_dir.join("shell-config"));
            #[cfg(windows)]
            run_windows_legacy_migration(app, &data_dir, &config_dir);
            let config_file = config_path(&config_dir);
            let prefs = config::load_from(&config_file);
            let port = prefs.effective_port();
            let binary = locate_sidecar_binary();
            if let Some(bin) = binary.as_deref() {
                tracing::info!(path = %bin.display(), "sidecar binary resolved");
            } else {
                tracing::warn!("sidecar binary not found; backend will stay down");
            }
            let sidecar = Arc::new(Sidecar::new(port, binary, Some(data_dir.clone())));
            let state = AppState::new(config_file, Arc::clone(&sidecar), data_dir);
            app.manage(state);
            if let Err(e) = tray::install(&handle) {
                tracing::warn!("tray install failed: {e}");
            }
            start_backend_and_open_main(handle.clone(), sidecar);
            commands::spawn_auto_update_if_enabled(&handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = handle_close_request(window, api);
            }
        })
        .build(tauri::generate_context!())?
        .run(|app, event| match event {
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                commands::shutdown_sidecar_on_exit(app);
            }
            _ => {}
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_data_dir_probes_disk_only_for_windows_install_fallback() {
        use std::cell::Cell;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let base = std::env::temp_dir().join(format!(
            "whorl-locate-probe-test-{}-{stamp}",
            std::process::id()
        ));
        let isolated = base.join("isolated");
        std::fs::create_dir_all(&isolated).expect("create isolated dir");

        let calls = Cell::new(0);
        let probe = || {
            calls.set(calls.get() + 1);
            true
        };

        // Dev repo layout suppresses probing and data creation.
        let repo = base.join("repo");
        let dev_exe = repo.join("target").join("debug");
        std::fs::create_dir_all(repo.join("app").join("core-rs")).expect("create repo dirs");
        std::fs::create_dir_all(&dev_exe).expect("create dev exe dir");
        std::fs::write(repo.join("start.sh"), b"#!/bin/sh\n").expect("write start.sh");
        std::fs::write(
            repo.join("app").join("core-rs").join("Cargo.toml"),
            b"[package]\n",
        )
        .expect("write Cargo.toml");
        let env_home =
            locate_data_dir_with_probe(&isolated, Some(Path::new("D:/whorl-home")), probe);
        assert_eq!(env_home, PathBuf::from("D:/whorl-home"));
        assert_eq!(calls.get(), 0, "WHORL_HOME must not run writability probe");

        let dev = locate_data_dir_with_probe(&dev_exe, None, probe);
        assert_eq!(dev, repo.join("data"));
        assert_eq!(calls.get(), 0, "dev repo must not run writability probe");
        assert!(!dev_exe.join("data").exists());

        // Portable marker suppresses probing (uses exe_dir/data via portable branch).
        std::fs::write(isolated.join("whorl.portable"), b"").expect("write portable marker");
        let portable = locate_data_dir_with_probe(&isolated, None, probe);
        assert_eq!(portable, isolated.join("data"));
        assert_eq!(
            calls.get(),
            0,
            "portable install must not run writability probe"
        );

        // Plain install dir triggers the probe once on Windows only.
        std::fs::remove_file(isolated.join("whorl.portable")).expect("remove portable marker");
        let _ = locate_data_dir_with_probe(&isolated, None, probe);
        assert_eq!(
            calls.get(),
            usize::from(cfg!(windows)),
            "install fallback probes exactly once on Windows"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn default_window_icon_is_high_resolution() {
        let ctx: tauri::Context<tauri::Wry> = tauri::generate_context!();
        let icon = ctx
            .default_window_icon()
            .expect("default window icon must be embedded");
        assert!(
            icon.width() >= 256 && icon.height() >= 256,
            "default_window_icon should be >= 256x256 HD, got {}x{}",
            icon.width(),
            icon.height()
        );
    }
}
