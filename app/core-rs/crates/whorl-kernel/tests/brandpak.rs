use std::fs;

use whorl_kernel::{BrandPatchConfig, PakArchive, apply_brand_patch, restore_brand_patch};

fn make_pak(entries: &[(u16, &[u8])]) -> Vec<u8> {
    let archive = PakArchive {
        encoding: 1,
        entries: entries.iter().map(|(k, v)| (*k, v.to_vec())).collect(),
        aliases: vec![(103, 0)],
    };
    archive.to_bytes()
}

#[test]
fn pak_roundtrip_preserves_bytes_and_alias_indices() {
    let orig = make_pak(&[
        (101, b"AliasMode Chromium"),
        (104, b"en-US,en"),
        (437, b"Chromium"),
        (801, b"About Chromium"),
    ]);
    let parsed = PakArchive::parse(&orig).unwrap();
    assert_eq!(parsed.to_bytes(), orig);
    assert_eq!(parsed.aliases, vec![(103, 0)]);
}

#[test]
fn pak_roundtrip_preserves_real_kernel_paks() {
    let kernel_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .unwrap()
        .join("data/kernel/aliasmode-chromium-159.0.8154.34-windows-x64");
    if !kernel_dir.join("locales/en-US.pak").is_file() {
        eprintln!("本地内核不存在，跳过真实 pak 往返测试");
        return;
    }
    for rel in [
        "locales/en-US.pak",
        "locales/zh-CN.pak",
        "resources.pak",
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
    ] {
        let raw = fs::read(kernel_dir.join(rel)).unwrap();
        let parsed = PakArchive::parse(&raw).unwrap();
        assert_eq!(parsed.to_bytes(), raw, "{rel} 往返字节必须完全一致");
    }
}

fn fake_kernel_dir() -> (tempfile::TempDir, Vec<u8>, Vec<u8>) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("locales")).unwrap();
    let en = make_pak(&[
        (101, b"AliasMode Chromium"),
        (437, b"Chromium"),
        (801, b"About Chromium"),
        (802, b"Get help with Chromium"),
        (
            965,
            b"Copyright {0,date,y} The Chromium Authors. All rights reserved.",
        ),
        (500, b"https://www.chromium.org/Home"),
        (
            33399,
            b"<a target=\"_blank\" href=\"$1\">Chromium</a> is made possible by the <a href=\"$2\">Chromium</a> open source project.",
        ),
    ]);
    let zh = make_pak(&[
        (101, b"AliasMode Chromium"),
        (801, "关于 Chromium".as_bytes()),
    ]);
    let png24 = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x10\x00\x00\x00\x10-orig24";
    let png32 = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x20\x00\x00\x00\x20-orig32";
    let png64 = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x40\x00\x00\x00\x40-orig64";
    let res = make_pak(&[(13303, png32), (13305, png24)]);
    let c200 = make_pak(&[(13303, png64)]);
    fs::write(dir.join("locales/en-US.pak"), &en).unwrap();
    fs::write(dir.join("locales/zh-CN.pak"), &zh).unwrap();
    fs::write(dir.join("chrome_100_percent.pak"), &res).unwrap();
    fs::write(dir.join("chrome_200_percent.pak"), &c200).unwrap();
    (tmp, en, res)
}

#[test]
fn patch_is_idempotent_rebrandable_and_restorable() {
    let (tmp, orig_en, orig_res) = fake_kernel_dir();
    let dir = tmp.path();
    let cfg = BrandPatchConfig::default();

    let rep1 = apply_brand_patch(dir, &cfg).unwrap();
    assert!(!rep1.skipped);
    assert!(
        rep1.patched_files
            .contains(&"locales/en-US.pak".to_string())
    );
    assert!(
        rep1.patched_files
            .contains(&"chrome_100_percent.pak".to_string())
    );
    assert!(!rep1.patched_files.contains(&"resources.pak".to_string()));

    let en_pak = PakArchive::parse(&fs::read(dir.join("locales/en-US.pak")).unwrap()).unwrap();
    assert_eq!(en_pak.entries[0].1, b"Whorl");
    assert_eq!(en_pak.entries[1].1, b"Whorl");
    assert_eq!(en_pak.entries[2].1, b"About Whorl");
    assert_eq!(
        en_pak.entries[4].1,
        b"Copyright {0,date,y} The Chromium Authors. All rights reserved."
    );
    assert_eq!(en_pak.entries[5].1, b"https://www.chromium.org/Home");
    assert_eq!(
        en_pak.entries[6].1,
        b"<a target=\"_blank\" href=\"$1\">Chromium</a> is made possible by the <a href=\"$2\">Chromium</a> open source project."
    );
    assert_eq!(
        en_pak.to_bytes(),
        fs::read(dir.join("locales/en-US.pak")).unwrap()
    );

    // 幂等：第二次运行跳过。
    let rep2 = apply_brand_patch(dir, &cfg).unwrap();
    assert!(rep2.skipped);

    fn make_png(w: u32, h: u32, tag: &[u8]) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(tag);
        v
    }
    let logo24 = make_png(16, 16, b"-new24");
    let logo64 = make_png(64, 64, b"-new64");
    let cfg2 = BrandPatchConfig {
        brand_name: "AcmeBrowser".to_string(),
        logo_24: Some(logo24.clone()),
        logo_64: Some(logo64.clone()),
        ..Default::default()
    };
    let rep3 = apply_brand_patch(dir, &cfg2).unwrap();
    assert!(!rep3.skipped);
    let en_pak3 = PakArchive::parse(&fs::read(dir.join("locales/en-US.pak")).unwrap()).unwrap();
    assert_eq!(en_pak3.entries[0].1, b"AcmeBrowser");
    assert_eq!(en_pak3.entries[2].1, b"About AcmeBrowser");
    assert_eq!(
        en_pak3.entries[4].1,
        b"Copyright {0,date,y} The Chromium Authors. All rights reserved."
    );
    assert_eq!(en_pak3.entries[5].1, b"https://www.chromium.org/Home");
    let c100 = PakArchive::parse(&fs::read(dir.join("chrome_100_percent.pak")).unwrap()).unwrap();
    assert_eq!(c100.entries[0].1, logo64);
    assert_eq!(c100.entries[1].1, logo24);
    assert_eq!(c100.aliases, vec![(103, 0)]);
    let c200 = PakArchive::parse(&fs::read(dir.join("chrome_200_percent.pak")).unwrap()).unwrap();
    assert_eq!(c200.entries[0].1, logo64);

    // 默认内置 Whorl 图标也写入：不传 logo_24/logo_64 时按尺寸替换 13303 / 13305。
    let rep4 = apply_brand_patch(dir, &BrandPatchConfig::default()).unwrap();
    assert!(!rep4.skipped);
    let c100_def =
        PakArchive::parse(&fs::read(dir.join("chrome_100_percent.pak")).unwrap()).unwrap();
    assert_eq!(&c100_def.entries[0].1[16..20], &32u32.to_be_bytes());
    assert_eq!(&c100_def.entries[1].1[16..20], &16u32.to_be_bytes());

    // 还原：所有原始字节完全一致，备份与标记文件清理掉。
    let restored = restore_brand_patch(dir).unwrap();
    assert_eq!(restored.patched_files.len(), 4);
    assert_eq!(fs::read(dir.join("locales/en-US.pak")).unwrap(), orig_en);
    assert_eq!(
        fs::read(dir.join("chrome_100_percent.pak")).unwrap(),
        orig_res
    );
    assert!(!dir.join("locales/en-US.pak.whorl-bak").exists());
    assert!(!dir.join("chrome_100_percent.pak.whorl-bak").exists());
    assert!(!dir.join(".whorl-brand-patch.json").exists());
}

#[test]
fn rejects_non_png_logo_and_unsupported_version() {
    let (tmp, _, _) = fake_kernel_dir();
    let dir = tmp.path();
    let cfg = BrandPatchConfig {
        logo_24: Some(b"not a png".to_vec()),
        ..Default::default()
    };
    assert!(apply_brand_patch(dir, &cfg).is_err());
    assert!(!dir.join("locales/en-US.pak.whorl-bak").exists());

    let mut bad = make_pak(&[(1, b"x")]);
    bad[0] = 4;
    assert!(PakArchive::parse(&bad).is_err());
}

#[test]
fn keeps_sidebar_chrome_product_icon_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("locales")).unwrap();
    fs::write(
        dir.join("locales/en-US.pak"),
        make_pak(&[(801, b"About Chromium")]),
    )
    .unwrap();
    let js = b"html`<g id=\"chrome-product\">\n<path d=\"M12 2L2 7\"/></g>`";
    let res = make_pak(&[(999, js)]);
    fs::write(dir.join("resources.pak"), &res).unwrap();

    let rep = apply_brand_patch(dir, &BrandPatchConfig::default()).unwrap();
    assert!(!rep.patched_files.contains(&"resources.pak".to_string()));
    assert_eq!(fs::read(dir.join("resources.pak")).unwrap(), res);
}

#[cfg(windows)]
#[test]
#[allow(unsafe_code)]
fn patches_and_restores_pe_icon_on_real_chrome_exe_copy() {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{
        FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource, LockResource,
        SizeofResource,
    };
    use windows::core::PCWSTR;

    let kernel_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .unwrap()
        .join("data/kernel/aliasmode-chromium-159.0.8154.34-windows-x64");
    let src_exe = kernel_dir.join("chrome.exe");
    if !src_exe.is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("locales")).unwrap();
    fs::write(
        dir.join("locales/en-US.pak"),
        make_pak(&[(101, b"AliasMode Chromium")]),
    )
    .unwrap();
    fs::copy(&src_exe, dir.join("chrome.exe")).unwrap();
    let orig = fs::read(dir.join("chrome.exe")).unwrap();

    let rep = apply_brand_patch(dir, &BrandPatchConfig::default()).unwrap();
    assert!(rep.patched_files.contains(&"chrome.exe".to_string()));
    assert!(!fs::read(dir.join("chrome.exe")).unwrap().is_empty());

    // 用 Win32 LoadResource 验证 IDR_MAINFRAME 组内容已经指向新图标（组数 6）。
    let path = dir.join("chrome.exe");
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hmod = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE).unwrap();
        let name = windows::core::w!("IDR_MAINFRAME");
        let hrsrc = FindResourceW(Some(hmod), name, PCWSTR(14usize as *const u16));
        assert!(!hrsrc.0.is_null());
        let sz = SizeofResource(Some(hmod), hrsrc);
        assert!(sz >= 6);
        let ptr = LockResource(LoadResource(Some(hmod), hrsrc).unwrap()) as *const u8;
        let head = std::slice::from_raw_parts(ptr, 6);
        assert_eq!(&head[2..6], &[1, 0, 6, 0]); // type=1, count=6
        let _ = FreeLibrary(hmod);
    }

    restore_brand_patch(dir).unwrap();
    let after_restore = fs::read(dir.join("chrome.exe")).unwrap();
    assert!(
        after_restore == orig,
        "len orig={} after={}",
        orig.len(),
        after_restore.len()
    );
}
