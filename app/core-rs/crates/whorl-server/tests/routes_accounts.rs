//! 账号路由（Go `accounts.go`）的 HTTP 级测试：全部走真实 Router oneshot。

mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use common::{call, new_live_server, new_test_server};
use serde_json::json;
use whorl_model::{Window, status};
use whorl_store::Store;

fn mk_window(s: &common::TestServer, name: &str) -> Window {
    s.app
        .store
        .add_window(Window {
            name: name.to_string(),
            status: status::IDLE.to_string(),
            ..Window::default()
        })
        .expect("add window")
}

async fn create_account(s: &common::TestServer, body: serde_json::Value) -> String {
    let r = call(s, "POST", "/accounts", Some(body)).await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    r.json["id"].as_str().expect("id").to_string()
}

#[tokio::test]
async fn account_crud_hides_password_and_normalizes() {
    let s = new_test_server();
    let bad = call(&s, "POST", "/accounts", Some(json!({"username": "  "}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "invalid");
    assert!(bad.err_msg().contains("username"));

    // 未知平台归 custom、未知状态归 active。
    let id = create_account(
        &s,
        json!({"platform": "weird", "username": "alice", "password": "s3cret!", "status": "zzz"}),
    )
    .await;
    let one = call(&s, "GET", &format!("/accounts/{id}"), None).await;
    assert_eq!(one.code(), 200);
    assert_eq!(one.json["username"], "alice");
    assert_eq!(one.json["platform"], "custom");
    assert_eq!(one.json["status"], "active");
    assert_eq!(one.json["hasPassword"], true);
    assert!(one.json.get("password").is_none(), "响应不得回传 password");
    assert!(!one.raw.contains("s3cret!"));
    assert_eq!(one.json["boundWindowIds"], json!([]));
    // store 中密文落盘且可读回明文。
    let stored = s.app.store.get_account(&id).expect("stored");
    assert_eq!(stored.password, "s3cret!");

    // 列表过滤。
    create_account(
        &s,
        json!({"platform": "facebook", "username": "bob", "status": "banned"}),
    )
    .await;
    assert_eq!(call(&s, "GET", "/accounts", None).await.json["total"], 2);
    let fb = call(&s, "GET", "/accounts?platform=facebook", None).await;
    assert_eq!(fb.json["total"], 1);
    assert_eq!(fb.json["items"][0]["username"], "bob");
    assert_eq!(
        call(&s, "GET", "/accounts?status=banned", None).await.json["total"],
        1
    );

    // 局部更新：password 空串不改；clearPassword 清空；省略字段保持。
    let upd = call(
        &s,
        "PUT",
        &format!("/accounts/{id}"),
        Some(json!({"note": "n1", "password": ""})),
    )
    .await;
    assert_eq!(upd.code(), 200);
    assert_eq!(upd.json["note"], "n1");
    assert_eq!(upd.json["hasPassword"], true);
    assert_eq!(s.app.store.get_account(&id).unwrap().password, "s3cret!");
    let upd_pw = call(
        &s,
        "PUT",
        &format!("/accounts/{id}"),
        Some(json!({"password": "new"})),
    )
    .await;
    assert_eq!(upd_pw.json["hasPassword"], true);
    assert_eq!(s.app.store.get_account(&id).unwrap().password, "new");
    let upd = call(
        &s,
        "PUT",
        &format!("/accounts/{id}"),
        Some(json!({"clearPassword": true})),
    )
    .await;
    assert_eq!(upd.json["hasPassword"], false);
    assert_eq!(s.app.store.get_account(&id).unwrap().password, "");
    // 未知字段 → 400 bad_request。
    let bad = call(
        &s,
        "PUT",
        &format!("/accounts/{id}"),
        Some(json!({"bogus": 1})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    let del = call(&s, "DELETE", &format!("/accounts/{id}"), None).await;
    assert_eq!(del.code(), 200);
    assert_eq!(del.json["deleted"], id);
    assert_eq!(
        call(&s, "GET", &format!("/accounts/{id}"), None)
            .await
            .code(),
        404
    );
    let _ = Store::open(s.dir.path());
}

#[tokio::test]
async fn account_batch_default_platform_and_skip_details() {
    let s = new_test_server();
    // 顶层 platform 非法 → 400，不静默兜底。
    let bad = call(
        &s,
        "POST",
        "/accounts/batch",
        Some(json!({"platform": "myspace", "accounts": [{"username": "a"}]})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "invalid");
    assert!(bad.err_msg().contains("顶层 platform"));
    assert_eq!(
        call(&s, "POST", "/accounts/batch", Some(json!({"accounts": []})))
            .await
            .code(),
        400
    );
    let all_bad = call(
        &s,
        "POST",
        "/accounts/batch",
        Some(json!({"accounts": [{"username": ""}]})),
    )
    .await;
    assert_eq!(all_bad.code(), 400);
    assert_eq!(all_bad.err_msg(), "全部条目都被跳过（username 为空）");

    let ok = call(
        &s,
        "POST",
        "/accounts/batch",
        Some(json!({
            "platform": " TikTok ",
            "accounts": [
                {"username": "u1", "password": "p1"},
                {"username": "   "},
                {"username": "u2", "platform": "custom", "password": "p2"},
            ]
        })),
    )
    .await;
    assert_eq!(ok.code(), 200, "{}", ok.raw);
    assert_eq!(ok.json["ok"], true);
    assert_eq!(ok.json["imported"], 2);
    assert_eq!(ok.json["skipped"], 1);
    assert_eq!(
        ok.json["skippedDetail"],
        json!([{"index": 1, "reason": "username 为空"}])
    );
    let items = ok.json["items"].as_array().unwrap();
    assert_eq!(items[0]["platform"], "tiktok");
    assert_eq!(items[0]["hasPassword"], true);
    assert_eq!(items[1]["platform"], "custom");
    assert!(!items[0].get("password").is_some());
    assert_eq!(call(&s, "GET", "/accounts", None).await.json["total"], 2);
}

#[tokio::test]
async fn account_bind_unbind_and_window_accounts() {
    let s = new_test_server();
    let w1 = mk_window(&s, "w1");
    let w2 = mk_window(&s, "w2");
    let id = create_account(&s, json!({"username": "carol", "password": "pw"})).await;

    // 缺 windowId / 窗口不存在。
    let bad = call(&s, "POST", &format!("/accounts/{id}/bind"), Some(json!({}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");
    let bad = call(
        &s,
        "POST",
        &format!("/accounts/{id}/bind"),
        Some(json!({"windowId": "nope"})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    let bad = call(
        &s,
        "POST",
        "/accounts/missing/bind",
        Some(json!({"windowId": w1.id})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    assert!(bad.err_msg().contains("账号不存在"));

    // 绑定幂等 + 维护 boundWindowIds。
    for _ in 0..2 {
        let r = call(
            &s,
            "POST",
            &format!("/accounts/{id}/bind"),
            Some(json!({"windowId": w1.id})),
        )
        .await;
        assert_eq!(r.code(), 200);
        assert_eq!(r.json["ok"], true);
        assert_eq!(r.json["account"]["boundWindowIds"], json!([w1.id]));
    }
    let r = call(
        &s,
        "POST",
        &format!("/accounts/{id}/bind"),
        Some(json!({"windowId": w2.id})),
    )
    .await;
    assert_eq!(r.json["account"]["boundWindowIds"], json!([w1.id, w2.id]));
    assert_eq!(s.app.store.get_account(&id).unwrap().window_ids.len(), 2);

    // 反查。
    let list = call(&s, "GET", &format!("/windows/{}/accounts", w1.id), None).await;
    assert_eq!(list.code(), 200);
    assert_eq!(list.json["total"], 1);
    assert_eq!(list.json["items"][0]["username"], "carol");
    assert_eq!(
        call(&s, "GET", "/windows/nope/accounts", None).await.code(),
        404
    );
    assert_eq!(
        call(&s, "GET", "/windows/nope/accounts", None)
            .await
            .err_code(),
        "not_found"
    );

    // 解绑幂等。
    let r = call(
        &s,
        "POST",
        &format!("/accounts/{id}/unbind"),
        Some(json!({"windowId": w1.id})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["account"]["boundWindowIds"], json!([w2.id]));
    let r = call(
        &s,
        "POST",
        &format!("/accounts/{id}/unbind"),
        Some(json!({"windowId": w1.id})),
    )
    .await;
    assert_eq!(r.code(), 200);
    let bad = call(
        &s,
        "POST",
        &format!("/accounts/{id}/unbind"),
        Some(json!({"windowId": " "})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    let bad = call(
        &s,
        "POST",
        "/accounts/missing/unbind",
        Some(json!({"windowId": w1.id})),
    )
    .await;
    assert_eq!(bad.code(), 404);
}

#[tokio::test]
async fn account_fill_validation_and_not_running_paths() {
    let s = new_test_server();
    let w = mk_window(&s, "w-fill");
    let id = create_account(&s, json!({"username": "dave", "password": "pw"})).await;
    let nopw = create_account(&s, json!({"username": "nopw"})).await;

    // 两个端点共用的参数校验。
    let bad = call(
        &s,
        "POST",
        "/accounts/fill",
        Some(json!({"windowId": w.id})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_msg(), "需要 accountId");
    let bad = call(&s, "POST", "/accounts/fill", Some(json!({"accountId": id}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_msg(), "需要 windowId");
    let bad = call(
        &s,
        "POST",
        "/accounts/fill",
        Some(json!({"accountId": "x", "windowId": w.id})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    assert_eq!(bad.err_msg(), "账号不存在: x");
    let bad = call(
        &s,
        "POST",
        &format!("/accounts/{nopw}/fill"),
        Some(json!({"windowId": w.id})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "no_password");
    assert_eq!(
        bad.err_msg(),
        format!("账号 {nopw} 没有保存密码，无法自动填表")
    );

    // 窗口未运行（runtime.json 缺失）→ 409 window_not_running。
    for (method_path, body) in [
        (
            "/accounts/fill".to_string(),
            json!({"accountId": id, "windowId": w.id}),
        ),
        (format!("/accounts/{id}/fill"), json!({"windowId": w.id})),
    ] {
        let r = call(&s, "POST", &method_path, Some(body)).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), "window_not_running");
        assert!(r.err_msg().contains("未在运行"));
    }
    // 路径 id 覆盖 body 里的 accountId，且坏 JSON → 400。
    let bad = call(
        &s,
        "POST",
        &format!("/accounts/{id}/fill"),
        Some(json!({"accountId": "zzz", "windowId": "nope"})),
    )
    .await;
    assert_eq!(bad.code(), 409);
    let bad = call(
        &s,
        "POST",
        &format!("/accounts/{id}/fill"),
        Some(json!({"selectors": {"username": 1}})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // runtime.json 里 pid 不存活同样按未运行。
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    std::fs::write(
        s.dir.path().join("runtime.json"),
        serde_json::to_vec(&json!({"sessions": {w.id.clone(): {
            "windowId": w.id, "pid": 0, "port": 0, "version": "", "userDataDir": "",
            "logPath": "", "headless": true, "startedAt": now, "args": []
        }}}))
        .unwrap(),
    )
    .unwrap();
    let r = call(
        &s,
        "POST",
        &format!("/accounts/{id}/fill"),
        Some(json!({"windowId": w.id})),
    )
    .await;
    assert_eq!(r.code(), 409);
    assert_eq!(r.err_code(), "window_not_running");
}

/// 真实 CDP 填表路径需内核与 CDP 端口，默认忽略。
#[tokio::test]
#[ignore = "需要 vendor/ 下的真实内核（本地登录页 + 真实填表 + CDP 读回 DOM）"]
async fn account_fill_live_rpa() {
    // 对应 Go TestFillE2E：本地登录页（受控 input 语义）→ 真开内核 →
    // POST /accounts/{id}/fill → 用 CDP 读回 DOM 里真实的值（填表成功 ≠ DOM 有值）。
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind login page");
    let page_url = format!("http://{}/login", listener.local_addr().expect("addr"));
    async fn login_page() -> (
        [(axum::http::header::HeaderName, &'static str); 1],
        &'static str,
    ) {
        (
            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
            LOGIN_FIXTURE_HTML,
        )
    }
    let app_page = axum::Router::new().route("/login", axum::routing::get(login_page));
    let page_srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app_page).await;
    });

    let s = new_live_server();
    let w = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "fill-live", "osType": "windows", "count": 1})),
    )
    .await;
    assert_eq!(w.code(), 201, "{}", w.raw);
    let wid = w.json["items"][0]["id"].as_str().expect("id").to_string();
    let upd = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"startupUrl": page_url})),
    )
    .await;
    assert_eq!(upd.code(), 200, "{}", upd.raw);

    let opened = call(&s, "POST", &format!("/windows/{wid}/open"), Some(json!({}))).await;
    assert_eq!(opened.code(), 200, "{}", opened.raw);
    let port = opened.json["port"].as_u64().expect("port") as u16;

    let acc_id = create_account(
        &s,
        json!({"platform": "custom", "username": "e2e-user@example.com", "password": "hunter2-Pa55"}),
    )
    .await;
    let bound = call(
        &s,
        "POST",
        &format!("/accounts/{acc_id}/bind"),
        Some(json!({"windowId": wid})),
    )
    .await;
    assert_eq!(bound.code(), 200, "{}", bound.raw);

    let filled = call(
        &s,
        "POST",
        &format!("/accounts/{acc_id}/fill"),
        Some(json!({
            "windowId": wid,
            "selectors": {"username": "#email", "password": "#pass"}
        })),
    )
    .await;
    // 读回前不关窗口：填表是异步 CDP 操作，关掉就读不到。
    let readback = read_login_values(port).await;
    let _ = call(&s, "POST", &format!("/windows/{wid}/close"), None).await;
    page_srv.abort();

    assert_eq!(filled.code(), 200, "{}", filled.raw);
    assert_eq!(filled.json["ok"], true, "{}", filled.raw);
    assert_eq!(
        filled.json["filled"],
        json!(["username", "password"]),
        "{}",
        filled.raw
    );
    assert_eq!(readback[0], "e2e-user@example.com", "用户名没填进去");
    assert_eq!(readback[1], "hunter2-Pa55", "密码没填进去");
    assert_eq!(
        readback[2], "e2e-user@example.com",
        "没派发 input 事件（受控组件 mirror 为空）"
    );
    // lastUsedAt 应被写上。
    let acc = call(&s, "GET", &format!("/accounts/{acc_id}"), None).await;
    assert_eq!(acc.code(), 200);
    assert!(
        acc.json["lastUsedAt"].as_i64().unwrap_or(0) > 0,
        "lastUsedAt 没记录: {}",
        acc.raw
    );
}

/// 受控组件语义的最小登录页（input 事件镜像到 `#out[data-mirror]`）。
const LOGIN_FIXTURE_HTML: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Login Fixture</title></head>
<body>
<h1>Sign in</h1>
<form id="f" onsubmit="window.__submitted={u:document.querySelector('#email').value,p:document.querySelector('#pass').value};return false">
  <input id="email" name="email" type="email" autocomplete="username" />
  <input id="pass" name="pass" type="password" autocomplete="current-password" />
  <button type="submit" id="go">Log in</button>
</form>
<div id="out"></div>
<script>
  var em = document.querySelector('#email');
  em.addEventListener('input', function(){ document.getElementById('out').dataset.mirror = em.value; });
</script>
</body></html>"#;

/// 连窗口的 CDP，attach 第一个 page target，读回 `[#email.value, #pass.value, #out.dataset.mirror]`。
async fn read_login_values(port: u16) -> [String; 3] {
    use whorl_cdp::Client;
    let mut out = [String::new(), String::new(), String::new()];
    let client = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        Client::connect_port(port),
    )
    .await
    .expect("connect timeout")
    .expect("connect cdp");
    let target = client.first_page().await.expect("first_page");
    let mut sid = String::new();
    let mut last_err = String::new();
    for _ in 0..30 {
        match client.attach(&target.target_id).await {
            Ok(s) => {
                sid = s;
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
    assert!(!sid.is_empty(), "attach {} 失败: {last_err}", target.url);
    let expr = "JSON.stringify([\
        (document.querySelector('#email')||{}).value||'',\
        (document.querySelector('#pass')||{}).value||'',\
        (document.getElementById('out')||{dataset:{}}).dataset.mirror||''\
    ])";
    let mut last = String::new();
    for _ in 0..30 {
        match client.eval(&sid, expr).await {
            Ok(serde_json::Value::String(s)) => {
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(&s) {
                    for (k, slot) in out.iter_mut().enumerate().take(3) {
                        *slot = arr.get(k).cloned().unwrap_or_default();
                    }
                    if !out[0].is_empty() && !out[1].is_empty() && !out[2].is_empty() {
                        break;
                    }
                }
            }
            Ok(v) => last = format!("{v}"),
            Err(e) => last = e.to_string(),
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let _ = &last;
    client.close();
    out
}
