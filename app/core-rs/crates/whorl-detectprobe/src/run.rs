//! 一次完整检测：临时探针页 + CDP 建 target / attach / 等待就绪 / 跑探针 / 关 target。

use std::net::SocketAddr;
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::cdp::{Client, ClientError};
use crate::probe::{Evaluator, probe};
use crate::report::{Report, summarize};

/// 整次检测（建连 + 开页 + 执行 + 清理）的默认上限。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// 探针页 HTML：空文档 + 固定标题。
pub const PROBE_PAGE_HTML: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>whorl-detectprobe</title></head><body></body></html>"#;

/// `run` 的错误；`Display` 对应 Go 侧 `err.Error()`。
#[derive(Debug)]
pub enum RunError {
    InvalidPort(i32),
    Dial(ClientError),
    Listen(std::io::Error),
    CreateTarget { source: ClientError },
    Attach { source: ClientError },
    ReadyTimeout { source: Option<ClientError> },
    Probe(crate::probe::ProbeError),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPort(p) => write!(f, "无效的 CDP 端口: {p}"),
            Self::Dial(e) => e.fmt(f),
            Self::Listen(e) => write!(f, "监听临时端口失败: {e}"),
            Self::CreateTarget { source } => write!(f, "创建探针页失败: {source}"),
            Self::Attach { source } => write!(f, "attach 探针页失败: {source}"),
            Self::ReadyTimeout { source: Some(e) } => write!(f, "等待探针页就绪超时: {e}"),
            Self::ReadyTimeout { source: None } => {
                f.write_str("等待探针页就绪超时（location/readyState 未就绪）")
            }
            Self::Probe(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for RunError {}

/// `startProbePage`：起一个只返回空页面的 `127.0.0.1` 临时服务。
///
/// 作用：给探针一个真实的 http 文档（secure context、非 about:blank 初始文档），
/// 这样注入层对"新文档"的注入与普通网页一致。与 verify 的探针页是两套独立实现。
pub struct ProbePage {
    /// 例如 `http://127.0.0.1:54321/`。
    pub url: String,
    stop: watch::Sender<bool>,
    accept_task: tokio::task::JoinHandle<()>,
}

impl ProbePage {
    /// 监听 `127.0.0.1:0` 并开始服务。
    pub async fn start() -> Result<ProbePage, RunError> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(RunError::Listen)?;
        let addr: SocketAddr = listener.local_addr().map_err(RunError::Listen)?;
        let (stop, mut stop_rx) = watch::channel(false);
        let accept_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = stop_rx.changed() => break,
                    res = listener.accept() => {
                        let Ok((stream, _peer)) = res else { continue };
                        tokio::spawn(serve_probe_conn(stream));
                    }
                }
            }
        });
        Ok(ProbePage {
            url: format!("http://127.0.0.1:{}/", addr.port()),
            stop,
            accept_task,
        })
    }

    /// 对应 Go 的 `shutdown()`：停止接收新连接（已建立的连接随响应写完关闭）。
    pub fn shutdown(&self) {
        let _ = self.stop.send(true);
        self.accept_task.abort();
    }
}

impl Drop for ProbePage {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 极简 HTTP/1.1：读一个请求头，回固定文档，`Connection: close`。
/// 只复刻 Go `http.ServeMux` 对 `/` 的处理器行为：根路径 200 返回探针页，
/// 其余路径 404 `404 page not found\n`。
async fn serve_probe_conn(mut stream: tokio::net::TcpStream) {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk)).await {
            Ok(Ok(n)) => n,
            _ => return,
        };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let method = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().next())
        .unwrap_or("");
    let path = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    let (status, extra, body): (&str, &str, &str) = if path == "/" && method != "CONNECT" {
        (
            "200 OK",
            "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\n",
            PROBE_PAGE_HTML,
        )
    } else {
        (
            "404 Not Found",
            "Content-Type: text/plain; charset=utf-8\r\nX-Content-Type-Options: nosniff\r\n",
            "404 page not found\n",
        )
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// 在 `deadline` 前完成 `fut`；超时映射为 Go 的 `context deadline exceeded`。
async fn before<T>(
    deadline: Instant,
    fut: impl std::future::Future<Output = Result<T, ClientError>>,
) -> Result<T, ClientError> {
    match tokio::time::timeout_at(deadline, fut).await {
        Ok(r) => r,
        Err(_) => Err(ClientError::DeadlineExceeded),
    }
}

async fn eval_before(
    c: &Client,
    deadline: Instant,
    session_id: &str,
    expr: &str,
) -> Result<Value, ClientError> {
    before(deadline, c.eval(session_id, expr)).await
}

/// 对运行中的 CDP 端口做一次完整检测，整次上限 [`DEFAULT_TIMEOUT`]。
pub async fn run(port: i32) -> Result<Report, RunError> {
    run_with_timeout(port, DEFAULT_TIMEOUT).await
}

/// 同 [`run`]，但由调用方指定整次检测上限（CLI 的 `--timeout`）。
pub async fn run_with_timeout(port: i32, timeout: Duration) -> Result<Report, RunError> {
    if !(1..=65535).contains(&port) {
        return Err(RunError::InvalidPort(port));
    }
    let deadline = Instant::now() + timeout;
    let started = std::time::SystemTime::now();
    let started_instant = Instant::now();

    let c = before(deadline, Client::dial(port))
        .await
        .map_err(RunError::Dial)?;

    let page = match ProbePage::start().await {
        Ok(p) => p,
        Err(e) => {
            c.close();
            return Err(e);
        }
    };

    let result = run_on_page(&c, deadline, port, &page, started, started_instant).await;
    page.shutdown();
    c.close();
    result
}

async fn run_on_page(
    c: &Client,
    deadline: Instant,
    port: i32,
    page: &ProbePage,
    started: std::time::SystemTime,
    started_instant: Instant,
) -> Result<Report, RunError> {
    let target_id = match before(deadline, c.create_target(&page.url)).await {
        Ok(t) => t,
        Err(source) => return Err(RunError::CreateTarget { source }),
    };

    let outcome = probe_existing_target(
        c,
        deadline,
        port,
        page,
        started,
        started_instant,
        &target_id,
    )
    .await;

    // defer：后台上下文 3 秒超时关 target；失败忽略。
    let close_fut = c.call(
        "Target.closeTarget",
        Some(json!({"targetId": target_id})),
        "",
    );
    let _ = tokio::time::timeout(Duration::from_secs(3), close_fut).await;
    outcome
}

#[allow(clippy::too_many_arguments)]
async fn probe_existing_target(
    c: &Client,
    deadline: Instant,
    port: i32,
    page: &ProbePage,
    started: std::time::SystemTime,
    started_instant: Instant,
    target_id: &str,
) -> Result<Report, RunError> {
    // createTarget 后立刻 attach 偶尔报 target not found，重试几次。
    let attach_deadline = Instant::now() + Duration::from_secs(5);
    let session_id = loop {
        match before(deadline, c.attach(target_id)).await {
            Ok(s) => break s,
            Err(err) => {
                if Instant::now() > attach_deadline || Instant::now() >= deadline {
                    return Err(RunError::Attach { source: err });
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };

    // 等文档真正导航到探针页并加载完成。
    // createTarget(url) 之后，session 可能先落到初始 about:blank 的上下文上，
    // 初次 Eval 读出 "complete"，紧接着导航把该上下文销毁（Execution context
    // was destroyed）。所以这里必须同时核对 location.href 与 readyState：
    // 非 about: 且 readyState=complete，才说明已经落在真实文档上。
    let ready_deadline = Instant::now() + Duration::from_secs(10);
    let mut last_err: Option<ClientError> = None;
    loop {
        let v = eval_before(
            c,
            deadline,
            &session_id,
            r#"(function(){return location.href+"|"+document.readyState})()"#,
        )
        .await;
        match v {
            Ok(Value::String(s)) => {
                last_err = None;
                let ready = s.split_once('|').is_some_and(|(href, state)| {
                    state == "complete"
                        && !href.is_empty()
                        && !href.starts_with("about:")
                        && href.starts_with("http")
                });
                if ready {
                    break;
                }
            }
            Ok(_) => {
                // Go：非 string 的 value 让 Unmarshal 失败但 e==nil，lastErr 保持不变。
            }
            Err(e) => last_err = Some(e),
        }
        if Instant::now() >= deadline {
            return Err(RunError::ReadyTimeout {
                source: Some(ClientError::DeadlineExceeded),
            });
        }
        if Instant::now() > ready_deadline {
            return Err(RunError::ReadyTimeout { source: last_err });
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (items, pctx, limits) = probe(Some(c as &dyn Evaluator), &session_id)
        .await
        .map_err(RunError::Probe)?;

    Ok(Report {
        tool: "detectprobe".to_string(),
        port,
        target_id: target_id.to_string(),
        url: page.url.clone(),
        started_at: chrono::DateTime::<Utc>::from(started)
            .to_rfc3339_opts(SecondsFormat::Secs, true),
        duration_ms: i64::try_from(started_instant.elapsed().as_millis()).unwrap_or(i64::MAX),
        context: pctx,
        limits,
        summary: summarize(&items),
        items,
    })
}
