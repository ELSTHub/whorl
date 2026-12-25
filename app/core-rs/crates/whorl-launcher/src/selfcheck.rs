//! 启动自检、预热栅栏与注入模式判定（Go `selfcheck.go`）。

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use whorl_cdp::{Client, error_text};

use crate::LauncherError;

/// 注入模式（对外暴露，JSON 里仍是小写字符串）：native / host / none。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InjectionMode {
    /// 内核自带的原生 persona（aliasmode-chromium），无 JS monkey-patch。
    #[default]
    Native,
    /// MiniBlink 宿主进程：由 `whorl` 内置宿主加载 DLL 并注入引导脚本（无 CDP）。
    Host,
    /// 注入未就绪（成功 Open 永远不会返回它）。
    None,
}

impl InjectionMode {
    /// 小写字符串名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Host => "host",
            Self::None => "none",
        }
    }
}

impl fmt::Display for InjectionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 注入没落地的唯一具名错误（Go `*InjectionUnavailable`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionUnavailable {
    /// 窗口 id。
    pub window_id: String,
    /// 原因。
    pub reason: String,
    /// 自检原始说明。
    pub detail: String,
}

impl InjectionUnavailable {
    /// 文案与 Go `Error()` 逐字一致。
    #[must_use]
    pub fn message(&self) -> String {
        let mut msg = String::from("注入不可用，拒绝启动裸指纹浏览器");
        if !self.reason.is_empty() {
            msg.push_str(": ");
            msg.push_str(&self.reason);
        }
        msg
    }

    /// 转成 [`LauncherError::InjectionUnavailable`]。
    #[must_use]
    pub fn into_error(self) -> LauncherError {
        LauncherError::InjectionUnavailable(self.message())
    }
}

impl fmt::Display for InjectionUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for InjectionUnavailable {}

/// 自检只回答"外部客户端开出来的首文档带不带补丁"。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelfCheckResult {
    /// 是否带补丁。
    pub patched: bool,
    /// 给人看的原因。
    pub detail: String,
}

const PROBE_HTML: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>whorl-probe</title></head><body></body></html>";

/// 探针服务的停止句柄（Go `shutdown()` 关 listener 的等价物）。
///
/// 只置一个布尔标志唤不醒卡在 `accept()` 上的任务 —— listener 与任务会一直泄漏到
/// 进程退出（每次 Open 两次）。这里走 `watch`：`stop()` 之后 accept 循环立刻退出，
/// listener 随任务结束被 drop，端口立刻可复用。
#[derive(Clone)]
pub struct ProbeStop(Arc<watch::Sender<bool>>);

impl ProbeStop {
    /// 停掉探针服务并释放 listener。
    pub fn stop(&self) {
        self.0.send_replace(true);
    }
}

/// 起一个 127.0.0.1 的临时 HTTP 服务（只返回探针 HTML），返回 (url, 停止句柄)。
pub async fn start_probe_server() -> std::io::Result<(String, ProbeStop)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let (stop_tx, mut stop_rx) = watch::channel(false);
    tokio::spawn(async move {
        loop {
            if *stop_rx.borrow() {
                break;
            }
            tokio::select! {
                changed = stop_rx.changed() => {
                    // 发送端被 drop（调用方没 stop 就返回）也按停止处理，不留 listener。
                    if changed.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else {
                        break;
                    };
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let _ = stream.read(&mut buf).await;
                        let body = PROBE_HTML.as_bytes();
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(body).await;
                        let _ = stream.shutdown().await;
                    });
                }
            }
        }
    });
    Ok((
        format!("http://127.0.0.1:{port}/"),
        ProbeStop(Arc::new(stop_tx)),
    ))
}

/// 预热预算（Go `warmUpBudget`）。
pub const WARM_UP_BUDGET: Duration = Duration::from_secs(8);

async fn warm_up_once(c: &Client, probe: &str, attempt: usize) -> (bool, String) {
    let tid =
        match tokio::time::timeout(Duration::from_secs(5), c.create_target("about:blank")).await {
            Ok(Ok(t)) => t,
            Ok(Err(e)) => return (false, format!("createTarget 失败: {}", error_text(&e))),
            Err(_) => return (false, "读超时".to_string()),
        };
    let (ok, why) = async {
        let sid = match tokio::time::timeout(Duration::from_secs(5), c.attach(&tid)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return (false, format!("attach 失败: {}", error_text(&e))),
            Err(_) => return (false, "读超时".to_string()),
        };
        let sub = tokio::time::Instant::now() + Duration::from_millis(1200);
        let mut last = String::new();
        while tokio::time::Instant::now() < sub {
            match tokio::time::timeout(Duration::from_millis(500), c.eval(&sid, probe)).await {
                Ok(Ok(Value::Bool(true))) => return (true, String::new()),
                Ok(Err(e)) => last = error_text(&e),
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        (
            false,
            if last.is_empty() {
                format!("第 {} 轮 about:blank 读完仍无补丁", attempt + 1)
            } else {
                last
            },
        )
    }
    .await;
    let _ = tokio::time::timeout(Duration::from_secs(2), c.close_target(&tid)).await;
    (ok, why)
}

/// AliasModeChromium 的 CDP 自检：不注入任何 JS，只验证 C++ 原生 persona 已生效且
/// `navigator.webdriver === false`、`Function.prototype.toString` 与原生 getter 未被改写。
pub async fn run_native_self_check(c: &Client) -> SelfCheckResult {
    let Ok((probe_url, stop)) = start_probe_server().await else {
        return SelfCheckResult {
            detail: "起探针服务失败".to_string(),
            ..SelfCheckResult::default()
        };
    };
    let tid = match c.create_target(&probe_url).await {
        Ok(t) => t,
        Err(e) => {
            stop.stop();
            return SelfCheckResult {
                detail: format!("createTarget 失败: {}", error_text(&e)),
                ..SelfCheckResult::default()
            };
        }
    };
    let sid = match c.attach(&tid).await {
        Ok(s) => s,
        Err(e) => {
            let _ = c.close_target(&tid).await;
            stop.stop();
            return SelfCheckResult {
                detail: format!("attach 失败: {}", error_text(&e)),
                ..SelfCheckResult::default()
            };
        }
    };
    let probe = whorl_inject::NATIVE_READY_PROBE_JS;
    let deadline = Instant::now() + Duration::from_secs(9);
    let mut out = SelfCheckResult {
        detail: "首文档原生 persona 未就绪".to_string(),
        ..SelfCheckResult::default()
    };
    while Instant::now() < deadline {
        if let Ok(Ok(Value::Bool(true))) =
            tokio::time::timeout(Duration::from_millis(1500), c.eval(&sid, probe)).await
        {
            out = SelfCheckResult {
                patched: true,
                detail: "首文档原生 persona 已生效（无 JS monkey-patch）".to_string(),
            };
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), c.close_target(&tid)).await;
    stop.stop();
    out
}

/// AliasModeChromium 的启动栅栏：新开 about:blank 读到原生 persona 就返回。
pub async fn warm_up_native_about_blank(c: &Client) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + WARM_UP_BUDGET;
    let mut last = String::new();
    let mut attempt = 0usize;
    loop {
        if tokio::time::Instant::now() >= deadline {
            if last.is_empty() {
                last = "从未读到原生 persona".to_string();
            }
            return Err(format!(
                "预热失败（{WARM_UP_BUDGET:?} 内 about:blank 原生 persona 未就绪）: {last}"
            ));
        }
        match warm_up_once(c, whorl_inject::NATIVE_READY_PROBE_JS, attempt).await {
            (true, _) => return Ok(()),
            (false, why) => last = why,
        }
        if c.is_closed() {
            return Err(format!("预热失败: CDP 连接已断（{last}）"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn probe_server_serves_html_then_stops() {
        use tokio::net::TcpStream;
        let (url, stop) = start_probe_server().await.unwrap();
        let addr = url.trim_start_matches("http://").trim_end_matches('/');
        let text = tokio::time::timeout(Duration::from_secs(5), async {
            let mut s = TcpStream::connect(addr).await.unwrap();
            s.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .await
                .unwrap();
            let mut buf = Vec::new();
            s.read_to_end(&mut buf).await.unwrap();
            String::from_utf8_lossy(&buf).into_owned()
        })
        .await
        .expect("探针服务必须在 5s 内返回");
        assert!(text.contains("whorl-probe"), "{text}");
        stop.stop();
    }

    #[tokio::test]
    async fn probe_server_stop_releases_listener() {
        let (url, stop) = start_probe_server().await.unwrap();
        let port: u16 = url
            .rsplit(':')
            .next()
            .unwrap()
            .trim_end_matches('/')
            .parse()
            .unwrap();
        stop.stop();
        let mut freed = false;
        for _ in 0..50 {
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                freed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(freed, "stop() 后 listener 必须释放（端口 {port} 仍被占）");
    }

    #[test]
    fn injection_mode_has_only_native_and_none() {
        assert_eq!(InjectionMode::default(), InjectionMode::Native);
        assert_eq!(InjectionMode::Native.as_str(), "native");
        assert_eq!(InjectionMode::Host.as_str(), "host");
        assert_eq!(InjectionMode::None.as_str(), "none");
        assert_eq!(InjectionMode::None.to_string(), "none");
    }

    #[test]
    fn injection_unavailable_is_fail_closed() {
        let err = InjectionUnavailable {
            window_id: "w1".into(),
            reason: String::new(),
            detail: String::new(),
        };
        assert!(err.message().contains("拒绝启动裸指纹浏览器"));
        assert!(err.to_string().contains("注入不可用"));
        assert!(err.into_error().is_injection_unavailable());
    }

    #[test]
    fn extension_flags_include_plugins() {
        let mut w =
            whorl_model::defaults::default_window_fingerprint(whorl_model::os_type::WINDOWS);
        w.id = "win_plugin".to_string();
        w.name = "plugin".to_string();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("whorl-inject-ext");
        let user_a = tmp.path().join("user-ext-a");
        let user_b = tmp.path().join("user-ext-b");
        let opts = whorl_kernel::Opts {
            extension_dir: dir.clone(),
            user_extension_dirs: vec![user_a.clone(), user_b.clone()],
            host_platform: "windows".into(),
            ..Default::default()
        };
        let args = whorl_kernel::args(&w, None, &opts);
        let joined = args.join(" ");
        let list = format!(
            "{},{},{}",
            dir.display(),
            user_a.display(),
            user_b.display()
        );
        assert!(
            joined.contains(&format!("--load-extension={list}")),
            "--load-extension 应包含注入扩展 + 全部用户插件: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "--disable-extensions-except"
                || a.starts_with("--disable-extensions-except=")),
            "启动参数不得包含 --disable-extensions-except，以允许手动安装商店扩展: {args:?}"
        );
    }

    #[test]
    fn extension_load_list_drops_relative_and_dupes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("whorl-inject-ext");
        let user_a = tmp.path().join("user-ext-a");
        let list = whorl_kernel::extension_load_list(
            &dir,
            &[
                user_a.clone(),
                std::path::PathBuf::new(),
                std::path::PathBuf::from("relative/ext"),
                user_a.clone(),
            ],
        );
        assert_eq!(list, vec![dir.clone(), user_a.clone()], "{list:?}");
        assert!(
            whorl_kernel::extension_load_list(std::path::Path::new(""), &[]).is_empty(),
            "没有任何扩展时不该产生列表"
        );
    }

    #[test]
    fn manifest_covers_about_blank_derived_origins() {
        for want in [
            "\"match_about_blank\": true",
            "\"match_origin_as_fallback\": true",
        ] {
            assert!(
                whorl_inject::INJECT_EXT_MANIFEST.contains(want),
                "MV3 清单缺 {want}:\n{}",
                whorl_inject::INJECT_EXT_MANIFEST
            );
        }
    }
}
