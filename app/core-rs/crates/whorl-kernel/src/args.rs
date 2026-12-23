//! Chromium 命令行参数（Go `args.go`）：core / compat 双层 + 共用启动基线。

use serde::{Deserialize, Serialize};
use whorl_model::{Proxy, Window};

use crate::anchor::{
    format_pair, go_format_float, go_round, screen_for_launch, window_position, window_size,
};
use crate::{Mode, Opts};

/// 一条参数 + 它的中文说明（Go `kernel.Arg`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arg {
    /// flag 名（不含 `--`）。
    pub name: String,
    /// flag 值（无值为空串）。
    pub value: String,
    /// 中文说明。
    pub note: String,
    /// 实测是否生效。
    pub live: bool,
}

impl std::fmt::Display for Arg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.value.is_empty() {
            write!(f, "--{}", self.name)
        } else {
            write!(f, "--{}={}", self.name, self.value)
        }
    }
}

/// `--disable-features` 兼容全表。
pub const DEFAULT_DISABLE_FEATURES: [&str; 16] = [
    "AvoidUnnecessaryBeforeUnloadCheckSync",
    "BoundaryEventDispatchTracksNodeRemoval",
    "DestroyProfileOnBrowserClose",
    "DialMediaRouteProvider",
    "GlobalMediaControls",
    "HttpsUpgrades",
    "LensOverlay",
    "MediaRouter",
    "PaintHolding",
    "ThirdPartyStoragePartitioning",
    "BlockOriginHeaderModificationOnRedirect",
    "Translate",
    "AutoDeElevate",
    "OptimizationHints",
    "msForceBrowserSignIn",
    "msEdgeUpdateLaunchServicesPreferredVersion",
];

/// 走代理时必须从 disable-features 里剔除的 feature（否则 DNS 泄漏回本地 ISP）。
pub const PROXY_FEATURE_DROPS: [&str; 3] = ["AsyncDns", "DnsOverHttps", "DnsOverHttpsUpgrade"];

/// 触屏平板（无鼠标）的 pointer/hover 覆盖值。
#[allow(non_upper_case_globals)]
pub const touch_pointer_blink_settings_tablet: &str =
    "primaryPointerType=2,availablePointerTypes=2,primaryHoverType=1,availableHoverTypes=1";
/// 触屏笔记本 / 二合一接鼠标的覆盖值。
#[allow(non_upper_case_globals)]
pub const touch_pointer_blink_settings_laptop: &str =
    "primaryPointerType=4,availablePointerTypes=6,primaryHoverType=2,availableHoverTypes=2";
/// 普通台式机 / 笔记本（无触屏）的 pointer/hover 覆盖值。
#[allow(non_upper_case_globals)]
pub const desktop_pointer_blink_settings: &str =
    "primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2";

/// `Env` 会覆写的语系环境变量名。
pub const LOCALE_ENV_KEYS: [&str; 7] = [
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_MESSAGES",
    "LC_TIME",
    "LC_NUMERIC",
    "LC_MONETARY",
];

/// `Env` 会覆写的字体配置环境变量名。
pub const FONT_ENV_KEYS: [&str; 3] = ["FONTCONFIG_FILE", "FONTCONFIG_PATH", "XDG_CACHE_HOME"];

/// 判断给定内核版本是否支持某项能力。coreType 只接受 chrome / forward。
#[must_use]
pub fn kernel_supports(core_type: &str, major: i64, min: i64) -> bool {
    if core_type != "chrome" && core_type != "forward" {
        return false;
    }
    major >= min
}

/// `"key=value"` 参数的构造器；空值跳过。
#[must_use]
pub fn kw(name: &str, value: &str) -> Vec<String> {
    if value.is_empty() {
        Vec::new()
    } else {
        vec![format!("--{name}={value}")]
    }
}

/// 无值开关。
#[must_use]
pub fn flag(name: &str) -> Vec<String> {
    vec![format!("--{name}")]
}

/// 把 osType 映射成内核认识的 `--fingerprint-platform` 取值。
#[must_use]
pub fn platform_name(os_type: &str) -> &'static str {
    match os_type {
        "macos" => "macos",
        "linux" => "linux",
        _ => "windows",
    }
}

/// `proxy_active`：这次启动到底走不走代理的唯一判据。
#[must_use]
pub fn proxy_active(proxy: Option<&Proxy>, o: &Opts) -> bool {
    if let Some(r) = &o.route {
        return !r.proxy_server.is_empty();
    }
    proxy.is_some()
}

fn disable_features(use_proxy: bool) -> Vec<&'static str> {
    DEFAULT_DISABLE_FEATURES
        .iter()
        .copied()
        .filter(|f| !(use_proxy && PROXY_FEATURE_DROPS.contains(f)))
        .collect()
}

/// WebRTC 的 UDP 出口守卫：保留旧自定义开关（兼容旧内核），并同时下发
/// Chromium 现行策略 `disable_non_proxied_udp`，避免只认新 flag 的内核把
/// host/srflx UDP 候选从直连路径放出去。
fn push_webrtc_udp_guards(a: &mut Vec<String>) {
    a.push("--disable-non-proxied-udp".into());
    a.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
}

fn host_platform(o: &Opts) -> &'static str {
    if !o.host_platform.is_empty() {
        crate::manifest::platform_for(&o.host_platform)
    } else {
        crate::manifest::platform()
    }
}

fn host_is_windows(o: &Opts) -> bool {
    host_platform(o) == crate::manifest::PLATFORM_WINDOWS
}

fn host_has_ozone(o: &Opts) -> bool {
    host_platform(o) == crate::manifest::PLATFORM_LINUX
}

/// Go `model.Proxy.URL()`：`scheme://host:port`，空协议按 http。
#[must_use]
pub fn proxy_url(p: &Proxy) -> String {
    let scheme = if p.protocol.is_empty() {
        "http"
    } else {
        p.protocol.as_str()
    };
    format!("{scheme}://{}:{}", p.host, p.port)
}

/// Chromium resolves the proxy endpoint itself even when `--proxy-server` is
/// configured. A catch-all `MAP * ~NOTFOUND` without an exemption therefore
/// breaks non-loopback corporate/LAN proxies with `ERR_PROXY_CONNECTION_FAILED`
/// (and can also break a loopback proxy configured by hostname). Keep all
/// ordinary host resolution blocked, but exempt the configured proxy host.
///
/// The URL is parsed the same way as Chromium's proxy rules: IPv6 literals keep
/// their brackets, hostnames are compared case-insensitively, and credentials
/// or a path are not part of the host exemption.
#[must_use]
pub fn host_resolver_rules(proxy_server: &str) -> String {
    const BASE: &str = "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1";
    let rest = proxy_server
        .split_once("://")
        .map_or(proxy_server, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let Some((inner, _)) = rest.split_once(']') else {
            return BASE.to_string();
        };
        &authority[..inner.len() + 2]
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    // Only add a syntactically plain host token. Never let config punctuation
    // inject extra Chromium resolver rules, and never exempt a wildcard.
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    let mut rules = String::from(BASE);
    if !host.is_empty()
        && host.chars().all(allowed)
        && !host.eq_ignore_ascii_case("127.0.0.1")
        && !host.eq_ignore_ascii_case("localhost")
        && host != "[::1]"
    {
        rules.push_str(" , EXCLUDE ");
        rules.push_str(host);
    }
    rules
}

/// 把 extra 合并进 args 里已有的 `--blink-settings=` 值；没有则追加一条新的。
pub fn merge_blink_settings(args: &mut Vec<String>, extra: &str) {
    if extra.is_empty() {
        return;
    }
    for s in args.iter_mut() {
        if let Some(cur) = s.strip_prefix("--blink-settings=") {
            *s = if cur.is_empty() {
                format!("--blink-settings={extra}")
            } else {
                format!("--blink-settings={cur},{extra}")
            };
            return;
        }
    }
    args.push(format!("--blink-settings={extra}"));
}

/// 把 feature 追加进 args 里已有的 `--enable-blink-features=` 值（按 feature 名去重，幂等）。
pub fn merge_blink_features(args: &mut Vec<String>, feature: &str) {
    if feature.is_empty() {
        return;
    }
    for s in args.iter_mut() {
        if let Some(cur) = s.strip_prefix("--enable-blink-features=") {
            if cur.split(',').any(|one| one.trim() == feature) {
                return;
            }
            *s = if cur.is_empty() {
                format!("--enable-blink-features={feature}")
            } else {
                format!("--enable-blink-features={cur},{feature}")
            };
            return;
        }
    }
    args.push(format!("--enable-blink-features={feature}"));
}

/// core/compat 共用的启动基线（Go `commonArgs`）。
fn common_args(p: &Window, proxy: Option<&Proxy>, o: &Opts, use_proxy: bool) -> Vec<String> {
    // 生产默认不输出 --no-sandbox / --enable-automation / --enable-unsafe-swiftshader：
    // 这些都是页面或对手侧可直接读到的自动化/降级信号。仅显式 opt-in 或 golden 对照开启。
    let mut a: Vec<String> = Vec::new();
    if o.legacy_baseline || o.no_sandbox {
        a.push("--no-sandbox".into());
    }
    if o.legacy_baseline {
        // 仅 golden 对照；生产没有 opt-in 通道会输出 enable-automation。
        a.push("--enable-automation".into());
    }
    if o.legacy_baseline || o.swiftshader {
        a.push("--enable-unsafe-swiftshader".into());
    }
    a.push("--no-first-run".into());
    a.push("--no-default-browser-check".into());
    if !host_is_windows(o) {
        a.push("--disable-dev-shm-usage".into());
    }
    if o.headless {
        a.push("--headless=new".into());
    }
    if !o.user_data_dir.as_os_str().is_empty() {
        a.extend(kw("user-data-dir", &o.user_data_dir.to_string_lossy()));
    }
    let fp = whorl_fpgen::from_window(p);
    let (ww, wh) = window_size(p, &fp);
    a.extend(kw("window-size", &format_pair(ww, wh)));
    let (px, py) = window_position(p, &fp);
    a.extend(kw("window-position", &format_pair(px, py)));

    if o.headless {
        let (sw, sh, dpr) = screen_for_launch(p, &fp);
        if host_has_ozone(o) {
            a.extend(kw(
                "ozone-override-screen-size",
                &format_pair(go_round(sw as f64 * dpr), go_round(sh as f64 * dpr)),
            ));
        }
        a.extend(kw("force-device-scale-factor", &go_format_float(dpr)));
    } else {
        let (_, _, dpr) = screen_for_launch(p, &fp);
        a.extend(kw("force-device-scale-factor", &go_format_float(dpr)));
    }

    if p.os_type == "windows" || p.os_type == "macos" {
        merge_blink_features(&mut a, "WebShare");
    }
    if !p.audio_switch {
        a.push("--mute-audio".into());
    }
    if !p.picture_switch {
        a.extend(kw("blink-settings", "imagesEnabled=false"));
    }
    if !p.web_gl_switch {
        a.push("--disable-webgl".into());
    }
    if p.device_tls_error_ignore_switch {
        a.push("--ignore-certificate-errors".into());
    }
    if p.device_gpu_accelerate_switch {
        a.push("--ignore-gpu-blocklist".into());
    }

    // 代理三件套：Route 非 None 时由它决定；否则旧行为（use_proxy && proxy != None）。
    if let Some(r) = &o.route {
        if !r.proxy_server.is_empty() {
            a.extend(kw("proxy-server", &r.proxy_server));
            a.extend(kw("dns-over-https-mode", "off"));
            a.push("--test-type".into());
            a.extend(kw(
                "host-resolver-rules",
                &host_resolver_rules(&r.proxy_server),
            ));
            // QUIC 走 UDP，绕过 HTTP 代理隧道；走代理时只允许 TCP/HTTP 隧道。
            a.push("--disable-quic".into());
            push_webrtc_udp_guards(&mut a);
        } else if r.no_proxy {
            a.push("--no-proxy-server".into());
            if p.web_rtc != "webRtcReal" {
                push_webrtc_udp_guards(&mut a);
            }
        } else if p.web_rtc != "webRtcReal" {
            push_webrtc_udp_guards(&mut a);
        }
    } else if use_proxy {
        if let Some(px) = proxy {
            a.extend(kw("proxy-server", &proxy_url(px)));
            a.extend(kw("dns-over-https-mode", "off"));
            a.push("--test-type".into());
            a.extend(kw(
                "host-resolver-rules",
                &host_resolver_rules(&proxy_url(px)),
            ));
            a.push("--disable-quic".into());
            push_webrtc_udp_guards(&mut a);
        }
    } else if p.web_rtc == "webRtcReal" {
        // 明确「真实网络」时不加任何限制。
    } else {
        push_webrtc_udp_guards(&mut a);
    }

    a.push(format!(
        "--disable-features={}",
        disable_features(proxy_active(proxy, o)).join(",")
    ));

    let dirs = extension_load_list(&o.extension_dir, &o.user_extension_dirs);
    if !dirs.is_empty() {
        let list = dirs
            .iter()
            .map(|d| d.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        a.extend(kw("load-extension", &list));
        a.extend(kw("disable-extensions-except", &list));
    }

    // production option: debug_cdp 为 false 时不输出调试端口。golden 对照组（legacy_baseline）
    // 仍按旧行为输出端口以保持 fixtures 可比对。
    if o.debug_cdp && o.port > 0 {
        a.extend(kw("remote-debugging-port", &o.port.to_string()));
        a.extend(kw(
            "remote-allow-origins",
            &format!("http://127.0.0.1:{}", o.port),
        ));
    } else if o.legacy_baseline {
        if o.port > 0 {
            a.extend(kw("remote-debugging-port", &o.port.to_string()));
        }
        a.extend(kw("remote-allow-origins", "*"));
    }

    // 位置参数（启动页 URL）最后追加、不带任何前缀。
    if !p.startup_url.is_empty() && p.startup_url != "about:blank" {
        a.push(p.startup_url.clone());
    }
    a.extend(o.extra_args.iter().cloned());
    a
}

fn seed_of(p: &Window) -> i64 {
    if p.seed == 0 { 10000 } else { p.seed }
}

/// `clamp_device_memory`：`--fingerprint-memory` 的值，上限 8。
#[must_use]
pub fn clamp_device_memory(m: i64) -> i64 {
    if m > 8 {
        return 8;
    }
    if m < 0 {
        return 0;
    }
    m
}

/// 只输出实测生效的 flag（+ 启动基线）（Go `ArgsCore`）。
#[must_use]
pub fn args_core(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> Vec<String> {
    let use_proxy = proxy.is_some();
    let mut a: Vec<String> = Vec::new();
    let exp = whorl_fpgen::expected_for(p);

    a.extend(kw("fingerprint", &seed_of(p).to_string()));
    a.extend(kw("fingerprint-platform", platform_name(&p.os_type)));
    a.extend(kw("fingerprint-platform-version", &exp.platform_version));
    a.extend(kw("fingerprint-brand", &p.brand));
    a.extend(kw("fingerprint-brand-version", &p.brand_version));
    if exp.cpu_cores > 0 {
        a.extend(kw(
            "fingerprint-hardware-concurrency",
            &exp.cpu_cores.to_string(),
        ));
    }
    let mem = clamp_device_memory(exp.device_memory);
    if mem > 0 {
        a.extend(kw("fingerprint-memory", &mem.to_string()));
    }

    let lang = &exp.locale;
    let accept = locale_to_accept_language(lang);
    a.extend(kw("lang", lang));
    a.extend(kw("accept-lang", &accept));
    a.extend(kw("timezone", &exp.timezone));

    if !o.kernel_canvas_noise {
        a.extend(kw("disable-spoofing", "canvas,font"));
    }

    a.extend(common_args(p, proxy, o, use_proxy));

    if p.os_type == "windows" && exp.max_touch_points > 0 {
        let fp = whorl_fpgen::from_window(p);
        if whorl_fpgen::touch_device_of(p, &fp) == "tablet" {
            merge_blink_settings(&mut a, touch_pointer_blink_settings_tablet);
        } else {
            merge_blink_settings(&mut a, touch_pointer_blink_settings_laptop);
        }
    }
    if exp.max_touch_points == 0 && (p.os_type == "windows" || p.os_type == "macos") {
        merge_blink_settings(&mut a, desktop_pointer_blink_settings);
    }
    dedupe(&a)
}

/// 兼容模式 buildOptions（含实际不生效的 flag）（Go `ArgsCompat`）。
#[must_use]
pub fn args_compat(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> Vec<String> {
    let use_proxy = proxy.is_some();
    let mut a: Vec<String> = Vec::new();
    let exp = whorl_fpgen::expected_for(p);

    a.extend(kw("fingerprint", &seed_of(p).to_string()));
    a.extend(kw("fingerprint-platform", platform_name(&p.os_type)));
    if !p.web_gl_switch {
        a.extend(flag("disable-webgl"));
    } else {
        a.extend(kw("fingerprint-gpu-renderer", &p.web_gl_version));
    }
    a.extend(kw(
        "fingerprint-hardware-concurrency",
        &exp.cpu_cores.to_string(),
    ));
    a.extend(kw(
        "fingerprint-device-memory",
        &clamp_device_memory(exp.device_memory).to_string(),
    ));
    a.extend(kw("fingerprint-brand", &p.brand));
    a.extend(kw("fingerprint-brand-version", &p.brand_version));
    a.extend(kw("fingerprint-platform-version", &exp.platform_version));

    let quota = if p.storage_quota == 0 {
        10240
    } else {
        p.storage_quota
    };
    a.extend(kw("fingerprint-storage-quota", &quota.to_string()));
    if p.taskbar_height > 0 {
        a.extend(kw(
            "fingerprint-taskbar-height",
            &p.taskbar_height.to_string(),
        ));
    }
    if p.web_rtc == "webRtcProxy" && use_proxy {
        a.extend(kw("fingerprint-webrtc-ip", "auto"));
    }
    a.extend(kw(
        "fingerprint-noise",
        if p.fingerprint_noise { "true" } else { "false" },
    ));

    if p.portable_cookies {
        a.extend(flag("fingerprint-portable-cookies"));
    }
    a.extend(flag("fingerprint-allow-3p-cookies"));

    if p.os_type == "windows"
        && exp.max_touch_points > 0
        && kernel_supports(
            &p.core_type,
            crate::KERNEL_MAJOR_CURRENT,
            crate::MIN_MAJOR_MAX_TOUCH_POINTS,
        )
    {
        a.extend(kw(
            "fingerprint-max-touch-points",
            &exp.max_touch_points.to_string(),
        ));
    }
    if !p.search_engine.is_empty()
        && kernel_supports(
            &p.core_type,
            crate::KERNEL_MAJOR_CURRENT,
            crate::MIN_MAJOR_SEARCH_ENGINE,
        )
    {
        a.extend(kw("fingerprint-search-engine", &p.search_engine));
    }

    let lang = &exp.locale;
    let accept = locale_to_accept_language(lang);
    a.extend(kw("lang", lang));
    a.extend(kw("fingerprint-locale", lang));
    a.extend(kw("accept-lang", &accept));
    a.extend(kw("fingerprint-timezone", &exp.timezone));
    a.extend(kw("timezone", &exp.timezone));

    if p.os_type == "windows" {
        a.extend(flag("fingerprint-windows-font-metrics"));
    }

    a.extend(common_args(p, proxy, o, use_proxy));
    ensure_font_metrics_coupling(dedupe(&a))
}

fn ensure_font_metrics_coupling(mut args: Vec<String>) -> Vec<String> {
    if !args
        .iter()
        .any(|s| s == "--fingerprint-windows-font-metrics")
    {
        return args;
    }
    for s in args.iter_mut() {
        if let Some(rest) = s.strip_prefix("--disable-features=") {
            if rest.split(',').any(|f| f == "MediaRouter") {
                return args;
            }
            let owned = format!("{s},MediaRouter");
            *s = owned;
            return args;
        }
    }
    args
}

/// aliasmode-chromium 的设备内存合法范围（1..=32 GB）；不沿用旧内核的 8 GB 上限。
#[must_use]
pub fn clamp_aliasmode_device_memory(m: i64) -> i64 {
    m.clamp(1, 32)
}

/// 宿主 OS 对齐后的 persona：Windows / Linux 宿主必须用 `windows`，macOS 宿主用
/// `macos`。aliasmode-chromium 在 Windows 上收到 `--fingerprint-platform=macos`
/// 会直接让 GPU 进程启动失败（`error_code=63`）。
fn aligned_persona_for(o: &Opts) -> &'static str {
    if host_platform(o) == crate::manifest::PLATFORM_MACOS {
        "macos"
    } else {
        "windows"
    }
}

/// aliasmode-chromium 159 的参数契约（C++ 原生 persona；`--fingerprint-locale` /
/// `--fingerprint-timezone` / `--fingerprint-device-memory` 是它自己认的名字）。
fn args_aliasmode(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> Vec<String> {
    let use_proxy = proxy.is_some();
    let mut a: Vec<String> = Vec::new();
    let exp = whorl_fpgen::expected_for(p);

    // 宿主 OS 对齐：忽略调用方声明的跨 OS persona，并在不一致时告警。
    let persona = aligned_persona_for(o);
    if platform_name(&p.os_type) != persona {
        tracing::warn!(
            target: "kernel",
            requested = platform_name(&p.os_type),
            enforced = persona,
            "aliasmode-chromium: 禁用跨 OS persona（避免 GPU error_code=63），已按宿主 OS 对齐"
        );
    }

    a.extend(kw("fingerprint", &seed_of(p).to_string()));
    a.extend(kw("fingerprint-platform", persona));

    let lang = &exp.locale;
    if !lang.is_empty() {
        // aliasmode 认 --fingerprint-locale 写 persona 的语言，--lang / --accept-lang
        // 对 persona 无效。languages 列表由 locale 派生，这里只传单值 locale。
        a.extend(kw("fingerprint-locale", lang));
    }
    if !exp.timezone.is_empty() {
        a.extend(kw("fingerprint-timezone", &exp.timezone));
    }
    if exp.cpu_cores > 0 {
        a.extend(kw(
            "fingerprint-hardware-concurrency",
            &exp.cpu_cores.to_string(),
        ));
    }
    if exp.device_memory > 0 {
        a.extend(kw(
            "fingerprint-device-memory",
            &clamp_aliasmode_device_memory(exp.device_memory).to_string(),
        ));
    }

    // 屏幕尺寸只在显式配置且不小于窗口尺寸时下发；否则让内核按 seed 从 catalogue 抽取。
    let fp = whorl_fpgen::from_window(p);
    let (ww, wh) = window_size(p, &fp);
    if o.screen_width > 0 && o.screen_width >= ww {
        a.extend(kw("fingerprint-screen-width", &o.screen_width.to_string()));
    }
    if o.screen_height > 0 && o.screen_height >= wh {
        a.extend(kw(
            "fingerprint-screen-height",
            &o.screen_height.to_string(),
        ));
    }

    // WebRTC UDP：走代理或策略非「真实网络」时一律 block；绝不输出 direct。
    let real_direct = p.web_rtc == "webRtcReal" && !proxy_active(proxy, o);
    if !real_direct {
        a.extend(kw("fingerprint-webrtc-udp", "block"));
    }

    // 仅存在性开关：true 时输出裸 --fingerprint-noise；false 时完全不出现。
    // 每次调用都核验：绝不输出 `--fingerprint-noise=false/true` 形式（aliasmode 只认存在性）。
    if o.fingerprint_noise {
        a.extend(flag("fingerprint-noise"));
    }

    a.extend(common_args(p, proxy, o, use_proxy));
    dedupe(&a)
}

/// Stock（官方/系统 Chrome、Edge）：不输出任何 `--fingerprint*` / `--disable-spoofing`，
/// 也不加载 Whorl 注入扩展；保留用户数据目录、代理规则、无头、启动页与额外参数。
fn args_stock(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> Vec<String> {
    let use_proxy = proxy.is_some();
    let mut stock_opts = o.clone();
    stock_opts.extension_dir = std::path::PathBuf::new();
    stock_opts.user_extension_dirs = Vec::new();
    let a = common_args(p, proxy, &stock_opts, use_proxy);
    dedupe(&a)
}

/// 统一入口（Go `Args`）：按 `o.flavor` 分发。`Adryfish` 保持旧 core/compat 双层实现；
/// `AliasModeChromium` / `Stock` 不再区分 core/compat 两套参数。
#[must_use]
pub fn args(p: &Window, proxy: Option<&Proxy>, mode: Mode, o: &Opts) -> Vec<String> {
    match o.flavor {
        crate::KernelFlavor::Adryfish => match mode {
            Mode::Compat => args_compat(p, proxy, o),
            Mode::Core => args_core(p, proxy, o),
        },
        crate::KernelFlavor::AliasModeChromium => args_aliasmode(p, proxy, o),
        crate::KernelFlavor::Stock => args_stock(p, proxy, o),
    }
}

/// `--name=value` → `(name, value)`；无 `=` 时 value 为空。
pub fn split_arg(s: &str) -> (&str, &str) {
    let t = s.trim_start_matches('-');
    match t.find('=') {
        Some(i) => (&t[..i], &t[i + 1..]),
        None => (t, ""),
    }
}

fn find_note(name: &str) -> &'static str {
    macro_rules! notes {
        ($($n:literal => $v:literal),* $(,)?) => {
            $(if name == $n { return $v; })*
            "标准 Chromium 开关"
        };
    }
    notes! {
        "fingerprint" => "总种子。不传则内核大部分伪装不生效；所有子维度由它派生",
        "fingerprint-platform" => "平台伪装：windows|macos|linux，同时改 navigator.platform / UA / UA-CH",
        "fingerprint-platform-version" => "UA-CH 的 platformVersion（Win10=10.0.0，Win11=13/15.0.0）",
        "fingerprint-brand" => "浏览器品牌，改 UA 尾部与 userAgentData.brands",
        "fingerprint-brand-version" => "品牌版本号，写进 UA 尾部（Edg/x、OPR/x、Vivaldi/x）",
        "fingerprint-hardware-concurrency" => "navigator.hardwareConcurrency",
        "fingerprint-memory" => "navigator.deviceMemory（注意：不是 --fingerprint-device-memory）",
        "fingerprint-device-memory" => "兼容名，当前内核不认识，静默忽略 → core 层改用 --fingerprint-memory",
        "fingerprint-gpu-renderer" => "Chrome 144 已删除该 switch，传了无效 → 改由 JS 注入覆盖 UNMASKED_RENDERER",
        "fingerprint-gpu-vendor" => "Chrome 144 已删除，无效",
        "disable-gpu-fingerprint" => "Chrome 144 已删除，改用 --disable-spoofing=gpu",
        "fingerprint-timezone" => "从未存在（真实 flag 是 --timezone），传了无效",
        "fingerprint-webrtc-ip" => "从未存在，WebRTC 泄漏靠内核默认策略 + JS 注入兜底",
        "fingerprint-screen-width" => "switch 名存在但未接线，实测无效 → 屏幕尺寸改由 --ozone-override-screen-size 从内核侧接管",
        "fingerprint-screen-height" => "同上，无效",
        "fingerprint-device-scale-factor" => "未接线，DPR 用 --force-device-scale-factor",
        "ozone-override-screen-size" => "内核侧覆盖物理屏幕尺寸（物理像素 = DIP×DPR）；唯一能同时改 screen.* 与 CSS @media device-width 的开关",
        "force-device-scale-factor" => "内核侧设备像素比；与 ozone 屏幕尺寸配对，保证 screen.width 与 device-width 查询同一个数",
        "fingerprint-storage-quota" => "storage.estimate() 配额，默认 10240（10GB）；未实测，compat-only",
        "fingerprint-taskbar-height" => "screen.height 与 availHeight 的差值来源；未实测，compat-only",
        "fingerprint-noise" => "Canvas/Audio/Rects 抖动总开关，布尔字符串；未实测，compat-only",
        "fingerprint-portable-cookies" => "跨内核 Cookie 可移植；未实测，compat-only",
        "fingerprint-allow-3p-cookies" => "固定允许第三方 Cookie，配合禁用 ThirdPartyStoragePartitioning",
        "fingerprint-max-touch-points" => "触控点数；未实测，compat-only（core 层不输出，注入层设 0）",
        "fingerprint-search-engine" => "默认搜索引擎；未实测，compat-only",
        "fingerprint-windows-font-metrics" => "Windows 字体度量修正；开启时内核要求 disable-features 里必须含 MediaRouter",
        "disable-spoofing" => "选择性关闭伪装：font,audio,canvas,clientrects,gpu（Chrome 144+ 新写法）",
        "lang" => "浏览器 UI 语言，必须与 --accept-lang 双写，否则 navigator.languages 与 HTTP 头不一致",
        "accept-lang" => "Accept-Language 与 navigator.languages 的来源",
        "timezone" => "IANA 时区，改 Intl 与 Date（真实 flag 名，注意不是 --fingerprint-timezone）",
        "proxy-server" => "代理地址 scheme://host:port；不支持 in-URL 认证，用户名密码走 CDP 407 拦截",
        "no-proxy-server" => "显式禁用一切代理（含系统代理）：direct 模式与 relay 无节点时的兜底，内核不再读环境变量与系统设置",
        "disable-non-proxied-udp" => "WebRTC 只走代理 UDP，内核默认行为，显式保留",
        "disable-quic" => "走代理时禁用 QUIC/HTTP3（UDP 会绕过 --proxy-server 的 TCP 隧道）",
        "force-webrtc-ip-handling-policy" => "WebRTC IP 策略：disable_non_proxied_udp，只允许经代理的 UDP；与旧 --disable-non-proxied-udp 并存，直连模式不新增限制",
        "dns-over-https-mode" => "走代理时必须设为 off，否则 DoH 绕过代理解析域名",
        "test-type" => "配合代理时加，抑制部分企业策略与首启弹窗",
        "host-resolver-rules" => "MAP * ~NOTFOUND 让所有非代理解析失败，堵 DNS 泄漏",
        "user-data-dir" => "每个环境独立的数据目录，Cookie/缓存天然隔离",
        "window-size" => "窗口内容区尺寸（含边框差异，最终以 JS 注入的 innerWidth 为准）",
        "window-position" => "窗口起始坐标，由 screenLocation 七向锚点 + 屏幕/任务栏尺寸计算",
        "remote-debugging-port" => "CDP 端口，用于注入脚本与 verify 读回",
        "remote-allow-origins" => "允许任意 Origin 连 CDP（本机调试必需）",
        "no-sandbox" => "root/容器下必需，否则渲染进程起不来",
        "enable-automation" => "原产品保留的基线；反检测靠内核 patch，删了也不代表过关",
        "enable-unsafe-swiftshader" => "无 GPU 时用 SwiftShader 软渲染，保证 WebGL 可用",
        "disable-features" => "统一关掉会干扰指纹一致性或暴露自动化特征的 feature 集",
        "load-extension" => "加载本环境的临时注入扩展（document_start 主世界注入，不依赖 CDP 连接）",
        "disable-extensions-except" => "只允许上面的注入扩展，关掉 profile 里其它扩展（否则 chrome.runtime/plugins 形状会变）",
        "ignore-gpu-blocklist" => "忽略 GPU 黑名单，保证无 GPU 环境下 WebGL 仍可用（否则 GPU 指纹直接缺失）",
        "mute-audio" => "关闭音频输出时用，避免无声环境成为特征",
        "blink-settings" => "按需改 Blink 行为（如 pictureSwitch=false 时关图片加载）",
        "enable-blink-features" => "开一个 Blink runtime feature（当前只用于 WebShare：声称 windows/macos 时才开，真 Linux Chrome 没有 share）",
        "ignore-certificate-errors" => "忽略 TLS 错误（deviceTlsErrorIgnoreSwitch）",
        "disable-webgl" => "关闭 WebGL 时用这个替代 gpu-renderer，避免参数冲突",
        "headless" => "无头模式；headful 下 outerWidth/innerWidth 才是真实窗口值",
        "disable-dev-shm-usage" => "容器里 /dev/shm 太小会导致渲染进程崩溃",
        "no-first-run" => "跳过首启向导",
        "no-default-browser-check" => "跳过默认浏览器检查",
    }
}

/// aliasmode-chromium 159 的 C++ 原生 persona 开关说明（与 `args_aliasmode` 一一对应）。
fn find_note_aliasmode(name: &str) -> &'static str {
    macro_rules! notes {
        ($($n:literal => $v:literal),* $(,)?) => {
            $(if name == $n { return $v; })*
            find_note(name)
        };
    }
    notes! {
        "fingerprint-locale" => "原生 persona 语言：写 navigator.language / languages 与 Accept-Language（aliasmode 不认 --lang）",
        "fingerprint-timezone" => "原生 persona 时区：写 Intl 与 Date（aliasmode 的真实参数，不是 --timezone）",
        "fingerprint-device-memory" => "原生 persona 设备内存（GB，1..32）：navigator.deviceMemory",
        "fingerprint-screen-width" => "原生 persona 屏幕宽（>= 窗口宽才下发）：写 screen.width 与 CSS 媒体查询",
        "fingerprint-screen-height" => "原生 persona 屏幕高（>= 窗口高才下发）：写 screen.height / availHeight",
        "fingerprint-webrtc-udp" => "WebRTC UDP 策略：block 关闭非代理 UDP 候选，直连真实网络模式不输出",
        "fingerprint-noise" => "仅存在性开关：出现即开启 Canvas/Audio/Rects 噪声，绝不输出 =true/=false 形式",
        "fingerprint-explain" => "打印原生 persona 生效明细（platform/gpu/locale/screen/limitations），只读查询不启动浏览器",
        "headless" => "无头模式（--headless=new）；生产默认零 CDP，headful 下 outerWidth/innerWidth 才是真实窗口值",
    }
}

fn is_live_anywhere(name: &str) -> bool {
    matches!(
        name,
        "fingerprint"
            | "fingerprint-platform"
            | "fingerprint-platform-version"
            | "fingerprint-brand"
            | "fingerprint-brand-version"
            | "fingerprint-hardware-concurrency"
            | "fingerprint-memory"
            | "lang"
            | "accept-lang"
            | "timezone"
            | "proxy-server"
            | "no-proxy-server"
            | "disable-non-proxied-udp"
            | "disable-quic"
            | "force-webrtc-ip-handling-policy"
            | "disable-spoofing"
            | "no-sandbox"
            | "enable-automation"
            | "enable-unsafe-swiftshader"
            | "user-data-dir"
            | "window-size"
            | "window-position"
            | "remote-debugging-port"
            | "remote-allow-origins"
            | "force-device-scale-factor"
            | "disable-features"
            | "no-first-run"
            | "no-default-browser-check"
            | "load-extension"
            | "disable-extensions-except"
            | "dns-over-https-mode"
            | "host-resolver-rules"
            | "test-type"
            | "disable-dev-shm-usage"
            | "ignore-gpu-blocklist"
            | "mute-audio"
            | "blink-settings"
            | "ignore-certificate-errors"
            | "enable-blink-features"
            | "disable-webgl"
    )
}

/// aliasmode-chromium 里实测生效的开关（含原生 persona 专属参数）。
fn is_live_aliasmode(name: &str) -> bool {
    matches!(
        name,
        "fingerprint-locale"
            | "fingerprint-timezone"
            | "fingerprint-device-memory"
            | "fingerprint-screen-width"
            | "fingerprint-screen-height"
            | "fingerprint-webrtc-udp"
            | "fingerprint-noise"
            | "fingerprint-explain"
            | "headless"
    ) || is_live_anywhere(name)
}

fn is_live_on(platform: &str, name: &str) -> bool {
    if name == "ozone-override-screen-size" {
        return platform == crate::manifest::PLATFORM_LINUX;
    }
    is_live_anywhere(name)
}

fn is_live_for(flavor: crate::KernelFlavor, platform: &str, name: &str) -> bool {
    match flavor {
        crate::KernelFlavor::AliasModeChromium => is_live_aliasmode(name),
        crate::KernelFlavor::Adryfish | crate::KernelFlavor::Stock => is_live_on(platform, name),
    }
}

/// 返回每条参数的中文说明（顺序与参数输出一致）；按 flavor 区分语义。
///
/// `explain` 等价于 `explain_for(KernelFlavor::Adryfish, args)`，保持旧内核兼容。
#[must_use]
pub fn explain_for(flavor: crate::KernelFlavor, args: &[String]) -> Vec<Arg> {
    let platform = crate::manifest::platform();
    args.iter()
        .map(|s| {
            let (name, value) = split_arg(s);
            Arg {
                name: name.to_string(),
                value: value.to_string(),
                note: note_for(flavor, name).to_string(),
                live: is_live_for(flavor, platform, name),
            }
        })
        .collect()
}

fn note_for(flavor: crate::KernelFlavor, name: &str) -> &'static str {
    match flavor {
        crate::KernelFlavor::AliasModeChromium => find_note_aliasmode(name),
        crate::KernelFlavor::Adryfish | crate::KernelFlavor::Stock => find_note(name),
    }
}

/// 返回每条参数的中文说明（顺序与 `args_core` 输出一致）。
#[must_use]
pub fn explain(args: &[String]) -> Vec<Arg> {
    explain_for(crate::KernelFlavor::Adryfish, args)
}

/// 返回 core/compat 全量 flag 的说明表（按 flag 名排序）；按 flavor 区分语义。
#[must_use]
pub fn explain_all_for(flavor: crate::KernelFlavor) -> Vec<Arg> {
    const NAMES: [&str; 59] = [
        "fingerprint",
        "fingerprint-platform",
        "fingerprint-platform-version",
        "fingerprint-brand",
        "fingerprint-brand-version",
        "fingerprint-hardware-concurrency",
        "fingerprint-memory",
        "fingerprint-device-memory",
        "fingerprint-gpu-renderer",
        "fingerprint-gpu-vendor",
        "disable-gpu-fingerprint",
        "fingerprint-timezone",
        "fingerprint-webrtc-ip",
        "fingerprint-screen-width",
        "fingerprint-screen-height",
        "fingerprint-device-scale-factor",
        "ozone-override-screen-size",
        "force-device-scale-factor",
        "fingerprint-storage-quota",
        "fingerprint-taskbar-height",
        "fingerprint-noise",
        "fingerprint-portable-cookies",
        "fingerprint-allow-3p-cookies",
        "fingerprint-max-touch-points",
        "fingerprint-search-engine",
        "fingerprint-windows-font-metrics",
        "disable-spoofing",
        "lang",
        "accept-lang",
        "timezone",
        "proxy-server",
        "no-proxy-server",
        "disable-non-proxied-udp",
        "disable-quic",
        "force-webrtc-ip-handling-policy",
        "dns-over-https-mode",
        "test-type",
        "host-resolver-rules",
        "user-data-dir",
        "window-size",
        "window-position",
        "remote-debugging-port",
        "remote-allow-origins",
        "no-sandbox",
        "enable-automation",
        "enable-unsafe-swiftshader",
        "disable-features",
        "load-extension",
        "disable-extensions-except",
        "ignore-gpu-blocklist",
        "mute-audio",
        "blink-settings",
        "enable-blink-features",
        "ignore-certificate-errors",
        "disable-webgl",
        "headless",
        "disable-dev-shm-usage",
        "no-first-run",
        "no-default-browser-check",
    ];
    const ALIASMODE_EXTRAS: [&str; 3] = [
        "fingerprint-locale",
        "fingerprint-webrtc-udp",
        "fingerprint-explain",
    ];
    let platform = crate::manifest::platform();
    let mut names: Vec<&str> = NAMES.to_vec();
    if flavor == crate::KernelFlavor::AliasModeChromium {
        names.extend(ALIASMODE_EXTRAS);
    }
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .map(|n| Arg {
            name: n.to_string(),
            value: String::new(),
            note: note_for(flavor, n).to_string(),
            live: is_live_for(flavor, platform, n),
        })
        .collect()
}

/// 返回 core/compat 全量 flag 的说明表（按 flag 名排序，Adryfish 语义）。
#[must_use]
pub fn explain_all() -> Vec<Arg> {
    explain_all_for(crate::KernelFlavor::Adryfish)
}

fn or_default(s: &str, d: &str) -> String {
    if s.is_empty() {
        d.to_string()
    } else {
        s.to_string()
    }
}

/// 进程环境变量：`TZ` 与 `--timezone` 同源；语言三写压掉 glibc 的 LANGUAGE。
#[must_use]
pub fn env(p: &Window, o: &Opts) -> Vec<String> {
    let exp = whorl_fpgen::expected_for(p);
    let loc = or_default(&exp.locale, "en-US");
    let mut env = vec![
        format!("TZ={}", or_default(&exp.timezone, "UTC")),
        format!("LANG={loc}"),
        format!("LANGUAGE={loc}"),
        format!("LC_ALL={loc}"),
    ];
    if !host_is_windows(o) {
        env.push("NO_AT_BRIDGE=1".into());
        env.push("FONTCONFIG_PATH=/etc/fonts".into());
    }
    if !o.font_config_file.is_empty() && !host_is_windows(o) {
        env.push(format!("FONTCONFIG_FILE={}", o.font_config_file));
    }
    if !o.display.is_empty() && !host_is_windows(o) {
        env.push(format!("DISPLAY={}", o.display));
    }
    env
}

/// 把 base 里与 Env 同名的键剔掉，再追加 override（Go `OverrideEnv`）。
#[must_use]
pub fn override_env(base: &[String], to_override: &[String]) -> Vec<String> {
    let mut drop: Vec<&str> = Vec::new();
    for k in LOCALE_ENV_KEYS {
        drop.push(k);
    }
    for k in FONT_ENV_KEYS {
        drop.push(k);
    }
    for e in to_override {
        if let Some(i) = e.find('=')
            && i > 0
        {
            drop.push(&e[..i]);
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(base.len() + to_override.len());
    for e in base {
        match e.find('=') {
            Some(i) if i > 0 => {
                if drop.contains(&&e[..i]) {
                    continue;
                }
                out.push(e.clone());
            }
            _ => out.push(e.clone()),
        }
    }
    out.extend(to_override.iter().cloned());
    out
}

/// 把 locale 展开成 `--accept-lang` 的值（不带 q 权重）。
#[must_use]
pub fn locale_to_accept_language(locale: &str) -> String {
    if locale.is_empty() {
        return String::new();
    }
    let base = locale.split('-').next().unwrap_or("");
    if base == locale {
        return locale.to_string();
    }
    format!("{locale},{base}")
}

/// 判断是否为位置参数（URL 之类）：非空且不以 `-` 开头。
#[must_use]
pub fn is_positional(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('-')
}

/// 去重：同一 flag 只保留最后一个值，位置按首次出现；位置参数原样透传。
#[must_use]
pub fn dedupe(args: &[String]) -> Vec<String> {
    enum Item<'a> {
        Positional(&'a str),
        Flag(&'a str),
    }
    let mut order: Vec<Item<'_>> = Vec::with_capacity(args.len());
    // flag 名 → 最后写入的值；None = 最后一次出现是布尔开关（无值）。
    let mut values: Vec<(&str, Option<&str>)> = Vec::with_capacity(args.len());
    for s in args {
        if s.is_empty() {
            continue;
        }
        if is_positional(s) {
            order.push(Item::Positional(s.as_str()));
            continue;
        }
        let (name, val) = split_arg(s);
        if !values.iter().any(|(n, _)| *n == name) {
            order.push(Item::Flag(name));
            values.push((name, None));
        }
        let slot = values.iter_mut().find(|(n, _)| *n == name);
        if let Some((_, v)) = slot {
            *v = if val.is_empty() { None } else { Some(val) };
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(order.len());
    for it in order {
        match it {
            Item::Positional(lit) => out.push(lit.to_string()),
            Item::Flag(name) => match values.iter().find(|(n, _)| *n == name) {
                Some((_, Some(v))) => out.push(format!("--{name}={v}")),
                _ => out.push(format!("--{name}")),
            },
        }
    }
    out
}

/// 把注入扩展目录与用户插件目录合成 `--load-extension` 的清单。
#[must_use]
pub fn extension_load_list(
    inject_dir: &std::path::Path,
    user_dirs: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = Vec::with_capacity(user_dirs.len() + 1);
    let mut seen: Vec<String> = Vec::with_capacity(user_dirs.len() + 1);
    let add = |d: &std::path::Path, out: &mut Vec<std::path::PathBuf>, seen: &mut Vec<String>| {
        let s = d.to_string_lossy().trim().to_string();
        if s.is_empty() || !is_abs_path(&s) || seen.contains(&s) {
            return;
        }
        out.push(std::path::PathBuf::from(&s));
        seen.push(s);
    };
    add(inject_dir, &mut out, &mut seen);
    for d in user_dirs {
        add(d, &mut out, &mut seen);
    }
    out
}

/// 判断 d 是否在任一支持的平台上是绝对路径（POSIX `/`、Windows 盘符、UNC）。
#[must_use]
pub fn is_abs_path(d: &str) -> bool {
    if std::path::Path::new(d).is_absolute() {
        return true;
    }
    if d.starts_with('/') {
        return true;
    }
    let b = d.as_bytes();
    if b.len() >= 2 && b[1] == b':' && (b[0].is_ascii_alphabetic()) {
        return true;
    }
    d.starts_with("\\\\") || d.starts_with("//")
}
