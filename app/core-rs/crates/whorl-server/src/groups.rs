//! 分组 CRUD（Go `handleListGroups` / `handleCreateGroup` / `handleUpdateGroup` / `handleDeleteGroup`）。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use whorl_model::Group;
use whorl_model::workspace::permission;

use crate::app::{SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::util::{decode_struct, json_response, ok, path_segment, read_body};
use crate::wire::{group_view, group_views};

/// Go `handleListGroups`。
pub async fn list_groups(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    let list = group_views(&app.store, &sc.workspace);
    ok(&json!({"items": list, "total": list.len(), "workspace": sc.workspace}))
}

/// Go `handleCreateGroup`。
pub async fn create_group(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::GROUP_WRITE) {
        return e.into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut g: Group = match decode_struct(&body, Group::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if g.name.trim().is_empty() {
        return AppError::invalid("name 必填").into_response();
    }
    g.workspace_id = sc.workspace.clone();
    match app.store.add_group(g) {
        Ok(saved) => json_response(StatusCode::CREATED, &group_view(&saved, 0)),
        Err(e) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response(),
    }
}

/// Go `handleUpdateGroup`。
pub async fn update_group(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::GROUP_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    let Some(cur) = app.store.get_group(&id) else {
        return AppError::not_found(format!("分组不存在: {id}")).into_response();
    };
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut input: Group = match decode_struct(&body, Group::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.id = id.clone();
    input.created_at = cur.created_at;
    if input.name.trim().is_empty() {
        input.name = cur.name.clone();
    }
    if let Err(e) = app.store.put_group(input.clone()) {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response();
    }
    // Go：`groupView{Group: in}`，Count 为零值 0。
    ok(&group_view(&input, 0))
}

/// Go `handleDeleteGroup`。
pub async fn delete_group(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::GROUP_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    match app.store.delete_group(&id) {
        Err(e) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response(),
        Ok(false) => AppError::not_found(format!("分组不存在: {id}")).into_response(),
        Ok(true) => ok(&json!({"deleted": id})),
    }
}
