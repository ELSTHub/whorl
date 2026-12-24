//! whorl-cdp 的错误类型。每条 Display 文案与 Go 侧逐字一致，便于影子运行时对照日志。

use tokio_tungstenite::tungstenite;

/// CDP 客户端错误（Go 侧散落在 cdp.go / cdphttp.go 的 error 值在这里归一）。
#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    /// Go：`fmt.Errorf("连 CDP 失败 (HTTP %d): %w", code, err)`
    #[error("连 CDP 失败 (HTTP {code}): {source}")]
    Connect {
        code: u16,
        #[source]
        source: tungstenite::Error,
    },
    /// Go：`fmt.Errorf("写 CDP 失败: %w", err)`
    #[error("写 CDP 失败: {source}")]
    Write {
        #[source]
        source: tungstenite::Error,
    },
    /// Go：`cdpError` → `"cdp error %d: %s"`（内核回包带 error 字段）
    #[error("cdp error {code}: {message}")]
    Protocol { code: i64, message: String },
    /// Go：`ErrSendTimeout`（命令写出去了，但 send_timeout 内没有回包）
    #[error("cdp: Send 等回包超时")]
    SendTimeout,
    /// Go：`ErrConnClosed`（命令写出后、回包前连接先断了）
    #[error("cdp: 连接在回包前关闭")]
    ConnClosed,
    /// Go：`errors.New("CDP 连接已关闭")`（Call 在已关闭的连接上等待）
    #[error("CDP 连接已关闭")]
    Closed,
    /// Go：`fmt.Errorf("JS 异常: %s", d)`（Runtime.evaluate 的 exceptionDetails）
    #[error("JS 异常: {0}")]
    JsException(String),
    /// Go：`errors.New("没有找到 page target")`
    #[error("没有找到 page target")]
    NoPage,
    /// Go：`fmt.Errorf("端口 %d 上没有 CDP: %w", port, err)`
    #[error("端口 {port} 上没有 CDP: {detail}")]
    NoCdp { port: u16, detail: String },
    /// Go：`fmt.Errorf("端口 %d 的 /json/version 不是合法 CDP 响应", port)`
    #[error("端口 {port} 的 /json/version 不是合法 CDP 响应")]
    BadVersion { port: u16 },
    /// `/json/version` 或 `/json/list` 的响应体不是合法 JSON（Go 直接返回 json.Unmarshal 的错误）
    #[error("JSON 解析失败: {0}")]
    Json(String),
    /// HTTP 层错误（连接拒绝 / 超时 / 非 2xx）
    #[error("HTTP 请求失败: {0}")]
    Http(String),
    /// Go：`fmt.Errorf("%s: %w", msg, err)` 形态的包装（如 `setAutoAttach 失败`）
    #[error("{msg}: {source}")]
    Wrapped {
        msg: String,
        #[source]
        source: Box<CdpError>,
    },
}

impl CdpError {
    /// 对应 Go 的 `errors.Is(err, ErrSendTimeout)`
    #[must_use]
    pub fn is_send_timeout(&self) -> bool {
        matches!(self, CdpError::SendTimeout)
    }

    /// 对应 Go 的 `errors.Is(err, ErrConnClosed)`
    #[must_use]
    pub fn is_conn_closed(&self) -> bool {
        matches!(self, CdpError::ConnClosed)
    }

    /// 对应 Go 的 `var ce *cdpError; errors.As(err, &ce)`
    #[must_use]
    pub fn protocol_error(&self) -> Option<(i64, &str)> {
        match self {
            CdpError::Protocol { code, message } => Some((*code, message.as_str())),
            CdpError::Wrapped { source, .. } => source.protocol_error(),
            _ => None,
        }
    }
}

/// 把 CdpError 转成日志字符串（与 Display 一致）。
#[must_use]
pub fn error_text(e: &CdpError) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_matches_display() {
        let e = CdpError::NoPage;
        assert_eq!(error_text(&e), e.to_string());
        assert_eq!(error_text(&CdpError::SendTimeout), "cdp: Send 等回包超时");
        assert_eq!(error_text(&CdpError::Closed), "CDP 连接已关闭");
    }
}
