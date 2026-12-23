//! 内核 GPU 真值表（Go `gputable.go`）——与 vendor 内核 `--fingerprint-platform` 的表**逐条对齐**，
//! 索引规则 `index = seed % len(table)`。windows 13 条、macos 6 条；linux 内核不改写。

/// 内核表里的一条。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelGpuTier {
    pub vendor: &'static str,
    pub renderer: &'static str,
}

/// `--fingerprint-platform=windows` 的完整表，顺序即索引顺序（不可重排、不可插入）。
pub const KERNEL_GPU_WINDOWS: [KernelGpuTier; 13] = [
    KernelGpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x0000A7A0) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Intel)",
        renderer: "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (AMD)",
        renderer: "ANGLE (AMD, AMD Radeon(TM) Graphics (0x00001638) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (AMD)",
        renderer: "ANGLE (AMD, AMD Radeon 780M Graphics (0x00001900) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028E0) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028A0) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU (0x00002560) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3050 Laptop GPU (0x000025E2) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 5060 Ti (0x00002D04) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (NVIDIA)",
        renderer: "ANGLE (NVIDIA, NVIDIA GeForce RTX 5060 (0x00002D05) Direct3D11 vs_5_0 ps_5_0, D3D11)",
    },
];

/// `--fingerprint-platform=macos` 的表。
pub const KERNEL_GPU_MACOS: [KernelGpuTier; 6] = [
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M5, Unspecified Version)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
    },
    KernelGpuTier {
        vendor: "Google Inc. (Apple)",
        renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4 Pro, Unspecified Version)",
    },
];

/// Linux 档内核不做替换（值取决于宿主），保留常量让「为什么 linux 只能靠注入」可搜索。
pub const GPU_LINUX_KERNEL_PASS_THROUGH: bool = true;

/// 该 OS 的内核 GPU 表；linux 返回空切片（内核不改写）。
pub fn kernel_gpu_table(os_type: &str) -> &'static [KernelGpuTier] {
    match os_type {
        "macos" => &KERNEL_GPU_MACOS,
        "windows" => &KERNEL_GPU_WINDOWS,
        _ => &[],
    }
}

/// 内核在该 `(osType, seed)` 下会报的 `(vendor, renderer)`；linux 返回 `None`。
///
/// 与内核同一套索引（`seed % len`，负数折回非负）。注入层与 verify 都从这里取，
/// 保证「内核首帧」「注入层」「期望值」三处是同一个字符串。
#[must_use]
pub fn kernel_gpu_for(os_type: &str, seed: i64) -> Option<(String, String)> {
    let tbl = kernel_gpu_table(os_type);
    if tbl.is_empty() {
        return None;
    }
    let n = seed % tbl.len() as i64;
    let n = if n < 0 { n + tbl.len() as i64 } else { n };
    let t = &tbl[n as usize];
    Some((t.vendor.to_string(), t.renderer.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modulo_index() {
        for os in ["windows", "macos"] {
            let n = kernel_gpu_table(os).len() as i64;
            assert!(n > 0);
            for seed in 1..40 {
                let a = kernel_gpu_for(os, seed).unwrap().1;
                let b = kernel_gpu_for(os, seed + n).unwrap().1;
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn linux_pass_through() {
        assert!(kernel_gpu_for("linux", 880303).is_none());
    }
}
