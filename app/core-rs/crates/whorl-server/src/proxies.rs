//! 代理 CRUD（Go `handleListProxies` / `handleCreateProxy` / `handleUpdateProxy` / `handleDeleteProxy`）。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use whorl_model::Proxy;

use crate::app::{App, SharedApp};
use crate::error::{AppError, codes};
use crate::proxyvalidate::validate_proxy;
use crate::util::{decode_struct, json_response, ok, path_segment, read_body, val};
use crate::wire::{new_proxy_view, new_proxy_views};

fn proxy_in_use(app: &App, id: &str) -> bool {
    app.store
        .list_all_windows()
        .iter()
        .any(|w| w.proxy_id == id)
}

/// Go `handleListProxies`。
pub async fn list_proxies(State(app): State<SharedApp>, _req: Request) -> Response {
    let list = app.store.list_proxies();
    let views = new_proxy_views(&list);
    ok(
        &json!({"items": views, "total": views.len(), "workspace": whorl_model::WORKSPACE_DEFAULT_ID}),
    )
}

/// Go `handleCreateProxy`。
pub async fn create_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut p: Proxy = match decode_struct(&body, Proxy::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if let Err(msg) = validate_proxy(&mut p) {
        return AppError::new(StatusCode::BAD_REQUEST, codes::INVALID_PROXY, msg).into_response();
    }
    if p.name.is_empty() {
        p.name = format!("{}:{}", p.host, p.port);
    }
    p.id.clear();
    p.workspace_id = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
    match app.store.add_proxy(p) {
        Ok(saved) => json_response(StatusCode::CREATED, &val(&new_proxy_view(&saved))),
        Err(e) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response(),
    }
}

/// Go `handleUpdateProxy`。
pub async fn update_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(cur) = app.store.get_proxy(&id) else {
        return AppError::not_found(format!("代理不存在: {id}")).into_response();
    };
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut input: Proxy = match decode_struct(&body, Proxy::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.id = id.clone();
    input.created_at = cur.created_at;
    if input.name.is_empty() {
        input.name = cur.name.clone();
    }
    if input.protocol.is_empty() {
        input.protocol = cur.protocol.clone();
    }
    if crate::lock_guard::is_locked(&app)
        && proxy_in_use(&app, &id)
        && crate::lock_guard::proxy_endpoint_changed(&cur, &input)
    {
        return crate::lock_guard::locked_response(crate::lock_guard::PROXY_LOCK_MESSAGE);
    }
    if let Err(msg) = validate_proxy(&mut input) {
        return AppError::new(StatusCode::BAD_REQUEST, codes::INVALID_PROXY, msg).into_response();
    }
    if let Err(e) = app.store.put_proxy(input.clone()) {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response();
    }
    ok(&val(&new_proxy_view(&input)))
}

/// Go `handleDeleteProxy`：删除代理（引用它的窗口 proxyId 由 store 置空）。
pub async fn delete_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if crate::lock_guard::is_locked(&app) && proxy_in_use(&app, &id) {
        return crate::lock_guard::locked_response(crate::lock_guard::PROXY_LOCK_MESSAGE);
    }
    match app.store.delete_proxy(&id) {
        Err(e) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response(),
        Ok(false) => AppError::not_found(format!("代理不存在: {id}")).into_response(),
        Ok(true) => ok(&json!({"deleted": id})),
    }
}
