//! 错误信封：Go `writeErr(w, status, code, message)` 的 Rust 对应。
//!
//! 响应体恒为 `{"error":{"code":..., "message":...}}`（Go 用 json.Encoder，末尾带换行）；
//! `extra` 里的键平铺在顶层。

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

/// 全部错误码（与 Go server 包里 `writeErr` 的 code 字面量逐字一致）。
pub mod codes {
    /// 401 缺少或错误的 Bearer api-key。
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// 404 资源不存在（窗口 / 代理 / 分组 / 工作空间）。
    pub const NOT_FOUND: &str = "not_found";
    /// 400 JSON 解析失败。
    pub const BAD_REQUEST: &str = "bad_request";
    /// 400 字段级校验失败。
    pub const INVALID: &str = "invalid";
    /// 409 已开启禁止切换代理与指纹。
    pub const PROXY_FINGERPRINT_LOCKED: &str = "proxy_fingerprint_locked";
    /// 400 `?status=` 只接受 running / idle / error。
    pub const INVALID_STATUS: &str = "invalid_status";
    /// 400 代理 host / port / protocol 不合法。
    pub const INVALID_PROXY: &str = "invalid_proxy";
    /// 409 网络出口与上次不一致，需用户二次确认后重试。
    pub const EXIT_CHANGE_CONFIRM: &str = "exit_change_confirm";
    /// 400 扩展包不合法。
    pub const INVALID_EXTENSION: &str = "invalid_extension";
    /// 400 PUT 落盘失败（窗口在补丁期间被删）。
    pub const PATCH_FAILED: &str = "patch_failed";
    /// 409 窗口已在运行。
    pub const ALREADY_RUNNING: &str = "already_running";
    /// 409 同一窗口的 verify 正在进行。
    pub const VERIFY_IN_PROGRESS: &str = "verify_in_progress";
    /// 409 端口的 CDP 不属于本窗口。
    pub const PORT_OWNER_MISMATCH: &str = "port_owner_mismatch";
    /// 409 环境以生产零 CDP 模式运行，没有调试端口可供 CDP 操作。
    pub const CDP_UNAVAILABLE: &str = "cdp_unavailable";
    /// 409 操作需要运行中的窗口。
    pub const WINDOW_NOT_RUNNING: &str = "window_not_running";
    /// 500 存储读写失败。
    pub const STORE_ERROR: &str = "store_error";
    /// 500 注入链不可用，拒绝启动裸指纹浏览器。
    pub const INJECTION_UNAVAILABLE: &str = "injection_unavailable";
    /// 500 内核启动失败。
    pub const OPEN_FAILED: &str = "open_failed";
    /// 500 未找到指纹内核 / 内核文件不可用。
    pub const KERNEL_NOT_FOUND: &str = "kernel_not_found";
    /// 500 指纹校验失败。
    pub const VERIFY_FAILED: &str = "verify_failed";
    /// 400 tar 包损坏 / 路径穿越 / 条目超限。
    pub const BAD_TAR: &str = "bad_tar";
    /// 413 导入包过大 / 条目过多。
    pub const TOO_LARGE: &str = "too_large";
    /// 413 导入包条目过多。
    pub const TOO_MANY_ENTRIES: &str = "too_many_entries";
    /// 500 导入 / 导出读写文件失败。
    pub const FS_ERROR: &str = "fs_error";
    /// 502 扩展下载失败。
    pub const DOWNLOAD_FAILED: &str = "download_failed";
    /// 502 Chrome Web Store 不可达。
    pub const WEBSTORE_UNAVAILABLE: &str = "webstore_unavailable";
    /// 502 页面操作失败。
    pub const PAGE_ERROR: &str = "page_error";
    /// 500 内核下载 job 失败。
    pub const JOB_ERROR: &str = "job_error";
    /// 404 profile 目录不存在。
    pub const NO_PROFILE: &str = "no_profile";
    /// 501 本轮未实现的路由占位。
    pub const NOT_IMPLEMENTED: &str = "not_implemented";
    /// 400 口令错误或解密认证失败。
    pub const BAD_PASSPHRASE: &str = "bad_passphrase";
    /// 400 加密包格式 / 版本 / 参数不合法。
    pub const INVALID_BUNDLE: &str = "invalid_bundle";
    /// 500 零 CDP WS 控制通道不可用。
    pub const CONTROL_UNAVAILABLE: &str = "control_unavailable";
    /// 409 严格启动前一致性门禁阻断启动（存在 Error 级自洽问题）。
    pub const CONSISTENCY_GATE_BLOCKED: &str = "consistency_gate_blocked";
}

/// 统一错误类型：`status + code + message`，可带顶层附加字段。
#[derive(Debug, Clone)]
pub struct AppError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub extra: Map<String, Value>,
}

impl AppError {
    /// 构造一个错误信封。
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: Map::new(),
        }
    }

    /// 400 `bad_request`（JSON 解析失败）。
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, codes::BAD_REQUEST, message)
    }

    /// 400 `invalid`（字段级校验）。
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, codes::INVALID, message)
    }

    /// 404 `not_found`。
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, codes::NOT_FOUND, message)
    }

    /// 500 `store_error`。
    pub fn store(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            message,
        )
    }

    /// 501 `not_implemented`（占位路由）。
    pub fn not_implemented(method: &str, path: &str) -> Self {
        Self::new(
            StatusCode::NOT_IMPLEMENTED,
            codes::NOT_IMPLEMENTED,
            format!("{method} {path} 尚未移植（whorl-server 第一轮占位）"),
        )
    }

    /// 附加一个顶层字段。
    #[must_use]
    pub fn with(mut self, key: &str, value: Value) -> Self {
        self.extra.insert(key.to_string(), value);
        self
    }

    /// 响应体 JSON（与 Go `{"error":{code,message}}` 同形，附加字段平铺在顶层）。
    #[must_use]
    pub fn body(&self) -> Value {
        let mut top = Map::new();
        top.insert(
            "error".into(),
            json!({"code": self.code, "message": self.message}),
        );
        for (k, v) in &self.extra {
            top.insert(k.clone(), v.clone());
        }
        Value::Object(top)
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}: {}",
            self.status.as_u16(),
            self.code,
            self.message
        )
    }
}

impl std::error::Error for AppError {}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = serde_json::to_string(&self.body()).unwrap_or_else(|_| {
            "{\"error\":{\"code\":\"store_error\",\"message\":\"serialize\"}}".to_string()
        });
        (
            self.status,
            [(
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8",
            )],
            format!("{body}\n"),
        )
            .into_response()
    }
}

/// 把 `Result<T, AppError>` 的 Ok 值也写成 JSON 响应的便捷类型。
pub type ApiResult = Result<Json<Value>, AppError>;
