//! 轻量出口 IP 经纬度与出口详情探测（供不依赖 `whorl-server` 的 CLI / 精简构建复用）。

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use whorl_model::Proxy;

use crate::proxy::{DEFAULT_PROBE_USER_AGENT, reqwest_proxy_url};

pub const DEFAULT_EXIT_PROBE_URL: &str = "https://ipwho.is/";

/// 默认单源回退端点组（严格按序请求，前一个失败再试下一个）。
const DEFAULT_DETAIL_ENDPOINTS: [&str; 3] = [
    "https://ipwho.is/",
    "https://api.ip.sb/geoip",
    "https://ipinfo.io/json",
];

/// 从 JSON 响应提取有效经纬度（排除 0,0 与越界值）。
#[must_use]
pub fn parse_exit_coordinates(body: &serde_json::Value) -> Option<(f64, f64)> {
    let num = |k: &str| body.get(k).and_then(serde_json::Value::as_f64);
    let pair = match (
        num("latitude").or_else(|| num("lat")),
        num("longitude").or_else(|| num("lon")),
    ) {
        (Some(lat), Some(lon)) => Some((lat, lon)),
        _ => body
            .get("loc")
            .and_then(serde_json::Value::as_str)
            .and_then(|s| s.split_once(','))
            .and_then(|(la, lo)| Some((la.trim().parse().ok()?, lo.trim().parse().ok()?))),
    }?;
    let point = [pair.0, pair.1];
    (point[0].is_finite()
        && point[1].is_finite()
        && whorl_model::location::valid_coordinates(point)
        && point != [0.0, 0.0])
    .then_some(pair)
}

#[must_use]
pub fn endpoint_allowed(endpoint: &str) -> bool {
    if endpoint.starts_with("https://") {
        return true;
    }
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(h) = hostport.strip_prefix('[') {
        h.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// 探测出口经纬度：挂代理时严格走该代理，直连时忽略环境代理；失败返回 `None`。
pub async fn probe_exit_coordinates(
    px: Option<&Proxy>,
    endpoint: &str,
    timeout: Duration,
) -> Option<(f64, f64)> {
    let endpoint = if endpoint.trim().is_empty() {
        DEFAULT_EXIT_PROBE_URL
    } else {
        endpoint.trim()
    };
    if !endpoint_allowed(endpoint) {
        return None;
    }
    let mut builder = reqwest::Client::builder()
        .connect_timeout(timeout.min(Duration::from_secs(2)))
        .timeout(timeout);
    if let Some(p) = px.filter(|p| !p.host.trim().is_empty() && p.port > 0) {
        let mut proxy = reqwest::Proxy::all(crate::proxy::reqwest_proxy_url(&p.url())).ok()?;
        if !p.username.is_empty() {
            proxy = proxy.basic_auth(&p.username, &p.password);
        }
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    let client = builder.build().ok()?;
    let resp = client
        .get(endpoint)
        .header("User-Agent", DEFAULT_PROBE_USER_AGENT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    if v.get("success").and_then(serde_json::Value::as_bool) == Some(false)
        || (!v
            .get("status")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .is_empty()
            && v["status"] != "success")
    {
        return None;
    }
    parse_exit_coordinates(&v)
}

/// 一次出口详情探测的结果。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExitDetails {
    #[serde(alias = "exitIp")]
    pub exit_ip: String,
    pub country: String,
    pub city: String,
    pub timezone: String,
    pub isp: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

fn url_has_userinfo(raw: &str) -> bool {
    let after_scheme = raw.split_once("://").map_or(raw, |(_, r)| r);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

fn build_exit_client(
    proxy_server_url: Option<&str>,
    username: Option<&str>,
    password: Option<&str>,
    timeout: Duration,
) -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(timeout.min(Duration::from_secs(5)))
        .pool_max_idle_per_host(0);
    let raw = proxy_server_url.unwrap_or("").trim();
    if raw.is_empty() {
        // 直连探测显式忽略环境代理（HTTP_PROXY/HTTPS_PROXY 等）。
        builder = builder.no_proxy();
    } else {
        // `socks5://` 升级为 `socks5h://` 防本地 DNS 泄漏；URL 自带 userinfo 时优先用 URL 的凭据。
        // 显式代理 URL 代表浏览器最终生效路由，忽略环境 `NO_PROXY`，确保探测严格经该代理发出。
        let mut proxy = reqwest::Proxy::all(reqwest_proxy_url(raw))
            .ok()?
            .no_proxy(None);
        if !url_has_userinfo(raw)
            && let Some(u) = username.filter(|u| !u.is_empty())
        {
            proxy = proxy.basic_auth(u, password.unwrap_or(""));
        }
        builder = builder.proxy(proxy);
    }
    builder.build().ok()
}

fn json_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn json_timezone(v: &Value) -> String {
    match v.get("timezone") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Object(m)) => m
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        _ => String::new(),
    }
}

fn json_lat_lon(v: &Value) -> (Option<f64>, Option<f64>) {
    let lat = v
        .get("latitude")
        .and_then(Value::as_f64)
        .or_else(|| v.get("lat").and_then(Value::as_f64))
        .filter(|x| x.is_finite());
    let lon = v
        .get("longitude")
        .and_then(Value::as_f64)
        .or_else(|| v.get("lon").and_then(Value::as_f64))
        .filter(|x| x.is_finite());
    match (lat, lon) {
        (Some(la), Some(lo)) => (Some(la), Some(lo)),
        _ => {
            if let Some((la, lo)) = v
                .get("loc")
                .and_then(Value::as_str)
                .and_then(|s| s.split_once(','))
                .and_then(|(la, lo)| Some((la.trim().parse().ok()?, lo.trim().parse().ok()?)))
            {
                let la: f64 = la;
                let lo: f64 = lo;
                return (lat.or(Some(la)), lon.or(Some(lo)));
            }
            (lat, lon)
        }
    }
}

/// 兼容 `ipwho.is`、`api.ip.sb/geoip`、`ipinfo.io/json` 与 `ip-api.com` 的 JSON。
fn parse_exit_details(v: &Value) -> Option<ExitDetails> {
    if !v.is_object() {
        return None;
    }
    if v.get("success").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let status = json_str(v, "status");
    if !status.is_empty() && !status.eq_ignore_ascii_case("success") {
        return None;
    }
    let ip = json_str(v, "ip");
    let exit_ip = if ip.is_empty() {
        json_str(v, "query")
    } else {
        ip
    };
    if exit_ip.is_empty() {
        return None;
    }
    let country = {
        let c = json_str(v, "country");
        if c.is_empty() {
            json_str(v, "country_code")
        } else {
            c
        }
    };
    let city = json_str(v, "city");
    let timezone = json_timezone(v);
    let isp = [
        json_str(v, "isp"),
        v.get("connection")
            .map(|c| json_str(c, "isp"))
            .unwrap_or_default(),
        json_str(v, "organization"),
        json_str(v, "org"),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let (latitude, longitude) = json_lat_lon(v);
    Some(ExitDetails {
        exit_ip,
        country,
        city,
        timezone,
        isp,
        latitude,
        longitude,
    })
}

async fn fetch_exit_details_at(
    client: &reqwest::Client,
    endpoint: &str,
    timeout: Duration,
) -> Option<ExitDetails> {
    let resp = client
        .get(endpoint)
        .header("User-Agent", DEFAULT_PROBE_USER_AGENT)
        .timeout(timeout)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.bytes().await.ok()?;
    if body.len() > crate::proxy::MAX_BODY_BYTES {
        return None;
    }
    let v: Value = serde_json::from_slice(&body).ok()?;
    parse_exit_details(&v)
}

/// 按序对候选端点做有界预算请求，失败回退下一个。
async fn probe_exit_details_candidates(
    client: &reqwest::Client,
    candidates: &[&str],
    timeout: Duration,
) -> Option<ExitDetails> {
    let total = tokio::time::Instant::now() + timeout;
    for (idx, candidate) in candidates.iter().enumerate() {
        let now = tokio::time::Instant::now();
        if now >= total {
            break;
        }
        let remaining = total - now;
        let left = u32::try_from(candidates.len() - idx).unwrap_or(1);
        let budget = (remaining / left)
            .max(Duration::from_millis(50))
            .min(remaining);
        if let Some(d) = fetch_exit_details_at(client, candidate, budget).await {
            return Some(d);
        }
    }
    None
}

/// 出口详情探测：接收浏览器最终生效的代理 URL（`http`/`https`/`socks5`/`socks5h`，可带 `user:pass@`）。
///
/// - `proxy_server_url` 为 `None` 或空白时 `.no_proxy()` 直连；非空时走 `reqwest_proxy_url`
///   自动把 `socks5://` 升级为 `socks5h://`，仅在 URL 本身无 userinfo 且 `username` 非空时补 `basic_auth`。
/// - `endpoint` 为空或等于 [`DEFAULT_EXIT_PROBE_URL`] 时按序单源尝试三家默认端点，失败回退下一个；
///   指定自定义 `endpoint` 时先过 [`endpoint_allowed`] 再单请求该地址。
pub async fn probe_exit_details(
    proxy_server_url: Option<&str>,
    username: Option<&str>,
    password: Option<&str>,
    endpoint: &str,
    timeout: Duration,
) -> Option<ExitDetails> {
    let client = build_exit_client(proxy_server_url, username, password, timeout)?;
    let ep = endpoint.trim();
    if ep.is_empty() || ep == DEFAULT_EXIT_PROBE_URL {
        return probe_exit_details_candidates(&client, &DEFAULT_DETAIL_ENDPOINTS, timeout).await;
    }
    if !endpoint_allowed(ep) {
        return None;
    }
    fetch_exit_details_at(&client, ep, timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_three_common_geo_formats() {
        assert_eq!(
            parse_exit_coordinates(&serde_json::json!({"latitude": 35.68, "longitude": 139.76})),
            Some((35.68, 139.76))
        );
        assert_eq!(
            parse_exit_coordinates(&serde_json::json!({"lat": 48.85, "lon": 2.35})),
            Some((48.85, 2.35))
        );
        assert_eq!(
            parse_exit_coordinates(&serde_json::json!({"loc": "37.77, -122.42"})),
            Some((37.77, -122.42))
        );
        assert_eq!(
            parse_exit_coordinates(&serde_json::json!({"lat": 0, "lon": 0})),
            None
        );
        assert_eq!(
            parse_exit_coordinates(&serde_json::json!({"latitude": 120})),
            None
        );
        assert_eq!(parse_exit_coordinates(&serde_json::json!({})), None);
    }

    #[test]
    fn endpoint_allowlist_rejects_non_loopback_http() {
        assert!(endpoint_allowed("https://ipwho.is/"));
        assert!(endpoint_allowed("http://127.0.0.1:8080/json"));
        assert!(endpoint_allowed("http://localhost/json"));
        assert!(!endpoint_allowed("http://example.com/json"));
        assert!(!endpoint_allowed("http://127.0.0.1.evil.com/"));
        assert!(!endpoint_allowed("ftp://127.0.0.1/"));
    }

    #[tokio::test]
    async fn probe_via_loopback_mock_rejects_failed_status() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 1024];
                let _ = tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await;
                let body = if buf.windows(5).any(|w| w == b"/fail") {
                    r#"{"success":false,"latitude":10,"longitude":20}"#
                } else {
                    r#"{"success":true,"country":"JP","latitude":35.68,"longitude":139.76}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let url = format!("http://127.0.0.1:{port}");
        assert_eq!(
            probe_exit_coordinates(None, &url, Duration::from_secs(2)).await,
            Some((35.68, 139.76))
        );
        assert_eq!(
            probe_exit_coordinates(None, &format!("{url}/fail"), Duration::from_secs(2)).await,
            None
        );
        handle.abort();
    }

    #[test]
    fn exit_details_parses_all_supported_provider_formats() {
        let ipwho = serde_json::json!({
            "ip": "203.0.113.10", "success": true, "country": "Japan", "city": "Tokyo",
            "timezone": {"id": "Asia/Tokyo"}, "latitude": 35.68, "longitude": 139.76,
            "connection": {"isp": "Mock Fiber"}
        });
        let d = parse_exit_details(&ipwho).unwrap();
        assert_eq!(d.exit_ip, "203.0.113.10");
        assert_eq!(d.country, "Japan");
        assert_eq!(d.city, "Tokyo");
        assert_eq!(d.timezone, "Asia/Tokyo");
        assert_eq!(d.isp, "Mock Fiber");
        assert_eq!((d.latitude, d.longitude), (Some(35.68), Some(139.76)));

        let ipsb = serde_json::json!({
            "ip": "2001:db8::1", "country": "SG", "city": "Singapore",
            "timezone": "Asia/Singapore", "isp": "SB ISP", "latitude": 1.35, "longitude": 103.82
        });
        let d = parse_exit_details(&ipsb).unwrap();
        assert_eq!(d.exit_ip, "2001:db8::1");
        assert_eq!(d.timezone, "Asia/Singapore");
        assert_eq!(d.isp, "SB ISP");

        let ipinfo = serde_json::json!({
            "ip": "198.51.100.8", "country": "US", "city": "San Francisco",
            "timezone": "America/Los_Angeles", "org": "AS123 ExampleOrg", "loc": "37.77, -122.42"
        });
        let d = parse_exit_details(&ipinfo).unwrap();
        assert_eq!(d.isp, "AS123 ExampleOrg");
        assert_eq!((d.latitude, d.longitude), (Some(37.77), Some(-122.42)));

        let ipapi = serde_json::json!({
            "status": "success", "query": "192.0.2.44", "country": "Germany", "city": "Berlin",
            "timezone": "Europe/Berlin", "isp": "IPAPI ISP", "lat": 52.52, "lon": 13.405
        });
        let d = parse_exit_details(&ipapi).unwrap();
        assert_eq!(d.exit_ip, "192.0.2.44");
        assert_eq!(d.country, "Germany");
        assert_eq!(d.timezone, "Europe/Berlin");
        assert_eq!(d.isp, "IPAPI ISP");
        assert_eq!((d.latitude, d.longitude), (Some(52.52), Some(13.405)));

        assert!(
            parse_exit_details(&serde_json::json!({"status": "fail", "message": "x"})).is_none()
        );
        assert!(
            parse_exit_details(&serde_json::json!({"success": false, "ip": "1.2.3.4"})).is_none()
        );
        assert!(parse_exit_details(&serde_json::json!({"country": "US"})).is_none());

        let round = serde_json::to_value(&d).unwrap();
        assert!(round.get("exit_ip").is_some());
        assert_eq!(serde_json::from_value::<ExitDetails>(round).unwrap(), d);
    }

    #[tokio::test]
    async fn probe_exit_details_direct_loopback_has_chrome_ua_and_no_curl() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
        let handle = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let _ = tx.send(req).await;
                    let body = r#"{"ip":"203.0.113.77","country":"NL","city":"Amsterdam","timezone":{"id":"Europe/Amsterdam"},"connection":{"isp":"Loop ISP"},"latitude":52.37,"longitude":4.89}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        let endpoint = format!("http://127.0.0.1:{}/json", addr.port());
        for proxy in [None, Some("")] {
            let d = probe_exit_details(proxy, None, None, &endpoint, Duration::from_secs(2))
                .await
                .expect("直连回环探测应成功");
            assert_eq!(d.exit_ip, "203.0.113.77");
            assert_eq!(d.timezone, "Europe/Amsterdam");
            assert_eq!(d.isp, "Loop ISP");
            let req = rx.recv().await.unwrap().to_ascii_lowercase();
            assert!(!req.contains("curl/"), "请求头不得含 curl/: {req}");
            assert!(req.contains("user-agent: mozilla/5.0"), "{req}");
        }
        // 自定义非回环 http 端点必须先过 endpoint_allowed 被拒。
        assert!(
            probe_exit_details(
                None,
                None,
                None,
                "http://example.com/json",
                Duration::from_secs(1)
            )
            .await
            .is_none()
        );
        handle.abort();
    }

    #[tokio::test]
    async fn probe_exit_details_ordered_fallback_with_loopback_candidates() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let hits_srv = hits.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let hits = hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let first = req.lines().next().unwrap_or("").to_string();
                    hits.lock().unwrap().push(first.clone());
                    let (code, body) = if first.contains("/a") {
                        ("500 Internal Server Error", r#"{"error":"boom"}"#)
                    } else if first.contains("/b") {
                        (
                            "200 OK",
                            r#"{"status":"success","query":"198.51.100.21","country":"FR","city":"Paris","timezone":"Europe/Paris","isp":"Fallback ISP","lat":48.85,"lon":2.35}"#,
                        )
                    } else {
                        ("200 OK", r#"{"ip":"192.0.2.99"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        let client = build_exit_client(None, None, None, Duration::from_secs(2)).unwrap();
        let c1 = format!("http://127.0.0.1:{}/a", addr.port());
        let c2 = format!("http://127.0.0.1:{}/b", addr.port());
        let c3 = format!("http://127.0.0.1:{}/c", addr.port());
        let d = probe_exit_details_candidates(&client, &[&c1, &c2, &c3], Duration::from_secs(3))
            .await
            .expect("第二候选应回退成功");
        assert_eq!(d.exit_ip, "198.51.100.21");
        assert_eq!(d.isp, "Fallback ISP");
        assert_eq!((d.latitude, d.longitude), (Some(48.85), Some(2.35)));
        let seen = hits.lock().unwrap();
        assert_eq!(
            seen.len(),
            2,
            "成功停在第 2 个候选，第 3 个不得请求: {seen:?}"
        );
        assert!(seen[0].contains("/a"));
        assert!(seen[1].contains("/b"));
        drop(seen);
        handle.abort();
    }

    #[tokio::test]
    async fn probe_exit_details_http_proxy_auth_and_userinfo_priority() {
        use base64::Engine as _;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 8192];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let raw_req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let req = raw_req.to_ascii_lowercase();
                    assert!(
                        raw_req.starts_with("GET http://"),
                        "HTTP 代理收到 absolute-form GET: {raw_req}"
                    );
                    assert!(!req.contains("curl/"), "UA 不能含 curl/");
                    assert!(req.contains("user-agent: mozilla/5.0"), "{req}");
                    let body = r#"{"ip":"203.0.113.55","country":"DE","timezone":"Europe/Berlin"}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    if req.contains("proxy-authorization: basic ") {
                        let _ = s.write_all(resp.as_bytes()).await;
                    } else {
                        let bad = "HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = s.write_all(bad.as_bytes()).await;
                    }
                    let _ = s.shutdown().await;
                });
            }
        });
        // 无 userinfo 时应用 username/password 参数
        let proxy_url = format!("http://{proxy_addr}");
        let d = probe_exit_details(
            Some(&proxy_url),
            Some("alice"),
            Some("secretpw"),
            "http://ipwho.is.test/json",
            Duration::from_secs(3),
        )
        .await;
        // endpoint_allowed 只允许 https 或回环 http；用 http 回环目标验证经代理绝对 URL 请求。
        assert!(d.is_none(), "非回环 http 目标应被 endpoint_allowed 拦截");

        let target = format!("http://127.0.0.1:{}", proxy_addr.port());
        let d = probe_exit_details(
            Some(&proxy_url),
            Some("alice"),
            Some("secretpw"),
            &target,
            Duration::from_secs(3),
        )
        .await
        .expect("HTTP 代理探测应成功");
        assert_eq!(d.exit_ip, "203.0.113.55");
        let _ = base64::engine::general_purpose::STANDARD;

        // URL 自带 userinfo 时不应用外部 username/password 覆盖（用不同凭据验证）。
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr2 = listener2.local_addr().unwrap();
        let handle2 = tokio::spawn(async move {
            let Ok((mut s, _)) = listener2.accept().await else {
                return;
            };
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n])
                .into_owned()
                .to_ascii_lowercase();
            let want = format!(
                "proxy-authorization: basic {}",
                base64::engine::general_purpose::STANDARD.encode("urluser:urlpass")
            )
            .to_ascii_lowercase();
            let bad_header = format!(
                "proxy-authorization: basic {}",
                base64::engine::general_purpose::STANDARD.encode("arguser:argpass")
            )
            .to_ascii_lowercase();
            assert!(req.contains(&want), "应优先用 URL userinfo 凭据: {req}");
            assert!(!req.contains(&bad_header));
            let body = r#"{"ip":"203.0.113.56"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
        });
        let proxy_url2 = format!("http://urluser:urlpass@{proxy_addr2}");
        let target2 = format!("http://127.0.0.1:{}/via-proxy", proxy_addr2.port());
        let d2 = probe_exit_details(
            Some(&proxy_url2),
            Some("arguser"),
            Some("argpass"),
            &target2,
            Duration::from_secs(3),
        )
        .await
        .expect("带 userinfo 的代理 URL 应成功");
        assert_eq!(d2.exit_ip, "203.0.113.56");
        let _ = handle2.await;
        handle.abort();
    }

    #[tokio::test]
    async fn probe_exit_details_socks5_url_upgrades_to_socks5h_and_authenticates() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = ln.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let Ok((mut s, _)) = ln.accept().await else {
                return;
            };
            let mut g = [0u8; 2];
            s.read_exact(&mut g).await.unwrap();
            let mut methods = vec![0u8; usize::from(g[1])];
            s.read_exact(&mut methods).await.unwrap();
            assert_eq!(g[0], 0x05);
            assert!(methods.contains(&0x02), "应提供 RFC1929 认证: {methods:?}");
            s.write_all(&[0x05, 0x02]).await.unwrap();
            let mut av = [0u8; 2];
            s.read_exact(&mut av).await.unwrap();
            let mut u = vec![0u8; usize::from(av[1])];
            s.read_exact(&mut u).await.unwrap();
            let mut pl = [0u8; 1];
            s.read_exact(&mut pl).await.unwrap();
            let mut p = vec![0u8; usize::from(pl[0])];
            s.read_exact(&mut p).await.unwrap();
            assert_eq!(u, b"socksuser");
            assert_eq!(p, b"sockspass");
            s.write_all(&[0x01, 0x00]).await.unwrap();

            let mut r = [0u8; 4];
            s.read_exact(&mut r).await.unwrap();
            assert_eq!(&r[..3], &[0x05, 0x01, 0x00]);
            // socks5:// 升级为 socks5h:// 后，目标域名 `localhost` 必须走 ATYP=0x03 远端解析。
            assert_eq!(
                r[3], 0x03,
                "socks5h 必须远端解析域名（ATYP=0x03），实际: {r:?}"
            );
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await.unwrap();
            let mut host = vec![0u8; usize::from(l[0])];
            s.read_exact(&mut host).await.unwrap();
            let mut port = [0u8; 2];
            s.read_exact(&mut port).await.unwrap();
            assert_eq!(host, b"localhost");
            s.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
                .await
                .unwrap();

            let mut http = [0u8; 4096];
            let n = s.read(&mut http).await.unwrap_or(0);
            let http_text = String::from_utf8_lossy(&http[..n]).to_ascii_lowercase();
            assert!(!http_text.contains("curl/"), "{http_text}");
            let body = r#"{"ip":"203.0.113.99","country":"CA","timezone":"America/Toronto"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
        });
        let proxy_url = format!("socks5://{proxy_addr}");
        let d = probe_exit_details(
            Some(&proxy_url),
            Some("socksuser"),
            Some("sockspass"),
            "http://localhost/json",
            Duration::from_secs(3),
        )
        .await
        .expect("经 socks5 代理的探测应成功");
        assert_eq!(d.exit_ip, "203.0.113.99");
        assert_eq!(d.country, "CA");
        let _ = handle.await;
    }
}
