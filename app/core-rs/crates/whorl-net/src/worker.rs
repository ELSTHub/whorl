//! 常驻网络线程：把 `Registry::ensure`（future 捕获非 `Sync` 的 `getenv` 闭包，不是 `Send`）
//! 投递到进程级 `whorl-netroute` 线程执行，供 HTTP API / MCP 等异步入口直接 `.await`。
//!
//! 由 `whorl-server::runtime` 的 `ensure_network` / `ensure_network_for` 下沉而来，
//! 行为与文案逐字不变；relay 模式起的本地 listener 任务由该常驻 runtime 持续驱动。

use std::sync::OnceLock;

use whorl_model::{NetworkState, Proxy, network};

use crate::Resolution;

type NetJob = (
    NetworkState,
    Option<Proxy>,
    tokio::sync::oneshot::Sender<Result<Resolution, (Resolution, String)>>,
);

fn net_worker() -> Option<&'static tokio::sync::mpsc::UnboundedSender<NetJob>> {
    static WORKER: OnceLock<Option<tokio::sync::mpsc::UnboundedSender<NetJob>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<NetJob>();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let spawned = std::thread::Builder::new()
                .name("whorl-netroute".to_string())
                .spawn(move || {
                    rt.block_on(async move {
                        while let Some((state, px, reply)) = rx.recv().await {
                            let out = match crate::default_registry()
                                .ensure(state, px.as_ref(), None)
                                .await
                            {
                                Ok(r) => Ok(r),
                                Err((r, e)) => Err((r, e.to_string())),
                            };
                            let _ = reply.send(out);
                        }
                    });
                });
            if spawned.is_err() {
                return None;
            }
            Some(tx)
        })
        .as_ref()
}

/// 窗口绑了有效代理时优先走窗口代理：旧版遗留或误设的 `network.mode=direct` 不得把
/// 已绑定代理的窗口强行走 `--no-proxy-server` 直连而泄露真实 IP。只有未绑定代理的
/// 窗口才受全局 `direct` 直连模式约束。
fn network_state_for_window(state: NetworkState, px: Option<&Proxy>) -> NetworkState {
    if state.mode == network::DIRECT && px.is_some_and(|p| !p.host.trim().is_empty() && p.port > 0)
    {
        return NetworkState {
            mode: network::SYSTEM.to_string(),
            ..state
        };
    }
    state
}

/// 按窗口绑定代理修正网络模式后的 [`ensure_network`]（HTTP open / MCP `open_window` 使用）。
pub async fn ensure_network_for(
    state: NetworkState,
    px: Option<Proxy>,
) -> (Resolution, Option<String>) {
    let state = network_state_for_window(state, px.as_ref());
    ensure_network(state, px).await
}

/// `netroute.Default().Ensure(store.Network(), px, os.Getenv)` 的异步入口。
///
/// 返回 `(Resolution, Option<err>)`：`Err` 时 `res` 是回落结论，调用方照样使用
/// （Go 的双返回值语义）。
pub async fn ensure_network(
    state: NetworkState,
    px: Option<Proxy>,
) -> (Resolution, Option<String>) {
    let Some(tx) = net_worker() else {
        return (
            Resolution::default(),
            Some("网络链路线程未能启动".to_string()),
        );
    };
    let (reply_tx, reply_rx) =
        tokio::sync::oneshot::channel::<Result<Resolution, (Resolution, String)>>();
    if tx.send((state, px, reply_tx)).is_err() {
        return (
            Resolution::default(),
            Some("网络链路线程已退出".to_string()),
        );
    }
    match reply_rx.await {
        Ok(Ok(r)) => (r, None),
        Ok(Err((r, e))) => (r, Some(e)),
        Err(_) => (Resolution::default(), Some("网络链路任务失败".to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_proxy_overrides_legacy_direct_mode_only_for_window() {
        let px = Proxy {
            host: "198.51.100.1".into(),
            port: 8080,
            ..Proxy::default()
        };
        let direct = NetworkState {
            mode: network::DIRECT.into(),
            ..NetworkState::default()
        };
        let fixed = network_state_for_window(direct.clone(), Some(&px));
        assert_eq!(fixed.mode, network::SYSTEM);
        assert_eq!(
            network_state_for_window(direct.clone(), None).mode,
            network::DIRECT
        );
        let dead = Proxy {
            host: String::new(),
            port: 0,
            ..Proxy::default()
        };
        assert_eq!(
            network_state_for_window(direct, Some(&dead)).mode,
            network::DIRECT
        );
    }

    #[tokio::test]
    async fn direct_mode_ensure_never_uses_relay_or_proxy() {
        let state = NetworkState {
            mode: network::DIRECT.into(),
            ..NetworkState::default()
        };
        let (res, err) = ensure_network(state, None).await;
        assert!(err.is_none(), "{err:?}");
        assert!(res.no_proxy);
        assert_eq!(res.mode, network::DIRECT);
    }
}
