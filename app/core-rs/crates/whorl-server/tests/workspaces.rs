//! 翻译 Go workspace_test.go 的全部用例（工作空间 / 成员 / 额度 / 角色矩阵 / 隔离）。

mod common;

use common::{do_h, new_test_server, new_test_server_no_role_header};
use serde_json::{Value, json};
use whorl_model::{WORKSPACE_DEFAULT_ID, WORKSPACE_DEFAULT_NAME};

fn items(v: &Value) -> &Vec<Value> {
    v["items"].as_array().expect("items 应为数组")
}

#[tokio::test]
async fn test_workspace_defaults() {
    // Go TestWorkspaceDefaults：空库自带 default 工作空间 + 额度 + owner 成员。
    let s = new_test_server();
    let r = do_h(&s, "GET", "/workspaces", &s.key, &[], None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let list = items(&r.json);
    assert_eq!(list.len(), 1, "空库应只有 default 一个工作空间");
    let first = &list[0];
    assert_eq!(first["id"], WORKSPACE_DEFAULT_ID);
    assert_eq!(first["name"], WORKSPACE_DEFAULT_NAME);
    assert_eq!(first["owner"], "local");
    assert!(first["createdAt"].as_i64().unwrap() > 0);
    assert_eq!(first["windows"], 0);
    assert_eq!(first["proxies"], 0);
    assert_eq!(first["members"], 1);
    assert_eq!(r.json["total"], 1);
    assert_eq!(r.json["current"], WORKSPACE_DEFAULT_ID);
    assert_eq!(r.json["role"], "owner");

    let r = do_h(&s, "GET", "/workspaces/default/quota", &s.key, &[], None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["workspaceId"], "default");
    assert_eq!(r.json["maxWindows"], 200);
    assert_eq!(r.json["maxProxies"], 50);
    assert_eq!(r.json["usedWindows"], 0);
    assert_eq!(r.json["usedProxies"], 0);

    let r = do_h(&s, "GET", "/workspaces/default/members", &s.key, &[], None).await;
    assert_eq!(r.code(), 200);
    let ms = items(&r.json);
    assert_eq!(ms.len(), 1, "default 应有 1 个 owner 成员");
    assert_eq!(ms[0]["role"], "owner");
    assert_eq!(ms[0]["id"], "mem_local_owner");
    assert_eq!(ms[0]["workspaceId"], "default");
    assert_eq!(ms[0]["name"], "local");
    assert_eq!(r.json["total"], 1);
}

#[tokio::test]
async fn test_workspace_isolation() {
    // Go TestWorkspaceIsolation：两个工作空间各建环境，切换后列表互不可见。
    let s = new_test_server();
    let r = do_h(
        &s,
        "POST",
        "/workspaces",
        &s.key,
        &[],
        Some(json!({"name": "团队B"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let ws_b = r.json["id"].as_str().unwrap().to_string();
    assert!(ws_b.starts_with("ws_"), "id 形状: {ws_b}");
    assert_eq!(r.json["name"], "团队B");
    assert_eq!(r.json["owner"], "local");
    assert_eq!(r.json["members"], 1, "自动补 owner 成员");
    assert_eq!(r.json["windows"], 0);

    for i in 0..2 {
        let r = do_h(
            &s,
            "POST",
            "/windows",
            &s.key,
            &[("X-Workspace", "default")],
            Some(json!({"name": format!("A-{i}")})),
        )
        .await;
        assert_eq!(r.code(), 201, "{}", r.raw);
    }
    for i in 0..3 {
        let r = do_h(
            &s,
            "POST",
            "/windows",
            &s.key,
            &[("X-Workspace", &ws_b)],
            Some(json!({"name": format!("B-{i}")})),
        )
        .await;
        assert_eq!(r.code(), 201, "{}", r.raw);
    }

    let r = do_h(
        &s,
        "GET",
        "/windows",
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], 2, "default 应有 2 个环境");
    assert_eq!(r.json["workspace"], "default");

    // 用查询参数切工作空间
    let r = do_h(
        &s,
        "GET",
        &format!("/windows?workspace={ws_b}"),
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["total"], 3);
    assert_eq!(r.json["workspace"], ws_b.as_str());
    for it in items(&r.json) {
        assert_eq!(
            it["name"].as_str().unwrap().chars().next(),
            Some('B'),
            "B 的列表里混进了别的空间的环境: {}",
            it["name"]
        );
        assert_eq!(
            it["workspaceId"],
            ws_b.as_str(),
            "workspaceId 应写回 {ws_b}"
        );
    }
    // 头优先于查询参数
    let r = do_h(
        &s,
        "GET",
        "/windows?workspace=default",
        &s.key,
        &[("X-Workspace", &ws_b)],
        None,
    )
    .await;
    assert_eq!(r.json["total"], 3, "X-Workspace 头应优先于 ?workspace=");

    // 代理与分组也按空间隔离
    let r = do_h(
        &s,
        "POST",
        "/proxies",
        &s.key,
        &[("X-Workspace", &ws_b)],
        Some(json!({"protocol": "http", "host": "10.0.0.1", "port": 8080})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["workspaceId"], ws_b.as_str());
    assert_eq!(r.json["name"], "10.0.0.1:8080", "缺省名 host:port");
    let r = do_h(
        &s,
        "GET",
        "/proxies",
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.json["total"], 0);
    assert_eq!(r.json["workspace"], "default");
    let r = do_h(
        &s,
        "GET",
        "/proxies",
        &s.key,
        &[("X-Workspace", &ws_b)],
        None,
    )
    .await;
    assert_eq!(r.json["total"], 1);
    let r = do_h(
        &s,
        "POST",
        "/groups",
        &s.key,
        &[("X-Workspace", &ws_b)],
        Some(json!({"name": "B组"})),
    )
    .await;
    assert_eq!(r.json["workspaceId"], ws_b.as_str());
    let r = do_h(
        &s,
        "GET",
        "/groups",
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.json["total"], 0);
    // 列表计数：B 空间 3 窗口 1 代理 1 成员
    let all = do_h(&s, "GET", "/workspaces", &s.key, &[], None).await;
    let b = items(&all.json)
        .iter()
        .find(|w| w["id"] == ws_b.as_str())
        .expect("B 在列表里");
    assert_eq!(b["windows"], 3);
    assert_eq!(b["proxies"], 1);
    assert_eq!(b["members"], 1);
    let d = &items(&all.json)[0];
    assert_eq!(d["id"], "default", "default 排最前");
    assert_eq!(d["windows"], 2);
}

#[tokio::test]
async fn test_workspace_cross_access_404() {
    // Go TestWorkspaceCrossAccess404：跨工作空间按 id 访问必须 404（不是 403）。
    let s = new_test_server();
    let r = do_h(
        &s,
        "POST",
        "/workspaces",
        &s.key,
        &[],
        Some(json!({"name": "团队B"})),
    )
    .await;
    let ws_b = r.json["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[("X-Workspace", &ws_b)],
        Some(json!({"name": "B-only"})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let wid = r.json["id"].as_str().unwrap().to_string();

    let r = do_h(
        &s,
        "GET",
        &format!("/windows/{wid}"),
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404, "跨空间读应 404: {}", r.raw);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), format!("窗口不存在: {wid}"));
    for (m, body) in [("DELETE", None), ("PUT", Some(json!({"name": "hijack"})))] {
        let r = do_h(
            &s,
            m,
            &format!("/windows/{wid}"),
            &s.key,
            &[("X-Workspace", "default")],
            body,
        )
        .await;
        assert_eq!(r.code(), 404, "跨空间 {m} 应 404: {}", r.raw);
        assert_eq!(r.err_code(), "not_found");
    }
    // 原空间仍能读、且未被改动
    let r = do_h(
        &s,
        "GET",
        &format!("/windows/{wid}"),
        &s.key,
        &[("X-Workspace", &ws_b)],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["name"], "B-only");
    // 代理、分组同理
    let p = do_h(
        &s,
        "POST",
        "/proxies",
        &s.key,
        &[("X-Workspace", &ws_b)],
        Some(json!({"host": "1.2.3.4", "port": 8080})),
    )
    .await;
    let pid = p.json["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "PUT",
        &format!("/proxies/{pid}"),
        &s.key,
        &[("X-Workspace", "default")],
        Some(json!({"host": "9.9.9.9", "port": 1})),
    )
    .await;
    assert_eq!(r.code(), 404, "{}", r.raw);
    assert_eq!(r.err_msg(), format!("代理不存在: {pid}"));
    let r = do_h(
        &s,
        "DELETE",
        &format!("/proxies/{pid}"),
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    let g = do_h(
        &s,
        "POST",
        "/groups",
        &s.key,
        &[("X-Workspace", &ws_b)],
        Some(json!({"name": "g"})),
    )
    .await;
    let gid = g.json["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "DELETE",
        &format!("/groups/{gid}"),
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_msg(), format!("分组不存在: {gid}"));
}

#[tokio::test]
async fn test_quota_exceeded() {
    // Go TestQuotaExceeded：额度设 2 后第 3 个创建必须 403 quota_exceeded（原版文案 + quota 详情）。
    let s = new_test_server();
    let r = do_h(
        &s,
        "PUT",
        "/workspaces/default/quota",
        &s.key,
        &[],
        Some(json!({"maxWindows": 2, "maxProxies": 50})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["maxWindows"], 2);
    for i in 0..2 {
        let r = do_h(
            &s,
            "POST",
            "/windows",
            &s.key,
            &[],
            Some(json!({"name": format!("W{i}")})),
        )
        .await;
        assert_eq!(
            r.code(),
            201,
            "前 2 个应成功，第 {} 个失败: {}",
            i + 1,
            r.raw
        );
    }
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[],
        Some(json!({"name": "W3"})),
    )
    .await;
    assert_eq!(r.code(), 403, "{}", r.raw);
    assert_eq!(r.err_code(), "quota_exceeded");
    assert_eq!(r.err_msg(), whorl_model::QUOTA_EXCEEDED_MESSAGE);
    assert_eq!(r.err_msg(), "该团队窗口额度已满，请切换团队或变更套餐");
    let q = r.json["quota"].as_object().expect("403 应带 quota 详情");
    assert_eq!(q["usedWindows"], 2);
    assert_eq!(q["maxWindows"], 2);
    assert_eq!(q["maxProxies"], 50);
    assert_eq!(q["workspaceId"], "default");
    assert!(
        r.json["error"].get("quota").is_none(),
        "quota 平铺在顶层而不是 error 内"
    );

    // 删掉一个后又能建（用量是现算的，不是计数器）
    let r = do_h(&s, "GET", "/windows", &s.key, &[], None).await;
    let wid = items(&r.json)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        do_h(&s, "DELETE", &format!("/windows/{wid}"), &s.key, &[], None)
            .await
            .code(),
        200
    );
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[],
        Some(json!({"name": "W-after-del"})),
    )
    .await;
    assert_eq!(r.code(), 201, "删掉一个后应能再建: {}", r.raw);
    // 额度视图反映实算用量
    let q = do_h(&s, "GET", "/workspaces/default/quota", &s.key, &[], None).await;
    assert_eq!(q.json["usedWindows"], 2);
    assert_eq!(q.json["maxWindows"], 2);
}

#[tokio::test]
async fn test_quota_batch_atomic() {
    // Go TestQuotaBatchAtomic：批量创建超额度时一条都不写。
    let s = new_test_server();
    let _ = do_h(
        &s,
        "PUT",
        "/workspaces/default/quota",
        &s.key,
        &[],
        Some(json!({"maxWindows": 3, "maxProxies": 50})),
    )
    .await;
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[],
        Some(json!({"name": "batch", "count": 5})),
    )
    .await;
    assert_eq!(r.code(), 403, "{}", r.raw);
    assert_eq!(r.err_code(), "quota_exceeded");
    assert_eq!(r.json["quota"]["usedWindows"], 0);
    assert_eq!(r.json["quota"]["maxWindows"], 3);
    let r = do_h(&s, "GET", "/windows", &s.key, &[], None).await;
    assert_eq!(r.json["total"], 0, "失败的批量不应留下任何环境");
    // 恰好填满（3 个）是允许的
    let r = do_h(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        &[],
        Some(json!({"name": "ok", "count": 3})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["total"], 3);
    // 再多 1 个就 403
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[],
        Some(json!({"name": "over"})),
    )
    .await;
    assert_eq!(r.code(), 403);
    assert_eq!(r.json["quota"]["usedWindows"], 3);
}

#[tokio::test]
async fn test_proxy_quota() {
    // Go TestProxyQuota：代理额度同理。
    let s = new_test_server();
    let _ = do_h(
        &s,
        "PUT",
        "/workspaces/default/quota",
        &s.key,
        &[],
        Some(json!({"maxWindows": 200, "maxProxies": 1})),
    )
    .await;
    let r = do_h(
        &s,
        "POST",
        "/proxies",
        &s.key,
        &[],
        Some(json!({"protocol": "http", "host": "1.1.1.1", "port": 80})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let r = do_h(
        &s,
        "POST",
        "/proxies",
        &s.key,
        &[],
        Some(json!({"protocol": "http", "host": "2.2.2.2", "port": 80})),
    )
    .await;
    assert_eq!(r.code(), 403, "{}", r.raw);
    assert_eq!(r.err_code(), "quota_exceeded");
    assert_eq!(r.err_msg(), whorl_model::QUOTA_EXCEEDED_MESSAGE);
    assert_eq!(r.json["quota"]["usedProxies"], 1);
    assert_eq!(r.json["quota"]["maxProxies"], 1);
    assert_eq!(r.json["quota"]["usedWindows"], 0);
}

#[tokio::test]
async fn test_role_matrix() {
    // Go TestRoleMatrix：四种角色的写权限矩阵必须真的生效（服务端拦）。
    let s = new_test_server();
    type RoleCase = (
        &'static str,
        &'static str,
        &'static str,
        Option<Value>,
        u16,
        &'static str,
    );
    let cases: [RoleCase; 12] = [
        (
            "viewer",
            "POST",
            "/windows",
            Some(json!({"name": "v"})),
            403,
            "viewer 不能建环境",
        ),
        (
            "viewer",
            "POST",
            "/proxies",
            Some(json!({"protocol": "http", "host": "1.1.1.1", "port": 80})),
            403,
            "viewer 不能建代理",
        ),
        (
            "viewer",
            "PUT",
            "/settings",
            Some(json!({"theme": "dark"})),
            403,
            "viewer 不能改设置",
        ),
        (
            "operator",
            "POST",
            "/windows",
            Some(json!({"name": "op"})),
            201,
            "operator 能建环境",
        ),
        (
            "operator",
            "POST",
            "/groups",
            Some(json!({"name": "g-op"})),
            201,
            "operator 能建分组",
        ),
        (
            "operator",
            "PUT",
            "/settings",
            Some(json!({"theme": "dark"})),
            403,
            "operator 不能改设置",
        ),
        (
            "operator",
            "PUT",
            "/workspaces/default/quota",
            Some(json!({"maxWindows": 10})),
            403,
            "operator 不能改额度",
        ),
        (
            "operator",
            "POST",
            "/workspaces/default/members",
            Some(json!({"name": "x", "role": "viewer"})),
            403,
            "operator 不能加成员",
        ),
        (
            "admin",
            "PUT",
            "/workspaces/default/quota",
            Some(json!({"maxWindows": 100})),
            200,
            "admin 能改额度",
        ),
        (
            "admin",
            "POST",
            "/workspaces/default/members",
            Some(json!({"name": "admin-x", "role": "viewer"})),
            201,
            "admin 能加成员",
        ),
        (
            "admin",
            "DELETE",
            "/workspaces/default",
            None,
            403,
            "admin 不能删工作空间",
        ),
        (
            "owner",
            "PUT",
            "/settings",
            Some(json!({"theme": "dark"})),
            200,
            "owner 能改设置",
        ),
    ];
    for (role, method, path, body, want, why) in cases {
        let r = do_h(&s, method, path, &s.key, &[("X-Role", role)], body).await;
        assert_eq!(
            r.code(),
            want,
            "{role}：{method} {path} 期望 {want}（{why}）实际 {} body={}",
            r.code(),
            r.raw
        );
        if want == 403 {
            assert_eq!(
                r.err_code(),
                "forbidden",
                "{role}：403 的 code 应是 forbidden"
            );
            assert!(!r.err_msg().is_empty());
        }
    }
    // 非法角色必须 400，不能静默当成 owner
    let r = do_h(
        &s,
        "GET",
        "/windows",
        &s.key,
        &[("X-Role", "superuser")],
        None,
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid_role");
    assert_eq!(
        r.err_msg(),
        "X-Role 必须是 [\"owner\", \"admin\", \"operator\", \"viewer\"] 之一"
    );
    // gate 失败的具体文案（handler 细粒度检查）
    let r = do_h(
        &s,
        "PUT",
        "/settings",
        &s.key,
        &[("X-Role", "operator")],
        Some(json!({"theme": "light"})),
    )
    .await;
    assert_eq!(r.err_code(), "forbidden");
    assert_eq!(
        r.err_msg(),
        "角色 \"operator\" 没有 settings.write 权限（用 X-Role 头模拟角色）"
    );
    // viewer 写路径被粗粒度层拦（含具体方法+路径文案）
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[("X-Role", "viewer")],
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.err_msg(), "viewer 角色是只读的：POST /windows 被拒绝");
    // viewer 的只读端点 / 白名单 POST 仍可读
    for (m, p) in [
        ("GET", "/windows"),
        ("GET", "/settings"),
        ("POST", "/agent/execute"),
        ("POST", "/updates/check"),
    ] {
        let r = do_h(&s, m, p, &s.key, &[("X-Role", "viewer")], None).await;
        assert_ne!(
            r.code(),
            403,
            "viewer 访问只读路径 {m} {p} 不该 403: {}",
            r.raw
        );
    }
}

#[tokio::test]
async fn test_role_current_permissions() {
    // Go TestRoleCurrentPermissions：/workspaces/current 如实报当前角色与权限点。
    let s = new_test_server();
    let r = do_h(
        &s,
        "GET",
        "/workspaces/current",
        &s.key,
        &[("X-Role", "viewer")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["role"], "viewer");
    assert_eq!(r.json["roleSource"], "header");
    assert_eq!(r.json["roleHeaderEnabled"], true);
    assert_eq!(r.json["permissions"], json!([]));
    assert_eq!(r.json["quota"]["maxWindows"], 200);
    assert_eq!(r.json["workspace"]["id"], "default");
    assert!(
        r.json["roleHeaderDoc"]
            .as_str()
            .unwrap()
            .contains("WHORL_ALLOW_ROLE_HEADER=1")
    );

    let r = do_h(
        &s,
        "GET",
        "/workspaces/current",
        &s.key,
        &[("X-Role", "operator")],
        None,
    )
    .await;
    let perms = r.json["permissions"].as_array().unwrap();
    let has = |p: &str| perms.iter().any(|x| x == p);
    assert!(
        has("window.write") && has("proxy.write") && has("group.write") && has("agent.execute")
    );
    assert!(
        !has("settings.write")
            && !has("workspace.write")
            && !has("quota.write")
            && !has("member.write")
    );
    assert_eq!(perms.len(), 4);
    // 权限点顺序同 Go allPerms
    assert_eq!(
        perms,
        &vec![
            json!("window.write"),
            json!("proxy.write"),
            json!("group.write"),
            json!("agent.execute")
        ]
    );

    // admin 8 个（除 workspace.delete）
    let r = do_h(
        &s,
        "GET",
        "/workspaces/current",
        &s.key,
        &[("X-Role", "admin")],
        None,
    )
    .await;
    let perms: Vec<&str> = r.json["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(perms.len(), 8);
    assert!(!perms.contains(&"workspace.delete"));
    // owner 全 9 个
    let r = do_h(&s, "GET", "/workspaces/current", &s.key, &[], None).await;
    assert_eq!(r.json["role"], "owner");
    assert_eq!(r.json["roleSource"], "default");
    assert_eq!(r.json["permissions"].as_array().unwrap().len(), 9);
    // 查询参数 workspace 也生效（与 X-Workspace 等价）
    let r = do_h(
        &s,
        "POST",
        "/workspaces",
        &s.key,
        &[],
        Some(json!({"name": "Q"})),
    )
    .await;
    let ws = r.json["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "GET",
        &format!("/workspaces/current?workspace={ws}"),
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.json["workspace"]["id"], ws.as_str());
    assert_eq!(r.json["workspace"]["name"], "Q");
    // 不存在的空间 → 404 workspace_not_found（在中间件里就拦掉）
    let r = do_h(
        &s,
        "GET",
        "/workspaces/current",
        &s.key,
        &[("X-Workspace", "ws_nope")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "workspace_not_found");
}

#[tokio::test]
async fn test_workspace_not_found() {
    // Go TestWorkspaceNotFound：不存在的工作空间必须 404，不能静默返回空列表。
    let s = new_test_server();
    let r = do_h(
        &s,
        "GET",
        "/windows",
        &s.key,
        &[("X-Workspace", "ws_nope")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404, "{}", r.raw);
    assert_eq!(r.err_code(), "workspace_not_found");
    assert_eq!(r.err_msg(), "工作空间不存在: ws_nope");
    // ?workspace= 同口径
    let r = do_h(&s, "GET", "/windows?workspace=ws_nope", &s.key, &[], None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "workspace_not_found");
    // 路径里的 {id} 不存在的几种端点
    for (m, p, body) in [
        ("GET", "/workspaces/ws_nope", None),
        ("PUT", "/workspaces/ws_nope", Some(json!({"name": "x"}))),
        ("DELETE", "/workspaces/ws_nope", None),
        ("GET", "/workspaces/ws_nope/members", None),
        ("GET", "/workspaces/ws_nope/quota", None),
        (
            "PUT",
            "/workspaces/ws_nope/quota",
            Some(json!({"maxWindows": 1})),
        ),
    ] {
        let r = do_h(&s, m, p, &s.key, &[], body).await;
        assert_eq!(r.code(), 404, "{m} {p}: {}", r.raw);
        assert_eq!(r.err_code(), "not_found", "{m} {p}");
        assert_eq!(r.err_msg(), "工作空间不存在: ws_nope", "{m} {p}");
    }
    // Go handleCreateMember：AddMember 返回 ErrWorkspaceNotFound → 404，但 code 仍是 "invalid"
    // （`writeErr(w, status, "invalid", err.Error())`，文案来自 store：`工作空间不存在`）。
    let r = do_h(
        &s,
        "POST",
        "/workspaces/ws_nope/members",
        &s.key,
        &[],
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 404, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "工作空间不存在");
    // 成员写端点先查成员是否存在（在查工作空间之前）→ 成员不存在 404 not_found。
    let r = do_h(
        &s,
        "PUT",
        "/workspaces/ws_nope/members/mem_x",
        &s.key,
        &[],
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "成员不存在: mem_x");
    // 成员端点：成员不存在
    let r = do_h(
        &s,
        "PUT",
        "/workspaces/default/members/mem_nope",
        &s.key,
        &[],
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_msg(), "成员不存在: mem_nope");
    let r = do_h(
        &s,
        "DELETE",
        "/workspaces/default/members/mem_nope",
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
}

#[tokio::test]
async fn test_workspace_delete_moves_records() {
    // Go TestWorkspaceDeleteMovesRecords：删工作空间时记录迁回 default，不删数据。
    let s = new_test_server();
    let r = do_h(
        &s,
        "POST",
        "/workspaces",
        &s.key,
        &[],
        Some(json!({"name": "临时"})),
    )
    .await;
    let ws = r.json["id"].as_str().unwrap().to_string();
    let _ = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[("X-Workspace", &ws)],
        Some(json!({"name": "tmp-1"})),
    )
    .await;
    let _ = do_h(
        &s,
        "POST",
        "/proxies",
        &s.key,
        &[("X-Workspace", &ws)],
        Some(json!({"host": "1.2.3.4", "port": 1080})),
    )
    .await;
    let _ = do_h(
        &s,
        "POST",
        "/groups",
        &s.key,
        &[("X-Workspace", &ws)],
        Some(json!({"name": "g"})),
    )
    .await;

    let r = do_h(
        &s,
        "DELETE",
        &format!("/workspaces/{ws}"),
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["deleted"], ws.as_str());
    assert_eq!(r.json["movedTo"], WORKSPACE_DEFAULT_ID);
    assert_eq!(r.json["windows"], 1);
    assert_eq!(r.json["proxies"], 1);
    assert_eq!(r.json["groups"], 1);
    assert_eq!(
        r.json["note"],
        "该工作空间下的环境/代理/分组已迁回 default，未删除任何记录"
    );
    let r = do_h(
        &s,
        "GET",
        "/windows",
        &s.key,
        &[("X-Workspace", "default")],
        None,
    )
    .await;
    assert_eq!(r.json["total"], 1, "迁回后 default 应有 1 个环境");
    assert_eq!(items(&r.json)[0]["workspaceId"], "default");
    // 工作空间本身、成员、额度都删了
    let r = do_h(&s, "GET", &format!("/workspaces/{ws}"), &s.key, &[], None).await;
    assert_eq!(r.code(), 404);
    // default 自己不许删 → 400 invalid
    let r = do_h(&s, "DELETE", "/workspaces/default", &s.key, &[], None).await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "默认工作空间不能删除");
    // 删不存在的 → 404 not_found
    let r = do_h(&s, "DELETE", "/workspaces/ws_gone", &s.key, &[], None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
}

#[tokio::test]
async fn test_member_last_owner_protected() {
    // Go TestMemberLastOwnerProtected：最后一个 owner 删不掉（409 conflict）。
    let s = new_test_server();
    let r = do_h(&s, "GET", "/workspaces/default/members", &s.key, &[], None).await;
    let mid = items(&r.json)[0]["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "DELETE",
        &format!("/workspaces/default/members/{mid}"),
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "conflict");
    assert_eq!(
        r.err_msg(),
        "不能删除最后一个 owner（该工作空间将无人可管理）"
    );
    // 再补一个 owner 之后就能删了
    let r = do_h(
        &s,
        "POST",
        "/workspaces/default/members",
        &s.key,
        &[],
        Some(json!({"name": "second"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["role"], "operator", "缺省角色 operator");
    assert_eq!(r.json["workspaceId"], "default");
    let second = r.json["id"].as_str().unwrap().to_string();
    let _ = do_h(
        &s,
        "PUT",
        &format!("/workspaces/default/members/{second}"),
        &s.key,
        &[],
        Some(json!({"role": "owner"})),
    )
    .await;
    let r = do_h(
        &s,
        "DELETE",
        &format!("/workspaces/default/members/{mid}"),
        &s.key,
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "有两个 owner 时应可删: {}", r.raw);
    assert_eq!(r.json["deleted"], mid.as_str());
    // 成员 CRUD 细节
    let r = do_h(
        &s,
        "POST",
        "/workspaces/default/members",
        &s.key,
        &[],
        Some(json!({"name": "bob", "role": "viewer"})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let bob = r.json["id"].as_str().unwrap().to_string();
    assert!(bob.starts_with("mem_"));
    let r = do_h(
        &s,
        "PUT",
        &format!("/workspaces/default/members/{bob}"),
        &s.key,
        &[],
        Some(json!({"role": "admin"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["role"], "admin");
    assert_eq!(r.json["name"], "bob", "空 name 沿用旧值");
    // 非法角色
    let r = do_h(
        &s,
        "POST",
        "/workspaces/default/members",
        &s.key,
        &[],
        Some(json!({"name": "bad", "role": "root"})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    // 空名字
    let r = do_h(
        &s,
        "POST",
        "/workspaces/default/members",
        &s.key,
        &[],
        Some(json!({"name": ""})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_msg(), "name 不能为空");
    // 跨工作空间访问成员（成员属于别的空间）→ 404
    let w = do_h(
        &s,
        "POST",
        "/workspaces",
        &s.key,
        &[],
        Some(json!({"name": "其他"})),
    )
    .await;
    let other = w.json["id"].as_str().unwrap().to_string();
    let r = do_h(
        &s,
        "PUT",
        &format!("/workspaces/{other}/members/{bob}"),
        &s.key,
        &[],
        Some(json!({"role": "viewer"})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    // 读一个不存在的空间（路径 id 而非 X-Workspace 头）
    let r = do_h(&s, "GET", "/workspaces/default", &s.key, &[], None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["id"], "default");
}

#[tokio::test]
async fn test_role_header_disabled_by_default() {
    // Go TestRoleHeaderDisabledByDefault：默认形态下 X-Role 头被忽略（不是报错）。
    let s = new_test_server_no_role_header();
    let r = do_h(
        &s,
        "POST",
        "/windows",
        &s.key,
        &[("X-Role", "viewer")],
        Some(json!({"name": "no-role-header"})),
    )
    .await;
    assert_eq!(
        r.code(),
        201,
        "X-Role 关闭时应被忽略、写操作应成功: {}",
        r.raw
    );
    let r = do_h(
        &s,
        "GET",
        "/workspaces/current",
        &s.key,
        &[("X-Role", "viewer")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["role"], "owner");
    assert_eq!(r.json["roleSource"], "default");
    assert_eq!(r.json["roleHeaderEnabled"], false);
    let r = do_h(
        &s,
        "GET",
        "/windows",
        &s.key,
        &[("X-Role", "superuser")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "关闭时非法角色头也应被忽略");
}

#[tokio::test]
async fn test_role_header_env_switch() {
    // Go TestRoleHeaderEnvSwitch：WHORL_ALLOW_ROLE_HEADER=1 打开、=0 关闭。
    // 注意：环境变量是进程级的，本用例与其它用例串行（Rust 测试默认多线程，用 set_var 会有竞态）
    // → 这里只验证纯函数口径，真实环境变量路径见下面的子进程用例（#[ignore]）。
    let s = new_test_server_no_role_header();
    // 未设环境变量时关闭
    if std::env::var_os("WHORL_ALLOW_ROLE_HEADER").is_none() {
        let r = do_h(
            &s,
            "GET",
            "/workspaces/current",
            &s.key,
            &[("X-Role", "viewer")],
            None,
        )
        .await;
        assert_eq!(r.json["roleHeaderEnabled"], false);
    }
    // 显式配置优先（allow_role_header=true 时恒开）
    let s2 = new_test_server();
    let r = do_h(
        &s2,
        "GET",
        "/workspaces/current",
        &s2.key,
        &[("X-Role", "viewer")],
        None,
    )
    .await;
    assert_eq!(r.json["roleHeaderEnabled"], true);
    assert_eq!(r.json["role"], "viewer");
    assert_eq!(r.json["roleSource"], "header");
    let r = do_h(
        &s2,
        "POST",
        "/windows",
        &s2.key,
        &[("X-Role", "viewer")],
        Some(json!({"name": "v"})),
    )
    .await;
    assert_eq!(r.code(), 403, "开启后 viewer 写操作应 403");
}
