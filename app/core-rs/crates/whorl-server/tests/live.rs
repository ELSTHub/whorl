//! 真实 TCP 绑定：只监听回环地址；通过裸 HTTP/1.1 请求验证中间件链在真 socket 上的行为。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::new_test_server;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn http_get(port: u16, raw: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    stream.write_all(raw.as_bytes()).await.expect("write");
    let mut buf = Vec::new();
    // 服务端 keep-alive，读到超时或 EOF 为止（请求里带 Connection: close）。
    let mut chunk = [0u8; 4096];
    loop {
        match tokio::time::timeout(Duration::from_millis(700), stream.read(&mut chunk)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => buf.extend_from_slice(&chunk[..n]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn serves_on_loopback_only_and_answers_http() {
    let s = new_test_server();
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    assert!(addr.ip().is_loopback(), "测试服务也只绑回环: {addr}");
    let app: whorl_server::SharedApp = Arc::clone(&s.app);
    let server = tokio::spawn(async move {
        axum::serve(listener, whorl_server::build_router(app))
            .await
            .expect("serve");
    });

    // /health 免鉴权
    let resp = http_get(
        addr.port(),
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    let lower = resp.to_ascii_lowercase();
    assert!(
        !lower.contains("access-control-allow-origin"),
        "默认同源不发 ACAO: {resp}"
    );
    assert!(
        lower.contains("content-type: application/json; charset=utf-8"),
        "{resp}"
    );
    assert!(resp.contains("\"ok\":true"), "{resp}");
    assert!(
        !resp.contains("\"kernel\""),
        "/health 不暴露内核路径: {resp}"
    );
    assert!(resp.ends_with('\n'), "JSON 响应末尾带换行");

    // 无 key → 401
    let resp = http_get(
        addr.port(),
        "GET /windows HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 401 Unauthorized"), "{resp}");
    assert!(resp.contains("\"code\":\"unauthorized\""), "{resp}");

    // 带 key → 200 + items
    let req = format!(
        "GET /windows HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        s.key
    );
    let resp = http_get(addr.port(), &req).await;
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains("\"items\":[]"), "{resp}");
    assert!(resp.contains("\"workspace\":\"default\""), "{resp}");

    // OPTIONS 预检 → 204 + CORS 头
    let resp = http_get(
        addr.port(),
        "OPTIONS /windows HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 204 No Content"), "{resp}");
    let lower = resp.to_ascii_lowercase();
    assert!(
        lower.contains(
            "access-control-allow-headers: authorization,content-type,x-workspace,mcp-session-id\r\n"
        ),
        "{resp}"
    );
    assert!(!lower.contains("x-role"), "X-Role 不应再被广告: {resp}");

    // 占位路由 → 501（动态取一条仍占位的 GET 路由：占位集合随第二轮推进缩小）。
    if let Some(entry) = whorl_server::placeholder_routes()
        .into_iter()
        .find(|e| e.starts_with("GET "))
    {
        let pattern = entry.split_once(' ').map(|(_, p)| p).unwrap_or("/");
        let path = pattern.replace("{id}", "x").replace("{jobId}", "kjob_x");
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
            s.key
        );
        let resp = http_get(addr.port(), &req).await;
        assert!(
            resp.starts_with("HTTP/1.1 501 Not Implemented"),
            "{entry}: {resp}"
        );
    }

    server.abort();
}

#[tokio::test]
async fn loopback_bind_rejects_public_interfaces() {
    // serve::loopback_addr 的拒绝路径（不会真的尝试绑定非回环地址）。
    for bad in ["0.0.0.0:52800", "192.168.1.10:52800", "[::]:52800"] {
        let err = whorl_server::loopback_addr(bad).expect_err("非回环应被拒");
        assert!(err.contains("只允许监听回环地址"), "{err}");
    }
    assert!(whorl_server::loopback_addr("127.0.0.1:52800").is_ok());
    assert_eq!(whorl_server::DEFAULT_ADDR, "127.0.0.1:52800");
}
