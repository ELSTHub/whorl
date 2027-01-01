//! Window 模型 → Chromium 命令行参数 / 环境变量（Go `internal/kernel`）。
//!
//! `AliasModeChromium` 输出 C++ 原生 persona 参数；公开名字与 Go 导出符号对应（snake_case），
//! json 名与 Go tag 一致。

mod anchor;
pub mod args;
pub mod brandpak;
pub mod download;
pub mod explain;
mod manifest;
pub mod persona;
mod screenleak;
mod version;
#[cfg(any(windows, test))]
mod version_info;

pub use anchor::{
    default_window_height, default_window_width, screen_for_launch,
    screen_for_launch_from_expected, window_position, window_size,
};
pub use args::{
    Arg, DEFAULT_DISABLE_FEATURES, FONT_ENV_KEYS, LOCALE_ENV_KEYS, PROXY_FEATURE_DROPS, args,
    dedupe, desktop_pointer_blink_settings, env, explain, explain_all, explain_all_for,
    explain_for, extension_load_list, flag, host_device_profile, host_resolver_rules,
    ignored_window_fields_for_aliasmode, is_abs_path, is_positional, kernel_supports, kw,
    locale_to_accept_language, merge_blink_features, merge_blink_settings, override_env,
    platform_name, proxy_active, proxy_url, split_arg, touch_pointer_blink_settings_laptop,
    touch_pointer_blink_settings_tablet,
};
pub use brandpak::{
    BrandPatchConfig, BrandPatchReport, DEFAULT_BRAND_NAME, DEFAULT_FROM_BRAND, PakArchive,
    apply_brand_patch, needs_brand_patch, restore_brand_patch,
};
pub use download::{
    Cancel, FetchOptions, InstallOptions, InstallResult, Integrity, KernelError, KernelMeta,
    ProgressFn, StageFn, expected_digest, extract_archive, extract_tar_gz, extract_tar_xz,
    extract_tar_zst, extract_zip, fetch, file_sha256, install, integrity_of,
    kernel_root_dir_from_exec, normalize_sha256, verify_file, version_from_meta, write_kernel_meta,
};
pub use explain::{NativePersona, parse_fingerprint_explain, query_native_persona};
pub use manifest::{
    ENV_KERNEL_MANIFEST, Entry, KernelManifest, MACOS_EXEC_CANDIDATES, PLATFORM_LINUX,
    PLATFORM_MACOS, PLATFORM_WINDOWS, TARGET_LINUX_X64, TARGET_MACOS_ARM64, TARGET_MACOS_X64,
    TARGET_WINDOWS_X64, alt_exec_name, current_target, default_version, entries, entries_for,
    entries_for_target, exec_candidates, exec_candidates_for_target, exec_name, exec_name_for,
    find_installed_exec, find_installed_exec_for, load_manifest_from_env, load_manifest_source,
    lookup, lookup_dir, lookup_for, manifest_entries, parse_manifest_json, platform, platform_for,
    select_entry_for_target, target_for, validate_dir_name, validate_exec_rel_path,
};
pub use persona::{
    DriftField, EffectivePersona, GpuSource, KernelAlignmentReport, PersonaSource,
    kernel_drift_warnings, resolve_effective_persona, resolve_effective_persona_with_opts,
    validate_kernel_alignment,
};
pub use screenleak::{
    HeadfulScreenLeak, evaluate_headful_screen, expected_physical, expected_physical_from_expected,
    parse_xdpyinfo_dimensions,
};
pub use version::{parse_version, query_version};

use serde::{Deserialize, Serialize};
use whorl_fpgen::Fingerprint;
use whorl_model::Window;

/// Chromium 主版本号，用于内核门控（主线为 aliasmode-chromium 159）。
pub const KERNEL_MAJOR_CURRENT: i64 = 159;
/// `--fingerprint-search-engine` 的最低内核主版本。
pub const MIN_MAJOR_SEARCH_ENGINE: i64 = 144;
/// `--fingerprint-max-touch-points` 的最低内核主版本。
pub const MIN_MAJOR_MAX_TOUCH_POINTS: i64 = 144;
/// `--fingerprint-portable-cookies` 的最低内核主版本。
pub const MIN_MAJOR_PORTABLE_COOKIES: i64 = 144;

/// 内核风味。默认 `AliasModeChromium`（aliasmode-chromium 159 C++ 原生 persona）；
/// `MiniBlink` 是 Windows 嵌入式 DLL 内核，由 `whorl` 内置宿主进程加载（无 CDP）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KernelFlavor {
    /// aliasmode/aliasmode-chromium（159，C++ 原生 persona）。
    #[default]
    #[serde(rename = "aliasmode-chromium")]
    AliasModeChromium,
    /// MiniBlink（mb132_x64.dll）：嵌入式 Blink 内核，需宿主进程；无 CDP、无原生 persona。
    #[serde(rename = "miniblink")]
    MiniBlink,
}

impl KernelFlavor {
    /// 稳定的 serde / kernel.json / 环境变量字符串名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AliasModeChromium => "aliasmode-chromium",
            Self::MiniBlink => "miniblink",
        }
    }
}

impl std::fmt::Display for KernelFlavor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for KernelFlavor {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aliasmode-chromium" => Ok(Self::AliasModeChromium),
            "miniblink" => Ok(Self::MiniBlink),
            other => Err(format!("未知内核 flavor: {other:?}")),
        }
    }
}

/// 显式覆盖 flavor 的环境变量名。
pub const ENV_KERNEL_FLAVOR: &str = "WHORL_KERNEL_FLAVOR";

/// 在二进制所在目录及其上方最多 3 级（macOS `.app/Contents/MacOS/Chromium` 的
/// `kernel.json` 位于 `.app` 的上一级安装目录）查找 `"flavor"`。
fn flavor_from_kernel_json(bin: &std::path::Path) -> Option<KernelFlavor> {
    let mut cur = bin.parent();
    for _ in 0..=3 {
        let dir = cur?;
        let p = dir.join("kernel.json");
        if let Ok(bytes) = std::fs::read(&p)
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && let Some(raw) = v.get("flavor").and_then(serde_json::Value::as_str)
            && let Ok(flavor) = raw.parse::<KernelFlavor>()
        {
            return Some(flavor);
        }
        cur = dir.parent();
    }
    None
}

/// 用注入的环境读取器识别内核 flavor：`WHORL_KERNEL_FLAVOR`（合法即优先）→
/// 二进制目录/上三级 `kernel.json` 的 `"flavor"` → 默认 `AliasModeChromium`。
///
/// 旧 `kernel.json` 或环境变量里残留的 `"stock"` 不是合法 flavor，忽略并回落到 `AliasModeChromium`。
#[must_use]
pub fn detect_flavor_with_env<F: Fn(&str) -> String>(
    bin: &std::path::Path,
    getenv: F,
) -> KernelFlavor {
    let env = getenv(ENV_KERNEL_FLAVOR);
    if !env.trim().is_empty()
        && let Ok(f) = env.parse::<KernelFlavor>()
    {
        return f;
    }
    if let Some(f) = flavor_from_kernel_json(bin) {
        return f;
    }
    let lower = bin
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if lower.ends_with(".dll") || lower.contains("miniblink") || lower.contains("mb132") {
        return KernelFlavor::MiniBlink;
    }
    KernelFlavor::AliasModeChromium
}

/// 安装时写进 `kernel.json` 的 `"flavor"`：MiniBlink 归档/目录名识别为 `MiniBlink`，
/// 其余为 `AliasModeChromium`。
#[must_use]
pub fn manifest_flavor_for(url_or_dir: &str, dir_name: &str) -> KernelFlavor {
    let s = format!("{url_or_dir} {dir_name}").to_ascii_lowercase();
    if s.contains("miniblink") || s.contains("mb132") {
        KernelFlavor::MiniBlink
    } else {
        KernelFlavor::AliasModeChromium
    }
}

/// 进程环境版 flavor 识别。
#[must_use]
pub fn detect_flavor_from_path(bin: &std::path::Path) -> KernelFlavor {
    detect_flavor_with_env(bin, |k| {
        std::env::var(k)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    })
}

/// 网络链路结论（Go `kernel.Route`）：direct | system | relay。
///
/// json 名与 `whorl-net` 的 `Route`（netroute 输出）一致：`mode` / `proxyServer` / `source` / `noProxy`。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Route {
    /// direct | system | relay（只用于溯源与打印）。
    #[serde(default)]
    pub mode: String,
    /// 非空 → 输出 `--proxy-server=<值>` + 堵 DNS 泄漏的那几条。
    #[serde(default, rename = "proxyServer")]
    pub proxy_server: String,
    /// direct / env:HTTP_PROXY / relay-local / bound-proxy / relay-error / env:none。
    #[serde(default)]
    pub source: String,
    /// true → 输出 `--no-proxy-server`（仅在 `proxy_server` 为空时生效）。
    #[serde(default, rename = "noProxy")]
    pub no_proxy: bool,
}

/// 每次启动都不同、但和指纹无关的运行时参数（Go `kernel.Opts`）。
#[derive(Debug, Clone, Default)]
pub struct Opts {
    /// `--user-data-dir`。
    pub user_data_dir: std::path::PathBuf,
    /// `--remote-debugging-port`；仅 `debug_cdp` 为 true 且 >0 时输出。
    pub port: i64,
    /// 显式打开 CDP 调试端口（验收/排障/自动化测试）。生产默认 false（零 CDP）。
    pub debug_cdp: bool,
    /// 显式允许 `--no-sandbox`（仅无沙箱容器应急）。生产默认 false。
    pub no_sandbox: bool,
    /// 显式允许 `--enable-unsafe-swiftshader`（仅无 GPU 测试机）。生产默认 false。
    pub swiftshader: bool,
    /// 是否 `--headless=new`。
    pub headless: bool,
    /// headful 时的 DISPLAY（写进 Env，仅 unix 宿主有意义）。
    pub display: String,
    /// 内核二进制所在宿主（"linux" / "windows"）；空 = 编译目标。
    pub host_platform: String,
    /// 每环境 fontconfig 配置路径；非空且非 Windows 宿主时写 FONTCONFIG_FILE。
    pub font_config_file: String,
    /// 临时 MV3 注入扩展目录。
    pub extension_dir: std::path::PathBuf,
    /// 用户插件目录。
    pub user_extension_dirs: Vec<std::path::PathBuf>,
    /// 追加在最后的额外参数。
    pub extra_args: Vec<String>,
    /// 网络链路结论；None = 旧行为（proxy != nil 才走代理）。
    pub route: Option<Route>,
    /// 内核 flavor；默认 `AliasModeChromium`。
    pub flavor: KernelFlavor,
    /// aliasmode 的 `--fingerprint-noise`（仅存在性开关）。
    /// 由 launcher 按 `WHORL_KERNEL_NOISE` 覆盖或 `Window.fingerprint_noise` 传入。
    pub fingerprint_noise: bool,
    /// 显式配置屏幕宽（`<=0` 或小于窗口尺寸时不输出，让内核按 seed 抽取）。
    pub screen_width: i64,
    /// 显式配置屏幕高。
    pub screen_height: i64,
    /// 宿主机逻辑 CPU 核心数（`<=0` 表示不做上限 clamp；实际启动由 launcher 填入）。
    pub host_cpu_cores: i64,
    /// 宿主机物理内存总字节数（`0` 表示不做上限校验；超限时省略 `--fingerprint-device-memory`）。
    pub host_memory_bytes: u64,
    /// 本机硬件模式写入 `profile.screen` 的宿主机屏幕几何 `(w, h, aw, ah, dpr)`；None 用兜底值。
    pub host_screen: Option<(i64, i64, i64, i64, f64)>,
    /// 有头模式下无焦点后台启动（`no_activate && !headless` 时追加 `--start-minimized`）。默认 false。
    pub no_activate: bool,
    /// 本机 `whorl-extctl` 回调端口（>0 且走代理时仅将该回环端口加入 `--proxy-bypass-list`，
    /// 避免 `<-loopback>` 把 `/probe`、`/v1/injection/ready` 与 `/v1/control/ws` 误送进远端代理）。
    pub extctl_port: u16,
}

/// `env(w, o)`：进程环境变量（`K=V` 形态，与 Go `[]string` 逐项对应）。
#[must_use]
pub fn env_for(w: &Window, o: &Opts) -> Vec<String> {
    env(w, o)
}

/// `window_position` 的便捷入口：内部走 `whorl_fpgen::from_window`。
#[must_use]
pub fn window_position_for(w: &Window) -> (i64, i64) {
    let fp = whorl_fpgen::from_window(w);
    window_position(w, &fp)
}

/// 期望值直通：`whorl_fpgen::expected_for`。
#[must_use]
pub fn expected_for(w: &Window) -> whorl_fpgen::Expected {
    whorl_fpgen::expected_for(w)
}

/// 与 `Fingerprint` 组合的尺寸入口（`WindowSize(w, fp)` 的别名，便于按 Go 名检索）。
#[must_use]
pub fn window_size_of(w: &Window, fp: &Fingerprint) -> (i64, i64) {
    window_size(w, fp)
}

/// 托管内核根目录环境变量；桌面端用它把内核放到 `<安装目录>\kernel`，与数据目录分离。
pub const ENV_KERNEL_ROOT: &str = "WHORL_KERNEL_DIR";

/// 托管内核根目录：`WHORL_KERNEL_DIR`（非空时优先）→ `<home>/kernel`。
#[must_use]
pub fn kernel_root_dir(home: &std::path::Path) -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os(ENV_KERNEL_ROOT)
        .map(std::path::PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
    {
        return dir;
    }
    home.join("kernel")
}

/// 解析内核可执行文件：`env_kernel` 是 `WHORL_KERNEL` 的值（文件或目录），`home` 是 `<home>`。
///
/// 优先级：显式文件 → 显式目录（`<dir>/chrome(.exe)` 或 `<dir>/<版本>/chrome(.exe)` 取最高版本）
/// → `kernel_root_dir(home)` 同样两种布局。找不到返回 `None`。
#[must_use]
pub fn resolve_kernel(home: &str, env_kernel: &str) -> Option<std::path::PathBuf> {
    let name = exec_name();
    let chrome_in = |dir: &std::path::Path| -> Option<std::path::PathBuf> {
        let direct = dir.join(name);
        if let Ok(st) = std::fs::metadata(&direct)
            && st.is_file()
        {
            return Some(absolutize(&direct));
        }
        let mut best: Option<(String, std::path::PathBuf)> = None;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let p = ent.path().join(name);
                if let Ok(st) = std::fs::metadata(&p)
                    && st.is_file()
                {
                    let key = ent.file_name().to_string_lossy().into_owned();
                    if best.as_ref().is_none_or(|(k, _)| key > *k) {
                        best = Some((key, absolutize(&p)));
                    }
                }
            }
        }
        best.map(|(_, p)| p)
    };
    if !env_kernel.is_empty() {
        let p = std::path::Path::new(env_kernel);
        if let Ok(st) = std::fs::metadata(p)
            && st.is_file()
        {
            return Some(absolutize(p));
        }
        if let Some(found) = chrome_in(p) {
            return Some(found);
        }
    }
    if !home.is_empty()
        && let Some(found) = chrome_in(&kernel_root_dir(std::path::Path::new(home)))
    {
        return Some(found);
    }
    None
}

fn absolutize(p: &std::path::Path) -> std::path::PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}
