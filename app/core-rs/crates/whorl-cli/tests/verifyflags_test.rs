//! 翻译 Go `verifyflags_test.go`：flag 在位置参数前后、带值 flag、未知 flag 报错、默认值。

use whorl_cli::cli::GoDuration;

use whorl_cli::cli::{Command, Parsed, parse_cli, parse_go_duration};

fn parse(items: &[&str]) -> Parsed {
    let args: Vec<String> = std::iter::once("whorl")
        .chain(items.iter().copied())
        .map(str::to_string)
        .collect();
    parse_cli(&args)
}

fn verify(items: &[&str]) -> (bool, bool, GoDuration, String) {
    match parse(items) {
        Parsed::Command(cli) => match cli.command {
            Command::Verify(v) => (
                v.json,
                v.keep,
                v.timeout,
                v.query.first().cloned().unwrap_or_default(),
            ),
            other => panic!("期望 Verify，得到 {other:?}"),
        },
        other => panic!("期望成功解析 Verify，得到 {other:?}"),
    }
}

#[test]
fn verify_flags_both_orders() {
    for argv in [
        &["verify", "win_102750_0001", "-json"][..],
        &["verify", "-json", "win_102750_0001"],
        &["verify", "win_102750_0001", "--json"],
        &["verify", "--json", "win_102750_0001"],
    ] {
        let (as_json, keep, timeout, query) = verify(argv);
        assert!(as_json, "{argv:?}: -json 被丢弃");
        assert!(!keep, "{argv:?}: -keep 不该被打开");
        assert_eq!(timeout, GoDuration(90_000_000_000), "默认 timeout 应为 90s");
        assert_eq!(query, "win_102750_0001", "窗口 id 解析错");
    }
}

#[test]
fn verify_flags_with_values() {
    for argv in [
        &["verify", "win_a", "-timeout", "150s", "-keep"][..],
        &["verify", "-timeout", "150s", "-keep", "win_a"],
        &["verify", "win_a", "-timeout=150s", "-keep"],
    ] {
        let (as_json, keep, timeout, query) = verify(argv);
        assert_eq!(timeout, GoDuration(150_000_000_000), "{argv:?}");
        assert!(keep, "{argv:?}: -keep 被丢弃");
        assert!(!as_json, "{argv:?}: -json 不该被打开");
        assert_eq!(query, "win_a", "{argv:?}: 窗口 id 解析错");
    }
}

#[test]
fn verify_flags_defaults() {
    let (as_json, keep, timeout, query) = verify(&["verify", "1"]);
    assert!(!as_json && !keep);
    assert_eq!(timeout, GoDuration(90_000_000_000));
    assert_eq!(query, "1");
}

#[test]
fn unknown_flag_is_rejected_not_swallowed() {
    let parsed = parse(&["verify", "win_a", "-jsno"]);
    match parsed {
        Parsed::Exit { code, stderr, .. } => {
            assert_eq!(code, 2, "未知 flag 应按 Go flag.ExitOnError exit 2");
            let msg = stderr.unwrap_or_default();
            assert!(
                msg.contains("jsno")
                    || msg.contains("-j")
                    || msg.to_lowercase().contains("unexpected"),
                "错误信息应指出未知参数: {msg}"
            );
        }
        other => panic!("未知 flag 不应被静默吞成位置参数: {other:?}"),
    }
}

#[test]
fn go_duration_units_and_components() {
    let ns = |s: &str| parse_go_duration(s).unwrap();
    assert_eq!(ns("90s"), 90_000_000_000);
    assert_eq!(ns("150s"), 150_000_000_000);
    assert_eq!(ns("1m30s"), 90_000_000_000);
    assert_eq!(ns("1.5h"), 5_400_000_000_000);
    assert_eq!(ns("250ms"), 250_000_000);
    assert_eq!(ns("2m"), 120_000_000_000);
    assert_eq!(ns("0"), 0);
    assert_eq!(ns("-5s"), -5_000_000_000);
    assert_eq!(ns("1h2m3.004005006s"), 3_723_004_005_006);
    assert_eq!(ns("1us"), 1_000);
    assert_eq!(ns("1µs"), 1_000);
    assert_eq!(ns("1μs"), 1_000);
    assert_eq!(ns(".5s"), 500_000_000);
    assert!(parse_go_duration("").is_err());
    assert!(parse_go_duration("10x").is_err());
    assert!(parse_go_duration("1.5h2m").is_err());
    assert!(parse_go_duration("--5s").is_err());
}
