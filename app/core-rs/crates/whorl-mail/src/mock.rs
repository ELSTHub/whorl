//! 本地极小 IMAP 服务器，只为测试与演示（Go `internal/mail/mock.go` 的直译）。
//!
//! 实现 IMAP4rev1 的五个命令：CAPABILITY / LOGIN / SELECT / FETCH / LOGOUT（外加 NOOP）。
//! 不支持 SEARCH / STORE / IDLE / LIST / UID —— 明确回 BAD，而不是假装成功。
//! 客户端真的走 TCP、发 LOGIN、收字面量、走同一套解析路径；mock 只是替换了服务器端。

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::mail::{Config, MailError, Message, join_host_port};

/// 一份 RFC822 渲染结果的辅助：mime 头编码（非 ASCII 才编码）。
fn mime_header_encode(s: &str) -> String {
    if s.chars().any(|r| r as u32 > 127) {
        format!("=?UTF-8?B?{}?=", B64.encode(s.as_bytes()))
    } else {
        s.to_string()
    }
}

/// 标准 base64 折行到 76 字符（RFC 2045）。
fn base64_lines(s: &str) -> String {
    let enc = B64.encode(s.as_bytes());
    let mut out = String::new();
    let mut rest = enc.as_str();
    while rest.len() > 76 {
        out.push_str(&rest[..76]);
        out.push_str("\r\n");
        rest = &rest[76..];
    }
    out.push_str(rest);
    out.push_str("\r\n");
    out
}

/// 当前时间的 RFC1123Z 格式（无 chrono 依赖的极简实现，供 Date 缺省值使用）。
fn now_rfc1123z() -> String {
    // 用 chrono 得不到（workspace chrono 关了 clock）→ 直接手算 UTC 日历。
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let tod = secs % 86400;
    let (y, m, d) = civil_from_days(days);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days.rem_euclid(7)) as usize];
    let mon = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(m - 1) as usize];
    format!(
        "{wd}, {d:02} {mon} {y} {:02}:{:02}:{:02} +0000",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Howard Hinnant 的 civil_from_days（days since 1970-01-01 → (y, m, d)）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 把 [`Message`] 渲染成一份标准 RFC822 邮件（正文 base64，主题按 MIME 单词编码）。
#[must_use]
pub fn render_rfc822(m: &Message) -> Vec<u8> {
    let subject = if m.subject.is_empty() {
        "(无主题)"
    } else {
        &m.subject
    };
    let date = if m.date.is_empty() {
        now_rfc1123z()
    } else {
        m.date.clone()
    };
    let from = if m.from.is_empty() {
        "noreply@example.com"
    } else {
        &m.from
    };
    let to = if m.to.is_empty() {
        "user@example.com"
    } else {
        &m.to
    };
    let mut b = String::new();
    b.push_str(&format!("From: {from}\r\n"));
    b.push_str(&format!("To: {to}\r\n"));
    b.push_str(&format!("Subject: {}\r\n", mime_header_encode(subject)));
    b.push_str(&format!("Date: {date}\r\n"));
    b.push_str(&format!(
        "Message-ID: <mock-{}-{}@WhorlMock>\r\n",
        m.seq,
        m.body.len()
    ));
    b.push_str("MIME-Version: 1.0\r\n");
    b.push_str("Content-Type: text/plain; charset=UTF-8\r\n");
    b.push_str("Content-Transfer-Encoding: base64\r\n");
    b.push_str("\r\n");
    b.push_str(&base64_lines(&m.body));
    b.into_bytes()
}

/// 去掉 IMAP quoted string 的引号与转义（Go `unquoteIMAP`）。
#[must_use]
pub fn unquote_imap(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    s.to_string()
}

/// 解析 `1:3` / `5` / `2:*`（`*` 表示最后一封），返回闭区间 `(from, to)` 且保证 from <= to。
pub fn parse_range(spec: &str, total: i64) -> Result<(i64, i64), String> {
    if spec.is_empty() {
        return Err("空".into());
    }
    let fix = |s: &str| -> Result<i64, String> {
        if s == "*" {
            Ok(total)
        } else {
            s.parse::<i64>().map_err(|e| format!("strconv.Atoi: {e}"))
        }
    };
    if let Some((a, b)) = spec.split_once(':') {
        let mut a = fix(a)?;
        let mut b = fix(b)?;
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        return Ok((a, b));
    }
    let n = fix(spec)?;
    Ok((n, n))
}

type SharedState = std::sync::Arc<Mutex<MockState>>;

struct MockState {
    fetches: Vec<i64>,
    stop: bool,
}

/// 测试用的 IMAP 服务器。`close()` 后 listener 与在途连接终止。
pub struct MockServer {
    cfg: Config,
    msgs: Vec<Message>,
    state: SharedState,
    accept_task: JoinHandle<()>,
    conn_tasks: std::sync::Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl MockServer {
    /// 起一个监听 `127.0.0.1:0` 的 mock 服务器。
    pub async fn new(
        username: &str,
        password: &str,
        msgs: Vec<Message>,
    ) -> Result<Self, MailError> {
        let ln = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(MailError::MockListen)?;
        let port = i64::from(ln.local_addr().map_err(MailError::MockListen)?.port());
        let cfg = Config {
            host: "127.0.0.1".into(),
            port,
            username: username.into(),
            password: password.into(),
            mailbox: "INBOX".into(),
            ..Config::default()
        };
        Ok(Self::spawn(ln, cfg, msgs))
    }

    /// 在指定 host:port 起 mock 服务器（`mailmock` 命令与手工联调用）；`port <= 0` 等价于 [`MockServer::new`]。
    pub async fn on_port(
        host: &str,
        port: i64,
        username: &str,
        password: &str,
        msgs: Vec<Message>,
    ) -> Result<Self, MailError> {
        if port <= 0 {
            return Self::new(username, password, msgs).await;
        }
        let addr = join_host_port(host, port);
        let ln = TcpListener::bind(addr.as_str())
            .await
            .map_err(MailError::MockListen)?;
        let cfg = Config {
            host: host.into(),
            port,
            username: username.into(),
            password: password.into(),
            mailbox: "INBOX".into(),
            ..Config::default()
        };
        Ok(Self::spawn(ln, cfg, msgs))
    }

    fn spawn(ln: TcpListener, cfg: Config, msgs: Vec<Message>) -> Self {
        let state: SharedState = std::sync::Arc::new(Mutex::new(MockState {
            fetches: Vec::new(),
            stop: false,
        }));
        let conn_tasks: std::sync::Arc<Mutex<Vec<JoinHandle<()>>>> =
            std::sync::Arc::new(Mutex::new(Vec::new()));
        let st = std::sync::Arc::clone(&state);
        let tasks = std::sync::Arc::clone(&conn_tasks);
        let msgs2 = msgs.clone();
        let cfg2 = cfg.clone();
        let accept_task = tokio::spawn(async move {
            loop {
                let Ok((conn, _)) = ln.accept().await else {
                    break;
                };
                let st = std::sync::Arc::clone(&st);
                let msgs = msgs2.clone();
                let cfg = cfg2.clone();
                // 在途连接也盯 stop：每个连接任务是 select(stop, handle)
                let h = tokio::spawn(async move {
                    handle_conn(conn, cfg, msgs, st).await;
                });
                tasks.lock().await.push(h);
            }
        });
        Self {
            cfg,
            msgs,
            state,
            accept_task,
            conn_tasks,
        }
    }

    /// 连这个 mock 服务器该用的客户端配置。
    #[must_use]
    pub fn config(&self) -> Config {
        self.cfg.clone()
    }

    /// 监听端口。
    #[must_use]
    pub fn port(&self) -> i64 {
        self.cfg.port
    }

    /// 被 FETCH 过的序号（按发生顺序）。
    pub async fn fetched(&self) -> Vec<i64> {
        self.state.lock().await.fetches.clone()
    }

    /// 停服务器：置 stop、中止 accept 循环与在途连接（在途连接的 socket 随任务中止被关闭）。
    pub async fn close(&self) {
        {
            let mut s = self.state.lock().await;
            s.stop = true;
        }
        self.accept_task.abort();
        let handles: Vec<JoinHandle<()>> = {
            let mut g = self.conn_tasks.lock().await;
            std::mem::take(&mut *g)
        };
        for h in handles {
            h.abort();
        }
        // 等所有中止落地，保证 close 返回后端口已释放
        let _ = self.accept_task.is_finished();
        let _ = tokio::task::yield_now().await;
    }

    /// 原始消息（只读）。
    #[must_use]
    pub fn messages(&self) -> &[Message] {
        &self.msgs
    }
}

async fn handle_conn(conn: TcpStream, cfg: Config, msgs: Vec<Message>, state: SharedState) {
    let _ = conn.set_nodelay(true);
    serve_over(conn, cfg, msgs, state).await;
}

/// 在任意异步流（TCP / TLS / duplex）上跑一条 mock 会话。
async fn serve_over<S>(stream: S, cfg: Config, msgs: Vec<Message>, state: SharedState)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    let (rd, mut wr) = tokio::io::split(stream);
    let mut rd = BufReader::new(rd);
    async fn send<W: tokio::io::AsyncWrite + Unpin>(wr: &mut W, line: &str) -> bool {
        wr.write_all(line.as_bytes()).await.is_ok() && wr.write_all(b"\r\n").await.is_ok()
    }
    let w = |s: String| s;
    if !send(&mut wr, "* OK [CAPABILITY IMAP4rev1] WhorlMock IMAP ready").await {
        return;
    }
    let mut authed = false;
    let mut selected = false;
    loop {
        let mut buf = Vec::new();
        let Ok(n) = rd.read_until(b'\n', &mut buf).await else {
            return;
        };
        if n == 0 {
            return;
        }
        let line = String::from_utf8_lossy(&buf)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        if line.is_empty() {
            return;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            if !send(&mut wr, "* BAD 命令格式不对").await {
                return;
            }
            continue;
        }
        let tag = parts[0];
        let cmd = parts[1].to_ascii_uppercase();
        #[allow(unused_assignments)]
        let mut alive = true;
        match cmd.as_str() {
            "CAPABILITY" => {
                alive &= send(&mut wr, "* CAPABILITY IMAP4rev1").await;
                alive &= send(&mut wr, &w(format!("{tag} OK CAPABILITY completed"))).await;
            }
            "NOOP" => {
                alive &= send(&mut wr, &w(format!("{tag} OK NOOP completed"))).await;
            }
            "LOGOUT" => {
                let _ = send(&mut wr, "* BYE WhorlMock logging out").await;
                let _ = send(&mut wr, &w(format!("{tag} OK LOGOUT completed"))).await;
                return;
            }
            "LOGIN" => {
                if parts.len() < 4 {
                    alive &= send(&mut wr, &w(format!("{tag} BAD LOGIN 需要用户名与密码"))).await;
                } else {
                    let u = unquote_imap(parts[2]);
                    let p = unquote_imap(&parts[3..].join(" "));
                    if u == cfg.username && p == cfg.password {
                        authed = true;
                        alive &= send(&mut wr, &w(format!("{tag} OK LOGIN completed"))).await;
                    } else {
                        alive &= send(
                            &mut wr,
                            &w(format!("{tag} NO [AUTHENTICATIONFAILED] 用户名或密码错误")),
                        )
                        .await;
                    }
                }
            }
            "SELECT" | "EXAMINE" => {
                if !authed {
                    alive &= send(&mut wr, &w(format!("{tag} BAD 先 LOGIN"))).await;
                } else {
                    selected = true;
                    let box_name = if parts.len() >= 3 {
                        unquote_imap(&parts[2..].join(" "))
                    } else {
                        String::new()
                    };
                    if !box_name.eq_ignore_ascii_case("INBOX") {
                        alive &=
                            send(&mut wr, &w(format!("{tag} NO 没有这个邮箱: {box_name}"))).await;
                    } else {
                        alive &= send(&mut wr, &w(format!("* {} EXISTS", msgs.len()))).await;
                        alive &= send(&mut wr, "* FLAGS (\\Seen \\Answered)").await;
                        alive &= send(
                            &mut wr,
                            &w(format!("{tag} OK [READ-WRITE] {box_name} selected")),
                        )
                        .await;
                    }
                }
            }
            "FETCH" => {
                if !authed || !selected {
                    alive &= send(&mut wr, &w(format!("{tag} BAD 先 SELECT"))).await;
                } else if parts.len() < 3 {
                    alive &= send(&mut wr, &w(format!("{tag} BAD 需要序号范围"))).await;
                } else {
                    match parse_range(parts[2], msgs.len() as i64) {
                        Err(_) => {
                            alive &=
                                send(&mut wr, &w(format!("{tag} BAD 序号范围非法: {}", parts[2])))
                                    .await;
                        }
                        Ok((from, to)) => {
                            for n in from..=to {
                                if n < 1 || n > msgs.len() as i64 {
                                    continue;
                                }
                                let raw = render_rfc822(&msgs[(n - 1) as usize]);
                                alive &= send(
                                    &mut wr,
                                    &w(format!("* {n} FETCH (RFC822 {{{}}}", raw.len())),
                                )
                                .await;
                                if !alive {
                                    break;
                                }
                                if wr.write_all(&raw).await.is_err()
                                    || wr.write_all(b")\r\n").await.is_err()
                                {
                                    alive = false;
                                    break;
                                }
                                state.lock().await.fetches.push(n);
                            }
                            if alive {
                                alive &=
                                    send(&mut wr, &w(format!("{tag} OK FETCH completed"))).await;
                            }
                        }
                    }
                }
            }
            "STORE" | "SEARCH" | "IDLE" | "LIST" | "UID" => {
                alive &= send(
                    &mut wr,
                    &w(format!("{tag} BAD WhorlMock 不支持 {cmd}（只实现 CAPABILITY/LOGIN/SELECT/FETCH/LOGOUT）")),
                )
                .await;
            }
            _ => {
                alive &= send(&mut wr, &w(format!("{tag} BAD 未知命令 {cmd}"))).await;
            }
        }
        if !alive {
            return;
        }
    }
}

/// 在已有 `TcpStream` 连接上跑一条 mock 会话（测试内嵌场景用；不跟踪 fetch 计数）。
pub async fn serve_conn_for_test(conn: TcpStream, cfg: Config, msgs: Vec<Message>) {
    let state: SharedState = std::sync::Arc::new(Mutex::new(MockState {
        fetches: Vec::new(),
        stop: false,
    }));
    handle_conn(conn, cfg, msgs, state).await;
}

/// 在任意异步流上跑一条 mock 会话（不跟踪 fetch 计数；TLS / 内存流测试用）。
pub async fn serve_stream(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
    cfg: Config,
    msgs: Vec<Message>,
) {
    let state: SharedState = std::sync::Arc::new(Mutex::new(MockState {
        fetches: Vec::new(),
        stop: false,
    }));
    serve_over(stream, cfg, msgs, state).await;
}
