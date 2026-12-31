//! Shared shell state: preferences, sidecar handle, and auxiliary window counter.

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::config::{ShellConfig, WindowBounds, load_from, save_to};
use crate::sidecar::Sidecar;

struct ConfigState {
    config: ShellConfig,
    persisted_bounds: Option<WindowBounds>,
    bounds_revision: u64,
}

/// Shared shell-config persistence handle safe to move into background flush tasks.
///
/// Lock ordering invariant: never acquire `write_lock` while holding `state`.
/// In-memory readers/writers only touch `state`; disk writers acquire `write_lock`
/// first and briefly lock `state` only to snapshot or commit metadata.
pub(crate) struct ConfigStore {
    path: PathBuf,
    state: Mutex<ConfigState>,
    write_lock: Mutex<()>,
    #[cfg(test)]
    disk_writes: AtomicUsize,
}

impl ConfigStore {
    fn new(path: PathBuf) -> Self {
        let config = load_from(&path);
        let persisted_bounds = config.main_window_bounds;
        Self {
            path,
            state: Mutex::new(ConfigState {
                config,
                persisted_bounds,
                bounds_revision: 0,
            }),
            write_lock: Mutex::new(()),
            #[cfg(test)]
            disk_writes: AtomicUsize::new(0),
        }
    }

    fn write_snapshot(&self, snapshot: &ShellConfig) -> std::io::Result<()> {
        save_to(&self.path, snapshot)?;
        #[cfg(test)]
        self.disk_writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn shell_config(&self) -> ShellConfig {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .config
            .clone()
    }

    fn save_shell_config(&self, next: &ShellConfig) -> std::io::Result<()> {
        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let snapshot = {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let mut merged = next.clone();
            // If a bounds update is pending in memory and the caller cloned `shell_config()`
            // before that update, preserve the newer unpersisted bounds so preference saves
            // never clobber recent drag/resize geometry.
            if guard.config.main_window_bounds != guard.persisted_bounds
                && merged.main_window_bounds == guard.persisted_bounds
            {
                merged.main_window_bounds = guard.config.main_window_bounds;
            }
            merged
        };

        self.write_snapshot(&snapshot)?;

        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let latest_in_memory_bounds = guard.config.main_window_bounds;
        let persisted_bounds = snapshot.main_window_bounds;
        guard.config = snapshot;
        // If another bounds update arrived while `save_to` was writing, keep the newer
        // in-memory bounds so its pending debounce/close flush still persists it.
        if latest_in_memory_bounds != persisted_bounds {
            guard.config.main_window_bounds = latest_in_memory_bounds;
        }
        guard.persisted_bounds = persisted_bounds;
        Ok(())
    }

    fn record_window_bounds(&self, bounds: WindowBounds) -> Option<u64> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.config.main_window_bounds == Some(bounds) {
            return None;
        }
        guard.config.main_window_bounds = Some(bounds);
        guard.bounds_revision = guard.bounds_revision.wrapping_add(1);
        Some(guard.bounds_revision)
    }

    pub(crate) fn has_pending_bounds_revision(&self, expected_revision: u64) -> bool {
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.bounds_revision == expected_revision
            && guard.config.main_window_bounds != guard.persisted_bounds
    }

    pub(crate) fn flush_debounced_window_bounds(
        &self,
        expected_revision: u64,
    ) -> std::io::Result<bool> {
        if !self.has_pending_bounds_revision(expected_revision) {
            return Ok(false);
        }

        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let snapshot = {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.bounds_revision != expected_revision
                || guard.config.main_window_bounds == guard.persisted_bounds
            {
                return Ok(false);
            }
            guard.config.clone()
        };

        let bounds_to_persist = snapshot.main_window_bounds;
        self.write_snapshot(&snapshot)?;

        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.persisted_bounds = bounds_to_persist;
        Ok(true)
    }

    fn flush_window_bounds(&self) -> std::io::Result<bool> {
        {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.config.main_window_bounds == guard.persisted_bounds {
                return Ok(false);
            }
        }

        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let snapshot = {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.config.main_window_bounds == guard.persisted_bounds {
                return Ok(false);
            }
            guard.config.clone()
        };

        let bounds_to_persist = snapshot.main_window_bounds;
        self.write_snapshot(&snapshot)?;

        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.persisted_bounds = bounds_to_persist;
        Ok(true)
    }

    /// Waits `delay` and flushes the recorded bounds revision on a blocking worker thread
    /// unless superseded by a newer revision or already persisted.
    pub(crate) async fn flush_after_debounce(
        self: Arc<Self>,
        expected_revision: u64,
        delay: Duration,
    ) -> std::io::Result<bool> {
        tokio::time::sleep(delay).await;
        if !self.has_pending_bounds_revision(expected_revision) {
            return Ok(false);
        }
        tokio::task::spawn_blocking(move || self.flush_debounced_window_bounds(expected_revision))
            .await
            .map_err(std::io::Error::other)?
    }

    #[cfg(test)]
    fn disk_write_count(&self) -> usize {
        self.disk_writes.load(Ordering::SeqCst)
    }
}

/// State managed by the Tauri app and read by commands and tray handlers.
pub struct AppState {
    config: Arc<ConfigStore>,
    sidecar: Arc<Sidecar>,
    data_dir: PathBuf,
    aux_counter: AtomicU32,
    quitting: AtomicBool,
}

impl AppState {
    /// Builds state from resolved shell paths and preferences.
    #[must_use]
    pub fn new(config_path: PathBuf, sidecar: Arc<Sidecar>, data_dir: PathBuf) -> Self {
        Self {
            config: Arc::new(ConfigStore::new(config_path)),
            sidecar,
            data_dir,
            aux_counter: AtomicU32::new(0),
            quitting: AtomicBool::new(false),
        }
    }

    /// Current shell preferences.
    #[must_use]
    pub fn shell_config(&self) -> ShellConfig {
        self.config.shell_config()
    }

    /// Persists preferences to `<app_config_dir>/shell-config.json`.
    ///
    /// # Errors
    /// Returns the I/O error when the file cannot be written.
    pub fn save_shell_config(&self, next: &ShellConfig) -> std::io::Result<()> {
        self.config.save_shell_config(next)
    }

    /// Updates main window geometry in memory without touching disk.
    ///
    /// Returns the new monotonic bounds revision when geometry changed, or `None`
    /// when `bounds` already matches the latest recorded value.
    #[must_use]
    pub fn record_window_bounds(&self, bounds: WindowBounds) -> Option<u64> {
        self.config.record_window_bounds(bounds)
    }

    /// Synchronously flushes any unpersisted main window geometry to disk.
    ///
    /// Returns `Ok(true)` if a disk write occurred, or `Ok(false)` when current
    /// geometry already matches the last persisted value.
    ///
    /// # Errors
    /// Returns the I/O error when the file cannot be written.
    pub fn flush_window_bounds(&self) -> std::io::Result<bool> {
        self.config.flush_window_bounds()
    }

    /// Persists main window geometry immediately when it differs from the last persisted value.
    ///
    /// # Errors
    /// Returns the I/O error when the file cannot be written.
    pub fn save_window_bounds(&self, bounds: WindowBounds) -> std::io::Result<()> {
        let _ = self.record_window_bounds(bounds);
        let _ = self.flush_window_bounds()?;
        Ok(())
    }

    pub(crate) fn config_store(&self) -> Arc<ConfigStore> {
        Arc::clone(&self.config)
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
        &self.config.path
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

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::config::SHELL_CONFIG_FILE;

    fn make_state(test_name: &str) -> AppState {
        let dir = std::env::temp_dir().join(format!(
            "whorl-state-bounds-test-{}-{}-{test_name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let config_path = dir.join(SHELL_CONFIG_FILE);
        let sidecar = Arc::new(Sidecar::new(Some(dir.clone()), None));
        AppState::new(config_path, sidecar, dir)
    }

    fn sample_bounds(offset: i32) -> WindowBounds {
        WindowBounds {
            x: 100 + offset,
            y: 80 + offset,
            width: 1280 + offset.unsigned_abs(),
            height: 820 + offset.unsigned_abs(),
            maximized: false,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rapid_bounds_burst_coalesces_into_single_background_write() {
        let state = make_state("burst-coalesce");
        let debounce = Duration::from_millis(50);

        let started = Instant::now();
        let mut handles = Vec::with_capacity(100);
        for i in 0..100 {
            let bounds = sample_bounds(i);
            let rev = state
                .record_window_bounds(bounds)
                .expect("each distinct bounds update must produce a revision");
            let store = state.config_store();
            handles.push(tokio::spawn(async move {
                store.flush_after_debounce(rev, debounce).await
            }));
        }
        let caller_elapsed = started.elapsed();

        // Zero synchronous writes on the calling thread during the 100-event burst.
        assert_eq!(state.config.disk_write_count(), 0);
        assert!(
            !state.config_path().exists(),
            "shell-config.json should not be written synchronously during rapid move/resize burst"
        );
        let expected_final = sample_bounds(99);
        assert_eq!(
            state.shell_config().main_window_bounds,
            Some(expected_final)
        );

        let mut flushed_count = 0usize;
        for handle in handles {
            if handle.await.expect("task join").expect("flush ok") {
                flushed_count += 1;
            }
        }

        assert_eq!(
            flushed_count, 1,
            "100 rapid updates should coalesce into 1 flush"
        );
        assert_eq!(state.config.disk_write_count(), 1);
        assert_eq!(
            load_from(state.config_path()).main_window_bounds,
            Some(expected_final)
        );
        assert!(
            caller_elapsed < Duration::from_secs(1),
            "100 in-memory bounds updates took unexpectedly long: {caller_elapsed:?}"
        );
    }

    #[test]
    fn unchanged_bounds_skip_scheduling_and_disk_writes() {
        let state = make_state("unchanged");
        let bounds = sample_bounds(10);

        state.save_window_bounds(bounds).expect("initial save");
        assert_eq!(state.config.disk_write_count(), 1);
        assert_eq!(
            load_from(state.config_path()).main_window_bounds,
            Some(bounds)
        );

        assert_eq!(state.record_window_bounds(bounds), None);
        state
            .save_window_bounds(bounds)
            .expect("repeat save should be no-op");
        assert!(!state.flush_window_bounds().expect("flush no-op"));
        assert_eq!(state.config.disk_write_count(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn immediate_close_flush_persists_pending_bounds_and_cancels_debounce() {
        let state = make_state("close-flush");
        let debounce = Duration::from_millis(60);
        let moved = sample_bounds(25);

        let rev = state
            .record_window_bounds(moved)
            .expect("bounds change should produce revision");
        let store = state.config_store();
        let pending = tokio::spawn(async move { store.flush_after_debounce(rev, debounce).await });

        assert_eq!(state.config.disk_write_count(), 0);
        assert!(!state.config_path().exists());

        // Simulate WindowEvent::CloseRequested / RunEvent::Exit before debounce expires.
        state
            .save_window_bounds(moved)
            .expect("immediate close flush");
        assert_eq!(state.config.disk_write_count(), 1);
        assert_eq!(
            load_from(state.config_path()).main_window_bounds,
            Some(moved)
        );

        let debounced_wrote = pending.await.expect("task join").expect("debounce ok");
        assert!(
            !debounced_wrote,
            "pending debounce timer must become a no-op after close flush"
        );
        assert_eq!(state.config.disk_write_count(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_save_shell_config_during_pending_debounce_preserves_both() {
        let state = make_state("concurrent-pref-save");
        let debounce = Duration::from_millis(60);

        // Case 1: preference change reads shell_config() while bounds B1 is pending.
        let b1 = sample_bounds(1);
        let rev1 = state.record_window_bounds(b1).expect("rev1");
        let store1 = state.config_store();
        let task1 = tokio::spawn(async move { store1.flush_after_debounce(rev1, debounce).await });

        let mut cfg = state.shell_config();
        cfg.auto_update = true;
        cfg.minimize_to_tray = false;
        state.save_shell_config(&cfg).expect("save preferences");

        let on_disk = load_from(state.config_path());
        assert!(on_disk.auto_update);
        assert!(!on_disk.minimize_to_tray);
        assert_eq!(on_disk.main_window_bounds, Some(b1));
        assert!(!task1.await.expect("join1").expect("flush1"));
        assert_eq!(state.config.disk_write_count(), 1);

        // Case 2: preference change cloned config BEFORE bounds B2 arrived.
        let mut stale_pref_clone = state.shell_config();
        stale_pref_clone.local_api_enabled = true;
        let b2 = sample_bounds(2);
        let rev2 = state.record_window_bounds(b2).expect("rev2");
        let store2 = state.config_store();
        let task2 = tokio::spawn(async move { store2.flush_after_debounce(rev2, debounce).await });

        state
            .save_shell_config(&stale_pref_clone)
            .expect("save preferences with older bounds clone");
        let _ = task2.await.expect("join2").expect("flush2");

        let on_disk_after_b2 = load_from(state.config_path());
        assert!(on_disk_after_b2.local_api_enabled);
        assert!(on_disk_after_b2.auto_update);
        assert_eq!(on_disk_after_b2.main_window_bounds, Some(b2));

        // Case 3: another bounds update B3 after preference save preserves preferences.
        let b3 = sample_bounds(3);
        let rev3 = state.record_window_bounds(b3).expect("rev3");
        let wrote_b3 = state
            .config_store()
            .flush_after_debounce(rev3, Duration::from_millis(20))
            .await
            .expect("flush3");
        assert!(wrote_b3);

        let on_disk_after_b3 = load_from(state.config_path());
        assert!(on_disk_after_b3.local_api_enabled);
        assert!(on_disk_after_b3.auto_update);
        assert!(!on_disk_after_b3.minimize_to_tray);
        assert_eq!(on_disk_after_b3.main_window_bounds, Some(b3));
    }
}
