use super::*;

/// TestParseLine 覆盖批量导入的各种真实写法。
#[test]
fn parse_line_cases() {
    struct C<'a> {
        input: &'a str,
        ok: bool,
        proto: &'a str,
        host: &'a str,
        port: i64,
        user: &'a str,
        pass: &'a str,
        remark: &'a str,
    }
    let cases = [
        C {
            input: "http://u:p@1.2.3.4:8080 美西",
            ok: true,
            proto: "http",
            host: "1.2.3.4",
            port: 8080,
            user: "u",
            pass: "p",
            remark: "美西",
        },
        C {
            input: "socks5://5.6.7.8:1080 日本",
            ok: true,
            proto: "socks5",
            host: "5.6.7.8",
            port: 1080,
            user: "",
            pass: "",
            remark: "日本",
        },
        C {
            input: "1.2.3.4:8080",
            ok: true,
            proto: "http",
            host: "1.2.3.4",
            port: 8080,
            user: "",
            pass: "",
            remark: "",
        },
        C {
            input: "1.2.3.4:8080 备注文字",
            ok: true,
            proto: "http",
            host: "1.2.3.4",
            port: 8080,
            user: "",
            pass: "",
            remark: "备注文字",
        },
        C {
            input: "socks5h://host.example.com:1080 h",
            ok: true,
            proto: "socks5",
            host: "host.example.com",
            port: 1080,
            user: "",
            pass: "",
            remark: "h",
        },
        C {
            input: "https://a:b@9.9.9.9:443 加密",
            ok: true,
            proto: "https",
            host: "9.9.9.9",
            port: 443,
            user: "a",
            pass: "b",
            remark: "加密",
        },
        C {
            input: "badline",
            ok: false,
            proto: "",
            host: "",
            port: 0,
            user: "",
            pass: "",
            remark: "",
        },
        C {
            input: "1.2.3.4:99999",
            ok: false,
            proto: "",
            host: "",
            port: 0,
            user: "",
            pass: "",
            remark: "",
        },
        C {
            input: "# 注释行",
            ok: false,
            proto: "",
            host: "",
            port: 0,
            user: "",
            pass: "",
            remark: "",
        },
    ];
    for c in &cases {
        let r = parse_line(c.input, "http");
        assert_eq!(
            r.ok, c.ok,
            "{:?}: ok={} 期望 {} ({})",
            c.input, r.ok, c.ok, r.error
        );
        if !c.ok {
            continue;
        }
        let p = &r.proxy;
        assert_eq!(
            (
                p.protocol.as_str(),
                p.host.as_str(),
                p.port,
                p.username.as_str(),
                p.password.as_str(),
                p.remark.as_str()
            ),
            (c.proto, c.host, c.port, c.user, c.pass, c.remark),
            "{:?} 解析不符: {p:?}",
            c.input
        );
        assert_eq!(r.raw, c.input, "raw 应为原始行（含未 trim 形态）");
    }
}

#[test]
fn parse_line_name_and_defaults() {
    // 无备注时 name = host:port
    let r = parse_line("  socks4://1.2.3.4:1080  ", "");
    assert!(r.ok, "{}", r.error);
    assert_eq!(r.proxy.name, "1.2.3.4:1080");
    assert_eq!(r.proxy.protocol, "socks4");
    // 默认 scheme 空 → http；大小写归一
    let r = parse_line("HTTP://u:p@1.2.3.4:80", "");
    assert!(r.ok);
    assert_eq!(r.proxy.protocol, "http");
    let r = parse_line("1.2.3.4:8080 x", "SOCKS5");
    assert_eq!(r.proxy.protocol, "socks5");
    // 端口边界
    assert!(!parse_line("1.2.3.4:0", "http").ok);
    assert!(parse_line("1.2.3.4:65535", "http").ok);
    assert_eq!(parse_line("1.2.3.4:0", "http").error, "端口非法");
    assert_eq!(parse_line("", "http").error, "空行或注释");
    assert_eq!(parse_line("   ", "http").error, "空行或注释");
    // 斜杠后跟 IP 的 URL 形态不匹配（Go 正则不认）
    assert!(!parse_line("http://1.2.3.4:8080/path", "http").ok);
}

/// TestParseBatch 验证混合文本的成败分组。
#[test]
fn parse_batch_groups() {
    let text = "http://u:p@1.2.3.4:8080 A\n\n# comment\nbad\nsocks5://5.6.7.8:1080 B\n";
    let (ok, failed) = parse_batch(text, "http");
    assert_eq!(ok.len(), 2, "成功条数不对：{ok:?}");
    assert_eq!(ok[0].remark, "A");
    assert_eq!(ok[1].remark, "B");
    assert_eq!(failed.len(), 1, "失败分组不符: {failed:?}");
    assert_eq!(failed[0].raw, "bad");
    assert!(!failed[0].error.is_empty());
}

/// TestProxyURL 验证 --proxy-server 的拼接形状（不含认证段）与 has_auth。
#[test]
fn proxy_url_and_auth() {
    let p = Proxy {
        protocol: "socks5".into(),
        host: "1.2.3.4".into(),
        port: 1080,
        username: "u".into(),
        password: "p".into(),
        ..Proxy::default()
    };
    assert_eq!(
        p.url(),
        "socks5://1.2.3.4:1080",
        "认证信息不该出现在 --proxy-server 里"
    );
    assert!(p.has_auth());
    let anon = Proxy {
        protocol: String::new(),
        host: "h".into(),
        port: 80,
        ..Proxy::default()
    };
    assert_eq!(anon.url(), "http://h:80");
    assert!(!anon.has_auth());
}

#[test]
fn check_result_json_shape() {
    let r = CheckResult {
        ok: true,
        exit_ip: "1.2.3.4".into(),
        country: "US".into(),
        region: "CA".into(),
        city: "LA".into(),
        timezone: "America/Los_Angeles".into(),
        isp: "x".into(),
        lat: 34.0,
        lon: -118.0,
        latency_ms: 42,
        error: String::new(),
    };
    let v = serde_json::to_value(&r).expect("serialize");
    for k in [
        "ok",
        "exitIp",
        "country",
        "region",
        "city",
        "timezone",
        "isp",
        "lat",
        "lon",
        "latencyMs",
    ] {
        assert!(v.get(k).is_some(), "缺少键 {k}");
    }
    assert!(v.get("error").is_none(), "omitempty: error 为空时不出现");
    let back: CheckResult = serde_json::from_value(v).expect("roundtrip");
    assert_eq!(back, r);
    // ip-api 响应字段名（regionName）→ CheckResult 的 region
    let api: IpApiResponse = serde_json::from_str(
        r#"{"status":"success","country":"Japan","regionName":"Tokyo","city":"Tokyo","timezone":"Asia/Tokyo","query":"5.6.7.8","isp":"ISP","lat":35.6,"lon":139.7}"#,
    )
    .expect("ip-api json");
    assert_eq!(api.region_name, "Tokyo");
    assert_eq!(api.query, "5.6.7.8");
    assert_eq!(api.timezone_str(), "Asia/Tokyo");
    assert_eq!(CHECK_URL, "https://ipwho.is/");
}

/// apply_result：ok=true 时回填全部字段并清空 lastError。
#[test]
fn apply_result_ok() {
    let mut p = Proxy {
        last_error: "old".into(),
        ..Proxy::default()
    };
    let r = CheckResult {
        ok: true,
        exit_ip: "1.2.3.4".into(),
        country: "US".into(),
        region: "CA".into(),
        city: "LA".into(),
        timezone: "America/Los_Angeles".into(),
        isp: "x".into(),
        lat: 34.0,
        lon: -118.0,
        latency_ms: 42,
        error: String::new(),
    };
    let before = whorl_model::now_millis();
    apply_result(&mut p, &r);
    let after = whorl_model::now_millis();
    assert!(
        p.last_check_at >= before && p.last_check_at <= after,
        "LastCheckAt 应为当前 unix 毫秒"
    );
    assert!(p.last_check_ok);
    assert_eq!(p.latency_ms, 42);
    assert_eq!(
        (p.exit_ip.as_str(), p.country.as_str(), p.region.as_str()),
        ("1.2.3.4", "US", "CA")
    );
    assert_eq!(
        (p.city.as_str(), p.timezone.as_str(), p.isp.as_str()),
        ("LA", "America/Los_Angeles", "x")
    );
    assert_eq!((p.lat, p.lon), (34.0, -118.0));
    assert_eq!(p.last_error, "");
}

/// apply_result：ok=false 时保留旧的出口信息，只写 lastError。
#[test]
fn apply_result_fail_keeps_old_exit() {
    let mut p = Proxy {
        exit_ip: "9.9.9.9".into(),
        country: "JP".into(),
        lat: 35.0,
        ..Proxy::default()
    };
    let r = CheckResult {
        ok: false,
        latency_ms: 15001,
        error: "请求失败: timeout".into(),
        ..Default::default()
    };
    apply_result(&mut p, &r);
    assert!(!p.last_check_ok);
    assert_eq!(p.latency_ms, 15001);
    assert_eq!(p.last_error, "请求失败: timeout");
    assert_eq!(p.exit_ip, "9.9.9.9");
    assert_eq!(p.country, "JP");
    assert_eq!(p.lat, 35.0);
    assert!(p.last_check_at > 0);
}

/// 本地假 ip-api：mock 同时充当 HTTP 代理与源站，验证请求确实经代理拨出、带 UA、
/// 解析 success 响应、非 200 走「代理配置异常」分支、`status != success` 透传 message。
async fn spawn_fake_api(
    status: u16,
    body: &'static str,
) -> (String, tokio::sync::mpsc::Receiver<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = ln.local_addr().expect("addr");
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(8);
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = ln.accept().await else {
                break;
            };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut got = String::new();
                loop {
                    let Ok(n) = s.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    got.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if got.contains("\r\n\r\n") {
                        break;
                    }
                }
                let _ = tx.send(got.clone()).await;
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), rx)
}

#[tokio::test]
async fn check_once_success_via_proxy_and_ua() {
    let body = r#"{"status":"success","country":"Japan","regionName":"Tokyo","city":"Chiyoda","timezone":"Asia/Tokyo","query":"203.0.113.7","isp":"Example ISP","lat":35.69,"lon":139.75}"#;
    let (mock_url, mut rx) = spawn_fake_api(200, body).await;
    // mock 同时充当 HTTP 代理与源站：reqwest 经代理向目标 CHECK_URL 发 absolute-form GET。
    let port: i64 = mock_url
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("port");
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        username: "u".into(),
        password: "p".into(),
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, "http://ip-api.com/json/").await;
    let seen = rx.recv().await.expect("mock should receive request");
    assert!(
        seen.starts_with("GET http://ip-api.com/json/ HTTP/1.1"),
        "应经代理发 absolute-form GET: {seen:?}"
    );
    let ua_lower = format!(
        "user-agent: {}",
        DEFAULT_PROBE_USER_AGENT.to_ascii_lowercase()
    );
    assert!(
        seen.to_ascii_lowercase().contains(&ua_lower),
        "UA 应为默认桌面 UA 且不含 curl/: {seen:?}"
    );
    assert!(!seen.to_ascii_lowercase().contains("user-agent: curl/"));
    assert!(
        seen.to_ascii_lowercase()
            .contains("proxy-authorization: basic "),
        "有用户名时应带 Basic 代理认证: {seen:?}"
    );
    assert!(r.ok, "应成功: {r:?}");
    assert_eq!(r.exit_ip, "203.0.113.7");
    assert_eq!(
        (r.country.as_str(), r.region.as_str(), r.city.as_str()),
        ("Japan", "Tokyo", "Chiyoda")
    );
    assert_eq!(
        (r.timezone.as_str(), r.isp.as_str()),
        ("Asia/Tokyo", "Example ISP")
    );
    assert_eq!((r.lat, r.lon), (35.69, 139.75));
    assert_eq!(r.error, "");
}

#[tokio::test]
async fn check_once_non_200_is_config_error() {
    let (url, _rx) = spawn_fake_api(429, "").await;
    let port: i64 = url
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("port");
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert!(!r.ok);
    assert_eq!(r.error, "代理配置异常，HTTP 429");
    // check() 见到该文案不再重试：直接验证分支条件
    assert!(r.error.contains("代理配置"));
}

#[tokio::test]
async fn check_once_status_not_success_and_bad_json() {
    let (url, _rx) = spawn_fake_api(200, r#"{"status":"fail","message":"private range"}"#).await;
    let port: i64 = url
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("port");
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert!(!r.ok);
    assert_eq!(r.error, "private range");

    let (url, _rx) = spawn_fake_api(200, r#"{"status":"fail"}"#).await;
    let port: i64 = url
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("port");
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert_eq!(r.error, "ip-api 返回失败");

    let (url, _rx) = spawn_fake_api(200, "not json").await;
    let port: i64 = url
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("port");
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert!(r.error.starts_with("解析响应失败: "), "{}", r.error);
}

#[tokio::test]
async fn check_once_connect_failure_reports_request_failed() {
    // 占一个端口再释放，得到一个必然拒连的代理地址
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(ln.local_addr().expect("addr").port());
    drop(ln);
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, "http://ip-api.com/json/").await;
    assert!(!r.ok);
    assert!(r.error.starts_with("请求失败: "), "{}", r.error);
}
#[tokio::test]
async fn check_cancellable_stops_immediately_when_cancelled() {
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(ln.local_addr().expect("addr").port());
    // 监听但永不 accept/响应：让请求挂住，再由 cancel 打断
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = tokio::time::timeout(
        Duration::from_secs(2),
        check_cancellable(&proxy, async {
            tokio::time::sleep(Duration::from_millis(100)).await
        }),
    )
    .await
    .expect("cancel 应立即返回");
    assert!(!r.ok);
    drop(ln);
}

#[test]
fn ipwho_is_response_parses_object_timezone_and_connection() {
    let body = r#"{"ip":"203.0.113.9","success":true,"type":"IPv4","country":"Japan","country_code":"JP","region":"Tokyo","city":"Chiyoda","latitude":35.69,"longitude":139.75,"connection":{"asn":64500,"org":"Example","isp":"Example ISP"},"timezone":{"id":"Asia/Tokyo","utc":"+09:00"}}"#;
    let api: IpApiResponse = serde_json::from_str(body).expect("ipwho.is json");
    assert_eq!(api.timezone_str(), "Asia/Tokyo");
    let r = api.into_check_result(12);
    assert!(r.ok, "{r:?}");
    assert_eq!(r.exit_ip, "203.0.113.9");
    assert_eq!(r.country, "Japan");
    assert_eq!(r.region, "Tokyo");
    assert_eq!(r.city, "Chiyoda");
    assert_eq!(r.timezone, "Asia/Tokyo");
    assert_eq!(r.isp, "Example ISP");
    assert_eq!((r.lat, r.lon), (35.69, 139.75));

    // ipwho.is 也接受字符串形式的 timezone
    let s: IpApiResponse =
        serde_json::from_str(r#"{"success":true,"ip":"2001:db8::1","timezone":"Asia/Tokyo"}"#)
            .expect("string tz");
    assert_eq!(s.timezone_str(), "Asia/Tokyo");

    // success=false 透传 message，缺 message 走兜底文案
    let fail: IpApiResponse =
        serde_json::from_str(r#"{"success":false,"message":"Invalid IP"}"#).unwrap();
    let r = fail.into_check_result(5);
    assert!(!r.ok && r.error == "Invalid IP");
    let fail: IpApiResponse = serde_json::from_str(r#"{"success":false}"#).unwrap();
    assert_eq!(fail.into_check_result(5).error, "ip-api 返回失败");
}

#[tokio::test]
async fn check_once_ipwho_is_format_via_mock_and_rejects_bad_ip() {
    let body = r#"{"success":true,"ip":"198.51.100.23","country":"Germany","region":"Berlin","city":"Berlin","timezone":{"id":"Europe/Berlin"},"connection":{"isp":"Mock ISP"},"latitude":52.52,"longitude":13.405}"#;
    let (url, _rx) = spawn_fake_api(200, body).await;
    let port: i64 = url.rsplit(':').next().and_then(|s| s.parse().ok()).unwrap();
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert!(r.ok, "{r:?}");
    assert_eq!(r.exit_ip, "198.51.100.23");
    assert_eq!(r.timezone, "Europe/Berlin");
    assert_eq!(r.isp, "Mock ISP");
    assert_eq!((r.lat, r.lon), (52.52, 13.405));

    let bad_ip = r#"{"success":true,"ip":"<script>alert(1)</script>","timezone":{"id":"UTC"}}"#;
    let (url, _rx) = spawn_fake_api(200, bad_ip).await;
    let port: i64 = url.rsplit(':').next().and_then(|s| s.parse().ok()).unwrap();
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let r = check_once_at(&proxy, &url).await;
    assert!(r.ok);
    assert_eq!(r.exit_ip, "", "非 IP 字面量必须清空");

    // 经 HTTP 代理访问 https:// 目标时应先发 CONNECT
    let (url, mut rx) = spawn_fake_api(200, "{}").await;
    let port: i64 = url.rsplit(':').next().and_then(|s| s.parse().ok()).unwrap();
    let proxy = Proxy {
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Proxy::default()
    };
    let _ = check_once_at(&proxy, CHECK_URL).await;
    let seen = rx.recv().await.expect("mock should see CONNECT");
    assert!(
        seen.starts_with("CONNECT ipwho.is:443 HTTP/1.1"),
        "HTTPS CHECK_URL 应通过 CONNECT 建隧道: {seen:?}"
    );
}

#[test]
fn apply_result_filters_invalid_timezone_and_exit_ip() {
    let mut p = Proxy {
        timezone: "Asia/Seoul".into(),
        exit_ip: "1.1.1.1".into(),
        ..Proxy::default()
    };
    let mut r = CheckResult {
        ok: true,
        exit_ip: "not-an-ip".into(),
        timezone: "Not/AZone".into(),
        ..Default::default()
    };
    apply_result(&mut p, &r);
    assert_eq!(p.exit_ip, "", "非法 exit_ip 不写入");
    assert_eq!(p.timezone, "Asia/Seoul", "非法 timezone 不覆盖旧值");

    r.exit_ip = "2001:db8::42".into();
    r.timezone = "Local".into();
    apply_result(&mut p, &r);
    assert_eq!(p.exit_ip, "2001:db8::42");
    assert_eq!(p.timezone, "Asia/Seoul", "Local 不写入");

    r.timezone = " Europe/Berlin ".into();
    apply_result(&mut p, &r);
    assert_eq!(p.timezone, "Europe/Berlin");

    // query 非 IP 经 ip-api 格式解析后同样被清空
    let api: IpApiResponse =
        serde_json::from_str(r#"{"status":"success","query":"evil`id`","timezone":"UTC"}"#)
            .unwrap();
    let res = api.into_check_result(1);
    assert_eq!(res.exit_ip, "");
    let api: IpApiResponse =
        serde_json::from_str(r#"{"status":"success","query":"203.0.113.5","timezone":"UTC"}"#)
            .unwrap();
    assert_eq!(api.into_check_result(1).exit_ip, "203.0.113.5");
}

#[test]
fn default_probe_user_agent_is_chrome_not_curl() {
    assert_eq!(
        DEFAULT_PROBE_USER_AGENT,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
    );
    assert!(!DEFAULT_PROBE_USER_AGENT.contains("curl/"));
}

#[tokio::test]
async fn check_endpoints_runs_sequentially_and_falls_back_on_failure() {
    use std::sync::{Arc, Mutex};
    let order: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let urls = [
        "https://one.invalid/",
        "https://two.invalid/",
        "https://three.invalid/",
    ];
    let order1 = order.clone();
    let r = check_endpoints(&urls, move |u| {
        let order = order1.clone();
        let u = u.to_string();
        async move {
            order.lock().unwrap().push(u.clone());
            if u.contains("two") {
                CheckResult {
                    ok: true,
                    exit_ip: "203.0.113.9".into(),
                    ..CheckResult::default()
                }
            } else {
                CheckResult {
                    error: "请求失败: mock failure".into(),
                    ..CheckResult::default()
                }
            }
        }
    })
    .await;
    assert!(r.ok);
    assert_eq!(r.exit_ip, "203.0.113.9");
    assert_eq!(
        order.lock().unwrap().as_slice(),
        ["https://one.invalid/", "https://two.invalid/"],
        "首个失败后回退第二个，成功后不得再请求第三个，且严格串行"
    );

    // 首个直接成功：只发 1 个请求。
    order.lock().unwrap().clear();
    let order2 = order.clone();
    let r = check_endpoints(&urls, move |u| {
        let order = order2.clone();
        let u = u.to_string();
        async move {
            order.lock().unwrap().push(u);
            CheckResult {
                ok: true,
                exit_ip: "198.51.100.1".into(),
                ..CheckResult::default()
            }
        }
    })
    .await;
    assert!(r.ok);
    assert_eq!(order.lock().unwrap().as_slice(), ["https://one.invalid/"]);
}
