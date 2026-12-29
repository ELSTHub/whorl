//! `Store` 窗口模板 CRUD、加密落盘持久化与旧版 `main-store.json` 缺字段兼容测试。

use tempfile::TempDir;
use whorl_model::defaults::default_window_fingerprint;
use whorl_model::{WindowTemplate, webrtc};
use whorl_store::{Data, Store};

fn sample_tpl(name: &str) -> WindowTemplate {
    let mut w = default_window_fingerprint("windows");
    w.screen_preset = Some("2560x1440".to_string());
    w.device_cpu = 16;
    w.device_memory = 8;
    w.web_rtc = webrtc::DISABLED.to_string();
    w.timezone = "Asia/Tokyo".to_string();
    WindowTemplate::from_window(name, "测试模板", &w)
}

#[test]
fn legacy_json_without_templates_deserializes_to_empty_vec() {
    let missing: Data = serde_json::from_str(r#"{"windows":[],"groups":[],"proxies":[],"seq":3}"#)
        .expect("legacy json without templates");
    assert!(missing.templates.is_empty());

    let null_tpl: Data = serde_json::from_str(r#"{"templates":null}"#).expect("null templates");
    assert!(null_tpl.templates.is_empty());

    let empty_default = serde_json::to_value(Data::default()).expect("serialize default Data");
    assert!(
        empty_default.get("templates").is_none(),
        "空 templates 省略序列化以保持旧 golden 形状: {empty_default}"
    );

    let non_empty = Data {
        templates: vec![sample_tpl("兼容模板")],
        ..Data::default()
    };
    let text = serde_json::to_string(&non_empty).expect("serialize");
    let back: Data = serde_json::from_str(&text).expect("deserialize");
    assert_eq!(back.templates, non_empty.templates);
}

#[test]
fn template_crud_persists_encrypted_and_assigns_tpl_id() {
    let dir = TempDir::new().expect("tempdir");
    {
        let store = Store::open(dir.path()).expect("open store");
        assert!(store.list_templates().is_empty());

        let created = store.add_template(sample_tpl("  店铺模板  ")).expect("add");
        assert!(created.id.starts_with("tpl_"), "id={}", created.id);
        assert_eq!(created.id.len(), 10, "tpl_ + 6 hex");
        assert_eq!(created.name, "店铺模板", "名称落库前 trim");
        assert!(created.created_at > 0 && created.updated_at > 0);
        assert!(!created.id.contains("win_"));

        let fetched = store.get_template(&created.id).expect("get");
        assert_eq!(fetched, created);
        assert_eq!(store.list_templates().len(), 1);

        // 拒绝非法更新，原记录保持不变。
        let mut bad = created.clone();
        bad.os_type = "solaris".to_string();
        assert!(store.put_template(bad).is_err());
        assert_eq!(store.get_template(&created.id).unwrap(), created);

        let mut updated = created.clone();
        updated.description = "更新后的说明".to_string();
        updated.device_memory = 4;
        store.put_template(updated.clone()).expect("put");
        let got = store.get_template(&created.id).expect("get updated");
        assert_eq!(got.description, "更新后的说明");
        assert_eq!(got.device_memory, 4);
        assert_eq!(got.created_at, created.created_at, "put 保留原 created_at");
        assert!(got.updated_at >= created.updated_at);

        assert!(!store.delete_template("tpl_missing").unwrap());
    }

    // 重开存储，确认加密落盘往返一致。
    let reopened = Store::open(dir.path()).expect("reopen store");
    let list = reopened.list_templates();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].description, "更新后的说明");
    assert_eq!(list[0].device_memory, 4);

    assert!(reopened.delete_template(&list[0].id).expect("delete"));
    assert!(reopened.get_template(&list[0].id).is_none());
    assert!(reopened.list_templates().is_empty());
    assert!(!reopened.delete_template(&list[0].id).expect("delete again"));

    let raw_text = std::fs::read_to_string(dir.path().join("main-store.json")).unwrap_or_default();
    assert!(!raw_text.contains("店铺模板"), "密文文件中不应泄露模板明文");
}
