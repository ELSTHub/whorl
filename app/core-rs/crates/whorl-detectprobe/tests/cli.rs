//! 命令行壳用例（`cmd/detectprobe/main.go` 的翻译 + 退出码分支）。

use std::time::Duration;

use serde_json::{Value, json};
use whorl_detectprobe::cli::{
    Options, ParseOutcome, VERSION, main_with_args, parse_args, run_with, usage_text,
};
use whorl_detectprobe::report::{Item, Report, summarize};
use whorl_detectprobe::run::RunError;

fn s(x: &[&str]) -> Vec<String> {
    x.iter().map(|v| v.to_string()).collect()
}

fn sample_report(red: bool) -> Report {
    let items = vec![
        Item {
            id: "native.functions".into(),
            ok: !red,
            detail: "ok".into(),
        },
        Item {
            id: "webgl.platform".into(),
            ok: false,
            detail: "bad".into(),
        },
    ];
    Report {
        tool: "detectprobe".into(),
        port: 9333,
        target_id: "T1".into(),
        url: "http://127.0.0.1:40000/".into(),
        started_at: "2026-01-02T03:04:05Z".into(),
        duration_ms: 42,
        context: Some(json!({"url": "http://127.0.0.1:40000/"})),
        limits: vec!["l1".into(), "l2".into()],
        summary: summarize(&items),
        items,
    }
}

#[test]
fn parse_defaults_and_forms() {
    assert_eq!(
        parse_args(&[]),
        ParseOutcome::Parsed(Options {
            port: 0,
            home: String::new(),
            window: String::new(),
            json: false,
            timeout: 30,
            exit_zero: false,
        })
    );
    assert_eq!(
        parse_args(&s(&[
            "--port",
            "9333",
            "--json",
            "--timeout=5",
            "--exit-zero"
        ])),
        ParseOutcome::Parsed(Options {
            port: 9333,
            home: String::new(),
            window: String::new(),
            json: true,
            timeout: 5,
            exit_zero: true,
        })
    );
    // Go flag 同时接受单横线、等号形式、布尔显式取值。
    assert_eq!(
        parse_args(&s(&[
            "-home",
            "D:\\w",
            "-window=w1",
            "-json=false",
            "-exit-zero=1"
        ])),
        ParseOutcome::Parsed(Options {
            port: 0,
            home: "D:\\w".into(),
            window: "w1".into(),
            json: false,
            timeout: 30,
            exit_zero: true,
        })
    );
    for h in ["--help", "-help", "-h", "--h"] {
        assert_eq!(parse_args(&s(&[h])), ParseOutcome::Help, "{h}");
    }
    match parse_args(&s(&["--port", "abc"])) {
        ParseOutcome::Error(m) => assert!(m.contains("invalid value"), "{m}"),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--port"])) {
        ParseOutcome::Error(m) => {
            assert_eq!(m, "flag needs an argument: -port");
        }
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--nope"])) {
        ParseOutcome::Error(m) => {
            assert_eq!(m, "flag provided but not defined: -nope");
        }
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--json=maybe"])) {
        ParseOutcome::Error(m) => assert!(m.contains("invalid boolean value"), "{m}"),
        other => panic!("unexpected: {other:?}"),
    }
    // Go flag 遇到首个非选项参数即停止解析（剩余参数留给调用方）；这里只保证前面的生效。
    match parse_args(&s(&["--json", "extra", "--port", "1"])) {
        ParseOutcome::Parsed(o) => {
            assert!(o.json);
            assert_eq!(o.port, 0);
        }
        other => panic!("unexpected: {other:?}"),
    }
    // Go flag.Int 接受 70000（int64 范围内），越界端口留给 Run 的 "无效的 CDP 端口" 判。
    match parse_args(&s(&["--port", "70000"])) {
        ParseOutcome::Parsed(o) => assert_eq!(o.port, 70000),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--port", "99999999999999999999"])) {
        ParseOutcome::Error(m) => assert!(m.contains("invalid value"), "{m}"),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--port", "2147483648"])) {
        ParseOutcome::Error(m) => {
            assert_eq!(
                m,
                "invalid value \"2147483648\" for flag -port: value out of range"
            );
        }
        other => panic!("unexpected: {other:?}"),
    }
    let _ = main_with_args;
    assert_eq!(VERSION, "0.1.0");
}

#[test]
fn usage_matches_go() {
    let u = usage_text();
    assert!(u.starts_with("detectprobe 0.1.0 —— 独立检测自评探针（不共享注入层代码）\n"));
    for k in [
        "--port int",
        "--home string",
        "--window string",
        "--json",
        "--timeout int",
        "--exit-zero",
        "--help",
        "退出码:",
        "0  全绿（或 --exit-zero）",
        "1  有红项 / 运行失败",
    ] {
        assert!(u.contains(k), "usage missing {k:?}");
    }
    assert!(u.ends_with('\n'));
}

#[test]
fn help_prints_usage_and_exits_zero() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--help"]), &mut out, &mut err, |_, _| {
        panic!("exec must not run for --help")
    });
    assert_eq!(code, 0);
    assert!(out.is_empty());
    assert_eq!(String::from_utf8(err).unwrap(), usage_text());
}

#[test]
fn bad_flag_exits_two() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--bogus"]), &mut out, &mut err, |_, _| {
        panic!("exec must not run for bad flag")
    });
    assert_eq!(code, 2);
    assert!(out.is_empty());
    let err = String::from_utf8(err).unwrap();
    assert!(
        err.starts_with("flag provided but not defined: -bogus\n"),
        "{err}"
    );
    assert!(err.ends_with(&usage_text()));
}

#[test]
fn missing_port_and_home_exits_two() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&[], &mut out, &mut err, |_, _| {
        panic!("exec must not run without target")
    });
    assert_eq!(code, 2);
    let err = String::from_utf8(err).unwrap();
    assert!(err.starts_with("错误: 需要 --port 或 --home\n"), "{err}");
    assert!(err.ends_with(&usage_text()));
}

#[test]
fn resolve_port_failure_exits_one() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&["--home", "Z:\\definitely-missing-whorl-home"]),
        &mut out,
        &mut err,
        |_, _| panic!("exec must not run when ResolvePort fails"),
    );
    assert_eq!(code, 1);
    let err = String::from_utf8(err).unwrap();
    assert!(err.starts_with("错误: 读取 runtime.json 失败: "), "{err}");
    assert!(out.is_empty());
}

#[test]
fn home_resolves_port_and_passes_timeout() {
    let dir = std::env::temp_dir().join(format!(
        "whorl-detectprobe-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("runtime.json"),
        r#"{"sessions":{"w1":{"port":9333}}}"#,
    )
    .unwrap();
    let home = dir.to_string_lossy().to_string();
    let mut seen: Option<(i32, Duration)> = None;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&["--home", &home, "--timeout", "7", "--json"]),
        &mut out,
        &mut err,
        |port, timeout| {
            seen = Some((port, timeout));
            Ok(sample_report(true))
        },
    );
    assert_eq!(seen, Some((9333, Duration::from_secs(7))));
    assert_eq!(code, 1, "red items without --exit-zero → 1");
    assert!(err.is_empty());
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["tool"], "detectprobe");
    assert_eq!(v["port"], 9333);
    assert_eq!(v["summary"]["red"], 2);
    assert_eq!(v["summary"]["green"], 0);
    assert_eq!(v["summary"]["total"], 2);
    // 输出是缩进 JSON 且末尾一个换行。
    let text = String::from_utf8(out.clone()).unwrap();
    assert!(text.contains("\n  \"tool\": \"detectprobe\","), "{text}");
    assert!(text.ends_with("}\n"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn exit_zero_flag_and_text_output() {
    let rep = sample_report(true);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&["--port", "9333", "--exit-zero"]),
        &mut out,
        &mut err,
        |p, t| {
            assert_eq!(p, 9333);
            assert_eq!(t, Duration::from_secs(30));
            Ok(rep.clone())
        },
    );
    assert_eq!(code, 0);
    assert!(err.is_empty());
    let text = String::from_utf8(out).unwrap();
    let expected = concat!(
        "detectprobe 0.1.0  port=9333 target=T1 url=http://127.0.0.1:40000/\n",
        "  [RED] native.functions           ok\n",
        "  [RED] webgl.platform             bad\n",
        "\nsummary: total=2 green=0 red=2 (42ms)\n",
        "\nlimits:\n",
        "  - l1\n",
        "  - l2\n",
    );
    assert_eq!(text, expected);
}

#[test]
fn green_run_exits_zero_without_limits_block() {
    let items = vec![Item {
        id: "a".into(),
        ok: true,
        detail: "d".into(),
    }];
    let rep = Report {
        tool: "detectprobe".into(),
        port: 9333,
        target_id: "T".into(),
        url: "http://127.0.0.1:1/".into(),
        started_at: String::new(),
        duration_ms: 3,
        context: None,
        limits: vec![],
        summary: summarize(&items),
        items,
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "9333"]), &mut out, &mut err, |_, _| Ok(rep));
    assert_eq!(code, 0);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("  [OK ] a                          d\n"),
        "{text}"
    );
    assert!(!text.contains("limits:"), "{text}");
    assert!(
        text.ends_with("\nsummary: total=1 green=1 red=0 (3ms)\n"),
        "{text}"
    );
}

#[test]
fn exec_error_exits_one_with_message() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "1"]), &mut out, &mut err, |_, _| {
        Err(RunError::InvalidPort(1))
    });
    // RunError::InvalidPort 的文案；核心是"错误: "前缀 + 退出码 1 + stdout 空。
    assert_eq!(code, 1);
    assert!(out.is_empty());
    let err = String::from_utf8(err).unwrap();
    assert!(err.starts_with("错误: "), "{err}");
    assert!(err.ends_with('\n'));
}

#[test]
fn json_output_escapes_html_like_go_encoder() {
    let mut rep = sample_report(false);
    rep.items[0].detail = "<a&b>".into();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&["--port", "9333", "--json", "--exit-zero"]),
        &mut out,
        &mut err,
        |_, _| Ok(rep.clone()),
    );
    assert_eq!(code, 0);
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("<a&b>"), "{text}");
    assert!(text.contains("\\u003ca\\u0026b\\u003e"), "{text}");
    // 仍是合法 JSON，解析回原值。
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["items"][0]["detail"], "<a&b>");
}

#[tokio::test]
async fn main_with_args_real_run_against_closed_port() {
    // 选一个没人监听的端口，真实走一遍 CLI：输出错误到 stderr、退出码 1、不 panic。
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let code = main_with_args(&s(&["--port", &port.to_string(), "--timeout", "3"]));
    assert_eq!(code, 1);
}
