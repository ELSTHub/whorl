//! RPA 脚本执行器：navigate / eval / click / type / assert / screenshot，日志按 seq 增量，可取消。
//!
//! 自包含的最小 CDP 客户端（tokio-tungstenite + reqwest），不依赖 whorl-cdp / whorl-launcher。

pub mod capture;
pub mod cdp;
pub mod exec;
pub mod fillform;

pub use capture::{CaptureError, CaptureSession, capture_png, safe_stamp};
pub use cdp::{CdpClient, CdpError, Cleanup, Target, TargetInfo, dial_window, ws_url_of};
pub use exec::{LogCallback, Runner, join_ints, or_default, truncate, valid_action};
pub use fillform::{
    FillError, FillOptions, FillResult, FlowError, FormNotFoundError, Selectors, detect_login_form,
    fill, js_str, login_url_for, same_page, selectors_for, split_url,
};

/// `Run.status` / `Runner::run` 终态。
pub const RUN_SUCCESS: &str = "success";
pub const RUN_FAILED: &str = "failed";
pub const RUN_CANCELLED: &str = "cancelled";
pub const RUN_PARTIAL: &str = "partial";

/// `Script.on_error` 失败策略；除 `continue` 外均按 `stop`。
pub const ON_ERROR_CONTINUE: &str = "continue";

pub const ACTION_NAVIGATE: &str = "navigate";
pub const ACTION_CLICK: &str = "click";
pub const ACTION_TYPE: &str = "type";
pub const ACTION_WAIT: &str = "wait";
pub const ACTION_EVAL: &str = "eval";
pub const ACTION_SCREENSHOT: &str = "screenshot";
pub const ACTION_ASSERT: &str = "assert";

pub const PLATFORM_FACEBOOK: &str = "facebook";
pub const PLATFORM_TWITTER: &str = "twitter";
pub const PLATFORM_TIKTOK: &str = "tiktok";
pub const PLATFORM_CUSTOM: &str = "custom";

#[cfg(test)]
mod tests;
