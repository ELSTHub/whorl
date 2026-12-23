//! golden 逐字节比对：23 组 inject 夹具 + 字体探针/时区/字体表。
//!
//! 初版夹具来自 Go；自模板补丁（analyser/OfflineAudioContext/enumerateDevices）起，
//! 由 `WHORL_REGEN_GOLDEN=1 cargo test -p whorl-inject --test golden` 只重写 `.js`
//! 期望文件（config/meta/preview 仍逐字节比对 Go 导出）。

use std::path::PathBuf;

use whorl_inject::{
    Fingerprint, GeoPoint, Window, canonical_table_js, config_for_geo, font_probe_js,
    js_get_timezone_offset, monospace_table_js, offset_for_timezone_at, preview,
    proportional_table_js, render_with_marker, symbol_only_table_js, timezone_expectation_at,
    zone_offset_seconds,
};

const MARKER: &str = "_nx0123456789ab";
const SOURCE_TAG: &str = "nxsrc-0123456789ab";
const SALT: u32 = 0x5bd1_e995;

fn dir() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR")).join("inject")
}

fn regen_golden() -> bool {
    std::env::var_os("WHORL_REGEN_GOLDEN").is_some_and(|v| v == "1")
}

struct Meta {
    os_type: String,
    seed: i64,
    exit_ip: String,
    geo: GeoPoint,
    now: i64,
    window: Window,
    fingerprint: Fingerprint,
}

fn load_meta(name: &str) -> Meta {
    let v = whorl_golden::load_json(&dir(), &format!("{name}.meta.json"));
    Meta {
        os_type: v["osType"].as_str().unwrap_or_default().to_string(),
        seed: v["seed"].as_i64().unwrap_or_default(),
        exit_ip: v["exitIP"].as_str().unwrap_or_default().to_string(),
        geo: GeoPoint {
            lat: v["geo"]["Lat"].as_f64().unwrap_or(0.0),
            lon: v["geo"]["Lon"].as_f64().unwrap_or(0.0),
            ok: v["geo"]["OK"].as_bool().unwrap_or(false),
        },
        now: v["now"].as_i64().unwrap_or_default(),
        window: serde_json::from_value(v["window"].clone()).expect("window 反序列化"),
        fingerprint: serde_json::from_value(v["fingerprint"].clone())
            .expect("fingerprint 反序列化"),
    }
}

fn check_case(name: &str) {
    let m = load_meta(name);
    let cfg = config_for_geo(&m.window, &m.fingerprint, &m.exit_ip, m.geo, m.now);
    let (js, cfg) = render_with_marker(&cfg, MARKER, SOURCE_TAG, SALT);
    if regen_golden() {
        let path = dir().join(format!("{name}.js"));
        std::fs::write(&path, js.as_bytes())
            .unwrap_or_else(|e| panic!("写入 golden {path:?} 失败: {e}"));
    }
    let expected_js = whorl_golden::load_text(&dir(), &format!("{name}.js"));
    let own = cfg.to_json().expect("to_json");
    let go_cfg_raw = whorl_golden::load_text(&dir(), &format!("{name}.config.json"));
    if own != go_cfg_raw {
        let pos = own
            .bytes()
            .zip(go_cfg_raw.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(own.len().min(go_cfg_raw.len()));
        let lo = pos.saturating_sub(80);
        let hi = (pos + 120).min(go_cfg_raw.len().max(own.len()));
        panic!(
            "{name}: CONFIG 第 {pos} 字节起不一致 (rust len {} go len {})\n--- Go ---\n{}\n--- Rust ---\n{}",
            own.len(),
            go_cfg_raw.len(),
            &go_cfg_raw[lo..hi.min(go_cfg_raw.len())],
            &own[lo..hi.min(own.len())]
        );
    }
    assert_eq!(js.len(), expected_js.len(), "{name}: JS 长度不一致");
    if js != expected_js {
        let pos = js
            .bytes()
            .zip(expected_js.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        let lo = pos.saturating_sub(60);
        let hi = (pos + 80).min(expected_js.len());
        panic!(
            "{name}: JS 在第 {pos} 字节起不一致\n--- Go ---\n{}\n--- Rust ---\n{}",
            &expected_js[lo..hi],
            &js[lo..hi]
        );
    }
    whorl_golden::assert_text(&dir(), &format!("{name}.js"), &js);
    // 交叉校验：Rust 的 Config JSON 与 Go 的逐字节一致，且反序列化回 Config 字段级相等。
    whorl_golden::assert_text(&dir(), &format!("{name}.config.json"), &own);
    let go_cfg: whorl_inject::InjectConfig = serde_json::from_str(&own).expect("round trip");
    assert_eq!(go_cfg, cfg, "{name}: Config 往返不等");
    // Preview 摘要。
    let p = preview(&m.window, &m.fingerprint);
    whorl_golden::assert_text(&dir(), &format!("{name}.preview.txt"), &p);
    // 交叉校验：ExpectedOf 与 Go 导出 meta.expected 解析值相等（字段级）。
    let exp = whorl_inject::expected_of(&m.window, &m.fingerprint, cfg.timezone_offset);
    let meta = whorl_golden::load_json(&dir(), &format!("{name}.meta.json"));
    let exp_v = serde_json::to_value(&exp).expect("serialize expected");
    let e = &meta["expected"];
    for key in [
        "Platform",
        "UserAgent",
        "Languages",
        "Timezone",
        "Locale",
        "ScreenWidth",
        "ScreenHeight",
        "AvailWidth",
        "TZOffset",
        "MaxTouchPoints",
        "UAPlatform",
        "PlatformVersion",
        "GPUVendor",
        "GPURenderer",
        "WebGPUOn",
        "WebGPU",
        "CPUCores",
        "DeviceMemory",
    ] {
        assert_eq!(exp_v[key], e[key], "{name}: expected.{key}");
    }
    for key in ["AvailHeight", "DevicePixelRatio"] {
        assert_eq!(
            exp_v[key].as_f64(),
            e[key].as_f64(),
            "{name}: expected.{key}"
        );
    }
    let _ = m.os_type;
    let _ = m.seed;
}

macro_rules! golden_cases {
    ($($fn_name:ident => $fixture:literal),* $(,)?) => {
        $(
            #[test]
            fn $fn_name() { check_case($fixture); }
        )*
    };
}

golden_cases! {
    seed_880303_windows => "seed-880303-windows",
    seed_880303_macos => "seed-880303-macos",
    seed_880303_linux => "seed-880303-linux",
    seed_100001_windows => "seed-100001-windows",
    seed_100001_macos => "seed-100001-macos",
    seed_100001_linux => "seed-100001-linux",
    seed_1796571029070_windows => "seed-1796571029070-windows",
    seed_1796571029070_macos => "seed-1796571029070-macos",
    seed_1796571029070_linux => "seed-1796571029070-linux",
    var_canvas_noise_off => "var-canvas-noise-off",
    var_canvas_noise_on => "var-canvas-noise-on",
    var_tz_invalid => "var-tz-invalid",
    var_tz_dst => "var-tz-dst",
    var_webrtc_proxy_rewrite => "var-webrtc-proxy-rewrite",
    var_webrtc_proxy_strip => "var-webrtc-proxy-strip",
    var_webrtc_block => "var-webrtc-block",
    var_webrtc_real => "var-webrtc-real",
    var_fonts_full => "var-fonts-full",
    var_fonts_random => "var-fonts-random",
    var_geo_proxy => "var-geo-proxy",
    var_geo_manual_deny => "var-geo-manual-deny",
    var_touch_10 => "var-touch-10",
    var_manual_ua => "var-manual-ua",
}

#[test]
fn font_probe_js_matches_go() {
    whorl_golden::assert_text(&dir(), "font-probe.js", &font_probe_js());
}

#[test]
fn font_tables_match_go() {
    whorl_golden::assert_text(&dir(), "table-monospace.js", &monospace_table_js());
    whorl_golden::assert_text(&dir(), "table-proportional.js", &proportional_table_js());
    whorl_golden::assert_text(&dir(), "table-symbol.js", &symbol_only_table_js());
    whorl_golden::assert_text(&dir(), "table-canonical.js", &canonical_table_js());
}

const WINTER: i64 = 1_796_385_600; // 2026-12-04T12:00:00Z
const SUMMER: i64 = 1_783_166_400; // 2026-07-04T12:00:00Z

#[test]
fn timezone_table_matches_go() {
    let rows = whorl_golden::load_json(&dir(), "tz-table.json");
    for row in rows.as_array().expect("tz-table array") {
        let zone = row["zone"].as_str().unwrap_or_default();
        let winter =
            js_get_timezone_offset(zone, WINTER).unwrap_or_else(|e| panic!("{zone} winter: {e}"));
        let summer =
            js_get_timezone_offset(zone, SUMMER).unwrap_or_else(|e| panic!("{zone} summer: {e}"));
        assert_eq!(
            row["winter"].as_i64().unwrap_or(i64::MIN),
            winter,
            "{zone} winter"
        );
        assert_eq!(
            row["summer"].as_i64().unwrap_or(i64::MIN),
            summer,
            "{zone} summer"
        );
        let (_, wn) = timezone_expectation_at(zone, WINTER).expect("winter name");
        let (_, sn) = timezone_expectation_at(zone, SUMMER).expect("summer name");
        let _ = zone_offset_seconds(zone, WINTER).expect("seconds");
        let _ = offset_for_timezone_at(zone, WINTER).expect("minutes");
        // 时区缩写是已知差异点：只对 Go 导出里非空的值做断言并在失败时给出行号信息。
        assert_eq!(
            wn,
            row["winterName"].as_str().unwrap_or_default(),
            "{zone} winterName"
        );
        assert_eq!(
            sn,
            row["summerName"].as_str().unwrap_or_default(),
            "{zone} summerName"
        );
    }
}

#[test]
fn timezone_errors_match_go() {
    let rows = whorl_golden::load_json(&dir(), "tz-errors.json");
    for row in rows.as_array().expect("tz-errors array") {
        let zone = row["zone"].as_str().unwrap_or_default();
        let want = row["error"].as_str().unwrap_or_default();
        let got = offset_for_timezone_at(zone, WINTER)
            .map(|_| String::new())
            .unwrap_or_else(|e| e.to_string());
        assert_eq!(got, want, "zone {zone:?}");
    }
}
