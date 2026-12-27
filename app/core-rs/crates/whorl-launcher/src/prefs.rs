//! 启动前把语言与定位权限偏好写进 profile（Go `prefs.go` + `locationAssable`）。
//!
//! Chromium 会把 `--accept-lang` 持久化进 `Default/Preferences` 的 `intl.accept_languages`，
//! 之后每次启动以 Preferences 为准。定位权限写入
//! `profile.content_settings.exceptions.geolocation` 的 `*` 通配规则（1=allow, 2=block, 3=ask）。
//! 其余偏好原样保留；JSON 解析失败（半截文件）时直接放弃，绝不写坏用户配置。

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};
use whorl_model::{Window, location};

use crate::{deps::kernel, paths};

/// Chromium `ContentSettingsType::GEOLOCATION` 数值映射。
fn geolocation_setting_value(mode: &str) -> i64 {
    match mode {
        location::ALLOW => 1,
        location::DENY => 2,
        _ => 3,
    }
}

/// 与 kernel 侧保持同一套规则（不带 q 权重）：返回 `(lang, accept)`。
#[must_use]
pub fn accept_lang_of(w: &Window) -> (String, String) {
    let lang = if w.language_view.is_empty() {
        "en-US".to_string()
    } else {
        w.language_view.clone()
    };
    let accept = kernel::locale_to_accept_language(&lang);
    (lang, accept)
}

/// 在启动前把语言偏好写进 profile（Go `syncProfilePrefs`）。
///
/// 静默 best-effort：任何一步失败都直接返回，不把用户的 profile 写坏。
pub fn sync_profile_prefs(profile_dir: &str, w: &Window) {
    let (lang, accept) = accept_lang_of(w);
    let geo_mode = if w.location_assable.is_empty() {
        location::ASK
    } else {
        w.location_assable.as_str()
    };
    let geo_value = geolocation_setting_value(geo_mode);
    let path = paths::join(&[profile_dir, "Default", "Preferences"]);
    let mut prefs = match std::fs::read(&path) {
        Ok(raw) => match serde_json::from_slice::<Value>(&raw) {
            Ok(v) => v,
            Err(_) => return, // 半截文件，不去动它
        },
        Err(_) => {
            if geo_mode == location::ASK {
                return; // 首次启动且为默认询问模式：保留 Chromium 原生新建流程
            }
            json!({})
        }
    };
    let Some(root) = prefs.as_object_mut() else {
        return;
    };
    if !accept.is_empty() {
        if !root.get("intl").is_some_and(Value::is_object) {
            root.insert("intl".to_string(), Value::Object(serde_json::Map::new()));
        }
        if let Some(intl) = root.get_mut("intl").and_then(Value::as_object_mut) {
            intl.insert("accept_languages".to_string(), Value::String(accept));
            if intl.contains_key("selected_languages") {
                intl.insert("selected_languages".to_string(), Value::String(lang));
            }
        }
    }

    // 询问模式下由 Chromium 保留用户已作出的站点选择。
    // 显式全局允许或禁止时，旧站点例外不能盖过用户选定的窗口规则。
    if !root.get("profile").is_some_and(Value::is_object) {
        root.insert("profile".to_string(), Value::Object(serde_json::Map::new()));
    }
    if let Some(profile) = root.get_mut("profile").and_then(Value::as_object_mut) {
        if geo_mode != location::ASK
            && !profile
                .get("content_settings")
                .is_some_and(Value::is_object)
        {
            profile.insert("content_settings".to_string(), json!({}));
        }
        if geo_mode != location::ASK
            && let Some(cs) = profile
                .get_mut("content_settings")
                .and_then(Value::as_object_mut)
        {
            if !cs.get("exceptions").is_some_and(Value::is_object) {
                cs.insert("exceptions".to_string(), json!({}));
            }
            if let Some(ex) = cs.get_mut("exceptions").and_then(Value::as_object_mut) {
                ex.insert("geolocation".to_string(), json!({}));
            }
        }
        if !profile
            .get("default_content_setting_values")
            .is_some_and(Value::is_object)
        {
            profile.insert("default_content_setting_values".to_string(), json!({}));
        }
        if let Some(defaults) = profile
            .get_mut("default_content_setting_values")
            .and_then(Value::as_object_mut)
        {
            defaults.insert("geolocation".to_string(), json!(geo_value));
        }
    }

    let Ok(out) = serde_json::to_vec(&prefs) else {
        return;
    };
    let mut tmp = PathBuf::from(&path);
    let mut tmp_name = tmp.into_os_string();
    tmp_name.push(".whorl.tmp");
    tmp = PathBuf::from(tmp_name);

    let mut opts = std::fs::OpenOptions::new();
    if let Some(parent) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let Ok(mut f) = opts.open(&tmp) else {
        return;
    };
    if f.write_all(&out).is_err() {
        return;
    }
    drop(f);
    let _ = std::fs::rename(&tmp, &path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use whorl_model::defaults::default_window_fingerprint;

    fn window_with_lang(lang: &str) -> Window {
        let mut w = default_window_fingerprint("windows");
        w.name = "t".to_string();
        w.language_view = lang.to_string();
        w
    }

    /// Go TestSyncProfilePrefs：accept_languages 同步、其它偏好保留、无 q 权重；
    /// 首次启动不造文件；坏 JSON 原样不动。
    #[test]
    fn syncs_accept_languages_and_keeps_other_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let def = dir.path().join("Default");
        std::fs::create_dir_all(&def).unwrap();
        let prefs_path = def.join("Preferences");
        let old = r#"{"intl":{"accept_languages":"de-DE,de","selected_languages":"de-DE"},"other":{"keep":1}}"#;
        std::fs::write(&prefs_path, old).unwrap();

        let w = window_with_lang("ja-JP");
        sync_profile_prefs(dir.path().to_str().unwrap(), &w);

        let s = std::fs::read_to_string(&prefs_path).unwrap();
        assert!(
            s.contains(r#""accept_languages":"ja-JP,ja""#),
            "accept_languages 未同步: {s}"
        );
        assert!(
            s.contains(r#""selected_languages":"ja-JP""#),
            "selected_languages 未同步: {s}"
        );
        assert!(s.contains(r#""keep":1"#), "同步时把其它偏好弄丢了: {s}");
        assert!(
            !s.contains(r#""accept_languages":"de-DE,de""#),
            "旧值残留: {s}"
        );
        assert!(!s.contains(";q="), "不该带 q 权重: {s}");
        let parsed: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(parsed["other"]["keep"], 1);
        // 临时文件已被 rename 走
        assert!(!def.join("Preferences.whorl.tmp").exists());
    }

    #[test]
    fn missing_prefs_is_not_created() {
        let empty = tempfile::tempdir().unwrap();
        sync_profile_prefs(empty.path().to_str().unwrap(), &window_with_lang("ja-JP"));
        assert!(
            !empty.path().join("Default").join("Preferences").exists(),
            "首次启动不该创建 Preferences（应由 Chromium 自己建）"
        );
    }

    #[test]
    fn bad_json_is_left_untouched() {
        let bad = tempfile::tempdir().unwrap();
        let def = bad.path().join("Default");
        std::fs::create_dir_all(&def).unwrap();
        let p = def.join("Preferences");
        std::fs::write(&p, "{not json").unwrap();
        sync_profile_prefs(bad.path().to_str().unwrap(), &window_with_lang("ja-JP"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{not json");
    }

    #[test]
    fn creates_intl_object_when_absent_and_defaults_lang() {
        let dir = tempfile::tempdir().unwrap();
        let def = dir.path().join("Default");
        std::fs::create_dir_all(&def).unwrap();
        let p = def.join("Preferences");
        std::fs::write(&p, r#"{"browser":{"has_seen_welcome_page":true}}"#).unwrap();
        let mut w = window_with_lang("");
        w.language_view.clear();
        sync_profile_prefs(dir.path().to_str().unwrap(), &w);
        let v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(v["intl"]["accept_languages"], "en-US,en");
        assert_eq!(v["browser"]["has_seen_welcome_page"], true);
        assert!(
            v["intl"].get("selected_languages").is_none(),
            "本来不存在的键不该凭空造"
        );
    }

    #[test]
    fn geolocation_permission_modes_write_default_and_preserve_other_settings() {
        for (mode, want) in [("allow", 1), ("deny", 2), ("ask", 3)] {
            let dir = tempfile::tempdir().unwrap();
            let def = dir.path().join("Default");
            std::fs::create_dir_all(&def).unwrap();
            let path = def.join("Preferences");
            std::fs::write(
                &path,
                r#"{"profile":{"default_content_setting_values":{"notifications":2},"content_settings":{"exceptions":{"geolocation":{"https://old.example,*":{"setting":1}}}}}}"#,
            )
            .unwrap();
            let mut w = window_with_lang("en-US");
            w.location_assable = mode.to_string();
            sync_profile_prefs(dir.path().to_str().unwrap(), &w);
            let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                v["profile"]["default_content_setting_values"]["geolocation"],
                want
            );
            assert_eq!(
                v["profile"]["default_content_setting_values"]["notifications"],
                2
            );
            assert_eq!(
                v["profile"]["content_settings"]["exceptions"]["geolocation"],
                if mode == "ask" {
                    json!({"https://old.example,*":{"setting":1}})
                } else {
                    json!({})
                }
            );
        }

        // 首次启动（Preferences 不存在）且显式设为 allow/deny：直接创建 Preferences 写入规则。
        let dir = tempfile::tempdir().unwrap();
        let mut w = window_with_lang("en-US");
        w.location_assable = "allow".into();
        sync_profile_prefs(dir.path().to_str().unwrap(), &w);
        let v: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("Default/Preferences")).unwrap())
                .unwrap();
        assert_eq!(
            v["profile"]["default_content_setting_values"]["geolocation"],
            1
        );

        // 首次启动且默认 ask：不创建 Preferences。
        let dir2 = tempfile::tempdir().unwrap();
        w.location_assable = "ask".into();
        sync_profile_prefs(dir2.path().to_str().unwrap(), &w);
        assert!(!dir2.path().join("Default/Preferences").exists());
    }

    #[test]
    fn accept_lang_rules() {
        assert_eq!(
            accept_lang_of(&window_with_lang("ja-JP")),
            ("ja-JP".to_string(), "ja-JP,ja".to_string())
        );
        assert_eq!(
            accept_lang_of(&window_with_lang("de")),
            ("de".to_string(), "de".to_string())
        );
        assert_eq!(
            accept_lang_of(&window_with_lang("")),
            ("en-US".to_string(), "en-US,en".to_string())
        );
    }
}
