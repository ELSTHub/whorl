//! clap derive 覆盖面：全部 Go 顶层名字、flag 语序、别名、帮助与错误码形状。

use whorl_cli::cli::{Command, KernelCommand, Parsed, VERSION, parse_cli};

fn parse(items: &[&str]) -> Parsed {
    let args: Vec<String> = std::iter::once("whorl")
        .chain(items.iter().copied())
        .map(str::to_string)
        .collect();
    parse_cli(&args)
}

fn parsed(items: &[&str]) -> Command {
    match parse(items) {
        Parsed::Command(cli) => cli.command,
        other => panic!("{items:?} → {other:?}"),
    }
}

#[test]
fn version_and_help_aliases_match_go() {
    for alias in ["version", "-v", "--version"] {
        match parse(&[alias]) {
            Parsed::Exit {
                code: 0,
                stdout: Some(s),
                stderr: None,
            } => {
                assert_eq!(s, format!("whorl {VERSION}\n"))
            }
            other => panic!("{alias} → {other:?}"),
        }
    }
    for alias in ["help", "-h", "--help"] {
        match parse(&[alias]) {
            Parsed::Exit {
                code: 0,
                stdout: None,
                stderr: Some(s),
            } => {
                assert!(s.starts_with(&format!("whorl {VERSION} —— 指纹浏览器环境管理器")));
                assert!(s.contains("kernel list|install"));
                assert!(s.contains("WHORL_KERNEL_DIR"));
            }
            other => panic!("{alias} → {other:?}"),
        }
    }
    match parse(&[]) {
        Parsed::Exit {
            code: 2,
            stdout: None,
            stderr: Some(s),
        } => assert!(s.contains("用法: whorl <命令> [参数]")),
        other => panic!("noargs → {other:?}"),
    }
    match parse(&["bogus"]) {
        Parsed::Exit {
            code: 2,
            stdout: None,
            stderr: Some(s),
        } => {
            assert!(s.starts_with("未知子命令: bogus\n\nwhorl "))
        }
        other => panic!("bogus → {other:?}"),
    }
}

#[test]
fn all_go_subcommands_parse() {
    assert!(matches!(parsed(&["serve"]), Command::Serve(_)));
    assert!(matches!(parsed(&["apikey"]), Command::Apikey(_)));
    assert!(matches!(parsed(&["list"]), Command::List(_)));
    assert!(matches!(parsed(&["create"]), Command::Create(_)));
    assert!(matches!(parsed(&["open", "1"]), Command::Open(_)));
    assert!(matches!(parsed(&["close", "1"]), Command::Close(_)));
    assert!(matches!(parsed(&["verify", "1"]), Command::Verify(_)));
    assert!(matches!(
        parsed(&["fingerprint", "1"]),
        Command::Fingerprint(_)
    ));
    assert!(matches!(parsed(&["check"]), Command::Check(_)));
    assert!(matches!(
        parse(&["inject", "1"]),
        Parsed::Exit { code: 2, .. }
    ));
    assert!(matches!(parsed(&["explain"]), Command::Explain(_)));
    assert!(matches!(parsed(&["kernel", "path"]), Command::Kernel(_)));
    assert!(matches!(parsed(&["list", "--json"]), Command::List(_)));
    // Go 顶层没有裸 path / install 别名：必须报 "未知子命令"（exit 2）。
    for bare in ["path", "install"] {
        match parse(&[bare]) {
            Parsed::Exit {
                code: 2,
                stderr: Some(s),
                ..
            } => assert!(s.starts_with(&format!("未知子命令: {bare}\n\nwhorl "))),
            other => panic!("{bare} → {other:?}"),
        }
    }
    match parsed(&["detectprobe", "--port", "9300", "--json", "--weird-flag"]) {
        Command::Detectprobe(d) => assert_eq!(d.args, ["--port", "9300", "--json", "--weird-flag"]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn serve_and_apikey_flags() {
    match parsed(&[
        "serve",
        "--port",
        "123",
        "--home",
        "/tmp/h",
        "--ui",
        "ui/dist",
        "--print-key",
        "--addr",
        "127.0.0.1:9",
    ]) {
        Command::Serve(s) => {
            assert_eq!(s.port, 123);
            assert_eq!(s.home, "/tmp/h");
            assert_eq!(s.ui, "ui/dist");
            assert!(s.print_key);
            assert_eq!(s.addr, "127.0.0.1:9");
        }
        other => panic!("{other:?}"),
    }
    match parsed(&["apikey", "--home", "h", "--reset", "--json"]) {
        Command::Apikey(a) => {
            assert_eq!(a.home, "h");
            assert!(a.reset && a.json);
        }
        other => panic!("{other:?}"),
    }
    match parsed(&["apikey", "-json", "--reset=true", "--reset=false", "-reset"]) {
        Command::Apikey(a) => {
            assert!(a.json);
            assert!(a.reset);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn desktop_ipc_http_listener_requires_explicit_opt_in() {
    let Command::Serve(private) = parsed(&["serve", "--ipc", "whorl-local"]) else {
        panic!("expected serve args");
    };
    assert!(private.ipc.is_some());
    assert!(private.ipc_http_addr.is_none());
    let Command::Serve(dual) = parsed(&[
        "serve",
        "--ipc",
        "whorl-local",
        "--ipc-http-addr",
        "127.0.0.1:52900",
    ]) else {
        panic!("expected serve args");
    };
    assert_eq!(dual.ipc_http_addr.as_deref(), Some("127.0.0.1:52900"));
    for invalid in [
        &["serve", "--ipc-http-addr", "127.0.0.1:52900"][..],
        &["serve", "--ipc", "whorl-local", "--port", "52900"][..],
    ] {
        assert!(matches!(parse(invalid), Parsed::Exit { code: 2, .. }));
    }
}

#[test]
fn serve_allow_origin_repeatable_and_comma_separated() {
    match parsed(&[
        "serve",
        "--allow-origin",
        "tauri://localhost",
        "--allow-origin",
        "http://tauri.localhost,https://tauri.localhost",
    ]) {
        Command::Serve(s) => assert_eq!(
            s.allow_origin,
            vec![
                "tauri://localhost",
                "http://tauri.localhost",
                "https://tauri.localhost"
            ]
        ),
        other => panic!("{other:?}"),
    }
    match parsed(&["serve"]) {
        Command::Serve(s) => {
            assert!(s.allow_origin.is_empty());
            assert_eq!(
                whorl_cli::cli::resolve_allowed_origins(&s.allow_origin, None).unwrap(),
                Vec::<String>::new()
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(
        whorl_cli::cli::resolve_allowed_origins(&["*".to_string()], None).is_err(),
        "wildcard must be rejected"
    );
}

#[test]
fn create_flags_allow_negative_values_and_go_single_dash() {
    match parsed(&[
        "create",
        "--name",
        "样本",
        "--os",
        "linux",
        "--count",
        "-3",
        "--lang",
        "zh-CN",
        "--timezone",
        "Asia/Shanghai",
        "--seed",
        "-42",
        "--proxy",
        "px_1",
        "--remark",
        "r",
        "--json",
    ]) {
        Command::Create(a) => {
            assert_eq!(a.name, "样本");
            assert_eq!(a.os_type, "linux");
            assert_eq!(a.count, -3);
            assert_eq!(a.locale, "zh-CN");
            assert_eq!(a.timezone, "Asia/Shanghai");
            assert_eq!(a.seed, -42);
            assert_eq!(a.proxy, "px_1");
            assert!(a.json);
        }
        other => panic!("{other:?}"),
    }
    match parsed(&["create", "-os=windows", "-count=-1", "-name=abc", "-json"]) {
        Command::Create(a) => {
            assert_eq!(a.os_type, "windows");
            assert_eq!(a.count, -1);
            assert_eq!(a.name, "abc");
            assert!(a.json);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn create_with_persona_defaults_to_host_os() {
    let Command::Create(args) = parsed(&["create", "--persona", "baseline.json"]) else {
        panic!("expected create args");
    };
    assert_eq!(args.os_type, std::env::consts::OS);
    assert_eq!(
        args.persona.as_deref(),
        Some(std::path::Path::new("baseline.json"))
    );
    let Command::Create(explicit) =
        parsed(&["create", "--persona", "baseline.json", "--os", "macos"])
    else {
        panic!("expected create args");
    };
    assert_eq!(explicit.os_type, "macos");
}

#[test]
fn open_flags_before_and_after_id() {
    match parsed(&[
        "open",
        "win_a",
        "--headful",
        "--display",
        ":99",
        "--timeout",
        "150s",
        "--detach",
    ]) {
        Command::Open(a) => {
            assert!(a.headful && a.detach);
            assert_eq!(a.display, ":99");
            assert_eq!(a.timeout.nanos(), 150_000_000_000);
            assert_eq!(a.query, ["win_a"]);
        }
        other => panic!("{other:?}"),
    }
    match parsed(&["open", "--detach", "win_b"]) {
        Command::Open(a) => {
            assert!(a.detach);
            assert_eq!(a.query, ["win_b"]);
        }
        other => panic!("{other:?}"),
    }
    match parse(&["open", "--compat", "win_a"]) {
        Parsed::Exit { code: 2, .. } => {}
        other => panic!("--compat 应被拒绝: {other:?}"),
    }
    match parsed(&["open", "win_b", "--", "--literal"]) {
        Command::Open(a) => assert_eq!(a.query, ["win_b", "--literal"]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn close_fingerprint_check_flags() {
    match parsed(&["close", "--all"]) {
        Command::Close(a) => {
            assert!(a.all);
            assert!(a.query.is_empty());
        }
        other => panic!("{other:?}"),
    }
    match parsed(&["close", "win_a", "-all"]) {
        Command::Close(a) => assert!(a.all && a.query == ["win_a"]),
        other => panic!("{other:?}"),
    }
    match parsed(&["fingerprint", "win_a", "--json"]) {
        Command::Fingerprint(a) => assert!(a.json && a.query == ["win_a"]),
        other => panic!("{other:?}"),
    }
    match parsed(&["fingerprint", "--json", "win_a"]) {
        Command::Fingerprint(a) => assert!(a.json && a.query == ["win_a"]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn explain_and_kernel_flags() {
    match parsed(&["explain", "--live"]) {
        Command::Explain(a) => assert!(a.live),
        other => panic!("{other:?}"),
    }
    match parsed(&["explain", "-live=true"]) {
        Command::Explain(a) => assert!(a.live),
        other => panic!("{other:?}"),
    }
    match parsed(&["kernel", "list"]) {
        Command::Kernel(k) => assert!(matches!(k.command, Some(KernelCommand::List(_)))),
        other => panic!("{other:?}"),
    }
    match parsed(&[
        "kernel",
        "install",
        "159.0.8154.34",
        "--root",
        "D:/k",
        "--force",
    ]) {
        Command::Kernel(k) => match k.command {
            Some(KernelCommand::Install(a)) => {
                assert_eq!(a.version, ["159.0.8154.34"]);
                assert_eq!(a.root, "D:/k");
                assert!(a.force);
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    match parsed(&["kernel", "install", "159.0.8154.34", "-force", "-root=D:/k"]) {
        Command::Kernel(k) => match k.command {
            Some(KernelCommand::Install(a)) => {
                assert!(a.force);
                assert_eq!(a.root, "D:/k");
                assert_eq!(a.version, ["159.0.8154.34"]);
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn kernel_help_and_error_codes() {
    for argv in [
        &["kernel", "help"][..],
        &["kernel", "-h"],
        &["kernel", "--help"],
    ] {
        match parse(argv) {
            Parsed::Exit {
                code: 0,
                stdout: Some(s),
                stderr: None,
            } => {
                assert!(s.starts_with("whorl kernel —— 内核定位与安装"));
                assert!(s.contains("--root DIR"));
            }
            other => panic!("{argv:?} → {other:?}"),
        }
    }
    match parse(&["kernel"]) {
        Parsed::Exit {
            code: 1,
            stdout: None,
            stderr: Some(s),
        } => {
            assert!(s.contains("错误: 用法: whorl kernel <path|list|install|brand-patch>"))
        }
        other => panic!("{other:?}"),
    }
    match parse(&["kernel", "bogus"]) {
        Parsed::Exit {
            code: 1,
            stdout: None,
            stderr: Some(s),
        } => {
            assert!(s.contains(
                "错误: 未知的 kernel 子命令: bogus（可用 path/list/install/brand-patch）"
            ))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn clap_help_and_version_shapes() {
    match parse(&["--help"]) {
        Parsed::Exit {
            code: 0,
            stderr: Some(s),
            ..
        } => {
            assert!(s.starts_with(&format!("whorl {VERSION} —— 指纹浏览器环境管理器")));
            assert!(!s.contains("usage"));
        }
        other => panic!("{other:?}"),
    }
    match parse(&["explain", "--help"]) {
        Parsed::Exit {
            code: 0,
            stdout: Some(s),
            stderr: None,
        } => {
            assert!(s.contains("--live"), "子命令 help 应列出自有 flag: {s}");
            assert!(s.contains("只看实测生效的"));
        }
        other => panic!("{other:?}"),
    }
    match parse(&["list", "--help"]) {
        Parsed::Exit {
            code: 0,
            stdout: Some(s),
            ..
        } => {
            assert!(s.contains("--json"));
            assert!(s.contains("输出 JSON"));
        }
        other => panic!("{other:?}"),
    }
}
