//! 代理 CRUD（Go `handleListProxies` / `handleCreateProxy` / `handleUpdateProxy` / `handleDeleteProxy`）。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use whorl_model::Proxy;
use whorl_model::workspace::permission;

use crate::app::{SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::model_ext::filter_proxies;
use crate::proxyvalidate::validate_proxy;
use crate::util::{decode_struct, json_response, ok, path_segment, read_body, val};
use crate::wire::{new_proxy_view, new_proxy_views};

/// Go `handleListProxies`。
pub async fn list_proxies(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    let list = filter_proxies(app.store.list_proxies(), &sc.workspace);
    let views = new_proxy_views(&list);
    ok(&json!({"items": views, "total": views.len(), "workspace": sc.workspace}))
}

/// Go `handleCreateProxy`。
pub async fn create_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::PROXY_WRITE) {
        return e.into_response();
    }
    let ws = sc.workspace.clone();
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
    match app.store.add_proxy_quota(&ws, p) {
        Ok(saved) => json_response(StatusCode::CREATED, &val(&new_proxy_view(&saved))),
        Err(ref e) if e.is_quota_exceeded() => app.quota_exceeded(&ws).into_response(),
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
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::PROXY_WRITE) {
        return e.into_response();
    }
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
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::PROXY_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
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
