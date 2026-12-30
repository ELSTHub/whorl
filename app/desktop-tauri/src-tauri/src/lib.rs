//! Whorl unified executable: Tauri v2 desktop host + embedded backend/CLI.
//!
//! Default mode is desktop: the shell starts its own image in CLI mode
//! (`Whorl CLI serve --ipc <endpoint>`) as the backend process. Passing `CLI` as
//! the first argument (`Whorl CLI list`, `Whorl CLI serve ...`) runs the backend
//! CLI directly instead of opening the window. All business logic stays in
//! `whorl-cli` / `whorl serve`; this module only adds the host capabilities:
//! native tray, shell preference persistence, IPC commands aligned with
//! `app/ui/src/lib/host.ts`, and the updater check.

mod backend_proxy;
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
use crate::sidecar::Sidecar;
use crate::state::AppState;

const MAIN_WINDOW_LABEL: &str = "main";
const WINDOW_BOUNDS_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);
pub(crate) const BACKGROUND: tauri::window::Color = tauri::window::Color(248, 249, 255, 255);

/// Runs the unified executable.
///
/// * `Whorl` with no arguments (or any arguments that do not start with `CLI`)
///   starts the desktop application, the default mode.
/// * `Whorl CLI <command> [args...]` enters CLI mode and returns its exit code.
#[must_use]
pub fn run_unified(args: &[String]) -> i32 {
    if whorl_cli::wants_cli(args) {
        attach_console_for_cli();
        return whorl_cli::run_main_blocking(args);
    }
    match run() {
        Ok(()) => 0,
        Err(err) => {
            report_startup_failure(&format!("whorl desktop failed to start: {err}"));
            1
        }
    }
}

/// The unified binary is a Windows GUI-subsystem image so Explorer launches
/// never flash a console window. CLI mode attaches to the parent terminal on
/// demand and only fills std handles that are not already redirected pipes/files.
#[cfg(windows)]
fn attach_console_for_cli() {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_UNKNOWN,
        GetFileType, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetConsoleWindow, GetStdHandle, STD_ERROR_HANDLE,
        STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };

    fn is_redirected(h: windows_sys::Win32::Foundation::HANDLE) -> bool {
        !h.is_null() && h != INVALID_HANDLE_VALUE && unsafe { GetFileType(h) } != FILE_TYPE_UNKNOWN
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let redirected_in = is_redirected(unsafe { GetStdHandle(STD_INPUT_HANDLE) });
    let redirected_out = is_redirected(unsafe { GetStdHandle(STD_OUTPUT_HANDLE) });
    let redirected_err = is_redirected(unsafe { GetStdHandle(STD_ERROR_HANDLE) });

    if unsafe { GetConsoleWindow() }.is_null()
        && unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0
    {
        return;
    }

    unsafe {
        if !redirected_in {
            let h = CreateFileW(
                wide("CONIN$").as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            );
            if h != INVALID_HANDLE_VALUE {
                SetStdHandle(STD_INPUT_HANDLE, h);
            }
        }
        let conout = || {
            CreateFileW(
                wide("CONOUT$").as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        for (need, handle_id) in [
            (!redirected_out, STD_OUTPUT_HANDLE),
            (!redirected_err, STD_ERROR_HANDLE),
        ] {
            if need {
                let h = conout();
                if h != INVALID_HANDLE_VALUE {
                    SetStdHandle(handle_id, h);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn attach_console_for_cli() {}

/// Best-effort startup error output for the desktop app: reattach to the
/// launching terminal console (if any) and write the message there.
#[cfg(not(windows))]
fn report_startup_failure(message: &str) {
    eprintln!("{message}");
}

#[cfg(windows)]
fn report_startup_failure(message: &str) {
    use std::io::Write as _;
    // SAFETY: AttachConsole only attaches this process to the parent console.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    if let Ok(mut out) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
        let _ = writeln!(out, "{message}");
    }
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
    let env = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
    };
    let repo_root = exe_dir.ancestors().find(|anc| {
        anc.join("start.sh").is_file()
            && anc.join("app").join("core-rs").join("Cargo.toml").is_file()
    });
    sidecar::resolve_data_dir(
        whorl_home.as_deref(),
        &exe_dir,
        repo_root,
        env("LOCALAPPDATA").as_deref(),
        env("HOME").or_else(|| env("USERPROFILE")).as_deref(),
        env("XDG_DATA_HOME").as_deref(),
        std::env::consts::OS,
    )
}

/// Resolves the managed kernel root: `<install>/kernel` for standard Windows installs,
/// `WHORL_KERNEL_DIR` when pinned, otherwise `<data_dir>/kernel` (portable / custom `WHORL_HOME` / dev).
#[must_use]
pub fn locate_kernel_dir(data_dir: &Path) -> PathBuf {
    let env_override = std::env::var_os("WHORL_KERNEL_DIR")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    if env_override.is_some() {
        return sidecar::resolve_kernel_dir(Path::new("."), env_override.as_deref());
    }
    if cfg!(windows) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        let install_default = sidecar::resolve_data_dir(
            None,
            &exe_dir,
            None,
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .as_deref(),
            None,
            None,
            "windows",
        );
        if data_dir == install_default {
            return sidecar::resolve_kernel_dir(&exe_dir, None);
        }
    }
    data_dir.join("kernel")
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
    {
        apply_windows_rounded_corners(window);
        apply_windows_hd_icon(window);
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// Tauri/tao only sets `ICON_SMALL` (16px) and leaves `ICON_BIG` null, and setting
/// `ICON_SMALL` on borderless windows also overwrites `ICON_BIG`. Load native 256px and
/// 32px handles and write `ICON_SMALL` before `ICON_BIG` so taskbar/Aero Peek stay sharp.
#[cfg(windows)]
pub(crate) fn apply_windows_hd_icon<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    use std::sync::OnceLock;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_LOADFROMFILE, LoadImageW, SMTO_ABORTIFHUNG,
        SendMessageTimeoutW, WM_SETICON,
    };

    struct PinnedHandles(isize, isize);
    unsafe impl Send for PinnedHandles {}
    unsafe impl Sync for PinnedHandles {}

    static HANDLES: OnceLock<Option<PinnedHandles>> = OnceLock::new();
    let handles = HANDLES.get_or_init(|| {
        static ICO_BYTES: &[u8] = include_bytes!("../icons/icon.ico");
        let path_buf = std::env::temp_dir().join("whorl-app-icon-hd.ico");
        let fresh = std::fs::read(&path_buf)
            .map(|cur| cur == ICO_BYTES)
            .unwrap_or(false);
        if !fresh && std::fs::write(&path_buf, ICO_BYTES).is_err() {
            return None;
        }
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path_buf
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let big = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                wide.as_ptr(),
                IMAGE_ICON,
                256,
                256,
                LR_LOADFROMFILE,
            )
        };
        if big.is_null() {
            tracing::warn!(path = %path_buf.display(), "failed to load 256px taskbar icon");
            return None;
        }
        let small = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                wide.as_ptr(),
                IMAGE_ICON,
                32,
                32,
                LR_LOADFROMFILE,
            )
        };
        let small_ptr = if small.is_null() { big } else { small };
        Some(PinnedHandles(big as isize, small_ptr as isize))
    });
    let Some(h) = handles.as_ref() else {
        return;
    };
    if let Ok(hwnd) = window.hwnd() {
        let mut out = 0usize;
        for (slot, ptr) in [(ICON_SMALL, h.1), (2, h.1), (ICON_BIG, h.0)] {
            unsafe {
                SendMessageTimeoutW(
                    hwnd.0 as _,
                    WM_SETICON,
                    slot as usize,
                    ptr,
                    SMTO_ABORTIFHUNG,
                    500,
                    &mut out,
                );
            }
        }
    }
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

static WINDOW_BORN_AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn window_started_over_secs(secs: u64) -> bool {
    WINDOW_BORN_AT
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs()
        >= secs
}

fn bounds_visible_on_any_monitor<R: Runtime>(
    app: &AppHandle<R>,
    b: crate::config::WindowBounds,
) -> bool {
    if b.width < 400 || b.height < 300 || b.width > 16_384 || b.height > 16_384 {
        return false;
    }
    let Ok(monitors) = app.available_monitors() else {
        return false;
    };
    monitors.iter().any(|m| {
        let mp = m.position();
        let ms = m.size();
        let left = b.x.max(mp.x);
        let top = b.y.max(mp.y);
        let right = (b.x + b.width as i32).min(mp.x + ms.width as i32);
        let bottom = (b.y + b.height as i32).min(mp.y + ms.height as i32);
        right - left >= 120 && bottom - top >= 120
    })
}

fn read_main_window_bounds<R: Runtime>(
    window: &tauri::WebviewWindow<R>,
) -> Option<crate::config::WindowBounds> {
    if window.label() != MAIN_WINDOW_LABEL {
        return None;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
        if let Ok(hwnd) = window.hwnd() {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if unsafe { GetWindowPlacement(hwnd.0 as _, &mut wp) } != 0 {
                // rcNormalPosition stays valid even when the window is maximized.
                let r = wp.rcNormalPosition;
                let (x, y, w, h) = (
                    r.left,
                    r.top,
                    (r.right - r.left).max(1),
                    (r.bottom - r.top).max(1),
                );
                let maximized = wp.showCmd == 3;
                return Some(crate::config::WindowBounds {
                    x,
                    y,
                    width: w as u32,
                    height: h as u32,
                    maximized,
                });
            }
        }
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(pos), Ok(size)) = (window.outer_position(), window.outer_size()) else {
        return None;
    };
    Some(crate::config::WindowBounds {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized,
    })
}

fn schedule_main_window_geometry_persist<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    let Some(bounds) = read_main_window_bounds(window) else {
        return;
    };
    let Some(state) = window.try_state::<AppState>() else {
        return;
    };
    let Some(revision) = state.record_window_bounds(bounds) else {
        return;
    };
    let store = state.config_store();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = store
            .flush_after_debounce(revision, WINDOW_BOUNDS_DEBOUNCE)
            .await
        {
            tracing::warn!("save window bounds failed: {e}");
        }
    });
}

fn persist_main_window_geometry<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    if window.label() != MAIN_WINDOW_LABEL {
        return;
    }
    let Some(state) = window.try_state::<AppState>() else {
        return;
    };
    let result = match read_main_window_bounds(window) {
        Some(bounds) => state.save_window_bounds(bounds),
        None => state.flush_window_bounds().map(|_| ()),
    };
    if let Err(e) = result {
        tracing::warn!("save window bounds failed: {e}");
    }
}

#[cfg(windows)]
fn apply_saved_window_placement<R: Runtime>(
    window: &tauri::WebviewWindow<R>,
    b: crate::config::WindowBounds,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SetWindowPlacement, WINDOWPLACEMENT,
    };
    if let Ok(hwnd) = window.hwnd() {
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if b.maximized {
                SW_SHOWMAXIMIZED as u32
            } else {
                SW_SHOWNORMAL as u32
            },
            ptMinPosition: windows_sys::Win32::Foundation::POINT { x: -1, y: -1 },
            ptMaxPosition: windows_sys::Win32::Foundation::POINT { x: -1, y: -1 },
            rcNormalPosition: windows_sys::Win32::Foundation::RECT {
                left: b.x,
                top: b.y,
                right: b.x + b.width as i32,
                bottom: b.y + b.height as i32,
            },
            ..Default::default()
        };
        unsafe {
            SetWindowPlacement(hwnd.0 as _, &wp);
        }
    }
}

#[cfg(not(windows))]
fn apply_saved_window_placement<R: Runtime>(
    window: &tauri::WebviewWindow<R>,
    b: crate::config::WindowBounds,
) {
    if b.maximized {
        let _ = window.maximize();
    }
}

fn spawn_main_window<R: Runtime>(app: &AppHandle<R>, entry: &str) -> tauri::Result<()> {
    let saved = app
        .state::<AppState>()
        .shell_config()
        .main_window_bounds
        .filter(|b| bounds_visible_on_any_monitor(app, *b));
    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App(entry.into()))
        .title("Whorl")
        .inner_size(1280.0, 820.0)
        .min_inner_size(1024.0, 640.0)
        .visible(false);
    let builder = with_platform_webview_data_dir(configure_webview_window(builder), app);
    let window = builder.build()?;
    WINDOW_BORN_AT.set(std::time::Instant::now()).ok();
    if let Some(b) = saved {
        apply_saved_window_placement(&window, b);
    } else {
        let _ = window.center();
    }
    apply_platform_window_chrome(&window);
    let _ = window.show();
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
fn start_backend_and_open_main(app: AppHandle, sidecar: Arc<Sidecar>) {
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

/// Runs one-shot Windows layout migrations before config load and sidecar spawn:
/// `%LOCALAPPDATA%\Whorl` for user data, `<install>\kernel` for the managed kernel.
#[cfg(windows)]
fn run_windows_legacy_migration<R: Runtime>(
    app: &tauri::App<R>,
    data_dir: &Path,
    kernel_dir: &Path,
) -> std::io::Result<()> {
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
    if is_dev_repo
        || whorl_home
            .as_deref()
            .is_some_and(|p| !p.as_os_str().is_empty())
    {
        return Ok(());
    }
    if exe_dir.join("whorl.portable").is_file() {
        return Ok(());
    }

    let install_root = sidecar::install_root_for_exe_dir(&exe_dir);
    let install_data_dir = install_root.join("data");
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    let legacy_config_dir = app.path().app_config_dir().ok();
    let legacy_webview_dir = local_app_data
        .as_ref()
        .map(|p| p.join("io.whorl.desktop").join("EBWebView"));

    let report = migration::migrate_to_user_data_and_install_kernel(
        &install_data_dir,
        data_dir,
        kernel_dir,
        legacy_config_dir.as_deref(),
        legacy_webview_dir.as_deref(),
    );
    if report.migrated || report.config_migrated {
        tracing::info!(
            entries = report.entries.len(),
            config_migrated = report.config_migrated,
            freed_bytes = report.freed_bytes,
            target = %data_dir.display(),
            kernel_root = %kernel_dir.display(),
            "windows data/kernel layout migration completed"
        );
    }
    for warning in &report.warnings {
        tracing::warn!(warning = %warning, "windows layout migration warning");
    }
    if report.block_startup {
        return Err(std::io::Error::other(format!(
            "用户数据迁移失败，已停止启动：{}",
            report.warnings.join("；"),
        )));
    }
    Ok(())
}

/// Whether to register `tauri_plugin_single_instance`. Dev builds skip it so they
/// never contend for the production `io.whorl.desktop-sim` mutex and can run alongside
/// an installed Whorl regardless of launch order.
#[must_use]
pub fn should_enable_single_instance(is_dev: bool) -> bool {
    !is_dev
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

    let proxy = backend_proxy::BackendProxy::new();
    let mut builder = tauri::Builder::default().register_asynchronous_uri_scheme_protocol(
        backend_proxy::SCHEME,
        move |context, request, responder| {
            proxy.handle(context, request, responder);
        },
    );
    if should_enable_single_instance(tauri::is_dev()) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            tray::show_main_window(app);
        }));
    }
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::ui_config,
            commands::set_ui_config,
            commands::backend_info,
            commands::backend_restart,
            commands::backend_refresh_api_key,
            commands::open_data_dir,
            commands::pick_folder,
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
        .setup(|app| setup_desktop(app))
        .on_window_event(|window, event| match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if let Some(wv) = window.app_handle().get_webview_window(window.label())
                    && window.label() == MAIN_WINDOW_LABEL
                    && window_started_over_secs(3)
                {
                    schedule_main_window_geometry_persist(&wv);
                }
            }
            WindowEvent::CloseRequested { api, .. } => {
                if let Some(wv) = window.app_handle().get_webview_window(window.label()) {
                    persist_main_window_geometry(&wv);
                }
                let _ = handle_close_request(window, api);
            }
            _ => {}
        })
        .build(tauri::generate_context!())?
        .run(|app, event| match event {
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                if let Some(main) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                    persist_main_window_geometry(&main);
                } else if let Some(state) = app.try_state::<AppState>()
                    && let Err(e) = state.flush_window_bounds()
                {
                    tracing::warn!("save window bounds failed: {e}");
                }
                commands::shutdown_sidecar_on_exit(app);
            }
            _ => {}
        });
    Ok(())
}

/// Loads shell preferences, wires state, installs the tray, starts the embedded
/// backend child and opens the main window.
fn setup_desktop(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data_dir = locate_data_dir();
    let kernel_dir = locate_kernel_dir(&data_dir);
    #[cfg(windows)]
    let config_dir = data_dir.join("shell-config");
    #[cfg(not(windows))]
    let config_dir = app
        .path()
        .app_config_dir()
        .unwrap_or_else(|_| data_dir.join("shell-config"));
    #[cfg(windows)]
    run_windows_legacy_migration(app, &data_dir, &kernel_dir)?;
    let config_file = config_path(&config_dir);
    match sidecar::current_executable() {
        Ok(exe) => tracing::info!(
            path = %exe.display(),
            "embedded backend resolved (re-enters this executable in CLI mode)"
        ),
        Err(e) => {
            tracing::warn!("cannot resolve current executable; backend will stay down: {e}")
        }
    }
    let sidecar = Arc::new(Sidecar::new(Some(data_dir.clone()), Some(kernel_dir)));
    let state = AppState::new(config_file, Arc::clone(&sidecar), data_dir);
    let cfg = state.shell_config();
    sidecar.set_local_api_config(cfg.local_api_enabled, cfg.effective_local_api_port());
    app.manage(state);
    if let Err(e) = tray::install(&handle) {
        tracing::warn!("tray install failed: {e}");
    }
    start_backend_and_open_main(handle.clone(), sidecar);
    commands::spawn_auto_update_if_enabled(&handle);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_data_dir_honors_explicit_whorl_home() {
        let isolated = std::env::temp_dir().join("whorl-locate-isolated");
        assert_eq!(
            sidecar::resolve_data_dir(
                Some(Path::new("D:/whorl-home")),
                &isolated,
                None,
                Some(Path::new("C:/Local")),
                None,
                None,
                "windows",
            ),
            PathBuf::from("D:/whorl-home")
        );
        assert_eq!(
            sidecar::resolve_data_dir(
                None,
                &isolated,
                None,
                Some(Path::new("C:/Local")),
                None,
                None,
                "windows",
            ),
            PathBuf::from("C:/Local/Whorl")
        );
    }

    #[test]
    fn single_instance_is_skipped_only_in_dev() {
        assert!(!should_enable_single_instance(true));
        assert!(should_enable_single_instance(false));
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
