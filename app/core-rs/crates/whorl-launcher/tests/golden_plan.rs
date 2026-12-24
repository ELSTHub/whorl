#![cfg(windows)]
//! 启动计划回归：`testdata/launcher/plan/<case>.json` 的 `request` 输入在本地临时 home 上
//! 跑 `plan_launch`（AliasModeChromium，生产默认零 CDP），投影字段与 `plan` 段逐项比对。

use std::path::PathBuf;

use serde_json::{Value, json};
use whorl_launcher::{
    DIR_INJECT_EXT, DIR_PLUGINS, DIR_PROFILES, LaunchOpts, LaunchPlan, plan_launch, safe_name,
};
use whorl_model::{Proxy, Window};

fn testdata() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

const CASES: [&str; 6] = [
    "default-headless",
    "default-headful",
    "proxy-system-headless",
    "proxy-system-headful",
    "extensions-startup-headless",
    "extensions-startup-headful",
];

fn make_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("tempdir");
    for name in ["ext-alpha", "ext-beta"] {
        let pd: PathBuf = home.path().join(DIR_PLUGINS).join(name);
        std::fs::create_dir_all(&pd).expect("mkdir plugin");
        let manifest = format!(r#"{{"manifest_version":3,"name":"{name}","version":"1.0"}}"#);
        std::fs::write(pd.join("manifest.json"), manifest).expect("write plugin manifest");
    }
    let ext_dir = home
        .path()
        .join(DIR_PROFILES)
        .join(safe_name("win_plan_ext"))
        .join(DIR_INJECT_EXT);
    std::fs::create_dir_all(&ext_dir).expect("mkdir inject ext");
    std::fs::write(
        ext_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"WhorlInject","version":"1.0","content_scripts":[{"matches":["<all_urls>"],"js":["inject.js"],"run_at":"document_start"}]}"#,
    )
    .expect("write inject manifest");
    std::fs::write(ext_dir.join("inject.js"), "/*x*/").expect("write inject.js");
    home
}

fn replace_home(s: &str, home: &str) -> String {
    s.replace(home, "<HOME>")
}

fn replace_home_vec(v: &[String], home: &str) -> Vec<String> {
    v.iter().map(|s| replace_home(s, home)).collect()
}

fn route_from_go(v: &Value) -> Option<whorl_kernel::Route> {
    let o = v.as_object()?;
    let s = |k: &str| {
        o.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Some(whorl_kernel::Route {
        mode: s("Mode"),
        proxy_server: s("ProxyServer"),
        source: s("Source"),
        no_proxy: o.get("NoProxy").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn project(plan: &LaunchPlan, home: &str) -> Value {
    let ext_dir = plan.ext_dir.to_string_lossy();
    let profile = plan.profile_dir.to_string_lossy();
    let user_dirs: Vec<String> = plan
        .user_extension_dirs
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let load: Vec<String> = plan
        .extensions
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    json!({
        "args": replace_home_vec(&plan.args, home),
        "env": replace_home_vec(&plan.env, home),
        "profile": replace_home(&profile, home),
        "extDir": replace_home(&ext_dir, home),
        "userExtensionDirs": replace_home_vec(&user_dirs, home),
        "loadExtensions": replace_home_vec(&load, home),
    })
}

fn aliasmode_bin(home: &std::path::Path) -> PathBuf {
    home.join("aliasmode-chromium-159.0.8154.34-windows-x64")
        .join("chrome.exe")
}

#[test]
fn launch_plan_matches_aliasmode_zero_cdp_golden() {
    let dir = testdata().join("launcher").join("plan");
    for case in CASES {
        let name = format!("{case}.json");
        let doc = whorl_golden::load_json(&dir, &name);
        let req = &doc["request"];

        let home = make_home();
        let home_str = home.path().to_string_lossy().into_owned();

        let w: Window = serde_json::from_value(req["window"].clone())
            .unwrap_or_else(|e| panic!("{case}: window 反序列化失败: {e}"));
        let proxy: Option<Proxy> = if req["proxy"].is_null() {
            None
        } else {
            Some(
                serde_json::from_value(req["proxy"].clone())
                    .unwrap_or_else(|e| panic!("{case}: proxy 反序列化失败: {e}")),
            )
        };
        let extra_args: Vec<String> = req["extraArgs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        let opts = LaunchOpts {
            proxy: proxy.as_ref(),
            port: req["port"].as_i64().unwrap_or(0),
            headless: req["headless"].as_bool().unwrap_or(false),
            display: req["display"].as_str().unwrap_or_default().to_string(),
            extra_args,
            no_extension: req["noExtension"].as_bool().unwrap_or(false),
            ext_dir: None,
            route: route_from_go(&req["route"]),
            font_shield: req["fontShield"].as_str().unwrap_or_default().to_string(),
            bound_extensions: None,
            bin: Some(aliasmode_bin(home.path())),
            debug_cdp: false,
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts)
            .unwrap_or_else(|e| panic!("{case}: plan_launch 失败: {e}"));
        let actual = project(&plan, &home_str);

        if std::env::var_os("WHORL_GOLDEN_UPDATE").is_some() {
            let mut updated = doc.clone();
            updated["plan"] = actual.clone();
            let text = serde_json::to_string_pretty(&updated).expect("serialize fixture");
            std::fs::write(dir.join(&name), text.as_bytes()).expect("write fixture");
        } else {
            let expected_plan = &doc["plan"];
            let tmp = tempfile::tempdir().expect("tempdir");
            let plan_name = format!("{case}.plan.json");
            std::fs::write(
                tmp.path().join(&plan_name),
                serde_json::to_string_pretty(expected_plan).expect("serialize plan"),
            )
            .expect("write expected view");
            whorl_golden::assert_json(tmp.path(), &plan_name, &actual);
        }

        // 生产零 CDP：绝不带调试端口 / 自动化开关。
        assert!(
            !plan
                .args
                .iter()
                .any(|a| a.starts_with("--remote-debugging-port")),
            "{case}: 零 CDP 不应输出调试端口"
        );
        assert!(!plan.args.iter().any(|a| a == "--enable-automation"));
        assert!(!plan.args.iter().any(|a| a == "--no-sandbox"));

        // debug-cdp 显式开启时输出本机调试端口与 loopback origin。
        let dbg_plan = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                debug_cdp: true,
                ..opts
            },
        )
        .expect("debug-cdp plan");
        let port = req["port"].as_i64().unwrap_or(0);
        assert!(
            dbg_plan
                .args
                .iter()
                .any(|a| a == &format!("--remote-debugging-port={port}")),
            "{case}: debug-cdp 应输出调试端口: {:?}",
            dbg_plan.args
        );
        assert!(
            dbg_plan
                .args
                .iter()
                .any(|a| a == &format!("--remote-allow-origins=http://127.0.0.1:{port}")),
            "{case}: debug-cdp origin 必须限定 loopback"
        );
    }
}

#[test]
fn golden_fixture_files_have_request_and_plan() {
    let dir = testdata().join("launcher").join("plan");
    for case in CASES {
        let doc = whorl_golden::load_json(&dir, &format!("{case}.json"));
        assert!(
            doc["request"]["window"]["id"].is_string(),
            "{case}: 缺 request.window"
        );
        assert!(doc["plan"]["args"].is_array(), "{case}: 缺 plan.args");
    }
}
