use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;
use whorl_store::paths::{
    DataDirSource, PORTABLE_MARKER, ResolveInput, TargetOs, resolve_data_dir,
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
        exe_dir: None,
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
fn windows_install_dir_used_when_writable() {
    let tmp = tempdir().unwrap();
    let install = tmp.path().join("Whorl");
    fs::create_dir_all(install.join("binaries")).unwrap();
    fs::write(install.join("Whorl.exe"), b"exe").unwrap();

    // 1) exe_dir 直接是安装目录（真实探测可写）。
    let input = ResolveInput {
        target_os: TargetOs::Windows,
        exe_dir: Some(install.clone()),
        local_app_data: Some(PathBuf::from("C:/Users/runner/AppData/Local")),
        ..ResolveInput::default()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.source, DataDirSource::InstallDir);
    assert_eq!(r.path, install.join("data"));
    assert!(!install.join("data").exists(), "探测不应留下空 data 目录");

    // 2) exe_dir 是 binaries 且父目录含 Whorl.exe → 规整到安装根。
    let input2 = ResolveInput {
        exe_dir: Some(install.join("binaries")),
        exe_dir_writable: Some(true),
        ..input.clone()
    };
    let r2 = resolve_data_dir(&input2);
    assert_eq!(r2.source, DataDirSource::InstallDir);
    assert_eq!(r2.path, install.join("data"));
}

#[test]
fn windows_install_dir_unwritable_falls_back_to_local_app_data() {
    let tmp = tempdir().unwrap();
    let install = tmp.path().join("ProgramFiles").join("Whorl");
    fs::create_dir_all(&install).unwrap();

    let input = ResolveInput {
        target_os: TargetOs::Windows,
        exe_dir: Some(install.clone()),
        exe_dir_writable: Some(false),
        local_app_data: Some(PathBuf::from("C:/Users/runner/AppData/Local")),
        ..ResolveInput::default()
    };
    let r = resolve_data_dir(&input);
    assert_eq!(r.source, DataDirSource::Standard);
    assert_eq!(r.path, PathBuf::from("C:/Users/runner/AppData/Local/Whorl"));

    // 不存在的安装目录真实探测也不可写 → Standard。
    let input_missing = ResolveInput {
        exe_dir: Some(tmp.path().join("missing").join("Whorl")),
        exe_dir_writable: None,
        ..input
    };
    let r2 = resolve_data_dir(&input_missing);
    assert_eq!(r2.source, DataDirSource::Standard);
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
