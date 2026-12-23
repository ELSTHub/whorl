use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;
use whorl_store::paths::{
    DataDirSource, LEGACY_DATA_DIR_NAMES, LEGACY_USERDATA_NAMES, MigrateReason, PORTABLE_MARKER,
    ResolveInput, TargetOs, migrate_into_target, migrate_legacy_for_data_dir,
    migrate_legacy_user_data, migrate_named_user_data, resolve_data_dir,
};

fn base_input() -> ResolveInput {
    ResolveInput {
        target_os: TargetOs::Linux,
        ..ResolveInput::default()
    }
}

fn paths(p: &Path) -> PathBuf {
    p.to_path_buf()
}

#[test]
fn override_wins_over_everything() {
    let tmp = tempdir().unwrap();
    let exe_dir = tmp.path().join("exe");
    fs::create_dir_all(&exe_dir).unwrap();
    fs::write(exe_dir.join(PORTABLE_MARKER), b"").unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("app").join("core-rs")).unwrap();
    fs::write(repo.join("start.sh"), b"").unwrap();
    fs::write(repo.join("app").join("core-rs").join("Cargo.toml"), b"").unwrap();

    let input = ResolveInput {
        override_dir: Some(paths(&tmp.path().join("override"))),
        env_whorl_home: Some(paths(&tmp.path().join("env"))),
        exe_dir: Some(exe_dir),
        repo_root: Some(repo),
        home: Some(paths(&tmp.path().join("home"))),
        ..base_input()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.path, tmp.path().join("override"));
    assert_eq!(r.source, DataDirSource::Override);
}

#[test]
fn env_home_wins_over_portable_and_repo() {
    let tmp = tempdir().unwrap();
    let exe_dir = tmp.path().join("exe");
    fs::create_dir_all(&exe_dir).unwrap();
    fs::write(exe_dir.join(PORTABLE_MARKER), b"").unwrap();
    let input = ResolveInput {
        override_dir: Some(PathBuf::new()),
        env_whorl_home: Some(paths(&tmp.path().join("env"))),
        exe_dir: Some(exe_dir),
        repo_root: None,
        ..base_input()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.path, tmp.path().join("env"));
    assert_eq!(r.source, DataDirSource::EnvHome);
}

#[test]
fn portable_marker_uses_exe_dir_data() {
    let tmp = tempdir().unwrap();
    let exe_dir = tmp.path().join("portable");
    fs::create_dir_all(&exe_dir).unwrap();
    fs::write(exe_dir.join(PORTABLE_MARKER), b"1").unwrap();

    let input = ResolveInput {
        exe_dir: Some(exe_dir.clone()),
        repo_root: Some(paths(&tmp.path().join("repo"))),
        home: Some(paths(&tmp.path().join("home"))),
        ..base_input()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.path, exe_dir.join("data"));
    assert_eq!(r.source, DataDirSource::Portable);
}

#[test]
fn dev_repo_without_portable_marker_keeps_repo_data() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("app").join("core-rs")).unwrap();
    fs::write(repo.join("start.sh"), b"").unwrap();
    fs::write(repo.join("app").join("core-rs").join("Cargo.toml"), b"").unwrap();
    let exe_dir = tmp.path().join("exe");
    fs::create_dir_all(&exe_dir).unwrap();

    let input = ResolveInput {
        exe_dir: Some(exe_dir),
        repo_root: Some(repo.clone()),
        home: Some(paths(&tmp.path().join("home"))),
        ..base_input()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.path, repo.join("data"));
    assert_eq!(r.source, DataDirSource::DevRepo);
}

#[test]
fn partial_repo_markers_do_not_trigger_dev_mode() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("start.sh"), b"").unwrap();

    let input = ResolveInput {
        repo_root: Some(repo),
        home: Some(paths(&tmp.path().join("home"))),
        target_os: TargetOs::Linux,
        ..ResolveInput::default()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.source, DataDirSource::Standard);
    assert_eq!(r.path, tmp.path().join("home").join(".local/share/whorl"));
}

#[test]
fn windows_standard_dir_prefers_local_app_data() {
    let input = ResolveInput {
        target_os: TargetOs::Windows,
        local_app_data: Some(PathBuf::from("C:/Users/runner/AppData/Local")),
        app_data: Some(PathBuf::from("C:/Users/runner/AppData/Roaming")),
        home: Some(PathBuf::from("C:/Users/runner")),
        ..ResolveInput::default()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.source, DataDirSource::Standard);
    assert_eq!(r.path, PathBuf::from("C:/Users/runner/AppData/Local/Whorl"));
}

#[test]
fn windows_standard_dir_falls_back_to_app_data_then_home() {
    let input = ResolveInput {
        target_os: TargetOs::Windows,
        app_data: Some(PathBuf::from("C:/Users/runner/AppData/Roaming")),
        ..ResolveInput::default()
    };
    assert_eq!(
        resolve_data_dir(&input).path,
        PathBuf::from("C:/Users/runner/AppData/Roaming/Whorl")
    );
    let input = ResolveInput {
        target_os: TargetOs::Windows,
        home: Some(PathBuf::from("C:/Users/runner")),
        ..ResolveInput::default()
    };
    assert_eq!(
        resolve_data_dir(&input).path,
        PathBuf::from("C:/Users/runner/.whorl")
    );
}

#[test]
fn macos_standard_dir_uses_application_support() {
    let input = ResolveInput {
        target_os: TargetOs::Macos,
        home: Some(PathBuf::from("/Users/runner")),
        ..ResolveInput::default()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.source, DataDirSource::Standard);
    assert_eq!(
        r.path,
        PathBuf::from("/Users/runner/Library/Application Support/Whorl")
    );
}

#[test]
fn linux_standard_dir_prefers_xdg_then_default_local_share() {
    let input = ResolveInput {
        target_os: TargetOs::Linux,
        xdg_data_home: Some(PathBuf::from("/var/xdg")),
        home: Some(PathBuf::from("/home/runner")),
        ..ResolveInput::default()
    };
    assert_eq!(
        resolve_data_dir(&input).path,
        PathBuf::from("/var/xdg/whorl")
    );

    let input = ResolveInput {
        target_os: TargetOs::Linux,
        home: Some(PathBuf::from("/home/runner")),
        ..ResolveInput::default()
    };
    assert_eq!(
        resolve_data_dir(&input).path,
        PathBuf::from("/home/runner/.local/share/whorl")
    );
}

#[test]
fn migrate_target_exists_leaves_both_untouched() {
    let tmp = tempdir().unwrap();
    let app_data = tmp.path();
    let legacy = app_data.join(LEGACY_USERDATA_NAMES[0]);
    let target = app_data.join("whorl-desktop");
    fs::create_dir_all(&legacy).unwrap();
    fs::create_dir_all(&target).unwrap();
    fs::write(legacy.join("m.txt"), b"old").unwrap();
    fs::write(target.join("m.txt"), b"new").unwrap();

    let out = migrate_legacy_user_data(Some(app_data));
    assert!(!out.migrated);
    assert_eq!(out.reason, MigrateReason::TargetExists);
    assert_eq!(out.to, target);
    assert_eq!(out.from, None);
    assert_eq!(fs::read_to_string(legacy.join("m.txt")).unwrap(), "old");
    assert_eq!(fs::read_to_string(target.join("m.txt")).unwrap(), "new");
}

#[test]
fn migrate_moves_first_existing_legacy_and_preserves_contents() {
    let tmp = tempdir().unwrap();
    let app_data = tmp.path();
    let first = app_data.join(LEGACY_USERDATA_NAMES[0]);
    let lower = app_data.join(LEGACY_USERDATA_NAMES[1]);
    fs::create_dir_all(first.join("logs")).unwrap();
    fs::write(
        first.join("logs").join("marker.json"),
        b"{\"m\":\"legacy\"}",
    )
    .unwrap();
    fs::create_dir_all(&lower).unwrap();

    let out = migrate_legacy_user_data(Some(app_data));
    assert!(out.migrated);
    assert_eq!(out.reason, MigrateReason::Migrated);
    assert_eq!(out.from, Some(first.clone()));
    assert_eq!(out.to, app_data.join("whorl-desktop"));
    assert!(out.error.is_none());
    assert!(!first.exists());
    assert_eq!(
        fs::read_to_string(app_data.join("whorl-desktop/logs/marker.json")).unwrap(),
        "{\"m\":\"legacy\"}"
    );
    assert!(lower.exists(), "未被选中的旧目录不应被改动");
}

#[test]
fn migrate_no_legacy_reports_no_op() {
    let tmp = tempdir().unwrap();
    let out = migrate_legacy_user_data(Some(tmp.path()));
    assert!(!out.migrated);
    assert_eq!(out.reason, MigrateReason::NoLegacy);
    assert_eq!(out.to, tmp.path().join("whorl-desktop"));
    assert_eq!(out.from, None);
}

#[test]
fn migrate_invalid_app_data_reports_invalid() {
    for app_data in [None, Some(Path::new(""))] {
        let out = migrate_legacy_user_data(app_data);
        assert!(!out.migrated);
        assert_eq!(out.reason, MigrateReason::Invalid);
        assert!(out.to.as_os_str().is_empty());
    }
    let out = migrate_named_user_data(Some(Path::new("app")), "", LEGACY_USERDATA_NAMES);
    assert_eq!(out.reason, MigrateReason::Invalid);
}

#[test]
fn migrate_rename_failure_is_structured_and_non_panicking() {
    let tmp = tempdir().unwrap();
    let blocker = tmp.path().join("not-a-dir");
    fs::write(&blocker, b"x").unwrap();
    let legacy = tmp.path().join("legacy");
    fs::create_dir_all(&legacy).unwrap();
    let target = blocker.join("sub").join("target");

    let out = migrate_into_target(&target, std::slice::from_ref(&legacy));
    assert!(!out.migrated);
    assert_eq!(out.reason, MigrateReason::RenameFailed);
    assert_eq!(out.from, Some(legacy.clone()));
    assert!(out.error.is_some());
    assert!(legacy.exists(), "失败时旧目录必须保留");
}

#[test]
fn cli_migration_skips_electron_cache_only_legacy_dirs() {
    let tmp = tempdir().unwrap();
    let app_data = tmp.path().join("appdata");
    let base = app_data.join("Whorl");
    for name in LEGACY_USERDATA_NAMES
        .iter()
        .chain(LEGACY_DATA_DIR_NAMES.iter())
    {
        let legacy = app_data.join(name);
        fs::create_dir_all(legacy.join("Cache")).unwrap();
        fs::create_dir_all(legacy.join("Local Storage")).unwrap();
        fs::write(legacy.join("Cache").join("data_0"), b"chromium").unwrap();
    }

    let out = migrate_legacy_for_data_dir(&base, Some(&app_data));
    assert!(!out.migrated);
    assert_eq!(out.reason, MigrateReason::NoLegacy);
    assert!(!base.exists());
    for name in LEGACY_USERDATA_NAMES
        .iter()
        .chain(LEGACY_DATA_DIR_NAMES.iter())
    {
        assert!(app_data.join(name).join("Cache").exists());
    }
}

#[test]
fn cli_migration_moves_legacy_backend_data_dir_with_main_store() {
    let tmp = tempdir().unwrap();
    let app_data = tmp.path().join("appdata");
    let base = app_data.join("Whorl");
    let legacy = app_data.join(LEGACY_DATA_DIR_NAMES[0]);
    fs::create_dir_all(legacy.join("profiles")).unwrap();
    fs::write(legacy.join("main-store.json"), b"{\"iv\":\"x\"}").unwrap();
    fs::write(legacy.join("profiles").join("p.txt"), b"profile").unwrap();

    let out = migrate_legacy_for_data_dir(&base, Some(&app_data));
    assert!(out.migrated);
    assert_eq!(out.reason, MigrateReason::Migrated);
    assert_eq!(out.from, Some(legacy.clone()));
    assert_eq!(out.to, base);
    assert!(!legacy.exists());
    assert!(base.join("main-store.json").is_file());
    assert_eq!(
        fs::read_to_string(base.join("profiles/p.txt")).unwrap(),
        "profile"
    );
}
