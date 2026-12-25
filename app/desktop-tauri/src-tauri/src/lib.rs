//! Whorl desktop shell: a thin Tauri v2 host.
//!
//! The shell owns only five host capabilities: sidecar lifecycle, native tray,
//! shell preference persistence, IPC commands aligned with `app/ui/assets/host.js`,
//! and the updater check. All business logic stays in `whorl serve`.

pub mod commands;
pub mod config;
pub mod sidecar;
pub mod state;
pub mod tray;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Manager, RunEvent, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::commands::build_ui_entry_path;
use crate::config::config_path;
use crate::sidecar::{Sidecar, dev_core_rs_dir, resolve_binary, resolve_data_dir};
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
    let repo_root = exe_dir.ancestors().find(|anc| {
        anc.join("start.sh").is_file()
            && anc.join("app").join("core-rs").join("Cargo.toml").is_file()
    });
    let env = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
    };
    resolve_data_dir(
        env("WHORL_HOME").as_deref(),
        &exe_dir,
        repo_root,
        env("LOCALAPPDATA").as_deref(),
        env("HOME").or_else(|| env("USERPROFILE")).as_deref(),
        env("XDG_DATA_HOME").as_deref(),
        std::env::consts::OS,
    )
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

fn spawn_main_window<R: Runtime>(app: &AppHandle<R>, entry: &str) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App(entry.into()))
        .title("Whorl")
        .decorations(false)
        .resizable(true)
        .inner_size(1280.0, 820.0)
        .min_inner_size(1024.0, 640.0)
        .background_color(BACKGROUND)
        .build()?;
    let _ = window.set_focus();
    Ok(())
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
            let config_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| locate_data_dir().join("shell-config"));
            let config_file = config_path(&config_dir);
            let prefs = config::load_from(&config_file);
            let port = prefs.effective_port();
            let data_dir = locate_data_dir();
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
