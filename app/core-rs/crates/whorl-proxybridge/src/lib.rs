//! 本机回环 HTTP 代理认证桥（生产零 CDP 路径）。
//!
//! Chromium 的 `--proxy-server` 不接受 in-URL 凭据，而零 CDP 路径没有 CDP Fetch
//! 通道去拦 407。这里在本机 `127.0.0.1:0` 起一个只做一件事的 HTTP 代理入口：
//! 接收浏览器发来的普通 HTTP 请求（absolute-form）与 `CONNECT` 隧道请求，
//! 逐条向上游代理（`http://`、`https://`、`socks5://` / `socks5h://`）转发，
//! 并为每条连接按上游协议完成认证。
//!
//! 关键约束：
//! - 只监听回环，不对外暴露。
//! - 客户端自带的 `Proxy-Authorization` / `Proxy-Connection` 一律剥离，客户端无法伪造或覆盖凭据。
//! - HTTP/HTTPS 上游补 `Proxy-Authorization: Basic`；SOCKS5 上游走 RFC1929 用户名/密码。
//! - 不引入日志；凭据只存在内存里，错误信息不回显用户名或密码。
//! - 缓存的 `url()` 只含 `http://127.0.0.1:<port>`，内核命令行看不到上游地址与凭据。

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::ServerName;

/// 上游拨号 / 响应头预算。
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
/// 单条请求/响应头最大字节数（超过即断开，防止内存被无界 header 撑爆）。
const MAX_HEADER: usize = 64 * 1024;

/// 上游代理协议。浏览器侧始终看到普通 HTTP 代理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    Http,
    Https,
    Socks5,
}

impl Scheme {
    fn parse(scheme: &str) -> Result<Self, String> {
        match scheme.to_ascii_lowercase().as_str() {
            "http" => Ok(Scheme::Http),
            "https" => Ok(Scheme::Https),
            "socks5" | "socks5h" => Ok(Scheme::Socks5),
            _ => Err(format!(
                "代理桥：不支持的上游协议 {scheme:?}（仅支持 http、https、socks5、socks5h）"
            )),
        }
    }
}

/// 运行中的本地认证桥。`Arc<Bridge>` 可共享；最后一个引用释放或显式 `close()` 时停止监听并断开在途隧道。
pub struct Bridge {
    inner: Arc<Inner>,
}

struct Inner {
    addr: SocketAddr,
    scheme: Scheme,
    upstream_host: String,
    upstream_port: u16,
    /// 成对的用户名/密码；空凭据时为 None。SOCKS5 用原文，HTTP(S) 现场编码 Basic。
    creds: Option<(String, String)>,
    /// 生产路径保持未设置（使用 webpki-roots）；仅测试注入额外的本地信任根。
    tls_config: OnceLock<Arc<tokio_rustls::rustls::ClientConfig>>,
    closed: AtomicBool,
    shutdown: watch::Sender<bool>,
    accept_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("addr", &self.inner.addr)
            .field("scheme", &self.inner.scheme)
            .field(
                "upstream",
                &format_args!("{}:{}", self.inner.upstream_host, self.inner.upstream_port),
            )
            .field("auth", &self.inner.creds.is_some())
            .finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn bad_host_char(c: char) -> bool {
    c.is_whitespace() || c.is_control()
}

/// 校验上游参数与凭据。错误信息绝不包含用户名或密码原文。
fn validate_creds(username: &str, password: &str) -> Result<Option<(String, String)>, String> {
    if username.is_empty() && password.is_empty() {
        return Ok(None);
    }
    if username.is_empty() {
        return Err("代理桥：只给了密码没有用户名（认证需要成对的用户名/密码）".to_string());
    }
    if username.chars().any(bad_host_char) || password.chars().any(bad_host_char) {
        return Err("代理桥：用户名/密码不能包含空白或控制字符".to_string());
    }
    Ok(Some((username.to_string(), password.to_string())))
}

fn basic_auth(username: &str, password: &str) -> String {
    format!("Basic {}", B64.encode(format!("{username}:{password}")))
}

fn strip_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

impl Bridge {
    /// 默认 `http` 上游的兼容构造；新代码按上游协议用 [`Bridge::start_with_scheme`]。
    ///
    /// # Errors
    /// 上游参数不合法或回环监听失败时返回错误描述（不含密码）。
    pub async fn start(
        upstream_host: &str,
        upstream_port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self, String> {
        Self::start_with_scheme("http", upstream_host, upstream_port, username, password).await
    }

    /// 在 `127.0.0.1:0` 起 Bridge，把流量转发到 `scheme://upstream_host:upstream_port`。
    ///
    /// `scheme` 只接受 `http`、`https`、`socks5`、`socks5h`（socks5 与 socks5h 同义，
    /// 目标域名都按 ATYP=0x03 原样透传，不在本地解析）。`username` 与 `password` 都为空
    /// 时视为上游不需要认证，不发送认证字段。
    ///
    /// # Errors
    /// 协议不支持、上游参数不合法或回环监听失败时返回错误描述（不含用户名/密码）。
    pub async fn start_with_scheme(
        scheme: &str,
        upstream_host: &str,
        upstream_port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self, String> {
        let scheme = Scheme::parse(scheme)?;
        let raw_host = upstream_host.trim();
        if raw_host.is_empty() {
            return Err("代理桥：上游 host 不能为空".to_string());
        }
        if raw_host.chars().any(bad_host_char) {
            return Err("代理桥：上游 host 含空白或控制字符".to_string());
        }
        // 存规范 host：IPv6 字面量存裸地址，拨号和 SNI 都按裸地址处理。
        let host = if raw_host.starts_with('[') || raw_host.ends_with(']') {
            let inner = raw_host
                .strip_prefix('[')
                .and_then(|h| h.strip_suffix(']'))
                .ok_or_else(|| "代理桥：上游 IPv6 方括号不配对".to_string())?;
            if inner.parse::<std::net::Ipv6Addr>().is_err() {
                return Err("代理桥：上游 IPv6 地址不合法".to_string());
            }
            inner.to_string()
        } else {
            raw_host.to_string()
        };
        if upstream_port == 0 {
            return Err("代理桥：上游端口不能是 0".to_string());
        }
        let creds = validate_creds(username, password)?;
        if let Some((u, p)) = &creds {
            match scheme {
                Scheme::Socks5 if u.len() > 255 || p.len() > 255 => {
                    return Err(
                        "代理桥：SOCKS5 用户名/密码超过 255 字节（RFC1929 长度字段只有 1 字节）"
                            .to_string(),
                    );
                }
                Scheme::Http | Scheme::Https if u.contains(':') => {
                    return Err(
                        "代理桥：用户名不能包含 ':'（RFC 7617 Basic 认证的分隔符）".to_string()
                    );
                }
                _ => {}
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("代理桥：监听 127.0.0.1:0 失败: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("代理桥：取本地监听地址失败: {e}"))?;
        let (shutdown, rx) = watch::channel(false);
        let inner = Arc::new(Inner {
            addr,
            scheme,
            upstream_host: host,
            upstream_port,
            creds,
            tls_config: OnceLock::new(),
            closed: AtomicBool::new(false),
            shutdown,
            accept_task: Mutex::new(None),
        });
        let weak = Arc::downgrade(&inner);
        let task = tokio::spawn(accept_loop(weak, listener, rx));
        *lock(&inner.accept_task) = Some(task);
        Ok(Self { inner })
    }

    /// 实际监听的本地端口。
    #[must_use]
    pub fn port(&self) -> u16 {
        self.inner.addr.port()
    }

    /// 可直接塞进 `--proxy-server` 的值：`http://127.0.0.1:<port>`。
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.inner.addr.port())
    }

    /// 停止监听并断开所有在途连接（含 CONNECT 隧道）。可重复调用。
    pub async fn close(&self) {
        if self.inner.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.inner.shutdown.send_replace(true);
        let task = lock(&self.inner.accept_task).take();
        if let Some(t) = task {
            let _ = t.await;
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        let _ = self.inner.shutdown.send_replace(true);
    }
}

async fn accept_loop(weak: std::sync::Weak<Inner>, ln: TcpListener, mut rx: watch::Receiver<bool>) {
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            r = ln.accept() => match r {
                Ok((c, _)) => c,
                Err(_) => break,
            },
            _ = rx.wait_for(|v| *v) => break,
        };
        let Some(inner) = weak.upgrade() else { break };
        if inner.closed.load(Ordering::SeqCst) {
            continue;
        }
        let conn_rx = inner.shutdown.subscribe();
        tasks.spawn(serve(inner, accepted, conn_rx));
    }
    drop(ln);
    while tasks.join_next().await.is_some() {}
}

async fn serve(inner: Arc<Inner>, mut client: TcpStream, mut rx: watch::Receiver<bool>) {
    let _ = client.set_nodelay(true);
    tokio::select! {
        _ = rx.wait_for(|v| *v) => {}
        _ = handle(&inner, &mut client) => {}
    }
}

/// 读一个完整 HTTP 头（到 `\r\n\r\n` 为止），返回 (头字节含终止符, 头之后已读到的剩余字节)。
async fn read_header<R: AsyncRead + Unpin>(
    stream: &mut R,
    max: usize,
) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let end = pos + 4;
            let rest = buf.split_off(end);
            return Ok(Some((buf, rest)));
        }
        if buf.len() > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "header too large",
            ));
        }
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

async fn write_simple(client: &mut TcpStream, code: u16, reason: &str) -> io::Result<()> {
    let msg = format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    client.write_all(msg.as_bytes()).await?;
    client.shutdown().await
}

fn header_name(line: &str) -> &str {
    line.split(':').next().unwrap_or("").trim()
}

/// 已建立的上游应用连接：裸 TCP、HTTPS 上游的 TLS 流，或带已预读前缀字节的流。
///
/// CONNECT 应答 / SOCKS5 应答之后的隧道首段可能和握手挤在同一次 read 里，
/// 这些字节保存在 `Prefixed::prefix`，后续读写必须先排空前缀，不能丢。
enum Conn {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
    Prefixed { prefix: Vec<u8>, inner: Box<Conn> },
}

impl Conn {
    /// 把读缓冲里已预读的字节塞回流前面（继续从原 `inner` 读）。
    fn with_prefix(inner: Conn, prefix: Vec<u8>) -> Self {
        if prefix.is_empty() {
            inner
        } else {
            Conn::Prefixed {
                prefix,
                inner: Box::new(inner),
            }
        }
    }

    async fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.write_all(buf).await,
            Conn::Tls(t) => t.write_all(buf).await,
            Conn::Prefixed { inner, .. } => inner.write_all(buf).await,
        }
    }
}

impl AsyncRead for Conn {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Conn::Tls(t) => Pin::new(t.as_mut()).poll_read(cx, buf),
            Conn::Prefixed { prefix, inner } => {
                if !prefix.is_empty() {
                    let n = prefix.len().min(buf.remaining());
                    buf.put_slice(&prefix[..n]);
                    prefix.drain(..n);
                    return Poll::Ready(Ok(()));
                }
                Pin::new(inner.as_mut()).poll_read(cx, buf)
            }
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Conn::Tls(t) => Pin::new(t.as_mut()).poll_write(cx, buf),
            Conn::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_flush(cx),
            Conn::Tls(t) => Pin::new(t.as_mut()).poll_flush(cx),
            Conn::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Conn::Tls(t) => Pin::new(t.as_mut()).poll_shutdown(cx),
            Conn::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_shutdown(cx),
        }
    }
}

#[allow(deprecated)] // ring provider 自带一条指向 aws-lc-rs 的弃用提示，但本 crate 只启用了 ring
fn tls_client_config() -> Arc<tokio_rustls::rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<tokio_rustls::rustls::ClientConfig>> = OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| {
        let mut roots = tokio_rustls::rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // 显式 ring provider，只启用 TLS1.2/1.3；证书链按 webpki-roots 校验，不跳过校验。
        use tokio_rustls::rustls::version::{TLS12, TLS13};
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let builder = tokio_rustls::rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&TLS12, &TLS13])
            .expect("ring provider supports TLS1.2/1.3");
        Arc::new(builder.with_root_certificates(roots).with_no_client_auth())
    }))
}

/// 连到上游代理并完成传输层准备：http/socks5 是裸 TCP，https 先做 TLS（SNI = 上游主机名/IP）。
async fn dial(inner: &Inner) -> Option<Conn> {
    let tcp = match timeout(
        DIAL_TIMEOUT,
        TcpStream::connect((inner.upstream_host.as_str(), inner.upstream_port)),
    )
    .await
    {
        Ok(Ok(s)) => s,
        _ => return None,
    };
    let _ = tcp.set_nodelay(true);
    match inner.scheme {
        Scheme::Http | Scheme::Socks5 => Some(Conn::Plain(tcp)),
        Scheme::Https => {
            let host = strip_brackets(&inner.upstream_host);
            let name = ServerName::try_from(host.to_string()).ok()?;
            let config = inner
                .tls_config
                .get()
                .cloned()
                .unwrap_or_else(tls_client_config);
            let connector = tokio_rustls::TlsConnector::from(config);
            let tls = match timeout(DIAL_TIMEOUT, connector.connect(name, tcp)).await {
                Ok(Ok(t)) => t,
                _ => return None,
            };
            Some(Conn::Tls(Box::new(tls)))
        }
    }
}

async fn handle(inner: &Inner, client: &mut TcpStream) -> io::Result<()> {
    let Some((head, c_left)) = read_header(client, MAX_HEADER).await? else {
        return Ok(());
    };
    let text = String::from_utf8_lossy(&head).into_owned();
    let first = text.split("\r\n").next().unwrap_or("").to_string();
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() != 3 {
        return write_simple(client, 400, "Bad Request").await;
    }
    let (method, target, version) = (parts[0], parts[1], parts[2]);
    if method.eq_ignore_ascii_case("CONNECT") {
        return handle_connect(inner, client, target, &c_left).await;
    }

    // 普通 HTTP：上游代理需要 absolute-form 请求行。
    let lines: Vec<&str> = text.split("\r\n").skip(1).collect();
    let absolute = if target.len() >= 7 && target[..7].eq_ignore_ascii_case("http://") {
        target.to_string()
    } else if target.starts_with('/') {
        let host = lines
            .iter()
            .find(|l| header_name(l).eq_ignore_ascii_case("host"))
            .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()))
            .unwrap_or_default();
        if host.is_empty() || host.chars().any(bad_host_char) {
            return write_simple(client, 400, "Bad Request").await;
        }
        format!("http://{host}{target}")
    } else {
        return write_simple(client, 400, "Bad Request").await;
    };

    // HTTP/HTTPS 上游是 HTTP 代理，接收 absolute-form；SOCKS5 上游是把 TCP 隧道直接
    // 接到源站，隧道里发给源站的是 origin-form，且绝不能把上游代理凭据发给源站。
    let request_target = match inner.scheme {
        Scheme::Http | Scheme::Https => absolute.clone(),
        Scheme::Socks5 => origin_form(&absolute).unwrap_or_else(|| absolute.clone()),
    };
    let mut out: Vec<u8> = Vec::with_capacity(head.len() + 128);
    out.extend_from_slice(format!("{method} {request_target} {version}\r\n").as_bytes());
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let name = header_name(line);
        if name.eq_ignore_ascii_case("proxy-authorization")
            || name.eq_ignore_ascii_case("proxy-connection")
        {
            continue;
        }
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    if matches!(inner.scheme, Scheme::Http | Scheme::Https)
        && let Some((u, p)) = &inner.creds
    {
        out.extend_from_slice(format!("Proxy-Authorization: {}\r\n", basic_auth(u, p)).as_bytes());
    }
    out.extend_from_slice(b"\r\n");

    match inner.scheme {
        Scheme::Http | Scheme::Https => {
            // 这两类上游都直接接收 absolute-form 转发请求（https 上游只是传输层加了 TLS）。
            let Some(mut up) = dial(inner).await else {
                return write_simple(client, 502, "Bad Gateway").await;
            };
            if up.write_all(&out).await.is_err() {
                return write_simple(client, 502, "Bad Gateway").await;
            }
            if !c_left.is_empty() && up.write_all(&c_left).await.is_err() {
                return write_simple(client, 502, "Bad Gateway").await;
            }
            let _ = tokio::io::copy_bidirectional(client, &mut up).await;
            Ok(())
        }
        Scheme::Socks5 => {
            // SOCKS5 上游不理解 HTTP：先在它上面 CONNECT 到 absolute-form 里的目标主机:端口，
            // 再把整条 HTTP 请求（含请求体）作为隧道字节原样送过去。
            let Some((host, port)) = http_target_authority(&absolute) else {
                return write_simple(client, 400, "Bad Request").await;
            };
            match socks5_connect(inner, &host, port).await {
                Ok(mut tunnel) => {
                    if tunnel.write_all(&out).await.is_err()
                        || (!c_left.is_empty() && tunnel.write_all(&c_left).await.is_err())
                    {
                        return write_simple(client, 502, "Bad Gateway").await;
                    }
                    let _ = tokio::io::copy_bidirectional(client, &mut tunnel).await;
                    Ok(())
                }
                Err(()) => write_simple(client, 502, "Bad Gateway").await,
            }
        }
    }
}

/// 从 absolute-form URL 里取目标 `host:port`（HTTP 缺省端口 80）。
fn http_target_authority(absolute: &str) -> Option<(String, u16)> {
    let rest = absolute.strip_prefix("http://").or_else(|| {
        let (scheme, rest) = absolute.split_once("://")?;
        scheme.eq_ignore_ascii_case("http").then_some(rest)
    })?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.chars().any(bad_host_char) || authority.contains('@') {
        return None;
    }
    if let Some(hp) = authority.strip_prefix('[') {
        let (inner, after) = hp.split_once(']')?;
        if inner.parse::<std::net::Ipv6Addr>().is_err() {
            return None;
        }
        let port = match after {
            "" => 80,
            _ => after.strip_prefix(':')?.parse::<u16>().ok()?,
        };
        if port == 0 {
            return None;
        }
        return Some((inner.to_string(), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 80),
    };
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

/// absolute-form `http://host[:port][/path?query]` → 源站可接收的 origin-form `/path?query`。
fn origin_form(absolute: &str) -> Option<String> {
    let rest = absolute.strip_prefix("http://").or_else(|| {
        let (scheme, rest) = absolute.split_once("://")?;
        scheme.eq_ignore_ascii_case("http").then_some(rest)
    })?;
    let path = match rest.find(['/', '?', '#']) {
        Some(i) => &rest[i..],
        None => "/",
    };
    let path = path.split('#').next().unwrap_or("/");
    if path.is_empty() {
        Some("/".to_string())
    } else if path.starts_with('?') {
        Some(format!("/{path}"))
    } else {
        Some(path.to_string())
    }
}

async fn handle_connect(
    inner: &Inner,
    client: &mut TcpStream,
    target: &str,
    c_left: &[u8],
) -> io::Result<()> {
    if target.is_empty()
        || target.chars().any(bad_host_char)
        || !target.contains(':')
        || target.starts_with(':')
    {
        return write_simple(client, 400, "Bad Request").await;
    }
    match inner.scheme {
        Scheme::Http | Scheme::Https => {
            let Some(mut up) = dial(inner).await else {
                return write_simple(client, 502, "Bad Gateway").await;
            };
            let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
            if let Some((u, p)) = &inner.creds {
                req.push_str(&format!("Proxy-Authorization: {}\r\n", basic_auth(u, p)));
            }
            req.push_str("\r\n");
            if up.write_all(req.as_bytes()).await.is_err() {
                return write_simple(client, 502, "Bad Gateway").await;
            }
            let header = match timeout(DIAL_TIMEOUT, read_header(&mut up, MAX_HEADER)).await {
                Ok(Ok(Some(h))) => h,
                _ => return write_simple(client, 502, "Bad Gateway").await,
            };
            let (rhead, rleft) = header;
            let rtext = String::from_utf8_lossy(&rhead).into_owned();
            let status = rtext
                .split("\r\n")
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .to_string();
            client.write_all(&rhead).await?;
            if status != "200" {
                if !rleft.is_empty() {
                    let _ = client.write_all(&rleft).await;
                }
                let _ = client.shutdown().await;
                return Ok(());
            }
            if !rleft.is_empty() && client.write_all(&rleft).await.is_err() {
                return Ok(());
            }
            if !c_left.is_empty() && up.write_all(c_left).await.is_err() {
                return Ok(());
            }
            let _ = tokio::io::copy_bidirectional(client, &mut up).await;
            Ok(())
        }
        Scheme::Socks5 => {
            let Some((host, port)) = host_port(target) else {
                return write_simple(client, 400, "Bad Request").await;
            };
            let Ok(mut tunnel) = socks5_connect(inner, &host, port).await else {
                return write_simple(client, 502, "Bad Gateway").await;
            };
            // 浏览器侧收到 200 才往 CONNECT 里写隧道数据；先回 200，再把已预读的 c_left 写进隧道。
            if client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .is_err()
            {
                return Ok(());
            }
            if !c_left.is_empty() && tunnel.write_all(c_left).await.is_err() {
                return Ok(());
            }
            let _ = tokio::io::copy_bidirectional(client, &mut tunnel).await;
            Ok(())
        }
    }
}

/// 解析 CONNECT 目标 `host:port`（IPv6 可带方括号）。
fn host_port(target: &str) -> Option<(String, u16)> {
    let (host, port) = if let Some(rest) = target.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        if inner.parse::<std::net::Ipv6Addr>().is_err() {
            return None;
        }
        (inner, after.strip_prefix(':')?)
    } else {
        target.rsplit_once(':')?
    };
    let port = port.parse::<u16>().ok()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

/// SOCKS5 客户端握手（RFC1928 + RFC1929）：问候 → 认证 → CONNECT → 读完整个应答。
///
/// 目标域名走 ATYP=0x03 原样透传，不在本地解析；只有客户端给的目标本来就是 IP 字面量时
/// 才用 ATYP=0x01/0x04。返回带前缀缓冲的隧道流，CONNECT 应答后第一段数据不会丢。
async fn socks5_connect(inner: &Inner, host: &str, port: u16) -> Result<Conn, ()> {
    let work = socks5_connect_inner(inner, host, port);
    match timeout(DIAL_TIMEOUT, work).await {
        Ok(Ok(conn)) => Ok(conn),
        _ => Err(()),
    }
}

async fn socks5_connect_inner(inner: &Inner, host: &str, port: u16) -> Result<Conn, ()> {
    let mut stream = dial(inner).await.ok_or(())?;
    // 问候：空凭据只提 0x00；有凭据只提 0x02，不向代理暴露可降级到免认证的选项。
    let greet: &[u8] = if inner.creds.is_some() {
        &[0x05, 0x01, 0x02]
    } else {
        &[0x05, 0x01, 0x00]
    };
    stream.write_all(greet).await.map_err(|_| ())?;
    // 所有握手读取共用 pending 缓冲：一次 read 可能把应答与隧道首段字节一起读进来，
    // 握手只消费自己需要的字节，余下的作为前缀带回隧道，绝不丢弃。
    let mut pending: Vec<u8> = Vec::new();
    let sel = sock_read_vec(&mut stream, &mut pending, 2).await?;
    if sel[0] != 0x05 {
        return Err(());
    }
    match sel[1] {
        0x00 if inner.creds.is_none() => {}
        0x02 => {
            let (username, password) = inner.creds.as_ref().ok_or(())?;
            // RFC1929：VER=1, ULEN, UNAME, PLEN, PASSWD；应答第二字节为 0 才算过。
            let mut auth = Vec::with_capacity(3 + username.len() + password.len());
            auth.push(0x01);
            auth.push(username.len() as u8);
            auth.extend_from_slice(username.as_bytes());
            auth.push(password.len() as u8);
            auth.extend_from_slice(password.as_bytes());
            stream.write_all(&auth).await.map_err(|_| ())?;
            let ar = sock_read_vec(&mut stream, &mut pending, 2).await?;
            if ar[0] != 0x01 || ar[1] != 0x00 {
                return Err(());
            }
        }
        _ => return Err(()),
    }

    // CONNECT 请求：VER=5 CMD=1 RSV=0 ATYP...
    let mut req = Vec::with_capacity(7 + host.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    let bare = strip_brackets(host);
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            std::net::IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        let bytes = bare.as_bytes();
        if bytes.is_empty() || bytes.len() > 255 {
            return Err(());
        }
        req.push(0x03);
        req.push(bytes.len() as u8);
        req.extend_from_slice(bytes);
    }
    req.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&req).await.map_err(|_| ())?;

    // 应答：VER REP RSV ATYP BND.ADDR BND.PORT。BND.ADDR/PORT 必须读完，否则会被当成隧道数据。
    let head = sock_read_vec(&mut stream, &mut pending, 4).await?;
    if head[0] != 0x05 || head[1] != 0x00 || head[2] != 0x00 {
        return Err(());
    }
    match head[3] {
        0x01 => {
            sock_read_vec(&mut stream, &mut pending, 4).await?;
        }
        0x04 => {
            sock_read_vec(&mut stream, &mut pending, 16).await?;
        }
        0x03 => {
            let l = sock_read_vec(&mut stream, &mut pending, 1).await?;
            sock_read_vec(&mut stream, &mut pending, l[0] as usize).await?;
        }
        _ => return Err(()),
    }
    sock_read_vec(&mut stream, &mut pending, 2).await?;

    Ok(Conn::with_prefix(stream, pending))
}

/// 从已连接流读满 `n` 字节；多读到的字节留在 `pending`，由调用方转交隧道前缀缓冲。
async fn sock_read_vec(stream: &mut Conn, pending: &mut Vec<u8>, n: usize) -> Result<Vec<u8>, ()> {
    if n > MAX_HEADER {
        return Err(());
    }
    let mut tmp = [0u8; 2048];
    while pending.len() < n {
        let got = stream.read(&mut tmp).await.map_err(|_| ())?;
        if got == 0 {
            return Err(());
        }
        pending.extend_from_slice(&tmp[..got]);
    }
    Ok(pending.drain(..n).collect())
}

#[cfg(test)]
mod proxybridge_tests {
    use super::*;

    /// 读取请求头，连同预读到的请求体余量一起返回。
    pub(super) async fn read_request<R: AsyncRead + Unpin>(s: &mut R) -> (String, Vec<u8>) {
        let (h, rest) = read_header(s, MAX_HEADER).await.unwrap().unwrap();
        (String::from_utf8_lossy(&h).into_owned(), rest)
    }

    pub(super) fn basic(u: &str, p: &str) -> String {
        format!(
            "Proxy-Authorization: Basic {}",
            B64.encode(format!("{u}:{p}"))
        )
    }

    async fn start_echo() -> u16 {
        let echo = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = echo.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        echo_port
    }

    #[tokio::test]
    async fn http_request_gets_upstream_auth_and_forgery_is_stripped() {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut s, _) = ln.accept().await.unwrap();
            let (req, mut body) = read_request(&mut s).await;
            let body_len = req
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while body.len() < body_len {
                let mut more = vec![0u8; body_len - body.len()];
                s.read_exact(&mut more).await.unwrap();
                body.extend_from_slice(&more);
            }
            body.truncate(body_len);
            let _ = tx.send(format!(
                "{req}\n--BODY--\n{}",
                String::from_utf8_lossy(&body)
            ));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(resp.as_bytes()).await.unwrap();
            s.write_all(&body).await.unwrap();
        });
        let b = Bridge::start("127.0.0.1", up_port, "alice", "s3cret:withcolon")
            .await
            .unwrap();
        assert_eq!(b.url(), format!("http://127.0.0.1:{}", b.port()));
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(
            b"POST http://example.test/submit?q=1 HTTP/1.1\r\nHost: example.test\r\nProxy-Authorization: Basic FORGED\r\nproxy-authorization: Basic FORGED2\r\nProxy-Connection: keep-alive\r\nContent-Length: 4\r\n\r\nPING",
        )
        .await
        .unwrap();
        let mut resp = Vec::new();
        c.read_to_end(&mut resp).await.unwrap();
        let resp = String::from_utf8_lossy(&resp).into_owned();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.ends_with("PING"), "{resp}");
        let seen = rx.await.unwrap();
        let (head, body_part) = seen.split_once("\n--BODY--\n").unwrap();
        assert_eq!(body_part, "PING");
        assert!(
            head.starts_with("POST http://example.test/submit?q=1 HTTP/1.1\r\n"),
            "{head}"
        );
        assert!(head.contains(&basic("alice", "s3cret:withcolon")), "{head}");
        assert!(!head.contains("FORGED"), "{head}");
        assert!(
            !head.to_ascii_lowercase().contains("proxy-connection"),
            "{head}"
        );
        assert_eq!(
            head.to_ascii_lowercase()
                .matches("proxy-authorization")
                .count(),
            1,
            "{head}"
        );
        b.close().await;
    }

    #[tokio::test]
    async fn connect_tunnel_is_authenticated_and_echoes() {
        // 目的地：回显
        let echo_port = start_echo().await;
        // 上游 HTTP 代理：校验 CONNECT 后建隧道
        let up = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = up.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut s, _) = up.accept().await.unwrap();
            let (req, _) = read_request(&mut s).await;
            let target = req
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .to_string();
            let _ = tx.send(req);
            let Ok(mut dest) = TcpStream::connect(target).await else {
                let _ = s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                return;
            };
            s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            let _ = tokio::io::copy_bidirectional(&mut s, &mut dest).await;
        });
        let b = Bridge::start("127.0.0.1", up_port, "bob", "pw")
            .await
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        let req = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\nProxy-Authorization: Basic FORGED\r\n\r\n"
        );
        c.write_all(req.as_bytes()).await.unwrap();
        let (head, _) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        assert!(
            String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"),
            "{}",
            String::from_utf8_lossy(&head)
        );
        c.write_all(b"ping-tunnel\n").await.unwrap();
        let mut buf = [0u8; 12];
        c.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping-tunnel\n");
        let seen = rx.await.unwrap();
        assert!(
            seen.starts_with(&format!("CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\n")),
            "{seen}"
        );
        assert!(seen.contains(&basic("bob", "pw")), "{seen}");
        assert!(!seen.contains("FORGED"), "{seen}");
        assert_eq!(
            seen.to_ascii_lowercase()
                .matches("proxy-authorization")
                .count(),
            1,
            "{seen}"
        );
        // close 必须断开在途隧道
        b.close().await;
        let mut tail = Vec::new();
        let r = timeout(Duration::from_secs(2), c.read_to_end(&mut tail)).await;
        assert!(r.is_ok(), "close 后隧道应被断开");
        b.close().await; // 幂等
    }

    #[tokio::test]
    async fn empty_credentials_send_no_proxy_authorization() {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut s, _) = ln.accept().await.unwrap();
            let (req, _) = read_request(&mut s).await;
            let _ = tx.send(req);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
                .unwrap();
        });
        let b = Bridge::start("127.0.0.1", up_port, "", "").await.unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(
            b"GET http://example.test/ HTTP/1.1\r\nHost: example.test\r\nProxy-Authorization: Basic FORGED\r\n\r\n",
        )
        .await
        .unwrap();
        let mut resp = Vec::new();
        c.read_to_end(&mut resp).await.unwrap();
        assert!(String::from_utf8_lossy(&resp).ends_with("ok"));
        let seen = rx.await.unwrap();
        assert!(
            !seen.to_ascii_lowercase().contains("proxy-authorization"),
            "{seen}"
        );
        assert!(!seen.contains("FORGED"), "{seen}");
        b.close().await;
    }

    #[tokio::test]
    async fn invalid_parameters_are_rejected() {
        let p = "topsecret";
        assert!(Bridge::start("", 8080, "u", p).await.is_err());
        assert!(Bridge::start("   ", 8080, "u", p).await.is_err());
        assert!(Bridge::start("127.0.0.1", 0, "u", p).await.is_err());
        assert!(
            Bridge::start("127.0.0.1 extra", 8080, "u", p)
                .await
                .is_err()
        );
        assert!(
            Bridge::start("127.0.0.1\r\nX: y", 8080, "u", p)
                .await
                .is_err()
        );
        assert!(Bridge::start("127.0.0.1", 8080, "", p).await.is_err());
        assert!(Bridge::start("127.0.0.1", 8080, "u:bad", p).await.is_err());
        for scheme in ["ftp", "gopher", "socks4", " socks5", "", "httpss"] {
            let err = Bridge::start_with_scheme(scheme, "127.0.0.1", 8080, "u", p)
                .await
                .err()
                .unwrap();
            assert!(!err.contains(p), "{err}");
        }
        for scheme in ["HTTP", "HTTPS", "SOCKS5", "Socks5H", "socks5h"] {
            let b = Bridge::start_with_scheme(scheme, "127.0.0.1", 8080, "u", p)
                .await
                .unwrap();
            assert_eq!(b.url(), format!("http://127.0.0.1:{}", b.port()));
            b.close().await;
        }
        let err = Bridge::start("127.0.0.1", 8080, "u", "p\r\nX-Inject: 1")
            .await
            .err()
            .unwrap();
        assert!(!err.contains("p\r\n"), "{err}");
        for bad in ["127.0.0.1\r\nX: y", "host name", "[::1", "[]"] {
            let err = Bridge::start_with_scheme("socks5", bad, 1080, "user", p)
                .await
                .err()
                .unwrap();
            assert!(!err.contains(p), "{err}");
        }
        for scheme in ["http", "https", "socks5", "socks5h"] {
            let err = Bridge::start_with_scheme(scheme, "127.0.0.1", 8080, "", p)
                .await
                .err()
                .unwrap();
            assert!(err.contains("用户名"), "{scheme}: {err}");
            assert!(!err.contains(p), "{err}");
        }
        assert!(
            Bridge::start_with_scheme("https", "127.0.0.1", 8080, "u", p)
                .await
                .is_ok()
        );
        assert!(
            Bridge::start_with_scheme("socks5", "127.0.0.1", 8080, &"u".repeat(256), p)
                .await
                .is_err()
        );
        assert!(
            Bridge::start_with_scheme("socks5", "127.0.0.1", 8080, "u", &"p".repeat(256))
                .await
                .is_err()
        );
        let err = Bridge::start("127.0.0.1", 8080, "u", &format!("{p}\r\n"))
            .await
            .err()
            .unwrap();
        assert!(!err.contains(p), "{err}");
    }
}

#[cfg(test)]
mod proxybridge_upstream_tests {
    use super::*;
    use crate::proxybridge_tests::{basic, read_request};
    use std::sync::atomic::AtomicBool;
    use tokio::sync::oneshot;
    use tokio_rustls::TlsAcceptor;
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

    const CERT_DER: &[u8] = include_bytes!("../tests/fixtures/cert.der");
    const KEY_DER: &[u8] = include_bytes!("../tests/fixtures/key.der");

    #[allow(deprecated)]
    fn server_config() -> ServerConfig {
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let certs = vec![CertificateDer::from(CERT_DER.to_vec())];
        let key = PrivateKeyDer::try_from(KEY_DER.to_vec()).expect("private key der");
        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("server cert")
    }

    #[allow(deprecated)]
    fn client_config_trusting_fixture() -> Arc<tokio_rustls::rustls::ClientConfig> {
        let mut roots = tokio_rustls::rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(CERT_DER.to_vec()))
            .expect("add fixture root");
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let builder = tokio_rustls::rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions");
        Arc::new(builder.with_root_certificates(roots).with_no_client_auth())
    }

    #[tokio::test]
    async fn socks5_connect_authenticates_rfc1929_and_relays_domain_name() {
        let pad = "socks-secret";
        let echo_port = {
            let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = ln.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut s, _)) = ln.accept().await {
                    tokio::spawn(async move {
                        let (mut r, mut w) = s.split();
                        let _ = tokio::io::copy(&mut r, &mut w).await;
                    });
                }
            });
            port
        };
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let (tx, rx) = oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut s, _) = ln.accept().await.unwrap();
            let mut greet = [0u8; 2];
            s.read_exact(&mut greet).await.unwrap();
            let mut methods = vec![0u8; greet[1] as usize];
            s.read_exact(&mut methods).await.unwrap();
            assert_eq!(greet[0], 0x05);
            assert!(methods.contains(&0x02), "methods {methods:?}");
            assert!(!methods.contains(&0x00), "should not offer noauth");
            s.write_all(&[0x05, 0x02]).await.unwrap();
            let mut av = [0u8; 2];
            s.read_exact(&mut av).await.unwrap();
            assert_eq!(av[0], 0x01);
            let mut u = vec![0u8; av[1] as usize];
            s.read_exact(&mut u).await.unwrap();
            let mut pl = [0u8; 1];
            s.read_exact(&mut pl).await.unwrap();
            let mut p = vec![0u8; pl[0] as usize];
            s.read_exact(&mut p).await.unwrap();
            assert_eq!(
                (u.as_slice(), p.as_slice()),
                (&b"alice"[..], pad.as_bytes())
            );
            s.write_all(&[0x01, 0x00]).await.unwrap();
            let mut req = [0u8; 4];
            s.read_exact(&mut req).await.unwrap();
            assert_eq!(&req[..3], &[0x05, 0x01, 0x00]);
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await.unwrap();
            let mut host = vec![0u8; l[0] as usize];
            s.read_exact(&mut host).await.unwrap();
            let mut pb = [0u8; 2];
            s.read_exact(&mut pb).await.unwrap();
            let _ = tx.send(format!(
                "atyp=0x{:02x} host={} port={}",
                req[3],
                String::from_utf8_lossy(&host),
                u16::from_be_bytes(pb)
            ));
            assert_eq!(req[3], 0x03);
            assert_eq!(&host, b"example.invalid");
            assert_eq!(u16::from_be_bytes(pb), 443);
            s.write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
            let mut b = [0u8; 16];
            let mut got = Vec::new();
            loop {
                let n = s.read(&mut b).await.unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&b[..n]);
                s.write_all(&b[..n]).await.unwrap();
            }
        });
        let b = Bridge::start_with_scheme("socks5", "127.0.0.1", up_port, "alice", pad)
            .await
            .unwrap();
        assert_eq!(b.url(), format!("http://127.0.0.1:{}", b.port()));
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"CONNECT example.invalid:443 HTTP/1.1\r\nHost: example.invalid:443\r\nProxy-Authorization: Basic FORGED\r\n\r\n").await.unwrap();
        let (head, _) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        assert!(
            String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"),
            "{}",
            String::from_utf8_lossy(&head)
        );
        c.write_all(b"tunnel ping").await.unwrap();
        let mut buf = [0u8; 11];
        c.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"tunnel ping");
        let seen = rx.await.unwrap();
        assert!(seen.contains("example.invalid"), "{seen}");
        // error text must not leak the password
        let err = Bridge::start_with_scheme("socks5", "127.0.0.1", up_port, "", pad)
            .await
            .err()
            .unwrap();
        assert!(!err.contains(pad), "{err}");
        let err =
            Bridge::start_with_scheme("socks5", "127.0.0.1", up_port, "alice", "bad-secret").await;
        assert!(err.is_ok());
        let _ = echo_port;
        b.close().await;
    }

    #[tokio::test]
    async fn socks5_prefixed_bytes_after_connect_are_not_lost() {
        let pad = "s3cret";
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = ln.accept().await {
                tokio::spawn(async move {
                    let mut g = [0u8; 2];
                    s.read_exact(&mut g).await.unwrap();
                    let mut m = vec![0u8; g[1] as usize];
                    s.read_exact(&mut m).await.unwrap();
                    assert!(m.contains(&0x02), "methods {m:?}");
                    s.write_all(&[0x05, 0x02]).await.unwrap();
                    let mut av = [0u8; 2];
                    s.read_exact(&mut av).await.unwrap();
                    let mut u = vec![0u8; av[1] as usize];
                    s.read_exact(&mut u).await.unwrap();
                    let mut pl = [0u8; 1];
                    s.read_exact(&mut pl).await.unwrap();
                    let mut pwd = vec![0u8; pl[0] as usize];
                    s.read_exact(&mut pwd).await.unwrap();
                    assert_eq!(av[0], 0x01);
                    assert_eq!(&u, b"u");
                    assert_eq!(&pwd, b"s3cret");
                    s.write_all(&[0x01, 0x00]).await.unwrap();
                    let mut r = [0u8; 4];
                    s.read_exact(&mut r).await.unwrap();
                    let mut l = [0u8; 1];
                    s.read_exact(&mut l).await.unwrap();
                    let mut h = vec![0u8; l[0] as usize];
                    s.read_exact(&mut h).await.unwrap();
                    let mut p = [0u8; 2];
                    s.read_exact(&mut p).await.unwrap();
                    assert_eq!(r[3], 0x03);
                    assert_eq!(&h, b"foo.example");
                    assert_eq!(u16::from_be_bytes(p), 443);
                    // Write CONNECT reply and tunnel bytes together (single segment)
                    let mut all = vec![0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0];
                    all.extend_from_slice(b"hello-after-connect");
                    s.write_all(&all).await.unwrap();
                    let mut b = [0u8; 64];
                    let n = s.read(&mut b).await.unwrap();
                    s.write_all(&b[..n]).await.unwrap();
                });
            }
        });
        let b = Bridge::start_with_scheme("socks5h", "127.0.0.1", up_port, "u", pad)
            .await
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"CONNECT foo.example:443 HTTP/1.1\r\nHost: foo.example:443\r\n\r\n")
            .await
            .unwrap();
        let (head, mut prefetched) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        assert!(
            String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"),
            "{}",
            String::from_utf8_lossy(&head)
        );
        let banner = b"hello-after-connect";
        assert!(prefetched.len() <= banner.len());
        assert_eq!(&prefetched[..], &banner[..prefetched.len()]);
        let have = prefetched.len();
        prefetched.resize(banner.len(), 0);
        c.read_exact(&mut prefetched[have..]).await.unwrap();
        let got = prefetched;
        assert_eq!(&got, b"hello-after-connect");
        c.write_all(b"ok").await.unwrap();
        let mut ack = [0u8; 2];
        c.read_exact(&mut ack).await.unwrap();
        assert_eq!(&ack, b"ok");
        b.close().await;
    }

    #[tokio::test]
    async fn socks5_connect_terminal_close_kills_tunnel() {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let release = Arc::new(AtomicBool::new(false));
        let rel = Arc::clone(&release);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = ln.accept().await {
                let rel = Arc::clone(&rel);
                tokio::spawn(async move {
                    let mut g = [0u8; 2];
                    if s.read_exact(&mut g).await.is_err() {
                        return;
                    }
                    let mut m = vec![0u8; g[1] as usize];
                    let _ = s.read_exact(&mut m).await;
                    let _ = s.write_all(&[0x05, 0x00]).await;
                    let mut r = [0u8; 4];
                    let _ = s.read_exact(&mut r).await;
                    match r[3] {
                        0x01 => {
                            let mut a = [0u8; 6];
                            let _ = s.read_exact(&mut a).await;
                        }
                        0x04 => {
                            let mut a = [0u8; 18];
                            let _ = s.read_exact(&mut a).await;
                        }
                        0x03 => {
                            let mut l = [0u8; 1];
                            let _ = s.read_exact(&mut l).await;
                            let mut a = vec![0u8; l[0] as usize + 2];
                            let _ = s.read_exact(&mut a).await;
                        }
                        _ => {}
                    }
                    let _ = s
                        .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                        .await;
                    while !rel.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                });
            }
        });
        let b = Bridge::start_with_scheme("socks5", "127.0.0.1", up_port, "", "")
            .await
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"CONNECT x.invalid:443 HTTP/1.1\r\nHost: x.invalid:443\r\n\r\n")
            .await
            .unwrap();
        let (head, _) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"));
        b.close().await;
        let mut t = Vec::new();
        assert!(
            timeout(Duration::from_secs(2), c.read_to_end(&mut t))
                .await
                .is_ok()
        );
        release.store(true, Ordering::SeqCst);
    }

    #[tokio::test]
    async fn socks5_regular_http_request_is_forwarded_through_connect() {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let (tx, rx) = oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut s, _) = ln.accept().await.unwrap();
            let mut g = [0u8; 2];
            s.read_exact(&mut g).await.unwrap();
            let mut m = vec![0u8; g[1] as usize];
            s.read_exact(&mut m).await.unwrap();
            s.write_all(&[0x05, 0x02]).await.unwrap();
            let mut av = [0u8; 2];
            s.read_exact(&mut av).await.unwrap();
            let mut u = vec![0u8; av[1] as usize];
            s.read_exact(&mut u).await.unwrap();
            let mut pl = [0u8; 1];
            s.read_exact(&mut pl).await.unwrap();
            let mut pwd = vec![0u8; pl[0] as usize];
            s.read_exact(&mut pwd).await.unwrap();
            assert_eq!(av[0], 0x01);
            assert_eq!(&u, b"u");
            assert_eq!(&pwd, b"pw");
            s.write_all(&[0x01, 0x00]).await.unwrap();
            let mut r = [0u8; 4];
            s.read_exact(&mut r).await.unwrap();
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await.unwrap();
            let mut h = vec![0u8; l[0] as usize];
            s.read_exact(&mut h).await.unwrap();
            let mut pb = [0u8; 2];
            s.read_exact(&mut pb).await.unwrap();
            let _ = tx.send(format!(
                "{}:{}",
                String::from_utf8_lossy(&h),
                u16::from_be_bytes(pb)
            ));
            s.write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
            let body_len = 4usize;
            let mut raw = Vec::new();
            let mut tmp = [0u8; 4096];
            let req = loop {
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..pos + 4]).into_owned();
                    let rest = raw.split_off(pos + 4);
                    let mut body = rest;
                    while body.len() < body_len {
                        let n = s.read(&mut tmp).await.unwrap();
                        if n == 0 {
                            break;
                        }
                        body.extend_from_slice(&tmp[..n]);
                    }
                    assert_eq!(&body[..body_len], b"BODY", "head={head:?}");
                    break head;
                }
                let n = s.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break String::new();
                }
                raw.extend_from_slice(&tmp[..n]);
            };
            assert!(req.starts_with("POST /path?q=1 HTTP/1.1"), "{req}");
            assert!(req.contains("Host: neverssl.invalid"), "{req}");
            assert!(
                !req.to_ascii_lowercase().contains("proxy-authorization"),
                "{req}"
            );
            assert!(!req.contains("FORGED"), "{req}");
            assert!(!req.contains("pw"), "{req}");
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
                .unwrap();
        });
        let b = Bridge::start_with_scheme("socks5", "127.0.0.1", up_port, "u", "pw")
            .await
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"POST http://neverssl.invalid/path?q=1 HTTP/1.1\r\nHost: neverssl.invalid\r\nProxy-Authorization: Basic FORGED\r\nContent-Length: 4\r\n\r\nBODY").await.unwrap();
        let mut resp = Vec::new();
        c.read_to_end(&mut resp).await.unwrap();
        assert!(
            String::from_utf8_lossy(&resp).ends_with("ok"),
            "resp={:?}",
            String::from_utf8_lossy(&resp)
        );
        assert_eq!(rx.await.unwrap(), "neverssl.invalid:80");
        b.close().await;
    }

    #[tokio::test]
    async fn https_upstream_tls_verified_rejects_self_signed() {
        // With webpki-roots and a self-signed localhost cert, TLS verification must fail.
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let acceptor = TlsAcceptor::from(Arc::new(server_config()));
        tokio::spawn(async move {
            while let Ok((tcp, _)) = ln.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let _ = acceptor.accept(tcp).await;
                });
            }
        });
        let b = Bridge::start_with_scheme("https", "localhost", up_port, "u", "pw")
            .await
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"CONNECT 127.0.0.1:443 HTTP/1.1\r\nHost: 127.0.0.1:443\r\n\r\n")
            .await
            .unwrap();
        let (head, _) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        assert!(
            String::from_utf8_lossy(&head).starts_with("HTTP/1.1 502"),
            "{}",
            String::from_utf8_lossy(&head)
        );
        b.close().await;
    }

    #[tokio::test]
    async fn https_upstream_real_tls_connect_auth_keeps_prefetched_bytes_and_closes() {
        let pad = "https-secret";
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let acceptor = TlsAcceptor::from(Arc::new(server_config()));
        let (tx, rx) = oneshot::channel::<String>();
        tokio::spawn(async move {
            let (tcp, _) = ln.accept().await.unwrap();
            let mut tls = acceptor.accept(tcp).await.unwrap();
            let (req, extra) = read_request(&mut tls).await;
            assert!(extra.is_empty());
            let _ = tx.send(req);
            // Reply header and first tunnel bytes in one TLS write: bridge must not drop them.
            tls.write_all(
                b"HTTP/1.1 200 Connection established\r\nX-Mock: yes\r\n\r\nbanner-from-upstream",
            )
            .await
            .unwrap();
            let mut buf = [0u8; 256];
            let mut echo = Vec::new();
            loop {
                let n = tls.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                echo.extend_from_slice(&buf[..n]);
                tls.write_all(&buf[..n]).await.unwrap();
            }
            assert_eq!(echo, b"ping-over-tls");
            // Keep the server task alive until the bridge shutdown closes the tunnel.
        });
        let b = Bridge::start_with_scheme("https", "localhost", up_port, "alice", pad)
            .await
            .unwrap();
        assert_eq!(b.url(), format!("http://127.0.0.1:{}", b.port()));
        b.inner
            .tls_config
            .set(client_config_trusting_fixture())
            .ok()
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"CONNECT secure.example:443 HTTP/1.1\r\nHost: secure.example:443\r\nProxy-Authorization: Basic FORGED\r\nProxy-Connection: keep-alive\r\n\r\n").await.unwrap();
        let (head, mut prefetched) = read_header(&mut c, MAX_HEADER).await.unwrap().unwrap();
        let head = String::from_utf8_lossy(&head).into_owned();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("X-Mock: yes"), "{head}");
        let banner = b"banner-from-upstream";
        assert!(prefetched.len() <= banner.len());
        assert_eq!(&prefetched[..], &banner[..prefetched.len()]);
        let have = prefetched.len();
        prefetched.resize(banner.len(), 0);
        c.read_exact(&mut prefetched[have..]).await.unwrap();
        let banner = prefetched;
        assert_eq!(&banner[..], b"banner-from-upstream");
        c.write_all(b"ping-over-tls").await.unwrap();
        let mut buf = [0u8; 13];
        c.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping-over-tls");
        let seen = rx.await.unwrap();
        assert!(
            seen.starts_with("CONNECT secure.example:443 HTTP/1.1\r\n"),
            "{seen}"
        );
        assert!(seen.contains(&basic("alice", pad)), "{seen}");
        assert!(!seen.contains("FORGED"), "{seen}");
        assert!(
            !seen.to_ascii_lowercase().contains("proxy-connection"),
            "{seen}"
        );
        assert_eq!(
            seen.to_ascii_lowercase()
                .matches("proxy-authorization")
                .count(),
            1,
            "{seen}"
        );
        b.close().await;
        let mut tail = Vec::new();
        // `close()` waits for the accepted bridge connection to be dropped, which closes the
        // client socket; the client observes EOF when reading the tail.
        assert!(
            timeout(Duration::from_secs(2), c.read_to_end(&mut tail))
                .await
                .is_ok(),
            "close must drop TLS tunnel"
        );
        b.close().await;
    }

    #[tokio::test]
    async fn https_upstream_absolute_form_http_gets_basic_auth_and_strips_forgery() {
        let pad = "https-http-secret";
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = ln.local_addr().unwrap().port();
        let acceptor = TlsAcceptor::from(Arc::new(server_config()));
        let (tx, rx) = oneshot::channel::<String>();
        tokio::spawn(async move {
            let (tcp, _) = ln.accept().await.unwrap();
            let mut tls = acceptor.accept(tcp).await.unwrap();
            let (req, mut body) = read_request(&mut tls).await;
            let n = req
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while body.len() < n {
                let mut more = vec![0u8; n - body.len()];
                tls.read_exact(&mut more).await.unwrap();
                body.extend_from_slice(&more);
            }
            body.truncate(n);
            let _ = tx.send(format!(
                "{req}\n--BODY--\n{}",
                String::from_utf8_lossy(&body)
            ));
            // chunked + keep-alive style response; bridge relays bytes unchanged
            tls.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").await.unwrap();
        });
        let b = Bridge::start_with_scheme("https", "localhost", up_port, "carol", pad)
            .await
            .unwrap();
        b.inner
            .tls_config
            .set(client_config_trusting_fixture())
            .ok()
            .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", b.port())).await.unwrap();
        c.write_all(b"POST http://plain.example/upload HTTP/1.1\r\nHost: plain.example\r\nproxy-authorization: Basic FORGED\r\nProxy-Connection: keep-alive\r\nContent-Length: 4\r\n\r\nDATA").await.unwrap();
        let mut resp = Vec::new();
        c.read_to_end(&mut resp).await.unwrap();
        let resp = String::from_utf8_lossy(&resp).into_owned();
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"), "{resp}");
        assert!(
            resp.ends_with("5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"),
            "{resp}"
        );
        let seen = rx.await.unwrap();
        let (head, body) = seen.split_once("\n--BODY--\n").unwrap();
        assert!(
            head.starts_with("POST http://plain.example/upload HTTP/1.1\r\n"),
            "{head}"
        );
        assert!(head.contains(&basic("carol", pad)), "{head}");
        assert!(!head.contains("FORGED"), "{head}");
        assert!(
            !head.to_ascii_lowercase().contains("proxy-connection"),
            "{head}"
        );
        assert_eq!(
            head.to_ascii_lowercase()
                .matches("proxy-authorization")
                .count(),
            1,
            "{head}"
        );
        assert_eq!(body, "DATA");
        b.close().await;
    }
}
