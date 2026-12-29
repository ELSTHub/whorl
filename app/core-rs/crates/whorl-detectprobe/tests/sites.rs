//! 第三方检测站套件的用例：站点选择、判读映射、命令行壳，以及假 CDP 的端到端。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use whorl_detectprobe::report::Summary;
use whorl_detectprobe::sites::{
    SiteResult, SitesReport, run_sites, select_sites, site_defs, site_ids,
};
use whorl_detectprobe::sites_cli::{self, Options, ParseOutcome, parse_args, run_with, usage_text};

fn s(x: &[&str]) -> Vec<String> {
    x.iter().map(|v| v.to_string()).collect()
}

// ---------- 1. 站点清单与选择 ----------

#[test]
fn builtin_sites_fixed_order() {
    assert_eq!(
        site_ids(),
        vec![
            "creepjs",
            "pixelscan",
            "sannysoft",
            "browserleaks-canvas",
            "browserleaks-webrtc"
        ]
    );
    for d in site_defs() {
        assert!(d.url.starts_with("https://"), "{}", d.id);
        assert!(!d.script.is_empty(), "{}", d.id);
        assert!(!d.limits.is_empty(), "{}", d.id);
    }
}

#[test]
fn select_sites_default_all_by_id_and_index() {
    assert_eq!(select_sites(&[]).unwrap().len(), 5);
    let one = select_sites(&s(&["creepjs"])).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].id, "creepjs");
    let by_idx = select_sites(&s(&["3"])).unwrap();
    assert_eq!(by_idx[0].id, "sannysoft");
    let comma = select_sites(&s(&["creepjs,pixelscan"])).unwrap();
    assert_eq!(
        comma.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec!["creepjs", "pixelscan"]
    );
    // 去重且保持首次出现顺序。
    let dup = select_sites(&s(&["pixelscan", "1", "pixelscan", "creepjs"])).unwrap();
    assert_eq!(
        dup.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec!["pixelscan", "creepjs"]
    );
}

#[test]
fn select_sites_rejects_unknown_and_bad_index() {
    for bad in ["nope", "0", "6", "creepjs,nope", ""] {
        match select_sites(&s(&[bad])) {
            Ok(_) => panic!("{bad}: must be rejected"),
            Err(e) => assert!(e.to_string().contains("未知检测站"), "{bad}: {e}"),
        }
    }
}

// ---------- 2. 命令行解析 ----------

#[test]
fn parse_defaults_and_forms() {
    assert_eq!(
        parse_args(&[]),
        ParseOutcome::Parsed(Options {
            port: 0,
            home: String::new(),
            window: String::new(),
            sites: Vec::new(),
            timeout: 120,
            json: false,
            exit_zero: false,
        })
    );
    assert_eq!(
        parse_args(&s(&[
            "--port",
            "9333",
            "--sites",
            "creepjs,pixelscan",
            "--timeout=40",
            "--json",
            "--exit-zero"
        ])),
        ParseOutcome::Parsed(Options {
            port: 9333,
            home: String::new(),
            window: String::new(),
            sites: s(&["creepjs", "pixelscan"]),
            timeout: 40,
            json: true,
            exit_zero: true,
        })
    );
    assert_eq!(
        parse_args(&s(&[
            "-home",
            "D:\\w",
            "-window=w1",
            "-sites=sannysoft",
            "-json=false"
        ])),
        ParseOutcome::Parsed(Options {
            port: 0,
            home: "D:\\w".into(),
            window: "w1".into(),
            sites: s(&["sannysoft"]),
            timeout: 120,
            json: false,
            exit_zero: false,
        })
    );
    for h in ["--help", "-help", "-h", "--h"] {
        assert_eq!(parse_args(&s(&[h])), ParseOutcome::Help, "{h}");
    }
    match parse_args(&s(&["--nope"])) {
        ParseOutcome::Error(m) => assert_eq!(m, "flag provided but not defined: -nope"),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--port", "abc"])) {
        ParseOutcome::Error(m) => assert!(m.contains("invalid value"), "{m}"),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["--sites"])) {
        ParseOutcome::Error(m) => assert_eq!(m, "flag needs an argument: -sites"),
        other => panic!("unexpected: {other:?}"),
    }
    match parse_args(&s(&["positional"])) {
        ParseOutcome::Error(m) => assert!(m.contains("unexpected argument"), "{m}"),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn usage_lists_every_site_and_flags() {
    let u = usage_text();
    assert!(u.starts_with("detectprobe sites —— 第三方检测站实跑套件"));
    for k in [
        "--port int",
        "--home string",
        "--window string",
        "--sites string",
        "--timeout int",
        "--json",
        "--exit-zero",
        "--help",
        "退出码:",
        "0  全绿（或 --exit-zero）",
        "1  有红项 / 站点读取失败 / 运行失败",
        "2  用法错误",
    ] {
        assert!(u.contains(k), "usage missing {k:?}");
    }
    for id in site_ids() {
        assert!(u.contains(id), "usage missing site {id}");
    }
    assert!(u.contains("https://abrahamjuliot.github.io/creepjs/"));
}

// ---------- 3. 站点判读映射 ----------

fn sample_site(id: &str) -> &'static whorl_detectprobe::sites::SiteDef {
    site_defs().iter().find(|d| d.id == id).unwrap()
}

fn eval(id: &str, payload: Value) -> Vec<whorl_detectprobe::report::Item> {
    let def = sample_site(id);
    // evaluate 是私有字段，通过真实 run_sites 太慢；这里用公开入口的等价物直接驱动 CLI 层。
    // 为了可测，sites 模块暴露了 evaluate_via_def 内部函数（见 sites.rs）。
    whorl_detectprobe::sites::evaluate_payload(def, &payload)
}

#[test]
fn creepjs_clean_payload_is_green_at_windows_baseline() {
    let payload = json!({
        "ready": true,
        "totalLies": 0,
        "headless": {
            "headlessRating": 0, "likeHeadlessRating": 25, "stealthRating": 0,
            "trueFlags": [],
            "likeHeadlessTrue": ["prefersLightColor", "noContentIndex"]
        },
        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
        "fonts": {"loaded": 13, "reportedLoaded": 13, "reportedTotal": 51},
        "resistance": {"extension": "unknown"}
    });
    let items = eval("creepjs", payload);
    let by = |id: &str| {
        items
            .iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    assert!(by("creepjs.lies").ok);
    assert!(by("creepjs.headless").ok);
    assert!(by("creepjs.likeheadless").ok);
    assert!(by("creepjs.lied").ok);
    assert!(
        by("creepjs.fonts").ok,
        "13/51 is the bare Windows Chromium baseline, not a whorl regression"
    );
    assert!(by("creepjs.fonts").detail.contains("13/51"));
    assert!(by("creepjs.fonts").detail.contains("基线"));
    assert!(by("creepjs.resistance").ok);
}

#[test]
fn creepjs_fonts_below_windows_baseline_is_red() {
    let payload = json!({
        "ready": true,
        "totalLies": 0,
        "headless": {"headlessRating": 0, "likeHeadlessRating": 0, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": []},
        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
        "fonts": {"loaded": 8, "reportedLoaded": 8, "reportedTotal": 51},
        "resistance": {}
    });
    let items = eval("creepjs", payload);
    let fonts = items.iter().find(|i| i.id == "creepjs.fonts").unwrap();
    assert!(!fonts.ok, "8/51 is below the 9/51 native Windows baseline");
    assert!(
        fonts.detail.contains("低于本机裸核 Windows 基线 9/51"),
        "{}",
        fonts.detail
    );
}

#[test]
fn creepjs_fonts_directwrite_jitter_within_baseline_is_green() {
    for n in [11, 12] {
        let payload = json!({
            "ready": true,
            "totalLies": 0,
            "headless": {"headlessRating": 0, "likeHeadlessRating": 0, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": []},
            "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
            "fonts": {"loaded": n, "reportedLoaded": n, "reportedTotal": 51},
            "resistance": {}
        });
        let items = eval("creepjs", payload);
        let fonts = items.iter().find(|i| i.id == "creepjs.fonts").unwrap();
        assert!(
            fonts.ok,
            "{n}/51 must pass static baseline given DirectWrite jitter"
        );
    }
}

#[test]
fn creepjs_fonts_denominator_must_be_site_font_list() {
    let payload = json!({
        "ready": true,
        "totalLies": 0,
        "headless": {"headlessRating": 0, "likeHeadlessRating": 0, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": []},
        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
        "fonts": {"loaded": 1, "reportedLoaded": 1, "reportedTotal": 1},
        "resistance": {}
    });
    let items = eval("creepjs", payload);
    let fonts = items.iter().find(|i| i.id == "creepjs.fonts").unwrap();
    assert!(
        !fonts.ok,
        "a 1/1 custom list must not pass the 13/51 baseline"
    );
    assert!(
        fonts.detail.contains("分母不是站点 FONT_LIST 的 51"),
        "{}",
        fonts.detail
    );
}

#[test]
fn creepjs_fonts_reported_count_must_match_loaded_array_length() {
    let payload = json!({
        "ready": true,
        "totalLies": 0,
        "headless": {"headlessRating": 0, "likeHeadlessRating": 0, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": []},
        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
        "fonts": {"loaded": 13, "reportedLoaded": 20, "reportedTotal": 51},
        "resistance": {}
    });
    let items = eval("creepjs", payload);
    let fonts = items.iter().find(|i| i.id == "creepjs.fonts").unwrap();
    assert!(
        !fonts.ok,
        "reported load count must agree with the loaded list length"
    );
    assert!(fonts.detail.contains("不一致"), "{}", fonts.detail);
}

#[test]
fn creepjs_lies_and_headless_are_red() {
    let payload = json!({
        "ready": true,
        "totalLies": 3,
        "headless": {
            "headlessRating": 38, "likeHeadlessRating": 50, "stealthRating": 40,
            "trueFlags": ["hasToStringProxy", "hasIframeProxy"],
            "likeHeadlessTrue": ["noChrome"]
        },
        "liedFlags": {"screen": false, "canvas2d": true, "canvasWebgl": false, "timezone": false, "offlineAudioContext": true},
        "fonts": {"loaded": 51, "reportedLoaded": 51, "reportedTotal": 51},
        "resistance": {"extension": "puppeteer-extra"}
    });
    let items = eval("creepjs", payload);
    let by = |id: &str| {
        items
            .iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    assert!(!by("creepjs.lies").ok);
    assert!(by("creepjs.lies").detail.contains("3"));
    assert!(!by("creepjs.headless").ok);
    assert!(by("creepjs.headless").detail.contains("hasToStringProxy"));
    assert!(!by("creepjs.lied").ok);
    let detail = &by("creepjs.lied").detail;
    assert!(
        detail.contains("canvas2d") && detail.contains("offlineAudioContext"),
        "{detail}"
    );
    assert!(!detail.contains("screen"), "{detail}");
    assert!(by("creepjs.fonts").ok);
}

#[test]
fn creepjs_missing_lied_flag_counts_as_red() {
    let payload = json!({
        "ready": true,
        "totalLies": 0,
        "headless": {"headlessRating": 0, "likeHeadlessRating": 0, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": []},
        "liedFlags": {},
        "fonts": {"loaded": 1, "reportedLoaded": 1, "reportedTotal": 1},
        "resistance": {}
    });
    let items = eval("creepjs", payload);
    assert!(!items.iter().find(|i| i.id == "creepjs.lied").unwrap().ok);
}

fn px_payload(status: &str, failed_labels: &[&str]) -> Value {
    let labels = ["Browser", "Location", "Proxy", "Fingerprint", "Bot check"];
    let cards: Vec<Value> = labels
        .iter()
        .map(|l| {
            json!({
                "label": l,
                "failed": failed_labels.contains(l),
                "text": format!("{l} card text")
            })
        })
        .collect();
    json!({"ready": true, "status": status, "cards": cards})
}

#[test]
fn pixelscan_cards_mapping() {
    let items = eval(
        "pixelscan",
        px_payload("inconsistent", &["Location", "Proxy"]),
    );
    let by = |id: &str| {
        items
            .iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    assert!(by("pixelscan.browser").ok);
    assert!(!by("pixelscan.location").ok);
    assert!(!by("pixelscan.proxy").ok);
    assert!(by("pixelscan.fingerprint").ok);
    assert!(by("pixelscan.bot").ok);
    assert!(!by("pixelscan.verdict").ok);
    assert!(by("pixelscan.verdict").detail.contains("inconsistent"));

    let clean = eval("pixelscan", px_payload("consistent", &[]));
    assert!(clean.iter().all(|i| i.ok), "{clean:?}");
    assert!(
        clean
            .iter()
            .find(|i| i.id == "pixelscan.verdict")
            .unwrap()
            .detail
            .contains("consistent")
    );
}

#[test]
fn pixelscan_missing_card_is_red() {
    let mut payload = px_payload("consistent", &[]);
    payload["cards"].as_array_mut().unwrap().pop();
    let items = eval("pixelscan", payload);
    let bot = items.iter().find(|i| i.id == "pixelscan.bot").unwrap();
    assert!(!bot.ok);
    assert!(bot.detail.contains("卡片缺失"));
}

#[test]
fn sannysoft_counts() {
    let ok = eval(
        "sannysoft",
        json!({"ready": true, "passed": 31, "failed": 0, "warn": 0, "rows": [
            {"name": "WebDriver (New)", "status": "passed", "result": "missing (passed)"}
        ]}),
    );
    assert_eq!(ok.len(), 1);
    assert!(ok[0].ok);
    assert!(ok[0].detail.contains("passed=31"));

    let bad = eval(
        "sannysoft",
        json!({"ready": true, "passed": 29, "failed": 1, "warn": 1, "rows": [
            {"name": "TRANSPARENT_PIXEL", "status": "failed", "result": "bad"},
            {"name": "CHR_DEBUG_TOOLS", "status": "warn", "result": "warn"}
        ]}),
    );
    assert!(!bad[0].ok);
    assert!(bad[0].detail.contains("failed=1"));
    assert!(bad[0].detail.contains("TRANSPARENT_PIXEL"));
    assert!(bad[0].detail.contains("CHR_DEBUG_TOOLS"));
}

#[test]
fn browserleaks_canvas_and_webrtc() {
    let c = eval(
        "browserleaks-canvas",
        json!({"ready": true, "signature": "72F256F852229AD05AC3C98D9ADA58B4",
            "uniqueness": "100%", "fileSize": "5545 bytes", "colors": "225"}),
    );
    assert!(c[0].ok);
    assert!(c[0].detail.contains("72F256F852229AD05AC3C98D9ADA58B4"));

    let bad_c = eval(
        "browserleaks-canvas",
        json!({"ready": true, "signature": "not-hex"}),
    );
    assert!(!bad_c[0].ok);

    let w = eval(
        "browserleaks-webrtc",
        json!({"ready": true, "leakTest": "✔ No Leak", "localIp": "-", "publicIp": "-"}),
    );
    assert!(w[0].ok);
    assert!(w[0].detail.contains("No Leak"));

    let direct = eval(
        "browserleaks-webrtc",
        json!({"ready": true, "leakTest": "✔ No Leak", "localIp": "-", "publicIp": "20.246.54.192"}),
    );
    assert!(
        direct[0].ok,
        "direct egress with public srflx is not a local leak"
    );

    let leak = eval(
        "browserleaks-webrtc",
        json!({"ready": true, "leakTest": "Leak detected", "localIp": "192.168.1.7", "publicIp": "203.0.113.9"}),
    );
    assert!(!leak[0].ok);
    assert!(leak[0].detail.contains("192.168.1.7"));
}

// ---------- 4. 假 CDP 端到端 ----------

type Handler = Arc<dyn Fn(&str, Value) -> Result<Value, (i64, String)> + Send + Sync + 'static>;

struct FakeCdp {
    port: i32,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCdp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fake_cdp<F>(handler: F) -> FakeCdp
where
    F: Fn(&str, Value) -> Result<Value, (i64, String)> + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler: Handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _peer)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move { handle_conn(stream, port, h).await });
        }
    });
    FakeCdp {
        port: i32::from(port),
        task,
    }
}

async fn handle_conn(stream: tokio::net::TcpStream, port: u16, h: Handler) {
    let mut head: Vec<u8> = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.peek(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                head.extend_from_slice(&buf[..n]);
                if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 16 * 1024 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    }
    let text = String::from_utf8_lossy(&head);
    let first = text.lines().next().unwrap_or("");
    let method = first.split_whitespace().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let mut stream = stream;
    if method == "GET" && path == "/json/version" {
        let mut sink = [0u8; 4096];
        let _ = stream.read(&mut sink).await;
        let body = format!(
            r#"{{"Browser":"fake","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.shutdown().await;
        return;
    }
    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    while let Some(item) = ws.next().await {
        let t = match item {
            Ok(Message::Text(t)) => t,
            Ok(_) => continue,
            Err(_) => return,
        };
        let Ok(req) = serde_json::from_str::<Value>(t.as_str()) else {
            return;
        };
        let id = req.get("id").cloned().unwrap_or(json!(0));
        let m = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        // CDP 的 sessionId 是帧顶层字段，不在 params 里；转存进 params 供假处理器区分会话。
        if let Some(sid) = req.get("sessionId").cloned()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("sessionId".to_string(), sid);
        }
        let frame = match h(&m, params) {
            // 顶层 null 模拟 CDP 命令无回包，按页面脚本返回 null 时用 eval_result 包装。
            Ok(Value::Null) => continue,
            Ok(res) => json!({"id": id, "result": res}),
            Err((code, msg)) => json!({"id": id, "error": {"code": code, "message": msg}}),
        };
        if ws
            .send(Message::Text(frame.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
    }
}

fn eval_result(v: Value) -> Value {
    json!({"result": {"type": "object", "value": v}})
}

/// 模拟：creep 第一次 poll 未就绪（null），第二次就绪；pixelscan 直接就绪。
/// 执行顺序为 pixelscan（T1）先跑、creepjs（T2）后跑；报告仍按请求顺序 [creepjs, pixelscan]。
#[tokio::test]
async fn run_sites_end_to_end_with_fake_cdp() {
    let creep_payload = json!({
        "ready": true, "totalLies": 0,
        "headless": {"headlessRating": 0, "likeHeadlessRating": 25, "stealthRating": 0, "trueFlags": [], "likeHeadlessTrue": ["prefersLightColor"]},
        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
        "fonts": {"loaded": 13, "reportedLoaded": 13, "reportedTotal": 51},
        "resistance": {"extension": "unknown"}
    });
    let px_payload = json!({
        "ready": true, "status": "inconsistent",
        "cards": [
            {"label": "Browser", "failed": false, "text": "Chrome 150.0.0.0 on Windows Browser"},
            {"label": "Location", "failed": true, "text": "Timezone spoofed Location"},
            {"label": "Proxy", "failed": true, "text": "Proxy detected Proxy"},
            {"label": "Fingerprint", "failed": false, "text": "No masking detected Fingerprint"},
            {"label": "Bot check", "failed": false, "text": "No automated behavior detected Bot check"}
        ]
    });
    let creep_calls = Arc::new(AtomicUsize::new(0));
    let targets = Arc::new(Mutex::new(Vec::<String>::new()));
    let evaluated = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let cc = creep_calls.clone();
    let tt = targets.clone();
    let ee = evaluated.clone();
    let creep_json = creep_payload.to_string();
    let px_json = px_payload.to_string();
    let srv = fake_cdp(move |method, params| match method {
        "Target.createTarget" => {
            let url = params["url"].as_str().unwrap_or("").to_string();
            let id = format!("T{}", tt.lock().unwrap().len() + 1);
            tt.lock().unwrap().push(url);
            Ok(json!({"targetId": id}))
        }
        "Target.attachToTarget" => {
            let tid = params["targetId"].as_str().unwrap_or("").to_string();
            Ok(json!({"sessionId": format!("S-{tid}")}))
        }
        "Target.closeTarget" => Ok(json!({"success": true})),
        "Runtime.evaluate" => {
            let sid = params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let expr = params["expression"].as_str().unwrap_or("").to_string();
            ee.lock().unwrap().push((sid.clone(), expr.clone()));
            if sid == "S-T1" {
                // pixelscan 先执行（T1）：直接就绪。
                Ok(eval_result(Value::String(px_json.clone())))
            } else if sid == "S-T2" {
                // creepjs 后执行（T2）：首次 null，第二次才返回判读。
                if cc.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(eval_result(Value::Null))
                } else {
                    Ok(eval_result(Value::String(creep_json.clone())))
                }
            } else {
                Err((-32000, "unexpected session".to_string()))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    let rep = run_sites(
        srv.port,
        &s(&["creepjs", "pixelscan"]),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert_eq!(rep.tool, "detectprobe-sites");
    assert_eq!(rep.port, srv.port);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.sites.len(), 2);
    assert_eq!(rep.sites[0].site, "creepjs");
    assert_eq!(rep.sites[1].site, "pixelscan");
    // Target.createTarget 按执行顺序：pixelscan 先、creepjs 后。
    let urls = targets.lock().unwrap().clone();
    assert_eq!(urls, vec![site_defs()[1].url, site_defs()[0].url]);
    // creepjs 6 项全绿（13/51 达到裸 Windows 基线）；pixelscan 6 项 3 绿 3 红；合计 12 项 9 绿 3 红。
    assert_eq!(
        rep.sites[0].summary,
        Summary {
            total: 6,
            green: 6,
            red: 0
        }
    );
    assert_eq!(
        rep.sites[1].summary,
        Summary {
            total: 6,
            green: 3,
            red: 3
        }
    );
    assert_eq!(
        rep.summary,
        Summary {
            total: 12,
            green: 9,
            red: 3
        }
    );
    assert!(!rep.sites[0].limits.is_empty());
    // 判读脚本在对应 session 上执行过；creepjs 被 poll 了两次。
    let evals = evaluated.lock().unwrap().clone();
    assert!(
        evals
            .iter()
            .any(|(sid, expr)| sid == "S-T2" && expr.contains("window.Fingerprint"))
    );
    assert!(
        evals
            .iter()
            .any(|(sid, expr)| sid == "S-T1" && expr.contains("pxlscn-checker-card"))
    );
    assert_eq!(creep_calls.load(Ordering::SeqCst), 2);
}

/// 页面一直不出结论，缺少导航失败证据时必须硬拦。
#[tokio::test]
async fn run_sites_timeout_is_reported_not_passed() {
    let targets = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let targets_inner = targets.clone();
    let srv = fake_cdp(move |method, _params| match method {
        "Target.createTarget" => {
            let n = targets_inner.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(json!({"targetId": format!("T{n}")}))
        }
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Runtime.evaluate" => Ok(eval_result(Value::Null)),
        _ => Ok(json!({})),
    })
    .await;
    let rep = run_sites(srv.port, &s(&["creepjs"]), Duration::from_millis(600))
        .await
        .unwrap();
    assert!(rep.sites.is_empty());
    assert_eq!(rep.summary, Summary::default());
    assert_eq!(rep.errors.len(), 1);
    assert!(
        !rep.errors[0].starts_with("unreachable: "),
        "{:?}",
        rep.errors
    );
    assert!(rep.errors[0].contains("creepjs"), "{:?}", rep.errors);
    assert!(rep.errors[0].contains("超时"), "{:?}", rep.errors);
    assert_eq!(targets.load(Ordering::SeqCst), 2, "超时应换新页重试 1 次");
    assert!(
        rep.duration_ms < 1000,
        "两次尝试应共用 600 ms 预算: {} ms",
        rep.duration_ms
    );
}

#[tokio::test]
async fn stalled_cdp_commands_share_the_site_deadline_and_still_close_pages() {
    for stalled in [
        "Target.createTarget",
        "Target.attachToTarget",
        "Runtime.evaluate",
        "Page.getFrameTree",
        "Target.closeTarget",
    ] {
        let closes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = closes.clone();
        let srv = fake_cdp(move |method, _| {
            if method == "Target.closeTarget" {
                observed.fetch_add(1, Ordering::SeqCst);
            }
            if method == stalled {
                return Ok(Value::Null);
            }
            match method {
                "Target.createTarget" => Ok(json!({"targetId":"T1"})),
                "Target.attachToTarget" => Ok(json!({"sessionId":"S1"})),
                "Runtime.evaluate" => Ok(eval_result(Value::Null)),
                _ => Ok(json!({})),
            }
        })
        .await;
        let rep = tokio::time::timeout(
            Duration::from_secs(1),
            run_sites(srv.port, &s(&["creepjs"]), Duration::from_millis(600)),
        )
        .await
        .unwrap_or_else(|_| panic!("{stalled} 无回包时超出单站预算"))
        .unwrap();
        assert_eq!(rep.errors.len(), 1, "{stalled}");
        assert!(!rep.errors[0].starts_with("unreachable:"), "{stalled}");
        let expected = if stalled == "Target.createTarget" {
            0
        } else {
            2
        };
        assert_eq!(closes.load(Ordering::SeqCst), expected, "{stalled}");
    }
}

#[tokio::test]
async fn only_two_confirmed_navigation_failures_are_unreachable() {
    for confirmed in [1, 2] {
        let attempts = std::sync::atomic::AtomicUsize::new(0);
        let srv = fake_cdp(move |method, _| match method {
            "Target.createTarget" => Ok(json!({"targetId":"T1"})),
            "Target.attachToTarget" => Ok(json!({"sessionId":"S1"})),
            "Runtime.evaluate" => Ok(eval_result(Value::Null)),
            "Page.getFrameTree" if attempts.fetch_add(1, Ordering::SeqCst) < confirmed => {
                Ok(json!({"frameTree":{"frame":{"unreachableUrl":"https://example.test/"}}}))
            }
            _ => Ok(json!({})),
        })
        .await;
        let rep = run_sites(srv.port, &s(&["creepjs"]), Duration::from_millis(600))
            .await
            .unwrap();
        assert_eq!(
            rep.errors[0].starts_with("unreachable: navigation_failed: "),
            confirmed == 2
        );
    }
}

#[tokio::test]
async fn script_exceptions_and_malformed_results_are_hard_errors() {
    for reply in [
        json!({"exceptionDetails":{"text":"broken script"}}),
        eval_result(json!("{invalid")),
        eval_result(json!("{}")),
    ] {
        let srv = fake_cdp(move |method, _| match method {
            "Target.createTarget" => Ok(json!({"targetId":"T1"})),
            "Target.attachToTarget" => Ok(json!({"sessionId":"S1"})),
            "Runtime.evaluate" => Ok(reply.clone()),
            _ => Ok(json!({})),
        })
        .await;
        let rep = run_sites(srv.port, &s(&["creepjs"]), Duration::from_millis(600))
            .await
            .unwrap();
        assert!(rep.sites.is_empty());
        assert!(rep.errors[0].contains("判读"), "{:?}", rep.errors);
    }
}

/// 首次超时、第二次新页成功出结论时：不记 error，结果正常入报告。
#[tokio::test]
async fn run_sites_timeout_retries_and_succeeds() {
    let targets = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let targets_inner = targets.clone();
    let srv = fake_cdp(move |method, params| match method {
        "Target.createTarget" => {
            let n = targets_inner.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(json!({"targetId": format!("T{n}")}))
        }
        "Target.attachToTarget" => {
            let tid = params["targetId"].as_str().unwrap_or("");
            Ok(json!({"sessionId": format!("S-{tid}")}))
        }
        "Runtime.evaluate" => {
            let sid = params["sessionId"].as_str().unwrap_or("");
            if sid == "S-T1" {
                return Ok(eval_result(Value::Null));
            }
            let payload = json!({"passed": 31, "failed": 0, "warn": 0, "rows": []}).to_string();
            Ok(eval_result(Value::String(payload)))
        }
        _ => Ok(json!({})),
    })
    .await;
    let rep = run_sites(srv.port, &s(&["sannysoft"]), Duration::from_millis(600))
        .await
        .unwrap();
    assert_eq!(targets.load(Ordering::SeqCst), 2);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.sites.len(), 1);
    assert_eq!(rep.sites[0].site, "sannysoft");
}

/// 未知站点 / 无效端口 / 未监听端口在建立连接前就失败。
#[tokio::test]
async fn run_sites_error_paths() {
    let e = run_sites(9300, &s(&["nope"]), Duration::from_secs(1))
        .await
        .err()
        .unwrap();
    assert!(e.to_string().contains("未知检测站"), "{e}");
    let e = run_sites(70000, &[], Duration::from_secs(1))
        .await
        .err()
        .unwrap();
    assert!(e.to_string().contains("无效的 CDP 端口"), "{e}");
    let e = run_sites(1, &[], Duration::from_secs(1))
        .await
        .err()
        .unwrap();
    assert!(matches!(e, whorl_detectprobe::SitesError::Dial(_)), "{e}");
}

/// 某个站点在 attach 阶段失败：该站记 error，后续站点继续。
#[tokio::test]
async fn run_sites_continues_after_site_failure() {
    let sanny_payload = json!({
        "ready": true, "passed": 31, "failed": 0, "warn": 0,
        "rows": [{"name": "WebDriver (New)", "status": "passed", "result": "missing (passed)"}]
    });
    let sanny_json = sanny_payload.to_string();
    let close_calls = Arc::new(AtomicUsize::new(0));
    let cc = close_calls.clone();
    let srv = fake_cdp(move |method, params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => {
            let _ = params;
            Ok(json!({"sessionId": "S1"}))
        }
        "Target.closeTarget" => {
            cc.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"success": true}))
        }
        "Runtime.evaluate" => {
            let expr = params["expression"].as_str().unwrap_or("");
            // sannysoft 的判读脚本包含 VIDEO_CODECS；creepjs 的脚本不含。
            if expr.contains("VIDEO_CODECS") {
                Ok(eval_result(Value::String(sanny_json.clone())))
            } else {
                Ok(eval_result(Value::Null))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    // sannysoft 先执行并出结果，creepjs 最后执行并超时记 error；报告按请求顺序恢复（只剩 sannysoft）。
    let rep = run_sites(
        srv.port,
        &s(&["creepjs", "sannysoft"]),
        Duration::from_millis(400),
    )
    .await
    .unwrap();
    assert_eq!(rep.sites.len(), 1, "{:?}", rep.errors);
    assert_eq!(rep.sites[0].site, "sannysoft");
    assert!(rep.sites[0].summary.green == 1);
    assert_eq!(rep.errors.len(), 1);
    assert!(rep.errors[0].contains("creepjs"));
    assert!(
        close_calls.load(Ordering::SeqCst) >= 2,
        "both targets must be closed"
    );
}

// ---------- 5. CLI 壳输出与退出码 ----------

fn sample_report(red: bool, errors: Vec<String>) -> SitesReport {
    let items = vec![
        whorl_detectprobe::Item {
            id: "creepjs.lies".into(),
            ok: !red,
            detail: "totalLies=0".into(),
        },
        whorl_detectprobe::Item {
            id: "creepjs.fonts".into(),
            ok: false,
            detail: "load 13/51".into(),
        },
    ];
    let summary = whorl_detectprobe::summarize(&items);
    SitesReport {
        tool: "detectprobe-sites".into(),
        port: 9333,
        started_at: "2026-01-02T03:04:05Z".into(),
        duration_ms: 42,
        errors,
        sites: vec![SiteResult {
            site: "creepjs".into(),
            url: "https://abrahamjuliot.github.io/creepjs/".into(),
            duration_ms: 40,
            limits: vec!["l1".into()],
            items,
            summary,
        }],
        summary,
    }
}

#[test]
fn cli_help_and_usage_errors() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--help"]), &mut out, &mut err, |_, _, _| {
        panic!("exec must not run")
    });
    assert_eq!(code, 0);
    assert!(out.is_empty());
    assert_eq!(String::from_utf8(err).unwrap(), usage_text());

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&[]), &mut out, &mut err, |_, _, _| {
        panic!("exec must not run")
    });
    assert_eq!(code, 2);
    let e = String::from_utf8(err).unwrap();
    assert!(e.starts_with("错误: 需要 --port 或 --home\n"), "{e}");
    assert!(e.ends_with(&usage_text()));

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--bogus"]), &mut out, &mut err, |_, _, _| {
        panic!("exec must not run")
    });
    assert_eq!(code, 2);
    let e = String::from_utf8(err).unwrap();
    assert!(
        e.starts_with("flag provided but not defined: -bogus\n"),
        "{e}"
    );
}

#[test]
fn cli_passes_resolved_port_sites_and_timeout_to_exec() {
    let seen = Arc::new(Mutex::new(None::<(i32, Vec<String>, Duration)>));
    let sn = seen.clone();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&[
            "--port",
            "9444",
            "--sites",
            "creepjs,pixelscan",
            "--timeout",
            "7",
            "--exit-zero",
        ]),
        &mut out,
        &mut err,
        move |port, sites, timeout| {
            *sn.lock().unwrap() = Some((port, sites.to_vec(), timeout));
            Ok(sample_report(true, vec![]))
        },
    );
    assert_eq!(code, 0, "exit-zero must suppress red exit");
    let (port, sites, timeout) = seen.lock().unwrap().clone().unwrap();
    assert_eq!(port, 9444);
    assert_eq!(sites, s(&["creepjs", "pixelscan"]));
    assert_eq!(timeout, Duration::from_secs(7));
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("detectprobe sites  port=9333"), "{text}");
    assert!(text.contains("[creepjs]"), "{text}");
    assert!(text.contains("[RED] creepjs.lies"), "{text}");
    assert!(
        text.contains("summary: total=2 green=0 red=2 sites=1 errors=0"),
        "{text}"
    );
}

#[test]
fn cli_exit_codes_red_errors_green_and_json() {
    // 有红项 → 1。
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "1"]), &mut out, &mut err, |_, _, _| {
        Ok(sample_report(true, vec![]))
    });
    assert_eq!(code, 1);

    // 全绿且无 errors → 0。
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "1"]), &mut out, &mut err, |_, _, _| {
        // 把两项都改成绿。
        let mut r = sample_report(false, vec![]);
        r.sites[0].items[1].ok = true;
        r.sites[0].summary = whorl_detectprobe::summarize(&r.sites[0].items);
        r.summary = r.sites[0].summary;
        Ok(r)
    });
    assert_eq!(code, 0);

    // 即使全是绿项，站点级 errors 非空 → 1。
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "1"]), &mut out, &mut err, |_, _, _| {
        let mut r = sample_report(false, vec!["pixelscan: 等待站点出结论超时".into()]);
        r.sites[0].items[0].ok = true;
        r.sites[0].items[1].ok = true;
        r.sites[0].summary = whorl_detectprobe::summarize(&r.sites[0].items);
        r.summary = r.sites[0].summary;
        Ok(r)
    });
    assert_eq!(code, 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("errors:"), "{text}");
    assert!(text.contains("pixelscan: 等待站点出结论超时"), "{text}");

    // JSON 形态。
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(
        &s(&["--port", "1", "--json"]),
        &mut out,
        &mut err,
        |_, _, _| Ok(sample_report(true, vec!["x: y".into()])),
    );
    assert_eq!(code, 1);
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["tool"], "detectprobe-sites");
    assert_eq!(v["port"], 9333);
    assert_eq!(v["errors"][0], "x: y");
    assert_eq!(v["sites"][0]["site"], "creepjs");
    assert_eq!(v["sites"][0]["items"][0]["id"], "creepjs.lies");
    assert_eq!(v["summary"]["red"], 2);
    assert_eq!(v["durationMs"], 42);

    // exec 失败（连接失败等）→ 1，错误写 stderr。
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with(&s(&["--port", "1"]), &mut out, &mut err, |_, _, _| {
        Err("端口 1 上没有 CDP".into())
    });
    assert_eq!(code, 1);
    assert!(
        String::from_utf8(err)
            .unwrap()
            .contains("端口 1 上没有 CDP")
    );
}

// ---------- 6. 真实浏览器实跑（ignored） ----------

/// 需要先显式开启调试端口：`whorl open <id> --debug-cdp --detach`（或 `whorl serve --debug-cdp` 后
/// 经该服务打开窗口），并把 CDP 端口设到 `WHORL_CDP_PORT`（未设时回退 9300）：
/// `cargo test -p whorl-detectprobe --test sites -- --ignored real_sites_run`
/// 生产零 CDP 窗口没有可拨端口，不能跑这条活体测试；结果只代表 debug-CDP 窗口。
#[tokio::test]
#[ignore = "需要运行中的真实 debug-CDP 端点（whorl open --debug-cdp --detach）：设 WHORL_CDP_PORT（未设回退 9300）"]
async fn real_sites_run() {
    let port: i32 = std::env::var("WHORL_CDP_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(9300);
    let rep = run_sites(
        port,
        &s(&["creepjs", "pixelscan", "sannysoft"]),
        Duration::from_secs(90),
    )
    .await
    .unwrap();
    assert_eq!(rep.tool, "detectprobe-sites");
    assert!(rep.errors.is_empty(), "errors={:?}", rep.errors);
    assert_eq!(rep.sites.len(), 3);
    for site in &rep.sites {
        assert!(!site.items.is_empty(), "{} has no items", site.site);
    }
    let ids: Vec<&str> = rep
        .sites
        .iter()
        .flat_map(|s| s.items.iter().map(|i| i.id.as_str()))
        .collect();
    for want in ["creepjs.lies", "pixelscan.verdict", "sannysoft.summary"] {
        assert!(ids.contains(&want), "missing {want} in {ids:?}");
    }
    assert_eq!(rep.summary.total, rep.summary.green + rep.summary.red);
}

#[test]
fn sites_cli_exports_are_linked() {
    let _ = sites_cli::DEFAULT_TIMEOUT_SECS;
    assert_eq!(sites_cli::DEFAULT_TIMEOUT_SECS, 120);
}
