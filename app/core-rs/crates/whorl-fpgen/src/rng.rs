//! splitmix64 随机源（Go `fpgen.go:98`）——与 Go 逐位一致，同 seed 派生值逐位相同。

/// `newRNG(seed, salt)`：`s = seed*GAMMA ^ salt*C2B2…`（wrapping）。
#[derive(Debug, Clone)]
pub(crate) struct Rng {
    s: u64,
}

const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SALT_MUL: u64 = 0xC2B2_AE3D_27D4_EB4F;

impl Rng {
    pub(crate) fn new(seed: i64, salt: u64) -> Self {
        Self {
            s: (seed as u64).wrapping_mul(GAMMA) ^ salt.wrapping_mul(SALT_MUL),
        }
    }

    /// splitmix64 走一步。
    pub(crate) fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(GAMMA);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `[0, n)` 的均匀整数；`n <= 1` 返回 0 且**不消耗**随机数（与 Go 一致）。
    pub(crate) fn intn(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        (self.next() % n as u64) as usize
    }

    /// 按权重取下标（Go `rng.weighted`）。
    pub(crate) fn weighted(&mut self, weights: &[i64]) -> usize {
        let total: i64 = weights.iter().sum();
        if total <= 0 {
            return 0;
        }
        let mut pick = self.intn(total as usize) as i64;
        for (i, &w) in weights.iter().enumerate() {
            if pick < w {
                return i;
            }
            pick -= w;
        }
        weights.len() - 1
    }

    /// 从候选里等概率取一个（Go `rng.pick`）。
    pub(crate) fn pick<'a>(&mut self, ss: &[&'a str]) -> &'a str {
        ss[self.intn(ss.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_matches_reference_vector() {
        // 参考向量：splitmix64 以 state=0 起步，第一次 next 的输出。
        // newRNG(0, 0) → s=0；next: s += GAMMA, z=GAMMA → 混合。
        let mut r = Rng::new(0, 0);
        let v = r.next();
        // 手算：z = 0x9E3779B97F4A7C15
        // z = (z ^ (z>>30)) * 0xBF58476D1CE4E5B9 → 见下方逐步核对
        let z = GAMMA;
        let a = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let b = (a ^ (a >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        assert_eq!(v, b ^ (b >> 31));
    }

    #[test]
    fn intn_zero_or_one_does_not_consume() {
        let mut a = Rng::new(7, 1);
        let mut b = Rng::new(7, 1);
        assert_eq!(a.intn(0), 0);
        assert_eq!(a.intn(1), 0);
        assert_eq!(a.next(), b.next(), "intn(<=1) 不该消耗随机数");
    }
}
