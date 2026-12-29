//! 路由表（82 条：核心窗口/代理/分组/网络/扩展/内核/设置/导入导出/更新 + 回收站 + 账号池 CRUD + 模板与相似度 + 内嵌 MCP `/mcp`）与分发。
//!
//! axum 0.8 的 `matchit` 对 `{id}` 与 `{*rest}` 在同一层级混用有限制，这里用**单条兜底路由**
//! `Router::fallback(dispatch)`，按 [`ROUTES`] 的"方法 + 路径形状"匹配后分发到处理器或
//! 501 占位。`GET /openapi.json` / `GET /health` 等语义与 Go 相同；中间件顺序
//! Host → CORS → auth → dispatch。

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

use crate::app::{SharedApp, auth_mw, cors_mw, host_mw};
use crate::error::AppError;
use crate::{
    groups, proxies, routes_accounts, routes_extensions, routes_misc, routes_windows_runtime,
    server, templates, trash,
};

/// 全部 82 条路由（`METHOD`, 路径形状），按「方法 + 路径」排序。
use crate::webstore_browser;
pub const ROUTES: [(&str, &str); 82] = [
    ("DELETE", "/accounts/{id}"),
    ("DELETE", "/mcp"),
    ("DELETE", "/extensions/{id}"),
    ("DELETE", "/groups/{id}"),
    ("DELETE", "/kernel"),
    ("DELETE", "/proxies/{id}"),
    ("DELETE", "/templates/{id}"),
    ("DELETE", "/windows/{id}"),
    ("GET", "/accounts"),
    ("GET", "/accounts/{id}"),
    ("GET", "/apiKey"),
    ("GET", "/export"),
    ("GET", "/extensions"),
    ("GET", "/extensions/{id}"),
    ("GET", "/groups"),
    ("GET", "/health"),
    ("GET", "/kernel/download/{jobId}"),
    ("GET", "/kernel/integrity"),
    ("GET", "/kernel/versions"),
    ("GET", "/network"),
    ("GET", "/openapi.json"),
    ("GET", "/proxies"),
    ("GET", "/settings"),
    ("GET", "/templates"),
    ("GET", "/updates"),
    ("GET", "/windows"),
    ("GET", "/windows/similarity"),
    ("GET", "/windows/trash"),
    ("GET", "/windows/{id}"),
    ("GET", "/windows/{id}/accounts"),
    ("GET", "/windows/{id}/args"),
    ("GET", "/windows/{id}/risk-events"),
    ("GET", "/windows/{id}/verify"),
    ("POST", "/accounts"),
    ("POST", "/accounts/batch"),
    ("POST", "/accounts/{id}/bind"),
    ("POST", "/accounts/{id}/unbind"),
    ("POST", "/apiKey/reset"),
    ("POST", "/extensions/import-local"),
    ("POST", "/extensions/upload"),
    ("POST", "/extensions/webstore"),
    ("POST", "/extensions/webstore-cancel"),
    ("POST", "/extensions/webstore-open"),
    ("POST", "/extensions/webstore-poll"),
    ("POST", "/extensions/{id}/bind"),
    ("POST", "/extensions/{id}/unbind"),
    ("POST", "/groups"),
    ("POST", "/import"),
    ("POST", "/kernel/download"),
    ("POST", "/kernel/integrity"),
    ("POST", "/kernel/download/{jobId}/cancel"),
    ("POST", "/mcp"),
    ("POST", "/system/open-data-dir"),
    ("POST", "/proxies"),
    ("POST", "/proxies/import"),
    ("POST", "/proxies/{id}/check"),
    ("POST", "/templates"),
    ("POST", "/updates/check"),
    ("POST", "/windows"),
    ("POST", "/windows/arrange"),
    ("POST", "/windows/bundle/import"),
    ("POST", "/windows/batch-create"),
    ("POST", "/windows/stop-all"),
    ("POST", "/windows/trash/empty"),
    ("POST", "/windows/trash/purge"),
    ("POST", "/windows/trash/restore"),
    ("POST", "/windows/with-proxy"),
    ("POST", "/windows/{id}/bundle/export"),
    ("POST", "/windows/{id}/close"),
    ("POST", "/windows/{id}/open"),
    ("POST", "/windows/{id}/position"),
    ("POST", "/windows/{id}/regenerate"),
    ("POST", "/windows/{id}/risk-check"),
    ("PUT", "/accounts/{id}"),
    ("PUT", "/extensions/{id}"),
    ("PUT", "/groups/{id}"),
    ("PUT", "/network"),
    ("PUT", "/proxies/{id}"),
    ("PUT", "/settings"),
    ("PUT", "/templates/{id}"),
    ("PUT", "/windows/{id}"),
    ("PUT", "/windows/{id}/with-proxy"),
];

/// 本轮完整实现的 82 条路由（"METHOD /path"）。
pub const IMPLEMENTED_ROUTES: [&str; 82] = [
    "GET /health",
    "GET /openapi.json",
    "DELETE /mcp",
    "POST /mcp",
    "GET /windows",
    "POST /windows",
    "POST /windows/batch-create",
    "POST /windows/with-proxy",
    "GET /windows/{id}",
    "PUT /windows/{id}",
    "PUT /windows/{id}/with-proxy",
    "DELETE /windows/{id}",
    "GET /groups",
    "POST /groups",
    "PUT /groups/{id}",
    "DELETE /groups/{id}",
    "GET /proxies",
    "POST /proxies",
    "PUT /proxies/{id}",
    "DELETE /proxies/{id}",
    "GET /settings",
    "PUT /settings",
    "GET /accounts",
    "POST /accounts",
    "GET /accounts/{id}",
    "PUT /accounts/{id}",
    "DELETE /accounts/{id}",
    "POST /accounts/batch",
    "POST /accounts/{id}/bind",
    "POST /accounts/{id}/unbind",
    "GET /windows/{id}/accounts",
    "GET /extensions",
    "POST /extensions/import-local",
    "POST /extensions/upload",
    "POST /extensions/webstore",
    "POST /extensions/webstore-cancel",
    "POST /extensions/webstore-open",
    "POST /extensions/webstore-poll",
    "GET /extensions/{id}",
    "PUT /extensions/{id}",
    "DELETE /extensions/{id}",
    "POST /extensions/{id}/bind",
    "POST /extensions/{id}/unbind",
    "POST /windows/{id}/open",
    "POST /windows/{id}/close",
    "GET /windows/{id}/args",
    "GET /windows/{id}/verify",
    "GET /network",
    "PUT /network",
    "GET /apiKey",
    "POST /apiKey/reset",
    "GET /export",
    "POST /import",
    "POST /windows/{id}/bundle/export",
    "POST /windows/bundle/import",
    "GET /updates",
    "POST /updates/check",
    "GET /kernel/versions",
    "DELETE /kernel",
    "GET /kernel/integrity",
    "POST /kernel/integrity",
    "GET /kernel/download/{jobId}",
    "POST /kernel/download",
    "POST /kernel/download/{jobId}/cancel",
    "POST /system/open-data-dir",
    "POST /proxies/import",
    "POST /proxies/{id}/check",
    "POST /windows/arrange",
    "GET /windows/{id}/risk-events",
    "POST /windows/{id}/risk-check",
    "POST /windows/{id}/regenerate",
    "POST /windows/{id}/position",
    "POST /windows/stop-all",
    "GET /windows/similarity",
    "GET /windows/trash",
    "POST /windows/trash/restore",
    "POST /windows/trash/purge",
    "POST /windows/trash/empty",
    "GET /templates",
    "POST /templates",
    "PUT /templates/{id}",
    "DELETE /templates/{id}",
];

/// 排序后的 "METHOD /path" 清单（供 golden 比对）。
#[must_use]
pub fn route_table() -> Vec<String> {
    let mut v: Vec<String> = ROUTES.iter().map(|(m, p)| format!("{m} {p}")).collect();
    v.sort();
    v
}

/// 占位路由（本轮返回 501 `not_implemented`）：全部 − 已实现。
#[must_use]
pub fn placeholder_routes() -> Vec<String> {
    let mut v: Vec<String> = route_table()
        .into_iter()
        .filter(|r| !IMPLEMENTED_ROUTES.contains(&r.as_str()))
        .collect();
    v.sort();
    v
}

/// 把路径按 `/` 切段（去首尾 `/`，空路径 → 空 vec）。
fn split_path(path: &str) -> Vec<&str> {
    let t = path.trim_matches('/');
    if t.is_empty() {
        Vec::new()
    } else {
        t.split('/').collect()
    }
}

/// 路径形状匹配：`{xxx}` 匹配任意单段（非空）。返回 `Some(具体性分数)`。
fn match_pattern(pattern: &str, segs: &[&str]) -> Option<u32> {
    let psegs = split_path(pattern);
    if psegs.len() != segs.len() {
        return None;
    }
    let mut score = 0u32;
    for (p, s) in psegs.iter().zip(segs.iter()) {
        if p.starts_with('{') && p.ends_with('}') {
            if s.is_empty() {
                return None;
            }
        } else if p != s {
            return None;
        } else {
            score += 1;
        }
    }
    Some(score)
}

/// 在路由表里找最具体的匹配（字面段多者优先；同分取表内靠前者）。
fn find_route(method: &str, segs: &[&str]) -> Option<usize> {
    let mut best: Option<(usize, u32)> = None;
    for (i, (m, p)) in ROUTES.iter().enumerate() {
        if *m != method {
            continue;
        }
        if let Some(score) = match_pattern(p, segs)
            && best.is_none_or(|(_, bs)| score > bs)
        {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

/// 某路径上允许的方法（用于 405 的 `Allow` 头）。
///
/// Go 的 `http.ServeMux` 给每个 GET 模式**自动注册 HEAD**，所以 405 的 `Allow`
/// 里一定有 HEAD（实测 `PATCH /settings` → `GET, HEAD, PUT`）。Rust 的 `dispatch`
/// 虽然把 HEAD 归一成 GET 去匹配路由（请求本身能落到 GET 处理器），但对外声明的
/// 方法集必须与 Go 一致，否则按 `Allow` 决定重试方法的客户端会漏掉 HEAD。
/// 顺序跟 Go 一致（字母序）：`ROUTES` 本身按「方法 + 路径」排序，HEAD 插在 GET 之后。
fn allowed_methods(segs: &[&str]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (m, p) in ROUTES {
        if match_pattern(p, segs).is_some() && !out.contains(&m) {
            out.push(m);
        }
    }
    if !out.contains(&"HEAD")
        && let Some(pos) = out.iter().position(|m| *m == "GET")
    {
        out.insert(pos + 1, "HEAD");
    }
    out
}

/// 兜底分发：命中已实现路由 → 对应处理器；命中占位路由 → 501；路径存在但方法不符 → 405；
/// 否则 → 404（plain text，同 Go `http.ServeMux`）。
pub async fn dispatch(State(app): State<SharedApp>, req: Request) -> Response {
    let method = req.method().as_str().to_ascii_uppercase();
    let path = req.uri().path().to_string();
    let normalized_method = if method == "HEAD" {
        "GET"
    } else {
        method.as_str()
    };
    let segs_owned: Vec<String> = split_path(&path).into_iter().map(str::to_string).collect();
    let segs: Vec<&str> = segs_owned.iter().map(String::as_str).collect();

    let Some(idx) = find_route(normalized_method, &segs) else {
        let allow = allowed_methods(&segs);
        if !allow.is_empty() {
            let allow_val = allow.join(", ");
            let resp = (
                StatusCode::METHOD_NOT_ALLOWED,
                [
                    (
                        header::ALLOW,
                        HeaderValue::from_str(&allow_val)
                            .unwrap_or(HeaderValue::from_static("GET")),
                    ),
                    (
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("text/plain; charset=utf-8"),
                    ),
                ],
                "Method Not Allowed\n",
            )
                .into_response();
            return resp;
        }
        return (
            StatusCode::NOT_FOUND,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "404 page not found\n",
        )
            .into_response();
    };

    let pattern = ROUTES[idx].1;
    let key = format!("{normalized_method} {pattern}");
    match key.as_str() {
        "GET /health" => server::health(State(app)).await,
        "GET /openapi.json" => crate::util::ok(crate::openapi::spec()),
        "POST /mcp" => {
            crate::mcp::mcp_post(State(app), req.headers().clone(), body_bytes(req).await).await
        }
        "DELETE /mcp" => crate::mcp::mcp_delete(State(app), req.headers().clone()).await,
        "GET /windows" => server::list_windows(State(app), req).await,
        "POST /windows" | "POST /windows/batch-create" | "POST /windows/with-proxy" => {
            server::create_window(State(app), req).await
        }
        "GET /windows/{id}" => server::get_window(State(app), req).await,
        "PUT /windows/{id}" | "PUT /windows/{id}/with-proxy" => {
            server::update_window(State(app), req).await
        }
        "DELETE /windows/{id}" => server::delete_window(State(app), req).await,
        "GET /windows/similarity" => templates::window_similarity(State(app), req).await,
        "GET /windows/trash" => trash::list_trash(State(app), req).await,
        "POST /windows/trash/restore" => trash::restore_trash(State(app), req).await,
        "POST /windows/trash/purge" => trash::purge_trash(State(app), req).await,
        "POST /windows/trash/empty" => trash::empty_trash(State(app), req).await,
        "GET /templates" => templates::list_templates(State(app), req).await,
        "POST /templates" => templates::create_template(State(app), req).await,
        "PUT /templates/{id}" => templates::update_template(State(app), req).await,
        "DELETE /templates/{id}" => templates::delete_template(State(app), req).await,
        "GET /groups" => groups::list_groups(State(app), req).await,
        "POST /groups" => groups::create_group(State(app), req).await,
        "PUT /groups/{id}" => groups::update_group(State(app), req).await,
        "DELETE /groups/{id}" => groups::delete_group(State(app), req).await,
        "GET /proxies" => proxies::list_proxies(State(app), req).await,
        "POST /proxies" => proxies::create_proxy(State(app), req).await,
        "PUT /proxies/{id}" => proxies::update_proxy(State(app), req).await,
        "DELETE /proxies/{id}" => proxies::delete_proxy(State(app), req).await,
        "GET /settings" => server::get_settings(State(app)).await,
        "PUT /settings" => server::put_settings(State(app), req).await,
        "GET /accounts" => routes_accounts::list_accounts(State(app), req).await,
        "POST /accounts" => routes_accounts::create_account(State(app), req).await,
        "GET /accounts/{id}" => routes_accounts::get_account(State(app), req).await,
        "PUT /accounts/{id}" => routes_accounts::update_account(State(app), req).await,
        "DELETE /accounts/{id}" => routes_accounts::delete_account(State(app), req).await,
        "POST /accounts/batch" => routes_accounts::batch_accounts(State(app), req).await,
        "POST /accounts/{id}/bind" => routes_accounts::bind_account(State(app), req).await,
        "POST /accounts/{id}/unbind" => routes_accounts::unbind_account(State(app), req).await,
        "GET /windows/{id}/accounts" => routes_accounts::window_accounts(State(app), req).await,
        "GET /extensions" => routes_extensions::list_extensions(State(app), req).await,
        "POST /extensions/import-local" => {
            routes_extensions::import_local_extension(State(app), req).await
        }
        "POST /extensions/upload" => routes_extensions::upload_extension(State(app), req).await,
        "POST /extensions/webstore" => routes_extensions::webstore_extension(State(app), req).await,
        "POST /extensions/webstore-open" => {
            webstore_browser::open_webstore_browser(State(app), req).await
        }
        "POST /extensions/webstore-poll" => {
            webstore_browser::poll_webstore_browser(State(app), req).await
        }
        "POST /extensions/webstore-cancel" => {
            webstore_browser::cancel_webstore_browser(State(app), req).await
        }
        "GET /extensions/{id}" => routes_extensions::get_extension(State(app), req).await,
        "PUT /extensions/{id}" => routes_extensions::update_extension(State(app), req).await,
        "DELETE /extensions/{id}" => routes_extensions::delete_extension(State(app), req).await,
        "POST /extensions/{id}/bind" => routes_extensions::bind_extension(State(app), req).await,
        "POST /extensions/{id}/unbind" => {
            routes_extensions::unbind_extension(State(app), req).await
        }
        "POST /windows/{id}/open" => routes_windows_runtime::open_window(State(app), req).await,
        "POST /windows/{id}/close" => routes_windows_runtime::close_window(State(app), req).await,
        "POST /windows/{id}/position" => {
            routes_windows_runtime::position_window(State(app), req).await
        }
        "POST /windows/stop-all" => routes_windows_runtime::stop_all_windows(State(app), req).await,
        "GET /windows/{id}/args" => routes_windows_runtime::args_window(State(app), req).await,
        "GET /windows/{id}/verify" => routes_windows_runtime::verify_window(State(app), req).await,
        "GET /network" => routes_misc::get_network(State(app), req).await,
        "PUT /network" => routes_misc::put_network(State(app), req).await,
        "GET /apiKey" => routes_misc::get_api_key(State(app), req).await,
        "POST /apiKey/reset" => routes_misc::reset_api_key(State(app), req).await,
        "GET /export" => routes_misc::export_all(State(app), req).await,
        "POST /import" => routes_misc::import_all(State(app), req).await,
        "POST /windows/{id}/bundle/export" => {
            crate::bundle_routes::export_window_bundle(State(app), req).await
        }
        "POST /windows/bundle/import" => {
            crate::bundle_routes::import_window_bundle(State(app), req).await
        }
        "GET /updates" | "POST /updates/check" => routes_misc::updates(State(app), req).await,
        "GET /kernel/versions" => routes_misc::kernel_versions(State(app), req).await,
        "DELETE /kernel" => routes_misc::kernel_remove(State(app), req).await,
        "GET /kernel/integrity" | "POST /kernel/integrity" => {
            routes_misc::kernel_integrity(State(app), req).await
        }
        "GET /kernel/download/{jobId}" => {
            routes_misc::kernel_download_status(State(app), req).await
        }
        "POST /kernel/download" => routes_misc::kernel_download(State(app), req).await,
        "POST /kernel/download/{jobId}/cancel" => {
            routes_misc::kernel_download_cancel(State(app), req).await
        }
        "POST /system/open-data-dir" => routes_misc::open_data_dir_in_system(State(app), req).await,
        "POST /proxies/import" => routes_misc::import_proxies(State(app), req).await,
        "POST /proxies/{id}/check" => routes_misc::check_proxy(State(app), req).await,
        "POST /windows/arrange" => routes_misc::arrange_windows(State(app), req).await,
        "GET /windows/{id}/risk-events" => routes_misc::window_risk_events(State(app), req).await,
        "POST /windows/{id}/risk-check" => routes_misc::risk_check(State(app), req).await,
        "POST /windows/{id}/regenerate" => routes_misc::regenerate_window(State(app), req).await,
        _ => {
            let err = AppError::not_implemented(&method, pattern);
            let mut r = err.into_response();
            r.headers_mut()
                .insert("x-whorl-not-implemented", HeaderValue::from_static("1"));
            r
        }
    }
}

/// 读取 `/mcp` 请求体（上限 16 MiB，足够大型 JSON-RPC 批量请求）。
async fn body_bytes(req: Request) -> Bytes {
    use axum::body::to_bytes;
    const MCP_BODY_LIMIT: usize = 16 << 20;
    match to_bytes(req.into_body(), MCP_BODY_LIMIT).await {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(error = %e, "读取 /mcp 请求体失败");
            Bytes::new()
        }
    }
}

/// 构造完整应用：Host 回环校验 → CORS → Bearer 鉴权 → 分发。
///
/// `app.ui_dir` 非空（`serve --ui`）时再套一层分流：**API 优先**（含 `/health`
/// 与 `/openapi.json`），其余全部当静态资源，且静态分支**免鉴权** —— 否则浏览器
/// 打开 `/index.html` 就被 401，整个界面白屏，而 HTML/CSS/JS 本身不含任何秘密。
pub fn build_router(app: SharedApp) -> Router {
    let api = Router::new()
        .fallback(any(dispatch))
        .layer(axum::middleware::from_fn_with_state(app.clone(), auth_mw))
        .layer(axum::middleware::from_fn_with_state(app.clone(), cors_mw))
        .layer(axum::middleware::from_fn(host_mw))
        .with_state(app.clone());

    if app.ui_dir.is_empty() {
        return api;
    }
    Router::new()
        .fallback(any(ui_or_api))
        .layer(axum::middleware::from_fn(host_mw))
        .with_state(UiState {
            app,
            api: std::sync::Arc::new(api),
        })
}

/// `--ui` 分流所需的共享状态：静态目录 + 已经装好中间件的 API router。
#[derive(Clone)]
struct UiState {
    app: SharedApp,
    api: std::sync::Arc<Router>,
}

/// API 优先，其余当静态资源（Go `Handler()` 的外层分流）。
async fn ui_or_api(State(st): State<UiState>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    if crate::ui::is_api_path(&path) || path == "/health" || path == "/openapi.json" {
        return match tower::ServiceExt::oneshot(st.api.as_ref().clone(), req).await {
            Ok(resp) => resp,
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("API 分流失败: {e}"),
            )
                .into_response(),
        };
    }
    // 静态分支同样按白名单挂 CORS；OPTIONS 直接 204。
    let origin = req
        .headers()
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if req.method() == axum::http::Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        crate::app::apply_cors_origin(&mut resp, &st.app.allowed_origins, origin.as_deref());
        return resp;
    }
    let mut resp = crate::ui::serve_static(&st.app.ui_dir, &path).await;
    crate::app::apply_cors_origin(&mut resp, &st.app.allowed_origins, origin.as_deref());
    resp
}
