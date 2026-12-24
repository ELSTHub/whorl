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
/// Default backend port of `whorl serve`.
pub const DEFAULT_PORT: u16 = 52_800;

/// Shell-owned preferences; never contains backend data or secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShellConfig {
    /// Hiding the main window on close keeps the tray icon and backend alive.
    pub minimize_to_tray: bool,
    /// Loopback port passed to `whorl serve --port`.
    pub port: u16,
    /// Whether a real quit stops the sidecar or leaves it running in the background.
    pub stop_backend_on_exit: bool,
    /// Automatically check, download, install and restart desktop updates on launch.
    /// Only applies to release builds (`tauri dev` never auto-installs).
    pub auto_update: bool,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            minimize_to_tray: true,
            port: DEFAULT_PORT,
            stop_backend_on_exit: true,
            auto_update: false,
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
        };
        save_to(&path, &cfg).expect("save");
        let raw = fs::read_to_string(&path).expect("read");
        assert!(raw.contains("\"minimizeToTray\": false"));
        assert!(raw.contains("\"port\": 52999"));
        assert!(raw.contains("\"autoUpdate\": true"));
        assert_eq!(load_from(&path), cfg);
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
}
