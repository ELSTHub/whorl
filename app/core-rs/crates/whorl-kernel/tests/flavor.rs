//! aliasmode-chromium 159 迁移的 flavor 识别、参数契约、清单与下载后缀测试。

use std::path::Path;

use whorl_kernel::{
    ENV_KERNEL_FLAVOR, Entry, KernelFlavor, KernelMeta, Opts, PLATFORM_LINUX, PLATFORM_WINDOWS,
    TARGET_LINUX_X64, TARGET_MACOS_ARM64, TARGET_WINDOWS_X64, args, default_version,
    detect_flavor_from_path, detect_flavor_with_env, download, entries_for, explain, explain_all,
    explain_all_for, explain_for, lookup, manifest_entries, manifest_flavor_for,
    select_entry_for_target,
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
    let env_ok = |k: &str| {
        if k == ENV_KERNEL_FLAVOR {
            "aliasmode-chromium".to_string()
        } else {
            String::new()
        }
    };
    assert_eq!(
        detect_flavor_with_env(p, env_ok),
        KernelFlavor::AliasModeChromium
    );
    // 旧 stock flavor 字符串与非法值不再被解析，忽略后回落 AliasModeChromium。
    let env_stock = |_: &str| "stock".to_string();
    assert_eq!(
        detect_flavor_with_env(p, env_stock),
        KernelFlavor::AliasModeChromium
    );
    let env_bad = |_: &str| "bogus".to_string();
    assert_eq!(
        detect_flavor_with_env(p, env_bad),
        KernelFlavor::AliasModeChromium
    );
}

#[test]
fn flavor_kernel_json_only_accepts_aliasmode() {
    let tmp = tempfile::tempdir().unwrap();
    // macOS .app: kernel.json 位于安装目录（可执行文件上三级）。
    let app_dir = tmp
        .path()
        .join("aliasmode-chromium-159.0.8154.34-macos-arm64");
    let bin = app_dir.join("Chromium.app/Contents/MacOS/Chromium");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"macho").unwrap();
    std::fs::write(
        app_dir.join("kernel.json"),
        r#"{"flavor":"aliasmode-chromium"}"#,
    )
    .unwrap();
    assert_eq!(
        detect_flavor_from_path(&bin),
        KernelFlavor::AliasModeChromium
    );
    // 旧 stock / adryfish flavor 字符串不再被解析，忽略后回落 AliasModeChromium。
    std::fs::write(app_dir.join("kernel.json"), r#"{"flavor":"stock"}"#).unwrap();
    assert_eq!(
        detect_flavor_from_path(&bin),
        KernelFlavor::AliasModeChromium
    );
    std::fs::write(app_dir.join("kernel.json"), r#"{"flavor":"adryfish"}"#).unwrap();
    assert_eq!(
        detect_flavor_from_path(&bin),
        KernelFlavor::AliasModeChromium
    );
}

#[test]
fn flavor_path_always_converges_to_aliasmode() {
    let env_empty = |_: &str| String::new();
    for path in [
        "/opt/aliasmode-chromium-159.0.8154.34-linux-x64/chrome",
        "/opt/apostate/chrome",
        "/vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome",
        "/vendor/adryfish/chrome",
        "/vendor/fingerprint-chromium/chrome",
        "C:\\ms-playwright\\chromium-1200\\chrome-win\\chrome.exe",
        "/ms-playwright/chromium-1200/chrome-linux/chrome",
        "C:\\Program Files\\Google Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "/some/unknown/dir/chrome",
    ] {
        assert_eq!(
            detect_flavor_with_env(Path::new(path), env_empty),
            KernelFlavor::AliasModeChromium,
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
    let a = args(&win, None, &o);
    assert!(has(&a, "--fingerprint"));
    assert!(has(&a, "--fingerprint-platform=windows"));
    assert!(
        a.iter()
            .any(|x| x.starts_with("--fingerprint-locale=") && x.contains(','))
    );
    assert!(
        a.iter().any(|x| x.starts_with("--fingerprint-timezone=")),
        "{a:?}"
    );
    assert!(has(&a, "--fingerprint-hardware-concurrency"));
    assert!(has(&a, "--fingerprint-device-memory"));
    // webRtcProxy（默认）交内核 automatic：省略 fingerprint-webrtc-udp，不硬禁 UDP。
    assert!(!a.iter().any(|x| x.starts_with("--fingerprint-webrtc-udp=")));
    assert!(!has(&a, "--disable-non-proxied-udp"));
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
    // 屏幕尺寸默认按 fpgen 配对下发（与 window-position 同源）。
    let fp = whorl_fpgen::from_window(&win);
    assert!(has(
        &a,
        &format!("--fingerprint-screen-width={}", fp.screen_width)
    ));
    assert!(has(
        &a,
        &format!("--fingerprint-screen-height={}", fp.screen_height)
    ));

    // noise opt-in 只输出裸开关。
    let noisy = args(
        &win,
        None,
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
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-platform=linux"), "{a:?}");
    assert!(!has(&a, "--fingerprint-platform=windows"), "{a:?}");
    // persona 为 linux 时不输出 WebShare Blink feature，避免与 Blink 平台分叉。
    assert!(
        !a.iter()
            .any(|x| x.starts_with("--enable-blink-features=") && x.contains("WebShare")),
        "Linux 宿主不应开启 WebShare: {a:?}"
    );

    // Linux 宿主上即使声明 windows persona 也不下发 WebShare；macOS persona 仍下发。
    let mac_linux = args(
        &w("macos"),
        None,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    );
    assert!(
        has(&mac_linux, "--fingerprint-platform=linux"),
        "{mac_linux:?}"
    );
    assert!(
        !mac_linux
            .iter()
            .any(|x| x.starts_with("--enable-blink-features=") && x.contains("WebShare")),
        "{mac_linux:?}"
    );
    let mac_win_persona = args(
        &w("windows"),
        None,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            host_platform: "macos".into(),
            ..Opts::default()
        },
    );
    assert!(has(&mac_win_persona, "--fingerprint-platform=macos"));
    assert!(
        mac_win_persona
            .iter()
            .any(|x| x.starts_with("--enable-blink-features=") && x.contains("WebShare")),
        "macOS persona 应开启 WebShare: {mac_win_persona:?}"
    );
}

#[test]
fn aliasmode_screen_only_when_explicit_and_valid() {
    let win = w("windows");
    let small = args(
        &win,
        None,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            screen_width: 100,
            screen_height: 100,
            ..Opts::default()
        },
    );
    // 过小的 Opts 覆盖会被忽略，回落到 fpgen 配对尺寸，绝不回推出超出窗口的屏幕。
    let fp = whorl_fpgen::from_window(&win);
    assert!(has(
        &small,
        &format!("--fingerprint-screen-width={}", fp.screen_width)
    ));
    assert!(has(
        &small,
        &format!("--fingerprint-screen-height={}", fp.screen_height)
    ));

    let valid = args(
        &win,
        None,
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
fn aliasmode_webrtc_three_policies_and_locale_list() {
    let mut win = w("windows");
    win.web_rtc = "webRtcProxy".into();
    win.language_view = "ja-JP".into();
    let socks = Proxy {
        protocol: "socks5".into(),
        host: "127.0.0.1".into(),
        port: 7897,
        ..Proxy::default()
    };
    let direct_route = Opts {
        flavor: KernelFlavor::AliasModeChromium,
        route: Some(whorl_kernel::Route {
            mode: "system".into(),
            source: "env:none".into(),
            no_proxy: true,
            ..whorl_kernel::Route::default()
        }),
        ..Opts::default()
    };

    // 1) webRtcProxy：直连和 SOCKS5 代理都不下发 block，让内核 automatic 决定（有候选且不泄露直连 IP）。
    let a = args(&win, None, &direct_route);
    assert!(has(&a, "--no-proxy-server"), "{a:?}");
    assert!(
        !a.iter().any(|x| x.starts_with("--fingerprint-webrtc-udp=")),
        "{a:?}"
    );
    assert!(!has(&a, "--disable-non-proxied-udp"), "{a:?}");
    assert!(has(&a, "--fingerprint-locale=ja-JP,ja"), "{a:?}");

    let a = args(
        &win,
        Some(&socks),
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            ..Opts::default()
        },
    );
    assert!(has(&a, "--proxy-server=socks5://127.0.0.1:7897"), "{a:?}");
    assert!(has(&a, "--disable-quic"), "{a:?}");
    assert!(
        !a.iter().any(|x| x.starts_with("--fingerprint-webrtc-udp=")),
        "{a:?}"
    );
    assert!(!has(&a, "--disable-non-proxied-udp"), "{a:?}");

    // 2) webRtcDisabled：无论直连还是代理，恒 block + UDP 守卫，保证 0 候选。
    let mut disabled = win.clone();
    disabled.web_rtc = "webRtcDisabled".into();
    for (px, o) in [
        (None, direct_route.clone()),
        (
            Some(&socks),
            Opts {
                flavor: KernelFlavor::AliasModeChromium,
                ..Opts::default()
            },
        ),
    ] {
        let a = args(&disabled, px, &o);
        assert!(has(&a, "--fingerprint-webrtc-udp=block"), "{a:?}");
        assert!(has(&a, "--disable-non-proxied-udp"), "{a:?}");
        assert!(
            has(
                &a,
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"
            ),
            "{a:?}"
        );
    }

    // 3) webRtcReal：直连不加任何限制；若走了代理则回落阻断防真实 IP 泄漏。
    let mut real = win.clone();
    real.web_rtc = "webRtcReal".into();
    let a = args(&real, None, &direct_route);
    assert!(
        !a.iter().any(|x| x.starts_with("--fingerprint-webrtc-udp=")),
        "{a:?}"
    );
    assert!(!has(&a, "--disable-non-proxied-udp"), "{a:?}");

    let a = args(
        &real,
        Some(&socks),
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            route: Some(whorl_kernel::Route {
                mode: "system".into(),
                proxy_server: "socks5://127.0.0.1:7897".into(),
                source: "bound-proxy".into(),
                no_proxy: false,
            }),
            ..Opts::default()
        },
    );
    assert!(has(&a, "--fingerprint-webrtc-udp=block"), "{a:?}");
}

#[test]
fn aliasmode_screen_preset_overrides_seed_and_window_size() {
    let mut win = w("windows");
    win.screen_preset = Some("2048x1152".into());
    let o = Opts {
        flavor: KernelFlavor::AliasModeChromium,
        host_platform: "windows".into(),
        headless: true,
        ..Opts::default()
    };
    let a = args(&win, None, &o);
    assert!(has(&a, "--fingerprint-screen-width=2048"), "{a:?}");
    assert!(has(&a, "--fingerprint-screen-height=1152"), "{a:?}");
    assert!(has(&a, "--force-device-scale-factor=1.25"), "{a:?}");
    let exp = whorl_kernel::expected_for(&win);
    assert_eq!((exp.screen_width, exp.screen_height), (2048, 1152));
    assert!((exp.device_pixel_ratio - 1.25).abs() < 1e-9);

    for (preset, sw, sh, dpr, pw, ph) in [
        ("1920x1080", 1920, 1080, "1", 1920, 1080),
        ("2560x1440", 2560, 1440, "1", 2560, 1440),
        ("2048x1152", 2048, 1152, "1.25", 2560, 1440),
        ("3840x2160", 2560, 1440, "1.5", 3840, 2160),
        ("3840x2160@2", 1920, 1080, "2", 3840, 2160),
    ] {
        win.screen_preset = Some(preset.into());
        let a = args(&win, None, &o);
        assert!(
            has(&a, &format!("--fingerprint-screen-width={sw}")),
            "{preset}"
        );
        assert!(
            has(&a, &format!("--fingerprint-screen-height={sh}")),
            "{preset}"
        );
        assert!(
            has(&a, &format!("--force-device-scale-factor={dpr}")),
            "{preset}"
        );
        let fp = whorl_fpgen::from_window(&win);
        assert_eq!(
            whorl_kernel::expected_physical(&win, &fp),
            (pw, ph),
            "{preset} physical"
        );
    }

    // 已移除的 1080p 125% 预设不再生效（回退到 seed 派生屏幕并配对下发宽高与 DPR，不再下发 1536x864 @ 1.25）。
    win.screen_preset = Some("1536x864".into());
    assert_eq!(whorl_fpgen::screen_preset_dims("1536x864"), None);
    let a = args(&win, None, &o);
    let fp = whorl_fpgen::from_window(&win);
    assert!(
        has(
            &a,
            &format!("--fingerprint-screen-width={}", fp.screen_width)
        ),
        "{a:?}"
    );
    assert!(
        has(
            &a,
            &format!("--fingerprint-screen-height={}", fp.screen_height)
        ),
        "{a:?}"
    );
    assert!(!has(&a, "--fingerprint-screen-width=1536"), "{a:?}");
    assert!(!has(&a, "--fingerprint-screen-height=864"), "{a:?}");
    assert!(!has(&a, "--force-device-scale-factor=1.25"), "{a:?}");
    let exp = whorl_kernel::expected_for(&win);
    assert!((exp.screen_width, exp.screen_height) != (1536, 864));

    // None = 按 fpgen 配对下发屏幕宽高与 DPR，避免窗口位置按一套屏幕计算、内核屏幕按另一套抽取而越界。
    win.screen_preset = None;
    let a = args(&win, None, &o);
    let fp = whorl_fpgen::from_window(&win);
    assert!(
        has(
            &a,
            &format!("--fingerprint-screen-width={}", fp.screen_width)
        ),
        "{a:?}"
    );
    assert!(
        has(
            &a,
            &format!("--fingerprint-screen-height={}", fp.screen_height)
        ),
        "{a:?}"
    );
    assert!(
        has(
            &a,
            &format!("--force-device-scale-factor={}", fp.device_pixel_ratio)
        ),
        "{a:?}"
    );
}

#[test]
fn explain_is_flavor_aware() {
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
    // explain 默认 AliasModeChromium。
    let legacy = explain(&flags);
    assert_eq!(legacy, explain_for(KernelFlavor::AliasModeChromium, &flags));
    assert!(
        legacy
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
    assert_eq!(
        explain_all(),
        explain_all_for(KernelFlavor::AliasModeChromium)
    );
}

#[test]
fn flavor_from_str_only_accepts_aliasmode() {
    assert_eq!(
        "aliasmode-chromium".parse::<KernelFlavor>(),
        Ok(KernelFlavor::AliasModeChromium)
    );
    assert!("stock".parse::<KernelFlavor>().is_err());
    assert!(serde_json::from_str::<KernelFlavor>("\"stock\"").is_err());
}

// ---------------------------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------------------------

#[test]
fn manifest_has_verified_defaults_and_legacy_entries() {
    let all = manifest_entries();
    assert_eq!(all.len(), 4);
    assert_eq!(entries_for("windows").len(), 1);
    assert_eq!(entries_for("linux").len(), 1);
    assert!(entries_for("macos").is_empty());
    for (target, archive, sha, size, dir, exec, platform, version) in [
        (
            TARGET_WINDOWS_X64,
            "aliasmode-chromium-159.0.8154.113-windows-x64.zip",
            "dddc9f673a6acae1a00e5880fa202e474288ecaed7069d3ed3080daa28615274",
            215_743_913,
            "aliasmode-chromium-159.0.8154.113-windows-x64",
            "chrome.exe",
            PLATFORM_WINDOWS,
            "159.0.8154.113",
        ),
        (
            TARGET_LINUX_X64,
            "aliasmode-chromium-159.0.8154.113-linux-x64.tar.zst",
            "b9a1c12c79291af87f0292566b69fa5ee208aa37f15a8ce7b509f6960ee25c6e",
            175_288_528,
            "aliasmode-chromium-159.0.8154.113-linux-x64",
            "chrome",
            PLATFORM_LINUX,
            "159.0.8154.113",
        ),
    ] {
        let e: &Entry =
            select_entry_for_target(&all, Some(version), target).expect("default entry");
        assert_eq!(e.version, version);
        assert_eq!(
            e.url,
            format!(
                "https://github.com/aliasmode/aliasmode-chromium/releases/download/v{version}-aliasmode.1/{archive}"
            )
        );
        assert_eq!(e.sha256, sha);
        assert_eq!(e.size_bytes, size);
        assert_eq!(e.dir_name, dir);
        assert_eq!(e.exec_rel_path, exec);
        assert_eq!(e.platform, platform);
    }
    assert_eq!(default_version(), "159.0.8154.113");
    assert_eq!(
        select_entry_for_target(&all, Some("159.0.8154.34"), TARGET_WINDOWS_X64)
            .expect("legacy windows")
            .version,
        "159.0.8154.34"
    );
    assert!(select_entry_for_target(&all, Some("159.0.8154.113"), TARGET_MACOS_ARM64).is_none());
    assert!(lookup("159.0.8154.113").is_some());
    assert!(lookup("150.0.7871.186").is_none());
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
    assert_eq!(entries_for("macos").len(), 0);
}

// ---------------------------------------------------------------------------------------------
// MiniBlink flavor（Windows 嵌入式 DLL）
// ---------------------------------------------------------------------------------------------

#[test]
fn miniblink_flavor_roundtrips_strings_and_serde() {
    assert_eq!(
        "miniblink".parse::<KernelFlavor>(),
        Ok(KernelFlavor::MiniBlink)
    );
    assert_eq!(
        " MiniBlink ".parse::<KernelFlavor>(),
        Ok(KernelFlavor::MiniBlink)
    );
    assert_eq!(KernelFlavor::MiniBlink.as_str(), "miniblink");
    assert_eq!(
        serde_json::to_string(&KernelFlavor::MiniBlink).unwrap(),
        "\"miniblink\""
    );
    assert_eq!(
        serde_json::from_str::<KernelFlavor>("\"miniblink\"").unwrap(),
        KernelFlavor::MiniBlink
    );
    // 默认值仍是 Chromium 主线，不能因为加了 MiniBlink 改变默认行为。
    assert_eq!(KernelFlavor::default(), KernelFlavor::AliasModeChromium);
}

#[test]
fn miniblink_detected_from_dll_path_env_and_kernel_json() {
    let env_empty = |_: &str| String::new();
    // 路径形态：.dll / 目录名含 miniblink 或 mb132。
    for path in [
        "C:\\kernel\\mb132_x64.dll",
        "C:\\kernel\\miniblink132_261127\\mb132_x64.dll",
        "C:\\kernel\\miniblink\\node.dll",
        "C:\\kernel\\mb132\\node.dll",
    ] {
        assert_eq!(
            detect_flavor_with_env(Path::new(path), env_empty),
            KernelFlavor::MiniBlink,
            "{path}"
        );
    }
    // 环境变量覆盖优先。
    let env_mb = |k: &str| {
        if k == ENV_KERNEL_FLAVOR {
            "miniblink".to_string()
        } else {
            String::new()
        }
    };
    assert_eq!(
        detect_flavor_with_env(Path::new("/opt/x/chrome"), env_mb),
        KernelFlavor::MiniBlink
    );
    // kernel.json 的 flavor=miniblink 优先于文件名回退。
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mb-sdk");
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("mb132_x64.dll");
    std::fs::write(&bin, b"dll").unwrap();
    std::fs::write(dir.join("kernel.json"), r#"{"flavor":"miniblink"}"#).unwrap();
    assert_eq!(
        detect_flavor_from_path_without_env(&bin),
        KernelFlavor::MiniBlink
    );
}

/// 与 `detect_flavor_from_path` 同逻辑，但强制忽略进程环境（测试用）。
fn detect_flavor_from_path_without_env(bin: &Path) -> KernelFlavor {
    detect_flavor_with_env(bin, |_| String::new())
}

#[test]
fn miniblink_manifest_flavor_is_selected_by_name() {
    assert_eq!(
        manifest_flavor_for(
            "https://example.invalid/miniblink132_261127.7z",
            "miniblink132"
        ),
        KernelFlavor::MiniBlink
    );
    assert_eq!(
        manifest_flavor_for("https://example.invalid/mb132_x64.zip", "mb132-win"),
        KernelFlavor::MiniBlink
    );
    assert_eq!(
        manifest_flavor_for(
            "https://example.invalid/aliasmode-chromium-159.0.8154.34-windows-x64.zip",
            "aliasmode-chromium-159.0.8154.34-windows-x64"
        ),
        KernelFlavor::AliasModeChromium
    );
}

#[test]
fn miniblink_emits_no_chromium_args_while_aliasmode_is_unchanged() {
    let mut w = w("windows");
    w.core_type = "miniblink".into();
    let o = Opts {
        flavor: KernelFlavor::MiniBlink,
        headless: true,
        ..Opts::default()
    };
    assert!(
        args(&w, None, &o).is_empty(),
        "MiniBlink 不消费 Chromium CLI"
    );
    assert!(
        args_aliasmode_via_default(&w)
            .iter()
            .any(|a| a.starts_with("--fingerprint="))
    );
    // explain：MiniBlink 下所有条目都标非本 flavor。
    let all = explain_all_for(KernelFlavor::MiniBlink);
    assert!(all.iter().all(|a| !a.live));
    let one = explain_for(KernelFlavor::MiniBlink, &["--fingerprint=1".to_string()]);
    assert!(one.iter().all(|a| !a.live));
}

fn args_aliasmode_via_default(w: &Window) -> Vec<String> {
    args(
        w,
        None,
        &Opts {
            flavor: KernelFlavor::AliasModeChromium,
            headless: true,
            ..Opts::default()
        },
    )
}
