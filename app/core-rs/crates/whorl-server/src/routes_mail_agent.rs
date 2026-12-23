//! 邮件服务（Go `mail.go`）与内置 Agent 能力面（Go `agent.go`）。

use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use whorl_mail::{Config as MailCfg, ExtractOptions};
use whorl_model::workspace::permission;
use whorl_rpa::{CaptureSession, FillOptions, Runner};

use crate::app::{SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::util::{decode_struct, ok, query_get, read_body, val};

fn bad_request(msg: impl Into<String>) -> Response {
    AppError::bad_request(msg).into_response()
}

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::STORE_ERROR,
        e.to_string(),
    )
}

// ============================================================================
// 邮件
// ============================================================================

/// Go `mailConfigView`：密码只给 `hasPassword`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailConfigView {
    pub host: String,
    pub port: i64,
    pub username: String,
    pub tls: bool,
    pub insecure: bool,
    pub mailbox: String,
    pub has_password: bool,
    pub updated_at: i64,
    pub configured: bool,
}

/// Go `s.mailView`。
#[must_use]
pub fn mail_view(app: &SharedApp) -> MailConfigView {
    let (c, found) = app.store.mail_config();
    if !found {
        return MailConfigView {
            host: String::new(),
            port: 993,
            username: String::new(),
            tls: true,
            insecure: false,
            mailbox: "INBOX".to_string(),
            has_password: false,
            updated_at: 0,
            configured: false,
        };
    }
    MailConfigView {
        host: c.host,
        port: c.port,
        username: c.username,
        tls: c.tls,
        insecure: c.insecure,
        mailbox: c.mailbox,
        has_password: !c.password.is_empty(),
        updated_at: c.updated_at,
        configured: true,
    }
}

/// Go `handleGetMailConfig`。
pub async fn get_mail_config(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    ok(&val(&mail_view(&app)))
}

/// Go `looksLikeEmail`：含 `@` 且两侧非空、不含空白与 `/`。
#[must_use]
pub fn looks_like_email(s: &str) -> bool {
    let s = s.trim();
    let Some(i) = s.find('@') else {
        return false;
    };
    if i == 0 || i == s.len() - 1 {
        return false;
    }
    !s.contains([' ', '\t', '\r', '\n', '/'])
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct MailInput {
    host: String,
    port: i64,
    username: String,
    password: String,
    tls: bool,
    insecure: bool,
    mailbox: String,
    account: String,
    folder: String,
}

const MAIL_KEYS: &[&str] = &[
    "host", "port", "username", "password", "tls", "insecure", "mailbox", "account", "folder",
];

/// Go `handlePutMailConfig`。
pub async fn put_mail_config(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::SETTINGS_WRITE) {
        return e.into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    let input: MailInput = match decode_struct(&body, MAIL_KEYS) {
        Ok(v) => v,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    let mut username = input.username.trim().to_string();
    if username.is_empty() {
        username = input.account.trim().to_string();
    }
    let mut mailbox = input.mailbox.trim().to_string();
    if mailbox.is_empty() {
        mailbox = input.folder.trim().to_string();
    }
    if username.is_empty() && looks_like_email(&mailbox) {
        username = mailbox.clone();
        mailbox.clear();
    }
    if mailbox.is_empty() {
        let (saved, found) = app.store.mail_config();
        mailbox = if found && !saved.mailbox.is_empty() {
            saved.mailbox
        } else {
            "INBOX".to_string()
        };
    }
    let (cur, has) = app.store.mail_config();
    let pw = if input.password.is_empty() && has {
        cur.password
    } else {
        input.password
    };
    let mut cfg = MailCfg {
        host: input.host,
        port: input.port,
        username,
        password: pw,
        tls: input.tls,
        insecure: input.insecure,
        mailbox,
    };
    if let Err(e) = cfg.validate() {
        return AppError::invalid(e.to_string()).into_response();
    }
    let rec = whorl_store::MailConfig {
        host: cfg.host,
        port: cfg.port,
        username: cfg.username,
        password: cfg.password,
        tls: cfg.tls,
        insecure: cfg.insecure,
        mailbox: cfg.mailbox,
        updated_at: whorl_model::now_millis(),
    };
    if let Err(e) = app.store.put_mail_config(rec) {
        return store_err(e).into_response();
    }
    ok(&val(&mail_view(&app)))
}

/// Go `handleDeleteMailConfig`。
pub async fn delete_mail_config(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::SETTINGS_WRITE) {
        return e.into_response();
    }
    if let Err(e) = app.store.clear_mail_config() {
        return store_err(e).into_response();
    }
    ok(&json!({"cleared": true}))
}

const ERR_NOT_CONFIGURED: &str = "还没有配置 IMAP 账号（POST /mail/config）";

/// IMAP 各接口的整条链路预算（Go 各 handler 的 `context.WithTimeout`）。
const MAIL_INBOX_BUDGET: Duration = Duration::from_secs(30);
const MAIL_EXTRACT_BUDGET: Duration = Duration::from_secs(45);
const MAIL_TEST_BUDGET: Duration = Duration::from_secs(20);
/// 单次 dial 的上限（Go `mail.Dial` 的 15s）。
const MAIL_DIAL_TIMEOUT: Duration = Duration::from_secs(15);
/// 超时文案：邮件链路专用，别再串到 CDP 场景。
const MAIL_TIMEOUT_MSG: &str = "IMAP 操作超时";

/// 整条链路的剩余预算（Go 共用一个 ctx deadline）；预算已用尽返回 `None`。
fn mail_remaining(budget: Duration, start: Instant) -> Option<Duration> {
    budget
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
}

/// Go `s.mailClient`：读 store 配置 → dial → login。
///
/// 超时下沉到这一层：连接/登录阶段超时的语义是"邮件服务不可用"（503 `mail_unavailable`），
/// 与后面拉信阶段的 502 `mail_fetch_failed` 不是一回事。
async fn mail_client(
    app: &SharedApp,
    budget: Duration,
    start: Instant,
) -> Result<whorl_mail::Client, String> {
    let (c, found) = app.store.mail_config();
    if !found {
        return Err(ERR_NOT_CONFIGURED.to_string());
    }
    let cfg = MailCfg {
        host: c.host,
        port: c.port,
        username: c.username,
        password: c.password,
        tls: c.tls,
        insecure: c.insecure,
        mailbox: c.mailbox,
    };
    let Some(left) = mail_remaining(budget, start) else {
        return Err(MAIL_TIMEOUT_MSG.to_string());
    };
    let mut cli = match tokio::time::timeout(left, whorl_mail::dial(cfg, MAIL_DIAL_TIMEOUT)).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err(MAIL_TIMEOUT_MSG.to_string()),
    };
    let login = match mail_remaining(budget, start) {
        Some(left) => tokio::time::timeout(left, cli.login()).await,
        None => {
            cli.close();
            return Err(MAIL_TIMEOUT_MSG.to_string());
        }
    };
    match login {
        Ok(Ok(())) => Ok(cli),
        Ok(Err(e)) => {
            cli.close();
            Err(e.to_string())
        }
        Err(_) => {
            cli.close();
            Err(MAIL_TIMEOUT_MSG.to_string())
        }
    }
}

/// Go `handleMailInbox`：GET /mail/inbox?limit=N。
pub async fn mail_inbox(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let raw_limit = query_get(req.uri().query().unwrap_or(""), "limit");
    let limit = raw_limit.parse::<i64>().unwrap_or(20).clamp(1, 200);
    let start = Instant::now();
    let mut cli = match mail_client(&app, MAIL_INBOX_BUDGET, start).await {
        Ok(c) => c,
        Err(e) => {
            return AppError::new(StatusCode::SERVICE_UNAVAILABLE, codes::MAIL_UNAVAILABLE, e)
                .into_response();
        }
    };
    let fetched = mail_fetch(&mut cli, limit, MAIL_INBOX_BUDGET, start).await;
    cli.logout().await;
    let msgs = match fetched {
        Ok(m) => m,
        Err(e) => {
            return AppError::new(StatusCode::BAD_GATEWAY, codes::MAIL_FETCH_FAILED, e)
                .into_response();
        }
    };
    let items: Vec<Value> = msgs
        .iter()
        .map(|m| {
            json!({
                "seq": m.seq, "subject": m.subject, "from": m.from, "to": m.to,
                "date": m.date, "dateUnix": m.date_unix, "snippet": m.snippet, "size": m.size,
                "code": whorl_mail::quick_code(&format!("{} {}", m.subject, m.body)),
            })
        })
        .collect();
    ok(&json!({"items": items, "total": items.len(), "limit": limit}))
}

/// 在剩余预算内跑一次 FETCH；超时与出错都归到 `mail_fetch_failed`（502）。
async fn mail_fetch(
    cli: &mut whorl_mail::Client,
    limit: i64,
    budget: Duration,
    start: Instant,
) -> Result<Vec<whorl_mail::Message>, String> {
    match mail_remaining(budget, start) {
        Some(left) => match tokio::time::timeout(left, cli.fetch_recent(limit)).await {
            Ok(r) => r.map_err(|e| e.to_string()),
            Err(_) => Err(MAIL_TIMEOUT_MSG.to_string()),
        },
        None => Err(MAIL_TIMEOUT_MSG.to_string()),
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ExtractInput {
    subject: String,
    regex: String,
    limit: i64,
}

const EXTRACT_KEYS: &[&str] = &["subject", "regex", "limit"];

/// Go `handleMailExtractCode`。
pub async fn mail_extract_code(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    let input: ExtractInput = match decode_struct(&body, EXTRACT_KEYS) {
        Ok(v) => v,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    let start = Instant::now();
    let mut cli = match mail_client(&app, MAIL_EXTRACT_BUDGET, start).await {
        Ok(c) => c,
        Err(e) => {
            return AppError::new(StatusCode::SERVICE_UNAVAILABLE, codes::MAIL_UNAVAILABLE, e)
                .into_response();
        }
    };
    let limit = if input.limit <= 0 { 30 } else { input.limit };
    let fetched = mail_fetch(&mut cli, limit, MAIL_EXTRACT_BUDGET, start).await;
    cli.logout().await;
    let msgs = match fetched {
        Ok(m) => m,
        Err(e) => {
            return AppError::new(StatusCode::BAD_GATEWAY, codes::MAIL_FETCH_FAILED, e)
                .into_response();
        }
    };
    let opt = ExtractOptions {
        subject: input.subject.clone(),
        pattern: input.regex.clone(),
        limit: 0,
    };
    match whorl_mail::extract_code(&msgs, &opt) {
        Ok(got) => ok(&json!({
            "found": true, "code": got.code, "pattern": got.pattern,
            "message": got.message, "subject": got.subject, "from": got.from,
            "matched": got.matched, "fromWhere": got.from_where, "scanned": msgs.len(),
        })),
        Err(e) => ok(&json!({
            "found": false, "error": e.to_string(), "scanned": msgs.len(),
        })),
    }
}

/// Go `handleMailTest`：登录 + SELECT + 报邮件数；失败仍 200 + ok:false。
pub async fn mail_test(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    let start = Instant::now();
    let elapsed_ms =
        |start: Instant| -> i64 { i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX) };
    let mut cli = match mail_client(&app, MAIL_TEST_BUDGET, start).await {
        Ok(c) => c,
        Err(e) => {
            return ok(&json!({"ok": false, "error": e, "elapsedMs": elapsed_ms(start)}));
        }
    };
    let selected = match mail_remaining(MAIL_TEST_BUDGET, start) {
        Some(left) => match tokio::time::timeout(left, cli.select()).await {
            Ok(r) => r.map_err(|e| format!("SELECT 失败: {e}")),
            Err(_) => Err(format!("SELECT 失败: {MAIL_TIMEOUT_MSG}")),
        },
        None => Err(format!("SELECT 失败: {MAIL_TIMEOUT_MSG}")),
    };
    cli.logout().await;
    match selected {
        Ok(n) => ok(&json!({"ok": true, "messages": n, "elapsedMs": elapsed_ms(start)})),
        Err(e) => ok(&json!({"ok": false, "error": e, "elapsedMs": elapsed_ms(start)})),
    }
}

// ============================================================================
// Agent
// ============================================================================

/// Go `AgentAction`。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAction {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
    pub permission: &'static str,
    pub side_effect: bool,
}

fn prop_str(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

fn schema_obj(props: Value, required: &[&str]) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("object"));
    let props = props.as_object().cloned().unwrap_or_default();
    m.insert("properties".into(), Value::Object(props));
    m.insert("additionalProperties".into(), json!(false));
    if !required.is_empty() {
        m.insert("required".into(), json!(required));
    }
    Value::Object(m)
}

/// Go `s.agentActions`：8 个动作的 JSON Schema。
#[must_use]
pub fn agent_actions() -> Vec<AgentAction> {
    vec![
        AgentAction {
            name: "list_windows",
            description: "列出当前工作空间的浏览器环境（含运行状态、代理、分组）。只读。",
            permission: "",
            side_effect: false,
            parameters: schema_obj(
                json!({
                    "status": prop_str("按状态过滤：idle | running | error，省略为全部"),
                    "query": prop_str("按名称/备注/代理 IP 子串过滤"),
                }),
                &[],
            ),
        },
        AgentAction {
            name: "create_window",
            description: "新建一个指纹浏览器环境（默认 Windows 指纹、自动生成互不重复的 seed）。",
            permission: permission::WINDOW_WRITE,
            side_effect: true,
            parameters: schema_obj(
                json!({
                    "name": prop_str("环境名称，例如 \"FB-01\""),
                    "osType": prop_str("windows | macos | linux，默认 windows"),
                    "count": {"type": "integer", "minimum": 1, "maximum": 50, "description": "批量创建数量，默认 1"},
                    "proxyId": prop_str("绑定的代理 id（可选）"),
                    "timezone": prop_str("IANA 时区，例如 Asia/Tokyo（可选）"),
                    "seed": {"type": "integer", "description": "指纹种子（可选，相同 seed 生成相同指纹）"},
                }),
                &["name"],
            ),
        },
        AgentAction {
            name: "open_window",
            description: "启动某个环境的内核（headless），返回 CDP 端口与 pid。已在运行时返回 409。",
            permission: permission::WINDOW_WRITE,
            side_effect: true,
            parameters: schema_obj(
                json!({"windowId": prop_str("环境 id，例如 win_ab12cd_0001")}),
                &["windowId"],
            ),
        },
        AgentAction {
            name: "close_window",
            description: "关闭某个环境的内核。幂等：本来就没在跑也返回成功。",
            permission: permission::WINDOW_WRITE,
            side_effect: true,
            parameters: schema_obj(json!({"windowId": prop_str("环境 id")}), &["windowId"]),
        },
        AgentAction {
            name: "get_fingerprint",
            description: "读取某个环境下发的完整指纹（UA / 屏幕 / GPU / 时区 / 语言 / 画布种子）与启动参数。只读。",
            permission: "",
            side_effect: false,
            parameters: schema_obj(json!({"windowId": prop_str("环境 id")}), &["windowId"]),
        },
        AgentAction {
            name: "run_script",
            description: "在指定环境上执行一份已保存的 RPA 脚本（脚本先用 POST /scripts 建好）。",
            permission: permission::AGENT_EXECUTE,
            side_effect: true,
            parameters: schema_obj(
                json!({
                    "scriptId": prop_str("脚本 id"),
                    "windowId": prop_str("环境 id"),
                }),
                &["scriptId", "windowId"],
            ),
        },
        AgentAction {
            name: "fill_account",
            description: "把账号池里某个账号的用户名/密码填进环境的登录表单（不点提交）。",
            permission: permission::AGENT_EXECUTE,
            side_effect: true,
            parameters: schema_obj(
                json!({
                    "accountId": prop_str("账号 id"),
                    "windowId": prop_str("环境 id（必须已在运行）"),
                    "submit": {"type": "boolean", "description": "是否点击提交按钮，默认 false"},
                }),
                &["accountId", "windowId"],
            ),
        },
        AgentAction {
            name: "screenshot",
            description: "对运行中的环境截一张 PNG，落盘到 <home>/agent-shots/<windowId>/。",
            permission: permission::AGENT_EXECUTE,
            side_effect: true,
            parameters: schema_obj(
                json!({"windowId": prop_str("环境 id（必须已在运行）")}),
                &["windowId"],
            ),
        },
    ]
}

/// Go `handleAgentSchema`。
pub async fn agent_schema(State(_app): State<SharedApp>, _req: Request) -> Response {
    let actions = agent_actions();
    let tools: Vec<Value> = actions
        .iter()
        .map(|a| {
            json!({
                "name": a.name,
                "description": a.description,
                "input_schema": a.parameters,
                "permission": a.permission,
                "sideEffect": a.side_effect,
            })
        })
        .collect();
    ok(&json!({
        "version": "1.0",
        "transport": {
            "endpoint": "POST /agent/execute",
            "body": {"action": "<动作名>", "params": {"<参数>": "…"}},
            "headers": {
                "Authorization": "Bearer <api-key>",
                "X-Workspace": "<工作空间 id，可选>",
                "X-Role": "<owner|admin|operator|viewer，可选>",
            },
        },
        "model": {
            "builtin": false,
            "note": "本机不内置模型。本接口把能力以 JSON Schema 暴露出来，供外部 Agent（LLM 或脚本）调用。",
        },
        "actions": actions,
        "tools": tools,
        "count": actions.len(),
    }))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct AgentRequest {
    action: String,
    /// 显式 `"params": null` 也算没给（Go `if in.Params == nil { in.Params = map[string]any{} }`）。
    params: Option<Map<String, Value>>,
}

const AGENT_KEYS: &[&str] = &["action", "params"];

/// Go `fmt.Sprint(v)` 对 JSON 值的输出（非字符串分支）。
///
/// `agentParam` 的 `default` 分支就是它：数组 → `[a b]`，对象 → `map[k:v]`（键升序），
/// null → `<nil>`。少了这一层，`{"windowId":["a"]}` 在 Rust 侧会变成空串。
fn go_sprint(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "<nil>".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            // Go 把 JSON 数字解成 float64：整数值不带小数点（1.0 → "1"）。
            None => match n.as_f64() {
                Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => format!("{}", f as i64),
                _ => n.to_string(),
            },
        },
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(go_sprint).collect();
            format!("[{}]", parts.join(" "))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .filter_map(|k| map.get(k.as_str()).map(|v| format!("{k}:{}", go_sprint(v))))
                .collect();
            format!("map[{}]", parts.join(" "))
        }
    }
}

fn agent_param(p: &Map<String, Value>, key: &str) -> String {
    match p.get(key) {
        Some(v) => go_sprint(v),
        None => String::new(),
    }
}

fn agent_param_int(p: &Map<String, Value>, key: &str, def: i64) -> i64 {
    match p.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(def),
        _ => def,
    }
}

fn agent_param_bool(p: &Map<String, Value>, key: &str) -> bool {
    matches!(p.get(key), Some(Value::Bool(true)))
}

fn window_in_scope(app: &SharedApp, ws: &str, id: &str) -> Option<whorl_model::Window> {
    let w = app.store.get_window(id)?;
    if !whorl_model::in_workspace(&w.workspace_id, ws) {
        return None;
    }
    Some(w)
}

/// 动作失败时随 `error` 一起回给调用方的 `data`。
///
/// Go `agentResult{Action, OK: err == nil, Data: data, …}`：err 分支只补 `Error`/`OK`，
/// `data` 原样带走 —— 外部 Agent 靠 `res.data.status` 区分 partial / failed。
struct AgentFailure {
    message: String,
    data: Option<Value>,
}

impl From<String> for AgentFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            data: None,
        }
    }
}

/// Go `handleAgentExecute`：统一执行入口；动作失败用 200 + ok:false。
pub async fn agent_execute(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    let input: AgentRequest = match decode_struct(&body, AGENT_KEYS) {
        Ok(v) => v,
        Err(e) => return bad_request(format!("JSON 解析失败: {e}")),
    };
    if input.action.trim().is_empty() {
        return AppError::bad_request("action 必填（见 GET /agent/schema）").into_response();
    }
    let known = agent_actions();
    let Some(act) = known.iter().find(|a| a.name == input.action) else {
        let names: Vec<&str> = known.iter().map(|a| a.name).collect();
        return AppError::new(
            StatusCode::BAD_REQUEST,
            codes::UNKNOWN_ACTION,
            format!(
                "不认识的动作 {:?}，可用：{}",
                input.action,
                names.join(", ")
            ),
        )
        .into_response();
    };
    if let Err(e) = app.gate(&sc, act.permission) {
        return e.into_response();
    }
    let params = input.params.unwrap_or_default();
    let start = Instant::now();
    let result: Result<Value, AgentFailure> = match input.action.as_str() {
        "list_windows" => agent_list_windows(&app, &sc, &params).map_err(AgentFailure::from),
        "create_window" => agent_create_window(&app, &sc, &params).map_err(AgentFailure::from),
        "open_window" => agent_open_window(&app, &sc, &params)
            .await
            .map_err(AgentFailure::from),
        "close_window" => agent_close_window(&app, &sc, &params)
            .await
            .map_err(AgentFailure::from),
        "get_fingerprint" => agent_fingerprint(&app, &sc, &params).map_err(AgentFailure::from),
        "run_script" => agent_run_script(&app, &sc, &params).await,
        "fill_account" => agent_fill_account(&app, &sc, &params)
            .await
            .map_err(AgentFailure::from),
        "screenshot" => agent_screenshot(&app, &sc, &params)
            .await
            .map_err(AgentFailure::from),
        other => Err(AgentFailure::from(format!("不认识的动作: {other}"))),
    };
    let elapsed_ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
    ok(&agent_result_value(&input.action, result, elapsed_ms, &sc))
}

/// Go `agentResult`：统一响应体。失败也带 `data`（`omitempty` 只挡 nil）。
fn agent_result_value(
    action: &str,
    result: Result<Value, AgentFailure>,
    elapsed_ms: i64,
    sc: &crate::app::RequestScope,
) -> Value {
    let mut out = Map::new();
    out.insert("action".into(), json!(action));
    match result {
        Ok(data) => {
            out.insert("ok".into(), json!(true));
            if !data.is_null() {
                out.insert("data".into(), data);
            }
        }
        Err(failure) => {
            out.insert("ok".into(), json!(false));
            out.insert("error".into(), json!(failure.message));
            // 失败也要带 data（Go 的 `Data: data` 不分成功失败；`omitempty` 只挡 nil）。
            if let Some(data) = failure.data
                && !data.is_null()
            {
                out.insert("data".into(), data);
            }
        }
    }
    out.insert("elapsedMs".into(), json!(elapsed_ms));
    out.insert("workspace".into(), json!(sc.workspace));
    out.insert("role".into(), json!(sc.role));
    Value::Object(out)
}

fn agent_list_windows(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let status = agent_param(p, "status");
    let query = agent_param(p, "query").to_lowercase();
    let list = whorl_store::filter_windows(app.store.list_windows(), &sc.workspace);
    let mut out = Vec::new();
    for w in list {
        if !status.is_empty() && w.status != status {
            continue;
        }
        // 与 Go `withRuntime` 同源：内存 Session 优先，再读 runtime.json 的存活进程。
        let mut view = crate::wire::new_decorator(&app.store, &sc.workspace).decorate(&w);
        view.insert("status".into(), json!(w.status));
        let view = crate::runtime::with_runtime(app, view, &w);
        let running = view
            .get("running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let port = view.get("port").and_then(Value::as_i64).unwrap_or(0);
        let st = view
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !query.is_empty() {
            let hay = format!("{} {} {}", w.name, w.remark, w.user_agent).to_lowercase();
            if !hay.contains(&query) {
                continue;
            }
        }
        out.push(json!({
            "id": w.id, "name": w.name, "status": st,
            "running": running, "port": port,
            "osType": w.os_type, "groupId": w.group_id, "proxyId": w.proxy_id,
            "lastOpenAt": w.last_open_at,
        }));
    }
    Ok(json!({"items": out, "total": out.len(), "workspace": sc.workspace}))
}

fn agent_create_window(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let name = agent_param(p, "name").trim().to_string();
    if name.is_empty() {
        return Err("name 必填".to_string());
    }
    let count = agent_param_int(p, "count", 1).clamp(1, 50);
    let mut os_type = agent_param(p, "osType");
    if os_type.is_empty() {
        os_type = whorl_model::os_type::WINDOWS.to_string();
    }
    let ws = sc.workspace.clone();
    let now = whorl_model::now_millis();
    let seed_param = agent_param_int(p, "seed", 0);
    let mut pending: Vec<whorl_model::Window> = Vec::with_capacity(count as usize);
    for i in 0..count {
        let mut win = whorl_model::defaults::default_window_fingerprint(&os_type);
        win.name = if count > 1 {
            format!("{name}-{:02}", i + 1)
        } else {
            name.clone()
        };
        win.plugin_id = Vec::new();
        let seed = if seed_param != 0 {
            seed_param
        } else {
            now.saturating_add(i.saturating_mul(7919))
        };
        win.seed = seed;
        let fp = whorl_fpgen::generate(&win.os_type, seed);
        whorl_fpgen::apply(&mut win, &fp);
        let tz = agent_param(p, "timezone");
        if !tz.is_empty() {
            win.timezone = tz;
        }
        let px = agent_param(p, "proxyId");
        if !px.is_empty() {
            win.proxy_id = px;
        }
        win.normalize_defaults();
        if let Err(e) = win.validate() {
            return Err(format!("参数不合法: {e}"));
        }
        win.workspace_id = ws.clone();
        pending.push(win);
    }
    let created = app
        .store
        .add_windows_quota(&ws, pending)
        .map_err(|e| e.to_string())?;
    let items: Vec<Value> = created
        .iter()
        .map(|w| {
            json!({
                "id": w.id, "name": w.name, "seed": w.seed, "osType": w.os_type,
                "timezone": w.timezone, "status": w.status, "workspaceId": w.workspace_id,
            })
        })
        .collect();
    Ok(json!({"items": items, "total": items.len()}))
}

async fn agent_open_window(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let id = agent_param(p, "windowId");
    if id.is_empty() {
        return Err("windowId 必填".to_string());
    }
    let win =
        window_in_scope(app, &sc.workspace, &id).ok_or_else(|| format!("窗口不存在: {id}"))?;
    if app.runtime().session(&id).is_some() {
        return Err(format!("窗口已在运行: {id}"));
    }
    let px = crate::workspaces::proxy_of_window(app, &win);
    let start_port = app.store.settings().start_port;
    let req = crate::runtime::OpenRequest {
        window: win,
        proxy: px,
        headless: true,
        display: String::new(),
        start_port,
        route: None,
        script: String::new(),
        proxy_context: true,
        debug_cdp: app.debug_cdp,
    };
    let sess = match tokio::time::timeout(Duration::from_secs(45), app.runtime().open(req)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(e.message()),
        Err(_) => return Err("操作超时（CDP 端口无响应或环境未启动）".to_string()),
    };
    let now = whorl_model::now_millis();
    let _ = app.store.patch_window(&id, |w| {
        w.status = whorl_model::status::RUNNING.to_string();
        w.last_open_at = now;
    });
    Ok(json!({
        "windowId": sess.window_id,
        "pid": sess.pid,
        "port": sess.port,
        "version": sess.version,
        "injectionMode": sess.injection_mode,
        "cdp": (sess.port > 0).then(|| format!("http://127.0.0.1:{}/json/version", sess.port)),
    }))
}

async fn agent_close_window(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let id = agent_param(p, "windowId");
    if id.is_empty() {
        return Err("windowId 必填".to_string());
    }
    if window_in_scope(app, &sc.workspace, &id).is_none() {
        return Err(format!("窗口不存在: {id}"));
    }
    let was_running = app.runtime().session(&id).is_some();
    if let Err(e) = app.runtime().close(&id).await
        && was_running
    {
        return Err(e.message());
    }
    let _ = app.store.patch_window(&id, |w| {
        w.status = whorl_model::status::IDLE.to_string();
    });
    Ok(json!({"windowId": id, "closed": true, "wasRunning": was_running}))
}

fn agent_fingerprint(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let id = agent_param(p, "windowId");
    let win =
        window_in_scope(app, &sc.workspace, &id).ok_or_else(|| format!("窗口不存在: {id}"))?;
    let view = crate::wire::decorate_one(&app.store, &win);
    let screen = view.get("expectedScreen").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "windowId": win.id,
        "name": win.name,
        "seed": win.seed,
        "osType": win.os_type,
        "userAgent": win.user_agent,
        "screen": screen,
        "cpu": win.device_cpu,
        "memory": win.device_memory,
        "timezone": win.timezone,
        "language": win.language_view,
        "webRtc": win.web_rtc,
        "canvasSeed": win.canvas_seed,
        "cookieSeed": win.cookie_seed,
        "webgl": {"vendor": win.web_gl_firm, "renderer": win.web_gl_version},
    }))
}

async fn agent_run_script(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, AgentFailure> {
    let script_id = agent_param(p, "scriptId");
    let window_id = agent_param(p, "windowId");
    if script_id.is_empty() || window_id.is_empty() {
        return Err(AgentFailure::from(
            "scriptId 与 windowId 都必填".to_string(),
        ));
    }
    let script = app
        .store
        .get_script(&script_id)
        .ok_or_else(|| AgentFailure::from(format!("脚本不存在: {script_id}")))?;
    if window_in_scope(app, &sc.workspace, &window_id).is_none() {
        return Err(AgentFailure::from(format!("窗口不存在: {window_id}")));
    }
    // 校验顺序对齐 Go `agentRunScript`：先判环境在不在跑，再判脚本有没有步骤。
    let sess = crate::runtime::live_session(app, &window_id)
        .await
        .ok_or_else(|| {
            AgentFailure::from(format!("环境 {window_id} 未在运行（先 open_window）"))
        })?;
    if script.steps.is_empty() {
        return Err(AgentFailure::from("脚本没有步骤".to_string()));
    }
    crate::runtime::check_port_owner_for(&sess, "执行脚本")
        .map_err(|e| AgentFailure::from(e.message))?;
    let port = sess.port;
    let home = app.home().to_string_lossy().into_owned();
    let shot_dir = std::path::Path::new(&home)
        .join("agent-shots")
        .join(&window_id)
        .to_string_lossy()
        .into_owned();
    let mut runner = Runner::new(i32::from(port));
    runner.screenshot_dir = shot_dir;
    let (_tx, cancel) = tokio::sync::watch::channel(false);
    let run = tokio::time::timeout(
        Duration::from_secs(120),
        runner.run(cancel, &script, &window_id),
    )
    .await
    .unwrap_or_else(|_| {
        (
            whorl_model::run_status::FAILED.to_string(),
            "操作超时（CDP 端口无响应或环境未启动）".to_string(),
        )
    });
    let (status, err_msg) = run;
    let mut out = Map::new();
    out.insert("scriptId".into(), json!(script_id));
    out.insert("windowId".into(), json!(window_id));
    out.insert("status".into(), json!(status));
    if !err_msg.is_empty() {
        out.insert("error".into(), json!(err_msg));
    }
    match status.as_str() {
        whorl_model::run_status::SUCCESS => Ok(Value::Object(out)),
        // 非 success 终态：`data` 照样回（scriptId / windowId / status / error），
        // `ok:false` + `error` 只是让外部 Agent 停手。
        whorl_model::run_status::PARTIAL => Err(AgentFailure {
            message: format!("脚本部分失败: {err_msg}"),
            data: Some(Value::Object(out)),
        }),
        _ => Err(AgentFailure {
            message: format!("脚本执行未成功: {status} {err_msg}"),
            data: Some(Value::Object(out)),
        }),
    }
}

async fn agent_fill_account(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let account_id = agent_param(p, "accountId");
    let window_id = agent_param(p, "windowId");
    if account_id.is_empty() || window_id.is_empty() {
        return Err("accountId 与 windowId 都必填".to_string());
    }
    let acc = app
        .store
        .get_account(&account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    if acc.password.is_empty() {
        return Err(format!("账号 {account_id} 没有保存密码"));
    }
    if window_in_scope(app, &sc.workspace, &window_id).is_none() {
        return Err(format!("窗口不存在: {window_id}"));
    }
    let sess = crate::runtime::live_session(app, &window_id)
        .await
        .ok_or_else(|| format!("环境 {window_id} 未在运行（先 open_window）"))?;
    crate::runtime::check_port_owner_for(&sess, "账号填表").map_err(|e| e.message)?;
    let port = sess.port;
    let opts = FillOptions {
        window_id: window_id.clone(),
        account: acc,
        submit: agent_param_bool(p, "submit"),
        timeout: Duration::from_secs(30),
        ..FillOptions::default()
    };
    let res = tokio::time::timeout(
        Duration::from_secs(30),
        whorl_rpa::fill(None, i32::from(port), opts),
    )
    .await
    .map_err(|_| "操作超时（CDP 端口无响应或环境未启动）".to_string())?
    .map_err(|e| e.to_string())?;
    Ok(val(&res))
}

async fn agent_screenshot(
    app: &SharedApp,
    sc: &crate::app::RequestScope,
    p: &Map<String, Value>,
) -> Result<Value, String> {
    let window_id = agent_param(p, "windowId");
    if window_id.is_empty() {
        return Err("windowId 必填".to_string());
    }
    if window_in_scope(app, &sc.workspace, &window_id).is_none() {
        return Err(format!("窗口不存在: {window_id}"));
    }
    // 校验顺序对齐 Go `agentScreenshot`：先判环境在不在跑，再建截图目录。
    let sess = crate::runtime::live_session(app, &window_id)
        .await
        .ok_or_else(|| format!("环境 {window_id} 未在运行（先 open_window）"))?;
    crate::runtime::check_port_owner_for(&sess, "截图").map_err(|e| e.message)?;
    let home = app.home().to_string_lossy().into_owned();
    let dir = std::path::Path::new(&home)
        .join("agent-shots")
        .join(&window_id)
        .to_string_lossy()
        .into_owned();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建截图目录失败: {e}"))?;
    let port = sess.port;
    let sess = CaptureSession {
        port: i32::from(port),
        window_id: window_id.clone(),
    };
    let path = whorl_rpa::capture_png(Some(&sess), &dir)
        .await
        .map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    Ok(json!({"windowId": window_id, "path": path, "bytes": size}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_null_and_missing_both_decode_to_empty() {
        for body in [
            &b"{\"action\":\"list_windows\",\"params\":null}"[..],
            &b"{\"action\":\"list_windows\"}"[..],
        ] {
            let input: AgentRequest = decode_struct(body, AGENT_KEYS).expect("decode");
            assert_eq!(input.action, "list_windows");
            assert!(input.params.unwrap_or_default().is_empty());
        }
        // 空 body 等价 `{}`（Go `readJSON` 提前返回）：params 空、action 空。
        let input: AgentRequest = decode_struct(b"", AGENT_KEYS).expect("decode");
        assert_eq!(input.action, "");
        assert!(input.params.unwrap_or_default().is_empty());
        let input: AgentRequest =
            decode_struct(b"{\"action\":\"x\",\"params\":{\"a\":\"b\"}}", AGENT_KEYS)
                .expect("decode");
        assert_eq!(
            input.params.as_ref().and_then(|p| p.get("a")),
            Some(&json!("b"))
        );
        // 非对象 params 仍是 400（Go `map[string]any` 反序列化失败）。
        assert!(
            decode_struct::<AgentRequest>(b"{\"action\":\"x\",\"params\":\"s\"}", AGENT_KEYS)
                .is_err()
        );
    }

    #[test]
    fn go_sprint_matches_fmt_sprint() {
        assert_eq!(go_sprint(&json!("s")), "s");
        assert_eq!(go_sprint(&json!(null)), "<nil>");
        assert_eq!(go_sprint(&json!(true)), "true");
        assert_eq!(go_sprint(&json!(12)), "12");
        assert_eq!(go_sprint(&json!(1.0)), "1");
        assert_eq!(go_sprint(&json!(1.5)), "1.5");
        assert_eq!(go_sprint(&json!(["a"])), "[a]");
        assert_eq!(go_sprint(&json!(["a", 1, null])), "[a 1 <nil>]");
        assert_eq!(go_sprint(&json!({"b": 2, "a": ["x"]})), "map[a:[x] b:2]");
        let mut p = Map::new();
        p.insert("windowId".into(), json!(["a"]));
        assert_eq!(agent_param(&p, "windowId"), "[a]");
        assert_eq!(agent_param(&p, "missing"), "");
    }

    #[test]
    fn failure_carries_data() {
        let sc = crate::app::RequestScope::default();
        let failed = agent_result_value(
            "run_script",
            Err(AgentFailure {
                message: "脚本部分失败: 第 2 步超时".to_string(),
                data: Some(
                    json!({"scriptId": "scr_1", "windowId": "win_1", "status": "partial", "error": "第 2 步超时"}),
                ),
            }),
            7,
            &sc,
        );
        assert_eq!(failed["ok"], json!(false));
        assert_eq!(failed["error"], json!("脚本部分失败: 第 2 步超时"));
        assert_eq!(failed["data"]["status"], json!("partial"));
        assert_eq!(failed["data"]["scriptId"], json!("scr_1"));
        assert_eq!(failed["elapsedMs"], json!(7));
        // 没有 data 的失败不带 data 键（Go `omitempty`）。
        let plain = agent_result_value(
            "run_script",
            Err(AgentFailure::from("脚本不存在: x".to_string())),
            0,
            &sc,
        );
        assert!(plain.get("data").is_none());
        let okv = agent_result_value("list_windows", Ok(json!({"total": 0})), 1, &sc);
        assert_eq!(okv["ok"], json!(true));
        assert_eq!(okv["data"]["total"], json!(0));
    }
}
