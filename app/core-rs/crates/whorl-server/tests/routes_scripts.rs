mod common;

use common::{call, new_test_server};
use serde_json::json;
use whorl_model::{LogEntry, Run, run_status};

fn sample_script() -> serde_json::Value {
    json!({
        "name": "rpa login",
        "description": "test",
        "onError": "continue",
        "steps": [{"action": "wait", "timeout": 50}]
    })
}

#[tokio::test]
async fn script_crud_and_validation() {
    let s = new_test_server();
    let bad = call(
        &s,
        "POST",
        "/scripts",
        Some(json!({"name": "", "steps": []})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "invalid");
    let bad = call(
        &s,
        "POST",
        "/scripts",
        Some(json!({"name": "x", "steps": []})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_msg(), "steps 不能为空");
    let bad = call(
        &s,
        "POST",
        "/scripts",
        Some(json!({"name": "x", "steps": [{"action": "nope"}]})),
    )
    .await;
    assert_eq!(bad.err_code(), "invalid");
    let created = call(&s, "POST", "/scripts", Some(sample_script())).await;
    assert_eq!(created.code(), 201);
    let id = created.json["id"].as_str().unwrap().to_string();
    assert_eq!(created.json["onError"], "continue");
    assert_eq!(created.json["steps"][0]["timeout"], 50);
    let list = call(&s, "GET", "/scripts", None).await;
    assert_eq!(list.code(), 200);
    assert_eq!(list.json["total"], 1);
    let got = call(&s, "GET", &format!("/scripts/{id}"), None).await;
    assert_eq!(got.code(), 200);
    assert_eq!(got.json["name"], "rpa login");
    let upd = call(
        &s,
        "PUT",
        &format!("/scripts/{id}"),
        Some(json!({"name": "renamed"})),
    )
    .await;
    assert_eq!(upd.code(), 200);
    assert_eq!(upd.json["name"], "renamed");
    assert_eq!(upd.json["onError"], "stop");
    assert_eq!(upd.json["steps"].as_array().unwrap().len(), 1);
    let bad = call(&s, "PUT", "/scripts/missing", Some(json!({}))).await;
    assert_eq!(bad.code(), 404);
    assert_eq!(bad.err_code(), "not_found");
    let deleted = call(&s, "DELETE", &format!("/scripts/{id}"), None).await;
    assert_eq!(deleted.code(), 200);
    assert_eq!(deleted.json["deleted"], id);
    assert_eq!(
        call(&s, "GET", &format!("/scripts/{id}"), None)
            .await
            .code(),
        404
    );
    assert_eq!(
        call(&s, "DELETE", &format!("/scripts/{id}"), None)
            .await
            .code(),
        404
    );
}

#[tokio::test]
async fn script_run_requires_live_window() {
    let s = new_test_server();
    let created = call(&s, "POST", "/scripts", Some(sample_script())).await;
    let id = created.json["id"].as_str().unwrap().to_string();
    let bad = call(
        &s,
        "POST",
        "/scripts/missing/run",
        Some(json!({"windowIds": ["x"]})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    let bad = call(&s, "POST", &format!("/scripts/{id}/run"), Some(json!({}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_msg(), "需要 windowIds（至少一个环境）");
    let bad = call(
        &s,
        "POST",
        &format!("/scripts/{id}/run"),
        Some(json!({"windowIds": ["ghost"]})),
    )
    .await;
    assert_eq!(bad.code(), 409);
    assert_eq!(bad.err_code(), "no_running_window");
    assert!(bad.err_msg().contains("ghost: 环境未在运行（先打开它）"));
}

#[tokio::test]
async fn run_spawns_and_logs_are_incremental() {
    let s = new_test_server();
    let created = call(&s, "POST", "/scripts", Some(sample_script())).await;
    let sid = created.json["id"].as_str().unwrap().to_string();
    let runtime = json!({"sessions": {"win_1": {"windowId": "win_1", "pid": std::process::id(), "port": 65534}}});
    std::fs::write(s.app.home().join("runtime.json"), runtime.to_string()).unwrap();
    let out = call(
        &s,
        "POST",
        &format!("/scripts/{sid}/run"),
        Some(json!({"windowId": "win_1"})),
    )
    .await;
    assert_eq!(out.code(), 202, "{}", out.raw);
    assert_eq!(out.json["ok"], true);
    let run_id = out.json["runs"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(out.json["skipped"], json!([]));
    let listed = call(
        &s,
        "GET",
        &format!("/runs?windowId=win_1&scriptId={sid}"),
        None,
    )
    .await;
    assert_eq!(listed.code(), 200);
    assert!(
        listed.json["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == run_id)
    );
    let got = call(&s, "GET", &format!("/runs/{run_id}"), None).await;
    assert_eq!(got.code(), 200);
    assert_eq!(got.json["scriptId"], sid);
    // 引擎连接不到端口会写失败日志；轮询日志接口直到至少有一条，验证 seq 游标。
    let mut next = 0;
    let mut log_text = String::new();
    for _ in 0..100 {
        let r = call(
            &s,
            "GET",
            &format!("/runs/{run_id}/logs?after={next}"),
            None,
        )
        .await;
        assert_eq!(r.code(), 200);
        let logs = r.json["logs"].as_array().unwrap();
        if let Some(first) = logs.first() {
            next = r.json["next"].as_i64().unwrap();
            log_text = first["message"].as_str().unwrap_or("").to_string();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(log_text.contains("开始执行"), "log={log_text}");
    let later = call(
        &s,
        "GET",
        &format!("/runs/{run_id}/logs?after={next}"),
        None,
    )
    .await;
    assert_eq!(later.code(), 200);
    assert!(
        later.json["logs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["seq"].as_i64().unwrap() > next)
    );
}

#[tokio::test]
async fn run_logs_after_and_cancel_offline() {
    let s = new_test_server();
    let run = Run {
        script_id: "scr_x".into(),
        window_id: "win_x".into(),
        status: run_status::RUNNING.into(),
        logs: vec![
            LogEntry {
                seq: 1,
                message: "a".into(),
                ..LogEntry::default()
            },
            LogEntry {
                seq: 2,
                message: "b".into(),
                ..LogEntry::default()
            },
        ],
        ..Run::default()
    };
    let saved = s.app.store.add_run(run).unwrap();
    let id = saved.id;
    let out = call(&s, "GET", &format!("/runs/{id}/logs?after=1"), None).await;
    assert_eq!(out.code(), 200);
    assert_eq!(out.json["next"], 2);
    assert_eq!(out.json["logsTotal"], 2);
    assert_eq!(out.json["logs"].as_array().unwrap().len(), 1);
    assert_eq!(out.json["logs"][0]["seq"], 2);
    let c = call(&s, "POST", &format!("/runs/{id}/cancel"), None).await;
    assert_eq!(c.code(), 200);
    assert_eq!(c.json["ok"], true);
    assert_eq!(c.json["cancelled"], false);
    let got = call(&s, "GET", &format!("/runs/{id}"), None).await;
    assert_eq!(got.json["status"], "cancelled");
    assert_eq!(got.json["error"], "已取消（执行进程不在本服务内）");
    let again = call(&s, "POST", &format!("/runs/{id}/cancel"), None).await;
    assert_eq!(again.json["note"], "运行已结束");
    assert_eq!(
        call(&s, "GET", "/runs/missing/logs", None).await.code(),
        404
    );
    assert_eq!(
        call(&s, "POST", "/runs/missing/cancel", None).await.code(),
        404
    );
    assert_eq!(call(&s, "GET", "/runs/missing", None).await.code(), 404);
}
