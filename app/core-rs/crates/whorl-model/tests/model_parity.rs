//! Go `model_test.go` / `search_test.go` 的逐用例移植，外加角色矩阵、节点目录与解码回归。

use serde_json::json;
use whorl_model::defaults::{
    default_core_version, default_network_state, default_quota, default_sync_state,
    default_window_fingerprint, normalize_account, normalize_extension, normalize_script,
    normalize_window_defaults,
};
use whorl_model::workspace::role;
use whorl_model::{
    Account, Extension, LOCAL_OWNER, ModelError, NetworkState, Proxy, QUOTA_EXCEEDED_MESSAGE,
    Quota, ROLES, Relay, Run, Script, Step, WORKSPACE_DEFAULT_ID, WORKSPACE_DEFAULT_NAME, Window,
    Workspace, account_status, action, core_type, ext_source, has_permission, in_workspace,
    link_engine, location, lookup_relay, network, on_error, os_type, permissions_for, platform,
    relay_catalog, relay_ids, role_can, role_rank, run_status, screen_location, search_engine_of,
    sort_windows, status, touch_device, valid_action, valid_iana_timezone, valid_platform,
    valid_role, webrtc, workspace_of,
};

fn valid() -> Window {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "t".to_string();
    w
}

fn validation_text(err: ModelError) -> String {
    match err {
        ModelError::Validation(s) => s,
        other => panic!("期望 Validation，实际 {other:?}"),
    }
}

// model_test.go: TestValidateOK
#[test]
fn validate_ok() {
    assert!(valid().validate().is_ok(), "基线窗口校验失败");
}

#[test]
fn legacy_profile_mode_field_is_ignored_on_load() {
    // 旧 main-store.json 残留 profileMode（daily / stealth）：反序列化静默忽略，
    // 正常加载为普通 Window 并通过 validate()，重新序列化不再输出 profileMode。
    for legacy in ["daily", "stealth"] {
        let mut old = serde_json::to_value(valid()).unwrap();
        old["profileMode"] = json!(legacy);
        let w: Window = serde_json::from_value(old).expect("含 profileMode 的旧 JSON 必须可读");
        assert_eq!(w, valid());
        w.validate().expect("加载后的普通窗口必须通过 validate()");
        let out = serde_json::to_value(&w).expect("序列化");
        assert!(out.get("profileMode").is_none(), "不得再写出 profileMode");
    }
}

// model_test.go: TestValidateRejects
#[test]
fn validate_rejects_each_bad_field() {
    type Mutation = fn(&mut Window);
    let cases: [(&str, Mutation, &str); 12] = [
        ("空名字", |w| w.name = "  ".to_string(), "name"),
        ("非法 osType", |w| w.os_type = "beos".to_string(), "osType"),
        (
            "非法 screenLocation",
            |w| w.screen_location = "MIDDLE".to_string(),
            "screenLocation",
        ),
        (
            "非法 locationAssable",
            |w| w.location_assable = "maybe".to_string(),
            "locationAssable",
        ),
        (
            "非法 webRtc",
            |w| w.web_rtc = "webRtcMagic".to_string(),
            "webRtc",
        ),
        (
            "非法 coreType",
            |w| w.core_type = "gecko".to_string(),
            "coreType",
        ),
        (
            "deviceMemory 超上限",
            |w| w.device_memory = 16,
            "deviceMemory",
        ),
        ("CPU 越界", |w| w.device_cpu = 999, "deviceCpu"),
        ("触控点越界", |w| w.max_touch_points = 99, "maxTouchPoints"),
        (
            "非法触控形态",
            |w| w.touch_device_type = "phablet".to_string(),
            "touchDeviceType",
        ),
        ("宽度越界", |w| w.window_width = 10, "windowWidth"),
        (
            "startupUrl 协议",
            |w| w.startup_url = "ftp://x".to_string(),
            "startupUrl",
        ),
    ];
    for (name, mutate, needle) in cases {
        let mut w = valid();
        mutate(&mut w);
        let err = w
            .validate()
            .expect_err(&format!("{name}: 应该报错但通过了"));
        let text = validation_text(err);
        assert!(
            text.contains(needle),
            "{name}: 错误信息不含 {needle:?}: {text}"
        );
    }
}

// model_test.go: TestValidateCollectsAll
#[test]
fn validate_collects_all_errors() {
    let mut w = valid();
    w.name.clear();
    w.os_type = "beos".to_string();
    w.web_rtc = "nope".to_string();
    let text = validation_text(w.validate().expect_err("应报错"));
    assert!(text.matches(';').count() >= 2, "应聚合多个错误: {text}");
}

#[test]
fn validate_aggregates_in_go_order_with_exact_messages() {
    let mut w = valid();
    w.name = " ".to_string();
    w.os_type = "beos".to_string();
    w.location = "nowhere".to_string();
    w.device_memory = 16;
    let text = validation_text(w.validate().expect_err("应报错"));
    assert_eq!(
        text,
        "name 不能为空; osType 必须是 windows|macos|linux; location 必须是 autoIpMatch|manualLocation; deviceMemory 只接受 1/2/4/8 档（navigator.deviceMemory 规范上限为 8）"
    );
}

// 契约决定 2：validate 纯校验；validate_in_place 按 Go 回填。
#[test]
fn validate_is_pure_and_validate_in_place_backfills() {
    let mut w = Window {
        name: "t".to_string(),
        ..Window::default()
    };
    assert!(w.validate().is_ok());
    assert_eq!(w.os_type, "", "validate 不得回填");
    assert_eq!(w.screen_location, "", "validate 不得回填");
    assert_eq!(w.link_engine, "", "validate 不回填 linkEngine");

    assert!(w.validate_in_place().is_ok());
    assert_eq!(w.os_type, os_type::WINDOWS);
    assert_eq!(w.screen_location, screen_location::CENTER);
    assert_eq!(w.location_assable, location::ASK);
    assert_eq!(w.location, location::AUTO_IP);
    assert_eq!(w.web_rtc, webrtc::PROXY);
    assert_eq!(w.core_type, core_type::CHROME);
}

#[test]
fn validate_in_place_keeps_backfills_when_another_field_fails() {
    let mut w = Window {
        name: "t".to_string(),
        os_type: "beos".to_string(),
        ..Window::default()
    };
    let err = validation_text(w.validate_in_place().expect_err("非法 osType"));
    assert_eq!(err, "osType 必须是 windows|macos|linux");
    assert_eq!(
        w.screen_location,
        screen_location::CENTER,
        "Go 在返回前已回填"
    );
    assert_eq!(w.web_rtc, webrtc::PROXY);
}

// model_test.go: TestDefaultWindowFingerprint
#[test]
fn default_window_fingerprint_is_self_consistent_per_os() {
    for os in [os_type::WINDOWS, os_type::MACOS, os_type::LINUX] {
        let mut w = default_window_fingerprint(os);
        w.name = "t".to_string();
        assert!(
            w.validate().is_ok(),
            "{os} 基线校验失败: {:?}",
            w.validate()
        );
        assert!(
            !w.user_agent.is_empty() && !w.platform_version.is_empty(),
            "{os} 缺 UA/platformVersion"
        );
        match os {
            os_type::WINDOWS => assert!(
                w.user_agent.contains("Windows NT 10.0"),
                "windows UA: {}",
                w.user_agent
            ),
            os_type::MACOS => assert!(
                w.user_agent.contains("Macintosh"),
                "macos UA: {}",
                w.user_agent
            ),
            _ => {}
        }
    }
    assert_eq!(
        default_window_fingerprint("").os_type,
        os_type::WINDOWS,
        "空 osType 归 windows"
    );
    assert_eq!(
        default_window_fingerprint("plan9").os_type,
        "plan9",
        "未知 osType 原样保留（Go else 分支）"
    );
}

#[test]
fn default_window_fingerprint_exact_three_os_matrix() {
    let win = default_window_fingerprint(os_type::WINDOWS);
    assert_eq!(
        win.user_agent,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
    );
    assert_eq!(win.platform_version, "15.0.0");
    assert_eq!(
        (win.window_width, win.window_height, win.taskbar_height),
        (1280, 800, 40)
    );

    let mac = default_window_fingerprint(os_type::MACOS);
    assert_eq!(
        mac.user_agent,
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
    );
    assert_eq!(mac.platform_version, "14.5.0");
    assert_eq!(
        (mac.window_width, mac.window_height, mac.taskbar_height),
        (1440, 900, 0)
    );

    let lin = default_window_fingerprint(os_type::LINUX);
    assert_eq!(
        lin.user_agent,
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
    );
    assert_eq!(lin.platform_version, "6.5.0");
    assert_eq!(
        (lin.window_width, lin.window_height, lin.taskbar_height),
        (1280, 800, 0)
    );

    for w in [win, mac, lin] {
        assert_eq!(w.os_type, w.os_type.as_str());
        assert_eq!(w.core_type, core_type::CHROME);
        assert_eq!(w.core_version, default_core_version(w.os_type.as_str()));
        assert_eq!(w.status, status::IDLE);
        assert_eq!(w.screen_location, screen_location::CENTER);
        assert_eq!(w.location_assable, location::ASK);
        assert_eq!(w.location, location::AUTO_IP);
        assert!(w.audio_switch && w.picture_switch && w.video_switch);
        assert_eq!(w.startup_url, "about:blank");
        assert_eq!(w.link_engine, link_engine::GOOGLE);
        assert_eq!(w.web_rtc, webrtc::PROXY);
        assert_eq!(
            (w.device_cpu, w.device_memory, w.max_touch_points),
            (8, 8, 0)
        );
        assert_eq!(w.touch_device_type, touch_device::AUTO);
        assert!(w.web_gl_switch && !w.web_gl_random_switch && w.device_gpu_accelerate_switch);
        assert!(w.canvas_random_switch, "canvasRandomSwitch 默认必须为 true");
        assert!(w.fingerprint_noise, "fingerprintNoise 默认必须为 true");
        assert!(!w.font_random_switch);
        assert_eq!(w.storage_quota, 10240);
        assert!(w.portable_cookies);
        assert_eq!(w.brand, "Chrome");
        assert_eq!(w.brand_version, "159.0.0.0");
        assert_eq!(w.seed, 0);
        assert!(
            !w.startup_cache_clean_switch
                && !w.startup_cookie_clean_switch
                && !w.startup_storage_clean_switch
        );
    }
}

// model_test.go: TestSortWindows
#[test]
fn sort_windows_by_seq() {
    let mut ws = vec![
        Window {
            id: "c".to_string(),
            seq: 3,
            ..Window::default()
        },
        Window {
            id: "a".to_string(),
            seq: 1,
            ..Window::default()
        },
        Window {
            id: "b".to_string(),
            seq: 2,
            ..Window::default()
        },
    ];
    sort_windows(&mut ws);
    let ids: Vec<&str> = ws.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
}

#[test]
fn sort_windows_is_stable_for_equal_seq() {
    let mut ws = vec![
        Window {
            id: "first".to_string(),
            seq: 2,
            ..Window::default()
        },
        Window {
            id: "second".to_string(),
            seq: 2,
            ..Window::default()
        },
        Window {
            id: "third".to_string(),
            seq: 1,
            ..Window::default()
        },
    ];
    sort_windows(&mut ws);
    let ids: Vec<&str> = ws.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["third", "first", "second"]);
}

// model_test.go: TestValidateTimezone
#[test]
fn validate_timezone() {
    for tz in [
        "Asia/Bangkok",
        "Pacific/Kiritimati",
        "America/St_Johns",
        "Asia/Kathmandu",
        "Asia/Shanghai",
        "UTC",
        "Europe/London",
        "Local",
    ] {
        let mut w = default_window_fingerprint(os_type::WINDOWS);
        w.name = "tz".to_string();
        w.timezone = tz.to_string();
        assert!(
            w.validate().is_ok(),
            "合法时区 {tz:?} 被拒: {:?}",
            w.validate()
        );
    }
    for tz in ["Mars/Olympus", "Not/AZone", "GMT+99", "Asia/Nowhere"] {
        let mut w = default_window_fingerprint(os_type::WINDOWS);
        w.name = "tz".to_string();
        w.timezone = tz.to_string();
        let text = validation_text(w.validate().expect_err(&format!("非法时区 {tz:?} 应被拒")));
        assert!(text.contains("IANA"), "错误信息应点名 IANA: {text}");
        assert_eq!(text, format!("timezone \"{tz}\" 不是合法 IANA 时区"));
    }
    let mut w = valid();
    w.timezone = String::new();
    assert!(w.validate().is_ok(), "空时区跳过校验（与 Go 一致）");
}

// model_test.go: TestNewWindowDefaultsAllSyncOn
#[test]
fn new_window_defaults_all_sync_on_clean_off() {
    for os in [os_type::WINDOWS, os_type::MACOS, os_type::LINUX] {
        let mut w = default_window_fingerprint(os);
        let sync = [
            ("bookSyncSwitch", w.book_sync_switch),
            ("historySyncSwitch", w.history_sync_switch),
            ("labelSyncSwitch", w.label_sync_switch),
            ("cookieSyncSwitch", w.cookie_sync_switch),
            ("passwordSyncSwitch", w.password_sync_switch),
            ("dbSyncSwitch", w.db_sync_switch),
            ("storageSyncSwitch", w.storage_sync_switch),
            ("sessionSyncSwitch", w.session_sync_switch),
        ];
        for (name, on) in sync {
            assert!(on, "{os}: {name} 默认应为 true（与 UI 新建模型一致）");
        }
        for (name, on) in [
            ("startupCacheCleanSwitch", w.startup_cache_clean_switch),
            ("startupCookieCleanSwitch", w.startup_cookie_clean_switch),
            ("startupStorageCleanSwitch", w.startup_storage_clean_switch),
        ] {
            assert!(!on, "{os}: {name} 默认应为 false（清理必须用户显式勾选）");
        }
        normalize_window_defaults(&mut w);
        assert!(
            w.book_sync_switch && w.cookie_sync_switch && w.session_sync_switch,
            "{os}: NormalizeDefaults 把同步开关清掉了"
        );
    }
}

// model_test.go: TestTaskbarHeightValidation
#[test]
fn taskbar_height_validation() {
    for (name, tb, ok) in [
        ("0 表示按 OS 兜底", 0, true),
        ("windows 默认档 40", 40, true),
        ("mac 建议区间外但合法", 60, true),
        ("自定义小任务栏 28", 28, true),
        ("负数", -1, false),
        ("怪异但合法的面板 401", 401, true),
    ] {
        let mut w = valid();
        w.taskbar_height = tb;
        let got = w.validate();
        if ok {
            assert!(
                got.is_ok(),
                "{name}: taskbarHeight={tb} 应通过，实际 {got:?}"
            );
        } else {
            let text = validation_text(got.expect_err(name));
            assert!(
                text.contains("taskbarHeight"),
                "错误信息不含 taskbarHeight: {text}"
            );
            assert_eq!(text, "taskbarHeight 不能为负（0 = 由 fpgen 按 OS 兜底）");
        }
    }
}

// model_test.go: TestDefaultTaskbarHeightIsWindowsOnly
#[test]
fn default_taskbar_height_is_windows_only() {
    assert_eq!(
        default_window_fingerprint(os_type::WINDOWS).taskbar_height,
        40
    );
    for os in [os_type::MACOS, os_type::LINUX] {
        assert_eq!(
            default_window_fingerprint(os).taskbar_height,
            0,
            "{os} 应留 0"
        );
    }
}

#[test]
fn validate_remaining_boundaries() {
    let mut w = valid();
    w.location = "weird".to_string();
    assert_eq!(
        validation_text(w.validate().expect_err("非法 location")),
        "location 必须是 autoIpMatch|manualLocation"
    );
    for bad in ["deny", "nope"] {
        w.location_assable = bad.to_string();
        assert!(w.validate().is_err());
    }
    w = valid();
    w.window_height = 239;
    assert_eq!(
        validation_text(w.validate().expect_err("高度越界")),
        "windowHeight 越界"
    );
    w.window_height = 10000;
    w.window_width = 320;
    assert!(w.validate().is_ok());
    w.device_memory = 0;
    assert!(w.validate().is_ok(), "0 = 未设，放行");
    w.device_cpu = 128;
    w.max_touch_points = 10;
    assert!(w.validate().is_ok());
    w.device_cpu = 0;
    assert!(w.validate().is_ok());
    w.max_touch_points = -1;
    assert_eq!(
        validation_text(w.validate().expect_err("负触控点")),
        "maxTouchPoints 必须在 0..10"
    );
    w = valid();
    w.touch_device_type.clear();
    assert!(w.validate().is_ok(), "空 touchDeviceType = auto");
}

// search_test.go: TestSearchEngineOf
#[test]
fn search_engine_of_table() {
    for (link, name, home) in [
        (link_engine::GOOGLE, "google", "https://www.google.com"),
        (link_engine::BAIDU, "baidu", "https://www.baidu.com"),
        (link_engine::BING, "bing", "https://www.bing.com"),
        (link_engine::YANDEX, "yandex", "https://yandex.com"),
        (link_engine::DUCK, "duckduckgo", "https://duckduckgo.com"),
    ] {
        assert_eq!(search_engine_of(link), Some((name, home)), "{link}");
        assert!(whorl_model::link_engine_valid(link), "{link} 应合法");
    }
    assert_eq!(search_engine_of("linkEngineNope"), None);
    assert!(!whorl_model::link_engine_valid("linkEngineNope"));
}

// search_test.go: TestNormalizeStartupURLFromLinkEngine
#[test]
fn normalize_startup_url_from_link_engine() {
    for (link, want) in [
        (link_engine::BING, "https://www.bing.com"),
        (link_engine::BAIDU, "https://www.baidu.com"),
        (link_engine::GOOGLE, "https://www.google.com"),
    ] {
        let mut w = default_window_fingerprint(os_type::WINDOWS);
        w.name = "se".to_string();
        w.link_engine = link.to_string();
        w.startup_url.clear();
        normalize_window_defaults(&mut w);
        assert_eq!(w.startup_url, want, "{link} + 空 startupUrl");
        let (name, _) = search_engine_of(link).expect("已知引擎");
        assert_eq!(w.search_engine, name, "{link} → searchEngine");
    }
}

// search_test.go: TestNormalizeKeepsExplicitStartupURL
#[test]
fn normalize_keeps_explicit_startup_url() {
    for url in ["https://example.com/x", "about:blank"] {
        let mut w = default_window_fingerprint(os_type::WINDOWS);
        w.name = "se2".to_string();
        w.link_engine = link_engine::BING.to_string();
        w.startup_url = url.to_string();
        normalize_window_defaults(&mut w);
        assert_eq!(w.startup_url, url, "显式 startupUrl 被改");
    }
}

// search_test.go: TestValidateRejectsBadLinkEngine
#[test]
fn validate_rejects_bad_link_engine() {
    let mut w = valid();
    w.link_engine = "linkEngineNetscape".to_string();
    let err = w.validate().expect_err("非法 linkEngine 没被拦");
    assert!(validation_text(err).contains("linkEngine"));
}

// search_test.go: TestFontRandomSwitchJSON
#[test]
fn font_random_switch_json_and_no_extra_touch_field() {
    let mut w = valid();
    w.font_random_switch = true;
    let raw = serde_json::to_string(&w).expect("marshal");
    assert!(
        raw.contains("\"fontRandomSwitch\":true"),
        "JSON 里没有 fontRandomSwitch: {raw}"
    );
    assert!(
        !raw.contains("maxTouchPointsSet"),
        "maxTouchPoints 契约里出现了多余的判别字段"
    );
    let back: Window = serde_json::from_str(&raw).expect("unmarshal");
    assert!(back.font_random_switch);
    assert_eq!(back.max_touch_points, w.max_touch_points);
}

// search_test.go: TestProxyLatLonJSON
#[test]
fn proxy_lat_lon_json() {
    let p = Proxy {
        lat: 39.9,
        lon: 116.4,
        last_check_ok: true,
        ..Proxy::default()
    };
    let raw = serde_json::to_string(&p).expect("marshal");
    assert!(
        raw.contains("\"lat\":39.9") && raw.contains("\"lon\":116.4"),
        "代理经纬度没进 JSON: {raw}"
    );
}

#[test]
fn window_normalize_fills_only_empty_fields() {
    let mut w = Window::default();
    normalize_window_defaults(&mut w);
    assert!(w.created_at > 0 && w.updated_at > 0);
    assert_eq!(w.status, status::IDLE);
    assert_eq!(w.language_view, "en-US");
    assert_eq!(w.timezone, "America/New_York");
    assert_eq!(w.core_version, "159.0.8154.113");
    assert_eq!(w.link_engine, link_engine::GOOGLE);
    assert_eq!(w.startup_url, "https://www.google.com");
    assert_eq!(w.search_engine, "google");
    assert_eq!(w.storage_quota, 10240);
    assert!(
        w.device_gpu_accelerate_switch,
        "Go 的 if false {{ true }} 兼容旧库"
    );
    assert!(!w.canvas_random_switch, "NormalizeDefaults 只补列出的字段");

    let mut custom = Window {
        created_at: 42,
        link_engine: "unknown".to_string(),
        startup_url: "about:blank".to_string(),
        storage_quota: 7,
        search_engine: "keep".to_string(),
        ..Window::default()
    };
    normalize_window_defaults(&mut custom);
    assert_eq!(custom.created_at, 42);
    assert_eq!(custom.startup_url, "about:blank");
    assert_eq!(custom.storage_quota, 7);
    assert_eq!(
        custom.search_engine, "keep",
        "未知 linkEngine 不覆盖已有 searchEngine"
    );
    let mut unknown_link = Window {
        link_engine: "unknown".to_string(),
        ..Window::default()
    };
    normalize_window_defaults(&mut unknown_link);
    assert_eq!(
        unknown_link.startup_url, "about:blank",
        "未知引擎空 startupUrl 回落 about:blank"
    );
}

#[test]
fn workspace_validation_trim_and_char_limit() {
    let mut ws = Workspace {
        name: "  研发组  ".to_string(),
        ..Workspace::default()
    };
    assert!(ws.validate().is_ok());
    assert_eq!(ws.name, "  研发组  ", "validate 纯校验不改名字");
    ws.validate_in_place().expect("合法");
    assert_eq!(ws.name, "研发组");
    assert_eq!(ws.owner, LOCAL_OWNER);
    assert_eq!(
        validation_text(Workspace::default().validate_in_place().expect_err("空名")),
        "name 不能为空"
    );
    let mut too_long = Workspace {
        name: "字".repeat(65),
        ..Workspace::default()
    };
    assert_eq!(
        validation_text(too_long.validate_in_place().expect_err("超长")),
        "name 最长 64 个字符"
    );
    too_long.name = "字".repeat(64);
    assert!(
        too_long.validate().is_ok(),
        "64 个 Unicode 字符（非字节）为上限"
    );
    let mut keep_owner = Workspace {
        name: "x".to_string(),
        owner: "alice".to_string(),
        ..Workspace::default()
    };
    keep_owner.validate_in_place().expect("合法");
    assert_eq!(keep_owner.owner, "alice");
    assert_eq!(WORKSPACE_DEFAULT_NAME, "本机工作空间");
    assert_eq!(
        QUOTA_EXCEEDED_MESSAGE,
        "该团队窗口额度已满，请切换团队或变更套餐"
    );
}

#[test]
fn workspace_defaults_and_quota() {
    let mut ws = Workspace::default();
    ws.normalize_defaults();
    assert!(ws.created_at > 0);
    assert_eq!(ws.owner, LOCAL_OWNER);
    let mut q = default_quota("default");
    assert_eq!((q.max_windows, q.max_proxies), (200, 50));
    q.max_windows = 0;
    q.max_proxies = -1;
    q.used_windows = 9;
    q.used_proxies = 8;
    q.normalize();
    assert_eq!(
        (q.max_windows, q.max_proxies, q.used_windows, q.used_proxies),
        (200, 50, 0, 0)
    );
    assert_eq!(
        q.clone().fill_used(3, 2),
        Quota {
            used_windows: 3,
            used_proxies: 2,
            ..q
        }
    );
}

#[test]
fn role_matrix_nine_permissions() {
    assert_eq!(
        ROLES,
        [role::OWNER, role::ADMIN, role::OPERATOR, role::VIEWER]
    );
    assert_eq!(permissions_for(role::OWNER).len(), 9);
    assert_eq!(permissions_for(role::ADMIN).len(), 8);
    assert_eq!(permissions_for(role::OPERATOR).len(), 4);
    assert!(permissions_for(role::VIEWER).is_empty());
    for r in ROLES {
        assert!(valid_role(r));
        assert!(has_permission(r, ""), "读操作恒 true");
        assert!(!role_can(r, "not.a.permission"));
    }
    assert!(!valid_role("root"));
    assert!(has_permission("root", ""), "空 perm 在读出口先于角色判定");
    assert!(!role_can("root", "window.write"));
    assert!(role_can(role::OWNER, "workspace.delete"));
    assert!(!role_can(role::ADMIN, "workspace.delete"));
    for p in whorl_model::workspace::PERMISSIONS.iter() {
        assert_eq!(
            role_can(role::ADMIN, p),
            *p != "workspace.delete",
            "admin 与 {p}"
        );
    }
    for p in [
        "window.write",
        "proxy.write",
        "group.write",
        "agent.execute",
    ] {
        assert!(role_can(role::OPERATOR, p));
        assert!(!role_can(role::VIEWER, p));
    }
    for p in [
        "workspace.write",
        "member.write",
        "quota.write",
        "settings.write",
    ] {
        assert!(!role_can(role::OPERATOR, p));
    }
    for (r, rank) in [
        (role::OWNER, 0),
        (role::ADMIN, 1),
        (role::OPERATOR, 2),
        (role::VIEWER, 3),
        ("root", 4),
    ] {
        assert_eq!(role_rank(r), rank);
    }
}

#[test]
fn workspace_of_trims_and_in_workspace_normalizes_both_sides() {
    assert_eq!(workspace_of(""), WORKSPACE_DEFAULT_ID);
    assert_eq!(workspace_of("   "), WORKSPACE_DEFAULT_ID);
    assert_eq!(workspace_of("  ws_1 "), "ws_1");
    assert!(in_workspace("", "default"));
    assert!(in_workspace(" default ", "  "));
    assert!(!in_workspace("ws_1", "default"));
    assert!(in_workspace("ws_1", " ws_1 "));
}

#[test]
fn relay_catalog_has_no_preset_nodes_and_lookup_never_resolves() {
    // Rust standalone distribution deliberately omits the Go reference's
    // built-in node directory and addresses. Do not restore presets in code or
    // golden files that are compiled into the release binary.
    assert!(relay_catalog().is_empty());
    assert!(relay_ids().is_empty());
    assert!(lookup_relay("any-relay-id").is_none());
    assert!(lookup_relay("").is_none());
}

#[test]
fn default_network_sync_and_normalizers() {
    assert_eq!(
        default_network_state(),
        NetworkState {
            mode: network::SYSTEM.to_string(),
            relay: Relay::default(),
            updated_at: String::new(),
        }
    );
    assert_eq!(network::DIRECT, "direct");
    assert_eq!(network::SYSTEM, "system");
    assert_eq!(network::RELAY, "relay");
    assert_eq!(
        default_sync_state(),
        whorl_model::SyncState {
            columns: 3,
            gap: 8,
            ..whorl_model::SyncState::default()
        }
    );

    let mut a = Account {
        platform: "myspace".to_string(),
        status: "frozen".to_string(),
        ..Account::default()
    };
    normalize_account(&mut a);
    assert_eq!(
        (a.platform.as_str(), a.status.as_str()),
        (platform::CUSTOM, account_status::ACTIVE)
    );
    assert!(a.window_ids.is_empty());
    let mut valid_a = Account {
        platform: platform::TIKTOK.to_string(),
        status: account_status::BANNED.to_string(),
        ..Account::default()
    };
    normalize_account(&mut valid_a);
    assert_eq!(
        (valid_a.platform.as_str(), valid_a.status.as_str()),
        (platform::TIKTOK, account_status::BANNED)
    );
    for p in [
        platform::FACEBOOK,
        platform::TWITTER,
        platform::TIKTOK,
        platform::CUSTOM,
    ] {
        assert!(valid_platform(p));
    }
    assert!(!valid_platform("myspace"));

    let mut e = Extension {
        manifest_version: 2,
        ..Extension::default()
    };
    normalize_extension(&mut e);
    assert_eq!(e.source, ext_source::UPLOAD);
    assert_eq!(e.manifest_version, 2);
    e.manifest_version = 7;
    normalize_extension(&mut e);
    assert_eq!(e.manifest_version, 3);
    assert_eq!(ext_source::CRX, "crx");
    assert_eq!(ext_source::WEBSTORE, "webstore");

    let mut s = Script {
        on_error: "continue".to_string(),
        steps: vec![
            Step {
                action: action::NAVIGATE.to_string(),
                timeout: 0,
                ..Step::default()
            },
            Step {
                action: "eval".to_string(),
                timeout: -3,
                ..Step::default()
            },
            Step {
                action: action::WAIT.to_string(),
                timeout: 250,
                ..Step::default()
            },
        ],
        ..Script::default()
    };
    normalize_script(&mut s);
    assert_eq!(s.on_error, on_error::CONTINUE);
    assert_eq!(
        s.steps.iter().map(|x| x.timeout).collect::<Vec<_>>(),
        [10000, 10000, 250]
    );
    s.on_error = "explode".to_string();
    normalize_script(&mut s);
    assert_eq!(s.on_error, on_error::STOP);
    for a in [
        action::NAVIGATE,
        action::CLICK,
        action::TYPE,
        action::WAIT,
        action::EVAL,
        action::SCREENSHOT,
        action::ASSERT,
    ] {
        assert!(valid_action(a));
    }
    assert!(!valid_action("teleport"));
    let mut run = Run::default();
    for st in [run_status::PENDING, run_status::RUNNING] {
        run.status = st.to_string();
        assert!(!run.finished());
    }
    for st in [
        run_status::SUCCESS,
        run_status::FAILED,
        run_status::CANCELLED,
        run_status::PARTIAL,
    ] {
        run.status = st.to_string();
        assert!(run.finished(), "{st}");
    }
}

#[test]
fn relay_accepts_bare_string_object_and_null() {
    let from_string: Relay = serde_json::from_value(json!("corp-relay")).expect("string");
    assert_eq!(
        from_string,
        Relay {
            id: "corp-relay".to_string(),
            ..Relay::default()
        }
    );

    let from_obj: Relay = serde_json::from_value(json!({
        "id": "corp-relay", "host": "192.0.2.20", "port": 1080,
        "protocol": "socks5", "username": "u", "password": "p"
    }))
    .expect("object");
    assert_eq!(
        from_obj,
        Relay {
            id: "corp-relay".to_string(),
            host: "192.0.2.20".to_string(),
            port: 1080,
            protocol: "socks5".to_string(),
            username: "u".to_string(),
            password: "p".to_string(),
        }
    );

    let from_null: Relay = serde_json::from_value(json!(null)).expect("null");
    assert_eq!(from_null, Relay::default());

    assert!(matches!(
        whorl_model::relay_from_value(&json!(42)),
        Err(ModelError::InvalidRelay(_))
    ));
    assert_eq!(
        whorl_model::relay_from_value(&json!(42))
            .expect_err("number")
            .to_string(),
        "json: cannot unmarshal number into Go value of type model.Relay"
    );
    assert!(matches!(
        whorl_model::relay_from_value(&json!(["x"])),
        Err(ModelError::InvalidRelay(_))
    ));
    let nested: NetworkState =
        serde_json::from_value(json!({"mode": "relay", "relay": "branch-relay"}))
            .expect("network string relay");
    assert_eq!(nested.relay.id, "branch-relay");
    assert_eq!(nested.relay.port, 0);
    let null_relay_again: NetworkState =
        serde_json::from_value(json!({"relay": null})).expect("network null relay");
    assert_eq!(null_relay_again.relay, Relay::default());
    let typed: NetworkState =
        serde_json::from_value(json!({"relay": {"id": "custom", "port": 1080}}))
            .expect("network object relay");
    assert_eq!(
        (typed.relay.id.as_str(), typed.relay.port),
        ("custom", 1080)
    );
}

#[test]
fn null_vec_fields_and_unknown_keys_follow_go_zero_values() {
    let w: Window = serde_json::from_value(
        json!({"name": "n", "pluginId": null, "seed": 7, "noSuchKey": true}),
    )
    .expect("window");
    assert!(w.plugin_id.is_empty());
    let a: Account = serde_json::from_value(json!({"windowIds": null})).expect("account");
    assert!(a.window_ids.is_empty());
    let s: Script = serde_json::from_value(json!({"steps": null})).expect("script");
    assert!(s.steps.is_empty());
    let r: Run = serde_json::from_value(json!({"logs": null})).expect("run");
    assert!(r.logs.is_empty());
    let sync: whorl_model::SyncState =
        serde_json::from_value(json!({"slaveIds": null})).expect("sync");
    assert!(sync.slave_ids.is_empty());
}

// 生成器给所有非 Option 字段挂 null_as_default / null_to_empty：Go 对 null 一律当零值。
#[test]
fn null_scalars_and_null_elements_follow_go_zero_values() {
    let w: Window = serde_json::from_value(json!({
        "name": null,
        "osType": null,
        "seed": null,
        "deviceMemory": null,
        "deviceCpu": null,
        "maxTouchPoints": null,
        "windowWidth": null,
        "canvasRandomSwitch": null,
        "autoTimezoneFromProxy": null,
        "pluginId": [null, "ext_1"]
    }))
    .expect("标量全 null 的窗口必须能解（修复前报 invalid type: null）");
    assert_eq!(w.name, "");
    assert_eq!(w.os_type, "");
    assert_eq!(w.seed, 0);
    assert_eq!(w.device_memory, 0);
    assert_eq!(w.device_cpu, 0);
    assert_eq!(w.max_touch_points, 0);
    assert_eq!(w.window_width, 0);
    assert!(!w.canvas_random_switch);
    assert_eq!(w.auto_timezone_from_proxy, None, "Option 字段仍是 None");
    assert_eq!(w.plugin_id, ["", "ext_1"], "数组里的 null 元素按零值");

    let p: Proxy = serde_json::from_value(json!({"lat": null, "lon": null, "port": null}))
        .expect("代理全 null 标量必须能解");
    assert_eq!((p.lat, p.lon, p.port), (0.0, 0.0, 0));

    let st: whorl_model::Settings =
        serde_json::from_value(json!({"apiKey": null, "startPort": null})).expect("settings");
    assert_eq!((st.api_key.as_str(), st.start_port), ("", 0));

    // 类型不符仍然报错（与 Go 的 UnmarshalTypeError 一致），没有放宽到什么都收。
    assert!(serde_json::from_value::<Window>(json!({"seed": "7"})).is_err());
}

// 时区接受集合与 Go `time.LoadLocation`（go1.24 内嵌 tzdata）的差集断言。
#[test]
fn timezone_acceptance_set_matches_go_tzdata() {
    // chrono-tz 全集里，Rust 拒绝的必须恰好是 Go 也拒绝的那一个。
    // chrono-tz 升级 tzdata 加了新名字时这里会红，需要重新比对两侧差集。
    let mut rejected: Vec<&str> = chrono_tz::TZ_VARIANTS
        .iter()
        .map(|tz| tz.name())
        .filter(|name| !valid_iana_timezone(name))
        .collect();
    rejected.sort_unstable();
    assert_eq!(
        rejected,
        ["America/Coyhaique"],
        "chrono-tz 独有（Go 拒绝）的时区名变了，需重新比对"
    );

    // Go 独有的特殊名必须放行（`Factory` 在 go1.24 的 zoneinfo.zip 里，`Local` 由 Go 直接放行）。
    for tz in ["Factory", "Local", "UTC"] {
        assert!(valid_iana_timezone(tz), "Go 接受的 {tz} 被 Rust 拒了");
    }
    for tz in ["Mars/Olympus", "Not/AZone", "GMT+99", "Asia/Nowhere"] {
        assert!(!valid_iana_timezone(tz), "{tz} 不该被接受");
    }

    // 落到 validate 上：`Factory` → Go 200 / Rust 200；`America/Coyhaique` → Go 400 / Rust 400。
    let mut w = valid();
    w.timezone = "Factory".to_string();
    assert!(w.validate().is_ok(), "Factory 应通过: {:?}", w.validate());
    w.timezone = "America/Coyhaique".to_string();
    assert_eq!(
        validation_text(w.validate().expect_err("Coyhaique 应被拒")),
        "timezone \"America/Coyhaique\" 不是合法 IANA 时区"
    );
}

#[test]
fn miniblink_core_type_is_recognized_and_roundtrips() {
    assert_eq!(core_type::MINIBLINK, "miniblink");
    let mut w = valid();
    w.core_type = core_type::MINIBLINK.to_string();
    w.core_version = "132.20250707.0.0".to_string();
    assert!(
        w.validate().is_ok(),
        "miniblink 窗口应通过校验: {:?}",
        w.validate()
    );
    let json = serde_json::to_value(&w).unwrap();
    assert_eq!(json["coreType"], "miniblink");
    assert_eq!(json["coreVersion"], "132.20250707.0.0");
    let back: Window = serde_json::from_value(json).unwrap();
    assert_eq!(back.core_type, core_type::MINIBLINK);
    // 仍拒绝未知内核类型；报错信息包含全部合法值。
    let mut bad = valid();
    bad.core_type = "gecko".to_string();
    let msg = bad.validate().expect_err("未知类型应被拒").to_string();
    assert!(msg.contains("chrome|forward|miniblink"), "{msg}");
}

#[test]
fn sort_windows_puts_pinned_first() {
    let mut ws = vec![
        Window {
            id: "a".into(),
            seq: 1,
            ..Default::default()
        },
        Window {
            id: "b".into(),
            seq: 2,
            pinned: true,
            ..Default::default()
        },
        Window {
            id: "c".into(),
            seq: 3,
            pinned: true,
            ..Default::default()
        },
    ];
    sort_windows(&mut ws);
    let ids: Vec<&str> = ws.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, vec!["b", "c", "a"]);
}
