//! Manager 内核热发现与 macOS `.app` 帮助文案测试。

use std::fs;
use std::path::{Path, PathBuf};

use whorl_launcher::Manager;
use whorl_launcher::kernelpath::{kernel_search_help_for, resolve_kernel_for_home};

fn plant_macos_kernel(home: &Path, ver_dir: &str) -> PathBuf {
    let exe = home
        .join("kernel")
        .join(ver_dir)
        .join("Chromium.app")
        .join("Contents")
        .join("MacOS")
        .join("Chromium");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"macho-binary").unwrap();
    exe
}

#[test]
fn resolve_kernel_for_home_uses_given_home_and_finds_macos_app() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data-home");
    let want = plant_macos_kernel(&home, "aliasmode-chromium-159.0.8154.34-macos-arm64");
    let got = resolve_kernel_for_home(&home.to_string_lossy());
    assert_eq!(got, want);
}

#[test]
fn manager_hot_discovers_kernel_after_new_and_set_kernel_path() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();

    // 1) 构造时 <home>/kernel 已有内核 → 即使不传 kernel_path、不设 WHORL_HOME 也能按传入 home 命中。
    let pre = plant_macos_kernel(&home, "aliasmode-chromium-159.0.8154.34-macos-arm64");
    let m = Manager::new(&home, "");
    assert_eq!(m.kernel_path(), pre);

    // 2) 构造后才有新内核：缓存路径失效时 effective_kernel_path 自动热发现。
    let home2 = tmp.path().join("home2");
    fs::create_dir_all(&home2).unwrap();
    let m2 = Manager::new(&home2, tmp.path().join("missing-old-chrome"));
    assert_eq!(
        m2.effective_kernel_path(),
        tmp.path().join("missing-old-chrome")
    );
    let fresh = plant_macos_kernel(&home2, "aliasmode-chromium-160.0.1-macos-arm64");
    assert_eq!(m2.effective_kernel_path(), fresh);
    // 已写回缓存。
    assert_eq!(m2.kernel_path(), fresh);

    // 3) set_kernel_path("") 清空后重新热发现。
    m2.set_kernel_path("");
    assert_eq!(m2.effective_kernel_path(), fresh);
}

#[test]
fn macos_kernel_search_help_uses_bundle_exec_path() {
    let help = kernel_search_help_for("macos", "/repo", "/home/data");
    assert!(help.contains("未找到指纹内核（Chromium）"), "{help}");
    assert!(
        help.contains("Chromium.app/Contents/MacOS/Chromium"),
        "{help}"
    );
    assert!(
        !help.contains("*Chromium）") && !help.contains("*Chromium\n"),
        "{help}"
    );
}
