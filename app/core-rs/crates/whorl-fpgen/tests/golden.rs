//! golden：与 Go 导出的夹具逐项比对（`app/core/internal/fpgen/export_golden_test.go`）。
//!
//! 夹具路径：`<crate>/testdata/fpgen/`。JSON 按解析后的值比（键序无关）。

use std::path::PathBuf;

use whorl_fpgen::{
    BrandVersion, Expected, Fingerprint, GPUAdapterInfo, Voice, apply, derive_brands,
    derive_user_agent, expected_for, expected_of, font_families_for, fonts_for, from_window,
    generate, kernel_gpu_for, platform_version_for, screen_warnings, taskbar_fallback_for,
    voices_for, web_gpu_adapter_for, web_gpu_available, web_gpu_format_for,
};
use whorl_golden::{assert_text, load_json, testdata_dir};
use whorl_model::Window;
use whorl_model::defaults::default_window_fingerprint;

fn dir() -> PathBuf {
    testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

fn golden_cases() -> Vec<(String, String, i64)> {
    let mut cs = Vec::new();
    for seed in [880303i64, 100001, 1796571029070] {
        for os in ["windows", "macos", "linux"] {
            cs.push((format!("seed-{seed}-{os}"), os.to_string(), seed));
        }
    }
    cs
}

fn j<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).expect("serialize")
}

/// JSON 数值归一：Go 把整值的 float 写成 `1`，serde 写 `1.0` —— 解析后数值相等即等价
/// （ARCHITECTURE §4「JSON 比对按解析后的值」）。递归把整值浮点折成整数表示。
fn norm(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && f.fract() == 0.0
                && f.abs() < 9.0e15
                && n.to_string().contains('.')
            {
                return serde_json::Value::from(f as i64);
            }
            serde_json::Value::Number(n)
        }
        serde_json::Value::Array(a) => serde_json::Value::Array(a.into_iter().map(norm).collect()),
        serde_json::Value::Object(m) => {
            serde_json::Value::Object(m.into_iter().map(|(k, x)| (k, norm(x))).collect())
        }
        other => other,
    }
}

fn sample_windows() -> Vec<(String, Window)> {
    let mk = |os: &str, seed: i64| -> Window {
        let mut w = default_window_fingerprint(os);
        w.name = "golden".into();
        // Preserve the placement in the historical Go fixture.
        w.screen_location = whorl_model::screen_location::TOP_LEFT.into();
        let fp = generate(os, seed);
        apply(&mut w, &fp);
        w
    };
    let mut win = mk("windows", 880303);
    let mac = mk("macos", 100001);
    let linux = mk("linux", 1796571029070);

    let mut decl = mk("windows", 880303);
    decl.name = "golden-declared".into();
    decl.device_cpu = 16;
    decl.device_memory = 8;
    decl.user_agent_manual = true;
    decl.user_agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) CUSTOM-UA/1.0".into();
    decl.web_gl_firm = "Google Inc. (NVIDIA)".into();
    decl.web_gl_version =
        "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)".into();
    decl.timezone = "Asia/Tokyo".into();
    decl.language_view = "ja-JP".into();
    decl.max_touch_points = 5;
    decl.taskbar_height = 30;
    decl.brand = "Edge".into();
    decl.brand_version = "149.0.0.0".into();
    decl.os_version = "Windows 11 23H2".into();
    decl.platform_version = "10.0.0".into();
    decl.touch_device_type = "laptop".into();
    decl.startup_url = "https://example.com/start?a=1".into();
    win.name = "golden".into();
    vec![
        ("win".into(), win),
        ("mac".into(), mac),
        ("linux".into(), linux),
        ("declared".into(), decl),
    ]
}

#[test]
fn generate_matches_go() {
    let d = dir();
    for (name, os, seed) in golden_cases() {
        let fp: Fingerprint = generate(&os, seed);
        assert_eq!(
            norm(j(&fp)),
            norm(load_json(&d, &format!("fpgen/generate-{name}.json"))),
            "{name}"
        );
        // 序列化再反序列化必须往返（store 兼容）
        let raw = serde_json::to_string(&fp).unwrap();
        let back: Fingerprint = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, fp);
    }
    // whorl_golden::assert_text 的字节级通道：Rust 值的紧凑 JSON 与 Go 夹具解析后
    // 再紧凑序列化的结果逐字节一致。
    let go_text = serde_json::to_string(&norm(load_json(
        &d,
        "fpgen/generate-seed-880303-windows.json",
    )))
    .unwrap();
    let rust_text = serde_json::to_string(&norm(j(&generate("windows", 880303)))).unwrap();
    let probe_dir =
        std::env::temp_dir().join(format!("whorl-fpgen-golden-probe-{}", std::process::id()));
    std::fs::create_dir_all(&probe_dir).unwrap();
    std::fs::write(probe_dir.join("go-compact.json"), &go_text).unwrap();
    assert_text(&probe_dir, "go-compact.json", &rust_text);
    let _ = std::fs::remove_dir_all(&probe_dir);
}

#[test]
fn generate_is_deterministic_and_valid() {
    for seed in [
        12345i64,
        999,
        10000,
        2147483647,
        42,
        880303,
        100001,
        1796571029070,
    ] {
        for os in ["windows", "macos", "linux"] {
            let a = generate(os, seed);
            let b = generate(os, seed);
            assert_eq!(a, b, "{os}/{seed}");
            assert_eq!(a.seed, seed);
            let probs = whorl_fpgen::validate(&a);
            assert!(probs.is_empty(), "{os}/{seed}: {probs:?}");
        }
    }
    // 未知 osType 回落 windows；seed=0 抬成 10000
    assert_eq!(generate("solaris", 7).os_type, "windows");
    assert_eq!(generate("windows", 0).seed, 10000);
}

#[test]
fn kernel_gpu_matches_go() {
    let d = dir();
    let rows = load_json(&d, "fpgen/kernel-gpu.json");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 9);
    for r in rows {
        let os = r["osType"].as_str().unwrap();
        let seed = r["seed"].as_i64().unwrap();
        let got = kernel_gpu_for(os, seed);
        if r["ok"].as_bool().unwrap() {
            let (v, rr) = got.expect("kernel gpu");
            assert_eq!(v, r["vendor"].as_str().unwrap(), "{os}/{seed}");
            assert_eq!(rr, r["renderer"].as_str().unwrap(), "{os}/{seed}");
        } else {
            assert!(got.is_none(), "{os}/{seed}");
        }
    }
}

#[test]
fn expected_matches_go() {
    let d = dir();
    let rows = load_json(&d, "fpgen/expected.json");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let wins = sample_windows();
    for r in rows {
        let name = r["name"].as_str().unwrap();
        let w = wins
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, w)| w)
            .expect("sample window");
        let gow: Window = serde_json::from_value(r["window"].clone()).expect("go window parses");
        assert_eq!(&gow, w, "sample window {name} differs from Go");
        let fp = from_window(w);
        let exp: Expected = expected_of(w, &fp, -300);
        assert_eq!(
            norm(j(&exp)),
            norm(r["expected"].clone()),
            "expected {name}"
        );
        assert_eq!(
            norm(j(&whorl_fpgen::expected_for(w))),
            {
                let mut live = r["expected"].clone();
                let off = whorl_fpgen::expected_for(w).tz_offset;
                live["TZOffset"] = serde_json::json!(off);
                norm(live)
            },
            "expected_for {name}"
        );
    }
}

#[test]
fn expected_for_tz_offset_matches_go() {
    let d = dir();
    let rows = load_json(&d, "fpgen/expected-for-tzoffset.json");
    let wins = sample_windows();
    for r in rows.as_array().unwrap() {
        let name = r["name"].as_str().unwrap();
        let w = wins
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, w)| w)
            .unwrap();
        let e = expected_for(w);
        assert_eq!(e.timezone, r["timezone"].as_str().unwrap(), "{name}");
        assert_eq!(e.locale, r["locale"].as_str().unwrap(), "{name}");
        assert_eq!(e.tz_offset, r["tzOffset"].as_i64().unwrap(), "{name}");
    }
}

#[test]
fn voices_match_go() {
    let d = dir();
    let rows = load_json(&d, "fpgen/voices.json");
    for r in rows.as_array().unwrap() {
        let os = r["osType"].as_str().unwrap();
        let loc = r["locale"].as_str().unwrap();
        let want: Vec<Voice> = serde_json::from_value(r["voices"].clone()).unwrap();
        let got = voices_for(os, loc);
        assert_eq!(got, want, "{os}/{loc}");
    }
}

#[test]
fn fonts_match_go() {
    let d = dir();
    let rows = load_json(&d, "fpgen/fonts.json");
    for r in rows.as_array().unwrap() {
        let os = r["osType"].as_str().unwrap();
        let seed = r["seed"].as_i64().unwrap();
        let random = r["random"].as_bool().unwrap();
        let want: Vec<String> = serde_json::from_value(r["fonts"].clone()).unwrap();
        assert_eq!(fonts_for(os, seed, random), want, "{os}/{seed}/{random}");
    }
    let ff = load_json(&d, "fpgen/font-families.json");
    for r in ff.as_array().unwrap() {
        let input: Vec<String> = serde_json::from_value(r["input"].clone()).unwrap();
        let want: Vec<String> = serde_json::from_value(r["out"].clone()).unwrap();
        assert_eq!(font_families_for(&input), want);
    }
}

#[test]
fn brands_and_ua_match_go() {
    let d = dir();
    for r in load_json(&d, "fpgen/brands.json").as_array().unwrap() {
        let b = r["brand"].as_str().unwrap();
        let v = r["brandVersion"].as_str().unwrap();
        let want: Vec<BrandVersion> = serde_json::from_value(r["brands"].clone()).unwrap();
        assert_eq!(derive_brands(b, v), want, "brands {b:?}/{v:?}");
    }
    for r in load_json(&d, "fpgen/derive-ua.json").as_array().unwrap() {
        let os = r["osType"].as_str().unwrap();
        let b = r["brand"].as_str().unwrap();
        let v = r["brandVersion"].as_str().unwrap();
        let got = derive_user_agent(os, b, v);
        assert_eq!(got, r["userAgent"].as_str().unwrap(), "ua {os}/{b}/{v}");
        // 派生 UA 非空且以平台头开头
        let head = match os {
            "macos" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ",
            "linux" => "Mozilla/5.0 (X11; Linux x86_64) ",
            _ => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ",
        };
        assert!(got.starts_with(head), "{got}");
    }
}

#[test]
fn platform_version_matches_go() {
    let d = dir();
    for r in load_json(&d, "fpgen/platform-version.json")
        .as_array()
        .unwrap()
    {
        let os = r["osType"].as_str().unwrap();
        let ver = r["osVersion"].as_str().unwrap();
        let got = platform_version_for(os, ver);
        if r["ok"].as_bool().unwrap() {
            assert_eq!(
                got.as_deref(),
                Some(r["value"].as_str().unwrap()),
                "{os}/{ver}"
            );
        } else {
            assert_eq!(got, None, "{os}/{ver}");
        }
    }
}

#[test]
fn webgpu_matches_go() {
    let d = dir();
    for r in load_json(&d, "fpgen/webgpu.json").as_array().unwrap() {
        let vendor = r["vendor"].as_str().unwrap();
        let renderer = r["renderer"].as_str().unwrap();
        let want: GPUAdapterInfo = serde_json::from_value(r["info"].clone()).unwrap();
        assert_eq!(
            web_gpu_adapter_for(vendor, renderer),
            want,
            "{vendor} / {renderer}"
        );
    }
    for r in load_json(&d, "fpgen/webgpu-format.json")
        .as_array()
        .unwrap()
    {
        let os = r["osType"].as_str().unwrap();
        assert_eq!(web_gpu_format_for(os), r["format"].as_str().unwrap());
        assert_eq!(web_gpu_available(os), r["on"].as_bool().unwrap());
    }
}

#[test]
fn taskbar_matches_go() {
    let d = dir();
    for r in load_json(&d, "fpgen/taskbar.json").as_array().unwrap() {
        let os = r["osType"].as_str().unwrap();
        let seed = r["seed"].as_i64().unwrap();
        let mut w = default_window_fingerprint(os);
        w.name = "taskbar".into();
        let fp = generate(os, seed);
        apply(&mut w, &fp);
        w.taskbar_height = r["taskbarHeight"].as_i64().unwrap();
        assert_eq!(taskbar_fallback_for(os), r["fallback"].as_i64().unwrap());
        let e = expected_for(&w);
        assert_eq!(e.screen_height, r["screenHeight"].as_i64().unwrap(), "{os}");
        assert_eq!(
            e.avail_height,
            r["availHeight"].as_i64().unwrap(),
            "{os}/tb={}",
            w.taskbar_height
        );
        let want: Vec<String> = serde_json::from_value(r["warnings"].clone()).unwrap();
        assert_eq!(
            screen_warnings(&w, &fp),
            want,
            "{os}/tb={}",
            w.taskbar_height
        );
    }
}
