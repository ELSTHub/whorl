//! Go 单测的 Rust 翻译：**全部执行**，没有 `#[ignore]`。
//!
//! Go 侧 `internal/inject` 的测试不执行任何 JS 引擎（canvas 是纯 Go 数学性质采样、
//! 字体/触控是 `strings.Contains` 文本断言、fcshield 是纯函数），所以这些用例在本文件
//! 全部落成可执行断言 —— 协议层锁（幂等闸门位置、`patchFonts` 里 `CFG.fontFamilies`
//! 只出现 1 次、三档后备只写一份、禁止按族名派生亚像素补偿……）在 Rust 侧同样会红。
//!
//! 对应：inject_test.go / gaps_test.go / marker_test.go / lc_test.go / fht_test.go /
//! screen_source_test.go / storage_estimate_test.go / fcshield_test.go / canvas_test.go /
//! fonts_touch_test.go。

use std::collections::BTreeMap;

use whorl_inject::*;
use whorl_model::{Proxy, Window, location, os_type, webrtc};

use whorl_model::defaults::default_window_fingerprint;

const NOW: i64 = 1_796_385_600; // 2026-12-04T12:00:00Z

fn win() -> Window {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "t".into();
    w.window_width = 1920;
    w.window_height = 1080;
    let fp = whorl_fpgen::generate(os_type::WINDOWS, 20261204);
    whorl_fpgen::apply(&mut w, &fp);
    w
}

fn win_gaps(os_typ: &str, seed: i64) -> Window {
    let mut w = default_window_fingerprint(os_typ);
    w.name = "gaps".into();
    w.font_random_switch = true;
    let fp = whorl_fpgen::generate(os_typ, seed);
    whorl_fpgen::apply(&mut w, &fp);
    w
}

// ---------------------------------------------------------------------------
// inject_test.go
// ---------------------------------------------------------------------------

#[test]
fn script_has_config() {
    let w = win();
    let s = script(&w);
    let fp = from_window(&w);
    assert!(
        s.contains("\"platform\":\"Win32\""),
        "脚本里没有 platform 配置"
    );
    assert!(s.contains(&fp.user_agent), "脚本里没有 UA");
    assert!(s.contains("\"timezone\":\""), "脚本里没有 timezone");
    assert!(!s.contains("%s"), "脚本里残留未替换的百分号占位符");
}

#[test]
fn script_no_format_artifacts() {
    assert!(!script(&win()).contains("%!"), "脚本里出现 fmt 错误标记");
}

#[test]
fn script_structure() {
    let s = script(&win());
    for (name, marker) in [
        ("prototype 打点", "Screen.prototype"),
        ("defineProperty", "Object.defineProperty"),
        ("toString 伪装", "Function.prototype, 'toString'"),
        ("native code 伪装", "[native code]"),
        ("Symbol.toStringTag 兼容", "Symbol.toStringTag"),
        ("WebGL UNMASKED_VENDOR", "37445"),
        ("WebGL UNMASKED_RENDERER", "37446"),
        ("canvas getImageData", "getImageData"),
        ("canvas measureText", "measureText"),
        ("audio float freq", "getFloatFrequencyData"),
        ("audio time-domain float", "getFloatTimeDomainData"),
        ("audio offline buffer", "startRendering"),
        ("media device list", "enumerateDevices"),
        ("clientRects", "getBoundingClientRect"),
        ("webrtc", "RTCPeerConnection"),
        ("Intl 时区", "resolvedOptions"),
        ("Date offset", "getTimezoneOffset"),
    ] {
        assert!(s.contains(marker), "注入脚本缺少 {name}（找 {marker:?}）");
    }
    assert!(s.matches("try {").count() >= 15, "try/catch 包裹数量过少");
}

#[test]
fn config_round_trip() {
    let mut w = win();
    w.web_rtc = webrtc::DISABLED.into();
    let fp = from_window(&w);
    let cfg = build_config(&w, &fp, "");
    assert_eq!(cfg.platform, fp.platform);
    assert_eq!(
        (cfg.screen_width, cfg.screen_height),
        (fp.screen_width, fp.screen_height)
    );
    assert_eq!(cfg.timezone, fp.timezone);
    assert_eq!(cfg.web_rtc_mode, "block");
    assert_eq!(cfg.device_pixel_ratio, fp.device_pixel_ratio);
    assert!(cfg.to_json().is_some(), "配置无法序列化");
}

#[test]
fn timezone_offset_table() {
    // 固定到冬季：北半球标准时；南半球/热带时区不受影响。
    let at = NOW;
    for (tz, want) in [
        ("Asia/Shanghai", -480),
        ("Asia/Tokyo", -540),
        ("America/New_York", 300),
        ("America/Los_Angeles", 480),
        ("Europe/Berlin", -60),
        ("UTC", 0),
        ("Asia/Bangkok", -420),
        ("Asia/Jakarta", -420),
        ("Asia/Ho_Chi_Minh", -420),
        ("Asia/Riyadh", -180),
        ("Africa/Cairo", -120),
        ("Asia/Kathmandu", -345),
        ("Asia/Kolkata", -330),
        ("America/St_Johns", 210),
        ("Pacific/Kiritimati", -840),
    ] {
        let got = offset_for_timezone_at(tz, at).unwrap_or_else(|e| panic!("{tz} 应能解析: {e}"));
        assert_eq!(got, want, "{tz}");
    }
}

#[test]
fn timezone_invalid_errors() {
    for tz in ["Mars/Olympus", "", "Not/AZone", "GMT+99"] {
        assert!(offset_for_timezone_at(tz, NOW).is_err(), "{tz:?} 应报错");
    }
    assert!(validate_timezone("Mars/Olympus").is_err());
    assert!(validate_timezone("Asia/Bangkok").is_ok());
}

#[test]
fn timezone_sign_convention() {
    let sec = zone_offset_seconds("Asia/Shanghai", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sec, 28800);
    let min = js_get_timezone_offset("Asia/Shanghai", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(min, -480);
    assert_eq!(min, -(sec / 60));
}

#[test]
fn timezone_bounds_exact() {
    let at = NOW;
    for (tz, want) in [
        ("Asia/Bangkok", -420),
        ("Pacific/Kiritimati", -840),
        ("America/St_Johns", 210),
        ("Asia/Kathmandu", -345),
    ] {
        assert_eq!(
            js_get_timezone_offset(tz, at).unwrap_or_else(|e| panic!("{tz}: {e}")),
            want
        );
    }
    assert_eq!(
        js_get_timezone_offset("Australia/Sydney", at).unwrap_or(0),
        -660
    );
    assert_eq!(
        js_get_timezone_offset("America/New_York", at).unwrap_or(0),
        300
    );
    let jul = 1_783_166_400; // 2026-07-04T12:00:00Z
    assert_eq!(
        js_get_timezone_offset("America/New_York", jul).unwrap_or(0),
        240
    );
}

#[test]
fn timezone_expectation_independent() {
    let (min, _name) =
        timezone_expectation_at("Asia/Bangkok", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(min, -420);
    assert!(timezone_expectation_at("Mars/Olympus", NOW).is_err());
}

#[test]
fn script_for_proxy_rewrite() {
    let mut w = win();
    w.web_rtc = webrtc::PROXY.into();
    let fp = from_window(&w);
    let s = script_for(&w, &fp, "203.0.113.7");
    assert!(
        s.contains("\"webRtcMode\":\"rewrite\""),
        "有出口 IP 时应走 rewrite"
    );
    assert!(s.contains("203.0.113.7"), "出口 IP 没进脚本");
}

#[test]
fn script_stack_scrub() {
    let s = script(&win());
    for (name, marker) in [
        ("捕获原生 prepareStackTrace 状态", "HAD_PREPARE"),
        ("临时装过滤版 prepareStackTrace", "filteredPrepare"),
        ("清污出口", "function scrubThrow(err)"),
        (
            "替身方法过清污",
            "try { return impl.apply(this, arguments); } catch (e) { throw scrubThrow(e); }",
        ),
        (
            "替身 getter 过清污",
            "try { return impl.call(this); } catch (e) { throw scrubThrow(e); }",
        ),
        (
            "brandVia 过清污",
            "throw scrubThrow(new TypeError('Illegal invocation'))",
        ),
        ("识别扩展帧", "chrome-extension://"),
        ("用 sourceTag 认注入帧", "return t.indexOf(NXSRC) >= 0;"),
        (
            "显式排除内建帧与页面 eval 帧",
            "if (typeof u === 'string' && u !== '') {",
        ),
    ] {
        assert!(s.contains(marker), "stack 清污缺少 {name}（找 {marker:?}）");
    }
    assert!(
        !s.contains("Object.defineProperty(Error.prototype, 'stack'"),
        "不该改写 Error.prototype.stack"
    );
    assert!(
        s.contains("delete Error.prepareStackTrace"),
        "缺 prepareStackTrace 的还原分支"
    );
}

#[test]
fn script_error_retarget() {
    let s = script(&win());
    for (name, marker) in [
        (
            "capture listener 改写归因",
            "G.addEventListener('error', retargetEvent, true)",
        ),
        ("归因判定", "function isOwnURL(u)"),
        ("只改自己的帧", "if (!isOwnURL(file)) return;"),
        ("onerror 包装", "function installOnErrorHook()"),
        ("包装器必须进内核槽", "origSet.call(G,"),
        ("getter 返回用户原函数", "get v() { return stored; }"),
        (
            "安装顺序在最前",
            "try { installErrorRetarget(); } catch (e) {}",
        ),
    ] {
        assert!(
            s.contains(marker),
            "未捕获异常归因缺少 {name}（找 {marker:?}）"
        );
    }
    let body = &s[s.find("function boot() {").expect("boot")..];
    let i_retarget = body.find("installErrorRetarget()").expect("retarget");
    let i_to_string = body.find("installToString()").expect("toString");
    assert!(
        i_retarget < i_to_string,
        "boot 顺序错：retarget 必须早于 installToString"
    );
}

#[test]
fn script_source_tag() {
    let w = win();
    let s = script(&w);
    let tag = source_tag_of(&s);
    assert!(valid_source_tag(&tag), "脚本的 sourceTag 形状非法: {tag:?}");
    assert!(s.contains(&format!("//# sourceURL={tag}")));
    let lines: Vec<&str> = s.trim_end_matches('\n').split('\n').collect();
    assert!(
        lines.last().unwrap().trim().starts_with("//# sourceURL="),
        "sourceURL 必须是最后一行"
    );
    assert!(
        !s.contains("if (u === '') return true;"),
        "isOwnFrame 又退回'空 fileName 即注入帧'"
    );
    assert!(
        s.contains("return t.indexOf(NXSRC) >= 0;"),
        "isOwnFrame 缺少 NXSRC 判据"
    );
    assert!(!tag.contains('\n'));
    let tag2 = source_tag_of(&script(&w));
    assert_ne!(tag, tag2, "两次生成的 sourceTag 相同，跨会话可关联");
}

#[test]
fn valid_source_tag_rules() {
    for ok in ["nxsrc-0123456789ab", "nxsrc-deadbeef"] {
        assert!(valid_source_tag(ok), "{ok:?} 应合法");
    }
    let long = format!("nxsrc-{}", "a".repeat(33));
    for bad in [
        "",
        "nxsrc-",
        "nxsrc-0123456789ABCDEF",
        "nxsrc-abc\nfunction x(){}",
        "nxsrc-abc def",
        "NOPE-123",
        long.as_str(),
    ] {
        assert!(!valid_source_tag(bad), "{bad:?} 应被拒");
    }
}

// ---------------------------------------------------------------------------
// gaps_test.go
// ---------------------------------------------------------------------------

#[test]
fn script_contains_new_patches() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261205));
    for (name, marker) in [
        ("SpeechSynthesis getVoices 注入", "patchSpeech"),
        ("onvoiceschanged 触发", "voiceschanged"),
        ("onvoiceschanged 多时点重放", "FIRE_AT"),
        (
            "SpeechSynthesisVoice 原型链",
            "SpeechSynthesisVoice.prototype",
        ),
        ("WebGPU requestAdapter", "requestAdapter"),
        (
            "WebGPU getPreferredCanvasFormat",
            "getPreferredCanvasFormat",
        ),
        ("WebGPU adapter info", "webGpuInfo"),
        ("document.fonts.check", "document.fonts"),
        ("FontFaceSet 原型", "FontFaceSet"),
        ("geolocation getCurrentPosition", "getCurrentPosition"),
        ("permissions geolocation", "geoState"),
    ] {
        assert!(s.contains(marker), "脚本缺少 {name}（找 {marker:?}）");
    }
    for f in [
        "try { patchSpeech(); }",
        "try { patchWebGPU(); }",
        "try { patchFonts(); }",
        "try { patchGeo(); }",
        "try { patchAudio(); }",
        "try { patchMediaDevices(); }",
    ] {
        assert!(s.contains(f), "boot() 里没有 {f:?} —— 补丁是死代码");
    }
}

#[test]
fn script_no_unreplaced_placeholder() {
    let s = script(&win_gaps(os_type::WINDOWS, 1));
    for ph in [
        "@@NXCFG@@",
        "@@NXSPEECH@@",
        "@@NXWEBGPU@@",
        "@@NXFONTS@@",
        "@@NXGEO@@",
        "@@NXTOUCH@@",
        "@@NXSTORAGE@@",
        "@@NXSRC@@",
        "@@NXTABLE_",
    ] {
        assert!(!s.contains(ph), "占位符 {ph} 未替换");
    }
    assert!(!s.contains("%!"), "脚本里有 fmt 错误标记");
}

#[test]
fn config_speech_matches_locale() {
    let mut w = win_gaps(os_type::WINDOWS, 4321);
    w.language_view = "de-DE".into();
    w.timezone = "Europe/Berlin".into();
    let fp = from_window(&w);
    let cfg = config_for(&w, &fp, NOW);
    assert!(cfg.speech_voice_list.len() >= 6);
    assert_eq!(cfg.speech_voice_list[0].lang, "de-DE");
    assert_eq!(cfg.speech_voices.len(), cfg.speech_voice_list.len());
}

#[test]
fn config_max_touch_points() {
    let mut w = win_gaps(os_type::WINDOWS, 20261205);
    w.max_touch_points = 10;
    let cfg = config_for(&w, &from_window(&w), NOW);
    assert_eq!(cfg.max_touch_points, 10);
    w.max_touch_points = 0;
    let cfg = config_for(&w, &from_window(&w), NOW);
    assert_eq!(cfg.max_touch_points, 0);
}

#[test]
fn config_geo_states() {
    let fp = from_window(&win_gaps(os_type::WINDOWS, 99));
    let mut w = win_gaps(os_type::WINDOWS, 99);
    w.location_assable = location::DENY.into();
    assert_eq!(config_for(&w, &fp, NOW).geo_state, "denied");
    w.location_assable = location::ASK.into();
    assert_eq!(config_for(&w, &fp, NOW).geo_state, "prompt");
    w.location_assable = location::ALLOW.into();
    w.location = location::MANUAL.into();
    w.longitude = 116.4;
    w.latitude = 39.9;
    let cfg = config_for(&w, &fp, NOW);
    assert_eq!(cfg.geo_state, "granted");
    assert!(cfg.geo_valid && cfg.geo_lat == 39.9 && cfg.geo_lon == 116.4);
    w.location = location::AUTO_IP.into();
    let cfg = config_for(&w, &fp, NOW);
    assert!(!cfg.geo_valid, "autoIpMatch 且没有代理坐标时不该编造坐标");
}

#[test]
fn config_geo_auto_ip_uses_proxy_point() {
    let mut w = win_gaps(os_type::WINDOWS, 99);
    w.location_assable = location::ALLOW.into();
    w.location = location::AUTO_IP.into();
    let fp = from_window(&w);
    let geo = GeoPoint {
        lat: 35.6762,
        lon: 139.6503,
        ok: true,
    };
    let cfg = config_for_geo(&w, &fp, "203.0.113.9", geo, NOW);
    assert!(cfg.geo_valid && cfg.geo_lat == 35.6762 && cfg.geo_lon == 139.6503);
}

#[test]
fn geo_point_of_negatives() {
    assert!(!geo_point_of(None).ok);
    let p = Proxy {
        last_check_ok: false,
        lat: 1.0,
        lon: 2.0,
        ..Proxy::default()
    };
    assert!(!geo_point_of(Some(&p)).ok);
    let p = Proxy {
        last_check_ok: true,
        lat: 0.0,
        lon: 0.0,
        ..Proxy::default()
    };
    assert!(!geo_point_of(Some(&p)).ok);
    let p = Proxy {
        last_check_ok: true,
        lat: 51.5,
        lon: -0.12,
        ..Proxy::default()
    };
    let g = geo_point_of(Some(&p));
    assert!(g.ok && g.lat == 51.5);
}

#[test]
fn config_web_gpu() {
    let w = win_gaps(os_type::WINDOWS, 20261205);
    let fp = from_window(&w);
    let cfg = config_for(&w, &fp, NOW);
    assert!(cfg.web_gpu_on, "Windows 环境 webGpuOn 应为 true");
    assert!(!cfg.web_gpu_info.vendor.is_empty(), "adapter vendor 为空");
    let wl = win_gaps(os_type::LINUX, 20261205);
    let cfg = config_for(&wl, &from_window(&wl), NOW);
    assert!(!cfg.web_gpu_on, "linux 环境不该补 navigator.gpu");
}

#[test]
fn config_fonts() {
    let mut w = win_gaps(os_type::WINDOWS, 555);
    let fp = from_window(&w);
    w.font_random_switch = false;
    let full = config_for(&w, &fp, NOW);
    w.font_random_switch = true;
    let sampled = config_for(&w, &fp, NOW);
    assert!(full.font_families.len() > sampled.font_families.len());
    assert!(full.font_families.iter().any(|f| f == "Segoe UI"));
    assert!(sampled.font_families.iter().any(|f| f == "Segoe UI"));
    assert!(!full.font_random);
    assert!(sampled.font_random);
}

#[test]
fn config_json_keys() {
    let w = win_gaps(os_type::WINDOWS, 7);
    let cfg = config_for(&w, &from_window(&w), NOW);
    let raw = cfg.to_json().expect("marshal");
    for k in [
        "\"speechVoiceList\"",
        "\"webGpuOn\"",
        "\"webGpuInfo\"",
        "\"fontFamilies\"",
        "\"geoState\"",
        "\"geoLat\"",
        "\"geoLon\"",
        "\"geoValid\"",
        "\"maxTouchPoints\"",
    ] {
        assert!(raw.contains(k), "配置缺键 {k}");
    }
}

// ---------------------------------------------------------------------------
// marker_test.go
// ---------------------------------------------------------------------------

#[test]
fn marker_key_is_random_and_valid() {
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..50 {
        let k = new_marker_key();
        let body = k.strip_prefix("_nx").unwrap_or("");
        assert!(
            body.len() == 12
                && body
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
            "标记名形状不合法: {k:?}"
        );
        assert!(seen.insert(k.clone()), "标记名重复: {k:?}");
    }
}

#[test]
fn script_marker_key_is_not_fixed() {
    let w = win();
    let s = script(&w);
    let k = marker_key_of(&s);
    assert_ne!(k, DEFAULT_MARKER_KEY, "脚本没有带随机 markerKey");
    assert!(
        s.contains(&format!("\"markerKey\":\"{k}\"")),
        "脚本配置里应含 markerKey"
    );
    assert!(
        s.contains("Object.defineProperty(G, NS, {"),
        "标记仍必须走 defineProperty"
    );
    assert_ne!(
        script(&w),
        s,
        "两次生成的脚本完全相同（markerKey 没随机化）"
    );
}

#[test]
fn marker_key_of_falls_back() {
    for (s, want) in [
        ("window.__fpv1__={applied:true};", DEFAULT_MARKER_KEY),
        ("", DEFAULT_MARKER_KEY),
        (
            "var CFG = {\"markerKey\":\"_nxdeadbeef0011\"};",
            "_nxdeadbeef0011",
        ),
        (
            "var CFG = {\"markerKey\":\"a b\\\");evil(\"};",
            DEFAULT_MARKER_KEY,
        ),
    ] {
        assert_eq!(marker_key_of(s), want, "MarkerKeyOf({s:?})");
    }
}

#[test]
fn marker_is_non_enumerable() {
    let s = script(&win());
    let idx = s
        .find("Object.defineProperty(G, NS, {")
        .expect("找不到标记定义");
    let tail = &s[idx..];
    let head = &tail[..tail.len().min(600)];
    assert!(head.contains("enumerable: false"), "标记必须定义成不可枚举");
}

// ---------------------------------------------------------------------------
// screen_source_test.go
// ---------------------------------------------------------------------------

#[test]
fn config_screen_comes_from_expected() {
    for (os_typ, seed) in [
        (os_type::WINDOWS, 10001),
        (os_type::MACOS, 20002),
        (os_type::LINUX, 30003),
    ] {
        let mut w = default_window_fingerprint(os_typ);
        w.name = "screen-src".into();
        let fp = whorl_fpgen::generate(os_typ, seed);
        whorl_fpgen::apply(&mut w, &fp);
        let exp = whorl_fpgen::expected_for(&w);
        let cfg = config_for(&w, &fp, NOW);
        assert_eq!(
            (cfg.screen_width, cfg.screen_height),
            (exp.screen_width, exp.screen_height),
            "{os_typ}"
        );
        assert_eq!(
            (cfg.avail_width, cfg.avail_height),
            (exp.avail_width, exp.avail_height),
            "{os_typ}"
        );
        assert_eq!(cfg.device_pixel_ratio, exp.device_pixel_ratio, "{os_typ}");
        assert!(cfg.avail_height < cfg.screen_height);
        assert!(cfg.avail_width <= cfg.screen_width);
    }
}

#[test]
fn config_screen_fallback_on_empty_fingerprint() {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "empty-fp".into();
    let cfg = config_for(&w, &Fingerprint::default(), NOW);
    assert!(cfg.screen_width > 0 && cfg.screen_height > 0);
    assert!(cfg.avail_width > 0 && cfg.avail_height > 0);
    assert!(cfg.device_pixel_ratio > 0.0);
    assert!(cfg.avail_height < cfg.screen_height);
}

#[test]
fn config_timezone_from_window() {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "tz-src".into();
    let fp = whorl_fpgen::generate(os_type::WINDOWS, 40301);
    whorl_fpgen::apply(&mut w, &fp);
    w.timezone = "Europe/Paris".into();
    w.language_view = "fr-FR".into();
    if fp.timezone == "Europe/Paris" {
        w.timezone = "Asia/Tokyo".into();
        w.language_view = "ja-JP".into();
    }
    let cfg = config_for(&w, &fp, NOW);
    let exp = whorl_fpgen::expected_for(&w);
    assert_eq!(cfg.timezone, exp.timezone);
    assert!(!cfg.languages.is_empty() && cfg.languages[0] == exp.locale);
}

#[test]
fn match_media_is_enumerable_method() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261216));
    assert!(s.contains("defMethod(G, 'matchMedia', fn);"));
    assert!(!s.contains("defValue(G, 'matchMedia'"));
}

// ---------------------------------------------------------------------------
// storage_estimate_test.go
// ---------------------------------------------------------------------------

#[test]
fn storage_quota_comes_from_window() {
    for mb in [10240i64, 512, 51200] {
        let mut w = default_window_fingerprint(os_type::WINDOWS);
        w.name = "storage".into();
        let fp = whorl_fpgen::generate(os_type::WINDOWS, 31337);
        whorl_fpgen::apply(&mut w, &fp);
        w.storage_quota = mb;
        let cfg = config_for(&w, &fp, NOW);
        assert_eq!(cfg.storage_quota_bytes, mb * 1024 * 1024);
        assert!(cfg.storage_estimate_on);
    }
}

#[test]
fn storage_quota_default_when_zero() {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "storage-zero".into();
    let fp = whorl_fpgen::generate(os_type::WINDOWS, 31338);
    whorl_fpgen::apply(&mut w, &fp);
    w.storage_quota = 0;
    let cfg = config_for(&w, &fp, NOW);
    assert_eq!(cfg.storage_quota_bytes, 10240 * 1024 * 1024);
}

fn in_percent_range(usage: i64, quota: i64, lo: i64, hi: i64) -> bool {
    if quota <= 0 {
        return false;
    }
    let lhs = usage * 100;
    lhs >= lo * quota - 100 && lhs <= hi * quota + 100
}

#[test]
fn storage_usage_stable_and_proportional() {
    let mut w = default_window_fingerprint(os_type::LINUX);
    w.name = "storage-usage".into();
    let fp = whorl_fpgen::generate(os_type::LINUX, 424242);
    whorl_fpgen::apply(&mut w, &fp);
    let first = config_for(&w, &fp, NOW);
    assert!(first.storage_usage_bytes > 0);
    assert!(in_percent_range(
        first.storage_usage_bytes,
        first.storage_quota_bytes,
        3,
        7
    ));
    for _ in 0..5 {
        assert_eq!(
            config_for(&w, &fp, NOW).storage_usage_bytes,
            first.storage_usage_bytes
        );
    }
    let other = whorl_fpgen::generate(os_type::LINUX, 424243);
    whorl_fpgen::apply(&mut w, &other);
    let alt = config_for(&w, &other, NOW);
    assert!(in_percent_range(
        alt.storage_usage_bytes,
        alt.storage_quota_bytes,
        3,
        7
    ));
}

#[test]
fn storage_usage_never_exceeds_quota() {
    for seed in 1..=60i64 {
        let mut w = default_window_fingerprint(os_type::MACOS);
        let fp = whorl_fpgen::generate(os_type::MACOS, seed * 7919);
        whorl_fpgen::apply(&mut w, &fp);
        let cfg = config_for(&w, &fp, NOW);
        assert!(
            cfg.storage_usage_bytes <= cfg.storage_quota_bytes,
            "seed={seed}"
        );
    }
}

#[test]
fn script_has_storage_estimate_patch() {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "storage-script".into();
    let fp = whorl_fpgen::generate(os_type::WINDOWS, 5150);
    whorl_fpgen::apply(&mut w, &fp);
    let s = script_for(&w, &fp, "");
    for (name, marker) in [
        ("patchStorage 定义", "function patchStorage()"),
        ("navigator.storage 判存在", "nav.storage"),
        ("estimate 方法覆盖", "mkMethod('estimate'"),
        ("返回 Promise", "Promise.resolve"),
        ("usage/quota 字段", "usage: USAGE"),
    ] {
        assert!(s.contains(marker), "注入脚本缺少 {name}（找 {marker:?}）");
    }
    assert!(s.contains("try { patchStorage(); }"));
    assert!(!s.contains("@@NXSTORAGE@@"));
}

#[test]
fn config_storage_fields_serialized() {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = "storage-json".into();
    let fp = whorl_fpgen::generate(os_type::WINDOWS, 909090);
    whorl_fpgen::apply(&mut w, &fp);
    w.storage_quota = 20480;
    let cfg = config_for(&w, &fp, NOW);
    let raw = cfg.to_json().expect("marshal");
    let m: serde_json::Value = serde_json::from_str(&raw).expect("unmarshal");
    assert_eq!(m["storageQuotaBytes"].as_i64(), Some(20480 * 1024 * 1024));
    assert!(m["storageUsageBytes"].as_i64().unwrap_or(0) > 0);
    assert_eq!(m["storageEstimateOn"].as_bool(), Some(true));
}

// ---------------------------------------------------------------------------
// lc_test.go（真实字体文件：按平台给等价物；本机没有的类别只跳过该类）
// ---------------------------------------------------------------------------

struct FontFixture {
    kind: &'static str,
    candidates: &'static [&'static str],
    want_latin: bool,
    want_mono: bool,
}

fn font_fixtures() -> Vec<FontFixture> {
    if cfg!(windows) {
        vec![
            FontFixture {
                kind: "比例拉丁无衬线",
                candidates: &[
                    r"C:\Windows\Fonts\arial.ttf",
                    r"C:\Windows\Fonts\tahoma.ttf",
                    r"C:\Windows\Fonts\calibri.ttf",
                ],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "比例拉丁衬线",
                candidates: &[r"C:\Windows\Fonts\times.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "纯符号字体",
                candidates: &[
                    r"C:\Windows\Fonts\marlett.ttf",
                    r"C:\Windows\Fonts\webdings.ttf",
                    r"C:\Windows\Fonts\wingding.ttf",
                    r"C:\Windows\Fonts\symbol.ttf",
                ],
                want_latin: false,
                want_mono: false,
            },
            FontFixture {
                kind: "等宽拉丁",
                candidates: &[
                    r"C:\Windows\Fonts\consola.ttf",
                    r"C:\Windows\Fonts\cour.ttf",
                    r"C:\Windows\Fonts\lucon.ttf",
                ],
                want_latin: true,
                want_mono: true,
            },
        ]
    } else {
        vec![
            FontFixture {
                kind: "DejaVu Sans",
                candidates: &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Cantarell",
                candidates: &["/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Open Sans",
                candidates: &["/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Noto Music",
                candidates: &["/usr/share/fonts/truetype/noto/NotoMusic-Regular.ttf"],
                want_latin: false,
                want_mono: false,
            },
            FontFixture {
                kind: "DejaVu Sans Mono",
                candidates: &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"],
                want_latin: true,
                want_mono: true,
            },
            FontFixture {
                kind: "Liberation Mono",
                candidates: &["/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf"],
                want_latin: true,
                want_mono: true,
            },
        ]
    }
}

#[test]
fn latin_coverage_real_fonts() {
    let mut verified = 0;
    for fx in font_fixtures() {
        let path = fx
            .candidates
            .iter()
            .find(|p| std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false));
        let Some(path) = path else {
            continue;
        };
        verified += 1;
        let (has_latin, is_mono) = latin_coverage(std::path::Path::new(path));
        assert_eq!(has_latin, fx.want_latin, "{path} latin [{}]", fx.kind);
        assert_eq!(is_mono, fx.want_mono, "{path} mono [{}]", fx.kind);
    }
    if verified == 0 {
        eprintln!("skip: 本机没有任何可用于验证的字体文件（四类全缺）");
    }
}

// ---------------------------------------------------------------------------
// fht_test.go
// ---------------------------------------------------------------------------

#[test]
fn host_font_fingerprint_smoke() {
    let (fp, fam) = host_font_fingerprint();
    let min_families = if cfg!(windows) { 10 } else { 5 };
    assert!(fam.len() >= min_families, "只解析出 {} 个族名", fam.len());
    assert!(!fp.is_empty() || fam.is_empty());
}

#[test]
fn valid_family_name_rejects_garbage() {
    for s in [
        "DejaVu Sans",
        "Noto Sans CJK SC",
        "Cantarell",
        "思源黑体",
        "Source Han Mono",
        "P052",
        "GB_SS_GB18030",
    ] {
        assert!(valid_family_name(s), "合法族名被拒: {s:?}");
    }
    for s in [
        "*Tఄ~ఄ*T© 2014",
        "",
        "2014",
        "(c) 2014 X Corp",
        "Arial,Helvetica",
        "Foo & Bar",
        "Foo<Bar",
        "Bad\0Name",
        "Bad\u{FFFD}Name",
    ] {
        assert!(!valid_family_name(s), "非法族名被放行: {s:?}");
    }
}

#[test]
fn validate_fontconfig_xml_rejects_bad_doc() {
    assert!(
        validate_fontconfig_xml("<?xml version=\"1.0\"?><fontconfig><dir>/x</dir></fontconfig>")
            .is_ok()
    );
    for bad in [
        "<fontconfig><dir>/x</dir>",
        "<fontconfig><test>a<b></test></fontconfig>",
        "<fontconfig>\0</fontconfig>",
    ] {
        assert!(
            validate_fontconfig_xml(bad).is_err(),
            "坏文档被放行: {bad:?}"
        );
    }
}

#[test]
fn prefer_regular_weight() {
    const BOLD: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";
    const REG: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
    const LIGHT: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Light.ttf";
    assert!(prefer_file(REG, BOLD));
    assert!(!prefer_file(BOLD, REG));
    assert!(prefer_file(BOLD, LIGHT));
}

// ---------------------------------------------------------------------------
// canvas_test.go（全部 20 条：纯 Go 数学性质 + 脚本文本断言，不执行 JS）
// ---------------------------------------------------------------------------

/// Go `canvasHashOf` 的镜像：200x50 纯色底图 + per-pixel `delta8` → `h*31 + r + g*7 + b*13`。
///
/// 第三个参数是**会话盐**（不是调用序号）：`random=false` → `eff = seed`；
/// `random=true && salt != 0` → `eff = seed ^ salt`。
fn canvas_hash_of(seed: u32, w: i32, h: i32, random: bool, salt: u32) -> i32 {
    let eff = if random && salt != 0 {
        seed ^ salt
    } else {
        seed
    };
    let mut hash: i32 = 0;
    for y in 0..h {
        for x in 0..w {
            let r = clamp255i(246 + delta8(eff, x, y, 0));
            let g = clamp255i(102 + delta8(eff, x, y, 1));
            let b = clamp255i(delta8(eff, x, y, 2));
            hash = hash
                .wrapping_mul(31)
                .wrapping_add(r)
                .wrapping_add(g.wrapping_mul(7))
                .wrapping_add(b.wrapping_mul(13));
        }
    }
    hash
}

fn clamp255i(v: i32) -> i32 {
    v.clamp(0, 255)
}

/// Go `rectJitter` 的镜像：注入层 `jitterRect` 的相位公式（参数是 effSeed，不是调用序号）。
fn rect_jitter(eff_seed: u32, w: f64, h: f64) -> (f64, f64, f64, f64) {
    let key = ((w * 7919.0) as i32 as u32 ^ (h * 104729.0) as i32 as u32) as i32;
    (
        delta_float(eff_seed, key, 41, 0, 0.5),
        delta_float(eff_seed, key, 41, 1, 0.5),
        delta_float(eff_seed, key, 42, 0, 0.5),
        delta_float(eff_seed, key, 42, 1, 0.5),
    )
}

/// P0-1 核心验收：1000 个不同 seed 必须产生 > 900 个不同的 canvas hash，且无高频碰撞簇。
#[test]
fn canvas_jitter_distinct() {
    const N: u32 = 1000;
    let mut seen: BTreeMap<i32, i32> = BTreeMap::new();
    for i in 0..N {
        let mut seed = 0x9e37_79b9u32.wrapping_mul(i + 1) ^ i.wrapping_mul(2_654_435_761);
        if seed == 0 {
            seed = 1;
        }
        *seen
            .entry(canvas_hash_of(seed, 200, 50, false, 0))
            .or_default() += 1;
    }
    assert!(
        seen.len() > 900,
        "canvas 指纹空间过小：{N} 个 seed 只得到 {} 个不同 hash（要求 >900）",
        seen.len()
    );
    let max_collide = seen.values().copied().max().unwrap_or(0);
    assert!(
        max_collide <= 3,
        "存在高频碰撞簇：单值出现 {max_collide} 次（{N} 个 seed）"
    );
}

/// 同 seed 同像素必须恒定（`canvasRandomSwitch=false`），且验收用的两个 seed 互异。
#[test]
fn canvas_jitter_stable() {
    let seed = 3_823_771_591u32;
    let a = canvas_hash_of(seed, 200, 50, false, 0);
    for i in 0..5 {
        let b = canvas_hash_of(seed, 200, 50, false, 0);
        assert_eq!(a, b, "同 seed 第 {} 次读 hash 变了: {a} → {b}", i + 2);
    }
    let h1 = canvas_hash_of(3_823_771_591, 200, 50, false, 0);
    let h2 = canvas_hash_of(2_212_496_571, 200, 50, false, 0);
    assert_ne!(h1, h2, "验收的两个 seed 仍然碰撞：{h1} == {h2}");
}

/// N1 回归锁：抖动开时**同一会话内连画 N 次必须逐位相同**（随机性粒度停在会话级）。
#[test]
fn canvas_session_stable_across_draws() {
    let seed = 3_823_771_591u32;
    let salt = 0xdead_beefu32;
    let want = canvas_hash_of(seed, 200, 50, true, salt);
    for i in 0..5 {
        assert_eq!(
            canvas_hash_of(seed, 200, 50, true, salt),
            want,
            "同会话第 {} 次绘制 hash 变了：随机性粒度必须停在会话级",
            i + 2
        );
    }
}

/// 抖动开时：换会话（换 salt）必须换一套像素，同一 salt 下逐位可复现。
#[test]
fn canvas_cross_session_differs() {
    let seed = 3_823_771_591u32;
    let a1 = canvas_hash_of(seed, 200, 50, true, 0xdead_beef);
    let a2 = canvas_hash_of(seed, 200, 50, true, 0xdead_beef);
    let b1 = canvas_hash_of(seed, 200, 50, true, 0x1234_5678);
    assert_eq!(a1, a2, "同会话盐下两次哈希不同：会话内不稳定");
    assert_ne!(
        a1, b1,
        "换会话盐后 hash 相同：sessionSalt 没参与哈希，跨会话可关联"
    );
}

/// 抗关联不能靠"关掉抖动"实现：同盐下不同 seed 互异，关闭抖动时也互异。
#[test]
fn canvas_seed_still_distinct_in_session_mode() {
    let h_e = canvas_hash_of(1, 200, 50, true, 0x0bad_f00d);
    let h_f = canvas_hash_of(19, 200, 50, true, 0x0bad_f00d);
    assert_ne!(h_e, h_f, "同盐下不同 seed 碰撞：抗关联丢了");
    let g_e = canvas_hash_of(1, 200, 50, false, 0);
    let g_f = canvas_hash_of(19, 200, 50, false, 0);
    assert_ne!(g_e, g_f, "noise=off 时 seed 1 与 seed 19 碰撞：{g_e}");
}

/// 偏移分布：±1 为主、±2 约 2.3%、正负各半、绝不出现 0。
#[test]
fn delta8_distribution() {
    const N: i64 = 400_000;
    let mut counts: BTreeMap<i32, i64> = BTreeMap::new();
    for i in 0..N {
        let v = delta8(
            (i % 977) as u32 + 1,
            (i % 200) as i32,
            ((i / 200) % 50) as i32,
            (i % 3) as i32,
        );
        *counts.entry(v).or_default() += 1;
    }
    for v in [-2, -1, 1, 2] {
        assert_ne!(
            counts.get(&v).copied().unwrap_or(0),
            0,
            "偏移 {v} 从未出现，分布不对称: {counts:?}"
        );
    }
    assert_eq!(
        counts.get(&0).copied().unwrap_or(0),
        0,
        "不应出现 0 偏移（等于没扰动）"
    );
    let pos = counts[&1] + counts[&2];
    let ratio = pos as f64 / N as f64;
    assert!(
        (0.47..=0.53).contains(&ratio),
        "正负偏移比例失衡：正 {ratio:.3} / 负 {:.3}",
        1.0 - ratio
    );
    let two_ratio = (counts[&2] + counts[&-2]) as f64 / N as f64;
    assert!(
        (0.015..=0.04).contains(&two_ratio),
        "±2 占比 {two_ratio:.4}，期望约 2.3%（6/256）"
    );
}

/// 相邻像素必须完全不相关：比特翻转率理想值 50%，低于 40% 说明雪崩不足。
#[test]
fn hash3_avalanche() {
    const N: i32 = 20_000;
    let mut flips = 0i64;
    let mut bits = 0i64;
    for i in 0..N {
        let x = i % 200;
        let y = (i / 200) % 100;
        let a = hash3(0x9e37_79b9, x, y, 0);
        let b = hash3(0x9e37_79b9, x + 1, y, 0);
        for k in 0..32 {
            if (a >> k) & 1 != (b >> k) & 1 {
                flips += 1;
            }
            bits += 1;
        }
    }
    let rate = flips as f64 / bits as f64;
    assert!(
        (0.40..=0.60).contains(&rate),
        "相邻像素比特翻转率 {rate:.3}，雪崩不足（期望 ≈0.50）"
    );
}

/// 不同 seed 必须"整体洗过"：同一像素位置上偏移相同的比例不能过高（旧实现是 1.0）。
#[test]
fn hash3_seed_separation() {
    const N: i32 = 2000;
    let mut same = 0i64;
    for i in 0..N {
        let seed_a = (0x1000 + i * 7919) as u32;
        let seed_b = (0x1000 + (i + 1) * 7919) as u32;
        if delta8(seed_a, 10, 20, 1) == delta8(seed_b, 10, 20, 1) {
            same += 1;
        }
    }
    let rate = same as f64 / N as f64;
    assert!(
        rate <= 0.60,
        "不同 seed 在同一像素上偏移相同的比例 {rate:.3} 过高（旧 bug 是 1.0）"
    );
}

/// 回归锁：任何把 per-pixel 哈希退回 `sign(seed)` 的改动都会红（全图只剩 1 种取值）。
#[test]
fn jitter_regression_sign_only() {
    let mut vals: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    for y in 0..50 {
        for x in 0..200 {
            vals.insert(delta8(3_823_771_591, x, y, 0));
        }
    }
    assert!(
        vals.len() >= 2,
        "同 seed 全图只有 {} 种偏移，退化成全图平移",
        vals.len()
    );
    assert!(
        vals.iter().any(|v| *v < 0) && vals.iter().any(|v| *v > 0),
        "偏移未同时覆盖正负: {vals:?}"
    );
}

/// 亚像素量：围绕 0 对称、幅度不越界、不同输入不同值。
#[test]
fn delta_float_no_zero_center_bias() {
    const N: i32 = 100_000;
    let mut sum = 0.0f64;
    let mut seen: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    for i in 0..N {
        let v = delta_float(0x1234, i, 0, 1, 0.02);
        sum += v;
        assert!((-0.01..=0.01).contains(&v), "偏移越界: {v}");
        seen.insert(hash3(0x1234, i, 0, 1));
    }
    let mean = sum / f64::from(N);
    assert!(
        (-0.0002..=0.0002).contains(&mean),
        "均值 {mean:.6} 偏离 0，存在系统性偏移"
    );
    assert!(
        seen.len() >= N as usize * 98 / 100,
        "亚像素哈希碰撞过多: {}/{}",
        seen.len(),
        N
    );
}

/// measureText 的输入维度：同长度不同字符串必须不同哈希（旧实现只按长度算）。
#[test]
fn string_hash_distinct() {
    for (a, b) in [("aaaaa", "aaaab"), ("teh", "the"), ("Windows", "windows")] {
        assert_eq!(a.len(), b.len(), "用例设计错误，长度不同: {a:?} {b:?}");
        assert_ne!(
            string_hash(a),
            string_hash(b),
            "同长度字符串哈希碰撞: {a:?} vs {b:?}"
        );
    }
    let d1 = delta_float(0x77, string_hash("aaaaa") as i32, 0, 0, 0.02);
    let d2 = delta_float(0x77, string_hash("aaaab") as i32, 0, 0, 0.02);
    assert_ne!(d1, d2, "同长度文本得到同一亚像素 delta（P0-1 同类 bug）");
}

/// 抖动开的盐不能是 0（0 是"无盐"哨兵），连续两次必须不同。
#[test]
fn session_salt_non_zero() {
    for _ in 0..32 {
        assert_ne!(
            session_salt(),
            0,
            "SessionSalt 返回 0，随机档会退化成稳定档"
        );
    }
    assert_ne!(session_salt(), session_salt(), "连续两次 SessionSalt 相同");
}

/// 注入脚本里用的是新哈希原语，旧 jitter/xorshift 必须消失（防止只改 Go 侧）。
#[test]
fn script_has_hash_primitives() {
    let s = script(&win());
    for marker in [
        "function hash3",
        "function delta8",
        "function deltaF",
        "function mix32",
        "function strHash",
        "function clamp255",
        "EFF",
        "sessionSalt",
    ] {
        assert!(s.contains(marker), "注入脚本缺少新噪声原语 {marker:?}");
    }
    for gone in ["function jitter(", "function xorshift("] {
        assert!(!s.contains(gone), "注入脚本仍残留旧实现 {gone:?}");
    }
}

/// 没有"美国时区 3-10 月减一小时"的经验规则，且带上了 Intl 现算路径。
#[test]
fn script_timezone_no_hardcoded_table() {
    let s = script(&win());
    for marker in [
        "intlOffsetMinutes",
        "formatToParts",
        "gmtString",
        "timezoneInvalid",
    ] {
        assert!(s.contains(marker), "注入脚本缺少时区自洽原语 {marker:?}");
    }
    assert!(
        !s.contains("m >= 2 && m <= 9"),
        "注入脚本仍残留按月猜 DST 的硬编码规则"
    );
}

/// 双重注入的回归锁：幂等闸门存在、排在所有 patch 之前、立即 return、且落在宿主无关的 G 上。
#[test]
fn script_is_idempotent() {
    let s = script(&win());
    let guard = "if (G[NS] && G[NS].applied) { return; }";
    let gi = s.find(guard).unwrap_or_else(|| {
        panic!("注入脚本缺少幂等闸门（双重注入会让噪声叠加，跨会话 hash 漂移）")
    });
    for later in [
        "function patchScreen",
        "function patchCanvas",
        "function boot",
    ] {
        let li = s.find(later).unwrap_or_else(|| panic!("找不到 {later:?}"));
        assert!(
            li >= gi,
            "幂等闸门出现在 {later:?} 之后，晚了（patch 已经可能被执行）"
        );
    }
    assert!(
        s.contains("applied: true"),
        "脚本没把 applied 标记写进标记对象"
    );
    assert!(
        !s.contains("if (window[NS]"),
        "幂等闸门用的是裸 window，worker 宿主会抛错（脚本整体失效）"
    );
    assert!(
        s.contains("Object.defineProperty(G, NS, {"),
        "applied 标记必须写在宿主无关的 G 上"
    );
}

/// 自检元数据里不泄漏会话盐（盐可读 = 噪声可被完全反解）。
#[test]
fn script_exposes_only_noise_flag() {
    let s = script(&win());
    assert!(
        s.contains("noise: !!CFG.canvasNoise"),
        "自检元数据应暴露 noise 开关"
    );
    for bad in ["salt: CFG.sessionSalt", "salt:CFG.sessionSalt"] {
        assert!(
            !s.contains(bad),
            "会话盐被暴露到标记对象（window[NS]），噪声可被反解"
        );
    }
}

/// 同 seed + 同尺寸给出同一相位，且相位非零、落在 ±0.5 内。
#[test]
fn rect_jitter_stable() {
    let seed = 3_823_771_591u32;
    let (x0, y0, w0, h0) = rect_jitter(seed, 200.0, 50.0);
    for i in 1..20 {
        let (x, y, w, h) = rect_jitter(seed, 200.0, 50.0);
        assert!(
            x == x0 && y == y0 && w == w0 && h == h0,
            "稳定档第 {} 次相位变了: ({x0},{y0},{w0},{h0}) → ({x},{y},{w},{h})",
            i + 1
        );
    }
    assert!(
        !(x0 == 0.0 && y0 == 0.0 && w0 == 0.0 && h0 == 0.0),
        "相位全为 0，等于没扰动"
    );
    for v in [x0, y0, w0, h0] {
        assert!(v > -0.5 && v < 0.5, "相位 {v} 超出 ±0.5 幅度");
    }
}

/// N1 回归锁：抖动档下同会话连画 N 次必须同一相位；换会话必须换相位。
#[test]
fn rect_jitter_session_stable() {
    let seed = 3_823_771_591u32;
    let eff = seed ^ 0xdead_beef;
    let (x0, y0, w0, h0) = rect_jitter(eff, 200.0, 50.0);
    for i in 2..=200 {
        let (x, y, w, h) = rect_jitter(eff, 200.0, 50.0);
        assert!(
            x == x0 && y == y0 && w == w0 && h == h0,
            "同会话第 {i} 次绘制相位变了：随机性粒度必须停在会话级"
        );
    }
    let (x1, _, _, _) = rect_jitter(seed ^ 0x1234_5678, 200.0, 50.0);
    assert_ne!(x1, x0, "换会话盐后相位相同：跨会话可关联");
}

/// 文字与矩形两条绘制路径的相位必须互不相关（否则噪声模型能被反解出一半）。
#[test]
fn rect_and_text_jitter_independent() {
    let seed = 3_823_771_591u32;
    let font = "16px Arial, sans-serif";
    let text = delta_float(seed, string_hash(font) as i32, 33, 0, 0.04);
    for i in 0..500 {
        let w = 8.0 + (i % 40) as f64;
        let h = 8.0 + (i % 7) as f64;
        let (rect, _, _, _) = rect_jitter(seed, w, h);
        assert_ne!(
            text, rect,
            "第 {i} 组：文字与矩形的相位完全相同（{text}），两条路径没独立"
        );
    }
}

/// 小矩形不扰动（creepjs 逐格取色探针），且脚本里的阈值原文必须是 `w>=8 && h>=8`。
#[test]
fn rect_jitter_skips_small_rects() {
    for (w, h) in [
        (1.0, 1.0),
        (2.0, 2.0),
        (4.0, 4.0),
        (7.0, 7.0),
        (7.0, 100.0),
        (100.0, 7.0),
    ] {
        assert!(!(w >= 8.0 && h >= 8.0), "测试用例 {w}x{h} 不该被判为大矩形");
    }
    for (w, h) in [(8.0, 8.0), (10.0, 10.0), (200.0, 50.0), (80.0, 30.0)] {
        assert!(w >= 8.0 && h >= 8.0, "测试用例 {w}x{h} 应被判为大矩形");
    }
    let s = script(&win());
    assert!(
        s.contains("args[2] >= 8 && args[3] >= 8"),
        "注入脚本的 fillRect 阈值不是 w>=8 && h>=8（小矩形会被扰动 → creepjs 'pixel data modified'）"
    );
    assert!(
        s.contains("function jitterRect"),
        "注入脚本缺少 jitterRect（fillRect 路径没有几何扰动）"
    );
}

// ---------------------------------------------------------------------------
// fcshield_test.go（纯函数部分；Golden 见 tests/golden_fc.rs）
// ---------------------------------------------------------------------------

fn sig_fixture(im: f64, w: f64, tqbf: f64, punc: f64) -> FcSig {
    FcSig { im, w, tqbf, punc }
}

fn env_sig(im: f64, w: f64, tqbf: f64, punc: f64) -> FcEnvSig {
    FcEnvSig { im, w, tqbf, punc }
}

fn probe_fixture() -> Vec<FcProbeFace> {
    let sig = sig_fixture;
    let mut faces = vec![
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf".into(),
            sig: sig(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Open Sans".into(),
            file: "/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf".into(),
            sig: sig(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Source Han Mono SC".into(),
            file: "/usr/share/fonts/opentype/source-han-cjk/SourceHanMono.ttc".into(),
            sig: sig(88.045, 80.041, 240.122, 56.028),
            latin: true,
            mono: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Symbola".into(),
            file: "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf".into(),
            sig: sig(78.867, 122.285, 173.438, 24.287),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Lohit Devanagari".into(),
            file: "/usr/share/fonts/truetype/lohit-devanagari/Lohit-Devanagari.ttf".into(),
            sig: sig(71.789, 94.805, 170.684, 27.387),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Z003".into(),
            file: "/usr/share/fonts/opentype/urw-base35/Z003-MediumItalic.otf".into(),
            sig: sig(59.040, 108.193, 141.541, 25.440),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell Bold".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Bold.otf".into(),
            sig: sig(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
    ];
    faces.shrink_to_fit();
    faces
}

fn claim_fixture() -> Vec<String> {
    [
        "Segoe UI",
        "Arial",
        "Times New Roman",
        "Courier New",
        "Calibri",
        "Cambria Math",
        "Lucida Console",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[test]
fn fc_allocate_is_injective() {
    let claims = claim_fixture();
    let (assigned, dropped) = fc_allocate(&probe_fixture(), &claims);
    assert_eq!(assigned.len() + dropped.len(), claims.len());
    let mut seen = BTreeMap::new();
    for a in &assigned {
        let k = a.sig.key();
        assert!(
            !seen.contains_key(&k),
            "签名撞车：{} 与 {} 同签名 {k}",
            seen.get(&k).unwrap_or(&a.claim),
            a.claim
        );
        seen.insert(k, a.claim.clone());
    }
    assert_eq!(assigned.len(), 6);
    assert_eq!(dropped, vec!["Lucida Console".to_string()]);
}

#[test]
fn fc_allocate_skips_zero_sig() {
    let mut probe = probe_fixture();
    probe.push(FcProbeFace {
        family: "Zero".into(),
        file: "/z.ttf".into(),
        sig: FcSig::default(),
        latin: true,
        ..Default::default()
    });
    let (assigned, _) = fc_allocate(&probe, &["Segoe UI".into(), "Arial".into()]);
    assert!(assigned.iter().all(|a| a.face != "Zero"));
}

#[test]
fn fc_render_renames_all_three_names() {
    let claims = claim_fixture();
    let (assigned, _) = fc_allocate(&probe_fixture(), &claims);
    let doc = fc_render_xml("/cache", &assigned, &[]);
    assert!(doc.contains("<edit name=\"family\" mode=\"assign\" binding=\"same\">"));
    assert!(doc.contains("<edit name=\"fullname\" mode=\"assign\" binding=\"same\">"));
    assert!(doc.contains("<edit name=\"postscriptname\" mode=\"assign\" binding=\"same\">"));
    for a in &assigned {
        assert!(doc.contains(&format!(
            "<test name=\"family\"><string>{}</string></test>",
            a.face
        )));
        assert_eq!(
            doc.matches(&format!("<string>{}</string></edit>", a.claim))
                .count(),
            3
        );
    }
}

#[test]
fn fc_render_never_includes_system_fonts_conf() {
    let doc = fc_render_xml("/cache", &[], &[]);
    assert!(!doc.contains("/etc/fonts/fonts.conf"));
    assert!(doc.contains("<include ignore_missing=\"yes\">/etc/fonts/conf.d</include>"));
    assert!(doc.contains("<dir>/usr/share/fonts</dir>"));
}

#[test]
fn fc_reject_never_eats_kept_face() {
    let claims = claim_fixture();
    let (assigned, _) = fc_allocate(&probe_fixture(), &claims);
    let probe = mark_kept(&probe_fixture(), &assigned);
    let all_files: Vec<String> = probe.iter().map(|f| f.file.clone()).collect();
    let rejects = fc_reject_paths(&probe, &all_files);
    for a in &assigned {
        assert!(
            !rejects.contains(&a.file),
            "被分配的文件进了 reject: {}",
            a.file
        );
    }
    assert!(
        rejects.contains(&"/usr/share/fonts/opentype/cantarell/Cantarell-Bold.otf".to_string())
    );
}

#[test]
fn fc_shuffle_varies_by_seed() {
    let a = fc_shuffle(&probe_fixture(), 1);
    let b = fc_shuffle(&probe_fixture(), 19);
    let fa: Vec<&str> = a.iter().map(|f| f.family.as_str()).collect();
    let fb: Vec<&str> = b.iter().map(|f| f.family.as_str()).collect();
    assert_ne!(fa, fb);
    assert_eq!(
        fc_shuffle(&probe_fixture(), 1)
            .iter()
            .map(|f| f.family.clone())
            .collect::<Vec<_>>(),
        a.iter().map(|f| f.family.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn fc_shuffle_is_deterministic() {
    let probe = probe_fixture();
    let a = fc_shuffle(&probe, 7);
    let b = fc_shuffle(&probe, 7);
    assert_eq!(a.len(), b.len(), "同 seed 两次打乱的元素个数不同");
    for i in 0..a.len() {
        assert_eq!(
            a[i].family, b[i].family,
            "同 seed 两次打乱不同：{} vs {}",
            a[i].family, b[i].family
        );
    }
}

/// reject 与分配同源：一个 .ttc 里只要有一个字面被领走，整份文件都不能进 rejectfont
/// （reject 按**文件**生效，会把领走的那个一起杀掉）。
#[test]
fn fc_reject_is_file_level() {
    let ttc = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc";
    let probe = vec![
        FcProbeFace {
            family: "Noto Sans CJK SC".into(),
            file: ttc.into(),
            sig: sig_fixture(83.173, 105.361, 182.137, 26.616),
            latin: true,
            kept: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Noto Sans CJK JP".into(),
            file: ttc.into(),
            sig: sig_fixture(83.174, 105.362, 182.138, 26.617),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Noto Sans CJK KR".into(),
            file: ttc.into(),
            sig: sig_fixture(83.175, 105.363, 182.139, 26.618),
            latin: true,
            ..Default::default()
        },
    ];
    let rejects = fc_reject_paths(&probe, &[ttc.to_string()]);
    for r in &rejects {
        assert_ne!(
            r, ttc,
            "reject 了包含已领走字面的文件：reject 按文件生效，会把领走的那个一起杀掉"
        );
    }
}

/// reject 必须遍历**全部**文件：同族多字重住在不同文件里，只探到 Regular 时，
/// 其余兄弟文件也必须进 reject（否则 creepjs 依旧读得到 `DejaVu Sans`）。
#[test]
fn fc_reject_covers_unprobed_siblings() {
    let mut probe = vec![FcProbeFace {
        family: "DejaVu Sans".into(),
        file: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        sig: sig_fixture(86.8, 118.6, 200.0, 30.0),
        latin: true,
        ..Default::default()
    }];
    let all = vec![
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
    ];
    let rejects = fc_reject_paths(&probe, &all);
    assert_eq!(
        rejects.len(),
        4,
        "应 reject 全部 4 个 dejavu 文件（未领走），实际 {}: {rejects:?}",
        rejects.len()
    );
    // 领走一个之后，那个文件必须留下。
    probe[0].kept = true;
    let rejects = fc_reject_paths(&probe, &all);
    assert_eq!(
        rejects.len(),
        3,
        "领走 1 个后应剩 3 个 reject，实际 {}: {rejects:?}",
        rejects.len()
    );
    for r in &rejects {
        assert_ne!(
            r, "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "领走的文件被 reject 了"
        );
    }
}

#[test]
fn fc_claim_families_per_os() {
    assert_eq!(fc_claim_families(os_type::WINDOWS).len(), 36);
    assert_eq!(fc_claim_families(os_type::MACOS).len(), 25);
    assert!(fc_claim_families(os_type::LINUX).is_empty());
    assert_eq!(fc_claim_families(os_type::WINDOWS)[0], "Segoe UI");
}

#[test]
fn fc_allocate_depends_on_seed() {
    let claims = claim_fixture();
    let a1 = fc_allocate(&fc_shuffle(&probe_fixture(), 1), &claims).0;
    let a19 = fc_allocate(&fc_shuffle(&probe_fixture(), 19), &claims).0;
    assert_ne!(a1, a19, "不同 seed 应给出不同映射");
}

#[test]
fn write_fc_shield_no_probe() {
    let dir = tempdir("wx-noprobe");
    let r = write_fc_shield(&dir, os_type::WINDOWS, 1, &[], &[]).expect("ok");
    assert!(r.is_none());
    assert!(
        write_fc_shield(&dir, os_type::LINUX, 1, &probe_fixture(), &[])
            .expect("ok")
            .is_none()
    );
}

fn tempdir(tag: &str) -> String {
    let d = std::env::temp_dir().join(format!(
        "whorl-inject-{tag}-{}-{}",
        std::process::id(),
        rand_hex6()
    ));
    std::fs::create_dir_all(&d).expect("tempdir");
    d.to_string_lossy().into_owned()
}

#[test]
fn write_fc_shield_end_to_end() {
    let dir = tempdir("e2e");
    let probe = probe_fixture();
    let all_files: Vec<String> = probe.iter().map(|f| f.file.clone()).collect();
    let sh = write_fc_shield(&dir, os_type::WINDOWS, 7, &probe, &all_files)
        .expect("ok")
        .expect("some");
    assert!(std::path::Path::new(&sh.conf_path).is_file());
    assert!(sh.conf_path.ends_with(FC_SHIELD_FILE_NAME));
    assert!(sh.cache_dir.ends_with(FC_CACHE_DIR_NAME));
    assert!(std::path::Path::new(&sh.cache_dir).is_dir());
    assert_eq!(sh.pool, 7);
    assert!(!sh.assigned.is_empty());
    // 互异签名（端到端也守住这条）。
    let mut seen_sig = std::collections::BTreeSet::new();
    for a in &sh.assigned {
        assert!(
            seen_sig.insert(a.sig.key()),
            "端到端出现撞车：{}",
            a.sig.key()
        );
    }
    // 等宽声称族（Courier New / Lucida Console）只能拿等宽字面；只有一个等宽面 → 其余进 dropped。
    assert!(sh.dropped.contains(&"Lucida Console".to_string()));
    assert_eq!(sh.assigned.len() + sh.dropped.len(), 36);
    // Source Han Mono 的文件命中回退锚点（sourcehanmono）→ 被钉成 Reserved、不可分配；
    // 唯一的等宽面因此不可用，等宽声称族（Courier New / Lucida Console）全部进 dropped。
    assert!(sh.dropped.contains(&"Courier New".to_string()));
    assert!(sh.assigned.iter().any(|a| a.claim == "Segoe UI"));
    let _ = &sh;
    assert!(sh.assigned.iter().any(|a| a.claim == "Segoe UI"));
    let doc = std::fs::read_to_string(&sh.conf_path).expect("read");
    assert!(validate_fontconfig_xml(&doc).is_ok());
    assert!(doc.contains("Cantarell"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fc_drop_fallback_sig_removes_matching() {
    let probe = probe_fixture();
    let fb = sig_fixture(59.040, 108.193, 141.541, 25.440); // Z003 的签名
    let (kept, dropped) = fc_drop_fallback_sig(&probe, fb);
    assert_eq!(dropped, 1);
    assert!(kept.iter().all(|f| f.family != "Z003"));
    let (same, n) = fc_drop_fallback_sig(&probe, FcSig::default());
    assert_eq!(n, 0);
    assert_eq!(same.len(), probe.len());
}

fn env_by(rows: &[(&str, FcEnvSig)]) -> BTreeMap<String, FcEnvSig> {
    rows.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

#[test]
fn fc_prune_reassigns_first() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![
        FcProbeFace {
            family: "GB_ST_SUPER".into(),
            file: "/usr/share/fonts/truetype/fonts-gb/a.ttf".into(),
            sig: bad,
            latin: true,
            kept: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Open Sans".into(),
            file: "/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: probe[0].file.clone(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[
            ("Times New Roman", absent),
            ("Cantarell", env_sig(412.111, 640.0, 988.5, 121.4)),
            ("Open Sans", env_sig(418.9, 651.2, 1002.4, 123.1)),
        ]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 1 });
    assert!(
        res.pruned.is_empty(),
        "有可用替身时不该移除声称族：{:?}",
        res.pruned
    );
    assert_eq!(res.reassigned, vec!["Times New Roman".to_string()]);
    assert_eq!(res.assigned.len(), 1);
    assert_ne!(res.assigned[0].face, "GB_ST_SUPER");
    // 候选池里第一个可用的是 Cantarell（同签名的 Cantarell Bold 不在本 probe 里）。
    assert_eq!(res.assigned[0].face, "Cantarell");
    assert_eq!(res.assigned[0].file, probe[1].file);
}

#[test]
fn fc_prune_drops_when_no_spare() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
        latin: true,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Times New Roman", absent), ("GB_ST_SUPER", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: -1 });
    assert_eq!(res.pruned, vec!["Times New Roman".to_string()]);
    assert!(res.assigned.is_empty());
}

#[test]
fn fc_prune_keeps_floor_instead_of_shrinking_forever() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
        latin: true,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Times New Roman", absent), ("GB_ST_SUPER", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 20 });
    assert_eq!(res.assigned.len(), 1, "低于下限时应保留原样");
    assert!(res.pruned.is_empty(), "保留下限时不该报告已剔除");
    assert!(res.floor_backoff);
    assert_eq!(res.kept, 1);
}

#[test]
fn fc_prune_exempts_symbol_claims() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "Noto Sans Lydian".into(),
        file: "/b.ttf".into(),
        sig: bad,
        latin: false,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Segoe UI Emoji".into(),
        face: "Noto Sans Lydian".into(),
        file: "/b.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(396.0, 360.0, 1080.0, 252.0);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Segoe UI Emoji", absent), ("Noto Sans Lydian", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 1 });
    assert_eq!(res.assigned.len(), 1);
    assert!(res.pruned.is_empty());
}

#[test]
fn fc_prune_no_baseline_is_noop() {
    let assigned = vec![FcAssign {
        claim: "Arial".into(),
        face: "C059".into(),
        file: "/c.otf".into(),
        sig: sig_fixture(1.0, 2.0, 3.0, 4.0),
    }];
    let res = fc_prune_by_env_absent(
        &assigned,
        &[],
        &FcEnvMeasure::default(),
        FcEnvPruneOption::default(),
    );
    assert_eq!(res.assigned.len(), 1);
    assert!(res.pruned.is_empty());
    assert_eq!(res.kept, 1);
}

#[test]
fn fc_env_probe_page_uses_72px_no_suffix() {
    let page = fc_env_probe_page(&["Times New Roman".to_string()]);
    for want in ["'72px \"'+f+'\"'", FC_ABSENT_PROBE_NAME, "iiiiimmmmmm"] {
        assert!(page.contains(want), "环境内测量页缺少 {want:?}");
    }
    assert!(
        !page.contains("\", monospace") && !page.contains("\", sans-serif"),
        "测量页带了后备后缀"
    );
    assert_eq!(FC_ABSENT_PROBE_NAME, "__nx_absent_font__");
}

#[test]
fn fc_env_with_single_key() {
    let base: Vec<String> = ["LANG=zh_CN", "PATH=/usr/bin", "FONTCONFIG_FILE=/host.conf"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let got = fc_env_with(
        &base,
        &[
            "LANG=ja-JP".to_string(),
            "FONTCONFIG_FILE=/env.conf".to_string(),
        ],
    );
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    for e in &got {
        *n.entry(e.split('=').next().unwrap_or("").to_string())
            .or_default() += 1;
    }
    for (k, c) in &n {
        assert_eq!(*c, 1, "{k} 出现 {c} 次: {got:?}");
    }
    for want in ["LANG=ja-JP", "FONTCONFIG_FILE=/env.conf", "PATH=/usr/bin"] {
        assert!(got.iter().any(|e| e == want), "缺少 {want:?}: {got:?}");
    }
    // 上一轮的扩展用例：overrides 自身同名只留最后一条。
    let got2 = fc_env_with(
        &base,
        &[
            "FOO=1".to_string(),
            "FOO=2".to_string(),
            "BAR=3".to_string(),
        ],
    );
    assert_eq!(got2.iter().filter(|e| e.starts_with("FOO=")).count(), 1);
    assert!(got2.contains(&"FOO=2".to_string()));
}

#[test]
fn fc_metric_clusters_groups_same_width_cluster_sizes() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
    ];
    let cl = fc_metric_clusters(&probe);
    assert_eq!(
        cl.get(&gb.key()).map(Vec::len),
        Some(3),
        "同度量的三个字面必须在同一簇"
    );
    assert_eq!(cl.len(), 2);
}

fn table_matcher(conf: &str, name: &str) -> Option<FcResolveFace> {
    let _ = conf;
    let gb = |fam: &str, file: &str| {
        Some(FcResolveFace {
            family: fam.into(),
            file: file.into(),
        })
    };
    match name {
        FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => gb(
            "GB_SS_GB18030",
            "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf",
        ),
        "Times New Roman" => gb(
            "Times New Roman",
            "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf",
        ),
        _ => None,
    }
}

#[test]
fn fc_converge_reserves_whole_cluster() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: probe[1].file.clone(),
        sig: gb,
    }];
    let dir = tempdir("whole");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Times New Roman".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        table_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        res.landing, "Cantarell",
        "落点应是扫描顺序第一（/c.otf → Cantarell）"
    );
    for want in ["GB_SS_GB18030", "GB_SS_GB18030_Extended", "国标宋体"] {
        assert!(
            res.reserved.iter().any(|r| r == want),
            "同度量的 {want} 必须被排除，实际 {:?}",
            res.reserved
        );
    }
    assert_eq!(res.assigned.len(), 1, "应换到替身并保住声称面");
    assert_ne!(
        res.assigned[0].sig.key(),
        gb.key(),
        "换到的字面仍在同度量簇里"
    );
    assert_eq!(res.reassigned, vec!["Times New Roman".to_string()]);
    assert!(res.pruned.is_empty());
}

#[test]
fn fc_converge_drops_when_no_spare_left() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/g.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/g2.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: "/g2.ttf".into(),
        sig: gb,
    }];
    fn no_spare_matcher(_conf: &str, name: &str) -> Option<FcResolveFace> {
        match name {
            FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => Some(FcResolveFace {
                family: "GB_SS_GB18030".into(),
                file: "/g.ttf".into(),
            }),
            "Times New Roman" => Some(FcResolveFace {
                family: "Times New Roman".into(),
                file: "/g2.ttf".into(),
            }),
            _ => None,
        }
    }
    let dir = tempdir("nospare");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Times New Roman".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        no_spare_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        res.pruned,
        vec!["Times New Roman".to_string()],
        "没有替身时应移除而不是放回同宽族"
    );
    assert!(
        res.assigned.iter().all(|a| a.sig.key() != gb.key()),
        "被排除簇里的字面不许再被分配"
    );
}

fn clean_matcher(_conf: &str, name: &str) -> Option<FcResolveFace> {
    let c = || {
        Some(FcResolveFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
        })
    };
    match name {
        FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => c(),
        "Arial" => Some(FcResolveFace {
            family: "Arial".into(),
            file: "/w.ttf".into(),
        }),
        _ => None,
    }
}

#[test]
fn fc_converge_stops_when_clean() {
    let probe = vec![
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Arial".into(),
        face: "Wordmark".into(),
        file: "/w.ttf".into(),
        sig: probe[1].sig,
    }];
    let dir = tempdir("clean2");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Arial".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        clean_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(res.ok, "干净配置应当收敛");
    assert!(res.converged);
    assert!(res.reassigned.is_empty() && res.pruned.is_empty());
    assert_eq!(res.reserved, vec!["Cantarell".to_string()]);
    assert_eq!(res.assigned, assigned);
}

#[test]
fn fc_class_key_varies_with_inputs() {
    let probe = probe_fixture();
    let claims = claim_fixture();
    let k1 = fc_class_key("windows", &claims, &probe);
    assert_eq!(k1, fc_class_key("windows", &claims, &probe));
    assert_ne!(k1, fc_class_key("macos", &claims, &probe));
    assert_eq!(k1.len(), 64);
    let mut p2 = probe.clone();
    p2[0].sig.im += 0.01;
    assert_ne!(k1, fc_class_key("windows", &claims, &p2));
    let mut p3 = probe.clone();
    p3[0].latin = false;
    assert_ne!(k1, fc_class_key("windows", &claims, &p3));
}

#[test]
fn fc_class_cache_round_trip() {
    let dir = tempdir("cache");
    let (probe, assigned) = converge_probe_and_assign();
    let claims = vec!["Times New Roman".to_string()];
    let conv = fc_converge_by_class(
        &dir,
        &dir,
        &claims,
        &probe,
        &assigned,
        &[],
        3,
        table_matcher,
    );
    let key = fc_class_key("windows", &claims, &probe);
    write_fc_class_cache(&dir, &key, &conv);
    let got = read_fc_class_cache(&dir, &key).expect("hit");
    assert_eq!(got, conv);
    assert!(read_fc_class_cache(&dir, "other-key").is_none());
    assert!(read_fc_class_cache("", &key).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
// ---------------------------------------------------------------------------
// extinject（Go launcher/extinject_test.go）
// ---------------------------------------------------------------------------

#[test]
fn write_inject_extension_manifest_and_script() {
    let profile = tempdir("ext");
    let script_text = "/* probe */\nvar x = '<&>';";
    let dir = write_inject_extension(&profile, script_text).expect("write");
    assert_eq!(
        std::path::Path::new(&dir),
        std::path::Path::new(&profile).join(DIR_INJECT_EXT)
    );
    let mf = std::fs::read_to_string(std::path::Path::new(&dir).join("manifest.json"))
        .expect("manifest");
    assert_eq!(mf, INJECT_EXT_MANIFEST);
    let v: serde_json::Value = serde_json::from_str(&mf).expect("json");
    assert_eq!(v["manifest_version"], 3);
    assert_eq!(v["content_scripts"][0]["run_at"], "document_start");
    assert_eq!(v["content_scripts"][0]["world"], "MAIN");
    assert_eq!(v["content_scripts"][0]["all_frames"], true);
    assert_eq!(v["content_scripts"][0]["match_about_blank"], true);
    assert_eq!(v["content_scripts"][0]["match_origin_as_fallback"], true);
    assert_eq!(v["content_scripts"][0]["js"][0], "inject.js");
    assert_eq!(v["content_scripts"][0]["matches"][0], "<all_urls>");
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&dir).join("inject.js")).expect("js"),
        script_text
    );
    assert!(inject_ext_ready(&dir));
    // 幂等：再写一次内容跟随新脚本。
    let dir2 = write_inject_extension(&profile, "/* v2 更长的一段脚本 */").expect("write2");
    assert_eq!(dir, dir2);
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&dir).join("inject.js")).expect("js2"),
        "/* v2 更长的一段脚本 */"
    );
    assert!(inject_ext_ready(&dir));
    remove_inject_extension(&profile).expect("remove");
    assert!(!std::path::Path::new(&dir).exists());
    assert!(
        remove_inject_extension(&profile).is_ok(),
        "删不存在的目录也应成功"
    );
    assert!(write_inject_extension("", "x").is_err());
    assert!(write_inject_extension(&profile, "").is_err());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn inject_ext_ready_rejects_broken() {
    assert!(!inject_ext_ready(""));
    let dir = tempdir("broken");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(std::path::Path::new(&dir).join("manifest.json"), "not json").expect("w");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(
        std::path::Path::new(&dir).join("manifest.json"),
        "{\"manifest_version\":2,\"content_scripts\":[{}]}",
    )
    .expect("w");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(
        std::path::Path::new(&dir).join("manifest.json"),
        INJECT_EXT_MANIFEST,
    )
    .expect("w");
    assert!(!inject_ext_ready(&dir), "缺 inject.js 不算就绪");
    std::fs::write(std::path::Path::new(&dir).join("inject.js"), "").expect("w");
    assert!(!inject_ext_ready(&dir), "空 inject.js 不算就绪");
    std::fs::write(std::path::Path::new(&dir).join("inject.js"), "x").expect("w");
    assert!(inject_ext_ready(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// fonts_touch_test.go（全部 10 条：脚本文本结构断言 + 候选表覆盖，不需要 JS 引擎）
// ---------------------------------------------------------------------------

/// 「一处真相」的四个形状：探测一次并缓存、FontFaceSet 内容交回原生、check 走实测判据。
#[test]
fn fonts_single_source_of_truth() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261206));
    for (name, marker) in [
        ("字体探测函数", "function probeRenderable("),
        ("探测结果缓存", "var FONT_PROBE = null;"),
        ("缓存命中分支", "if (FONT_PROBE) {"),
        ("三档后备比对", "FALL: ['monospace', 'sans-serif', 'serif']"),
        ("阴性对照族", "__nx_probe_absent_font__"),
    ] {
        assert!(s.contains(marker), "字体补丁缺少 {name}（找 {marker:?}）");
    }
    // 反方向：重新出现这些形状 = 又为了让 check 有内容而伪造 FontFaceSet
    // （空白页 size=12，真 Chrome 是 0）。
    for bad in [
        "size: function () { return FACES.length; }",
        "size: function () { return FAMILIES.length; }",
        "var FACES = [];",
        "function makeFace(family)",
        "defMethod(FSP, 'forEach'",
        "defMethod(FSP, 'has'",
    ] {
        assert!(
            !s.contains(bad),
            "FontFaceSet 又被伪造了（{bad:?}）—— 空白页 size 会从 0 变回声称数，一行 document.fonts.size === 0 就识破"
        );
    }
    assert!(
        s.contains("var origCheck = fonts.check;"),
        "check() 的接管整段消失了 —— 系统字体可查询性会退回内核的恒真实现"
    );
    // check 的分流口径（第三条路）：候选表内实测、表外交回宿主。
    for (name, marker) in [
        ("check 读可渲染集", "return { mine: true, ok: true };"),
        (
            "可渲染集来自探测",
            "FONT_RENDER_SET = res.renderable || [];",
        ),
        ("check 结果缓存", "CHECK_CACHE[k] = ok;"),
        (
            "check 走同一判据",
            "nxFontRenderable(fam, meas.ctx, meas.mtext, meas.base)",
        ),
        ("通用族单独判", "function isGenericFamily(fam) {"),
        (
            "分流点=候选表",
            "if (!Object.prototype.hasOwnProperty.call(CAND_SET, k)) return { mine: false, ok: false };",
        ),
        ("表外交回宿主", "Reflect.apply(origCheck, this, arguments);"),
    ] {
        assert!(s.contains(marker), "check() 缺少 {name}（找 {marker:?}）");
    }
    for bad in [
        "if (CAND_SET[k]) return false;",
        "if (Object.prototype.hasOwnProperty.call(KNOWN, k)) return true;",
    ] {
        assert!(
            !s.contains(bad),
            "check() 又按声称面/候选表闸门回答（{bad:?}）—— 那是 14–26 个矛盾的来源"
        );
    }
    assert!(
        !s.contains("var FOREIGN = {"),
        "patchFontsJS 里还留着 FOREIGN 否定表（与探测不共源）"
    );
    assert!(
        !(s.contains("0x811c9dc5") && s.contains("res.width + off")),
        "measureText 仍在给 width 叠按族名派生的假偏移"
    );
    assert!(
        !s.contains("// ±0.4px，按族名哈希定符号与幅度"),
        "patchFontsJS 里还留着 ±0.4px 偏移的实现"
    );
}

/// 探测的**输入**必须仍由 CFG 提供（候选表比输出窄会把宿主真有的字体一起藏掉）。
#[test]
fn fonts_probe_candidates_come_from_config() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261206));
    assert!(
        s.contains("var CANDIDATES = CFG.fontFamilies || [];"),
        "探测没有从 CFG.fontFamilies 取候选集"
    );
}

/// 触控补丁的档位门控：`maxTouchPoints > 0` 才装，0 档必须完全不动内核现状。
#[test]
fn touch_patch_gated_on_max_touch_points() {
    let s = script(&win_gaps(os_type::WINDOWS, 19));
    for (name, marker) in [
        ("触控补丁函数", "function patchTouch()"),
        ("档位门控", "if (!(TP > 0)) return;"),
        ("内核已有则不覆盖", "if ('ontouchstart' in G) return;"),
        (
            "四类触控 handler",
            "var PROPS = ['ontouchstart', 'ontouchmove', 'ontouchend', 'ontouchcancel'];",
        ),
        ("window 上装", "installOn(G, PROPS);"),
        (
            "Document.prototype 上装",
            "installOn(Document.prototype, PROPS)",
        ),
        (
            "HTMLElement.prototype 上装",
            "installOn(HTMLElement.prototype, PROPS)",
        ),
        (
            "createEvent 补 TouchEvent",
            "t.toLowerCase() === 'touchevent'",
        ),
    ] {
        assert!(s.contains(marker), "触控补丁缺少 {name}（找 {marker:?}）");
    }
    assert!(
        s.contains("try { patchTouch(); } catch (e) {}"),
        "boot() 里没有 patchTouch() —— 补丁是死代码"
    );
    assert!(!s.contains("@@NXTOUCH@@"), "占位符 @@NXTOUCH@@ 未替换");
}

/// 不把 `typeof` 做成 function：真机 `window.ontouchstart` 默认是 null（typeof 是 "object"）。
#[test]
fn touch_handler_not_faked_as_function() {
    let s = script(&win_gaps(os_type::WINDOWS, 19));
    assert!(
        !(s.contains("return function () {};") && s.contains("ontouchstart")),
        "触控 handler 被伪造成了函数（真机默认值是 null）"
    );
    assert!(
        s.contains("var next = (typeof val === 'function') ? val : null;"),
        "setter 没有把非可调用值归一成 null（与原生 EventHandler 语义不符）"
    );
    assert!(
        s.contains("throw scrubThrow(new TypeError('Illegal invocation'));"),
        "handler getter/setter 缺少非法接收者校验"
    );
}

/// 候选表必须覆盖宿主真有的核心族（探测只能收缩、不能扩张）。
#[test]
fn font_candidates_contain_host_renderable_families() {
    let mut w = win_gaps(os_type::WINDOWS, 1);
    w.font_random_switch = false;
    let cfg = build_config(&w, &from_window(&w), "");
    let have: std::collections::BTreeSet<String> =
        cfg.font_families.iter().map(|f| f.to_lowercase()).collect();
    for fam in [
        "Arial",
        "Times New Roman",
        "Courier New",
        "Cambria Math",
        "Segoe UI Emoji",
        "Bahnschrift",
        "Segoe Fluent Icons",
        "MS Outlook",
    ] {
        assert!(
            have.contains(&fam.to_lowercase()),
            "候选表缺 {fam} —— 探测会把它一起漏掉"
        );
    }
}

/// fix-shape 的三道新判据真的在探测里，且矛盾族在**分组之前**就被砍。
#[test]
fn fonts_probe_groups_by_shape() {
    let s = script(&win_gaps(os_type::WINDOWS, 1));
    for (name, marker) in [
        (
            "形状向量：等宽判定（相对阈值）",
            "var tol = Math.max(0.01, ma * 0.005);",
        ),
        ("形状向量：i/m 比", "im: Math.round(ia / ma * 1000) / 1000"),
        (
            "形状向量：kerning 比",
            "kern: Math.round(AV / (A + V) * 1000) / 1000",
        ),
        (
            "形状向量：大小写宽比",
            "capX: Math.round(W / ia * 100) / 100",
        ),
        ("名字-形状矛盾判据", "function shapeContradicts(fam, sh) {"),
        ("等宽族表", "var FONT_MONOSPACE = {"),
        ("比例族表", "var FONT_PROPORTIONAL = {"),
        ("形状类归组", "var byShape = {};"),
        ("12px 整数宽", "r12 = String(Math.round(w12));"),
        ("12px 归组", "var byRound = {};"),
        ("同档并列的次级序", "function fontCanon(fam) {"),
        ("并列比较", "function betterFont(a, b) {"),
    ] {
        assert!(s.contains(marker), "形状判据缺失：{name}（找 {marker:?}）");
    }
    let i_contra = s
        .find("if (shapeContradicts(fam, sh)) {")
        .expect("找不到 shapeContradicts 的调用点");
    let i_shape = s.find("var byShape = {};").expect("找不到 byShape");
    assert!(
        i_contra < i_shape,
        "名字-形状校验必须排在形状类分组之前（contra@{i_contra} shape@{i_shape}）"
    );
    assert!(
        s.contains("if (!ss.ok) continue;"),
        "探测没有继续保留「不是回落」这道判据（会开始声称画不出来的族）"
    );
    assert!(
        !s.contains("if (!cur || e.rank < cur.rank) win[e.sig] = e;"),
        "探测仍只按三档浮点签名分组（Georgia 等宽退化会复发）"
    );
}

/// 保留优先级：别名命中优先于 fallback 命中（砍族时必须留宽度是真值的那个名字）。
#[test]
fn fonts_rank_alias_beats_fallback() {
    let s = script(&win_gaps(os_type::WINDOWS, 1));
    for (name, marker) in [
        ("别名表", "var FONT_ALIAS = {"),
        ("偏好表", "var FONT_PREF = ["),
        ("图标字体表", "var FONT_ICON = {"),
        (
            "别名档排最前",
            "if (FONT_ALIAS[k]) return FONT_NATIVE[k] ? 0 : 1;",
        ),
        (
            "平台本族名表",
            "var FONT_NATIVE = (CFG.platform === 'MacIntel') ? FONT_NATIVE_MAC : FONT_NATIVE_WIN;",
        ),
        (
            "偏好档按序号",
            "if (typeof pi === 'number') return 100 + pi;",
        ),
        ("图标档排最后", "if (FONT_ICON[k]) return 900;"),
    ] {
        assert!(
            s.contains(marker),
            "保留优先级缺失：{name}（找 {marker:?}）"
        );
    }
    for fam in [
        "'arial': 1",
        "'times new roman': 1",
        "'courier new': 1",
        "'palatino linotype': 1",
        "'helvetica': 1",
        "'liberation sans': 1",
        "'dejavu serif': 1",
        "'noto sans cjk sc': 1",
    ] {
        assert!(
            s.contains(fam),
            "别名表缺 {fam} —— 该族与回落族同宽时会被误砍"
        );
    }
    assert!(
        s.contains("'segoe ui', 'calibri', 'tahoma', 'verdana'"),
        "FONT_PREF 开头不是 Segoe UI > Calibri > Tahoma > Verdana 这一序"
    );
    for fam in ["'marlett': 1", "'webdings': 1", "'segoe mdl2 assets': 1"] {
        assert!(
            s.contains(fam),
            "图标字体表缺 {fam} —— 它会与正文族同宽并抢走名额"
        );
    }
}

/// 「五者相等」的出口链：声称集合只来自探测结果，`patchFonts` 里 `CFG.fontFamilies` 只出现 1 次。
#[test]
fn fonts_five_way_equal_invariant() {
    let s = script(&win_gaps(os_type::WINDOWS, 1));
    assert!(
        s.contains("FAMILIES = probed || [];"),
        "FAMILIES 不是来自探测结果（五者不可能同源）"
    );
    let start = s.find("function patchFonts()").expect("找不到 patchFonts");
    let body = &s[start..];
    let n = body.matches("CFG.fontFamilies").count();
    assert_eq!(
        n, 1,
        "patchFonts 里 CFG.fontFamilies 出现 {n} 次（应恰好 1 次：只作为探测输入）"
    );
    assert!(
        !body.contains("FACES.push"),
        "声称集合又被塞进 FontFaceSet 了 —— 空白页 size 会 ≠ 0"
    );
}

/// N3 禁令的第二道锁：探测与声称都不许按族名派生出宽度偏移。
#[test]
fn fonts_no_synthetic_width_padding() {
    let s = script(&win_gaps(os_type::WINDOWS, 1));
    let start = s
        .find("function probeRenderable(")
        .expect("找不到 probeRenderable");
    let end = s.find("function patchFonts()").expect("找不到 patchFonts");
    assert!(start < end, "probeRenderable 应出现在 patchFonts 之前");
    let body = &s[start..end];
    // 探测主体现在是共享函数 nxFontProbe（FontProbeJS，verify 也用同一份）：两张文本都要查。
    let impl_js = font_probe_js();
    for txt in [body, impl_js.as_str()] {
        for bad in ["+ off", "+ofs", "syntheticOffset", "widthPad"] {
            assert!(
                !txt.contains(bad),
                "探测里出现了按族派生的宽度偏移（{bad:?}）—— 那是已被删掉的假偏移老路"
            );
        }
    }
    assert!(
        impl_js.contains("return +mtext.call(ctx, s).width;"),
        "nxFontProbe 没有直接取 measureText().width —— 有人改成了加工后的值"
    );
}

/// fix-check 的核心形状：check() 与「能不能画出来」共用同一个判据实现，且与候选表/存活集解耦。
#[test]
fn fonts_check_is_measured_not_tabulated() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261206));
    let impl_js = font_probe_js();
    for (name, marker) in [
        ("测量常量单源", "function nxFontMetrics() {"),
        ("基线单源", "function nxFontMeasureBase(ctx, mtext) {"),
        ("可渲染签名", "function nxFontSig(fam, ctx, mtext, base) {"),
        (
            "可渲染判据",
            "function nxFontRenderable(fam, ctx, mtext, base) {",
        ),
    ] {
        assert!(
            impl_js.contains(marker),
            "共享实现缺 {name}（找 {marker:?}）"
        );
    }
    assert!(
        impl_js.contains("var ss = nxFontSig(fam, ctx, mtext, base);"),
        "探测没有走共享判据 nxFontSig（两条通路会再次分叉）"
    );
    let n = impl_js
        .matches("['monospace', 'sans-serif', 'serif']")
        .count();
    assert_eq!(
        n, 1,
        "三档后备在共享实现里出现 {n} 次（应恰好 1 次，只在 nxFontMetrics）"
    );
    assert!(
        impl_js.contains("renderable: renderable"),
        "nxFontProbe 没有返回 renderable 集合（check 只能退回批次存活集）"
    );
    assert!(
        s.contains("FONT_RENDER_SET = res.renderable || [];"),
        "可渲染集合没有落缓存 —— check 会每次都跑 canvas"
    );
    assert!(
        s.contains("return { mine: true, ok: true };"),
        "check 没有走 RENDER_SET 快路（高频调用会卡首屏）"
    );
    let start = s.find("function patchFonts()").expect("找不到 patchFonts");
    let body = &s[start..];
    assert!(
        body.contains("var CAND_SET = {};"),
        "CAND_SET 不存在 —— check 无法把候选表外的名字交回宿主"
    );
    assert!(
        body.contains(
            "if (!Object.prototype.hasOwnProperty.call(CAND_SET, k)) return { mine: false, ok: false };"
        ),
        "候选表外的名字没有交回宿主（check 会替宿主回答表外的名字）"
    );
    assert!(
        !body.contains("if (CAND_SET[k]) return false;"),
        "CAND_SET 又变成「表内一律答 false」的闸门（fix-shape 的回归）"
    );
    assert!(
        !body.contains("if (KNOWN[k]) return true;"),
        "check 又按批次存活集答 true —— 两条通路重新分叉"
    );
}

/// FontFace.load 对齐必须门控在候选表内且 renderable 的族上；图标字体用原生
/// local() 探测补足可查询性；状态覆盖走原型 getter + WeakMap，不在 face 实例上
/// 挂自有 status，也不改 FontFaceSet 内容语义。
#[test]
fn fonts_load_alignment_is_gated_to_renderable_candidates() {
    let s = script(&win_gaps(os_type::WINDOWS, 20261206));
    for (name, marker) in [
        (
            "加载原始实现快照",
            "var origLoad = (FaceProto && typeof FaceProto.load === 'function') ? FaceProto.load : null;",
        ),
        (
            "状态原始 getter 快照",
            "var origStatusGet = (stDesc && typeof stDesc.get === 'function') ? stDesc.get : null;",
        ),
        (
            "原生 local() 安装面探测",
            "function nativeLocalLoadable(fam) {",
        ),
        (
            "图标字体 check 补充判据",
            "ok = nativeLocalLoadable(fam) === true;",
        ),
        (
            "覆盖表用 WeakMap",
            "var LOAD_OVERRIDE = (typeof WeakMap === 'function') ? new WeakMap() : null;",
        ),
        (
            "按候选表与 renderable 门控",
            "if (!verdict || !verdict.mine || !verdict.ok) return pr;",
        ),
        (
            "仅对齐原生同步 error",
            "if (nativeStatusOf(face) !== 'error') return pr;",
        ),
        ("记录已对齐解析值", "LOAD_OVERRIDE.set(face, resolved);"),
        (
            "status getter 形状",
            "defGetter(FaceProto, 'status', mkGetter('status', function () {",
        ),
        (
            "loaded getter 形状",
            "defGetter(FaceProto, 'loaded', mkGetter('loaded', function () {",
        ),
        (
            "吞掉原始 rejection 噪声",
            "try { pr.then(function () {}, function () {}); } catch (e) {}",
        ),
    ] {
        assert!(
            s.contains(marker),
            "FontFace.load 对齐缺少 {name}（找 {marker:?}）"
        );
    }
    let start = s
        .find("// ---- 2b) FontFace.load")
        .expect("找不到 FontFace.load 对齐段");
    let end = s
        .find("// ---- 3) FontFaceSet")
        .expect("找不到 FontFaceSet 段");
    let body = &s[start..end];
    for bad in [
        "FACES.push",
        "document.fonts.add",
        "face.status =",
        "Object.defineProperty(face,",
    ] {
        assert!(
            !body.contains(bad),
            "FontFace.load 对齐破坏了原生形状/集合语义（{bad:?}）"
        );
    }
}

// ---------------------------------------------------------------------------
// 额外：Go `Preview` 与 Config 反序列化的交叉校验辅助
// ---------------------------------------------------------------------------

#[test]
fn config_of_round_trips_script() {
    let cfg = config_for(&win(), &from_window(&win()), NOW);
    let (js, pinned) =
        render_with_marker(&cfg, "_nx0123456789ab", "nxsrc-0123456789ab", 0x5bd1_e995);
    assert_eq!(marker_key_of(&js), "_nx0123456789ab");
    assert_eq!(source_tag_of(&js), "nxsrc-0123456789ab");
    let back = config_of(&js).expect("ConfigOf");
    assert_eq!(back, pinned);
}

#[test]
fn invalid_source_tag_falls_back_in_render() {
    let cfg = config_for(&win(), &from_window(&win()), NOW);
    let (js, pinned) = render_with_marker(&cfg, "_nx0123456789ab", "nxsrc-abc def", SALT_PROBE);
    assert_eq!(pinned.source_tag, "nxsrc-deadbeef");
    assert_eq!(source_tag_of(&js), "nxsrc-deadbeef");
    assert!(!js.contains("nxsrc-abc def"));
}

const SALT_PROBE: u32 = 0x5bd1_e995;

fn converge_probe_and_assign() -> (Vec<FcProbeFace>, Vec<FcAssign>) {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: probe[1].file.clone(),
        sig: gb,
    }];
    (probe, assigned)
}
