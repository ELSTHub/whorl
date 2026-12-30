//! One-shot, zero-data-loss Windows upgrade migration.
//!
//! Older Windows builds stored backend data in `%LOCALAPPDATA%\Whorl`, shell
//! preferences in `%APPDATA%\io.whorl.desktop\shell-config.json`, and the WebView2
//! profile in `%LOCALAPPDATA%\io.whorl.desktop\EBWebView`. Current Windows builds
//! keep data under `<install>\data\`. This module moves only an explicit whitelist
//! of Whorl data entries, verifies cross-volume copies before deleting any legacy
//! byte, and never touches executables, DLLs, `binaries/`, or nested `data/`.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::config::SHELL_CONFIG_FILE;

/// Marker written inside `target_data_dir` holding the legacy data directory path.
/// `whorl-store` reads it after decrypting the store to rewrite old absolute paths.
pub const FILE_MIGRATED_FROM: &str = ".migrated-from";
/// Marker file recording that legacy data migration completed for this target.
pub const FILE_MIGRATION_DONE: &str = ".migration-done";

/// Whitelisted backend data entries allowed to move from `legacy_data_dir`.
/// Never scans the whole directory and never includes executables, DLLs, or `data`.
pub const DATA_WHITELIST: &[&str] = &[
    "main-store.json",
    "main-store.json.previous",
    "main-store.key.dpapi",
    "main-store.key",
    "risk-events.json",
    "runtime.json",
    "browser-window.ico",
    "client-versions.json",
    "extension-versions.json",
    "kernel",
    "profiles",
    "logs",
    "archives",
    "plugins",
    "extensions",
];

/// Stale lock files cleaned from `legacy_data_dir` only after migration succeeds.
pub const LEGACY_LOCK_FILES: &[&str] = &["main-store.json.lock", "runtime.json.lock"];

const STAGING_DIR_NAME: &str = ".migrate-staging";

/// Summary of a migration attempt. `migrated` is true only when backend data moved
/// and both marker files were persisted; failures leave legacy data untouched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub migrated: bool,
    pub block_startup: bool,
    pub entries: Vec<String>,
    pub config_migrated: bool,
    pub freed_bytes: u64,
    pub warnings: Vec<String>,
}

/// Runs migration with normal same-volume `rename` preference and copy fallback.
pub fn migrate_legacy_data(
    legacy_data_dir: &Path,
    legacy_config_dir: Option<&Path>,
    legacy_webview_dir: Option<&Path>,
    target_data_dir: &Path,
    target_config_dir: &Path,
) -> MigrationReport {
    migrate_legacy_data_inner(
        legacy_data_dir,
        legacy_config_dir,
        legacy_webview_dir,
        target_data_dir,
        target_config_dir,
        false,
    )
}

/// Core migration logic with an injectable `force_copy` switch for tests that need
/// to exercise the cross-volume copy + verify + cleanup path on one filesystem.
pub fn migrate_legacy_data_inner(
    legacy_data_dir: &Path,
    legacy_config_dir: Option<&Path>,
    legacy_webview_dir: Option<&Path>,
    target_data_dir: &Path,
    target_config_dir: &Path,
    force_copy: bool,
) -> MigrationReport {
    let mut report = MigrationReport::default();

    // 1. Idempotency and skip guards.
    if paths_equal(legacy_data_dir, target_data_dir) {
        return report;
    }
    if target_is_initialized(target_data_dir) {
        migrate_shell_config(legacy_config_dir, target_config_dir, &mut report);
        return report;
    }
    if !legacy_data_dir.is_dir() {
        return report;
    }
    let present: Vec<&'static str> = DATA_WHITELIST
        .iter()
        .copied()
        .filter(|name| fs::symlink_metadata(legacy_data_dir.join(name)).is_ok())
        .collect();
    if present.is_empty() {
        return report;
    }

    // 2. Atomic rename first, otherwise verified staging copy. Roll back on any failure.
    if let Err(e) = fs::create_dir_all(target_data_dir) {
        report.warnings.push(format!(
            "create target data dir {} failed: {e}",
            target_data_dir.display()
        ));
        return report;
    }
    let staging_root = target_data_dir.join(STAGING_DIR_NAME);
    remove_path_best_effort(&staging_root);

    match transfer_whitelist_entries(
        legacy_data_dir,
        target_data_dir,
        &staging_root,
        &present,
        force_copy,
        &mut report.warnings,
    ) {
        Ok(outcome) => {
            report.migrated = true;
            report.entries = outcome.moved_entries;
            cleanup_after_success(
                legacy_data_dir,
                target_data_dir,
                &staging_root,
                &outcome.copied_sources,
                &mut report,
            );
        }
        Err(()) => {
            // Legacy originals were either never touched or renamed back above; staging
            // is discarded and `.migration-done` is never written.
            remove_path_best_effort(&staging_root);
        }
    }

    // 4. Shell preferences live outside `legacy_data_dir`.
    migrate_shell_config(legacy_config_dir, target_config_dir, &mut report);

    // 5. Legacy WebView2 cache is removed only after backend data actually migrated.
    if report.migrated
        && let Some(webview) = legacy_webview_dir
        && webview.exists()
    {
        let target_webview = target_data_dir.join("webview");
        let safe = !paths_equal(webview, &target_webview)
            && !is_ancestor_path(webview, &target_webview)
            && !is_ancestor_path(webview, target_data_dir)
            && !is_ancestor_path(webview, legacy_data_dir);
        if safe {
            // Best effort: a locked cache file must never block application startup.
            remove_path_best_effort(webview);
        }
    }

    report
}

struct TransferOutcome {
    moved_entries: Vec<String>,
    /// Legacy source paths that still exist because they were copied, not renamed.
    copied_sources: Vec<PathBuf>,
}

/// Returns `Err(())` after rolling back any entries already placed into target.
fn transfer_whitelist_entries(
    legacy_data_dir: &Path,
    target_data_dir: &Path,
    staging_root: &Path,
    present: &[&'static str],
    force_copy: bool,
    warnings: &mut Vec<String>,
) -> Result<TransferOutcome, ()> {
    // `(dst, src)` for direct renames so failure can move them back to legacy.
    let mut direct_renames: Vec<(PathBuf, PathBuf)> = Vec::new();
    // `(dst, src)` for staged copies placed in target (legacy `src` still intact).
    let mut staged_placed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut copied_sources: Vec<PathBuf> = Vec::new();
    let mut moved_entries: Vec<String> = Vec::new();
    let had_migrated_from = target_data_dir.join(FILE_MIGRATED_FROM).exists();

    let mut attempt = || -> Result<(), String> {
        for &name in present {
            let src = legacy_data_dir.join(name);
            let dst = target_data_dir.join(name);
            let meta = fs::symlink_metadata(&src)
                .map_err(|e| format!("stat {} failed: {e}", src.display()))?;
            if is_reparse_or_symlink(&meta) {
                return Err(format!(
                    "refusing symlink/reparse point in legacy data: {}",
                    src.display()
                ));
            }
            if is_ancestor_path(&src, target_data_dir) {
                return Err(format!(
                    "target {} is nested inside source {}; refusing to move",
                    target_data_dir.display(),
                    src.display()
                ));
            }

            let mut renamed_directly = false;
            if !force_copy {
                // Windows `rename` cannot replace an existing directory; an empty
                // pre-created `logs/` in target is safe to remove first.
                remove_empty_dir(&dst);
                match fs::rename(&src, &dst) {
                    Ok(()) => {
                        direct_renames.push((dst.clone(), src.clone()));
                        renamed_directly = true;
                    }
                    Err(_) => {
                        // Cross-volume (`C:` -> `D:`) or locked target: use copy path.
                    }
                }
            }

            if !renamed_directly {
                if fs::create_dir_all(staging_root).is_err() {
                    return Err(format!(
                        "create staging dir {} failed",
                        staging_root.display()
                    ));
                }
                let staging_item = staging_root.join(name);
                remove_path_best_effort(&staging_item);
                copy_tree(&src, &staging_item)
                    .map_err(|e| format!("stage copy {} failed: {e}", src.display()))?;
                let src_measure = measure_tree(&src)
                    .map_err(|e| format!("measure source {} failed: {e}", src.display()))?;
                let staged_measure = measure_tree(&staging_item).map_err(|e| {
                    format!("measure staging {} failed: {e}", staging_item.display())
                })?;
                if src_measure != staged_measure {
                    return Err(format!(
                        "verification mismatch for {name}: source {:?} vs staged {:?}",
                        src_measure, staged_measure
                    ));
                }
                remove_empty_dir(&dst);
                fs::rename(&staging_item, &dst).map_err(|e| {
                    format!(
                        "place staged {} into {} failed: {e}",
                        staging_item.display(),
                        dst.display()
                    )
                })?;
                staged_placed.push((dst.clone(), src.clone()));
                copied_sources.push(src);
            }
            moved_entries.push(name.to_string());
        }

        // Persist markers before deleting any legacy byte so `whorl-store` can
        // rewrite embedded old paths and restarts never re-run over a clean target.
        let migrated_from = format!("{}\n", legacy_data_dir.to_string_lossy());
        fs::write(target_data_dir.join(FILE_MIGRATED_FROM), migrated_from).map_err(|e| {
            format!(
                "write {} failed: {e}",
                target_data_dir.join(FILE_MIGRATED_FROM).display()
            )
        })?;
        fs::write(target_data_dir.join(FILE_MIGRATION_DONE), b"").map_err(|e| {
            format!(
                "write {} failed: {e}",
                target_data_dir.join(FILE_MIGRATION_DONE).display()
            )
        })?;
        Ok(())
    };

    match attempt() {
        Ok(()) => Ok(TransferOutcome {
            moved_entries,
            copied_sources,
        }),
        Err(reason) => {
            warnings.push(format!(
                "migration aborted, legacy data preserved: {reason}"
            ));
            remove_path_best_effort(staging_root);

            // Roll back direct renames into their original legacy paths.
            for (dst, src) in direct_renames.into_iter().rev() {
                if let Err(e) = fs::rename(&dst, &src) {
                    warnings.push(format!(
                        "rollback rename {} -> {} failed: {e}",
                        dst.display(),
                        src.display()
                    ));
                }
            }
            // Remove our verified copies from target only while legacy original exists.
            for (dst, src) in staged_placed.into_iter().rev() {
                if src.exists() {
                    remove_path_best_effort(&dst);
                }
            }
            let _ = fs::remove_file(target_data_dir.join(FILE_MIGRATION_DONE));
            if !had_migrated_from {
                let _ = fs::remove_file(target_data_dir.join(FILE_MIGRATED_FROM));
            }
            Err(())
        }
    }
}

fn cleanup_after_success(
    legacy_data_dir: &Path,
    target_data_dir: &Path,
    staging_root: &Path,
    copied_sources: &[PathBuf],
    report: &mut MigrationReport,
) {
    for src in copied_sources {
        let before = measure_tree(src).map_or(0, |(_, bytes)| bytes);
        let removed = if src.is_dir() {
            fs::remove_dir_all(src)
        } else {
            fs::remove_file(src)
        };
        match removed {
            Ok(()) => report.freed_bytes += before,
            Err(e) => {
                let after = measure_tree(src).map_or(before, |(_, bytes)| bytes);
                report.freed_bytes += before.saturating_sub(after);
                report
                    .warnings
                    .push(format!("remove legacy {} failed: {e}", src.display()));
            }
        }
    }

    for lock_name in LEGACY_LOCK_FILES {
        let lock_path = legacy_data_dir.join(lock_name);
        if let Ok(meta) = fs::symlink_metadata(&lock_path)
            && meta.is_file()
            && fs::remove_file(&lock_path).is_ok()
        {
            report.freed_bytes += meta.len();
        }
    }

    // Never remove the install root that contains `<install>\data`, and never call
    // `remove_dir_all` on `legacy_data_dir` itself.
    if !is_ancestor_path(legacy_data_dir, target_data_dir) {
        let _ = fs::remove_dir(legacy_data_dir);
    }
    remove_path_best_effort(staging_root);
}

fn migrate_shell_config(
    legacy_config_dir: Option<&Path>,
    target_config_dir: &Path,
    report: &mut MigrationReport,
) {
    let Some(legacy_dir) = legacy_config_dir else {
        return;
    };
    if paths_equal(legacy_dir, target_config_dir) {
        return;
    }
    let src = legacy_dir.join(SHELL_CONFIG_FILE);
    let dst = target_config_dir.join(SHELL_CONFIG_FILE);
    if dst.exists() {
        return;
    }
    let Ok(meta) = fs::symlink_metadata(&src) else {
        return;
    };
    if !meta.is_file() || is_reparse_or_symlink(&meta) {
        return;
    }

    if let Err(e) = fs::create_dir_all(target_config_dir) {
        report.warnings.push(format!(
            "create target config dir {} failed: {e}",
            target_config_dir.display()
        ));
        return;
    }
    let tmp = target_config_dir.join(format!(
        ".{SHELL_CONFIG_FILE}.migrate-{}.tmp",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);

    let copied = fs::copy(&src, &tmp);
    let verified = match copied {
        Ok(n) if n == meta.len() => {
            matches!(fs::symlink_metadata(&tmp), Ok(m) if m.len() == meta.len())
        }
        Ok(n) => {
            report.warnings.push(format!(
                "copy {} wrote {n} bytes, expected {}",
                src.display(),
                meta.len()
            ));
            false
        }
        Err(e) => {
            report
                .warnings
                .push(format!("copy {} failed: {e}", src.display()));
            false
        }
    };
    if !verified {
        let _ = fs::remove_file(&tmp);
        return;
    }

    if dst.exists() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if let Err(e) = fs::rename(&tmp, &dst) {
        report.warnings.push(format!(
            "rename {} to {} failed: {e}",
            tmp.display(),
            dst.display()
        ));
        let _ = fs::remove_file(&tmp);
        return;
    }

    report.config_migrated = true;
    match fs::remove_file(&src) {
        Ok(()) => report.freed_bytes += meta.len(),
        Err(e) => report.warnings.push(format!(
            "remove legacy config {} failed: {e}",
            src.display()
        )),
    }
    let _ = fs::remove_dir(legacy_dir);
}

fn target_is_initialized(target_data_dir: &Path) -> bool {
    ["main-store.json", "kernel", "profiles", FILE_MIGRATION_DONE]
        .iter()
        .any(|name| target_data_dir.join(name).exists())
}

/// Commits the user-data layout. Remaining legacy kernels are retried independently.
pub const FILE_LAYOUT_MIGRATION_DONE: &str = ".layout-v2-done";

/// Migrates Windows installs onto the split layout:
/// - user data (`main-store*`, `profiles`, `logs`, ...) lives in `target_data_dir` (`%LOCALAPPDATA%\Whorl`);
/// - managed kernels live in `kernel_dir` (`<install>\kernel`).
///
/// Sources handled:
/// 1. `install_data_dir` (`<install>\data`) from the intermediate install-dir build.
/// 2. `target_data_dir/kernel` left behind by pre-`<install>\data` builds.
///
/// Kernels from both locations are moved per version directory into `kernel_dir`. User data
/// from `install_data_dir` is authoritative: any pre-existing leftover data in `target_data_dir`
/// is moved into a sibling backup directory before being replaced.
#[must_use]
pub fn migrate_to_user_data_and_install_kernel(
    install_data_dir: &Path,
    target_data_dir: &Path,
    kernel_dir: &Path,
    legacy_config_dir: Option<&Path>,
    legacy_webview_dir: Option<&Path>,
) -> MigrationReport {
    migrate_layout_inner(
        install_data_dir,
        target_data_dir,
        kernel_dir,
        legacy_config_dir,
        legacy_webview_dir,
        false,
    )
}

fn migrate_layout_inner(
    install_data_dir: &Path,
    target_data_dir: &Path,
    kernel_dir: &Path,
    legacy_config_dir: Option<&Path>,
    legacy_webview_dir: Option<&Path>,
    force_copy: bool,
) -> MigrationReport {
    let mut report = MigrationReport::default();
    if is_ancestor_path(install_data_dir, target_data_dir)
        || is_ancestor_path(target_data_dir, install_data_dir)
        || is_ancestor_path(kernel_dir, target_data_dir)
        || is_ancestor_path(target_data_dir, kernel_dir)
    {
        report.warnings.push(format!(
            "unsafe data/kernel directory nesting; skipped layout migration (data={}, kernel={}, install_data={})",
            target_data_dir.display(),
            kernel_dir.display(),
            install_data_dir.display()
        ));
        return report;
    }

    let kernel_sources = [
        install_data_dir.join("kernel"),
        target_data_dir.join("kernel"),
    ];
    let pending_kernels = |src: &Path| dir_has_entries(src) && !paths_equal(src, kernel_dir);
    let move_kernels = |report: &mut MigrationReport| {
        for src in &kernel_sources {
            if pending_kernels(src) {
                move_kernel_subdirs(src, kernel_dir, force_copy, report);
            }
        }
    };
    let done_marker = target_data_dir.join(FILE_LAYOUT_MIGRATION_DONE);
    if done_marker.is_file() {
        // Older builds also committed this marker when only the user data succeeded.
        move_kernels(&mut report);
        return report;
    }

    let mut install_user_items = Vec::new();
    if !paths_equal(install_data_dir, target_data_dir) {
        for &name in USER_DATA_ITEMS {
            match fs::symlink_metadata(install_data_dir.join(name)) {
                Ok(_) => install_user_items.push(name),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    report.block_startup = true;
                    report
                        .warnings
                        .push(format!("cannot inspect legacy {name}: {e}"));
                    return report;
                }
            }
        }
    }

    if install_user_items.is_empty() && !kernel_sources.iter().any(|src| pending_kernels(src)) {
        migrate_shell_config(
            legacy_config_dir,
            &target_data_dir.join("shell-config"),
            &mut report,
        );
        return report;
    }

    if let Err(e) = fs::create_dir_all(target_data_dir) {
        report.block_startup = true;
        report.warnings.push(format!(
            "create target data dir {} failed: {e}",
            target_data_dir.display()
        ));
        return report;
    }

    move_kernels(&mut report);

    if !install_user_items.is_empty() {
        if let Err(e) = install_user_data(
            install_data_dir,
            target_data_dir,
            &install_user_items,
            &mut report,
        ) {
            report.block_startup = true;
            report
                .warnings
                .push(format!("user data migration failed: {e}"));
            return report;
        }
        cleanup_empty_legacy_data(install_data_dir, &mut report);
    } else if !kernel_sources.iter().any(|src| pending_kernels(src))
        && let Err(e) = fs::write(&done_marker, b"")
    {
        report
            .warnings
            .push(format!("write layout marker failed: {e}"));
    }

    migrate_shell_config(
        legacy_config_dir,
        &target_data_dir.join("shell-config"),
        &mut report,
    );

    if report.migrated
        && let Some(webview) = legacy_webview_dir
        && webview.exists()
    {
        let target_webview = target_data_dir.join("webview");
        let safe = !paths_equal(webview, &target_webview)
            && !is_ancestor_path(webview, &target_webview)
            && !is_ancestor_path(webview, target_data_dir)
            && !is_ancestor_path(webview, install_data_dir);
        if safe {
            remove_path_best_effort(webview);
        }
    }

    report
}

// Keep the originals until every item and both markers have been installed.
// A fresh directory per attempt also preserves backups after an interrupted upgrade.
fn install_user_data(
    src: &Path,
    dst: &Path,
    names: &[&str],
    report: &mut MigrationReport,
) -> io::Result<()> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let backup = dst.join(format!(".pre-layout-backup-{}-{stamp}", std::process::id()));
    fs::create_dir(&backup)?;
    let staging = backup.join(".staging");
    let mut replaced = Vec::new();
    let mut installed = Vec::new();
    let attempt = (|| -> io::Result<()> {
        fs::create_dir(&staging)?;
        for name in names {
            let source = src.join(name);
            let staged = staging.join(name);
            copy_tree(&source, &staged)?;
            if !same_tree(&source, &staged)? {
                return Err(io::Error::other(format!("verification failed for {name}")));
            }
        }
        fs::write(
            staging.join(FILE_MIGRATED_FROM),
            format!("{}\n", src.display()),
        )?;
        fs::write(staging.join(FILE_LAYOUT_MIGRATION_DONE), b"")?;
        for name in names
            .iter()
            .copied()
            .chain([FILE_MIGRATED_FROM, FILE_LAYOUT_MIGRATION_DONE])
        {
            let target = dst.join(name);
            if target.try_exists()? {
                if name == FILE_LAYOUT_MIGRATION_DONE
                    || is_reparse_or_symlink(&fs::symlink_metadata(&target)?)
                {
                    return Err(io::Error::other(format!(
                        "unexpected target {}",
                        target.display()
                    )));
                }
                fs::rename(&target, backup.join(name))?;
                replaced.push(name);
            }
            fs::rename(staging.join(name), &target)?;
            installed.push(name);
        }
        Ok(())
    })();
    if let Err(e) = attempt {
        for name in installed.into_iter().rev() {
            if let Err(err) = fs::rename(dst.join(name), staging.join(name)) {
                report
                    .warnings
                    .push(format!("rollback {name} failed: {err}"));
            }
        }
        for name in replaced.into_iter().rev() {
            if let Err(err) = fs::rename(backup.join(name), dst.join(name)) {
                report.warnings.push(format!(
                    "restore {name} from {} failed: {err}",
                    backup.display()
                ));
            }
        }
        remove_path_best_effort(&staging);
        remove_empty_dir(&backup);
        return Err(e);
    }
    remove_empty_dir(&staging);
    if replaced.is_empty() {
        remove_empty_dir(&backup);
    } else {
        report.warnings.push(format!(
            "pre-existing data backed up to {}",
            backup.display()
        ));
    }
    report.migrated = true;
    for name in names {
        report.entries.push((*name).to_owned());
        if let Err(e) = remove_entry_path(&src.join(name)) {
            report
                .warnings
                .push(format!("old copy of {name} retained: {e}"));
        }
    }
    Ok(())
}

fn same_tree(left: &Path, right: &Path) -> io::Result<bool> {
    use std::io::Read;
    let a = fs::symlink_metadata(left)?;
    let b = fs::symlink_metadata(right)?;
    if is_reparse_or_symlink(&a) || is_reparse_or_symlink(&b) || a.file_type() != b.file_type() {
        return Ok(false);
    }
    if a.is_dir() {
        let mut count = 0;
        for entry in fs::read_dir(left)? {
            let entry = entry?;
            if !same_tree(&entry.path(), &right.join(entry.file_name()))? {
                return Ok(false);
            }
            count += 1;
        }
        return Ok(count == fs::read_dir(right)?.count());
    }
    if !a.is_file() || a.len() != b.len() {
        return Ok(false);
    }
    let mut first = fs::File::open(left)?;
    let mut second = fs::File::open(right)?;
    let mut x = vec![0; 64 * 1024];
    let mut y = vec![0; x.len()];
    loop {
        let n = first.read(&mut x)?;
        if n == 0 {
            return Ok(second.read(&mut y)? == 0);
        }
        second.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

const USER_DATA_ITEMS: &[&str] = &[
    "main-store.json",
    "main-store.json.previous",
    "main-store.key.dpapi",
    "main-store.key",
    "risk-events.json",
    "runtime.json",
    "browser-window.ico",
    "client-versions.json",
    "extension-versions.json",
    "profiles",
    "logs",
    "archives",
    "plugins",
    "extensions",
    "shell-config",
];

fn dir_has_entries(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|mut rd| rd.next().is_some())
        .unwrap_or(false)
}

fn move_entry(src: &Path, dst: &Path, force_copy: bool) -> std::io::Result<()> {
    if !force_copy && fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_tree(src, dst)?;
    if !same_tree(src, dst)? {
        return Err(io::Error::other("copied tree content mismatch"));
    }
    if src.is_dir() {
        fs::remove_dir_all(src)
    } else {
        fs::remove_file(src)
    }
}

fn move_kernel_subdirs(
    src_root: &Path,
    kernel_dir: &Path,
    force_copy: bool,
    report: &mut MigrationReport,
) {
    let Ok(rd) = fs::read_dir(src_root) else {
        return;
    };
    for ent in rd.flatten() {
        let src = ent.path();
        let name = ent.file_name();
        let dst = kernel_dir.join(&name);
        if let Ok(meta) = fs::symlink_metadata(&src)
            && is_reparse_or_symlink(&meta)
        {
            report
                .warnings
                .push(format!("skip symlink kernel entry {}", src.display()));
            continue;
        }
        if paths_equal(&src, &dst) {
            continue;
        }
        if fs::symlink_metadata(&dst).is_ok() {
            if !matches!(same_tree(&src, &dst), Ok(true)) {
                report.warnings.push(format!(
                    "kernel contents differ or cannot be verified, kept {}",
                    src.display()
                ));
                continue;
            }
            match remove_entry_path(&src) {
                Ok(bytes) => report.freed_bytes += bytes,
                Err(e) => report.warnings.push(format!(
                    "remove duplicate kernel {} failed: {e}",
                    src.display()
                )),
            }
            continue;
        }
        if let Err(e) = fs::create_dir_all(kernel_dir) {
            report.warnings.push(format!(
                "create kernel root {} failed: {e}",
                kernel_dir.display()
            ));
            return;
        }
        match move_entry(&src, &dst, force_copy) {
            Ok(()) => {
                report.migrated = true;
            }
            Err(e) => {
                report.warnings.push(format!(
                    "move kernel {} -> {} failed: {e}",
                    src.display(),
                    dst.display()
                ));
            }
        }
    }
    let _ = fs::remove_dir(src_root);
}

fn remove_entry_path(p: &Path) -> std::io::Result<u64> {
    let bytes = measure_tree(p).map_or(0, |(_, b)| b);
    if p.is_dir() {
        fs::remove_dir_all(p)?;
    } else {
        fs::remove_file(p)?;
    }
    Ok(bytes)
}

fn cleanup_empty_legacy_data(install_data_dir: &Path, report: &mut MigrationReport) {
    let _ = fs::remove_file(install_data_dir.join(".migration-done"));
    for lock_name in LEGACY_LOCK_FILES {
        let p = install_data_dir.join(lock_name);
        if let Ok(meta) = fs::metadata(&p)
            && meta.is_file()
        {
            report.freed_bytes += meta.len();
            let _ = fs::remove_file(p);
        }
    }
    let _ = fs::remove_dir(install_data_dir);
}

fn remove_empty_dir(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_dir(path);
    }
}

fn remove_path_best_effort(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() && !is_reparse_or_symlink(&meta) {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Recursively copies regular files and directories without following symlinks.
fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if is_reparse_or_symlink(&meta) {
        return Err(io::Error::other(format!(
            "refusing symlink/reparse point {}",
            src.display()
        )));
    }
    if meta.is_file() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let copied = fs::copy(src, dst)?;
        if copied != meta.len() {
            return Err(io::Error::other(format!(
                "short copy for {}: {copied} of {} bytes",
                src.display(),
                meta.len()
            )));
        }
        let dst_len = fs::symlink_metadata(dst)?.len();
        if dst_len != meta.len() {
            return Err(io::Error::other(format!(
                "size mismatch after copy for {}: {dst_len} != {}",
                dst.display(),
                meta.len()
            )));
        }
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        return Ok(());
    }
    Err(io::Error::other(format!(
        "unsupported special file {}",
        src.display()
    )))
}

/// Counts `(regular_file_count, total_file_bytes)` without following symlinks.
fn measure_tree(path: &Path) -> io::Result<(u64, u64)> {
    let meta = fs::symlink_metadata(path)?;
    if is_reparse_or_symlink(&meta) {
        return Err(io::Error::other(format!(
            "refusing symlink/reparse point {}",
            path.display()
        )));
    }
    if meta.is_file() {
        return Ok((1, meta.len()));
    }
    if meta.is_dir() {
        let mut files = 0u64;
        let mut bytes = 0u64;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let (f, b) = measure_tree(&entry.path())?;
            files += f;
            bytes += b;
        }
        return Ok((files, bytes));
    }
    Err(io::Error::other(format!(
        "unsupported special file {}",
        path.display()
    )))
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    let ca = comparable_components(a);
    let cb = comparable_components(b);
    ca.len() == cb.len() && ca.iter().zip(&cb).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

/// True when `descendant` is strictly inside `ancestor` (component-wise compare).
fn is_ancestor_path(ancestor: &Path, descendant: &Path) -> bool {
    let ca = comparable_components(ancestor);
    let cb = comparable_components(descendant);
    ca.len() < cb.len() && ca.iter().zip(&cb).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn comparable_components(path: &Path) -> Vec<String> {
    resolved_absolute(path)
        .components()
        .map(|c| match c {
            Component::Prefix(p) => p.as_os_str().to_string_lossy().to_lowercase(),
            Component::RootDir => "/".to_string(),
            Component::CurDir => ".".to_string(),
            Component::ParentDir => "..".to_string(),
            Component::Normal(s) => s.to_string_lossy().to_lowercase(),
        })
        .collect()
}

/// Resolves symlinks / 8.3 short names on the deepest existing ancestor, then
/// reattaches non-existing tail components and strips Windows verbatim prefixes.
fn resolved_absolute(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    let mut tail: Vec<OsString> = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(canon) = fs::canonicalize(cur) {
            let mut out = strip_verbatim(&canon);
            for part in tail.iter().rev() {
                out.push(part);
            }
            return lexical_normalize(&out);
        }
        match cur.parent() {
            Some(parent) => {
                if let Some(name) = cur.file_name() {
                    tail.push(name.to_os_string());
                }
                cur = parent;
            }
            None => return lexical_normalize(&abs),
        }
    }
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            Self::new_in(&std::env::temp_dir(), label)
        }

        fn new_in(parent: &Path, label: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(
                "whorl-migration-{label}-{}-{nanos}-{id}",
                std::process::id()
            ));
            fs::create_dir(&dir).expect("create fresh test root");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write fixture file");
    }

    fn seed_full_whitelist(legacy: &Path) -> u64 {
        let files: [(&str, &[u8]); 9] = [
            ("main-store.json", b"{\"version\":1,\"root\":\"C:\\\\old\"}"),
            ("main-store.json.previous", b"{\"version\":0}"),
            ("main-store.key.dpapi", b"dpapi-blob-bytes"),
            ("main-store.key", b"plain-key-bytes"),
            ("risk-events.json", b"[{\"kind\":\"warn\"}]"),
            ("runtime.json", b"{\"pid\":1234}"),
            ("browser-window.ico", b"\x00\x00\x01\x00icon-bytes"),
            ("client-versions.json", b"{\"chromium\":\"131\"}"),
            ("extension-versions.json", b"{\"ext\":\"1.0\"}"),
        ];
        let mut total = 0u64;
        for (name, body) in files {
            write_file(&legacy.join(name), body);
            total += body.len() as u64;
        }

        let nested: [(&str, &[u8]); 8] = [
            ("kernel/chrome/chrome.exe", b"fake-chrome-binary"),
            ("kernel/chrome/icudtl.dat", b"icu-data"),
            ("profiles/profile-1/Preferences", b"{\"prefs\":true}"),
            ("profiles/profile-1/Cache/cache.bin", b"cache-bytes-012345"),
            ("logs/backend-2026.log", b"log line 1\nlog line 2\n"),
            ("archives/old-export.zip", b"zip-bytes"),
            ("plugins/custom/plugin.js", b"console.log('hi')"),
            ("extensions/ext-1/manifest.json", b"{\"name\":\"ext\"}"),
        ];
        for (rel, body) in nested {
            write_file(&legacy.join(rel), body);
            total += body.len() as u64;
        }
        total
    }

    fn assert_all_whitelist_in(target: &Path) {
        for &name in DATA_WHITELIST {
            assert!(
                target.join(name).exists(),
                "expected {name} to exist in target"
            );
        }
        assert_eq!(
            fs::read(target.join("kernel/chrome/chrome.exe")).unwrap(),
            b"fake-chrome-binary"
        );
        assert_eq!(
            fs::read(target.join("profiles/profile-1/Cache/cache.bin")).unwrap(),
            b"cache-bytes-012345"
        );
        assert_eq!(
            fs::read(target.join("main-store.key.dpapi")).unwrap(),
            b"dpapi-blob-bytes"
        );
    }

    #[test]
    fn cross_drive_force_copy_migrates_verifies_and_cleans_everything() {
        let tmp = TestDir::new("cross-drive");
        let legacy = tmp.path().join("c-drive").join("Whorl");
        let legacy_cfg = tmp.path().join("roaming").join("io.whorl.desktop");
        let legacy_webview = tmp
            .path()
            .join("local")
            .join("io.whorl.desktop")
            .join("EBWebView");
        let target = tmp.path().join("d-drive").join("Whorl").join("data");
        let target_cfg = target.join("shell-config");

        let data_bytes = seed_full_whitelist(&legacy);
        write_file(&legacy.join("main-store.json.lock"), b"lock1");
        write_file(&legacy.join("runtime.json.lock"), b"lock-lock2");
        let config_body = br#"{"minimizeToTray":false,"port":52911}"#;
        write_file(&legacy_cfg.join(SHELL_CONFIG_FILE), config_body);
        write_file(
            &legacy_webview.join("Default/Cache/f_0001"),
            b"webview-cache",
        );

        let report = migrate_legacy_data_inner(
            &legacy,
            Some(&legacy_cfg),
            Some(&legacy_webview),
            &target,
            &target_cfg,
            true,
        );

        assert!(report.migrated, "report: {report:?}");
        assert!(report.config_migrated, "report: {report:?}");
        assert!(
            report.warnings.is_empty(),
            "warnings: {:?}",
            report.warnings
        );
        assert_eq!(report.entries.len(), DATA_WHITELIST.len());
        assert_all_whitelist_in(&target);

        let marker = fs::read_to_string(target.join(FILE_MIGRATED_FROM)).unwrap();
        assert_eq!(marker, format!("{}\n", legacy.to_string_lossy()));
        assert!(target.join(FILE_MIGRATION_DONE).is_file());
        assert!(!target.join(STAGING_DIR_NAME).exists());

        assert_eq!(
            fs::read(target_cfg.join(SHELL_CONFIG_FILE)).unwrap(),
            config_body
        );

        assert!(
            !legacy.exists(),
            "legacy data dir should be removed once empty"
        );
        assert!(!legacy_cfg.exists(), "empty legacy config dir removed");
        assert!(
            !legacy_webview.exists(),
            "legacy WebView2 cache should be removed"
        );

        let expected_freed = data_bytes
            + b"lock1".len() as u64
            + b"lock-lock2".len() as u64
            + config_body.len() as u64;
        assert_eq!(report.freed_bytes, expected_freed);

        // Second run is a no-op (idempotent).
        let second = migrate_legacy_data(
            &legacy,
            Some(&legacy_cfg),
            Some(&legacy_webview),
            &target,
            &target_cfg,
        );
        assert!(!second.migrated);
        assert!(!second.config_migrated);
    }

    #[test]
    fn nested_default_install_dir_keeps_executables_and_binaries_untouched() {
        for force_copy in [false, true] {
            let tmp = TestDir::new("nested-install");
            let install = tmp.path().join("Whorl");
            let legacy = install.clone();
            let target = install.join("data");

            // NSIS / installer payload sharing the install root. On Windows the
            // case-insensitive filesystem aliases `Whorl.exe` and `whorl.exe`.
            write_file(&install.join("Whorl.exe"), b"shell-exe");
            if !cfg!(windows) {
                write_file(&install.join("whorl.exe"), b"backend-exe");
            }
            write_file(&install.join("uninstall.exe"), b"uninstaller-exe");
            write_file(&install.join("whorl.dll"), b"dll-bytes");
            write_file(&install.join("binaries/whorl.exe"), b"sidecar-exe");

            let data_bytes = seed_full_whitelist(&legacy);
            write_file(&legacy.join("main-store.json.lock"), b"lock");

            // Target already exists with a non-whitelist file; `logs` in target is
            // pre-created and empty to prove empty dirs merge instead of failing.
            write_file(&target.join("preexisting.txt"), b"keep-me");
            fs::create_dir_all(target.join("logs")).unwrap();

            let report = migrate_legacy_data_inner(
                &legacy,
                None,
                None,
                &target,
                &target.join("shell-config"),
                force_copy,
            );

            assert!(report.migrated, "force_copy={force_copy}: {report:?}");
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            assert_all_whitelist_in(&target);

            assert_eq!(fs::read(install.join("Whorl.exe")).unwrap(), b"shell-exe");
            if !cfg!(windows) {
                assert_eq!(fs::read(install.join("whorl.exe")).unwrap(), b"backend-exe");
            }
            assert_eq!(
                fs::read(install.join("uninstall.exe")).unwrap(),
                b"uninstaller-exe"
            );
            assert_eq!(fs::read(install.join("whorl.dll")).unwrap(), b"dll-bytes");
            assert_eq!(
                fs::read(install.join("binaries/whorl.exe")).unwrap(),
                b"sidecar-exe"
            );
            assert_eq!(
                fs::read(target.join("preexisting.txt")).unwrap(),
                b"keep-me"
            );
            assert!(install.is_dir(), "install root must never be deleted");

            // Old top-level data gone from install root; nothing recursed into data/.
            assert!(!install.join("main-store.json").exists());
            assert!(!install.join("kernel").exists());
            assert!(!install.join("profiles").exists());
            assert!(
                !target.join("data").exists(),
                "no nested data/data recursion"
            );
            // Same-volume rename relocates blocks without freeing disk space;
            // only copied legacy files and lock files count toward `freed_bytes`.
            let min_expected_freed = if force_copy {
                data_bytes
            } else {
                b"lock".len() as u64
            };
            assert!(report.freed_bytes >= min_expected_freed, "{report:?}");
        }
    }

    #[test]
    fn initialized_target_never_overwrites_and_only_migrates_missing_config() {
        // Case A: target config missing -> migrated separately.
        let tmp = TestDir::new("skip-initialized-a");
        let legacy = tmp.path().join("legacy");
        let target = tmp.path().join("target");
        let legacy_cfg = tmp.path().join("legacy-cfg");
        let target_cfg = target.join("shell-config");
        let legacy_webview = tmp.path().join("EBWebView");

        write_file(&legacy.join("main-store.json"), b"legacy-store");
        write_file(&legacy.join("kernel/chrome.exe"), b"legacy-kernel");
        write_file(&target.join("main-store.json"), b"current-store");
        write_file(&legacy_cfg.join(SHELL_CONFIG_FILE), b"{\"port\":53001}");
        write_file(&legacy_webview.join("cache.bin"), b"wv-cache");

        let report = migrate_legacy_data(
            &legacy,
            Some(&legacy_cfg),
            Some(&legacy_webview),
            &target,
            &target_cfg,
        );
        assert!(!report.migrated);
        assert!(report.config_migrated);
        assert!(report.entries.is_empty());
        assert_eq!(
            fs::read(target.join("main-store.json")).unwrap(),
            b"current-store"
        );
        assert_eq!(
            fs::read(target_cfg.join(SHELL_CONFIG_FILE)).unwrap(),
            b"{\"port\":53001}"
        );
        assert_eq!(
            fs::read(legacy.join("main-store.json")).unwrap(),
            b"legacy-store",
            "legacy data must not be touched when target is initialized"
        );
        assert!(legacy.join("kernel/chrome.exe").exists());
        assert!(legacy_webview.join("cache.bin").exists());
        assert!(!target.join(FILE_MIGRATION_DONE).exists());

        // Case B: target config also present -> config untouched too.
        let tmp2 = TestDir::new("skip-initialized-b");
        let legacy2 = tmp2.path().join("legacy");
        let target2 = tmp2.path().join("target");
        let legacy_cfg2 = tmp2.path().join("legacy-cfg");
        let target_cfg2 = target2.join("shell-config");
        write_file(&legacy2.join("kernel/chrome.exe"), b"kernel");
        write_file(&target2.join("profiles/p/Preferences"), b"prefs");
        write_file(&legacy_cfg2.join(SHELL_CONFIG_FILE), b"old-config");
        write_file(&target_cfg2.join(SHELL_CONFIG_FILE), b"new-config");

        let report2 =
            migrate_legacy_data(&legacy2, Some(&legacy_cfg2), None, &target2, &target_cfg2);
        assert!(!report2.migrated);
        assert!(!report2.config_migrated);
        assert_eq!(
            fs::read(target_cfg2.join(SHELL_CONFIG_FILE)).unwrap(),
            b"new-config"
        );
        assert_eq!(
            fs::read(legacy_cfg2.join(SHELL_CONFIG_FILE)).unwrap(),
            b"old-config"
        );
    }

    #[test]
    fn legacy_without_whitelist_items_skips_without_touching_anything() {
        let tmp = TestDir::new("no-whitelist");
        let legacy = tmp.path().join("Whorl");
        let legacy_cfg = tmp.path().join("cfg");
        let target = tmp.path().join("target");
        let target_cfg = target.join("shell-config");

        write_file(&legacy.join("Whorl.exe"), b"exe");
        write_file(&legacy.join("whorl.exe"), b"backend");
        write_file(&legacy.join("uninstall.exe"), b"uninst");
        write_file(&legacy.join("unrelated-notes.txt"), b"notes");
        write_file(&legacy_cfg.join(SHELL_CONFIG_FILE), b"cfg");

        let report = migrate_legacy_data(&legacy, Some(&legacy_cfg), None, &target, &target_cfg);
        assert_eq!(report, MigrationReport::default());
        assert!(legacy.join("Whorl.exe").exists());
        assert!(legacy.join("whorl.exe").exists());
        assert!(legacy.join("uninstall.exe").exists());
        assert_eq!(
            fs::read(legacy.join("unrelated-notes.txt")).unwrap(),
            b"notes"
        );
        assert_eq!(
            fs::read(legacy_cfg.join(SHELL_CONFIG_FILE)).unwrap(),
            b"cfg"
        );
        assert!(!target.exists(), "skipped migration must not create target");

        // Missing legacy dir also skips cleanly.
        let missing = tmp.path().join("does-not-exist");
        let report_missing = migrate_legacy_data(&missing, None, None, &target, &target_cfg);
        assert!(!report_missing.migrated);
        assert!(!target.exists());
    }

    #[test]
    fn equivalent_legacy_and_target_paths_skip_case_insensitively() {
        let tmp = TestDir::new("same-dir");
        let legacy = tmp.path().join("Whorl");
        write_file(&legacy.join("main-store.json"), b"data");
        let canon = strip_verbatim(&fs::canonicalize(&legacy).unwrap());
        let sep = std::path::MAIN_SEPARATOR;
        let variant = PathBuf::from(format!(
            "{}{sep}WHORL{sep}",
            canon.parent().unwrap().to_string_lossy().to_uppercase(),
        ));
        let report = migrate_legacy_data(&legacy, None, None, &variant, &tmp.path().join("cfg"));
        assert!(!report.migrated);
        assert_eq!(
            fs::read(legacy.join("main-store.json")).unwrap(),
            b"data",
            "same directory must never delete its own contents"
        );
    }

    #[test]
    fn failure_mid_copy_rolls_back_and_preserves_all_legacy_files() {
        let tmp = TestDir::new("rollback");
        let legacy = tmp.path().join("legacy");
        let target = tmp.path().join("target");

        let data_bytes = seed_full_whitelist(&legacy);
        // `logs` is NOT in the target-initialized guard list, and comes after
        // `kernel` and `profiles`, which already got placed before `logs` fails.
        // A non-empty `target/logs` makes `rename(staging/logs, target/logs)` fail
        // on both Windows and Unix.
        write_file(
            &target.join("logs/user-existing.log"),
            b"preexisting-user-log",
        );

        let report = migrate_legacy_data_inner(
            &legacy,
            None,
            None,
            &target,
            &target.join("shell-config"),
            true,
        );

        assert!(
            !report.migrated,
            "failed migration must report migrated=false"
        );
        assert!(!report.warnings.is_empty());
        assert_eq!(report.freed_bytes, 0);

        assert!(!target.join(FILE_MIGRATION_DONE).exists());
        assert!(!target.join(FILE_MIGRATED_FROM).exists());
        assert!(!target.join(STAGING_DIR_NAME).exists());

        // Pre-existing target data untouched.
        assert_eq!(
            fs::read(target.join("logs/user-existing.log")).unwrap(),
            b"preexisting-user-log"
        );
        // Rolled-back items must not remain stranded in target to trigger the
        // `target_is_initialized` guard on next startup.
        assert!(!target.join("main-store.json").exists());
        assert!(!target.join("kernel").exists());
        assert!(!target.join("profiles").exists());

        // Every legacy byte still present.
        assert_all_whitelist_in(&legacy);
        assert_eq!(report.warnings.len(), 1);
        let (_, measured) = measure_tree(&legacy).unwrap();
        assert_eq!(measured, data_bytes);

        // Once conflict is removed, a retry succeeds cleanly.
        fs::remove_dir_all(target.join("logs")).unwrap();
        let retry = migrate_legacy_data_inner(
            &legacy,
            None,
            None,
            &target,
            &target.join("shell-config"),
            true,
        );
        assert!(retry.migrated, "retry report: {retry:?}");
        assert_all_whitelist_in(&target);
    }

    #[test]
    fn same_volume_rename_failure_still_rolls_back_direct_renames() {
        // With `force_copy = false`, early whitelist entries (`main-store.json`)
        // succeed via `fs::rename` (when target is on same volume) or staging copy;
        // either way a later failure restores them to legacy.
        let tmp = TestDir::new("rollback-rename");
        let legacy = tmp.path().join("legacy");
        let target = tmp.path().join("target");
        seed_full_whitelist(&legacy);
        write_file(&target.join("extensions/blocker.txt"), b"keep");

        let report =
            migrate_legacy_data(&legacy, None, None, &target, &target.join("shell-config"));
        assert!(!report.migrated);
        assert!(!target.join("main-store.json").exists());
        assert!(!target.join("kernel").exists());
        assert_all_whitelist_in(&legacy);
        assert_eq!(
            fs::read(target.join("extensions/blocker.txt")).unwrap(),
            b"keep"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_inside_whitelist_aborts_copy_without_deleting_legacy() {
        use std::os::unix::fs::symlink;
        let tmp = TestDir::new("symlink");
        let legacy = tmp.path().join("legacy");
        let outside = tmp.path().join("outside");
        let target = tmp.path().join("target");
        write_file(&outside.join("secret.txt"), b"secret");
        write_file(&legacy.join("main-store.json"), b"store");
        symlink(&outside, legacy.join("profiles")).unwrap();

        let report =
            migrate_legacy_data_inner(&legacy, None, None, &target, &target.join("cfg"), true);
        assert!(!report.migrated);
        assert!(outside.join("secret.txt").exists());
        assert_eq!(fs::read(legacy.join("main-store.json")).unwrap(), b"store");
    }

    #[test]
    fn layout_migration_moves_install_data_to_local_app_data_and_kernels_to_install_kernel() {
        for force_copy in [false, true] {
            let tmp = TestDir::new("layout-split");
            let install = tmp.path().join("install");
            let install_data = install.join("data");
            let target = tmp.path().join("LocalAppData").join("Whorl");
            let kernel_dir = install.join("kernel");

            write_file(&install_data.join("main-store.json"), b"install-store");
            write_file(&install_data.join("main-store.key.dpapi"), b"key-bytes");
            write_file(&install_data.join("profiles/p1/Preferences"), b"{\"a\":1}");
            write_file(
                &install_data.join("kernel/chrome-159/chrome.exe"),
                b"install-kernel",
            );
            write_file(
                &install_data.join("kernel/chrome-158/chrome.exe"),
                b"old-kernel",
            );
            write_file(&target.join("kernel/chrome-157/chrome.exe"), b"c-kernel");
            // Conflicting leftover store in C: must be backed up, not silently lost.
            write_file(&target.join("main-store.json"), b"stale-c-store");
            write_file(&target.join("main-store.json.lock"), b"lock");
            write_file(&install_data.join("main-store.json.lock"), b"lock");
            write_file(&install_data.join(".migration-done"), b"");

            let report =
                migrate_layout_inner(&install_data, &target, &kernel_dir, None, None, force_copy);
            assert!(report.migrated, "force_copy={force_copy}: {report:?}");
            assert_eq!(
                fs::read(target.join("main-store.json")).unwrap(),
                b"install-store"
            );
            assert_eq!(
                fs::read(target.join("profiles/p1/Preferences")).unwrap(),
                b"{\"a\":1}"
            );
            assert!(target.join(FILE_LAYOUT_MIGRATION_DONE).is_file());
            assert!(!target.join("kernel").exists());
            assert_eq!(
                fs::read(kernel_dir.join("chrome-159/chrome.exe")).unwrap(),
                b"install-kernel"
            );
            assert_eq!(
                fs::read(kernel_dir.join("chrome-158/chrome.exe")).unwrap(),
                b"old-kernel"
            );
            assert_eq!(
                fs::read(kernel_dir.join("chrome-157/chrome.exe")).unwrap(),
                b"c-kernel"
            );
            assert!(
                fs::read_dir(&target).unwrap().flatten().any(|e| e
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".pre-layout-backup-")),
                "stale target store must be preserved in a backup dir"
            );
            assert!(!install_data.join("main-store.json").exists());
            assert!(!install_data.join("main-store.json.lock").exists());
            assert!(!install_data.join(".migration-done").exists());

            let second =
                migrate_layout_inner(&install_data, &target, &kernel_dir, None, None, force_copy);
            assert!(!second.migrated);
            assert!(second.warnings.is_empty(), "{:?}", second.warnings);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "set WHORL_TEST_OTHER_VOLUME to a writable directory on another volume than TEMP"]
    fn layout_upgrade_across_real_windows_volumes() {
        let other = std::env::var_os("WHORL_TEST_OTHER_VOLUME").expect("second volume required");
        let user = TestDir::new("user");
        let install = TestDir::new_in(Path::new(&other), "install");
        // A distinct drive letter alone does not rule out aliases of the same volume.
        let probe = user.path().join("probe");
        fs::create_dir(&probe).unwrap();
        let err = fs::rename(&probe, install.path().join("probe")).unwrap_err();
        assert_eq!(
            err.raw_os_error(),
            Some(17),
            "expected ERROR_NOT_SAME_DEVICE"
        );

        let src = install.path().join("data");
        let dst = user.path().join("Whorl");
        let kernel = install.path().join("kernel");
        let profile = "profiles/p1/Default/Preferences";
        let binary = "v159/chrome.exe";
        let prefs = vec![0x5a; 131_073];
        write_file(&src.join("main-store.json"), b"install-store");
        write_file(&src.join("main-store.key.dpapi"), b"test-key");
        write_file(&src.join(profile), &prefs);
        write_file(&dst.join("main-store.json"), b"previous-store");
        write_file(&dst.join("kernel").join(binary), b"test-kernel");
        write_file(&install.path().join("Whorl.exe"), b"keep");

        let upgrade = || migrate_to_user_data_and_install_kernel(&src, &dst, &kernel, None, None);
        let report = upgrade();
        assert!(report.migrated && !report.block_startup, "{report:?}");
        assert_eq!(
            fs::read(dst.join("main-store.json")).unwrap(),
            b"install-store"
        );
        assert_eq!(
            fs::read(dst.join("main-store.key.dpapi")).unwrap(),
            b"test-key"
        );
        assert_eq!(fs::read(dst.join(profile)).unwrap(), prefs);
        assert_eq!(fs::read(kernel.join(binary)).unwrap(), b"test-kernel");
        assert_eq!(fs::read(install.path().join("Whorl.exe")).unwrap(), b"keep");
        assert!(!src.join("main-store.json").exists());
        assert!(!src.join("main-store.key.dpapi").exists());
        assert!(!src.join(profile).exists());
        assert!(!dst.join("kernel").exists());
        assert!(dst.join(FILE_LAYOUT_MIGRATION_DONE).is_file());
        assert_eq!(
            fs::read_to_string(dst.join(FILE_MIGRATED_FROM))
                .unwrap()
                .trim(),
            src.to_string_lossy()
        );
        let backup = fs::read_dir(&dst)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".pre-layout-backup-")
            })
            .expect("backup of conflicting user data");
        assert_eq!(
            fs::read(backup.join("main-store.json")).unwrap(),
            b"previous-store"
        );
        assert_eq!(upgrade(), MigrationReport::default());
    }

    #[test]
    fn layout_commit_failure_restores_originals_and_blocks_startup_until_retry() {
        let tmp = TestDir::new("layout-rollback");
        let src = tmp.path().join("install/data");
        let target = tmp.path().join("target");
        let kernel = tmp.path().join("install/kernel");
        write_file(&src.join("main-store.json"), b"new");
        write_file(&src.join("main-store.key.dpapi"), b"key");
        write_file(&src.join("profiles/a/Preferences"), b"prefs");
        write_file(&target.join("main-store.json"), b"old");
        write_file(&target.join(FILE_MIGRATED_FROM), b"previous");
        // Force the last rename to fail after both store and profile have been placed.
        let marker = target.join(FILE_LAYOUT_MIGRATION_DONE);
        fs::create_dir(&marker).unwrap();
        let failed = migrate_layout_inner(&src, &target, &kernel, None, None, false);
        assert!(failed.block_startup);
        assert!(!failed.migrated);
        assert_eq!(fs::read(target.join("main-store.json")).unwrap(), b"old");
        assert_eq!(
            fs::read(target.join(FILE_MIGRATED_FROM)).unwrap(),
            b"previous"
        );
        assert!(!target.join("profiles").exists());
        assert!(!target.join("main-store.key.dpapi").exists());
        assert_eq!(fs::read(src.join("main-store.json")).unwrap(), b"new");
        assert_eq!(fs::read(src.join("main-store.key.dpapi")).unwrap(), b"key");
        assert_eq!(
            fs::read(src.join("profiles/a/Preferences")).unwrap(),
            b"prefs"
        );
        fs::remove_dir(&marker).unwrap();
        let retried = migrate_layout_inner(&src, &target, &kernel, None, None, false);
        assert!(retried.migrated && !retried.block_startup);
        assert_eq!(fs::read(target.join("main-store.json")).unwrap(), b"new");
        assert!(marker.is_file());
    }

    #[test]
    fn layout_preserves_source_kernel_if_target_is_partial_or_differs() {
        for incomplete in [true, false] {
            let tmp = TestDir::new("layout-kernel-conflict");
            let src = tmp.path().join("install/data");
            let target = tmp.path().join("target");
            let kernel = tmp.path().join("install/kernel");
            write_file(&src.join("kernel/v/chrome.exe"), b"good");
            write_file(&src.join("kernel/v/data.pak"), b"data");
            if incomplete {
                write_file(&kernel.join("v/chrome.exe"), b"good");
            } else {
                write_file(&kernel.join("v/chrome.exe"), b"oops");
                write_file(&kernel.join("v/data.pak"), b"data");
            }
            let report = migrate_layout_inner(&src, &target, &kernel, None, None, false);
            assert!(!report.warnings.is_empty());
            assert_eq!(fs::read(src.join("kernel/v/chrome.exe")).unwrap(), b"good");
            assert!(src.join("kernel/v/data.pak").exists());
            assert!(!target.join(FILE_LAYOUT_MIGRATION_DONE).exists());
        }
    }

    #[test]
    fn layout_retries_pending_kernels_without_replacing_migrated_user_data() {
        for force_copy in [false, true] {
            let tmp = TestDir::new("layout-kernel-retry");
            let src = tmp.path().join("install/data");
            let target = tmp.path().join("target");
            let kernel = tmp.path().join("install/kernel");
            write_file(&src.join("main-store.json"), b"initial");
            write_file(&src.join("kernel/v1/chrome.exe"), b"one");
            write_file(&target.join("kernel/v2/chrome.exe"), b"two");
            // A file in place of the kernel root makes both moves fail.
            write_file(&kernel, b"blocked");
            let upgrade = || migrate_layout_inner(&src, &target, &kernel, None, None, force_copy);
            let first = upgrade();
            assert!(first.migrated && !first.block_startup && !first.warnings.is_empty());
            assert!(target.join(FILE_LAYOUT_MIGRATION_DONE).is_file());
            assert_eq!(
                fs::read(target.join("main-store.json")).unwrap(),
                b"initial"
            );

            write_file(&target.join("main-store.json"), b"updated");
            write_file(&src.join("main-store.json"), b"stale");
            fs::remove_file(&kernel).unwrap();
            let retry = upgrade();
            assert!(retry.migrated && retry.warnings.is_empty(), "{retry:?}");
            assert_eq!(fs::read(kernel.join("v1/chrome.exe")).unwrap(), b"one");
            assert_eq!(fs::read(kernel.join("v2/chrome.exe")).unwrap(), b"two");
            assert_eq!(
                fs::read(target.join("main-store.json")).unwrap(),
                b"updated"
            );
            assert_eq!(fs::read(src.join("main-store.json")).unwrap(), b"stale");
            assert_eq!(upgrade(), MigrationReport::default());
        }
    }

    #[test]
    fn layout_migration_cleans_duplicate_target_kernel_without_touching_data() {
        let tmp = TestDir::new("layout-dup-kernel");
        let install_data = tmp.path().join("install").join("data");
        let target = tmp.path().join("LocalAppData").join("Whorl");
        let kernel_dir = tmp.path().join("install").join("kernel");

        write_file(&kernel_dir.join("chrome-159/chrome.exe"), b"good-kernel");
        write_file(&target.join("kernel/chrome-159/chrome.exe"), b"good-kernel");

        let report = migrate_layout_inner(&install_data, &target, &kernel_dir, None, None, false);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(!target.join("kernel").exists());
        assert_eq!(
            fs::read(kernel_dir.join("chrome-159/chrome.exe")).unwrap(),
            b"good-kernel"
        );
    }

    #[test]
    fn webview_cache_cleanup_respects_ancestor_and_path_guards() {
        // When legacy_webview_dir IS target_data_dir/webview, never delete it.
        let tmp = TestDir::new("webview-guard");
        let legacy = tmp.path().join("legacy");
        let target = tmp.path().join("target");
        write_file(&legacy.join("main-store.json"), b"store");
        write_file(&target.join("webview/keep.txt"), b"in-use-webview");

        let report = migrate_legacy_data(
            &legacy,
            None,
            Some(&target.join("webview")),
            &target,
            &target.join("cfg"),
        );
        assert!(report.migrated);
        assert!(target.join("webview/keep.txt").exists());
    }
}
