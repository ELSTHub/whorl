//! 本地 SOCKS5 入口转发器（Go `internal/relay` 的直译）。
//!
//! 在本机 loopback 上跑一个 SOCKS5 入口，把流量沿
//! 「本机 → 中转节点(relay) → 目标代理(target) → 目的地」这条链转出去。
//!
//! ## 为什么入口是 SOCKS5 而不是 HTTP
//!
//! HTTP 代理的 CONNECT 要求客户端先把目标解析成 host:port 再写进请求行，
//! Chromium 走 HTTP 代理时会**本地解析**域名（除非 host-resolver-rules 兜住），
//! 这就多一条 DNS 泄漏路径。SOCKS5 支持 atyp=0x03（域名原样透传），
//! 域名由最终的出口侧解析，和我们"DNS 跟着代理走"的口径一致。
//!
//! ## 认证只在上游做
//!
//! 本地入口对 Chromium 永远无认证；上游 relay / target 的用户名密码在这里按各自协议补：
//! SOCKS5 走 RFC1929（0x02），HTTP 走 Basic。

use std::collections::HashMap;
use std::io::{self, Cursor};
use std::net::{IpAddr, Ipv6Addr};
use std::pin::Pin;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{Duration, timeout};
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::ServerName;

/// dialTimeout 是"拨号 + 应用层握手"的总预算。
///
/// 为什么要 10s：中转节点在境外，握手要 2~3 个 RTT，5s 在丢包链路上会误杀；
/// 而 30s 又会让一个挂掉的 relay 把 Chromium 的每个连接都拖住半分钟。
pub const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// Upstream 是一跳上游。Protocol: http | https | socks5 | socks5h。
/// 空协议按 socks5 处理（relay 目录里的历史数据可能是空串）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Upstream {
    pub protocol: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    pub password: String,
}

impl Upstream {
    /// 返回 host:port；Host 里已经带方括号的 IPv6 也照样能拼对（JoinHostPort 幂等）。
    #[must_use]
    pub fn addr(&self) -> String {
        join_host_port(&self.host, self.port)
    }

    /// 判断这一跳是否可拨。没 host 或没端口都算没配 ——
    /// 这里不能"猜默认端口"：猜错方向的后果是把流量拨到别人的 443 上。
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.host.is_empty() && self.port > 0
    }
}

/// Go `net.JoinHostPort`：含 `:` / `%` 的 host 加方括号；已带方括号的不重复加。
pub(crate) fn join_host_port(host: &str, port: i64) -> String {
    let bytes = host.as_bytes();
    let bracketed = bytes.len() >= 2 && bytes[0] == b'[' && bytes[bytes.len() - 1] == b']';
    if !bracketed && (host.contains(':') || host.contains('%')) {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// 校验中继目标主机名/IP：拒绝空串、超长（>253）、空白/控制字符、非 ASCII 及非法 authority 字符。
///
/// 接受合法 IPv4、IPv6（带或不带方括号）与 DNS 主机名（允许单个尾随点号、punycode 标签及内部 DNS 下划线）。
pub(crate) fn validate_dest_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    // 拒绝所有 ASCII 控制字符（< 0x20，含 NUL/TAB/LF/CR）、空格（0x20）、DEL（0x7f）及非 ASCII 字节（含 lossy 产生的 U+FFFD）。
    if host.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
        return false;
    }
    if host.starts_with('[') && host.ends_with(']') {
        let inner = &host[1..host.len() - 1];
        return inner.contains(':') && inner.parse::<Ipv6Addr>().is_ok();
    }
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let domain = host.strip_suffix('.').unwrap_or(host);
    if domain.is_empty() {
        return false;
    }
    if domain.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    for label in domain.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            let ok = b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
            if !ok {
                return false;
            }
            if b == b'-' && (i == 0 || i == bytes.len() - 1) {
                return false;
            }
        }
    }
    true
}

/// 校验 CONNECT 目标的 host 与 port（1..=65535）。
pub(crate) fn validate_dest(host: &str, port: i64) -> Result<(), RelayError> {
    if !validate_dest_host(host) {
        return Err(RelayError::InvalidTargetHost(host.to_string()));
    }
    if !(1..=65535).contains(&port) {
        return Err(RelayError::InvalidTargetHost(format!("{host}:{port}")));
    }
    Ok(())
}

/// Options 是 [`start`] 的输入。
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub relay: Upstream,
    /// `None` = 只有一跳，直连 relay 让它去目的地。
    pub target: Option<Upstream>,
    /// 空 → `127.0.0.1:0`（随机端口，只对本机可见）。
    pub listen: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RelayError {
    #[error("relay 上游未配置（host={host:?} port={port}）")]
    RelayUnconfigured { host: String, port: i64 },
    #[error("target 上游不完整（host={host:?} port={port}）")]
    TargetIncomplete { host: String, port: i64 },
    #[error("relay 监听失败 {addr}: {source}")]
    Listen { addr: String, source: io::Error },
    #[error("relay 取监听地址失败: {0}")]
    LocalAddr(#[source] io::Error),
    #[error("拨 relay {addr} 失败: {source}")]
    DialRelay { addr: String, source: io::Error },
    #[error("relay 握手失败: {0}")]
    RelayHandshake(Box<RelayError>),
    #[error("target 握手失败: {0}")]
    TargetHandshake(Box<RelayError>),
    #[error("不支持的上游协议 {0:?}")]
    UnsupportedProtocol(String),
    #[error("上游 TLS 握手失败: {0}")]
    TlsHandshake(String),
    #[error("上游服务器名不合法: {0:?}")]
    InvalidServerName(String),
    #[error("不是 SOCKS5 请求（ver={0}）")]
    NotSocks5(u8),
    #[error("客户端未提供无认证方式")]
    NoNoAuth,
    #[error("请求版本错误（ver={0}）")]
    RequestVersion(u8),
    #[error("不支持的命令 0x{0:02x}")]
    UnsupportedCommand(u8),
    #[error("未知 ATYP 0x{0:02x}")]
    UnknownAtyp(u8),
    #[error("目标地址不合法: {0:?}")]
    InvalidTargetHost(String),
    #[error("上游不是 SOCKS5（ver={0}）")]
    UpstreamNotSocks5(u8),
    #[error("上游要求认证但没配用户名")]
    UpstreamAuthRequired,
    #[error("上游用户名/密码超长（SOCKS5 长度字段只有 1 字节）")]
    CredentialsTooLong,
    #[error("上游认证失败（status={0}）")]
    UpstreamAuthFailed(u8),
    #[error("上游拒绝所有认证方式")]
    UpstreamNoAcceptableAuth,
    #[error("上游选择了不支持的认证方式 0x{0:02x}")]
    UpstreamAuthMethod(u8),
    #[error("CONNECT 应答版本错误（ver={0}）")]
    ConnectReplyVersion(u8),
    #[error("上游 CONNECT 失败（rep=0x{0:02x}）")]
    UpstreamConnectFailed(u8),
    #[error("上游 HTTP 应答格式异常: {0:?}")]
    HttpStatusLine(String),
    #[error("上游 HTTP CONNECT 失败: {0}")]
    HttpConnectFailed(String),
    #[error("{0}")]
    Io(#[source] io::Error),
}

impl From<io::Error> for RelayError {
    fn from(e: io::Error) -> Self {
        RelayError::Io(e)
    }
}

fn timeout_err() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "deadline exceeded")
}

/// Server 是一个跑着的本地入口。可克隆（共享同一个 listener）。
#[derive(Clone)]
pub struct Server {
    inner: Arc<ServerInner>,
}

struct ServerInner {
    opts: Options,
    addr: String,
    closed: AtomicBool,
    next_conn_id: AtomicU64,
    /// 在途连接 id 集合（只用于观测；真正的断流靠 shutdown watch 触发 select 丢弃流）。
    conns: Mutex<HashMap<u64, ()>>,
    shutdown_tx: watch::Sender<bool>,
    accept_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    #[cfg(test)]
    joinset_len: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// 起监听并开始 accept。返回后立即可用（listener 已 bind）。
pub async fn start(o: Options) -> Result<Server, RelayError> {
    if !o.relay.valid() {
        // 明确拒绝：没有中转节点时"起一个转发器"没有意义，
        // 调用方（netroute）会拿这个错误回落到 bound-proxy。
        return Err(RelayError::RelayUnconfigured {
            host: o.relay.host.clone(),
            port: o.relay.port,
        });
    }
    if let Some(t) = o.target.as_ref()
        && !t.valid()
    {
        return Err(RelayError::TargetIncomplete {
            host: t.host.clone(),
            port: t.port,
        });
    }
    let addr = if o.listen.is_empty() {
        "127.0.0.1:0".to_string()
    } else {
        o.listen.clone()
    };
    let ln = TcpListener::bind(addr.as_str())
        .await
        .map_err(|source| RelayError::Listen {
            addr: addr.clone(),
            source,
        })?;
    let local = ln.local_addr().map_err(RelayError::LocalAddr)?.to_string();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let inner = Arc::new(ServerInner {
        opts: o,
        addr: local,
        closed: AtomicBool::new(false),
        next_conn_id: AtomicU64::new(1),
        conns: Mutex::new(HashMap::with_capacity(8)),
        shutdown_tx,
        accept_task: Mutex::new(None),
        #[cfg(test)]
        joinset_len: AtomicUsize::new(0),
    });
    let task = tokio::spawn(accept_loop(Arc::clone(&inner), ln, shutdown_rx));
    *lock(&inner.accept_task) = Some(task);
    Ok(Server { inner })
}

impl Server {
    /// 返回实际监听地址（"127.0.0.1:41234"）。
    #[must_use]
    pub fn addr(&self) -> &str {
        &self.inner.addr
    }

    /// 返回可直接塞进 --proxy-server 的值。
    /// 固定 socks5://（不是 socks5h）：Chromium 对 socks5 与 socks5h 的差别只在
    /// "谁解析域名"，而我们的入口本来就只收域名原样转发，两种写法行为一致。
    #[must_use]
    pub fn url(&self) -> String {
        format!("socks5://{}", self.inner.addr)
    }

    /// 关监听、断在途连接、等在途任务退出。可重复调用。
    pub async fn close(&self) -> Result<(), RelayError> {
        if self.inner.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.inner.shutdown_tx.send_replace(true);
        let task = lock(&self.inner.accept_task).take();
        if let Some(t) = task {
            let _ = t.await;
        }
        Ok(())
    }
}

/// serve 退出时把连接从登记表摘掉（对应 Go 的 `defer s.untrack`）。
struct UntrackOnDrop(Arc<ServerInner>, u64);

impl Drop for UntrackOnDrop {
    fn drop(&mut self) {
        lock(&self.0.conns).remove(&self.1);
    }
}

async fn accept_loop(
    inner: Arc<ServerInner>,
    ln: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            r = ln.accept() => match r {
                // Close 之后 Accept 必然报错，这是正常退出路径；
                // 其他错误（EMFILE 之类）也没法在这里补救，直接结束 accept 循环，
                // 但**不能**把已有连接一起拉倒。
                Ok((c, _)) => c,
                Err(_) => break,
            },
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {
                while tasks.try_join_next().is_some() {}
                #[cfg(test)]
                inner.joinset_len.store(tasks.len(), Ordering::SeqCst);
                continue;
            }
            _ = shutdown_rx.wait_for(|v| *v) => break,
        };
        while tasks.try_join_next().is_some() {}
        let id = inner.next_conn_id.fetch_add(1, Ordering::SeqCst);
        {
            let mut conns = lock(&inner.conns);
            if inner.closed.load(Ordering::SeqCst) {
                #[cfg(test)]
                inner.joinset_len.store(tasks.len(), Ordering::SeqCst);
                continue;
            }
            conns.insert(id, ());
        }
        let rx = inner.shutdown_tx.subscribe();
        tasks.spawn(serve(Arc::clone(&inner), id, accepted, rx));
        #[cfg(test)]
        inner.joinset_len.store(tasks.len(), Ordering::SeqCst);
    }
    drop(ln);
    // 关在途连接：每个 serve 在 select 里盯着 shutdown watch，收到信号即返回并丢弃流（socket 随之关闭）。
    while tasks.join_next().await.is_some() {}
    #[cfg(test)]
    inner.joinset_len.store(tasks.len(), Ordering::SeqCst);
}

/// serve 处理一条来自 Chromium 的连接。`shutdown_rx` 一旦变为 true，select 取消 `serve_inner`，
/// 客户端与上游两个流随 future 一起被丢弃（socket 关闭），从而中断阻塞中的 copy_bidirectional。
async fn serve(
    inner: Arc<ServerInner>,
    id: u64,
    mut client: TcpStream,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _untrack = UntrackOnDrop(Arc::clone(&inner), id);
    tokio::select! {
        _ = shutdown_rx.wait_for(|v| *v) => {}
        () = serve_inner(&inner, &mut client) => {}
    }
}

async fn serve_inner(inner: &Arc<ServerInner>, client: &mut TcpStream) {
    // 握手阶段带 deadline：客户端连上就不说话是常见的端口扫描形态，
    // 不能让 goroutine 无限挂在这里（Close 也不会来关它，因为它还没登记上游）。
    let dest = match timeout(DIAL_TIMEOUT, handshake(client)).await {
        Ok(Ok(d)) => d,
        _ => {
            // 握手失败前可能已经写回了错误应答（05 FF / 05 07 ...）。客户端此时往往已经发出了
            // 请求剩余字节；带着未读数据直接关闭 socket 在 Windows 上会发 RST，对端可能读不到
            // 应答。先半关写端（FIN），再把接收缓冲排空一小会儿。
            let _ = client.shutdown().await;
            let mut sink = [0u8; 256];
            let _ = timeout(Duration::from_millis(200), async {
                loop {
                    match client.read(&mut sink).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            })
            .await;
            return;
        }
    };
    // 握手完成，进入长连接阶段：不再设 deadline，否则 10s 后整条隧道被切断。

    let up = match dial_chain(&inner.opts, dest).await {
        Ok(u) => u,
        Err(_) => {
            // 0x05 = connection refused。对 Chromium 来说这就是"代理连不上"，
            // 它会自己报 ERR_PROXY_CONNECTION_FAILED，比回 0x00 再断流好定位。
            let _ = write_reply(client, 0x05).await;
            return;
        }
    };
    if inner.closed.load(Ordering::SeqCst) {
        return;
    }

    if write_reply(client, 0x00).await.is_err() {
        return;
    }
    let mut up = up;
    // 半关闭语义与 Go `relay.go:519-545` 的 `pipe` + `closeWrite` 等价：tokio 的
    // `copy_bidirectional` 在一个方向读到 EOF 后会对另一侧写半边调用 `shutdown()`（文档保证：
    // "If an EOF is observed on one stream, shutdown() will be invoked on the other"），
    // 客户端先发 FIN 仍能拿到响应。`half_close_tests` 用两跳链路把这条契约钉住。
    let _ = tokio::io::copy_bidirectional(client, &mut up).await;
}

/// dialChain 按 "relay → (target 或 dest)" 拨第一跳，必要时在隧道上再做一次 CONNECT。
async fn dial_chain(opts: &Options, dest: Upstream) -> Result<Io, RelayError> {
    let first = opts.target.clone().unwrap_or(dest.clone());

    let relay_addr = opts.relay.addr();
    let stream = timeout(DIAL_TIMEOUT, TcpStream::connect(relay_addr.as_str()))
        .await
        .map_err(|_| RelayError::DialRelay {
            addr: relay_addr.clone(),
            source: timeout_err(),
        })?
        .map_err(|source| RelayError::DialRelay {
            addr: relay_addr.clone(),
            source,
        })?;
    let mut conn = Io::Plain(stream);

    conn = timeout(DIAL_TIMEOUT, proxy_connect(conn, &opts.relay, &first))
        .await
        .map_err(|_| RelayError::RelayHandshake(Box::new(RelayError::Io(timeout_err()))))?
        .map_err(|e| RelayError::RelayHandshake(Box::new(e)))?;
    if let Some(t) = opts.target.as_ref() {
        // 第二层：这条连接的另一端是 target 代理，在它上面 CONNECT 到真正的目的地。
        conn = timeout(DIAL_TIMEOUT, proxy_connect(conn, t, &dest))
            .await
            .map_err(|_| RelayError::TargetHandshake(Box::new(RelayError::Io(timeout_err()))))?
            .map_err(|e| RelayError::TargetHandshake(Box::new(e)))?;
    }
    Ok(conn)
}

/// proxyConnect 在一条已建立的 TCP 流上，按 up.Protocol 做一次"请帮我连到 dest"的握手。
///
/// 返回的流可能和入参不同（https 会被包一层 TLS，HTTP CONNECT 会包一层读缓冲），
/// 调用方必须用返回值继续读写 —— 丢掉缓冲里的残余字节会让隧道第一段数据凭空消失。
async fn proxy_connect(conn: Io, up: &Upstream, dest: &Upstream) -> Result<Io, RelayError> {
    match up.protocol.as_str() {
        "" | "socks5" | "socks5h" => {
            let mut conn = conn;
            socks5_connect(&mut conn, up, dest).await?;
            Ok(conn)
        }
        "http" => http_connect(conn, up, dest, false).await,
        "https" => http_connect(conn, up, dest, true).await,
        p => Err(RelayError::UnsupportedProtocol(p.to_string())),
    }
}

/// handshake 完成"客户端 → 本地入口"的 SOCKS5 握手（无认证，只收 CONNECT）。
pub(crate) async fn handshake<R>(c: &mut R) -> Result<Upstream, RelayError>
where
    R: AsyncRead + AsyncWrite + Unpin,
{
    let mut head = [0u8; 2];
    c.read_exact(&mut head).await?;
    if head[0] != 0x05 {
        return Err(RelayError::NotSocks5(head[0]));
    }
    let mut methods = vec![0u8; head[1] as usize];
    c.read_exact(&mut methods).await?;
    if !methods.contains(&0x00) {
        // 0xFF = 没有可接受的认证方式。本地入口不支持认证，客户端只提 0x02 时只能拒。
        let _ = c.write_all(&[0x05, 0xFF]).await;
        return Err(RelayError::NoNoAuth);
    }
    c.write_all(&[0x05, 0x00]).await?;

    let mut req = [0u8; 4];
    c.read_exact(&mut req).await?;
    if req[0] != 0x05 {
        return Err(RelayError::RequestVersion(req[0]));
    }
    // 命令只支持 CONNECT：BIND / UDP ASSOCIATE 对浏览器代理场景没有意义，
    // 而且 UDP 转发会绕开 --disable-non-proxied-udp 的意图。回 0x07
    // （Command not supported）比静默丢弃好，Chromium 会明确报错。
    if req[1] != 0x01 {
        let _ = write_reply(c, 0x07).await;
        return Err(RelayError::UnsupportedCommand(req[1]));
    }

    let host = read_addr(c, req[3]).await?;
    let mut port_buf = [0u8; 2];
    c.read_exact(&mut port_buf).await?;
    let port = i64::from(u16::from_be_bytes(port_buf));
    if let Err(err) = validate_dest(&host, port) {
        // 0x04 = Host unreachable：拒绝非法目标主机或端口，避免继续向上游转发。
        let _ = write_reply(c, 0x04).await;
        return Err(err);
    }
    Ok(Upstream {
        host,
        port,
        ..Upstream::default()
    })
}

/// readAddr 按 ATYP 读目标地址。域名原样保留（不在本地解析）。
pub(crate) async fn read_addr<R>(c: &mut R, atyp: u8) -> Result<String, RelayError>
where
    R: AsyncRead + Unpin,
{
    match atyp {
        0x01 => {
            // IPv4
            let mut b = [0u8; 4];
            c.read_exact(&mut b).await?;
            Ok(IpAddr::V4(std::net::Ipv4Addr::from(b)).to_string())
        }
        0x04 => {
            // IPv6
            let mut b = [0u8; 16];
            c.read_exact(&mut b).await?;
            Ok(IpAddr::V6(std::net::Ipv6Addr::from(b)).to_string())
        }
        0x03 => {
            // 域名
            let mut l = [0u8; 1];
            c.read_exact(&mut l).await?;
            let mut b = vec![0u8; l[0] as usize];
            c.read_exact(&mut b).await?;
            // Go 的 string(b) 不校验 UTF-8；这里按字节回退为 String，保持字节一致。
            Ok(String::from_utf8_lossy(&b).into_owned())
        }
        _ => Err(RelayError::UnknownAtyp(atyp)),
    }
}

/// writeReply 回 SOCKS5 应答。BND.ADDR 固定 0.0.0.0:0：客户端不关心，
/// 但字段必须存在，少写会触发 Chromium 的 "truncated reply"。
pub(crate) async fn write_reply<W>(c: &mut W, rep: u8) -> Result<(), RelayError>
where
    W: AsyncWrite + Unpin,
{
    c.write_all(&[0x05, rep, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    Ok(())
}

/// appendAddr 把目标地址按 ATYP 写进 SOCKS5 请求（IP 优先，其余当域名）。
pub(crate) fn append_addr(buf: &mut Vec<u8>, host: &str, port: i64) {
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(ip4) => {
                buf.push(0x01);
                buf.extend_from_slice(&ip4.octets());
            }
            IpAddr::V6(ip6) => {
                if let Some(ip4) = ip6.to_ipv4_mapped() {
                    buf.push(0x01);
                    buf.extend_from_slice(&ip4.octets());
                } else {
                    buf.push(0x04);
                    buf.extend_from_slice(&ip6.octets());
                }
            }
        }
    } else {
        let bytes = host.as_bytes();
        let n = bytes.len().min(255); // 长度字段只有一个字节，超长只能截断（现实里不会发生）
        buf.push(0x03);
        buf.push(n as u8);
        buf.extend_from_slice(&bytes[..n]);
    }
    buf.extend_from_slice(&(port as u16).to_be_bytes());
}

/// socks5Connect 作为**客户端**向 up（relay/target）请求连到 dest。
///
/// 认证走 RFC1929：只有 up 配了用户名才提 0x02，否则不提 —— 有些商业代理
/// 在客户端提了 0x02 却选 0x02 时会进入认证分支并直接断链，白白多一次失败。
async fn socks5_connect<R>(c: &mut R, up: &Upstream, dest: &Upstream) -> Result<(), RelayError>
where
    R: AsyncRead + AsyncWrite + Unpin,
{
    let mut methods = vec![0x00];
    if !up.username.is_empty() {
        methods.push(0x02);
    }
    let mut greet = vec![0x05, methods.len() as u8];
    greet.extend_from_slice(&methods);
    c.write_all(&greet).await?;
    let mut sel = [0u8; 2];
    c.read_exact(&mut sel).await?;
    if sel[0] != 0x05 {
        return Err(RelayError::UpstreamNotSocks5(sel[0]));
    }
    match sel[1] {
        0x00 => {
            // 免认证
        }
        0x02 => {
            if up.username.is_empty() {
                return Err(RelayError::UpstreamAuthRequired);
            }
            // RFC1929：VER=1, ULEN, UNAME, PLEN, PASSWD；应答 2 字节，第二字节 0 才算过。
            if up.username.len() > 255 || up.password.len() > 255 {
                return Err(RelayError::CredentialsTooLong);
            }
            let mut auth = vec![0x01, up.username.len() as u8];
            auth.extend_from_slice(up.username.as_bytes());
            auth.push(up.password.len() as u8);
            auth.extend_from_slice(up.password.as_bytes());
            c.write_all(&auth).await?;
            let mut ar = [0u8; 2];
            c.read_exact(&mut ar).await?;
            if ar[1] != 0x00 {
                return Err(RelayError::UpstreamAuthFailed(ar[1]));
            }
        }
        0xFF => return Err(RelayError::UpstreamNoAcceptableAuth),
        m => return Err(RelayError::UpstreamAuthMethod(m)),
    }

    let mut req = vec![0x05, 0x01, 0x00];
    append_addr(&mut req, &dest.host, dest.port);
    c.write_all(&req).await?;
    let mut head = [0u8; 4];
    c.read_exact(&mut head).await?;
    if head[0] != 0x05 {
        return Err(RelayError::ConnectReplyVersion(head[0]));
    }
    if head[1] != 0x00 {
        return Err(RelayError::UpstreamConnectFailed(head[1]));
    }
    // 应答里带 BND.ADDR/PORT，必须读完，否则残余字节会被当成隧道数据。
    read_addr(c, head[3]).await?;
    let mut port_buf = [0u8; 2];
    c.read_exact(&mut port_buf).await?;
    Ok(())
}

#[allow(deprecated)] // ring::default_provider 带 post-quantum 警告，但本项目 TLS 特性只启了 ring
fn tls_client_config() -> Arc<tokio_rustls::rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<tokio_rustls::rustls::ClientConfig>> = OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| {
        let mut roots = tokio_rustls::rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // 显式指定 ring provider（与 Go 的 MinVersion=TLS1.2 对齐：只启用 TLS1.2/1.3）。
        use tokio_rustls::rustls::version::{TLS12, TLS13};
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        match tokio_rustls::rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&TLS12, &TLS13])
        {
            Ok(b) => Arc::new(b.with_root_certificates(roots).with_no_client_auth()),
            Err(_) => {
                // ring provider 必然支持 TLS1.2/1.3（上一步不会失败）；此分支仅为不使用 unwrap 而写。
                #[allow(deprecated)]
                let c = tokio_rustls::rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                Arc::new(c)
            }
        }
    }))
}

/// httpConnect 作为客户端向 up 发起 HTTP CONNECT。https 时先包一层 TLS。
async fn http_connect(
    c: Io,
    up: &Upstream,
    dest: &Upstream,
    use_tls: bool,
) -> Result<Io, RelayError> {
    // 纵深防御：在写任何字节（或建 TLS）之前校验 dest，阻断针对上游 HTTP 代理的 CRLF/请求头注入。
    validate_dest(&dest.host, dest.port)?;
    let mut conn = c;
    if use_tls {
        let stream = match conn {
            Io::Plain(s) => s,
            _ => {
                return Err(RelayError::Io(io::Error::other(
                    "https 上游只能建立在裸 TCP 流上",
                )));
            }
        };
        let name = ServerName::try_from(up.host.clone())
            .map_err(|_| RelayError::InvalidServerName(up.host.clone()))?;
        let connector = tokio_rustls::TlsConnector::from(tls_client_config());
        let tls = connector
            .connect(name, stream)
            .await
            .map_err(|e| RelayError::TlsHandshake(e.to_string()))?;
        conn = Io::Tls(tls);
    }
    let target = dest.addr();
    let mut b = Vec::new();
    b.extend_from_slice(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n").as_bytes());
    if !up.username.is_empty() {
        let cred = B64.encode(format!("{}:{}", up.username, up.password));
        b.extend_from_slice(format!("Proxy-Authorization: Basic {cred}\r\n").as_bytes());
    }
    b.extend_from_slice(b"\r\n");
    conn.write_all(&b).await?;

    // 用 BufReader 读头部：CONNECT 的 200 响应之后紧跟的就是隧道数据，
    // 一次性 Read 会把隧道起始字节也吞进缓冲区。把缓冲一起带出去，
    // 后续读写都用 Prefixed 流（见函数头注释）。
    let mut br = BufReader::new(&mut conn);
    let line = read_line(&mut br).await?;
    // 状态行形如 "HTTP/1.1 200 Connection established"
    let fields = split_fields(&line);
    if fields.len() < 2 {
        return Err(RelayError::HttpStatusLine(line));
    }
    if fields[1] != "200" {
        return Err(RelayError::HttpConnectFailed(trim_crlf(&line).to_string()));
    }
    loop {
        let h = read_line(&mut br).await?;
        if h == "\r\n" || h == "\n" {
            break;
        }
    }
    let leftover: Vec<u8> = br.buffer().to_vec();
    drop(br);
    if leftover.is_empty() {
        return Ok(conn);
    }
    Ok(Io::Prefixed {
        prefix: Cursor::new(leftover),
        inner: Box::new(conn),
    })
}

/// Go `bufio.Reader.ReadString('\n')`：EOF 前没有换行视为错误。
async fn read_line<R>(br: &mut BufReader<R>) -> Result<String, RelayError>
where
    R: AsyncRead + Unpin,
{
    let mut buf = Vec::new();
    let n = br.read_until(b'\n', &mut buf).await?;
    if n == 0 || buf.last() != Some(&b'\n') {
        return Err(RelayError::Io(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "EOF",
        )));
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// 一条已建立的上游流：裸 TCP / TLS / 带前置残余字节的流。
#[allow(clippy::large_enum_variant)] // TLS 会话状态远大于 TcpStream；Io 每条连接只存一个，不做批量数组
pub(crate) enum Io {
    Plain(TcpStream),
    Tls(TlsStream<TcpStream>),
    /// HTTP CONNECT 之后读缓冲里已经预读到的隧道首段字节。
    Prefixed {
        prefix: Cursor<Vec<u8>>,
        inner: Box<Io>,
    },
}

impl AsyncRead for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Io::Tls(t) => Pin::new(t).poll_read(cx, buf),
            Io::Prefixed { prefix, inner } => {
                let pos = prefix.position() as usize;
                let data = prefix.get_ref();
                if pos < data.len() {
                    let n = (data.len() - pos).min(buf.remaining());
                    buf.put_slice(&data[pos..pos + n]);
                    prefix.set_position((pos + n) as u64);
                    return Poll::Ready(Ok(()));
                }
                Pin::new(inner.as_mut()).poll_read(cx, buf)
            }
        }
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Io::Tls(t) => Pin::new(t).poll_write(cx, buf),
            Io::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_flush(cx),
            Io::Tls(t) => Pin::new(t).poll_flush(cx),
            Io::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Io::Tls(t) => Pin::new(t).poll_shutdown(cx),
            Io::Prefixed { inner, .. } => Pin::new(inner.as_mut()).poll_shutdown(cx),
        }
    }
}

/// splitFields / trimCRLF 是极简解析，避免为一个状态行引入 strings 之外的依赖。
pub(crate) fn split_fields(s: &str) -> Vec<&str> {
    s.split([' ', '\t']).filter(|f| !f.is_empty()).collect()
}

pub(crate) fn trim_crlf(s: &str) -> &str {
    s.trim_end_matches(['\n', '\r'])
}

#[cfg(test)]
mod tests;

/// 半关闭（half-close）链路测试：客户端发完 FIN 之后仍要能拿到响应，
/// 且 EOF 必须穿过「本地入口 → relay(socks5) → target(http CONNECT) → 目的地」两跳传到对端。
///
/// 这是回归钉子：入口一旦换成「单向 EOF 后不 shutdown 写半边」的搬运方式，本测试 5s 超时失败
/// （已实测：把 `copy_bidirectional` 换成不 shutdown 的双向 `copy` 循环后 FAILED / Elapsed）。
#[cfg(test)]
mod half_close_tests {
    use super::*;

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

    /// mock 跳之间的搬运：单向 EOF 后 shutdown 写半边（与 Go 测试里的 `pipe` 一致）。
    async fn pipe_half_close(a: TcpStream, b: TcpStream) {
        let (mut a_rd, mut a_wr) = a.into_split();
        let (mut b_rd, mut b_wr) = b.into_split();
        let a_to_b = async {
            let _ = tokio::io::copy(&mut a_rd, &mut b_wr).await;
            let _ = b_wr.shutdown().await;
        };
        let b_to_a = async {
            let _ = tokio::io::copy(&mut b_rd, &mut a_wr).await;
            let _ = a_wr.shutdown().await;
        };
        tokio::join!(a_to_b, b_to_a);
    }

    /// 第一跳上游：最小 SOCKS5 服务端，CONNECT 成功后按半关闭语义搬运。
    async fn mock_socks5() -> u16 {
        let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = ln.local_addr().expect("addr").port();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = ln.accept().await {
                tokio::spawn(async move {
                    let mut head = [0u8; 2];
                    if c.read_exact(&mut head).await.is_err() {
                        return;
                    }
                    let mut methods = vec![0u8; head[1] as usize];
                    if c.read_exact(&mut methods).await.is_err() {
                        return;
                    }
                    if c.write_all(&[0x05, 0x00]).await.is_err() {
                        return;
                    }
                    let mut req = [0u8; 4];
                    if c.read_exact(&mut req).await.is_err() {
                        return;
                    }
                    let Ok(host) = read_addr(&mut c, req[3]).await else {
                        return;
                    };
                    let mut pb = [0u8; 2];
                    if c.read_exact(&mut pb).await.is_err() {
                        return;
                    }
                    let target = join_host_port(&host, i64::from(u16::from_be_bytes(pb)));
                    let Ok(next) = TcpStream::connect(target.as_str()).await else {
                        let _ = c
                            .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                            .await;
                        return;
                    };
                    if c.write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                        .await
                        .is_err()
                    {
                        return;
                    }
                    pipe_half_close(c, next).await;
                });
            }
        });
        port
    }

    /// 第二跳上游：最小 HTTP CONNECT 代理。
    async fn mock_http_proxy() -> u16 {
        let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = ln.local_addr().expect("addr").port();
        tokio::spawn(async move {
            while let Ok((c, _)) = ln.accept().await {
                tokio::spawn(async move {
                    let mut br = BufReader::new(c);
                    let mut line = String::new();
                    if br.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let target = line.split_whitespace().nth(1).unwrap_or("").to_string();
                    loop {
                        let mut h = String::new();
                        let Ok(n) = br.read_line(&mut h).await else {
                            return;
                        };
                        if n == 0 || h == "\r\n" || h == "\n" {
                            break;
                        }
                    }
                    let Ok(next) = TcpStream::connect(target.as_str()).await else {
                        let _ = br.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                        return;
                    };
                    if br
                        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let leftover = br.buffer().to_vec();
                    let down = br.into_inner();
                    let mut next = next;
                    if !leftover.is_empty() {
                        let _ = next.write_all(&leftover).await;
                    }
                    pipe_half_close(down, next).await;
                });
            }
        });
        port
    }

    /// 目的地：读到 EOF 才回响应（证明 FIN 真的穿过了两跳），回完再半关闭写端。
    async fn start_dest() -> (u16, Arc<AtomicBool>) {
        let ln = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = ln.local_addr().expect("addr").port();
        let saw_eof = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_eof);
        tokio::spawn(async move {
            while let Ok((mut c, _)) = ln.accept().await {
                let flag = Arc::clone(&flag);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    loop {
                        match c.read(&mut buf).await {
                            Ok(0) => {
                                flag.store(true, Ordering::SeqCst);
                                break;
                            }
                            Ok(_) => {}
                            Err(_) => return,
                        }
                    }
                    let _ = c.write_all(b"DONE").await;
                    let _ = c.shutdown().await;
                });
            }
        });
        (port, saw_eof)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn client_half_close_reaches_peer_and_response_comes_back() {
        let relay_port = mock_socks5().await;
        let target_port = mock_http_proxy().await;
        let (dest_port, saw_eof) = start_dest().await;

        let srv = start(Options {
            relay: up("socks5", "127.0.0.1", relay_port),
            target: Some(up("http", "127.0.0.1", target_port)),
            listen: String::new(),
        })
        .await
        .expect("start");

        let mut c = TcpStream::connect(srv.addr()).await.expect("dial entry");
        c.write_all(&[0x05, 0x01, 0x00]).await.expect("greeting");
        let mut sel = [0u8; 2];
        c.read_exact(&mut sel).await.expect("sel");
        assert_eq!(sel, [0x05, 0x00]);
        let mut req = vec![0x05, 0x01, 0x00];
        append_addr(&mut req, "127.0.0.1", i64::from(dest_port));
        c.write_all(&req).await.expect("connect");
        let mut head = [0u8; 4];
        c.read_exact(&mut head).await.expect("reply");
        assert_eq!(head[1], 0x00, "CONNECT 应成功");
        read_addr(&mut c, head[3]).await.expect("bnd addr");
        let mut pb = [0u8; 2];
        c.read_exact(&mut pb).await.expect("bnd port");

        // 发完请求就半关闭写端（FIN），只留读端等响应。
        c.write_all(b"ping").await.expect("payload");
        c.shutdown().await.expect("half close");

        let mut got = Vec::new();
        let drain = async {
            let mut buf = [0u8; 64];
            loop {
                match c.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                    Err(e) => panic!("读响应失败: {e}"),
                }
            }
        };
        tokio::time::timeout(IO_TIMEOUT, drain)
            .await
            .expect("半关闭后应拿到响应并读到 EOF：写半边的 shutdown 没传到对端");

        assert_eq!(String::from_utf8_lossy(&got), "DONE");
        assert!(
            saw_eof.load(Ordering::SeqCst),
            "目的地应收到 EOF（FIN 没穿过两跳）"
        );
        srv.close().await.expect("close");
    }

    #[tokio::test]
    async fn accept_loop_reaps_completed_tasks_before_shutdown() {
        const BATCHES: usize = 10;
        const PER_BATCH: usize = 20;
        const TOTAL_CONNS: u64 = (BATCHES * PER_BATCH) as u64;

        let srv = start(Options {
            relay: up("socks5", "127.0.0.1", 1),
            target: None,
            listen: String::new(),
        })
        .await
        .expect("start");
        let addr = srv.addr().to_string();

        for _ in 0..BATCHES {
            let mut batch = Vec::with_capacity(PER_BATCH);
            for _ in 0..PER_BATCH {
                let addr = addr.clone();
                batch.push(tokio::spawn(async move {
                    let s = TcpStream::connect(addr).await.expect("connect");
                    drop(s);
                }));
            }
            for h in batch {
                h.await.expect("join");
            }
        }

        let reaped = timeout(Duration::from_secs(10), async {
            while srv.inner.next_conn_id.load(Ordering::SeqCst) <= TOTAL_CONNS
                || srv.inner.joinset_len.load(Ordering::SeqCst) != 0
                || !lock(&srv.inner.conns).is_empty()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        assert!(
            reaped.is_ok(),
            "completed relay connection tasks were not reaped before shutdown (accepted={}, remaining={}, active_conns={})",
            srv.inner
                .next_conn_id
                .load(Ordering::SeqCst)
                .saturating_sub(1),
            srv.inner.joinset_len.load(Ordering::SeqCst),
            lock(&srv.inner.conns).len()
        );
        assert!(lock(&srv.inner.conns).is_empty());
        srv.close().await.expect("close");
    }
}
