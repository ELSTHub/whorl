//! `.whorl` 加密信封（Argon2id + AES-256-GCM，原始 header 作为 AAD）。
//!
//! 加密使用 `aes_gcm::Aes256Gcm`（96 位 nonce、128 位 tag，输出 `ct‖tag`），下方内置 NIST CAVP 官方向量测试。

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

/// 信封魔数（8 字节）。
pub const BUNDLE_MAGIC: &[u8; 8] = b"WHORLBDL";
/// 信封版本。
pub const BUNDLE_VERSION: u16 = 1;
/// KDF 标识：Argon2id。
pub const KDF_ARGON2ID: u8 = 1;
/// AEAD 标识：AES-256-GCM。
pub const AEAD_AES_256_GCM: u8 = 1;
/// 默认 Argon2 内存（KiB）。
pub const DEFAULT_M_KIB: u32 = 65_536;
/// 默认 Argon2 迭代次数。
pub const DEFAULT_T_COST: u32 = 3;
/// 默认 Argon2 并行度。
pub const DEFAULT_P_COST: u32 = 1;
/// 导入允许的最小内存（KiB）。
pub const MIN_M_KIB: u32 = 8_192;
/// 导入允许的最大内存（KiB）。
pub const MAX_M_KIB: u32 = 262_144;
/// 导入允许的最小迭代次数。
pub const MIN_T_COST: u32 = 1;
/// 导入允许的最大迭代次数。
pub const MAX_T_COST: u32 = 16;
/// 导入允许的最小并行度。
pub const MIN_P_COST: u32 = 1;
/// 导入允许的最大并行度。
pub const MAX_P_COST: u32 = 8;
/// 最小 salt 长度（字节）。
pub const MIN_SALT_LEN: usize = 16;
/// 最大 salt 长度（字节）。
pub const MAX_SALT_LEN: usize = 64;
/// AES-GCM nonce 长度（字节）。
pub const NONCE_LEN: usize = 12;
/// 口令最小字符数。
pub const MIN_PASSPHRASE_CHARS: usize = 8;
/// 口令最大字节数。
pub const MAX_PASSPHRASE_BYTES: usize = 1024;
/// 信封最大字节数（512 MiB）。
pub const MAX_BUNDLE_BYTES: usize = 512 << 20;

const GCM_TAG_LEN: usize = 16;
const SALT_LEN_U8: u8 = MIN_SALT_LEN as u8;
const NONCE_LEN_U8: u8 = NONCE_LEN as u8;
const SALT_OFF: usize = 25; // magic(8)+version(2)+kdf(1)+aead(1)+m(4)+t(4)+p(4)+salt_len(1)
/// Longest supported bundle header. A streaming reader needs only this prefix.
pub const MAX_BUNDLE_HEADER_BYTES: usize = SALT_OFF + MAX_SALT_LEN + 1 + NONCE_LEN + 8;

/// 加密信封错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BundleError {
    #[error("口令长度不足（至少 {MIN_PASSPHRASE_CHARS} 个字符）")]
    PassphraseTooShort,
    #[error("口令过长（最多 {MAX_PASSPHRASE_BYTES} 字节）")]
    PassphraseTooLong,
    #[error("信封格式非法: {0}")]
    InvalidFormat(String),
    #[error("不支持的信封版本: {0}")]
    UnsupportedVersion(u16),
    #[error("KDF 参数越界: {0}")]
    ParamsOutOfBounds(String),
    #[error("解密失败（口令错误或数据损坏）")]
    DecryptionFailed,
    #[error("信封过大: {0} 字节")]
    TooLarge(usize),
    #[error("密码学操作失败: {0}")]
    Crypto(String),
}

/// 已解析的信封头。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleHeader {
    pub version: u16,
    pub kdf_id: u8,
    pub aead_id: u8,
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
    pub ct_len: u64,
}

/// 校验口令长度（字符数 >= 8，UTF-8 字节数 <= 1024；不 trim）。
pub fn validate_passphrase(passphrase: &str) -> Result<(), BundleError> {
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(BundleError::PassphraseTooShort);
    }
    if passphrase.len() > MAX_PASSPHRASE_BYTES {
        return Err(BundleError::PassphraseTooLong);
    }
    Ok(())
}

/// 使用默认 Argon2id 参数加密 tar.gz 明文为 `.whorl` 信封。
pub fn encrypt_bundle(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, BundleError> {
    encrypt_bundle_with_params(
        plaintext,
        passphrase,
        DEFAULT_M_KIB,
        DEFAULT_T_COST,
        DEFAULT_P_COST,
    )
}

/// 使用指定 Argon2id 参数加密（参数越界返回 `ParamsOutOfBounds`）。
pub fn encrypt_bundle_with_params(
    plaintext: &[u8],
    passphrase: &str,
    m_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Vec<u8>, BundleError> {
    validate_passphrase(passphrase)?;
    validate_kdf_params(m_kib, t_cost, p_cost)?;
    let header_len = SALT_OFF + MIN_SALT_LEN + 1 + NONCE_LEN + 8;
    if plaintext.len().saturating_add(GCM_TAG_LEN) > MAX_BUNDLE_BYTES.saturating_sub(header_len) {
        return Err(BundleError::TooLarge(plaintext.len()));
    }

    let mut salt = Zeroizing::new([0u8; MIN_SALT_LEN]);
    let mut nonce = Zeroizing::new([0u8; NONCE_LEN]);
    getrandom::fill(&mut salt[..])
        .and_then(|()| getrandom::fill(&mut nonce[..]))
        .map_err(|e| BundleError::Crypto(format!("getrandom: {e}")))?;
    let key = derive_key(passphrase, &salt[..], m_kib, t_cost, p_cost)?;

    let mut envelope = Vec::with_capacity(header_len + plaintext.len() + GCM_TAG_LEN);
    envelope.extend_from_slice(BUNDLE_MAGIC);
    envelope.extend_from_slice(&BUNDLE_VERSION.to_le_bytes());
    envelope.push(KDF_ARGON2ID);
    envelope.push(AEAD_AES_256_GCM);
    envelope.extend_from_slice(&m_kib.to_le_bytes());
    envelope.extend_from_slice(&t_cost.to_le_bytes());
    envelope.extend_from_slice(&p_cost.to_le_bytes());
    envelope.push(SALT_LEN_U8);
    envelope.extend_from_slice(&salt[..]);
    envelope.push(NONCE_LEN_U8);
    envelope.extend_from_slice(&nonce[..]);
    envelope.extend_from_slice(&((plaintext.len() as u64) + GCM_TAG_LEN as u64).to_le_bytes());

    let ct = aes256gcm_encrypt(&key, &nonce, &envelope, plaintext);
    envelope.extend_from_slice(&ct);
    Ok(envelope)
}

/// 解密 `.whorl` 信封，返回 tar.gz 明文。
pub fn decrypt_bundle(envelope: &[u8], passphrase: &str) -> Result<Vec<u8>, BundleError> {
    let (hdr, header_len) = parse_header(envelope)?;
    let key = derive_key(passphrase, &hdr.salt, hdr.m_kib, hdr.t_cost, hdr.p_cost)?;
    aes256gcm_decrypt(
        &key,
        &hdr.nonce,
        &envelope[..header_len],
        &envelope[header_len..],
    )
    .ok_or(BundleError::DecryptionFailed)
}

/// 解析信封头并校验边界，返回 `(header, header_len)`。
pub fn parse_header(envelope: &[u8]) -> Result<(BundleHeader, usize), BundleError> {
    parse_header_prefix(envelope, envelope.len())
}

/// Validate the header against the total byte count without reading ciphertext into memory.
pub fn parse_header_prefix(
    envelope: &[u8],
    envelope_len: usize,
) -> Result<(BundleHeader, usize), BundleError> {
    if envelope_len > MAX_BUNDLE_BYTES {
        return Err(BundleError::TooLarge(envelope_len));
    }
    if envelope.len() < SALT_OFF {
        return Err(invalid("header too short"));
    }
    if &envelope[..8] != BUNDLE_MAGIC {
        return Err(invalid("bad magic"));
    }
    let version = u16::from_le_bytes([envelope[8], envelope[9]]);
    if version != BUNDLE_VERSION {
        return Err(BundleError::UnsupportedVersion(version));
    }
    let kdf_id = envelope[10];
    if kdf_id != KDF_ARGON2ID {
        return Err(invalid(&format!("unsupported kdf_id {kdf_id}")));
    }
    let aead_id = envelope[11];
    if aead_id != AEAD_AES_256_GCM {
        return Err(invalid(&format!("unsupported aead_id {aead_id}")));
    }
    let m_kib = u32::from_le_bytes(envelope[12..16].try_into().map_err(|_| invalid("m_kib"))?);
    let t_cost = u32::from_le_bytes(envelope[16..20].try_into().map_err(|_| invalid("t_cost"))?);
    let p_cost = u32::from_le_bytes(envelope[20..24].try_into().map_err(|_| invalid("p_cost"))?);
    validate_kdf_params(m_kib, t_cost, p_cost)?;

    let salt_len = usize::from(envelope[24]);
    if !(MIN_SALT_LEN..=MAX_SALT_LEN).contains(&salt_len) {
        return Err(BundleError::ParamsOutOfBounds(format!(
            "salt_len {salt_len} out of {MIN_SALT_LEN}..={MAX_SALT_LEN}"
        )));
    }
    let salt_end = SALT_OFF + salt_len;
    if envelope.len() < salt_end + 1 + NONCE_LEN + 8 {
        return Err(invalid("truncated salt/nonce"));
    }
    let salt = envelope[SALT_OFF..salt_end].to_vec();
    let nonce_len = usize::from(envelope[salt_end]);
    if nonce_len != NONCE_LEN {
        return Err(invalid(&format!("nonce_len {nonce_len} != {NONCE_LEN}")));
    }
    let nonce_start = salt_end + 1;
    let nonce: [u8; NONCE_LEN] = envelope[nonce_start..nonce_start + NONCE_LEN]
        .try_into()
        .map_err(|_| invalid("nonce"))?;
    let header_len = nonce_start + NONCE_LEN + 8;
    let ct_len = u64::from_le_bytes(
        envelope[header_len - 8..header_len]
            .try_into()
            .map_err(|_| invalid("ct_len"))?,
    );
    if ct_len < GCM_TAG_LEN as u64
        || envelope_len.checked_sub(header_len).map(|len| len as u64) != Some(ct_len)
    {
        return Err(invalid(&format!(
            "ct_len {ct_len} mismatch with remaining body"
        )));
    }

    Ok((
        BundleHeader {
            version,
            kdf_id,
            aead_id,
            m_kib,
            t_cost,
            p_cost,
            salt,
            nonce,
            ct_len,
        },
        header_len,
    ))
}

fn invalid(msg: &str) -> BundleError {
    BundleError::InvalidFormat(msg.to_string())
}

fn validate_kdf_params(m_kib: u32, t_cost: u32, p_cost: u32) -> Result<(), BundleError> {
    for (name, v, min, max) in [
        ("m_kib", m_kib, MIN_M_KIB, MAX_M_KIB),
        ("t_cost", t_cost, MIN_T_COST, MAX_T_COST),
        ("p_cost", p_cost, MIN_P_COST, MAX_P_COST),
    ] {
        if !(min..=max).contains(&v) {
            return Err(BundleError::ParamsOutOfBounds(format!(
                "{name} {v} out of {min}..={max}"
            )));
        }
    }
    Params::new(m_kib, t_cost, p_cost, Some(32))
        .map_err(|e| BundleError::ParamsOutOfBounds(e.to_string()))?;
    Ok(())
}

fn derive_key(
    passphrase: &str,
    salt: &[u8],
    m_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Zeroizing<[u8; 32]>, BundleError> {
    validate_kdf_params(m_kib, t_cost, p_cost)?;
    let params = Params::new(m_kib, t_cost, p_cost, Some(32))
        .map_err(|e| BundleError::ParamsOutOfBounds(e.to_string()))?;
    let pass = Zeroizing::new(passphrase.as_bytes().to_vec());
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(&pass, salt, &mut key[..])
        .map_err(|e| BundleError::Crypto(e.to_string()))?;
    Ok(key)
}

fn aes256gcm_encrypt(key: &[u8; 32], nonce: &[u8; NONCE_LEN], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    cipher
        .encrypt(&Nonce::from(*nonce), Payload { msg: pt, aad })
        .expect("aes-256-gcm encrypt with valid key and nonce")
}

fn aes256gcm_decrypt(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ct_tag: &[u8],
) -> Option<Vec<u8>> {
    if ct_tag.len() < GCM_TAG_LEN {
        return None;
    }
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    cipher
        .decrypt(&Nonce::from(*nonce), Payload { msg: ct_tag, aad })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nist_cavp_aes256_gcm_vectors_match() {
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
                .collect()
        };
        // NIST CAVS gcmEncryptExtIV256.rsp vectors (96-bit IV, 128-bit tag).
        for (k, n, p, a, exp) in [
            (
                "92e11dcdaa866f5ce790fd24501f92509aacf4cb8b1339d50c9c1240935dd08b",
                "ac93a1a6145299bde902f21a",
                "2d71bcfa914e4ac045b2aa60955fad24",
                "1e0889016f67601c8ebea4943bc23ad6",
                "8995ae2e6df3dbf96fac7b7137bae67feca5aa77d51d4a0a14d9c51e1da474ab",
            ),
            (
                "7da3bccaffb3464178ca7c722379836db50ce0bfb47640b9572163865332e486",
                "c04fd2e701c3dc62b68738b3",
                "fd671cab1ee21f0df6bb610bf94f0e69",
                "fec0311013202e4ffdc4204926ae0ddf",
                "6be61b17b7f7d494a7cdf270562f37ba5e702a38323fe1160b780d17adad3e96",
            ),
            (
                "b52c505a37d78eda5dd34f20c22540ea1b58963cf8e5bf8ffa85f9f2492505b4",
                "516c33929df5a3284ff463d7",
                "",
                "",
                "bdc1ac884d332457a1d2664f168c76f0",
            ),
        ] {
            let key: [u8; 32] = hex(k).try_into().unwrap();
            let nonce: [u8; NONCE_LEN] = hex(n).try_into().unwrap();
            let (pt, aad, ct) = (hex(p), hex(a), hex(exp));
            assert_eq!(aes256gcm_encrypt(&key, &nonce, &aad, &pt), ct);
            assert_eq!(aes256gcm_decrypt(&key, &nonce, &aad, &ct), Some(pt));
        }
    }
}
