#![cfg(windows)]
//! golden 互通：Go `export_golden_plan_test.go` 导出的
//! `launcher/plan/<case>.json`（3 个 Window × headless/headful = 6 份）。
//!
//! 每份夹具 = 输入（window / proxy / 开关）+ Go `PlanLaunch` 的输出投影。
//! Rust 侧用同一组输入在自己的临时 home 上跑 `plan_launch`，把 home 前缀替换成 `<HOME>` 后
//! 用 `whorl_golden::assert_json` 按解析后的值比对 args / env / profile / extDir /
//! userExtensionDirs / loadExtensions / scriptNonEmpty。
//!
//! 不复现的只有 `script` 内容（每次随机的 markerKey / sourceTag / 会话盐），只比形状（非空）。

use std::path::{Path, PathBuf};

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

/// 造与 Go 导出同构的 home：插件库两份合法插件、extensions-startup 窗口 profile 下完整的注入扩展。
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

/// Go `kernel.Route` 没有 json tag（PascalCase 键），Rust 侧显式按 Go 的键读。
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

fn mode_of(s: &str) -> whorl_kernel::Mode {
    match s {
        "compat" => whorl_kernel::Mode::Compat,
        _ => whorl_kernel::Mode::Core,
    }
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
        "scriptNonEmpty": !plan.script.is_empty(),
    })
}

#[test]
fn launch_plan_matches_go_golden() {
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
            mode: mode_of(req["mode"].as_str().unwrap_or("core")),
            extra_args,
            script: String::new(),
            no_extension: req["noExtension"].as_bool().unwrap_or(false),
            ext_dir: None,
            route: route_from_go(&req["route"]),
            font_shield: req["fontShield"].as_str().unwrap_or_default().to_string(),
            bound_extensions: None,
            bin: Some(
                home.path()
                    .join("vendor")
                    .join("ungoogled-chromium-159.0.8154.34-1-x86_64_linux")
                    .join("chrome"),
            ),
            // golden 是旧基线（含 --enable-automation / --no-sandbox / CDP 端口）快照。
            legacy_baseline: true,
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts)
            .unwrap_or_else(|e| panic!("{case}: plan_launch 失败: {e}"));
        let actual = project(&plan, &home_str);

        // 先做形状断言，出错信息更直观；最终以 Go 导出的值为准。
        assert_eq!(
            actual["scriptNonEmpty"], doc["plan"]["scriptNonEmpty"],
            "{case}: script 形状"
        );
        assert!(!plan.script.is_empty(), "{case}: 注入脚本不该为空");

        // 夹具刷新模式：把本次 plan_launch 的实际投影写回原夹具的 `plan` 段
        // （`request` 段是输入，保持原样）。只改受 kernel 参数表变更影响的
        // 期望 argv/env，不改请求输入；正常模式绝不写文件。
        if std::env::var_os("WHORL_GOLDEN_UPDATE").is_some() {
            let mut updated = doc.clone();
            updated["plan"] = actual.clone();
            let text = serde_json::to_string_pretty(&updated).expect("serialize fixture");
            std::fs::write(dir.join(&name), text.as_bytes()).expect("write fixture");
            continue;
        }

        // 夹具里另有 request 段（Rust 不重写它）：取夹具的 plan 段到临时目录，
        // 交给 whorl_golden::assert_json 做正式比对（键序无关、按解析后的值比）。
        let expected_plan = &doc["plan"];
        let tmp = tempfile::tempdir().expect("tempdir");
        let plan_name = format!("{case}.plan.json");
        std::fs::write(
            tmp.path().join(&plan_name),
            serde_json::to_string_pretty(expected_plan).expect("serialize Go plan"),
        )
        .expect("write expected view");
        whorl_golden::assert_json(tmp.path(), &plan_name, &actual);
    }
}

#[test]
fn golden_fixture_files_are_go_exported() {
    // 每份夹具必须带 request 段（Go 导出），且三窗口 × 两档齐全。
    let dir = testdata().join("launcher").join("plan");
    for case in CASES {
        let doc = whorl_golden::load_json(&dir, &format!("{case}.json"));
        assert!(
            doc["request"]["window"]["id"].is_string(),
            "{case}: 缺 request.window"
        );
        assert!(doc["plan"]["args"].is_array(), "{case}: 缺 plan.args");
        assert!(Path::new(&dir.join(format!("{case}.json"))).exists());
    }
}
