//! 32 位定点混合（murmur3 fmix32）与随机十六进制串工具。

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

/// `Hash3(seed, a, b, c)`：稳定的 32 位散列（每步按有符号 `int32` 乘法回绕）。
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
