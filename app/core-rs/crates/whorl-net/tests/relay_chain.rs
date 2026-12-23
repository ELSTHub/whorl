//! `internal/relay/relay_test.go`（549 行）的直译：本地 SOCKS 服务 / HTTP CONNECT 代理 / echo
//! 目的地，端到端验证一跳与两跳转发。
//!
//! 不引第三方代理库：这三段握手（SOCKS5 服务端 / SOCKS5 客户端 / HTTP CONNECT）就是要被验证的
//! 东西本身。用现成库测的话，测的是库，而不是"我们的转发器有没有把字节真的搬过去"。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use whorl_net::relay::{Options, Upstream, start};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

fn up(proto: &str, host: &str, port: u16) -> Upstream {
    Upstream {
        protocol: proto.into(),
        host: host.into(),
        port: i64::from(port),
        username: String::new(),
        password: String::new(),
    }
}

/// 按 ATYP 写目标地址（客户端请求用；与 relay 内部同形）。
fn append_addr(buf: &mut Vec<u8>, host: &str, port: u16) {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                buf.push(0x01);
                buf.extend_from_slice(&v4.octets());
            }
            std::net::IpAddr::V6(v6) => {
                buf.push(0x04);
                buf.extend_from_slice(&v6.octets());
            }
        }
    } else {
        buf.push(0x03);
        buf.push(host.len() as u8);
        buf.extend_from_slice(host.as_bytes());
    }
    buf.extend_from_slice(&port.to_be_bytes());
}

async fn read_addr<R: AsyncReadExt + Unpin>(c: &mut R, atyp: u8) -> std::io::Result<String> {
    match atyp {
        0x01 => {
            let mut b = [0u8; 4];
            c.read_exact(&mut b).await?;
            Ok(std::net::Ipv4Addr::from(b).to_string())
        }
        0x04 => {
            let mut b = [0u8; 16];
            c.read_exact(&mut b).await?;
            Ok(std::net::Ipv6Addr::from(b).to_string())
        }
        0x03 => {
            let mut l = [0u8; 1];
            c.read_exact(&mut l).await?;
            let mut b = vec![0u8; l[0] as usize];
            c.read_exact(&mut b).await?;
            Ok(String::from_utf8_lossy(&b).into_owned())
        }
        other => Err(std::io::Error::other(format!("unknown atyp {other:#x}"))),
    }
}

/// 双向搬运，任一侧 EOF 后对两侧做 shutdown（等价 Go 测试里的 `pipe`）。
async fn pipe(mut a: TcpStream, mut b: TcpStream) {
    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
}

// ---- 测试用的最小 mock 上游 ----

struct MockSocks5 {
    port: u16,
    require_auth: bool,
    user: String,
    pass: String,
    got_user: Mutex<String>,
    got_pass: Mutex<String>,
    accepted: AtomicUsize,
}

impl MockSocks5 {
    async fn start(require_auth: bool, user: &str, pass: &str) -> Arc<Self> {
        let ln = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock socks5 listen");
        let port = ln.local_addr().expect("addr").port();
        let m = Arc::new(Self {
            port,
            require_auth,
            user: user.into(),
            pass: pass.into(),
            got_user: Mutex::new(String::new()),
            got_pass: Mutex::new(String::new()),
            accepted: AtomicUsize::new(0),
        });
        // 自引用：任务持有一份 Arc 副本；listener 由 accept 任务持有，测试结束 runtime 丢弃任务即释放。
        let me = Arc::clone(&m);
        let handle = tokio::spawn(async move {
            while let Ok((c, _)) = ln.accept().await {
                me.accepted.fetch_add(1, Ordering::SeqCst);
                let me = Arc::clone(&me);
                tokio::spawn(async move { me.handle(c).await });
            }
        });
        drop(handle);
        m
    }

    async fn handle(self: Arc<Self>, c: TcpStream) {
        let (mut rd, mut wr) = c.into_split();
        let mut head = [0u8; 2];
        if rd.read_exact(&mut head).await.is_err() {
            return;
        }
        let mut methods = vec![0u8; head[1] as usize];
        if rd.read_exact(&mut methods).await.is_err() {
            return;
        }
        if self.require_auth {
            if !methods.contains(&0x02) {
                let _ = wr.write_all(&[0x05, 0xFF]).await;
                return;
            }
            let _ = wr.write_all(&[0x05, 0x02]).await;
            let mut ar = [0u8; 2];
            if rd.read_exact(&mut ar).await.is_err() {
                return;
            }
            let mut ul = vec![0u8; ar[1] as usize];
            if rd.read_exact(&mut ul).await.is_err() {
                return;
            }
            let mut pl = [0u8; 1];
            if rd.read_exact(&mut pl).await.is_err() {
                return;
            }
            let mut pw = vec![0u8; pl[0] as usize];
            if rd.read_exact(&mut pw).await.is_err() {
                return;
            }
            let (u, p) = (
                String::from_utf8_lossy(&ul).into_owned(),
                String::from_utf8_lossy(&pw).into_owned(),
            );
            *self.got_user.lock().await = u.clone();
            *self.got_pass.lock().await = p.clone();
            if u != self.user || p != self.pass {
                let _ = wr.write_all(&[0x01, 0x01]).await;
                return;
            }
            let _ = wr.write_all(&[0x01, 0x00]).await;
        } else {
            let _ = wr.write_all(&[0x05, 0x00]).await;
        }

        let mut req = [0u8; 4];
        if rd.read_exact(&mut req).await.is_err() {
            return;
        }
        let Ok(host) = read_addr(&mut rd, req[3]).await else {
            return;
        };
        let mut pb = [0u8; 2];
        if rd.read_exact(&mut pb).await.is_err() {
            return;
        }
        let port = u16::from_be_bytes(pb);
        let target = format_host(&host, port);
        let up =
            match tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&target)).await {
                Ok(Ok(s)) => s,
                _ => {
                    let _ = wr.write_all(&[0x05, 0x05, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                    return;
                }
            };
        if wr
            .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await
            .is_err()
        {
            return;
        }
        // 把 split 的两半重组回 TcpStream 以便 copy_bidirectional
        let down = match rd.reunite(wr) {
            Ok(s) => s,
            Err(_) => return,
        };
        pipe(up, down).await;
    }
}

fn format_host(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

struct MockHttpProxy {
    port: u16,
    require_auth: bool,
    user: String,
    pass: String,
    got_hdr: Mutex<String>,
}

impl MockHttpProxy {
    async fn start(require_auth: bool, user: &str, pass: &str) -> Arc<Self> {
        let ln = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock http proxy listen");
        let port = ln.local_addr().expect("addr").port();
        let m = Arc::new(Self {
            port,
            require_auth,
            user: user.into(),
            pass: pass.into(),
            got_hdr: Mutex::new(String::new()),
        });
        let me = Arc::clone(&m);
        let handle = tokio::spawn(async move {
            while let Ok((c, _)) = ln.accept().await {
                let me = Arc::clone(&me);
                tokio::spawn(async move { me.handle(c).await });
            }
        });
        drop(handle);
        m
    }

    async fn handle(self: Arc<Self>, c: TcpStream) {
        let mut br = BufReader::new(c);
        let mut line = String::new();
        if br.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 || fields[0] != "CONNECT" {
            let _ = br
                .write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n")
                .await;
            return;
        }
        let target = fields[1].to_string();
        let mut auth = String::new();
        loop {
            let mut h = String::new();
            let Ok(n) = br.read_line(&mut h).await else {
                return;
            };
            if n == 0 {
                return;
            }
            if h == "\r\n" || h == "\n" {
                break;
            }
            let low = h.to_ascii_lowercase();
            if low.starts_with("proxy-authorization:") {
                let idx = h.find(':').unwrap_or(0);
                auth = h[idx + 1..].trim().to_string();
            }
        }
        *self.got_hdr.lock().await = auth.clone();
        if self.require_auth {
            let want = format!(
                "Basic {}",
                B64.encode(format!("{}:{}", self.user, self.pass))
            );
            if auth != want {
                let _ = br
                    .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                    .await;
                return;
            }
        }
        let up =
            match tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&target)).await {
                Ok(Ok(s)) => s,
                _ => {
                    let _ = br.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                    return;
                }
            };
        if br
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .is_err()
        {
            return;
        }
        // 用 br 而不是原始 c 读：CONNECT 之后紧跟的隧道字节可能已经在 br 缓冲区里。
        // 先把已缓冲的残余字节转给上游，再做双向拷贝。
        let leftover = br.buffer().to_vec();
        let mut down = br.into_inner();
        let mut up = up;
        if !leftover.is_empty() {
            let _ = up.write_all(&leftover).await;
        }
        let _ = tokio::io::copy_bidirectional(&mut down, &mut up).await;
    }
}

async fn start_echo() -> (u16, tokio::task::JoinHandle<()>) {
    let ln = TcpListener::bind("127.0.0.1:0").await.expect("echo listen");
    let port = ln.local_addr().expect("addr").port();
    let task = tokio::spawn(async move {
        while let Ok((mut c, _)) = ln.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    match c.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            if c.write_all(&buf[..n]).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            });
        }
    });
    (port, task)
}

/// 在测试里充当 Chromium：连本地入口，按给定 host/port 发 CONNECT；返回 (流, rep)。
async fn socks5_dial_as(proxy_addr: &str, host: &str, port: u16) -> (TcpStream, u8) {
    let mut c = TcpStream::connect(proxy_addr)
        .await
        .expect("连本地入口失败");
    c.write_all(&[0x05, 0x01, 0x00]).await.expect("greeting");
    let mut sel = [0u8; 2];
    c.read_exact(&mut sel).await.expect("读 greeting 应答");
    assert_eq!(sel[1], 0x00, "本地入口应选无认证，实际 {:#04x}", sel[1]);
    let mut req = vec![0x05, 0x01, 0x00];
    append_addr(&mut req, host, port);
    c.write_all(&req).await.expect("CONNECT");
    let mut head = [0u8; 4];
    c.read_exact(&mut head).await.expect("读 CONNECT 应答");
    if head[1] != 0x00 {
        return (c, head[1]);
    }
    let _ = read_addr(&mut c, head[3]).await.expect("读 BND.ADDR");
    let mut pb = [0u8; 2];
    c.read_exact(&mut pb).await.expect("读 BND.PORT");
    (c, 0x00)
}

/// 走一条已建立的隧道做一次往返，验证字节真的过去了。
async fn echo_through(c: &mut TcpStream, payload: &str) {
    c.write_all(payload.as_bytes()).await.expect("写入隧道失败");
    let mut got = vec![0u8; payload.len()];
    tokio::time::timeout(IO_TIMEOUT, c.read_exact(&mut got))
        .await
        .expect("从隧道读回超时")
        .expect("从隧道读回失败");
    assert_eq!(String::from_utf8_lossy(&got), payload, "回显不一致");
}

/// TestRelayThroughSocks5AndHTTPTarget 主链路：客户端 → 本地 socks5 入口 → relay(socks5) → target(HTTP CONNECT) → echo。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_through_socks5_and_http_target() {
    let socks = MockSocks5::start(false, "", "").await;
    let http_proxy = MockHttpProxy::start(true, "tuser", "tpass").await;
    let (echo_port, echo_task) = start_echo().await;

    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: Some(Upstream {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(http_proxy.port),
            username: "tuser".into(),
            password: "tpass".into(),
        }),
        listen: String::new(),
    })
    .await
    .expect("Start");
    assert!(
        srv.url().starts_with("socks5://127.0.0.1:"),
        "本地入口 URL 形状不对: {:?}",
        srv.url()
    );
    assert_eq!(srv.url(), format!("socks5://{}", srv.addr()));

    let (mut c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", echo_port).await;
    assert_eq!(rep, 0x00, "CONNECT 应成功");
    echo_through(&mut c, "hello-through-relay-chain").await;
    // 两层都真的被用到了：target 收到了 Basic 认证头。
    let hdr = http_proxy.got_hdr.lock().await.clone();
    assert!(
        hdr.starts_with("Basic "),
        "target 应收到 Basic 认证头，实际 {hdr:?}"
    );
    assert_eq!(hdr, format!("Basic {}", B64.encode("tuser:tpass")));
    drop(c);
    srv.close().await.expect("close");
    echo_task.abort();
}

/// TestRelayUpstreamSocks5Auth 验证 relay 自身的用户名密码真的发出去了。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_upstream_socks5_auth() {
    let socks = MockSocks5::start(true, "ru", "rp").await;
    let (echo_port, echo_task) = start_echo().await;
    let srv = start(Options {
        relay: Upstream {
            protocol: "socks5".into(),
            host: "127.0.0.1".into(),
            port: i64::from(socks.port),
            username: "ru".into(),
            password: "rp".into(),
        },
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (mut c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", echo_port).await;
    assert_eq!(rep, 0x00, "CONNECT 应成功");
    echo_through(&mut c, "auth-ok").await;
    assert_eq!(*socks.got_user.lock().await, "ru");
    assert_eq!(*socks.got_pass.lock().await, "rp");
    drop(c);
    srv.close().await.expect("close");
    echo_task.abort();
}

/// 上游认证失败 → 本地入口回 rep=0x05。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_upstream_socks5_auth_failure_yields_rep_05() {
    let socks = MockSocks5::start(true, "ru", "rp").await;
    let srv = start(Options {
        relay: Upstream {
            protocol: "socks5".into(),
            host: "127.0.0.1".into(),
            port: i64::from(socks.port),
            username: "ru".into(),
            password: "WRONG".into(),
        },
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (_c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", 9).await;
    assert_eq!(rep, 0x05, "上游握手失败应回 0x05");
    assert_eq!(*socks.got_pass.lock().await, "WRONG");
    srv.close().await.expect("close");
}

/// TestRelayHTTPUpstream 验证 relay 自己可以是 HTTP 代理（协议分支）；协议为空按 socks5。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_http_upstream() {
    let http_proxy = MockHttpProxy::start(true, "u", "p").await;
    let (echo_port, echo_task) = start_echo().await;
    let srv = start(Options {
        relay: Upstream {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(http_proxy.port),
            username: "u".into(),
            password: "p".into(),
        },
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (mut c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", echo_port).await;
    assert_eq!(rep, 0x00, "CONNECT 应成功");
    echo_through(&mut c, "http-upstream").await;
    assert_eq!(
        *http_proxy.got_hdr.lock().await,
        format!("Basic {}", B64.encode("u:p"))
    );
    drop(c);
    srv.close().await.expect("close");
    echo_task.abort();
}

/// 空协议 → socks5 分支（relay 目录里的历史数据可能是空串）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_empty_protocol_defaults_to_socks5() {
    let socks = MockSocks5::start(false, "", "").await;
    let (echo_port, echo_task) = start_echo().await;
    let srv = start(Options {
        relay: up("", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (mut c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", echo_port).await;
    assert_eq!(rep, 0x00);
    echo_through(&mut c, "empty-proto").await;
    drop(c);
    srv.close().await.expect("close");
    echo_task.abort();
}

/// 不支持的上游协议 → relay 握手失败 → rep 0x05。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_unsupported_protocol_yields_rep_05() {
    let socks = MockSocks5::start(false, "", "").await;
    let srv = start(Options {
        relay: up("ftp", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (_c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", 80).await;
    assert_eq!(rep, 0x05);
    srv.close().await.expect("close");
}

/// TestRelayRejectsNonConnectCommand 验证 BIND/UDP 一律回 0x07，而不是假装支持。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_rejects_non_connect_command() {
    let socks = MockSocks5::start(false, "", "").await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    for cmd in [0x02u8, 0x03, 0x00] {
        let mut c = TcpStream::connect(srv.addr()).await.expect("dial");
        c.write_all(&[0x05, 0x01, 0x00]).await.expect("greet");
        let mut sel = [0u8; 2];
        c.read_exact(&mut sel).await.expect("sel");
        assert_eq!(sel, [0x05, 0x00]);
        let mut req = vec![0x05, cmd, 0x00];
        append_addr(&mut req, "example.com", 443);
        c.write_all(&req).await.expect("req");
        let mut head = [0u8; 4];
        tokio::time::timeout(Duration::from_secs(3), c.read_exact(&mut head))
            .await
            .expect("读应答超时")
            .expect("读应答");
        assert_eq!(
            head[1], 0x07,
            "非 CONNECT 命令（{cmd:#04x}）应回 0x07，实际 {:#04x}",
            head[1]
        );
        assert_eq!(
            head,
            [0x05, 0x07, 0x00, 0x01],
            "应答头应为 ver=5 rep=7 rsv=0 atyp=1"
        );
        let mut rest = [0u8; 6];
        c.read_exact(&mut rest).await.expect("读剩余应答");
        assert_eq!(rest, [0, 0, 0, 0, 0, 0], "BND 应固定 0.0.0.0:0");
    }
    // socks 上游一次都不该被拨
    assert_eq!(socks.accepted.load(Ordering::SeqCst), 0);
    srv.close().await.expect("close");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_rejects_auth_only_client_with_05ff() {
    let socks = MockSocks5::start(false, "", "").await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let mut c = TcpStream::connect(srv.addr()).await.expect("dial");
    c.write_all(&[0x05, 0x01, 0x02]).await.expect("greet");
    let mut sel = [0u8; 2];
    c.read_exact(&mut sel).await.expect("sel");
    assert_eq!(sel, [0x05, 0xFF], "本地入口不支持认证，应回 05 FF");
    // 之后连接被服务端关闭
    let mut b = [0u8; 1];
    let n = c.read(&mut b).await.unwrap_or(0);
    assert_eq!(n, 0, "拒绝后应断开");
    srv.close().await.expect("close");
}

/// TestRelayCloseStopsInflight 验证 Close 会关 listener 并让在途连接结束（不泄漏任务）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_close_stops_inflight() {
    let socks = MockSocks5::start(false, "", "").await;
    let (echo_port, echo_task) = start_echo().await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let addr = srv.addr().to_string();

    let (mut c, rep) = socks5_dial_as(&addr, "127.0.0.1", echo_port).await;
    assert_eq!(rep, 0x00, "CONNECT 应成功");
    echo_through(&mut c, "before-close").await;

    // Close 必须在 5s 内返回（在途连接上的 copy_bidirectional 要被中断）
    tokio::time::timeout(Duration::from_secs(5), srv.close())
        .await
        .expect("Close 超时：在途连接没被关")
        .expect("Close 返回错误");

    // 在途连接应已断：读会拿到 EOF/错误，而不是继续挂着。
    let mut b = [0u8; 1];
    let r = tokio::time::timeout(Duration::from_secs(3), c.read(&mut b))
        .await
        .expect("Close 之后在途连接仍挂着，未真正断开");
    assert!(
        matches!(r, Err(_) | Ok(0)),
        "Close 之后在途连接仍可读，未真正断开: {r:?}"
    );
    drop(c);

    // listener 也关了：新连接必须失败。
    assert!(
        TcpStream::connect(&addr).await.is_err(),
        "Close 之后仍能连上 listener"
    );

    // 幂等：再关一次不 panic、不阻塞。
    tokio::time::timeout(Duration::from_secs(2), srv.close())
        .await
        .expect("重复 Close 阻塞")
        .expect("重复 Close 应无害");
    echo_task.abort();
}

/// Close 也要能打断"连上但一句话不说"的握手挂起连接。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_close_stops_idle_handshake() {
    let socks = MockSocks5::start(false, "", "").await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let mut idle = TcpStream::connect(srv.addr()).await.expect("dial idle");
    // 只发半个 greeting
    idle.write_all(&[0x05]).await.expect("partial");
    tokio::time::timeout(Duration::from_secs(3), srv.close())
        .await
        .expect("Close 不应被空闲握手连接拖住")
        .expect("close");
    let mut b = [0u8; 1];
    let r = tokio::time::timeout(Duration::from_secs(2), idle.read(&mut b))
        .await
        .expect("空闲连接应随 Close 断开");
    assert!(r.is_err() || r.expect("read") == 0);
}

/// TestStartRejectsEmptyRelay 验证没配 relay 时明确报错（netroute 靠这个回落到 bound-proxy）。
#[tokio::test]
async fn start_rejects_empty_relay() {
    let e = start(Options::default())
        .await
        .err()
        .expect("relay 为空时 Start 应报错");
    assert_eq!(e.to_string(), "relay 上游未配置（host=\"\" port=0）");
    let e = start(Options {
        relay: up("socks5", "127.0.0.1", 1),
        target: Some(Upstream {
            protocol: "http".into(),
            ..Upstream::default()
        }),
        listen: String::new(),
    })
    .await
    .err()
    .expect("target 不完整时 Start 应报错");
    assert_eq!(e.to_string(), "target 上游不完整（host=\"\" port=0）");
}

/// TestRelayConcurrentTunnels 验证每连接一个任务、互不串线（并发可用）。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_concurrent_tunnels() {
    let socks = MockSocks5::start(false, "", "").await;
    let (echo_port, echo_task) = start_echo().await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    const N: usize = 8;
    let mut tasks = Vec::new();
    for i in 0..N {
        let addr = srv.addr().to_string();
        tasks.push(tokio::spawn(async move {
            let payload = format!("tunnel-{i}");
            let (mut c, rep) = socks5_dial_as(&addr, "127.0.0.1", echo_port).await;
            if rep != 0x00 {
                return Err("connect rep != 0".to_string());
            }
            c.write_all(payload.as_bytes())
                .await
                .map_err(|e| format!("write: {e}"))?;
            let mut got = vec![0u8; payload.len()];
            tokio::time::timeout(IO_TIMEOUT, c.read_exact(&mut got))
                .await
                .map_err(|_| "read timeout".to_string())?
                .map_err(|e| format!("read: {e}"))?;
            if String::from_utf8_lossy(&got) != payload {
                return Err(format!(
                    "mismatch: {} != {payload}",
                    String::from_utf8_lossy(&got)
                ));
            }
            Ok(())
        }));
    }
    for t in tasks {
        t.await
            .expect("join")
            .unwrap_or_else(|e| panic!("并发隧道失败: {e}"));
    }
    assert!(
        socks.accepted.load(Ordering::SeqCst) >= N,
        "relay 应向上游发起 {N} 条连接，实际 {}",
        socks.accepted.load(Ordering::SeqCst)
    );
    srv.close().await.expect("close");
    echo_task.abort();
}

/// 目的地拒绝连接 → mock socks5 回 0x05 → 本地入口对客户端回 0x05。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_dead_destination_yields_rep_05() {
    let socks = MockSocks5::start(false, "", "").await;
    let dead = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let dead_port = dead.local_addr().expect("addr").port();
    drop(dead);
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    let (_c, rep) = socks5_dial_as(srv.addr(), "127.0.0.1", dead_port).await;
    assert_eq!(rep, 0x05, "目的地拒绝连接应回 0x05");
    srv.close().await.expect("close");
}

/// 域名型目标（ATYP=0x03）原样透传给上游，由上游解析。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_passes_domain_target_through() {
    let socks = MockSocks5::start(false, "", "").await;
    let srv = start(Options {
        relay: up("socks5", "127.0.0.1", socks.port),
        target: None,
        listen: String::new(),
    })
    .await
    .expect("Start");
    // mock socks5 会尝试解析 "localhost" → echo
    let (echo_port, echo_task) = start_echo().await;
    let (mut c, rep) = socks5_dial_as(srv.addr(), "localhost", echo_port).await;
    assert_eq!(rep, 0x00, "域名目标应成功");
    echo_through(&mut c, "domain-target").await;
    drop(c);
    srv.close().await.expect("close");
    echo_task.abort();
}
