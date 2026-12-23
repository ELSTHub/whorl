//! 启动前把语言偏好写进 profile（Go `prefs.go`）。
//!
//! Chromium 会把 `--accept-lang` 持久化进 `Default/Preferences` 的 `intl.accept_languages`，
//! 之后每次启动以 Preferences 为准。所以启动前只改这一个键，其余偏好原样保留；
//! 文件不存在（首次启动）或 JSON 解析失败（半截文件）就直接放弃。

use std::io::Write;
use std::path::PathBuf;

use serde_json::Value;
use whorl_model::Window;

use crate::{deps::kernel, paths};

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
    if accept.is_empty() {
        return;
    }
    let path = paths::join(&[profile_dir, "Default", "Preferences"]);
    let Ok(raw) = std::fs::read(&path) else {
        return; // 首次启动：没有 Preferences，flag 会生效
    };
    let Ok(mut prefs) = serde_json::from_slice::<Value>(&raw) else {
        return; // 半截文件，不去动它
    };
    let Some(root) = prefs.as_object_mut() else {
        return;
    };
    if !root.get("intl").is_some_and(Value::is_object) {
        root.insert("intl".to_string(), Value::Object(serde_json::Map::new()));
    }
    let Some(intl) = root.get_mut("intl").and_then(Value::as_object_mut) else {
        return;
    };
    intl.insert("accept_languages".to_string(), Value::String(accept));
    // selected_languages 是 UI 里"语言列表"的来源；只在原本就存在时同步，
    // 不存在不凭空造（与 Go 的 `if _, exists := ...; exists` 一致）。
    if intl.contains_key("selected_languages") {
        intl.insert("selected_languages".to_string(), Value::String(lang));
    }
    let Ok(out) = serde_json::to_vec(&prefs) else {
        return;
    };
    let mut tmp = PathBuf::from(&path);
    let mut tmp_name = tmp.into_os_string();
    tmp_name.push(".whorl.tmp");
    tmp = PathBuf::from(tmp_name);

    let mut opts = std::fs::OpenOptions::new();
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
