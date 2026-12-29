//! HTTP API：82 条路由（含内嵌 MCP Streamable HTTP 端点 `/mcp`）、Bearer 鉴权、CORS、错误信封、/openapi.json。
//!
//! 对应 Go `internal/server`。路由表与 Go `server.go` 的 `m.HandleFunc` 一一对应：
//! 本轮完整实现的处理器见 [`router::IMPLEMENTED_ROUTES`]，其余挂 501 `not_implemented` 占位，
//! 统一由 [`router::dispatch`] 按"方法 + 路径形状"分发（axum 0.8 的 `{*rest}` 兜底）。

pub mod app;
pub mod archive;
pub mod bundle_archive;
pub mod bundle_crypto;
pub mod bundle_routes;
pub mod error;
pub mod extdata;
pub mod extwatch;
pub mod groups;
pub mod kernel_jobs;
pub mod lock_guard;
pub mod mcp;
pub mod model_ext;
pub mod openapi;
pub mod proxies;
pub mod proxyvalidate;
pub mod risk;
pub mod router;
pub mod routes_accounts;
pub mod routes_extensions;
pub mod routes_misc;
pub mod routes_windows_runtime;
pub mod runtime;
pub mod serve;
pub mod server;
pub mod sync;
pub mod templates;
pub mod trash;
pub mod ui;
pub mod util;
pub mod webstore_browser;
pub mod wire;

pub use app::{App, Config, SharedApp, api_key_matches};
pub use error::{ApiResult, AppError, codes};
pub use router::{IMPLEMENTED_ROUTES, build_router, placeholder_routes, route_table};
pub use serve::{DEFAULT_ADDR, loopback_addr, serve};
