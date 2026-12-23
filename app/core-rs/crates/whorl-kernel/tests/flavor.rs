//! aliasmode-chromium 159 迁移的 flavor 识别、参数契约、清单与下载后缀测试。

use std::path::Path;

use whorl_kernel::{
    ENV_KERNEL_FLAVOR, Entry, KernelFlavor, KernelMeta, Opts, PLATFORM_LINUX, PLATFORM_MACOS,
    PLATFORM_WINDOWS, TARGET_LINUX_X64, TARGET_MACOS_ARM64, TARGET_MACOS_X64, TARGET_WINDOWS_X64,
    args, detect_flavor_from_path, detect_flavor_with_env, download, entries_for, explain,
    explain_all, explain_all_for, explain_for, manifest_entries, select_entry_for_target,
};
use whorl_model::{Proxy, Window};

fn w(os: &str) -> Window {
    let mut w = whorl_model::defaults::default_window_fingerprint(os);
    w.id = "flavor-test".into();
    w.name = "flavor-test".into();
    w.seed = 880303;
    w
}

fn has(args: &[String], needle: &str) -> bool {
    args.iter()
        .any(|a| a == needle || a.starts_with(&format!("{needle}=")))
}

// ---------------------------------------------------------------------------------------------
// KernelFlavor detection
// ---------------------------------------------------------------------------------------------

#[test]
fn flavor_env_override_wins() {
    let p = Path::new("/x/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome");
    let env = |k: &str| {
        if k == ENV_KERNEL_FLAVOR {
            "stock".to_string()
        } else {
            String::new()
        }
    };
    assert_eq!(detect_flavor_with_env(p, env), KernelFlavor::Stock);
    // 非法 env 回落路径启发式。
    let env_bad = |_: &str| "bogus".to_string();
    assert_eq!(detect_flavor_with_env(p, env_bad), KernelFlavor::Adryfish);
}

#[test]
fn flavor_kernel_json_wins_over_path_heuristics() {
    let tmp = tempfile::tempdir().unwrap();
    // macOS .app: kernel.json 位于安装目录（可执行文件上三级）。
    let app_dir = tmp
        .path()
        .join("aliasmode-chromium-159.0.8154.34-macos-arm64");
    let bin = app_dir.join("Chromium.app/Contents/MacOS/Chromium");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"macho").unwrap();
    std::fs::write(app_dir.join("kernel.json"), r#"{"flavor":"adryfish"}"#).unwrap();
    assert_eq!(detect_flavor_from_path(&bin), KernelFlavor::Adryfish);

    // kernel.json 的 flavor 覆盖目录名（目录名看起来像 aliasmode）。
    let tmp2 = tempfile::tempdir().unwrap();
    let bin2 = tmp2.path().join("aliasmode-159").join("chrome");
    std::fs::create_dir_all(bin2.parent().unwrap()).unwrap();
    std::fs::write(&bin2, b"elf").unwrap();
    std::fs::write(
        tmp2.path().join("aliasmode-159/kernel.json"),
        r#"{"flavor":"stock"}"#,
    )
    .unwrap();
    assert_eq!(detect_flavor_from_path(&bin2), KernelFlavor::Stock);
}

#[test]
fn flavor_path_heuristics() {
    let env_empty = |_: &str| String::new();
    for (path, want) in [
        (
            "/opt/aliasmode-chromium-159.0.8154.34-linux-x64/chrome",
            KernelFlavor::AliasModeChromium,
        ),
        ("/opt/apostate/chrome", KernelFlavor::AliasModeChromium),
        (
            "/vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome",
            KernelFlavor::Adryfish,
        ),
        ("/vendor/adryfish/chrome", KernelFlavor::Adryfish),
        (
            "/vendor/fingerprint-chromium/chrome",
            KernelFlavor::Adryfish,
        ),
        (
            "C:\\ms-playwright\\chromium-1200\\chrome-win\\chrome.exe",
            KernelFlavor::Stock,
        ),
        (
            "/ms-playwright/chromium-1200/chrome-linux/chrome",
            KernelFlavor::Stock,
        ),
        (
            "/ms-playwright/chromium-1200/chrome-mac/Chromium.app/Contents/MacOS/Chromium",
            KernelFlavor::Stock,
        ),
        (
            "C:\\Program Files\\Google Chrome\\Application\\chrome.exe",
            KernelFlavor::Stock,
        ),
        (
            "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
            KernelFlavor::Stock,
        ),
        ("/some/unknown/dir/chrome", KernelFlavor::AliasModeChromium),
    ] {
        assert_eq!(
            detect_flavor_with_env(Path::new(path), env_empty),
            want,
            "{path}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// args
// ---------------------------------------------------------------------------------------------

#[test]
fn aliasmode_args_match_contract() {
    let win = w("windows");
    let o = Opts {
        flavor: KernelFlavor::AliasModeChromium,
        host_platform: "windows".to_string(),
        headless: true,
        ..Opts::default()
    };
    let a = args(&win, None, whorl_kernel::Mode::Core, &o);
    assert!(has(&a, "--fingerprint"));
    assert!(has(&a, "--fingerprint-platform=windows"));
    assert!(has(&a, "--fingerprint-locale=en-US") || has(&a, "--fingerprint-locale"));
    assert!(
        a.iter().any(|x| x.starts_with("--fingerprint-timezone=")),
        "{a:?}"
    );
    assert!(has(&a, "--fingerprint-hardware-concurrency"));
    assert!(has(&a, "--fingerprint-device-memory"));
    assert!(has(&a, "--fingerprint-webrtc-udp=block"));
    assert!(has(&a, "--headless=new"));
    for forbidden in [
        "--disable-spoofing",
        "--fingerprint-brand",
        "--fingerprint-brand-version",
        "--fingerprint-platform-version",
        "--fingerprint-memory",
        "--lang",
        "--accept-lang",
        "--timezone",
        "--fingerprint-noise",
    ] {
        assert!(
            !a.iter()
                .any(|x| x == forbidden || x.starts_with(&format!("{forbidden}="))),
            "aliasmode 不应输出 {forbidden}: {a:?}"
        );
    }
    // 绝不出现 =false / =true 形式的 noise。
    assert!(!a.iter().any(|x| x.starts_with("--fingerprint-noise=")));
    // 屏幕尺寸默认不下发。
    assert!(!a.iter().any(|x| x.starts_with("--fingerprint-screen-")));

    // noise opt-in 只输出裸开关。
    let noisy = args(
        &win,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            fingerprint_noise: true,
            ..Opts::default()
        },
    );
    assert!(noisy.iter().any(|x| x == "--fingerprint-noise"));
    assert!(!noisy.iter().any(|x| x.starts_with("--fingerprint-noise=")));
}

#[test]
fn aliasmode_enforces_host_persona_alignment() {
    let mac_win = w("macos");
    let a = args(
        &mac_win,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "windows".into(),
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-platform=windows"), "{a:?}");
    assert!(!has(&a, "--fingerprint-platform=macos"));

    let win_mac = w("windows");
    let a = args(
        &win_mac,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "macos".into(),
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-platform=macos"), "{a:?}");
    let win_linux = w("windows");
    let a = args(
        &win_linux,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-platform=windows"), "{a:?}");
}

#[test]
fn aliasmode_screen_only_when_explicit_and_valid() {
    let win = w("windows");
    let small = args(
        &win,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            screen_width: 100,
            screen_height: 100,
            ..Opts::default()
        },
    );
    assert!(!small.iter().any(|x| x.starts_with("--fingerprint-screen-")));

    let valid = args(
        &win,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            screen_width: 1920,
            screen_height: 1080,
            ..Opts::default()
        },
    );
    assert!(has(&valid, "--fingerprint-screen-width=1920"));
    assert!(has(&valid, "--fingerprint-screen-height=1080"));
}

#[test]
fn aliasmode_webrtc_udp_block_and_never_direct() {
    let mut win = w("windows");
    win.web_rtc = "webRtcProxy".into();
    let p = Proxy {
        protocol: "http".into(),
        host: "192.0.2.10".into(),
        port: 8080,
        ..Proxy::default()
    };
    let a = args(
        &win,
        Some(&p),
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-webrtc-udp=block"));
    assert!(
        !a.iter()
            .any(|x| x.contains("fingerprint-webrtc-udp=direct"))
    );

    let mut real = w("windows");
    real.web_rtc = "webRtcReal".into();
    let a = args(
        &real,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            ..Opts::default()
        },
    );
    assert!(!a.iter().any(|x| x.starts_with("--fingerprint-webrtc-udp=")));
}

#[test]
fn explain_is_flavor_aware_and_preserves_legacy() {
    let flags = [
        "--fingerprint-locale=fr-FR",
        "--fingerprint-timezone=Europe/Paris",
        "--fingerprint-device-memory=8",
        "--fingerprint-screen-width=1920",
        "--fingerprint-screen-height=1080",
        "--fingerprint-webrtc-udp=block",
        "--fingerprint-noise",
        "--fingerprint-explain",
        "--headless=new",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect::<Vec<_>>();
    let native = explain_for(KernelFlavor::AliasModeChromium, &flags);
    for row in &native {
        assert!(row.live, "aliasmode 应生效: {row:?}");
        assert_ne!(row.note, "标准 Chromium 开关");
    }
    assert!(native.iter().all(|r| !r.note.contains("无效")));
    // 旧 Adryfish 说明逐字保持不变。
    let legacy = explain(&flags);
    assert_eq!(legacy, explain_for(KernelFlavor::Adryfish, &flags));
    assert!(
        !legacy
            .iter()
            .find(|r| r.name == "fingerprint-locale")
            .unwrap()
            .live
    );
    // explain_all_for(aliasmode) 也把原生开关标 live。
    let all = explain_all_for(KernelFlavor::AliasModeChromium);
    for name in [
        "fingerprint-locale",
        "fingerprint-timezone",
        "fingerprint-device-memory",
        "fingerprint-screen-width",
        "fingerprint-screen-height",
        "fingerprint-webrtc-udp",
        "fingerprint-noise",
        "fingerprint-explain",
        "headless",
    ] {
        assert!(
            all.iter().find(|r| r.name == name).is_some_and(|r| r.live),
            "{name}"
        );
    }
    assert_eq!(explain_all().len(), 59);
}

#[test]
fn adryfish_flavor_keeps_legacy_args() {
    let win = w("windows");
    let o = Opts {
        flavor: KernelFlavor::Adryfish,
        headless: true,
        ..Opts::default()
    };
    let core = args(&win, None, whorl_kernel::Mode::Core, &o);
    let compat = args(&win, None, whorl_kernel::Mode::Compat, &o);
    assert!(has(&core, "--fingerprint-memory=8"));
    assert!(has(&compat, "--fingerprint-device-memory=8"));
    assert!(has(&core, "--timezone"));
    assert!(
        !core
            .iter()
            .any(|x| x.starts_with("--fingerprint-device-memory"))
    );
    assert!(
        core.iter()
            .any(|x| x.starts_with("--fingerprint-platform-version="))
    );
    assert!(compat.iter().any(|x| x.starts_with("--fingerprint-noise=")));
}

#[test]
fn stock_flavor_has_no_fingerprint_flags() {
    let win = w("windows");
    let ext = tempfile::tempdir().unwrap().path().join("whorl-inject-ext");
    let a = args(
        &win,
        None,
        whorl_kernel::Mode::Core,
        &Opts {
            flavor: KernelFlavor::Stock,
            headless: true,
            user_data_dir: std::path::PathBuf::from("/tmp/stock-profile"),
            extension_dir: ext,
            ..Opts::default()
        },
    );
    assert!(!a.iter().any(|x| x.contains("fingerprint")), "{a:?}");
    assert!(!a.iter().any(|x| x == "--disable-spoofing"));
    assert!(!a.iter().any(|x| x == "--load-extension"));
    assert!(a.iter().any(|x| x == "--headless=new"));
    assert!(
        a.iter().any(|x| x == "--user-data-dir=/tmp/stock-profile"),
        "{a:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------------------------

#[test]
fn manifest_has_four_verified_159_targets() {
    let all = manifest_entries();
    assert_eq!(all.len(), 4);
    let base = "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.34-aliasmode.1/";
    for (target, archive, sha, size, dir, exec, platform) in [
        (
            TARGET_WINDOWS_X64,
            "aliasmode-chromium-159.0.8154.34-windows-x64.zip",
            "eb6eb8dc1f11d728f7e4546fefd3433e23e367878c203ab4f2099a41d113b9c3",
            214_909_917,
            "aliasmode-chromium-159.0.8154.34-windows-x64",
            "chrome.exe",
            PLATFORM_WINDOWS,
        ),
        (
            TARGET_LINUX_X64,
            "aliasmode-chromium-159.0.8154.34-linux-x64.tar.zst",
            "bbc9a86fe2a0632fa79ba898e8834ec75769222c6bb31cee49191e2c3b864982",
            175_301_010,
            "aliasmode-chromium-159.0.8154.34-linux-x64",
            "chrome",
            PLATFORM_LINUX,
        ),
        (
            TARGET_MACOS_ARM64,
            "aliasmode-chromium-159.0.8154.34-macos-arm64.zip",
            "03e4fb374a39159ed83cfc8248cec119ad94cc5669d3f33a3e99aa5f1da2f04c",
            167_691_557,
            "aliasmode-chromium-159.0.8154.34-macos-arm64",
            "Chromium.app/Contents/MacOS/Chromium",
            PLATFORM_MACOS,
        ),
        (
            TARGET_MACOS_X64,
            "aliasmode-chromium-159.0.8154.34-macos-x64.zip",
            "efb777e3dcaf9692bc6c79ff627b39380421ca18a0145631056bb2c65a2b7cd8",
            177_481_569,
            "aliasmode-chromium-159.0.8154.34-macos-x64",
            "Chromium.app/Contents/MacOS/Chromium",
            PLATFORM_MACOS,
        ),
    ] {
        let e: &Entry = select_entry_for_target(&all, Some("159.0.8154.34"), target)
            .unwrap_or_else(|| panic!("missing {target}"));
        assert_eq!(e.version, "159.0.8154.34");
        assert_eq!(e.url, format!("{base}{archive}"));
        assert_eq!(e.sha256, sha);
        assert_eq!(e.size_bytes, size);
        assert_eq!(e.dir_name, dir);
        assert_eq!(e.exec_rel_path, exec);
        assert_eq!(e.platform, platform);
        assert_eq!(e.published_at, "2026-11-29");
        assert_eq!(e.min_major, 159);
        assert_eq!(e.kind_type, "chrome");
        assert!(e.sha256.len() == 64 && e.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    assert!(select_entry_for_target(&all, Some("150.0.7871.186"), TARGET_WINDOWS_X64).is_none());
}

#[test]
fn kernel_meta_serializes_flavor() {
    let meta = KernelMeta {
        version: "159.0.8154.34".into(),
        sha256: "ab".repeat(32),
        size_bytes: 1,
        installed_at: "2026-12-23T00:00:00Z".into(),
        dir_name: "aliasmode-chromium-159.0.8154.34-windows-x64".into(),
        url: "https://example.com/a.zip".into(),
        flavor: KernelFlavor::AliasModeChromium.to_string(),
    };
    let raw = serde_json::to_string(&meta).unwrap();
    assert!(raw.contains("\"flavor\":\"aliasmode-chromium\""), "{raw}");
    let back: KernelMeta = serde_json::from_str(&raw).unwrap();
    assert_eq!(back, meta);
}

// ---------------------------------------------------------------------------------------------
// download .tar.zst routing
// ---------------------------------------------------------------------------------------------

#[test]
fn tar_zst_suffix_is_routed_to_zstd_extractor() {
    // 不存在的文件走 tar.zst 分支时，错误来自 tar 解压链路（tar 解压失败 / 找不到 tar），
    // 而不是"不认识的归档格式"。
    let tmp = tempfile::tempdir().unwrap();
    let bad = tmp.path().join("bad.tar.zst");
    std::fs::write(&bad, b"not a zstd tar").unwrap();
    let err =
        download::extract_archive(&bad, &tmp.path().join("out")).expect_err("坏 tar.zst 必须报错");
    let msg = err.to_string();
    assert!(
        !msg.contains("不认识的归档格式"),
        "tar.zst 应走 zstd 分支: {msg}"
    );
    assert!(
        msg.starts_with("tar 解压失败") || msg.contains("需要系统 tar"),
        "unexpected: {msg}"
    );
}

#[test]
fn tar_zst_extracts_when_system_tar_supports_zstd() {
    let tmp = tempfile::tempdir().unwrap();
    let top = "aliasmode-chromium-159.0.8154.34-linux-x64";
    let src = tmp.path().join(top);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("chrome"), b"kernel-binary\n").unwrap();
    let archive = tmp.path().join("k.tar.zst");
    let st = std::process::Command::new("tar")
        .arg("--zstd")
        .arg("-cf")
        .arg(&archive)
        .arg("-C")
        .arg(tmp.path())
        .arg(top)
        .status();
    match st {
        Ok(s) if s.success() => {}
        other => {
            eprintln!("系统 tar 不支持 --zstd（{other:?}），跳过 tar.zst 解压用例");
            return;
        }
    }
    let out = tmp.path().join("out");
    let got = download::extract_tar_zst(&archive, &out).expect("extract tar.zst");
    assert_eq!(got.file_name().unwrap().to_string_lossy(), top);
    assert_eq!(
        std::fs::read(got.join("chrome")).unwrap(),
        b"kernel-binary\n"
    );
}

#[test]
fn entries_for_flavor_platforms_are_consistent() {
    assert_eq!(entries_for("windows").len(), 1);
    assert_eq!(entries_for("linux").len(), 1);
    assert_eq!(entries_for("macos").len(), 2);
}
