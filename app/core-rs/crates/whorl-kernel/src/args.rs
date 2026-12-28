//! Chromium 命令行参数：AliasModeChromium 原生 persona 参数与共用启动基线。

use serde::{Deserialize, Serialize};
use whorl_model::{Proxy, Window};

use crate::Opts;
use crate::anchor::{
    format_pair, go_format_float, go_round, screen_for_launch, window_position, window_size,
};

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

/// 默认禁用的 Chromium feature 表。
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

/// 是否需要强制阻断非代理 UDP（`webRtcDisabled` 恒阻断；`webRtcReal` 走代理时为防真实 IP 泄漏回落阻断）。
fn webrtc_blocks_udp(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> bool {
    p.web_rtc == "webRtcDisabled" || (p.web_rtc == "webRtcReal" && proxy_active(proxy, o))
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

fn proxy_bypass_list(o: &Opts) -> String {
    if o.extctl_port > 0 {
        format!("<-loopback>;127.0.0.1:{}", o.extctl_port)
    } else {
        "<-loopback>".into()
    }
}

fn use_explicit_screen(p: &Window) -> bool {
    !host_device_profile(p)
}

fn host_device_profile(p: &Window) -> bool {
    !p.allowed_local_fonts.is_empty() || p.hide_media_devices
}

/// 两种 flavor 共用的启动基线。
fn common_args(p: &Window, proxy: Option<&Proxy>, o: &Opts, use_proxy: bool) -> Vec<String> {
    // 生产默认不输出 --no-sandbox / --enable-automation / --enable-unsafe-swiftshader：
    // 这些都是页面或对手侧可直接读到的自动化/降级信号。仅显式 opt-in 开启。
    let mut a: Vec<String> = Vec::new();
    if o.no_sandbox {
        a.push("--no-sandbox".into());
    }
    if o.swiftshader {
        a.push("--enable-unsafe-swiftshader".into());
    }
    a.push("--no-first-run".into());
    a.push("--no-default-browser-check".into());
    if !host_is_windows(o) {
        a.push("--disable-dev-shm-usage".into());
    }
    if o.headless {
        a.push("--headless=new".into());
    } else if o.no_activate {
        a.push("--start-minimized".into());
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
        if use_explicit_screen(p) {
            a.extend(kw("force-device-scale-factor", &go_format_float(dpr)));
        }
    } else if use_explicit_screen(p) {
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

    if let Some(r) = &o.route {
        if !r.proxy_server.is_empty() {
            a.extend(kw("proxy-server", &r.proxy_server));
            a.extend(kw("proxy-bypass-list", &proxy_bypass_list(o)));
            a.extend(kw("dns-over-https-mode", "off"));
            a.push("--test-type".into());
            a.extend(kw(
                "host-resolver-rules",
                &host_resolver_rules(&r.proxy_server),
            ));
            // QUIC 走 UDP，绕过 HTTP 代理隧道；走代理时只允许 TCP/HTTP 隧道。
            a.push("--disable-quic".into());
        } else if r.no_proxy {
            a.push("--no-proxy-server".into());
        }
    } else if use_proxy && let Some(px) = proxy {
        a.extend(kw("proxy-server", &proxy_url(px)));
        a.extend(kw("proxy-bypass-list", &proxy_bypass_list(o)));
        a.extend(kw("dns-over-https-mode", "off"));
        a.push("--test-type".into());
        a.extend(kw(
            "host-resolver-rules",
            &host_resolver_rules(&proxy_url(px)),
        ));
        a.push("--disable-quic".into());
    }

    // WebRTC：仅在「禁用候选」或「真实网络但走了代理（防泄漏回落）」时硬禁非代理 UDP；
    // webRtcProxy 交给内核 automatic（省略 flag），由内核按代理是否支持 UDP 中继决定候选。
    if webrtc_blocks_udp(p, proxy, o) {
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
    }

    // 仅 debug_cdp 为 true 时输出调试端口，且只允许本机 origin。
    if o.debug_cdp && o.port > 0 {
        a.extend(kw("remote-debugging-port", &o.port.to_string()));
        a.extend(kw(
            "remote-allow-origins",
            &format!("http://127.0.0.1:{}", o.port),
        ));
    }

    // 位置参数（启动页 URL）最后追加、不带任何前缀；协议白名单兜底防 `-` 开头混入 flag。
    if p.startup_url.starts_with("http://") || p.startup_url.starts_with("https://") {
        a.push(p.startup_url.clone());
    }
    a.extend(o.extra_args.iter().cloned());
    a
}

fn seed_of(p: &Window) -> i64 {
    if p.seed == 0 { 10000 } else { p.seed }
}

/// aliasmode-chromium 的设备内存合法范围（1..=32 GB）；不沿用旧内核的 8 GB 上限。
#[must_use]
pub fn clamp_aliasmode_device_memory(m: i64) -> i64 {
    m.clamp(1, 32)
}

/// 按宿主逻辑核心数 clamp `--fingerprint-hardware-concurrency`；`host_cpu_cores <= 0` 不限。
fn effective_aliasmode_cpu(requested: i64, host_cpu_cores: i64) -> Option<i64> {
    if requested <= 0 {
        return None;
    }
    if host_cpu_cores > 0 && requested > host_cpu_cores {
        tracing::warn!(
            target: "kernel",
            requested,
            enforced = host_cpu_cores,
            "aliasmode-chromium: 声明 CPU 核数超过宿主逻辑核数，已 clamp 以防启动失败"
        );
        return Some(host_cpu_cores);
    }
    Some(requested)
}

/// 按宿主物理内存校验 `--fingerprint-device-memory`：超限时省略参数让内核继承宿主有效值
/// （例如 1.93 GiB 云主机传 `2` 会被内核直接 exit 1 拒绝启动）。
fn effective_aliasmode_device_memory(requested: i64, host_memory_bytes: u64) -> Option<i64> {
    if requested <= 0 {
        return None;
    }
    let clamped = clamp_aliasmode_device_memory(requested);
    if host_memory_bytes > 0 {
        let req_bytes = u64::try_from(clamped).ok()?.saturating_mul(1 << 30);
        if req_bytes > host_memory_bytes {
            tracing::warn!(
                target: "kernel",
                requested_gib = clamped,
                host_memory_bytes,
                "aliasmode-chromium: 声明设备内存超过宿主物理内存，已省略 --fingerprint-device-memory 改由内核继承宿主值"
            );
            return None;
        }
    }
    Some(clamped)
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

    if let Some([latitude, longitude]) = p.geolocation_override {
        a.extend(kw(
            "fingerprint-geolocation",
            &format!("{latitude},{longitude}"),
        ));
    }

    let lang = &exp.locale;
    if host_device_profile(p) {
        use base64::Engine as _;
        let mut profile = serde_json::json!({});
        if !p.allowed_local_fonts.is_empty() {
            profile["fonts"] =
                serde_json::json!({ "enumeration_allowlist": p.allowed_local_fonts });
        }
        if p.hide_media_devices {
            profile["media"] = serde_json::json!({
                "audioinput_count": 0,
                "audiooutput_count": 0,
                "videoinput_count": 0,
            });
        }
        if !lang.is_empty() {
            let base = lang.split('-').next().unwrap_or(lang);
            profile["locale"]["application"] = serde_json::json!(lang);
            profile["locale"]["accept_languages"] = serde_json::json!(format!("{lang},{base}"));
        }
        if !exp.timezone.is_empty() {
            profile["locale"]["timezone"] = serde_json::json!(exp.timezone);
        }
        let (sw, sh, aw, ah, dpr) = o.host_screen.unwrap_or((1920, 1080, 1920, 1040, 1.0));
        profile["screen"] = serde_json::json!({
            "width": sw,
            "height": sh,
            "avail_width": aw,
            "avail_height": ah,
            "device_pixel_ratio": dpr,
            "color_depth": 24,
        });
        let encoded = base64::engine::general_purpose::STANDARD.encode(profile.to_string());
        a.extend(kw("apostate-profile", &encoded));
        if webrtc_blocks_udp(p, proxy, o) {
            a.extend(kw("fingerprint-webrtc-udp", "block"));
        }
        a.extend(common_args(p, proxy, o, use_proxy));
        return dedupe(&a);
    }

    a.extend(kw("fingerprint", &seed_of(p).to_string()));
    a.extend(kw("fingerprint-platform", persona));
    if p.host_gpu {
        a.extend(flag("fingerprint-gpu-host"));
    }
    if !lang.is_empty() {
        // aliasmode 认 --fingerprint-locale 写 persona 的语言。实测单传 "ja-JP" 会被内核裁成 "ja"，
        // 逗号分隔列表（"ja-JP,ja"）才同时给出 navigator.language="ja-JP" 与 navigator.languages=["ja-JP","ja"]。
        let base = lang.split('-').next().unwrap_or(lang);
        a.extend(kw("fingerprint-locale", &format!("{lang},{base}")));
    }
    if !exp.timezone.is_empty() {
        a.extend(kw("fingerprint-timezone", &exp.timezone));
    }
    if let Some(cpu) = effective_aliasmode_cpu(exp.cpu_cores, o.host_cpu_cores) {
        a.extend(kw("fingerprint-hardware-concurrency", &cpu.to_string()));
    }
    if let Some(mem) = effective_aliasmode_device_memory(exp.device_memory, o.host_memory_bytes) {
        a.extend(kw("fingerprint-device-memory", &mem.to_string()));
    }

    // 屏幕尺寸与 DPR 必须来自同一对 (sw, sh, dpr)：window_position / window_size / availHeight
    // 都按 fpgen 的屏幕计算，若让内核单独抽面板会出现 window-position 超出实际屏幕边界。
    let fp = whorl_fpgen::from_window(p);
    let (ww, wh) = window_size(p, &fp);
    if let Some(preset) = p.screen_preset.as_deref() {
        if let Some((sw, sh, _)) = whorl_fpgen::screen_preset_dims(preset) {
            a.extend(kw("fingerprint-screen-width", &sw.to_string()));
            a.extend(kw("fingerprint-screen-height", &sh.to_string()));
        }
    } else if !host_device_profile(p) {
        let (sw, sh, _) = screen_for_launch(p, &fp);
        a.extend(kw("fingerprint-screen-width", &sw.to_string()));
        a.extend(kw("fingerprint-screen-height", &sh.to_string()));
        if o.screen_width >= ww && o.screen_width > 0 {
            a.extend(kw("fingerprint-screen-width", &o.screen_width.to_string()));
        }
        if o.screen_height >= wh && o.screen_height > 0 {
            a.extend(kw(
                "fingerprint-screen-height",
                &o.screen_height.to_string(),
            ));
        }
    }

    // WebRTC UDP：内核 flag 只认 block / direct，省略即 automatic（按代理能力自动决策）。
    if webrtc_blocks_udp(p, proxy, o) {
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

/// 统一入口：输出 `AliasModeChromium` 参数。
#[must_use]
pub fn args(p: &Window, proxy: Option<&Proxy>, o: &Opts) -> Vec<String> {
    match o.flavor {
        crate::KernelFlavor::AliasModeChromium => args_aliasmode(p, proxy, o),
        // MiniBlink 由宿主进程加载 DLL，不接收 Chromium 命令行；宿主配置由 launcher 写 JSON。
        crate::KernelFlavor::MiniBlink => Vec::new(),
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
        "fingerprint" => "总种子：派生 GPU / 屏幕 / canvas 等子维度",
        "fingerprint-platform" => "persona 平台：windows|macos（按宿主 OS 对齐，禁止跨 OS 伪装）",
        "fingerprint-hardware-concurrency" => "navigator.hardwareConcurrency（原生 persona CPU 核数）",
        "fingerprint-noise" => "仅存在性开关：出现即开启 Canvas/Audio/Rects 噪声（非裸参数形式无效）",
        "ozone-override-screen-size" => "Linux 无头下覆盖物理屏幕尺寸（物理像素 = DIP×DPR）",
        "force-device-scale-factor" => "设备像素比；与屏幕尺寸配对保持 CSS 媒体查询一致",
        "disable-non-proxied-udp" => "WebRTC 只走代理 UDP（非代理 UDP 禁用）",
        "disable-quic" => "走代理时禁用 QUIC/HTTP3（UDP 会绕过 --proxy-server 的 TCP 隧道）",
        "force-webrtc-ip-handling-policy" => "WebRTC IP 策略：disable_non_proxied_udp，禁止非代理 UDP 直连",
        "dns-over-https-mode" => "走代理时必须设为 off，否则 DoH 绕过代理解析域名",
        "test-type" => "配合代理时加，抑制部分企业策略与首启弹窗",
        "host-resolver-rules" => "MAP * ~NOTFOUND 让所有非代理解析失败，堵 DNS 泄漏",
        "user-data-dir" => "每个环境独立的数据目录，Cookie/缓存天然隔离",
        "window-size" => "窗口外框尺寸",
        "window-position" => "窗口起始坐标，由 screenLocation 锚点计算",
        "remote-debugging-port" => "CDP 调试端口（仅显式 --debug-cdp 时输出）",
        "remote-allow-origins" => "允许的本机 CDP WebSocket Origin（仅 --debug-cdp 输出）",
        "no-sandbox" => "关闭 Chromium 沙箱（仅显式 --no-sandbox 应急）",
        "enable-unsafe-swiftshader" => "无 GPU 时用 SwiftShader 软渲染（仅显式 opt-in）",
        "disable-features" => "统一关掉会干扰指纹一致性或暴露自动化特征的 feature 集",
        "load-extension" => "加载本环境的临时 MV3 扩展目录",
        "ignore-gpu-blocklist" => "忽略 GPU 黑名单，保证无 GPU 环境下 WebGL 可用",
        "mute-audio" => "关闭音频输出时用，避免无声环境成为特征",
        "blink-settings" => "按需改 Blink 行为（如 pictureSwitch=false 时关图片加载）",
        "enable-blink-features" => "开启 Blink runtime feature（如 WebShare）",
        "ignore-certificate-errors" => "忽略 TLS 错误（deviceTlsErrorIgnoreSwitch）",
        "disable-webgl" => "关闭 WebGL",
        "headless" => "无头模式；headful 下 outerWidth/innerWidth 才是真实窗口值",
        "start-minimized" => "有头模式下以最小化状态启动，避免抢占桌面焦点（no_activate）",
        "disable-dev-shm-usage" => "容器里 /dev/shm 太小会导致渲染进程崩溃",
        "no-first-run" => "跳过首启向导",
        "no-default-browser-check" => "跳过默认浏览器检查",
        "lang" => "浏览器 UI 语言",
        "accept-lang" => "Accept-Language 与 navigator.languages",
        "timezone" => "IANA 时区（标准 Chromium 参数）",
        "proxy-server" => "代理地址 scheme://host:port",
        "proxy-bypass-list" => "<-loopback>：禁止隐式绕过代理访问本机回环地址",
        "no-proxy-server" => "显式禁用一切代理（含系统代理）",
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
        "fingerprint-gpu-host" => "使用宿主原生 GPU",
        "fingerprint-geolocation" => "站点获得权限后使用指定坐标",
        "apostate-profile" => "宿主设备模式的字体、媒体、语言和时区配置",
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
            | "proxy-bypass-list"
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
            | "start-minimized"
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
            | "fingerprint-gpu-host"
            | "fingerprint-geolocation"
            | "apostate-profile"
            | "headless"
    ) || is_live_anywhere(name)
}

fn is_live_for(_flavor: crate::KernelFlavor, _platform: &str, name: &str) -> bool {
    match _flavor {
        crate::KernelFlavor::AliasModeChromium => is_live_aliasmode(name),
        crate::KernelFlavor::MiniBlink => false,
    }
}

/// 返回每条参数的中文说明（顺序与参数输出一致）；按 flavor 区分语义。
///
/// `explain` 等价于 `explain_for(KernelFlavor::AliasModeChromium, args)`。
#[must_use]
pub fn explain_for(flavor: crate::KernelFlavor, args: &[String]) -> Vec<Arg> {
    let platform = crate::manifest::platform();
    args.iter()
        .map(|s| {
            let (name, value) = split_arg(s);
            Arg {
                name: name.to_string(),
                value: value.to_string(),
                note: find_note_aliasmode(name).to_string(),
                live: is_live_for(flavor, platform, name),
            }
        })
        .collect()
}

/// 返回每条参数的中文说明（顺序与输入一致，默认 AliasModeChromium 语义）。
#[must_use]
pub fn explain(args: &[String]) -> Vec<Arg> {
    explain_for(crate::KernelFlavor::AliasModeChromium, args)
}

/// 返回全量 flag 的说明表（按 flag 名排序）；按 flavor 区分语义。
#[must_use]
pub fn explain_all_for(flavor: crate::KernelFlavor) -> Vec<Arg> {
    const COMMON_NAMES: [&str; 39] = [
        "fingerprint",
        "fingerprint-platform",
        "fingerprint-noise",
        "ozone-override-screen-size",
        "force-device-scale-factor",
        "proxy-server",
        "proxy-bypass-list",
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
        "enable-unsafe-swiftshader",
        "disable-features",
        "load-extension",
        "ignore-gpu-blocklist",
        "mute-audio",
        "blink-settings",
        "enable-blink-features",
        "ignore-certificate-errors",
        "disable-webgl",
        "headless",
        "start-minimized",
        "disable-dev-shm-usage",
        "no-first-run",
        "no-default-browser-check",
        "lang",
        "accept-lang",
        "timezone",
        "fingerprint-platform-version",
        "fingerprint-brand",
    ];
    const ALIASMODE_NAMES: [&str; 11] = [
        "fingerprint-locale",
        "fingerprint-timezone",
        "fingerprint-device-memory",
        "fingerprint-screen-width",
        "fingerprint-screen-height",
        "fingerprint-webrtc-udp",
        "fingerprint-explain",
        "fingerprint-hardware-concurrency",
        "fingerprint-gpu-host",
        "fingerprint-geolocation",
        "apostate-profile",
    ];
    let platform = crate::manifest::platform();
    let mut names: Vec<&str> = COMMON_NAMES.to_vec();
    match flavor {
        crate::KernelFlavor::AliasModeChromium => names.extend(ALIASMODE_NAMES),
        // MiniBlink 不消费 Chromium flag；全量表仍列出通用名字，均标非本 flavor。
        crate::KernelFlavor::MiniBlink => {}
    }
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .map(|n| Arg {
            name: n.to_string(),
            value: String::new(),
            note: find_note_aliasmode(n).to_string(),
            live: is_live_for(flavor, platform, n),
        })
        .collect()
}

/// 返回全量 flag 的说明表（按 flag 名排序，默认 AliasModeChromium 语义）。
#[must_use]
pub fn explain_all() -> Vec<Arg> {
    explain_all_for(crate::KernelFlavor::AliasModeChromium)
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

#[cfg(test)]
#[test]
fn aliasmode_screen_size_and_dpr_stay_paired() {
    let mut window = whorl_model::defaults::default_window_fingerprint("windows");
    window.screen_preset = None;
    for headless in [false, true] {
        let opts = Opts {
            headless,
            ..Opts::default()
        };
        let a = args(&window, None, &opts);
        let fp = whorl_fpgen::from_window(&window);
        assert!(
            a.iter()
                .any(|x| x == &format!("--fingerprint-screen-width={}", fp.screen_width)),
            "{a:?}"
        );
        assert!(
            a.iter()
                .any(|x| x == &format!("--fingerprint-screen-height={}", fp.screen_height)),
            "{a:?}"
        );
        assert!(
            a.iter()
                .any(|x| x == &format!("--force-device-scale-factor={}", fp.device_pixel_ratio)),
            "屏幕宽高与 DPR 必须同对下发: {a:?}"
        );
    }

    window.screen_preset = Some("2048x1152".into());
    let a = args(&window, None, &Opts::default());
    assert!(a.iter().any(|x| x == "--fingerprint-screen-width=2048"));
    assert!(a.iter().any(|x| x == "--fingerprint-screen-height=1152"));
    assert!(a.iter().any(|x| x == "--force-device-scale-factor=1.25"));
}

#[cfg(test)]
#[test]
fn host_device_profile_keeps_locale_and_network_policy() {
    use base64::Engine as _;

    let mut window = whorl_model::defaults::default_window_fingerprint("windows");
    window.timezone = "Asia/Shanghai".into();
    window.language_view = "en-US".into();
    window.web_rtc = whorl_model::webrtc::DISABLED.into();
    let opts = Opts::default();
    let baseline = args(&window, None, &opts);
    assert!(
        baseline
            .iter()
            .all(|arg| !arg.starts_with("--apostate-profile="))
    );

    window.allowed_local_fonts.push("Times New Roman".into());
    window.hide_media_devices = true;
    let configured = args(&window, None, &opts);
    let encoded = configured
        .iter()
        .find_map(|arg| arg.strip_prefix("--apostate-profile="))
        .expect("font and media configuration");
    let json = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let profile: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(
        profile["fonts"]["enumeration_allowlist"][0],
        "Times New Roman"
    );
    assert_eq!(profile["media"]["audioinput_count"], 0);
    assert_eq!(profile["media"]["videoinput_count"], 0);
    assert_eq!(profile["media"]["audiooutput_count"], 0);
    assert_eq!(profile["locale"]["timezone"], "Asia/Shanghai");
    assert_eq!(profile["locale"]["application"], "en-US");
    assert_eq!(profile["screen"]["width"], 1920);
    assert_eq!(profile["screen"]["color_depth"], 24);
    assert!(
        configured
            .iter()
            .all(|arg| !arg.starts_with("--force-device-scale-factor=")),
        "本机硬件模式不能同时强推 fpgen DPR 覆盖 profile.screen.device_pixel_ratio: {configured:?}"
    );
    assert!(
        !configured
            .iter()
            .any(|arg| arg.starts_with("--fingerprint="))
    );
    assert!(
        configured
            .iter()
            .any(|arg| arg == "--fingerprint-webrtc-udp=block")
    );
}

#[cfg(test)]
mod extctl_bypass_tests {
    use super::*;

    #[test]
    fn proxy_bypass_list_only_exempts_extctl_port_when_set() {
        let mut o = Opts::default();
        assert_eq!(proxy_bypass_list(&o), "<-loopback>");
        o.extctl_port = 54321;
        assert_eq!(proxy_bypass_list(&o), "<-loopback>;127.0.0.1:54321");

        let w = Window::default();
        let px = Proxy {
            protocol: "http".into(),
            host: "198.51.100.10".into(),
            port: 8080,
            ..Proxy::default()
        };
        let a = args(&w, Some(&px), &o);
        assert!(
            a.iter()
                .any(|x| x == "--proxy-bypass-list=<-loopback>;127.0.0.1:54321"),
            "{a:?}"
        );
    }
}
