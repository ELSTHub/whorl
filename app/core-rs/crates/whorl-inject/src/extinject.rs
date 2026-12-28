//! MV3 扩展的清单与 `whorl-inject-ext/` 目录写入（native 零 CDP 握手扩展）。
//!
//! 主线不注入任何 JS monkey-patch：`inject.js` 是薄占位（[`NATIVE_INJECT_JS`]），
//! 指纹值由 C++ 原生 persona（aliasmode-chromium）提供。零 CDP 生产路径附带
//! [`INJECT_BRIDGE_NATIVE_TEMPLATE`] + [`INJECT_SW_NATIVE_JS`]，由 MV3 service worker
//! 在请求帧 MAIN world 读取原生形状标志，并经 `bridge.js` 把就绪报告发给本机 `whorl-extctl`。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::error::InjectError;

/// 每个环境 profile 下的扩展目录名。
pub const DIR_INJECT_EXT: &str = "whorl-inject-ext";

/// MV3 清单（与 Go `injectExtManifest` 逐字节一致）。
pub const INJECT_EXT_MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "WhorlInject",
  "version": "1.0",
  "content_scripts": [{
    "matches": ["<all_urls>", "http://*/*", "https://*/*", "file:///*"],
    "js": ["inject.js"],
    "run_at": "document_start",
    "all_frames": true,
    "match_about_blank": true,
    "match_origin_as_fallback": true,
    "world": "MAIN"
  }]
}
"#;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_SESSION_VERSION: AtomicU64 = AtomicU64::new(0);

/// 在 `path` 所在目录下写一个唯一临时文件并原子 rename 到 `path`。
fn write_file_atomic(path: &std::path::Path, data: &[u8]) -> Result<(), InjectError> {
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let base = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut last_err: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{base}.{}.{}.tmp",
            std::process::id(),
            seq ^ (crate::hash::rand_hex6().len() as u64 * 0x9e37)
        ));
        let mut f = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
                continue;
            }
            Err(e) => {
                return Err(InjectError::io(
                    "扩展注入: 建临时文件失败",
                    tmp.display().to_string(),
                    e,
                ));
            }
        };
        let cleanup = |tmp: &std::path::Path| {
            let _ = std::fs::remove_file(tmp);
        };
        if let Err(e) = std::io::Write::write_all(&mut f, data) {
            drop(f);
            cleanup(&tmp);
            return Err(InjectError::io(
                "扩展注入: 写临时文件失败",
                tmp.display().to_string(),
                e,
            ));
        }
        if let Err(e) = f.sync_all() {
            drop(f);
            cleanup(&tmp);
            return Err(InjectError::io(
                "扩展注入: 关闭临时文件失败",
                tmp.display().to_string(),
                e,
            ));
        }
        drop(f);
        if let Err(e) = std::fs::rename(&tmp, path) {
            cleanup(&tmp);
            return Err(InjectError::io(
                "扩展注入: 替换目标失败",
                path.display().to_string(),
                e,
            ));
        }
        return Ok(());
    }
    Err(InjectError::io(
        "扩展注入: 建临时文件失败",
        path.display().to_string(),
        last_err.unwrap_or_else(|| std::io::Error::other("temp name exhausted")),
    ))
}

/// 带本地控制面的 MV3 清单（生产零 CDP 路径）：增加 ISOLATED world 的 `bridge.js`
/// 与 background service worker。`bridge.js` 通过扩展私有 runtime 消息请
/// SW 在 MAIN world 读取补丁后的可观察值，并把就绪报告交给 SW `fetch` 本机控制通道
/// 上报（SW 的 host permission 不受页面 CORS/混合内容限制）。
/// `scripting` 权限与 `<all_urls>` 主机权限仅用于 `chrome.scripting.executeScript`。
pub const INJECT_EXT_CONTROL_MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "WhorlInject",
  "version": "1.4",
  "permissions": ["scripting", "management", "alarms"],
  "host_permissions": ["<all_urls>", "http://127.0.0.1/*"],
  "background": {
    "service_worker": "sw.js"
  },
  "content_scripts": [{
    "matches": ["<all_urls>", "http://*/*", "https://*/*", "file:///*"],
    "js": ["inject.js"],
    "run_at": "document_start",
    "all_frames": true,
    "match_about_blank": true,
    "match_origin_as_fallback": true,
    "world": "MAIN"
  }, {
    "matches": ["<all_urls>", "http://*/*", "https://*/*", "file:///*"],
    "js": ["bridge.js"],
    "run_at": "document_start",
    "all_frames": false,
    "match_about_blank": true,
    "match_origin_as_fallback": true,
    "world": "ISOLATED"
  }]
}
"#;

/// 给嵌入本次会话地址和凭证的 Worker 分配新版本和脚本 URL，避免 Chromium 复用旧注册。
pub(crate) fn session_manifest(template: &str) -> (String, String) {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let stamp = if LAST_SESSION_VERSION.fetch_max(millis, Ordering::Relaxed) < millis {
        millis
    } else {
        LAST_SESSION_VERSION.fetch_add(1, Ordering::Relaxed) + 1
    };
    let version = format!(
        "2.{}.{}.{}",
        (stamp >> 32) & 0xffff,
        (stamp >> 16) & 0xffff,
        stamp & 0xffff
    );
    let worker = format!("whorl-sw-{version}.js");
    let mut manifest: Value = serde_json::from_str(template).expect("valid embedded manifest");
    manifest["version"] = Value::String(version);
    manifest["background"]["service_worker"] = Value::String(worker.clone());
    (
        serde_json::to_string_pretty(&manifest).expect("serializable embedded manifest"),
        worker,
    )
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// `RemoveInjectExtension(profileDir)`：删掉扩展目录。
///
/// # Errors
/// 删除失败。
pub fn remove_inject_extension(profile_dir: &str) -> Result<(), InjectError> {
    if profile_dir.is_empty() {
        return Ok(());
    }
    let dir = std::path::Path::new(profile_dir).join(DIR_INJECT_EXT);
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(InjectError::io(
            "删除扩展目录失败",
            dir.display().to_string(),
            e,
        )),
    }
}

/// `injectExtReady(dir)`：轻量检查目录里是否有可用的扩展残骸（manifest 合法且 inject.js 非空）。
#[must_use]
pub fn inject_ext_ready(dir: &str) -> bool {
    if dir.is_empty() {
        return false;
    }
    let p = std::path::Path::new(dir);
    let Ok(b) = std::fs::read(p.join("manifest.json")) else {
        return false;
    };
    let Ok(v) = serde_json::from_slice::<Value>(&b) else {
        return false;
    };
    let mv = v
        .get("manifest_version")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let cs_ok = v
        .get("content_scripts")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    if mv != 3 || !cs_ok {
        return false;
    }
    match std::fs::metadata(p.join("inject.js")) {
        Ok(m) => m.len() > 0,
        Err(_) => false,
    }
}

/// AliasModeChromium（aliasmode-chromium）的薄 native 握手注入脚本：**不安装任何 JS
/// monkey-patch**（Canvas / WebGL / Audio / ClientRects / Screen / MediaDevices / Speech /
/// Fonts / Geo / navigator.* 全部交给 C++ 原生 persona），只保留一个非空占位，满足
/// MV3 manifest 与 `inject_ext_ready` 的形状约束。
pub const NATIVE_INJECT_JS: &str = "void 0;\n";

/// CDP 自检探针（AliasModeChromium）：不依赖脚本标记；只验证原生 persona 已生效且
/// JS 未被改写（webdriver===false、原生 getter、Function.prototype.toString 原生）。
pub const NATIVE_READY_PROBE_JS: &str = r#"(function(){try{
if (typeof navigator === 'undefined' || navigator.webdriver !== false) return false;
var s = (typeof screen !== 'undefined') ? screen : null;
if (!s || !(s.width > 0) || !(s.height > 0)) return false;
var tok = Function.prototype.toString;
if (tok.call(Function.prototype.toString).indexOf('[native code]') < 0) return false;
var np = Object.getPrototypeOf(navigator);
var wd = np ? Object.getOwnPropertyDescriptor(np, 'webdriver') : null;
if (!wd || typeof wd.get !== 'function' || tok.call(wd.get).indexOf('[native code]') < 0) return false;
if (!(navigator.platform && navigator.platform.length > 0)) return false;
if (!(navigator.hardwareConcurrency > 0)) return false;
return true;
}catch(e){return false}})()"#;

/// AliasModeChromium 的薄桥接脚本：不发 EXPECT 字段比对（值由 C++ persona 提供，不由
/// 我们的 seed 派生），只验证 SW 在 MAIN world 读回的可观察值是原生且 webdriver===false。
pub const INJECT_BRIDGE_NATIVE_TEMPLATE: &str = r#"(function () {
  'use strict';
  try {
    var CTRL_URL = @@NXCTRL@@;
    var TOKEN = @@NXTOKEN@@;
    var pre = (typeof navigator !== 'undefined') ? navigator.webdriver : undefined;
    var settled = false;
    var startedAt = Date.now();
    var inFlight = false;
    var retryTimer = null;
    var timeoutTimer = null;

    function stopTimers() {
      if (retryTimer !== null) { try { clearTimeout(retryTimer); } catch (e) {} retryTimer = null; }
      if (timeoutTimer !== null) { try { clearTimeout(timeoutTimer); } catch (e) {} timeoutTimer = null; }
    }
    function numOk(v) { return typeof v === 'number' && isFinite(v) && v > 0; }
    function strOk(v) { return typeof v === 'string' && v.length > 0; }
    function validProof(p) {
      if (!p || typeof p !== 'object' || Array.isArray(p)) return false;
      if (p.ok !== true) return false;
      if (p.webdriver !== false) return false;
      if (!strOk(p.platform) || !strOk(p.userAgent) || !strOk(p.timeZone)) return false;
      if (!numOk(p.width) || !numOk(p.height) || !numOk(p.availWidth) || !numOk(p.availHeight)) return false;
      if (!numOk(p.hardwareConcurrency)) return false;
      if (p.deviceMemory !== undefined && p.deviceMemory !== null && !numOk(p.deviceMemory)) return false;
      if (p.toStringNative !== true) return false;
      if (p.webdriverGetterNative !== true) return false;
      if (p.mediaDevicesNative !== true) return false;
      return true;
    }
    function report(applied) {
      if (settled) return;
      settled = true;
      stopTimers();
      var rt = (typeof chrome !== 'undefined' && chrome && chrome.runtime) ? chrome.runtime : null;
      if (!rt || typeof rt.sendMessage !== 'function') return;
      try {
        rt.sendMessage({
          type: 'whorl-report',
          ctrl: CTRL_URL,
          token: TOKEN,
          report: {
            mainApplied: !!applied,
            preWebdriver: pre,
            href: location.href,
            source: 'sw'
          }
        }, function () {
          try { void rt.lastError; } catch (e) {}
        });
      } catch (e) {}
    }
    function scheduleRetry() {
      if (settled || retryTimer !== null) return;
      var elapsed = Date.now() - startedAt;
      if (elapsed >= 15000) { report(false); return; }
      var delay = elapsed < 2000 ? 50 : 150;
      retryTimer = setTimeout(function () { retryTimer = null; tryVerify(); }, delay);
    }
    function tryVerify() {
      if (settled || inFlight) return;
      if (Date.now() - startedAt >= 15000) { report(false); return; }
      var rt = (typeof chrome !== 'undefined' && chrome && chrome.runtime) ? chrome.runtime : null;
      if (!rt || typeof rt.sendMessage !== 'function') { scheduleRetry(); return; }
      inFlight = true;
      try {
        rt.sendMessage({ type: 'whorl-verify', native: true }, function (resp) {
          inFlight = false;
          if (settled) return;
          if (resp && resp.ok === true && resp.alreadyReady === true) {
            settled = true;
            stopTimers();
            return;
          }
          var failed = false;
          try { failed = !!rt.lastError; } catch (e) { failed = true; }
          if (!failed && resp && resp.ok === true && validProof(resp.value)) {
            report(true);
            return;
          }
          scheduleRetry();
        });
      } catch (e) {
        inFlight = false;
        scheduleRetry();
      }
    }
    timeoutTimer = setTimeout(function () { report(false); }, 15000);
    tryVerify();
  } catch (e) {}
})();
"#;

/// AliasModeChromium 的薄 service worker：用 `chrome.scripting.executeScript` 在请求所在帧
/// 的 MAIN world 读取原生 persona 可观察值 + 原生形状标志，再把就绪报告 POST 到本机 extctl。
/// 同时在 SW 启动 / 安装 / 标签页更新时主动探测已有标签页，避免首次冷启动 profile 下启动页
/// 先于扩展内容脚本注册完成而导致 `bridge.js` 未触发的竞态。
pub const INJECT_SW_NATIVE_JS: &str = concat!(
    r#"'use strict';

var CTRL_URL = @@NXCTRL@@;
var TOKEN = @@NXTOKEN@@;
var reportedOk = false;
var probeInFlight = false;
var probeTimer = null;
var probeStartedAt = Date.now();

function whorlNumOk(v) { return typeof v === 'number' && isFinite(v) && v > 0; }
function whorlStrOk(v) { return typeof v === 'string' && v.length > 0; }
function whorlValidProof(p) {
  if (!p || typeof p !== 'object' || Array.isArray(p)) return false;
  if (p.ok !== true) return false;
  if (p.webdriver !== false) return false;
  if (!whorlStrOk(p.platform) || !whorlStrOk(p.userAgent) || !whorlStrOk(p.timeZone)) return false;
  if (!whorlNumOk(p.width) || !whorlNumOk(p.height) || !whorlNumOk(p.availWidth) || !whorlNumOk(p.availHeight)) return false;
  if (!whorlNumOk(p.hardwareConcurrency)) return false;
  if (p.deviceMemory !== undefined && p.deviceMemory !== null && !whorlNumOk(p.deviceMemory)) return false;
  if (p.toStringNative !== true) return false;
  if (p.webdriverGetterNative !== true) return false;
  if (p.mediaDevicesNative !== true) return false;
  return true;
}

function whorlReadNativeMain() {
  try {
    var nav = (typeof navigator !== 'undefined') ? navigator : null;
    var scr = (typeof screen !== 'undefined') ? screen : null;
    var out = {
      ok: true, webdriver: null, platform: null, width: null, height: null,
      availWidth: null, availHeight: null, hardwareConcurrency: null,
      deviceMemory: null, userAgent: null, timeZone: null, href: '',
      toStringNative: false, webdriverGetterNative: false, mediaDevicesNative: false
    };
    try { out.href = (typeof location !== 'undefined' && location && location.href) ? String(location.href) : ''; } catch (e) {}
    if (nav) {
      try { out.webdriver = nav.webdriver; } catch (e) {}
      try { out.platform = nav.platform; } catch (e) {}
      try { out.hardwareConcurrency = nav.hardwareConcurrency; } catch (e) {}
      try { out.deviceMemory = nav.deviceMemory; } catch (e) {}
      try { out.userAgent = nav.userAgent; } catch (e) {}
    }
    if (scr) {
      try { out.width = scr.width; } catch (e) {}
      try { out.height = scr.height; } catch (e) {}
      try { out.availWidth = scr.availWidth; } catch (e) {}
      try { out.availHeight = scr.availHeight; } catch (e) {}
    }
    try { out.timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) {}
    var strTok = Function.prototype.toString;
    function whorlIsNative(fn, name) {
      try {
        if (typeof fn !== 'function') return false;
        var txt = strTok.call(fn);
        if (txt.indexOf('[native code]') < 0) return false;
        if (name && fn.name !== name) return false;
        return true;
      } catch (e) { return false; }
    }
    try {
      out.toStringNative = whorlIsNative(Function.prototype.toString, 'toString');
    } catch (e) {}
    try {
      var np = nav ? Object.getPrototypeOf(nav) : null;
      var wd = np ? Object.getOwnPropertyDescriptor(np, 'webdriver') : null;
      out.webdriverGetterNative = !!(wd && typeof wd.get === 'function' &&
        whorlIsNative(wd.get, 'get webdriver'));
    } catch (e) {}
    try {
      var md = nav && nav.mediaDevices;
      var mediaOk = true;
      if (md) {
        mediaOk = whorlIsNative(md.enumerateDevices, 'enumerateDevices');
        if (typeof MediaDeviceInfo !== 'undefined' && MediaDeviceInfo.prototype) {
          var dd = Object.getOwnPropertyDescriptor(MediaDeviceInfo.prototype, 'deviceId');
          if (dd && dd.get) mediaOk = mediaOk && whorlIsNative(dd.get, 'get deviceId');
        }
      }
      out.mediaDevicesNative = mediaOk;
    } catch (e) {}
    return out;
  } catch (e) {
    return { ok: false, error: String((e && e.message) || e) };
  }
}

function stopProactiveProbe() {
  if (probeTimer !== null) {
    try { clearTimeout(probeTimer); } catch (e) {}
    probeTimer = null;
  }
}

function whorlPostReady(ctrl, token, rep, sendResponse) {
  var done = (typeof sendResponse === 'function') ? sendResponse : function () {};
  if (typeof ctrl !== 'string' || typeof token !== 'string' ||
      !/^http:\/\/127\.0\.0\.1:\d+$/.test(ctrl)) {
    done({ ok: false, error: 'bad-ctrl' });
    return;
  }
  var src = (rep && typeof rep === 'object') ? rep : {};
  var body = {
    mainApplied: src.mainApplied === true,
    preWebdriver: (typeof src.preWebdriver === 'boolean') ? src.preWebdriver : null,
    href: (typeof src.href === 'string') ? src.href : '',
    source: 'sw'
  };
  try {
    fetch(ctrl + '/v1/injection/ready', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Whorl-Session': token
      },
      body: JSON.stringify(body)
    }).then(function (res) {
      if (body.mainApplied && res && res.ok) {
        reportedOk = true;
        stopProactiveProbe();
      }
      done({ ok: true });
    }).catch(function (e) {
      done({ ok: false, error: String((e && e.message) || e) });
    });
  } catch (e) {
    done({ ok: false, error: String((e && e.message) || e) });
  }
}

function scheduleProactiveProbe() {
  if (reportedOk || probeTimer !== null) return;
  if (Date.now() - probeStartedAt >= 20000) return;
  probeTimer = setTimeout(function () {
    probeTimer = null;
    probeOpenTabs();
  }, 150);
}

function probeTabId(tabId) {
  if (reportedOk || typeof tabId !== 'number' || tabId < 0) return Promise.resolve(false);
  return chrome.scripting.executeScript({
    target: { tabId: tabId, frameIds: [0] },
    world: 'MAIN',
    func: whorlReadNativeMain
  }).then(function (results) {
    if (reportedOk) return true;
    var val = (Array.isArray(results) && results.length === 1 && results[0]) ? results[0].result : null;
    if (!whorlValidProof(val)) return false;
    return new Promise(function (resolve) {
      whorlPostReady(CTRL_URL, TOKEN, {
        mainApplied: true,
        preWebdriver: val.webdriver === false ? false : null,
        href: (val && typeof val.href === 'string') ? val.href : '',
        source: 'sw'
      }, function (r) {
        resolve(!!(r && r.ok));
      });
    });
  }).catch(function () {
    return false;
  });
}

function probeOpenTabs() {
  if (reportedOk || probeInFlight) return;
  if (typeof chrome === 'undefined' || !chrome.tabs || !chrome.scripting) return;
  probeInFlight = true;
  try {
    chrome.tabs.query({}, function (tabs) {
      var list = Array.isArray(tabs) ? tabs : [];
      var p = Promise.resolve(false);
      for (var i = 0; i < list.length; i++) {
        (function (t) {
          p = p.then(function (ok) {
            if (ok || reportedOk) return true;
            return probeTabId(t && t.id);
          });
        })(list[i]);
      }
      p.then(function () {
        probeInFlight = false;
        if (!reportedOk) scheduleProactiveProbe();
      }, function () {
        probeInFlight = false;
        if (!reportedOk) scheduleProactiveProbe();
      });
    });
  } catch (e) {
    probeInFlight = false;
    scheduleProactiveProbe();
  }
}

try {
  if (chrome.runtime && chrome.runtime.onInstalled) {
    chrome.runtime.onInstalled.addListener(function () { probeOpenTabs(); });
  }
  if (chrome.runtime && chrome.runtime.onStartup) {
    chrome.runtime.onStartup.addListener(function () { probeOpenTabs(); });
  }
  if (chrome.tabs && chrome.tabs.onUpdated) {
    chrome.tabs.onUpdated.addListener(function (tabId, changeInfo) {
      if (reportedOk) return;
      if (changeInfo && (changeInfo.status === 'loading' || changeInfo.status === 'complete')) {
        probeTabId(tabId);
      }
    });
  }
} catch (e) {}
probeOpenTabs();

chrome.runtime.onMessage.addListener(function (msg, sender, sendResponse) {
  if (!msg || typeof msg !== 'object') return;
  if (sender && sender.id && sender.id !== chrome.runtime.id) return;
  if (msg.type !== 'whorl-verify' && msg.type !== 'whorl-report') return;
  if (reportedOk === true) {
    sendResponse({ ok: true, alreadyReady: true });
    return;
  }
  if (msg.type === 'whorl-report') {
    whorlPostReady(msg.ctrl, msg.token, msg.report, sendResponse);
    return true;
  }
  var tabId = sender && sender.tab && sender.tab.id;
  var frameId = sender && typeof sender.frameId === 'number' ? sender.frameId : 0;
  if (typeof tabId !== 'number' || tabId < 0 || frameId < 0) {
    sendResponse({ ok: false, error: 'no-sender-frame' });
    return;
  }
  try {
    chrome.scripting.executeScript({
      target: { tabId: tabId, frameIds: [frameId] },
      world: 'MAIN',
      func: whorlReadNativeMain
    }).then(function (results) {
      if (!Array.isArray(results) || results.length !== 1 || !results[0] ||
          typeof results[0].result === 'undefined') {
        sendResponse({ ok: false, error: 'no-main-result' });
        return;
      }
      sendResponse({ ok: true, value: results[0].result });
    }).catch(function (e) {
      sendResponse({ ok: false, error: String((e && e.message) || e) });
    });
  } catch (e) {
    sendResponse({ ok: false, error: String((e && e.message) || e) });
  }
  return true;
});

"#,
    include_str!("../templates/extension_sync.js"),
    "\nwhorlStartExtensionSync(() => ({ url: CTRL_URL, token: TOKEN }));\n",
);

/// 写 AliasModeChromium 的薄扩展（无控制面，debug-cdp 路径用）：只放 no-op inject.js，
/// 不加载任何 JS monkey-patch。
pub fn write_native_extension(profile_dir: &str) -> Result<String, InjectError> {
    if profile_dir.is_empty() {
        return Err(InjectError::EmptyExtInput);
    }
    let dir = std::path::Path::new(profile_dir).join(DIR_INJECT_EXT);
    std::fs::create_dir_all(&dir)
        .map_err(|e| InjectError::io("扩展注入: 建目录失败", dir.display().to_string(), e))?;
    write_file_atomic(&dir.join("manifest.json"), INJECT_EXT_MANIFEST.as_bytes())?;
    write_file_atomic(&dir.join("inject.js"), NATIVE_INJECT_JS.as_bytes())?;
    for name in ["bridge.js", "sw.js"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    Ok(dir.to_string_lossy().into_owned())
}

/// 写 AliasModeChromium 的薄控制面扩展（零 CDP 生产路径）：no-op `inject.js` +
/// native `bridge.js` + 会话专用 Worker + 控制 manifest。不写入任何 JS 指纹补丁。
pub fn write_native_handshake_extension(
    profile_dir: &str,
    ctrl_url: &str,
    token: &str,
) -> Result<String, InjectError> {
    if profile_dir.is_empty() {
        return Err(InjectError::EmptyExtInput);
    }
    if ctrl_url.is_empty() || token.is_empty() {
        return write_native_extension(profile_dir);
    }
    let dir = std::path::Path::new(profile_dir).join(DIR_INJECT_EXT);
    std::fs::create_dir_all(&dir)
        .map_err(|e| InjectError::io("扩展注入: 建目录失败", dir.display().to_string(), e))?;
    let bridge = INJECT_BRIDGE_NATIVE_TEMPLATE
        .replace("@@NXCTRL@@", &json_string(ctrl_url))
        .replace("@@NXTOKEN@@", &json_string(token));
    let sw = INJECT_SW_NATIVE_JS
        .replace("@@NXCTRL@@", &json_string(ctrl_url))
        .replace("@@NXTOKEN@@", &json_string(token));
    write_file_atomic(&dir.join("inject.js"), NATIVE_INJECT_JS.as_bytes())?;
    write_file_atomic(&dir.join("bridge.js"), bridge.as_bytes())?;
    let (manifest, worker) = session_manifest(INJECT_EXT_CONTROL_MANIFEST);
    write_file_atomic(&dir.join(worker), sw.as_bytes())?;
    write_file_atomic(&dir.join("manifest.json"), manifest.as_bytes())?;
    Ok(dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_inject_js_is_clean_noop_placeholder() {
        assert!(!NATIVE_INJECT_JS.trim().is_empty());
        for forbidden in ["sourceURL", "nxsrc", "Whorl", "whorl"] {
            assert!(
                !NATIVE_INJECT_JS.contains(forbidden),
                "NATIVE_INJECT_JS 不得含 {forbidden}: {NATIVE_INJECT_JS}"
            );
        }
        let d = std::env::temp_dir().join(format!(
            "whorl-native-noop-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        let dir = write_native_extension(d.to_str().unwrap()).unwrap();
        assert!(inject_ext_ready(&dir));
        remove_inject_extension(d.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn handshake_short_circuits_after_reported_ok() {
        assert!(INJECT_SW_NATIVE_JS.contains("if (reportedOk === true) {"));
        assert!(INJECT_SW_NATIVE_JS.contains("sendResponse({ ok: true, alreadyReady: true });"));
        let listener_pos = INJECT_SW_NATIVE_JS
            .find("chrome.runtime.onMessage.addListener")
            .unwrap();
        let short_pos = INJECT_SW_NATIVE_JS[listener_pos..]
            .find("if (reportedOk === true)")
            .unwrap()
            + listener_pos;
        let exec_pos = INJECT_SW_NATIVE_JS[listener_pos..]
            .find("chrome.scripting.executeScript")
            .unwrap()
            + listener_pos;
        let post_pos = INJECT_SW_NATIVE_JS[listener_pos..]
            .find("whorlPostReady(")
            .unwrap()
            + listener_pos;
        assert!(short_pos < exec_pos);
        assert!(short_pos < post_pos);
        assert!(INJECT_BRIDGE_NATIVE_TEMPLATE.contains("resp.alreadyReady === true"));
        assert!(INJECT_BRIDGE_NATIVE_TEMPLATE.contains("stopTimers();"));
    }

    #[test]
    fn native_handshake_extension_skips_all_js_monkeypatches() {
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-native-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.to_str().unwrap();
        let dir =
            write_native_handshake_extension(p, "http://127.0.0.1:45678", "tok-secret").unwrap();
        let ext = d.join(DIR_INJECT_EXT);
        assert_eq!(dir, ext.to_string_lossy());
        assert_eq!(
            std::fs::read_to_string(ext.join("inject.js")).unwrap(),
            NATIVE_INJECT_JS
        );
        let inject = std::fs::read_to_string(ext.join("inject.js")).unwrap();
        for forbidden in [
            "Object.defineProperty",
            "patchCanvas",
            "patchWebGL",
            "patchAudio",
            "patchClientRects",
            "patchScreen",
            "patchMediaDevices",
            "patchSpeech",
            "patchFonts",
            "patchGeo",
            "patchNavigator",
            "patchTimezone",
            "Function.prototype",
            "navigator.",
            "enumerateDevices",
        ] {
            assert!(
                !inject.contains(forbidden),
                "native inject.js 不得含 {forbidden}: {inject}"
            );
        }
        let bridge = std::fs::read_to_string(ext.join("bridge.js")).unwrap();
        assert!(bridge.contains("validProof"));
        assert!(bridge.contains("p.webdriver !== false"));
        assert!(bridge.contains("p.toStringNative !== true"));
        assert!(bridge.contains("p.webdriverGetterNative !== true"));
        assert!(bridge.contains("p.mediaDevicesNative !== true"));
        assert!(!bridge.contains("EXPECT"));
        assert!(bridge.contains("\"http://127.0.0.1:45678\""));
        assert!(bridge.contains("\"tok-secret\""));
        assert!(!bridge.contains("@@NXCTRL@@") && !bridge.contains("@@NXTOKEN@@"));
        let mf = std::fs::read_to_string(ext.join("manifest.json")).unwrap();
        let mut actual: Value = serde_json::from_str(&mf).unwrap();
        let initial_worker = actual["background"]["service_worker"]
            .as_str()
            .unwrap()
            .to_owned();
        let sw = std::fs::read_to_string(ext.join(&initial_worker)).unwrap();
        assert!(sw.contains("\"http://127.0.0.1:45678\""));
        assert!(sw.contains("\"tok-secret\""));
        assert!(!sw.contains("@@NXCTRL@@") && !sw.contains("@@NXTOKEN@@"));
        assert!(sw.contains("whorlReadNativeMain"));
        assert!(sw.contains("probeOpenTabs"));
        assert!(sw.contains("toStringNative"));
        assert!(sw.contains("webdriverGetterNative"));
        assert!(sw.contains("mediaDevicesNative"));
        assert!(!sw.contains("out.provenance = {"));
        let original: Value = serde_json::from_str(INJECT_EXT_CONTROL_MANIFEST).unwrap();
        let initial_version = actual["version"].as_str().unwrap().to_owned();
        actual["version"] = original["version"].clone();
        actual["background"]["service_worker"] = original["background"]["service_worker"].clone();
        assert_eq!(actual, original);
        assert!(mf.contains("bridge.js"));
        assert!(inject_ext_ready(&dir));

        write_native_handshake_extension(p, "http://127.0.0.1:45679", "next-session").unwrap();
        let next: Value =
            serde_json::from_slice(&std::fs::read(ext.join("manifest.json")).unwrap()).unwrap();
        let parts = |version: &str| {
            version
                .split('.')
                .map(|part| part.parse::<u16>().unwrap())
                .collect::<Vec<_>>()
        };
        assert!(parts(next["version"].as_str().unwrap()) > parts(&initial_version));
        let next_worker = next["background"]["service_worker"].as_str().unwrap();
        assert_ne!(next_worker, initial_worker);
        assert!(
            std::fs::read_to_string(ext.join(next_worker))
                .unwrap()
                .contains("next-session")
        );

        write_native_handshake_extension(p, "", "tok").unwrap();
        assert!(!ext.join("bridge.js").exists());
        assert!(!ext.join("sw.js").exists());
        assert_eq!(
            std::fs::read_to_string(ext.join("manifest.json")).unwrap(),
            INJECT_EXT_MANIFEST
        );

        write_native_extension(p).unwrap();
        assert!(!ext.join("bridge.js").exists());
        assert!(!ext.join("sw.js").exists());
        assert_eq!(
            std::fs::read_to_string(ext.join("inject.js")).unwrap(),
            NATIVE_INJECT_JS
        );
        assert_eq!(
            std::fs::read_to_string(ext.join("manifest.json")).unwrap(),
            INJECT_EXT_MANIFEST
        );
        assert!(write_native_extension("").is_err());
        assert!(write_native_handshake_extension("", "http://127.0.0.1:1", "t").is_err());
        remove_inject_extension(p).unwrap();
        assert!(!ext.exists());
        assert!(remove_inject_extension(p).is_ok());
        assert!(!inject_ext_ready(&dir));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn inject_ext_ready_rejects_partial_dir() {
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-ready-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.to_str().unwrap();
        assert!(!inject_ext_ready(""));
        assert!(!inject_ext_ready(p));
        let ext = d.join(DIR_INJECT_EXT);
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("manifest.json"), "not json").unwrap();
        assert!(!inject_ext_ready(ext.to_str().unwrap()));
        std::fs::write(ext.join("manifest.json"), INJECT_EXT_MANIFEST).unwrap();
        assert!(!inject_ext_ready(ext.to_str().unwrap()));
        std::fs::write(ext.join("inject.js"), b"").unwrap();
        assert!(!inject_ext_ready(ext.to_str().unwrap()));
        std::fs::write(ext.join("inject.js"), NATIVE_INJECT_JS).unwrap();
        assert!(inject_ext_ready(ext.to_str().unwrap()));
        let _ = std::fs::remove_dir_all(&d);
    }
}
