//! golden 与单测：Go `internal/consistency`（align / summarize）逐项对照。
//!
//! 夹具来自 `app/core/internal/consistency/export_golden_test.go`（`testdata/consistency/`）。

use std::path::PathBuf;

use whorl_consistency::{AlignResult, Summary, align, is_valid_timezone, summarize};
use whorl_golden::{load_json, testdata_dir};
use whorl_model::{Proxy, Window, defaults::default_window_fingerprint};

fn dir() -> PathBuf {
    testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

fn mk_proxy(tz: &str) -> Proxy {
    Proxy {
        id: "px_test".into(),
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port: 1080,
        exit_ip: "104.251.122.125".into(),
        country: "United States".into(),
        city: "Phoenix".into(),
        timezone: tz.into(),
        isp: "1GSERVERS, LLC".into(),
        last_check_at: 1,
        last_check_ok: true,
        ..Proxy::default()
    }
}

fn mk_window(tz: &str, locale: &str) -> Window {
    let mut w = default_window_fingerprint("windows");
    w.name = "tz-test".into();
    w.timezone = tz.into();
    w.language_view = locale.into();
    w
}

#[test]
fn align_matches_go() {
    let d = dir();
    let rows = load_json(&d, "consistency/align.json");
    let rows = rows.as_array().unwrap();
    assert!(rows.len() >= 16);
    for r in rows {
        let name = r["name"].as_str().unwrap();
        let mut w = mk_window(r["inTz"].as_str().unwrap(), r["inLocale"].as_str().unwrap());
        w.timezone_manual = r["manual"].as_bool().unwrap();
        w.language_manual = r["languageManual"].as_bool().unwrap();
        w.auto_timezone_from_proxy = r["auto"].as_bool();
        let p = if r["noProxy"].as_bool().unwrap() {
            None
        } else {
            Some(mk_proxy(r["proxyTz"].as_str().unwrap()))
        };
        let got: AlignResult = align(&mut w, p.as_ref());
        let want: AlignResult = serde_json::from_value(r["align"].clone()).unwrap();
        assert_eq!(got, want, "align {name}");
        assert_eq!(w.timezone, r["outTz"].as_str().unwrap(), "outTz {name}");
        assert_eq!(
            w.language_view,
            r["outLocale"].as_str().unwrap(),
            "outLocale {name}"
        );
        // 幂等：已对齐的窗口再 align 一次不再 applied
        let again = align(&mut w, p.as_ref());
        if got.applied {
            assert!(!again.applied, "second align must be idempotent: {name}");
        }
    }
}

#[test]
fn summarize_matches_go() {
    let d = dir();
    let rows = load_json(&d, "consistency/summarize.json");
    for r in rows.as_array().unwrap() {
        let name = r["name"].as_str().unwrap();
        let mut w = mk_window(r["tz"].as_str().unwrap(), r["locale"].as_str().unwrap());
        w.timezone_manual = r["manual"].as_bool().unwrap();
        w.auto_timezone_from_proxy = r["auto"].as_bool();
        let p = if r["noProxy"].as_bool().unwrap() {
            None
        } else {
            Some(mk_proxy(r["proxyTz"].as_str().unwrap()))
        };
        let got: Summary = summarize(&w, p.as_ref());
        let want: Summary = serde_json::from_value(r["summary"].clone()).unwrap();
        assert_eq!(got, want, "summary {name}");
    }
}

#[test]
fn auto_timezone_defaults_on() {
    let w = mk_window("Asia/Seoul", "ko-KR");
    assert!(w.auto_timezone_from_proxy.is_none(), "默认构造不写这个指针");
    assert!(w.auto_timezone_on(), "nil 等价于 true");
    let mut w2 = w.clone();
    w2.set_auto_timezone(false);
    assert!(!w2.auto_timezone_on());
}

#[test]
fn align_writes_proxy_timezone_and_repairs_locale() {
    let mut w = mk_window("Asia/Seoul", "ko-KR");
    let res = align(&mut w, Some(&mk_proxy("America/Phoenix")));
    assert!(res.applied);
    assert_eq!(w.timezone, "America/Phoenix");
    assert!(!res.timezone_mismatch);
    assert!(res.locale_repaired);
    assert_eq!(w.language_view, "en-US");
    assert_eq!(res.old_locale, "ko-KR");
    assert_eq!(res.new_locale, "en-US");
    assert_eq!(res.old_timezone, "Asia/Seoul");
    assert_eq!(res.new_timezone, "America/Phoenix");
    assert_eq!(res.proxy_timezone, "America/Phoenix");
    assert_eq!(res.note, "窗口时区已按代理出口自动对齐");
}

#[test]
fn align_respects_manual_and_switch_off() {
    let mut w = mk_window("Asia/Seoul", "ko-KR");
    w.timezone_manual = true;
    w.language_manual = true;
    let res = align(&mut w, Some(&mk_proxy("America/Phoenix")));
    assert!(!res.applied && res.timezone_mismatch);
    assert_eq!(w.timezone, "Asia/Seoul");
    assert_eq!(w.language_view, "ko-KR");

    let mut w = mk_window("Asia/Seoul", "ko-KR");
    w.set_auto_timezone(false);
    let res = align(&mut w, Some(&mk_proxy("America/Phoenix")));
    assert!(!res.applied && res.timezone_mismatch);
    assert_eq!(w.timezone, "Asia/Seoul");
    assert_eq!(w.language_view, "ko-KR");
}

#[test]
fn align_no_proxy_and_unchecked_and_invalid() {
    let mut w = mk_window("Asia/Shanghai", "zh-CN");
    let res = align(&mut w, None);
    assert!(!res.applied && !res.timezone_mismatch);
    assert_eq!(w.timezone, "Asia/Shanghai");
    assert_eq!(res.note, "窗口没有绑定代理，时区保持窗口声明值");

    let mut w = mk_window("Asia/Seoul", "ko-KR");
    let res = align(&mut w, Some(&mk_proxy("")));
    assert!(!res.applied);
    assert_eq!(w.timezone, "Asia/Seoul");
    assert!(res.note.contains("POST /proxies/{id}/check"));

    let mut w = mk_window("Asia/Seoul", "ko-KR");
    let res = align(&mut w, Some(&mk_proxy("GMT+8")));
    assert!(!res.applied);
    assert!(res.note.contains("GMT+8"));
    assert_eq!(res.proxy_timezone, "GMT+8");
    assert_eq!(w.timezone, "Asia/Seoul");
}

#[test]
fn local_timezone_is_rejected() {
    assert!(!is_valid_timezone("Local"));
    assert!(is_valid_timezone("UTC"));
    assert!(is_valid_timezone("Asia/Shanghai"));
    assert!(!is_valid_timezone("Not/AZone"));

    let mut w = mk_window("Asia/Seoul", "ko-KR");
    let res = align(&mut w, Some(&mk_proxy("Local")));
    assert!(!res.applied, "Local 不得写入窗口时区: {res:?}");
    assert_eq!(w.timezone, "Asia/Seoul");
}

#[test]
fn align_uncovered_timezone_keeps_locale() {
    let mut w = mk_window("Asia/Seoul", "ko-KR");
    let res = align(&mut w, Some(&mk_proxy("Etc/GMT+8")));
    assert!(res.applied);
    assert_eq!(w.timezone, "Etc/GMT+8");
    assert!(!res.locale_repaired);
    assert_eq!(w.language_view, "ko-KR");
    assert_eq!(
        res.note,
        "时区 Etc/GMT+8 不在语言真值表覆盖范围内，语言保持不变"
    );
}

#[test]
fn summarize_three_lines_and_no_proxy() {
    let w = mk_window("Asia/Seoul", "ko-KR");
    let s = summarize(&w, Some(&mk_proxy("America/Phoenix")));
    assert_eq!(s.exit_ip, "104.251.122.125");
    assert_eq!(s.proxy_country, "United States");
    assert_eq!(s.proxy_timezone, "America/Phoenix");
    assert!(!s.timezone_aligned);
    assert!(s.locale_allowed);
    assert_eq!(s.issues.len(), 1);
    assert!(s.issues[0].contains("≠ 出口时区"));

    let s = summarize(&w, None);
    assert!(s.timezone_aligned, "无代理时不适用（true）");
    assert!(s.locale_allowed);
    assert_eq!(
        s.issues,
        vec!["窗口未绑定代理：出口线不参与自洽判定".to_string()]
    );
    assert!(s.exit_ip.is_empty());
    assert!(s.proxy_country.is_empty());
}

#[test]
fn align_canonicalizes_alias_timezone_and_repairs_locale() {
    let mut w = mk_window("en", "en-US");
    w.timezone = "Asia/Kolkata".to_string();
    let res = align(&mut w, Some(&mk_proxy("Asia/Calcutta")));
    assert_eq!(w.timezone, "Asia/Kolkata");
    assert_eq!(res.proxy_timezone, "Asia/Kolkata");
    assert!(!w.timezone_manual);

    let mut w2 = mk_window("Australia/Sydney", "en-AU");
    let res2 = align(&mut w2, Some(&mk_proxy("Australia/Brisbane")));
    assert!(res2.applied);
    assert_eq!(w2.timezone, "Australia/Brisbane");
    assert_eq!(w2.language_view, "en-AU");
    assert!(summarize(&w2, Some(&mk_proxy("Australia/Brisbane"))).locale_allowed);
}
