//! MiniBlink（`mb132_x64.dll`）宿主：加载嵌入式 Blink 内核、创建真实窗口并驱动消息循环。
//!
//! MiniBlink 不是 Chromium 命令行浏览器，而是由宿主加载的 C API DLL。`whorl` 二进制通过隐藏子命令
//! `__miniblink-host --config <json>` 进入这里；launcher 负责写配置并拉起宿主进程。
//!
//! 平台边界：仅 Windows x64 支持真实运行；其它平台返回明确错误。指纹引导 JS 在 `document-ready`
//! 后由宿主事件循环异步执行（不能在 MiniBlink 的回调内重入引擎），首个同步内联脚本仍能看到原生值，
//! 这是 MiniBlink 路径的已知边界，不等价于 aliasmode 的原生 C++ persona。
#![deny(unsafe_code)]

use std::path::Path;
#[cfg(windows)]
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

/// MiniBlink 132 的固定版本标签（`mb132_x64.dll`，`FileVersion 132.20250707.0.0`）。
pub const MINIBLINK_VERSION: &str = "132.20250707.0.0";

/// 在候选目录里查找 MiniBlink DLL（`mb132_x64.dll` / 含 `miniblink`/`mb132` 的 `.dll`）。
///
/// 搜索顺序：显式 `WHORL_MINIBLINK_DLL`（由调用方传入）→ 启动器解析的内核路径（若本身是 `.dll`）
/// → 内核路径所在目录 → `<home>/kernel/**` 取最高版本目录。找不到返回 `None`。
#[must_use]
pub fn find_dll(explicit: &str, resolved_kernel: &Path, home: &Path) -> Option<std::path::PathBuf> {
    let is_dll = |p: &Path| -> bool {
        p.is_file()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".dll"))
    };
    if !explicit.trim().is_empty() {
        let p = Path::new(explicit);
        if is_dll(p) {
            return Some(p.to_path_buf());
        }
    }
    if is_dll(resolved_kernel) {
        return Some(resolved_kernel.to_path_buf());
    }
    if let Some(dir) = resolved_kernel.parent()
        && let Some(p) = find_dll_in(dir)
    {
        return Some(p);
    }
    let kernel_root = home.join("kernel");
    let mut best: Option<(String, std::path::PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(&kernel_root) {
        for ent in rd.flatten() {
            if !ent.path().is_dir() {
                continue;
            }
            if let Some(p) = find_dll_in(&ent.path()) {
                let key = ent.file_name().to_string_lossy().into_owned();
                if best.as_ref().is_none_or(|(k, _)| key > *k) {
                    best = Some((key, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// 在一个目录里按 MiniBlink 命名规则找 DLL（32 位不适用于 x64 `whorl`，只取 x64/通用名）。
fn find_dll_in(dir: &Path) -> Option<std::path::PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut names: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    let l = n.to_ascii_lowercase();
                    l.ends_with(".dll")
                        && !l.contains("_x32")
                        && (l == "mb132_x64.dll" || l.contains("miniblink") || l.contains("mb132"))
                })
        })
        .collect();
    names.sort();
    let preferred = names.iter().find(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("mb132_x64.dll"))
    });
    preferred.cloned().or_else(|| names.into_iter().next())
}

/// 启动器写入 profile 目录、传给隐藏宿主子命令的 JSON 配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HostConfig {
    /// `mb132_x64.dll` 的绝对路径。
    pub dll_path: String,
    /// 要原生写入 `navigator.userAgent` 的 UA。
    pub user_agent: String,
    /// 主语言（如 `en-US`）与 `navigator.languages` 列表。
    pub language: String,
    /// 语言列表（首个为首选语言）。
    pub languages: Vec<String>,
    /// 若为空，由宿主按系统默认时区工作。
    pub timezone: String,
    /// `navigator.platform`（如 `Win32`）。
    pub platform: String,
    /// `navigator.hardwareConcurrency`；`<=0` 表示不改。
    pub hardware_concurrency: i64,
    /// `navigator.deviceMemory`；`<=0` 表示不改。
    pub device_memory: i64,
    /// 逻辑屏幕尺寸与 DPR；`<=0` 表示不改。
    pub screen_width: i64,
    /// 逻辑屏幕高。
    pub screen_height: i64,
    /// 设备像素比。
    pub device_pixel_ratio: f64,
    /// 首个导航 URL（空 = `about:blank`）。
    pub start_url: String,
    /// 窗口标题（空 = 不强制）。
    pub title: String,
    /// 该窗口独立的 profile 目录（cookie / localStorage / cache 落在其下）。
    pub profile_dir: String,
    /// 原生窗口几何。
    pub width: i32,
    /// 原生窗口高。
    pub height: i32,
    /// 原生窗口 x。
    pub x: i32,
    /// 原生窗口 y。
    pub y: i32,
    /// 绑定的上游代理；`None` 表示直连/不额外设置。
    pub proxy: Option<ProxyConfig>,
    /// 无头渲染开关；默认有头窗口。
    pub headless: bool,
    /// 是否应用指纹引导脚本（文档就绪后执行）。
    pub apply_bootstrap: bool,
    /// 引导脚本文件路径（launcher 写入 profile 目录）；空则由宿主按配置生成。
    pub bootstrap_path: String,
    /// 宿主就绪时写入的标记文件（launcher 用它确认窗口/引导脚本已启动）。
    pub ready_path: String,
}

/// 传给 `mbSetProxy` 的代理配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProxyConfig {
    /// `http` / `https` / `socks4` / `socks5` / `socks5h`。
    pub protocol: String,
    /// 上游主机名或 IP。
    pub host: String,
    /// 上游端口。
    pub port: u16,
    /// 代理用户名（MiniBlink 原生 `mbProxy` 字段）。
    pub username: String,
    /// 代理密码（不写日志、不回传）。
    pub password: String,
}

/// 事件循环退出标记（`mbOnClose` 回调写入）。
#[cfg(windows)]
static CLOSED: AtomicBool = AtomicBool::new(false);
/// 当前文档已就绪、等待事件循环应用引导脚本。
#[cfg(windows)]
static READY: AtomicBool = AtomicBool::new(false);
/// 当前文档的引导脚本已被事件循环取出执行。
#[cfg(windows)]
static APPLIED: AtomicBool = AtomicBool::new(false);

/// 解析隐藏子命令参数（`--config <path>`）并运行宿主事件循环。
///
/// # Errors
/// 配置缺失/无法读取、非 Windows 平台、DLL 加载失败或缺少导出时返回原因。
pub fn run_from_args(args: &[String]) -> Result<(), String> {
    let mut cfg_path: Option<&str> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                cfg_path = args.get(i).map(String::as_str);
            }
            "--help" | "-h" => {
                return Err("用法: whorl __miniblink-host --config <config.json>".to_string());
            }
            other => return Err(format!("未知参数: {other}")),
        }
        i += 1;
    }
    let Some(cfg_path) = cfg_path else {
        return Err("用法: whorl __miniblink-host --config <config.json>".to_string());
    };
    let raw = std::fs::read_to_string(cfg_path)
        .map_err(|e| format!("读取 MiniBlink 宿主配置失败 {cfg_path}: {e}"))?;
    // Windows 编辑器/PowerShell 常写 UTF-8 BOM；serde_json 不认，读入时剥掉。
    let raw = raw.trim_start_matches('\u{feff}');
    let cfg: HostConfig =
        serde_json::from_str(raw).map_err(|e| format!("MiniBlink 宿主配置 JSON 无效: {e}"))?;
    run(cfg)
}

/// 在 Windows 上加载 DLL 并运行真实窗口；其它平台返回不支持。
///
/// # Errors
/// DLL 不存在、必选导出缺失、创建窗口失败等。
pub fn run(cfg: HostConfig) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_host::run(cfg)
    }
    #[cfg(not(windows))]
    {
        let _ = cfg;
        Err("MiniBlink 仅支持 Windows（需要 mb132_x64.dll）；当前平台不可用".to_string())
    }
}

/// 生成在 `document-ready` 后执行的指纹引导 JS。
///
/// 只做宿主层可确定设置的属性（UA/platform/语言/CPU/内存/屏幕/时区/webdriver），不伪造 Canvas/WebGL/
/// Audio 等原生渲染结果；MiniBlink 的 Blink/V8 版本与 aliasmode 159 不同，不能把该脚本当成原生 persona。
#[must_use]
pub fn bootstrap_script(cfg: &HostConfig, tz_offset_min: Option<i64>) -> String {
    // JSON 转义之外再把 `<` 写成 `\u003c`：即使脚本被嵌进 HTML，也不会提前闭合 `</script>`。
    let j = |v: &str| {
        serde_json::to_string(v)
            .unwrap_or_else(|_| "\"\"".to_string())
            .replace('<', "\\u003c")
    };
    let langs = serde_json::to_string(&cfg.languages)
        .unwrap_or_else(|_| "[]".to_string())
        .replace('<', "\\u003c");
    let mut js = String::from(
        "(function(){\n\
         var cfg={ua:",
    );
    js.push_str(&j(&cfg.user_agent));
    js.push_str(",platform:");
    js.push_str(&j(&cfg.platform));
    js.push_str(",lang:");
    js.push_str(&j(&cfg.language));
    js.push_str(",langs:");
    js.push_str(&langs);
    js.push_str(&format!(
        ",cpu:{},mem:{},sw:{},sh:{},dpr:{}",
        cfg.hardware_concurrency.max(0),
        cfg.device_memory.max(0),
        cfg.screen_width.max(0),
        cfg.screen_height.max(0),
        cfg.device_pixel_ratio.max(0.0)
    ));
    js.push_str(",tz:");
    js.push_str(&j(&cfg.timezone));
    js.push_str(",tzOff:");
    js.push_str(&match tz_offset_min {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    });
    js.push_str(
        r##"};
function def(o,p,v){try{if(o&&(p in o||true)){Object.defineProperty(o,p,{get:function(){return v;},configurable:true,enumerable:true});return true;}}catch(e){}return false;}
function tryDef(targets,p,v){for(var i=0;i<targets.length;i++){if(def(targets[i],p,v))return true;}return false;}
var nav=[window.Navigator&&window.Navigator.prototype,window.navigator];
if(cfg.ua){tryDef(nav,'userAgent',cfg.ua);tryDef(nav,'appVersion',cfg.ua.replace(/^Mozilla\//,''));}
if(cfg.platform){tryDef(nav,'platform',cfg.platform);}
if(cfg.lang){tryDef(nav,'language',cfg.lang);if(cfg.langs.length){tryDef(nav,'languages',Object.freeze(cfg.langs.slice()));}}
if(cfg.cpu>0){tryDef(nav,'hardwareConcurrency',cfg.cpu);}
if(cfg.mem>0){tryDef(nav,'deviceMemory',cfg.mem);}
tryDef(nav,'webdriver',false);
tryDef(nav,'vendor','Google Inc.');
tryDef(nav,'vendorSub','');
if(cfg.langs.length){tryDef(nav,'acceptLanguage',cfg.langs.join(','));}
if(cfg.sw>0){tryDef([window.Screen&&window.Screen.prototype,window.screen],'width',cfg.sw);tryDef([window.Screen&&window.Screen.prototype,window.screen],'availWidth',cfg.sw);}
if(cfg.sh>0){tryDef([window.Screen&&window.Screen.prototype,window.screen],'height',cfg.sh);tryDef([window.Screen&&window.Screen.prototype,window.screen],'availHeight',cfg.sh);}
tryDef([window.Screen&&window.Screen.prototype,window.screen],'colorDepth',24);
tryDef([window.Screen&&window.Screen.prototype,window.screen],'pixelDepth',24);
if(cfg.dpr>0){tryDef([window],'devicePixelRatio',cfg.dpr);}
tryDef([window],'outerWidth',cfg.sw);tryDef([window],'innerWidth',cfg.sw);
tryDef([window],'outerHeight',cfg.sh);tryDef([window],'innerHeight',cfg.sh);
if(cfg.tz){
  try{var origRO=Intl.DateTimeFormat.prototype.resolvedOptions;Intl.DateTimeFormat.prototype.resolvedOptions=function(){var r=origRO.apply(this,arguments);try{r.timeZone=cfg.tz;}catch(e){}return r;};}catch(e){}
  if(cfg.tzOff!==null){try{var om=Date.prototype.getTimezoneOffset;Date.prototype.getTimezoneOffset=function(){return cfg.tzOff!==null?cfg.tzOff:om.apply(this,arguments);};}catch(e){}}
}
})();
try{
  var rb={ua:navigator.userAgent,platform:navigator.platform,lang:navigator.language,
    langs:navigator.languages?Array.prototype.slice.call(navigator.languages):[],
    cpu:navigator.hardwareConcurrency,mem:navigator.deviceMemory,webdriver:navigator.webdriver,
    sw:screen.width,sh:screen.height,dpr:window.devicePixelRatio,tz:''};
  try{rb.tz=Intl.DateTimeFormat().resolvedOptions().timeZone||'';}catch(e){}
  if(typeof console!=='undefined'&&console.log){console.log('__WHORL_MB_READY__'+JSON.stringify(rb));}
}catch(e){}
"##,
    );
    js
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_host {
    use std::ffi::{CStr, CString, c_void};
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;

    use super::{APPLIED, CLOSED, HostConfig, READY, bootstrap_script};

    type MbWebView = isize;
    type MbFrame = *mut c_void;

    static BOOTSTRAP: OnceLock<Mutex<Option<CString>>> = OnceLock::new();

    fn bootstrap_slot() -> &'static Mutex<Option<CString>> {
        BOOTSTRAP.get_or_init(|| Mutex::new(None))
    }

    fn emit(v: serde_json::Value) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{v}");
        let _ = out.flush();
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MbProxy {
        kind: i32,
        hostname: [u8; 100],
        port: u16,
        username: [u8; 50],
        password: [u8; 50],
    }

    /// `mb.h` 的 `mbSettings`（x64：264 字节）。`mbInit` 会读写整个结构，尺寸必须精确。
    #[repr(C)]
    struct MbSettings {
        proxy: MbProxy,
        mask: u32,
        blink_thread_init_callback: *const c_void,
        blink_thread_init_callback_param: *mut c_void,
        version: isize,
        main_dll_path: *const u16,
        main_dll_handle: *mut c_void,
        config: *const u8,
    }

    const _: () = assert!(std::mem::size_of::<MbSettings>() == 264);
    const _: () = assert!(std::mem::size_of::<MbProxy>() == 208);

    fn empty_settings() -> MbSettings {
        MbSettings {
            proxy: MbProxy {
                kind: 0,
                hostname: [0; 100],
                port: 0,
                username: [0; 50],
                password: [0; 50],
            },
            mask: 0,
            blink_thread_init_callback: std::ptr::null(),
            blink_thread_init_callback_param: std::ptr::null_mut(),
            version: 20200319,
            main_dll_path: std::ptr::null(),
            main_dll_handle: std::ptr::null_mut(),
            config: std::ptr::null(),
        }
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
        fn SetDllDirectoryW(path: *const u16) -> i32;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Msg {
        hwnd: *mut c_void,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PeekMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32, remove: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn SetTimer(hwnd: *mut c_void, id: usize, elapse: u32, func: *const c_void) -> usize;
        fn IsWindow(hwnd: *mut c_void) -> i32;
    }
    const PM_REMOVE: u32 = 0x0001;

    type FnInit = unsafe extern "system" fn(*const c_void);
    type FnCreateWebWindow =
        unsafe extern "system" fn(i32, *mut c_void, i32, i32, i32, i32) -> MbWebView;
    type FnSetUserAgent = unsafe extern "system" fn(MbWebView, *const u8);
    type FnLoadURL = unsafe extern "system" fn(MbWebView, *const u8);
    type FnSetProxy = unsafe extern "system" fn(MbWebView, *const MbProxy);
    type FnSetBool = unsafe extern "system" fn(MbWebView, i32);
    type FnSetPath = unsafe extern "system" fn(MbWebView, *const u16);
    type FnSetTitleW = unsafe extern "system" fn(MbWebView, *const u16);
    type FnDestroy = unsafe extern "system" fn(MbWebView);
    type FnRunJs = unsafe extern "system" fn(
        MbWebView,
        MbFrame,
        *const u8,
        i32,
        unsafe extern "system" fn(MbWebView, *mut c_void, *mut c_void, i64),
        *mut c_void,
        *mut c_void,
    );
    type DocReadyCb = unsafe extern "system" fn(MbWebView, *mut c_void, MbFrame);
    type TitleCb = unsafe extern "system" fn(MbWebView, *mut c_void, *const u8);
    type CloseCb = unsafe extern "system" fn(MbWebView, *mut c_void, *mut c_void) -> i32;
    type LoadingFinishCb =
        unsafe extern "system" fn(MbWebView, *mut c_void, MbFrame, *const u8, i32, *const u8);
    type FnOnDocReady = unsafe extern "system" fn(MbWebView, DocReadyCb, *mut c_void);
    type FnOnTitle = unsafe extern "system" fn(MbWebView, TitleCb, *mut c_void);
    type FnOnClose = unsafe extern "system" fn(MbWebView, CloseCb, *mut c_void) -> i32;
    type FnOnLoadingFinish = unsafe extern "system" fn(MbWebView, LoadingFinishCb, *mut c_void);
    type FnGetWindowHandle = unsafe extern "system" fn(MbWebView) -> *mut c_void;
    type ConsoleCb = unsafe extern "system" fn(
        MbWebView,
        *mut c_void,
        i32,
        *const u8,
        *const u8,
        u32,
        *const u8,
    );
    type FnOnConsole = unsafe extern "system" fn(MbWebView, ConsoleCb, *mut c_void);

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn fill_fixed(dst: &mut [u8], src: &str) {
        let bytes = src.as_bytes();
        let n = bytes.len().min(dst.len().saturating_sub(1));
        dst[..n].copy_from_slice(&bytes[..n]);
        for b in &mut dst[n..] {
            *b = 0;
        }
    }

    unsafe fn sym<T: Copy>(module: *mut c_void, name: &str) -> Result<T, String> {
        let c = CString::new(name).map_err(|e| format!("bad export name: {e}"))?;
        // SAFETY: `module` 是 `LoadLibraryW` 成功返回且仍存活的模块句柄；`c` 是 NUL 结尾导出名。
        let p = unsafe { GetProcAddress(module, c.as_ptr() as *const u8) };
        if p.is_null() {
            return Err(format!("MiniBlink DLL 缺少导出: {name}"));
        }
        // SAFETY: 导出地址与目标函数指针类型 `T` 一一对应（下方 `Fn*` 均按 `mb.h` 的
        // `__stdcall` 签名声明）；调用方只在 DLL 仍加载期间调用。
        Ok(unsafe { std::mem::transmute_copy::<*const c_void, T>(&p) })
    }

    unsafe extern "system" fn cb_document_ready(
        _view: MbWebView,
        _param: *mut c_void,
        _frame: MbFrame,
    ) {
        READY.store(true, std::sync::atomic::Ordering::SeqCst);
        APPLIED.store(false, std::sync::atomic::Ordering::SeqCst);
        emit(serde_json::json!({"event":"ready"}));
    }

    unsafe extern "system" fn cb_title(_view: MbWebView, _param: *mut c_void, title: *const u8) {
        let t = if title.is_null() {
            String::new()
        } else {
            // SAFETY: MiniBlink 在回调期间保证 `title` 是 NUL 结尾 UTF-8 指针；null 已在上面排除。
            unsafe { CStr::from_ptr(title as *const std::ffi::c_char) }
                .to_string_lossy()
                .into_owned()
        };
        emit(serde_json::json!({"event":"title","title":t}));
    }

    unsafe extern "system" fn cb_loading_finish(
        _view: MbWebView,
        _param: *mut c_void,
        _frame: MbFrame,
        url: *const u8,
        result: i32,
        failed: *const u8,
    ) {
        let s = |p: *const u8| -> String {
            if p.is_null() {
                String::new()
            } else {
                // SAFETY: 回调参数 `url`/`failedReason` 由引擎保证为 NUL 结尾字符串或 null。
                unsafe { CStr::from_ptr(p as *const std::ffi::c_char) }
                    .to_string_lossy()
                    .into_owned()
            }
        };
        emit(
            serde_json::json!({"event":"loadingFinish","url":s(url),"result":result,"failed":s(failed)}),
        );
    }

    unsafe extern "system" fn cb_close(
        _view: MbWebView,
        _param: *mut c_void,
        _u: *mut c_void,
    ) -> i32 {
        CLOSED.store(true, std::sync::atomic::Ordering::SeqCst);
        1
    }

    /// `mbRunJs` 的完成回调只记录"脚本已被引擎接受"。
    ///
    /// 实测 mb132：`es` 在 `mbRunJs` 回调里为 NULL、`mbJsToString` 读不到返回值，因此**不能**用它
    /// 判定注入是否生效；真实读回走控制台通道 [`cb_console`]，这里不写 ready 标记，避免陈旧结果
    /// 覆盖回读结论。
    unsafe extern "system" fn cb_run_js_done(
        _view: MbWebView,
        _param: *mut c_void,
        _es: *mut c_void,
        _v: i64,
    ) {
        emit(serde_json::json!({"event":"bootstrapDispatched"}));
    }

    /// 控制台通道：引导脚本把实际读回的 `navigator`/`screen` 值编码成 `__WHORL_MB_READY__<json>`
    /// 发到这里。这是注入后真实读回的证据，而不是「脚本跑过」的推测。
    unsafe extern "system" fn cb_console(
        _view: MbWebView,
        _param: *mut c_void,
        _level: i32,
        message: *const u8,
        _source: *const u8,
        _line: u32,
        _stack: *const u8,
    ) {
        if message.is_null() {
            return;
        }
        // SAFETY: 控制台回调的 `message` 在回调期间有效且以 NUL 结尾；null 已排除。
        let msg = unsafe { CStr::from_ptr(message as *const std::ffi::c_char) }
            .to_string_lossy()
            .into_owned();
        let Some(rest) = msg.strip_prefix("__WHORL_MB_READY__") else {
            return;
        };
        let parsed: serde_json::Value =
            serde_json::from_str(rest).unwrap_or(serde_json::Value::Null);
        let g = |k: &str| parsed.get(k).cloned().unwrap_or(serde_json::Value::Null);
        let want = WANT
            .get()
            .and_then(|w| w.lock().ok().and_then(|g| g.clone()));
        let mut mismatches: Vec<String> = Vec::new();
        if let Some(w) = &want {
            let eq_str = |got: serde_json::Value, exp: &str| got.as_str() == Some(exp);
            if !eq_str(g("ua"), &w.user_agent) {
                mismatches.push("ua".to_string());
            }
            if !eq_str(g("platform"), &w.platform) {
                mismatches.push("platform".to_string());
            }
            if !eq_str(g("lang"), &w.language) {
                mismatches.push("language".to_string());
            }
            if w.hardware_concurrency > 0 && g("cpu").as_i64() != Some(w.hardware_concurrency) {
                mismatches.push("hardwareConcurrency".to_string());
            }
            if w.device_memory > 0 && g("mem").as_i64() != Some(w.device_memory) {
                mismatches.push("deviceMemory".to_string());
            }
            if g("webdriver").as_bool() != Some(false) {
                mismatches.push("webdriver".to_string());
            }
            if !w.languages.is_empty() {
                let got_langs: Vec<String> = g("langs")
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                if got_langs != w.languages {
                    mismatches.push("languages".to_string());
                }
            }
            if !w.timezone.is_empty() && g("tz").as_str() != Some(w.timezone.as_str()) {
                mismatches.push("timezone".to_string());
            }
            if w.screen_width > 0 && g("sw").as_i64() != Some(w.screen_width) {
                mismatches.push("screen.width".to_string());
            }
            if w.screen_height > 0 && g("sh").as_i64() != Some(w.screen_height) {
                mismatches.push("screen.height".to_string());
            }
            if w.device_pixel_ratio > 0.0
                && (g("dpr").as_f64().unwrap_or(0.0) - w.device_pixel_ratio).abs() > 0.01
            {
                mismatches.push("devicePixelRatio".to_string());
            }
        }
        let ok = mismatches.is_empty() && parsed.is_object();
        let applied = serde_json::json!({
            "event":"bootstrapApplied",
            "ok":ok,
            "mismatches":mismatches,
            "readback":parsed,
        });
        if let Some(p) = READY_PATH
            .get()
            .and_then(|p| p.lock().ok().and_then(|g| g.clone()))
        {
            let _ = std::fs::write(p, format!("{}\n", applied));
        }
        emit(applied);
    }

    fn proxy_of(cfg: &HostConfig) -> Option<MbProxy> {
        let p = cfg.proxy.as_ref()?;
        if p.host.trim().is_empty() || p.port == 0 {
            return None;
        }
        let kind = match p.protocol.trim().to_ascii_lowercase().as_str() {
            "socks5" | "socks5h" => 5,
            "socks4" => 3,
            "socks4a" => 2,
            _ => 1,
        };
        let mut pr = MbProxy {
            kind,
            hostname: [0; 100],
            port: p.port,
            username: [0; 50],
            password: [0; 50],
        };
        fill_fixed(&mut pr.hostname, &p.host);
        fill_fixed(&mut pr.username, &p.username);
        fill_fixed(&mut pr.password, &p.password);
        Some(pr)
    }

    pub fn run(cfg: HostConfig) -> Result<(), String> {
        if cfg.dll_path.trim().is_empty() {
            return Err("MiniBlink DLL 路径为空".to_string());
        }
        if !Path::new(&cfg.dll_path).is_file() {
            return Err(format!("MiniBlink DLL 不存在: {}", cfg.dll_path));
        }
        emit(serde_json::json!({"event":"started","pid":std::process::id(),"engine":"miniblink"}));
        // SAFETY: 整段只调用 Win32 与 MiniBlink C API：`wide()` 产出的 UTF-16 均 NUL 结尾；
        // `module` 在 `run_loaded` 返回前保持加载，返回后立即 `FreeLibrary`。
        unsafe {
            let dir = PathBuf::from(&cfg.dll_path)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let wdir = wide(&dir);
            let _ = SetDllDirectoryW(wdir.as_ptr());
            let wpath = wide(&cfg.dll_path);
            let module = LoadLibraryW(wpath.as_ptr());
            if module.is_null() {
                return Err(format!(
                    "LoadLibraryW 失败 {}: {}",
                    cfg.dll_path,
                    std::io::Error::last_os_error()
                ));
            }
            let result = run_loaded(&cfg, module);
            let _ = FreeLibrary(module);
            result
        }
    }

    unsafe fn run_loaded(cfg: &HostConfig, module: *mut c_void) -> Result<(), String> {
        // SAFETY: `module` 是有效的 MiniBlink DLL；每个导出都用 `sym` 校验签名后调用，
        // 传给引擎的指针（UA/路径/脚本）都是 NUL 结尾且生命周期覆盖调用；窗口句柄 `view`
        // 在 `mbCreateWebWindow` 成功后才使用，退出循环后 `mbDestroyWebView` 释放。
        unsafe {
            let mb_init: FnInit = sym(module, "mbInit")?;
            let create: FnCreateWebWindow = sym(module, "mbCreateWebWindow")?;
            let set_ua: FnSetUserAgent = sym(module, "mbSetUserAgent")?;
            let load_url: FnLoadURL = sym(module, "mbLoadURL")?;
            let set_proxy: FnSetProxy = sym(module, "mbSetProxy")?;
            let on_ready: FnOnDocReady = sym(module, "mbOnDocumentReady")?;
            let on_title: FnOnTitle = sym(module, "mbOnTitleChanged")?;
            let on_loading: FnOnLoadingFinish = sym(module, "mbOnLoadingFinish")?;
            let on_close: FnOnClose = sym(module, "mbOnClose")?;
            let run_js: FnRunJs = sym(module, "mbRunJs")?;
            let destroy: FnDestroy = sym(module, "mbDestroyWebView")?;
            let set_headless: Result<FnSetBool, String> = sym(module, "mbSetHeadlessEnabled");
            let set_cookie: Result<FnSetPath, String> = sym(module, "mbSetCookieJarFullPath");
            let set_local: Result<FnSetPath, String> = sym(module, "mbSetLocalStorageFullPath");
            let set_cache: Result<FnSetPath, String> = sym(module, "mbSetDiskCachePath");
            let set_title_w: Result<FnSetTitleW, String> = sym(module, "mbSetWindowTitleW");
            let get_window_handle: Result<FnGetWindowHandle, String> =
                sym(module, "mbGetPlatformWindowHandle");
            let on_console: FnOnConsole = sym(module, "mbOnConsole")?;

            let settings = empty_settings();
            mb_init(&settings as *const MbSettings as *const c_void);

            // MB_WINDOW_TYPE_POPUP = 0（真实顶层窗口）。
            let view = create(0, std::ptr::null_mut(), cfg.x, cfg.y, cfg.width, cfg.height);
            if view == 0 {
                return Err("mbCreateWebWindow 返回 NULL".to_string());
            }
            let ua = CString::new(cfg.user_agent.as_str())
                .map_err(|e| format!("userAgent contains NUL: {e}"))?;
            if !cfg.user_agent.is_empty() {
                set_ua(view, ua.as_ptr() as *const u8);
            }
            if !cfg.profile_dir.is_empty() {
                let join = |name: &str| -> Vec<u16> {
                    let p = PathBuf::from(&cfg.profile_dir).join(name);
                    let _ = std::fs::create_dir_all(&p);
                    wide(&p.display().to_string())
                };
                if let Ok(f) = set_cookie {
                    let p = join("cookies");
                    f(view, p.as_ptr());
                }
                if let Ok(f) = set_local {
                    let p = join("localstorage");
                    f(view, p.as_ptr());
                }
                if let Ok(f) = set_cache {
                    let p = join("cache");
                    f(view, p.as_ptr());
                }
            }
            if let Ok(f) = set_headless
                && cfg.headless
            {
                f(view, 1);
            }
            if let Ok(f) = set_title_w
                && !cfg.title.is_empty()
            {
                let wt = wide(&cfg.title);
                f(view, wt.as_ptr());
            }
            if let Some(pr) = proxy_of(cfg) {
                set_proxy(view, &pr as *const MbProxy);
            }
            on_ready(view, cb_document_ready, std::ptr::null_mut());
            on_title(view, cb_title, std::ptr::null_mut());
            on_loading(view, cb_loading_finish, std::ptr::null_mut());
            on_close(view, cb_close, std::ptr::null_mut());
            on_console(view, cb_console, std::ptr::null_mut());

            if cfg.apply_bootstrap && !cfg.user_agent.is_empty() {
                let js = if !cfg.bootstrap_path.trim().is_empty() {
                    std::fs::read_to_string(&cfg.bootstrap_path).unwrap_or_default()
                } else {
                    let tz_off = tz_offset_minutes(&cfg.timezone);
                    bootstrap_script(cfg, tz_off)
                };
                if let Ok(c) = CString::new(js)
                    && let Ok(mut g) = bootstrap_slot().lock()
                {
                    *g = Some(c);
                }
            }
            if let Ok(mut g) = READY_PATH.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(PathBuf::from(&cfg.ready_path));
            }
            if let Ok(mut g) = WANT.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(Want {
                    user_agent: cfg.user_agent.clone(),
                    platform: cfg.platform.clone(),
                    language: cfg.language.clone(),
                    hardware_concurrency: if cfg.hardware_concurrency > 0 {
                        cfg.hardware_concurrency
                    } else {
                        0
                    },
                    device_memory: cfg.device_memory.max(0),
                    languages: cfg.languages.clone(),
                    timezone: cfg.timezone.clone(),
                    screen_width: cfg.screen_width.max(0),
                    screen_height: cfg.screen_height.max(0),
                    device_pixel_ratio: cfg.device_pixel_ratio.max(0.0),
                });
            }

            CLOSED.store(false, std::sync::atomic::Ordering::SeqCst);
            READY.store(false, std::sync::atomic::Ordering::SeqCst);
            APPLIED.store(false, std::sync::atomic::Ordering::SeqCst);

            let url = if cfg.start_url.trim().is_empty() {
                "about:blank".to_string()
            } else {
                cfg.start_url.clone()
            };
            let curl = CString::new(url).map_err(|e| format!("startUrl contains NUL: {e}"))?;
            load_url(view, curl.as_ptr() as *const u8);

            let _ = SetTimer(std::ptr::null_mut(), 1, 100, std::ptr::null());
            let hwnd = get_window_handle
                .ok()
                .map(|f| f(view))
                .unwrap_or(std::ptr::null_mut());
            let mut msg: Msg = std::mem::zeroed();
            loop {
                if CLOSED.load(Ordering::SeqCst) || (!hwnd.is_null() && IsWindow(hwnd) == 0) {
                    break;
                }
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == 0x0012 {
                        CLOSED.store(true, Ordering::SeqCst);
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if READY.swap(false, Ordering::SeqCst) {
                    let js = bootstrap_slot().lock().ok().and_then(|g| g.clone());
                    if let Some(js) = js {
                        // MiniBlink 约定 frameId = -2 表示主帧（mb.cpp: `(mbWebFrameHandle)-2 == frameId`
                        // 时内部换成 wkeWebFrameGetMainFrame）。直接用 mbWebFrameGetMainFrame 的返回值
                        // 在 about:blank 上会让回调拿到空执行上下文；传 -2 由引擎自己解析主帧。
                        let frame = (-2isize) as MbFrame;
                        let jp = js.as_ptr() as *const u8;
                        // MiniBlink 异步消费脚本指针：把 CString 泄漏到进程退出，避免悬垂。
                        std::mem::forget(js);
                        run_js(
                            view,
                            frame,
                            jp,
                            0,
                            cb_run_js_done,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                        );
                    } else {
                        emit(
                            serde_json::json!({"event":"bootstrapApplied","ok":true,"value":0,"skipped":true}),
                        );
                    }
                    APPLIED.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            emit(serde_json::json!({"event":"closed"}));
            destroy(view);
            let _ = ua;
            Ok(())
        }
    }

    fn tz_offset_minutes(tz: &str) -> Option<i64> {
        use chrono::{Offset as _, Utc};
        let tz: chrono_tz::Tz = tz.trim().parse().ok()?;
        let now = Utc::now().with_timezone(&tz);
        let east = i64::from(now.offset().fix().local_minus_utc()) / 60;
        Some(-east)
    }

    static READY_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    static WANT: OnceLock<Mutex<Option<Want>>> = OnceLock::new();

    #[derive(Clone)]
    struct Want {
        user_agent: String,
        platform: String,
        language: String,
        hardware_concurrency: i64,
        device_memory: i64,
        languages: Vec<String>,
        timezone: String,
        screen_width: i64,
        screen_height: i64,
        device_pixel_ratio: f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> HostConfig {
        HostConfig {
            dll_path: "C:/mb/mb132_x64.dll".into(),
            user_agent: "Mozilla/5.0 Test".into(),
            language: "en-US".into(),
            languages: vec!["en-US".into(), "en".into()],
            timezone: "America/Los_Angeles".into(),
            platform: "Win32".into(),
            hardware_concurrency: 8,
            device_memory: 8,
            screen_width: 1920,
            screen_height: 1080,
            device_pixel_ratio: 1.0,
            start_url: "https://example.invalid/".into(),
            title: "t".into(),
            profile_dir: "C:/profile".into(),
            width: 1280,
            height: 800,
            x: 0,
            y: 0,
            proxy: None,
            headless: true,
            apply_bootstrap: true,
            bootstrap_path: String::new(),
            ready_path: String::new(),
        }
    }

    #[test]
    fn version_label_is_miniblink_132() {
        assert_eq!(MINIBLINK_VERSION, "132.20250707.0.0");
    }

    #[test]
    fn bootstrap_script_contains_expected_persona_and_readback_probe() {
        let js = bootstrap_script(&sample(), Some(480));
        for needle in [
            "Mozilla/5.0 Test",
            "Win32",
            "en-US",
            "hardwareConcurrency",
            "deviceMemory",
            "webdriver",
            "__WHORL_MB_READY__",
            "tzOff:480",
            "America/Los_Angeles",
        ] {
            assert!(js.contains(needle), "缺少 {needle}");
        }
        // 只改可确定的属性，不伪造 Canvas/WebGL 渲染结果（避免把宿主注入当原生 persona）。
        assert!(!js.contains("getImageData"));
        assert!(!js.contains("getParameter"));
        assert!(!js.contains("AudioContext"));
    }

    #[test]
    fn bootstrap_script_escapes_untrusted_strings() {
        let mut c = sample();
        c.user_agent = "x\";</script>".into();
        c.language = "en\");alert(1);//".into();
        let js = bootstrap_script(&c, None);
        assert!(!js.contains("</script>"));
        assert!(
            js.contains("<\\/script>") || js.contains("\\u003c/script>"),
            "`<` 应被转义"
        );
        // 构造出来的 cfg 是 JS 对象字面量（键不带引号）：只核对字符串值被 JSON 风格转义。
        assert!(js.contains("\\\""));
        assert!(
            js.contains("x\\\";\\u003c/script>"),
            "UA 应按 JSON 字符串转义并转义 `<`"
        );
        assert!(js.contains("en\\\");alert(1);//"), "语言值里的引号应被转义");
    }

    #[test]
    fn find_dll_prefers_explicit_then_kernel_dir() {
        let tmp = std::env::temp_dir().join(format!("whorl-mb-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let kdir = tmp.join("kernel").join("miniblink132");
        std::fs::create_dir_all(&kdir).unwrap();
        let dll = kdir.join("mb132_x64.dll");
        std::fs::write(&dll, b"dll").unwrap();
        // 通过 home/kernel/** 查找。
        let got = find_dll("", &tmp.join("missing-exec"), &tmp).expect("should find dll");
        assert_eq!(got.file_name().unwrap(), "mb132_x64.dll");
        // 显式路径优先。
        let explicit = tmp.join("explicit.dll");
        std::fs::write(&explicit, b"dll").unwrap();
        let got = find_dll(&explicit.to_string_lossy(), &dll, &tmp).expect("explicit wins");
        assert_eq!(got, explicit);
        // x32 不被当作可用内核。
        let x32 = kdir.join("mb132_x32.dll");
        std::fs::write(&x32, b"dll").unwrap();
        let picked = find_dll_in(&kdir).expect("x64 dll still found");
        assert!(
            picked
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("mb132_x64.dll"),
            "x32 不得被选中: {}",
            picked.display()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_run_is_explicit_error() {
        let err = run(sample()).unwrap_err();
        assert!(err.contains("仅支持 Windows"), "{err}");
    }
}
