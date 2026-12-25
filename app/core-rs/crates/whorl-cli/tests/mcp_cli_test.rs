//! `whorl mcp` 子命令的参数解析、帮助文案与校验门禁测试。

use std::process::Command as ProcessCommand;

use whorl_cli::cli::{Command, Parsed, parse_cli};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_whorl")
}

fn parse(items: &[&str]) -> Parsed {
    let args: Vec<String> = std::iter::once("whorl")
        .chain(items.iter().copied())
        .map(str::to_string)
        .collect();
    parse_cli(&args)
}

fn parsed_mcp(items: &[&str]) -> whorl_cli::cli::McpArgs {
    match parse(items) {
        Parsed::Command(cli) => match cli.command {
            Command::Mcp(a) => a,
            other => panic!("expected Command::Mcp, got {other:?}"),
        },
        other => panic!("unexpected parse result for {items:?}: {other:?}"),
    }
}

#[test]
fn mcp_default_stdio_flags() {
    let expected_env_token = std::env::var("WHORL_MCP_TOKEN").ok();
    let a = parsed_mcp(&["mcp"]);
    assert!(a.http.is_none());
    assert!(a.home.is_none());
    assert_eq!(a.max_concurrency, 4);
    assert_eq!(a.warm_size, 0);
    assert_eq!(a.token, expected_env_token);
    assert!(!a.ip_pause);
}

#[test]
fn mcp_http_and_all_flags_parse() {
    let a = parsed_mcp(&[
        "mcp",
        "--http",
        "127.0.0.1:52801",
        "--home",
        "/tmp/whorl-mcp",
        "--max-concurrency",
        "8",
        "--warm-size",
        "2",
        "--token",
        "tok_secret",
        "--ip-pause",
    ]);
    assert_eq!(a.http.as_deref(), Some("127.0.0.1:52801"));
    assert_eq!(a.home.as_deref(), Some("/tmp/whorl-mcp"));
    assert_eq!(a.max_concurrency, 8);
    assert_eq!(a.warm_size, 2);
    assert_eq!(a.token.as_deref(), Some("tok_secret"));
    assert!(a.ip_pause);
}

#[test]
fn mcp_single_dash_flags_normalized() {
    let a = parsed_mcp(&[
        "mcp",
        "-http=127.0.0.1:52809",
        "-home=/tmp/h",
        "-max-concurrency=2",
        "-warm-size=1",
        "-token=abc",
        "-ip-pause",
    ]);
    assert_eq!(a.http.as_deref(), Some("127.0.0.1:52809"));
    assert_eq!(a.home.as_deref(), Some("/tmp/h"));
    assert_eq!(a.max_concurrency, 2);
    assert_eq!(a.warm_size, 1);
    assert_eq!(a.token.as_deref(), Some("abc"));
    assert!(a.ip_pause);
}

#[test]
fn mcp_help_lists_all_flags_and_top_help_includes_mcp() {
    match parse(&["mcp", "--help"]) {
        Parsed::Exit {
            code: 0,
            stdout: Some(s),
            stderr: None,
        } => {
            for flag in [
                "--http",
                "--home",
                "--max-concurrency",
                "--warm-size",
                "--token",
                "--ip-pause",
                "WHORL_MCP_TOKEN",
            ] {
                assert!(s.contains(flag), "mcp --help 缺少 {flag}:\n{s}");
            }
        }
        other => panic!("mcp --help → {other:?}"),
    }
    match parse(&["--help"]) {
        Parsed::Exit {
            code: 0,
            stderr: Some(s),
            ..
        } => assert!(s.contains("mcp"), "顶层 usage 应包含 mcp:\n{s}"),
        other => panic!("--help → {other:?}"),
    }
}

#[test]
fn mcp_zero_max_concurrency_and_blank_http_return_nonzero_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out = ProcessCommand::new(bin())
        .args(["mcp", "--max-concurrency", "0"])
        .env("WHORL_HOME", tmp.path())
        .output()
        .expect("run whorl mcp");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "失败时 stdout 必须为空");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("max-concurrency") && stderr.contains("1"),
        "stderr={stderr}"
    );

    let out2 = ProcessCommand::new(bin())
        .args(["mcp", "--http", "   "])
        .env("WHORL_HOME", tmp.path())
        .output()
        .expect("run whorl mcp");
    assert_eq!(out2.status.code(), Some(1));
    assert!(out2.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out2.stderr).contains("--http"));
}
