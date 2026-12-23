//! relay 协议字节层的单元测试（握手 / 地址编解码 / RFC1929 / 错误路径）。
//! 端到端链路（mock SOCKS5 / HTTP 上游 / echo）在 `tests/relay_chain.rs`。

use super::*;

fn mk_up(proto: &str, host: &str, port: i64) -> Upstream {
    Upstream {
        protocol: proto.into(),
        host: host.into(),
        port,
        username: String::new(),
        password: String::new(),
    }
}

#[test]
fn join_host_port_matches_go() {
    assert_eq!(join_host_port("127.0.0.1", 8080), "127.0.0.1:8080");
    assert_eq!(join_host_port("example.com", 443), "example.com:443");
    assert_eq!(join_host_port("::1", 1080), "[::1]:1080");
    assert_eq!(join_host_port("[::1]", 1080), "[::1]:1080");
    assert_eq!(join_host_port("fe80::1%eth0", 80), "[fe80::1%eth0]:80");
    assert_eq!(mk_up("socks5", "5.5.5.5", 443).addr(), "5.5.5.5:443");
}

#[test]
fn upstream_valid_rules() {
    assert!(mk_up("", "h", 1).valid());
    assert!(!mk_up("socks5", "", 1080).valid());
    assert!(!mk_up("socks5", "h", 0).valid());
    assert!(!mk_up("socks5", "h", -1).valid());
}

#[test]
fn append_addr_ipv4_ipv6_domain() {
    let mut b = Vec::new();
    append_addr(&mut b, "1.2.3.4", 8080);
    assert_eq!(b, [0x01, 1, 2, 3, 4, 0x1F, 0x90]);

    let mut b = Vec::new();
    append_addr(&mut b, "::1", 443);
    assert_eq!(b[0], 0x04);
    assert_eq!(b.len(), 1 + 16 + 2);
    assert_eq!(&b[17..], &[0x01, 0xBB]);

    // IPv4-mapped IPv6 → 按 IPv4 写（Go net.ParseIP(...).To4()）
    let mut b = Vec::new();
    append_addr(&mut b, "::ffff:1.2.3.4", 80);
    assert_eq!(b, [0x01, 1, 2, 3, 4, 0x00, 0x50]);

    // 域名原样透传，不解析
    let mut b = Vec::new();
    append_addr(&mut b, "example.com", 443);
    assert_eq!(b[0], 0x03);
    assert_eq!(b[1], 11);
    assert_eq!(&b[2..13], b"example.com");
    assert_eq!(&b[13..], &[0x01, 0xBB]);

    // 超过 255 字节截断到 255
    let long = "a".repeat(300);
    let mut b = Vec::new();
    append_addr(&mut b, &long, 1);
    assert_eq!(b[0], 0x03);
    assert_eq!(b[1], 255);
    assert_eq!(b.len(), 2 + 255 + 2);

    // 端口按 u16 截断（Go uint16(port)）
    let mut b = Vec::new();
    append_addr(&mut b, "1.1.1.1", 0x10001);
    assert_eq!(&b[5..], &[0x00, 0x01]);
}

#[tokio::test]
async fn handshake_accepts_no_auth_connect_domain() {
    // 客户端先发 greeting（05 01 00），再发 CONNECT 请求（05 01 00 ATYP ...）
    let mut wire = vec![0x05, 0x01, 0x00, 0x05, 0x01, 0x00];
    append_addr(&mut wire, "target.example", 8443);
    assert_eq!(&wire[..7], &[0x05, 0x01, 0x00, 0x05, 0x01, 0x00, 0x03]);
    let mut w = Wire::new(wire);
    let d = handshake(&mut w).await.expect("handshake");
    assert_eq!(d.host, "target.example");
    assert_eq!(d.port, 8443);
    assert_eq!(d.protocol, "");
    assert_eq!(w.written(), vec![0x05, 0x00], "greeting 应答应为 05 00");
    // 客户端提供了多种方式（含 0x00）也选无认证
    let req = vec![
        0x05, 0x02, 0x02, 0x00, 0x05, 0x01, 0x00, 0x01, 9, 9, 9, 9, 0x00, 0x50,
    ];
    let mut w = Wire::new(req);
    let d = handshake(&mut w).await.expect("multi method");
    assert_eq!((d.host.as_str(), d.port), ("9.9.9.9", 80));
}

/// 读位置与写缓冲分离的字节流：读从 `data[pos..]` 前进，写追加到 `out`（不覆盖未读输入）。
struct Wire {
    data: Vec<u8>,
    pos: usize,
    out: Vec<u8>,
}

impl Wire {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            pos: 0,
            out: Vec::new(),
        }
    }
    fn written(&self) -> &[u8] {
        &self.out
    }
}

impl AsyncRead for Wire {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        let n = (me.data.len() - me.pos).min(buf.remaining());
        buf.put_slice(&me.data[me.pos..me.pos + n]);
        me.pos += n;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Wire {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.get_mut().out.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn handshake_rejects_bad_inputs() {
    // ver != 5
    let mut w = Wire::new(vec![0x04, 0x01, 0x00]);
    let e = handshake(&mut w).await.err();
    assert!(matches!(e, Some(RelayError::NotSocks5(4))), "{e:?}");
    // 客户端只提供 0x02：回 05 FF 并报 NoNoAuth
    let mut w = Wire::new(vec![0x05, 0x01, 0x02]);
    let e = handshake(&mut w).await.err();
    assert!(matches!(e, Some(RelayError::NoNoAuth)), "{e:?}");
    assert_eq!(w.written(), &[0x05, 0xFF]);
    // 非 CONNECT 命令：回 05 07 00 01 00000000 0000
    let mut greet = vec![0x05, 0x01, 0x00];
    greet.extend_from_slice(&[0x05, 0x02, 0x00]);
    append_addr(&mut greet, "example.com", 443);
    let mut w = Wire::new(greet);
    let e = handshake(&mut w).await.err();
    assert!(
        matches!(e, Some(RelayError::UnsupportedCommand(0x02))),
        "{e:?}"
    );
    assert_eq!(
        w.written(),
        &[0x05, 0x00, 0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0],
        "应答应为 greeting OK + rep=0x07"
    );
    // 请求版本错
    let mut w = Wire::new(vec![
        0x05, 0x01, 0x00, 0x06, 0x01, 0x00, 0x01, 1, 1, 1, 1, 0, 80,
    ]);
    let e = handshake(&mut w).await.err();
    assert!(matches!(e, Some(RelayError::RequestVersion(6))), "{e:?}");
    // 未知 ATYP
    let mut w = Wire::new(vec![0x05, 0x01, 0x00, 0x05, 0x01, 0x00, 0x07, 0, 0]);
    let e = handshake(&mut w).await.err();
    assert!(matches!(e, Some(RelayError::UnknownAtyp(7))), "{e:?}");
    // 截断
    let mut w = Wire::new(vec![0x05, 0x01, 0x00, 0x05, 0x01, 0x00, 0x01, 1, 2]);
    let e = handshake(&mut w).await.err();
    assert!(matches!(e, Some(RelayError::Io(_))), "{e:?}");
}

#[tokio::test]
async fn read_addr_forms() {
    let v1 = vec![10, 0, 0, 5];
    assert_eq!(
        read_addr(&mut Cursor::new(v1), 0x01).await.expect("v4"),
        "10.0.0.5"
    );
    let v6: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    assert_eq!(
        read_addr(&mut Cursor::new(v6.to_vec()), 0x04)
            .await
            .expect("v6"),
        "::1"
    );
    // 全零 IPv6
    assert_eq!(
        read_addr(&mut Cursor::new(vec![0u8; 16]), 0x04)
            .await
            .expect("v6"),
        "::"
    );
    // 域名
    let mut dom = vec![3];
    dom.extend_from_slice(b"abc");
    assert_eq!(
        read_addr(&mut Cursor::new(dom), 0x03).await.expect("dom"),
        "abc"
    );
    // 空域名
    assert_eq!(
        read_addr(&mut Cursor::new(vec![0]), 0x03)
            .await
            .expect("empty"),
        ""
    );
    // 非 UTF-8 字节：lossy 保留
    let bad = vec![2, 0xff, 0xfe];
    let got = read_addr(&mut Cursor::new(bad), 0x03).await.expect("lossy");
    assert!(got.contains('\u{FFFD}'));
    assert!(matches!(
        read_addr(&mut Cursor::new(vec![]), 0x09).await.err(),
        Some(RelayError::UnknownAtyp(9))
    ));
}

#[tokio::test]
async fn write_reply_bytes_and_errors() {
    let mut out = Vec::new();
    write_reply(&mut out, 0x00).await.expect("reply");
    assert_eq!(out, [0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
    out.clear();
    write_reply(&mut out, 0x05).await.expect("reply");
    assert_eq!(out[1], 0x05);
}

/// 一条"脚本化"的上游：依次读入 greet/请求字节，按预置脚本回包，记录客户端发出的字节。
struct Scripted {
    reply: Vec<u8>,
    pos: usize,
    sent: Vec<u8>,
}

impl Scripted {
    fn new(reply: Vec<u8>) -> Self {
        Self {
            reply,
            pos: 0,
            sent: Vec::new(),
        }
    }
}

impl AsyncRead for Scripted {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        // 先把已写出的请求回显进位（用于读 req 长度不固定处），不够就 EOF
        if me.pos >= me.reply.len() {
            return Poll::Ready(Ok(()));
        }
        let n = (me.reply.len() - me.pos).min(buf.remaining());
        buf.put_slice(&me.reply[me.pos..me.pos + n]);
        me.pos += n;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Scripted {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.get_mut().sent.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn socks5_connect_no_auth_success_wire_shape() {
    // 回包：05 00（选无认证）→ 05 00 00 01 0.0.0.0 0（CONNECT 成功，BND 0.0.0.0:0）
    let reply = vec![0x05, 0x00, 0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0];
    let mut s = Scripted::new(reply);
    let u = mk_up("socks5", "relay.example", 1080);
    let dest = mk_up("", "target.example", 443);
    socks5_connect(&mut s, &u, &dest).await.expect("connect");
    // 未配用户名：只提 0x00，不提 0x02
    assert_eq!(&s.sent[..3], &[0x05, 0x01, 0x00]);
    let req = &s.sent[3..];
    assert_eq!(&req[..3], &[0x05, 0x01, 0x00]);
    assert_eq!(req[3], 0x03);
    assert_eq!(&req[5..5 + 14], b"target.example");
    assert_eq!(&req[5 + 14..], &[0x01, 0xBB]);
}

#[tokio::test]
async fn socks5_connect_with_rfc1929_auth() {
    let reply = vec![
        0x05, 0x02, 0x01, 0x00, 0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0,
    ];
    let mut s = Scripted::new(reply);
    let u = Upstream {
        protocol: "socks5".into(),
        host: "h".into(),
        port: 1080,
        username: "ru".into(),
        password: "rp".into(),
    };
    let dest = mk_up("", "1.2.3.4", 80);
    socks5_connect(&mut s, &u, &dest).await.expect("connect");
    // greet: 05 02 00 02
    assert_eq!(&s.sent[..4], &[0x05, 0x02, 0x00, 0x02]);
    // auth: 01 02 'ru' 02 'rp'（7 字节，位于 greet 之后）
    assert_eq!(&s.sent[4..11], &[0x01, 0x02, b'r', b'u', 0x02, b'r', b'p']);
    // 请求：IP 形式 + 端口 80
    assert_eq!(
        &s.sent[11..],
        &[0x05, 0x01, 0x00, 0x01, 1, 2, 3, 4, 0x00, 0x50]
    );
}

#[tokio::test]
async fn socks5_connect_auth_failure_and_selection_errors() {
    let dest = mk_up("", "1.2.3.4", 80);
    let up_auth = Upstream {
        protocol: "socks5".into(),
        host: "h".into(),
        port: 1080,
        username: "u".into(),
        password: "p".into(),
    };
    // 认证被拒 status=1
    let mut s = Scripted::new(vec![0x05, 0x02, 0x01, 0x01]);
    let e = socks5_connect(&mut s, &up_auth, &dest).await.err();
    assert!(
        matches!(e, Some(RelayError::UpstreamAuthFailed(1))),
        "{e:?}"
    );
    // 上游不是 socks5
    let mut s = Scripted::new(vec![0x04, 0x00]);
    let e = socks5_connect(&mut s, &up_auth, &dest).await.err();
    assert!(matches!(e, Some(RelayError::UpstreamNotSocks5(4))), "{e:?}");
    // 上游选 0x02 但没配用户名
    let up_anon = mk_up("socks5", "h", 1080);
    let mut s = Scripted::new(vec![0x05, 0x02]);
    let e = socks5_connect(&mut s, &up_anon, &dest).await.err();
    assert!(matches!(e, Some(RelayError::UpstreamAuthRequired)), "{e:?}");
    // 上游选 0xFF
    let mut s = Scripted::new(vec![0x05, 0xFF]);
    let e = socks5_connect(&mut s, &up_anon, &dest).await.err();
    assert!(
        matches!(e, Some(RelayError::UpstreamNoAcceptableAuth)),
        "{e:?}"
    );
    // 上游选未知方式
    let mut s = Scripted::new(vec![0x05, 0x03]);
    let e = socks5_connect(&mut s, &up_anon, &dest).await.err();
    assert!(
        matches!(e, Some(RelayError::UpstreamAuthMethod(3))),
        "{e:?}"
    );
    // 凭据超长
    let up_long = Upstream {
        username: "u".repeat(256),
        ..up_auth.clone()
    };
    let mut s = Scripted::new(vec![0x05, 0x02]);
    let e = socks5_connect(&mut s, &up_long, &dest).await.err();
    assert!(matches!(e, Some(RelayError::CredentialsTooLong)), "{e:?}");
    // CONNECT 应答版本错
    let mut s = Scripted::new(vec![0x05, 0x00, 0x04, 0x00, 0x00, 0x01]);
    let e = socks5_connect(&mut s, &up_anon, &dest).await.err();
    assert!(
        matches!(e, Some(RelayError::ConnectReplyVersion(4))),
        "{e:?}"
    );
    // CONNECT 被拒 rep=5
    let mut s = Scripted::new(vec![0x05, 0x00, 0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
    let e = socks5_connect(&mut s, &up_anon, &dest).await.err();
    assert!(
        matches!(e, Some(RelayError::UpstreamConnectFailed(5))),
        "{e:?}"
    );
    // CONNECT 成功后 BND.ADDR 是域名形态（0x03）也要读完
    let mut ok_reply = vec![0x05, 0x00, 0x05, 0x00, 0x00, 0x03, 3];
    ok_reply.extend_from_slice(b"abc");
    ok_reply.extend_from_slice(&[0x1F, 0x90]);
    let mut s = Scripted::new(ok_reply);
    socks5_connect(&mut s, &up_anon, &dest)
        .await
        .expect("domain bnd");
    // BND 残缺 → EOF 错误
    let mut s = Scripted::new(vec![0x05, 0x00, 0x05, 0x00, 0x00, 0x01, 1, 2]);
    assert!(matches!(
        socks5_connect(&mut s, &up_anon, &dest).await.err(),
        Some(RelayError::Io(_))
    ));
}

#[test]
fn error_messages_match_go() {
    let cases: Vec<(RelayError, String)> = vec![
        (
            RelayError::RelayUnconfigured {
                host: String::new(),
                port: 0,
            },
            "relay 上游未配置（host=\"\" port=0）".into(),
        ),
        (
            RelayError::TargetIncomplete {
                host: String::new(),
                port: 0,
            },
            "target 上游不完整（host=\"\" port=0）".into(),
        ),
        (
            RelayError::UnsupportedProtocol("ftp".into()),
            "不支持的上游协议 \"ftp\"".into(),
        ),
        (RelayError::NotSocks5(4), "不是 SOCKS5 请求（ver=4）".into()),
        (RelayError::NoNoAuth, "客户端未提供无认证方式".into()),
        (
            RelayError::RequestVersion(6),
            "请求版本错误（ver=6）".into(),
        ),
        (
            RelayError::UnsupportedCommand(2),
            "不支持的命令 0x02".into(),
        ),
        (RelayError::UnknownAtyp(9), "未知 ATYP 0x09".into()),
        (
            RelayError::UpstreamNotSocks5(4),
            "上游不是 SOCKS5（ver=4）".into(),
        ),
        (
            RelayError::UpstreamAuthRequired,
            "上游要求认证但没配用户名".into(),
        ),
        (
            RelayError::CredentialsTooLong,
            "上游用户名/密码超长（SOCKS5 长度字段只有 1 字节）".into(),
        ),
        (
            RelayError::UpstreamAuthFailed(1),
            "上游认证失败（status=1）".into(),
        ),
        (
            RelayError::UpstreamNoAcceptableAuth,
            "上游拒绝所有认证方式".into(),
        ),
        (
            RelayError::UpstreamAuthMethod(3),
            "上游选择了不支持的认证方式 0x03".into(),
        ),
        (
            RelayError::ConnectReplyVersion(4),
            "CONNECT 应答版本错误（ver=4）".into(),
        ),
        (
            RelayError::UpstreamConnectFailed(5),
            "上游 CONNECT 失败（rep=0x05）".into(),
        ),
        (
            RelayError::HttpStatusLine("x".into()),
            "上游 HTTP 应答格式异常: \"x\"".into(),
        ),
        (
            RelayError::HttpConnectFailed("HTTP/1.1 407".into()),
            "上游 HTTP CONNECT 失败: HTTP/1.1 407".into(),
        ),
        (RelayError::Io(timeout_err()), "deadline exceeded".into()),
    ];
    for (e, want) in cases {
        assert_eq!(e.to_string(), want);
    }
    assert!(timeout_err().to_string().contains("deadline exceeded"));
}

#[test]
fn split_fields_and_trim_crlf() {
    assert_eq!(
        split_fields("HTTP/1.1 200 Connection established\r\n"),
        vec!["HTTP/1.1", "200", "Connection", "established\r\n"]
    );
    assert_eq!(split_fields("  a\t b  "), vec!["a", "b"]);
    assert!(split_fields("").is_empty());
    assert!(split_fields(" \t ").is_empty());
    assert_eq!(trim_crlf("HTTP/1.1 407 X\r\n"), "HTTP/1.1 407 X");
    assert_eq!(trim_crlf("\r\n\r\n"), "");
    assert_eq!(trim_crlf("abc"), "abc");
}

#[tokio::test]
async fn start_validates_inputs() {
    let e = start(Options::default()).await.err();
    assert!(
        matches!(e, Some(RelayError::RelayUnconfigured { .. })),
        "{e:?}"
    );
    let e = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: Some(Upstream {
            protocol: "http".into(),
            ..Upstream::default()
        }),
        listen: String::new(),
    })
    .await
    .err();
    assert!(
        matches!(e, Some(RelayError::TargetIncomplete { .. })),
        "{e:?}"
    );
    // 监听地址非法
    let e = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: None,
        listen: "256.0.0.1:0".into(),
    })
    .await
    .err();
    assert!(matches!(e, Some(RelayError::Listen { .. })), "{e:?}");
}

#[tokio::test]
async fn start_listen_shape_url_and_idempotent_close() {
    let srv = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("start");
    assert!(srv.addr().starts_with("127.0.0.1:"));
    assert_eq!(srv.url(), format!("socks5://{}", srv.addr()));
    srv.close().await.expect("close");
    srv.close().await.expect("close idempotent");
    // listener 已关：再连必须失败
    assert!(tokio::net::TcpStream::connect(srv.addr()).await.is_err());
}

#[tokio::test]
async fn serve_rejects_garbage_client_without_upstream() {
    let srv = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("start");
    use tokio::io::AsyncReadExt;
    let mut c = TcpStream::connect(srv.addr()).await.expect("connect");
    c.write_all(b"GET / HTTP/1.1\r\n\r\n").await.expect("write");
    let mut buf = [0u8; 4];
    // 非 SOCKS5 首字节：handler 直接关连接（读回 0 字节或错误）
    let n = c.read(&mut buf).await.unwrap_or(0);
    assert_eq!(n, 0, "非 SOCKS5 客户端不应拿到任何应答字节");
    srv.close().await.expect("close");
}

#[tokio::test]
async fn serve_replies_0x05_when_upstream_unreachable() {
    // relay 指向一个已释放的端口：握手成功但拨号失败 → 回 rep=0x05
    let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let dead_port = ln.local_addr().expect("addr").port();
    drop(ln);
    let srv = start(Options {
        relay: mk_up("socks5", "127.0.0.1", i64::from(dead_port)),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("start");
    let mut c = TcpStream::connect(srv.addr()).await.expect("connect");
    c.write_all(&[0x05, 0x01, 0x00]).await.expect("greet");
    let mut sel = [0u8; 2];
    c.read_exact(&mut sel).await.expect("sel");
    assert_eq!(sel, [0x05, 0x00]);
    let mut req = vec![0x05, 0x01, 0x00];
    append_addr(&mut req, "example.com", 443);
    c.write_all(&req).await.expect("req");
    let mut head = [0u8; 4];
    c.read_exact(&mut head).await.expect("reply");
    assert_eq!(head[1], 0x05, "上游不可达应回 0x05");
    srv.close().await.expect("close");
}

#[tokio::test]
async fn start_binds_explicit_loopback_port() {
    let probe = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = probe.local_addr().expect("addr").port();
    drop(probe);
    let listen = format!("127.0.0.1:{port}");
    let srv = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: Some(mk_up("http", "2.2.2.2", 8080)),
        listen: listen.clone(),
    })
    .await
    .expect("start");
    assert_eq!(srv.addr(), listen);
    // 同地址已被占用 → Listen 错误
    let e = start(Options {
        relay: mk_up("socks5", "127.0.0.1", 1),
        target: None,
        listen: listen.clone(),
    })
    .await
    .err();
    assert!(matches!(e, Some(RelayError::Listen { .. })), "{e:?}");
    srv.close().await.expect("close");
}
