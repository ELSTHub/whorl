//! 启动清理（Go `cleanup.go`）：三个开关（cache / cookie / storage）各删 profile 里哪些条目。
//!
//! 三条硬约束：
//! 1. 清理失败不能让窗口起不来：目录不存在是正常情况，只有"路径越界"才返回错误；
//! 2. 删之前先量体积，日志里说清清掉了多少；
//! 3. 目标是 symlink 时只跳过、不跟随（并记进 `skipped`）。

use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use whorl_model::Window;

use crate::{LauncherError, paths};

/// 一次启动清理的结果（Go `CleanResult`）。
///
/// `removed` 按被删掉的顶层条目计数（一个目录算 1 项），`bytes` 是删除前量到的字节数，
/// `skipped` 记录被跳过的目标（symlink、不可读、删除失败）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanResult {
    /// 被删掉的顶层条目数。
    pub removed: usize,
    /// 实际删掉的路径（Clean 后的绝对路径）。
    pub paths: Vec<String>,
    /// 删除前量到的字节数。
    pub bytes: i64,
    /// 被跳过的目标。
    pub skipped: Vec<String>,
}

/// 按开关裁剪出清理目标，并返回本次用到的开关名（给日志用）。
///
/// Cookie 有两代路径：新版 `Default/Network/Cookies{,-journal,-wal,-shm}`，
/// 旧版 `Default/Cookies*`。两代都删。`Glob(base+"*")` 是前缀匹配。
#[must_use]
pub fn clean_targets(profile_dir: &str, w: &Window) -> (Vec<String>, Vec<String>) {
    let def = paths::join(&[profile_dir, "Default"]);
    let mut targets: Vec<String> = Vec::new();
    let mut switches: Vec<String> = Vec::new();

    if w.startup_cache_clean_switch {
        switches.push("cache".to_string());
        for name in ["Cache", "Code Cache", "GPUCache"] {
            targets.push(paths::join(&[&def, name]));
        }
    }
    if w.startup_cookie_clean_switch {
        switches.push("cookie".to_string());
        let bases = [
            paths::join(&[&def, "Network", "Cookies"]),
            paths::join(&[&def, "Cookies"]),
        ];
        for base in bases {
            targets.extend(glob_prefix(&base));
        }
    }
    if w.startup_storage_clean_switch {
        switches.push("storage".to_string());
        for name in ["Local Storage", "Session Storage", "IndexedDB"] {
            targets.push(paths::join(&[&def, name]));
        }
    }
    (targets, switches)
}

/// Go `filepath.Glob(base + "*")`：在同目录里取文件名以 `base` 的文件名为前缀的条目，按名排序。
fn glob_prefix(base: &str) -> Vec<String> {
    let parent = paths::dir(base);
    let prefix = paths::base(base);
    let Ok(rd) = std::fs::read_dir(&parent) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) {
            names.push(name);
        }
    }
    names.sort();
    names
        .into_iter()
        .map(|n| paths::join(&[&parent, &n]))
        .collect()
}

/// 按窗口的三个开关删掉 profile 里对应的数据目录（Go `StartupClean`）。
///
/// 两个阶段：先全量校验（越界就整体放弃、一个都不删），再执行删除。
#[allow(clippy::needless_pass_by_value)]
pub fn startup_clean(profile_dir: &str, w: &Window) -> Result<CleanResult, LauncherError> {
    let mut res = CleanResult::default();

    let (targets, _) = clean_targets(profile_dir, w);
    if targets.is_empty() {
        return Ok(res); // 三个开关全 false：不碰文件系统
    }

    let root = paths::abs(profile_dir).map_err(|e| LauncherError::CleanAbs(e.to_string()))?;
    let root = paths::clean(&root);

    // ---- 阶段 1：去重 + 越界校验 + symlink 判定 ----
    let mut seen: Vec<String> = Vec::with_capacity(targets.len());
    let mut valid: Vec<String> = Vec::with_capacity(targets.len());
    for t in &targets {
        let mut p = paths::clean(t);
        if !paths::is_abs(&p) {
            p = paths::join(&[&root, &p]);
        }
        if seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());

        if !within_root(&root, &p) {
            return Err(LauncherError::CleanEscape {
                target: p,
                root: root.clone(),
            });
        }

        match std::fs::symlink_metadata(&p) {
            Err(e) => {
                if e.kind() == ErrorKind::NotFound {
                    continue; // 目录不存在是正常情况（首次启动 / 从没写过缓存）
                }
                // 其余错误（权限、父路径是文件…）不影响启动，记为跳过
                res.skipped.push(p);
                continue;
            }
            Ok(st) => {
                if st.file_type().is_symlink() {
                    // 不跟随：链接指向的东西一概不动
                    res.skipped.push(p);
                    continue;
                }
                valid.push(p);
            }
        }
    }

    // ---- 阶段 2：先量体积，再删 ----
    for p in valid {
        let size = size_of(Path::new(&p));
        let is_dir = std::fs::symlink_metadata(&p).is_ok_and(|st| st.is_dir());
        let removed = if is_dir {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        if removed.is_err() {
            res.skipped.push(p);
            continue;
        }
        res.removed += 1;
        res.bytes += size;
        res.paths.push(p);
    }
    Ok(res)
}

/// 判断 `p` 是否真在 `root` 之内（用 `rel`，不看字符串前缀）。
#[must_use]
pub fn within_root(root: &str, p: &str) -> bool {
    let Some(rel) = paths::rel(root, p) else {
        return false;
    };
    if rel == "." {
        return false; // 目标是 profile 根本身，绝不能删
    }
    let up = format!("..{}", paths::SEP);
    rel != ".." && !rel.starts_with(&up)
}

/// 量一个目标（文件或目录）的字节数。不跟随 symlink（symlink 本身算它自己的长度）。
#[must_use]
pub fn size_of(p: &Path) -> i64 {
    let Ok(st) = std::fs::symlink_metadata(p) else {
        return 0;
    };
    if st.is_dir() {
        let mut total = 0i64;
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                total += size_of(&e.path());
            }
        }
        total
    } else {
        i64::try_from(st.len()).unwrap_or(i64::MAX)
    }
}

/// 把开关折成日志里的 `"cache,cookie,storage"`。
#[must_use]
pub fn clean_switch_label(w: &Window) -> String {
    let (_, switches) = clean_targets("", w);
    switches.join(",")
}

/// 打一条启动清理日志。删掉 0 项且没有跳过时不发日志。
pub fn log_clean_result(window_id: &str, w: &Window, res: &CleanResult) {
    if res.removed == 0 && res.skipped.is_empty() {
        return;
    }
    tracing::info!(
        target: "launcher",
        "启动清理 [{}]: 开关={} 删除了 {} 项 / {} 字节；跳过 {} 项",
        window_id,
        clean_switch_label(w),
        res.removed,
        res.bytes,
        res.skipped.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_profile() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let files = [
            "Default/Cache/x",
            "Default/Code Cache/y",
            "Default/GPUCache/z",
            "Default/Network/Cookies",
            "Default/Network/Cookies-journal",
            "Default/Cookies-journal",
            "Default/Local Storage/leveldb/a",
            "Default/Session Storage/b",
            "Default/IndexedDB/c",
            "Default/Preferences",
            "Default/Bookmarks",
        ];
        for rel in files {
            let p = root.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("payload-{rel}")).unwrap();
        }
        root
    }

    fn exists(p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok()
    }

    /// Go TestStartupCleanAllOff：三个开关全 false，一个文件都不许动。
    #[test]
    fn all_off_touches_nothing() {
        let root = make_profile();
        let res = startup_clean(root.path().to_str().unwrap(), &Window::default()).unwrap();
        assert_eq!(res, CleanResult::default());
        for rel in [
            "Default/Cache/x",
            "Default/Network/Cookies",
            "Default/Cookies-journal",
            "Default/Local Storage/leveldb/a",
            "Default/Preferences",
        ] {
            assert!(exists(&root.path().join(rel)), "全关时被误删: {rel}");
        }
    }

    /// Go TestStartupCleanCookieOnly：只开 cookie，删两代 Cookie 共 3 项，其余不动。
    #[test]
    fn cookie_only_removes_three_entries() {
        let root = make_profile();
        let w = Window {
            startup_cookie_clean_switch: true,
            ..Window::default()
        };
        let res = startup_clean(root.path().to_str().unwrap(), &w).unwrap();
        assert_eq!(res.removed, 3, "{:?}", res.paths);
        for rel in [
            "Default/Network/Cookies",
            "Default/Network/Cookies-journal",
            "Default/Cookies-journal",
        ] {
            assert!(
                !exists(&root.path().join(rel)),
                "cookie 清理后仍存在: {rel}"
            );
        }
        for rel in [
            "Default/Cache/x",
            "Default/Preferences",
            "Default/Local Storage/leveldb/a",
        ] {
            assert!(
                exists(&root.path().join(rel)),
                "非 cookie 目标被误删: {rel}"
            );
        }
    }

    /// Go TestStartupCleanAllOnKeepsPrefs：全开删 9 项，Preferences / Bookmarks 必须还在。
    #[test]
    fn all_on_removes_nine_and_keeps_prefs() {
        let root = make_profile();
        let w = Window {
            startup_cache_clean_switch: true,
            startup_cookie_clean_switch: true,
            startup_storage_clean_switch: true,
            ..Window::default()
        };
        let res = startup_clean(root.path().to_str().unwrap(), &w).unwrap();
        assert_eq!(res.removed, 9, "{:?}", res.paths);
        assert!(res.bytes > 0, "Bytes 应大于 0，实际 {}", res.bytes);
        for rel in [
            "Default/Cache",
            "Default/Code Cache",
            "Default/GPUCache",
            "Default/Network/Cookies",
            "Default/Cookies-journal",
            "Default/Local Storage",
            "Default/Session Storage",
            "Default/IndexedDB",
        ] {
            assert!(!exists(&root.path().join(rel)), "全开后仍存在: {rel}");
        }
        for rel in ["Default/Preferences", "Default/Bookmarks"] {
            assert!(
                exists(&root.path().join(rel)),
                "清理范围外的文件被删了: {rel}"
            );
        }
        assert_eq!(clean_switch_label(&w), "cache,cookie,storage");
    }

    /// Go TestStartupCleanSymlinkSkipped：symlink 不跟随，外部目录完好且记进 skipped。
    #[test]
    fn symlink_is_skipped_not_followed() {
        let root = make_profile();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("keep.txt");
        std::fs::write(&victim, "must-survive").unwrap();

        let cache = root.path().join("Default").join("Cache");
        std::fs::remove_dir_all(&cache).unwrap();
        let linked = {
            #[cfg(windows)]
            {
                std::os::windows::fs::symlink_dir(outside.path(), &cache)
            }
            #[cfg(not(windows))]
            {
                std::os::unix::fs::symlink(outside.path(), &cache)
            }
        };
        if linked.is_err() {
            // Windows 非开发者模式/无权限时建不了 symlink：与 Go 测试的 t.Skipf 同义
            eprintln!("本机不支持 symlink，跳过: {:?}", linked.err());
            return;
        }

        let w = Window {
            startup_cache_clean_switch: true,
            ..Window::default()
        };
        let res = startup_clean(root.path().to_str().unwrap(), &w).unwrap();
        assert!(exists(&victim), "symlink 被跟随了：外部目录内容被删");
        let cache_str = paths::clean(cache.to_str().unwrap());
        assert!(
            res.skipped.contains(&cache_str),
            "skipped 里应有 {cache_str}，实际 {:?}",
            res.skipped
        );
        assert!(
            !exists(&root.path().join("Default").join("Code Cache")),
            "Code Cache 该被删却还在"
        );
        assert!(exists(&cache), "symlink 本身也不该删");
    }

    /// Go TestStartupCleanEscapesProfile：越界校验与空 profile 不报错。
    #[test]
    fn within_root_rejects_siblings_and_root_itself() {
        let root = tempfile::tempdir().unwrap();
        let root_s = paths::clean(root.path().to_str().unwrap());
        let sibling = paths::join(&[&paths::dir(&root_s), "sibling"]);
        assert!(!within_root(&root_s, &sibling), "同级目录被误判为内部");
        assert!(!within_root(&root_s, &root_s), "根目录本身不该算可删目标");
        assert!(within_root(
            &root_s,
            &paths::join(&[&root_s, "Default", "Cache"])
        ));

        let w = Window {
            startup_cache_clean_switch: true,
            ..Window::default()
        };
        let res = startup_clean(&root_s, &w).unwrap();
        assert_eq!(res, CleanResult::default());
    }

    /// Go TestStartupCleanMissingDirs：目录全不存在时不报错、removed=0、skipped 空。
    #[test]
    fn missing_dirs_are_noop() {
        let root = tempfile::tempdir().unwrap();
        let w = Window {
            startup_cache_clean_switch: true,
            startup_cookie_clean_switch: true,
            startup_storage_clean_switch: true,
            ..Window::default()
        };
        let res = startup_clean(root.path().to_str().unwrap(), &w).unwrap();
        assert_eq!(res.removed, 0);
        assert!(res.skipped.is_empty(), "{:?}", res.skipped);
    }
}
