//! Chrome DevTools Protocol 客户端：WebSocket 连接、会话、事件分发、`/json` 端点。

pub mod client;
pub mod error;
pub mod http;
pub mod human_input;
pub mod input_backend;
pub mod pipe;

pub use client::{
    CdpEvent, Client, HANDSHAKE_TIMEOUT, LoadWaiter, NavigationEntry, NavigationHistory,
    PROBE_TARGET_TITLE, READ_LIMIT, SEND_TIMEOUT, SendHandle, TargetInfo,
};
pub use error::{CdpError, error_text};
pub use http::{
    HTTP_TIMEOUT, LIST_BODY_LIMIT, VERSION_BODY_LIMIT, VersionInfo, http_json_list,
    http_json_version, ws_url, ws_url_port,
};
pub use human_input::{HumanInput, HumanInputConfig, Point, Rect};
#[cfg(windows)]
pub use input_backend::OsInputBackend;
#[cfg(windows)]
pub use input_backend::windows_render_viewport_origin;
pub use input_backend::{
    CdpInputBackend, FallbackInputBackend, InputBackend, InputBackendError, InputResult,
    ViewportOrigin, ViewportOriginProvider,
};
pub use pipe::PipeCdp;
