//! 隐式 TLS 分支（`Config::TLS=true`）：本机自签证书 + mock IMAP。
//!
//! - `insecure=true`（Go `InsecureSkipVerify: true`）→ 握手成功，能完成 LOGIN/SELECT/FETCH；
//! - `insecure=false` → 自签证书不被 webpki-roots 信任，Dial 必须失败；
//! - 对端不是 TLS（明文 IMAP 端口）→ TLS 握手失败，不挂死。
//!
//! 证书是 `tests/fixtures/{cert,key}.der`：一次性用 Go `crypto/x509` 生成的自签 RSA-2048，
//! SAN=DNS:localhost, IP:127.0.0.1，有效期 10 年。

use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;
use whorl_mail::mail::{Config, ExtractOptions, MailError, Message, dial, extract_code};
use whorl_mail::{MockServer, mock};

const CERT_DER: &[u8] = include_bytes!("fixtures/cert.der");
const KEY_DER: &[u8] = include_bytes!("fixtures/key.der");

#[allow(deprecated)]
fn server_config() -> ServerConfig {
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let certs = vec![tokio_rustls::rustls::pki_types::CertificateDer::from(
        CERT_DER.to_vec(),
    )];
    let key = PrivateKeyDer::try_from(KEY_DER.to_vec()).expect("private key der");
    ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .expect("server cert")
}

/// 起一个"隐式 TLS 的 mock IMAP"：TLS 握手后把解密流交给 mock 的会话处理。
async fn start_tls_imap(msgs: Vec<Message>) -> (u16, Config, tokio::task::JoinHandle<()>) {
    let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = ln.local_addr().expect("addr").port();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config()));
    let cfg = Config {
        host: "127.0.0.1".into(),
        port: i64::from(port),
        username: "u".into(),
        password: "p".into(),
        mailbox: "INBOX".into(),
        tls: true,
        insecure: true,
    };
    let session_cfg = cfg.clone();
    let task = tokio::spawn(async move {
        while let Ok((tcp, _)) = ln.accept().await {
            let acceptor = acceptor.clone();
            let cfg = session_cfg.clone();
            let msgs = msgs.clone();
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(tcp).await else {
                    return;
                };
                // 把 TlsStream 作为 mock 连接的传输：复用 mock 的协议实现（经内存通道转发）
                let (mut client_side, server_side) = tokio::io::duplex(64 * 1024);
                let cfg2 = cfg.clone();
                let mock_task = tokio::spawn(async move {
                    // 用一个假的 TcpStream 不可行；直接把 server_side 当作会话流 → 通过 serve_over 泛型入口
                    whorl_mail::mock::serve_stream(server_side, cfg2, msgs).await;
                });
                let mut tls2 = tls;
                let _ = tokio::io::copy_bidirectional(&mut client_side, &mut tls2).await;
                let _ = mock_task.await;
            });
        }
    });
    (port, cfg, task)
}

fn sample() -> Vec<Message> {
    vec![
        Message {
            seq: 1,
            subject: "你的验证码".into(),
            from: "noreply@example.com".into(),
            body: "验证码是 551234".into(),
            ..Message::default()
        },
        Message {
            seq: 2,
            subject: "welcome".into(),
            from: "hi@example.com".into(),
            body: "hello".into(),
            ..Message::default()
        },
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_insecure_roundtrip_with_self_signed_server() {
    let (port, cfg, task) = start_tls_imap(sample()).await;
    assert_eq!(cfg.port, i64::from(port));
    assert_eq!(cfg.addr(), format!("127.0.0.1:{port}"));
    let mut c = dial(cfg.clone(), Duration::from_secs(5))
        .await
        .expect("insecure TLS 应握手成功");
    c.login().await.expect("LOGIN over TLS");
    assert_eq!(c.select().await.expect("SELECT"), 2);
    let msgs = c.fetch_recent(5).await.expect("FETCH over TLS");
    assert_eq!(msgs.len(), 2);
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("extract");
    assert_eq!(got.code, "551234", "中文主题/正文经 TLS 往返后应可解析");
    assert_eq!(msgs[0].subject, "你的验证码");
    c.logout().await;
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_verified_mode_rejects_self_signed() {
    let (port, mut cfg, task) = start_tls_imap(sample()).await;
    cfg.insecure = false;
    let t0 = std::time::Instant::now();
    let err = dial(cfg, Duration::from_secs(5))
        .await
        .err()
        .expect("自签证书在 insecure=false 时必须被拒");
    assert!(
        t0.elapsed() < Duration::from_secs(4),
        "应快速失败而不是等满超时"
    );
    assert!(matches!(err, MailError::Dial { .. }), "{err:?}");
    let msg = err.to_string();
    assert!(
        msg.starts_with(&format!("连不上 IMAP 127.0.0.1:{port}: ")),
        "{msg}"
    );
    assert!(
        msg.contains("certificate")
            || msg.contains("UnknownIssuer")
            || msg.contains("BadSignature")
            || msg.contains("invalid peer certificate"),
        "拒因应为证书校验失败: {msg}"
    );
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_flag_against_plain_imap_server_fails() {
    let srv = MockServer::new("u", "p", sample()).await.expect("mock");
    let mut cfg = srv.config();
    cfg.tls = true;
    cfg.insecure = true;
    // 明文 IMAP 收到 ClientHello 后会回 "* OK ..." 文本 → rustls 判非法记录
    let err = dial(cfg, Duration::from_secs(3))
        .await
        .err()
        .expect("对明文服务端发起 TLS 应失败");
    assert!(matches!(err, MailError::Dial { .. }), "{err:?}");
    assert!(
        err.to_string().starts_with("连不上 IMAP 127.0.0.1:"),
        "{err}"
    );
    srv.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_handshake_timeout_and_hostname_san() {
    // 连上但不做 TLS：应按 timeout 失败而不是挂死
    let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = ln.local_addr().expect("addr").port();
    let hold = tokio::spawn(async move {
        let mut keep = Vec::new();
        while let Ok((mut s, _)) = ln.accept().await {
            // 立即写乱码让 rustls 快速失败（或保持静默由超时兜底）
            let _ = s.write_all(b"not tls at all\r\n").await;
            keep.push(s);
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
    let cfg = Config {
        host: "127.0.0.1".into(),
        port: i64::from(port),
        username: "u".into(),
        password: "p".into(),
        tls: true,
        insecure: true,
        mailbox: "INBOX".into(),
    };
    let t0 = std::time::Instant::now();
    let err = dial(cfg, Duration::from_millis(500))
        .await
        .err()
        .expect("应失败");
    assert!(
        t0.elapsed() < Duration::from_secs(4),
        "应快速返回: {:?}",
        t0.elapsed()
    );
    assert!(err.to_string().contains("连不上 IMAP"), "{err}");
    hold.abort();

    // 证书 SAN 只有 localhost/127.0.0.1：host="localhost" 应成功（insecure）
    let (port, mut cfg, task) = start_tls_imap(sample()).await;
    cfg.host = "localhost".into();
    let mut c = dial(cfg, Duration::from_secs(5))
        .await
        .expect("localhost 也应可连");
    c.login().await.expect("login");
    c.logout().await;
    task.abort();
    assert!(port > 0);
}

#[test]
fn mock_render_roundtrip_for_tls_fixture() {
    // 与 TLS 无关但复用同一夹具：确认 mock 渲染的 RFC822 可被本地解析（防止夹具与实现漂移）
    let raw = mock::render_rfc822(&sample()[0]);
    let m = whorl_mail::mail::parse_message(1, &raw);
    assert_eq!(m.body, "验证码是 551234");
    assert_eq!(m.subject, "你的验证码");
}
