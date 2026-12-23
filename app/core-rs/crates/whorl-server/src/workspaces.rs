//! 单机版「工作空间 / 成员 / 额度」（Go `workspace.go` 的 handler 部分）。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use whorl_model::workspace::{permission, role};
use whorl_model::{Member, Quota, Workspace, workspace_of};
use whorl_store::StoreError;

use crate::app::{ALL_PERMS, RequestScope, SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::util::{decode_struct, json_response, ok, path_segment, read_body, val};

/// Go `workspaceView`：原字段 + 实算统计。
pub fn workspace_view(app: &SharedApp, ws: &Workspace) -> Value {
    let q = app.store.quota_of(&ws.id);
    let mut m = match val(ws) {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    m.insert("windows".into(), json!(q.used_windows));
    m.insert("proxies".into(), json!(q.used_proxies));
    m.insert(
        "members".into(),
        json!(app.store.list_members(&ws.id).len()),
    );
    Value::Object(m)
}

/// Go `s.workspaceViews()`。
fn workspace_views(app: &SharedApp) -> Vec<Value> {
    app.store
        .list_workspaces()
        .iter()
        .map(|ws| workspace_view(app, ws))
        .collect()
}

/// Go `handleListWorkspaces`。
pub async fn list_workspaces(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    let items = workspace_views(&app);
    ok(&json!({
        "items": items,
        "total": items.len(),
        "current": sc.workspace,
        "role": sc.role,
    }))
}

/// Go `handleCreateWorkspace`。
pub async fn create_workspace(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::WORKSPACE_WRITE) {
        return e.into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut ws: Workspace = match decode_struct(&body, Workspace::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if let Err(e) = ws.validate_in_place() {
        return AppError::invalid(e.to_string()).into_response();
    }
    match app.store.add_workspace(ws) {
        Ok(saved) => json_response(StatusCode::CREATED, &workspace_view(&app, &saved)),
        Err(e) => AppError::invalid(e.to_string()).into_response(),
    }
}

/// Go `handleGetWorkspace`。
pub async fn get_workspace(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match app.store.get_workspace(&id) {
        Some(ws) => ok(&workspace_view(&app, &ws)),
        None => AppError::not_found(format!("工作空间不存在: {id}")).into_response(),
    }
}

/// Go `handleUpdateWorkspace`：改名（id 不可变）。
pub async fn update_workspace(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::WORKSPACE_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    let Some(cur) = app.store.get_workspace(&id) else {
        return AppError::not_found(format!("工作空间不存在: {id}")).into_response();
    };
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut input: Workspace = match decode_struct(&body, Workspace::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.id = cur.id.clone();
    if input.name.trim().is_empty() {
        input.name = cur.name.clone();
    }
    if let Err(e) = input.validate_in_place() {
        return AppError::invalid(e.to_string()).into_response();
    }
    if let Err(e) = app.store.put_workspace(input) {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response();
    }
    let updated = app.store.get_workspace(&cur.id).unwrap_or_default();
    ok(&workspace_view(&app, &updated))
}

/// Go `handleDeleteWorkspace`：删工作空间，记录迁回 default，不删数据。
pub async fn delete_workspace(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::WORKSPACE_DELETE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    match app.store.delete_workspace(&id) {
        Ok((wins, prox, grps)) => ok(&json!({
            "deleted": id,
            "movedTo": whorl_model::WORKSPACE_DEFAULT_ID,
            "windows": wins,
            "proxies": prox,
            "groups": grps,
            "note": "该工作空间下的环境/代理/分组已迁回 default，未删除任何记录",
        })),
        Err(StoreError::WorkspaceNotFound) => {
            AppError::not_found(format!("工作空间不存在: {id}")).into_response()
        }
        Err(e) => AppError::invalid(e.to_string()).into_response(),
    }
}

/// Go `handleGetCurrentWorkspace`：当前空间 / 角色 / 权限点 / 额度。
pub async fn get_current_workspace(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    let ws = app.store.get_workspace(&sc.workspace).unwrap_or_default();
    let q = app.store.quota_of(&ws.id);
    let perms: Vec<&'static str> = ALL_PERMS.iter().copied().filter(|p| sc.can(p)).collect();
    ok(&json!({
        "workspace": workspace_view(&app, &ws),
        "role": sc.role,
        "roleSource": sc.role_source,
        "permissions": perms,
        "quota": q,
        "roleHeaderEnabled": app.role_header_enabled(),
        "roleHeaderDoc": "X-Role 是单机版的角色**演示**开关，默认关闭；设 WHORL_ALLOW_ROLE_HEADER=1 才生效。真实鉴权只有 api-key 一道。",
    }))
}

// ---- members ----

/// Go `handleListMembers`。
pub async fn list_members(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_workspace(&id).is_none() {
        return AppError::not_found(format!("工作空间不存在: {id}")).into_response();
    }
    let list = app.store.list_members(&id);
    ok(&json!({"items": list, "total": list.len()}))
}

/// Go `handleCreateMember`。
pub async fn create_member(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::MEMBER_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut m: Member = match decode_struct(&body, Member::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    m.id = String::new();
    m.workspace_id = id;
    if m.role.is_empty() {
        m.role = role::OPERATOR.to_string();
    }
    match app.store.add_member(m) {
        Ok(saved) => json_response(StatusCode::CREATED, &val(&saved)),
        Err(e @ StoreError::WorkspaceNotFound) => {
            AppError::new(StatusCode::NOT_FOUND, codes::INVALID, e.to_string()).into_response()
        }
        Err(e) => AppError::invalid(e.to_string()).into_response(),
    }
}

/// Go `handleUpdateMember`。
pub async fn update_member(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::MEMBER_WRITE) {
        return e.into_response();
    }
    let ws_id = path_segment(req.uri().path(), 1);
    let mid = path_segment(req.uri().path(), 3);
    let Some(cur) = app.store.get_member(&mid) else {
        return AppError::not_found(format!("成员不存在: {mid}")).into_response();
    };
    if cur.workspace_id != workspace_of(&ws_id) {
        return AppError::not_found(format!("成员不存在: {mid}")).into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut input: Member = match decode_struct(&body, Member::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.id = cur.id.clone();
    input.workspace_id = cur.workspace_id.clone();
    if input.name.is_empty() {
        input.name = cur.name.clone();
    }
    if input.role.is_empty() {
        input.role = cur.role.clone();
    }
    if let Err(e) = app.store.put_member(input) {
        return AppError::invalid(e.to_string()).into_response();
    }
    let out = app.store.get_member(&mid).unwrap_or_default();
    ok(&val(&out))
}

/// Go `handleDeleteMember`：最后一个 owner 不许删（409 conflict）。
pub async fn delete_member(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::MEMBER_WRITE) {
        return e.into_response();
    }
    let ws_id = path_segment(req.uri().path(), 1);
    let mid = path_segment(req.uri().path(), 3);
    let Some(cur) = app.store.get_member(&mid) else {
        return AppError::not_found(format!("成员不存在: {mid}")).into_response();
    };
    if cur.workspace_id != workspace_of(&ws_id) {
        return AppError::not_found(format!("成员不存在: {mid}")).into_response();
    }
    match app.store.delete_member(&mid) {
        Err(e) => {
            AppError::new(StatusCode::CONFLICT, codes::CONFLICT, e.to_string()).into_response()
        }
        Ok(false) => AppError::not_found(format!("成员不存在: {mid}")).into_response(),
        Ok(true) => ok(&json!({"deleted": mid})),
    }
}

// ---- quota ----

/// Go `handleGetQuota`。
pub async fn get_quota(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_workspace(&id).is_none() {
        return AppError::not_found(format!("工作空间不存在: {id}")).into_response();
    }
    ok(&val(&app.store.quota_of(&id)))
}

/// Go `handlePutQuota`。
pub async fn put_quota(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::QUOTA_WRITE) {
        return e.into_response();
    }
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_workspace(&id).is_none() {
        return AppError::not_found(format!("工作空间不存在: {id}")).into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut input: Quota = match decode_struct(&body, Quota::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.workspace_id = id.clone();
    input.normalize();
    if let Err(e) = app.store.put_quota(input) {
        return AppError::invalid(e.to_string()).into_response();
    }
    ok(&val(&app.store.quota_of(&id)))
}

// ---- 供其它 handler 复用的工具（Go workspace.go 尾部） ----

/// Go `scoped_windows`：当前工作空间的环境（按 seq 稳定排序）。
pub fn scoped_windows(app: &SharedApp, sc: &RequestScope) -> Vec<whorl_model::Window> {
    crate::model_ext::filter_windows(app.store.list_windows(), &sc.workspace)
}

/// Go `proxyOfWindow`：窗口绑定的代理（不存在返回 `None`）。
pub fn proxy_of_window(app: &SharedApp, win: &whorl_model::Window) -> Option<whorl_model::Proxy> {
    if win.proxy_id.is_empty() {
        return None;
    }
    app.store.get_proxy(&win.proxy_id)
}
