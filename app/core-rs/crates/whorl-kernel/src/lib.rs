//! Window 模型 → Chromium 命令行参数 / 环境变量（Go `internal/kernel`）。
//!
//! 双层设计：`core` 只输出实测生效的 flag；`compat` 原样复刻原产品的 buildOptions。
//! 公开名字与 Go 导出符号对应（snake_case），json 名与 Go tag 一致。

mod anchor;
pub mod args;
pub mod download;
pub mod explain;
mod manifest;
mod screenleak;
mod version;

pub use anchor::{
    default_window_height, default_window_width, screen_for_launch, window_position, window_size,
};
pub use args::{
    Arg, DEFAULT_DISABLE_FEATURES, FONT_ENV_KEYS, LOCALE_ENV_KEYS, PROXY_FEATURE_DROPS, args,
    args_compat, args_core, clamp_device_memory, dedupe, desktop_pointer_blink_settings, env,
    explain, explain_all, explain_all_for, explain_for, extension_load_list, flag,
    host_resolver_rules, is_abs_path, is_positional, kernel_supports, kw,
    locale_to_accept_language, merge_blink_features, merge_blink_settings, override_env,
    platform_name, proxy_active, proxy_url, split_arg, touch_pointer_blink_settings_laptop,
    touch_pointer_blink_settings_tablet,
};
pub use download::{
    Cancel, FetchOptions, InstallOptions, InstallResult, Integrity, KernelError, KernelMeta,
    ProgressFn, StageFn, expected_digest, extract_archive, extract_tar_gz, extract_tar_xz,
    extract_tar_zst, extract_zip, fetch, file_sha256, install, integrity_of, normalize_sha256,
    verify_file, version_from_meta, write_kernel_meta,
};
pub use explain::{NativePersona, parse_fingerprint_explain, query_native_persona};
pub use manifest::{
    ENV_KERNEL_MANIFEST, Entry, KernelManifest, MACOS_EXEC_CANDIDATES, PLATFORM_LINUX,
    PLATFORM_MACOS, PLATFORM_WINDOWS, TARGET_LINUX_X64, TARGET_MACOS_ARM64, TARGET_MACOS_X64,
    TARGET_WINDOWS_X64, alt_exec_name, current_target, entries, entries_for, exec_candidates,
    exec_candidates_for_target, exec_name, exec_name_for, find_installed_exec,
    find_installed_exec_for, load_manifest_from_env, load_manifest_source, lookup, lookup_dir,
    lookup_for, manifest_entries, parse_manifest_json, platform, platform_for,
    select_entry_for_target, target_for, validate_dir_name, validate_exec_rel_path,
};
pub use screenleak::{
    HeadfulScreenLeak, evaluate_headful_screen, expected_physical, parse_xdpyinfo_dimensions,
};
pub use version::{parse_version, query_version};

use serde::{Deserialize, Serialize};
use whorl_fpgen::Fingerprint;
use whorl_model::Window;

/// Chromium 主版本号，用于内核门控（2026-12 起主线为 aliasmode-chromium 159）。
pub const KERNEL_MAJOR_CURRENT: i64 = 159;
/// `--fingerprint-search-engine` 的最低内核主版本。
pub const MIN_MAJOR_SEARCH_ENGINE: i64 = 144;
/// `--fingerprint-max-touch-points` 的最低内核主版本。
pub const MIN_MAJOR_MAX_TOUCH_POINTS: i64 = 144;
/// `--fingerprint-portable-cookies` 的最低内核主版本。
pub const MIN_MAJOR_PORTABLE_COOKIES: i64 = 144;

/// 内核风味。`AliasModeChromium` 是当前默认（aliasmode-chromium 159 C++ 原生席位），
/// `Adryfish` 保留旧 adryfish/fingerprint-chromium 150 兼容路径，`Stock` 用于本机官方
/// Chrome/Edge（不注入任何指纹 JS，也不输出 `--fingerprint*`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KernelFlavor {
    /// aliasmode/aliasmode-chromium（159，C++ 原生 persona）。
    #[default]
    #[serde(rename = "aliasmode-chromium")]
    AliasModeChromium,
    /// adryfish/fingerprint-chromium（旧 150 兼容路径）。
    #[serde(rename = "adryfish")]
    Adryfish,
    /// 官方/系统 Chrome、Edge（Playwright 或本机浏览器）。
    #[serde(rename = "stock")]
    Stock,
}

impl KernelFlavor {
    /// 稳定的 serde / kernel.json / 环境变量字符串名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AliasModeChromium => "aliasmode-chromium",
            Self::Adryfish => "adryfish",
            Self::Stock => "stock",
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
            "adryfish" => Ok(Self::Adryfish),
            "stock" => Ok(Self::Stock),
            other => Err(format!("未知内核 flavor: {other:?}")),
        }
    }
}

/// 显式覆盖 flavor 的环境变量名。
pub const ENV_KERNEL_FLAVOR: &str = "WHORL_KERNEL_FLAVOR";

/// 路径/目录名启发式（case-insensitive）。
fn flavor_from_path_str(path: &str) -> Option<KernelFlavor> {
    let l = path.replace('\\', "/").to_ascii_lowercase();
    if l.contains("aliasmode") || l.contains("apostate") {
        return Some(KernelFlavor::AliasModeChromium);
    }
    if l.contains("ungoogled-chromium")
        || l.contains("adryfish")
        || l.contains("fingerprint-chromium")
    {
        return Some(KernelFlavor::Adryfish);
    }
    let playwright = l.contains("chromium-")
        && (l.contains("chrome-win") || l.contains("chrome-linux") || l.contains("chrome-mac"));
    if playwright
        || l.contains("google chrome")
        || l.contains("msedge")
        || l.contains("microsoft edge")
    {
        return Some(KernelFlavor::Stock);
    }
    None
}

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
/// 二进制目录/上三级 `kernel.json` 的 `"flavor"` → 路径/目录名启发式 → 默认
/// `AliasModeChromium`。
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
    if let Some(f) = flavor_from_path_str(&bin.to_string_lossy()) {
        return f;
    }
    KernelFlavor::AliasModeChromium
}

/// 安装时根据清单 URL / 目录名决定写进 `kernel.json` 的 `"flavor"`。
/// 没命中任何特征时回落 `AliasModeChromium`（当前主线）。
#[must_use]
pub fn manifest_flavor_for(url_or_dir: &str, dir_name: &str) -> KernelFlavor {
    let probe = format!("{url_or_dir} {dir_name}");
    // 只看路径字符串本身，不受当前进程 `WHORL_KERNEL_FLAVOR` 影响。
    if let Some(f) = flavor_from_path_str(&probe) {
        return f;
    }
    KernelFlavor::AliasModeChromium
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

/// 参数模式（Go `kernel.Mode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// 只输出实测生效的 flag。
    #[default]
    Core,
    /// 兼容模式 buildOptions。
    Compat,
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
    /// 复刻旧基线（golden 对照用）：额外输出 --no-sandbox / --enable-automation /
    /// --enable-unsafe-swiftshader。生产永远 false；这些标志是页面可读的自曝面。
    pub legacy_baseline: bool,
    /// 是否 `--headless=new`。
    pub headless: bool,
    /// headful 时的 DISPLAY（写进 Env，仅 unix 宿主有意义）。
    pub display: String,
    /// 内核二进制所在宿主（"linux" / "windows"）；空 = 编译目标。
    pub host_platform: String,
    /// 打开内核自带的 canvas 噪声（默认关）。
    pub kernel_canvas_noise: bool,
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

/// 解析内核可执行文件：`env_kernel` 是 `WHORL_KERNEL` 的值（文件或目录），`home` 是 `<home>`。
///
/// 优先级：显式文件 → 显式目录（`<dir>/chrome(.exe)` 或 `<dir>/<版本>/chrome(.exe)` 取最高版本）
/// → `<home>/kernel` 同样两种布局。找不到返回 `None`。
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
        && let Some(found) = chrome_in(&std::path::Path::new(home).join("kernel"))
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
