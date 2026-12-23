//! golden：与 Go 导出夹具逐项比对（`app/core/internal/kernel/export_golden_test.go`）。
//!
//! 夹具路径：`<crate>/testdata/kernel/`。argv / env 是字符串数组，逐项按序比对（等价字节一致；
//! 数值如 DPR `1` vs `1.0` 的文本形态由 Go 的 FormatFloat 决定，Rust 侧复刻其 `-1` 格式）。

use std::path::{Path, PathBuf};

use whorl_fpgen::{Fingerprint, apply, from_window, generate};
use whorl_golden::{load_json, testdata_dir};
use whorl_kernel::{
    KernelFlavor, Mode, Opts, Route, args, args_compat, args_core, dedupe, entries, entries_for,
    env, evaluate_headful_screen, exec_name, expected_physical, explain, explain_all,
    extension_load_list, kernel_supports, lookup, lookup_dir, lookup_for, override_env,
    parse_version, parse_xdpyinfo_dimensions, platform, window_position, window_size,
};
use whorl_model::{Proxy, Window, defaults::default_window_fingerprint};

fn dir() -> PathBuf {
    testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

fn path_arg(p: &str) -> PathBuf {
    PathBuf::from(p)
}

fn golden_window(os: &str, seed: i64) -> Window {
    let mut w = default_window_fingerprint(os);
    w.id = "golden".into();
    w.name = "golden".into();
    let fp = generate(os, seed);
    apply(&mut w, &fp);
    w
}

struct ArgsCase {
    name: String,
    window: Window,
    proxy: Option<Proxy>,
    opts: Opts,
}

fn golden_args_cases() -> Vec<ArgsCase> {
    let mut cs: Vec<ArgsCase> = Vec::new();
    for seed in [880303i64, 100001, 1796571029070] {
        for os in ["windows", "macos", "linux"] {
            let w = golden_window(os, seed);
            let n = format!("seed-{seed}-{os}");
            for host in ["linux", "windows"] {
                cs.push(ArgsCase {
                    name: format!("{n}-host-{host}"),
                    window: w.clone(),
                    proxy: None,
                    opts: Opts {
                        port: 9300,
                        headless: true,
                        host_platform: host.into(),
                        ..Opts::default()
                    },
                });
            }
        }
    }
    let base = golden_window("windows", 880303);
    let bound = Proxy {
        id: "px1".into(),
        name: "bound".into(),
        protocol: "http".into(),
        host: "1.2.3.4".into(),
        port: 8080,
        username: "u".into(),
        password: "p".into(),
        ..Proxy::default()
    };
    cs.push(ArgsCase {
        name: "var-route-direct".into(),
        window: base.clone(),
        proxy: Some(bound.clone()),
        opts: Opts {
            port: 9300,
            headless: true,
            host_platform: "linux".into(),
            route: Some(Route {
                mode: "direct".into(),
                source: "direct".into(),
                no_proxy: true,
                ..Route::default()
            }),
            ..Opts::default()
        },
    });
    cs.push(ArgsCase {
        name: "var-route-system".into(),
        window: base.clone(),
        proxy: None,
        opts: Opts {
            port: 9300,
            host_platform: "linux".into(),
            route: Some(Route {
                mode: "system".into(),
                proxy_server: "http://5.6.7.8:3128".into(),
                source: "env:HTTP_PROXY".into(),
                no_proxy: false,
            }),
            ..Opts::default()
        },
    });
    cs.push(ArgsCase {
        name: "var-route-relay".into(),
        window: base.clone(),
        proxy: Some(bound.clone()),
        opts: Opts {
            port: 9300,
            headless: true,
            host_platform: "windows".into(),
            route: Some(Route {
                mode: "relay".into(),
                proxy_server: "socks5://127.0.0.1:1080".into(),
                source: "relay-local".into(),
                no_proxy: false,
            }),
            ..Opts::default()
        },
    });
    cs.push(ArgsCase {
        name: "var-proxy-legacy-socks".into(),
        window: base.clone(),
        proxy: Some(Proxy {
            protocol: "socks5".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            ..Proxy::default()
        }),
        opts: Opts {
            port: 9300,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    });
    let mut real_win = base.clone();
    real_win.web_rtc = "webRtcReal".into();
    cs.push(ArgsCase {
        name: "var-webrtc-real-direct".into(),
        window: real_win,
        proxy: None,
        opts: Opts {
            port: 9300,
            host_platform: "linux".into(),
            route: Some(Route {
                mode: "direct".into(),
                source: "direct".into(),
                no_proxy: true,
                ..Route::default()
            }),
            ..Opts::default()
        },
    });

    let mut ext_win = golden_window("windows", 424242);
    ext_win.startup_url = "https://example.com/start?a=1".into();
    ext_win.screen_location = "BOTTOM_RIGHT".into();
    ext_win.storage_quota = 20480;
    ext_win.taskbar_height = 48;
    ext_win.search_engine = "bing".into();
    ext_win.core_type = "chrome".into();
    ext_win.portable_cookies = true;
    ext_win.fingerprint_noise = true;
    ext_win.max_touch_points = 5;
    ext_win.max_touch_points_set = true;
    ext_win.web_rtc = "webRtcReal".into();
    ext_win.touch_device_type = "auto".into();
    cs.push(ArgsCase {
        name: "var-startup-url-ext".into(),
        window: ext_win.clone(),
        proxy: None,
        opts: Opts {
            user_data_dir: path_arg("/data/profiles/win_ff/"),
            port: 9333,
            headless: false,
            display: ":99".into(),
            host_platform: "linux".into(),
            kernel_canvas_noise: false,
            font_config_file: "/data/profiles/win_ff/fonts.conf".into(),
            extension_dir: path_arg("/data/profiles/win_ff/whorl-inject-ext"),
            user_extension_dirs: vec![
                path_arg("/opt/ext/a"),
                path_arg("relative/skip"),
                path_arg("/opt/ext/a"),
                path_arg("  /opt/ext/b  "),
            ],
            extra_args: vec!["--app=https://x".into(), "--lang=override".into()],
            route: Some(Route {
                mode: "relay".into(),
                proxy_server: "socks5://127.0.0.1:1081".into(),
                source: "relay-local".into(),
                no_proxy: false,
            }),
            ..Opts::default()
        },
    });
    let mut ext_win2 = ext_win.clone();
    ext_win2.picture_switch = false;
    cs.push(ArgsCase {
        name: "var-picture-off-win-host".into(),
        window: ext_win2,
        proxy: None,
        opts: Opts {
            user_data_dir: path_arg("/data/profiles/win_gg/"),
            port: 9334,
            headless: true,
            host_platform: "windows".into(),
            kernel_canvas_noise: true,
            extension_dir: path_arg(r"C:\whorl\ext"),
            extra_args: vec!["--foo=bar".into()],
            ..Opts::default()
        },
    });
    let mut touch_mac = golden_window("macos", 100001);
    touch_mac.max_touch_points = 10;
    touch_mac.max_touch_points_set = true;
    cs.push(ArgsCase {
        name: "var-touch-macos".into(),
        window: touch_mac,
        proxy: None,
        opts: Opts {
            port: 9300,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    });
    let mut touch_win = golden_window("windows", 880303);
    touch_win.max_touch_points = 5;
    touch_win.max_touch_points_set = true;
    touch_win.touch_device_type = "laptop".into();
    cs.push(ArgsCase {
        name: "var-touch-windows-laptop".into(),
        window: touch_win,
        proxy: None,
        opts: Opts {
            port: 9300,
            host_platform: "linux".into(),
            ..Opts::default()
        },
    });
    cs
}

fn strs(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn args_core_compat_and_env_match_go() {
    let d = dir();
    let cases = golden_args_cases();
    // 至少覆盖：9 组 seed×os × 2 宿主 + 3 个代理变体 + startupUrl/扩展 + 触控档
    assert!(cases.len() >= 26);
    for c in &cases {
        let want = load_json(&d, &format!("kernel/args-{}.json", c.name));
        // golden 是旧基线（含 --no-sandbox / --enable-automation / CDP 端口）的逐字快照；
        // 用 legacy_baseline 复现它，同时用默认 Opts 断言生产不再输出自曝 flag。
        let mut opts = c.opts.clone();
        opts.legacy_baseline = true;
        // 这些 golden 是 adryfish 150 的 compat/core 旧基线快照，显式走 Adryfish。
        opts.flavor = KernelFlavor::Adryfish;
        let got_core = args_core(&c.window, c.proxy.as_ref(), &opts);
        let got_compat = args_compat(&c.window, c.proxy.as_ref(), &opts);
        assert_eq!(got_core, strs(&want["core"]), "core {}", c.name);
        assert_eq!(got_compat, strs(&want["compat"]), "compat {}", c.name);
        // 统一入口 args 与分层一致
        assert_eq!(
            args(&c.window, c.proxy.as_ref(), Mode::Core, &opts),
            got_core
        );
        assert_eq!(
            args(&c.window, c.proxy.as_ref(), Mode::Compat, &opts),
            got_compat
        );

        let want_env = load_json(&d, &format!("kernel/env-{}.json", c.name));
        assert_eq!(
            env(&c.window, &c.opts),
            strs(&want_env["env"]),
            "env {}",
            c.name
        );
    }
}

#[test]
fn envs_match_go() {
    let d = dir();
    let rows = load_json(&d, "kernel/envs.json");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 9);
    for r in rows {
        let os = r["osType"].as_str().unwrap();
        let seed = r["seed"].as_i64().unwrap();
        let w = golden_window(os, seed);
        for row in r["rows"].as_array().unwrap() {
            let o = Opts {
                host_platform: row["hostPlatform"].as_str().unwrap().into(),
                display: row["display"].as_str().unwrap().into(),
                font_config_file: row["fontConfigFile"].as_str().unwrap().into(),
                ..Opts::default()
            };
            assert_eq!(
                env(&w, &o),
                strs(&row["env"]),
                "{os}/{seed}/{:?}/{:?}",
                o.host_platform,
                o.display
            );
        }
    }
}

#[test]
fn startup_url_is_positional_and_last() {
    let mut w = golden_window("windows", 424242);
    w.startup_url = "https://example.com/start?a=1".into();
    let o = Opts {
        port: 9333,
        debug_cdp: true,
        extra_args: vec!["--app=https://x".into()],
        host_platform: "linux".into(),
        flavor: KernelFlavor::Adryfish,
        ..Opts::default()
    };
    for mode in [Mode::Core, Mode::Compat] {
        let a = args(&w, None, mode, &o);
        let idx = a
            .iter()
            .position(|x| x == &w.startup_url)
            .expect("bare startup url");
        assert!(!a[idx].starts_with('-'));
        assert!(!a.iter().any(|x| x.starts_with("--http")));
        // ExtraArgs 紧跟在位置参数之后；之后只有触控/指针档的 --blink-settings 合并项（Go 同序）。
        let app = a
            .iter()
            .position(|x| x == "--app=https://x")
            .expect("extra arg");
        assert!(idx < app);
        for tail in &a[app + 1..] {
            assert!(
                tail.starts_with("--blink-settings="),
                "unexpected tail {tail}"
            );
        }
        assert!(a.iter().any(|x| x == "--remote-debugging-port=9333"));
    }
    w.startup_url = "about:blank".into();
    let a = args_core(&w, None, &o);
    assert!(!a.iter().any(|x| x == "about:blank"));
}

#[test]
fn two_tier_and_canvas_guard() {
    let w = golden_window("windows", 424242);
    let o = Opts {
        port: 9300,
        ..Opts::default()
    };
    let core = args_core(&w, None, &o).join(" ");
    let compat = args_compat(&w, None, &o).join(" ");
    assert!(core.contains("--fingerprint-memory"));
    assert!(!core.contains("--fingerprint-device-memory"));
    assert!(compat.contains("--fingerprint-device-memory"));
    assert!(compat.contains("--fingerprint-gpu-renderer"));
    for absent in [
        "--fingerprint-gpu-renderer",
        "--fingerprint-noise",
        "--fingerprint-webrtc-ip",
    ] {
        assert!(!core.contains(absent), "core 不应出现 {absent}");
    }
    for present in ["--fingerprint", "--timezone", "--disable-features"] {
        assert!(core.contains(present));
        assert!(compat.contains(present));
    }
    // 生产默认：自动化 / 无沙箱 / CDP 端口都不再输出；只有显式 opt-in 才出现。
    for absent in [
        "--enable-automation",
        "--no-sandbox",
        "--enable-unsafe-swiftshader",
        "--remote-debugging-port",
        "--remote-allow-origins",
    ] {
        assert!(!core.contains(absent), "生产 core 不应出现 {absent}");
        assert!(!compat.contains(absent), "生产 compat 不应出现 {absent}");
    }
    let o_dbg = Opts {
        port: 9300,
        debug_cdp: true,
        no_sandbox: true,
        swiftshader: true,
        ..Opts::default()
    };
    let dbg = args_core(&w, None, &o_dbg).join(" ");
    for present in [
        "--remote-debugging-port=9300",
        "--remote-allow-origins=http://127.0.0.1:9300",
        "--no-sandbox",
        "--enable-unsafe-swiftshader",
    ] {
        assert!(dbg.contains(present), "显式 opt-in 应出现 {present}: {dbg}");
    }
    assert!(!dbg.contains("--enable-automation"));
    assert!(core.contains("--disable-spoofing=canvas,font"));
    let noisy = args_core(
        &w,
        None,
        &Opts {
            kernel_canvas_noise: true,
            ..Opts::default()
        },
    )
    .join(" ");
    assert!(!noisy.contains("--disable-spoofing"));
}

#[test]
fn proxy_triplet_and_route_semantics() {
    let w = golden_window("windows", 424242);
    let p = Proxy {
        protocol: "http".into(),
        host: "1.2.3.4".into(),
        port: 8080,
        ..Proxy::default()
    };
    let joined = args_core(&w, Some(&p), &Opts::default()).join(" ");
    for want in [
        "--proxy-server=http://1.2.3.4:8080",
        "--dns-over-https-mode=off",
        "--test-type",
        "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE 1.2.3.4",
        "--disable-non-proxied-udp",
    ] {
        assert!(joined.contains(want), "缺 {want}");
    }
    for drop in ["AsyncDns", "DnsOverHttps", "DnsOverHttpsUpgrade"] {
        assert!(!joined.contains(drop));
    }
    let no_proxy_args = args_core(&w, None, &Opts::default());
    let no_proxy = no_proxy_args.join(" ");
    assert!(!no_proxy.contains("--proxy-server"));
    // 无代理的 disable-features 与默认表逐字一致（不剔除 DNS 项，也不凭空增加）。
    let df = no_proxy_args
        .iter()
        .find(|x| x.starts_with("--disable-features="))
        .unwrap();
    let want_df = format!(
        "--disable-features={}",
        whorl_kernel::DEFAULT_DISABLE_FEATURES.join(",")
    );
    assert_eq!(df, &want_df);
    // 走代理时 DNS 三项被剔除：代理口径的清单 = 默认表去掉 PROXY_FEATURE_DROPS 里出现的项。
    let via_proxy_df = args_core(&w, Some(&p), &Opts::default());
    let dfp = via_proxy_df
        .iter()
        .find(|x| x.starts_with("--disable-features="))
        .unwrap();
    let filtered: Vec<&str> = whorl_kernel::DEFAULT_DISABLE_FEATURES
        .iter()
        .copied()
        .filter(|f| !whorl_kernel::PROXY_FEATURE_DROPS.contains(f))
        .collect();
    assert_eq!(dfp, &format!("--disable-features={}", filtered.join(",")));
    for drop in whorl_kernel::PROXY_FEATURE_DROPS {
        assert!(!dfp.contains(drop), "{drop}");
    }

    // direct 压过绑定代理；system 给了 ProxyServer 就走代理
    let direct = Opts {
        route: Some(Route {
            mode: "direct".into(),
            source: "direct".into(),
            no_proxy: true,
            ..Route::default()
        }),
        ..Opts::default()
    };
    let a = args_core(&w, Some(&p), &direct);
    assert!(a.iter().any(|x| x == "--no-proxy-server"));
    assert!(!a.iter().any(|x| x.starts_with("--proxy-server=")));
    let sys = Opts {
        route: Some(Route {
            mode: "system".into(),
            proxy_server: "http://5.6.7.8:3128".into(),
            source: "env:HTTP_PROXY".into(),
            no_proxy: false,
        }),
        ..Opts::default()
    };
    let a2 = args_core(&w, None, &sys).join(" ");
    assert!(a2.contains("--proxy-server=http://5.6.7.8:3128"));
    assert!(!a2.contains("--no-proxy-server"));
    // 非回环代理也要能解析到代理自己的地址；普通域名仍走 ~NOTFOUND。
    assert!(
        a2.contains("--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE 5.6.7.8")
    );
    for arg in [
        "--proxy-server=http://5.6.7.8:3128",
        "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE 5.6.7.8",
    ] {
        assert!(
            args_compat(&w, None, &sys).iter().any(|got| got == arg),
            "compat missing {arg}"
        );
    }
    // compat 层同样遵守 Route
    assert!(
        args_compat(&w, None, &direct)
            .iter()
            .any(|x| x == "--no-proxy-server")
    );
}

#[test]
fn proxy_disables_quic_and_all_webrtc_modes_keep_udp_guards() {
    let w = golden_window("windows", 424242);
    let p = Proxy {
        protocol: "socks5".into(),
        host: "192.0.2.20".into(),
        port: 1080,
        ..Proxy::default()
    };
    let guard = "--force-webrtc-ip-handling-policy=disable_non_proxied_udp";
    let old_guard = "--disable-non-proxied-udp";
    let opts = Opts::default();
    let proxy_core = args_core(&w, Some(&p), &opts);
    let proxy_compat = args_compat(&w, Some(&p), &opts);
    for got in [&proxy_core, &proxy_compat] {
        assert!(
            got.iter().any(|x| x == "--disable-quic"),
            "proxy missing QUIC block: {got:?}"
        );
        assert!(
            got.iter().any(|x| x == old_guard),
            "proxy missing old UDP guard"
        );
        assert!(
            got.iter().any(|x| x == guard),
            "proxy missing modern WebRTC policy"
        );
        assert!(
            !got.iter().any(|x| x.starts_with("--proxy-bypass-list")),
            "loopback exemption must remain usable"
        );
        assert_eq!(
            got.iter().filter(|x| x.as_str() == old_guard).count(),
            1,
            "old guard must not duplicate"
        );
        assert_eq!(
            got.iter().filter(|x| x.as_str() == guard).count(),
            1,
            "modern policy must not duplicate"
        );
    }

    // Direct and real-WebRTC direct modes do not disable QUIC: that switch is proxy-only.
    for real in [false, true] {
        let mut direct_w = w.clone();
        if real {
            direct_w.web_rtc = "webRtcReal".into();
        }
        let mut o = opts.clone();
        o.route = Some(Route {
            mode: "direct".into(),
            source: "direct".into(),
            no_proxy: true,
            ..Route::default()
        });
        let direct = args_core(&direct_w, Some(&p), &o);
        assert!(direct.iter().any(|x| x == "--no-proxy-server"));
        assert!(
            !direct.iter().any(|x| x == "--disable-quic"),
            "direct mode must not gain --disable-quic"
        );
        assert!(!direct.iter().any(|x| x.starts_with("--proxy-bypass-list")));
        assert_eq!(direct.iter().any(|x| x == old_guard), !real);
        assert_eq!(direct.iter().any(|x| x == guard), !real);
    }

    // System/route proxy is active just like a legacy bound proxy.
    let route_proxy = Opts {
        route: Some(Route {
            mode: "system".into(),
            proxy_server: "http://192.0.2.30:3128".into(),
            source: "env:HTTP_PROXY".into(),
            no_proxy: false,
        }),
        ..Opts::default()
    };
    for got in [
        args_core(&w, None, &route_proxy),
        args_compat(&w, None, &route_proxy),
    ] {
        assert!(got.iter().any(|x| x == "--disable-quic"));
        assert!(got.iter().any(|x| x == old_guard));
        assert!(got.iter().any(|x| x == guard));
    }

    // With no proxy, the default WebRTC mode gets both UDP guards and no QUIC flag.
    let direct_mode = args_core(&w, None, &opts);
    assert!(!direct_mode.iter().any(|x| x == "--disable-quic"));
    assert!(direct_mode.iter().any(|x| x == old_guard));
    assert!(direct_mode.iter().any(|x| x == guard));
}

#[test]
fn host_resolver_rules_keep_dns_block_but_exempt_only_the_proxy_host() {
    let base = "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1";
    let cases = [
        // RFC 5737 documentation address, not a real configured proxy.
        ("http://192.0.2.10:7890", Some("192.0.2.10")),
        ("HTTP://Proxy.Corp.Example:8080", Some("Proxy.Corp.Example")),
        ("socks5://u:p@10.0.0.8:1080", Some("10.0.0.8")),
        ("http://[2001:db8::7]:7890", Some("[2001:db8::7]")),
        ("http://127.0.0.1:7890", None),
        ("http://localhost:7890", None),
        ("http://[::1]:7890", None),
        // A malformed/adversarial authority must not append another resolver directive.
        ("http://192.168.1.2,EXCLUDE*.example:8080", None),
        ("http://192.168.1.2 MAP *.example ~NOTFOUND:8080", None),
        ("http://*:7890", None),
        ("http://proxy_host.local:8080", None),
        ("http://[not-closed:7890", None),
        ("", None),
    ];
    for (proxy, expected) in cases {
        let want = match expected {
            Some(host) => format!("{base} , EXCLUDE {host}"),
            None => base.to_string(),
        };
        assert_eq!(
            whorl_kernel::host_resolver_rules(proxy),
            want,
            "proxy {proxy}"
        );
    }
    let w = golden_window("windows", 880303);
    let p = Proxy {
        protocol: "http".into(),
        host: "192.0.2.10".into(),
        port: 7890,
        ..Proxy::default()
    };
    let got = args_core(&w, Some(&p), &Opts::default());
    assert!(
        got.iter()
            .any(|x| x == "--proxy-server=http://192.0.2.10:7890")
    );
    assert!(
        got.iter().any(|x| x
            == "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE 192.0.2.10")
    );
}

#[test]
fn dedupe_and_extensions() {
    // 位置按首次出现：`--a` 最先出现，值取最后写入的 `--a=2`。
    assert_eq!(
        dedupe(&["--a=1".into(), "--b".into(), "--a=2".into(), "--c=3".into()]),
        vec!["--a=2", "--b", "--c=3"]
    );
    assert_eq!(
        dedupe(&[
            "--a=1".into(),
            "https://example.com".into(),
            "--b".into(),
            "--a=2".into(),
            "about:blank".into()
        ]),
        vec!["--a=2", "https://example.com", "--b", "about:blank"]
    );
    let d = dir();
    let rows = load_json(&d, "kernel/dedupe.json");
    for r in rows.as_array().unwrap() {
        let input = strs(&r["in"]);
        assert_eq!(dedupe(&input), strs(&r["out"]));
    }
    let el = load_json(&d, "kernel/extension-load-list.json");
    let users: Vec<PathBuf> = strs(&el["users"]).into_iter().map(PathBuf::from).collect();
    let got: Vec<String> = extension_load_list(Path::new(el["inject"].as_str().unwrap()), &users)
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(got, strs(&el["out"]));
}

#[test]
fn window_position_matches_go() {
    let d = dir();
    let rows = load_json(&d, "kernel/window-position.json");
    let rows = rows.as_array().unwrap();
    // Go 侧 10 个 shape × 9 个 screenLocation = 90 行。行数变了必须显式失败。
    assert_eq!(
        rows.len(),
        90,
        "window-position.json 行数变了（Go 侧 shapes / seven 改了？）"
    );
    let two = |n: i64| -> i64 { n };
    let fixed = Fingerprint {
        screen_width: 1920,
        screen_height: 1080,
        avail_width: 1920,
        avail_height: 1040,
        ..Fingerprint::default()
    };
    // 与 Go export_golden_test.go 的 shapes 表一一对应。**没有 `_ =>` 兜底**：
    // 夹具新增形状会在这里 panic，而不是悄悄落到 1920×1080 蒙对。
    let screen_of = |name: &str| -> Fingerprint {
        match name {
            "normal" | "big" | "big-tb40" | "default-size" | "exact-fit" => fixed.clone(),
            "small-screen" => Fingerprint {
                screen_width: 1366,
                screen_height: 768,
                avail_width: 1366,
                avail_height: 728,
                ..Fingerprint::default()
            },
            "dirty-screen" => Fingerprint::default(),
            "half-dirty" => Fingerprint {
                screen_width: 1920,
                ..Fingerprint::default()
            },
            "taskbar-from-avail" => Fingerprint {
                screen_width: 1920,
                screen_height: 1080,
                avail_height: 1000,
                ..Fingerprint::default()
            },
            "tiny-screen" => Fingerprint {
                screen_width: 50,
                screen_height: 40,
                avail_width: 50,
                avail_height: 30,
                ..Fingerprint::default()
            },
            other => panic!(
                "window-position.json 出现未登记的形状 {other:?}：\
                 请同步 Go 侧 shapes 与本表（或让 Go 夹具带上 screen 字段）"
            ),
        }
    };
    let mut per_shape: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for r in rows {
        let name = r["windowId"].as_str().unwrap();
        *per_shape.entry(name.to_string()).or_default() += 1;
        let w = Window {
            id: name.into(),
            os_type: r["osType"].as_str().unwrap().into(),
            seed: 424242,
            screen_location: r["screenLocation"].as_str().unwrap().into(),
            window_width: two(r["windowWidth"].as_i64().unwrap()),
            window_height: two(r["windowHeight"].as_i64().unwrap()),
            window_x: two(r["windowX"].as_i64().unwrap()),
            window_y: two(r["windowY"].as_i64().unwrap()),
            taskbar_height: two(r["taskbarHeight"].as_i64().unwrap()),
            ..Window::default()
        };
        let fp = screen_of(name);
        let (ww, wh) = window_size(&w, &fp);
        let (x, y) = window_position(&w, &fp);
        let ctx = format!("{name}/{:?}", w.screen_location);
        assert_eq!(
            (ww, wh),
            (r["sizeW"].as_i64().unwrap(), r["sizeH"].as_i64().unwrap()),
            "size {ctx}"
        );
        assert_eq!(
            (x, y),
            (r["x"].as_i64().unwrap(), r["y"].as_i64().unwrap()),
            "pos {ctx}"
        );
    }
    // 每个形状必须正好 9 行（9 个 screenLocation），且形状集合就是上面那张表。
    assert_eq!(per_shape.len(), 10, "形状集合变了: {per_shape:?}");
    for (shape, n) in &per_shape {
        assert_eq!(*n, 9, "形状 {shape} 的行数不是 9: {per_shape:?}");
    }
}

#[test]
fn screenleak_matches_go() {
    let d = dir();
    let w = golden_window("windows", 880303);
    let fp = from_window(&w);
    let rows = load_json(&d, "kernel/screenleak.json");
    let rows = rows.as_array().unwrap();
    assert_eq!(
        rows.len(),
        6,
        "screenleak.json 行数变了（Go 侧 leakInput 改了？）"
    );
    for r in rows {
        // 逐行取 Go 夹具里的 expectedPhysical（不在循环外算一次、全表复用同一个值）。
        let (pw, ph) = expected_physical(&w, &fp);
        assert_eq!(
            (pw, ph),
            (
                r["expectedPhysical"][0].as_i64().unwrap(),
                r["expectedPhysical"][1].as_i64().unwrap()
            ),
            "expectedPhysical {}",
            r["name"]
        );
        let actual_w = r["actualW"].as_i64().unwrap();
        let actual_h = r["actualH"].as_i64().unwrap();
        let known = r["known"].as_bool().unwrap();
        let res = evaluate_headful_screen(&w, &fp, actual_w, actual_h, known);
        let want = &r["result"];
        assert_eq!(res.expected_w, want["expectedWidth"].as_i64().unwrap());
        assert_eq!(res.expected_h, want["expectedHeight"].as_i64().unwrap());
        assert_eq!(res.actual_w, want["actualWidth"].as_i64().unwrap());
        assert_eq!(res.actual_h, want["actualHeight"].as_i64().unwrap());
        assert_eq!(res.known, want["known"].as_bool().unwrap());
        assert_eq!(res.leaks, want["leaks"].as_bool().unwrap());
        assert_eq!(res.to_string(), r["string"].as_str().unwrap());
    }
    let xd = load_json(&d, "kernel/xdpyinfo.json");
    assert_eq!(
        parse_xdpyinfo_dimensions(xd["sample"].as_str().unwrap()),
        Some((1920, 1080))
    );
    let parts = xd["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 6, "xdpyinfo parts 行数变了");
    let expect = [
        Some((2880, 1800)),
        Some((2560, 1440)),
        Some((1280, 720)),
        None,
        None,
        None,
    ];
    assert_eq!(expect.len(), parts.len(), "手写期望表与夹具行数不一致");
    for (s, e) in parts.iter().zip(expect) {
        assert_eq!(parse_xdpyinfo_dimensions(s.as_str().unwrap()), e, "{s}");
    }
}

#[test]
fn version_accept_lang_env_override_and_explain() {
    let d = dir();
    let raws = strs(&load_json(&d, "kernel/parse-version.json"));
    // v99.1.2.3.4：`v` 与 `9` 之间没有词边界，最左匹配从 `1` 起 → 1.2.3.4。
    let wants = [
        "150.0.7871.186",
        "150.0.7871.186",
        "150.0.7871.186",
        "",
        "150.0.7871.186",
        "150.0.7871.186",
        "1.2.3.4",
        "",
    ];
    // zip 会静默丢掉多出来的行：行数必须先对上，夹具扩容/缩容都要显式失败。
    assert_eq!(raws.len(), 8, "parse-version.json 行数变了");
    assert_eq!(wants.len(), raws.len(), "手写期望表与夹具行数不一致");
    for (raw, want) in raws.iter().zip(wants) {
        assert_eq!(parse_version(raw), want, "{raw}");
    }
    let al = load_json(&d, "kernel/accept-language.json");
    let al = al.as_array().unwrap();
    // Go: strings.Split(locale, "-")[0] —— 只取第一个 `-` 之前的主语言子标签。
    let wants = [
        "de-DE,de",
        "en-US,en",
        "zh-CN,zh",
        "fr",
        "",
        "zh-Hant-TW,zh",
        "en-GB-oed,en",
    ];
    assert_eq!(al.len(), 7, "accept-language.json 行数变了");
    assert_eq!(wants.len(), al.len(), "手写期望表与夹具行数不一致");
    for (got, want) in al.iter().zip(wants) {
        assert_eq!(
            whorl_kernel::locale_to_accept_language(got.as_str().unwrap()),
            want
        );
    }
    let ov = load_json(&d, "kernel/override-env.json");
    assert_eq!(
        override_env(&strs(&ov["base"]), &strs(&ov["override"])),
        strs(&ov["out"])
    );

    let core_exp = load_json(&d, "kernel/explain-core.json");
    let w = golden_window("windows", 880303);
    let got = explain(&args_core(
        &w,
        None,
        &Opts {
            port: 9300,
            legacy_baseline: true,
            ..Opts::default()
        },
    ));
    if cfg!(windows) {
        assert_eq!(got.len(), core_exp.as_array().unwrap().len());
        for (g, e) in got.iter().zip(core_exp.as_array().unwrap()) {
            assert_eq!(g.name, e["name"].as_str().unwrap());
            assert_eq!(g.value, e["value"].as_str().unwrap());
            assert_eq!(g.note, e["note"].as_str().unwrap());
            assert_eq!(g.live, e["live"].as_bool().unwrap());
            assert_ne!(g.note, "标准 Chromium 开关", "--{} 缺中文说明", g.name);
        }
    } else {
        assert!(got.len() >= core_exp.as_array().unwrap().len());
        for g in &got {
            assert_ne!(g.note, "标准 Chromium 开关", "--{} 缺中文说明", g.name);
        }
    }
    let all_exp = load_json(&d, "kernel/explain-all.json");
    let all = explain_all();
    assert!(all.len() >= 40);
    assert_eq!(all.len(), all_exp.as_array().unwrap().len());
    for (g, e) in all.iter().zip(all_exp.as_array().unwrap()) {
        assert_eq!(g.name, e["name"].as_str().unwrap());
        assert_eq!(g.note, e["note"].as_str().unwrap());
        if cfg!(windows) {
            assert_eq!(g.live, e["live"].as_bool().unwrap());
        }
    }

    for r in load_json(&d, "kernel/kernel-supports.json")
        .as_array()
        .unwrap()
    {
        assert_eq!(
            kernel_supports(
                r["coreType"].as_str().unwrap(),
                r["major"].as_i64().unwrap(),
                r["min"].as_i64().unwrap()
            ),
            r["ok"].as_bool().unwrap()
        );
    }
}

#[test]
fn manifest_matches_go() {
    let d = dir();
    let m = load_json(&d, "kernel/manifest.json");
    let conv = |list: Vec<whorl_kernel::Entry>| -> serde_json::Value {
        serde_json::to_value(list).unwrap()
    };
    assert_eq!(conv(entries_for("linux")), m["linux"]);
    assert_eq!(conv(entries_for("windows")), m["windows"]);
    if cfg!(windows) {
        assert_eq!(platform(), m["platform"].as_str().unwrap());
        assert_eq!(exec_name(), m["execName"].as_str().unwrap());
        assert_eq!(conv(entries()), m["entries"]);
        let got_lookup = lookup("159.0.8154.34").map(|e| serde_json::to_value(e).unwrap());
        assert_eq!(got_lookup.as_ref(), Some(&m["lookup"]["entry"]));
        assert_eq!(m["lookup"]["ok"].as_bool(), Some(got_lookup.is_some()));
    } else {
        let want_plat = if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        assert_eq!(platform(), want_plat);
        assert_eq!(
            exec_name(),
            if cfg!(target_os = "macos") {
                "Chromium"
            } else {
                "chrome"
            }
        );
        if !cfg!(target_os = "macos") {
            assert_eq!(conv(entries()), m["linux"]);
        } else {
            assert!(!entries().is_empty());
        }
        assert!(lookup("159.0.8154.34").is_some());
    }
    let got_for = lookup_for("windows", "159.0.8154.34").map(|e| serde_json::to_value(e).unwrap());
    assert_eq!(got_for.as_ref(), Some(&m["lookupFor"]["entry"]));
    let got_dir = lookup_dir("aliasmode-chromium-159.0.8154.34-linux-x64")
        .map(|e| serde_json::to_value(e).unwrap());
    assert_eq!(got_dir.as_ref(), Some(&m["lookupDir"]["entry"]));
    assert!(lookup("0").is_none());
    assert_eq!(m["missing"]["ok"].as_bool(), Some(false));
}
