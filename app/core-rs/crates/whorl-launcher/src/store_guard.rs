//! 窗口内商店安装去重：通过浏览器级 CDP（`--remote-debugging-pipe`）拦截商店 CRX 下载。
//!
//! Chrome 原生商店安装器的 CRX 请求不经过扩展 DNR/webRequest，但会被浏览器级
//! `Fetch.enable` 暂停。命中扩展库已有扩展时：
//! 1. `Extensions.loadUnpacked` 直接从库目录热加载（不下载 CRX）；
//! 2. `Fetch.failRequest(Aborted)` 取消商店原生下载；
//! 3. 回调把扩展勾选（`plugin_id`）写入目标窗口。

use std::sync::Arc;

use serde_json::json;
use tokio::sync::broadcast;
use whorl_cdp::{CdpEvent, Client, PipeCdp};
use whorl_model::Extension;
use whorl_store::Store;

const CRX_FETCH_PATTERN: &str = "https://clients2.google.com/service/update2/crx*";

/// 商店拦截命中扩展库后的回调（如绑定到窗口 `plugin_id`、通知会话状态）。
pub trait StoreInstallListener: Send + Sync {
    fn on_store_installed(&self, window_id: &str, store_id: &str, ext: &Extension);
}

/// 从 CRX 更新请求 URL 里提取 32 位商店 id（`x=id%3D<32>`、`x=id=<32>` 或裸 32 位串）。
#[must_use]
pub fn store_id_from_crx_url(url: &str) -> Option<String> {
    for marker in ["x=id%3D", "x=id="] {
        if let Some(pos) = url.find(marker) {
            let tail = &url[pos + marker.len()..];
            let cand: String = tail.chars().take(32).collect();
            if is_store_id(&cand) {
                return Some(cand);
            }
        }
    }
    let lower = url.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for start in 0..bytes.len().saturating_sub(31) {
        let slice = &lower[start..start + 32];
        if is_store_id(slice) {
            return Some(slice.to_string());
        }
    }
    None
}

fn is_store_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn find_library_ext(store: &Store, store_id: &str) -> Option<Extension> {
    store.list_extensions().into_iter().find(|e| {
        e.enabled
            && !e.path.is_empty()
            && (e.id.eq_ignore_ascii_case(store_id) || e.crx_id.eq_ignore_ascii_case(store_id))
    })
}

/// 商店拦截可用的浏览器级 CDP 通道（管道或调试 WebSocket）。
#[derive(Clone)]
pub enum StoreCdp {
    Pipe(PipeCdp),
    Ws(Client),
}

impl StoreCdp {
    async fn send(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, whorl_cdp::CdpError> {
        match self {
            StoreCdp::Pipe(c) => c.send(method, params, None).await,
            StoreCdp::Ws(c) => c.send(None, method, params).await,
        }
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        match self {
            StoreCdp::Pipe(c) => c.events(),
            StoreCdp::Ws(c) => c.events(),
        }
    }

    pub async fn create_target(&self, url: &str) -> Result<String, whorl_cdp::CdpError> {
        match self {
            StoreCdp::Pipe(c) => c.create_target(url).await,
            StoreCdp::Ws(c) => c.create_target(url).await,
        }
    }

    async fn wait_closed(&self) {
        match self {
            StoreCdp::Pipe(c) => c.closed().await,
            StoreCdp::Ws(c) => c.done().await,
        }
    }
}

impl From<PipeCdp> for StoreCdp {
    fn from(c: PipeCdp) -> Self {
        StoreCdp::Pipe(c)
    }
}

impl From<Client> for StoreCdp {
    fn from(c: Client) -> Self {
        StoreCdp::Ws(c)
    }
}

/// 目标窗口里该扩展是否已有运行目标（service worker / background page）。
pub async fn is_extension_running(cdp: &StoreCdp, ids: &[&str]) -> bool {
    let Ok(v) = cdp.send("Target.getTargets", json!({})).await else {
        return false;
    };
    let prefixes: Vec<String> = ids
        .iter()
        .filter(|id| !id.is_empty())
        .map(|id| format!("chrome-extension://{id}/"))
        .collect();
    if prefixes.is_empty() {
        return false;
    }
    v.get("targetInfos")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter().any(|t| {
                t.get("url")
                    .and_then(|u| u.as_str())
                    .is_some_and(|url| prefixes.iter().any(|p| url.starts_with(p.as_str())))
            })
        })
        .unwrap_or(false)
}

fn library_ext_matches_store(cdp_path: &str) -> bool {
    let Ok(raw) = std::fs::read(std::path::Path::new(cdp_path).join("manifest.json")) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&raw)
        .ok()
        .and_then(|m| m.get("key").and_then(|k| k.as_str()).map(str::to_string))
        .is_some_and(|k| !k.trim().is_empty())
}

/// 在窗口里从库目录热加载扩展（若该扩展尚未运行且 manifest 含 key 保证 ID 不变）。
pub async fn live_load_from_library(cdp: &StoreCdp, _store: &Store, ext: &Extension) -> bool {
    if !library_ext_matches_store(&ext.path) {
        return false;
    }
    let id1 = ext.id.as_str();
    let id2 = ext.crx_id.as_str();
    if is_extension_running(cdp, &[id1, id2]).await {
        return true;
    }
    cdp.send("Extensions.loadUnpacked", json!({"path": ext.path}))
        .await
        .is_ok()
}

fn fail_paused(cdp: &StoreCdp, request_id: &str) {
    let cdp = cdp.clone();
    let request_id = request_id.to_string();
    tokio::spawn(async move {
        let _ = cdp
            .send(
                "Fetch.failRequest",
                json!({"requestId": request_id, "errorReason": "Aborted"}),
            )
            .await;
    });
}

/// 在浏览器级 CDP 上启动拦截循环。连接关闭时退出。
pub fn spawn_crx_interceptor(
    cdp: impl Into<StoreCdp>,
    store: Store,
    window_id: String,
    listener: Arc<dyn StoreInstallListener>,
) {
    let cdp = cdp.into();
    tokio::spawn(async move {
        let mut events: broadcast::Receiver<CdpEvent> = cdp.events();
        if cdp
            .send(
                "Fetch.enable",
                json!({"patterns": [{"urlPattern": CRX_FETCH_PATTERN, "handleRequests": true}]}),
            )
            .await
            .is_err()
        {
            tracing::warn!("启用商店 CRX 拦截失败");
            return;
        }
        loop {
            tokio::select! {
                _ = cdp.wait_closed() => break,
                ev = events.recv() => {
                    let Ok(ev) = ev else {
                        if events.is_closed() { break; }
                        continue;
                    };
                    if ev.method != "Fetch.requestPaused" {
                        continue;
                    }
                    let request_id = ev
                        .params
                        .get("requestId")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let url = ev
                        .params
                        .get("request")
                        .and_then(|r| r.get("url"))
                        .and_then(|x| x.as_str())
                        .unwrap_or_default();
                    if request_id.is_empty() {
                        continue;
                    }
                    let store_id = store_id_from_crx_url(url);
                    let existing = store_id.as_deref().and_then(|sid| find_library_ext(&store, sid));
                    match (existing, store_id) {
                        (Some(ext), Some(sid)) if library_ext_matches_store(&ext.path) || is_extension_running(&cdp, &[ext.id.as_str(), ext.crx_id.as_str()]).await => {
                            let loaded = live_load_from_library(&cdp, &store, &ext).await;
                            if loaded {
                                tracing::info!(
                                    "[ext] 窗口 {} 安装商店扩展 {} 命中扩展库，直接挂载不重复下载",
                                    if window_id.is_empty() { "store-browser" } else { &window_id },
                                    sid
                                );
                            }
                            fail_paused(&cdp, &request_id);
                            listener.on_store_installed(&window_id, &sid, &ext);
                        }
                        _ => {
                            let _ = cdp
                                .send("Fetch.continueRequest", json!({"requestId": request_id}))
                                .await;
                        }
                    }
                }
            }
        }
    });
}

/// 把扩展库条目勾选到窗口 `plugin_id`（`plugin_all` 已覆盖时不重复写 `plugin_id`）。
pub fn bind_extension_to_window(store: &Store, window_id: &str, ext: &Extension) {
    if window_id.is_empty() {
        return;
    }
    if let Err(e) = store.patch_window(window_id, |w| {
        if !w.plugin_all && !w.plugin_id.contains(&ext.id) {
            w.plugin_id.push(ext.id.clone());
        }
    }) {
        tracing::warn!(%e, window_id, extension_id = ext.id, "商店扩展自动勾选写入失败");
    }
}

#[cfg(test)]
mod tests {
    use super::store_id_from_crx_url;

    #[test]
    fn extracts_store_id_from_update_url() {
        assert_eq!(
            store_id_from_crx_url(
                "https://clients2.google.com/service/update2/crx?response=redirect&os=win&nacl_arch=x86-64&prodversion=159.0&acceptformat=crx3&x=id%3Daapbdbdomjkkjkaonfhkkikfgjllcleb%26uc"
            )
            .as_deref(),
            Some("aapbdbdomjkkjkaonfhkkikfgjllcleb")
        );
        assert_eq!(store_id_from_crx_url("https://example.com/a.zip"), None);
    }
}
