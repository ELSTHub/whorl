//! 增强型零 CDP 控制面扩展（`write_native_control_extension`）契约测试。

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;
use whorl_inject::{
    DIR_INJECT_EXT, NATIVE_INJECT_JS, inject_ext_ready, rand_hex6, remove_inject_extension,
    write_native_control_extension, write_native_handshake_extension,
};

fn worker_name(manifest: &Value) -> &str {
    manifest["background"]["service_worker"].as_str().unwrap()
}

fn temp_profile(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "whorl-ctrl-ext-{tag}-{}-{}",
        std::process::id(),
        rand_hex6()
    ));
    std::fs::create_dir_all(&dir).expect("create temp profile dir");
    dir
}

#[test]
fn control_extension_writes_all_files_and_manifest_permissions() {
    let root = temp_profile("full");
    let profile = root.to_str().expect("utf8 path");
    let ctrl_url = "http://127.0.0.1:43210";
    let token = "tok-control-0123456789abcdef";

    let ext_dir =
        write_native_control_extension(profile, ctrl_url, token).expect("write control extension");
    assert_eq!(ext_dir, root.join(DIR_INJECT_EXT));
    assert!(inject_ext_ready(ext_dir.to_str().expect("utf8 ext dir")));

    for name in ["manifest.json", "inject.js", "bridge.js", "dom_ops.js"] {
        let p = ext_dir.join(name);
        assert!(p.is_file(), "missing expected file: {}", p.display());
    }

    let manifest_raw = std::fs::read_to_string(ext_dir.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest_raw).expect("valid manifest json");
    assert_eq!(manifest["manifest_version"], 3);
    assert!(worker_name(&manifest).starts_with("whorl-sw-"));

    let perms: BTreeSet<&str> = manifest["permissions"]
        .as_array()
        .expect("permissions array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for expected in [
        "scripting",
        "tabs",
        "webNavigation",
        "cookies",
        "downloads",
        "alarms",
        "management",
    ] {
        assert!(
            perms.contains(expected),
            "manifest missing permission {expected}: {perms:?}"
        );
    }

    let host_perms: BTreeSet<&str> = manifest["host_permissions"]
        .as_array()
        .expect("host_permissions array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(host_perms.contains("<all_urls>"));
    assert!(host_perms.contains("http://127.0.0.1/*"));

    let bridge = std::fs::read_to_string(ext_dir.join("bridge.js")).unwrap();
    assert!(bridge.contains("\"http://127.0.0.1:43210\""));
    assert!(bridge.contains("\"tok-control-0123456789abcdef\""));
    assert!(!bridge.contains("@@NXCTRL@@") && !bridge.contains("@@NXTOKEN@@"));

    let sw = std::fs::read_to_string(ext_dir.join(worker_name(&manifest))).unwrap();
    assert!(sw.contains("\"http://127.0.0.1:43210\""));
    assert!(sw.contains("\"tok-control-0123456789abcdef\""));
    assert!(!sw.contains("@@NXCTRL@@") && !sw.contains("@@NXTOKEN@@"));
    assert!(sw.contains("/v1/injection/ready"));
    assert!(sw.contains("whorl-verify"));
    assert!(sw.contains("whorl-report"));
    assert!(sw.contains("/v1/control/ws?token="));
    assert!(sw.contains("whorl-keepalive"));
    for cmd in [
        "navigate",
        "snapshot",
        "clickRef",
        "typeRef",
        "pressKey",
        "locateRef",
        "hoverRef",
        "scroll",
        "waitFor",
        "screenshot",
        "tabsList",
        "tabNew",
        "tabActivate",
        "tabClose",
        "cookiesGet",
        "cookiesSet",
        "cookiesDelete",
        "downloadsList",
        "browserClose",
    ] {
        assert!(
            sw.contains(&format!("case '{cmd}':")),
            "sw.js missing {cmd}"
        );
    }
    assert!(sw.contains("updateControlEndpoint"));
    assert!(sw.contains("chrome.tabs.get(initialTab.id)"));
    for needle in [
        "hostOnly",
        "session",
        "storeId",
        "partitionKey",
        "topLevelSite",
        "hasCrossSiteAncestor",
        "__Host-",
        "__Secure-",
        "isHostPrefix",
        "isSecurePrefix",
        "isIpOrLocalhost",
        "chrome.cookies.getAll(filter)",
    ] {
        assert!(
            sw.contains(needle),
            "sw.js missing cookie handling {needle}"
        );
    }

    assert!(sw.contains("let handshakeDone = false;"));
    assert!(sw.contains("handshakeDone === true"));
    assert!(sw.contains("alreadyReady: true"));
    assert!(sw.contains("body.mainApplied === true && res && res.ok"));

    let dom_ops = std::fs::read_to_string(ext_dir.join("dom_ops.js")).unwrap();
    assert!(dom_ops.contains("__whorlDomOps"));
    assert!(!dom_ops.contains("data-whorl-ref"));
    assert!(dom_ops.contains("refStore"));
    assert!(dom_ops.contains("WeakRef"));
    assert!(!dom_ops.contains("behavior: 'instant'"));
    for op in [
        "locateRef",
        "hoverRef",
        "scrollPage",
        "clickRef",
        "typeRef",
        "pressKey",
    ] {
        assert!(dom_ops.contains(op), "dom_ops.js missing {op}");
    }
    assert!(dom_ops.contains("t === 'password'"));
    assert!(dom_ops.contains("********"));
    for cond in ["load", "selector", "text", "urlContains", "ref"] {
        assert!(
            dom_ops.contains(&format!("case '{cond}':")),
            "dom_ops.js missing wait condition {cond}"
        );
    }

    remove_inject_extension(profile).unwrap();
    assert!(!ext_dir.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn control_extension_contains_no_fingerprint_monkey_patches() {
    let root = temp_profile("nopatch");
    let ext_dir = write_native_control_extension(
        root.to_str().unwrap(),
        "http://127.0.0.1:50001",
        "tok-nopatch",
    )
    .unwrap();

    let inject = std::fs::read_to_string(ext_dir.join("inject.js")).unwrap();
    assert_eq!(inject, NATIVE_INJECT_JS);

    let forbidden = [
        "Object.defineProperty",
        "patchCanvas",
        "patchWebGL",
        "patchAudio",
        "patchClientRects",
        "patchScreen",
        "patchMediaDevices",
        "patchSpeech",
        "patchFonts",
        "patchGeo",
        "patchNavigator",
        "patchTimezone",
    ];
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ext_dir.join("manifest.json")).unwrap()).unwrap();
    for file in [
        "inject.js",
        "bridge.js",
        worker_name(&manifest),
        "dom_ops.js",
    ] {
        let content = std::fs::read_to_string(ext_dir.join(file)).unwrap();
        for kw in forbidden {
            assert!(
                !content.contains(kw),
                "{file} must not contain fingerprint monkey-patch keyword {kw}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn control_extension_rejects_invalid_url_and_empty_inputs() {
    let root = temp_profile("invalid");
    let profile = root.to_str().unwrap();

    assert!(write_native_control_extension("", "http://127.0.0.1:8080", "tok").is_err());
    assert!(write_native_control_extension("   ", "http://127.0.0.1:8080", "tok").is_err());
    assert!(write_native_control_extension(profile, "http://127.0.0.1:8080", "").is_err());
    assert!(write_native_control_extension(profile, "http://127.0.0.1:8080", "  \t ").is_err());

    for bad_url in [
        "",
        "https://127.0.0.1:8080",
        "ws://127.0.0.1:8080",
        "http://localhost:8080",
        "http://0.0.0.0:8080",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:080",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:8080/",
        "http://127.0.0.1:8080/v1/control/ws",
        "http://127.0.0.1:8080?token=abc",
        "http://127.0.0.1:8080 ",
    ] {
        assert!(
            write_native_control_extension(profile, bad_url, "valid-token").is_err(),
            "should reject invalid ctrl_url: {bad_url:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn control_extension_escapes_special_token_characters() {
    let root = temp_profile("escape");
    let tricky_token = "tok\"\\';\nalert(1)";
    let ext_dir = write_native_control_extension(
        root.to_str().unwrap(),
        "http://127.0.0.1:51234",
        tricky_token,
    )
    .unwrap();

    let expected_json = serde_json::to_string(tricky_token).unwrap();
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ext_dir.join("manifest.json")).unwrap()).unwrap();
    let sw = std::fs::read_to_string(ext_dir.join(worker_name(&manifest))).unwrap();
    let bridge = std::fs::read_to_string(ext_dir.join("bridge.js")).unwrap();
    assert!(sw.contains(&expected_json));
    assert!(bridge.contains(&expected_json));
    assert!(!sw.contains("@@NXTOKEN@@") && !bridge.contains("@@NXTOKEN@@"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn handshake_extension_remains_isolated_with_scripting_only() {
    let root_ctrl = temp_profile("iso-ctrl");
    let root_hs = temp_profile("iso-hs");

    let ctrl_dir = write_native_control_extension(
        root_ctrl.to_str().unwrap(),
        "http://127.0.0.1:52001",
        "tok-ctrl",
    )
    .unwrap();
    let hs_dir_s = write_native_handshake_extension(
        root_hs.to_str().unwrap(),
        "http://127.0.0.1:52002",
        "tok-hs",
    )
    .unwrap();
    let hs_dir = PathBuf::from(&hs_dir_s);

    let hs_mf: Value =
        serde_json::from_str(&std::fs::read_to_string(hs_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(
        hs_mf["permissions"],
        serde_json::json!(["scripting", "management", "alarms"])
    );
    assert!(!hs_dir.join("dom_ops.js").exists());

    let ctrl_mf: Value =
        serde_json::from_str(&std::fs::read_to_string(ctrl_dir.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(ctrl_mf["permissions"].as_array().unwrap().len(), 7);
    assert!(ctrl_dir.join("dom_ops.js").exists());

    let _ = std::fs::remove_dir_all(&root_ctrl);
    let _ = std::fs::remove_dir_all(&root_hs);
}
