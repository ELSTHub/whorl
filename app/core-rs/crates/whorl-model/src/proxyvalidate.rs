//! 代理入参校验（Go `proxyvalidate.go`）：落库之前校验并就地归一 host / port / protocol。
//! 纯模型层实现，HTTP API 与 MCP 共用。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use crate::Proxy;

/// 受支持的协议白名单（`socks5h` 入库时归一成 `socks5`）。
pub const PROXY_PROTOCOLS: [&str; 4] = ["http", "https", "socks5", "socks4"];

fn is_space_or_control(r: char) -> bool {
    r == ' ' || r == '\t' || r == '\n' || r == '\r' || r == '\0' || r < '\u{20}' || r == '\u{7f}'
}

fn trunc_for_msg(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = n;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// 校验并就地归一：空 protocol → http；socks5h → socks5；统一小写；host 去首尾空白。
///
/// # Errors
/// 文案直接给用户看，与 Go `validateProxy` 逐字一致。
pub fn validate_proxy(p: &mut Proxy) -> Result<(), String> {
    let host = p.host.trim().to_string();
    if host.is_empty() {
        return Err("host 不能为空".to_string());
    }
    if host.chars().any(is_space_or_control) {
        return Err(format!("host 不能包含空格或控制字符: {:?}", p.host));
    }
    if host.len() > 253 {
        return Err(format!(
            "host 过长（{} > 253）: {:?}",
            host.len(),
            trunc_for_msg(&host, 40)
        ));
    }
    if !valid_proxy_host(&host) {
        return Err(format!("host 不是合法的主机名或 IP: {host:?}"));
    }
    if !(1..=65535).contains(&p.port) {
        return Err(format!("port 必须在 1–65535 之间: {}", p.port));
    }
    let mut proto = p.protocol.trim().to_ascii_lowercase();
    if proto.is_empty() {
        proto = "http".to_string();
    }
    if proto == "socks5h" {
        proto = "socks5".to_string();
    }
    if !PROXY_PROTOCOLS.contains(&proto.as_str()) {
        return Err(format!(
            "protocol 只支持 http / https / socks5 / socks4: {:?}",
            p.protocol
        ));
    }
    p.host = host;
    p.protocol = proto;
    Ok(())
}

/// Go `validProxyHost`：IP / 带方括号的 IPv6 / 域名（不做 DNS 解析）。
pub fn valid_proxy_host(host: &str) -> bool {
    if host.starts_with('[') && host.ends_with(']') {
        let inner = &host[1..host.len() - 1];
        return inner.contains(':') && Ipv6Addr::from_str(inner).is_ok();
    }
    if IpAddr::from_str(host).is_ok() {
        return true;
    }
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let mut all_digits = true;
    for r in host.chars() {
        if !(r.is_ascii_digit() || r == '.') {
            all_digits = false;
            break;
        }
    }
    if all_digits {
        return false;
    }
    // 与 Go 的 net.ParseIP 行为对齐的边角：`1.2.3.04` 这类 IPv4 带前导零在 Go 里不算合法 IP，
    // 但会按域名规则落到下方（纯数字 → 拒）。
    let _ = Ipv4Addr::from_str("0.0.0.0");
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            let ok = b.is_ascii_alphanumeric() || b == b'-';
            if !ok {
                return false;
            }
            if b == b'-' && (i == 0 || i == bytes.len() - 1) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(host: &str, port: i64, proto: &str) -> Proxy {
        Proxy {
            host: host.to_string(),
            port,
            protocol: proto.to_string(),
            ..Proxy::default()
        }
    }

    #[test]
    fn accepts_and_normalizes() {
        let mut a = p("  example.com ", 8080, " SOCKS5H ");
        assert!(validate_proxy(&mut a).is_ok());
        assert_eq!(a.host, "example.com");
        assert_eq!(a.protocol, "socks5");
        let mut b = p("1.2.3.4", 1080, "");
        assert!(validate_proxy(&mut b).is_ok());
        assert_eq!(b.protocol, "http");
        let mut c = p("[::1]", 1080, "http");
        assert!(validate_proxy(&mut c).is_ok());
    }

    #[test]
    fn rejects_bad_hosts_and_ports() {
        for (host, port, proto) in [
            ("", 80, "http"),
            ("not a host!!", 80, "http"),
            ("999.1.1.1", 80, "http"),
            ("a..b", 80, "http"),
            ("-a.com", 80, "http"),
            ("1.2.3.4", 0, "http"),
            ("1.2.3.4", 99999, "http"),
            ("1.2.3.4", 80, "ftp"),
            ("[1.2.3.4]", 80, "http"),
            ("[::1", 80, "http"),
        ] {
            let mut x = p(host, port, proto);
            assert!(validate_proxy(&mut x).is_err(), "{host} {port} {proto}");
        }
    }
}
