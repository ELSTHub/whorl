//! WebGPU adapter info 派生（Go `webgpu.go`）。

use serde::{Deserialize, Serialize};

/// WebGPU `GPUAdapter.info` 的四个字段。由 GPU 串派生，不是独立采样值。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GPUAdapterInfo {
    #[serde(default, rename = "vendor")]
    pub vendor: String,
    #[serde(default, rename = "architecture")]
    pub architecture: String,
    #[serde(default, rename = "device")]
    pub device: String,
    #[serde(default, rename = "description")]
    pub description: String,
}

fn nvidia_arch(renderer: &str) -> &'static str {
    let r = renderer.to_uppercase();
    for (needle, arch) in [
        ("RTX 50", "blackwell"),
        ("RTX 40", "ada"),
        ("RTX 30", "ampere"),
        ("RTX 20", "turing"),
        ("GTX 16", "turing"),
        ("GTX 10", "pascal"),
        ("MX", "turing"),
        ("QUADRO", "turing"),
    ] {
        if r.contains(needle) {
            return arch;
        }
    }
    ""
}

fn intel_arch(renderer: &str) -> &'static str {
    let r = renderer.to_uppercase();
    if r.contains("ARC") {
        "xe-hpg"
    } else if r.contains("IRIS XE") || r.contains("IRIS(R) XE") {
        "gen-12lp"
    } else if r.contains("UHD GRAPHICS 7")
        || r.contains("UHD GRAPHICS 6")
        || r.contains("HD GRAPHICS 6")
        || r.contains("HD GRAPHICS 5")
    {
        "gen-9"
    } else if r.contains("IRIS PLUS") {
        "gen-11"
    } else {
        ""
    }
}

fn amd_arch(renderer: &str) -> &'static str {
    let r = renderer.to_uppercase();
    if r.contains("780M") || r.contains("760M") || r.contains("740M") {
        "gfx1103"
    } else if r.contains("RX 7") || r.contains("RADEON(TM) GRAPHICS") {
        "rdna-3"
    } else if r.contains("RX 6") {
        "rdna-2"
    } else if r.contains("RX 5") {
        "rdna-1"
    } else {
        ""
    }
}

fn apple_arch(renderer: &str) -> String {
    let r = renderer.to_uppercase();
    for g in ["M5", "M4", "M3", "M2", "M1"] {
        if r.contains(g) {
            return format!("apple-{}", g.to_lowercase());
        }
    }
    String::new()
}

/// 把 WebGL 的 `(vendor, renderer)` 串翻成 `GPUAdapterInfo`。
#[must_use]
pub fn web_gpu_adapter_for(vendor: &str, renderer: &str) -> GPUAdapterInfo {
    let mut info = GPUAdapterInfo::default();
    let src = format!("{vendor} {renderer}").to_lowercase();
    if src.contains("nvidia") {
        info.vendor = "nvidia".into();
        info.architecture = nvidia_arch(renderer).into();
    } else if src.contains("intel") {
        info.vendor = "intel".into();
        info.architecture = intel_arch(renderer).into();
    } else if src.contains("amd") || src.contains("radeon") {
        info.vendor = "amd".into();
        info.architecture = amd_arch(renderer).into();
    } else if src.contains("apple") {
        info.vendor = "apple".into();
        info.architecture = apple_arch(renderer);
    } else if src.contains("swiftshader") || src.contains("llvmpipe") {
        info.vendor = "google".into();
        info.architecture = "swiftshader".into();
    }
    info
}

/// 这个 OS 组合下 `navigator.gpu` 是否该存在。
#[must_use]
pub fn web_gpu_available(os_type: &str) -> bool {
    matches!(os_type, "windows" | "macos")
}

/// `getPreferredCanvasFormat()` 的取值；空串 = 不干预，用原生值。
#[must_use]
pub fn web_gpu_format_for(_os_type: &str) -> String {
    String::new()
}
