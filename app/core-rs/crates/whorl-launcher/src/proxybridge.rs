//! 生产零 CDP 路径的代理认证桥接线（纯决策函数；真正的监听在 `whorl-proxybridge`）。
//!
//! 决策：这次启动的 `--proxy-server` 是不是一个带凭据、需要本地桥的
//! `http://` / `https://` / `socks5://` / `socks5h://` 上游。
//! - 调试路径（`debug_cdp`）保留旧的 CDP Fetch 407 拦截，不走桥。
//! - 凭据优先取 URL 里的 userinfo（`HTTP_PROXY=http://u:p@host:port`），
//!   否则取窗口绑定代理的用户名/密码（`route.proxy_server == Proxy::url()` 时）。

use whorl_kernel::Route;
use whorl_model::Proxy;

/// 一次桥接所需的全部参数。`Debug` 故意不打印密码。
#[derive(Clone)]
pub(crate) struct BridgePlan {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for BridgePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgePlan")
            .field("scheme", &self.scheme)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

struct Parsed {
    scheme: String,
    host: String,
    port: u16,
    userinfo: Option<(String, String)>,
}

fn parse_proxy(url: &str) -> Option<Parsed> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "socks5" | "socks5h") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty()
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((ui, hp)) => {
            let (u, p) = ui.split_once(':').unwrap_or((ui, ""));
            (Some((u.to_string(), p.to_string())), hp)
        }
        None => (None, authority),
    };
    let (host, port_str) = if let Some(hp) = hostport.strip_prefix('[') {
        let (inner, after) = hp.split_once(']')?;
        let port = after.strip_prefix(':')?;
        (format!("[{inner}]"), port)
    } else {
        let (h, p) = hostport.rsplit_once(':')?;
        (h.to_string(), p)
    };
    if host.is_empty() || host == "[]" {
        return None;
    }
    let port: u16 = port_str.parse().ok()?;
    if port == 0 {
        return None;
    }
    // host 校验与 whorl-proxybridge 保持一致（它还会再校验一次）。
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) || host.contains('@') {
        return None;
    }
    Some(Parsed {
        scheme,
        host: host.to_string(),
        port,
        userinfo,
    })
}

/// 判断是否需要（以及如何）起本地认证桥。
///
/// `Ok(None)`：不需要桥（调试路径 / 直连 / 无认证 / 非受支持的上游协议 / 没有代理）。
/// `Err`：带了认证但上游参数不合法，调用方应明确失败而不是把坏代理交给内核。
pub(crate) fn plan_for(
    proxy: Option<&Proxy>,
    route: Option<&Route>,
    debug_cdp: bool,
    no_proxy_auth: bool,
    detach: bool,
) -> Result<Option<BridgePlan>, String> {
    if debug_cdp || no_proxy_auth {
        return Ok(None);
    }
    let url = match route {
        Some(r) => {
            if r.proxy_server.is_empty() {
                return Ok(None);
            }
            r.proxy_server.clone()
        }
        None => match proxy {
            Some(p) if !p.host.is_empty() && p.port > 0 => p.url(),
            _ => return Ok(None),
        },
    };
    let Some(parsed) = parse_proxy(&url) else {
        return Ok(None);
    };
    if let Some((u, p)) = parsed.userinfo {
        if u.is_empty() {
            return Err("代理桥：上游代理 URL 带空用户名".to_string());
        }
        if detach {
            return Err(DETACH_BRIDGE_ERR.to_string());
        }
        return Ok(Some(BridgePlan {
            scheme: parsed.scheme,
            host: parsed.host,
            port: parsed.port,
            username: u,
            password: p,
        }));
    }
    // 无 userinfo：只有窗口绑定代理本身就是这个上游时，才用它的用户名/密码。
    let Some(px) = proxy else { return Ok(None) };
    if px.username.is_empty() {
        return Ok(None);
    }
    let proto = px.protocol.to_ascii_lowercase();
    if !proto.is_empty() && proto != parsed.scheme {
        return Ok(None);
    }
    if !whorl_kernel::proxy_url(px).eq_ignore_ascii_case(&url) {
        return Ok(None);
    }
    if detach {
        return Err(DETACH_BRIDGE_ERR.to_string());
    }
    Ok(Some(BridgePlan {
        scheme: parsed.scheme,
        host: parsed.host,
        port: parsed.port,
        username: px.username.clone(),
        password: px.password.clone(),
    }))
}

/// `--detach` 时启动进程立即退出，桥的监听与内存里的上游凭据随之消失；
/// 内核却还拿着 `--proxy-server=http://127.0.0.1:<bridge>` 或 `socks5://127.0.0.1:<bridge>`，之后每个请求都会失败。
/// 所以带认证的上游不能与 detach 同用：报错比静默半残好。
const DETACH_BRIDGE_ERR: &str = "代理认证桥只存在于启动进程的生命周期内，不能与 --detach 同用；\
     请去掉 --detach（前台或 `whorl serve` 托管），或改用无认证的上游代理";

#[cfg(test)]
mod tests {
    use super::*;

    fn px(host: &str, port: i64, user: &str, pass: &str) -> Proxy {
        Proxy {
            protocol: "http".into(),
            host: host.into(),
            port,
            username: user.into(),
            password: pass.into(),
            ..Proxy::default()
        }
    }

    fn route(server: &str, source: &str) -> Route {
        Route {
            mode: "system".into(),
            proxy_server: server.into(),
            source: source.into(),
            no_proxy: false,
        }
    }

    #[test]
    fn debug_path_and_no_auth_skip_bridge() {
        let p = px("10.0.0.1", 3128, "u", "p");
        let r = route("http://10.0.0.1:3128", "bound-proxy");
        assert!(
            plan_for(Some(&p), Some(&r), true, false, false)
                .unwrap()
                .is_none()
        );
        assert!(
            plan_for(Some(&p), Some(&r), false, true, false)
                .unwrap()
                .is_none()
        );
        // 调试路径的 detach 不归桥管，沿用旧行为。
        assert!(
            plan_for(Some(&p), Some(&r), true, false, true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn bound_http_proxy_with_credentials_is_bridged() {
        let p = px("10.0.0.1", 3128, "u", "p@ss:word");
        let r = route("http://10.0.0.1:3128", "bound-proxy");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "http");
        assert_eq!(
            (
                bp.host.as_str(),
                bp.port,
                bp.username.as_str(),
                bp.password.as_str()
            ),
            ("10.0.0.1", 3128, "u", "p@ss:word")
        );
        // 旧行为（无 route，只有 bound proxy）同样走桥
        let bp = plan_for(Some(&p), None, false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!((bp.host.as_str(), bp.port), ("10.0.0.1", 3128));
    }

    #[test]
    fn direct_dcrd_and_unauthenticated_skip() {
        let p = px("10.0.0.1", 3128, "", "");
        let r = route("http://10.0.0.1:3128", "bound-proxy");
        assert!(
            plan_for(Some(&p), Some(&r), false, false, false)
                .unwrap()
                .is_none()
        );
        let p = px("10.0.0.1", 3128, "u", "p");
        assert!(
            plan_for(Some(&p), Some(&route("", "direct")), false, false, false)
                .unwrap()
                .is_none()
        );
        assert!(
            plan_for(
                Some(&p),
                Some(&route("socks4://127.0.0.1:1080", "relay-local")),
                false,
                false,
                false
            )
            .unwrap()
            .is_none()
        );
        assert!(plan_for(None, None, false, false, false).unwrap().is_none());
    }

    #[test]
    fn env_proxy_userinfo_is_used_only_when_present() {
        let p = px("10.0.0.1", 3128, "bounduser", "boundpw");
        // 环境代理优先于绑定代理：上游是 env 的地址，不能拿绑定代理的凭据去登它
        let r = route("http://203.0.113.9:8080", "env:HTTP_PROXY");
        assert!(
            plan_for(Some(&p), Some(&r), false, false, false)
                .unwrap()
                .is_none()
        );
        // env URL 自带 userinfo → 用它
        let r = route("http://envu:envp@203.0.113.9:8080", "env:HTTP_PROXY");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "http");
        assert_eq!(
            (
                bp.host.as_str(),
                bp.port,
                bp.username.as_str(),
                bp.password.as_str()
            ),
            ("203.0.113.9", 8080, "envu", "envp")
        );
    }

    #[test]
    fn ipv6_and_invalid_inputs() {
        let p = px("[::1]", 8080, "u", "p");
        let r = route(&p.url(), "bound-proxy");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!((bp.host.as_str(), bp.port), ("[::1]", 8080));
        assert!(parse_proxy("http://127.0.0.1:0").is_none());
        assert!(parse_proxy("http://127.0.0.1").is_none());
        assert!(parse_proxy("https://127.0.0.1:443").is_some());
        assert!(parse_proxy("socks5://127.0.0.1:1080").is_some());
        assert!(parse_proxy("http://u:p@127.0.0.1:3128").is_some());
        let r = route("http://:3128", "bound-proxy");
        assert!(
            plan_for(None, Some(&r), false, false, false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn detach_with_authenticated_http_upstream_is_rejected() {
        let p = px("10.0.0.1", 3128, "u", "p");
        let r = route("http://10.0.0.1:3128", "bound-proxy");
        let err = plan_for(Some(&p), Some(&r), false, false, true).unwrap_err();
        assert!(err.contains("--detach"), "{err}");
        assert!(!err.contains("p@ss"), "{err}");
        // 无认证、直连、调试路径的 detach 不受影响。
        let anon = px("10.0.0.1", 3128, "", "");
        assert!(
            plan_for(Some(&anon), Some(&r), false, false, true)
                .unwrap()
                .is_none()
        );
        assert!(
            plan_for(Some(&p), Some(&route("", "direct")), false, false, true)
                .unwrap()
                .is_none()
        );
        // env URL 自带凭据也拦
        let env = route("http://envu:envp@203.0.113.9:8080", "env:HTTP_PROXY");
        assert!(plan_for(None, Some(&env), false, false, true).is_err());
    }

    #[test]
    fn https_and_socks5_authenticated_upstreams_are_bridged() {
        let p = Proxy {
            protocol: "https".into(),
            host: "proxy.example".into(),
            port: 8443,
            username: "bounduser".into(),
            password: "boundpw".into(),
            ..Proxy::default()
        };
        let r = route(&p.url(), "bound-proxy");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "https");
        assert_eq!(
            (
                bp.host.as_str(),
                bp.port,
                bp.username.as_str(),
                bp.password.as_str()
            ),
            ("proxy.example", 8443, "bounduser", "boundpw")
        );

        let r = route("https://envu:envpw@proxy.example:8443", "env:HTTPS_PROXY");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "https");
        assert_eq!(
            (bp.username.as_str(), bp.password.as_str()),
            ("envu", "envpw")
        );

        let p = Proxy {
            protocol: "socks5".into(),
            host: "10.0.0.9".into(),
            port: 1080,
            username: "su".into(),
            password: "sp".into(),
            ..Proxy::default()
        };
        let r = route(&p.url(), "bound-proxy");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "socks5");
        assert_eq!(bp.port, 1080);

        let p = Proxy {
            protocol: "socks5h".into(),
            host: "10.0.0.9".into(),
            port: 1081,
            username: String::new(),
            password: String::new(),
            ..Proxy::default()
        };
        let r = route("socks5h://su:sp@10.0.0.9:1081", "env:ALL_PROXY");
        let bp = plan_for(Some(&p), Some(&r), false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(bp.scheme, "socks5h");
        assert_eq!((bp.username.as_str(), bp.password.as_str()), ("su", "sp"));
    }

    #[test]
    fn detach_rejects_authenticated_https_and_socks5_without_leaking_password() {
        let secret = "socks-super-secret";
        let p = Proxy {
            protocol: "socks5".into(),
            host: "10.0.0.9".into(),
            port: 1080,
            username: "su".into(),
            password: secret.into(),
            ..Proxy::default()
        };
        let err = plan_for(
            Some(&p),
            Some(&route(&p.url(), "bound-proxy")),
            false,
            false,
            true,
        )
        .unwrap_err();
        assert!(err.contains("--detach"));
        assert!(!err.contains(secret));
        let r = route(
            &format!("https://envu:{secret}@proxy.example:8443"),
            "env:HTTPS_PROXY",
        );
        let err = plan_for(None, Some(&r), false, false, true).unwrap_err();
        assert!(err.contains("--detach"));
        assert!(!err.contains(secret));
        // 无认证、调试路径仍然跳过。
        let anon = Proxy {
            protocol: "https".into(),
            host: "proxy.example".into(),
            port: 8443,
            ..Proxy::default()
        };
        assert!(
            plan_for(
                Some(&anon),
                Some(&route(&anon.url(), "bound-proxy")),
                false,
                false,
                true
            )
            .unwrap()
            .is_none()
        );
        assert!(
            plan_for(
                Some(&p),
                Some(&route(&p.url(), "bound-proxy")),
                true,
                false,
                true
            )
            .unwrap()
            .is_none()
        );
    }
}
