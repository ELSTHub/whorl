//! JSON-RPC 2.0 与 MCP `2025-03-26`（兼容 `2024-11-05`）协议结构（`pub(crate)`）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 默认协商的 MCP 协议版本。
pub(crate) const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
/// 兼容的旧版 MCP 协议版本。
pub(crate) const MCP_PROTOCOL_LEGACY: &str = "2024-11-05";

/// 协商 MCP 协议版本：显式请求 `2024-11-05` 时回落兼容，否则返回 `2025-03-26`。
pub(crate) fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    match requested {
        Some(MCP_PROTOCOL_LEGACY) => MCP_PROTOCOL_LEGACY,
        _ => MCP_PROTOCOL_VERSION,
    }
}

/// JSON-RPC 2.0 请求/通知帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct JsonRpcRequest {
    pub(crate) jsonrpc: String,
    #[serde(default)]
    pub(crate) id: Option<Value>,
    pub(crate) method: String,
    #[serde(default)]
    pub(crate) params: Value,
}

impl JsonRpcRequest {
    /// 是否为无需回包的通知消息。
    pub(crate) fn is_notification(&self) -> bool {
        self.id.is_none() || self.method.starts_with("notifications/")
    }
}

/// JSON-RPC 2.0 错误对象。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct JsonRpcError {
    pub(crate) code: i64,
    pub(crate) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) data: Option<Value>,
}

impl JsonRpcError {
    pub(crate) fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub(crate) fn parse_error() -> Self {
        Self::new(-32700, "Parse error")
    }

    pub(crate) fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(-32600, message)
    }

    pub(crate) fn method_not_found(method: &str) -> Self {
        Self::new(-32601, format!("Method not found: {method}"))
    }

    pub(crate) fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(-32602, message)
    }

    pub(crate) fn internal_error(message: impl Into<String>) -> Self {
        Self::new(-32603, message)
    }
}

/// JSON-RPC 2.0 响应帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct JsonRpcResponse {
    pub(crate) jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub(crate) fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub(crate) fn err(id: Option<Value>, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// MCP 工具定义（`tools/list` 项）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ToolDef {
    pub(crate) name: String,
    pub(crate) description: String,
    #[serde(rename = "inputSchema")]
    pub(crate) input_schema: Value,
}

/// MCP 工具内容块：支持纯文本与 base64 图片块。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ContentBlock {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

impl ContentBlock {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub(crate) fn image(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self::Image {
            data: data.into(),
            mime_type: mime_type.into(),
        }
    }
}

/// MCP 工具调用结果（`tools/call` 载荷）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ToolCallResult {
    pub(crate) content: Vec<ContentBlock>,
    #[serde(rename = "isError")]
    pub(crate) is_error: bool,
}

impl ToolCallResult {
    pub(crate) fn ok_blocks(content: Vec<ContentBlock>) -> Self {
        Self {
            content,
            is_error: false,
        }
    }

    pub(crate) fn ok_text(text: impl Into<String>) -> Self {
        Self::ok_blocks(vec![ContentBlock::text(text)])
    }

    pub(crate) fn ok_image(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self::ok_blocks(vec![ContentBlock::image(data, mime_type)])
    }

    pub(crate) fn error_text(message: impl Into<String>) -> Self {
        Self {
            content: vec![ContentBlock::text(message)],
            is_error: true,
        }
    }
}

/// MCP 资源定义（`resources/list` 项）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ResourceDef {
    pub(crate) uri: String,
    pub(crate) name: String,
    pub(crate) description: String,
    #[serde(rename = "mimeType")]
    pub(crate) mime_type: String,
}

/// MCP 资源内容（`resources/read` 项）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ResourceContent {
    pub(crate) uri: String,
    #[serde(rename = "mimeType")]
    pub(crate) mime_type: String,
    pub(crate) text: String,
}
