//! 双传输层：`serve_stdio`（纯 stdout JSON-RPC，日志走 stderr）与
//! `serve_streamable_http`（独立 `axum 0.8` 端口，带回环保护、Bearer 鉴权与 `Mcp-Session-Id` 管理）。

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::bail;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::protocol::{JsonRpcError, JsonRpcResponse};
use crate::service::McpService;

const HEADER_MCP_SESSION_ID: &str = "mcp-session-id";

#[derive(Clone)]
struct HttpState {
    service: Arc<McpService>,
    sessions: Arc<Mutex<HashSet<String>>>,
    loopback_only: bool,
}

/// 401/403/404 等 HTTP 层的简单 JSON 错误响应。
fn json_error_response(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/json"),
        )],
        json!({ "error": message }).to_string(),
    )
        .into_response()
}

/// 可嵌入其他 Axum 服务的 Streamable HTTP 端点（不创建独立端口、不校验 Bearer/Origin）。
///
/// 会话表（`Mcp-Session-Id`）与 [`serve_streamable_http`] 共享同一套实现；鉴权与 Origin 校验
/// 由宿主负责（如 `whorl-server` 的 `/mcp` 路由：统一 Bearer api-key + 回环 Host + CORS 白名单）。
#[derive(Clone)]
pub struct StreamableHttpEndpoint {
    state: HttpState,
}

impl StreamableHttpEndpoint {
    /// 绑定到一个 [`McpService`]（会话表初始为空）。
    #[must_use]
    pub fn new(service: Arc<McpService>) -> Self {
        Self {
            state: HttpState {
                service,
                sessions: Arc::new(Mutex::new(HashSet::new())),
                loopback_only: false,
            },
        }
    }

    /// 处理一次 `POST /mcp`（JSON-RPC 2.0）。
    ///
    /// 返回 `(HTTP 状态码, 额外响应头, JSON 响应体)`：通知/响应类消息返回 `202 Accepted` 且体为空；
    /// `initialize` 成功时额外头包含 `Mcp-Session-Id`。
    pub async fn handle_post(
        &self,
        headers: HeaderMap,
        body: &[u8],
    ) -> (StatusCode, HeaderMap, Option<String>) {
        let state = &self.state;
        let payload: Value = match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(_) => {
                let err_body = serde_json::to_string(&JsonRpcResponse::err(
                    Some(Value::Null),
                    JsonRpcError::parse_error(),
                ))
                .unwrap_or_else(|_| "{}".to_string());
                return (StatusCode::BAD_REQUEST, HeaderMap::new(), Some(err_body));
            }
        };
        if let Some(sid) = extract_session_id(&headers) {
            let known = state
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(&sid);
            if !known {
                return (
                    StatusCode::NOT_FOUND,
                    HeaderMap::new(),
                    Some(json!({ "error": "session not found" }).to_string()),
                );
            }
        }
        let is_init = is_initialize_payload(&payload);
        let Some(resp_value) = state.service.handle_value(payload).await else {
            return (StatusCode::ACCEPTED, HeaderMap::new(), None);
        };
        let mut resp_headers = HeaderMap::new();
        if is_init && resp_value.get("result").is_some() && resp_value.get("error").is_none() {
            let sid = new_session_id();
            state
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(sid.clone());
            if let Ok(hv) = HeaderValue::from_str(&sid) {
                resp_headers.insert(HeaderName::from_static(HEADER_MCP_SESSION_ID), hv);
            }
        }
        let resp_text = serde_json::to_string(&resp_value).unwrap_or_else(|_| "{}".to_string());
        (StatusCode::OK, resp_headers, Some(resp_text))
    }

    /// 处理一次 `DELETE /mcp`（按 `Mcp-Session-Id` 结束会话）。
    ///
    /// 返回 `(HTTP 状态码, 额外响应头, 响应体)`；成功删除为 `204 No Content`。
    pub async fn handle_delete(&self, headers: HeaderMap) -> (StatusCode, HeaderMap, String) {
        let state = &self.state;
        let Some(sid) = extract_session_id(&headers) else {
            return (
                StatusCode::NOT_FOUND,
                HeaderMap::new(),
                json!({ "error": "missing Mcp-Session-Id" }).to_string(),
            );
        };
        let removed = state
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&sid);
        if removed {
            (StatusCode::NO_CONTENT, HeaderMap::new(), String::new())
        } else {
            (
                StatusCode::NOT_FOUND,
                HeaderMap::new(),
                json!({ "error": "session not found" }).to_string(),
            )
        }
    }
}

/// 在 `stdin`/`stdout` 上跑 MCP `stdio` 传输：stdout 只写 JSON-RPC 响应（每行一条），日志一律写 `stderr`。
///
/// # Errors
/// stdin 读取或 stdout 写入失败时返回错误。
pub async fn serve_stdio(service: Arc<McpService>) -> anyhow::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<std::io::Result<String>>(16);
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let reader = std::io::BufReader::new(stdin.lock());
        for line in reader.lines() {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    while let Some(line_res) = rx.recv().await {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = service.handle_json_line(trimmed).await {
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                let stdout = std::io::stdout();
                let mut out = stdout.lock();
                out.write_all(resp.as_bytes())?;
                out.write_all(b"\n")?;
                out.flush()
            })
            .await??;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn serve_stdio_io<R, W>(
    service: Arc<McpService>,
    reader: R,
    mut writer: W,
) -> anyhow::Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut lines = reader.lines();
    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = service.handle_json_line(trimmed).await {
            writer.write_all(resp.as_bytes()).await?;
            writer.write_all(b"\n").await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

/// 在独立监听地址上启动 MCP Streamable HTTP 传输（`GET /health`、`POST /mcp`、`DELETE /mcp`）。
///
/// 所有监听地址均要求非空自定义令牌或显式启用存储 API Key。
///
/// # Errors
/// 监听地址不满足安全策略、TCP 绑定失败或服务运行异常时返回错误。
pub async fn serve_streamable_http(service: Arc<McpService>, listen: &str) -> anyhow::Result<()> {
    let has_token = if service.store_auth {
        let store = service.store.clone();
        !tokio::task::spawn_blocking(move || {
            store.ensure_api_key()?;
            store.auth_api_key()
        })
        .await??
        .trim()
        .is_empty()
    } else {
        service
            .config
            .token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
    };
    if !has_token {
        if !is_loopback_listen_addr(listen) {
            bail!("refusing to bind non-loopback address {listen} without a non-empty auth token");
        }
        bail!("refusing to bind {listen} without a non-empty auth token");
    }
    let listener = TcpListener::bind(listen).await?;
    serve_streamable_http_on_listener(service, listener).await
}

/// 构建 Streamable HTTP 的 `axum::Router`（供生产入口与离线测试共用）。
#[allow(dead_code)]
pub(crate) fn build_http_router(service: Arc<McpService>) -> Router {
    let loopback_only = service.config.http_addr.trim().is_empty()
        || is_loopback_listen_addr(&service.config.http_addr);
    build_http_router_with_host_guard(service, loopback_only)
}

fn build_http_router_with_host_guard(service: Arc<McpService>, loopback_only: bool) -> Router {
    let state = HttpState {
        service,
        sessions: Arc::new(Mutex::new(HashSet::new())),
        loopback_only,
    };
    Router::new()
        .route("/health", get(handle_health))
        .route("/mcp", post(handle_mcp_post).delete(handle_mcp_delete))
        .layer(middleware::from_fn_with_state(state.clone(), host_mw))
        .with_state(state)
}

/// 在已绑定的 `TcpListener` 上提供 Streamable HTTP 服务（测试可绑 `127.0.0.1:0`）。
pub(crate) async fn serve_streamable_http_on_listener(
    service: Arc<McpService>,
    listener: TcpListener,
) -> anyhow::Result<()> {
    let loopback_only = listener.local_addr().is_ok_and(|a| a.ip().is_loopback());
    let app = build_http_router_with_host_guard(service, loopback_only);
    axum::serve(listener, app).await?;
    Ok(())
}

/// 防 DNS Rebinding：回环监听时若携带 `Host` 头，必须指向本机回环地址。
async fn host_mw(State(state): State<HttpState>, req: Request, next: Next) -> Response {
    if state.loopback_only {
        let mut hosts = req.headers().get_all(header::HOST).iter();
        if let Some(first) = hosts.next()
            && (hosts.next().is_some() || !first.to_str().ok().is_some_and(is_loopback_host))
        {
            return json_error_response(StatusCode::FORBIDDEN, "forbidden host");
        }
    }
    next.run(req).await
}

async fn handle_health() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/json"),
        )],
        json!({ "ok": true, "server": "whorl-mcp" }).to_string(),
    )
}

async fn handle_mcp_post(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !check_bearer_auth(&state.service, &headers).await {
        return json_error_response(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    if !check_origin(&state, &headers) {
        return json_error_response(StatusCode::FORBIDDEN, "forbidden origin");
    }
    if !is_json_content_type(&headers) {
        return json_error_response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported media type: expected application/json",
        );
    }
    let endpoint = StreamableHttpEndpoint { state };
    let (status, headers, body) = endpoint.handle_post(headers, &body).await;
    let mut response = Response::new(axum::body::Body::from(body.unwrap_or_default()));
    *response.status_mut() = status;
    for (k, v) in headers.iter() {
        response.headers_mut().insert(k.clone(), v.clone());
    }
    response.headers_mut().insert(
        HeaderName::from_static("content-type"),
        HeaderValue::from_static("application/json"),
    );
    response
}

async fn handle_mcp_delete(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    if !check_bearer_auth(&state.service, &headers).await {
        return json_error_response(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    if !check_origin(&state, &headers) {
        return json_error_response(StatusCode::FORBIDDEN, "forbidden origin");
    }
    let endpoint = StreamableHttpEndpoint { state };
    let (status, headers, body) = endpoint.handle_delete(headers).await;
    let mut response = Response::new(axum::body::Body::from(body));
    *response.status_mut() = status;
    for (k, v) in headers.iter() {
        response.headers_mut().insert(k.clone(), v.clone());
    }
    response.headers_mut().insert(
        HeaderName::from_static("content-type"),
        HeaderValue::from_static("application/json"),
    );
    response
}

fn extract_session_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get(HEADER_MCP_SESSION_ID)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn is_initialize_payload(v: &Value) -> bool {
    v.as_object().is_some_and(|obj| {
        obj.get("method").and_then(Value::as_str) == Some("initialize") && obj.get("id").is_some()
    })
}

fn new_session_id() -> String {
    if let Ok(k) = whorl_model::ids::random_api_key() {
        let suffix = k.strip_prefix("whorl_").unwrap_or(&k);
        return format!("mcp_{suffix}");
    }
    let r = whorl_model::short_rand().unwrap_or_else(|_| "000000".to_string());
    format!("mcp_{}_{r}", whorl_model::now_millis())
}

async fn check_bearer_auth(service: &McpService, headers: &HeaderMap) -> bool {
    let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(provided) = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
    else {
        return false;
    };
    let live_key;
    let expected = if service.store_auth {
        let store = service.store.clone();
        let Ok(Ok(key)) = tokio::task::spawn_blocking(move || store.auth_api_key()).await else {
            return false;
        };
        live_key = key;
        live_key.trim()
    } else {
        service.config.token.as_deref().unwrap_or_default().trim()
    };
    !expected.is_empty() && constant_time_eq(provided.trim().as_bytes(), expected.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 判断 `Host` 头（可带端口）是否指向本机回环（`localhost` / `127.0.0.1` / `[::1]`）。
fn is_loopback_host(host: &str) -> bool {
    let h = host.trim();
    if h.is_empty() {
        return false;
    }
    let valid_port = |p: &str| p.parse::<u16>().is_ok();
    if let Some(rest) = h.strip_prefix('[') {
        let Some(port) = rest.strip_prefix("::1]") else {
            return false;
        };
        return if port.is_empty() {
            true
        } else {
            port.strip_prefix(':').is_some_and(valid_port)
        };
    }
    if let Some((name, port)) = h.rsplit_once(':') {
        (name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1") && valid_port(port)
    } else {
        h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1"
    }
}

/// 校验 `Origin` 头：无 `Origin` 时放行（非浏览器客户端）；携带 `Origin` 时必须命中
/// 显式 `allowed_origins` 或与当前请求 `Host` 精确同源（`http://{host}` / `https://{host}`）。
fn check_origin(state: &HttpState, headers: &HeaderMap) -> bool {
    let Some(origin_val) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Some(origin) = origin_val
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    if state
        .service
        .config
        .allowed_origins
        .iter()
        .any(|allowed| allowed == "*" || allowed.eq_ignore_ascii_case(origin))
    {
        return true;
    }
    headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .is_some_and(|host| {
            (!state.loopback_only || is_loopback_host(host))
                && (origin.eq_ignore_ascii_case(&format!("http://{host}"))
                    || origin.eq_ignore_ascii_case(&format!("https://{host}")))
        })
}

/// 校验 `POST /mcp` 的 `Content-Type` 为 `application/json`（允许携带 `charset=...` 等参数）。
fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let mut parts = raw.split(';');
    let Some(essence) = parts.next() else {
        return false;
    };
    if !essence.trim().eq_ignore_ascii_case("application/json") {
        return false;
    }
    for param in parts {
        let trimmed = param.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((name, value)) = trimmed.split_once('=') else {
            return false;
        };
        if name.trim().is_empty() || value.trim().is_empty() {
            return false;
        }
    }
    true
}

fn is_loopback_listen_addr(listen: &str) -> bool {
    if let Ok(addr) = listen.parse::<SocketAddr>() {
        return addr.ip().is_loopback();
    }
    let lower = listen.trim().to_ascii_lowercase();
    if let Some(port) = lower.strip_prefix("localhost:") {
        return !port.is_empty()
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::McpConfig;
    use whorl_launcher::Manager;
    use whorl_pool::{CrawlerPool, PoolConfig};
    use whorl_store::Store;

    #[test]
    fn loopback_and_constant_time_checks() {
        assert!(is_loopback_listen_addr("127.0.0.1:0"));
        assert!(is_loopback_listen_addr("[::1]:52801"));
        assert!(is_loopback_listen_addr("localhost:52801"));
        assert!(!is_loopback_listen_addr("0.0.0.0:52801"));
        assert!(!is_loopback_listen_addr("localhost:80@evil.com"));

        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.0.0.1:52801"));
        assert!(is_loopback_host("localhost:3000"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("[::1]"));
        assert!(is_loopback_host("[::1]:8080"));
        assert!(!is_loopback_host(""));
        assert!(!is_loopback_host("untrusted.example"));
        assert!(!is_loopback_host("127.0.0.1:80@evil.com"));
        assert!(!is_loopback_host("[::1].evil.com"));
        assert!(!is_loopback_host("localhost:99999"));
        assert!(!is_loopback_host("127.0.0.1/path"));

        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secrex"));
        assert!(!constant_time_eq(b"secret", b"short"));
    }

    #[tokio::test]
    async fn store_bearer_tracks_rotation_by_an_independent_writer() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap();
        let old = store.ensure_api_key().unwrap();
        let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
        let pool =
            CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).unwrap();
        let svc = McpService::new_with_store_auth(McpConfig::default(), store, mgr, pool);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {old}").parse().unwrap(),
        );
        assert!(check_bearer_auth(&svc, &headers).await);
        let writer = Store::open(tmp.path()).unwrap();
        let new_key = writer.reset_api_key().unwrap();
        assert!(!check_bearer_auth(&svc, &headers).await);
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {new_key}").parse().unwrap(),
        );
        assert!(check_bearer_auth(&svc, &headers).await);
        std::fs::write(tmp.path().join("main-store.json"), b"broken").unwrap();
        assert!(!check_bearer_auth(&svc, &headers).await);
    }

    #[tokio::test]
    async fn bearer_auth_fails_closed_when_token_unset() {
        let tmp = tempfile::tempdir().expect("tmp");
        let store = Store::open(tmp.path()).expect("store");
        let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
        let pool =
            CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
        let svc = McpService::new(McpConfig::default(), store, mgr, pool);

        let headers = HeaderMap::new();
        assert!(!check_bearer_auth(&svc, &headers).await);
    }

    #[test]
    fn content_type_and_origin_guards_enforce_strict_rules() {
        let mut h = HeaderMap::new();
        assert!(!is_json_content_type(&h));

        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert!(!is_json_content_type(&h));

        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        assert!(is_json_content_type(&h));

        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("Application/JSON; charset=utf-8"),
        );
        assert!(is_json_content_type(&h));

        let tmp = tempfile::tempdir().expect("tmp");
        let store = Store::open(tmp.path()).expect("store");
        let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
        let pool =
            CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
        let cfg = McpConfig {
            token: Some("tok".to_string()),
            allowed_origins: vec!["https://allowed.example".to_string()],
            ..McpConfig::default()
        };
        let state = HttpState {
            service: McpService::new(cfg, store, mgr, pool),
            sessions: Arc::new(Mutex::new(HashSet::new())),
            loopback_only: true,
        };

        // Absent Origin is allowed (non-browser client).
        let mut origin_headers = HeaderMap::new();
        origin_headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:52801"));
        assert!(check_origin(&state, &origin_headers));

        // Same-origin matching exact Host is allowed.
        origin_headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:52801"),
        );
        assert!(check_origin(&state, &origin_headers));

        // Cross-port loopback Origin is rejected.
        origin_headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:3000"),
        );
        assert!(!check_origin(&state, &origin_headers));

        // Explicitly allowlisted Origin is allowed.
        origin_headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://allowed.example"),
        );
        assert!(check_origin(&state, &origin_headers));

        // Empty Origin header is rejected.
        origin_headers.insert(header::ORIGIN, HeaderValue::from_static("   "));
        assert!(!check_origin(&state, &origin_headers));
    }

    #[tokio::test]
    async fn stdio_io_writes_only_json_lines_and_skips_notifications() {
        let tmp = tempfile::tempdir().expect("tmp");
        let store = Store::open(tmp.path()).expect("store");
        let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
        let pool =
            CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
        let svc = McpService::new(McpConfig::default(), store, mgr, pool);

        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "\n"
        );
        let mut out = Vec::new();
        serve_stdio_io(svc, tokio::io::BufReader::new(input.as_bytes()), &mut out)
            .await
            .expect("stdio");
        let text = String::from_utf8(out).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1);
        let parsed: Value = serde_json::from_str(lines[0]).expect("json");
        assert_eq!(parsed["id"], json!(1));
        assert_eq!(parsed["result"], json!({}));
    }
}
