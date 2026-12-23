//! 响应级 golden：重放 Go `TestExportGoldenResponses` 导出的步骤表，逐条比对
//! 「状态码 + 错误码 + 响应体」。
//!
//! 夹具来源（**必须来自 Go**，不许用 `WHORL_GOLDEN_UPDATE` 自产自比）：
//!
//! ```text
//! $env:WHORL_GOLDEN_OUT='F:/Projects/github/whorl/app/core-rs/crates/whorl-server/testdata'
//! go test ./internal/server -run TestExportGoldenResponses -count=1
//! ```
//!
//! 口径与 Go 侧逐字对齐：
//! - 每个 scenario 一台全新的 `new_test_server()`（临时 home、`X-Role` 打开、
//!   `kernel_path = /x/chrome`，与 Go `newGoldenCtx` 同参）；
//! - 步骤按 `index.json` 的顺序重放，前一步响应里的 id 用 `{{var}}` 引用；
//! - 易变值（生成 id、epoch 毫秒、RFC3339 时间、临时 home 路径）在比对前按
//!   与 Go 完全相同的规则掩码；
//! - 每条步骤一个独立测试（`golden_tests!` 宏），单条分歧只挂那一条，
//!   不会把整批拖下水。

mod common;

use std::collections::HashMap;

use axum::http::Method;
use common::{Resp, new_test_server, send, testdata_dir};
use serde_json::{Map, Value, json};

/// 生成「每条步骤一个测试」+ 覆盖清单（`index_steps_are_covered` 用它防漂移）。
///
/// 第四个可选参数是 `#[ignore = "原因"]`：某条步骤在 Rust 侧与 Go 夹具真值不一致、
/// 而按约束又不能改生产代码时，只挂这一条（夹具仍留在仓库里当证据）。
macro_rules! golden_tests {
    ($( ($fn_name:ident, $scenario:literal, $step:literal $(, $reason:literal)?) ),* $(,)?) => {
        const COVERED: &[(&str, &str)] = &[ $( ($scenario, $step) ),* ];

        $(
            #[tokio::test]
            $( #[ignore = $reason] )?
            async fn $fn_name() {
                replay_and_check($scenario, $step).await;
            }
        )*
    };
}

golden_tests! {
    (core_health_public, "core", "health_public"),
    (core_openapi_public, "core", "openapi_public"),
    (core_unauthorized_no_key, "core", "unauthorized_no_key"),
    (core_unauthorized_wrong_key, "core", "unauthorized_wrong_key"),
    (core_create_window_shape_both, "core", "create_window_shape_both"),
    (core_create_window_shape_items, "core", "create_window_shape_items"),
    (core_create_window_shape_single, "core", "create_window_shape_single"),
    (core_create_window_invalid_os, "core", "create_window_invalid_os"),
    (core_window_not_found, "core", "window_not_found"),
    (core_create_proxy, "core", "create_proxy"),
    (core_create_group, "core", "create_group"),
    (core_create_account, "core", "create_account"),
    (core_accounts_batch_default_platform, "core", "accounts_batch_default_platform"),
    (core_accounts_batch_invalid_platform, "core", "accounts_batch_invalid_platform"),
    (core_create_script, "core", "create_script"),
    (core_script_run_no_running_window, "core", "script_run_no_running_window"),
    (core_create_workspace, "core", "create_workspace"),
    (core_create_member, "core", "create_member"),
    (core_cross_workspace_get_is_404, "core", "cross_workspace_get_is_404"),
    (core_cross_workspace_delete_is_404, "core", "cross_workspace_delete_is_404"),
    (core_quota_put, "core", "quota_put"),
    (core_quota_first_window_ok, "core", "quota_first_window_ok"),
    (core_quota_exceeded, "core", "quota_exceeded"),
    (core_fill_window_not_running, "core", "fill_window_not_running"),
    (core_verify_in_progress, "core", "verify_in_progress"),
    (core_method_not_allowed_settings, "core", "method_not_allowed_settings"),
    (core_method_not_allowed_health, "core", "method_not_allowed_health"),
    (core_unknown_path, "core", "unknown_path"),
    (core_role_viewer_create_window_forbidden, "core", "role_viewer_create_window_forbidden"),
    (core_role_operator_create_window_ok, "core", "role_operator_create_window_ok"),
    (core_role_operator_put_settings_forbidden, "core", "role_operator_put_settings_forbidden"),
    (core_role_admin_put_quota_ok, "core", "role_admin_put_quota_ok"),
    (core_mail_config_post, "core", "mail_config_post"),
    (core_mail_config_get, "core", "mail_config_get"),
    (runtime_record_create_window, "runtime_record", "create_window"),
    (runtime_record_verify_already_running, "runtime_record", "verify_already_running"),
}

/// `index.json` 里登记的步骤必须都有对应的测试（新增导出步骤时这里会失败）。
#[test]
fn index_steps_are_covered() {
    let dir = testdata_dir();
    let index = whorl_golden::load_json(&dir, "server/responses/index.json");
    let mut want: Vec<(String, String)> = Vec::new();
    for sc in index["scenarios"].as_array().expect("scenarios") {
        let name = sc["name"].as_str().expect("scenario name").to_string();
        for st in sc["steps"].as_array().expect("steps") {
            if op_of(st) != "request" {
                continue;
            }
            want.push((
                name.clone(),
                st["name"].as_str().expect("step name").to_string(),
            ));
        }
    }
    let mut have: Vec<(String, String)> = COVERED
        .iter()
        .map(|(s, st)| ((*s).to_string(), (*st).to_string()))
        .collect();
    want.sort();
    have.sort();
    assert_eq!(want, have, "index.json 的步骤与 golden_tests! 清单不一致");
}

/// Go 侧 `op` 没有 omitempty：普通请求步骤导出的是空串，这里归一成 `request`。
fn op_of(v: &Value) -> &str {
    match v["op"].as_str() {
        Some("") | None => "request",
        Some(other) => other,
    }
}

/// 一个步骤的请求规格（来自 `index.json`）。
struct Step {
    name: String,
    op: String,
    method: String,
    path: String,
    auth: String,
    headers: Vec<(String, String)>,
    body: Option<Value>,
    capture: Vec<(String, Vec<Value>)>,
    lock_of: String,
    record: Option<Value>,
    project: String,
}

fn parse_step(v: &Value) -> Step {
    let headers = v["headers"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, val)| (k.clone(), val.as_str().unwrap_or_default().to_string()))
                .collect()
        })
        .unwrap_or_default();
    let capture = v["capture"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, val)| (k.clone(), val.as_array().cloned().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default();
    Step {
        name: v["name"].as_str().unwrap_or_default().to_string(),
        op: op_of(v).to_string(),
        method: v["method"].as_str().unwrap_or_default().to_string(),
        path: v["path"].as_str().unwrap_or_default().to_string(),
        auth: v["auth"].as_str().unwrap_or("key").to_string(),
        headers,
        body: if v.get("body").is_some_and(|b| !b.is_null()) {
            Some(v["body"].clone())
        } else {
            None
        },
        capture,
        lock_of: v["lockOf"].as_str().unwrap_or_default().to_string(),
        record: v.get("record").cloned().filter(|r| !r.is_null()),
        project: v["project"].as_str().unwrap_or_default().to_string(),
    }
}

/// 重放 scenario 到目标步骤并比对（前面的步骤只跑不比对，保证状态一致）。
async fn replay_and_check(scenario: &str, step_name: &str) {
    let dir = testdata_dir();
    let index = whorl_golden::load_json(&dir, "server/responses/index.json");
    let sc = index["scenarios"]
        .as_array()
        .expect("scenarios")
        .iter()
        .find(|s| s["name"].as_str() == Some(scenario))
        .unwrap_or_else(|| panic!("index.json 里没有 scenario {scenario}"));
    let steps: Vec<Step> = sc["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(parse_step)
        .collect();
    assert!(
        steps.iter().any(|s| s.name == step_name),
        "scenario {scenario} 里没有步骤 {step_name}"
    );

    let s = new_test_server();
    let home = s.app.home().to_string_lossy().to_string();
    let mut ctx = Ctx {
        scenario: scenario.to_string(),
        vars: HashMap::new(),
        dyn_ids: Vec::new(),
        guards: HashMap::new(),
        home,
    };

    for st in &steps {
        match st.op.as_str() {
            "request" => {
                let entry = ctx.do_request(&s, st).await;
                if st.name == step_name {
                    let file = format!("server/responses/{scenario}__{step_name}.json");
                    whorl_golden::assert_json(&dir, &file, &entry);
                    return;
                }
            }
            "holdVerifyLock" => {
                let id = ctx.expand(&st.lock_of);
                let guard = s
                    .app
                    .verify_locks()
                    .try_lock(&id)
                    .unwrap_or_else(|| panic!("首次取 verify 锁应成功: {id}"));
                ctx.guards.insert(id, guard);
            }
            "releaseVerifyLock" => {
                let id = ctx.expand(&st.lock_of);
                ctx.guards.remove(&id);
            }
            "writeRuntimeRecord" => {
                ctx.write_record(st);
            }
            other => panic!("未知 op {other}"),
        }
    }
    panic!("步骤 {step_name} 未执行");
}

struct Ctx {
    scenario: String,
    vars: HashMap<String, String>,
    dyn_ids: Vec<String>,
    guards: HashMap<String, tokio::sync::OwnedMutexGuard<()>>,
    home: String,
}

impl Ctx {
    fn expand(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (k, v) in &self.vars {
            out = out.replace(&format!("{{{{{k}}}}}"), v);
        }
        out
    }

    fn write_record(&self, st: &Step) {
        let rec = st.record.as_ref().expect("writeRuntimeRecord 缺 record");
        let field = |k: &str| rec[k].as_str().unwrap_or_default().to_string();
        let record = whorl_launcher::RuntimeRecord {
            window_id: self.expand(&field("windowId")),
            pid: rec["pid"].as_i64().unwrap_or_default(),
            port: rec["port"].as_i64().unwrap_or_default(),
            version: field("version"),
            user_data_dir: self.expand(&field("userDataDir")),
            log_path: self.expand(&field("logPath")),
            headless: rec["headless"].as_bool().unwrap_or(false),
            started_at: rec["startedAt"].as_i64().unwrap_or_default(),
            args: vec!["--headless=new".to_string()],
            injection_lost: false,
            injection_mode: String::new(),
        };
        whorl_launcher::runtime::put_runtime(&self.home, &record).expect("写 runtime 记录");
    }

    async fn do_request(&mut self, s: &common::TestServer, st: &Step) -> Value {
        let path = self.expand(&st.path);
        let method = Method::from_bytes(st.method.as_bytes()).expect("method");
        let key = match st.auth.as_str() {
            "none" => None,
            "wrong" => Some("wrong-key".to_string()),
            _ => Some(s.key.clone()),
        };
        let hdr_owned: Vec<(String, String)> = st
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), self.expand(v)))
            .collect();
        let hdrs: Vec<(&str, &str)> = hdr_owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let r = send(
            &s.router,
            method,
            &path,
            key.as_deref(),
            &hdrs,
            st.body.clone(),
        )
        .await;

        let (parsed, is_json) = match serde_json::from_str::<Value>(&r.raw) {
            Ok(v) => (v, true),
            Err(_) => (json!({ "__text__": r.raw }), false),
        };
        if is_json {
            for (name, segs) in &st.capture {
                let v = walk(&parsed, segs);
                let id = v
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| panic!("capture {name} 不是非空字符串（实际 {v}）"))
                    .to_string();
                self.vars.insert(name.clone(), id.clone());
                self.dyn_ids.push(id);
            }
        } else {
            assert!(st.capture.is_empty(), "响应不是 JSON，无法 capture");
        }

        let projected = if st.project == "openapi" && is_json {
            openapi_projection(&parsed)
        } else {
            parsed.clone()
        };
        let body = self.mask("", &projected);

        json!({
            "scenario": self.scenario,
            "step": st.name,
            "method": st.method,
            "path": st.path,
            "status": r.code(),
            "errorCode": err_code(&parsed),
            "headers": headers_of(&r),
            "body": body,
        })
    }

    fn mask_string(&self, s: &str) -> String {
        let mut out = s.to_string();
        for id in &self.dyn_ids {
            if !id.is_empty() {
                out = out.replace(id.as_str(), "<id>");
            }
        }
        if looks_timestamp(&out) {
            return "<ts>".to_string();
        }
        if !self.home.is_empty() {
            out = out.replace(self.home.as_str(), "<home>");
        }
        out
    }

    fn mask(&self, key: &str, v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut out = Map::new();
                for (k, val) in m {
                    out.insert(k.clone(), self.mask(k, val));
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(|val| self.mask(key, val)).collect()),
            Value::String(t) => {
                if is_id_key(key) && !t.is_empty() && t != "default" {
                    return Value::String("<id>".to_string());
                }
                Value::String(self.mask_string(t))
            }
            Value::Number(n) => {
                let Some(f) = n.as_f64() else {
                    return v.clone();
                };
                if f.abs() >= 1e12 {
                    return Value::String("<ts>".to_string());
                }
                // 数值按值比：0 与 0.0 等价（Rust 的 expectedScreen.devicePixelRatio 是
                // f64，Go 侧是 int，文本不同但值相同）。
                if f.fract() == 0.0 && f.abs() < 9e15 {
                    return Value::Number(serde_json::Number::from(f as i64));
                }
                v.clone()
            }
            other => other.clone(),
        }
    }
}

fn is_id_key(k: &str) -> bool {
    matches!(
        k,
        "id" | "windowId"
            | "windowIds"
            | "proxyId"
            | "groupId"
            | "scriptId"
            | "accountId"
            | "workspaceId"
            | "memberId"
            | "runId"
            | "deleted"
    )
}

fn headers_of(r: &Resp) -> Value {
    json!({
        "content-type": r.header("content-type"),
        "retry-after": r.header("retry-after"),
        "allow": r.header("allow"),
        "x-whorl-not-implemented": r.header("x-whorl-not-implemented"),
    })
}

fn err_code(v: &Value) -> String {
    v.get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// 按 segments（字符串=对象键，数字=数组下标）取子值。
fn walk(v: &Value, segs: &[Value]) -> Value {
    let mut cur = v.clone();
    for seg in segs {
        cur = match seg {
            Value::String(k) => match cur.get(k) {
                Some(next) => next.clone(),
                None => return Value::Null,
            },
            Value::Number(n) => {
                let idx = n.as_u64().unwrap_or_default() as usize;
                match cur.get(idx) {
                    Some(next) => next.clone(),
                    None => return Value::Null,
                }
            }
            _ => return Value::Null,
        };
    }
    cur
}

/// 与 Go `goldenOpenAPIProjection` 同口径：只留 openapi/info + paths、schemas 的键名与条数。
fn openapi_projection(v: &Value) -> Value {
    let Some(m) = v.as_object() else {
        return v.clone();
    };
    let mut out = Map::new();
    if let Some(p) = m.get("openapi") {
        out.insert("openapi".into(), p.clone());
    }
    if let Some(info) = m.get("info") {
        out.insert("info".into(), info.clone());
    }
    if let Some(paths) = m.get("paths").and_then(Value::as_object) {
        let mut keys: Vec<String> = paths.keys().cloned().collect();
        keys.sort();
        out.insert("pathKeys".into(), json!(keys));
        out.insert("pathCount".into(), json!(paths.len()));
    }
    if let Some(schemas) = m
        .get("components")
        .and_then(Value::as_object)
        .and_then(|c| c.get("schemas"))
        .and_then(Value::as_object)
    {
        let mut keys: Vec<String> = schemas.keys().cloned().collect();
        keys.sort();
        out.insert("schemaKeys".into(), json!(keys));
        out.insert("schemaCount".into(), json!(schemas.len()));
    }
    Value::Object(out)
}

/// 与 Go `goldenLooksTimestamp` 同口径：前 19 个字符形如 `2026-12-21T14:13:02`。
fn looks_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 19 {
        return false;
    }
    for (i, c) in b.iter().take(19).enumerate() {
        let ok = match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        };
        if !ok {
            return false;
        }
    }
    true
}
