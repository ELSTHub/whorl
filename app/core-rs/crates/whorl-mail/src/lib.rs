//! IMAP 客户端（tokio 直译 Go `internal/mail`）与验证码提取。
//!
//! - [`mail`]：配置 / 客户端 / 邮件解析 / 验证码提取（对应 `mail.go`）
//! - [`mock`]：本地极小 IMAP 服务器（对应 `mock.go`，测试与 `mailmock` 用）

pub mod mail;
pub mod mock;

pub use mail::{
    Client, Config, ExtractOptions, Extraction, MailError, Message, builtin_patterns, dial,
    extract_code, parse_message, quick_code,
};
pub use mock::MockServer;
