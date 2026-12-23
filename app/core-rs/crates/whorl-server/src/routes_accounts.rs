//! 平台账号池（Go `accounts.go`）：账号 CRUD、批量导入、绑定/解绑、窗口反查与 RPA 填表。

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use whorl_model::Account;
use whorl_model::defaults::normalize_account;
use whorl_rpa::{FillOptions, Selectors};

use crate::app::{SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::util::{decode_struct, json_response, ok, path_segment, query_get, read_body};

/// 账号对外形态：不下发密码，只给 `hasPassword`。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub platform: String,
    pub username: String,
    pub email: String,
    pub phone: String,
    pub note: String,
    pub group_id: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: i64,
    pub has_password: bool,
    pub bound_window_ids: Vec<String>,
}

/// Go `newAccountView`。
#[must_use]
pub fn new_account_view(a: Account) -> AccountView {
    let has_password = !a.password.is_empty();
    AccountView {
        id: a.id,
        platform: a.platform,
        username: a.username,
        email: a.email,
        phone: a.phone,
        note: a.note,
        group_id: a.group_id,
        status: a.status,
        created_at: a.created_at,
        updated_at: a.updated_at,
        last_used_at: a.last_used_at,
        has_password,
        bound_window_ids: a.window_ids,
    }
}

/// Go `accountInput`。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct AccountInput {
    id: String,
    platform: String,
    username: String,
    password: String,
    email: String,
    phone: String,
    note: String,
    #[serde(rename = "groupId")]
    group_id: String,
    status: String,
}

const ACCOUNT_INPUT_KEYS: &[&str] = &[
    "id", "platform", "username", "password", "email", "phone", "note", "groupId", "status",
];

impl AccountInput {
    fn to_model(&self) -> Account {
        let mut a = Account {
            id: self.id.clone(),
            platform: self.platform.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
            email: self.email.clone(),
            phone: self.phone.clone(),
            note: self.note.clone(),
            group_id: self.group_id.clone(),
            status: self.status.clone(),
            ..Account::default()
        };
        normalize_account(&mut a);
        a
    }
}

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::STORE_ERROR,
        e.to_string(),
    )
}

/// 读请求体并解 JSON；失败时返回 Go 同形的 `bad_request`：「JSON 解析失败: …」。
async fn read_body_or_err(req: Request) -> Result<Vec<u8>, Response> {
    read_body(req)
        .await
        .map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")).into_response())
}

fn decode_or_err<T: serde::de::DeserializeOwned + Default>(
    body: &[u8],
    keys: &'static [&'static str],
) -> Result<T, Response> {
    decode_struct::<T>(body, keys)
        .map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")).into_response())
}

/// Go `handleListAccounts`。
pub async fn list_accounts(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let q = req.uri().query().unwrap_or("");
    let list = app.store.list_accounts(
        query_get(q, "platform").trim(),
        query_get(q, "status").trim(),
        query_get(q, "groupId").trim(),
    );
    let items: Vec<AccountView> = list.into_iter().map(new_account_view).collect();
    ok(&json!({"items": items, "total": items.len()}))
}

/// Go `handleCreateAccount`。
pub async fn create_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let input: AccountInput = match decode_or_err(&body, ACCOUNT_INPUT_KEYS) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if input.username.trim().is_empty() {
        return AppError::invalid("username 不能为空").into_response();
    }
    match app.store.add_account(input.to_model()) {
        Ok(saved) => json_response(
            StatusCode::CREATED,
            &crate::util::val(&new_account_view(saved)),
        ),
        Err(e) => store_err(e).into_response(),
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct AccountUpdate {
    platform: Option<String>,
    username: Option<String>,
    password: Option<String>,
    #[serde(rename = "clearPassword")]
    clear_password: bool,
    email: Option<String>,
    phone: Option<String>,
    note: Option<String>,
    #[serde(rename = "groupId")]
    group_id: Option<String>,
    status: Option<String>,
}

const ACCOUNT_UPDATE_KEYS: &[&str] = &[
    "platform",
    "username",
    "password",
    "clearPassword",
    "email",
    "phone",
    "note",
    "groupId",
    "status",
];

/// Go `handleBatchAccounts`：坏行跳过并回明细，顶层 platform 作整批默认值。
pub async fn batch_accounts(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    struct BatchIn {
        platform: String,
        accounts: Vec<AccountInput>,
    }
    const BATCH_KEYS: &[&str] = &["platform", "accounts"];
    // 嵌套 accounts 元素的键名先做 Go 风格归一。
    let mut v = if body.is_empty() {
        json!({})
    } else {
        match crate::util::parse_first_value(&body) {
            Ok(v) => v,
            Err(e) => {
                return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response();
            }
        }
    };
    if v.is_null() {
        v = json!({});
    }
    whorl_model::canonicalize_keys(&mut v, BATCH_KEYS);
    if let Some(Value::Array(arr)) = v.get_mut("accounts") {
        for item in arr.iter_mut() {
            whorl_model::canonicalize_keys(item, ACCOUNT_INPUT_KEYS);
        }
    }
    if let Value::Object(map) = &v
        && let Some(bad) = map.keys().find(|k| !BATCH_KEYS.contains(&k.as_str()))
    {
        return AppError::bad_request(format!("JSON 解析失败: json: unknown field {bad:?}"))
            .into_response();
    }
    let input: BatchIn = match serde_json::from_value(v) {
        Ok(x) => x,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if input.accounts.is_empty() {
        return AppError::invalid("accounts 为空").into_response();
    }
    let default_platform = input.platform.trim().to_lowercase();
    if !default_platform.is_empty() && !whorl_model::valid_platform(&default_platform) {
        return AppError::invalid(format!(
            "顶层 platform 必须是 facebook|twitter|tiktok|custom，实际: {}",
            input.platform
        ))
        .into_response();
    }
    let mut valid: Vec<Account> = Vec::with_capacity(input.accounts.len());
    let mut skipped: Vec<Value> = Vec::new();
    for (i, mut a) in input.accounts.into_iter().enumerate() {
        if a.username.trim().is_empty() {
            skipped.push(json!({"index": i, "reason": "username 为空"}));
            continue;
        }
        if a.platform.trim().is_empty() && !default_platform.is_empty() {
            a.platform = default_platform.clone();
        }
        valid.push(a.to_model());
    }
    if valid.is_empty() {
        return AppError::invalid("全部条目都被跳过（username 为空）").into_response();
    }
    match app.store.batch_add_accounts(valid) {
        Ok(saved) => {
            let items: Vec<AccountView> = saved.iter().cloned().map(new_account_view).collect();
            ok(&json!({
                "ok": true,
                "imported": saved.len(),
                "skipped": skipped.len(),
                "items": items,
                "skippedDetail": skipped,
            }))
        }
        Err(e) => store_err(e).into_response(),
    }
}

/// Go `handleGetAccount`。
pub async fn get_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    match app.store.get_account(&id) {
        Some(a) => ok(&crate::util::val(&new_account_view(a))),
        None => AppError::not_found(format!("账号不存在: {id}")).into_response(),
    }
}

/// Go `handleUpdateAccount`：局部更新，`password` 空串不改（`clearPassword=true` 才清空）。
pub async fn update_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_account(&id).is_none() {
        return AppError::not_found(format!("账号不存在: {id}")).into_response();
    }
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let input: AccountUpdate = match decode_or_err(&body, ACCOUNT_UPDATE_KEYS) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let patched = app.store.patch_account(&id, move |a| {
        if let Some(v) = input.platform {
            a.platform = v;
        }
        if let Some(v) = input.username {
            a.username = v;
        }
        if input.clear_password {
            a.password.clear();
        } else if let Some(v) = input.password
            && !v.is_empty()
        {
            a.password = v;
        }
        if let Some(v) = input.email {
            a.email = v;
        }
        if let Some(v) = input.phone {
            a.phone = v;
        }
        if let Some(v) = input.note {
            a.note = v;
        }
        if let Some(v) = input.group_id {
            a.group_id = v;
        }
        if let Some(v) = input.status {
            a.status = v;
        }
        normalize_account(a);
    });
    match patched {
        Err(e) => store_err(e).into_response(),
        Ok((None, _)) | Ok((_, false)) => {
            AppError::not_found(format!("账号不存在: {id}")).into_response()
        }
        Ok((Some(a), true)) => ok(&crate::util::val(&new_account_view(a))),
    }
}

/// Go `handleDeleteAccount`。
pub async fn delete_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    match app.store.delete_account(&id) {
        Err(e) => store_err(e).into_response(),
        Ok(false) => AppError::not_found(format!("账号不存在: {id}")).into_response(),
        Ok(true) => ok(&json!({"deleted": id})),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WindowIdInput {
    #[serde(rename = "windowId")]
    window_id: String,
}

const WINDOW_ID_KEYS: &[&str] = &["windowId"];

/// Go `readJSON` + 空 `windowId` 校验：解析失败或为空都回 400 `bad_request` 「需要 windowId」。
fn parse_window_id(body: &[u8]) -> Result<String, Response> {
    match decode_struct::<WindowIdInput>(body, WINDOW_ID_KEYS) {
        Ok(inp) if !inp.window_id.trim().is_empty() => Ok(inp.window_id),
        _ => Err(AppError::bad_request("需要 windowId").into_response()),
    }
}

/// Go `handleBindAccount`。
pub async fn bind_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let window_id = match parse_window_id(&body) {
        Ok(w) => w,
        Err(r) => return r,
    };
    if app.store.get_window(&window_id).is_none() {
        return AppError::not_found(format!("环境不存在: {window_id}")).into_response();
    }
    match app.store.bind_account(&id, &window_id) {
        Err(e) => store_err(e).into_response(),
        Ok((None, _)) | Ok((_, false)) => {
            AppError::not_found(format!("账号不存在: {id}")).into_response()
        }
        Ok((Some(a), true)) => ok(&json!({"ok": true, "account": new_account_view(a)})),
    }
}

/// Go `handleUnbindAccount`。
pub async fn unbind_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let window_id = match parse_window_id(&body) {
        Ok(w) => w,
        Err(r) => return r,
    };
    match app.store.unbind_account(&id, &window_id) {
        Err(e) => store_err(e).into_response(),
        Ok((None, _)) | Ok((_, false)) => {
            AppError::not_found(format!("账号不存在: {id}")).into_response()
        }
        Ok((Some(a), true)) => ok(&json!({"ok": true, "account": new_account_view(a)})),
    }
}

/// Go `handleWindowAccounts`。
pub async fn window_accounts(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("环境不存在: {id}")).into_response();
    }
    let items: Vec<AccountView> = app
        .store
        .accounts_for_window(&id)
        .into_iter()
        .map(new_account_view)
        .collect();
    ok(&json!({"items": items, "total": items.len()}))
}

/// Go `fillRequest`。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FillRequest {
    #[serde(rename = "accountId")]
    account_id: String,
    #[serde(rename = "windowId")]
    window_id: String,
    selectors: FillSelectors,
    submit: bool,
    #[serde(rename = "loginUrl")]
    login_url: String,
    timeout: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FillSelectors {
    username: String,
    password: String,
    submit: String,
}

const FILL_KEYS: &[&str] = &[
    "accountId",
    "windowId",
    "selectors",
    "submit",
    "loginUrl",
    "timeout",
];
const FILL_SELECTOR_KEYS: &[&str] = &["username", "password", "submit"];

/// 解析填表请求体（`selectors` 内层键也做归一）。
fn parse_fill_request(body: &[u8]) -> Result<FillRequest, String> {
    let mut v = if body.is_empty() {
        json!({})
    } else {
        crate::util::parse_first_value(body)?
    };
    if v.is_null() {
        v = json!({});
    }
    whorl_model::canonicalize_keys(&mut v, FILL_KEYS);
    if let Value::Object(map) = &mut v
        && let Some(sel) = map.get_mut("selectors")
    {
        whorl_model::canonicalize_keys(sel, FILL_SELECTOR_KEYS);
    }
    if let Value::Object(map) = &v
        && let Some(bad) = map.keys().find(|k| !FILL_KEYS.contains(&k.as_str()))
    {
        return Err(format!("json: unknown field {bad:?}"));
    }
    serde_json::from_value::<FillRequest>(v).map_err(|e| e.to_string())
}

/// Go `handleFillAccountRoot`：POST /accounts/fill。
pub async fn fill_account_root(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let input = match parse_fill_request(&body) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    do_fill(app, input).await
}

/// Go `handleFillAccount`：POST /accounts/{id}/fill，路径 id 覆盖 body 的 accountId。
pub async fn fill_account(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    let body = match read_body_or_err(req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let mut input = match parse_fill_request(&body) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    input.account_id = id;
    do_fill(app, input).await
}

/// Go `doFill`：两个填表端点共用的实现。
async fn do_fill(app: SharedApp, input: FillRequest) -> Response {
    if input.account_id.trim().is_empty() {
        return AppError::bad_request("需要 accountId").into_response();
    }
    if input.window_id.trim().is_empty() {
        return AppError::bad_request("需要 windowId").into_response();
    }
    let Some(acc) = app.store.get_account(&input.account_id) else {
        return AppError::not_found(format!("账号不存在: {}", input.account_id)).into_response();
    };
    if acc.password.is_empty() {
        return AppError::new(
            StatusCode::BAD_REQUEST,
            codes::NO_PASSWORD,
            format!("账号 {} 没有保存密码，无法自动填表", acc.id),
        )
        .into_response();
    }
    let Some(sess) = crate::runtime::live_session(&app, &input.window_id).await else {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::WINDOW_NOT_RUNNING,
            format!(
                "环境 {} 未在运行（先在 UI 里打开它，或用 POST /windows/{{id}}/open）",
                input.window_id
            ),
        )
        .into_response();
    };
    if let Err(e) = crate::runtime::check_port_owner_for(&sess, "账号填表") {
        return e.into_response();
    }
    let port = sess.port;
    let timeout_ms = if input.timeout <= 0 {
        20_000
    } else {
        input.timeout
    };
    let timeout = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(20_000));
    let opts = FillOptions {
        window_id: input.window_id.clone(),
        account: acc.clone(),
        selectors: Selectors {
            username: input.selectors.username.clone(),
            password: input.selectors.password.clone(),
            submit: input.selectors.submit.clone(),
        },
        login_url: input.login_url.clone(),
        submit: input.submit,
        timeout,
    };
    let work = whorl_rpa::fill(None, i32::from(port), opts);
    let res = match tokio::time::timeout(timeout + Duration::from_secs(5), work).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            if let Some(fnf) = e.form_not_found() {
                return AppError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    codes::FORM_NOT_FOUND,
                    fnf.to_string(),
                )
                .into_response();
            }
            return AppError::new(StatusCode::BAD_GATEWAY, codes::PAGE_ERROR, e.to_string())
                .into_response();
        }
        Err(_) => {
            return AppError::new(
                StatusCode::BAD_GATEWAY,
                codes::PAGE_ERROR,
                "操作超时（CDP 端口无响应或环境未启动）",
            )
            .into_response();
        }
    };
    app.store.touch_account(&acc.id);
    let matched: BTreeMap<String, String> = res.matched.clone();
    tracing::info!(
        account = %acc.id,
        window = %input.window_id,
        filled = ?res.filled,
        url = %res.url,
        "[accounts] 填表"
    );
    ok(&json!({
        "ok": true,
        "platform": res.platform,
        "filled": res.filled,
        "url": res.url,
        "message": res.message,
        "matched": matched,
        "navigated": res.navigated,
    }))
}
