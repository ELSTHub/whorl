//! 注入脚本里 `hash3` / `delta8` / `deltaF` 的 Go 镜像（Go `hash.go`）。
//!
//! 32 位定点混合（murmur3 fmix32），没有浮点状态、跨版本可复现。

/// murmur3 `fmix32` 终混。
#[must_use]
pub fn mix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

/// `Hash3(seed, a, b, c)`：稳定的 32 位散列（每步按有符号 `int32` 乘法回绕，与 Go 一致）。
#[must_use]
pub fn hash3(seed: u32, a: i32, b: i32, c: i32) -> u32 {
    let mut h = seed;
    h = (((h ^ u32::from_ne_bytes(a.to_ne_bytes())) as i32).wrapping_mul(0x27d4_eb2du32 as i32))
        as u32;
    h = (((h ^ u32::from_ne_bytes(b.to_ne_bytes())) as i32).wrapping_mul(0x1656_67b1u32 as i32))
        as u32;
    h = (((h ^ u32::from_ne_bytes(c.to_ne_bytes())) as i32).wrapping_mul(0x1b87_3593u32 as i32))
        as u32;
    mix32(h)
}

/// `Delta8`：−2..+2 的整数偏移（符号取最低位、幅度取第 8..15 位）。
#[must_use]
pub fn delta8(seed: u32, a: i32, b: i32, c: i32) -> i32 {
    let u = hash3(seed, a, b, c);
    let sign = if u & 1 == 1 { 1 } else { -1 };
    let mag = if (u >> 8) & 0xff < 6 { 2 } else { 1 };
    sign * mag
}

/// `DeltaFloat`：以 0 为中心、幅度为 `amp` 的连续偏移。
#[must_use]
pub fn delta_float(seed: u32, a: i32, b: i32, c: i32, amp: f64) -> f64 {
    let u = hash3(seed, a, b, c);
    (f64::from(u) / 4_294_967_296.0 - 0.5) * amp
}

/// `StringHash`：FNV-1a 32 位。
#[must_use]
pub fn string_hash(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in s.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 系统熵源读 4 字节（`getrandom` 0.4 的 `fill`）；失败返回 `None`。
fn rand4() -> Option<[u8; 4]> {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).ok()?;
    Some(b)
}
/// `SessionSalt`：每会话一次性随机盐；`0` 回退为 `1`；熵源不可用时固定 `0x5bd1e995`。
#[must_use]
pub fn session_salt() -> u32 {
    match rand4() {
        None => 0x5bd1_e995,
        Some(b) => {
            let v = u32::from_le_bytes(b);
            if v == 0 { 1 } else { v }
        }
    }
}

/// `randHex6`：6 字节（12 位小写十六进制）随机串；熵源不可用时 `000000000000`。
#[must_use]
pub fn rand_hex6() -> String {
    let mut b = [0u8; 6];
    if getrandom::fill(&mut b).is_err() {
        return "000000000000".to_string();
    }
    let mut s = String::with_capacity(12);
    for x in b {
        use std::fmt::Write as _;
        let _ = write!(s, "{x:02x}");
    }
    s
}
