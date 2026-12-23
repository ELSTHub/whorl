//! 最小但真的 IMAP 收信实现（Go `internal/mail/mail.go` 的 tokio 直译）。
//!
//! 协议子集：greeting → LOGIN → SELECT INBOX → FETCH n:m (RFC822) → LOGOUT，外加 CAPABILITY。
//! 解析部分自己实现：MIME 头解码（RFC 2047 B/Q 编码字）、multipart 拆分、base64 /
//! quoted-printable 解码、HTML 去标签；IMAP 的 `{N}\r\n<bytes>` 字面量按长度精确读取。

use std::net::TcpStream as StdTcpStream;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

/// 默认读写超时（Go `Dial` 的 `timeout <= 0 → 15s`）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// 隐式 TLS 的默认端口（993）。
pub const DEFAULT_TLS_PORT: i64 = 993;
/// 明文 IMAP 的默认端口（143）。
pub const DEFAULT_PLAIN_PORT: i64 = 143;

/// 邮件模块的错误（每个失败点一条，文案与 Go 的 `fmt.Errorf` 对齐）。
#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("host 必填")]
    HostRequired,
    #[error("username 必填")]
    UsernameRequired,
    #[error("port 越界: {0}")]
    PortOutOfRange(i64),
    #[error("连不上 IMAP {addr}: {detail}")]
    Dial { addr: String, detail: String },
    #[error("读 greeting 失败: {0}")]
    Greeting(String),
    #[error("不是 IMAP 服务器（greeting: {0:?}）")]
    NotImap(String),
    #[error("IMAP 命令被拒: {0}")]
    CommandRejected(String),
    #[error("FETCH 失败: {0}")]
    FetchFailed(String),
    #[error("读字面量失败（{size} 字节）: {detail}")]
    Literal { size: usize, detail: String },
    #[error("连接已关闭")]
    Closed,
    #[error("IO: {0}")]
    Io(#[from] std::io::Error),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("正则是非法的: {0}")]
    BadRegex(String),
    #[error("没有找到验证码（扫了 {0} 封）")]
    CodeNotFound(usize),
    #[error("mock IMAP 监听失败: {0}")]
    MockListen(std::io::Error),
}

/// 一份 IMAP 账号配置。`password` 在 store 里加密落盘（与代理密码同级）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: i64,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// true 时走隐式 TLS（993），false 时走明文（143，或本地 mock）。
    #[serde(default)]
    pub tls: bool,
    /// 跳过证书校验（自签证书的本机服务器）。默认 false。
    #[serde(default)]
    pub insecure: bool,
    /// 默认为 INBOX。
    #[serde(default)]
    pub mailbox: String,
}

impl Config {
    /// 按 TLS 给默认端口。
    #[must_use]
    pub fn default_port(&self) -> i64 {
        if self.tls {
            DEFAULT_TLS_PORT
        } else {
            DEFAULT_PLAIN_PORT
        }
    }

    /// 返回 host:port（端口为 0 时按 TLS 取默认端口）。
    #[must_use]
    pub fn addr(&self) -> String {
        let port = if self.port == 0 {
            self.default_port()
        } else {
            self.port
        };
        join_host_port(&self.host, port)
    }

    /// 检查必填项，并就地补默认端口与默认邮箱。
    pub fn validate(&mut self) -> Result<(), MailError> {
        self.host = self.host.trim().to_string();
        self.username = self.username.trim().to_string();
        if self.host.is_empty() {
            return Err(MailError::HostRequired);
        }
        if self.username.is_empty() {
            return Err(MailError::UsernameRequired);
        }
        if self.port == 0 {
            self.port = self.default_port();
        }
        if !(1..=65535).contains(&self.port) {
            return Err(MailError::PortOutOfRange(self.port));
        }
        if self.mailbox.is_empty() {
            self.mailbox = "INBOX".to_string();
        }
        Ok(())
    }
}

/// Go `net.JoinHostPort`：含 `:` 的 host 加方括号；已带方括号的不重复加。
#[must_use]
pub fn join_host_port(host: &str, port: i64) -> String {
    let bytes = host.as_bytes();
    let bracketed = bytes.len() >= 2 && bytes[0] == b'[' && bytes[bytes.len() - 1] == b']';
    if !bracketed && (host.contains(':') || host.contains('%')) {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// 一封解析后的邮件（json 键与 Go `mail.Message` 逐字一致）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub date: String,
    /// `date` 的毫秒时间戳（解析失败为 0）。
    #[serde(default, rename = "dateUnix")]
    pub date_unix: i64,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub snippet: String,
    /// 原始邮件字节数（IMAP 字面量长度）。
    #[serde(default)]
    pub size: i64,
}

/// 一条已建立的连接：明文 TCP 或隐式 TLS。
pub enum Conn {
    /// 明文。
    Plain(TcpStream),
    /// 隐式 TLS。
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Conn {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => std::pin::Pin::new(s).poll_read(cx, buf),
            Conn::Tls(t) => std::pin::Pin::new(t.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Conn::Plain(s) => std::pin::Pin::new(s).poll_write(cx, buf),
            Conn::Tls(t) => std::pin::Pin::new(t.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => std::pin::Pin::new(s).poll_flush(cx),
            Conn::Tls(t) => std::pin::Pin::new(t.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => std::pin::Pin::new(s).poll_shutdown(cx),
            Conn::Tls(t) => std::pin::Pin::new(t.as_mut()).poll_shutdown(cx),
        }
    }
}

/// 一条 IMAP 连接。非并发安全：一次只跑一条命令。
pub struct Client {
    rd: Option<BufReader<Conn>>,
    cfg: Config,
    tag_seq: u32,
    timeout: Duration,
}

impl Client {
    /// 已打开连接的只读配置。
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// 发 LOGIN。密码按 IMAP 引号规则转义。
    pub async fn login(&mut self) -> Result<(), MailError> {
        let line = format!(
            "LOGIN {} {}",
            quote(&self.cfg.username),
            quote(&self.cfg.password)
        );
        self.command(&line).await.map(|_| ())
    }

    /// 发 CAPABILITY，返回未标记响应行（Go 客户端没有此方法；供外部探测能力用）。
    pub async fn capability(&mut self) -> Result<Vec<String>, MailError> {
        self.command("CAPABILITY").await
    }

    /// 选文件夹，返回 EXISTS 数量（拿不到就是 0）。
    pub async fn select(&mut self) -> Result<i64, MailError> {
        let box_name = if self.cfg.mailbox.is_empty() {
            "INBOX".to_string()
        } else {
            self.cfg.mailbox.clone()
        };
        let lines = self
            .command(&format!("SELECT {}", quote(&box_name)))
            .await?;
        let mut count = 0;
        for l in &lines {
            if let Some(n) = parse_exists(l) {
                count = n;
            }
        }
        Ok(count)
    }

    /// 拉最新的 n 封（按序号从大到小取，返回时按时间升序）。n <= 0 → 20。
    pub async fn fetch_recent(&mut self, n: i64) -> Result<Vec<Message>, MailError> {
        let n = if n <= 0 { 20 } else { n };
        let total = self.select().await?;
        if total == 0 {
            return Ok(Vec::new());
        }
        let from = (total - n + 1).max(1);
        let raw = self.fetch_range(from, total).await?;
        let mut out: Vec<Message> = raw.iter().map(|r| parse_message(r.seq, &r.body)).collect();
        // IMAP 按序号返回（旧→新），这里再按日期兜底排一次（稳定排序），跨服务器更稳。
        out.sort_by(|a, b| {
            if a.date_unix != 0 && b.date_unix != 0 {
                a.date_unix.cmp(&b.date_unix)
            } else {
                a.seq.cmp(&b.seq)
            }
        });
        Ok(out)
    }

    /// 尽量礼貌地断开；连接已经坏了也不报错。
    pub async fn logout(&mut self) {
        if self.rd.is_none() {
            return;
        }
        let _ = self.command("LOGOUT").await;
        self.close();
    }

    /// 直接关连接（错误路径用）。
    pub fn close(&mut self) {
        // 丢弃 BufReader 即丢弃底层 TcpStream/TlsStream，socket 随之关闭。
        self.rd = None;
    }

    async fn fetch_range(&mut self, from: i64, to: i64) -> Result<Vec<RawMessage>, MailError> {
        let tag = self.next_tag();
        let cmd = format!("{tag} FETCH {from}:{to} (RFC822)\r\n");
        self.write(&cmd).await?;
        let mut out = Vec::new();
        loop {
            let line = self.read_line().await?;
            if line.starts_with(&format!("{tag} ")) {
                let upper = line.to_ascii_uppercase();
                if upper.contains(" OK") {
                    return Ok(out);
                }
                return Err(MailError::FetchFailed(truncate(&line, 200)));
            }
            // 一行里可能带字面量：* 1 FETCH (RFC822 {1234}
            if let Some(size) = trailing_literal(&line) {
                let seq = first_seq(&line);
                let mut buf = vec![0u8; size];
                let rd = self.rd.as_mut().ok_or(MailError::Closed)?;
                let r = tokio::time::timeout(self.timeout, rd.read_exact(&mut buf)).await;
                match r {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        return Err(MailError::Literal {
                            size,
                            detail: e.to_string(),
                        });
                    }
                    Err(_) => {
                        return Err(MailError::Literal {
                            size,
                            detail: "deadline exceeded".into(),
                        });
                    }
                }
                out.push(RawMessage { seq, body: buf });
                // 字面量之后紧跟着 ")" + CRLF，下一轮 read_line 自然吃掉
            }
        }
    }

    /// 发一条已带标签之外的命令文本（如 `LOGIN "u" "p"`），收集未标记响应直到 `tag OK`。
    async fn command(&mut self, body: &str) -> Result<Vec<String>, MailError> {
        let tag = self.next_tag();
        let line = format!("{tag} {body}");
        self.write(&format!("{line}\r\n")).await?;
        let mut lines = Vec::new();
        loop {
            let l = self.read_line().await?;
            if l.starts_with(&format!("{tag} ")) {
                let up = l.to_ascii_uppercase();
                if up.contains(" OK") {
                    return Ok(lines);
                }
                return Err(MailError::CommandRejected(truncate(&l, 200)));
            }
            lines.push(l);
        }
    }

    /// 公开的命令入口（测试与上层诊断用）：发送原始命令文本，返回未标记响应行。
    pub async fn send_raw(&mut self, body: &str) -> Result<Vec<String>, MailError> {
        self.command(body).await
    }

    fn next_tag(&mut self) -> String {
        self.tag_seq += 1;
        format!("A{}", self.tag_seq)
    }

    async fn write(&mut self, s: &str) -> Result<(), MailError> {
        let rd = self.rd.as_mut().ok_or(MailError::Closed)?;
        match tokio::time::timeout(self.timeout, rd.get_mut().write_all(s.as_bytes())).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(MailError::Io(e)),
            Err(_) => Err(MailError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "deadline exceeded",
            ))),
        }
    }

    async fn read_line(&mut self) -> Result<String, MailError> {
        let rd = self.rd.as_mut().ok_or(MailError::Closed)?;
        let mut buf = Vec::new();
        let r = tokio::time::timeout(self.timeout, rd.read_until(b'\n', &mut buf)).await;
        match r {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return Err(MailError::Io(e)),
            Err(_) => {
                return Err(MailError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "deadline exceeded",
                )));
            }
        }
        if buf.is_empty() || buf.last() != Some(&b'\n') {
            return Err(MailError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "EOF",
            )));
        }
        let s = String::from_utf8_lossy(&buf).into_owned();
        Ok(s.trim_end_matches(['\r', '\n']).to_string())
    }
}

struct RawMessage {
    seq: i64,
    body: Vec<u8>,
}

/// 建立连接并读掉 greeting（不自动登录）。`timeout` 为 0 时用 15s。
pub async fn dial(cfg: Config, timeout: Duration) -> Result<Client, MailError> {
    let timeout = if timeout.is_zero() {
        DEFAULT_TIMEOUT
    } else {
        timeout
    };
    let addr = cfg.addr();
    let conn = connect(&cfg, &addr, timeout).await?;
    let mut client = Client {
        rd: Some(BufReader::new(conn)),
        cfg,
        tag_seq: 0,
        timeout,
    };
    // greeting：* OK ...
    let line = match client.read_line().await {
        Ok(l) => l,
        Err(e) => {
            client.close();
            return Err(MailError::Greeting(e.to_string()));
        }
    };
    if !is_untagged(&line) {
        client.close();
        return Err(MailError::NotImap(truncate(&line, 80)));
    }
    Ok(client)
}

async fn connect(cfg: &Config, addr: &str, timeout: Duration) -> Result<Conn, MailError> {
    let err = |e: String| MailError::Dial {
        addr: addr.to_string(),
        detail: e,
    };
    if cfg.tls {
        let tcp = match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(err(e.to_string())),
            Err(_) => return Err(err("dial tcp: i/o timeout".into())),
        };
        let _ = tcp.set_nodelay(true);
        let config = tls_config(&cfg.host, cfg.insecure);
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(cfg.host.clone())
            .map_err(|e| err(format!("invalid server name: {e}")))?;
        let connector = tokio_rustls::TlsConnector::from(config);
        let tls = match tokio::time::timeout(timeout, connector.connect(name, tcp)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(err(e.to_string())),
            Err(_) => return Err(err("tls handshake timeout".into())),
        };
        Ok(Conn::Tls(Box::new(tls)))
    } else {
        match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
            Ok(Ok(s)) => Ok(Conn::Plain(s)),
            Ok(Err(e)) => Err(err(e.to_string())),
            Err(_) => Err(err("dial tcp: i/o timeout".into())),
        }
    }
}

#[allow(deprecated)] // ring::default_provider 带 post-quantum 警告；本 crate 只启用 ring
fn provider() -> Arc<tokio_rustls::rustls::crypto::CryptoProvider> {
    Arc::new(tokio_rustls::rustls::crypto::ring::default_provider())
}

/// 构造 TLS 客户端配置：TLS1.2+；`insecure=true` 时用 [`NoVerify`] 跳过证书校验（对应 Go `InsecureSkipVerify`）。
fn tls_config(host: &str, insecure: bool) -> Arc<tokio_rustls::rustls::ClientConfig> {
    use tokio_rustls::rustls::version::{TLS12, TLS13};
    if insecure {
        static INSECURE: OnceLock<tokio_rustls::rustls::ClientConfig> = OnceLock::new();
        // 配置与 host 无关（跳过校验后 SNI 仍由 connect(name) 决定），进程内缓存一份。
        let _ = host;
        let cfg = INSECURE.get_or_init(|| {
            let b = tokio_rustls::rustls::ClientConfig::builder_with_provider(provider())
                .with_protocol_versions(&[&TLS12, &TLS13])
                .unwrap_or_else(|_| unreachable_builder());
            b.dangerous()
                .with_custom_certificate_verifier(Arc::new(NoVerify))
                .with_no_client_auth()
        });
        return Arc::new(cfg.clone());
    }
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let b = tokio_rustls::rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&TLS12, &TLS13])
        .unwrap_or_else(|_| unreachable_builder());
    Arc::new(b.with_root_certificates(roots).with_no_client_auth())
}

#[allow(deprecated)]
fn unreachable_builder() -> tokio_rustls::rustls::ConfigBuilder<
    tokio_rustls::rustls::ClientConfig,
    tokio_rustls::rustls::WantsVerifier,
> {
    // ring provider 必然支持 TLS1.2/1.3；仅为不使用 unwrap 而写（库代码禁 unwrap）。
    tokio_rustls::rustls::ClientConfig::builder()
}

/// 跳过证书校验的 verifier（Go `InsecureSkipVerify: true`）：
/// `verify_server_cert` 直接返回 Ok；握手签名校验仍委托 rustls 的 webpki 验证算法（校验的是
/// "对方持有证书私钥"，不是信任链），与 Go 在 InsecureSkipVerify 下的行为一致。
#[derive(Debug)]
pub struct NoVerify;

impl tokio_rustls::rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &tokio_rustls::rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[tokio_rustls::rustls::pki_types::CertificateDer<'_>],
        _server_name: &tokio_rustls::rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: tokio_rustls::rustls::pki_types::UnixTime,
    ) -> Result<tokio_rustls::rustls::client::danger::ServerCertVerified, tokio_rustls::rustls::Error>
    {
        Ok(tokio_rustls::rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &tokio_rustls::rustls::pki_types::CertificateDer<'_>,
        dss: &tokio_rustls::rustls::DigitallySignedStruct,
    ) -> Result<
        tokio_rustls::rustls::client::danger::HandshakeSignatureValid,
        tokio_rustls::rustls::Error,
    > {
        let p = provider();
        tokio_rustls::rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &p.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &tokio_rustls::rustls::pki_types::CertificateDer<'_>,
        dss: &tokio_rustls::rustls::DigitallySignedStruct,
    ) -> Result<
        tokio_rustls::rustls::client::danger::HandshakeSignatureValid,
        tokio_rustls::rustls::Error,
    > {
        let p = provider();
        tokio_rustls::rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &p.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<tokio_rustls::rustls::SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn is_untagged(l: &str) -> bool {
    l.starts_with("* ")
}

fn parse_exists(l: &str) -> Option<i64> {
    // * 3 EXISTS
    let f: Vec<&str> = l.split_whitespace().collect();
    if f.len() >= 3 && f[f.len() - 1].eq_ignore_ascii_case("EXISTS") {
        return f[f.len() - 2].parse::<i64>().ok();
    }
    None
}

/// 判断一行是否以 `{N}` 结尾（IMAP 字面量起点）。
fn trailing_literal(l: &str) -> Option<usize> {
    let s = l.trim();
    if !s.ends_with('}') {
        return None;
    }
    let i = s.rfind('{')?;
    let n = s[i + 1..s.len() - 1].parse::<i64>().ok()?;
    usize::try_from(n).ok()
}

/// 从 `* 3 FETCH (...` 里取序号。
fn first_seq(l: &str) -> i64 {
    let f: Vec<&str> = l.split_whitespace().collect();
    if f.len() >= 2 {
        f[1].parse::<i64>().unwrap_or(0)
    } else {
        0
    }
}

/// 把字符串包成 IMAP quoted string（转义 `\` 与 `"`）。
#[must_use]
pub fn quote(s: &str) -> String {
    let s = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{s}\"")
}

/// 按 Unicode 标量截断到 n 个，超出加 `…`（Go `truncate`）。
fn truncate(s: &str, n: usize) -> String {
    let r: Vec<char> = s.chars().collect();
    if r.len() <= n {
        s.to_string()
    } else {
        format!("{}…", r[..n].iter().collect::<String>())
    }
}

// ---- 解析 ----

/// 把 RFC822 原文解析成 [`Message`]。
///
/// 正文优先级：text/plain > text/html（HTML 去标签）。多段邮件递归找第一个可读段。
#[must_use]
pub fn parse_message(seq: i64, raw: &[u8]) -> Message {
    let mut m = Message {
        seq,
        size: raw.len() as i64,
        ..Message::default()
    };
    let (head, body) = match split_header_body(raw) {
        Ok(v) => v,
        Err(e) => {
            // 解析失败也要给出可用信息（至少能拿去跑正则）
            m.body = String::from_utf8_lossy(raw).into_owned();
            m.subject = format!("(解析失败: {e})");
            m.snippet = snippet(&m.body, 160);
            return m;
        }
    };
    let headers = parse_headers(head);
    m.subject = decode_header(&header_get(&headers, "Subject"));
    let from_raw = header_get(&headers, "From");
    match address_list(&from_raw) {
        Some(a) if !a.is_empty() => m.from = a[0].clone(),
        _ => m.from = from_raw,
    }
    let to_raw = header_get(&headers, "To");
    match address_list(&to_raw) {
        Some(a) => m.to = a.join(", "),
        None => m.to = to_raw,
    }
    let d = header_get(&headers, "Date");
    if !d.is_empty() {
        match parse_rfc2822(&d) {
            Some((rfc3339, ms)) => {
                m.date = rfc3339;
                m.date_unix = ms;
            }
            None => m.date = d,
        }
    }
    let ct = header_get(&headers, "Content-Type");
    let h = HeaderLookup(&headers);
    m.body = extract_body(&h, &ct, body);
    m.snippet = snippet(&m.body, 160);
    m
}

/// 头/体分界：第一个空行（`\r\n\r\n` 或 `\n\n`）。找不到空行则整段都是头、体为空。
fn split_header_body(raw: &[u8]) -> Result<(&[u8], &[u8]), String> {
    if raw.is_empty() {
        return Err("EOF".into());
    }
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\n' {
            // 看下一行是否为空
            if i + 1 < raw.len() && raw[i + 1] == b'\n' {
                return Ok((&raw[..i], &raw[i + 2..]));
            }
            if i + 2 < raw.len() && raw[i + 1] == b'\r' && raw[i + 2] == b'\n' {
                return Ok((&raw[..i], &raw[i + 3..]));
            }
        }
        i += 1;
    }
    // 没有空行结尾：Go net/mail.ReadMessage 视为截断的头并报错（调用方走"解析失败"回退路径）。
    Err("unexpected EOF".into())
}

/// 解析头部为 (小写名, 值) 列表；折行（以空格/Tab 开头）接到上一项。
fn parse_headers(head: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(head);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        if !valid_header_key(&key) {
            continue;
        }
        out.push((key, v.trim().to_string()));
    }
    out
}

fn valid_header_key(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(|b| (33..=126).contains(&b) && b != b':')
}

fn header_get(h: &[(String, String)], name: &str) -> String {
    let key = name.to_ascii_lowercase();
    h.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

struct HeaderLookup<'a>(&'a [(String, String)]);

impl HeaderLookup<'_> {
    fn get(&self, name: &str) -> String {
        header_get(self.0, name)
    }
}

/// 解析 RFC 5322 地址列表；失败（如组语法/空值）返回 None（Go `AddressList` 报错时回退原头）。
fn address_list(raw: &str) -> Option<Vec<String>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for part in split_top_level(s, ',') {
        let p = part.trim();
        if p.is_empty() {
            return None;
        }
        out.push(normalize_address(p)?);
    }
    Some(out)
}

/// 把 `Name <addr@x>` 归一成 Go `(&mail.Address).String()` 的形状：
/// 有 display name → `Name <addr>`（非 ASCII 名称按 RFC 2047 编码）；裸地址 → 原样。
fn normalize_address(p: &str) -> Option<String> {
    let (name, addr) = match (p.rfind('<'), p.rfind('>')) {
        (Some(lt), Some(gt)) if gt > lt => {
            let name = p[..lt].trim().trim_matches('"').to_string();
            let addr = p[lt + 1..gt].trim();
            if addr.is_empty() || addr.contains(char::is_whitespace) {
                return None;
            }
            (name, addr)
        }
        _ => {
            if p.contains(char::is_whitespace) || !p.contains('@') {
                return None;
            }
            (String::new(), p)
        }
    };
    if name.is_empty() {
        return Some(addr.to_string());
    }
    let name = decode_header(&name);
    if name.is_ascii() {
        if name.bytes().any(|b| b"()<>@,;:\\\".[]".contains(&b)) {
            Some(format!(
                "\"{}\" <{addr}>",
                name.replace('\\', "\\\\").replace('"', "\\\"")
            ))
        } else {
            Some(format!("{name} <{addr}>"))
        }
    } else {
        Some(format!(
            "=?UTF-8?B?{}?= <{addr}>",
            B64.encode(name.as_bytes())
        ))
    }
}

/// 按顶层分隔符切分（跳过双引号字符串与尖括号对）。
fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut esc = false;
    let mut angle = 0i32;
    for c in s.chars() {
        if esc {
            cur.push(c);
            esc = false;
            continue;
        }
        if c == '\\' && in_quote {
            cur.push(c);
            esc = true;
            continue;
        }
        if c == '"' && angle == 0 {
            in_quote = !in_quote;
            cur.push(c);
            continue;
        }
        if !in_quote {
            if c == '<' {
                angle += 1;
            } else if c == '>' && angle > 0 {
                angle -= 1;
            }
        }
        if c == sep && !in_quote && angle == 0 {
            out.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
    }
    out.push(cur);
    out
}

/// 解析 RFC 2822/1123 日期，输出 (RFC3339 字符串, unix 毫秒)。
fn parse_rfc2822(d: &str) -> Option<(String, i64)> {
    let t = chrono::DateTime::parse_from_rfc2822(d).ok()?;
    Some((t.to_rfc3339(), t.timestamp_millis()))
}

/// 解 MIME 编码的头（RFC 2047 `=?charset?B/Q?...?=`）。解码失败时原样返回。
#[must_use]
pub fn decode_header(s: &str) -> String {
    if s.is_empty() || !s.contains("=?") {
        return s.to_string();
    }
    match decode_words(s) {
        Some(v) => v,
        None => s.to_string(),
    }
}

fn decode_words(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    let mut last_was_word = false;
    while let Some(pos) = rest.find("=?") {
        let mut between = &rest[..pos];
        let after = &rest[pos..];
        // 结构：`=?charset?enc?text?=`；text 里不会出现 `?`，但可以以 `=` 开头（Q 编码），
        // 所以不能直接找第一个 `?=`（`?Q?=E9` 会误命中），必须先跳过 charset 与 encoding 两段。
        let Some(end) = encoded_word_end(after) else {
            // 后面没有闭合的编码字：整段原样
            out.push_str(rest);
            return Some(out);
        };
        let token = &after[..end];
        let Some(decoded) = decode_one_word(token) else {
            out.push_str(&rest[..pos + end]);
            rest = &rest[pos + end..];
            last_was_word = false;
            continue;
        };
        // RFC 2047: 相邻编码字之间的线性空白忽略
        if last_was_word && between.bytes().all(|b| b == b' ' || b == b'\t') {
            between = "";
        }
        out.push_str(between);
        out.push_str(&decoded);
        rest = &rest[pos + end..];
        last_was_word = true;
    }
    out.push_str(rest);
    Some(out)
}

/// 返回从 `s`（以 `=?` 开头）起一个完整编码字的结束偏移（含结尾 `?=`）；不完整/非法返回 None。
fn encoded_word_end(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 8 || &b[..2] != b"=?" {
        return None;
    }
    let q1 = b[2..].iter().position(|&c| c == b'?')? + 2;
    let q2 = b[q1 + 1..].iter().position(|&c| c == b'?')? + q1 + 1;
    // charset 与 enc 都不能为空
    if q1 == 2 || q2 == q1 + 1 {
        return None;
    }
    let mut i = q2 + 1;
    while i + 1 < b.len() {
        if b[i] == b'?' && b[i + 1] == b'=' {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

fn decode_one_word(tok: &str) -> Option<String> {
    // =?charset?enc?text?=
    let inner = tok.strip_prefix("=?")?.strip_suffix("?=")?;
    let mut parts = inner.splitn(3, '?');
    let charset = parts.next()?;
    let enc = parts.next()?;
    let text = parts.next()?;
    if charset.is_empty() || text.contains('?') {
        return None;
    }
    let bytes = match enc.to_ascii_uppercase().as_str() {
        "B" => B64.decode(text).ok()?,
        "Q" => {
            let mut v = Vec::with_capacity(text.len());
            let b = text.as_bytes();
            let mut i = 0;
            while i < b.len() {
                match b[i] {
                    b'_' => {
                        v.push(b' ');
                        i += 1;
                    }
                    b'=' if i + 2 < b.len() => {
                        let h = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
                        v.push(u8::from_str_radix(h, 16).ok()?);
                        i += 3;
                    }
                    c => {
                        v.push(c);
                        i += 1;
                    }
                }
            }
            v
        }
        _ => return None,
    };
    // 只支持 UTF-8 / ASCII 及其别名；其它字符集按 UTF-8 有损解码。
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// 解析 `Content-Type`，返回 (小写媒体类型, 参数表)。无 `type/subtype` 时回退 `text/plain`。
fn parse_media_type(ct: &str) -> Option<(String, Vec<(String, String)>)> {
    let ct = ct.trim();
    if ct.is_empty() {
        return None;
    }
    let mut parts = split_top_level(ct, ';').into_iter();
    let mt = parts.next()?.trim().to_ascii_lowercase();
    if !mt.contains('/') {
        return None;
    }
    let mut params = Vec::new();
    for p in parts {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let Some((k, v)) = p.split_once('=') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        let v = if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
            // 引号内的反斜杠转义
            let mut out = String::new();
            let mut esc = false;
            for c in v[1..v.len() - 1].chars() {
                if esc {
                    out.push(c);
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else {
                    out.push(c);
                }
            }
            out
        } else {
            v.to_string()
        };
        params.push((k, v));
    }
    Some((mt, params))
}

fn param_get(params: &[(String, String)], key: &str) -> Option<String> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

/// 递归取可读正文（Go `extractBody`）。
fn extract_body(h: &HeaderLookup<'_>, ctype: &str, body: &[u8]) -> String {
    let parsed = parse_media_type(ctype);
    let (mt, params) = match parsed {
        Some((mt, p)) if !mt.is_empty() => (mt, p),
        _ => ("text/plain".to_string(), Vec::new()),
    };
    if mt.starts_with("multipart/") {
        let Some(boundary) = param_get(&params, "boundary").filter(|b| !b.is_empty()) else {
            return String::new();
        };
        let parts = split_multipart(body, &boundary);
        let mut plain = String::new();
        let mut html = String::new();
        for p in parts {
            let (phead, pbody) = split_header_body(&p).unwrap_or((&[], &[]));
            let ph = parse_headers(phead);
            let pct = header_get(&ph, "Content-Type");
            let look = HeaderLookup(&ph);
            let sub = extract_body(&look, &pct, pbody);
            let sub_mt = parse_media_type(&pct).map(|(m, _)| m).unwrap_or_default();
            if sub_mt.starts_with("text/html") && html.is_empty() {
                html = sub;
            } else if plain.is_empty() && !sub.is_empty() {
                plain = sub;
            }
        }
        if !plain.is_empty() {
            return plain;
        }
        return html_to_text(&html);
    }
    if mt.starts_with("text/html") {
        return html_to_text(&decode_transfer(h, body));
    }
    if mt.starts_with("text/") {
        return decode_transfer(h, body);
    }
    // 附件（image/png 之类）不读
    String::new()
}

/// 按 boundary 切 multipart 正文。分隔行形如 `--boundary`（可带尾随空白）；结束行 `--boundary--`。
fn split_multipart(body: &[u8], boundary: &str) -> Vec<Vec<u8>> {
    let delim = format!("--{boundary}");
    let close = format!("--{boundary}--");
    let db = delim.as_bytes();
    let cb = close.as_bytes();
    // 逐行扫描，记录每个分隔行的起始偏移
    let mut marks: Vec<(usize, usize, bool)> = Vec::new(); // (行首, 行尾(不含换行), is_close)
    let mut i = 0;
    let mut line_start = 0;
    while i <= body.len() {
        let at_end = i == body.len();
        if at_end || body[i] == b'\n' {
            let mut line_end = i;
            if line_end > line_start && body[line_end - 1] == b'\r' {
                line_end -= 1;
            }
            let line = &body[line_start..line_end];
            let trimmed = trim_ascii_end(line);
            if trimmed == cb || trimmed == db {
                marks.push((line_start, i + usize::from(!at_end), trimmed == cb));
            }
            if at_end {
                break;
            }
            line_start = i + 1;
        }
        i += 1;
    }
    let mut out = Vec::new();
    for w in marks.windows(2) {
        let (_, start, is_close) = w[0];
        let (next_start, _, _) = w[1];
        if is_close {
            continue;
        }
        if next_start >= start {
            // 分隔行之前的 CRLF/LF 属于边界标记，不属于正文（Go multipart 同样剥掉）
            let mut seg = &body[start..next_start];
            if seg.ends_with(b"\r\n") {
                seg = &seg[..seg.len() - 2];
            } else if seg.ends_with(b"\n") {
                seg = &seg[..seg.len() - 1];
            }
            out.push(seg.to_vec());
        }
    }
    out
}

fn trim_ascii_end(mut b: &[u8]) -> &[u8] {
    while let Some(&last) = b.last() {
        if last == b' ' || last == b'\t' {
            b = &b[..b.len() - 1];
        } else {
            break;
        }
    }
    b
}

/// 处理 base64 / quoted-printable / 7bit，解完按 UTF-8 有损转字符串。上限 1 MiB（Go `LimitReader(rd, 1<<20)`）。
fn decode_transfer(h: &HeaderLookup<'_>, body: &[u8]) -> String {
    let enc = h
        .get("Content-Transfer-Encoding")
        .trim()
        .to_ascii_lowercase();
    let decoded: Vec<u8> = match enc.as_str() {
        "base64" => {
            let clean: Vec<u8> = body
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            // Go 的 base64.NewDecoder 遇非法字符即停：这里同样取可解码的最长前缀。
            let mut out = Vec::new();
            let mut chunk = [0u8; 4];
            let mut n = 0;
            for b in clean {
                if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=') {
                    break;
                }
                chunk[n] = b;
                n += 1;
                if n == 4 {
                    if let Ok(v) = B64.decode(&chunk[..4]) {
                        out.extend_from_slice(&v);
                    }
                    n = 0;
                }
            }
            // 末尾不足 4 字节：Go 的 Decoder 会忽略（不产生输出），这里同样不产出。
            out
        }
        "quoted-printable" => decode_qp(body),
        _ => body.to_vec(),
    };
    String::from_utf8_lossy(&decoded[..decoded.len().min(1 << 20)]).into_owned()
}

/// quoted-printable 解码：`=XX` 十六进制、`=\r\n`/`=\n` 软换行；其余原样。
fn decode_qp(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let b = body[i];
        if b == b'=' {
            if i + 1 < body.len() && body[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < body.len() && body[i + 1] == b'\r' && body[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            // 传输中可能在 soft break 的 `=` 后有尾随空白：`=` + 若干空格/Tab + CRLF
            let mut j = i + 1;
            while j < body.len() && (body[j] == b' ' || body[j] == b'\t') {
                j += 1;
            }
            if j < body.len() && (body[j] == b'\r' || body[j] == b'\n') {
                i = j;
                if i < body.len() && body[i] == b'\r' {
                    i += 1;
                }
                if i < body.len() && body[i] == b'\n' {
                    i += 1;
                }
                continue;
            }
            if i + 2 < body.len() {
                let hi = (body[i + 1] as char).to_digit(16);
                let lo = (body[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push(((hi << 4) | lo) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(b'=');
            i += 1;
            continue;
        }
        out.push(b);
        i += 1;
    }
    out
}

fn re_tag() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<[^>]*>").ok()).as_ref()
}
fn re_script() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").ok())
        .as_ref()
}
fn re_spaces() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[ \t\r\f\x0b]+").ok())
        .as_ref()
}
fn re_nl() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").ok()).as_ref()
}

/// 粗暴去标签（只为了拿验证码，不做完整 HTML 解析）。
#[must_use]
pub fn html_to_text(s: &str) -> String {
    let mut s = match re_script() {
        Some(re) => re.replace_all(s, " ").into_owned(),
        None => s.to_string(),
    };
    s = s
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</p>", "\n");
    if let Some(re) = re_tag() {
        s = re.replace_all(&s, " ").into_owned();
    }
    s = html_unescape(&s);
    if let Some(re) = re_spaces() {
        s = re.replace_all(&s, " ").into_owned();
    }
    if let Some(re) = re_nl() {
        s = re.replace_all(&s, "\n\n").into_owned();
    }
    s.trim().to_string()
}

fn html_unescape(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// 压空白到单空格并截断到 n 个字符（Go `snippet`）。
#[must_use]
pub fn snippet(s: &str, n: usize) -> String {
    let joined: Vec<&str> = s.split_whitespace().collect();
    let s = joined.join(" ");
    truncate(&s, n)
}

// ---- 验证码提取 ----

/// 内置模式：先找"验证码/verification code"附近的 4–8 位数字或字母数字，再退化成裸数字。顺序即优先级。
pub const BUILTIN_PATTERNS: [&str; 4] = [
    r"(?i)(?:验证码|校验码|动态码|verification\s*code|your\s*code|code)[^0-9A-Za-z]{0,12}([0-9]{4,8})",
    r"(?i)(?:验证码|校验码|verification\s*code|code)[^0-9A-Za-z]{0,12}([A-Z0-9]{4,8})",
    r"\b([0-9]{6})\b",
    r"\b([0-9]{4,8})\b",
];

/// 内置模式的标签（进入 `Extraction::pattern`）。
pub const BUILTIN_LABELS: [&str; 4] = [
    "builtin:验证码附近数字",
    "builtin:验证码附近字母数字",
    "builtin:6位数字",
    "builtin:4-8位数字",
];

/// 内置模式列表（供调用方枚举）。
#[must_use]
pub fn builtin_patterns() -> &'static [&'static str; 4] {
    &BUILTIN_PATTERNS
}

/// 验证码提取参数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractOptions {
    /// 非空时只在这些邮件里找（子串匹配，不区分大小写）。
    #[serde(default)]
    pub subject: String,
    /// 自定义正则；为空时用内置的验证码模式。
    #[serde(default)]
    pub pattern: String,
    /// 最多扫描几封（0 = 全部）。
    #[serde(default)]
    pub limit: i64,
}

/// 一次提取结果（json 键与 Go `mail.Extraction` 一致）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extraction {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub pattern: String,
    /// 命中邮件的 seq。
    #[serde(default)]
    pub message: i64,
    /// 命中邮件的主题。
    #[serde(default)]
    pub subject: String,
    /// 发件人。
    #[serde(default)]
    pub from: String,
    /// 命中的整段原文（截断）。
    #[serde(default)]
    pub matched: String,
    /// body | subject。
    #[serde(default, rename = "fromWhere")]
    pub from_where: String,
}

/// 从一批邮件里找第一个验证码。
///
/// 顺序：按邮件从新到旧（调用方传入的列表已按时间升序，这里倒着遍历），
/// 每封先看正文再退到主题 —— 验证码通常在正文，但有些站只在主题里放。
pub fn extract_code(msgs: &[Message], opt: &ExtractOptions) -> Result<Extraction, MailError> {
    let custom = !opt.pattern.trim().is_empty();
    let (pats, labels): (Vec<&str>, Vec<&str>) = if custom {
        (vec![opt.pattern.as_str()], vec!["custom"])
    } else {
        (BUILTIN_PATTERNS.to_vec(), BUILTIN_LABELS.to_vec())
    };
    let mut compiled = Vec::with_capacity(pats.len());
    for p in &pats {
        let re = Regex::new(p).map_err(|e| MailError::BadRegex(e.to_string()))?;
        compiled.push(re);
    }

    let want = opt.subject.trim().to_lowercase();
    let mut scanned: i64 = 0;
    for m in msgs.iter().rev() {
        if !want.is_empty() && !m.subject.to_lowercase().contains(&want) {
            continue;
        }
        if opt.limit > 0 && scanned >= opt.limit {
            break;
        }
        scanned += 1;
        for (pi, re) in compiled.iter().enumerate() {
            if let Some(c) = re.captures(&m.body)
                && let Some(code) = c.get(1)
            {
                let whole = c.get(0).map_or("", |x| x.as_str());
                return Ok(Extraction {
                    code: code.as_str().to_string(),
                    pattern: labels[pi].to_string(),
                    message: m.seq,
                    subject: m.subject.clone(),
                    from: m.from.clone(),
                    matched: snippet(whole, 80),
                    from_where: "body".into(),
                });
            }
            if let Some(c) = re.captures(&m.subject)
                && let Some(code) = c.get(1)
            {
                return Ok(Extraction {
                    code: code.as_str().to_string(),
                    pattern: labels[pi].to_string(),
                    message: m.seq,
                    subject: m.subject.clone(),
                    from: m.from.clone(),
                    matched: snippet(&m.subject, 80),
                    from_where: "subject".into(),
                });
            }
        }
    }
    Err(MailError::CodeNotFound(
        usize::try_from(scanned).unwrap_or(usize::MAX),
    ))
}

/// "从一段文本里抠出第一个像验证码的数字"（mock 服务器与测试用，Go `QuickCode`）。
#[must_use]
pub fn quick_code(text: &str) -> String {
    for p in BUILTIN_PATTERNS {
        if let Ok(re) = Regex::new(p)
            && let Some(c) = re.captures(text)
            && let Some(code) = c.get(1)
        {
            return code.as_str().to_string();
        }
    }
    static DIGITS: OnceLock<Option<Regex>> = OnceLock::new();
    let re = DIGITS.get_or_init(|| Regex::new(r"\b\d{4,8}\b").ok());
    re.as_ref()
        .and_then(|r| r.find(text))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

/// 当前 unix 毫秒（供测试/上层用）。
#[must_use]
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 检查端口是否在合法范围（公开给 mock 用）。
#[must_use]
pub fn is_valid_port(port: i64) -> bool {
    (1..=65535).contains(&port)
}

/// 把一个 `TcpStream` 包装成明文 Conn（mock/mailmock 的回环场景用）。
pub fn plain_conn(s: StdTcpStream) -> std::io::Result<TcpStream> {
    s.set_nonblocking(true)?;
    TcpStream::from_std(s)
}
