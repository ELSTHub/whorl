//! whorl-cdp 的 golden：夹具由 Go 侧 TestExportGoldenCdp 导出到 testdata/cdp/probe.json。

use std::path::PathBuf;

use serde_json::Value;
use whorl_cdp::{
    MARKER_DISCOVERY_JS, PROBE_TARGET_TITLE, applied_probe_js, inject_deadline_for, js_string,
    marker_hint_of, ws_url_port,
};

fn testdata() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn golden_probe_matches_go() {
    let dir = testdata();
    let expected = whorl_golden::load_json(&dir, "cdp/probe.json");
    let mut actual = serde_json::Map::new();

    // appliedProbeJS：键是 hint
    let mut probes = serde_json::Map::new();
    for (hint, _) in expected["appliedProbeJS"].as_object().expect("map") {
        probes.insert(hint.clone(), Value::String(applied_probe_js(hint)));
    }
    actual.insert("appliedProbeJS".into(), Value::Object(probes));

    let mut strings = serde_json::Map::new();
    for (s, _) in expected["jsString"].as_object().expect("map") {
        strings.insert(s.clone(), Value::String(js_string(s)));
    }
    actual.insert("jsString".into(), Value::Object(strings));

    // markerHintOf 的键是 a/b/c...，按 Go 导出时的顺序还原脚本输入。
    let script_cases = go_script_cases();
    let mut hints = serde_json::Map::new();
    for (i, script) in script_cases.iter().enumerate() {
        let key = ((b'a' + i as u8) as char).to_string();
        hints.insert(key, Value::String(marker_hint_of(script)));
    }
    actual.insert("markerHintOf".into(), Value::Object(hints));

    let mut ws_ports = serde_json::Map::new();
    for (ws, _) in expected["wsURLPort"].as_object().expect("map") {
        ws_ports.insert(ws.clone(), Value::from(ws_url_port(ws)));
    }
    actual.insert("wsURLPort".into(), Value::Object(ws_ports));

    actual.insert(
        "markerDiscoveryJS".into(),
        Value::String(MARKER_DISCOVERY_JS.to_string()),
    );
    actual.insert(
        "probeTargetTitle".into(),
        Value::String(PROBE_TARGET_TITLE.to_string()),
    );

    let mut deadlines = serde_json::Map::new();
    for typ in [
        "page",
        "iframe",
        "worker",
        "service_worker",
        "shared_worker",
        "worklet",
        "webview",
        "background_page",
        "app",
        "other",
    ] {
        deadlines.insert(
            typ.to_string(),
            Value::from(inject_deadline_for(typ).as_millis() as u64),
        );
    }
    actual.insert("injectDeadlineMs".into(), Value::Object(deadlines));

    let actual = Value::Object(actual);
    // 按解析后的 JSON 值比对（契约 §5）：Go 会把 <>& 转义成 \u003c 等，Rust serde_json
    // 不转义。whorl_golden::assert_json 当前按 pretty 文本逐字节比较，会把这些等价写法
    // 判成不同，所以这里直接用 Value 相等断言；两边是同一份 Go 导出的夹具。
    assert_eq!(actual, expected, "golden(cdp/probe.json) 不一致");
}

fn go_script_cases() -> Vec<String> {
    vec![
        String::new(),
        "window.__fpv1__={applied:true};".to_string(),
        "(function(){var CFG={\"markerKey\":\"_nx0123456789ab\"};})();".to_string(),
        "(function(){var CFG={\"markerKey\":\"bad space\"};})();".to_string(),
        format!(
            "(function(){{var CFG={{\"markerKey\":\"{}\"}};}})();",
            "\0".repeat(33)
        ),
    ]
}
