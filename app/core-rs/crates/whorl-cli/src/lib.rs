//! whorl CLI 库入口：便于 `try_parse_from` 单测，同时被 `main.rs` 调用。
#![forbid(unsafe_code)]

pub mod app;
pub mod cli;
pub mod commands;
mod mcp_cmd;
mod persona;
#[cfg(feature = "server-runtime")]
mod sync;
pub mod verify;

use std::io::Write as _;

use cli::{Command, Parsed};

/// 统一可执行文件（桌面壳 + 后端）进入 CLI 模式的首参数；大小写不敏感。
pub const CLI_MODE_ARG: &str = "CLI";

/// 判断 argv 是否请求 CLI 模式：`argv[1]` 为 [`CLI_MODE_ARG`]（大小写不敏感）。
#[must_use]
pub fn is_cli_mode(args: &[String]) -> bool {
    args.get(1)
        .is_some_and(|arg| arg.eq_ignore_ascii_case(CLI_MODE_ARG))
}

/// Internal hidden subcommands that the launcher spawns through the same image
/// (`__miniblink-host --config <json>`). The unified executable must route
/// these to the CLI even without the leading `CLI` marker.
#[must_use]
pub fn is_internal_cli(args: &[String]) -> bool {
    args.get(1).is_some_and(|arg| arg == "__miniblink-host")
}

/// True when argv should run the backend CLI inside the unified executable.
#[must_use]
pub fn wants_cli(args: &[String]) -> bool {
    is_cli_mode(args) || is_internal_cli(args)
}

/// 归一化 argv：若 `argv[1]` 是 [`CLI_MODE_ARG`]（大小写不敏感），移除它。
///
/// 这样统一可执行文件 `Whorl CLI list`、独立后端 `whorl CLI list` 与
/// 历史调用 `whorl list` 共用同一套解析；不带标记的 argv 原样返回。
#[must_use]
pub fn normalize_mode_args(args: &[String]) -> Vec<String> {
    if is_cli_mode(args) {
        let mut out = Vec::with_capacity(args.len() - 1);
        out.push(args[0].clone());
        out.extend(args.iter().skip(2).cloned());
        out
    } else {
        args.to_vec()
    }
}

/// 同步入口：初始化可选日志，创建多线程 Tokio 运行时并执行 [`run_main`]。
///
/// 独立 `whorl` CLI 与统一 `Whorl` 可执行文件的 CLI 模式共用此入口。
pub fn run_main_blocking(args: &[String]) -> i32 {
    #[cfg(feature = "server-runtime")]
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("错误: 初始化异步运行时失败: {e}");
            return 1;
        }
    };
    runtime.block_on(run_main(args))
}

/// 运行一次 CLI，返回进程退出码（不直接 exit，便于单测主分支）。
pub async fn run_main(args: &[String]) -> i32 {
    let args = normalize_mode_args(args);
    let parsed = cli::parse_cli(&args);
    let cli = match parsed {
        Parsed::Exit {
            code,
            stdout,
            stderr,
        } => {
            if let Some(t) = stdout {
                print!("{t}");
                let _ = std::io::stdout().flush();
            }
            if let Some(t) = stderr {
                eprint!("{t}");
                let _ = std::io::stderr().flush();
            }
            return code;
        }
        Parsed::Command(c) => c,
    };
    if let Command::Detectprobe(a) = &cli.command {
        let code = match a.args.first().map(String::as_str) {
            Some("sites") => whorl_detectprobe::sites_cli::main_with_args(&a.args[1..]),
            _ => whorl_detectprobe::cli::main_with_args(&a.args),
        };
        return code;
    }
    if let Command::MiniblinkHost(a) = &cli.command {
        return match whorl_miniblink::run_from_args(&a.args) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("miniblink-host: {e}");
                1
            }
        };
    }
    let result: Result<i32, anyhow::Error> = match &cli.command {
        Command::Apikey(a) => commands::cmd_apikey(a).map(|()| 0),
        Command::List(a) => commands::cmd_list(a).map(|()| 0),
        Command::Create(a) => commands::cmd_create(a).map(|()| 0),
        Command::Fingerprint(a) => commands::cmd_fingerprint(a).await.map(|()| 0),
        Command::Persona { command } => persona::run(command).await.map(|()| 0),
        Command::Check(a) => commands::cmd_check(a).await.map(|()| 0),
        Command::Explain(a) => commands::cmd_explain(a).map(|()| 0),
        Command::Kernel(k) => match &k.command {
            Some(cmd) => commands::cmd_kernel(cmd).await.map(|()| 0),
            None => Err(anyhow::anyhow!(
                "用法: whorl kernel <path|list|install> [...]"
            )),
        },
        Command::Open(a) => commands::cmd_open(a).await.map(|()| 0),
        Command::Close(a) => {
            commands::cmd_close(a.all, a.query.first().map(String::as_str).unwrap_or(""))
                .await
                .map(|()| 0)
        }
        Command::Verify(a) => commands::cmd_verify(a).await,
        Command::Serve(a) => commands::cmd_serve(a).await.map(|()| 0),
        #[cfg(feature = "server-runtime")]
        Command::Sync { command } => sync::run(command).await.map(|()| 0),
        Command::Mcp(a) => mcp_cmd::cmd_mcp(a)
            .await
            .map(|()| 0)
            .map_err(|e| anyhow::anyhow!("{e}")),
        Command::Fpcanvas(a) => commands::cmd_fpcanvas(a).await,
        Command::Version(_) => {
            println!("whorl {}", cli::VERSION);
            Ok(0)
        }
        Command::Detectprobe(_) => Ok(0),
        Command::MiniblinkHost(_) => Ok(0),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("错误: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn cli_mode_marker_is_case_insensitive_and_only_leading() {
        assert!(is_cli_mode(&argv(&["Whorl", "CLI", "list"])));
        assert!(is_cli_mode(&argv(&["Whorl", "cli", "serve"])));
        assert!(is_cli_mode(&argv(&["Whorl", "Cli"])));
        assert!(!is_cli_mode(&argv(&["Whorl"])));
        assert!(!is_cli_mode(&argv(&["Whorl", "list"])));
        assert!(!is_cli_mode(&argv(&["Whorl", "list", "CLI"])));
        assert!(!is_cli_mode(&argv(&["Whorl", "CLI2"])));
    }

    #[test]
    fn internal_miniblink_host_routes_to_cli_without_marker() {
        let host = argv(&["Whorl", "__miniblink-host", "--config", "x.json"]);
        assert!(is_internal_cli(&host));
        assert!(wants_cli(&host));
        assert_eq!(normalize_mode_args(&host), host, "args must stay unchanged");
        assert!(!wants_cli(&argv(&["Whorl"])));
        assert!(!wants_cli(&argv(&["Whorl", "list"])));
        assert!(wants_cli(&argv(&["Whorl", "CLI", "list"])));
    }

    #[test]
    fn normalize_strips_only_the_leading_mode_marker() {
        assert_eq!(
            normalize_mode_args(&argv(&["Whorl", "CLI", "list", "--json"])),
            argv(&["Whorl", "list", "--json"])
        );
        assert_eq!(
            normalize_mode_args(&argv(&["Whorl", "cli"])),
            argv(&["Whorl"])
        );
        let plain = argv(&["whorl", "list", "CLI"]);
        assert_eq!(normalize_mode_args(&plain), plain);
        let desktop = argv(&["Whorl"]);
        assert_eq!(normalize_mode_args(&desktop), desktop);
    }
}
