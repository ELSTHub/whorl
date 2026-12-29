//! `whorl-mcp`：凭据隔离的原生 MCP Server（stdio 与独立端口 Streamable HTTP 双传输）。
//!
//! 对外导出：stdio / 独立端口 Streamable HTTP 入口，以及可嵌入宿主路由的 [`StreamableHttpEndpoint`]。
#![recursion_limit = "256"]

pub(crate) mod capture;
pub mod profile;
pub(crate) mod profile_tools;
mod protocol;
mod redact;
mod service;
pub(crate) mod templates_tools;
mod tools;
mod transport;
pub(crate) mod trash_tools;

pub use service::{McpConfig, McpService};
pub use transport::{StreamableHttpEndpoint, serve_stdio, serve_streamable_http};
