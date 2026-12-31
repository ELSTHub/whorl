//! `whorl mcp` 子命令：装配 `Store` / `Manager` / `CrawlerPool` / `McpService` 并分发传输层。
//!
//! 约束：
//! - `stdio` 模式下绝不向 `stdout` 打印任何提示或日志（如需输出一律走 `stderr`）；
//! - 退出前无论成功或失败均优雅关闭 `CrawlerPool`，避免残留浏览器子进程与临时目录。

use std::path::PathBuf;
use std::sync::Arc;

use whorl_mcp::{McpConfig, McpService};
use whorl_pool::{CrawlerPool, PoolConfig};

use crate::app;
use crate::cli::{McpArgs, VERSION};

fn validate_args(args: &McpArgs) -> Result<Option<&str>, String> {
    if args.max_concurrency < 1 {
        return Err("--max-concurrency 必须大于等于 1".to_string());
    }
    match args.http.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("--http 监听地址不能为空".to_string());
            }
            Ok(Some(trimmed))
        }
        None => Ok(None),
    }
}

fn build_pool_config(args: &McpArgs) -> PoolConfig {
    PoolConfig {
        max_concurrency: args.max_concurrency,
        warm_size: args.warm_size,
        ip_location_pause_switch: args.ip_pause,
        ..PoolConfig::default()
    }
}

fn build_mcp_config(home: &str, http_addr: Option<&str>, args: &McpArgs) -> McpConfig {
    let token = args
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    McpConfig {
        home: PathBuf::from(home),
        http_addr: http_addr.unwrap_or_default().to_string(),
        token,
        allowed_origins: Vec::new(),
        server_version: VERSION.to_string(),
    }
}

/// 启动原生 MCP Server（默认 `stdio`，传入 `--http <addr>` 时走独立 Streamable HTTP）。
pub(crate) async fn cmd_mcp(args: &McpArgs) -> Result<(), String> {
    let http_addr = validate_args(args)?;
    let ctx = app::boot_with_home(args.home.as_deref())
        .map_err(|e| format!("初始化 Whorl 数据目录失败: {e}"))?;

    let manager = Arc::new(app::manager(&ctx));
    let pool_cfg = build_pool_config(args);
    let pool = CrawlerPool::new(Arc::clone(&manager), ctx.st.clone(), pool_cfg)
        .map_err(|e| format!("初始化爬虫会话池失败: {e}"))?;
    pool.start_background();

    let config = build_mcp_config(&ctx.home, http_addr, args);
    let using_custom_token = config.token.is_some();
    let service = if http_addr.is_some() && !using_custom_token {
        McpService::new_with_store_auth(config, ctx.st, manager, Arc::clone(&pool))
    } else {
        McpService::new(config, ctx.st, manager, Arc::clone(&pool))
    };

    let serve_res = match http_addr {
        Some(addr) => {
            if using_custom_token {
                eprintln!(
                    "whorl mcp: Streamable HTTP 监听 http://{addr}/mcp（Bearer 鉴权已启用，使用自定义 --token / WHORL_MCP_TOKEN）"
                );
            } else {
                eprintln!(
                    "whorl mcp: Streamable HTTP 监听 http://{addr}/mcp（Bearer 鉴权默认使用当前存储 API Key，可通过 `whorl apikey` 查看）"
                );
            }
            tokio::select! {
                res = whorl_mcp::serve_streamable_http(service, addr) => res.map_err(|e| e.to_string()),
                _ = tokio::signal::ctrl_c() => {
                    eprintln!("whorl mcp: 收到终止信号，正在关闭会话池…");
                    Ok(())
                }
            }
        }
        None => {
            tokio::select! {
                res = whorl_mcp::serve_stdio(service) => res.map_err(|e| e.to_string()),
                _ = tokio::signal::ctrl_c() => {
                    eprintln!("whorl mcp: 收到终止信号，正在关闭会话池…");
                    Ok(())
                }
            }
        }
    };

    let _ = pool.shutdown().await;
    serve_res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_args() -> McpArgs {
        McpArgs {
            http: None,
            home: None,
            max_concurrency: 4,
            warm_size: 0,
            token: None,
            ip_pause: false,
        }
    }

    #[test]
    fn validate_rejects_zero_concurrency_and_blank_http() {
        let mut a = default_args();
        a.max_concurrency = 0;
        let err = validate_args(&a).expect_err("max_concurrency=0 must fail");
        assert!(err.contains("max-concurrency"), "err={err}");

        let mut b = default_args();
        b.http = Some("   ".to_string());
        let err = validate_args(&b).expect_err("blank --http must fail");
        assert!(err.contains("--http"), "err={err}");

        let mut c = default_args();
        c.http = Some(" 127.0.0.1:52801 ".to_string());
        assert_eq!(validate_args(&c).unwrap(), Some("127.0.0.1:52801"));
    }

    #[test]
    fn builders_map_flags_to_pool_and_mcp_config() {
        let args = McpArgs {
            http: Some("127.0.0.1:52801".to_string()),
            home: Some("/tmp/whorl-home".to_string()),
            max_concurrency: 6,
            warm_size: 2,
            token: Some("  secret-token  ".to_string()),
            ip_pause: true,
        };
        let pool_cfg = build_pool_config(&args);
        assert_eq!(pool_cfg.max_concurrency, 6);
        assert_eq!(pool_cfg.warm_size, 2);
        assert!(pool_cfg.ip_location_pause_switch);

        let mcp_cfg = build_mcp_config("/tmp/whorl-home", Some("127.0.0.1:52801"), &args);
        assert_eq!(mcp_cfg.home, PathBuf::from("/tmp/whorl-home"));
        assert_eq!(mcp_cfg.http_addr, "127.0.0.1:52801");
        assert_eq!(mcp_cfg.token.as_deref(), Some("secret-token"));
        assert_eq!(mcp_cfg.server_version, VERSION);
    }

    #[test]
    fn missing_or_blank_token_does_not_pin_a_key_snapshot() {
        for token in [None, Some("   ".to_string())] {
            let args = McpArgs {
                token,
                ..default_args()
            };
            let config = build_mcp_config("/tmp/whorl-home", Some("127.0.0.1:52801"), &args);
            assert!(config.token.is_none());
        }
    }
}
