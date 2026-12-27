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

/// 运行一次 CLI，返回进程退出码（不直接 exit，便于单测主分支）。
pub async fn run_main(args: &[String]) -> i32 {
    let parsed = cli::parse_cli(args);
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
