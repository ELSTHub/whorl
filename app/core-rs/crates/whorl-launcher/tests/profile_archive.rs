use std::fs::{self, File};
use std::io;

use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};
use whorl_launcher::profile_archive::{
    ARCHIVE_DIR_NAME, compress_profile_to_trash, prepare_profile_trash, purge_window_artifacts,
    remove_trash_archive, restore_profile_from_trash, trash_archive_bytes, trash_archive_path,
    trash_stored_bytes,
};

#[test]
fn uncommitted_trash_restores_original_directory_including_cache() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let id = "rollback";
    let profile = home.join("profiles").join(id);
    fs::create_dir_all(profile.join("Default/Cache")).unwrap();
    fs::write(profile.join("Default/Cache/data"), b"unarchived").unwrap();
    let pending = prepare_profile_trash(home, id).unwrap();
    assert!(!profile.exists());
    assert!(trash_archive_path(home, id).exists());
    drop(pending);
    assert_eq!(
        fs::read(profile.join("Default/Cache/data")).unwrap(),
        b"unarchived"
    );
    assert!(!trash_archive_path(home, id).exists());
}

#[test]
fn committed_trash_keeps_archive_on_cleanup_failure() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let id = "cleanup";
    let profile = home.join("profiles").join(id);
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("Cookies"), b"original").unwrap();
    let pending = prepare_profile_trash(home, id).unwrap();
    let staged = fs::read_dir(home.join("profiles"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // 模拟目录清理已丢失部分数据，随后 remove_dir_all 遇到非目录而失败。
    fs::remove_file(staged.join("Cookies")).unwrap();
    fs::remove_dir(&staged).unwrap();
    fs::write(&staged, b"blocked").unwrap();
    let (removed, bytes) = pending.commit();
    assert!(removed && bytes > 0);
    assert!(restore_profile_from_trash(home, id).unwrap());
    assert_eq!(fs::read(profile.join("Cookies")).unwrap(), b"original");
}

#[test]
fn compress_skips_cache_and_restore_roundtrips_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let id = "win_demo_0001";
    let profile = home.join("profiles").join(id);
    fs::create_dir_all(profile.join("Default/Cache")).unwrap();
    fs::create_dir_all(profile.join("Default/Local Storage/leveldb")).unwrap();
    fs::write(profile.join("Default/Cookies"), b"cookie-bytes-123").unwrap();
    fs::write(profile.join("Default/Cache/junk.bin"), vec![0u8; 4096]).unwrap();
    fs::write(
        profile.join("Default/Local Storage/leveldb/000003.log"),
        b"ls-payload",
    )
    .unwrap();

    let (compressed, bytes) = compress_profile_to_trash(home, id).expect("compress");
    assert!(compressed);
    assert!(bytes > 0);
    assert!(!profile.exists(), "源 profile 目录应在压缩完成后删除");
    assert!(trash_archive_path(home, id).is_file());
    assert_eq!(trash_archive_bytes(home, id), bytes);
    assert_eq!(trash_stored_bytes(home, id), bytes);
    assert!(!home.join(ARCHIVE_DIR_NAME).exists());

    let restored = restore_profile_from_trash(home, id).expect("restore");
    assert!(restored);
    assert_eq!(
        fs::read(profile.join("Default/Cookies")).unwrap(),
        b"cookie-bytes-123"
    );
    assert_eq!(
        fs::read(profile.join("Default/Local Storage/leveldb/000003.log")).unwrap(),
        b"ls-payload"
    );
    assert!(
        !profile.join("Default/Cache/junk.bin").exists(),
        "纯缓存目录不应进回收站压缩包"
    );
    let (removed, freed) = remove_trash_archive(home, id).expect("remove trash archive");
    assert!(removed);
    assert_eq!(freed, bytes);
    assert!(!trash_archive_path(home, id).exists());
}

#[test]
fn restore_rejects_traversal_symlink_and_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let id = "win_bad_0001";
    let trash_dir = home.join("trash");
    fs::create_dir_all(&trash_dir).unwrap();

    // 1. 路径穿越（手工写 raw tar header，绕过 tar::Builder 的写入校验）
    let p_trav = trash_archive_path(home, id);
    {
        let f = File::create(&p_trav).unwrap();
        let gz = GzEncoder::new(f, Compression::fast());
        let mut tw = Builder::new(gz);
        let mut h = Header::new_gnu();
        let raw_name = b"win_bad_0001/../evil.txt";
        h.as_gnu_mut().unwrap().name[..raw_name.len()].copy_from_slice(raw_name);
        h.set_entry_type(EntryType::Regular);
        h.set_size(3);
        h.set_cksum();
        tw.append(&h, io::Cursor::new(b"bad")).unwrap();
        tw.into_inner().unwrap().finish().unwrap();
    }
    let err = restore_profile_from_trash(home, id).unwrap_err();
    assert!(err.contains("路径穿越"), "unexpected err: {err}");
    assert!(!home.join("profiles").join(id).exists());

    // 2. symlink 条目
    {
        let f = File::create(&p_trav).unwrap();
        let gz = GzEncoder::new(f, Compression::fast());
        let mut tw = Builder::new(gz);
        let mut h = Header::new_gnu();
        h.set_entry_type(EntryType::Symlink);
        h.set_size(0);
        h.set_cksum();
        tw.append_link(&mut h, "win_bad_0001/link", "/etc/passwd")
            .unwrap();
        tw.into_inner().unwrap().finish().unwrap();
    }
    let err = restore_profile_from_trash(home, id).unwrap_err();
    assert!(err.contains("不允许的条目类型"), "unexpected err: {err}");

    // 3. 目标已存在拒绝覆盖
    let ok_id = "win_exist_0001";
    let existing = home.join("profiles").join(ok_id);
    fs::create_dir_all(&existing).unwrap();
    fs::write(existing.join("keep"), b"ok").unwrap();
    let (_, _) = compress_profile_to_trash(home, ok_id).unwrap();
    fs::create_dir_all(&existing).unwrap();
    fs::write(existing.join("new"), b"keep").unwrap();
    let err = restore_profile_from_trash(home, ok_id).unwrap_err();
    assert!(err.contains("拒绝覆盖"), "unexpected err: {err}");
}

#[test]
fn purge_removes_both_profile_and_trash_without_creating_archives() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let id = "win_purge_0001";
    let profile = home.join("profiles").join(id);
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("a.bin"), vec![1u8; 512]).unwrap();
    let (compressed, arch_bytes) = compress_profile_to_trash(home, id).unwrap();
    assert!(compressed);
    // 模拟同时存在遗留未压缩目录与压缩包
    fs::create_dir_all(&profile).unwrap();
    fs::write(profile.join("legacy.bin"), vec![2u8; 100]).unwrap();

    let freed = purge_window_artifacts(home, id).expect("purge");
    assert_eq!(freed, arch_bytes + 100);
    assert!(!profile.exists());
    assert!(!trash_archive_path(home, id).exists());
    assert!(!home.join(ARCHIVE_DIR_NAME).exists());
}
