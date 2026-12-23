//! 翻译 Go `verifyexit_test.go`：verify 退出码、软提示、JSON 载荷键口径。
//! 使用 whorl-launcher 的 Row/Summary/Actual 类型（与生产路径同源）。

use whorl_cli::cli::{Command, Parsed, parse_cli};
use whorl_cli::verify::{
    verify_exit_error, verify_json_payload, verify_soft_hint, verify_soft_hint_text,
};
use whorl_launcher::verify::{Actual, Row, Summary, count_hard, summarize};

fn args(items: &[&str]) -> Vec<String> {
    std::iter::once("whorl")
        .chain(items.iter().copied())
        .map(str::to_string)
        .collect()
}

fn verify_parts(items: &[&str]) -> (bool, bool, i64, String) {
    match parse_cli(&args(items)) {
        Parsed::Command(cli) => match cli.command {
            Command::Verify(v) => (
                v.json,
                v.keep,
                v.timeout.nanos(),
                v.query.first().cloned().unwrap_or_default(),
            ),
            other => panic!("期望 Verify，得到 {other:?}"),
        },
        other => panic!("解析失败: {other:?}"),
    }
}

#[test]
fn verify_exit_code_all_orders() {
    let orders: [(&str, &[&str]); 5] = [
        ("json-after（位置参数在前）", &["verify", "win_x", "--json"]),
        ("json-before（flag 在前）", &["verify", "--json", "win_x"]),
        (
            "short-json-after（单横线在后）",
            &["verify", "win_x", "-json"],
        ),
        ("short-json-before", &["verify", "-json", "win_x"]),
        ("long-json-before", &["verify", "--json", "win_x"]),
    ];
    for (name, argv) in orders {
        let (as_json, _keep, _timeout, query) = verify_parts(argv);
        assert!(as_json, "{name}: --json 没被解析出来");
        assert_eq!(query, "win_x", "{name}: 位置参数被吃掉");
        for (fail, want_err) in [(1usize, true), (3, true), (0, false)] {
            let err = verify_exit_error(fail);
            assert_eq!(err.is_err(), want_err, "{name} fail={fail}");
        }
    }
}

#[test]
fn verify_exit_ignores_soft_fail() {
    let sum = Summary {
        rows_total: 41,
        hard_total: 11,
        hard_pass: 11,
        fail: 3,
        info: 3,
    };
    assert!(verify_exit_error(sum.hard_total - sum.hard_pass).is_ok());
    let mut buf = Vec::new();
    verify_soft_hint(&mut buf, sum.hard_total - sum.hard_pass, &sum).unwrap();
    let out = String::from_utf8(buf).unwrap();
    assert!(
        out.contains("3 项软判据"),
        "软红必须留一行提示，实际 {out:?}"
    );
    assert!(!out.contains("\n\n"), "提示只该一行: {out:?}");
}

#[test]
fn verify_soft_hint_silent_when_clean_or_hard_red() {
    for (name, hard_fail, sum_fail, want_hint) in [
        ("全绿", 0usize, 0usize, false),
        ("硬红一项（软项还有三）", 1, 4, false),
        ("硬绿 + 软红三项", 0, 3, true),
    ] {
        let sum = Summary {
            hard_total: 11,
            hard_pass: 11 - hard_fail,
            fail: sum_fail,
            ..Summary::default()
        };
        let mut buf = Vec::new();
        verify_soft_hint(&mut buf, hard_fail, &sum).unwrap();
        assert_eq!(
            !buf.is_empty(),
            want_hint,
            "{name}: {:?}",
            String::from_utf8_lossy(&buf)
        );
        assert_eq!(
            verify_soft_hint_text(hard_fail, &sum).is_some(),
            want_hint,
            "{name}"
        );
    }
}

#[test]
fn verify_exit_error_mentions_count() {
    let err = verify_exit_error(2).unwrap_err();
    assert!(err.contains("2 项硬指标"), "实际 {err}");
}

fn row(field: &str, expected: &str, actual: &str, pass: bool, hard: bool) -> Row {
    Row {
        field: field.into(),
        expected: expected.into(),
        actual: actual.into(),
        pass,
        hard,
        ..Row::default()
    }
}

#[test]
fn verify_json_payload_keys() {
    let rows = vec![
        row("platform", "Win32", "Win32", true, true),
        row(
            "Intl locale ↔ timezone",
            "en-US↔Asia/Tokyo",
            "en-US↔Asia/Tokyo",
            false,
            true,
        ),
        row("fonts.check(Arial)", "true", "false", false, false),
        Row {
            field: "webgl.MAX_TEXTURE_SIZE".into(),
            actual: "16384".into(),
            pass: true,
            info: true,
            ..Row::default()
        },
    ];
    let sum = summarize(&rows);
    let (pass, total) = count_hard(&rows);
    let fail_n = total - pass;
    assert_eq!((pass, total, fail_n), (1, 2, 1));
    let p = verify_json_payload(
        "win_x",
        1234,
        9300,
        1200,
        &rows,
        fail_n,
        total,
        &sum,
        &[],
        &Actual::default(),
    );
    for k in [
        "windowId", "pid", "port", "openMs", "rows", "fail", "total", "actual", "summary",
        "warnings",
    ] {
        assert!(p.get(k).is_some(), "老键 {k} 不见了");
    }
    assert_eq!(p["fail"], 1);
    assert_eq!(p["hardFail"], 1);
    assert_eq!(p["total"], 2);
    let s = p["summary"].as_object().expect("summary 是对象");
    assert_eq!(s["fail"], 2, "summary.fail 含软项（1 硬 + 1 软）");
    assert_eq!(s["info"], 1);
    assert_eq!(s["rowsTotal"], 4);
    assert_eq!(s["hardTotal"], 2);
    assert_eq!(s["hardPass"], 1);
    let w = p["warnings"].as_array().expect("warnings 必须是数组");
    assert!(w.is_empty());
    assert!(p["rows"][0].get("info").is_none());
    assert!(p["rows"][2].get("info").is_none());
    assert_eq!(p["rows"][3]["info"], true);
    assert_eq!(p["rows"][1]["hard"], true);
    let act = p["actual"].as_object().expect("actual 是对象");
    assert!(act["values"].is_object(), "actual.values 非 null");
    assert!(act["errors"].is_object(), "actual.errors 非 null");
}
