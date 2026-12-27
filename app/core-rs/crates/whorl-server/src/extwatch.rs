//! 将浏览器扩展事件同步到当前窗口的绑定和共享扩展库。

use std::collections::HashMap;
use std::path::Path;

use whorl_launcher::open::ExtensionEvent;
use whorl_model::{Extension, Window};

use crate::app::SharedApp;
use crate::webstore_browser::{IGNORED_BUILTIN_IDS, find_manifest_dir, install_into_store};

#[derive(Default)]
pub(crate) struct ExtensionChanges {
    pub deleted: HashMap<String, i64>,
    removed: HashMap<String, HashMap<String, i64>>,
}

pub(crate) fn is_valid_crx_id(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| ('a'..='p').contains(&c))
}

/// 处理一次窗口内扩展事件（在阻塞线程上执行）。
pub fn handle_window_extension(
    app: &SharedApp,
    window_id: &str,
    crx_id: &str,
    ext_type: &str,
    event: ExtensionEvent,
) -> Result<(), String> {
    if ext_type != "extension" || !is_valid_crx_id(crx_id) || IGNORED_BUILTIN_IDS.contains(&crx_id)
    {
        return Ok(());
    }
    let Some(s) = app.runtime().session(window_id) else {
        return Ok(());
    };
    let mut changes = app
        .extension_changes
        .lock()
        .unwrap_or_else(|err| err.into_inner());

    let at = match event {
        ExtensionEvent::Installed { at } => at,
        ExtensionEvent::Removed { at } => {
            changes
                .removed
                .entry(window_id.to_owned())
                .or_default()
                .insert(
                    crx_id.to_owned(),
                    at.unwrap_or_else(whorl_model::now_millis),
                );
            return remove_window_binding(app, window_id, crx_id);
        }
    };

    if !changes.accepts_install(window_id, crx_id, at)
        || !whorl_launcher::runtime::pid_alive(i64::from(s.pid))
    {
        return Ok(());
    }

    let ext_dir = Path::new(&s.user_data_dir)
        .join("Default")
        .join("Extensions")
        .join(crx_id);
    // 只导入浏览器安装到 profile 的扩展；命令行挂载的共享库扩展不走这条路径。
    let Some(manifest_dir) = find_manifest_dir(&ext_dir) else {
        return Ok(());
    };
    tracing::debug!(window_id, crx_id, "received installed browser extension");
    let extensions = app.store.list_extensions();
    let installed;
    let ext = match extensions.iter().find(|e| matches_crx(e, crx_id)) {
        Some(e) => e,
        None => {
            installed = install_into_store(app, crx_id, &manifest_dir).inspect_err(|error| {
                tracing::warn!(window_id, crx_id, %error, "窗口扩展自动入库失败");
            })?;
            &installed
        }
    };
    let needs_binding = |w: &Window| !w.plugin_all && !w.plugin_id.contains(&ext.id);
    if app
        .store
        .get_window(window_id)
        .as_ref()
        .is_some_and(needs_binding)
    {
        app.store
            .patch_window(window_id, |w| {
                if needs_binding(w) {
                    w.plugin_id.retain(|id| !matches_binding(id, ext));
                    w.plugin_id.push(ext.id.clone());
                }
            })
            .map_err(|e| e.to_string())?;
    }
    if let Some(removed) = changes.removed.get_mut(window_id) {
        removed.remove(crx_id);
    }
    Ok(())
}

impl ExtensionChanges {
    fn accepts_install(&self, window_id: &str, crx_id: &str, at: Option<i64>) -> bool {
        self.deleted
            .get(crx_id)
            .into_iter()
            .chain(self.removed.get(window_id).and_then(|ids| ids.get(crx_id)))
            .all(|removed_at| at.is_some_and(|at| at > *removed_at))
    }
}

fn matches_crx(ext: &Extension, crx_id: &str) -> bool {
    ext.id.eq_ignore_ascii_case(crx_id) || ext.crx_id.eq_ignore_ascii_case(crx_id)
}

pub(crate) fn matches_binding(binding: &str, ext: &Extension) -> bool {
    binding == ext.id || (!ext.path.is_empty() && binding == ext.path)
}

fn remove_window_binding(app: &SharedApp, window_id: &str, crx_id: &str) -> Result<(), String> {
    let extensions = app.store.list_extensions();
    let Some(ext) = extensions.iter().find(|e| matches_crx(e, crx_id)) else {
        return Ok(());
    };
    app.store
        .patch_window(window_id, |window| {
            if window.plugin_all {
                window.plugin_all = false;
                window.plugin_id = extensions
                    .iter()
                    .filter(|other| other.enabled && other.id != ext.id)
                    .map(|other| other.id.clone())
                    .collect();
            } else {
                window.plugin_id.retain(|id| !matches_binding(id, ext));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_crx_id_format() {
        assert!(is_valid_crx_id("aapbdbdomjkkjkaonfhkkikfgjllcleb"));
        assert!(!is_valid_crx_id("win_123"));
        assert!(!is_valid_crx_id("aapbdbdomjkkjkaonfhkkikfgjllcle"));
    }

    #[test]
    fn local_removal_changes_only_the_origin_window_and_preserves_the_library() {
        let home = tempfile::tempdir().unwrap();
        let store = whorl_store::Store::open(home.path()).unwrap();
        let app = std::sync::Arc::new(crate::app::App::new(crate::app::Config::new(store, "")));
        let crx_id = "abcdefghijklmnopabcdefghijklmnop";
        for (id, enabled) in [("removed", true), ("keep", true), ("disabled", false)] {
            app.store
                .put_extension(Extension {
                    id: id.into(),
                    crx_id: if id == "removed" {
                        crx_id.into()
                    } else {
                        String::new()
                    },
                    path: format!("/extensions/{id}"),
                    enabled,
                    ..Extension::default()
                })
                .unwrap();
        }
        for id in ["origin", "other"] {
            app.store
                .put_window(Window {
                    id: id.into(),
                    plugin_all: true,
                    ..Window::default()
                })
                .unwrap();
        }
        remove_window_binding(&app, "origin", crx_id).unwrap();
        let w = app.store.get_window("origin").unwrap();
        assert!(!w.plugin_all);
        assert_eq!(w.plugin_id, ["keep"]);
        assert!(app.store.get_window("other").unwrap().plugin_all);
        assert!(app.store.get_extension("removed").is_some());
    }

    #[test]
    fn removal_suppresses_old_reports_and_allows_fresh_installs() {
        let mut changes = ExtensionChanges::default();
        changes
            .removed
            .entry("origin".into())
            .or_default()
            .insert("item".into(), 20);
        assert!(!changes.accepts_install("origin", "item", None));
        assert!(!changes.accepts_install("origin", "item", Some(19)));
        assert!(changes.accepts_install("origin", "item", Some(21)));
        assert!(changes.accepts_install("other", "item", None));
        changes.deleted.insert("item".into(), 25);
        assert!(!changes.accepts_install("other", "item", Some(24)));
        assert!(changes.accepts_install("other", "item", Some(26)));
    }
}
