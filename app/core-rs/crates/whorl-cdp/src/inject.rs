//! 暂停点注入与首文档兜底（Go launcher.go 的 injectSession / fallbackInjectCurrentDoc）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

use crate::client::{Client, PROBE_TARGET_TITLE};
use crate::error::CdpError;
use crate::probe::applied_probe_js;

const INJECT_DEADLINE_PAGE: Duration = Duration::from_secs(3);
const INJECT_DEADLINE_IFRAME: Duration = Duration::from_millis(1500);
const INJECT_DEADLINE_WORKER: Duration = Duration::from_secs(2);

/// Go：`MarkerHintOf` — 从脚本文本取标记名；空脚本返回空串（表示"按形状发现"），
/// 非空但取不到时退化为 `__fpv1__`。
#[must_use]
pub fn marker_hint_of(script: &str) -> String {
    const KEY: &str = "\"markerKey\":\"";
    if script.is_empty() {
        return String::new();
    }
    if let Some(i) = script.find(KEY) {
        let rest = &script[i + KEY.len()..];
        if let Some(j) = rest.find('"')
            && j > 0
        {
            let name = &rest[..j];
            let valid =
                name.len() <= 32 && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
            if valid {
                return name.to_string();
            }
        }
    }
    "__fpv1__".to_string()
}

/// Go：`injectDeadlineFor`。
#[must_use]
pub fn inject_deadline_for(target_type: &str) -> Duration {
    match target_type {
        "iframe" => INJECT_DEADLINE_IFRAME,
        "worker" | "service_worker" | "shared_worker" | "worklet" => INJECT_DEADLINE_WORKER,
        _ => INJECT_DEADLINE_PAGE,
    }
}

fn short_sid(sid: &str) -> &str {
    if sid.len() > 8 { &sid[..8] } else { sid }
}

/// 派生的 `Target.attachedToTarget` 事件参数。
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedToTarget {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub target_info: crate::client::TargetInfo,
    #[serde(default)]
    pub waiting_for_debugger: bool,
}

/// 对应 Go `attachHandler` 的处理器：对新 target 起一次 `inject_session`。
///
/// 每个 `Client` 只注册一次（与 Go 的覆盖语义一致）；`script` 在注册时固定。
///
/// 处理器任务只持 `WeakClient`：调用方把 `Client` 全部 drop 之后 `upgrade` 失败 / 事件通道关闭，
/// 任务自己退出并从注册表摘掉。Go 侧 hook 挂在 client 上、没有独立 goroutine 持有 client ——
/// 这里若持强引用，`Client::drop` 的 `Arc::strong_count == 1` 永不成立，连接与 socket 永久泄漏。
pub fn attach_handler(client: &Client, script: &str) {
    let script = script.to_string();
    let key = client.shared_id();
    let handlers = handler_registry();
    let mut map = lock(handlers);
    if map.contains_key(&key) {
        return;
    }
    // 任务侧只留弱引用：连接归调用方的 Client 所有，任务不吊着它。
    let weak = client.downgrade();
    // 订阅必须在 spawn 之前建立：否则事件先到、任务还没开始跑就会漏掉。
    let mut rx = client.events();
    let handle = tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) if ev.method == "Target.attachedToTarget" => {
                    let Ok(p) = serde_json::from_value::<AttachedToTarget>(ev.params) else {
                        continue;
                    };
                    if p.session_id.is_empty() {
                        continue;
                    }
                    let Some(c) = weak.upgrade() else {
                        break;
                    };
                    let s = script.clone();
                    let target_type = p.target_info.target_type.clone();
                    let fallback_key = if p.target_info.target_id.is_empty() {
                        p.session_id.clone()
                    } else {
                        p.target_info.target_id.clone()
                    };
                    tokio::spawn(async move {
                        inject_session(
                            &c,
                            &p.session_id,
                            &target_type,
                            &s,
                            p.waiting_for_debugger,
                            &fallback_key,
                        )
                        .await;
                    });
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
        // 任务结束即从注册表摘掉自己，别让 JoinHandle 越攒越多。
        lock(handler_registry()).remove(&key);
    });
    map.insert(key, handle);
}

fn handler_registry() -> &'static Mutex<HashMap<usize, tokio::task::JoinHandle<()>>> {
    static REG: OnceLock<Mutex<HashMap<usize, tokio::task::JoinHandle<()>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 当前还活着的注入处理器任务数（测试与诊断用：长跑 serve 必须回到 0）。
#[doc(hidden)]
#[must_use]
pub fn active_handler_count() -> usize {
    lock(handler_registry()).len()
}

/// 这条连接上是否还挂着注入处理器任务（测试用：Client 全 drop 后必须变 false）。
#[doc(hidden)]
#[must_use]
pub fn attach_handler_registered(client: &Client) -> bool {
    attach_handler_registered_id(client.shared_id())
}

/// 同 [`attach_handler_registered`]，但按连接编号查（调用方已经 drop 掉 `Client` 时用）。
#[doc(hidden)]
#[must_use]
pub fn attach_handler_registered_id(id: usize) -> bool {
    lock(handler_registry()).contains_key(&id)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 对应 Go `injectSession`：在暂停点上排 enable / addScript / evaluate，然后放行。
///
/// 放行（`Runtime.runIfWaitingForDebugger`）用 `send_nowait` 写出，绝不等待暂停中的
/// target 回包；无论中途在哪失败，deferred 的 once 放行都会执行。
pub async fn inject_session(
    client: &Client,
    sid: &str,
    target_type: &str,
    script: &str,
    waiting: bool,
    fallback_key: &str,
) {
    let _ = waiting;
    let deadline = inject_deadline_for(target_type);
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let rel_flag = Arc::clone(&released);
    let rel_client = client.clone();
    let rel_sid = sid.to_string();
    let rel_type = target_type.to_string();
    let release = move || {
        if rel_flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let c = rel_client.clone();
        let s = rel_sid.clone();
        let t = rel_type.clone();
        tokio::spawn(async move {
            match c
                .send_nowait(Some(&s), "Runtime.runIfWaitingForDebugger", Value::Null)
                .await
            {
                Err(e) => tracing::warn!(target = %short_sid(&s), target_type = %t, error = %e,
                    "[inject] runIfWaitingForDebugger 发送失败"),
                Ok(handle) => {
                    if let Err(e) = handle.wait().await {
                        tracing::warn!(target = %short_sid(&s), target_type = %t, error = %e,
                            "[inject] runIfWaitingForDebugger 失败");
                    }
                }
            }
        });
    };

    // watchdog：到点强制放行（用独立的一次性计时任务，主流程结束时取消）。
    let wd_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wd_fired = Arc::clone(&wd_flag);
    let wd_release = {
        let released = Arc::clone(&released);
        let rel_client = client.clone();
        let rel_sid = sid.to_string();
        let rel_type = target_type.to_string();
        move || {
            if released.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            tracing::warn!(target = %short_sid(&rel_sid), target_type = %rel_type,
                "[inject] 注入超时，强制放行以免白屏");
            let c = rel_client.clone();
            let s = rel_sid.clone();
            tokio::spawn(async move {
                let _ = c
                    .send_nowait(Some(&s), "Runtime.runIfWaitingForDebugger", Value::Null)
                    .await;
            });
        }
    };
    let wd_sleep = tokio::time::sleep(deadline);
    tokio::pin!(wd_sleep);

    let work = async {
        match target_type {
            "page" | "iframe" | "webview" | "background_page" | "app" => {
                if let Err(e) = client
                    .send_nowait(Some(sid), "Page.enable", Value::Null)
                    .await
                {
                    tracing::warn!(target = %short_sid(sid), error = %e, "[inject] Page.enable 发送失败");
                    return;
                }
                if let Err(e) = client
                    .send_nowait(
                        Some(sid),
                        "Page.addScriptToEvaluateOnNewDocument",
                        json!({ "source": script }),
                    )
                    .await
                {
                    tracing::warn!(target = %short_sid(sid), error = %e, "[inject] addScript 发送失败");
                    return;
                }
                if let Err(e) = client
                    .send_nowait(
                        Some(sid),
                        "Runtime.evaluate",
                        json!({
                            "expression": script,
                            "silent": true,
                            "returnByValue": false,
                            "awaitPromise": false,
                        }),
                    )
                    .await
                {
                    tracing::warn!(target = %short_sid(sid), error = %e, "[inject] 首文档 evaluate 发送失败");
                }
                // 立刻放行（写序保证三条命令先到）。
                {
                    let flag = Arc::clone(&released);
                    let c = client.clone();
                    let st = sid.to_string();
                    if !flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        tokio::spawn(async move {
                            if let Ok(h) = c
                                .send_nowait(
                                    Some(&st),
                                    "Runtime.runIfWaitingForDebugger",
                                    Value::Null,
                                )
                                .await
                            {
                                tokio::spawn(async move {
                                    if let Err(e) = h.wait().await {
                                        tracing::warn!(error = %e, "[inject] runIfWaitingForDebugger 失败");
                                    }
                                });
                            }
                        });
                    }
                }
                arm_auto_attach(client, sid, target_type).await;
                let c = client.clone();
                let st = sid.to_string();
                let ty = target_type.to_string();
                let sc = script.to_string();
                let hint = marker_hint_of(script);
                let key = fallback_key.to_string();
                tokio::spawn(async move {
                    fallback_inject_current_doc(&c, &st, &ty, &sc, &hint, &key).await;
                });
            }
            "worker" | "service_worker" | "shared_worker" | "worklet" => {
                if let Err(e) = client
                    .send_nowait(Some(sid), "Runtime.enable", Value::Null)
                    .await
                {
                    tracing::warn!(target = %short_sid(sid), error = %e, "[inject] Runtime.enable 发送失败");
                }
                if let Err(e) = client
                    .send_nowait(
                        Some(sid),
                        "Runtime.evaluate",
                        json!({
                            "expression": script,
                            "silent": true,
                            "returnByValue": false,
                            "awaitPromise": false,
                        }),
                    )
                    .await
                {
                    tracing::warn!(target = %short_sid(sid), error = %e, "[inject] worker 注入发送失败");
                }
                {
                    let flag = Arc::clone(&released);
                    if !flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        let c = client.clone();
                        let st = sid.to_string();
                        tokio::spawn(async move {
                            let _ = c
                                .send_nowait(
                                    Some(&st),
                                    "Runtime.runIfWaitingForDebugger",
                                    Value::Null,
                                )
                                .await;
                        });
                    }
                }
            }
            _ => {
                let flag = Arc::clone(&released);
                if !flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let c = client.clone();
                    let st = sid.to_string();
                    tokio::spawn(async move {
                        let _ = c
                            .send_nowait(Some(&st), "Runtime.runIfWaitingForDebugger", Value::Null)
                            .await;
                    });
                }
            }
        }
    };

    tokio::select! {
        _ = work => {}
        _ = &mut wd_sleep => {
            if !wd_fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
                wd_release();
            }
        }
    }
    // 主流程结束仍确保已放行（若 watchdog 没触发）。
    if !released.load(std::sync::atomic::Ordering::SeqCst) {
        release();
    }
}

/// Go：`armAutoAttach` — 只对能拥有子 target 的类型开会话级 auto-attach。
pub async fn arm_auto_attach(client: &Client, sid: &str, target_type: &str) {
    match target_type {
        "page" | "iframe" | "webview" | "background_page" => {}
        _ => return,
    }
    if let Err(e) = client
        .send_nowait(
            Some(sid),
            "Target.setAutoAttach",
            json!({
                "autoAttach": true,
                "waitForDebuggerOnStart": true,
                "flatten": true,
            }),
        )
        .await
    {
        tracing::warn!(target = %short_sid(sid), error = %e, "[inject] 会话 autoAttach 发送失败");
    }
}

/// 对应 Go `originalURLOf`：优先历史项里 currentIndex 的 URL，退回 location.href。
pub async fn original_url_of(client: &Client, sid: &str, timeout: Duration) -> String {
    let mut hist = client.navigation_history(sid).await.unwrap_or_default();
    if hist.current_index >= 0
        && let Some(e) = hist.entries.get_mut(hist.current_index as usize)
        && !e.url.is_empty()
    {
        return std::mem::take(&mut e.url);
    }
    match client
        .eval_with_timeout(
            sid,
            "(function(){try{return String(location.href||'')}catch(e){return ''}})()",
            timeout,
        )
        .await
    {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

/// 对应 Go `fallbackInjectCurrentDoc`：探测当前 document，没有补丁就补一次。
pub async fn fallback_inject_current_doc(
    client: &Client,
    sid: &str,
    target_type: &str,
    script: &str,
    marker_hint: &str,
    key: &str,
) {
    if !client.claim_fallback(key) {
        return;
    }
    let did = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let did_flag = Arc::clone(&did);
    let cleanup_client = client.clone();
    let cleanup_key = key.to_string();
    // 用 guard 在函数末尾归还名额：未真正兜底时 release。
    struct Guard {
        did: Arc<std::sync::atomic::AtomicBool>,
        client: Client,
        key: String,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.did.load(std::sync::atomic::Ordering::SeqCst) {
                self.client.release_fallback(&self.key);
            }
        }
    }
    let _guard = Guard {
        did: did_flag,
        client: cleanup_client.clone(),
        key: cleanup_key,
    };

    let _ = client
        .send_with_timeout(
            Some(sid),
            "Page.enable",
            Value::Null,
            Duration::from_secs(12),
        )
        .await;
    let _ = client
        .send_with_timeout(
            Some(sid),
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": script }),
            Duration::from_secs(12),
        )
        .await;

    let probe = applied_probe_js(marker_hint);
    for _ in 0..10 {
        if client.is_closed() {
            return;
        }
        let eval = client
            .eval_with_timeout(sid, &probe, Duration::from_secs(12))
            .await;
        if let Ok(Value::Bool(true)) = eval {
            return;
        }
        let rstate = client
            .eval_with_timeout(
                sid,
                "(function(){try{return String(document.readyState||'')}catch(e){return ''}})()",
                Duration::from_secs(12),
            )
            .await;
        if let Ok(Value::String(rs)) = rstate
            && rs == "complete"
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }

    let url = original_url_of(client, sid, Duration::from_secs(12)).await;
    if url.is_empty() || url == "about:blank" {
        did.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = client
            .send_with_timeout(
                Some(sid),
                "Runtime.evaluate",
                json!({
                    "expression": script,
                    "silent": true,
                    "returnByValue": false,
                }),
                Duration::from_secs(12),
            )
            .await
        {
            tracing::warn!(target = %short_sid(sid), error = %e, "[inject] about:blank 直接注入失败");
            return;
        }
        tracing::info!(target = %short_sid(sid), "[inject] about:blank 直接注入：已对当前 document 打补丁");
        return;
    }
    if url.starts_with("chrome://")
        || url.starts_with("devtools://")
        || url.starts_with("chrome-extension://")
    {
        return;
    }
    did.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Err(e) = client
        .send_with_timeout(
            Some(sid),
            "Page.navigate",
            json!({ "url": "about:blank" }),
            Duration::from_secs(12),
        )
        .await
    {
        tracing::warn!(target = %short_sid(sid), target_type, error = %e,
            "[inject] 兜底注入失败: navigate about:blank 出错");
        return;
    }
    let _ = client.wait_load_once(sid, Duration::from_secs(3)).await;
    if client.is_closed() {
        return;
    }
    if let Err(e) = client
        .send_with_timeout(
            Some(sid),
            "Page.navigate",
            json!({ "url": url }),
            Duration::from_secs(12),
        )
        .await
    {
        tracing::warn!(target = %short_sid(sid), target_type, error = %e,
            "[inject] 兜底注入失败: 回原 URL 出错");
        return;
    }
    let short_url = if url.len() > 80 { &url[..80] } else { &url };
    tracing::info!(target = %short_sid(sid), target_type, url = %short_url,
        "[inject] 兜底注入：首文档未带补丁，已 navigate 往返一次");
}

/// 预热用：验证探针页标题常量在本模块可见。
pub(crate) const _PROBE_TITLE: &str = PROBE_TARGET_TITLE;

/// 把 CdpError 转成日志里 Go 的 `%v` 风格字符串（保留给调用方）。
#[must_use]
pub fn error_text(e: &CdpError) -> String {
    e.to_string()
}
