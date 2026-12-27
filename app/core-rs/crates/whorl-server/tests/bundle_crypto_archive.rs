//! S2 集成测试：`.whorl` 信封加解密与明文 tar.gz 归档/白名单解包安全测试。

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use tar::{EntryType, Header};
use whorl_extctl::CookieItem;
use whorl_model::Window;
use whorl_model::defaults::default_window_fingerprint;
use whorl_server::bundle_archive::{
    BUNDLE_FORMAT, BUNDLE_MANIFEST_VERSION, BUNDLE_TYPES, BundleManifest, MAX_COOKIES_BYTES,
    MAX_ENTRIES, MAX_MANIFEST_BYTES, MAX_SINGLE_FILE, MAX_TOTAL_EXTRACT, OfflineEntry, bundle_type,
    collect_offline_entries, extract_bundle_tar_gz, read_bundle_manifest, select_bundle_types,
    write_bundle_tar_gz,
};
use whorl_server::bundle_crypto::{
    AEAD_AES_256_GCM, BUNDLE_MAGIC, BUNDLE_VERSION, BundleError, KDF_ARGON2ID, MAX_M_KIB,
    MAX_P_COST, MAX_PASSPHRASE_BYTES, MAX_T_COST, MIN_M_KIB, MIN_P_COST, MIN_PASSPHRASE_CHARS,
    MIN_SALT_LEN, MIN_T_COST, NONCE_LEN, decrypt_bundle, encrypt_bundle,
    encrypt_bundle_with_params, parse_header, validate_passphrase,
};
use whorl_server::error::{AppError, codes};

const PASS: &str = "correct-horse-电池";

fn all_types() -> Vec<&'static whorl_server::bundle_archive::BundleType> {
    BUNDLE_TYPES.iter().collect()
}

fn enc(plain: &[u8]) -> Vec<u8> {
    encrypt_bundle_with_params(plain, PASS, MIN_M_KIB, MIN_T_COST, MIN_P_COST).unwrap()
}

fn sample_manifest(win: &Window) -> BundleManifest {
    BundleManifest {
        format: BUNDLE_FORMAT.to_string(),
        version: BUNDLE_MANIFEST_VERSION,
        window: win.clone(),
        proxy: None,
        types: vec!["bookmarks".into(), "cookies".into()],
        skipped: vec!["passwords".into()],
        skipped_reasons: BTreeMap::from([(
            "passwords".into(),
            "Login Data 受系统 os_crypt 保护，跨机加密包不支持明文导出".to_string(),
        )]),
        cookie_count: 1,
        has_browser_data: true,
        generated_at: "2026-12-25T00:00:00Z".to_string(),
        source_os: "windows".to_string(),
        note: "测试包".to_string(),
    }
}

fn sample_cookies() -> Vec<CookieItem> {
    vec![
        CookieItem {
            name: "sid".into(),
            value: "abc123".into(),
            domain: ".example.com".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: Some("Lax".into()),
            expires: Some(1_900_000_000.0),
            host_only: Some(false),
            session: Some(false),
            store_id: Some("0".into()),
            partition_key: Some(json!({"topLevelSite": "https://example.com"})),
        },
        CookieItem {
            name: "tmp".into(),
            value: "session-val".into(),
            domain: "example.com".into(),
            path: "/app".into(),
            secure: false,
            http_only: false,
            same_site: None,
            expires: None,
            host_only: Some(true),
            session: Some(true),
            store_id: Some("1".into()),
            partition_key: None,
        },
    ]
}

fn write_file(path: &Path, data: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, data).unwrap();
}

fn build_profile_fixture(root: &Path) -> PathBuf {
    let p = root.join("src_profile");
    write_file(
        &p.join("Default/Bookmarks"),
        b"{\"roots\":{\"bookmark_bar\":{\"children\":[]}}}",
    );
    write_file(&p.join("Default/Bookmarks.bak"), b"{\"bak\":true}");
    write_file(&p.join("Default/Sessions/Session_123"), b"session-data-1");
    write_file(&p.join("Default/Sessions/Tabs_123"), b"tabs-data-1");
    write_file(
        &p.join("Default/Local Storage/leveldb/000001.ldb"),
        b"local-storage-ldb",
    );
    write_file(
        &p.join("Default/IndexedDB/https_example.com_0.indexeddb.leveldb/000003.log"),
        b"idb-log",
    );
    write_file(&p.join("Default/Session Storage/000001.log"), b"ss-log");
    write_file(&p.join("Default/WebStorage/QuotaManager"), b"quota");
    // 禁止跨机导出的敏感文件：即使存在也必须被排除。
    write_file(&p.join("Local State"), b"os_crypt_encrypted_key");
    write_file(&p.join("Default/Preferences"), b"{\"account\":\"secret\"}");
    write_file(&p.join("Default/Extensions/evil/bg.js"), b"evil()");
    write_file(&p.join("Default/Network/Cookies"), b"cookie-sqlite");
    write_file(&p.join("Default/Login Data"), b"passwords-db");
    write_file(&p.join("Default/Login Data-journal"), b"journal");
    p
}

/// 直接向 tar 流写入原始 512 字节头（允许 `../` 等 `tar::Header::set_path` 拒绝的名字）。
fn append_raw_entry(
    out: &mut Vec<u8>,
    name: &[u8],
    etype: EntryType,
    link: Option<&[u8]>,
    data: &[u8],
) {
    let mut h = Header::new_gnu();
    let size = if etype.is_dir() { 0 } else { data.len() as u64 };
    h.set_entry_type(etype);
    h.set_size(size);
    h.set_mode(0o644);
    h.set_mtime(1_700_000_000);
    h.set_cksum();
    let raw = h.as_mut_bytes();
    let n = name.len().min(100);
    raw[..n].copy_from_slice(&name[..n]);
    if let Some(l) = link {
        let ln = l.len().min(100);
        raw[157..157 + ln].copy_from_slice(&l[..ln]);
    }
    h.set_cksum();
    out.extend_from_slice(h.as_bytes());
    if size > 0 {
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.extend(std::iter::repeat_n(0u8, pad));
    }
}

fn finish_raw_tar_gz(mut raw: Vec<u8>) -> Vec<u8> {
    raw.extend(std::iter::repeat_n(0u8, 1024));
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

fn manifest_pretty_bytes(m: &BundleManifest) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(m).unwrap();
    b.push(b'\n');
    b
}

// ==================== Crypto ====================

#[test]
fn crypto_roundtrip_with_min_params_and_header_layout() {
    for pt in [
        b"".as_slice(),
        b"hello whorl bundle".as_slice(),
        b"\x00\xff\xfe\x80binary\x00".as_slice(),
        &vec![0xAB; 256 * 1024][..],
    ] {
        let env = enc(pt);
        let (hdr, header_len) = parse_header(&env).unwrap();
        assert_eq!(&env[..8], BUNDLE_MAGIC);
        assert_eq!(hdr.version, BUNDLE_VERSION);
        assert_eq!(hdr.kdf_id, KDF_ARGON2ID);
        assert_eq!(hdr.aead_id, AEAD_AES_256_GCM);
        assert_eq!(hdr.m_kib, MIN_M_KIB);
        assert_eq!(hdr.t_cost, MIN_T_COST);
        assert_eq!(hdr.p_cost, MIN_P_COST);
        assert_eq!(hdr.salt.len(), MIN_SALT_LEN);
        assert_eq!(hdr.ct_len, (pt.len() + 16) as u64);
        assert_eq!(header_len + hdr.ct_len as usize, env.len());
        assert_eq!(
            u64::from_le_bytes(env[header_len - 8..header_len].try_into().unwrap()),
            hdr.ct_len
        );

        let back = decrypt_bundle(&env, PASS).unwrap();
        assert_eq!(back, pt);
    }
}

#[test]
fn crypto_default_encrypt_bundle_end_to_end() {
    let pt = b"default params tar.gz bytes \x1f\x8b\x08\x00".repeat(5000);
    let env = encrypt_bundle(&pt, PASS).unwrap();
    let (hdr, _) = parse_header(&env).unwrap();
    assert_eq!((hdr.m_kib, hdr.t_cost, hdr.p_cost), (65_536, 3, 1));
    assert_eq!(decrypt_bundle(&env, PASS).unwrap(), pt);

    let env2 = encrypt_bundle(&pt, PASS).unwrap();
    assert_ne!(env, env2, "salt/nonce 必须每次随机生成");
}

#[test]
fn crypto_cross_language_kat_argon2id_and_aes_gcm() {
    // Python argon2-cffi (Argon2id v19, m=8192 KiB, t=2, p=2, salt_len=24) + cryptography AESGCM 生成。
    let hex = |s: &str| -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    };
    let env = hex(
        "57484f524c42444c0100010100200000020000000200000018101112131415161718191a1b1c1d1e1f20212223242526270c00112233445566778899aabb36000000000000001d455c4286f4945a87113ba35f6d3c0b7b1def90d26d1f07dad3d00839d7fedd345f3a2f3ca79d3a6711b849f96440b27a4c2a53ece9",
    );
    let expected =
        hex("77686f726c206b617420706c61696e746578743a20000102ff2068656c6c6f2062756e646c65");
    let pass = "测试口令🌸correct horse";
    let (hdr, hlen) = parse_header(&env).unwrap();
    assert_eq!(hdr.salt.len(), 24);
    assert_eq!(hlen, 70);
    assert_eq!(decrypt_bundle(&env, pass).unwrap(), expected);
}

#[test]
fn crypto_unicode_and_space_passphrases_not_trimmed() {
    let chinese = "口令甲乙丙丁戊己庚辛"; // 10 个中文字符（30 字节）
    let env =
        encrypt_bundle_with_params(b"unicode", chinese, MIN_M_KIB, MIN_T_COST, MIN_P_COST).unwrap();
    assert_eq!(decrypt_bundle(&env, chinese).unwrap(), b"unicode");

    let spaces = "        "; // 8 个空格，禁止静默 trim
    validate_passphrase(spaces).unwrap();
    let env_sp =
        encrypt_bundle_with_params(b"spaces", spaces, MIN_M_KIB, MIN_T_COST, MIN_P_COST).unwrap();
    assert_eq!(decrypt_bundle(&env_sp, spaces).unwrap(), b"spaces");
    assert_eq!(
        decrypt_bundle(&env_sp, "   ").unwrap_err(),
        BundleError::DecryptionFailed
    );
}

#[test]
fn crypto_passphrase_too_short_and_too_long_rejected() {
    for bad in ["", "1234567", "短口令一二三四", "🔑🔑🔑🔑🔑🔑🔑"] {
        assert_eq!(
            validate_passphrase(bad).unwrap_err(),
            BundleError::PassphraseTooShort,
            "{bad:?}"
        );
        assert!(matches!(
            encrypt_bundle_with_params(b"x", bad, MIN_M_KIB, MIN_T_COST, MIN_P_COST),
            Err(BundleError::PassphraseTooShort)
        ));
    }
    let max_ascii = "a".repeat(MAX_PASSPHRASE_BYTES);
    assert!(validate_passphrase(&max_ascii).is_ok());
    assert!(validate_passphrase(&"密".repeat(341)).is_ok()); // 1023 bytes, 341 chars

    for too_long in [
        "a".repeat(MAX_PASSPHRASE_BYTES + 1),
        "密".repeat(342),
        format!("{max_ascii}é"),
    ] {
        assert!(too_long.chars().count() >= MIN_PASSPHRASE_CHARS);
        assert_eq!(
            validate_passphrase(&too_long).unwrap_err(),
            BundleError::PassphraseTooLong
        );
        assert!(matches!(
            encrypt_bundle_with_params(b"x", &too_long, MIN_M_KIB, MIN_T_COST, MIN_P_COST),
            Err(BundleError::PassphraseTooLong)
        ));
    }
}

#[test]
fn crypto_wrong_passphrase_and_tampering_fail_closed() {
    let pt = b"top secret browser state".repeat(100);
    let env = enc(&pt);

    assert_eq!(
        decrypt_bundle(&env, "wrong-passphrase-123").unwrap_err(),
        BundleError::DecryptionFailed
    );

    // Magic 篡改 -> InvalidFormat
    let mut t = env.clone();
    t[0] ^= 0x01;
    assert!(matches!(
        decrypt_bundle(&t, PASS),
        Err(BundleError::InvalidFormat(_))
    ));

    // Version 篡改 -> UnsupportedVersion
    let mut t = env.clone();
    t[8] = 2;
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::UnsupportedVersion(2)
    );

    // kdf_id / aead_id 篡改 -> InvalidFormat
    let mut t = env.clone();
    t[10] = 2;
    assert!(matches!(
        decrypt_bundle(&t, PASS),
        Err(BundleError::InvalidFormat(_))
    ));
    let mut t = env.clone();
    t[11] = 2;
    assert!(matches!(
        decrypt_bundle(&t, PASS),
        Err(BundleError::InvalidFormat(_))
    ));

    // AAD 字节篡改（合法范围内的参数/盐/nonce 变化）-> DecryptionFailed
    let mut t = env.clone();
    t[16] = t[16].wrapping_add(1); // t_cost 2 仍在允许范围内
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::DecryptionFailed
    );

    let mut t = env.clone();
    t[30] ^= 0x80; // salt 内字节
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::DecryptionFailed
    );

    let (_, header_len) = parse_header(&env).unwrap();
    let mut t = env.clone();
    t[header_len - NONCE_LEN - 1] ^= 0x01; // nonce_len 之前的最后一个 nonce 字节
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::DecryptionFailed
    );

    // 密文与 tag 篡改 -> DecryptionFailed
    let mut t = env.clone();
    t[header_len + 5] ^= 0x40;
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::DecryptionFailed
    );

    let mut t = env.clone();
    let last = t.len() - 1;
    t[last] ^= 0x01;
    assert_eq!(
        decrypt_bundle(&t, PASS).unwrap_err(),
        BundleError::DecryptionFailed
    );

    // 截断 tag / 追加尾部垃圾 -> ct_len 不匹配 InvalidFormat
    assert!(matches!(
        decrypt_bundle(&env[..env.len() - 1], PASS),
        Err(BundleError::InvalidFormat(_))
    ));
    let mut t = env.clone();
    t.push(0);
    assert!(matches!(
        decrypt_bundle(&t, PASS),
        Err(BundleError::InvalidFormat(_))
    ));
}

#[test]
fn crypto_kdf_salt_nonce_ct_len_bounds_rejected() {
    let env = enc(b"bounds-check-payload");
    let (_, header_len) = parse_header(&env).unwrap();

    let check_params = |off: usize, bytes: &[u8]| {
        let mut t = env.clone();
        t[off..off + bytes.len()].copy_from_slice(bytes);
        assert!(
            matches!(parse_header(&t), Err(BundleError::ParamsOutOfBounds(_))),
            "offset {off} expected ParamsOutOfBounds"
        );
        assert!(matches!(
            decrypt_bundle(&t, PASS),
            Err(BundleError::ParamsOutOfBounds(_))
        ));
    };
    check_params(12, &(MIN_M_KIB - 1).to_le_bytes());
    check_params(12, &(MAX_M_KIB + 1).to_le_bytes());
    check_params(16, &(MIN_T_COST - 1).to_le_bytes());
    check_params(16, &(MAX_T_COST + 1).to_le_bytes());
    check_params(20, &(MIN_P_COST - 1).to_le_bytes());
    check_params(20, &(MAX_P_COST + 1).to_le_bytes());

    // salt_len 越界（固定 16 字节 salt 布局下改成 15 / 65）
    for bad_salt_len in [0u8, (MIN_SALT_LEN - 1) as u8, 65u8, 255u8] {
        let mut t = env.clone();
        t[24] = bad_salt_len;
        assert!(
            matches!(parse_header(&t), Err(BundleError::ParamsOutOfBounds(_))),
            "salt_len={bad_salt_len}"
        );
    }

    // nonce_len 非 12 -> InvalidFormat
    let mut t = env.clone();
    t[25 + 16] = 11;
    assert!(matches!(
        parse_header(&t),
        Err(BundleError::InvalidFormat(_))
    ));

    // ct_len 不匹配 / 小于 GCM tag 16 字节 -> InvalidFormat
    for bad_ct in [0u64, 15u64, u64::MAX] {
        let mut t = env.clone();
        t[header_len - 8..header_len].copy_from_slice(&bad_ct.to_le_bytes());
        assert!(
            matches!(parse_header(&t), Err(BundleError::InvalidFormat(_))),
            "ct_len={bad_ct}"
        );
    }

    assert!(matches!(
        parse_header(&[]),
        Err(BundleError::InvalidFormat(_))
    ));
    assert!(matches!(
        parse_header(b"WHORLBDL"),
        Err(BundleError::InvalidFormat(_))
    ));
}

#[test]
fn encrypt_bundle_with_out_of_bounds_params_returns_params_error() {
    assert!(matches!(
        encrypt_bundle_with_params(b"x", PASS, MIN_M_KIB - 1, MIN_T_COST, MIN_P_COST),
        Err(BundleError::ParamsOutOfBounds(_))
    ));
    assert!(matches!(
        encrypt_bundle_with_params(b"x", PASS, MIN_M_KIB, MAX_T_COST + 1, MIN_P_COST),
        Err(BundleError::ParamsOutOfBounds(_))
    ));
}

// ==================== Archive: selection ====================

#[test]
fn archive_bundle_type_and_select_types_rules() {
    assert_eq!(bundle_type(" Bookmarks ").unwrap().name, "bookmarks");
    assert!(bundle_type("no_such_type").is_none());
    assert_eq!(BUNDLE_TYPES.len(), 8);

    let mut win = default_window_fingerprint("windows");
    win.book_sync_switch = true;
    win.history_sync_switch = false;
    win.label_sync_switch = true;
    win.cookie_sync_switch = false;
    win.password_sync_switch = true; // 即使窗口开了密码开关也不允许跨机导出
    win.db_sync_switch = false;
    win.storage_sync_switch = true;
    win.session_sync_switch = false;

    let (inc, sk, reasons, unknown) = select_bundle_types(&win, None);
    let inc_names: Vec<&str> = inc.iter().map(|t| t.name).collect();
    assert_eq!(inc_names, vec!["bookmarks", "tabs", "storage"]);
    assert!(sk.contains(&"passwords".to_string()));
    assert!(reasons["passwords"].contains("os_crypt"));
    assert!(sk.contains(&"history".to_string()));
    assert_eq!(reasons["history"], "窗口开关关闭");
    assert!(unknown.is_empty());

    // 显式 requested：不受窗口开关影响，passwords 即使显式要求也跳过；重复名归一、unknown 排序。
    let req = vec![
        "Storage".to_string(),
        " storage ".to_string(),
        "passwords".to_string(),
        "unknown_z".to_string(),
        "unknown_a".to_string(),
    ];
    let (inc, sk, reasons, unknown) = select_bundle_types(&win, Some(&req));
    let inc_names: Vec<&str> = inc.iter().map(|t| t.name).collect();
    assert_eq!(inc_names, vec!["storage"]);
    assert_eq!(sk, vec!["passwords".to_string()]);
    assert!(reasons.contains_key("passwords"));
    assert_eq!(
        unknown,
        vec!["unknown_a".to_string(), "unknown_z".to_string()]
    );

    // "all" -> 7 个 portable 类型（含 cookies 虚拟类型），passwords 跳过并记录原因。
    let (inc, sk, reasons, unknown) = select_bundle_types(&win, Some(&["all".to_string()]));
    assert_eq!(inc.len(), 7);
    assert!(inc.iter().all(|t| t.portable));
    assert_eq!(sk, vec!["passwords".to_string()]);
    assert!(reasons["passwords"].contains("os_crypt"));
    assert!(unknown.is_empty());
}

// ==================== Archive: collect / write / read / extract roundtrip ====================

#[test]
fn archive_collect_skips_passwords_virtual_and_non_portable() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = build_profile_fixture(tmp.path());

    // 传入全部 BUNDLE_TYPES（含 passwords 与 cookies），collect 必须自行过滤。
    let (entries, _links) = collect_offline_entries(&profile, &all_types()).unwrap();
    assert!(!entries.is_empty());
    for e in &entries {
        assert_ne!(e.type_name, "passwords");
        assert_ne!(e.type_name, "cookies");
        assert!(!e.rel.starts_with("Default/Login Data"));
        assert!(!e.rel.contains("Local State"));
        assert!(!e.rel.contains("Preferences"));
        assert!(e.abs.starts_with(&profile));
    }
    assert!(
        entries
            .iter()
            .any(|e| e.rel == "Default/Bookmarks" && e.is_file)
    );
    assert!(
        entries
            .iter()
            .any(|e| e.rel == "Default/Sessions" && e.is_dir)
    );
    assert!(
        entries
            .iter()
            .any(|e| e.rel == "Default/Sessions/Session_123" && e.is_file)
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            "/etc/passwd",
            profile.join("Default/Local Storage/leak_link"),
        )
        .unwrap();
        let (linked_entries, links) = collect_offline_entries(&profile, &all_types()).unwrap();
        assert_eq!(links, 1, "符号链接必须被跳过并计数");
        assert!(linked_entries.iter().all(|e| !e.rel.ends_with("leak_link")));
    }
}

#[test]
fn archive_roundtrip_manifest_cookies_offline_and_no_metadata_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = build_profile_fixture(tmp.path());
    let mut win = default_window_fingerprint("windows");
    win.id = "win-0001".to_string();
    win.name = "窗口甲".to_string();
    win.book_sync_switch = true;

    let manifest = sample_manifest(&win);
    let cookies = sample_cookies();
    let (entries, _) = collect_offline_entries(&profile, &all_types()).unwrap();
    let tar_gz = write_bundle_tar_gz(&manifest, Some(&cookies), &entries, 1_700_000_000).unwrap();

    // 加密信封再套一层归档往返（贴近真实链路）
    let envelope =
        encrypt_bundle_with_params(&tar_gz, PASS, MIN_M_KIB, MIN_T_COST, MIN_P_COST).unwrap();
    let decrypted_tar_gz = decrypt_bundle(&envelope, PASS).unwrap();

    // 1) 只读 manifest/cookies，不落盘任何离线文件。
    let untouched = tmp.path().join("must_not_be_created");
    let (m_read, c_read) = read_bundle_manifest(&decrypted_tar_gz).unwrap();
    assert_eq!(m_read.window.id, "win-0001");
    assert_eq!(
        m_read.skipped_reasons["passwords"],
        manifest.skipped_reasons["passwords"]
    );
    assert_eq!(c_read.len(), 2);
    assert_eq!(c_read[0].host_only, Some(false));
    assert_eq!(c_read[0].session, Some(false));
    assert_eq!(c_read[0].store_id.as_deref(), Some("0"));
    assert_eq!(c_read[0].partition_key, cookies[0].partition_key);
    assert_eq!(c_read[1].host_only, Some(true));
    assert_eq!(c_read[1].session, Some(true));
    assert_eq!(c_read[1].store_id.as_deref(), Some("1"));
    assert!(!untouched.exists());

    // 2) 完整解包到目标 profile。
    let dst = tmp.path().join("dst_profile");
    let ext = extract_bundle_tar_gz(&decrypted_tar_gz, &dst).unwrap();
    assert_eq!(ext.manifest.window.id, "win-0001");
    assert_eq!(ext.cookies, cookies);
    assert!(ext.files >= 7);
    assert!(ext.bytes > 0);
    assert!(ext.extracted_types.contains_key("bookmarks"));
    assert!(ext.extracted_types.contains_key("tabs"));

    assert_eq!(
        fs::read(dst.join("Default/Bookmarks")).unwrap(),
        fs::read(profile.join("Default/Bookmarks")).unwrap()
    );
    assert_eq!(
        fs::read(dst.join("Default/Sessions/Session_123")).unwrap(),
        b"session-data-1"
    );
    assert_eq!(
        fs::read(dst.join("Default/Sessions/Tabs_123")).unwrap(),
        b"tabs-data-1"
    );
    assert_eq!(
        fs::read(dst.join("Default/Local Storage/leveldb/000001.ldb")).unwrap(),
        b"local-storage-ldb"
    );
    assert_eq!(
        fs::read(dst.join("Default/IndexedDB/https_example.com_0.indexeddb.leveldb/000003.log"))
            .unwrap(),
        b"idb-log"
    );
    assert_eq!(
        fs::read(dst.join("Default/Session Storage/000001.log")).unwrap(),
        b"ss-log"
    );

    // manifest.json 与 cookies.json 绝不写入 profile_dir。
    assert!(!dst.join("manifest.json").exists());
    assert!(!dst.join("cookies.json").exists());
    // 非白名单文件绝不写入。
    assert!(!dst.join("Local State").exists());
    assert!(!dst.join("Default/Preferences").exists());
    assert!(!dst.join("Default/Extensions").exists());
    assert!(!dst.join("Default/Network").exists());
    assert!(!dst.join("Default/Login Data").exists());
}

#[test]
fn archive_write_manifest_first_and_pretty_newline() {
    let win = default_window_fingerprint("windows");
    let m = sample_manifest(&win);
    let bytes = write_bundle_tar_gz(&m, None, &[], 12345).unwrap();
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()));
    let mut iter = ar.entries().unwrap();
    let mut first = iter.next().unwrap().unwrap();
    assert_eq!(first.path().unwrap().to_string_lossy(), "manifest.json");
    let mut body = Vec::new();
    std::io::Read::read_to_end(&mut first, &mut body).unwrap();
    assert_eq!(body.last(), Some(&b'\n'));
    let pretty = manifest_pretty_bytes(&m);
    assert_eq!(body, pretty);
    assert!(iter.next().is_none(), "cookies=None 时不写 cookies.json");
}

// ==================== Archive: malicious entries & limits ====================

#[test]
fn archive_extract_blocks_traversal_blacklist_nonportable_and_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let profile_root = tmp.path().join("profiles");
    let dst = profile_root.join("win-target");
    fs::create_dir_all(&dst).unwrap();

    let win = default_window_fingerprint("windows");
    let m = sample_manifest(&win);
    let mut raw = Vec::new();
    append_raw_entry(
        &mut raw,
        b"manifest.json",
        EntryType::Regular,
        None,
        &manifest_pretty_bytes(&m),
    );
    let c_json = serde_json::to_vec(&sample_cookies()).unwrap();
    append_raw_entry(&mut raw, b"cookies.json", EntryType::Regular, None, &c_json);

    // 攻击条目
    for evil in [
        "../evil".as_bytes(),
        b"../../evil2",
        b"bookmarks/../../evil3",
        b"/abs/evil",
        b"\\windows\\evil",
        b"C:/evil",
        b"C:\\evil",
        b"Default/..\\evil",
        b"./../evil",
        b".",
        b"..",
        b"bookmarks/./../evil",
    ] {
        append_raw_entry(&mut raw, evil, EntryType::Regular, None, b"pwned");
    }
    for blacklist in [
        "Local State",
        "Default/Preferences",
        "Default/Extensions/evil/bg.js",
        "Default/Network/Cookies",
        "Default/Network/Cookies-journal",
        "Default/Cookies",
        "Default/Login Data",
        "passwords/Default/Login Data",
        "unknown_type/Default/Bookmarks",
        "cookies/fake",
        "manifest.json",
        "cookies.json",
    ] {
        let p = if blacklist.starts_with("manifest") || blacklist.starts_with("cookies") {
            format!("bookmarks/Default/{blacklist}")
        } else {
            blacklist.to_string()
        };
        append_raw_entry(
            &mut raw,
            p.as_bytes(),
            EntryType::Regular,
            None,
            b"should-not-exist",
        );
    }
    // 符号链接 / 硬链接 / 目录穿越 / 设备文件
    append_raw_entry(
        &mut raw,
        b"bookmarks/Default/Bookmarks",
        EntryType::Symlink,
        Some(b"/etc/passwd"),
        b"",
    );
    append_raw_entry(
        &mut raw,
        b"storage/Default/Local Storage/leveldb/hard",
        EntryType::Link,
        Some(b"../../outside"),
        b"",
    );
    append_raw_entry(
        &mut raw,
        b"tabs/../../evil_dir/",
        EntryType::Directory,
        None,
        b"",
    );
    // 白名单祖先目录（合法目录条目）+ 一个合法文件
    append_raw_entry(
        &mut raw,
        b"storage/Default/",
        EntryType::Directory,
        None,
        b"",
    );
    append_raw_entry(
        &mut raw,
        b"bookmarks/Default/Bookmarks",
        EntryType::Regular,
        None,
        b"{\"ok\":1}",
    );

    let tar_gz = finish_raw_tar_gz(raw);
    let ext = extract_bundle_tar_gz(&tar_gz, &dst).unwrap();

    assert_eq!(ext.files, 1, "只有白名单普通文件允许写入");
    assert!(ext.traversal_blocked > 0);
    assert!(ext.skipped > 0);
    assert_eq!(ext.cookies.len(), 2);
    assert_eq!(
        fs::read(dst.join("Default/Bookmarks")).unwrap(),
        b"{\"ok\":1}"
    );
    assert!(dst.join("Default").exists());

    // 根目录 manifest.json / cookies.json 不写；黑名单路径不写；逃逸路径不存在。
    assert!(!dst.join("manifest.json").exists());
    assert!(!dst.join("cookies.json").exists());
    assert!(!dst.join("Local State").exists());
    assert!(!dst.join("Default/Preferences").exists());
    assert!(!dst.join("Default/Extensions").exists());
    assert!(!dst.join("Default/Network").exists());
    assert!(!dst.join("Default/Login Data").exists());
    assert!(!profile_root.join("evil").exists());
    assert!(!profile_root.join("evil2").exists());
    assert!(!profile_root.join("evil3").exists());
    assert!(!profile_root.join("evil_dir").exists());
    assert!(!tmp.path().join("evil").exists());
    assert!(!tmp.path().join("evil2").exists());
    assert!(!tmp.path().join("outside").exists());

    // 遍历目标目录全部文件，确认只有 Default/Bookmarks 落盘。
    let mut written = Vec::new();
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for ent in fs::read_dir(dir).unwrap().flatten() {
            let p = ent.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else {
                out.push(
                    p.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    walk(&dst, &dst, &mut written);
    assert_eq!(written, vec!["Default/Bookmarks".to_string()]);
}

#[test]
fn archive_missing_or_bad_manifest_returns_400_invalid_bundle() {
    // 缺少 manifest.json
    let mut raw = Vec::new();
    append_raw_entry(&mut raw, b"cookies.json", EntryType::Regular, None, b"[]");
    let gz = finish_raw_tar_gz(raw);
    for e in [
        read_bundle_manifest(&gz).unwrap_err(),
        extract_bundle_tar_gz(&gz, Path::new("unused_missing_manifest")).unwrap_err(),
    ] {
        assert_eq!(e.status.as_u16(), 400);
        assert_eq!(e.code, codes::INVALID_BUNDLE);
    }

    // 非 whorl-bundle format / 版本不符
    for (fmt, ver) in [("other-format", 1u32), (BUNDLE_FORMAT, 99u32)] {
        let mut m = sample_manifest(&default_window_fingerprint("windows"));
        m.format = fmt.to_string();
        m.version = ver;
        let tar_gz = write_bundle_tar_gz(&m, None, &[], 0).unwrap();
        let e1 = read_bundle_manifest(&tar_gz).unwrap_err();
        let tmp = tempfile::tempdir().unwrap();
        let e2 = extract_bundle_tar_gz(&tar_gz, &tmp.path().join("p")).unwrap_err();
        for e in [e1, e2] {
            assert_eq!(e.status.as_u16(), 400);
            assert_eq!(e.code, codes::INVALID_BUNDLE);
        }
        assert!(!tmp.path().join("p/Default").exists());
    }

    assert!(read_bundle_manifest(b"not a gzip stream").is_err());
}

#[test]
fn archive_too_many_entries_returns_413() {
    let m = sample_manifest(&default_window_fingerprint("windows"));
    let mut raw = Vec::new();
    append_raw_entry(
        &mut raw,
        b"manifest.json",
        EntryType::Regular,
        None,
        &manifest_pretty_bytes(&m),
    );
    for i in 0..MAX_ENTRIES {
        let name = format!("bookmarks/d{i:05}/");
        append_raw_entry(&mut raw, name.as_bytes(), EntryType::Directory, None, b"");
    }
    let gz = finish_raw_tar_gz(raw);
    for e in [
        read_bundle_manifest(&gz).unwrap_err(),
        extract_bundle_tar_gz(&gz, Path::new("unused_too_many")).unwrap_err(),
    ] {
        assert_eq!(e.status.as_u16(), 413, "{e}");
        assert_eq!(e.code, codes::TOO_MANY_ENTRIES);
    }
}

#[test]
fn archive_gzip_bomb_rejected_with_413_too_large() {
    // 超过 MAX_DECOMPRESSED_BYTES（1 GiB + 64 MiB）的连续零字节，高压缩率压成极小 gzip 炸弹。
    // 裸 tar 条目（不依赖 tar 终止块，扫满解压流即触发上限）。
    let mut h = Header::new_gnu();
    h.set_entry_type(EntryType::Regular);
    let target = whorl_server::bundle_archive::MAX_DECOMPRESSED_BYTES + (2 << 20);
    h.set_size(target);
    h.set_mode(0o600);
    h.set_mtime(0);
    h.set_path("bookmarks/big.bin").unwrap();
    h.set_cksum();

    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(h.as_bytes()).unwrap();
    let zeros = vec![0u8; 8 << 20]; // 8 MiB 复用缓冲
    let mut left = target;
    while left > 0 {
        let n = left.min(zeros.len() as u64) as usize;
        gz.write_all(&zeros[..n]).unwrap();
        left -= n as u64;
    }
    // 不写 tar 结束块也无所谓：读取超过 MAX_DECOMPRESSED_BYTES 时先触发上限。
    let bomb = gz.finish().unwrap();
    assert!(
        bomb.len() < 16 * 1024 * 1024,
        "压缩后体积应很小（解压炸弹），实际 {} 字节",
        bomb.len()
    );

    let tmp = tempfile::tempdir().unwrap();
    let dst = tmp.path().join("bomb_profile");
    let e1: AppError = read_bundle_manifest(&bomb).unwrap_err();
    let e2: AppError = extract_bundle_tar_gz(&bomb, &dst).unwrap_err();
    for e in [e1, e2] {
        assert_eq!(e.status.as_u16(), 413, "{e}");
        assert_eq!(e.code, codes::TOO_LARGE, "{e}");
    }
    assert!(!dst.exists(), "炸弹拒绝后不得留下 profile 文件");
}

#[test]
fn archive_export_rejects_changed_or_missing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let m = sample_manifest(&default_window_fingerprint("windows"));
    let path = tmp.path().join("Default/Bookmarks");
    write_file(&path, b"original");
    let (entries, _) = collect_offline_entries(tmp.path(), &all_types()).unwrap();
    fs::write(&path, b"short").unwrap();
    assert_eq!(
        write_bundle_tar_gz(&m, None, &entries, 0).unwrap_err().code,
        codes::FS_ERROR
    );
    fs::remove_file(path).unwrap();
    assert_eq!(
        write_bundle_tar_gz(&m, None, &entries, 0).unwrap_err().code,
        codes::FS_ERROR
    );
}

#[test]
fn archive_export_enforces_import_limits_before_opening_files() {
    let mut m = sample_manifest(&default_window_fingerprint("windows"));
    let mut entries: Vec<_> = (0..MAX_ENTRIES - 1)
        .map(|i| OfflineEntry {
            type_name: "indexeddb",
            rel: format!("Default/IndexedDB/{i}"),
            abs: PathBuf::new(),
            size: 0,
            is_dir: false,
            is_file: true,
        })
        .collect();
    // manifest + cookies + offline 一共超过一个条目。
    assert_eq!(
        write_bundle_tar_gz(&m, Some(&[]), &entries, 0)
            .unwrap_err()
            .code,
        codes::TOO_MANY_ENTRIES
    );
    entries.truncate((MAX_TOTAL_EXTRACT / MAX_SINGLE_FILE) as usize + 1);
    for e in &mut entries {
        e.size = MAX_SINGLE_FILE;
    }
    entries.last_mut().unwrap().size = 1;
    assert_eq!(
        write_bundle_tar_gz(&m, None, &entries, 0).unwrap_err().code,
        codes::TOO_LARGE
    );

    let mut cookies = sample_cookies();
    cookies[0].value = "x".repeat(MAX_COOKIES_BYTES as usize);
    assert_eq!(
        write_bundle_tar_gz(&m, Some(&cookies), &[], 0)
            .unwrap_err()
            .code,
        codes::TOO_LARGE
    );
    m.note = "x".repeat(MAX_MANIFEST_BYTES as usize);
    assert_eq!(
        write_bundle_tar_gz(&m, None, &[], 0).unwrap_err().code,
        codes::TOO_LARGE
    );
}

#[test]
fn archive_long_paths_and_deep_dirs_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("src");
    let seg = "deep-directory-with-quite-a-long-name-0123456789".to_string(); // 47 chars
    let rel = format!("Default/Local Storage/leveldb/{seg}/{seg}/{seg}");
    let full_rel = format!("{rel}/entry_000001.ldb");
    assert!(full_rel.len() > 140);
    write_file(
        &profile.join(rel.as_str()).join("entry_000001.ldb"),
        b"deep-leveldb-value",
    );

    let m = sample_manifest(&default_window_fingerprint("windows"));
    let (entries, _) =
        collect_offline_entries(&profile, &[bundle_type("storage").unwrap()]).unwrap();
    let tar_gz = write_bundle_tar_gz(&m, None, &entries, 42).unwrap();

    let (m2, c2) = read_bundle_manifest(&tar_gz).unwrap();
    assert_eq!(m2.window.id, m.window.id);
    assert!(c2.is_empty(), "无 cookies.json 时返回空数组");

    let dst = tmp.path().join("dst");
    let ext = extract_bundle_tar_gz(&tar_gz, &dst).unwrap();
    assert_eq!(ext.files, 1);
    assert_eq!(
        fs::read(dst.join(full_rel.replace('/', std::path::MAIN_SEPARATOR_STR))).unwrap(),
        b"deep-leveldb-value"
    );
}

#[test]
fn archive_dir_entries_end_with_slash_in_tar() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = build_profile_fixture(tmp.path());
    let m = sample_manifest(&default_window_fingerprint("windows"));
    let (entries, _) = collect_offline_entries(&profile, &[bundle_type("tabs").unwrap()]).unwrap();
    assert!(entries.iter().any(|e| e.is_dir));
    let tar_gz = write_bundle_tar_gz(&m, None, &entries, 0).unwrap();
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(tar_gz.as_slice()));
    for e in ar.entries().unwrap() {
        let e = e.unwrap();
        let name = e
            .path()
            .unwrap()
            .to_string_lossy()
            .replace(char::from(92), "/");
        if e.header().entry_type().is_dir() {
            assert!(name.ends_with('/'), "目录 tar 名必须以 / 结尾: {name}");
            assert!(name.starts_with("tabs/"));
        } else if name != "manifest.json" {
            assert!(name.starts_with("tabs/Default/"));
        }
    }
}

#[test]
fn archive_bomb_after_manifest_still_rejected_with_413_and_no_writes() {
    // manifest.json 在前（合法），后面跟一个不在白名单的超大文件条目（2 GiB 解压流）。
    let m = sample_manifest(&default_window_fingerprint("windows"));
    let mb = manifest_pretty_bytes(&m);
    let mut h0 = Header::new_gnu();
    h0.set_entry_type(EntryType::Regular);
    h0.set_size(mb.len() as u64);
    h0.set_mode(0o600);
    h0.set_path("manifest.json").unwrap();
    h0.set_cksum();

    let mut h1 = Header::new_gnu();
    h1.set_entry_type(EntryType::Regular);
    let big = whorl_server::bundle_archive::MAX_DECOMPRESSED_BYTES + (4 << 20);
    h1.set_size(big);
    h1.set_mode(0o600);
    h1.set_path("bookmarks/blob.bin").unwrap();
    h1.set_cksum();

    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(h0.as_bytes()).unwrap();
    gz.write_all(&mb).unwrap();
    let pad0 = (512 - mb.len() % 512) % 512;
    gz.write_all(&vec![0u8; pad0]).unwrap();
    gz.write_all(h1.as_bytes()).unwrap();

    let zeros = vec![0u8; 8 << 20];
    let mut left = big;
    while left > 0 {
        let n = left.min(zeros.len() as u64) as usize;
        gz.write_all(&zeros[..n]).unwrap();
        left -= n as u64;
    }
    let gz_bytes = gz.finish().unwrap();
    assert!(gz_bytes.len() < 16 << 20);

    let tmp = tempfile::tempdir().unwrap();
    let dst = tmp.path().join("bomb_after_profile");
    let e1 = read_bundle_manifest(&gz_bytes).unwrap_err();
    let e2 = extract_bundle_tar_gz(&gz_bytes, &dst).unwrap_err();
    for e in [e1, e2] {
        assert_eq!(e.status.as_u16(), 413, "{e}");
        assert_eq!(e.code, codes::TOO_LARGE);
    }
    assert!(!dst.join("Default/Bookmarks").exists());
}
