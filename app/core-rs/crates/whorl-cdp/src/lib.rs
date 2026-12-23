//! Chrome DevTools Protocol 客户端：WebSocket 连接、会话、auto-attach、暂停点注入、事件分发、/json 端点

pub mod client;
pub mod error;
pub mod http;
pub mod inject;
pub mod probe;

pub use client::{
    CdpEvent, Client, HANDSHAKE_TIMEOUT, LoadWaiter, NavigationEntry, NavigationHistory,
    PROBE_TARGET_TITLE, READ_LIMIT, SEND_TIMEOUT, SendHandle, TargetInfo,
};
pub use error::CdpError;
pub use http::{
    HTTP_TIMEOUT, LIST_BODY_LIMIT, VERSION_BODY_LIMIT, VersionInfo, http_json_list,
    http_json_version, ws_url, ws_url_port,
};
pub use inject::{
    AttachedToTarget, arm_auto_attach, attach_handler, error_text, fallback_inject_current_doc,
    inject_deadline_for, inject_session, marker_hint_of, original_url_of,
};
pub use probe::{MARKER_DISCOVERY_JS, applied_probe_js, js_string};
