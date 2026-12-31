//! `McpConfig` 与 `McpService`：MCP 核心请求路由、资源服务与凭据隔离出口。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use whorl_launcher::Manager;
use whorl_model::Window;
use whorl_pool::{CrawlerPool, PooledSession};
use whorl_store::Store;

use crate::protocol::{
    JsonRpcError, JsonRpcRequest, JsonRpcResponse, ResourceContent, ResourceDef,
    negotiate_protocol_version,
};
use crate::redact::{collect_store_secrets, redact_json_with_secrets, redact_text_with_secrets};

const GUIDE_RESOURCE_URI: &str = "whorl://guide/agent";
const AGENT_GUIDE_MD: &str = "\
# Whorl Agent Guide

## Zero-CDP Control Plane
- Sessions opened via `browser_open` enable the on-demand MV3 control extension over loopback WebSocket.
- No `--remote-debugging-port` or `--enable-automation` flag is exposed to target sites.

## Snapshot Ref Interaction Loop
1. Call `browser_open` (set `ephemeral: true` or pass an existing `windowId`) to obtain a `leaseId`.
2. Call `browser_navigate` and `browser_wait` (`load` / `selector` / `text` / `urlContains` / `ref`).
3. Call `browser_snapshot` to read the compact Markdown + `e1..eN` ref map.
4. Interact using `browser_click`, `browser_type` (with optional `submit: true`), `browser_press_key`, `browser_hover`, `browser_scroll`, and `browser_mouse_move`.
5. Call `browser_close` when finished so ephemeral profiles and pool permits are released.

## Human-like Trusted Input (isTrusted === true)
- When a session has a browser-level control pipe (`pipe_cdp`), `browser_click`, `browser_type`, `browser_press_key`, `browser_hover`, and `browser_scroll` dispatch real browser input via `Input.dispatchMouseEvent` / `Input.dispatchKeyEvent` / `Input.insertText` over the CDP pipe.
- Events produced through this path arrive with `Event.isTrusted === true` and human-like Bezier cursor trajectories, dwell times, and scroll envelopes; tool responses report `trusted: true`.
- The `HumanInput` path never sends `Runtime.enable`, `Debugger.enable`, or `Page.enable` (zero domain-enable side effects, and `--remote-debugging-port` is not required).
- `browser_mouse_move` (`x`, `y` in CSS pixels) moves the cursor smoothly to coordinates and also requires a `pipe_cdp` session.
- Sessions without `pipe_cdp` fall back to the humanized MV3 control extension (`ext_ctl`) where available and report `trusted: false`.

## Network Packet Capture (network_capture / network_requests)
- Call `network_capture` with `action: 'start'` and a running session's `leaseId` or `windowId` to start capturing HTTP/HTTPS/WebSocket network metadata via the CDP `Network` domain (read-only events, no `Fetch` interception, works on both `pipe_cdp` and `debug_cdp` sessions).
- Optional filters: `urlPattern` (substring or `*`/`?` wildcard), `method`, `resourceType` (e.g. `XHR`, `Fetch`), `statusMin`/`statusMax`, `includeBodies` (auto-fetch response bodies on load finish), `maxEntries`, `maxBodyBytes`, `tabId` (capture only one specific CDP targetId).
- Query captured traffic with `network_requests`: `action: 'list'` (summary list, newest first, with `limit`/`offset` pagination), `action: 'get'` (`networkId` like `req_1` or CDP `requestId` for full headers/body), `action: 'getBody'` (fetch response body on demand even when `includeBodies` was false), `action: 'har'` (HAR 1.2 export), `action: 'clear'`.
- Stop or clear capture via `network_capture` (`stop` / `clear` actions). Credentials (Authorization/Cookie headers, URL userinfo/query secrets, passwords in JSON/form bodies) are automatically redacted.

## Human-in-the-Loop (HITL) Handover
- When encountering CAPTCHA or manual login, call `browser_handover_human` to reopen the exact same profile and tabs in a foreground headful window.
- For a local handover that should leave the current desktop app in focus, set `noActivate: true` to open the browser minimized.
- Once the human completes verification, call `browser_handover_resume` to seamlessly switch back to headless mode and continue automation.
- If a proxy triggers anti-bot challenges, call `proxy_rotate` to cool down the current proxy and acquire a clean replacement.
";

/// `whorl-mcp` 运行配置。
#[derive(Debug, Clone)]
pub struct McpConfig {
    /// Whorl 数据目录（`main-store.json` / `main-store.key` 所在目录）。
    pub home: PathBuf,
    /// HTTP Streamable 监听地址（例如 `127.0.0.1:52801`）；仅 `serve_streamable_http` 使用。
    pub http_addr: String,
    /// HTTP Streamable Bearer 鉴权 token（`serve_streamable_http` 要求非空；CLI 默认回退到存储 API Key）。
    pub token: Option<String>,
    /// 允许跨域来源（默认空 = 仅允许与当前服务端 `Host` 精确同源的 `Origin`）。
    pub allowed_origins: Vec<String>,
    /// `ServerInfo` 里报告的版本号。
    pub server_version: String,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            home: PathBuf::from("."),
            http_addr: "127.0.0.1:0".to_string(),
            token: None,
            allowed_origins: Vec::new(),
            server_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// 活跃租约登记项：同时保存创建时的完整 `Window` 快照，确保匿名临时会话 HITL 接管时不丢失指纹配置。
pub(crate) struct ActiveLeaseEntry {
    pub(crate) window: Window,
    pub(crate) pooled: PooledSession,
    pub(crate) human_input: Option<Arc<whorl_cdp::HumanInput>>,
}

/// 从会话的浏览器级管道 CDP 构造 `HumanInput`（无 pipe_cdp 时返回 None）。
pub(crate) fn build_human_input(
    session: &whorl_launcher::Session,
) -> Option<Arc<whorl_cdp::HumanInput>> {
    session.pipe_cdp().map(|pc| {
        Arc::new(whorl_cdp::HumanInput::new(
            pc,
            whorl_cdp::HumanInputConfig::default(),
        ))
    })
}

/// 进程内托管 `Store` + `Manager` + `CrawlerPool` 的 MCP 服务实例。
pub struct McpService {
    pub(crate) config: McpConfig,
    pub(crate) store: Store,
    pub(crate) store_auth: bool,
    pub(crate) manager: Arc<Manager>,
    pub(crate) pool: Arc<CrawlerPool>,
    pub(crate) leases: Arc<Mutex<HashMap<String, ActiveLeaseEntry>>>,
    pub(crate) captures: Arc<crate::capture::NetworkCaptureManager>,
    /// 抓包直接绑定的外部 CDP 会话（window_id -> Client），供 `attach_cdp` / 测试注入使用；
    /// 不改变 `Manager` 会话表的所有权语义。
    pub(crate) external_cdp: Arc<Mutex<HashMap<String, whorl_cdp::Client>>>,
    pub(crate) external_pipes: Arc<Mutex<HashMap<String, whorl_cdp::PipeCdp>>>,
}

impl std::fmt::Debug for McpService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpService")
            .field("home", &self.config.home)
            .field("http_addr", &self.config.http_addr)
            .finish_non_exhaustive()
    }
}

impl McpService {
    /// 创建 `McpService`（复用调用方传入的 `Store`、`Manager` 与 `CrawlerPool`）。
    #[must_use]
    pub fn new(
        config: McpConfig,
        store: Store,
        manager: Arc<Manager>,
        pool: Arc<CrawlerPool>,
    ) -> Arc<Self> {
        Self::build(config, store, manager, pool, false)
    }

    /// 使用当前存储 API Key 鉴权，重置密钥后无需重启 HTTP 服务。
    #[must_use]
    pub fn new_with_store_auth(
        mut config: McpConfig,
        store: Store,
        manager: Arc<Manager>,
        pool: Arc<CrawlerPool>,
    ) -> Arc<Self> {
        config.token = None;
        Self::build(config, store, manager, pool, true)
    }

    fn build(
        config: McpConfig,
        store: Store,
        manager: Arc<Manager>,
        pool: Arc<CrawlerPool>,
        store_auth: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            store_auth,
            config,
            store,
            manager,
            pool,
            leases: Arc::new(Mutex::new(HashMap::new())),
            captures: Arc::new(crate::capture::NetworkCaptureManager::new()),
            external_cdp: Arc::new(Mutex::new(HashMap::new())),
            external_pipes: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub(crate) fn lock_leases(&self) -> MutexGuard<'_, HashMap<String, ActiveLeaseEntry>> {
        self.leases.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 为已建立的零端口 `PipeCdp` 连接绑定 `windowId`（供外部托管的 `--remote-debugging-pipe` 实例使用）。
    pub fn attach_external_pipe_cdp(
        &self,
        window_id: &str,
        pipe: whorl_cdp::PipeCdp,
    ) -> Result<(), String> {
        let wid = window_id.trim();
        if wid.is_empty() {
            return Err("windowId 不能为空".to_string());
        }
        if pipe.is_closed() {
            return Err("pipe CDP 连接已关闭".to_string());
        }
        // 转成本模块统一的 transport：存入专用映射时以 Pipe 保存。
        self.external_pipes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(wid.to_string(), pipe);
        Ok(())
    }

    /// 为一个已存在的 CDP WebSocket 端点绑定 `windowId`（不启动新浏览器、不写 `Manager` 会话表），
    /// 供外部进程启动但开放了 `--remote-debugging-port` 的窗口做网络抓包使用。
    /// 传入的 `ws_url` 必须指向本机回环（`ws://127.0.0.1:<port>/...` 或 `ws://localhost:<port>/...`）。
    pub async fn attach_external_cdp(&self, window_id: &str, ws_url: &str) -> Result<(), String> {
        let wid = window_id.trim();
        if wid.is_empty() {
            return Err("windowId 不能为空".to_string());
        }
        let lower = ws_url.trim().to_ascii_lowercase();
        let rest = lower
            .strip_prefix("ws://")
            .ok_or_else(|| "ws_url 仅支持 ws://127.0.0.1:<port>/... 本机回环地址".to_string())?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.split(':').next().unwrap_or("");
        if host != "127.0.0.1" && host != "localhost" && host != "[::1]" {
            return Err("ws_url 主机必须是本机回环地址（127.0.0.1 / localhost / ::1）".to_string());
        }
        let client = whorl_cdp::Client::connect(ws_url.trim())
            .await
            .map_err(|e| format!("连接外部 CDP 失败: {e}"))?;
        self.external_cdp
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(wid.to_string(), client);
        Ok(())
    }

    pub(crate) fn collect_secrets(&self) -> Vec<String> {
        collect_store_secrets(&self.store, self.config.token.as_deref())
    }

    /// 处理单行 JSON-RPC 消息；通知（无 `id`）返回 `None`，其余返回单行 JSON 响应字符串。
    ///
    /// 所有返回值与错误消息在返回前经统一 `redact` 过滤。
    pub async fn handle_json_line(&self, line: &str) -> Option<String> {
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => {
                return serde_json::to_string(&JsonRpcResponse::err(
                    Some(Value::Null),
                    JsonRpcError::parse_error(),
                ))
                .ok();
            }
        };
        let resp = self.handle_value(value).await?;
        serde_json::to_string(&resp).ok()
    }

    /// 处理已解析的 JSON-RPC 单条或批量数组消息（供 stdio 与 Streamable HTTP 共用）。
    pub(crate) async fn handle_value(&self, value: Value) -> Option<Value> {
        match value {
            Value::Array(items) => {
                if items.is_empty() {
                    return serde_json::to_value(JsonRpcResponse::err(
                        Some(Value::Null),
                        JsonRpcError::invalid_request("Empty JSON-RPC batch"),
                    ))
                    .ok();
                }
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    if let Some(resp) = self.handle_single_value(item).await {
                        out.push(resp);
                    }
                }
                if out.is_empty() {
                    None
                } else {
                    Some(Value::Array(out))
                }
            }
            single => self.handle_single_value(single).await,
        }
    }

    async fn handle_single_value(&self, value: Value) -> Option<Value> {
        let req: JsonRpcRequest = match serde_json::from_value(value) {
            Ok(r) => r,
            Err(_) => {
                return serde_json::to_value(JsonRpcResponse::err(
                    Some(Value::Null),
                    JsonRpcError::invalid_request("Invalid JSON-RPC request object"),
                ))
                .ok();
            }
        };
        let resp = self.dispatch(&req).await?;
        serde_json::to_value(resp).ok()
    }

    async fn dispatch(&self, req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
        if req.jsonrpc != "2.0" {
            if req.is_notification() {
                return None;
            }
            return Some(JsonRpcResponse::err(
                req.id.clone(),
                JsonRpcError::invalid_request("Unsupported jsonrpc version"),
            ));
        }
        if req.is_notification() {
            return None;
        }

        let mut secrets = self.collect_secrets();
        let result = match req.method.as_str() {
            "initialize" => Ok(self.handle_initialize(&req.params)),
            "ping" => Ok(json!({})),
            "tools/list" => {
                let mut tools = crate::tools::tool_definitions();
                for def in crate::profile_tools::tool_definitions() {
                    if let Ok(t) = serde_json::from_value::<crate::protocol::ToolDef>(def) {
                        tools.push(t);
                    }
                }
                tools.extend(crate::capture::capture_tool_definitions());
                let mut tools_json: Vec<Value> = tools
                    .into_iter()
                    .filter_map(|t| serde_json::to_value(t).ok())
                    .collect();
                // 模板与相似度工具直接保留完整 JSON（含 annotations.readOnlyHint）。
                tools_json.extend(crate::templates_tools::tool_definitions());
                // 工具定义为静态元数据，password 等字段的值是 JSON Schema。
                return Some(JsonRpcResponse::ok(
                    req.id.clone(),
                    json!({ "tools": tools_json }),
                ));
            }
            "tools/call" => {
                // 新建代理时密码尚未入库，同一次响应及错误也需保护。
                if let Some(args) = req.params.get("arguments") {
                    for path in ["/password", "/proxy/password", "/patch/proxy/password"] {
                        if let Some(password) = args.pointer(path).and_then(Value::as_str)
                            && password.len() >= 3
                        {
                            let pos = secrets.partition_point(|s| s.len() > password.len());
                            secrets.insert(pos, password.to_owned());
                        }
                    }
                }
                self.handle_tools_call(&req.params, &secrets).await
            }
            "resources/list" => Ok(json!({ "resources": resource_definitions() })),
            "resources/read" => self.handle_resources_read(&req.params),
            other => Err(JsonRpcError::method_not_found(other)),
        };

        Some(match result {
            Ok(mut v) => {
                redact_json_with_secrets(&mut v, &secrets);
                JsonRpcResponse::ok(req.id.clone(), v)
            }
            Err(mut e) => {
                e.message = redact_text_with_secrets(&e.message, &secrets);
                if let Some(ref mut d) = e.data {
                    redact_json_with_secrets(d, &secrets);
                }
                JsonRpcResponse::err(req.id.clone(), e)
            }
        })
    }

    fn handle_initialize(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let negotiated = negotiate_protocol_version(requested);
        json!({
            "protocolVersion": negotiated,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false },
            },
            "serverInfo": {
                "name": "whorl-mcp",
                "version": self.config.server_version,
            },
        })
    }

    async fn handle_tools_call(
        &self,
        params: &Value,
        secrets: &[String],
    ) -> Result<Value, JsonRpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| JsonRpcError::invalid_params("missing required param: name"))?;
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if crate::profile_tools::is_profile_tool(name) {
            return Ok(crate::profile_tools::execute(self, name, &args, secrets).await);
        }
        if crate::templates_tools::is_template_tool(name) {
            return Ok(crate::templates_tools::execute(self, name, &args, secrets).await);
        }
        if crate::capture::is_capture_tool(name) {
            let call_res = crate::capture::call_capture_tool(self, name, &args, secrets).await?;
            return serde_json::to_value(call_res)
                .map_err(|e| JsonRpcError::internal_error(e.to_string()));
        }
        let call_res = crate::tools::call_tool(self, name, &args, secrets).await?;
        serde_json::to_value(call_res).map_err(|e| JsonRpcError::internal_error(e.to_string()))
    }

    fn handle_resources_read(&self, params: &Value) -> Result<Value, JsonRpcError> {
        let uri = params
            .get("uri")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| JsonRpcError::invalid_params("missing required param: uri"))?;
        if let Some((mime_type, text)) = crate::profile_tools::read_resource(self, uri) {
            return Ok(json!({
                "contents": [{ "uri": uri, "mimeType": mime_type, "text": text }]
            }));
        }
        handle_resources_read(params)
    }
}

fn resource_definitions() -> Vec<ResourceDef> {
    let mut out = vec![ResourceDef {
        uri: GUIDE_RESOURCE_URI.to_string(),
        name: "Whorl Agent Guide".to_string(),
        description: "Zero-CDP control plane, snapshot ref loop, and HITL handover workflow."
            .to_string(),
        mime_type: "text/markdown".to_string(),
    }];
    out.extend(crate::profile_tools::resource_definitions());
    out
}

fn handle_resources_read(params: &Value) -> Result<Value, JsonRpcError> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| JsonRpcError::invalid_params("missing required param: uri"))?;
    if uri != GUIDE_RESOURCE_URI {
        return Err(JsonRpcError::invalid_params(format!(
            "unknown resource uri: {uri}"
        )));
    }
    let content = ResourceContent {
        uri: GUIDE_RESOURCE_URI.to_string(),
        mime_type: "text/markdown".to_string(),
        text: AGENT_GUIDE_MD.to_string(),
    };
    Ok(json!({ "contents": [content] }))
}
