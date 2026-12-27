//! 窗口间共用扩展数据：把扩展在 `Default/` 下的本地存储目录与共享池双向同步。
//!
//! 为什么不在运行时共享同一个 LevelDB 目录：Chromium 的 LevelDB 对目录加排他锁，
//! 两个窗口同时指向同一目录会导致后启动的窗口打开数据库失败。因此改为：
//! - 窗口启动前（进程 spawn 前）：把共享池里这些扩展的数据拷进该窗口 profile；
//! - 窗口退出后（进程已确认退出）：把该窗口 profile 里这些扩展的数据合并回共享池，
//!   按子路径最后写入时间（mtime）更新，保证多窗口写过的键都能留下来。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use whorl_model::Extension;

use crate::app::SharedApp;

/// 每个扩展（按 crx id 或本地目录 id）在 profile 里对应的相对路径模板，`{id}` 为扩展 id。
const REL_TEMPLATES: &[&str] = &[
    "Default/Local Extension Settings/{id}",
    "Default/Sync Extension Settings/{id}",
    "Default/Managed Extension Settings/{id}",
];

/// 非按 id 分目录、但存扩展状态的共享文件（IndexedDB / File System / Session Storage 太大且易冲突，跳过）。
const REL_SHARED_DIRS: &[&str] = &["Default/Extension State"];

fn modified(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).ok()?.modified().ok()
}

fn copy_file_overwrite(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(st) = fs::metadata(dst)
        && modified(dst) == modified(src)
        && st.len() == fs::metadata(src)?.len()
    {
        return Ok(());
    }
    fs::copy(src, dst).map(|_| ())
}

/// 把 `from` 递归合并进 `to`：`overwrite` 为 true 时 from 总是覆盖 to（池 → profile）；
/// 为 false 时按 mtime 新者胜（profile → 池）。跳过 Chromium 锁文件。
fn merge_dir(from: &Path, to: &Path, overwrite: bool) -> std::io::Result<()> {
    let Ok(rd) = fs::read_dir(from) else {
        return Ok(());
    };
    fs::create_dir_all(to)?;
    for ent in rd {
        let ent = ent?;
        let name = ent.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "LOCK" || name_str.ends_with(".lock") {
            continue;
        }
        let ft = ent.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let src_p = ent.path();
        let dst_p = to.join(&name);
        if ft.is_dir() {
            merge_dir(&src_p, &dst_p, overwrite)?;
        } else if ft.is_file() {
            if !overwrite {
                let s_m = modified(&src_p);
                let d_m = modified(&dst_p);
                if let (Some(sm), Some(dm)) = (s_m, d_m)
                    && sm <= dm
                {
                    continue;
                }
            }
            let _ = copy_file_overwrite(&src_p, &dst_p);
        }
    }
    Ok(())
}

fn window_ext_ids(
    extensions: &[Extension],
    plugin_all: bool,
    plugin_ids: &[String],
) -> Vec<String> {
    let bound: HashSet<&str> = plugin_ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for e in extensions {
        if !e.enabled || e.path.is_empty() {
            continue;
        }
        if !plugin_all && !bound.contains(e.id.as_str()) && !bound.contains(e.path.as_str()) {
            continue;
        }
        let data_id = if e.crx_id.is_empty() {
            &e.id
        } else {
            &e.crx_id
        };
        if !out.contains(data_id) {
            out.push(data_id.clone());
        }
    }
    out
}

fn pool_dir(home: &Path) -> PathBuf {
    home.join("extension-data")
}

fn rel_paths(ids: &[String]) -> Vec<PathBuf> {
    let mut rels = Vec::new();
    for id in ids {
        for tpl in REL_TEMPLATES {
            rels.push(PathBuf::from(tpl.replace("{id}", id)));
        }
    }
    for r in REL_SHARED_DIRS {
        rels.push(PathBuf::from(r));
    }
    rels
}

/// 启动前：共享池 → 窗口 profile（只同步该窗口加载的扩展）。
pub fn sync_before_launch(
    home: &Path,
    profile_dir: &Path,
    extensions: &[Extension],
    plugin_all: bool,
    plugin_ids: &[String],
) {
    let ids = window_ext_ids(extensions, plugin_all, plugin_ids);
    if ids.is_empty() {
        return;
    }
    let pool = pool_dir(home);
    for rel in rel_paths(&ids) {
        let src = pool.join(&rel);
        let dst = profile_dir.join(&rel);
        if src.is_dir() {
            let _ = merge_dir(&src, &dst, true);
        }
    }
}

/// 退出后：窗口 profile → 共享池（按 mtime 新者胜，避免旧窗口晚关闭覆盖新窗口刚写的数据）。
pub fn sync_after_exit(
    home: &Path,
    profile_dir: &Path,
    extensions: &[Extension],
    plugin_all: bool,
    plugin_ids: &[String],
) {
    let ids = window_ext_ids(extensions, plugin_all, plugin_ids);
    if ids.is_empty() {
        return;
    }
    let pool = pool_dir(home);
    for rel in rel_paths(&ids) {
        let src = profile_dir.join(&rel);
        let dst = pool.join(&rel);
        if src.is_dir() {
            let _ = merge_dir(&src, &dst, false);
        }
    }
}

/// 供 `LauncherRuntime` 调用的便捷入口：按 window_id 从 store 读当前窗口与扩展列表。
pub fn sync_for_window(
    app_home: &Path,
    store: &whorl_store::Store,
    window_id: &str,
    profile_dir: &Path,
    after_exit: bool,
) {
    let Some(win) = store.get_window(window_id) else {
        return;
    };
    let exts = store.list_extensions();
    if after_exit {
        sync_after_exit(app_home, profile_dir, &exts, win.plugin_all, &win.plugin_id);
    } else {
        sync_before_launch(app_home, profile_dir, &exts, win.plugin_all, &win.plugin_id);
    }
}

pub fn sync_window_of_app(app: &SharedApp, window_id: &str, profile_dir: &Path, after_exit: bool) {
    sync_for_window(app.home(), &app.store, window_id, profile_dir, after_exit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_shares_local_extension_settings_between_profiles() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let p1 = tmp.path().join("p1");
        let p2 = tmp.path().join("p2");
        let ext = Extension {
            id: "cjpalhdlnbpafiamejdnhcphjbkeiagm".into(),
            enabled: true,
            path: "/tmp/ext".into(),
            crx_id: "cjpalhdlnbpafiamejdnhcphjbkeiagm".into(),
            ..Extension::default()
        };
        let unbound = Extension {
            id: "other".into(),
            enabled: true,
            path: "/tmp/other".into(),
            ..Extension::default()
        };
        let exts = vec![ext.clone(), unbound.clone()];
        let ids = vec![ext.id.clone()];

        // p1 写入扩展配置，关闭后写回池
        let k1 =
            p1.join("Default/Local Extension Settings/cjpalhdlnbpafiamejdnhcphjbkeiagm/000001.log");
        fs::create_dir_all(k1.parent().unwrap()).unwrap();
        fs::write(&k1, b"from-p1").unwrap();
        sync_after_exit(&home, &p1, &exts, false, &ids);

        // p2 启动前从池拉取
        sync_before_launch(&home, &p2, &exts, false, &ids);
        assert_eq!(fs::read(&k1).unwrap(), b"from-p1");
        let p2_file =
            p2.join("Default/Local Extension Settings/cjpalhdlnbpafiamejdnhcphjbkeiagm/000001.log");
        assert_eq!(fs::read(p2_file).unwrap(), b"from-p1");

        // 未绑定的扩展不同步
        assert!(!p2.join("Default/Local Extension Settings/other").exists());

        // plugin_all = true 时未显式绑定的扩展也同步
        sync_before_launch(&home, &p2, &exts, true, &[]);
        assert!(
            home.join("extension-data/Default/Extension State")
                .parent()
                .is_some()
        );
    }
}
