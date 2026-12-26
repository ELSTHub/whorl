//! Windows 升级数据目录迁移（`.migrated-from`）与 `rewrite_migrated_path` 的单元测试。

use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use whorl_model::{Extension, Settings};
use whorl_store::{FILE_MIGRATED_FROM, Store, rewrite_migrated_path};

fn ext(id: &str, path: &str) -> Extension {
    Extension {
        id: id.to_string(),
        name: id.to_string(),
        path: path.to_string(),
        enabled: true,
        ..Extension::default()
    }
}

#[test]
fn rewrite_matches_boundary_and_normalizes_separators_and_case() {
    let old_root = Path::new(r"C:\Users\Alice\AppData\Local\Whorl");
    let new_root = Path::new(r"D:\Apps\Whorl\data");

    // 混合斜杠 + 大小写不一致 + old_root 尾部分隔符。
    assert_eq!(
        rewrite_migrated_path(
            "c:/users/alice/appdata/local/whorl/kernel/chrome.exe",
            old_root,
            new_root,
        ),
        Some(
            PathBuf::from(new_root)
                .join("kernel")
                .join("chrome.exe")
                .to_string_lossy()
                .into_owned()
        )
    );
    assert_eq!(
        rewrite_migrated_path(
            r"C:\Users\Alice\AppData\Local\Whorl\",
            Path::new(r"C:\Users\Alice\AppData\Local\Whorl\"),
            new_root
        ),
        Some(new_root.to_string_lossy().into_owned())
    );

    // 严格目录边界：Whorl2 不能被当成 Whorl 的子路径。
    assert_eq!(
        rewrite_migrated_path(
            r"C:\Users\Alice\AppData\Local\Whorl2\kernel\chrome.exe",
            old_root,
            new_root,
        ),
        None
    );
    // 无关路径与空路径不改写。
    assert_eq!(
        rewrite_migrated_path(r"D:\other\chrome.exe", old_root, new_root),
        None
    );
    assert_eq!(rewrite_migrated_path("", old_root, new_root), None);

    // old_root == new_root（含大小写/分隔符写法差异）返回 None。
    assert_eq!(
        rewrite_migrated_path(
            r"C:\Users\Alice\AppData\Local\Whorl\kernel\chrome.exe",
            old_root,
            Path::new("c:/users/alice/appdata/local/whorl"),
        ),
        None
    );
}

#[test]
fn rewrite_posix_paths_respect_case_and_boundary() {
    let old_root = Path::new("/home/alice/.whorl");
    let new_root = Path::new("/opt/whorl/data");
    assert_eq!(
        rewrite_migrated_path("/home/alice/.whorl/ext/a", old_root, new_root),
        Some(
            PathBuf::from(new_root)
                .join("ext")
                .join("a")
                .to_string_lossy()
                .into_owned()
        )
    );
    assert_eq!(
        rewrite_migrated_path("/home/alice/.whorl2/ext/a", old_root, new_root),
        None
    );
    if !cfg!(windows) {
        assert_eq!(
            rewrite_migrated_path("/HOME/alice/.whorl/ext/a", old_root, new_root),
            None
        );
    }
}

#[test]
fn store_open_rewrites_encrypted_paths_once_and_persists() {
    let tmp = TempDir::new().expect("tempdir");
    let old_home = tmp.path().join("old-home");
    let new_home = tmp.path().join("new-home");

    // 先在 old_home 建加密库，再把整目录复制到 new_home（模拟桌面壳迁移目录后写入标记）。
    {
        let s = Store::open(&old_home).expect("open old store");
        s.put_settings(Settings {
            kernel_path: old_home
                .join("kernel")
                .join("chrome.exe")
                .to_string_lossy()
                .into_owned(),
            ..Settings::default()
        })
        .expect("put settings");

        // 旧根目录写法与 new_home 分离：为了同时覆盖 Windows 风格字符串与真实目录，
        // 这里直接以 old_home 的真实绝对路径作为 old_root 来源写入标记。
        s.put_extension(ext(
            "ext_in",
            &old_home.join("ext").join("uBlock").to_string_lossy(),
        ))
        .expect("put ext_in");
        s.put_extension(ext("ext_unrelated", r"D:\Tools\OtherExt"))
            .expect("put ext_unrelated");
        let sibling = format!("{}2\\ext\\chrome", old_home.display());
        s.put_extension(ext("ext_sibling", &sibling))
            .expect("put ext_sibling");
    }

    fs::create_dir_all(&new_home).expect("create new_home");
    for entry in fs::read_dir(&old_home).expect("read old_home") {
        let entry = entry.expect("dir entry");
        if entry.file_name().to_string_lossy().ends_with(".lock") {
            continue;
        }
        fs::copy(entry.path(), new_home.join(entry.file_name())).expect("copy store file");
    }

    // 主库确实已加密：裸文本不含旧路径。
    let raw = fs::read_to_string(new_home.join(whorl_store::FILE_STORE)).expect("read main");
    assert!(!raw.contains("uBlock"), "main-store.json 必须是密文");

    let marker = new_home.join(FILE_MIGRATED_FROM);
    fs::write(&marker, format!("  {}\n", old_home.display())).expect("write marker");

    {
        let s = Store::open(&new_home).expect("open migrated store");
        let expected_kernel = new_home
            .join("kernel")
            .join("chrome.exe")
            .to_string_lossy()
            .into_owned();
        assert_eq!(s.settings().kernel_path, expected_kernel);
        assert!(!marker.exists(), ".migrated-from 应在成功后删除");

        let exts = s.list_extensions();
        let by_id = |id: &str| exts.iter().find(|e| e.id == id).expect("ext exists");
        assert_eq!(
            by_id("ext_in").path,
            new_home
                .join("ext")
                .join("uBlock")
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(by_id("ext_unrelated").path, r"D:\Tools\OtherExt");
        assert_eq!(
            by_id("ext_sibling").path,
            format!("{}2\\ext\\chrome", old_home.display())
        );
    }

    // 再次打开：标记已删除，结果保持持久化。
    {
        let s = Store::open(&new_home).expect("reopen migrated store");
        assert_eq!(
            s.settings().kernel_path,
            new_home
                .join("kernel")
                .join("chrome.exe")
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(s.list_extensions().len(), 3);
        assert!(!marker.exists());
    }
}

#[test]
fn store_open_rewrites_windows_style_paths_from_marker() {
    let tmp = TempDir::new().expect("tempdir");
    let new_home = tmp.path().join("install").join("data");
    let old_win = r"C:\Users\Alice\AppData\Local\Whorl";
    {
        let s = Store::open(&new_home).expect("open store");
        s.put_settings(Settings {
            kernel_path: "c:/users/alice/appdata/local/whorl/kernel/chrome.exe".to_string(),
            ..Settings::default()
        })
        .expect("put settings");
        s.put_extension(ext("ext_win", r"C:\Users\Alice\AppData\Local\Whorl\ext\a"))
            .expect("put ext_win");
        s.put_extension(ext(
            "ext_whorl2",
            r"C:\Users\Alice\AppData\Local\Whorl2\ext\b",
        ))
        .expect("put ext_whorl2");
        s.put_extension(ext("ext_other", r"E:\Elsewhere\ext\c"))
            .expect("put ext_other");
    }

    let marker = new_home.join(FILE_MIGRATED_FROM);
    fs::write(&marker, old_win).expect("write marker");
    let s = Store::open(&new_home).expect("open with marker");

    assert_eq!(
        PathBuf::from(&s.settings().kernel_path),
        new_home.join("kernel").join("chrome.exe")
    );
    let exts = s.list_extensions();
    let path_of = |id: &str| exts.iter().find(|e| e.id == id).expect("ext").path.clone();
    assert_eq!(
        PathBuf::from(path_of("ext_win")),
        new_home.join("ext").join("a")
    );
    assert_eq!(
        path_of("ext_whorl2"),
        r"C:\Users\Alice\AppData\Local\Whorl2\ext\b"
    );
    assert_eq!(path_of("ext_other"), r"E:\Elsewhere\ext\c");
    assert!(!marker.exists());
}

#[test]
fn store_open_consumes_empty_marker_and_keeps_data() {
    let tmp = TempDir::new().expect("tempdir");
    let home = tmp.path().join("data");
    {
        let s = Store::open(&home).expect("open");
        s.put_settings(Settings {
            kernel_path: "/keep/chrome".to_string(),
            ..Settings::default()
        })
        .expect("put settings");
    }
    let marker = home.join(FILE_MIGRATED_FROM);
    fs::write(&marker, "  \n\t ").expect("write empty marker");
    let s = Store::open(&home).expect("open with empty marker");
    assert_eq!(s.settings().kernel_path, "/keep/chrome");
    assert!(!marker.exists(), "空标记也应一次性删除");
}
