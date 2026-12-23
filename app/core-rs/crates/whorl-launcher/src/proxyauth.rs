//! 带账号密码代理的 407 代答（Go `proxyauth.go`）。
//! 只答 Proxy 挑战；普通 Request 暂停必须放行；凭据只打码进日志。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use whorl_cdp::{CdpEvent, Client};

const MAX_AUTH_SEEN: usize = 1024;
const MAX_AUTH_ATTEMPTS: i64 = 3;

/// 一个窗口的代理认证守夜人。
#[derive(Debug)]
pub struct ProxyAuth {
    window_id: String,
    username: String,
    password: String,
    cdp: Mutex<Option<Client>>,
    state: Mutex<AuthState>,
    stopped: AtomicBool,
    enabled: AtomicI64,
    required: AtomicI64,
    answered: AtomicI64,
    cancelled: AtomicI64,
    ignored: AtomicI64,
}

#[derive(Debug, Default)]
struct AuthState {
    answered_ids: HashSet<String>,
    attempts: HashMap<String, i64>,
}

/// 打码凭据：只保留第一个字符 + `***`（Go `maskCred`）。
#[must_use]
pub fn mask_cred(v: &str) -> String {
    let mut it = v.chars();
    match it.next() {
        Some(c) => format!("{c}***"),
        None => String::new(),
    }
}

impl ProxyAuth {
    /// 四个计数：(enable, required, answered, ignoredServer)。
    #[must_use]
    pub fn stats(&self) -> (i64, i64, i64, i64) {
        (
            self.enabled.load(Ordering::SeqCst),
            self.required.load(Ordering::SeqCst),
            self.answered.load(Ordering::SeqCst),
            self.ignored.load(Ordering::SeqCst),
        )
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn client(&self) -> Option<Client> {
        self.cdp.lock().ok().and_then(|g| g.clone())
    }

    /// 停止守夜人（幂等）。
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    async fn enable_fetch(&self, c: &Client, sid: &str) -> Result<(), String> {
        if sid.is_empty() {
            return Err("空 sessionId".to_string());
        }
        if self.stopped() {
            return Err("代理认证已停止".to_string());
        }
        c.send_with_timeout(
            Some(sid),
            "Fetch.enable",
            json!({"handleAuthRequests": true, "patterns": [{"urlPattern": "*"}]}),
            Duration::from_secs(10),
        )
        .await
        .map_err(|e| e.to_string())?;
        self.enabled.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn cancel_auth(&self, c: &Client, request_id: &str, sid: &str) {
        let _ = c
            .send_with_timeout(
                Some(sid),
                "Fetch.continueWithAuth",
                json!({"requestId": request_id, "authChallengeResponse": {"response": "CancelAuth"}}),
                Duration::from_secs(10),
            )
            .await;
        self.cancelled.fetch_add(1, Ordering::SeqCst);
    }

    async fn on_auth_required(&self, params: &Value, sid: &str) {
        if self.stopped() {
            return;
        }
        let request_id = params
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if request_id.is_empty() {
            return;
        }
        self.required.fetch_add(1, Ordering::SeqCst);
        let ch = params.get("authChallenge").cloned().unwrap_or(Value::Null);
        let source = ch.get("source").and_then(Value::as_str).unwrap_or_default();
        let realm = ch.get("realm").and_then(Value::as_str).unwrap_or_default();
        let origin = ch.get("origin").and_then(Value::as_str).unwrap_or_default();
        let Some(c) = self.client() else { return };
        if !source.eq_ignore_ascii_case("Proxy") {
            self.ignored.fetch_add(1, Ordering::SeqCst);
            self.cancel_auth(&c, request_id, sid).await;
            return;
        }
        let already = self
            .state
            .lock()
            .map(|s| s.answered_ids.contains(request_id))
            .unwrap_or(false);
        if already {
            self.cancel_auth(&c, request_id, sid).await;
            return;
        }
        let key = format!("{sid}|{realm}|{origin}");
        let over = {
            let mut st = match self.state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let n = st.attempts.entry(key).or_insert(0);
            *n += 1;
            if *n > MAX_AUTH_ATTEMPTS {
                true
            } else {
                if st.answered_ids.len() >= MAX_AUTH_SEEN {
                    st.answered_ids.clear();
                }
                st.answered_ids.insert(request_id.to_string());
                false
            }
        };
        if over {
            self.cancel_auth(&c, request_id, sid).await;
            return;
        }
        let res = c
            .send_with_timeout(
                Some(sid),
                "Fetch.continueWithAuth",
                json!({
                    "requestId": request_id,
                    "authChallengeResponse": {
                        "response": "ProvideCredentials",
                        "username": self.username,
                        "password": self.password,
                    }
                }),
                Duration::from_secs(10),
            )
            .await;
        match res {
            Ok(_) => {
                self.answered.fetch_add(1, Ordering::SeqCst);
            }
            Err(e) => {
                tracing::warn!(
                    "窗口 {}: 代答代理认证失败（user={}）: {}",
                    self.window_id,
                    mask_cred(&self.username),
                    e
                );
                if let Ok(mut st) = self.state.lock() {
                    st.answered_ids.remove(request_id);
                }
            }
        }
    }

    async fn handle_event(&self, ev: &CdpEvent) {
        if self.stopped() {
            return;
        }
        match ev.method.as_str() {
            "Target.attachedToTarget" => {
                let ty = ev
                    .params
                    .pointer("/targetInfo/type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if ty != "page" {
                    return;
                }
                let sid = ev
                    .params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(c) = self.client()
                    && let Err(e) = self.enable_fetch(&c, sid).await
                    && !self.stopped()
                {
                    tracing::warn!("窗口 {}: 新页面代理认证 enable 失败: {e}", self.window_id);
                }
            }
            "Fetch.requestPaused" => {
                let auth_required = ev
                    .params
                    .get("authRequired")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if auth_required {
                    return;
                }
                let rid = ev
                    .params
                    .get("requestId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if rid.is_empty() {
                    return;
                }
                if let Some(c) = self.client() {
                    let _ = c
                        .send_with_timeout(
                            Some(&ev.session_id),
                            "Fetch.continueRequest",
                            json!({"requestId": rid}),
                            Duration::from_secs(10),
                        )
                        .await;
                }
            }
            "Fetch.authRequired" => self.on_auth_required(&ev.params, &ev.session_id).await,
            _ => {}
        }
    }
}

/// `startProxyAuth(cdp, p, windowID)`：attach 已有 page 并对新 page 链式守夜。
/// 必须在 `inject_into` 之后调用；事件流是广播订阅，不会覆盖注入的处理器。
pub async fn start_proxy_auth(
    cdp: &Client,
    window_id: &str,
    username: &str,
    password: &str,
) -> Result<Arc<ProxyAuth>, String> {
    // Go `startProxyAuth`：`if cdp == nil || p == nil || p.Username == "" || s == nil { return nil }`
    // —— 不建 pa、不发 `Fetch.enable`、stats 全 0。无凭据的代理本来就不需要认证拦截，
    // 挂一层 Fetch 只会白拦所有请求。端到端目前靠 `open.rs` 的调用侧守卫挡住，但函数级
    // 契约必须一致：任何未来直接调它的路径（重连、别的调用方）都会给无凭据代理白开拦截。
    if username.is_empty() {
        return Ok(Arc::new(ProxyAuth {
            window_id: window_id.to_string(),
            username: String::new(),
            password: String::new(),
            // 不持连接：早退路径不能留一个 Client 克隆（那会阻止 socket 关闭）。
            cdp: Mutex::new(None),
            state: Mutex::new(AuthState::default()),
            stopped: AtomicBool::new(false),
            enabled: AtomicI64::new(0),
            required: AtomicI64::new(0),
            answered: AtomicI64::new(0),
            cancelled: AtomicI64::new(0),
            ignored: AtomicI64::new(0),
        }));
    }
    let pa = Arc::new(ProxyAuth {
        window_id: window_id.to_string(),
        username: username.to_string(),
        password: password.to_string(),
        cdp: Mutex::new(Some(cdp.clone())),
        state: Mutex::new(AuthState::default()),
        stopped: AtomicBool::new(false),
        enabled: AtomicI64::new(0),
        required: AtomicI64::new(0),
        answered: AtomicI64::new(0),
        cancelled: AtomicI64::new(0),
        ignored: AtomicI64::new(0),
    });
    let pg = cdp
        .first_page()
        .await
        .map_err(|e| format!("取 page target 失败: {e}"))?;
    let sid = match cdp.session_for(&pg.target_id) {
        Some(s) => s,
        None => cdp
            .attach(&pg.target_id)
            .await
            .map_err(|e| format!("attach page 失败: {e}"))?,
    };
    pa.enable_fetch(cdp, &sid)
        .await
        .map_err(|e| format!("Fetch.enable 失败（session={sid}）: {e}"))?;
    let mut rx = cdp.events();
    let task_pa = Arc::clone(&pa);
    tokio::spawn(async move {
        loop {
            if task_pa.stopped() {
                break;
            }
            match rx.recv().await {
                Ok(ev) => task_pa.handle_event(&ev).await,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(pa)
}

#[cfg(test)]
mod tests {
    use super::*;

    use futures_util::{SinkExt, StreamExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::tungstenite::Message;

    /// 等调用 / 等计数的统一上限（Go `waitCalls` 的 3s deadline）。
    const WAIT: Duration = Duration::from_secs(3);

    #[test]
    fn masks_credentials() {
        assert_eq!(mask_cred(""), "");
        assert_eq!(mask_cred("alice"), "a***");
        assert_eq!(mask_cred("张三"), "张***");
    }

    /// Go TestMaskCred：整张表 + "打码后不含原文"（日志里不许出现明文）。
    #[test]
    fn mask_cred_matches_go_table() {
        for (input, want) in [
            ("", ""),
            ("alice", "a***"),
            ("a", "a***"),
            ("s3cr3t-pw", "s***"),
            ("用户名", "用***"),
        ] {
            let got = mask_cred(input);
            assert_eq!(got, want, "mask_cred({input:?})");
            if input.chars().count() > 1 {
                assert!(!got.contains(input), "打码后仍含原文: {got:?}");
            }
        }
    }

    // ---- 假 CDP 服务端（Go `fakeCDP` 的最小同构实现） ----
    //
    // 只覆盖 proxyauth 需要的面：`Target.getTargets` / `Target.attachToTarget` 有固定回包，
    // 其余命令一律回 `{}`；`push` 主动推事件。`whorl-cdp/tests/cdp.rs` 那套不能跨 crate 引用
    // （test 代码不共享），这里按同样的形状重写一份最小的 —— 且不嗅探 HTTP 头：
    // 客户端用 `Client::connect(ws://…)` 直连，`accept_async` 自己读升级请求就够了。

    type WsSink =
        futures_util::stream::SplitSink<tokio_tungstenite::WebSocketStream<TcpStream>, Message>;

    #[derive(Clone)]
    struct FakeCdp {
        url: String,
        calls: Arc<Mutex<Vec<Value>>>,
        sinks: Arc<Mutex<Vec<Arc<tokio::sync::Mutex<WsSink>>>>>,
    }

    impl FakeCdp {
        async fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let calls = Arc::new(Mutex::new(Vec::new()));
            let sinks = Arc::new(Mutex::new(Vec::new()));
            let (calls2, sinks2) = (Arc::clone(&calls), Arc::clone(&sinks));
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let calls = Arc::clone(&calls2);
                    let sinks = Arc::clone(&sinks2);
                    tokio::spawn(async move {
                        let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                            return;
                        };
                        let (sink, mut rx) = ws.split();
                        let sink = Arc::new(tokio::sync::Mutex::new(sink));
                        sinks.lock().unwrap().push(Arc::clone(&sink));
                        // 客户端 `close()` 会真的关 socket：读循环自然结束，这个任务退出。
                        while let Some(Ok(msg)) = rx.next().await {
                            let Message::Text(text) = msg else { continue };
                            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else {
                                continue;
                            };
                            let Some(id) = v.get("id").and_then(Value::as_u64) else {
                                continue;
                            };
                            calls.lock().unwrap().push(v.clone());
                            let method =
                                v.get("method").and_then(Value::as_str).unwrap_or_default();
                            let result = match method {
                                "Target.getTargets" => json!({"targetInfos": [
                                    {"targetId": "T1", "type": "page", "title": "t", "url": "http://example.test/"}
                                ]}),
                                "Target.attachToTarget" => json!({"sessionId": "S1"}),
                                _ => json!({}),
                            };
                            let out = json!({"id": id, "result": result});
                            let _ = sink
                                .lock()
                                .await
                                .send(Message::Text(out.to_string().into()))
                                .await;
                        }
                    });
                }
            });
            Self {
                url: format!("ws://127.0.0.1:{port}/devtools/browser/fake"),
                calls,
                sinks,
            }
        }

        fn calls_of(&self, method: &str) -> Vec<Value> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c["method"] == method)
                .cloned()
                .collect()
        }

        /// 推一条事件给客户端（Go `fakeCDP.push`）。
        async fn push(&self, method: &str, session: &str, params: Value) {
            let mut frame = json!({ "method": method });
            if !session.is_empty() {
                frame["sessionId"] = json!(session);
            }
            if !params.is_null() {
                frame["params"] = params;
            }
            let conns = self.sinks.lock().unwrap().clone();
            for c in conns {
                let _ = c
                    .lock()
                    .await
                    .send(Message::Text(frame.to_string().into()))
                    .await;
            }
        }

        /// 等某个 method 的调用数达到 n（超时就返回已有的，断言会给出实际值）。
        async fn wait_calls(&self, method: &str, n: usize, timeout: Duration) -> Vec<Value> {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let got = self.calls_of(method);
                if got.len() >= n || tokio::time::Instant::now() >= deadline {
                    return got;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    /// Go `setupProxyAuth`：假 CDP + 客户端 + 挂上代理认证（alice / s3cr3t-pw）。
    async fn setup() -> (FakeCdp, Client, Arc<ProxyAuth>) {
        let fake = FakeCdp::start().await;
        let c = Client::connect(&fake.url).await.expect("连假 CDP 失败");
        let pa = start_proxy_auth(&c, "win_test", "alice", "s3cr3t-pw")
            .await
            .expect("start_proxy_auth");
        (fake, c, pa)
    }

    /// 等四个计数稳定成期望值：计数在回包**之后**才 +1，直接断言会撞时序。
    async fn wait_stats(pa: &ProxyAuth, want: (i64, i64, i64, i64)) -> (i64, i64, i64, i64) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let got = pa.stats();
            if got == want || tokio::time::Instant::now() >= deadline {
                return got;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Go `TestProxyAuthEnableOnPageSession`：Fetch.enable 必须带 page sessionId 且开 handleAuthRequests。
    #[tokio::test]
    async fn proxy_auth_enables_fetch_on_page_session() {
        let (fake, _c, pa) = setup().await;
        let en = fake.wait_calls("Fetch.enable", 1, WAIT).await;
        let en = en.first().expect("Fetch.enable 必须发出去");
        assert_eq!(en["sessionId"], "S1", "Fetch.enable 必须发到 page 会话");
        assert_eq!(
            en["params"]["handleAuthRequests"], true,
            "handleAuthRequests 必须为 true: {}",
            en["params"]
        );
        let pats = en["params"]["patterns"]
            .as_array()
            .expect("patterns 必须是数组");
        assert!(!pats.is_empty(), "patterns 不能为空: {}", en["params"]);
        assert_eq!(
            wait_stats(&pa, (1, 0, 0, 0)).await,
            (1, 0, 0, 0),
            "enable 计数不符"
        );
    }

    /// Go `TestProxyAuthAnswersProxyChallenge`：只有 Proxy 挑战才代答，且发回事件所属 session。
    #[tokio::test]
    async fn proxy_auth_answers_proxy_challenge() {
        let (fake, _c, pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        fake.push(
            "Fetch.authRequired",
            "S1",
            json!({
                "requestId": "r1",
                "request": {"url": "http://example.com/"},
                "authChallenge": {
                    "source": "Proxy", "origin": "127.0.0.1:18080", "scheme": "basic", "realm": "test"
                }
            }),
        )
        .await;
        let calls = fake.wait_calls("Fetch.continueWithAuth", 1, WAIT).await;
        let got = &calls[0];
        assert_eq!(got["sessionId"], "S1", "continueWithAuth 必须发回事件会话");
        assert_eq!(got["params"]["requestId"], "r1", "requestId 不符: {got}");
        let resp = &got["params"]["authChallengeResponse"];
        assert_eq!(
            resp["response"], "ProvideCredentials",
            "response 不符: {resp}"
        );
        assert_eq!(resp["username"], "alice", "凭据没带上: {resp}");
        assert_eq!(resp["password"], "s3cr3t-pw", "凭据没带上: {resp}");

        assert_eq!(
            wait_stats(&pa, (1, 1, 1, 0)).await,
            (1, 1, 1, 0),
            "计数不符 (enabled, required, answered, ignored)"
        );
    }

    /// Go `TestProxyAuthNeverProvidesForServer`：网站 401（Server）绝不提供代理凭据，
    /// 但必须发 CancelAuth 收尾（完全沉默会让请求永远停在 Fetch 拦截阶段）。
    #[tokio::test]
    async fn proxy_auth_never_provides_for_server() {
        let (fake, _c, pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        fake.push(
            "Fetch.authRequired",
            "S1",
            json!({
                "requestId": "s1",
                "request": {"url": "http://example.com/admin"},
                "authChallenge": {
                    "source": "Server", "origin": "http://example.com", "scheme": "basic", "realm": "Restricted"
                }
            }),
        )
        .await;
        let calls = fake.wait_calls("Fetch.continueWithAuth", 1, WAIT).await;
        let resp = &calls[0]["params"]["authChallengeResponse"];
        assert_eq!(
            resp["response"], "CancelAuth",
            "Server 挑战只能发 CancelAuth: {resp}"
        );
        for k in ["username", "password"] {
            assert!(
                resp.get(k).is_none(),
                "Server 挑战绝不能带凭据，出现了 {k}: {resp}"
            );
        }

        assert_eq!(
            wait_stats(&pa, (1, 1, 0, 1)).await,
            (1, 1, 0, 1),
            "计数不符 (enabled, required, answered, ignored)"
        );
    }

    /// Go `TestProxyAuthRetryCancels`：同一 requestId 第二次被挑战不能再答，必须 CancelAuth。
    #[tokio::test]
    async fn proxy_auth_retry_cancels() {
        let (fake, _c, pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        let ev = json!({
            "requestId": "dup1",
            "request": {"url": "http://example.com/"},
            "authChallenge": {"source": "Proxy", "origin": "127.0.0.1:18080", "realm": "test"}
        });
        fake.push("Fetch.authRequired", "S1", ev.clone()).await;
        fake.wait_calls("Fetch.continueWithAuth", 1, WAIT).await;
        // 同一 requestId 再来两次：应当转 CancelAuth，而不是再 ProvideCredentials。
        fake.push("Fetch.authRequired", "S1", ev.clone()).await;
        fake.push("Fetch.authRequired", "S1", ev).await;
        let calls = fake.wait_calls("Fetch.continueWithAuth", 3, WAIT).await;

        let (mut provides, mut cancels) = (0, 0);
        for c in &calls {
            match c["params"]["authChallengeResponse"]["response"].as_str() {
                Some("ProvideCredentials") => provides += 1,
                Some("CancelAuth") => cancels += 1,
                _ => {}
            }
        }
        assert_eq!(
            provides, 1,
            "同一 requestId 只该代答 1 次，实际 {provides} 次"
        );
        assert!(
            cancels > 0,
            "第二次挑战必须 CancelAuth 收尾，否则请求永远挂着"
        );
        assert_eq!(
            wait_stats(&pa, (1, 3, 1, 0)).await,
            (1, 3, 1, 0),
            "answered 应为 1 (enabled, required, answered, ignored)"
        );
    }

    /// Go `TestProxyAuthCancelsAfterRepeatedFailures`：密码错时不能无限重试，超上限转 CancelAuth。
    #[tokio::test]
    async fn proxy_auth_cancels_after_repeated_failures() {
        let (fake, _c, pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        for i in 0..5u8 {
            fake.push(
                "Fetch.authRequired",
                "S1",
                json!({
                    "requestId": format!("bad{}", (b'a' + i) as char),
                    "request": {"url": "http://example.com/"},
                    "authChallenge": {"source": "Proxy", "origin": "127.0.0.1:18080", "realm": "test"}
                }),
            )
            .await;
        }
        let calls = fake.wait_calls("Fetch.continueWithAuth", 5, WAIT).await;
        let (mut provides, mut cancels) = (0i64, 0i64);
        for c in &calls {
            match c["params"]["authChallengeResponse"]["response"].as_str() {
                Some("ProvideCredentials") => provides += 1,
                Some("CancelAuth") => cancels += 1,
                _ => {}
            }
        }
        assert_eq!(
            provides, MAX_AUTH_ATTEMPTS,
            "应只代答 {MAX_AUTH_ATTEMPTS} 次，实际 {provides} 次"
        );
        assert!(
            cancels > 0,
            "超上限后必须发 CancelAuth 掐断重试循环，实际没有"
        );
        assert_eq!(
            wait_stats(&pa, (1, 5, 3, 0)).await,
            (1, 5, 3, 0),
            "计数不符 (enabled, required, answered, ignored)"
        );
    }

    /// Go `TestProxyAuthContinuesPausedRequests`：requestPaused 必须放行，否则页面白屏。
    #[tokio::test]
    async fn proxy_auth_continues_paused_requests() {
        let (fake, _c, _pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        fake.push(
            "Fetch.requestPaused",
            "S1",
            json!({
                "requestId": "p1",
                "request": {"url": "http://example.com/", "method": "GET"},
                "resourceType": "Document"
            }),
        )
        .await;
        let got = fake.wait_calls("Fetch.continueRequest", 1, WAIT).await;
        assert_eq!(
            got[0]["sessionId"], "S1",
            "continueRequest 参数不符: {}",
            got[0]
        );
        assert_eq!(
            got[0]["params"]["requestId"], "p1",
            "requestId 不符: {}",
            got[0]
        );
    }

    /// Go `TestProxyAuthDoesNotContinueAuthPaused`：被暂停来问认证的那条不能 continueRequest，
    /// 否则会打断认证流程（Chromium 报 Invalid state）。
    #[tokio::test]
    async fn proxy_auth_does_not_continue_auth_paused() {
        let (fake, _c, _pa) = setup().await;
        fake.wait_calls("Fetch.enable", 1, WAIT).await;

        fake.push(
            "Fetch.requestPaused",
            "S1",
            json!({
                "requestId": "authp",
                "authRequired": true,
                "request": {"url": "http://example.com/"}
            }),
        )
        .await;
        fake.push(
            "Fetch.authRequired",
            "S1",
            json!({
                "requestId": "authp",
                "request": {"url": "http://example.com/"},
                "authChallenge": {"source": "Proxy", "origin": "127.0.0.1:18080", "realm": "test"}
            }),
        )
        .await;
        fake.wait_calls("Fetch.continueWithAuth", 1, WAIT).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(
            fake.calls_of("Fetch.continueRequest").is_empty(),
            "认证暂停的请求不该 continueRequest，实际 {:?} 次",
            fake.calls_of("Fetch.continueRequest").len()
        );
    }

    /// Go `TestProxyAuthChainsHook`：注入侧先挂的处理器不能被顶掉。
    ///
    /// Rust 的事件分发是 `broadcast` 订阅（不是 Go 的覆盖式 `SetEventHook`），
    /// 所以"链式"的等价断言是：`start_proxy_auth` 之前就订阅的接收端照旧收到
    /// `Target.attachedToTarget`，同时新 page 会话也被 enable。
    #[tokio::test]
    async fn proxy_auth_chains_previously_registered_hook() {
        let fake = FakeCdp::start().await;
        let c = Client::connect(&fake.url).await.expect("连假 CDP 失败");
        // 模拟 inject_into 先挂的 hook：订阅同一条事件流。
        let mut prev = c.events();

        let pa = start_proxy_auth(&c, "win_chain", "u", "p")
            .await
            .expect("start_proxy_auth");

        // 新 page 会话 auto-attach：旧 hook 要跑到，新的 enable 也要发出去。
        fake.push(
            "Target.attachedToTarget",
            "",
            json!({
                "sessionId": "S2",
                "targetInfo": {"targetId": "T2", "type": "page", "url": "about:blank"}
            }),
        )
        .await;
        let en = fake.wait_calls("Fetch.enable", 2, WAIT).await;
        assert!(
            en.iter().any(|e| e["sessionId"] == "S2"),
            "新 page 会话没被 enable: {en:?}"
        );
        let ev = tokio::time::timeout(Duration::from_secs(2), prev.recv())
            .await
            .expect("旧 hook 等事件超时")
            .expect("事件流已关");
        assert_eq!(
            ev.method, "Target.attachedToTarget",
            "链式包装丢了旧 hook（auto-attach 注入会失效）"
        );
        assert_eq!(
            wait_stats(&pa, (2, 0, 0, 0)).await,
            (2, 0, 0, 0),
            "两个会话都该 enable"
        );
    }

    /// Go `TestProxyAuthSkipsWithoutCredentials`：没有用户名时不挂拦截（不然纯属浪费）。
    ///
    /// `start_proxy_auth` 已在开头早退（Go `startProxyAuth` 的空用户名分支）：
    /// 不 attach、不发 `Fetch.enable`、stats 全 0、不持 Client 克隆。
    #[tokio::test]
    async fn proxy_auth_skips_without_credentials() {
        let fake = FakeCdp::start().await;
        let c = Client::connect(&fake.url).await.expect("连假 CDP 失败");
        let pa = start_proxy_auth(&c, "w", "", "")
            .await
            .expect("无凭据时不该报错");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            fake.calls_of("Fetch.enable").is_empty(),
            "无凭据时不该 enable Fetch，实际 {:?} 次",
            fake.calls_of("Fetch.enable").len()
        );
        assert_eq!(pa.stats().0, 0, "无凭据时 stats 应为 0");
    }

    /// Go `TestProxyAuthNoPanicOnClosedClient`：连接关掉后事件进来不该 panic。
    ///
    /// `handle_event` 是私有的，只能在本模块直接调（panic 发生在 spawn 出来的任务里
    /// 会被运行时吞掉，测试察觉不到）。
    #[tokio::test]
    async fn proxy_auth_no_panic_on_closed_client() {
        let (_fake, c, pa) = setup().await;
        c.close();
        tokio::time::sleep(Duration::from_millis(50)).await;
        pa.handle_event(&CdpEvent {
            method: "Fetch.authRequired".to_string(),
            session_id: "S1".to_string(),
            params: json!({"requestId": "x", "authChallenge": {"source": "Proxy"}}),
        })
        .await;
        pa.handle_event(&CdpEvent {
            method: "Fetch.requestPaused".to_string(),
            session_id: "S1".to_string(),
            params: json!({"requestId": "y"}),
        })
        .await;
        // 走到这里没 panic 就是通过；顺手确认连接确实已关、事件里的命令一条都没落地。
        assert!(c.is_closed());
        assert!(
            _fake
                .calls_of("Fetch.continueWithAuth")
                .iter()
                .all(|x| x["params"]["requestId"] != "x"),
            "关闭后的连接不该再发出命令"
        );
    }
}
