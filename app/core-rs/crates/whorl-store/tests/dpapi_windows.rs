#![cfg(windows)]

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::json;
use tempfile::TempDir;
use whorl_model::Window;
use whorl_store::{
    FILE_KEY, FILE_KEY_DPAPI, FILE_STORE, Store, StoreError, protect_key, unprotect_key,
};

const KEY: [u8; 32] = [0x3Au8; 32];
const NONCE: [u8; 12] = *b"DpapiNonce\x00\x01";

fn named_window(name: &str) -> Window {
    Window {
        name: name.to_string(),
        ..Window::default()
    }
}

fn seal_with_raw_key(plain: &[u8]) -> serde_json::Value {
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
    json!({
        "iv": BASE64.encode(NONCE),
        "authTag": BASE64.encode(tag),
        "data": BASE64.encode(body),
        "version": 1,
    })
}

#[test]
fn protect_and_unprotect_roundtrip() {
    let blob = protect_key(&KEY).expect("protect");
    assert_ne!(blob, KEY);
    assert!(blob.len() > KEY.len());
    assert_eq!(unprotect_key(&blob).expect("unprotect"), KEY);
    assert!(matches!(unprotect_key(&[]), Err(StoreError::KeyProtect(_))));
    assert!(matches!(
        unprotect_key(&blob[..blob.len() / 2]),
        Err(StoreError::KeyProtect(_))
    ));
}

#[test]
fn fresh_open_creates_only_dpapi_key_and_reopens() {
    let dir = TempDir::new().expect("tempdir");
    let store = Store::open(dir.path()).expect("fresh open");
    let dpapi_path = dir.path().join(FILE_KEY_DPAPI);
    let raw_path = dir.path().join(FILE_KEY);
    assert!(dpapi_path.is_file(), "应创建 main-store.key.dpapi");
    assert!(!raw_path.exists(), "不应创建明文 main-store.key");
    let blob = std::fs::read(&dpapi_path).expect("read dpapi key");
    assert!(
        !blob.windows(KEY.len()).any(|w| w == [0u8; 32]),
        "密文不应含零密钥"
    );
    let recovered = unprotect_key(&blob).expect("unprotect");
    assert_eq!(recovered.len(), 32);
    assert_ne!(recovered, [0u8; 32], "新密钥应来自随机源");

    store
        .add_window(named_window("dpapi-fresh"))
        .expect("save window");
    drop(store);

    let reopened = Store::open(dir.path()).expect("reopen");
    let windows = reopened.list_windows();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].name, "dpapi-fresh");
    assert!(!raw_path.exists(), "重开后仍不应出现明文密钥");
}

#[test]
fn legacy_raw_key_migrates_without_losing_existing_ciphertext() {
    let dir = TempDir::new().expect("tempdir");
    let raw_path = dir.path().join(FILE_KEY);
    let dpapi_path = dir.path().join(FILE_KEY_DPAPI);
    std::fs::write(&raw_path, KEY).expect("write legacy raw key");
    let plain = json!({
        "windows": [{"id": "win_legacy_1", "name": "legacy-migrated", "seed": 7}],
        "seq": 42
    });
    let envelope = seal_with_raw_key(&serde_json::to_vec(&plain).expect("plain json"));
    std::fs::write(
        dir.path().join(FILE_STORE),
        serde_json::to_vec(&envelope).expect("envelope json"),
    )
    .expect("write legacy store");

    let store = Store::open(dir.path()).expect("migrate and open");
    let data = store.data();
    assert_eq!(data.windows.len(), 1);
    assert_eq!(data.windows[0].id, "win_legacy_1");
    assert_eq!(data.windows[0].name, "legacy-migrated");
    assert_eq!(data.windows[0].seed, 7);
    assert_eq!(data.seq, 42);
    assert!(dpapi_path.is_file(), "迁移后应存在 .dpapi 文件");
    assert!(!raw_path.exists(), "迁移后应移除明文 main-store.key");
    let blob = std::fs::read(&dpapi_path).expect("read dpapi key");
    assert_eq!(unprotect_key(&blob).expect("unprotect"), KEY);
    assert!(
        !blob.windows(KEY.len()).any(|w| w == KEY),
        "密文不应含明文密钥"
    );

    store
        .add_window(named_window("after-migration"))
        .expect("save with migrated key");
    drop(store);
    assert!(!raw_path.exists());

    let reopened = Store::open(dir.path()).expect("reopen migrated store");
    let names: Vec<String> = reopened
        .list_windows()
        .into_iter()
        .map(|w| w.name)
        .collect();
    assert_eq!(names, ["legacy-migrated", "after-migration"]);
}

#[test]
fn corrupt_dpapi_key_errors_without_regenerating_or_overwriting() {
    let dir = TempDir::new().expect("tempdir");
    let seed = Store::open(dir.path()).expect("fresh open");
    seed.add_window(named_window("before-corruption"))
        .expect("seed data");
    drop(seed);

    let dpapi_path = dir.path().join(FILE_KEY_DPAPI);
    let raw_path = dir.path().join(FILE_KEY);
    let original_main = std::fs::read(dir.path().join(FILE_STORE)).expect("read main store");
    let corrupt = b"corrupt-dpapi-key-material";
    std::fs::write(&dpapi_path, corrupt).expect("corrupt dpapi key");

    let err = Store::open(dir.path()).expect_err("corrupt DPAPI key must fail open");
    assert!(matches!(err, StoreError::KeyProtect(_)), "{err:?}");
    assert_eq!(
        std::fs::read(&dpapi_path).expect("read dpapi key"),
        corrupt,
        "失败时不得覆写 .dpapi"
    );
    assert!(!raw_path.exists(), "失败时不得生成明文密钥");
    assert_eq!(
        std::fs::read(dir.path().join(FILE_STORE)).expect("read main store"),
        original_main,
        "失败时不得改动主存储"
    );

    // 合法 DPAPI 密文但解出的明文不是 32 字节同样必须拒绝，且保留原文件。
    let wrong_len = protect_key(&[0x5Au8; 16]).expect("protect 16-byte secret");
    std::fs::write(&dpapi_path, &wrong_len).expect("write wrong-length blob");
    let err = Store::open(dir.path()).expect_err("wrong key length must fail open");
    assert!(matches!(err, StoreError::KeyProtect(_)), "{err:?}");
    assert_eq!(
        std::fs::read(&dpapi_path).expect("read dpapi key"),
        wrong_len
    );
    assert!(!raw_path.exists());
}
