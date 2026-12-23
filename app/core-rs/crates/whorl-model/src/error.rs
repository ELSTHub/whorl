//! `ModelError`：model 层所有可失败路径的错误类型（文案与 Go 逐字对应）。

use thiserror::Error;

/// model 层错误。
#[derive(Debug, Error)]
pub enum ModelError {
    /// 字段级校验失败；`message` 是 Go `Validate` 用 `"; "` 拼接后的完整文案。
    #[error("{0}")]
    Validation(String),
    /// `relay` 字段既不是字符串也不是对象（Go `Relay.UnmarshalJSON` 的类型错误）。
    #[error("{0}")]
    InvalidRelay(String),
    /// JSON 解析 / 类型错误。
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// 随机源不可用（id 生成）。
    #[error("生成随机 id 失败: {0}")]
    Random(#[from] getrandom::Error),
}
