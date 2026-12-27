//! 轻量出口 IP 经纬度探测（供不依赖 `whorl-server` 的 CLI / 精简构建复用）。

use std::time::Duration;

use serde_json;
use whorl_model::Proxy;

pub const DEFAULT_EXIT_PROBE_URL: &str = "https://ipwho.is/";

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
        .header("User-Agent", "curl/8.5.0")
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
}
