//! Go 写得出来、Rust 之前读不了/读错的那几类库（store 磁盘格式兼容）。
//!
//! 每个用例自己造一份"Go 口径"的 `main-store.json`（固定 key + 固定 nonce 的 AES-256-GCM），
//! 再用 `Store::open` 打开，断言不判损坏且字段值正确。
//! 修复前这些用例里 Rust 会拿到 `StoreError::Corrupt`（进程起不来），Go 照常解密。

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tempfile::TempDir;
use whorl_model::{LogEntry, NetworkState, Step, SyncState, Window};
use whorl_store::{FILE_KEY, FILE_STORE, MailConfig, Store, StoreError};

const KEY: [u8; 32] = [7u8; 32];
const NONCE: [u8; 12] = *b"GoCompat\x00\x01\x02\x03";

/// AES-256-GCM 封一份明文，返回 `(iv, authTag, data)` 三段 base64。
fn seal(plain: &[u8]) -> (String, String, String) {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(KEY));
    let sealed = cipher
        .encrypt(
            &Nonce::from(NONCE),
            Payload {
                msg: plain,
                aad: &[],
            },
        )
        .expect("seal");
    let (body, tag) = sealed.split_at(sealed.len() - 16);
    (
        BASE64.encode(NONCE),
        BASE64.encode(tag),
        BASE64.encode(body),
    )
}

/// 用 `build` 拼信封（键名 / 是否带 `version` 由用例决定）落盘后 `Store::open`。
fn open_with<F>(dir: &TempDir, plain: &Value, build: F) -> Result<Store, StoreError>
where
    F: FnOnce(&str, &str, &str) -> Value,
{
    std::fs::write(dir.path().join(FILE_KEY), KEY).expect("write key");
    let (iv, tag, data) = seal(&serde_json::to_vec(plain).expect("plain json"));
    let env = build(&iv, &tag, &data);
    std::fs::write(
        dir.path().join(FILE_STORE),
        serde_json::to_vec(&env).expect("envelope json"),
    )
    .expect("write main");
    Store::open(dir.path())
}

/// P1-1：老库没有 `version` 键时 Go 照常解密，Rust 之前报 `missing field version` 判整份损坏。
#[test]
fn envelope_without_version_key_loads() {
    let dir = TempDir::new().expect("tempdir");
    let plain = json!({
        "windows": [{"id": "win_1", "name": "无 version", "seed": 42}],
        "seq": 3
    });
    let s = open_with(
        &dir,
        &plain,
        |iv, tag, data| json!({"iv": iv, "authTag": tag, "data": data}),
    )
    .expect("缺 version 的信封必须能打开（Go 的 decrypt 只用 iv/authTag/data）");
    let d = s.data();
    assert_eq!(d.windows.len(), 1);
    assert_eq!(d.windows[0].name, "无 version");
    assert_eq!(d.windows[0].seed, 42);
    assert_eq!(d.seq, 3);
}

/// P1-2：Go `json.Unmarshal` 键名不区分大小写，Rust 之前要求四个键精确拼写。
#[test]
fn envelope_key_case_is_insensitive_like_go() {
    for keys in [
        ["IV", "AuthTag", "Data", "Version"],
        ["iv", "AUTHTAG", "data", "VERSION"],
        ["Iv", "AuthTag", "DATA", "version"],
    ] {
        let dir = TempDir::new().expect("tempdir");
        let plain = json!({"windows": [{"id": "win_case", "name": "大小写"}]});
        let s = open_with(&dir, &plain, |iv, tag, data| {
            let mut m = serde_json::Map::new();
            m.insert(keys[0].to_string(), json!(iv));
            m.insert(keys[1].to_string(), json!(tag));
            m.insert(keys[2].to_string(), json!(data));
            m.insert(keys[3].to_string(), json!(1));
            Value::Object(m)
        })
        .unwrap_or_else(|e| panic!("信封键名 {keys:?} 应能解（Go 大小写不敏感）: {e}"));
        assert_eq!(s.data().windows[0].name, "大小写");
    }
}

/// P2：Go 的 `Version` 是 `int` 且不参与校验，`-1` / `4294967296` / `null` 都必须能读。
#[test]
fn envelope_version_accepts_go_int_range_and_null() {
    for v in [
        json!(-1),
        json!(4294967296i64),
        json!(0),
        json!(null),
        json!(1),
    ] {
        let dir = TempDir::new().expect("tempdir");
        let plain = json!({"windows": [{"id": "win_v", "name": "版本"}]});
        let s = open_with(
            &dir,
            &plain,
            |iv, tag, data| json!({"iv": iv, "authTag": tag, "data": data, "version": v.clone()}),
        )
        .unwrap_or_else(|e| panic!("version={v} 必须能解（Go 解析后不校验 Version）: {e}"));
        assert_eq!(s.data().windows[0].name, "版本");
    }
}

/// 放宽不等于什么都收：类型不符时 Go 返回 `UnmarshalTypeError`，Rust 必须同样失败。
#[test]
fn envelope_version_wrong_type_still_fails_like_go() {
    let dir = TempDir::new().expect("tempdir");
    let plain = json!({});
    let err = open_with(
        &dir,
        &plain,
        |iv, tag, data| json!({"iv": iv, "authTag": tag, "data": data, "version": "1"}),
    )
    .expect_err("version 是字符串时 Go 也报错");
    assert!(matches!(err, StoreError::Corrupt(_)), "{err:?}");
}

/// 缺 `iv` / `authTag` / `data` 任一段时 Go 也解不开（空 base64 → GCM 失败），Rust 同样失败。
#[test]
fn envelope_missing_ciphertext_segment_still_fails_like_go() {
    for present in [
        ["iv", "authTag", ""],
        ["iv", "", "data"],
        ["", "authTag", "data"],
    ] {
        let dir = TempDir::new().expect("tempdir");
        let plain = json!({});
        let err = open_with(&dir, &plain, |iv, tag, data| {
            let mut m = serde_json::Map::new();
            if !present[0].is_empty() {
                m.insert(present[0].to_string(), json!(iv));
            }
            if !present[1].is_empty() {
                m.insert(present[1].to_string(), json!(tag));
            }
            if !present[2].is_empty() {
                m.insert(present[2].to_string(), json!(data));
            }
            Value::Object(m)
        })
        .expect_err("缺密文段必须解不开");
        assert!(matches!(err, StoreError::Corrupt(_)), "{err:?}");
    }
}

/// P1-3：明文里任何标量 / 结构体 / 数组元素是 `null`，Go 都当零值放行，Rust 之前整份判损坏。
#[test]
fn null_scalars_structs_and_array_elements_load_as_zero() {
    let dir = TempDir::new().expect("tempdir");
    // 排除布局迁移落盘时更新 updatedAt，本例仅校验 null 解码。
    std::fs::write(
        dir.path().join(whorl_store::FILE_CENTER_DEFAULT_APPLIED),
        [],
    )
    .expect("migration marker");
    let plain = json!({
        "windows": [
            null,
            {"id": "win_2", "name": null, "osType": null, "seed": null, "pluginId": null}
        ],
        "proxies": null,
        "groups": null,
        "accounts": null,
        "extensions": null,
        "scripts": [{"id": "scr_1", "name": null, "steps": [null]}],
        "runs": [{"id": "run_1", "status": null, "logs": [null]}],
        "workspaces": null,
        "members": null,
        "quotas": null,
        "mail": null,
        "settings": {"apiKey": null, "startPort": null, "theme": null},
        "sync": null,
        "network": null,
        "seq": null,
        "updatedAt": null
    });
    let s = open_with(
        &dir,
        &plain,
        |iv, tag, data| json!({"iv": iv, "authTag": tag, "data": data, "version": 1}),
    )
    .expect("任何字段是 null 都必须能读（Go 对 null 一律当零值）");

    let d = s.data();
    assert_eq!(d.windows.len(), 2, "数组里的 null 元素按零值记录保留");
    assert_eq!(d.windows[0], Window::default());
    assert_eq!(d.windows[1].id, "win_2");
    assert_eq!(d.windows[1].name, "");
    assert_eq!(d.windows[1].os_type, "");
    assert_eq!(d.windows[1].seed, 0);
    assert!(d.windows[1].plugin_id.is_empty());

    assert!(
        d.proxies.is_empty()
            && d.groups.is_empty()
            && d.accounts.is_empty()
            && d.extensions.is_empty()
    );

    assert_eq!(d.scripts.len(), 1);
    assert_eq!(d.scripts[0].name, "");
    assert_eq!(d.scripts[0].steps, vec![Step::default()]);
    assert_eq!(d.runs.len(), 1);
    assert_eq!(d.runs[0].status, "");
    assert_eq!(d.runs[0].logs, vec![LogEntry::default()]);

    assert_eq!(d.mail, MailConfig::default());
    assert_eq!(d.settings.api_key, "");
    assert_eq!(d.settings.start_port, 0);
    assert_eq!(d.settings.theme, "");
    assert_eq!(d.sync, SyncState::default());
    assert_eq!(d.network, NetworkState::default());
    assert_eq!(d.seq, 0);
    assert_eq!(d.updated_at, 0);

    // 读盘路径仍补 default 工作空间三件套。
    assert_eq!(d.workspaces.len(), 1);
    assert_eq!(d.quotas.len(), 1);
    assert_eq!(d.members.len(), 1);
}

/// `mail` 里的标量是 `null` 时同样按零值放行（Go `MailConfig` 的 string/int/bool 字段）。
#[test]
fn null_mail_config_fields_load_as_zero() {
    let dir = TempDir::new().expect("tempdir");
    let plain = json!({
        "mail": {
            "host": null, "port": null, "username": null, "password": null,
            "tls": null, "insecure": null, "mailbox": null, "updatedAt": null
        }
    });
    let s = open_with(
        &dir,
        &plain,
        |iv, tag, data| json!({"iv": iv, "authTag": tag, "data": data, "version": 1}),
    )
    .expect("mail 字段全 null 必须能读");
    assert_eq!(s.data().mail, MailConfig::default());
}

/// P3：key 文件权限（Go `os.WriteFile(p, key, 0o600)`）。Windows 无 POSIX 语义，本用例只在 Unix 跑。
#[cfg(unix)]
#[test]
fn key_and_store_files_are_0600_on_unix() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().expect("tempdir");
    let s = Store::open(dir.path()).expect("open");
    let key_mode = std::fs::metadata(dir.path().join(FILE_KEY))
        .expect("stat key")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(key_mode, 0o600, "密钥文件必须是 0600");

    s.update(|_| ()).expect("persist");
    let main_mode = std::fs::metadata(dir.path().join(FILE_STORE))
        .expect("stat main")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(main_mode, 0o600, "主文件必须是 0600");
}
