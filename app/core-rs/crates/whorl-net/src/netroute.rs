//! 网络三模式 → 内核参数（Go `internal/netroute` 的直译）。
//!
//! 这一层只做一件事：给定 (网络配置, 窗口绑的代理, 环境变量) → 一个 [`Resolution`]，
//! 再由 [`Resolution::kernel_route`] 变成 [`Route`]（参数层的唯一输入）。
//! 所有调用方（Open / /args / /verify / CLI）都只读这一个结论，谁都不许再自己判断 mode。
//!
//! 三模式的语义（与 UI 文案必须一致）：
//!
//! - `direct` —— 明确不走任何代理。**忽略窗口绑的代理**，输出 `--no-proxy-server`。
//! - `system` —— 跟随宿主 HTTP(S)_PROXY / ALL_PROXY。没有环境代理时**回落**到窗口绑定的代理。
//! - `relay` —— 中转节点 + （可选）目标代理组成代理链，由 [`crate::relay`] 在本机 loopback
//!   上串起来，内核只看到一个 `socks5://127.0.0.1:port`。

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use whorl_model::network;
use whorl_model::{NetworkState, Proxy, Relay};

use crate::relay::{self, Upstream};

/// Chromium 的 --proxy-server 不支持 in-URL 认证，用户名密码走 CDP 407 拦截，
/// 这里只拼 scheme://host:port。直接复用 `whorl_model::Proxy::url()`。
pub(crate) fn proxy_url(p: &Proxy) -> String {
    p.url()
}

/// 环境代理变量，按优先级排列。
///
/// HTTP_PROXY 在前：它是最广泛被设置的（curl/wget 时代就有的约定）。
/// 小写形式并列 —— Linux 上两者都常见，而 Go 的 os.Getenv 大小写敏感，
/// 只认一个就会漏掉另一半用户（实测宿主环境里就有只写小写的情况）。
const ENV_PROXY_KEYS: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

/// Resolution 是一次网络解析的完整结论。字段刻意全是纯数据：
/// /network、/args、CLI 打印、参数构造都从它取，避免任何一处再自行推断。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    /// direct | system | relay（已规范化）
    pub mode: String,
    /// 最终 --proxy-server 的值，空 = 不设
    #[serde(rename = "proxyServer")]
    pub proxy_server: String,
    /// direct | env:KEY | relay-local | bound-proxy | relay-error | env:none
    pub source: String,
    /// true → 输出 --no-proxy-server
    #[serde(rename = "noProxy")]
    pub no_proxy: bool,
    #[serde(rename = "relayHost", skip_serializing_if = "String::is_empty")]
    pub relay_host: String,
    #[serde(rename = "relayProtocol", skip_serializing_if = "String::is_empty")]
    pub relay_protocol: String,
    #[serde(rename = "envKey", skip_serializing_if = "String::is_empty")]
    pub env_key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// 参数层要的形状直接复用 `whorl_kernel::Route`（四字段：mode / proxy_server / source / no_proxy；
/// json 名为 mode / proxyServer / source / noProxy，与 Go `kernel.Route` 一致）。
pub use whorl_kernel::Route;

impl Resolution {
    /// 把解析结论压成参数层要的形状。
    #[must_use]
    pub fn kernel_route(&self) -> Route {
        Route {
            mode: self.mode.clone(),
            proxy_server: self.proxy_server.clone(),
            source: self.source.clone(),
            no_proxy: self.no_proxy,
        }
    }

    /// Effective 是给 API/CLI 看的"实际生效"视图。
    ///
    /// 为什么要把 mode 也复述一遍：store 里存的是"用户选的"，这里是"最终解释后的"。
    /// 两者在 mode 非法时会被规范化（system），UI 需要能看见这个差异。
    #[must_use]
    pub fn effective(&self) -> serde_json::Map<String, serde_json::Value> {
        use serde_json::Value;
        let mut m = serde_json::Map::new();
        m.insert("mode".into(), Value::String(self.mode.clone()));
        m.insert(
            "proxyServer".into(),
            Value::String(self.proxy_server.clone()),
        );
        m.insert("source".into(), Value::String(self.source.clone()));
        m.insert("noProxy".into(), Value::Bool(self.no_proxy));
        // Go 的 nil slice 序列化为 null；非空才是数组。
        m.insert(
            "warnings".into(),
            if self.warnings.is_empty() {
                Value::Null
            } else {
                serde_json::to_value(&self.warnings).unwrap_or(Value::Null)
            },
        );
        if !self.relay_host.is_empty() {
            m.insert("relayHost".into(), Value::String(self.relay_host.clone()));
        }
        if !self.relay_protocol.is_empty() {
            m.insert(
                "relayProtocol".into(),
                Value::String(self.relay_protocol.clone()),
            );
        }
        if !self.env_key.is_empty() {
            m.insert("envKey".into(), Value::String(self.env_key.clone()));
        }
        if !self.target.is_empty() {
            m.insert("target".into(), Value::String(self.target.clone()));
        }
        m
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NetrouteError {
    /// relay 节点缺 host/port：目录没命中 / UI 只传了 id 而我们查不到 —— 配置错误，不是网络错误。
    #[error("relay 节点缺少 host/port（id={id:?}）")]
    RelayMissingHost { id: String },
    /// 本地转发器起不来（端口耗尽/权限异常）。
    #[error("{0}")]
    RelayStart(#[source] relay::RelayError),
}

/// Registry 缓存 relay 模式的本地转发器，保证"同一个 relay+target 组合只起一个 listener"。
///
/// 为什么必须复用：每次 Open 都新起一个 listener 的话，端口会一直涨；
/// 更要紧的是同一个窗口反复 open/close 会造成几十个 listener 泄漏在里面
/// （Close 只关进程，不关代理层）。缓存键里带 target，因为两个窗口
/// 绑不同代理时链的末端不同，不能共用一条隧道。
#[derive(Clone, Default)]
pub struct Registry {
    servers: Arc<Mutex<HashMap<String, relay::Server>>>,
}

/// `getenv` 回调：`None` 时读真实环境变量（允许测试注入）。
pub type GetEnv<'a> = Option<&'a dyn Fn(&str) -> String>;

/// NewRegistry 建一个空的注册表（测试与多实例场景用，进程内默认用 [`default_registry`]）。
#[must_use]
pub fn new_registry() -> Registry {
    Registry::default()
}

/// Default 返回进程级单例。
#[must_use]
pub fn default_registry() -> &'static Registry {
    static DEFAULT: OnceLock<Registry> = OnceLock::new();
    DEFAULT.get_or_init(Registry::default)
}

impl Registry {
    /// CloseAll 关掉所有本地转发器。进程退出/测试收尾时调用。
    /// 注意：不能"顺便重置成可复用状态" —— listener 一旦关掉，缓存里的地址就失效了，
    /// 必须连缓存一起清，否则下一次 ensure 会返回一个已经死掉的 127.0.0.1:port。
    pub async fn close_all(&self) {
        let servers: Vec<relay::Server> = {
            let mut g = self.servers.lock().await;
            let old = std::mem::take(&mut *g);
            old.into_values().collect()
        };
        for s in servers {
            let _ = s.close().await;
        }
    }

    /// Ensure 解析并**落实**：relay 模式会真的起本地转发器。
    ///
    /// 与 Go 的双返回值对应：`Ok(res)` 无错误；`Err((res, err))` 里 `res` 是回落结论
    /// （有目标代理走目标代理，没有才退回直连），调用方必须照样使用 `res`。
    #[allow(clippy::result_large_err)]
    pub async fn ensure(
        &self,
        st: NetworkState,
        target: Option<&Proxy>,
        getenv: GetEnv<'_>,
    ) -> Result<Resolution, (Resolution, NetrouteError)> {
        let mode = normalize_mode(&st.mode);
        match mode {
            network::DIRECT => {
                // 明确直连：绑了代理也不认（见包注释）。
                Ok(Resolution {
                    mode: mode.to_string(),
                    source: "direct".into(),
                    no_proxy: true,
                    ..Resolution::default()
                })
            }
            network::RELAY => self.ensure_relay(st, target, getenv).await,
            _ => Ok(plan_system(&st, target, getenv)),
        }
    }

    /// ensureRelay 起/复用本地转发器。
    #[allow(clippy::result_large_err)]
    async fn ensure_relay(
        &self,
        st: NetworkState,
        target: Option<&Proxy>,
        _getenv: GetEnv<'_>,
    ) -> Result<Resolution, (Resolution, NetrouteError)> {
        let mode = network::RELAY;
        let r = st.relay;
        let up = upstream_of(&r);
        let key = cache_key(&r, target);

        if !up.valid() {
            // 目录没命中 / UI 只传了 id 而我们查不到 —— 这是配置错误，不是网络错误。
            let err = NetrouteError::RelayMissingHost { id: r.id.clone() };
            let res = relay_fallback(
                mode,
                target,
                &format!("relay 节点缺少 host/port（id={}），无法起本地转发器", r.id),
            );
            return Err((res, err));
        }

        let mut g = self.servers.lock().await;
        if let Some(s) = g.get(&key) {
            return Ok(Resolution {
                mode: mode.to_string(),
                proxy_server: s.url(),
                source: "relay-local".into(),
                relay_host: up.addr(),
                relay_protocol: up.protocol.clone(),
                target: target_url(target),
                ..Resolution::default()
            });
        }
        let srv = match relay::start(relay::Options {
            relay: up.clone(),
            target: target_upstream(target),
            listen: String::new(),
        })
        .await
        {
            Ok(s) => s,
            Err(e) => {
                // 起不来（端口耗尽/权限异常）时不能让整个 open 失败：
                // 有目标代理就走目标代理（用户至少还能上网），没有才退回直连。
                let res = relay_fallback(mode, target, &format!("本地转发器启动失败: {e}"));
                return Err((res, NetrouteError::RelayStart(e)));
            }
        };
        g.insert(key, srv.clone());
        Ok(Resolution {
            mode: mode.to_string(),
            proxy_server: srv.url(),
            source: "relay-local".into(),
            relay_host: up.addr(),
            relay_protocol: up.protocol.clone(),
            target: target_url(target),
            ..Resolution::default()
        })
    }
}

/// cacheKey 是"同一个 relay + 同一个目标代理"的指纹。
fn cache_key(r: &Relay, target: Option<&Proxy>) -> String {
    let mut k = format!("{}:{}/{}", r.host, r.port, r.protocol);
    match target {
        Some(t) => {
            k.push('|');
            k.push_str(&proxy_url(t));
        }
        None => k.push('|'),
    }
    k
}

/// upstreamOf 把 model.Relay 转成 relay.Upstream。
fn upstream_of(r: &Relay) -> Upstream {
    let proto = if r.protocol.is_empty() {
        "socks5"
    } else {
        r.protocol.as_str()
    };
    Upstream {
        protocol: proto.to_string(),
        host: r.host.clone(),
        port: r.port,
        username: r.username.clone(),
        password: r.password.clone(),
    }
}

/// targetUpstream 把窗口绑定的代理转成链末端的一跳；None → None。
fn target_upstream(p: Option<&Proxy>) -> Option<Upstream> {
    let p = p?;
    if p.host.is_empty() || p.port <= 0 {
        return None;
    }
    let proto = if p.protocol.is_empty() {
        "http"
    } else {
        p.protocol.as_str()
    };
    Some(Upstream {
        protocol: proto.to_string(),
        host: p.host.clone(),
        port: p.port,
        username: p.username.clone(),
        password: p.password.clone(),
    })
}

/// Plan 只解析、不监听。给"不想产生副作用"的场合用（纯打印/预检）。
///
/// relay 模式返回 socks5://127.0.0.1:auto —— 那个 auto 是**故意的**：
/// 真实端口要 bind 之后才知道，伪造一个具体数字只会让人以为隧道已经在了。
pub fn plan(st: &NetworkState, target: Option<&Proxy>, getenv: GetEnv<'_>) -> Resolution {
    let mode = normalize_mode(&st.mode);
    match mode {
        network::DIRECT => Resolution {
            mode: mode.to_string(),
            source: "direct".into(),
            no_proxy: true,
            ..Resolution::default()
        },
        network::RELAY => {
            let up = upstream_of(&st.relay);
            if !up.valid() {
                return relay_fallback(
                    mode,
                    target,
                    &format!(
                        "relay 节点缺少 host/port（id={}），Plan 不监听",
                        st.relay.id
                    ),
                );
            }
            Resolution {
                mode: mode.to_string(),
                proxy_server: "socks5://127.0.0.1:auto".into(),
                source: "relay-local".into(),
                relay_host: up.addr(),
                relay_protocol: up.protocol.clone(),
                target: target_url(target),
                ..Resolution::default()
            }
        }
        _ => plan_system(st, target, getenv),
    }
}

/// relayFallback 是 relay 模式的两条退路。
fn relay_fallback(mode: &str, target: Option<&Proxy>, why: &str) -> Resolution {
    let mut res = Resolution {
        mode: mode.to_string(),
        warnings: vec![why.to_string()],
        ..Resolution::default()
    };
    if let Some(t) = target.filter(|t| !t.host.is_empty()) {
        res.proxy_server = proxy_url(t);
        res.source = "relay-error".into();
        res.target = proxy_url(t);
        return res;
    }
    res.no_proxy = true;
    res.source = "relay-error".into();
    res
}

/// planSystem 处理 system 模式（也是所有未知 mode 的落点）。
fn plan_system(st: &NetworkState, target: Option<&Proxy>, getenv: GetEnv<'_>) -> Resolution {
    let mode = normalize_mode(&st.mode);
    let mut res = Resolution {
        mode: mode.to_string(),
        ..Resolution::default()
    };
    if mode != st.mode && !st.mode.is_empty() {
        res.warnings
            .push(format!("mode={:?} 非法，按 system 处理", st.mode));
    }
    for key in ENV_PROXY_KEYS {
        let v = lookup(getenv, key);
        if v.is_empty() {
            continue;
        }
        let (norm, warn) = normalize_proxy(&v);
        res.proxy_server = norm;
        res.source = format!("env:{key}");
        res.env_key = key.to_string();
        if !warn.is_empty() {
            res.warnings.push(warn);
        }
        if let Some(t) = target.filter(|t| !t.host.is_empty()) {
            res.warnings.push(format!(
                "窗口绑定了代理（{}），但当前 system 模式优先使用环境代理 {key}（{}），窗口绑定代理已被覆盖",
                proxy_url(t),
                res.proxy_server
            ));
        }
        return res;
    }
    if let Some(t) = target.filter(|t| !t.host.is_empty() && t.port > 0) {
        // 环境没有代理，但窗口绑了代理 —— 必须继续用它。
        // 默认 mode 就是 system，如果这里直接 NoProxy，所有存量配置都会失效。
        res.proxy_server = proxy_url(t);
        res.source = "bound-proxy".into();
        res.target = proxy_url(t);
        return res;
    }
    res.no_proxy = true;
    res.source = "env:none".into();
    res
}

/// lookup 统一 getenv 语义：None 用 std::env::var（允许测试注入）。
fn lookup(getenv: GetEnv<'_>, key: &str) -> String {
    let v = match getenv {
        None => std::env::var(key).unwrap_or_default(),
        Some(f) => f(key),
    };
    v.trim().to_string()
}

/// normalizeProxy 把环境变量的值规范化成 --proxy-server 认的形态。
///
/// 两个真实存在的坑：
///  1. curl 的用户习惯把 ALL_PROXY 写成 socks5h://host:port。Chromium 不认识
///     socks5h（那是 curl 的写法），传给 --proxy-server 会被直接判成无效代理，
///     结果是"配了代理却完全不走"，而且没有任何报错。
///  2. 很多环境变量写成裸 host:port（没有 scheme）。Chromium 会把它当成
///     "socks4 的 host" 之类去猜，行为不稳定，补 http:// 才是确定语义。
pub(crate) fn normalize_proxy(v: &str) -> (String, String) {
    let mut warn = String::new();
    let mut v = v.to_string();
    if v.to_ascii_lowercase().starts_with("socks5h://") {
        v = format!("socks5://{}", &v["socks5h://".len()..]);
    }
    if !v.contains("://") {
        v = format!("http://{v}");
    }
    // 带认证的 in-URL 写法：Chromium 不会用它做代理认证（407 得靠 CDP 拦截），
    // 但会解析出 host:port，所以保留；只是提醒一句，免得用户以为认证生效了。
    if url_has_userinfo(&v) {
        warn = format!(
            "环境代理 {v} 带认证信息，Chromium 的 --proxy-server 不支持 in-URL 认证（需 CDP 407 拦截）"
        );
    }
    (v, warn)
}

/// Go `url.Parse(v)` 成功且 `u.User != nil` 的近似：scheme 之后、authority 结束前含 `@`。
fn url_has_userinfo(v: &str) -> bool {
    let Some((_, rest)) = v.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// normalizeMode 把空值/非法值收敛到 system。
pub(crate) fn normalize_mode(m: &str) -> &'static str {
    match m {
        network::DIRECT => network::DIRECT,
        network::SYSTEM => network::SYSTEM,
        network::RELAY => network::RELAY,
        _ => network::SYSTEM,
    }
}

fn target_url(p: Option<&Proxy>) -> String {
    match p {
        Some(p) if !p.host.is_empty() => proxy_url(p),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
