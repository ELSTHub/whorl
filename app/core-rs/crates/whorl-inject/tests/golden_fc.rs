//! golden：fontconfig 分配 / 渲染 / 打乱 / 簇收敛（Go 导出 `testdata/inject/fc/*`）。
//!
//! `converge-result.json` 用 Go 导出的 `converge-probe.json` 反序列化出 probe，走同一假
//! `fc-match` 表（见 export_golden_test.go 的 `exportFcGolden`）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use whorl_inject::*;

fn dir() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR"))
        .join("inject")
        .join("fc")
}

fn sig(im: f64, w: f64, tqbf: f64, punc: f64) -> FcSig {
    FcSig { im, w, tqbf, punc }
}

/// 与 Go `probeFixture()` 同序同值的 7 个面（最后一个是与 Cantarell 同签名的重复面）。
fn fixture() -> Vec<FcProbeFace> {
    vec![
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
    ]
}

fn claims() -> Vec<String> {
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

fn tempdir(tag: &str) -> String {
    let d = std::env::temp_dir().join(format!(
        "whorl-inject-{tag}-{}-{}",
        std::process::id(),
        rand_hex6()
    ));
    std::fs::create_dir_all(&d).expect("tempdir");
    d.to_string_lossy().into_owned()
}

/// Go 里 `nil` slice 序列化成 `null`，Rust 的 `Vec` 是 `[]`：把一侧的 null 归一成 []。
fn null_to_empty(v: &serde_json::Value, keys: &[&str]) -> serde_json::Value {
    let mut v = v.clone();
    for k in keys {
        if v[*k].is_null() {
            v[*k] = serde_json::json!([]);
        }
    }
    v
}

#[test]
fn fc_allocate_matches_go() {
    let (assigned, dropped) = fc_allocate(&fixture(), &claims());
    let want_a = whorl_golden::load_json(&dir(), "allocate-assigned.json");
    let want_d = whorl_golden::load_json(&dir(), "allocate-dropped.json");
    assert_eq!(
        serde_json::to_value(&assigned).expect("ser"),
        want_a,
        "assigned"
    );
    assert_eq!(
        serde_json::to_value(&dropped).expect("ser"),
        want_d,
        "dropped"
    );
}

#[test]
fn fc_render_xml_matches_go() {
    let (assigned, _) = fc_allocate(&fixture(), &claims());
    let doc = fc_render_xml(
        "/home/u/.whorl/profiles/win_abc/whorl-fc-cache",
        &assigned,
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
            "/usr/share/fonts/x&y/<z>.ttf".to_string(),
        ],
    );
    whorl_golden::assert_text(&dir(), "render.conf", &doc);
    assert!(validate_fontconfig_xml(&doc).is_ok());
}

#[test]
fn fc_shuffle_matches_go() {
    for seed in [1i64, 7, 19] {
        let sh = fc_shuffle(&fixture(), seed);
        let names: Vec<String> = sh.iter().map(|f| f.family.clone()).collect();
        let want = whorl_golden::load_json(&dir(), &format!("shuffle-{seed}.json"));
        assert_eq!(
            serde_json::to_value(&names).expect("ser"),
            want,
            "shuffle-{seed}"
        );
    }
}

#[test]
fn fc_shuffle_allocate_seed19_matches_go() {
    // 夹具由 Go 的 `TestExportGoldenFcShuffleAllocate` 导出：真走 `FcShuffle(probe, 19)` → `FcAllocate`，
    // 形状 `{"assigned":[{"claim":..,"face":..}],"dropped":[..]}`。Rust 侧不再手写任何期望值。
    let want = whorl_golden::load_json(&dir(), "shuffle-allocate-seed19.json");
    let (shuffled, dropped) = fc_allocate(&fc_shuffle(&fixture(), 19), &claims());
    let pairs: Vec<serde_json::Value> = shuffled
        .iter()
        .map(|a| serde_json::json!({"claim": a.claim, "face": a.face}))
        .collect();
    assert_eq!(
        serde_json::Value::Array(pairs),
        want["assigned"],
        "shuffle+allocate seed=19 assigned"
    );
    assert_eq!(
        serde_json::to_value(&dropped).expect("ser"),
        want["dropped"],
        "shuffle+allocate seed=19 dropped"
    );
    // 同一 seed 可复现。
    assert_eq!(
        fc_allocate(&fc_shuffle(&fixture(), 19), &claims()).0,
        shuffled
    );
    // 打乱必须真的改变分配（否则 seed 不参与，跨环境可关联）。
    let (plain, _) = fc_allocate(&fixture(), &claims());
    assert_ne!(shuffled, plain, "seed=19 打乱后的分配应不同于未打乱");
}

#[test]
fn fc_class_key_matches_go() {
    let keys = serde_json::to_value(BTreeMap::from([
        (
            "windows".to_string(),
            fc_class_key("windows", &claims(), &fixture()),
        ),
        (
            "macos".to_string(),
            fc_class_key("macos", &claims(), &fixture()),
        ),
    ]))
    .expect("ser");
    let want = whorl_golden::load_json(&dir(), "class-key.json");
    assert_eq!(keys, want);
}

fn go_matcher(_conf: &str, name: &str) -> Option<FcResolveFace> {
    match name {
        FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => Some(FcResolveFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
        }),
        "Times New Roman" => Some(FcResolveFace {
            family: "Times New Roman".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
        }),
        _ => None,
    }
}

#[test]
fn fc_converge_result_matches_go() {
    let want = whorl_golden::load_json(&dir(), "converge-result.json");
    let probe: Vec<FcProbeFace> =
        serde_json::from_value(whorl_golden::load_json(&dir(), "converge-probe.json"))
            .expect("converge-probe");
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
        sig: sig(65.461, 104.883, 161.918, 19.828),
    }];
    let td = tempdir("fcgolden");
    let res = fc_converge_by_class(
        &td,
        &td,
        &["Times New Roman".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        go_matcher,
    );
    let _ = std::fs::remove_dir_all(&td);
    let got = null_to_empty(
        &serde_json::to_value(&res).expect("ser"),
        &["Pruned", "Reserved", "ReservedClusters", "Reassigned"],
    );
    let want = null_to_empty(
        &want,
        &["Pruned", "Reserved", "ReservedClusters", "Reassigned"],
    );
    assert_eq!(got, want);
}

#[test]
fn fc_prune_result_matches_go() {
    let want = whorl_golden::load_json(&dir(), "prune-result.json");
    let probe: Vec<FcProbeFace> =
        serde_json::from_value(whorl_golden::load_json(&dir(), "converge-probe.json"))
            .expect("converge-probe");
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
        sig: sig(65.461, 104.883, 161.918, 19.828),
    }];
    let env = FcEnvMeasure {
        present: true,
        absent: FcEnvSig {
            im: 392.766,
            w: 629.297,
            tqbf: 971.508,
            punc: 118.969,
        },
        by_name: BTreeMap::from([
            (
                "Times New Roman".to_string(),
                FcEnvSig {
                    im: 392.766,
                    w: 629.297,
                    tqbf: 971.508,
                    punc: 118.969,
                },
            ),
            (
                "Cantarell".to_string(),
                FcEnvSig {
                    im: 412.111,
                    w: 640.0,
                    tqbf: 988.5,
                    punc: 121.4,
                },
            ),
        ]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 1 });
    let got = null_to_empty(
        &serde_json::to_value(&res).expect("ser"),
        &["Pruned", "Reserved", "Reassigned"],
    );
    let want = null_to_empty(&want, &["Pruned", "Reserved", "Reassigned"]);
    assert_eq!(got, want);
}
