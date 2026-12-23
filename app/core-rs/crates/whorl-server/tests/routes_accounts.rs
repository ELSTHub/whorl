//! 账号路由（Go `accounts.go`）的 HTTP 级测试：全部走真实 Router oneshot。

mod common;

use common::{call, new_test_server};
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
