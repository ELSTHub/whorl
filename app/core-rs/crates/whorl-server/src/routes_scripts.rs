//! 脚本与运行（Go `rpa.go`）：脚本 CRUD、异步执行、增量日志与取消。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use whorl_model::{Script, Step, action, run_status};
use whorl_rpa::{LogCallback, Runner};

use crate::app::SharedApp;
use crate::error::{AppError, codes};
use crate::util::{decode_struct, json_response, ok, path_segment, query_get, read_body};

fn hub() -> &'static Mutex<HashMap<String, watch::Sender<bool>>> {
    static HUB: OnceLock<Mutex<HashMap<String, watch::Sender<bool>>>> = OnceLock::new();
    HUB.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_terminal(status: &str) -> bool {
    matches!(
        status,
        run_status::SUCCESS | run_status::FAILED | run_status::PARTIAL | run_status::CANCELLED
    )
}

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::STORE_ERROR,
        e.to_string(),
    )
}

fn parse_err(e: impl std::fmt::Display) -> AppError {
    AppError::bad_request(format!("JSON 解析失败: {e}"))
}

fn validate_steps(steps: &[Step]) -> Vec<String> {
    let mut problems = Vec::new();
    for (i, st) in steps.iter().enumerate() {
        let n = i + 1;
        if !whorl_model::valid_action(&st.action) {
            problems.push(format!("第 {n} 步动作不支持: {}", st.action));
            continue;
        }
        match st.action.as_str() {
            action::NAVIGATE => {
                if st.url.trim().is_empty() && st.value.trim().is_empty() {
                    problems.push(format!("第 {n} 步 navigate 缺 URL"));
                }
            }
            action::CLICK | action::TYPE if st.selector.trim().is_empty() => {
                problems.push(format!("第 {n} 步 {} 缺 selector", st.action));
            }
            action::EVAL | action::ASSERT
                if st.value.trim().is_empty() && st.selector.trim().is_empty() =>
            {
                problems.push(format!("第 {n} 步 {} 缺表达式", st.action));
            }
            _ => {}
        }
    }
    problems
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ScriptInput {
    name: String,
    description: String,
    steps: Option<Vec<Step>>,
    #[serde(rename = "onError")]
    on_error: String,
}

const SCRIPT_INPUT_KEYS: &[&str] = &["name", "description", "steps", "onError"];

async fn read_json<T: Default + serde::de::DeserializeOwned>(
    req: Request,
    keys: &'static [&'static str],
) -> Result<T, AppError> {
    let body = read_body(req).await.map_err(parse_err)?;
    decode_struct(&body, keys).map_err(parse_err)
}

/// `GET /scripts`。
pub async fn list_scripts(State(app): State<SharedApp>, _req: Request) -> Response {
    let items = app.store.list_scripts();
    ok(&json!({"items": items, "total": items.len()}))
}

/// `POST /scripts`。
pub async fn create_script(State(app): State<SharedApp>, req: Request) -> Response {
    let input: ScriptInput = match read_json(req, SCRIPT_INPUT_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if input.name.trim().is_empty() {
        return AppError::invalid("name 不能为空").into_response();
    }
    let Some(steps) = input.steps else {
        return AppError::invalid("steps 不能为空").into_response();
    };
    if steps.is_empty() {
        return AppError::invalid("steps 不能为空").into_response();
    }
    let problems = validate_steps(&steps);
    if !problems.is_empty() {
        return AppError::invalid(problems.join("；")).into_response();
    }
    let script = Script {
        name: input.name,
        description: input.description,
        steps,
        on_error: input.on_error,
        ..Script::default()
    };
    match app.store.add_script(script) {
        Ok(saved) => json_response(StatusCode::CREATED, &crate::util::val(&saved)),
        Err(e) => store_err(e).into_response(),
    }
}

/// `GET /scripts/{id}`。
pub async fn get_script(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match app.store.get_script(&id) {
        Some(s) => ok(&crate::util::val(&s)),
        None => AppError::not_found(format!("脚本不存在: {id}")).into_response(),
    }
}

/// `PUT /scripts/{id}`。
pub async fn update_script(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(mut old) = app.store.get_script(&id) else {
        return AppError::not_found(format!("脚本不存在: {id}")).into_response();
    };
    let input: ScriptInput = match read_json(req, SCRIPT_INPUT_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if let Some(steps) = &input.steps {
        let problems = validate_steps(steps);
        if !problems.is_empty() {
            return AppError::invalid(problems.join("；")).into_response();
        }
    }
    if !input.name.trim().is_empty() {
        old.name = input.name;
    }
    old.description = input.description;
    if let Some(steps) = input.steps {
        old.steps = steps;
    }
    old.on_error = input.on_error;
    if let Err(e) = app.store.put_script(old) {
        return store_err(e).into_response();
    }
    match app.store.get_script(&id) {
        Some(updated) => ok(&crate::util::val(&updated)),
        None => AppError::not_found(format!("脚本不存在: {id}")).into_response(),
    }
}

/// `DELETE /scripts/{id}`。
pub async fn delete_script(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match app.store.delete_script(&id) {
        Err(e) => store_err(e).into_response(),
        Ok(false) => AppError::not_found(format!("脚本不存在: {id}")).into_response(),
        Ok(true) => ok(&json!({"deleted": id})),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RunInput {
    #[serde(rename = "windowIds")]
    window_ids: Option<Vec<String>>,
    #[serde(rename = "windowId")]
    window_id: String,
}

const RUN_INPUT_KEYS: &[&str] = &["windowIds", "windowId"];

/// 端口归属检查（Go `launcher.CheckPortOwner`）：查不到监听者不报错；
/// 零 CDP（`port <= 0`）直接拒绝，避免拨端口 0。
pub(crate) fn check_port_owner(port: i64, pid: i64) -> Result<(), String> {
    if port <= 0 {
        return Err(crate::runtime::cdp_unavailable_message("RPA 运行"));
    }
    if pid <= 2 {
        return Ok(());
    }
    let Ok(p) = u16::try_from(port) else {
        return Ok(());
    };
    if let Some(actual) = whorl_proc::port_owner_pid(p)
        && i64::from(actual) != pid
    {
        return Err(format!(
            "port_owner_mismatch: 端口 {port} 的监听者是 pid {actual}，不是本环境记录的 pid {pid}（拒绝读回/写页面，避免跨环境串台）"
        ));
    }
    Ok(())
}

fn summarize_problems(list: &[serde_json::Value]) -> String {
    if list.is_empty() {
        return "（未指定环境）".to_string();
    }
    list.iter()
        .map(|p| {
            format!(
                "{}: {}",
                p["windowId"].as_str().unwrap_or(""),
                p["reason"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("；")
}

/// 单次 RPA 运行的整体超时：某步 CDP 永不返回时，任务必须自己收尾，
/// 否则 hub 条目与 `run.status` 会永久停在 running。
const RUN_TIMEOUT: Duration = Duration::from_secs(1800);
/// 超时收尾时写进 `run.error` 的文案。
const RUN_TIMEOUT_MSG: &str = "执行超时（30 分钟）";

/// 「这个环境真的在跑吗」：内存 Session 优先（Go `s.liveSession`：判活 + 死会话就地回收），
/// 内存里没有时回退 `runtime.json` 的存活记录（CLI `open --detach` / serve 重启接管前的窗口）。
///
/// 返回 `(port, pid)`，给端口归属校验与 `launch_run` 用。
async fn live_session_for_run(app: &SharedApp, wid: &str) -> Option<(i64, i64)> {
    if let Some(sess) = crate::runtime::live_session(app, wid).await {
        return Some((i64::from(sess.port), i64::from(sess.pid)));
    }
    let rec = whorl_launcher::runtime::get_runtime(app.home().to_string_lossy().as_ref(), wid)?;
    if rec.pid > 2 && u32::try_from(rec.pid).is_ok_and(whorl_proc::is_alive) {
        return Some((rec.port, rec.pid));
    }
    None
}

/// `POST /scripts/{id}/run`：每个存活环境建一条 pending 记录，随后后台执行。
pub async fn run_script(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(script) = app.store.get_script(&id) else {
        return AppError::not_found(format!("脚本不存在: {id}")).into_response();
    };
    let input: RunInput = match read_json(req, RUN_INPUT_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mut ids = input.window_ids.unwrap_or_default();
    if !input.window_id.is_empty() {
        ids.push(input.window_id);
    }
    if ids.is_empty() {
        return AppError::invalid("需要 windowIds（至少一个环境）").into_response();
    }
    if script.steps.is_empty() {
        return AppError::invalid("脚本没有步骤").into_response();
    }
    let mut runs = Vec::new();
    let mut problems = Vec::new();
    let mut live_windows = 0usize;
    let mut zero_cdp_windows = 0usize;
    let mut zero_cdp_ids: Vec<String> = Vec::new();
    for wid in ids {
        let wid = wid.trim().to_string();
        if wid.is_empty() {
            continue;
        }
        let Some((port, pid)) = live_session_for_run(&app, &wid).await else {
            problems.push(json!({"windowId": wid, "reason": "环境未在运行（先打开它）"}));
            continue;
        };
        live_windows += 1;
        if port <= 0 {
            zero_cdp_windows += 1;
            zero_cdp_ids.push(wid.clone());
        }
        if let Err(reason) = check_port_owner(port, pid) {
            problems.push(json!({"windowId": wid, "reason": reason}));
            continue;
        }
        let run = whorl_model::Run {
            script_id: script.id.clone(),
            window_id: wid.clone(),
            status: run_status::PENDING.to_string(),
            logs: Vec::new(),
            started_at: whorl_model::now_millis(),
            ..whorl_model::Run::default()
        };
        match app.store.add_run(run) {
            Ok(saved) => {
                runs.push(saved.clone());
                launch_run(app.clone(), saved, script.clone(), port);
            }
            Err(e) => problems.push(json!({"windowId": wid.as_str(), "reason": e.to_string()})),
        }
    }
    if runs.is_empty() {
        // 本次请求的存活窗口全是零 CDP：这是"调试端口不可用"，不是"没有运行窗口"。
        // 混合时照常跳过零 CDP 窗口并返回 202；没有存活窗口时仍走 no_running_window。
        if live_windows > 0 && zero_cdp_windows == live_windows {
            let message = format!(
                "{}（窗口 {}）",
                crate::runtime::cdp_unavailable_message("RPA 运行"),
                zero_cdp_ids.join("、")
            );
            let e = AppError::new(StatusCode::CONFLICT, codes::CDP_UNAVAILABLE, message);
            return e.into_response();
        }
        let e = AppError::new(
            StatusCode::CONFLICT,
            codes::NO_RUNNING_WINDOW,
            format!("没有可运行的环境: {}", summarize_problems(&problems)),
        );
        return e.into_response();
    }
    let _ = app.store.prune_runs(200);
    json_response(
        StatusCode::ACCEPTED,
        &json!({"ok": true, "runs": runs, "skipped": problems}),
    )
}

fn launch_run(app: SharedApp, run: whorl_model::Run, script: Script, port: i64) {
    let run_id = run.id.clone();
    let (tx, rx) = watch::channel(false);
    if let Ok(mut g) = hub().lock() {
        g.insert(run_id.clone(), tx);
    }
    let _ = app.store.patch_run(&run_id, |r| {
        r.status = run_status::RUNNING.to_string();
    });
    tokio::spawn(async move {
        let store = app.store.clone();
        let log_id = run_id.clone();
        let callback: LogCallback = Arc::new(move |e| {
            if let Err(err) = store.append_run_log(&log_id, e) {
                tracing::warn!("[rpa] 写日志失败 run={log_id}: {err}");
            }
        });
        let runner = Runner {
            log: Some(callback),
            screenshot_dir: app
                .home()
                .join("rpa-shots")
                .join(&run_id)
                .to_string_lossy()
                .into_owned(),
            port: i32::try_from(port).unwrap_or(i32::MAX),
        };
        let cancel_seen = rx.clone();
        // 整体超时：脚本某步 CDP 永不返回时按失败收尾，别让任务永久悬挂。
        let (mut status, mut error) = match tokio::time::timeout(
            RUN_TIMEOUT,
            runner.run(rx, &script, &run.window_id),
        )
        .await
        {
            Ok(v) => v,
            Err(_) => (run_status::FAILED.to_string(), RUN_TIMEOUT_MSG.to_string()),
        };
        if status == run_status::FAILED && *cancel_seen.borrow() {
            status = run_status::CANCELLED.to_string();
            if error.is_empty() {
                error = "用户取消".to_string();
            }
        }
        // 先摘 hub 条目再落终态：顺序反过来的话，patch 期间进来的 cancel 会拿到
        // 一个已经跑完的 run 的取消信号，返回 cancelled:true 但没人接收。
        if let Ok(mut g) = hub().lock() {
            g.remove(&run_id);
        }
        let _ = app.store.patch_run(&run_id, |r| {
            r.status = status.clone();
            r.error = error.clone();
            r.ended_at = whorl_model::now_millis();
        });
    });
}

/// `GET /runs`：默认不带日志，`?logs=1|true` 才带；支持 `scriptId` / `windowId` 过滤。
pub async fn list_runs(State(app): State<SharedApp>, req: Request) -> Response {
    let q = req.uri().query().unwrap_or("");
    let with_logs = matches!(query_get(q, "logs").as_str(), "1" | "true");
    let list = app.store.list_runs(
        &query_get(q, "scriptId"),
        &query_get(q, "windowId"),
        with_logs,
    );
    ok(&json!({"items": list, "total": list.len()}))
}

/// `GET /runs/{id}`：单条记录，含完整日志。
pub async fn get_run(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match app.store.get_run(&id) {
        Some(r) => ok(&crate::util::val(&r)),
        None => AppError::not_found(format!("运行记录不存在: {id}")).into_response(),
    }
}

/// `GET /runs/{id}/logs?after=N`：只回 `seq > after` 的日志，附终态。
pub async fn run_logs(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let after: i64 = query_get(req.uri().query().unwrap_or(""), "after")
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .unwrap_or(0);
    let Some(run) = app.store.get_run(&id) else {
        return AppError::not_found(format!("运行记录不存在: {id}")).into_response();
    };
    let logs: Vec<_> = run.logs.iter().filter(|e| e.seq > after).cloned().collect();
    ok(&json!({
        "logs": logs,
        "next": after + logs.len() as i64,
        "status": run.status,
        "error": run.error,
        "endedAt": run.ended_at,
        "logsTotal": run.logs.len(),
    }))
}

/// `POST /runs/{id}/cancel`：有活跃执行器就发取消信号；否则将非终态记录直接收尾。
pub async fn cancel_run(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(run) = app.store.get_run(&id) else {
        return AppError::not_found(format!("运行记录不存在: {id}")).into_response();
    };
    if is_terminal(&run.status) {
        return ok(&json!({"ok": true, "status": run.status, "note": "运行已结束"}));
    }
    let stopped = take_cancel(&id);
    if !stopped {
        let _ = app.store.patch_run(&id, |r| {
            r.status = run_status::CANCELLED.to_string();
            r.error = "已取消（执行进程不在本服务内）".to_string();
            r.ended_at = whorl_model::now_millis();
        });
    }
    ok(&json!({"ok": true, "cancelled": stopped}))
}

/// Go `rpaHub.cancelRun`：命中就发取消信号并**摘掉**表项，返回是否命中。
///
/// 第二次再来拿不到取消函数（stopped=false），调用方据此把记录直接打成 cancelled，
/// 而不是重复回 `cancelled:true`。
fn take_cancel(id: &str) -> bool {
    match hub().lock() {
        Ok(mut g) => match g.remove(id) {
            Some(tx) => tx.send(true).is_ok(),
            None => false,
        },
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancel_signal_is_consumed_once() {
        let id = "run_unit_take_cancel".to_string();
        let (tx, mut rx) = watch::channel(false);
        hub().lock().expect("hub").insert(id.clone(), tx);
        assert!(take_cancel(&id), "第一次命中");
        assert!(*rx.borrow_and_update(), "取消信号已发出");
        assert!(!take_cancel(&id), "第二次拿不到取消函数（Go delete 语义）");
        assert!(!take_cancel("run_never_registered"));
    }

    #[test]
    fn terminal_statuses() {
        assert!(is_terminal(run_status::SUCCESS));
        assert!(is_terminal(run_status::FAILED));
        assert!(is_terminal(run_status::PARTIAL));
        assert!(is_terminal(run_status::CANCELLED));
        assert!(!is_terminal(run_status::RUNNING));
        assert!(!is_terminal(run_status::PENDING));
    }
}
