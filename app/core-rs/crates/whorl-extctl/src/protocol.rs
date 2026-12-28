//! 控制面协议：对外领域命令/结果类型与 `pub(crate)` WebSocket 线帧。
//!
//! 线帧（`ControlRequest` / `ControlResponse` / `PROTOCOL_VERSION`）仅在 crate 内部使用；
//! 外部调用方只通过 `crate::{ControlCommand, ControlError, ...}` 与 `Server` 方法交互。

use serde::{Deserialize, Serialize};

/// 控制面 WS 线协议版本。
pub(crate) const PROTOCOL_VERSION: u32 = 1;

/// 服务端发往扩展的一条控制命令（serde tag `type`，camelCase）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlCommand {
    /// 导航到指定 URL（`new_tab` 为 true 时新开标签页）。
    Navigate {
        url: String,
        #[serde(default)]
        new_tab: bool,
    },
    /// 采集精简 A11y/DOM 快照与 ref 映射。
    Snapshot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_nodes: Option<usize>,
    },
    /// 点击快照中的 `eN` 引用元素。
    ClickRef {
        #[serde(rename = "ref")]
        ref_id: String,
    },
    /// 向快照中的 `eN` 引用元素输入文本。
    TypeRef {
        #[serde(rename = "ref")]
        ref_id: String,
        text: String,
    },
    /// 模拟按键（如 `Enter`、`Tab`）。
    PressKey { key: String },
    /// 将快照引用元素平滑滚动到视口内并返回其几何与视口信息。
    LocateRef {
        #[serde(rename = "ref")]
        ref_id: String,
    },
    /// 将指针拟人化移动到快照引用元素上悬停。
    HoverRef {
        #[serde(rename = "ref")]
        ref_id: String,
    },
    /// 分步平滑滚动当前页面。
    Scroll {
        #[serde(default)]
        delta_x: f64,
        #[serde(default)]
        delta_y: f64,
    },
    /// 等待页面满足指定条件。
    WaitFor {
        condition: WaitCondition,
        timeout_ms: u64,
    },
    /// 截取当前页面截图。
    Screenshot {
        #[serde(default)]
        full_page: bool,
    },
    /// 列出当前所有标签页。
    TabsList,
    /// 新建标签页并打开 URL。
    TabNew { url: String },
    /// 激活指定标签页。
    TabActivate { tab_id: i64 },
    /// 关闭指定标签页。
    TabClose { tab_id: i64 },
    /// 获取 Cookie（`url` 为 None 时获取全部）。
    CookiesGet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    /// 写入一条 Cookie。
    CookiesSet { cookie: CookieItem },
    /// 删除指定 URL 与名称的 Cookie。
    CookiesDelete { name: String, url: String },
    /// 列出最近下载项。
    DownloadsList,
    /// 请求扩展优雅关闭全部浏览器窗口（确保 zero-CDP 模式下 Cookie / 存储正常落盘）。
    BrowserClose,
}

/// 页面等待条件（serde tag `type`，camelCase）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WaitCondition {
    /// 等待 `load` 完成。
    Load,
    /// 等待 CSS 选择器匹配到元素。
    Selector { selector: String },
    /// 等待页面出现指定文本。
    Text { text: String },
    /// 等待当前 URL 包含子串。
    UrlContains { pattern: String },
    /// 等待快照引用元素出现/可见。
    Ref {
        #[serde(rename = "ref")]
        ref_id: String,
    },
}

/// 控制面错误（可序列化，供 MCP 层脱敏后回传）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "code", rename_all = "camelCase")]
pub enum ControlError {
    /// 扩展 WS 尚未连接。
    #[error("控制扩展未连接")]
    NotConnected,
    /// 控制通道已关闭。
    #[error("控制通道已关闭")]
    Closed,
    /// 命令执行或就绪等待超时。
    #[error("控制命令超时（{timeout_ms} ms）")]
    Timeout { timeout_ms: u64 },
    /// 扩展侧执行失败。
    #[error("扩展执行失败: {message}")]
    Execution { message: String },
    /// 调用参数非法。
    #[error("无效参数: {message}")]
    InvalidParams { message: String },
    /// 线协议或结果反序列化失败。
    #[error("协议错误: {message}")]
    Protocol { message: String },
}

impl ControlError {
    pub(crate) fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol {
            message: message.into(),
        }
    }
}

/// 精简快照中的单个节点。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotNode {
    /// ARIA role 或标签语义（如 `button` / `link` / `heading`）。
    #[serde(default)]
    pub role: String,
    /// 可访问名称 / 标签文本。
    #[serde(default)]
    pub name: String,
    /// 交互引用标识（如 `e1`；非交互节点为 None）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
    /// HTML 标签名。
    #[serde(default)]
    pub tag: String,
    /// 节点可见文本摘要。
    #[serde(default)]
    pub text: String,
    /// 输入框当前值（若有）。
    #[serde(default)]
    pub value: String,
    /// 树深度（根为 0）。
    #[serde(default)]
    pub depth: u32,
    /// 是否禁用。
    #[serde(default)]
    pub disabled: bool,
    /// 子节点列表。
    #[serde(default)]
    pub children: Vec<SnapshotNode>,
}

/// 一次页面快照结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotResult {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub tree: Vec<SnapshotNode>,
    #[serde(default)]
    pub markdown: String,
    #[serde(default)]
    pub node_count: usize,
    #[serde(default)]
    pub truncated: bool,
}

/// 元素视口几何矩形（CSS 像素）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// 页面视口尺寸（CSS 像素）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

/// `LocateRef` 返回的元素位置与视口信息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementLocation {
    #[serde(rename = "ref")]
    pub r#ref: String,
    pub rect: ElementRect,
    pub viewport: ViewportSize,
    pub tag: String,
    pub is_input: bool,
    pub is_content_editable: bool,
}

/// 标签页摘要（对齐 `chrome.tabs.Tab` 常用字段）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: i64,
    #[serde(default)]
    pub window_id: i64,
    #[serde(default)]
    pub index: i64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub active: bool,
}

/// Cookie 条目（对齐 `chrome.cookies.Cookie` 常用字段）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieItem {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition_key: Option<serde_json::Value>,
}

/// 下载任务摘要（对齐 `chrome.downloads.DownloadItem` 常用字段）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: i64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub bytes_received: i64,
    #[serde(default)]
    pub total_bytes: i64,
    #[serde(default)]
    pub paused: bool,
}

/// 服务端 → 扩展请求线帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ControlRequest {
    pub(crate) v: u32,
    pub(crate) id: String,
    #[serde(flatten)]
    pub(crate) command: ControlCommand,
}

impl ControlRequest {
    pub(crate) fn new(id: impl Into<String>, command: ControlCommand) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: id.into(),
            command,
        }
    }
}

/// 扩展 → 服务端响应线帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ControlResponse {
    pub(crate) id: String,
    pub(crate) ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<ControlError>,
}

impl ControlResponse {
    pub(crate) fn into_result(self) -> Result<serde_json::Value, ControlError> {
        if self.ok {
            Ok(self.result.unwrap_or(serde_json::Value::Null))
        } else {
            Err(self.error.unwrap_or_else(|| ControlError::Execution {
                message: "扩展返回未知错误".to_string(),
            }))
        }
    }
}
