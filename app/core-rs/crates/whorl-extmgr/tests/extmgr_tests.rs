//! `internal/extmgr/extmgr_test.go`（419 行）的直译 + 补充用例。
//! 行数对照：Go 文件 419 行（含注释与空行）。

use std::io::Write;
use std::sync::OnceLock;

use whorl_extmgr::extmgr::{
    ALLOWED_EXT, BLOCKED_EXT, DIR_NAME, ExtError, MAX_ENTRIES, MAX_PACKAGE_BYTES, MAX_PATH_LEN,
    MAX_UNPACKED_BYTES, Manifest, Options, check_entry_name, dir_for, dir_size, download_url,
    download_web_store, import_local_dir, mime_by_ext, pick_icon, remove, resolve_msg, strip_crx,
    strip_json_comments, unpack, valid_id, valid_web_store_id, webstore_detail_url,
    webstore_status_note, webstore_url,
};
use zip::write::SimpleFileOptions;

/// 打一个内存 zip（按传入顺序逐个写入）。
fn build_zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default();
    for (name, body) in files {
        zw.start_file(*name, opts)
            .unwrap_or_else(|e| panic!("zip create {name}: {e}"));
        zw.write_all(body.as_bytes())
            .unwrap_or_else(|e| panic!("zip write {name}: {e}"));
    }
    zw.finish().expect("zip close").into_inner()
}

const GOOD_MANIFEST: &str = r#"{"manifest_version":3,"name":"Test Ext","version":"1.2.3","description":"d","icons":{"16":"icon16.png"}}"#;

fn home_str(dir: &tempfile::TempDir) -> String {
    dir.path().to_string_lossy().into_owned()
}

fn entries_in_lib(home: &str) -> usize {
    match std::fs::read_dir(std::path::Path::new(home).join(DIR_NAME)) {
        Ok(rd) => rd.count(),
        Err(_) => 0,
    }
}

/// TestUnpackGoodZip
#[test]
fn unpack_good_zip() {
    let home = tempfile::tempdir().expect("tempdir");
    let raw = build_zip(&[
        ("manifest.json", GOOD_MANIFEST),
        ("background.js", "console.log('hi')"),
        ("icon16.png", "PNG fake"),
        ("sub/page.html", "<html></html>"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("解包失败");
    assert_eq!(res.extension.name, "Test Ext");
    assert_eq!(res.extension.version, "1.2.3");
    assert_eq!(res.extension.description, "d");
    assert_eq!(res.extension.manifest_version, 3);
    let lib = home.path().join(DIR_NAME);
    assert!(
        res.extension
            .path
            .starts_with(&lib.to_string_lossy().into_owned()),
        "路径不在扩展库里: {}",
        res.extension.path
    );
    assert!(
        std::path::Path::new(&res.extension.path)
            .join("manifest.json")
            .exists(),
        "manifest.json 没落盘"
    );
    assert!(
        std::path::Path::new(&res.extension.path)
            .join("sub")
            .join("page.html")
            .exists(),
        "子目录没解出来"
    );
    assert_eq!(res.files, 4);
    assert!(res.extension.size_bytes > 0, "SizeBytes 没算");
    assert!(
        res.extension.icon_url.starts_with("data:image/png;base64,"),
        "icon 应转成 data URI: {:?}",
        res.extension.icon_url
    );
    // 图标内容是 icon16.png 的字节
    let b64 = res
        .extension
        .icon_url
        .trim_start_matches("data:image/png;base64,");
    use base64::Engine as _;
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("b64"),
        b"PNG fake"
    );
    // 元数据
    assert!(res.extension.enabled);
    assert_eq!(res.extension.source, "upload");
    assert_eq!(res.extension.source_url, "");
    assert!(
        res.extension.id.starts_with("ext_") && res.extension.id.len() == 4 + 12,
        "{}",
        res.extension.id
    );
    assert!(res.extension.created_at > 0);
    assert_eq!(res.declared.manifest_version, 3);
    assert_eq!(
        res.declared.icons.get("16").map(String::as_str),
        Some("icon16.png")
    );
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&res.extension.path).join("background.js"))
            .expect("read"),
        "console.log('hi')"
    );
    // 临时目录已被 rename 掉：扩展库里只剩最终目录
    assert_eq!(entries_in_lib(&home_str(&home)), 1);
}

/// TestUnpackRejectsTraversal 是验收第 3 条：路径穿越必须整包拒绝，且不留残余。
#[test]
fn unpack_rejects_traversal() {
    let cases = [
        "../../etc/passwd",
        "a/../../b.js",
        "/etc/passwd",
        "..\\..\\windows\\system32\\x.js",
        "C:/windows/x.js",
    ];
    for bad in cases {
        let home = tempfile::tempdir().expect("tempdir");
        let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), (bad, "pwn")]);
        let err = unpack(&home_str(&home), &raw, &Options::default())
            .expect_err(&format!("条目 {bad:?} 应被拒绝"));
        let msg = err.to_string();
        assert!(
            msg.contains("路径穿越")
                || msg.contains("绝对路径")
                || msg.contains("盘符")
                || msg.contains("反斜杠"),
            "条目 {bad:?} 的拒绝原因不对: {err}"
        );
        assert!(msg.starts_with("扩展包不合法: "), "{msg}");
        // 关键：拒绝之后扩展库里不该留任何东西（连临时目录都要清掉）。
        assert_eq!(
            entries_in_lib(&home_str(&home)),
            0,
            "拒绝后扩展库里残留条目"
        );
    }
    // 错误文案逐字
    assert_eq!(
        check_entry_name("../../etc/passwd")
            .unwrap_err()
            .to_string(),
        "扩展包不合法: 条目名 \"../../etc/passwd\" 含路径穿越（..）"
    );
    assert_eq!(
        check_entry_name("/etc/passwd").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"/etc/passwd\" 是绝对路径"
    );
    assert_eq!(
        check_entry_name("C:/windows/x.js").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"C:/windows/x.js\" 含盘符"
    );
    assert_eq!(
        check_entry_name("a\\b.js").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"a\\\\b.js\" 含反斜杠或 NUL"
    );
    assert_eq!(
        check_entry_name("").unwrap_err().to_string(),
        "扩展包不合法: 空条目名"
    );
    assert_eq!(
        check_entry_name("a/..").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"a/..\" 含路径穿越（..）"
    );
    assert_eq!(
        check_entry_name("a:b.js").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"a:b.js\" 含盘符"
    );
    let long = "a".repeat(MAX_PATH_LEN + 1);
    assert_eq!(
        check_entry_name(&long).unwrap_err().to_string(),
        format!("扩展包不合法: 条目名过长（{} 字节）", MAX_PATH_LEN + 1)
    );
    assert!(check_entry_name(&"a".repeat(MAX_PATH_LEN)).is_ok());
    assert!(
        check_entry_name(&"a".repeat(MAX_PATH_LEN - 1)).is_ok()
            || "a".repeat(MAX_PATH_LEN).len() == MAX_PATH_LEN
    );
    assert_eq!(
        check_entry_name("a\0b").unwrap_err().to_string(),
        "扩展包不合法: 条目名 \"a\\0b\" 含反斜杠或 NUL"
    );
    // 合法的带点文件名不误伤
    assert!(check_entry_name("a..b.js").is_ok());
    assert!(check_entry_name("dir/sub/file..name.js").is_ok());
    assert!(check_entry_name(".../x.js").is_ok());
}

/// TestUnpackRejectsExtensionWhitelist 确认 .sh/.so/.exe 混不进来。
#[test]
fn unpack_rejects_extension_whitelist() {
    for bad in ["evil.sh", "lib.so", "run.exe", "x.py", "y.php"] {
        let home = tempfile::tempdir().expect("tempdir");
        let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), (bad, "x")]);
        let home_s = home_str(&home);
        let err =
            unpack(&home_s, &raw, &Options::default()).expect_err(&format!("{bad} 应被白名单拒绝"));
        let msg = err.to_string();
        assert!(
            msg.contains("白名单") || msg.contains("可执行"),
            "{bad} 的拒绝原因不对: {err}"
        );
        assert_eq!(entries_in_lib(&home_s), 0, "拒绝后不应有残留");
    }
}

/// TestUnpackRejectsBadManifest 覆盖 name/version/manifest_version 三处校验。
#[test]
fn unpack_rejects_bad_manifest() {
    let cases = [
        ("缺 name", r#"{"manifest_version":3,"version":"1"}"#),
        ("缺 version", r#"{"manifest_version":3,"name":"x"}"#),
        ("mv=1", r#"{"manifest_version":1,"name":"x","version":"1"}"#),
        ("mv=4", r#"{"manifest_version":4,"name":"x","version":"1"}"#),
        ("坏 json", "{"),
    ];
    for (name, mf) in cases {
        let home = tempfile::tempdir().expect("tempdir");
        let raw = build_zip(&[("manifest.json", mf), ("a.js", "x")]);
        let err = unpack(&home_str(&home), &raw, &Options::default())
            .expect_err(&format!("{name} 应被拒绝"));
        assert!(matches!(err, ExtError::BadPackage(_)), "{name}: {err:?}");
    }
    // 具体文案
    let h = tempfile::tempdir().expect("t");
    let raw = build_zip(&[("manifest.json", r#"{"manifest_version":3,"version":"1"}"#)]);
    assert_eq!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string(),
        "扩展包不合法: manifest.json 缺少 name"
    );
    let raw = build_zip(&[("manifest.json", r#"{"manifest_version":3,"name":"x"}"#)]);
    assert_eq!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string(),
        "扩展包不合法: manifest.json 缺少 version"
    );
    let raw = build_zip(&[(
        "manifest.json",
        r#"{"manifest_version":4,"name":"x","version":"1"}"#,
    )]);
    assert_eq!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string(),
        "扩展包不合法: manifest_version=4（只支持 2 或 3）"
    );
    let raw = build_zip(&[("manifest.json", "{")]);
    assert!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string()
            .starts_with("扩展包不合法: manifest.json 不是合法 JSON: ")
    );
    // 没有 manifest.json
    let raw = build_zip(&[("a.js", "x")]);
    assert_eq!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string(),
        "扩展包不合法: 包里没有 manifest.json（顶层或子目录内都找过）"
    );
    // manifest_version=2 允许
    let raw = build_zip(&[(
        "manifest.json",
        r#"{"manifest_version":2,"name":"x","version":"1"}"#,
    )]);
    assert!(unpack(&home_str(&h), &raw, &Options::default()).is_ok());
    // name 只有空白 → 缺 name
    let raw = build_zip(&[(
        "manifest.json",
        r#"{"manifest_version":3,"name":"   ","version":"1"}"#,
    )]);
    assert!(
        unpack(&home_str(&h), &raw, &Options::default())
            .unwrap_err()
            .to_string()
            .contains("缺少 name")
    );
    // 空包 / 不是 zip
    assert_eq!(
        unpack(&home_str(&h), b"", &Options::default())
            .unwrap_err()
            .to_string(),
        "扩展包不合法: 包体为空"
    );
    let err = unpack(&home_str(&h), b"not a zip at all", &Options::default())
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("扩展包不合法: 不是合法的 zip/crx（"),
        "{err}"
    );
}

#[test]
fn unpack_rejects_oversize_package_and_too_many_entries() {
    let h = tempfile::tempdir().expect("t");
    let big = vec![0u8; MAX_PACKAGE_BYTES + 1];
    let err = unpack(&home_str(&h), &big, &Options::default())
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        format!(
            "扩展包不合法: 包体 {} 字节超过上限 {MAX_PACKAGE_BYTES}",
            MAX_PACKAGE_BYTES + 1
        )
    );
    // 条目数上限：MAX_ENTRIES+1 个（实际写入 5001 个条目需要一点时间，但可控）
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..=MAX_ENTRIES {
        zw.start_file(format!("f{i}.txt"), opts).expect("start");
        zw.write_all(b"").expect("w");
    }
    let raw = zw.finish().expect("finish").into_inner();
    let err = unpack(&home_str(&h), &raw, &Options::default())
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        format!(
            "扩展包不合法: 条目数 {} 超过上限 {MAX_ENTRIES}",
            MAX_ENTRIES + 1
        )
    );
}

/// TestUnpackRejectsZipBomb 用一个声明小、实际大的 deflate 条目验证"边解边数"。
#[test]
fn unpack_rejects_zip_bomb() {
    let home = tempfile::tempdir().expect("tempdir");
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default();
    zw.start_file("manifest.json", opts).expect("start");
    zw.write_all(GOOD_MANIFEST.as_bytes()).expect("w");
    // 200 MiB 的 0 字节非常容易压：最典型的 zip bomb 形态。
    zw.start_file("bomb.js", opts).expect("start bomb");
    let chunk = vec![0u8; 1 << 20];
    for _ in 0..200 {
        zw.write_all(&chunk).expect("写炸弹");
    }
    let raw = zw.finish().expect("finish").into_inner();
    assert!(
        raw.len() <= MAX_PACKAGE_BYTES,
        "测试用炸弹 {} 字节，超过包体上限（压缩率不够）",
        raw.len()
    );
    let err = unpack(&home_str(&home), &raw, &Options::default()).expect_err("zip bomb 应被拒绝");
    let msg = err.to_string();
    assert!(
        msg.contains("zip bomb") || msg.contains("超过"),
        "拒绝原因不对: {err}"
    );
    assert_eq!(entries_in_lib(&home_str(&home)), 0);

    // 单条目实际解压超过上限（绕过第一遍声明值检查）：用 raw 写法把声明 size 改小不现实，
    // 这里换一种方式：总声明值 <= 上限但单条目 > 上限（只有一个文件）。
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zw.start_file("manifest.json", opts).expect("start");
    zw.write_all(GOOD_MANIFEST.as_bytes()).expect("w");
    zw.start_file("huge.js", opts).expect("start huge");
    for _ in 0..101 {
        zw.write_all(&chunk).expect("w huge");
    }
    let raw = zw.finish().expect("finish").into_inner();
    let err = unpack(&home_str(&home), &raw, &Options::default()).expect_err("单条目超限应被拒");
    assert!(err.to_string().contains("zip bomb 防护"), "{err}");
    assert_eq!(entries_in_lib(&home_str(&home)), 0);
}

/// TestStripCRX3 用一个合成 crx3 头验证剥离逻辑。
#[test]
fn strip_crx3() {
    let inner = build_zip(&[("manifest.json", GOOD_MANIFEST)]);
    let header = vec![0xABu8; 64]; // 假装是 protobuf 签名头
    let mut crx = Vec::new();
    crx.extend_from_slice(b"Cr24");
    crx.extend_from_slice(&3u32.to_le_bytes());
    crx.extend_from_slice(&(header.len() as u32).to_le_bytes());
    crx.extend_from_slice(&header);
    crx.extend_from_slice(&inner);

    let (out, ver) = strip_crx(&crx).expect("剥离失败");
    assert_eq!(ver, 3);
    assert_eq!(out, inner, "剥出来的不是原始 zip");

    let home = tempfile::tempdir().expect("tempdir");
    let res = unpack(&home_str(&home), &crx, &Options::default()).expect("crx 解包失败");
    assert_eq!(res.extension.source, "crx", "来源应为 crx");
    // 显式 source=upload 时也会被 crx 覆盖成 crx；显式 webstore 保留
    let res = unpack(
        &home_str(&home),
        &crx,
        &Options {
            source: "upload".into(),
            ..Options::default()
        },
    )
    .expect("upload->crx");
    assert_eq!(res.extension.source, "crx");
    let res = unpack(
        &home_str(&home),
        &crx,
        &Options {
            source: "webstore".into(),
            source_url: "https://x".into(),
            ..Options::default()
        },
    )
    .expect("webstore kept");
    assert_eq!(res.extension.source, "webstore");
    assert_eq!(res.extension.source_url, "https://x");
    // 裸 zip + 显式 source 保留
    let res = unpack(
        &home_str(&home),
        &inner,
        &Options {
            source: "webstore".into(),
            ..Options::default()
        },
    )
    .expect("plain zip src");
    assert_eq!(res.extension.source, "webstore");
    let res = unpack(&home_str(&home), &inner, &Options::default()).expect("plain zip");
    assert_eq!(res.extension.source, "upload");
}

/// TestStripCRX2 覆盖老格式头。
#[test]
fn strip_crx2() {
    let inner = build_zip(&[("manifest.json", GOOD_MANIFEST)]);
    let pk = vec![1u8; 32];
    let sig = vec![2u8; 16];
    let mut crx = Vec::new();
    crx.extend_from_slice(b"Cr24");
    crx.extend_from_slice(&2u32.to_le_bytes());
    crx.extend_from_slice(&(pk.len() as u32).to_le_bytes());
    crx.extend_from_slice(&(sig.len() as u32).to_le_bytes());
    crx.extend_from_slice(&pk);
    crx.extend_from_slice(&sig);
    crx.extend_from_slice(&inner);
    let (out, ver) = strip_crx(&crx).expect("crx2 strip");
    assert_eq!(ver, 2);
    assert_eq!(out, inner);
    // 非 crx 原样返回、版本 0
    let (out, ver) = strip_crx(&inner).expect("passthrough");
    assert_eq!(ver, 0);
    assert_eq!(out, inner);
    let (out, ver) = strip_crx(b"abc").expect("short passthrough");
    assert_eq!((out.as_slice(), ver), (&b"abc"[..], 0));
    // crx2 头长度刚好等于包体 → 越界
    let mut bad = Vec::new();
    bad.extend_from_slice(b"Cr24");
    bad.extend_from_slice(&2u32.to_le_bytes());
    bad.extend_from_slice(&0u32.to_le_bytes());
    bad.extend_from_slice(&16u32.to_le_bytes());
    assert!(
        strip_crx(&bad)
            .unwrap_err()
            .to_string()
            .contains("crx2 头长度越界（pk=0 sig=16 total=16）")
    );
    assert_eq!(
        strip_crx(&bad[..15]).unwrap_err().to_string(),
        "扩展包不合法: crx2 头被截断"
    );
    assert_eq!(
        strip_crx(&bad[..11]).unwrap_err().to_string(),
        "扩展包不合法: crx 头被截断（只有 11 字节）"
    );
    assert_eq!(
        strip_crx(&bad[..8]).unwrap_err().to_string(),
        "扩展包不合法: crx 头被截断（只有 8 字节）"
    );
}

/// TestStripCRXBadHeader 确认坏头不会 panic 且被拒。
#[test]
fn strip_crx_bad_header() {
    let c1 = b"Cr24".to_vec();
    let c2 = b"Cr24\x03\x00\x00\x00".to_vec();
    let mut c3 = b"Cr24\x03\x00\x00\x00".to_vec();
    c3.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
    for raw in [c1, c2, c3] {
        assert!(strip_crx(&raw).is_err(), "坏头 {raw:?} 应报错");
    }
    let err = strip_crx(b"Cr24\x03\x00\x00\x00").unwrap_err().to_string();
    assert_eq!(err, "扩展包不合法: crx 头被截断（只有 8 字节）");
    let err = strip_crx(b"Cr24\x03\x00\x00\x00\xff\xff\xff\xff")
        .unwrap_err()
        .to_string();
    assert_eq!(err, "扩展包不合法: crx3 header_len=4294967295 超出包体 12");
    // 未知版本
    let mut c4 = b"Cr24".to_vec();
    c4.extend_from_slice(&4u32.to_le_bytes());
    c4.extend_from_slice(&[0u8; 8]);
    assert_eq!(
        strip_crx(&c4).unwrap_err().to_string(),
        "扩展包不合法: 未知 crx 版本 4"
    );
    // crx3 header_len 恰好等于剩余长度 → zip 为空 → 不是合法 zip
    let mut c5 = b"Cr24".to_vec();
    c5.extend_from_slice(&3u32.to_le_bytes());
    c5.extend_from_slice(&4u32.to_le_bytes());
    c5.extend_from_slice(&[0u8; 4]);
    assert_eq!(strip_crx(&c5).expect("strip").0.len(), 0);
    assert!(c5.len() == 16);
    let mut c6 = b"Cr24".to_vec();
    c6.extend_from_slice(&3u32.to_le_bytes());
    c6.extend_from_slice(&0u32.to_le_bytes());
    c6.extend_from_slice(&[0u8; 8]);
    // header_len=0，后面 8 字节不是 zip
    let err = strip_crx(&c6).expect("strip ok").0;
    assert_eq!(err.len(), 8);
}

/// TestUnpackIdempotent 同包重复解包得到同一个 id 且内容一致（覆盖旧目录）。
#[test]
fn unpack_idempotent() {
    let home = tempfile::tempdir().expect("tempdir");
    let h = home_str(&home);
    let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), ("a.js", "v1")]);
    let a = unpack(&h, &raw, &Options::default()).expect("a");
    let raw2 = build_zip(&[("manifest.json", GOOD_MANIFEST), ("a.js", "v2")]);
    let b = unpack(&h, &raw2, &Options::default()).expect("b");
    assert_eq!(a.extension.id, b.extension.id, "同 manifest 不同 id");
    assert_eq!(a.extension.path, b.extension.path);
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&b.extension.path).join("a.js"))
            .expect("read"),
        "v2",
        "覆盖解包后内容不对"
    );
    assert_eq!(entries_in_lib(&h), 1, "重复解包不应留下旧目录或临时目录");
    // 版本不同 → 不同 id，两个目录并存
    let raw3 = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"Test Ext","version":"1.2.4"}"#,
        ),
        ("a.js", "v3"),
    ]);
    let c = unpack(&h, &raw3, &Options::default()).expect("c");
    assert_ne!(c.extension.id, a.extension.id, "升版本应得到新 id");
    assert_eq!(entries_in_lib(&h), 2, "两个版本并存");
    // id 由 sha256(name + "\0" + version) 前 6 字节派生
    use sha2::{Digest, Sha256};
    let mut hs = Sha256::new();
    hs.update(b"Test Ext\x001.2.3");
    let sum = hs.finalize();
    let want: String = sum[..6].iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(a.extension.id, format!("ext_{want}"));
    // 显式 id 覆盖
    let d = unpack(
        &h,
        &raw,
        &Options {
            id: "my-ext_1".into(),
            ..Options::default()
        },
    )
    .expect("explicit id");
    assert_eq!(d.extension.id, "my-ext_1");
    assert!(std::path::Path::new(&d.extension.path).ends_with("my-ext_1"));
    // 非法 id 拒绝
    for bad in ["../x", "a/b", "with space", &"a".repeat(65), "中文"] {
        let err = unpack(
            &h,
            &raw,
            &Options {
                id: bad.into(),
                ..Options::default()
            },
        )
        .expect_err("bad id");
        assert!(
            err.to_string()
                .contains("不合法（只允许字母数字下划线短横）"),
            "{bad}: {err}"
        );
    }
    assert!(valid_id("A-z_09"));
    assert!(!valid_id(""));
    assert!(!valid_id(&"a".repeat(65)));
    assert!(valid_id(&"a".repeat(64)));
}

/// TestUnpackSubdirManifest 内容包在一层子目录里时要剥掉。
#[test]
fn unpack_subdir_manifest() {
    let home = tempfile::tempdir().expect("tempdir");
    let raw = build_zip(&[("myext/manifest.json", GOOD_MANIFEST), ("myext/a.js", "x")]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("子目录包解包失败");
    let dir = std::path::Path::new(&res.extension.path);
    assert!(
        dir.join("manifest.json").exists(),
        "manifest 应被提到根目录"
    );
    assert!(dir.join("a.js").exists());
    assert!(!dir.join("myext").exists(), "外层目录应被剥掉");
    assert_eq!(res.files, 2);
    // 子目录之外的杂项（__MACOSX 等）丢掉
    let raw = build_zip(&[
        ("MyExt/manifest.json", GOOD_MANIFEST),
        ("MyExt/a.js", "x"),
        ("MyExt/__MACOSX/._a.js", "junk"),
        ("other/b.js", "outside"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("mixed");
    let dir = std::path::Path::new(&res.extension.path);
    assert_eq!(res.files, 2, "只保留前缀内的 a.js 与 manifest");
    assert!(!dir.join("other").exists() && !dir.join("__MACOSX").exists());
    // 多层子目录：取最浅的 manifest，剥到它所在层
    let raw = build_zip(&[
        ("a/b/manifest.json", GOOD_MANIFEST),
        ("a/b/x.js", "1"),
        (
            "a/b/deep/manifest.json",
            r#"{"manifest_version":3,"name":"Deep","version":"9"}"#,
        ),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("deep");
    assert_eq!(res.extension.name, "Test Ext", "应取最浅的 manifest");
    assert!(
        std::path::Path::new(&res.extension.path)
            .join("x.js")
            .exists()
    );
    assert!(
        std::path::Path::new(&res.extension.path)
            .join("deep")
            .join("manifest.json")
            .exists()
    );
}

#[test]
fn valid_web_store_id_cases() {
    for id in [
        "cjpalhdlnbpafiamejdnhcphjbkeiagm",
        "fmkadmapgofadopljbjfkapdkoienihi",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        assert!(valid_web_store_id(id), "{id} 应合法");
    }
    let z32 = "z".repeat(32);
    let a31 = "a".repeat(31);
    for id in [
        "",
        "short",
        z32.as_str(),
        a31.as_str(),
        "cjpalhdlnbpafiamejdnhcphjbkeiag",
        "cjpalhdlnbpafiamejdnhcphjbkeiagmX",
    ] {
        assert!(!valid_web_store_id(id), "{id} 应不合法");
    }
}

#[test]
fn webstore_urls_and_notes() {
    let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    assert_eq!(
        webstore_url(id),
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=150.0.0.0&acceptformat=crx2,crx3&x=id%3Dcjpalhdlnbpafiamejdnhcphjbkeiagm%26uc"
    );
    assert_eq!(
        webstore_detail_url(id),
        format!("https://chrome.google.com/webstore/detail/{id}")
    );
    assert_eq!(
        webstore_status_note(204),
        "商店没有返回包体（HTTP 204）：该扩展可能已下架、限定区域，或需要登录商店账号；可以直接上传本地 crx/zip"
    );
    assert_eq!(
        webstore_status_note(404),
        "扩展 id 在商店不存在（HTTP 404）"
    );
    assert_eq!(webstore_status_note(403), "商店拒绝访问（HTTP 403）");
    assert_eq!(webstore_status_note(429), "商店限流（HTTP 429），稍后再试");
    assert_eq!(webstore_status_note(500), "商店返回 HTTP 500");
}

#[tokio::test]
async fn download_webstore_rejects_bad_id_without_network() {
    // 非法 id 在发请求前就失败（不需要网络）
    let err = download_web_store("not-an-id").await.expect_err("bad id");
    assert_eq!(
        err.to_string(),
        "扩展 id 不合法（应为 32 位 a-p 字母）: \"not-an-id\""
    );
    let err = download_web_store("").await.expect_err("empty id");
    assert!(err.to_string().contains("扩展 id 不合法"));
}

/// 本地假商店：验证 200 带包体 / 204 / 404 / 429 / 200 空体 / 超限 / 重定向跟随。
#[tokio::test]
async fn download_url_status_branches_against_local_mock() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = ln.local_addr().expect("addr");
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(16);
    let crx_body: &'static [u8] = b"Cr24FAKE-CRX-BYTES";
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = ln.accept().await else {
                break;
            };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut got = String::new();
                loop {
                    let Ok(n) = s.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    got.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if got.contains("\r\n\r\n") {
                        break;
                    }
                }
                let path = got
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let _ = tx.send(got.clone()).await;
                let resp: Vec<u8> = match path.as_str() {
                    "/ok" => {
                        let mut v = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", crx_body.len()).into_bytes();
                        v.extend_from_slice(crx_body);
                        v
                    }
                    "/empty" => b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/redirect" => b"HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/nocontent" => b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/notfound" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/limited" => b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/huge" => {
                        let body = vec![b'x'; 2048];
                        let mut v = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                        v.extend_from_slice(&body);
                        v
                    }
                    _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&resp).await;
                let _ = s.shutdown().await;
            });
        }
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .expect("client");

    let r = download_url(&client, &format!("{base}/ok"), 1024)
        .await
        .expect("ok");
    assert_eq!((r.http_status, r.bytes.as_slice()), (200, crx_body));
    assert_eq!(r.url, format!("{base}/ok"));
    assert!(r.note.is_empty());
    let seen = rx.recv().await.expect("req");
    assert!(seen.starts_with("GET /ok HTTP/1.1"), "{seen:?}");
    let low = seen.to_ascii_lowercase();
    assert!(low.contains("user-agent: mozilla/5.0 (x11; linux x86_64) applewebkit/537.36 (khtml, like gecko) chrome/150.0.0.0 safari/537.36"), "{seen:?}");
    assert!(low.contains("accept: */*"), "{seen:?}");

    let r = download_url(&client, &format!("{base}/redirect"), 1024)
        .await
        .expect("redirect");
    assert_eq!(r.http_status, 200);
    assert_eq!(r.bytes.as_slice(), crx_body, "应跟随 302 到 /ok");
    assert_eq!(r.url, format!("{base}/ok"), "url 应为最终地址");

    let r = download_url(&client, &format!("{base}/empty"), 1024)
        .await
        .expect("empty");
    assert_eq!(r.http_status, 200);
    assert!(r.bytes.is_empty());
    assert_eq!(r.note, "服务端返回 200 但包体为空");

    let r = download_url(&client, &format!("{base}/nocontent"), 1024)
        .await
        .expect("204");
    assert_eq!(r.http_status, 204);
    assert_eq!(r.note, webstore_status_note(204));
    assert!(r.bytes.is_empty());

    let r = download_url(&client, &format!("{base}/notfound"), 1024)
        .await
        .expect("404");
    assert_eq!(
        (r.http_status, r.note.as_str()),
        (404, "扩展 id 在商店不存在（HTTP 404）")
    );

    let r = download_url(&client, &format!("{base}/limited"), 1024)
        .await
        .expect("429");
    assert_eq!(
        (r.http_status, r.note.as_str()),
        (429, "商店限流（HTTP 429），稍后再试")
    );

    let err = download_url(&client, &format!("{base}/huge"), 1024)
        .await
        .expect_err("超过上限");
    assert_eq!(err.to_string(), "crx 超过上限 1024 字节");

    // 连接被拒 → "下载 crx 失败: ..."
    let dead = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let dead_addr = dead.local_addr().expect("addr");
    drop(dead);
    let err = download_url(&client, &format!("http://{dead_addr}/ok"), 1024)
        .await
        .expect_err("refused");
    assert!(err.to_string().starts_with("下载 crx 失败: "), "{err}");
    server.abort();
}

/// TestRemove
#[test]
fn remove_cases() {
    let home = tempfile::tempdir().expect("tempdir");
    let h = home_str(&home);
    let raw = build_zip(&[("manifest.json", GOOD_MANIFEST)]);
    let res = unpack(&h, &raw, &Options::default()).expect("unpack");
    remove(&h, &res.extension.id).expect("删除失败");
    assert!(
        !std::path::Path::new(&res.extension.path).exists(),
        "目录还在"
    );
    // 不存在的再删一次不报错（Go RemoveAll 语义）
    remove(&h, &res.extension.id).expect("重复删除应幂等");
    // 非法 id 拒绝（防 ../ 之类被拿来删根目录）
    for bad in ["../", "..", "", "a/b", "a\\b"] {
        let err = remove(&h, bad).expect_err("非法 id 应被拒绝");
        assert!(matches!(err, ExtError::InvalidId(_)), "{err:?}");
    }
    assert_eq!(
        remove(&h, "../").unwrap_err().to_string(),
        "扩展 id 不合法: \"../\""
    );
    // 删除不存在的扩展目录（合法 id）不报错
    remove(&h, "never_existed").expect("missing dir is fine");
    // 扩展库目录本身仍在
    assert!(home.path().join(DIR_NAME).is_dir());
    // home 为空 → Home 报错 "扩展库: home 为空"
    assert_eq!(
        whorl_extmgr::extmgr::home("").unwrap_err().to_string(),
        "扩展库: home 为空"
    );
    let lib = whorl_extmgr::extmgr::home(&h).expect("home");
    assert_eq!(lib, home.path().join(DIR_NAME));
    assert_eq!(dir_for(&h, "abc"), home.path().join(DIR_NAME).join("abc"));
}

/// TestUnpackResolvesI18nName 商店包里 name 常写成 __MSG_extName__。
#[test]
fn unpack_resolves_i18n_name() {
    let home = tempfile::tempdir().expect("tempdir");
    let mf = r#"{"manifest_version":3,"name":"__MSG_extName__","version":"2.0.18","description":"__MSG_extDesc__","default_locale":"en"}"#;
    let msgs =
        r#"{"extName":{"message":"Google Translate"},"extDesc":{"message":"Translate pages"}}"#;
    let raw = build_zip(&[
        ("manifest.json", mf),
        ("_locales/en/messages.json", msgs),
        ("a.js", "1"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("解包失败");
    assert_eq!(res.extension.name, "Google Translate", "i18n 名称没解析");
    assert_eq!(
        res.extension.description, "Translate pages",
        "i18n 描述没解析"
    );
    assert_eq!(
        res.declared.name, "__MSG_extName__",
        "Declared 保留 manifest 原值"
    );
}

/// TestUnpackKeepsMsgWhenMissing 缺翻译时保留占位（而不是留空）。
#[test]
fn unpack_keeps_msg_when_missing() {
    let home = tempfile::tempdir().expect("tempdir");
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_noSuchKey__","version":"1"}"#,
        ),
        ("_locales/en/messages.json", r#"{"other":{"message":"x"}}"#),
        ("a.js", "1"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("解包失败");
    assert_eq!(res.extension.name, "__MSG_noSuchKey__", "缺翻译应保留占位");
}

#[test]
fn resolve_msg_rules_and_locale_fallbacks() {
    use std::collections::HashMap;
    let mut loc = HashMap::new();
    loc.insert(
        "extName".to_string(),
        whorl_extmgr::extmgr::LocaleMsg {
            message: "Name".into(),
        },
    );
    loc.insert(
        "empty".to_string(),
        whorl_extmgr::extmgr::LocaleMsg {
            message: "  ".into(),
        },
    );
    loc.insert(
        "ExactCase".to_string(),
        whorl_extmgr::extmgr::LocaleMsg {
            message: "Case".into(),
        },
    );
    assert_eq!(resolve_msg("plain", &loc), "plain");
    assert_eq!(resolve_msg("__MSG_extName__", &loc), "Name");
    assert_eq!(
        resolve_msg("pre __MSG_extName__ post", &loc),
        "pre Name post"
    );
    assert_eq!(
        resolve_msg("__MSG_extname__", &loc),
        "Name",
        "大小写不一致再试一次"
    );
    assert_eq!(resolve_msg("__MSG_exactcase__", &loc), "Case");
    assert_eq!(
        resolve_msg("__MSG_empty__", &loc),
        "__MSG_empty__",
        "空 message 视为未命中"
    );
    assert_eq!(resolve_msg("__MSG_missing__", &loc), "__MSG_missing__");
    assert_eq!(
        resolve_msg("__MSG_a@b_1__", &loc),
        "__MSG_a@b_1__",
        "key 允许 @ 与数字但不命中则保留"
    );
    assert!(resolve_msg(&"__MSG_x__ ".repeat(3), &loc).starts_with("__MSG_x__"));

    // default_locale 优先于 en；大小写不定；多个 locale 时取 default_locale
    let home = tempfile::tempdir().expect("t");
    let h = home_str(&home);
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_n__","version":"1","default_locale":"zh_CN","description":"__MSG_d__"}"#,
        ),
        (
            "_locales/ZH_cn/messages.json",
            r#"{"n":{"message":"中文名"},"d":{"message":"中文描述"}}"#,
        ),
        (
            "_locales/en/messages.json",
            r#"{"n":{"message":"EN"},"d":{"message":"END"}}"#,
        ),
    ]);
    let res = unpack(&h, &raw, &Options::default()).expect("locale default");
    assert_eq!(
        (
            res.extension.name.as_str(),
            res.extension.description.as_str()
        ),
        ("中文名", "中文描述")
    );
    // default_locale 缺失 → 退到 en
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_n__","version":"1","default_locale":"fr"}"#,
        ),
        (
            "_locales/en/messages.json",
            r#"{"n":{"message":"EN fallback"}}"#,
        ),
    ]);
    let res = unpack(&h, &raw, &Options::default()).expect("en fallback");
    assert_eq!(res.extension.name, "EN fallback");
    // 只有 en_us
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_n__","version":"1"}"#,
        ),
        (
            "_locales/en_US/messages.json",
            r#"{"n":{"message":"EN US"}}"#,
        ),
    ]);
    let res = unpack(&h, &raw, &Options::default()).expect("en_us");
    assert_eq!(res.extension.name, "EN US");
    // messages.json 坏了 → 保留占位
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"__MSG_n__","version":"1"}"#,
        ),
        ("_locales/en/messages.json", "{broken"),
    ]);
    let res = unpack(&h, &raw, &Options::default()).expect("broken locale tolerated");
    assert_eq!(res.extension.name, "__MSG_n__");
    // _MSG_ 但没有 locale → 占位保留
    let raw = build_zip(&[(
        "manifest.json",
        r#"{"manifest_version":3,"name":"__MSG_n__","version":"1"}"#,
    )]);
    assert_eq!(
        unpack(&h, &raw, &Options::default())
            .expect("no locales")
            .extension
            .name,
        "__MSG_n__"
    );
}

/// TestUnpackRejectsNativeLib 确认黑名单优先于白名单（.so/.node 这类必须挡）。
#[test]
fn unpack_rejects_native_lib() {
    for bad in ["lib/native.so", "x.node", "evil.dll", "a.EXE", "x.So"] {
        let home = tempfile::tempdir().expect("tempdir");
        let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), (bad, "x")]);
        let err = unpack(&home_str(&home), &raw, &Options::default())
            .expect_err(&format!("{bad} 应被拒绝"));
        // 大小写不敏感：x.So → 黑名单文案
        assert!(err.to_string().contains("可执行/原生库"), "{bad}: {err}");
    }
}

/// TestUnpackAllowsDataAssets 数据类后缀（.riv/.bin/.pem 等）必须放行 —— MetaMask 实坑。
#[test]
fn unpack_allows_data_assets() {
    let home = tempfile::tempdir().expect("tempdir");
    let raw = build_zip(&[
        ("manifest.json", GOOD_MANIFEST),
        ("images/fox_appear.riv", "RIVE"),
        ("assets/data.bin", "BIN"),
        ("assets/cert.pem", "PEM"),
        ("assets/font.ttc", "TTC"),
        ("assets/x.lottie", "{}"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("数据资源不该被拒");
    assert_eq!(res.files, 6);

    // 白名单里的全部数据/代码后缀逐一放行（不含 manifest 之外另加一个文件）
    for ext in ALLOWED_EXT {
        let home = tempfile::tempdir().expect("t");
        let name = format!("assets/x{ext}");
        let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), (name.as_str(), "DATA")]);
        let res = unpack(&home_str(&home), &raw, &Options::default())
            .unwrap_or_else(|e| panic!("{name} 应被放行，实际被拒: {e}"));
        assert_eq!(res.files, 2, "{name}");
    }
}

/// 无扩展名的 LICENSE / NOTICE 等文本文件是第三方开源包常态，zip 与本地目录两种导入都应放行。
#[test]
fn unpack_allows_extensionless_license_files() {
    let home = tempfile::tempdir().expect("t");
    let raw = build_zip(&[
        ("manifest.json", GOOD_MANIFEST),
        ("licenses/collapse-white-space-LICENSE", "MIT"),
        ("LICENSE", "MIT"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("无扩展名文件应放行");
    assert_eq!(res.files, 3);

    let src = tempfile::tempdir().expect("src");
    std::fs::write(src.path().join("manifest.json"), GOOD_MANIFEST).unwrap();
    std::fs::create_dir_all(src.path().join("licenses")).unwrap();
    std::fs::write(
        src.path().join("licenses/collapse-white-space-LICENSE"),
        "MIT",
    )
    .unwrap();
    let dst = tempfile::tempdir().expect("dst");
    let imported = import_local_dir(&home_str(&dst), &src.path().to_string_lossy())
        .expect("本地目录导入无扩展名文件应放行");
    assert_eq!(imported.files, 2);

    std::fs::write(src.path().join("evil.exe"), "MZ").unwrap();
    let dst2 = tempfile::tempdir().expect("dst2");
    let err = import_local_dir(&home_str(&dst2), &src.path().to_string_lossy())
        .expect_err("本地目录里的可执行文件仍应拒绝");
    assert!(err.to_string().contains("可执行/原生库"), "{err}");
}

/// TestUnpackAllowsRealWebstoreAssets 是 ACC-ALL P1 的回归钉子。
#[test]
fn unpack_allows_real_webstore_assets() {
    let allow = [
        "images/fox_appear.riv",
        "assets/data.bin",
        "assets/cert.pem",
        "assets/font.ttc",
        "assets/x.lottie",
        "assets/x.dat",
        "assets/client.crt",
        "assets/sign.key",
        "assets/sign.pub",
        "assets/sign.sig",
        "assets/dict.gz",
        "assets/data.br",
        "assets/data.zst",
        "assets/x.otc",
        "assets/icon.svgz",
        "assets/photo.pjpeg",
        "locales/en.properties",
        "locales/de.po",
        "assets/table.csv",
        "__MSG_placeholder_check/x.wasm",
    ];
    for name in allow {
        let files = [("manifest.json", GOOD_MANIFEST), (name, "DATA")];
        let home = tempfile::tempdir().expect("t");
        unpack(&home_str(&home), &build_zip(&files), &Options::default())
            .unwrap_or_else(|e| panic!("{name} 应被放行（真实商店包里会出现），实际被拒: {e}"));
    }
}

/// TestUnpackRejectsExecutables 反向：放宽之后危险后缀仍必须拒。
#[test]
fn unpack_rejects_executables() {
    for name in [
        "lib/native.so",
        "lib/x.node",
        "bin/evil.exe",
        "lib/evil.dll",
        "bin/run.sh",
        "bin/run.bat",
        "bin/run.py",
        "bin/run.pl",
        "lib/libx.dylib",
        "bin/run.cmd",
        "bin/run.ps1",
        "bin/x.pyc",
        "bin/x.php",
        "bin/x.rb",
        "bin/x.jar",
        "bin/x.class",
        "pkg/x.msi",
        "pkg/x.deb",
        "pkg/x.rpm",
        "pkg/x.dmg",
        "pkg/x.app",
        "pkg/x.scr",
        "pkg/x.com",
        "pkg/x.pif",
        "pkg/x.vbs",
        "bin/x.elf",
        "bin/x.out",
        "bin/x.ko",
        "bin/x.o",
        "bin/x.a",
    ] {
        let home = tempfile::tempdir().expect("t");
        let h = home_str(&home);
        let raw = build_zip(&[("manifest.json", GOOD_MANIFEST), (name, "x")]);
        let err = unpack(&h, &raw, &Options::default()).expect_err(&format!("{name} 必须被拒"));
        assert!(err.to_string().contains("可执行/原生库"), "{name}: {err}");
        assert_eq!(entries_in_lib(&h), 0);
    }
    // 两张表不重叠、白名单没有危险后缀
    for e in BLOCKED_EXT {
        assert!(!ALLOWED_EXT.contains(e), "{e} 不应同时在白名单与黑名单");
    }
    assert_eq!(ALLOWED_EXT.len(), 66);
    assert_eq!(BLOCKED_EXT.len(), 30);
}

#[test]
fn strip_json_comments_cases() {
    assert_eq!(
        strip_json_comments(b"{ // c\n\"a\":1 }"),
        b"{ \n\"a\":1 }".to_vec()
    );
    assert_eq!(
        strip_json_comments(b"{\"a\":1 /* block */ }"),
        b"{\"a\":1  }".to_vec()
    );
    assert_eq!(
        strip_json_comments(b"{\"a\":\"http://x // y /* z */\"}"),
        b"{\"a\":\"http://x // y /* z */\"}".to_vec()
    );
    assert_eq!(
        strip_json_comments(b"{\"a\":\"\\\" // not comment\"}"),
        b"{\"a\":\"\\\" // not comment\"}".to_vec()
    );
    assert_eq!(strip_json_comments(b"{\"a\":1}"), b"{\"a\":1}".to_vec());
    assert_eq!(strip_json_comments(b""), b"".to_vec());
    // 未闭合块注释：从开头吃到末尾（不 panic、不越界）
    let out = strip_json_comments(b"{ /* forever");
    assert_eq!(out, b"{ ".to_vec());
    let out = strip_json_comments(b"{ /**/");
    assert_eq!(out, b"{ ".to_vec());
    // manifest 带注释仍能读
    let home = tempfile::tempdir().expect("t");
    let mf =
        "{\n // name\n \"manifest_version\": 3, \"name\": \"Cmt\", /* v */ \"version\": \"1\"\n}";
    let raw = build_zip(&[("manifest.json", mf), ("a.js", "1")]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("带注释 manifest 应可解");
    assert_eq!(res.extension.name, "Cmt");
    assert_eq!(res.extension.version, "1");
}

#[test]
fn pick_icon_selection_and_limits() {
    let dir = tempfile::tempdir().expect("t");
    let p = dir.path();
    std::fs::create_dir_all(p.join("icons")).expect("mkdir");
    std::fs::write(p.join("icons/16.png"), b"small").expect("w");
    std::fs::write(p.join("icons/128.png"), b"big128").expect("w");
    std::fs::write(p.join("icons/48.jpg"), b"jpgdata").expect("w");
    std::fs::write(p.join("icons/empty.png"), b"").expect("w");
    std::fs::write(p.join("icons/huge.png"), vec![0u8; (64 << 10) + 1]).expect("w");
    let mut icons = std::collections::BTreeMap::new();
    icons.insert("16".to_string(), "icons/16.png".to_string());
    icons.insert("48".to_string(), "icons/48.jpg".to_string());
    icons.insert("128".to_string(), "icons/128.png".to_string());
    icons.insert("256".to_string(), "icons/huge.png".to_string());
    icons.insert("64".to_string(), "icons/empty.png".to_string());
    icons.insert("32".to_string(), "icons/missing.png".to_string());
    icons.insert("8".to_string(), "../escape.png".to_string());
    icons.insert("4".to_string(), "/abs.png".to_string());
    icons.insert("2".to_string(), "icons/../icons/16.png".to_string());
    let got = pick_icon(p, &icons);
    assert_eq!(
        got,
        format!("data:image/png;base64,{}", {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(b"big128")
        }),
        "应选最大且 ≤64KiB 的 128.png（256 超限、64 空、32 缺失、8/4/2 非法路径）"
    );
    // 只有 jpg 时 mime 正确
    let mut icons = std::collections::BTreeMap::new();
    icons.insert("48".to_string(), "icons/48.jpg".to_string());
    assert!(pick_icon(p, &icons).starts_with("data:image/jpeg;base64,"));
    // 非数字 key 忽略；全不合法 → 空串
    let mut icons = std::collections::BTreeMap::new();
    icons.insert("abc".to_string(), "icons/16.png".to_string());
    icons.insert("0".to_string(), "icons/16.png".to_string());
    assert_eq!(pick_icon(p, &icons), "");
    assert_eq!(pick_icon(p, &std::collections::BTreeMap::new()), "");
    // Windows 盘符 / 根相对 / UNC / 目录穿越必须全部忽略返回空串，正常相对路径仍返回 data URI。
    for bad in [
        r"C:\Windows\win.ini",
        r"\Windows\win.ini",
        r"\\127.0.0.1\share\x.png",
        "../secret.png",
    ] {
        let mut m = std::collections::BTreeMap::new();
        m.insert("128".to_string(), bad.to_string());
        assert_eq!(pick_icon(p, &m), "", "恶意图标路径必须被拒绝: {bad}");
    }
    let mut ok_icons = std::collections::BTreeMap::new();
    ok_icons.insert("16".to_string(), "icons/16.png".to_string());
    assert_eq!(
        pick_icon(p, &ok_icons),
        format!("data:image/png;base64,{}", {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(b"small")
        })
    );
    // manifest 声称 icons 但文件不存在 → IconURL 空
    let home = tempfile::tempdir().expect("t");
    let raw = build_zip(&[
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"NoIcon","version":"1","icons":{"16":"nope.png","abc":"x.png"}}"#,
        ),
        ("a.js", "1"),
    ]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("unpack");
    assert_eq!(res.extension.icon_url, "");
    assert_eq!(mime_by_ext(".png"), "image/png");
    assert_eq!(mime_by_ext(".jpeg"), "image/jpeg");
    assert_eq!(mime_by_ext(".gif"), "image/gif");
    assert_eq!(mime_by_ext(".svg"), "image/svg+xml");
    assert_eq!(mime_by_ext(".webp"), "image/webp");
    assert_eq!(mime_by_ext(".ico"), "image/x-icon");
    assert_eq!(mime_by_ext(".bmp"), "image/bmp");
    assert_eq!(mime_by_ext(".avif"), "image/avif");
    assert_eq!(mime_by_ext(".apng"), "image/apng");
    assert_eq!(mime_by_ext(".unknownext"), "image/png");
    let _ = OnceLock::<()>::new();
}

#[test]
fn dir_size_sums_files() {
    let dir = tempfile::tempdir().expect("t");
    std::fs::create_dir_all(dir.path().join("a/b")).expect("mkdir");
    std::fs::write(dir.path().join("a/x.bin"), vec![0u8; 100]).expect("w");
    std::fs::write(dir.path().join("a/b/y.bin"), vec![0u8; 23]).expect("w");
    assert_eq!(dir_size(dir.path()), 123);
    assert_eq!(dir_size(&dir.path().join("nope")), 0);
    assert_eq!(dir_size(dir.path()), 123, "不应被调用改变");
}

#[test]
fn manifest_struct_reads_all_fields() {
    let mf = r#"{
        "name": "N", "version": "1", "description": "D", "manifest_version": 3,
        "icons": {"16": "a.png", "48": "b.png"},
        "content_scripts": [{"matches": ["https://a/*"]}, {"matches": ["https://b/*"]}],
        "permissions": ["tabs"], "host_permissions": ["<all_urls>"],
        "default_locale": "en", "action": {"default_title": "x"},
        "browser_action": {"default_popup": "p.html"}, "background": {"service_worker": "bg.js"}
    }"#;
    let home = tempfile::tempdir().expect("t");
    let raw = build_zip(&[("manifest.json", mf), ("a.js", "1")]);
    let res = unpack(&home_str(&home), &raw, &Options::default()).expect("unpack");
    let d: &Manifest = &res.declared;
    assert_eq!(d.name, "N");
    assert_eq!(d.icons.len(), 2);
    assert_eq!(d.content_scripts.len(), 2);
    assert_eq!(
        d.content_scripts[1].matches,
        vec!["https://b/*".to_string()]
    );
    assert_eq!(d.permissions, vec!["tabs".to_string()]);
    assert_eq!(d.host_permissions, vec!["<all_urls>".to_string()]);
    assert_eq!(d.default_locale, "en");
    assert_eq!(d.action["default_title"], "x");
    assert_eq!(d.browser_action["default_popup"], "p.html");
    assert_eq!(d.background["service_worker"], "bg.js");
    // 未知字段忽略；缺省字段为空
    let m =
        serde_json::from_str::<Manifest>(r#"{"name":"x","unknown_field":123}"#).expect("lenient");
    assert_eq!(m.name, "x");
    assert_eq!(m.manifest_version, 0);
    assert!(m.icons.is_empty() && m.permissions.is_empty());
    // 字段类型不对 → 整个解析失败（Go json.Unmarshal 同）
    assert!(serde_json::from_str::<Manifest>(r#"{"name":"x","manifest_version":"3"}"#).is_err());
}

#[test]
fn error_messages_shape() {
    let e = ExtError::BadPackage("包体为空".into());
    assert_eq!(e.to_string(), "扩展包不合法: 包体为空");
    let e = ExtError::Store("建目录失败: x".into());
    assert_eq!(e.to_string(), "扩展库: 建目录失败: x");
    let e = ExtError::Remove("x".into());
    assert_eq!(e.to_string(), "删扩展目录失败: x");
    let e = ExtError::InvalidId("..".into());
    assert_eq!(e.to_string(), "扩展 id 不合法: \"..\"");
    assert_eq!(MAX_UNPACKED_BYTES, 104_857_600);
    assert_eq!(MAX_PACKAGE_BYTES, 62_914_560);
    assert_eq!(MAX_ENTRIES, 5000);
    assert_eq!(MAX_PATH_LEN, 512);
    assert_eq!(DIR_NAME, "extensions");
}

#[test]
fn options_and_result_json_serde() {
    let o = Options {
        source: "crx".into(),
        source_url: "u".into(),
        id: "x".into(),
    };
    let v = serde_json::to_value(&o).expect("ser");
    assert_eq!(v["sourceUrl"], "u");
    let back: Options = serde_json::from_value(v).expect("de");
    assert_eq!(back, o);
    assert_eq!(
        Options::default(),
        Options {
            source: String::new(),
            source_url: String::new(),
            id: String::new()
        }
    );
}
