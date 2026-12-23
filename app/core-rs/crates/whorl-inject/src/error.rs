//! 本 crate 的唯一错误类型。

use std::fmt;

/// `whorl-inject` 的错误集合。
#[derive(Debug, thiserror::Error)]
pub enum InjectError {
    /// 时区名为空（Go `ZoneOffsetSeconds("")`）。
    #[error("时区为空")]
    EmptyTimezone,
    /// 未知或非法时区。`msg` 是 Go `time.LoadLocation` 的原始错误文本
    /// （如 `unknown time zone X` / `time: invalid location name`），逐字复刻。
    #[error("未知时区 {zone:?}: {msg}")]
    UnknownTimezone {
        /// 请求的时区名（原文）。
        zone: String,
        /// Go 侧 `time.LoadLocation` 的错误文本。
        msg: String,
    },
    /// 秒偏移不是整分钟，无法映射到 `getTimezoneOffset()`。
    #[error("时区 {zone:?} 的偏移 {off}s 不是整分钟，无法映射到 getTimezoneOffset")]
    NonWholeMinuteOffset {
        /// 时区名。
        zone: String,
        /// 秒偏移。
        off: i64,
    },
    /// 文件系统操作失败（带操作名与路径）。
    #[error("{op} 失败（{path}）: {source}")]
    Io {
        /// 操作描述（Go 侧错误前缀）。
        op: &'static str,
        /// 路径。
        path: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// fontconfig XML 自校验失败（不合法文档拒绝落盘）。
    #[error("{name} 自校验失败（拒绝落盘）: {source}")]
    BadXml {
        /// 文件名。
        name: &'static str,
        /// 解析错误描述。
        #[source]
        source: XmlError,
    },
    /// 扩展注入参数为空。
    #[error("扩展注入: profile 目录或脚本为空")]
    EmptyExtInput,
}

/// 最小 XML 良构性检查的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError(pub String);

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for XmlError {}

impl InjectError {
    pub(crate) fn io(op: &'static str, path: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            op,
            path: path.into(),
            source,
        }
    }
}
