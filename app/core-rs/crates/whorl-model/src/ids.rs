//! id 生成（与 Go 同算法：`shortRand` = 3 个随机字节的 hex，前缀照抄 Go store.go）。

use getrandom::fill;

use crate::ModelError;

fn hex_of(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0x0F)] as char);
    }
    out
}

/// Go `shortRand`：3 个随机字节 → 6 个 hex 字符。
pub fn short_rand() -> Result<String, ModelError> {
    let mut b = [0u8; 3];
    fill(&mut b)?;
    Ok(hex_of(&b))
}

/// `<prefix>_<shortRand>`：Go 里 `px_` / `grp_` / `acc_` / `ext_` / `scr_` / `run_` / `ws_` / `mem_` 都是这个形态。
pub fn new_id(prefix: &str) -> Result<String, ModelError> {
    Ok(format!("{prefix}_{}", short_rand()?))
}

/// Go `fmt.Sprintf("win_%s_%04d", shortRand(), d.Seq)`。
pub fn new_window_id(seq: i64) -> Result<String, ModelError> {
    Ok(format!("win_{}_{seq:04}", short_rand()?))
}

/// Go `ResetAPIKey`：24 个随机字节 → hex，拼在 `whorl_` 后面。
pub fn random_api_key() -> Result<String, ModelError> {
    let mut b = [0u8; 24];
    fill(&mut b)?;
    Ok(format!("whorl_{}", hex_of(&b)))
}
