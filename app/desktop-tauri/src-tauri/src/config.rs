//! Lightweight shell preference persistence.
//!
//! Stores only desktop-shell UI preferences in `<app_config_dir>/shell-config.json`.
//! Backend business data stays in the platform data directory owned by `whorl`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// File name of the shell preference file inside the app config directory.
pub const SHELL_CONFIG_FILE: &str = "shell-config.json";
/// Default port for standalone HTTP clients and legacy shell configuration.
pub const DEFAULT_PORT: u16 = 52_800;

/// Last main window geometry in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// Shell-owned preferences; never contains backend data or secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShellConfig {
    /// Hiding the main window on close keeps the tray icon and backend alive.
    pub minimize_to_tray: bool,
    /// Legacy loopback setting retained so existing preference files still round-trip.
    pub port: u16,
    /// Whether a real quit stops the sidecar or leaves it running in the background.
    pub stop_backend_on_exit: bool,
    /// Automatically check desktop updates on launch and notify the UI (`whorl://update-available`).
    /// Only applies to release builds (`tauri dev` never auto-checks).
    pub auto_update: bool,
    /// Optional HTTP/HTTPS/SOCKS5 proxy URL for updater checks and downloads.
    #[serde(default)]
    pub updater_proxy: Option<String>,
    /// Last persisted main window geometry, restored on launch.
    #[serde(default)]
    pub main_window_bounds: Option<WindowBounds>,
    /// Opt-in loopback HTTP listener (`/mcp` + Local API) for the embedded backend.
    pub local_api_enabled: bool,
    /// Preferred loopback port for the Local API listener.
    pub local_api_port: u16,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            minimize_to_tray: true,
            port: DEFAULT_PORT,
            stop_backend_on_exit: true,
            auto_update: false,
            updater_proxy: None,
            main_window_bounds: None,
            local_api_enabled: false,
            local_api_port: DEFAULT_PORT,
        }
    }
}

impl ShellConfig {
    /// Validated port, falling back to [`DEFAULT_PORT`] when the persisted value is zero.
    #[must_use]
    pub fn effective_port(&self) -> u16 {
        if self.port == 0 {
            DEFAULT_PORT
        } else {
            self.port
        }
    }

    /// Local API port, falling back to [`DEFAULT_PORT`] when the persisted value is zero.
    #[must_use]
    pub fn effective_local_api_port(&self) -> u16 {
        if self.local_api_port == 0 {
            DEFAULT_PORT
        } else {
            self.local_api_port
        }
    }

    /// Trimmed updater proxy URL, treating missing or whitespace-only values as `None`.
    #[must_use]
    pub fn effective_updater_proxy(&self) -> Option<&str> {
        self.updater_proxy
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

/// Full path of the shell preference file inside `app_config_dir`.
#[must_use]
pub fn config_path(app_config_dir: &Path) -> PathBuf {
    app_config_dir.join(SHELL_CONFIG_FILE)
}

/// Loads preferences; missing or malformed files fall back to defaults.
#[must_use]
pub fn load_from(path: &Path) -> ShellConfig {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => ShellConfig::default(),
    }
}

/// Writes preferences as pretty JSON, creating the parent directory when needed.
///
/// # Errors
/// Returns I/O errors from directory creation, serialization, or the write itself.
pub fn save_to(path: &Path, config: &ShellConfig) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs::write(path, format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whorl-shell-config-test-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir.join(SHELL_CONFIG_FILE)
    }

    #[test]
    fn missing_file_falls_back_to_defaults() {
        let path = temp_path("missing");
        let cfg = load_from(&path);
        assert_eq!(cfg, ShellConfig::default());
        assert!(cfg.minimize_to_tray);
        assert_eq!(cfg.port, DEFAULT_PORT);
    }

    #[test]
    fn malformed_file_falls_back_to_defaults() {
        let path = temp_path("malformed");
        fs::write(&path, "{not json").expect("write");
        assert_eq!(load_from(&path), ShellConfig::default());
    }

    #[test]
    fn save_then_load_round_trips_camel_case_json() {
        let path = temp_path("roundtrip");
        let cfg = ShellConfig {
            minimize_to_tray: false,
            port: 52_999,
            stop_backend_on_exit: false,
            auto_update: true,
            updater_proxy: Some("http://127.0.0.1:7890".to_string()),
            main_window_bounds: Some(WindowBounds {
                x: 100,
                y: 80,
                width: 1280,
                height: 820,
                maximized: false,
            }),
            local_api_enabled: true,
            local_api_port: 52_900,
        };
        save_to(&path, &cfg).expect("save");
        let raw = fs::read_to_string(&path).expect("read");
        assert!(raw.contains("\"minimizeToTray\": false"));
        assert!(raw.contains("\"port\": 52999"));
        assert!(raw.contains("\"autoUpdate\": true"));
        assert!(raw.contains("\"updaterProxy\": \"http://127.0.0.1:7890\""));
        assert!(raw.contains("\"localApiEnabled\": true"));
        assert!(raw.contains("\"localApiPort\": 52900"));
        assert_eq!(load_from(&path), cfg);
    }

    #[test]
    fn updater_proxy_json_round_trip_and_missing_compat() {
        let cfg = ShellConfig {
            updater_proxy: Some("socks5h://127.0.0.1:1080".to_string()),
            ..ShellConfig::default()
        };
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(json.contains("\"updaterProxy\":\"socks5h://127.0.0.1:1080\""));
        assert!(!json.contains("updater_proxy"));
        let back: ShellConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, cfg);

        let legacy: ShellConfig = serde_json::from_str(
            r#"{"minimizeToTray": false, "port": 52900, "stopBackendOnExit": false, "autoUpdate": true}"#,
        )
        .expect("legacy json");
        assert!(!legacy.minimize_to_tray);
        assert_eq!(legacy.port, 52_900);
        assert!(!legacy.stop_backend_on_exit);
        assert!(legacy.auto_update);
        assert_eq!(legacy.updater_proxy, None);
        assert_eq!(legacy.effective_updater_proxy(), None);
    }

    #[test]
    fn effective_updater_proxy_trims_and_drops_blank() {
        let mut cfg = ShellConfig {
            updater_proxy: Some("  http://127.0.0.1:7890 \n".to_string()),
            ..ShellConfig::default()
        };
        assert_eq!(cfg.effective_updater_proxy(), Some("http://127.0.0.1:7890"));

        cfg.updater_proxy = Some("   \t  ".to_string());
        assert_eq!(cfg.effective_updater_proxy(), None);

        cfg.updater_proxy = Some(String::new());
        assert_eq!(cfg.effective_updater_proxy(), None);

        cfg.updater_proxy = None;
        assert_eq!(cfg.effective_updater_proxy(), None);
    }

    #[test]
    fn partial_file_keeps_defaults_for_missing_fields() {
        let path = temp_path("partial");
        fs::write(&path, r#"{"minimizeToTray": false}"#).expect("write");
        let cfg = load_from(&path);
        assert!(!cfg.minimize_to_tray);
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert!(cfg.stop_backend_on_exit);
    }

    #[test]
    fn zero_port_is_normalized_to_default() {
        let cfg = ShellConfig {
            port: 0,
            ..ShellConfig::default()
        };
        assert_eq!(cfg.effective_port(), DEFAULT_PORT);
        assert_eq!(
            config_path(Path::new("/cfg")).file_name().unwrap(),
            "shell-config.json"
        );
    }

    #[test]
    fn local_api_defaults_disabled_on_default_port() {
        let cfg = ShellConfig::default();
        assert!(!cfg.local_api_enabled);
        assert_eq!(cfg.local_api_port, 52_800);
        assert_eq!(cfg.local_api_port, DEFAULT_PORT);
        assert_eq!(cfg.effective_local_api_port(), DEFAULT_PORT);
    }

    #[test]
    fn local_api_json_camel_case_and_missing_fields_compat() {
        let cfg = ShellConfig {
            local_api_enabled: true,
            local_api_port: 53_100,
            ..ShellConfig::default()
        };
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(json.contains("\"localApiEnabled\":true"));
        assert!(json.contains("\"localApiPort\":53100"));
        assert!(!json.contains("local_api_enabled"));
        let back: ShellConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, cfg);

        let legacy: ShellConfig = serde_json::from_str(
            r#"{"minimizeToTray": true, "port": 52900, "stopBackendOnExit": true}"#,
        )
        .expect("legacy json");
        assert!(!legacy.local_api_enabled);
        assert_eq!(legacy.local_api_port, DEFAULT_PORT);
        assert_eq!(legacy.port, 52_900);
    }

    #[test]
    fn zero_local_api_port_normalizes_to_default() {
        let cfg = ShellConfig {
            local_api_enabled: true,
            local_api_port: 0,
            ..ShellConfig::default()
        };
        assert_eq!(cfg.effective_local_api_port(), DEFAULT_PORT);
    }
}
