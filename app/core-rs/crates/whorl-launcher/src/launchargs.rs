//! `PlanLaunch`：启动参数的**唯一**构造入口（Go `launchargs.go`）。
//!
//! `Open()` 与 `/args` 端点都只走这里，谁都不许再自己拼 `kernel.Opts`——两边各自拼参数
//! 就一定会漂移，漂移的后果是"验收工具看不见真实启动参数"。
//!
//! 另含用户插件目录过滤（`usable_plugin_dirs`）与扩展就绪检查（`inject_ext_ready`）。

use std::path::{Path, PathBuf};

use serde::Serialize;
use whorl_model::Window;

use crate::deps::kernel;
use crate::{DIR_INJECT_EXT, DIR_PLUGINS, DIR_PROFILES, LauncherError, safe_name};

/// "环境 id → 用户扩展目录列表"的解析钩子类型。
pub type BoundExtensionsFn<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// 一次启动的输入里，`LaunchRequest` 除 Window 之外的开关（Go `launchConfig` + `LaunchRequest`）。
///
/// 字段刻意都是"纯数据"：同一个请求喂给真启动和 `/args`，结果必须逐项相同。
#[derive(Default)]
pub struct LaunchOpts<'a> {
    /// 窗口绑定的代理（`proxy != nil` 时走代理三件套；`route` 非 None 时由它一元决定）。
    pub proxy: Option<&'a whorl_model::Proxy>,
    /// `--remote-debugging-port`；0 = 不输出。
    pub port: i64,
    /// 是否 `--headless=new`。
    pub headless: bool,
    /// headful 时的 DISPLAY（写进 Env，仅 unix 宿主有意义）。
    pub display: String,
    /// 追加在最后的额外参数。
    pub extra_args: Vec<String>,
    /// 关掉注入扩展（排障 / 对照实验）。
    pub no_extension: bool,
    /// 已写好的扩展目录；空则按 profile 现状推导。
    pub ext_dir: Option<PathBuf>,
    /// 网络链路的结论（`netroute.Resolution.KernelRoute()`）；None = 旧行为（只看 proxy）。
    pub route: Option<kernel::Route>,
    /// 已写好的 fontconfig 配置路径（`inject.WriteFcShield` 的产物）；空 = 不启用字体屏蔽。
    pub font_shield: String,
    /// "环境 → 用户扩展目录"的解析钩子（server 注入）；None = 不启用用户扩展。
    pub bound_extensions: Option<BoundExtensionsFn<'a>>,
    /// 内核可执行文件；None 则 [`kernelpath::resolve_kernel`]。
    pub bin: Option<PathBuf>,
    /// 显式打开 CDP 调试端口（验收/排障）。生产默认 false（零 CDP）。
    pub debug_cdp: bool,
    /// 显式允许 --no-sandbox（无沙箱容器应急）。
    pub no_sandbox: bool,
    /// 显式允许 --enable-unsafe-swiftshader（无 GPU 测试机）。
    pub swiftshader: bool,
    /// 有头模式下无焦点后台启动（`no_activate && !headless` 时追加 `--start-minimized`）。
    pub no_activate: bool,
    /// 一次性临时 profile 目录覆盖；`Some` 时替代 `<home>/profiles/<safeName(id)>`。
    pub ephemeral_profile_dir: Option<PathBuf>,
    /// 本机 `whorl-extctl` 回调端口（>0 时在代理模式下放行 `127.0.0.1:<port>` 绕过远端代理）。
    pub extctl_port: u16,
    /// 宿主机逻辑 CPU 核心数（`<=0` 表示不做上限 clamp；真实启动/规划由调用方填入）。
    pub host_cpu_cores: i64,
    /// 宿主机物理内存总字节数（`0` 表示不做上限校验；真实启动/规划由调用方填入）。
    pub host_memory_bytes: u64,
}

impl std::fmt::Debug for LaunchOpts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchOpts")
            .field("proxy", &self.proxy)
            .field("port", &self.port)
            .field("headless", &self.headless)
            .field("display", &self.display)
            .field("extra_args", &self.extra_args)
            .field("no_extension", &self.no_extension)
            .field("ext_dir", &self.ext_dir)
            .field("route", &self.route)
            .field("font_shield", &self.font_shield)
            .field("bound_extensions", &self.bound_extensions.is_some())
            .field("bin", &self.bin)
            .field("no_activate", &self.no_activate)
            .field("ephemeral_profile_dir", &self.ephemeral_profile_dir)
            .finish()
    }
}

/// 构造结果：内核命令行、环境变量、以及它们落在哪（Go `LaunchPlan` + 第二轮 Open 要用的 bin / cwd）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchPlan {
    /// 内核可执行文件（找不到为空路径）。
    pub bin: PathBuf,
    /// 内核 argv（含 `--load-extension`、启动页位置参数、ExtraArgs）。
    pub args: Vec<String>,
    /// `kernel.Env` 的结果（未与宿主环境合并；真启动用 `override_env` 合并）。
    pub env: Vec<String>,
    /// 进程工作目录 = profile 目录（Go `cmd.Dir = profileDir`）。
    pub cwd: PathBuf,
    /// `--load-extension` 清单（注入扩展在第一位，其余为用户扩展）。
    pub extensions: Vec<PathBuf>,
    /// 实际采用的注入扩展目录（Go `LaunchPlan.ExtDir`）：没有可读 manifest / 被关掉时为空路径。
    pub ext_dir: PathBuf,
    /// 用户插件目录（Go `kernel.Opts.UserExtensionDirs`）：`usablePluginDirs` + `BoundExtensions` 去重后的结果。
    pub user_extension_dirs: Vec<PathBuf>,
    /// `<home>/profiles/<safeName(id)>`。
    pub profile_dir: PathBuf,
    /// `--user-data-dir`（与 profile_dir 相同）。
    pub user_data_dir: PathBuf,
}

/// 某个窗口的数据目录（与 Open 同源）：`<home>/profiles/<safeName(windowID)>`。
#[must_use]
pub fn profile_dir(home: &Path, window_id: &str) -> PathBuf {
    home.join(DIR_PROFILES).join(safe_name(window_id))
}

/// 判断"这个 profile 里到底有没有扩展"的轻量检查（Go `injectExtReady`）。
///
/// 只看 manifest.json 存在还不够：可能是写入中途崩掉留下的残骸。
#[must_use]
pub fn inject_ext_ready(dir: &Path) -> bool {
    if dir.as_os_str().is_empty() {
        return false;
    }
    let Ok(b) = std::fs::read(dir.join("manifest.json")) else {
        return false;
    };
    let Ok(m) = serde_json::from_slice::<serde_json::Value>(&b) else {
        return false;
    };
    if m.get("manifest_version").and_then(|v| v.as_i64()) != Some(3) {
        return false;
    }
    let Some(scripts) = m.get("content_scripts").and_then(|v| v.as_array()) else {
        return false;
    };
    if scripts.is_empty() {
        return false;
    }
    match std::fs::metadata(dir.join("inject.js")) {
        Ok(st) => st.is_file() && st.len() > 0,
        Err(_) => false,
    }
}

/// 过滤用户插件目录：只保留真实存在且含 manifest.json 的目录（Go `usablePluginDirs`）。
///
/// Chromium 对 `--load-extension` 里的坏路径会丢弃整个扩展加载，所以"配置错了"必须
/// 降级成"这个插件不装"。非绝对路径按"插件库 id"解释：`<home>/plugins/<id>`。
/// 硬拒绝 UNC（`\\` / `//`）与任何含 `..` 成分的路径，防远程目录与越界注入。
#[must_use]
pub fn usable_plugin_dirs(home: &Path, dirs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(dirs.len());
    for d in dirs {
        let d = d.trim();
        if d.is_empty() {
            continue;
        }
        if d.starts_with(r"\\")
            || d.starts_with("//")
            || d.split(['/', '\\']).any(|seg| seg == "..")
        {
            tracing::info!(
                target: "inject",
                plugin = %d,
                "忽略非法插件路径 {d:?}（UNC 或含 .. 成分）"
            );
            continue;
        }
        let path = if crate::paths::is_abs(d) {
            PathBuf::from(d)
        } else {
            home.join(DIR_PLUGINS).join(crate::paths::base(d))
        };
        let manifest = path.join("manifest.json");
        match std::fs::metadata(&manifest) {
            Ok(st) if !st.is_dir() => out.push(path),
            _ => tracing::info!(
                target: "inject",
                plugin = %d,
                path = %path.display(),
                "忽略插件 {:?}（{} 下没有可读的 manifest.json）",
                d,
                path.display()
            ),
        }
    }
    out
}

/// 解析"这个环境要加载的用户扩展目录"（Go `userExtDirs`）。
///
/// 两条来源并列：`PluginID`（插件库 id 或绝对路径）在前，`BoundExtensions` 钩子在后；
/// 去重交给 `extension_load_list` 之前先做一次（它对重复目录会丢弃整条列表）。
#[must_use]
pub fn user_ext_dirs(
    home: &Path,
    w: &Window,
    bound: Option<BoundExtensionsFn<'_>>,
) -> Vec<PathBuf> {
    let mut out = usable_plugin_dirs(home, &w.plugin_id);
    let Some(bound) = bound else {
        return out;
    };
    let mut seen: Vec<String> = out
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    for d in bound(&w.id) {
        if d.is_empty() || seen.contains(&d) {
            continue;
        }
        // 扩展被删掉但绑定关系还在时，宁可少装一个，也不能让 --load-extension 整条失效。
        let manifest = Path::new(&d).join("manifest.json");
        match std::fs::metadata(&manifest) {
            Ok(st) if !st.is_dir() => {}
            _ => {
                tracing::info!(target: "inject", dir = %d, "跳过扩展目录 {:?}（没有可读的 manifest.json）", d);
                continue;
            }
        }
        seen.push(d.clone());
        out.push(PathBuf::from(d));
    }
    out
}

/// 构造一次启动的全部产物。**真启动和 `/args` 都必须走这里。**（Go `PlanLaunch`）
pub fn plan_launch(
    home: &Path,
    w: &Window,
    opts: &LaunchOpts<'_>,
) -> Result<LaunchPlan, LauncherError> {
    let profile_dir = opts
        .ephemeral_profile_dir
        .clone()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| profile_dir(home, &w.id));

    // 先解析内核路径：flavor 来自路径/`kernel.json`/`WHORL_KERNEL_FLAVOR`（收敛为 AliasModeChromium）。
    let explicit_bin = opts.bin.clone().filter(|b| !b.as_os_str().is_empty());
    let bin = explicit_bin.unwrap_or_else(crate::kernelpath::resolve_kernel);
    let mut flavor = kernel::detect_flavor_from_path(&bin);
    if w.core_type == whorl_model::core_type::MINIBLINK {
        flavor = kernel::KernelFlavor::MiniBlink;
    }
    if flavor == kernel::KernelFlavor::MiniBlink {
        // MiniBlink 不是 Chromium CLI：真实启动由内置宿主进程 `whorl __miniblink-host` 承担。
        // `/args` 与真实启动共用本规划，看到的 argv 就是宿主实际被拉起的形态。
        let host_cfg = profile_dir.join("miniblink-host.json");
        let host_exe = std::env::var("WHORL_MINIBLINK_HOST").unwrap_or_else(|_| {
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "whorl".to_string())
        });
        return Ok(LaunchPlan {
            bin: PathBuf::from(host_exe),
            args: vec![
                "__miniblink-host".to_string(),
                "--config".to_string(),
                host_cfg.to_string_lossy().into_owned(),
            ],
            env: Vec::new(),
            cwd: profile_dir.clone(),
            extensions: Vec::new(),
            ext_dir: PathBuf::new(),
            user_extension_dirs: Vec::new(),
            profile_dir: profile_dir.clone(),
            user_data_dir: profile_dir,
        });
    }
    let fingerprint_noise = resolve_fingerprint_noise(w.fingerprint_noise);

    let mut ext_dir = opts.ext_dir.clone().unwrap_or_default();
    if ext_dir.as_os_str().is_empty() && !opts.no_extension {
        // 只在磁盘上确实有可读 manifest 时才认这个目录：否则 /args 会宣称
        // 一个真实启动不会带的参数（内核遇到不存在的扩展目录会丢弃整个列表）。
        let cand = profile_dir.join(DIR_INJECT_EXT);
        if inject_ext_ready(&cand) {
            ext_dir = cand;
        }
    }

    let user_ext_dirs = user_ext_dirs(home, w, opts.bound_extensions);

    let mut kopts = kernel::Opts {
        user_data_dir: profile_dir.clone(),
        port: opts.port,
        headless: opts.headless,
        display: opts.display.clone(),
        extra_args: opts.extra_args.clone(),
        extension_dir: ext_dir.clone(),
        user_extension_dirs: user_ext_dirs.clone(),
        // Route 直接透传：参数层"走不走代理"由它一元决定。
        route: opts.route.clone(),
        // 字体屏蔽：把配置路径透传给参数层，由它写 FONTCONFIG_FILE。
        font_config_file: opts.font_shield.clone(),
        debug_cdp: opts.debug_cdp,
        no_sandbox: opts.no_sandbox,
        swiftshader: opts.swiftshader,
        no_activate: opts.no_activate,
        extctl_port: opts.extctl_port,
        host_cpu_cores: opts.host_cpu_cores,
        host_memory_bytes: opts.host_memory_bytes,
        host_screen: if !w.allowed_local_fonts.is_empty() || w.hide_media_devices {
            Some(whorl_proc::host_screen_css_geometry())
        } else {
            None
        },
        ..kernel::Opts::default()
    };
    kopts.flavor = flavor;
    kopts.fingerprint_noise = fingerprint_noise;
    let env = kernel::env(w, &kopts);
    let args = kernel::args(w, opts.proxy, &kopts);
    let extensions = kernel::extension_load_list(&ext_dir, &user_ext_dirs);
    let user_data_dir = kopts.user_data_dir.clone();
    Ok(LaunchPlan {
        bin,
        args,
        env,
        cwd: profile_dir.clone(),
        extensions,
        ext_dir,
        user_extension_dirs: user_ext_dirs,
        profile_dir,
        user_data_dir,
    })
}

fn parse_env_bool(env_val: Option<&str>) -> Option<bool> {
    match env_val?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// 解析 aliasmode-chromium 的 `--fingerprint-noise`（仅存在性开关）最终布尔值。
///
/// 优先级：
/// 1. 环境变量 `WHORL_KERNEL_NOISE` 显式覆盖（`1/true/on/yes` 强制开，`0/false/off/no` 强制关）；
/// 2. 未设置环境变量时，遵循单窗口配置 `Window.fingerprint_noise`（新建窗口默认 `true`，
///    用户可在单窗口面板里按需关闭）。
#[must_use]
pub fn resolve_fingerprint_noise(window_noise: bool) -> bool {
    resolve_fingerprint_noise_with(
        window_noise,
        std::env::var("WHORL_KERNEL_NOISE").ok().as_deref(),
    )
}

fn resolve_fingerprint_noise_with(window_noise: bool, env_val: Option<&str>) -> bool {
    parse_env_bool(env_val).unwrap_or(window_noise)
}

/// 解析 `--enable-unsafe-swiftshader` 最终布尔值。
///
/// 优先级：
/// 1. 单次调用显式指定（HTTP body `swiftshader` / 查询参数 `?swiftshader=` / CLI `--swiftshader`）；
/// 2. 环境变量 `WHORL_SWIFTSHADER`（`1/true/on/yes` 开启，`0/false/off/no` 关闭）；
/// 3. 默认 `false`（桌面有 GPU 机器不输出该降级参数）。
#[must_use]
pub fn resolve_swiftshader(explicit: Option<bool>) -> bool {
    resolve_swiftshader_with(explicit, std::env::var("WHORL_SWIFTSHADER").ok().as_deref())
}

fn resolve_swiftshader_with(explicit: Option<bool>, env_val: Option<&str>) -> bool {
    explicit
        .or_else(|| parse_env_bool(env_val))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: &str) -> Window {
        whorl_model::Window {
            id: id.to_string(),
            name: "t".to_string(),
            os_type: "windows".to_string(),
            language_view: "en-US".to_string(),
            timezone: "UTC".to_string(),
            startup_url: "about:blank".to_string(),
            ..whorl_model::Window::default()
        }
    }

    fn write_ext(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"WhorlInject","version":"1.0","content_scripts":[{"matches":["<all_urls>"],"js":["inject.js"],"run_at":"document_start"}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("inject.js"), b"/*x*/").unwrap();
    }

    /// 对应 Go server.TestArgsIncludesExtensionsWithoutRunning：profile 里写了完整扩展目录后，
    /// 规划结果必须立刻带 `--load-extension`，且没配插件时列表只有一项。
    #[test]
    fn args_include_extensions_without_running() {
        let home = tempfile::tempdir().unwrap();
        let w = win("win ext/1");
        let pd = profile_dir(home.path(), &w.id);

        // 没有扩展目录：不带 --load-extension
        let plan = plan_launch(home.path(), &w, &LaunchOpts::default()).unwrap();
        assert!(
            plan.args
                .iter()
                .all(|a| !a.starts_with("--load-extension="))
        );
        assert!(plan.extensions.is_empty());

        write_ext(&pd.join(DIR_INJECT_EXT));
        let plan = plan_launch(home.path(), &w, &LaunchOpts::default()).unwrap();
        let got = plan
            .args
            .iter()
            .find_map(|a| a.strip_prefix("--load-extension="))
            .unwrap_or_else(|| {
                panic!(
                    "profile 里已有扩展目录，plan 仍不体现 --load-extension: {:?}",
                    plan.args
                )
            });
        assert!(
            got.contains(DIR_INJECT_EXT),
            "--load-extension 值不对: {got}"
        );
        assert!(!got.contains(','), "未配置插件时不该有多项目录: {got}");
        assert!(
            plan.args
                .iter()
                .all(|a| !a.starts_with("--disable-extensions-except")),
            "启动参数不得包含 --disable-extensions-except: {:?}",
            plan.args
        );
        // profile 目录名里的 `/` 被替换成 `_`（safeName），路径仍落在 <home>/profiles 下。
        assert_eq!(pd, home.path().join(DIR_PROFILES).join("win_ext_1"));
        assert_eq!(plan.cwd, pd);
        assert_eq!(plan.user_data_dir, pd);
        assert_eq!(plan.extensions, vec![pd.join(DIR_INJECT_EXT)]);
    }

    /// no_extension 关掉注入扩展：磁盘上有目录也不带。
    #[test]
    fn no_extension_skips_dir_on_disk() {
        let home = tempfile::tempdir().unwrap();
        let w = win("w");
        write_ext(&profile_dir(home.path(), "w").join(DIR_INJECT_EXT));
        let opts = LaunchOpts {
            no_extension: true,
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts).unwrap();
        assert!(
            plan.args
                .iter()
                .all(|a| !a.starts_with("--load-extension="))
        );
    }

    /// 残骸目录（manifest 有但 inject.js 为空）不算就绪。
    #[test]
    fn inject_ext_ready_rejects_partial_dir() {
        let home = tempfile::tempdir().unwrap();
        let d = home.path().join("ext");
        std::fs::create_dir_all(&d).unwrap();
        assert!(!inject_ext_ready(&d), "空目录");
        std::fs::write(
            d.join("manifest.json"),
            r#"{"manifest_version":2,"content_scripts":[{"matches":["<all_urls>"]}]}"#,
        )
        .unwrap();
        assert!(!inject_ext_ready(&d), "manifest_version 必须是 3");
        std::fs::write(
            d.join("manifest.json"),
            r#"{"manifest_version":3,"content_scripts":[]}"#,
        )
        .unwrap();
        assert!(!inject_ext_ready(&d), "content_scripts 不能为空");
        std::fs::write(
            d.join("manifest.json"),
            r#"{"manifest_version":3,"content_scripts":[{"matches":["<all_urls>"],"js":["inject.js"]}]}"#,
        )
        .unwrap();
        assert!(!inject_ext_ready(&d), "inject.js 缺失");
        std::fs::write(d.join("inject.js"), b"").unwrap();
        assert!(!inject_ext_ready(&d), "inject.js 为空");
        std::fs::write(d.join("inject.js"), b"// ok").unwrap();
        assert!(inject_ext_ready(&d));
    }

    /// 对应 Go kernel.TestArgsStartupURLIsBare 相关：启动页是位置参数，不带 `--`，排在 ExtraArgs 之前。
    #[test]
    fn startup_url_is_bare_positional() {
        let home = tempfile::tempdir().unwrap();
        let mut w = win("w");
        w.startup_url = "https://example.com/start?a=1".to_string();
        let opts = LaunchOpts {
            port: 9333,
            debug_cdp: true,
            extra_args: vec!["--app=https://x".to_string()],
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts).unwrap();
        let idx = plan
            .args
            .iter()
            .position(|a| a == &w.startup_url)
            .expect("启动页必须在 argv 里");
        assert!(!plan.args[idx].starts_with('-'), "启动页不能带 -- 前缀");
        assert_eq!(
            plan.args.last().map(String::as_str),
            Some("--app=https://x")
        );
        assert!(
            plan.args
                .iter()
                .any(|a| a == "--remote-debugging-port=9333")
        );
        // about:blank 不进 argv
        w.startup_url = "about:blank".to_string();
        let plan = plan_launch(home.path(), &w, &LaunchOpts::default()).unwrap();
        assert!(!plan.args.iter().any(|a| a == "about:blank"));
    }

    /// 用户插件：绝对路径 / 插件库 id 两种写法都解析；坏路径被过滤。
    #[test]
    fn user_plugin_dirs_resolved_and_filtered() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(DIR_PLUGINS).join("demo")).unwrap();
        std::fs::write(
            home.path()
                .join(DIR_PLUGINS)
                .join("demo")
                .join("manifest.json"),
            "{}",
        )
        .unwrap();
        let abs = tempfile::tempdir().unwrap();
        std::fs::write(abs.path().join("manifest.json"), "{}").unwrap();

        let mut w = win("w");
        w.plugin_id = vec![
            "demo".to_string(),
            "missing".to_string(),
            abs.path().to_string_lossy().into_owned(),
            " ".to_string(),
        ];
        let dirs = usable_plugin_dirs(home.path(), &w.plugin_id);
        assert_eq!(
            dirs,
            vec![
                home.path().join(DIR_PLUGINS).join("demo"),
                abs.path().to_path_buf()
            ]
        );

        // 钩子目录重复 / 缺 manifest 的都被去掉
        let bound = |_id: &str| {
            vec![
                dirs[0].to_string_lossy().into_owned(),
                home.path().to_string_lossy().into_owned(),
            ]
        };
        let merged = user_ext_dirs(home.path(), &w, Some(&bound));
        assert_eq!(merged, dirs);

        // 清单里只有注入扩展 + 两个用户目录，顺序：注入扩展在前
        let mut inject = home.path().to_path_buf();
        inject.push("whorl-inject-ext");
        let list = kernel::extension_load_list(&inject, &dirs);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], inject);
    }

    /// `usable_plugin_dirs` 硬拒绝 UNC（\\ / //）与 `..` 成分，即使目标磁盘上确实存在 manifest.json。
    #[test]
    fn usable_plugin_dirs_rejects_unc_and_dotdot() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("manifest.json"), "{}").unwrap();

        // 在 home 根也放 manifest，旧代码对 ".." 会拼出 <home>/plugins/.. 从而误命中 home。
        std::fs::write(home.path().join("manifest.json"), "{}").unwrap();

        // `..` 拼回原目录：磁盘上存在 manifest，但必须被拒绝
        let with_dotdot = format!(
            "{}/sub/..",
            outside.path().to_string_lossy().replace('\\', "/")
        );
        assert!(usable_plugin_dirs(home.path(), &[with_dotdot]).is_empty());
        assert!(usable_plugin_dirs(home.path(), &["..".to_string()]).is_empty());
        assert!(usable_plugin_dirs(home.path(), &["demo/../../other".to_string()]).is_empty());

        // 常规 UNC 形态
        let unc = vec![
            r"\\server\share\plugin".to_string(),
            "//server/share/plugin".to_string(),
            r"\\127.0.0.1\C$\plugin".to_string(),
        ];
        assert!(usable_plugin_dirs(home.path(), &unc).is_empty());

        // 磁盘上确实存在的路径换成 UNC/双斜杠前缀后也必须被拒绝
        let outside_str = outside.path().to_string_lossy().into_owned();
        let double_slash = format!("//{}", outside_str.trim_start_matches('/'));
        assert!(usable_plugin_dirs(home.path(), &[double_slash]).is_empty());
        #[cfg(windows)]
        {
            let verbatim = format!(r"\\?\{outside_str}");
            assert!(outside.path().join("manifest.json").exists());
            assert!(usable_plugin_dirs(home.path(), &[verbatim]).is_empty());
        }

        // 非 UNC 本地绝对路径（home 外部 tempdir）仍按既有特征兼容
        let ok = usable_plugin_dirs(home.path(), &[outside_str]);
        assert_eq!(ok, vec![outside.path().to_path_buf()]);
    }

    #[test]
    fn proxy_and_route_decide_proxy_flags() {
        let home = tempfile::tempdir().unwrap();
        let w = win("w");
        let px = whorl_model::Proxy {
            protocol: "socks5".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1080,
            ..whorl_model::Proxy::default()
        };
        let opts = LaunchOpts {
            proxy: Some(&px),
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts).unwrap();
        assert!(
            plan.args
                .iter()
                .any(|a| a == "--proxy-server=socks5://127.0.0.1:1080")
        );
        assert!(plan.args.iter().any(|a| a == "--dns-over-https-mode=off"));
        // 走代理时 disable-features 不含 DNS 三项
        let df = plan
            .args
            .iter()
            .find(|a| a.starts_with("--disable-features="))
            .unwrap();
        assert!(!df.contains("AsyncDns") && !df.contains("DnsOverHttps"));

        // Route{NoProxy} 压过 proxy：显式 --no-proxy-server，不输出 --proxy-server
        let opts = LaunchOpts {
            proxy: Some(&px),
            route: Some(kernel::Route {
                mode: "direct".to_string(),
                no_proxy: true,
                ..kernel::Route::default()
            }),
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts).unwrap();
        assert!(plan.args.iter().any(|a| a == "--no-proxy-server"));
        assert!(!plan.args.iter().any(|a| a.starts_with("--proxy-server=")));
        // Go 的 DefaultDisableFeatures 本来就是一张不含 DNS 三项的 16 项表，
        // 所以 direct / proxy 两种模式下 disable-features 逐字相同（见 kernel/network_args_test.go）。
        let df = plan
            .args
            .iter()
            .find(|a| a.starts_with("--disable-features="))
            .unwrap();
        assert!(!df.contains("AsyncDns") && !df.contains("DnsOverHttps"));
        let df_proxy = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                proxy: Some(&px),
                ..LaunchOpts::default()
            },
        )
        .unwrap()
        .args
        .into_iter()
        .find(|a| a.starts_with("--disable-features="))
        .unwrap();
        assert_eq!(*df, df_proxy, "direct 不应错误剔除/追加 disable-features");
    }

    #[test]
    fn env_has_locale_triplet_and_display_only_on_headful() {
        let home = tempfile::tempdir().unwrap();
        let mut w = win("w");
        w.language_view = "de-DE".to_string();
        w.timezone = "Europe/Berlin".to_string();
        let opts = LaunchOpts {
            bin: Some(
                home.path()
                    .join("aliasmode-chromium-159.0.8154.34-windows-x64")
                    .join("chrome.exe"),
            ),
            display: ":99".to_string(),
            font_shield: "/tmp/fonts.conf".to_string(),
            ..LaunchOpts::default()
        };
        let plan = plan_launch(home.path(), &w, &opts).unwrap();
        for want in [
            "TZ=Europe/Berlin",
            "LANG=de-DE",
            "LANGUAGE=de-DE",
            "LC_ALL=de-DE",
        ] {
            assert!(
                plan.env.iter().any(|e| e == want),
                "env 缺 {want}: {:?}",
                plan.env
            );
        }
        if cfg!(windows) {
            assert!(!plan.env.iter().any(|e| e.starts_with("DISPLAY=")));
            assert!(!plan.env.iter().any(|e| e.starts_with("FONTCONFIG_FILE=")));
        } else {
            assert!(plan.env.iter().any(|e| e == "DISPLAY=:99"));
            assert!(
                plan.env
                    .iter()
                    .any(|e| e == "FONTCONFIG_FILE=/tmp/fonts.conf")
            );
            assert!(plan.env.iter().any(|e| e == "FONTCONFIG_PATH=/etc/fonts"));
        }
        // aliasmode 用 --fingerprint-locale 写 persona 语言
        assert!(
            plan.args
                .iter()
                .any(|a| a == "--fingerprint-locale=de-DE,de")
        );
    }

    #[test]
    fn resolve_bin_first_sets_flavor_and_aliasmode_args() {
        let home = tempfile::tempdir().unwrap();
        let w = win("w");
        let pd = profile_dir(home.path(), &w.id);
        write_ext(&pd.join(DIR_INJECT_EXT));
        // 内核路径名字像 aliasmode-chromium → flavor=AliasModeChromium。
        let bin = home
            .path()
            .join("aliasmode-chromium-159.0.8154.34-windows-x64")
            .join("chrome.exe");
        let plan = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                bin: Some(bin),
                headless: true,
                ..LaunchOpts::default()
            },
        )
        .unwrap();
        assert!(plan.bin.to_string_lossy().contains("aliasmode-chromium"));
        let want_platform = if cfg!(target_os = "macos") {
            "--fingerprint-platform=macos"
        } else if cfg!(target_os = "linux") {
            "--fingerprint-platform=linux"
        } else {
            "--fingerprint-platform=windows"
        };
        assert!(
            plan.args.iter().any(|a| a == want_platform),
            "expected {want_platform} in {:?}",
            plan.args
        );
        assert!(
            plan.args
                .iter()
                .any(|a| a.starts_with("--fingerprint-locale="))
        );
        assert!(
            plan.args
                .iter()
                .any(|a| a.starts_with("--fingerprint-timezone="))
        );
        assert!(!plan.args.iter().any(|a| a.starts_with("--timezone=")));
        assert!(
            !plan
                .args
                .iter()
                .any(|a| a.starts_with("--fingerprint-noise"))
        );
        assert!(plan.args.iter().any(|a| a.starts_with("--load-extension=")));
    }

    #[test]
    fn aliasmode_wires_window_fingerprint_noise_as_bare_flag() {
        let home = tempfile::tempdir().unwrap();
        let mut w = win("noisy");
        w.fingerprint_noise = true;
        let pd = profile_dir(home.path(), &w.id);
        write_ext(&pd.join(DIR_INJECT_EXT));
        let bin = home
            .path()
            .join("aliasmode-chromium-159.0.8154.34-windows-x64")
            .join("chrome.exe");
        let plan = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                bin: Some(bin),
                headless: true,
                ..LaunchOpts::default()
            },
        )
        .unwrap();
        assert!(
            plan.args.iter().any(|a| a == "--fingerprint-noise"),
            "expected bare --fingerprint-noise when window.fingerprint_noise=true: {:?}",
            plan.args
        );
        assert!(
            !plan
                .args
                .iter()
                .any(|a| a.starts_with("--fingerprint-noise=")),
            "must never emit =true/=false form: {:?}",
            plan.args
        );
    }

    #[test]
    fn resolve_fingerprint_noise_env_overrides_window_setting() {
        assert!(resolve_fingerprint_noise_with(true, None));
        assert!(!resolve_fingerprint_noise_with(false, None));
        assert!(resolve_fingerprint_noise_with(true, Some("")));
        assert!(!resolve_fingerprint_noise_with(true, Some("0")));
        assert!(!resolve_fingerprint_noise_with(true, Some("false")));
        assert!(!resolve_fingerprint_noise_with(true, Some("OFF")));
        assert!(!resolve_fingerprint_noise_with(true, Some("no")));
        assert!(resolve_fingerprint_noise_with(false, Some("1")));
        assert!(resolve_fingerprint_noise_with(false, Some("true")));
        assert!(resolve_fingerprint_noise_with(false, Some("on")));
        assert!(resolve_fingerprint_noise_with(false, Some("YES")));
    }

    #[test]
    fn resolve_swiftshader_priority_explicit_then_env_then_false() {
        assert!(!resolve_swiftshader_with(None, None));
        assert!(!resolve_swiftshader_with(None, Some("invalid")));
        assert!(resolve_swiftshader_with(None, Some("1")));
        assert!(resolve_swiftshader_with(None, Some("TRUE")));
        assert!(!resolve_swiftshader_with(None, Some("0")));
        assert!(!resolve_swiftshader_with(Some(false), Some("1")));
        assert!(resolve_swiftshader_with(Some(true), Some("0")));
    }

    #[test]
    fn legacy_daily_profile_json_still_launches_aliasmode_with_extensions() {
        // 旧 store 残留 profileMode=daily 的 JSON 反序列化后忽略该字段，仍走指纹内核与注入扩展。
        let home = tempfile::tempdir().unwrap();
        let w: Window = serde_json::from_value(serde_json::json!({
            "id": "daily",
            "name": "t",
            "osType": "windows",
            "profileMode": "daily"
        }))
        .unwrap();
        w.validate().unwrap();
        let pd = profile_dir(home.path(), &w.id);
        write_ext(&pd.join(DIR_INJECT_EXT));
        let bin = home
            .path()
            .join("aliasmode-chromium-159.0.8154.34-windows-x64")
            .join("chrome.exe");
        let plan = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                bin: Some(bin),
                headless: true,
                ..LaunchOpts::default()
            },
        )
        .unwrap();
        assert!(plan.args.iter().any(|a| a.starts_with("--fingerprint=")));
        assert!(plan.args.iter().any(|a| a.starts_with("--load-extension=")));
        assert!(
            plan.args
                .iter()
                .all(|a| !a.starts_with("--disable-extensions-except"))
        );
    }

    #[test]
    fn override_env_drops_same_named_keys() {
        let base = vec![
            "PATH=/bin".to_string(),
            "LANGUAGE=zh_CN".to_string(),
            "BROKEN".to_string(),
            "FONTCONFIG_FILE=/old".to_string(),
        ];
        let over = vec![
            "LANG=de-DE".to_string(),
            "LANGUAGE=de-DE".to_string(),
            "DISPLAY=:9".to_string(),
        ];
        let out = kernel::override_env(&base, &over);
        assert_eq!(
            out,
            vec![
                "PATH=/bin",
                "BROKEN",
                "LANG=de-DE",
                "LANGUAGE=de-DE",
                "DISPLAY=:9"
            ]
        );
    }

    #[test]
    fn miniblink_window_plans_host_invocation_without_chromium_args() {
        let home = tempfile::tempdir().unwrap();
        let mut w = win("w-mb");
        w.core_type = "miniblink".to_string();
        let plan = plan_launch(
            home.path(),
            &w,
            &LaunchOpts {
                bin: Some(
                    home.path()
                        .join("aliasmode-chromium-159")
                        .join("chrome.exe"),
                ),
                headless: true,
                ..LaunchOpts::default()
            },
        )
        .unwrap();
        // /args 看到的 argv 就是宿主实际被拉起的形态。
        assert_eq!(plan.args[0], "__miniblink-host");
        assert_eq!(plan.args[1], "--config");
        let cfg_path = plan
            .profile_dir
            .join("miniblink-host.json")
            .to_string_lossy()
            .into_owned();
        assert_eq!(plan.args[2], cfg_path);
        // 不能夹带任何 Chromium 参数或扩展目录。
        assert!(plan.args.iter().all(|a| !a.starts_with("--fingerprint")));
        assert!(plan.args.iter().all(|a| !a.starts_with("--load-extension")));
        assert!(plan.extensions.is_empty());
        assert!(plan.ext_dir.as_os_str().is_empty());
        assert!(plan.user_extension_dirs.is_empty());
        assert!(plan.env.is_empty());
        assert_eq!(plan.cwd, plan.profile_dir);
        // 即使内核路径本身叫 chrome.exe，coreType=miniblink 也走宿主规划。
        assert!(
            !plan
                .bin
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("chrome.exe"),
            "MiniBlink 不应把 chrome.exe 当宿主: {}",
            plan.bin.display()
        );
    }
}
