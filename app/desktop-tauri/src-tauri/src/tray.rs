//! Native system tray for the Whorl desktop shell.
//!
//! Menu: show main window, open a secondary control window, toggle minimize to
//! tray, restart the core service, quit Whorl. A left click restores the main window.

use std::sync::Mutex;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands;
use crate::state::AppState;

/// Tray menu item identifiers.
pub const MENU_SHOW_MAIN: &str = "tray-show-main";
pub const MENU_NEW_CONTROL: &str = "tray-new-control";
pub const MENU_MINIMIZE_TO_TRAY: &str = "tray-minimize-to-tray";
pub const MENU_RESTART_SERVICE: &str = "tray-restart-service";
pub const MENU_QUIT: &str = "tray-quit";
/// Stable tray icon id.
pub const TRAY_ID: &str = "whorl-tray";

/// Handles to tray menu items that need runtime state sync.
pub struct TrayItems<R: Runtime> {
    minimize_to_tray: Mutex<Option<CheckMenuItem<R>>>,
}

fn tray_tooltip(is_dev: bool) -> &'static str {
    if is_dev {
        "Whorl (开发模式)"
    } else {
        "Whorl"
    }
}

/// Installs the tray icon and its handlers.
///
/// # Errors
/// Returns a Tauri error when menu or tray construction fails.
pub fn install<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, MENU_SHOW_MAIN, "显示主窗口", true, None::<&str>)?;
    let new_control = MenuItem::with_id(app, MENU_NEW_CONTROL, "新建控制窗", true, None::<&str>)?;
    let minimize = CheckMenuItem::with_id(
        app,
        MENU_MINIMIZE_TO_TRAY,
        "最小化到托盘",
        true,
        current_minimize_to_tray(app),
        None::<&str>,
    )?;
    let restart = MenuItem::with_id(
        app,
        MENU_RESTART_SERVICE,
        "重启核心服务",
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "退出 Whorl", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &new_control,
            &minimize,
            &sep1,
            &restart,
            &sep2,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(tray_tooltip(tauri::is_dev()))
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW_MAIN => {
                show_main_window(app);
            }
            MENU_NEW_CONTROL => {
                if let Err(e) = commands::create_aux_window(app, Some("#/sync"), None) {
                    tracing::warn!("tray: open control window failed: {e}");
                }
            }
            MENU_MINIMIZE_TO_TRAY => {
                toggle_minimize_to_tray(app);
            }
            MENU_RESTART_SERVICE => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let sidecar = handle.state::<AppState>().sidecar();
                    match sidecar.restart().await {
                        Ok(info) => {
                            tracing::info!(running = info.running, "tray: backend restarted")
                        }
                        Err(e) => tracing::warn!("tray: backend restart failed: {e}"),
                    }
                });
            }
            MENU_QUIT => {
                commands::request_quit(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    app.manage(TrayItems {
        minimize_to_tray: Mutex::new(Some(minimize)),
    });
    Ok(())
}

/// Syncs the tray check item with the persisted preference.
pub fn sync_minimize_check<R: Runtime>(app: &AppHandle<R>, enabled: bool) {
    if let Some(items) = app.try_state::<TrayItems<R>>()
        && let Ok(guard) = items.minimize_to_tray.lock()
        && let Some(check) = guard.as_ref()
    {
        let _ = check.set_checked(enabled);
    }
}

/// Shows, unminimizes, and focuses the main window.
pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn current_minimize_to_tray<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<AppState>()
        .map(|s| s.shell_config().minimize_to_tray)
        .unwrap_or(true)
}

fn toggle_minimize_to_tray<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let mut config = state.shell_config();
    config.minimize_to_tray = !config.minimize_to_tray;
    if let Err(e) = state.save_shell_config(&config) {
        tracing::warn!("tray: save shell config failed: {e}");
    }
    sync_minimize_check(app, config.minimize_to_tray);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_distinguishes_dev_mode() {
        assert_eq!(tray_tooltip(true), "Whorl (开发模式)");
        assert_eq!(tray_tooltip(false), "Whorl");
    }
}
