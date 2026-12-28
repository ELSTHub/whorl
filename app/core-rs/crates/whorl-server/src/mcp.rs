//! 内嵌 MCP（Model Context Protocol）端点：`POST /mcp` 与 `DELETE /mcp`。
//!
//! 本地 AI Agent 只需连接本机 `whorl serve`（或桌面可选回环监听）的 `/mcp` 即可使用 MCP
//! 协议操作浏览器，无需再单独启动 `whorl mcp` 进程。内嵌端点复用进程内 `App` 的 Store、
//! Launcher 运行时与按需初始化的 [`whorl_pool::CrawlerPool`]，协议层直接使用
//! [`whorl_mcp::StreamableHttpEndpoint`]（Streamable HTTP，会话表见 `Mcp-Session-Id`）。
//!
//! 鉴权沿用主 API 的中间件顺序：Host 回环校验 → CORS → Bearer api-key（`auth_mw`），
//! 客户端使用与 `/windows` 等接口相同的 `Authorization: Bearer <api-key>`。CORS 的精确 Origin
//! 白名单与回环同源判定由主路由统一处理；跨源写请求没有合法 Origin 时直接被 `cors_mw` 拒绝。

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::app::{App, SharedApp};
use whorl_mcp::{McpConfig, McpService, StreamableHttpEndpoint};

/// 惰性装配内嵌 MCP 端点（每个 `App` 只初始化一次：持有独立的会话表与爬虫池）。
///
/// `McpService` 复用 `App` 当前的 `Store` 与 `LauncherRuntime` 的 [`whorl_launcher::Manager`]，
/// 因此通过 `/mcp` 的 `create_window` / `update_window` / `browser_open` 等工具看到的窗口、
/// 代理与会话和 HTTP API / 桌面端完全一致。
pub(crate) fn build_endpoint(app: &App) -> Result<StreamableHttpEndpoint, String> {
    let manager: Arc<whorl_launcher::Manager> =
        app.runtime().manager().map(Arc::new).unwrap_or_else(|| {
            Arc::new(whorl_launcher::Manager::new(
                app.store.home(),
                app.kernel_path
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default()
                    .as_str(),
            ))
        });
    let pool = whorl_pool::CrawlerPool::new(
        Arc::clone(&manager),
        app.store.clone(),
        whorl_pool::PoolConfig::default(),
    )
    .map_err(|e| format!("初始化内嵌 MCP 会话池失败: {e}"))?;
    pool.start_background();
    let config = McpConfig {
        home: app.store.home().to_path_buf(),
        http_addr: String::new(),
        token: Some(app.current_key()),
        allowed_origins: app.allowed_origins.iter().cloned().collect(),
        server_version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let service = McpService::new(config, app.store.clone(), manager, Arc::clone(&pool));
    Ok(StreamableHttpEndpoint::new(service))
}

/// `POST /mcp`：JSON-RPC 2.0 over Streamable HTTP。
///
/// `initialize` 成功返回 `Mcp-Session-Id` 响应头与会话 JSON；`notifications/*` 与响应类消息
/// 返回 `202 Accepted` 空体；`Mcp-Session-Id` 未知返回 `404`。
pub async fn mcp_post(State(app): State<SharedApp>, headers: HeaderMap, body: Bytes) -> Response {
    let endpoint = match app.mcp_endpoint() {
        Ok(ep) => ep,
        Err(e) => return mcp_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let (status, extra_headers, body) = endpoint.handle_post(headers, &body).await;
    let mut response = Response::new(axum::body::Body::from(body.unwrap_or_default()));
    *response.status_mut() = status;
    apply_content_type(&mut response, status);
    for (name, value) in extra_headers.iter() {
        response.headers_mut().insert(name.clone(), value.clone());
    }
    response
}

/// `DELETE /mcp`：按 `Mcp-Session-Id` 结束会话，成功 `204 No Content`。
pub async fn mcp_delete(State(app): State<SharedApp>, headers: HeaderMap) -> Response {
    let endpoint = match app.mcp_endpoint() {
        Ok(ep) => ep,
        Err(e) => return mcp_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let (status, extra_headers, body) = endpoint.handle_delete(headers).await;
    if status == StatusCode::NOT_FOUND {
        // 与主 API 其它端点一致的 404 错误信封（`{"error":{"code":"not_found","message":...}}`）。
        let message = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
            .unwrap_or_else(|| "session not found".to_string());
        return crate::error::AppError::not_found(message).into_response();
    }
    let mut response = Response::new(axum::body::Body::from(body));
    *response.status_mut() = status;
    apply_content_type(&mut response, status);
    for (name, value) in extra_headers.iter() {
        response.headers_mut().insert(name.clone(), value.clone());
    }
    response
}

fn apply_content_type(response: &mut Response, status: StatusCode) {
    if status == StatusCode::NO_CONTENT {
        return;
    }
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
}

fn mcp_error(status: StatusCode, message: &str) -> Response {
    let body = serde_json::json!({ "error": message }).to_string();
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}
