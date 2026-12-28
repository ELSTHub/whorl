//! Shared shell state: preferences, sidecar handle, and auxiliary window counter.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::{ShellConfig, WindowBounds, load_from, save_to};
use crate::sidecar::Sidecar;

/// State managed by the Tauri app and read by commands and tray handlers.
pub struct AppState {
    config_path: PathBuf,
    config: Mutex<ShellConfig>,
    sidecar: Arc<Sidecar>,
    data_dir: PathBuf,
    aux_counter: AtomicU32,
    quitting: AtomicBool,
}

impl AppState {
    /// Builds state from resolved shell paths and preferences.
    #[must_use]
    pub fn new(config_path: PathBuf, sidecar: Arc<Sidecar>, data_dir: PathBuf) -> Self {
        let config = load_from(&config_path);
        Self {
            config_path,
            config: Mutex::new(config),
            sidecar,
            data_dir,
            aux_counter: AtomicU32::new(0),
            quitting: AtomicBool::new(false),
        }
    }

    /// Current shell preferences.
    #[must_use]
    pub fn shell_config(&self) -> ShellConfig {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Persists preferences to `<app_config_dir>/shell-config.json`.
    ///
    /// # Errors
    /// Returns the I/O error when the file cannot be written.
    pub fn save_shell_config(&self, next: &ShellConfig) -> std::io::Result<()> {
        save_to(&self.config_path, next)?;
        if let Ok(mut guard) = self.config.lock() {
            *guard = next.clone();
        }
        Ok(())
    }

    /// Persists main window geometry only when it actually changed.
    pub fn save_window_bounds(&self, bounds: WindowBounds) -> std::io::Result<()> {
        if let Ok(mut guard) = self.config.lock() {
            if guard.main_window_bounds == Some(bounds) {
                return Ok(());
            }
            guard.main_window_bounds = Some(bounds);
            save_to(&self.config_path, &guard)?;
        }
        Ok(())
    }

    /// Shared sidecar supervisor.
    #[must_use]
    pub fn sidecar(&self) -> Arc<Sidecar> {
        Arc::clone(&self.sidecar)
    }

    /// Backend data directory opened by `open_data_dir`.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Path of the shell preference file.
    #[must_use]
    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// Next auxiliary window label (`aux-1`, `aux-2`, ...).
    #[must_use]
    pub fn next_aux_label(&self) -> String {
        let n = self.aux_counter.fetch_add(1, Ordering::SeqCst) + 1;
        format!("aux-{n}")
    }

    /// Marks whether a real quit is in progress, bypassing minimize-to-tray.
    pub fn set_quitting(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    /// True while a real quit is in progress.
    #[must_use]
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }
}
