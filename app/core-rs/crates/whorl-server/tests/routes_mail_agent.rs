//! 邮件（Go `mail.go`）与 Agent（Go `agent.go`）路由的 HTTP 级测试。
//! 邮件真实网络路径用 whorl-mail 的 MockServer 本地走完整 IMAP 协议。

mod common;

use common::{call, do_h, new_live_server, new_test_server};
use serde_json::{Value, json};
use whorl_mail::{Message, MockServer};
use whorl_model::{Script, Step, Window, status};

fn sample_msgs() -> Vec<Message> {
    vec![
        Message {
            seq: 1,
            subject: "Welcome".into(),
            from: "no-reply@example.com".into(),
            to: "user@example.com".into(),
            date: "Mon, 01 Dec 2026 09:00:00 +0800".into(),
            date_unix: 1_796_000_000,
            body: "Welcome aboard, see you soon.".into(),
            ..Message::default()
        },
        Message {
            seq: 2,
            subject: "=?UTF-8?B?6aqM6K+B56CB?=".into(),
            from: "security@example.com".into(),
            to: "user@example.com".into(),
            date: "Mon, 01 Dec 2026 10:00:00 +0800".into(),
            date_unix: 1_796_003_600,
            body: "您的验证码是 482913，10 分钟内有效。".into(),
            ..Message::default()
        },
    ]
}

async fn configure_mock(s: &common::TestServer, srv: &MockServer) -> Value {
    let port = srv.port();
    let r = call(
        s,
        "POST",
        "/mail/config",
        Some(json!({
            "host": "127.0.0.1", "port": port,
            "username": "user@example.com", "password": "s3cret",
            "tls": false, "mailbox": "INBOX"
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    r.json
}

#[tokio::test]
async fn mail_config_aliases_mask_password_and_clear() {
    let s = new_test_server();
    // 默认视图：未配置、993/TLS/INBOX。
    let r = call(&s, "GET", "/mail/config", None).await;
    assert_eq!(r.code(), 200);
    assert!(!r.json["configured"].as_bool().unwrap_or(true));
    assert_eq!(r.json["port"], 993);
    assert_eq!(r.json["tls"], true);
    assert_eq!(r.json["mailbox"], "INBOX");
    assert_eq!(r.json["hasPassword"], false);
    // GET 未配置时 mailClient 报「还没有配置」→ inbox 503、test 200 ok:false。
    let r = call(&s, "GET", "/mail/inbox", None).await;
    assert_eq!(r.code(), 503);
    assert_eq!(r.err_code(), "mail_unavailable");
    assert!(r.err_msg().contains("还没有配置"));
    let r = call(&s, "POST", "/mail/test", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].as_str().unwrap().contains("还没有配置"));
    assert!(r.json["elapsedMs"].is_i64());

    // 缺必填 → 400 invalid。
    let bad = call(&s, "POST", "/mail/config", Some(json!({"host": "imap.x"}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "invalid");
    assert_eq!(bad.err_msg(), "username 必填");
    let bad = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "", "username": "u"})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_msg(), "host 必填");
    let bad = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "h", "port": 70000, "username": "u"})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert!(bad.err_msg().contains("port 越界"));
    let bad = call(&s, "POST", "/mail/config", Some(json!({"bogus": 1}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // 别名：folder→mailbox、account→username。
    let r = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "imap.example.com", "account": "bob@example.com", "password": "pw1", "folder": "Sent", "tls": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["configured"], true);
    assert_eq!(r.json["username"], "bob@example.com");
    assert_eq!(r.json["mailbox"], "Sent");
    assert_eq!(r.json["port"], 993, "tls 默认端口");
    assert_eq!(r.json["hasPassword"], true);
    assert!(r.json.get("password").is_none());
    assert!(!r.raw.contains("pw1"));

    // 只给 mailbox 且形如邮箱 → 按 username 解释，目录回落已保存的 Sent。
    let r = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "imap.example.com", "mailbox": "carol@example.com", "tls": true})),
    )
    .await;
    assert_eq!(r.json["username"], "carol@example.com");
    assert_eq!(r.json["mailbox"], "Sent");
    assert_eq!(r.json["hasPassword"], true, "空 password 沿用已保存的");
    let full = s.app.store.mail_config().0;
    assert_eq!(full.password, "pw1");
    assert_eq!(full.port, 993);

    // 只给目录名 → 仍是目录；未指定目录且无已保存 → INBOX。
    let r = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "imap.example.com", "account": "dan", "mailbox": "INBOX"})),
    )
    .await;
    assert_eq!(r.json["username"], "dan");
    assert_eq!(r.json["mailbox"], "INBOX");
    assert_eq!(r.json["tls"], false);
    assert_eq!(r.json["port"], 143);

    // DELETE 清空 → cleared:true；再次 GET 回到未配置。
    let r = call(&s, "DELETE", "/mail/config", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["cleared"], true);
    assert_eq!(
        call(&s, "GET", "/mail/config", None).await.json["configured"],
        false
    );
    assert!(!s.app.store.mail_config().1);
}

#[tokio::test]
async fn mail_config_requires_settings_write_permission() {
    let s = new_test_server();
    // operator 没有 settings.write → 403 forbidden。
    let r = do_h(
        &s,
        "POST",
        "/mail/config",
        &s.key,
        &[("X-Role", "operator")],
        Some(json!({"host": "h", "username": "u"})),
    )
    .await;
    assert_eq!(r.code(), 403);
    assert_eq!(r.err_code(), "forbidden");
    let r = do_h(
        &s,
        "DELETE",
        "/mail/config",
        &s.key,
        &[("X-Role", "operator")],
        None,
    )
    .await;
    assert_eq!(r.code(), 403);
    // GET 只读放行。
    let r = do_h(
        &s,
        "GET",
        "/mail/config",
        &s.key,
        &[("X-Role", "operator")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
}

#[tokio::test]
async fn mail_inbox_extract_and_test_against_mock_imap() {
    let s = new_test_server();
    let srv = MockServer::new("user@example.com", "s3cret", sample_msgs())
        .await
        .expect("mock imap");
    let view = configure_mock(&s, &srv).await;
    assert_eq!(view["configured"], true);

    // inbox：默认 limit=20，摘要 + quick code；MIME 主题已由 whorl-mail 解码。
    let r = call(&s, "GET", "/mail/inbox", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["total"], 2);
    assert_eq!(r.json["limit"], 20);
    let items = r.json["items"].as_array().unwrap();
    assert_eq!(items[0]["subject"], "Welcome");
    assert_eq!(items[0]["code"], "");
    assert_eq!(items[1]["subject"], "验证码");
    assert_eq!(items[1]["code"], "482913");
    assert!(items[1].get("body").is_none(), "列表只给摘要");
    // limit clamp：0 → 1，999 → 200。
    let r = call(&s, "GET", "/mail/inbox?limit=0", None).await;
    assert_eq!(r.json["limit"], 1);
    assert_eq!(r.json["total"], 1);
    let r = call(&s, "GET", "/mail/inbox?limit=999", None).await;
    assert_eq!(r.json["limit"], 200);
    assert_eq!(r.json["total"], 2);

    // extract-code：内置模式 → builtin:验证码附近数字。
    let r = call(&s, "POST", "/mail/extract-code", Some(json!({}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["found"], true);
    assert_eq!(r.json["code"], "482913");
    assert_eq!(r.json["pattern"], "builtin:验证码附近数字");
    assert_eq!(r.json["fromWhere"], "body");
    assert_eq!(r.json["scanned"], 2);
    assert_eq!(r.json["subject"], "验证码");
    assert!(r.json["message"].is_i64());
    // 自定义正则 → custom。
    let r = call(
        &s,
        "POST",
        "/mail/extract-code",
        Some(json!({"regex": "(\\d{6})"})),
    )
    .await;
    assert_eq!(r.json["code"], "482913");
    assert_eq!(r.json["pattern"], "custom");
    // 主题过滤不匹配 → found:false，仍 200。
    let r = call(
        &s,
        "POST",
        "/mail/extract-code",
        Some(json!({"subject": "nothing-matches"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["found"], false);
    assert!(r.json["error"].as_str().unwrap().contains("没有找到验证码"));
    assert_eq!(
        r.json["scanned"], 2,
        "scanned = 拉取的邮件数（同 Go len(msgs)）"
    );
    // 坏正则 → found:false + 错误文案。
    let r = call(
        &s,
        "POST",
        "/mail/extract-code",
        Some(json!({"regex": "("})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["found"], false);
    assert!(r.json["error"].as_str().unwrap().contains("正则是非法的"));
    // 未知字段 400。
    let bad = call(
        &s,
        "POST",
        "/mail/extract-code",
        Some(json!({"pattern": "x"})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // test：登录 + SELECT + 数目。
    let r = call(&s, "POST", "/mail/test", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["messages"], 2);
    assert!(r.json["elapsedMs"].is_i64());

    // 错密码 → mailClient 失败：inbox 503、extract 503、test 200 ok:false。
    let r = call(
        &s,
        "POST",
        "/mail/config",
        Some(json!({"host": "127.0.0.1", "port": srv.port(), "username": "user@example.com", "password": "wrong", "tls": false})),
    )
    .await;
    assert_eq!(r.code(), 200);
    let r = call(&s, "GET", "/mail/inbox", None).await;
    assert_eq!(r.code(), 503);
    assert_eq!(r.err_code(), "mail_unavailable");
    let r = call(&s, "POST", "/mail/extract-code", Some(json!({}))).await;
    assert_eq!(r.code(), 503);
    let r = call(&s, "POST", "/mail/test", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["ok"], false);
    assert!(
        r.json["error"].as_str().unwrap().contains("LOGIN")
            || !r.json["error"].as_str().unwrap().is_empty()
    );
    srv.close().await;
}

#[tokio::test]
async fn agent_schema_lists_eight_actions_and_tools_view() {
    let s = new_test_server();
    let r = call(&s, "GET", "/agent/schema", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["version"], "1.0");
    assert_eq!(r.json["count"], 8);
    assert_eq!(r.json["model"]["builtin"], false);
    assert_eq!(r.json["transport"]["endpoint"], "POST /agent/execute");
    let actions = r.json["actions"].as_array().unwrap();
    let names: Vec<&str> = actions
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "list_windows",
            "create_window",
            "open_window",
            "close_window",
            "get_fingerprint",
            "run_script",
            "fill_account",
            "screenshot"
        ]
    );
    let by = |n: &str| actions.iter().find(|a| a["name"] == n).unwrap();
    assert_eq!(by("list_windows")["permission"], "");
    assert_eq!(by("list_windows")["sideEffect"], false);
    assert_eq!(by("create_window")["permission"], "window.write");
    assert_eq!(by("create_window")["sideEffect"], true);
    assert_eq!(by("run_script")["permission"], "agent.execute");
    assert_eq!(
        by("screenshot")["parameters"]["required"],
        json!(["windowId"])
    );
    assert_eq!(
        by("create_window")["parameters"]["required"],
        json!(["name"])
    );
    assert_eq!(
        by("create_window")["parameters"]["additionalProperties"],
        false
    );
    assert_eq!(
        by("run_script")["parameters"]["required"],
        json!(["scriptId", "windowId"])
    );
    assert_eq!(
        by("fill_account")["parameters"]["properties"]["submit"]["type"],
        "boolean"
    );
    assert_eq!(
        by("create_window")["parameters"]["properties"]["count"]["maximum"],
        50
    );
    let tools = r.json["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    assert_eq!(tools[0]["name"], "list_windows");
    assert_eq!(tools[0]["input_schema"], by("list_windows")["parameters"]);
    assert_eq!(tools[0]["permission"], "");
    assert_eq!(tools[0]["sideEffect"], false);
}

#[tokio::test]
async fn agent_execute_validation_permissions_and_read_actions() {
    let s = new_test_server();
    // action 必填 / 未知动作 400 unknown_action（列出 8 个可用名）。
    let bad = call(&s, "POST", "/agent/execute", Some(json!({}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");
    assert!(bad.err_msg().contains("action 必填"));
    let bad = call(&s, "POST", "/agent/execute", Some(json!({"action": "fly"}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "unknown_action");
    assert!(bad.err_msg().contains("\"fly\""));
    assert!(bad.err_msg().contains("list_windows, create_window"));
    let bad = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "list_windows", "extra": 1})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // viewer：只读动作放行；window.write / agent.execute 被 gate 403。
    let r = do_h(
        &s,
        "POST",
        "/agent/execute",
        &s.key,
        &[("X-Role", "viewer")],
        Some(json!({"action": "list_windows", "params": {}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["role"], "viewer");
    assert_eq!(r.json["workspace"], "default");
    assert!(r.json["elapsedMs"].is_i64());
    let r = do_h(
        &s,
        "POST",
        "/agent/execute",
        &s.key,
        &[("X-Role", "viewer")],
        Some(json!({"action": "create_window", "params": {"name": "x"}})),
    )
    .await;
    assert_eq!(r.code(), 403);
    assert_eq!(r.err_code(), "forbidden");
    let r = do_h(
        &s,
        "POST",
        "/agent/execute",
        &s.key,
        &[("X-Role", "viewer")],
        Some(json!({"action": "screenshot", "params": {"windowId": "x"}})),
    )
    .await;
    assert_eq!(r.code(), 403);

    // list_windows：空库 → items:[]；过滤 status/query 不匹配。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "list_windows", "params": {"status": "idle", "query": "zzz"}})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["data"]["items"], json!([]));
    assert_eq!(r.json["data"]["workspace"], "default");

    // create_window：name 必填 → 200 ok:false（业务失败不算 HTTP 错）。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "create_window", "params": {}})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["ok"], false);
    assert_eq!(r.json["error"], "name 必填");
    // 正常创建（count=2、同 seed 可复现）。
    let r = call(&s, "POST", "/agent/execute", Some(json!({"action": "create_window", "params": {"name": "AG", "count": 2, "seed": 424242}}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    let items = r.json["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["name"], "AG-01");
    assert_eq!(items[1]["name"], "AG-02");
    assert_eq!(items[0]["seed"], 424242);
    assert_eq!(items[1]["seed"], 424242);
    assert_eq!(items[0]["osType"], "windows");
    assert_eq!(items[0]["workspaceId"], "default");
    assert_eq!(items[0]["status"], "idle");
    let wid = items[0]["id"].as_str().unwrap().to_string();

    // list_windows：按 query（名称）命中，状态回退 idle、running:false、port:0。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "list_windows", "params": {"query": "ag-01"}})),
    )
    .await;
    assert_eq!(r.json["data"]["total"], 1);
    let w = &r.json["data"]["items"][0];
    assert_eq!(w["id"], wid);
    assert_eq!(w["running"], false);
    assert_eq!(w["port"], 0);
    assert_eq!(w["status"], "idle");
    // status 过滤用存储态（running 查询不命中 idle 记录）。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "list_windows", "params": {"status": "running"}})),
    )
    .await;
    assert_eq!(r.json["data"]["total"], 0);

    // get_fingerprint：存在 → 完整字段；不存在 → ok:false。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "get_fingerprint", "params": {"windowId": wid}})),
    )
    .await;
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    let d = &r.json["data"];
    assert_eq!(d["windowId"], wid);
    assert_eq!(d["seed"], 424242);
    assert_eq!(d["osType"], "windows");
    assert!(d["userAgent"].as_str().unwrap().contains("Windows NT 10.0"));
    assert!(d["screen"]["width"].is_i64());
    assert!(d["screen"]["physicalWidth"].is_i64());
    assert!(d["cpu"].is_i64());
    assert_eq!(d["webRtc"], "webRtcProxy");
    assert!(d["webgl"].get("vendor").is_some());
    assert!(d["canvasSeed"].is_string());
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "get_fingerprint", "params": {"windowId": "missing"}})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["ok"], false);
    assert!(
        r.json["error"]
            .as_str()
            .unwrap()
            .contains("窗口不存在: missing")
    );

    // open_window：缺参 / 窗口不存在 → ok:false。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "open_window", "params": {}})),
    )
    .await;
    assert_eq!(r.json["ok"], false);
    assert_eq!(r.json["error"], "windowId 必填");
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "open_window", "params": {"windowId": "missing"}})),
    )
    .await;
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].as_str().unwrap().contains("窗口不存在"));

    // close_window：幂等，记录置 idle，wasRunning:false（runtime.json 无记录）。
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "close_window", "params": {"windowId": wid}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["data"]["windowId"], wid);
    assert_eq!(r.json["data"]["closed"], true);
    assert_eq!(r.json["data"]["wasRunning"], false);
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "close_window", "params": {"windowId": "missing"}})),
    )
    .await;
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].as_str().unwrap().contains("窗口不存在"));

    // 写脚本 + fill_account / run_script / screenshot 的参数校验路径。
    let script = s
        .app
        .store
        .add_script(Script {
            name: "s".into(),
            steps: vec![Step {
                action: "navigate".into(),
                url: "https://example.com".into(),
                ..Step::default()
            }],
            ..Script::default()
        })
        .expect("script");
    for (action, params, needle) in [
        (
            "run_script",
            json!({"scriptId": script.id, "windowId": wid}),
            "未在运行",
        ),
        (
            "run_script",
            json!({"scriptId": "nope", "windowId": wid}),
            "脚本不存在",
        ),
        ("run_script", json!({"scriptId": script.id}), "都必填"),
        (
            "fill_account",
            json!({"accountId": "nope", "windowId": wid}),
            "账号不存在",
        ),
        ("fill_account", json!({"accountId": "x"}), "都必填"),
        ("screenshot", json!({"windowId": wid}), "未在运行"),
        ("screenshot", json!({}), "windowId 必填"),
    ] {
        let r = call(
            &s,
            "POST",
            "/agent/execute",
            Some(json!({"action": action, "params": params})),
        )
        .await;
        assert_eq!(r.code(), 200, "{action}: {}", r.raw);
        assert_eq!(r.json["ok"], false, "{action}: {}", r.raw);
        assert!(
            r.json["error"].as_str().unwrap().contains(needle),
            "{action}: {}",
            r.raw
        );
    }
    // 无密码账号 → 特定错误。
    let acc = s
        .app
        .store
        .add_account(whorl_model::Account {
            username: "u".into(),
            ..Default::default()
        })
        .unwrap();
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "fill_account", "params": {"accountId": acc.id, "windowId": wid}})),
    )
    .await;
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].as_str().unwrap().contains("没有保存密码"));
}

/// 需要真实内核 / CDP 的动作：默认忽略。
#[tokio::test]
#[ignore = "需要 vendor/ 下的真实内核（agent open_window → screenshot → close_window）"]
async fn agent_live_open_screenshot_close() {
    let s = new_live_server();
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "create_window", "params": {"name": "live"}})),
    )
    .await;
    let wid = r.json["data"]["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "open_window", "params": {"windowId": wid}})),
    )
    .await;
    let data = &r.json["data"];
    assert!(data["port"].as_u64().is_some(), "{}", r.raw);
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "screenshot", "params": {"windowId": wid}})),
    )
    .await;
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    let r = call(
        &s,
        "POST",
        "/agent/execute",
        Some(json!({"action": "close_window", "params": {"windowId": wid}})),
    )
    .await;
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    let _ = status::IDLE;
    let _ = Window::default();
}
