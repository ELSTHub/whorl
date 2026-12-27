//! golden 互通：Go `export_golden_test.go` 导出的 `store/roundtrip.json` 与 `store/empty-store.json`。
//!
//! - Go 写的信封（固定 key `a0..bf`）Rust 必须解出与 `plaintext` 按值相等的数据；
//! - Rust 用同一把 key 加密后的信封：iv 12 B / tag 16 B / data 无 tag，再解回明文；
//! - Rust 加密固定 golden Data 得到的信封落成 `store/rust-envelope.json`，由 Go
//!   `TestRustEnvelopeDecrypts` 解密并与 `goldenData()` 比对（端到端互认）；
//! - 空库 `Open` 之后的 `Data` 形状（时间戳清零）与 Go 逐值相等。

use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use whorl_store::{Data, FILE_CENTER_DEFAULT_APPLIED, Store};

fn testdata() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

/// 读 golden 里的 `keyHex` → 32 字节 key。
fn golden_key(fixture: &Value) -> [u8; 32] {
    let hex = fixture["keyHex"].as_str().expect("keyHex");
    assert_eq!(hex.len(), 64, "AES-256 key 应是 32 字节");
    let mut key = [0u8; 32];
    for (i, slot) in key.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("hex");
    }
    key
}

/// Go 的 nil slice 序列化为 `null`；Rust 的 `Vec` 统一为 `[]`（生成器的 `null_to_empty`）。
/// 两者是同一个语义（无元素），比对前把夹具里的 `null` 归一成 `[]`。
fn normalize_nil_vecs(v: &mut Value) {
    const VEC_KEYS: &[&str] = &[
        "pluginId",
        "windowIds",
        "steps",
        "logs",
        "slaveIds",
        "windows",
        "proxies",
        "groups",
        "accounts",
        "extensions",
        "scripts",
        "runs",
        "workspaces",
        "members",
        "quotas",
    ];
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if child.is_null() && VEC_KEYS.contains(&k.as_str()) {
                    *child = Value::Array(Vec::new());
                } else {
                    normalize_nil_vecs(child);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                normalize_nil_vecs(child);
            }
        }
        _ => {}
    }
}

fn expected_plaintext(fixture: &Value) -> Value {
    let mut expected = fixture["plaintext"].clone();
    normalize_nil_vecs(&mut expected);
    expected
}

/// 仅用于 golden 夹具的确定性 nonce（生产路径走 `getrandom`）。取 ASCII "RustGolden\0\x01"。
const RUST_ENVELOPE_NONCE: [u8; 12] = *b"RustGolden\x00\x01";

/// 用指定 key + nonce 做一次 AES-256-GCM 封装，输出与 `Store::encrypt` 相同形状的信封：
/// `iv` 12 B、`authTag` 拆自 RustCrypto `ct‖tag` 的最后 16 B、`data` 纯密文、`version` 1。
fn seal_with_fixed_nonce(key: &[u8; 32], nonce: [u8; 12], plain: &[u8]) -> Value {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    let n = Nonce::from(nonce);
    let sealed = cipher
        .encrypt(
            &n,
            Payload {
                msg: plain,
                aad: &[],
            },
        )
        .expect("AES-GCM seal");
    assert!(sealed.len() >= 16, "密文至少含 16 B tag");
    let (body, tag) = sealed.split_at(sealed.len() - 16);
    json!({
        "iv": BASE64.encode(nonce),
        "authTag": BASE64.encode(tag),
        "data": BASE64.encode(body),
        "version": 1,
    })
}

/// 生成并检查 `store/rust-envelope.json`：固定 golden key + 固定 nonce + `goldenData()` 对应的
/// Rust 序列化明文。夹具不存在时写盘；存在时逐值比对（确定性加密，应永远相等）。
/// Go 侧 `TestRustEnvelopeDecrypts` 读同一份文件解密并比对。
#[test]
fn rust_envelope_fixture_is_deterministic_and_decrypts_to_golden_data() {
    let dir = testdata();
    let fixture = whorl_golden::load_json(&dir, "store/roundtrip.json");
    let key = golden_key(&fixture);
    let expected: Data =
        serde_json::from_value(expected_plaintext(&fixture)).expect("Go plaintext → Data");
    let plain = serde_json::to_vec_pretty(&expected).expect("serialize golden Data");
    let envelope = seal_with_fixed_nonce(&key, RUST_ENVELOPE_NONCE, &plain);

    // 形状自检：与 Store 实际产出的信封逐段一致。
    let (iv, tag, body, version) = (
        BASE64
            .decode(envelope["iv"].as_str().expect("iv"))
            .expect("iv b64"),
        BASE64
            .decode(envelope["authTag"].as_str().expect("authTag"))
            .expect("tag b64"),
        BASE64
            .decode(envelope["data"].as_str().expect("data"))
            .expect("data b64"),
        envelope["version"].as_u64(),
    );
    assert_eq!(iv.len(), 12);
    assert_eq!(tag.len(), 16);
    assert!(!body.is_empty());
    assert_eq!(version, Some(1));
    assert_eq!(iv, RUST_ENVELOPE_NONCE, "iv 就是固定 nonce 的 base64");

    let generated = json!({
        "keyHex": fixture["keyHex"].clone(),
        "envelope": envelope,
        "note": "RustCrypto AES-256-GCM; deterministic test-only nonce; consumed by Go TestRustEnvelopeDecrypts",
    });
    let path = dir.join("store/rust-envelope.json");
    let on_disk: Value = if path.exists() {
        whorl_golden::load_json(&dir, "store/rust-envelope.json")
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create testdata/store");
        }
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&generated).expect("fixture json"),
        )
        .expect("write rust-envelope.json");
        generated.clone()
    };
    assert_eq!(
        on_disk, generated,
        "Rust 信封夹具与当前实现输出不一致；确认加密逻辑未变，或删除夹具重生成"
    );

    // 自检：Rust 自己的 Store 也能解开这份夹具并还原整份 Data。
    let home = tempfile::tempdir().expect("tempdir");
    // 排除一次性布局迁移，以便逐值核对加密夹具。
    std::fs::write(home.path().join(FILE_CENTER_DEFAULT_APPLIED), []).expect("migration marker");
    std::fs::write(home.path().join("main-store.key"), key).expect("write key");
    std::fs::write(
        home.path().join("main-store.json"),
        serde_json::to_vec(&on_disk["envelope"]).expect("envelope json"),
    )
    .expect("write main-store.json");
    let store = Store::open(home.path()).expect("Rust 应能解开自己写的信封");
    assert_eq!(
        store.data(),
        expected,
        "Rust 解回的数据应与 golden Data 逐值相等"
    );
}

#[test]
fn go_envelope_decrypts_with_rustcrypto_and_matches_plaintext() {
    let dir = testdata();
    let fixture = whorl_golden::load_json(&dir, "store/roundtrip.json");
    assert_eq!(fixture["nonceBytes"], 12);
    assert_eq!(fixture["tagBytes"], 16);
    assert_eq!(fixture["envelope"]["version"], 1);
    for field in ["iv", "authTag", "data"] {
        assert!(fixture["envelope"][field].is_string(), "信封缺字段 {field}");
    }

    let home = tempfile::tempdir().expect("tempdir");
    std::fs::write(home.path().join(FILE_CENTER_DEFAULT_APPLIED), []).expect("migration marker");
    let key = golden_key(&fixture);
    std::fs::write(home.path().join("main-store.key"), key).expect("write key");
    let raw = serde_json::to_vec(&fixture["envelope"]).expect("serialize envelope");
    std::fs::write(home.path().join("main-store.json"), raw).expect("write store");

    let store = Store::open(home.path()).expect("Rust 必须能解开 Go 写的密文");
    let actual = store.data();
    // 落盘数据含 Go 写的全部集合；与 Go 明文按值比对（不自己和自己比）。
    let actual_value = serde_json::to_value(&actual).expect("serialize actual");
    assert_eq!(
        actual_value,
        expected_plaintext(&fixture),
        "Rust 解出的数据与 Go 明文不一致（null slice 已按空 Vec 归一）"
    );
}

#[test]
fn plaintext_roundtrip_value_equal_to_go_fixture() {
    let dir = testdata();
    let fixture = whorl_golden::load_json(&dir, "store/roundtrip.json");
    let expected: Data =
        serde_json::from_value(expected_plaintext(&fixture)).expect("Go plaintext → Data");
    let actual = serde_json::to_value(&expected).expect("Data → Value");
    // 直接比 plaintext 字段（按值，null slice 归一为空 Vec）。
    assert_eq!(
        actual,
        expected_plaintext(&fixture),
        "Go 明文与 Rust 解析后重序列化应按值相等"
    );
}

#[test]
fn rust_encrypt_roundtrip_and_envelope_segments() {
    let dir = testdata();
    let fixture = whorl_golden::load_json(&dir, "store/roundtrip.json");
    let key = golden_key(&fixture);
    let expected: Data = serde_json::from_value(expected_plaintext(&fixture)).expect("plaintext");

    let home = tempfile::tempdir().expect("tempdir");
    std::fs::write(home.path().join("main-store.key"), key).expect("write key");
    let store = Store::open(home.path()).expect("open empty");
    // Replace 整份数据并落盘（触发 Rust 加密）。
    store
        .update(|d| {
            *d = expected.clone();
            d.updated_at = 0;
        })
        .expect("persist");

    let raw = std::fs::read(home.path().join("main-store.json")).expect("read main-store.json");
    let env: Value = serde_json::from_slice(&raw).expect("envelope json");
    assert_eq!(env["version"], 1);
    let env_obj = env.as_object().expect("object");
    let mut keys: Vec<&str> = env_obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["authTag", "data", "iv", "version"]);
    let iv = BASE64
        .decode(env["iv"].as_str().expect("iv"))
        .expect("iv b64");
    let tag = BASE64
        .decode(env["authTag"].as_str().expect("authTag"))
        .expect("tag b64");
    let body = BASE64
        .decode(env["data"].as_str().expect("data"))
        .expect("data b64");
    assert_eq!(iv.len(), 12, "Rust 加密的 iv 必须 12 字节");
    assert_eq!(tag.len(), 16, "Rust 加密的 authTag 必须 16 字节");
    assert!(body.len() > 16, "data 是纯密文，不含 tag");
    // 密文里不能出现明文标记。
    let raw_text = String::from_utf8_lossy(&raw);
    for marker in ["win_golden_0001", "MAIL_SECRET", "pw<>"] {
        assert!(!raw_text.contains(marker), "明文 {marker} 出现在密文信封里");
    }

    // 重开 → Rust 能解开自己写的密文。
    let reopened = Store::open(home.path()).expect("reopen");
    let back = reopened.data();
    assert_eq!(back.windows.len(), 2);
    assert_eq!(back.windows[0].name, expected.windows[0].name);
    assert_eq!(back.mail.password, expected.mail.password);
    assert_eq!(back.seq, expected.seq);
    // 除 updatedAt（由 persist 写入当前时间）外全部按值相等。
    let mut normalized = back.clone();
    normalized.updated_at = expected.updated_at;
    assert_eq!(normalized, expected);

    // 篡改 authTag 后必须解密失败（GCM 认证）。
    let mut tampered = env.clone();
    let mut tag_bytes = tag;
    tag_bytes[0] ^= 0xFF;
    tampered["authTag"] = json!(BASE64.encode(tag_bytes));
    std::fs::write(
        home.path().join("main-store.json"),
        serde_json::to_vec(&tampered).expect("json"),
    )
    .expect("write tampered");
    let reopened = Store::open(home.path());
    assert!(reopened.is_err(), "篡改 authTag 后 Open 必须失败");
}

#[test]
fn empty_store_shape_matches_go_fixture() {
    let dir = testdata();
    let home = tempfile::tempdir().expect("tempdir");
    let store = Store::open(home.path()).expect("open empty");
    let mut d = store.data();
    assert!(
        d.windows.is_empty()
            && d.proxies.is_empty()
            && d.groups.is_empty()
            && d.accounts.is_empty()
            && d.extensions.is_empty()
            && d.scripts.is_empty()
            && d.runs.is_empty(),
        "空库的 7 个集合都必须是空 Vec（Go 侧 Snapshot 显式置成空切片）"
    );
    for w in &mut d.workspaces {
        w.created_at = 0;
    }
    for m in &mut d.members {
        m.created_at = 0;
    }
    d.updated_at = 0;

    let actual = serde_json::to_value(&d).expect("serialize");
    let mut expected = whorl_golden::load_json(&dir, "store/empty-store.json");
    normalize_nil_vecs(&mut expected);
    assert_eq!(actual, expected, "空库形状与 Go 夹具不一致");
    // 同时走 golden 的 JSON 断言入口（按解析后的值比对）：把 Rust 的 [] 还原成 Go 夹具里的
    // nil slice 形态（`slaveIds: null`）再交给断言；其余字段原样比。
    let mut for_golden = actual.clone();
    for_golden["sync"]["slaveIds"] = Value::Null;
    whorl_golden::assert_json(&dir, "store/empty-store.json", &for_golden);

    // 空库打开后应已有 default 工作空间 / 默认额度 / owner 成员（未落盘也要有）。
    assert_eq!(store.data().workspaces.len(), 1);
    assert_eq!(store.data().workspaces[0].id, "default");
    assert_eq!(store.data().quotas[0].max_windows, 200);
    assert_eq!(store.data().members[0].id, "mem_local_owner");
    #[cfg(windows)]
    {
        assert!(home.path().join("main-store.key.dpapi").exists());
        assert!(
            !home.path().join("main-store.key").exists(),
            "Windows 新密钥应只以 DPAPI 密文落盘"
        );
    }
    #[cfg(not(windows))]
    assert!(home.path().join("main-store.key").exists());
    assert!(
        !home.path().join("main-store.json").exists(),
        "首次打开不主动落盘（与 Go 一致）"
    );
}
