//! `whorl-mcp`：凭据隔离的原生 MCP Server（stdio 与独立端口 Streamable HTTP 双传输）。
//!
//! 极窄门面（FROZEN，Wave B T-05 禁止修改本文件）：对外仅导出 4 个符号。
#![recursion_limit = "256"]

pub mod profile;
pub(crate) mod profile_tools;
mod protocol;
mod redact;
mod service;
mod tools;
mod transport;

pub use service::{McpConfig, McpService};
pub use transport::{serve_stdio, serve_streamable_http};
