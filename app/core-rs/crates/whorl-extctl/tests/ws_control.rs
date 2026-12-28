//! 双向 WebSocket 控制通道（`/v1/control/ws`）端到端集成测试。

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use whorl_extctl::{
    ControlCommand, ControlError, CookieItem, DownloadItem, ElementLocation, ElementRect, Server,
    SnapshotNode, SnapshotResult, TabInfo, ViewportSize, WaitCondition,
};

type ClientWs = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn ws_url(port: u16, token: Option<&str>) -> String {
    match token {
        Some(t) => format!("ws://127.0.0.1:{port}/v1/control/ws?token={t}"),
        None => format!("ws://127.0.0.1:{port}/v1/control/ws"),
    }
}

async fn dial_with_headers(
    url: &str,
    origin: Option<&str>,
    session_header: Option<&str>,
) -> Result<ClientWs, WsError> {
    let mut req = url.into_client_request()?;
    if let Some(orig) = origin {
        req.headers_mut()
            .insert("Origin", HeaderValue::from_str(orig).unwrap());
    }
    if let Some(tok) = session_header {
        req.headers_mut()
            .insert("X-Whorl-Session", HeaderValue::from_str(tok).unwrap());
    }
    let (ws, _resp) = connect_async(req).await?;
    Ok(ws)
}

fn assert_http_status(err: WsError, expected: u16) {
    match err {
        WsError::Http(resp) => {
            assert_eq!(resp.status().as_u16(), expected, "unexpected HTTP status");
        }
        other => panic!("expected HTTP {expected}, got {other:?}"),
    }
}

async fn recv_json(ws: &mut ClientWs) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .expect("recv timed out")
            .expect("stream ended")
            .expect("ws frame error");
        if let Message::Text(txt) = msg {
            return serde_json::from_str(&txt).expect("valid json frame");
        }
    }
}

async fn send_json(ws: &mut ClientWs, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn rejects_missing_wrong_token_and_web_origin() {
    let srv = Server::start().await.unwrap();
    let port = srv.port();
    let token = srv.token().to_string();

    // 缺少 token -> 403
    let err = dial_with_headers(&ws_url(port, None), Some("chrome-extension://abcdef"), None)
        .await
        .unwrap_err();
    assert_http_status(err, 403);

    // 错误 token -> 403
    let err = dial_with_headers(
        &ws_url(port, Some("deadbeef")),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap_err();
    assert_http_status(err, 403);

    // 恶意网页 Origin + 正确 token -> 403
    let err = dial_with_headers(
        &ws_url(port, Some(&token)),
        Some("https://evil.example"),
        None,
    )
    .await
    .unwrap_err();
    assert_http_status(err, 403);

    // 本地网页 Origin -> 403
    let err = dial_with_headers(&ws_url(port, Some(&token)), Some("http://127.0.0.1"), None)
        .await
        .unwrap_err();
    assert_http_status(err, 403);

    assert!(!srv.is_control_connected());
    srv.close();
}

#[tokio::test]
async fn extension_origin_handshake_and_wait_control_ready() {
    let srv = Server::start().await.unwrap();
    assert!(!srv.is_control_connected());

    let waiter = {
        let s = Arc::clone(&srv);
        tokio::spawn(async move { s.wait_control_ready(Duration::from_secs(3)).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiter.is_finished());

    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .expect("chrome-extension origin + valid token should connect");

    tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .unwrap()
        .unwrap()
        .expect("wait_control_ready should succeed");
    assert!(srv.is_control_connected());

    // 测试 Ping -> Pong 保活响应
    ws.send(Message::Ping(b"keepalive".to_vec().into()))
        .await
        .unwrap();
    let pong = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(pong, Message::Pong(b"keepalive".to_vec().into()));

    srv.close();
}

#[tokio::test]
async fn bidirectional_commands_roundtrip() {
    let srv = Server::start().await.unwrap();
    // 同时验证使用 X-Whorl-Session 头与无 Origin（原生工具）握手
    let mut ws = dial_with_headers(&ws_url(srv.port(), None), None, Some(srv.token()))
        .await
        .expect("header token + absent origin should connect");
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let mock_ext = tokio::spawn(async move {
        for _ in 0..7 {
            let req = recv_json(&mut ws).await;
            assert_eq!(req["v"], 1);
            let id = req["id"].as_str().unwrap().to_string();
            let resp = match req["type"].as_str().unwrap() {
                "navigate" => {
                    assert_eq!(req["url"], "https://example.com");
                    json!({"id": id, "ok": true, "result": null})
                }
                "snapshot" => json!({
                    "id": id,
                    "ok": true,
                    "result": {
                        "url": "https://example.com",
                        "title": "Example Domain",
                        "tree": [{
                            "role": "button",
                            "name": "Submit",
                            "ref": "e1",
                            "tag": "button",
                            "text": "Submit",
                            "depth": 0,
                            "disabled": false,
                            "children": []
                        }],
                        "markdown": "# Example Domain",
                        "nodeCount": 1,
                        "truncated": false
                    }
                }),
                "clickRef" => {
                    assert_eq!(req["ref"], "e1");
                    json!({"id": id, "ok": true})
                }
                "tabsList" => json!({
                    "id": id,
                    "ok": true,
                    "result": [{
                        "id": 42,
                        "windowId": 1,
                        "index": 0,
                        "url": "https://example.com",
                        "title": "Example",
                        "active": true
                    }]
                }),
                "cookiesGet" => {
                    assert_eq!(req["url"], "https://example.com");
                    json!({
                        "id": id,
                        "ok": true,
                        "result": [{
                            "name": "sid",
                            "value": "xyz",
                            "domain": "example.com",
                            "path": "/",
                            "secure": true,
                            "httpOnly": true
                        }]
                    })
                }
                "screenshot" => json!({
                    "id": id,
                    "ok": true,
                    "result": "iVBORw0KGgoAAAANSUhEUg=="
                }),
                "downloadsList" => json!({
                    "id": id,
                    "ok": true,
                    "result": [{
                        "id": 7,
                        "url": "https://example.com/a.zip",
                        "filename": "a.zip",
                        "state": "complete",
                        "bytesReceived": 1024,
                        "totalBytes": 1024,
                        "paused": false
                    }]
                }),
                other => panic!("unexpected command: {other}"),
            };
            send_json(&mut ws, resp).await;
        }
        ws
    });

    srv.navigate("https://example.com").await.unwrap();

    let snap = srv.snapshot().await.unwrap();
    assert_eq!(
        snap,
        SnapshotResult {
            url: "https://example.com".to_string(),
            title: "Example Domain".to_string(),
            tree: vec![SnapshotNode {
                role: "button".to_string(),
                name: "Submit".to_string(),
                r#ref: Some("e1".to_string()),
                tag: "button".to_string(),
                text: "Submit".to_string(),
                value: String::new(),
                depth: 0,
                disabled: false,
                children: vec![],
            }],
            markdown: "# Example Domain".to_string(),
            node_count: 1,
            truncated: false,
        }
    );

    srv.click_ref("e1").await.unwrap();

    let tabs = srv.tabs_list().await.unwrap();
    assert_eq!(
        tabs,
        vec![TabInfo {
            id: 42,
            window_id: 1,
            index: 0,
            url: "https://example.com".to_string(),
            title: "Example".to_string(),
            active: true,
        }]
    );

    let cookies = srv.cookies_get(Some("https://example.com")).await.unwrap();
    assert_eq!(
        cookies,
        vec![CookieItem {
            name: "sid".to_string(),
            value: "xyz".to_string(),
            domain: "example.com".to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            same_site: None,
            expires: None,
            ..Default::default()
        }]
    );

    let png = srv.screenshot().await.unwrap();
    assert_eq!(png, "iVBORw0KGgoAAAANSUhEUg==");

    let downloads = srv.downloads_list().await.unwrap();
    assert_eq!(
        downloads,
        vec![DownloadItem {
            id: 7,
            url: "https://example.com/a.zip".to_string(),
            filename: "a.zip".to_string(),
            state: "complete".to_string(),
            bytes_received: 1024,
            total_bytes: 1024,
            paused: false,
        }]
    );

    let _ws = mock_ext.await.unwrap();
    srv.close();
}

#[tokio::test]
async fn execution_error_and_protocol_error_mapping() {
    let srv = Server::start().await.unwrap();
    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let responder = tokio::spawn(async move {
        // 1) 标准 tagged Execution 错误
        let req1 = recv_json(&mut ws).await;
        send_json(
            &mut ws,
            json!({
                "id": req1["id"],
                "ok": false,
                "error": {"code": "execution", "message": "element e9 not found"}
            }),
        )
        .await;

        // 2) 简写字符串错误 -> 也映射到 Execution
        let req2 = recv_json(&mut ws).await;
        send_json(
            &mut ws,
            json!({
                "id": req2["id"],
                "ok": false,
                "error": "tab crashed"
            }),
        )
        .await;

        // 3) 类型不匹配的 result -> Protocol 错误
        let req3 = recv_json(&mut ws).await;
        send_json(
            &mut ws,
            json!({
                "id": req3["id"],
                "ok": true,
                "result": 12345
            }),
        )
        .await;
        ws
    });

    let err1 = srv.click_ref("e9").await.unwrap_err();
    assert_eq!(
        err1,
        ControlError::Execution {
            message: "element e9 not found".to_string()
        }
    );

    let err2 = srv.press_key("Enter").await.unwrap_err();
    assert_eq!(
        err2,
        ControlError::Execution {
            message: "tab crashed".to_string()
        }
    );

    let err3 = srv.tabs_list().await.unwrap_err();
    assert!(matches!(err3, ControlError::Protocol { .. }), "{err3:?}");

    let _ws = responder.await.unwrap();
    srv.close();
}

#[tokio::test]
async fn command_timeout_returns_timeout_and_allows_subsequent_calls() {
    let srv = Server::start().await.unwrap();
    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    // 扩展收下 waitFor 但不回包，触发服务端超时
    let responder = tokio::spawn(async move {
        let req1 = recv_json(&mut ws).await;
        assert_eq!(req1["type"], "waitFor");
        // 等后续命令进来后再正常回包，验证通道健康且迟到响应不串台
        let req2 = recv_json(&mut ws).await;
        send_json(&mut ws, json!({"id": req1["id"], "ok": true})).await;
        send_json(&mut ws, json!({"id": req2["id"], "ok": true, "result": []})).await;
        ws
    });

    let err = srv
        .wait_for(WaitCondition::Load, Duration::from_millis(80))
        .await
        .unwrap_err();
    assert!(matches!(err, ControlError::Timeout { .. }), "{err:?}");

    let tabs = srv.tabs_list().await.unwrap();
    assert!(tabs.is_empty());

    let _ws = responder.await.unwrap();
    srv.close();
}

#[tokio::test]
async fn disconnect_and_server_close_fail_inflight_with_closed() {
    // 场景 A：扩展主动断连立即唤醒在途命令返回 Closed
    let srv = Server::start().await.unwrap();
    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let s1 = Arc::clone(&srv);
    let inflight = tokio::spawn(async move { s1.tabs_list().await });
    let _req = recv_json(&mut ws).await;
    ws.close(None).await.unwrap();
    drop(ws);

    let err = tokio::time::timeout(Duration::from_secs(2), inflight)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(err, ControlError::Closed);
    // 等待连接状态同步为 false
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(!srv.is_control_connected());
    srv.close();

    // 场景 B：Server::close() 立即唤醒在途命令与 wait_control_ready 返回 Closed
    let srv2 = Server::start().await.unwrap();
    let mut ws2 = dial_with_headers(
        &ws_url(srv2.port(), Some(srv2.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv2.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let s2 = Arc::clone(&srv2);
    let inflight2 = tokio::spawn(async move { s2.downloads_list().await });
    let _req2 = recv_json(&mut ws2).await;
    srv2.close();

    let err2 = tokio::time::timeout(Duration::from_secs(2), inflight2)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(err2, ControlError::Closed);
    assert_eq!(
        srv2.wait_control_ready(Duration::from_secs(1))
            .await
            .unwrap_err(),
        ControlError::Closed
    );
}

#[tokio::test]
async fn cookie_item_extended_fields_roundtrip_over_ws() {
    let srv = Server::start().await.unwrap();
    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let pk = json!({"topLevelSite": "https://example.com", "hasCrossSiteAncestor": false});
    let expected = vec![
        CookieItem {
            name: "__Host-sid".to_string(),
            value: "v1".to_string(),
            domain: "example.com".to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            same_site: Some("no_restriction".to_string()),
            expires: None,
            host_only: Some(true),
            session: Some(true),
            store_id: Some("0".to_string()),
            partition_key: Some(pk.clone()),
        },
        CookieItem {
            name: "persist".to_string(),
            value: "v2".to_string(),
            domain: ".example.com".to_string(),
            path: "/app".to_string(),
            secure: false,
            http_only: false,
            same_site: Some("lax".to_string()),
            expires: Some(1_800_000_000.5),
            host_only: Some(false),
            session: Some(false),
            store_id: Some("0".to_string()),
            partition_key: None,
        },
    ];
    let expected_for_mock = expected.clone();

    let mock_ext = tokio::spawn(async move {
        // 1) cookiesGet 返回带扩展字段的 camelCase CookieItem 列表
        let req1 = recv_json(&mut ws).await;
        assert_eq!(req1["type"], "cookiesGet");
        assert!(req1.get("url").is_none());
        let result_json = serde_json::to_value(&expected_for_mock).unwrap();
        assert_eq!(result_json[0]["hostOnly"], true);
        assert_eq!(result_json[0]["session"], true);
        assert_eq!(result_json[0]["storeId"], "0");
        assert_eq!(result_json[0]["partitionKey"], pk);
        assert_eq!(result_json[0]["httpOnly"], true);
        assert_eq!(result_json[0]["sameSite"], "no_restriction");
        assert!(result_json[0].get("host_only").is_none());
        assert!(result_json[0].get("store_id").is_none());
        assert!(result_json[0].get("partition_key").is_none());
        assert!(result_json[0].get("expires").is_none());
        assert_eq!(result_json[1]["hostOnly"], false);
        assert_eq!(result_json[1]["session"], false);
        assert!(result_json[1].get("partitionKey").is_none());
        send_json(
            &mut ws,
            json!({"id": req1["id"], "ok": true, "result": result_json}),
        )
        .await;

        // 2) cookiesSet 下发 camelCase CookieItem
        let req2 = recv_json(&mut ws).await;
        assert_eq!(req2["type"], "cookiesSet");
        let sent: CookieItem = serde_json::from_value(req2["cookie"].clone()).unwrap();
        assert_eq!(sent, expected_for_mock[0]);
        assert_eq!(req2["cookie"]["hostOnly"], true);
        assert_eq!(req2["cookie"]["session"], true);
        assert_eq!(req2["cookie"]["storeId"], "0");
        assert_eq!(req2["cookie"]["partitionKey"], pk);
        assert!(req2["cookie"].get("host_only").is_none());
        assert!(req2["cookie"].get("partition_key").is_none());
        send_json(&mut ws, json!({"id": req2["id"], "ok": true})).await;
        ws
    });

    let got = srv.cookies_get(None).await.unwrap();
    assert_eq!(got, expected);
    // serde 往返一致
    let ser = serde_json::to_string(&got[0]).unwrap();
    let de: CookieItem = serde_json::from_str(&ser).unwrap();
    assert_eq!(de, got[0]);

    srv.cookies_set(expected[0].clone()).await.unwrap();

    let _ws = mock_ext.await.unwrap();
    srv.close();
}

#[tokio::test]
async fn locate_hover_and_scroll_roundtrip_over_ws() {
    let cmd = ControlCommand::Scroll {
        delta_x: 12.5,
        delta_y: 240.0,
    };
    let encoded = serde_json::to_value(&cmd).unwrap();
    assert_eq!(
        encoded,
        json!({"type": "scroll", "delta_x": 12.5, "delta_y": 240.0})
    );
    let decoded: ControlCommand = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, cmd);
    let scroll_default: ControlCommand = serde_json::from_value(json!({"type": "scroll"})).unwrap();
    assert_eq!(
        scroll_default,
        ControlCommand::Scroll {
            delta_x: 0.0,
            delta_y: 0.0
        }
    );
    let loc_cmd = serde_json::to_value(ControlCommand::LocateRef {
        ref_id: "e7".to_string(),
    })
    .unwrap();
    assert_eq!(loc_cmd, json!({"type": "locateRef", "ref": "e7"}));

    let srv = Server::start().await.unwrap();
    let mut ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://abcdef"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    let expected_loc = ElementLocation {
        r#ref: "e7".to_string(),
        rect: ElementRect {
            left: 10.5,
            top: 120.0,
            width: 200.0,
            height: 44.0,
        },
        viewport: ViewportSize {
            width: 1280.0,
            height: 800.0,
        },
        tag: "input".to_string(),
        is_input: true,
        is_content_editable: false,
    };
    let loc_for_mock = expected_loc.clone();

    let mock_ext = tokio::spawn(async move {
        let req1 = recv_json(&mut ws).await;
        assert_eq!(req1["type"], "locateRef");
        assert_eq!(req1["ref"], "e7");
        send_json(
            &mut ws,
            json!({
                "id": req1["id"],
                "ok": true,
                "result": serde_json::to_value(&loc_for_mock).unwrap()
            }),
        )
        .await;

        let req2 = recv_json(&mut ws).await;
        assert_eq!(req2["type"], "hoverRef");
        assert_eq!(req2["ref"], "e7");
        send_json(
            &mut ws,
            json!({"id": req2["id"], "ok": true, "result": {"ref": "e7", "hovered": true}}),
        )
        .await;

        let req3 = recv_json(&mut ws).await;
        assert_eq!(req3["type"], "scroll");
        assert_eq!(req3["delta_x"], 15.0);
        assert_eq!(req3["delta_y"], -320.0);
        send_json(
            &mut ws,
            json!({
                "id": req3["id"],
                "ok": true,
                "result": {"scrolled": true, "deltaX": 15.0, "deltaY": -320.0, "scrollX": 15.0, "scrollY": 320.0}
            }),
        )
        .await;
        ws
    });

    let got_loc = srv.locate_ref("e7").await.unwrap();
    assert_eq!(got_loc, expected_loc);
    assert_eq!(
        serde_json::to_value(&got_loc).unwrap()["isContentEditable"],
        false
    );
    srv.hover_ref("e7").await.unwrap();
    srv.scroll(15.0, -320.0).await.unwrap();

    let _ws = mock_ext.await.unwrap();
    srv.close();
}

#[tokio::test]
async fn reconnect_replaces_old_connection_cleanly() {
    let srv = Server::start().await.unwrap();
    let mut old_ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://first"),
        None,
    )
    .await
    .unwrap();
    srv.wait_control_ready(Duration::from_secs(2))
        .await
        .unwrap();

    // 在旧连接上发起一个未完成命令，重连时应立即失败为 Closed
    let s1 = Arc::clone(&srv);
    let old_call = tokio::spawn(async move { s1.tabs_list().await });
    let _old_req = recv_json(&mut old_ws).await;

    // 新连接上线顶替旧连接
    let mut new_ws = dial_with_headers(
        &ws_url(srv.port(), Some(srv.token())),
        Some("chrome-extension://second"),
        None,
    )
    .await
    .unwrap();

    let old_err = tokio::time::timeout(Duration::from_secs(2), old_call)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(old_err, ControlError::Closed);

    // 旧连接应收到平滑关闭帧或 EOF
    let old_next = tokio::time::timeout(Duration::from_secs(2), old_ws.next())
        .await
        .expect("old connection should close promptly");
    assert!(
        matches!(old_next, None | Some(Ok(Message::Close(_))) | Some(Err(_))),
        "old ws should close, got {old_next:?}"
    );
    assert!(srv.is_control_connected());

    // 新连接可正常处理命令
    let responder = tokio::spawn(async move {
        let req = recv_json(&mut new_ws).await;
        assert_eq!(req["type"], "tabNew");
        assert_eq!(req["url"], "https://new.example");
        send_json(
            &mut new_ws,
            json!({
                "id": req["id"],
                "ok": true,
                "result": {
                    "id": 99,
                    "windowId": 2,
                    "index": 1,
                    "url": "https://new.example",
                    "title": "New Tab",
                    "active": true
                }
            }),
        )
        .await;
        new_ws
    });

    let tab = srv.tab_new("https://new.example").await.unwrap();
    assert_eq!(tab.id, 99);
    assert_eq!(tab.url, "https://new.example");

    let _new_ws = responder.await.unwrap();
    srv.close();
}
