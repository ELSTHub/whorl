//! MV3 注入扩展的清单与 `whorl-inject-ext/` 目录写入（Go `launcher/extinject.go` 的纯文件部分）。
//!
//! 扩展是主注入机制：`run_at=document_start + world=MAIN + all_frames + match_about_blank +
//! match_origin_as_fallback`。旧模式 `inject.js` 就是 [`crate::script_for`] 的原样输出；
//! 生产控制模式先经 [`script_without_marker`] 去掉页面可见标记，再由 MV3 service worker
//! 通过 `chrome.scripting.executeScript` 在本帧 MAIN world 验证补丁后的可观察值并上报就绪。
//! 写入用「唯一临时名 + rename」，读者（内核）永远看到完整文件；目录级 flock 属于
//! `whorl-proc`，本 crate 不引平台锁（原子 rename 已挡住最坏情况，见已知差异）。

use std::sync::atomic::{AtomicU64, Ordering};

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
/// 与 background service worker `sw.js`。`bridge.js` 通过扩展私有 runtime 消息请
/// SW 在 MAIN world 读取补丁后的可观察值，并把就绪报告交给 SW `fetch` 本机控制通道
/// 上报（SW 的 host permission 不受页面 CORS/混合内容限制）。
/// `scripting` 权限与 `<all_urls>` 主机权限仅用于 `chrome.scripting.executeScript`。
pub const INJECT_EXT_CONTROL_MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "WhorlInject",
  "version": "1.0",
  "permissions": ["scripting"],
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

/// ISOLATED world 桥接脚本：先读取内核原生 `navigator.webdriver`（隔离世界的原值），
/// 再经扩展私有的 `chrome.runtime.sendMessage` 请 MV3 service worker 在请求所在帧的
/// MAIN world 用 `chrome.scripting.executeScript` 读取补丁后的可观察值。页面脚本既看
/// 不到这条消息，也无法伪造执行结果。
///
/// bridge 只接受 SW 返回的原始值，并在本地校验 `ok === true`、`webdriver === false`、
/// 非空 `platform`、正数屏幕尺寸/核数/内存（若 Rust 从同一份脚本解析出 EXPECT，
/// 还要求这些字段与目标配置逐字段一致），并校验 `provenance`（8 个原生 getter 的
/// 名字/toString 文本/自有属性/原型/接收者拒绝、接入函数完整性）与我们的注入形态
/// 一致后才 `report(true)`。`provenance` 是页面可见值的来源形状证据，不是密钥证明：
/// 页面脚本若能抢先定义同名 getter，普通函数/箭头函数/Proxy/数据属性都会在
/// toString/name/own-props/prototype/接收者拒绝上露馅；能复制整个原生形状的脚本
/// 仍属残余风险（见模块顶部）。
/// `report` 通过扩展私有消息交给 service worker 发 POST，页面脚本看不到 token，
/// 页面 CORS/混合内容策略也不能阻断上报。SW 冷启动或暂不可用时每 50ms 重试；
/// 最迟 2000ms 只报 `mainApplied:false`。
pub const INJECT_BRIDGE_TEMPLATE: &str = r#"(function () {
  'use strict';
  try {
    var NS = @@NXNS@@;
    var CTRL_URL = @@NXCTRL@@;
    var TOKEN = @@NXTOKEN@@;
    var EXPECT = @@NXEXPECT@@;
    var pre = (typeof navigator !== 'undefined') ? navigator.webdriver : undefined;
    var settled = false;
    var startedAt = Date.now();
    var inFlight = false;
    var retryTimer = null;
    var timeoutTimer = null;

    function stopTimers() {
      if (retryTimer !== null) {
        try { clearTimeout(retryTimer); } catch (e) {}
        retryTimer = null;
      }
      if (timeoutTimer !== null) {
        try { clearTimeout(timeoutTimer); } catch (e) {}
        timeoutTimer = null;
      }
    }

    function validProof(p) {
      if (!p || typeof p !== 'object' || Array.isArray(p)) return false;
      if (p.ok !== true) return false;
      if (p.webdriver !== false) return false;
      if (typeof p.platform !== 'string' || p.platform.length === 0) return false;
      if (typeof p.width !== 'number' || !isFinite(p.width) || p.width <= 0) return false;
      if (typeof p.height !== 'number' || !isFinite(p.height) || p.height <= 0) return false;
      if (typeof p.availWidth !== 'number' || !isFinite(p.availWidth) || p.availWidth <= 0) return false;
      if (typeof p.availHeight !== 'number' || !isFinite(p.availHeight) || p.availHeight <= 0) return false;
      if (typeof p.hardwareConcurrency !== 'number' || !isFinite(p.hardwareConcurrency) || p.hardwareConcurrency <= 0) return false;
      if (typeof p.deviceMemory !== 'number' || !isFinite(p.deviceMemory) || p.deviceMemory <= 0) return false;
      if (typeof p.userAgent !== 'string' || p.userAgent.length === 0) return false;
      if (!validProvenance(p.provenance)) return false;
      if (EXPECT) {
        if (p.platform !== EXPECT.platform || p.width !== EXPECT.width ||
            p.height !== EXPECT.height) return false;
        if (p.availWidth !== EXPECT.availWidth || p.availHeight !== EXPECT.availHeight) return false;
        if (p.hardwareConcurrency !== EXPECT.hardwareConcurrency ||
            p.deviceMemory !== EXPECT.deviceMemory) return false;
        if (p.userAgent !== EXPECT.userAgent) return false;
      }
      return true;
    }

    // 原生函数（本部署内核 Chromium 150 实测形状）：自有属性恰好按序 ['length','name']，
    // 无自有 prototype，原型是 Function.prototype，name/arity/toString 文本固定。
    // 这些取的是 ISOLATED world 自己的 intrinsics，页面 MAIN world 改不到。
    var WHORL_NATIVE_FNS = [
      ['toString', 'toString', 0],
      ['getOwnPropertyDescriptor', 'getOwnPropertyDescriptor', 2],
      ['getPrototypeOf', 'getPrototypeOf', 1],
      ['getOwnPropertyNames', 'getOwnPropertyNames', 1],
      ['hasOwnProperty', 'hasOwnProperty', 1],
      ['lookupGetter', '__lookupGetter__', 1],
      ['reflectApply', 'apply', 3]
    ];
    // 顺序必须与 sw.js whorlReadMain 返回的 provenance.props 一致。
    var WHORL_PROPS = [
      ['Navigator.webdriver', 'webdriver'],
      ['Navigator.platform', 'platform'],
      ['Navigator.hardwareConcurrency', 'hardwareConcurrency'],
      ['Navigator.deviceMemory', 'deviceMemory'],
      ['Screen.width', 'width'],
      ['Screen.height', 'height'],
      ['Screen.availWidth', 'availWidth'],
      ['Screen.availHeight', 'availHeight']
    ];

    function whorlNativeNamesOk(own) {
      return Array.isArray(own) && own.length === 2 && own[0] === 'length' && own[1] === 'name';
    }

    function whorlFnShapeOk(s, name, length) {
      if (!s || typeof s !== 'object' || Array.isArray(s)) return false;
      if (s.name !== name || s.length !== length) return false;
      if (s.text !== 'function ' + name + '() { [native code] }') return false;
      if (!whorlNativeNamesOk(s.ownNames)) return false;
      if (s.hasPrototype !== false) return false;
      if (s.protoIsFunctionProto !== true) return false;
      return true;
    }

    function whorlPropShapeOk(r, key, prop) {
      if (!r || typeof r !== 'object' || Array.isArray(r)) return false;
      if (r.key !== key) return false;
      if (r.desc !== true || r.ownValue !== false) return false;
      if (r.hasGet !== true || r.hasSet !== false) return false;
      if (r.enumerable !== true || r.configurable !== true) return false;
      if (r.length !== 0) return false;
      if (!whorlFnShapeOk(r.getter, 'get ' + prop, 0)) return false;
      if (r.callMatches !== true || r.applyMatches !== true) return false;
      if (r.lookupGetter !== true) return false;
      if (r.rejectsWrongReceiver !== true) return false;
      if (r.noOwnOnInstance !== true) return false;
      return true;
    }

    function validProvenance(pv) {
      if (!pv || typeof pv !== 'object' || Array.isArray(pv)) return false;
      if (pv.navProtoIsCtor !== true || pv.scrProtoIsCtor !== true) return false;
      var b = pv.builtins;
      if (!b || typeof b !== 'object' || Array.isArray(b)) return false;
      if (Object.keys(b).length !== WHORL_NATIVE_FNS.length) return false;
      for (var i = 0; i < WHORL_NATIVE_FNS.length; i++) {
        var bf = WHORL_NATIVE_FNS[i];
        if (!Object.prototype.hasOwnProperty.call(b, bf[0])) return false;
        if (!whorlFnShapeOk(b[bf[0]], bf[1], bf[2])) return false;
      }
      var props = pv.props;
      if (!Array.isArray(props) || props.length !== WHORL_PROPS.length) return false;
      for (var j = 0; j < WHORL_PROPS.length; j++) {
        if (!whorlPropShapeOk(props[j], WHORL_PROPS[j][0], WHORL_PROPS[j][1])) return false;
      }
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
      if (Date.now() - startedAt >= 2000) {
        report(false);
        return;
      }
      retryTimer = setTimeout(function () {
        retryTimer = null;
        tryVerify();
      }, 50);
    }

    function tryVerify() {
      if (settled || inFlight) return;
      if (Date.now() - startedAt >= 2000) {
        report(false);
        return;
      }
      var rt = (typeof chrome !== 'undefined' && chrome && chrome.runtime) ? chrome.runtime : null;
      if (!rt || typeof rt.sendMessage !== 'function') {
        scheduleRetry();
        return;
      }
      inFlight = true;
      try {
        rt.sendMessage({ type: 'whorl-verify', ns: NS }, function (resp) {
          inFlight = false;
          if (settled) return;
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

    timeoutTimer = setTimeout(function () { report(false); }, 2000);
    tryVerify();
  } catch (e) {}
})();
"#;

/// MV3 background service worker：处理本扩展 ISOLATED 桥接脚本发来的
/// `whorl-verify` 消息，以及 `whorl-report` 就绪报告。前者用 `sender.tab.id` /
/// `sender.frameId` 定位请求所在帧，通过 `chrome.scripting.executeScript` 在该帧
/// MAIN world 读取补丁后的可观察值与其 getter 来源形状（`provenance`），把原始
/// JSON 结果返回给 bridge 校验；后者由 SW 直接 `fetch` 到本机控制通道。
/// 页面 DOM 事件、`window.postMessage` 与页面 CORS/混合内容策略都无法介入或阻断
/// 这两步。`provenance` 不是密码学证明：它检查原生 getter 的 name/toString 文本/
/// 自有属性/原型/接收者拒绝与接入 intrinsic 形状，普通页面覆盖会在这些形状上
/// 露馅；能完整复制原生形状（或直接复用被注入的同一 getter 对象）的页面脚本仍是
/// 残余风险（与可观察值验证本身同属残余面）。
pub const INJECT_SW_JS: &str = r#"'use strict';

function whorlPostReady(ctrl, token, rep, sendResponse) {
  if (typeof ctrl !== 'string' || typeof token !== 'string' ||
      !/^http:\/\/127\.0\.0\.1:\d+$/.test(ctrl)) {
    sendResponse({ ok: false, error: 'bad-ctrl' });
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
    }).then(function () {
      sendResponse({ ok: true });
    }).catch(function (e) {
      sendResponse({ ok: false, error: String((e && e.message) || e) });
    });
  } catch (e) {
    sendResponse({ ok: false, error: String((e && e.message) || e) });
  }
}

chrome.runtime.onMessage.addListener(function (msg, sender, sendResponse) {
  if (!msg || typeof msg !== 'object') return;
  if (sender && sender.id && sender.id !== chrome.runtime.id) return;
  if (msg.type === 'whorl-report') {
    whorlPostReady(msg.ctrl, msg.token, msg.report, sendResponse);
    return true;
  }
  if (msg.type !== 'whorl-verify') return;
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
      func: function whorlReadMain() {
        try {
          var nav = (typeof navigator !== 'undefined') ? navigator : null;
          var scr = (typeof screen !== 'undefined') ? screen : null;
          var out = {
            ok: true,
            webdriver: null,
            platform: null,
            width: null,
            height: null,
            availWidth: null,
            availHeight: null,
            hardwareConcurrency: null,
            deviceMemory: null,
            userAgent: null,
            timeZone: null,
            provenance: null
          };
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
          try {
            out.timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
          } catch (e) {}
          // Getter/prototype provenance. All of this is plain JSON-serializable data;
          // bridge.js validates it against the native shapes produced by our inject.js
          // (mkGetter/markNative accessor shorthand: no own prototype, name
          // 'get <prop>', toString 'function get <prop>() { [native code] }').
          try {
            var strTok = Function.prototype.toString;
            function whorlFnShape(fn) {
              if (typeof fn !== 'function') return null;
              var s = { name: '', text: '', ownNames: null, hasPrototype: true,
                        protoIsFunctionProto: false, length: -1 };
              try { s.name = fn.name; } catch (e) {}
              try { s.text = strTok.call(fn); } catch (e) { s.text = ''; }
              try { s.ownNames = Object.getOwnPropertyNames(fn).sort(); } catch (e) { s.ownNames = null; }
              try { s.hasPrototype = Object.prototype.hasOwnProperty.call(fn, 'prototype'); } catch (e) {}
              try { s.protoIsFunctionProto = Object.getPrototypeOf(fn) === Function.prototype; } catch (e) {}
              try { s.length = fn.length; } catch (e) {}
              return s;
            }
            function whorlPropShape(inst, proto, label, prop) {
              var r = {
                key: label + '.' + prop,
                desc: false, ownValue: true, hasGet: false, hasSet: true,
                enumerable: false, configurable: false,
                getter: null, length: -1,
                callMatches: false, applyMatches: false, lookupGetter: false,
                rejectsWrongReceiver: false, noOwnOnInstance: false
              };
              if (!inst || !proto) return r;
              var d = null;
              try { d = Object.getOwnPropertyDescriptor(proto, prop); } catch (e) {}
              if (!d) return r;
              r.desc = true;
              r.ownValue = ('value' in d);
              r.hasGet = (typeof d.get === 'function');
              r.hasSet = (d.set !== undefined);
              r.enumerable = (d.enumerable === true);
              r.configurable = (d.configurable === true);
              if (r.hasGet) {
                var g = d.get;
                r.getter = whorlFnShape(g);
                try { r.length = g.length; } catch (e) {}
                try { r.callMatches = (g.call(inst) === inst[prop]); } catch (e) { r.callMatches = false; }
                try { r.applyMatches = (Reflect.apply(g, inst, []) === inst[prop]); } catch (e) { r.applyMatches = false; }
                try { Reflect.apply(g, {}, []); r.rejectsWrongReceiver = false; }
                catch (e) { r.rejectsWrongReceiver = true; }
              }
              try { r.noOwnOnInstance = !Object.prototype.hasOwnProperty.call(inst, prop); } catch (e) {}
              try {
                r.lookupGetter = (typeof inst.__lookupGetter__ === 'function' &&
                                  inst.__lookupGetter__(prop) === d.get);
              } catch (e) {}
              return r;
            }
            var navProto = null, scrProto = null;
            try { navProto = nav ? Object.getPrototypeOf(nav) : null; } catch (e) {}
            try { scrProto = scr ? Object.getPrototypeOf(scr) : null; } catch (e) {}
            out.provenance = {
              navProtoIsCtor: (navProto !== null && typeof Navigator !== 'undefined' && navProto === Navigator.prototype),
              scrProtoIsCtor: (scrProto !== null && typeof Screen !== 'undefined' && scrProto === Screen.prototype),
              builtins: {
                toString: whorlFnShape(Function.prototype.toString),
                getOwnPropertyDescriptor: whorlFnShape(Object.getOwnPropertyDescriptor),
                getPrototypeOf: whorlFnShape(Object.getPrototypeOf),
                getOwnPropertyNames: whorlFnShape(Object.getOwnPropertyNames),
                hasOwnProperty: whorlFnShape(Object.prototype.hasOwnProperty),
                lookupGetter: whorlFnShape(Object.prototype.__lookupGetter__),
                reflectApply: whorlFnShape(Reflect.apply)
              },
              props: [
                whorlPropShape(nav, navProto, 'Navigator', 'webdriver'),
                whorlPropShape(nav, navProto, 'Navigator', 'platform'),
                whorlPropShape(nav, navProto, 'Navigator', 'hardwareConcurrency'),
                whorlPropShape(nav, navProto, 'Navigator', 'deviceMemory'),
                whorlPropShape(scr, scrProto, 'Screen', 'width'),
                whorlPropShape(scr, scrProto, 'Screen', 'height'),
                whorlPropShape(scr, scrProto, 'Screen', 'availWidth'),
                whorlPropShape(scr, scrProto, 'Screen', 'availHeight')
              ]
            };
          } catch (e) { out.provenance = null; }
          return out;
        } catch (e) {
          return { ok: false, error: String((e && e.message) || e) };
        }
      }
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
"#;

/// 控制模式专用：去掉渲染脚本里对 `G[NS]` / `win[NS]` 的依赖，不留下页面可见标记。
///
/// 旧模式（[`crate::script_for`]、[`write_inject_extension`]、CDP 路径）不调用本函数，
/// 输出保持逐字节不变。控制模式是 MV3 `document_start` 的 MAIN-world content script，
/// 每个 document 只执行一次；因此这里移除 `Object.defineProperty(G, NS, ...)` 以及基于
/// 该全局标记的幂等闸门，`var NS` 仍保留给控制模式的幂等闸门使用（事件监听不写任何全局属性）。
///
/// # 幂等性
/// DOM 宿主里用每次执行的脚本私有 `CustomEvent`（`NS + 'g'`，随机会话名派生，无固定
/// 前缀）做跨 eval 的同步闸门：第一次执行在 `document` 上注册监听器，监听器闭包是唯一的存活状态；
/// 第二次执行派发同名事件，监听器在同一次 `dispatchEvent` 调用栈内把本次事件的
/// `detail.applied` 置 true，第二次执行立刻 return，不会叠第二层补丁。监听器挂在
/// `document` 的事件监听器列表上（DOM 事件系统本身可见，属于事件握手状态，不是
/// `window` / `Object.prototype` / 内置原型上的自有属性）；脚本源码本身只含事件名，
/// 不含 `G[NS]` / `win[NS]` 读取，也不在 `window` 或其它页面对象上写自有属性、Symbol
/// 或数据属性。非 DOM 宿主（Worker）没有 `document`/`CustomEvent`，闸门退化为不启用，
/// 依赖宿主只加载一次；若同一 Worker realm 被重复 eval，补丁会叠层。
///
/// `drillFrame` 另外用 IIFE 闭包内的 `WeakSet` 记住本父文档已经处理过的帧，并用
/// `screen.width/height` 探针识别已被 MAIN-world 扩展脚本打过的正常子帧，避免常见的
/// 重复下钻；探针是行为判定而非标记，若未注入的 sandbox 子帧本来就报目标屏幕尺寸，
/// 会被当作已注入而跳过（不引入新指纹，但该帧的 canvas/audio 等扰动可能未覆盖）。
#[must_use]
pub fn script_without_marker(script: &str) -> String {
    let mut s = script.to_string();

    // 1) 顶部幂等闸门：旧模式的 G[NS].applied → 控制模式换成 document 事件闭包闸门。
    const GUARD_BLOCK: &str =
        "  try {\n    if (G[NS] && G[NS].applied) { return; }\n  } catch (e) {}";
    if let Some(pos) = s.find(GUARD_BLOCK) {
        s.replace_range(
            pos..pos + GUARD_BLOCK.len(),
            r#"  // control mode: per-document idempotency via a private synchronous DOM event.
  // The listener below lives only in this script instance's closure; no property is
  // written on window or any other page-visible object.
  try {
    if (HAS_DOM && typeof CustomEvent === 'function') {
      var gateName = NS + 'g';
      var gateEv = new CustomEvent(gateName, { detail: { applied: false } });
      document.dispatchEvent(gateEv);
      if (gateEv.detail && gateEv.detail.applied) { return; }
      document.addEventListener(gateName, function (ev) {
        try { if (ev.detail && typeof ev.detail === 'object') ev.detail.applied = true; } catch (e) {}
      });
    }
  } catch (e) {}"#,
        );
    } else {
        s = s.replace("    if (G[NS] && G[NS].applied) { return; }\n", "");
    }

    // 2) boot() 末尾的页面可见标记对象：整块移除，改由 SW 探针表达已生效。
    const MARKER_OPEN: &str =
        "    try {\n      Object.defineProperty(G, NS, {\n        value: Object.freeze({";
    const MARKER_CLOSE: &str = "\n      });\n    } catch (e) {}\n";
    if let Some(start) = s.find(MARKER_OPEN) {
        let after_open = start + MARKER_OPEN.len();
        if let Some(rel) = s[after_open..].find(MARKER_CLOSE) {
            let end = after_open + rel + MARKER_CLOSE.len();
            s.replace_range(
                start..end,
                "    // control mode: no own marker property on G (closure-scoped state only).\n",
            );
        }
    }

    // 3) 模板里解释 worker 宿主的注释还写着旧写法 window[NS]；控制输出不再保留该串。
    s = s.replace("window[NS]", "window[marker]");

    // 4) drillFrame：去掉 marker 幂等判断与 okMark 验证，换成闭包 WeakSet + 可观察探针。
    const DRILL_FN: &str = "  function drillFrame(win) {";
    if s.contains(DRILL_FN)
        && !s.contains("var DRILLED = new WeakSet();")
        && let Some(pos) = s.find(DRILL_FN)
    {
        s.insert_str(
            pos,
            "  // control mode: remember frames drilled by this document; no page-visible state.\n  var DRILLED = new WeakSet();\n\n",
        );
    }
    const DRILL_HEAD: &str = "  function drillFrame(win) {\n    if (!win) return false;\n    try {\n      // 已注入过就跳过（幂等：同一帧可能被试多轮）\n      if (win[NS] && win[NS].applied) return true;\n    } catch (e) {\n      return false; // 跨源 / opaque，访问即抛\n    }\n";
    const DRILL_HEAD_CONTROL: &str = "  function drillFrame(win) {\n    if (!win) return false;\n    try {\n      // control mode: no window marker. A closure-scoped WeakSet suppresses\n      // repeated drilling from this document; screen dimensions recognize frames\n      // already patched by the MAIN-world content script.\n      if (DRILLED.has(win)) return true;\n      if (win.screen && win.screen.width === CFG.screenWidth &&\n          win.screen.height === CFG.screenHeight) {\n        DRILLED.add(win);\n        return true;\n      }\n    } catch (e) {\n      return false; // 跨源 / opaque，访问即抛\n    }\n";
    if let Some(pos) = s.find(DRILL_HEAD) {
        s.replace_range(pos..pos + DRILL_HEAD.len(), DRILL_HEAD_CONTROL);
    } else {
        s = s.replace(
            "if (win[NS] && win[NS].applied) return true;",
            "if (DRILLED.has(win)) return true;",
        );
    }
    s = s.replace(
        "      var okMark = !!(win[NS] && win[NS].applied);\n",
        "      // control mode: verify through observable probes, not a marker property.\n",
    );
    s = s.replace(
        "      return okMark && okScreen && okCanvas;",
        "      if (okScreen && okCanvas) {\n        try { DRILLED.add(win); } catch (e) {}\n        return true;\n      }\n      return false;",
    );
    s
}

/// 检查生成的 JS 花括号/圆括号/方括号是否成对（忽略字符串、正则字面量、注释与模板
/// 字符串中的符号）。只做语法层平衡校验，不执行 JS。
#[cfg(test)]
#[must_use]
fn js_delimiters_balanced(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<u8> = Vec::new();
    let mut prev_significant: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && i + 1 < b.len() {
            if b[i + 1] == b'/' {
                i += 2;
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b[i + 1] == b'*' {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
        }
        if c == b'\'' || c == b'"' || c == b'`' {
            let quote = c;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            prev_significant = Some(quote);
            continue;
        }
        if c == b'/'
            && prev_significant.is_some_and(|p| {
                matches!(
                    p,
                    b'(' | b','
                        | b'='
                        | b':'
                        | b'['
                        | b'!'
                        | b'&'
                        | b'|'
                        | b'?'
                        | b';'
                        | b'{'
                        | b'\n'
                )
            })
        {
            // 粗判正则字面量：直到未转义的 '/'，再跳过 flags。
            i += 1;
            let mut in_class = false;
            while i < b.len() {
                match b[i] {
                    b'\\' => i += 2,
                    b'[' => {
                        in_class = true;
                        i += 1;
                    }
                    b']' => {
                        in_class = false;
                        i += 1;
                    }
                    b'/' if !in_class => {
                        i += 1;
                        break;
                    }
                    b'\n' => break,
                    _ => i += 1,
                }
            }
            while i < b.len() && (b[i].is_ascii_alphabetic()) {
                i += 1;
            }
            prev_significant = Some(b'/');
            continue;
        }
        match c {
            b'(' | b'[' | b'{' => stack.push(c),
            b')' | b']' | b'}' => {
                let want = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if stack.pop() != Some(want) {
                    return false;
                }
            }
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            prev_significant = Some(c);
        } else if c == b'\n' {
            prev_significant = Some(b'\n');
        }
        i += 1;
    }
    stack.is_empty()
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// `WriteInjectExtensionWithControl(profileDir, script, ctrlURL, token)`：
/// 控制面模式写无标记的 `inject.js`、`bridge.js`、`sw.js`、`manifest.json`；
/// 旧模式逐字节等于 `WriteInjectExtension`。返回扩展目录。
///
/// # Errors
/// `profile_dir` 或 `script` 为空；建目录 / 写文件失败。
pub fn write_inject_extension_with_control(
    profile_dir: &str,
    script: &str,
    ctrl_url: &str,
    token: &str,
) -> Result<String, InjectError> {
    if profile_dir.is_empty() || script.is_empty() {
        return Err(InjectError::EmptyExtInput);
    }
    let dir = std::path::Path::new(profile_dir).join(DIR_INJECT_EXT);
    std::fs::create_dir_all(&dir)
        .map_err(|e| InjectError::io("扩展注入: 建目录失败", dir.display().to_string(), e))?;
    let control = !ctrl_url.is_empty() && !token.is_empty();
    if !control {
        write_file_atomic(&dir.join("manifest.json"), INJECT_EXT_MANIFEST.as_bytes())?;
        write_file_atomic(&dir.join("inject.js"), script.as_bytes())?;
        for name in ["bridge.js", "sw.js"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        return Ok(dir.to_string_lossy().into_owned());
    }
    // 旧模式（上面 early-return 分支）逐字节写原脚本；控制模式才做无标记改写。
    let control_script = script_without_marker(script);
    let ns = crate::marker_key_of(script);
    // 期望的可观察补丁结果：来自同一份脚本内的 CFG（无法解析时为 null，bridge 只做
    // 类型/非空校验）。bridge 要求 proof 与这里逐字段一致，防止未打补丁时返回真实值
    // 或只打了一半补丁仍被当成成功。
    let expect = match crate::config_of(script) {
        Some(cfg) => serde_json::json!({
            "platform": cfg.platform,
            "width": cfg.screen_width,
            "height": cfg.screen_height,
            "availWidth": cfg.avail_width,
            "availHeight": cfg.avail_height,
            "hardwareConcurrency": cfg.hardware_concurrency,
            "deviceMemory": cfg.device_memory,
            "userAgent": cfg.user_agent
        })
        .to_string(),
        None => "null".to_string(),
    };
    let bridge = INJECT_BRIDGE_TEMPLATE
        .replace("@@NXNS@@", &json_string(&ns))
        .replace("@@NXCTRL@@", &json_string(ctrl_url))
        .replace("@@NXTOKEN@@", &json_string(token))
        .replace("@@NXEXPECT@@", &expect);
    write_file_atomic(&dir.join("inject.js"), control_script.as_bytes())?;
    write_file_atomic(&dir.join("bridge.js"), bridge.as_bytes())?;
    write_file_atomic(&dir.join("sw.js"), INJECT_SW_JS.as_bytes())?;
    write_file_atomic(
        &dir.join("manifest.json"),
        INJECT_EXT_CONTROL_MANIFEST.as_bytes(),
    )?;
    Ok(dir.to_string_lossy().into_owned())
}

/// `WriteInjectExtension(profileDir, script)`：在 profile 下生成临时扩展，返回目录路径。
///
/// # Errors
/// `profile_dir` 或 `script` 为空；建目录 / 写文件失败。
pub fn write_inject_extension(profile_dir: &str, script: &str) -> Result<String, InjectError> {
    write_inject_extension_with_control(profile_dir, script, "", "")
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
pub const NATIVE_INJECT_JS: &str = r#"/* Whorl native handshake: the C++ persona supplies all fingerprint values.
   This file intentionally installs no JS patches. */
//# sourceURL=nxsrc-native
"#;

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
      if (Date.now() - startedAt >= 2000) { report(false); return; }
      retryTimer = setTimeout(function () { retryTimer = null; tryVerify(); }, 50);
    }
    function tryVerify() {
      if (settled || inFlight) return;
      if (Date.now() - startedAt >= 2000) { report(false); return; }
      var rt = (typeof chrome !== 'undefined' && chrome && chrome.runtime) ? chrome.runtime : null;
      if (!rt || typeof rt.sendMessage !== 'function') { scheduleRetry(); return; }
      inFlight = true;
      try {
        rt.sendMessage({ type: 'whorl-verify', native: true }, function (resp) {
          inFlight = false;
          if (settled) return;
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
    timeoutTimer = setTimeout(function () { report(false); }, 2000);
    tryVerify();
  } catch (e) {}
})();
"#;

/// AliasModeChromium 的薄 service worker：用 `chrome.scripting.executeScript` 在请求所在帧
/// 的 MAIN world 读取原生 persona 可观察值 + 原生形状标志，再把就绪报告 POST 到本机 extctl。
pub const INJECT_SW_NATIVE_JS: &str = r#"'use strict';

function whorlPostReady(ctrl, token, rep, sendResponse) {
  if (typeof ctrl !== 'string' || typeof token !== 'string' ||
      !/^http:\/\/127\.0\.0\.1:\d+$/.test(ctrl)) {
    sendResponse({ ok: false, error: 'bad-ctrl' });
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
    }).then(function () {
      sendResponse({ ok: true });
    }).catch(function (e) {
      sendResponse({ ok: false, error: String((e && e.message) || e) });
    });
  } catch (e) {
    sendResponse({ ok: false, error: String((e && e.message) || e) });
  }
}

chrome.runtime.onMessage.addListener(function (msg, sender, sendResponse) {
  if (!msg || typeof msg !== 'object') return;
  if (sender && sender.id && sender.id !== chrome.runtime.id) return;
  if (msg.type === 'whorl-report') {
    whorlPostReady(msg.ctrl, msg.token, msg.report, sendResponse);
    return true;
  }
  if (msg.type !== 'whorl-verify') return;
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
      func: function whorlReadNativeMain() {
        try {
          var nav = (typeof navigator !== 'undefined') ? navigator : null;
          var scr = (typeof screen !== 'undefined') ? screen : null;
          var out = {
            ok: true, webdriver: null, platform: null, width: null, height: null,
            availWidth: null, availHeight: null, hardwareConcurrency: null,
            deviceMemory: null, userAgent: null, timeZone: null,
            toStringNative: false, webdriverGetterNative: false, mediaDevicesNative: false
          };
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
"#;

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
/// native `bridge.js` + native `sw.js` + 控制 manifest。不写入任何 JS 指纹补丁。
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
    write_file_atomic(&dir.join("inject.js"), NATIVE_INJECT_JS.as_bytes())?;
    write_file_atomic(&dir.join("bridge.js"), bridge.as_bytes())?;
    write_file_atomic(&dir.join("sw.js"), INJECT_SW_NATIVE_JS.as_bytes())?;
    write_file_atomic(
        &dir.join("manifest.json"),
        INJECT_EXT_CONTROL_MANIFEST.as_bytes(),
    )?;
    Ok(dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod control_tests {
    use super::*;

    #[test]
    fn control_mode_writes_sw_channel_and_bridge_posts_directly() {
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-ctl-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.to_str().unwrap();
        let script = r#"(function(){var CFG={"markerKey":"_nx0123456789ab",platform:'Win32'};var NS = CFG.markerKey || '__fpv1__';boot();})();"#;
        let dir =
            write_inject_extension_with_control(p, script, "http://127.0.0.1:45678", "tok-secret")
                .unwrap();
        assert_eq!(dir, d.join(DIR_INJECT_EXT).to_string_lossy());
        let ext = d.join(DIR_INJECT_EXT);
        let mut names: Vec<String> = std::fs::read_dir(&ext)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["bridge.js", "inject.js", "manifest.json", "sw.js"]
        );
        let mf = std::fs::read_to_string(ext.join("manifest.json")).unwrap();
        assert!(mf.contains("bridge.js"));
        assert!(mf.contains("sw.js"));
        assert!(mf.contains("service_worker"));
        let mgr: serde_json::Value = serde_json::from_str(&mf).unwrap();
        assert_eq!(mgr["manifest_version"], 3);
        let perms: Vec<&str> = mgr["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(perms, vec!["scripting"]);
        let hosts: Vec<&str> = mgr["host_permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(hosts, vec!["<all_urls>", "http://127.0.0.1/*"]);
        assert_eq!(mgr["background"]["service_worker"], "sw.js");
        let scripts = mgr["content_scripts"].as_array().unwrap();
        assert_eq!(scripts.len(), 2);
        assert_eq!(scripts[0]["world"], "MAIN");
        assert_eq!(scripts[1]["world"], "ISOLATED");
        assert_eq!(scripts[1]["js"][0], "bridge.js");
        let inject = std::fs::read_to_string(ext.join("inject.js")).unwrap();
        assert!(!inject.contains("EV_REQ"));
        assert!(!inject.contains("EV_ACK"));
        assert!(!inject.contains("NS + 'r'"));
        assert!(!inject.contains("NS + 'a'"));
        assert!(!inject.contains("challenge"));
        assert!(!inject.contains("proof"));
        assert!(!inject.contains("dispatchEvent"));
        assert!(!inject.contains("whorl:"));
        assert!(!inject.contains("tok-secret"));
        let bridge = std::fs::read_to_string(ext.join("bridge.js")).unwrap();
        assert!(bridge.contains("\"_nx0123456789ab\""));
        assert!(bridge.contains("\"http://127.0.0.1:45678\""));
        assert!(bridge.contains("\"tok-secret\""));
        assert!(bridge.contains("chrome.runtime"));
        assert!(bridge.contains("whorl-verify"));
        assert!(bridge.contains("whorl-report"));
        assert!(!bridge.contains("fetch(CTRL_URL"));
        assert!(!bridge.contains("X-Whorl-Session"));
        assert!(!bridge.contains("EV_REQ"));
        assert!(!bridge.contains("EV_ACK"));
        assert!(!bridge.contains("CustomEvent"));
        assert!(!bridge.contains("dispatchEvent"));
        assert!(!bridge.contains("addEventListener"));
        assert!(!bridge.contains("serviceWorker"));
        let sw = std::fs::read_to_string(ext.join("sw.js")).unwrap();
        assert!(sw.contains("chrome.runtime.onMessage.addListener"));
        assert!(sw.contains("chrome.scripting.executeScript"));
        assert!(sw.contains("world: 'MAIN'"));
        assert!(!sw.contains("tabIds: [tabId]"));
        assert!(sw.contains("frameIds: [frameId]"));
        assert!(sw.contains("whorl-verify"));
        assert!(sw.contains("whorl-report"));
        assert!(sw.contains("fetch(ctrl + '/v1/injection/ready'"));
        assert!(sw.contains("'X-Whorl-Session': token"));
        assert!(sw.contains("/^http:\\/\\/127\\.0\\.0\\.1:\\d+$/"));
        assert!(!sw.contains("tok-secret"));
        assert!(!sw.contains("127.0.0.1:45678"));
        assert!(!sw.contains("EV_REQ"));
        // 旧模式写回：清理 bridge.js/sw.js，manifest 回到原样
        let dir2 = write_inject_extension(p, script).unwrap();
        assert_eq!(dir2, dir);
        assert!(!ext.join("bridge.js").exists());
        assert!(!ext.join("sw.js").exists());
        assert_eq!(
            std::fs::read_to_string(ext.join("manifest.json")).unwrap(),
            INJECT_EXT_MANIFEST
        );
        assert_eq!(
            std::fs::read_to_string(ext.join("inject.js")).unwrap(),
            script
        );
    }

    #[test]
    fn bridge_script_is_syntactically_closed() {
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-ctl-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.to_str().unwrap();
        write_inject_extension_with_control(p, "var NS='x';", "http://127.0.0.1:1", "t").unwrap();
        let bridge = std::fs::read_to_string(d.join(DIR_INJECT_EXT).join("bridge.js")).unwrap();
        let sw = std::fs::read_to_string(d.join(DIR_INJECT_EXT).join("sw.js")).unwrap();
        assert!(bridge.matches("(function () {").count() >= 1);
        assert!(bridge.matches("})();").count() >= 1);
        assert!(bridge.contains("setTimeout(function () { report(false); }, 2000);"));
        assert!(js_delimiters_balanced(&bridge));
        assert!(js_delimiters_balanced(&sw));
    }

    fn rendered_fixture_script() -> String {
        let meta_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/inject/seed-100001-windows.meta.json");
        let v: Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
        let window: crate::Window =
            serde_json::from_value(v["window"].clone()).expect("window fixture");
        let fp: crate::Fingerprint =
            serde_json::from_value(v["fingerprint"].clone()).expect("fingerprint fixture");
        let cfg = crate::config_for_geo(
            &window,
            &fp,
            v["exitIP"].as_str().unwrap_or_default(),
            crate::GeoPoint {
                lat: v["geo"]["Lat"].as_f64().unwrap_or(0.0),
                lon: v["geo"]["Lon"].as_f64().unwrap_or(0.0),
                ok: v["geo"]["OK"].as_bool().unwrap_or(false),
            },
            v["now"].as_i64().unwrap_or_default(),
        );
        let (js, _) =
            crate::render_with_marker(&cfg, "_nx0123456789ab", "nxsrc-0123456789ab", 0x5bd1_e995);
        js
    }

    #[test]
    fn control_script_removes_marker_and_global_marker_reads() {
        let legacy = rendered_fixture_script();
        assert!(legacy.contains("Object.defineProperty(G, NS, {"));
        assert!(legacy.contains("if (G[NS] && G[NS].applied) { return; }"));
        assert!(legacy.contains("win[NS] && win[NS].applied"));

        let control = script_without_marker(&legacy);
        assert!(!control.contains("Object.defineProperty(G, NS"));
        assert!(!control.contains("G[NS]"));
        assert!(!control.contains("win[NS]"));
        assert!(!control.contains("applied: true"));
        assert!(control.contains("var NS = CFG.markerKey || '__fpv1__';"));
        assert!(control.contains("var gateName = NS + 'g';"));
        assert!(!control.contains("whorl:"));
        assert!(control.contains("var DRILLED = new WeakSet();"));
        assert!(control.contains("if (DRILLED.has(win)) return true;"));
        assert!(control.contains("if (okScreen && okCanvas) {"));
        assert!(control.contains("//# sourceURL=nxsrc-0123456789ab"));
        // 控制脚本只增删标记相关语句，内核补丁主体仍在。
        assert!(control.contains("function patchCanvas()"));
        assert!(control.contains("function patchScreen()"));
        // 只改控制路径：旧渲染与再次调用本函数都不改变 golden 输出。
        assert_eq!(script_without_marker(&legacy), control);
    }

    #[test]
    fn control_writer_is_marker_free_and_legacy_writer_stays_verbatim() {
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-ctl-real-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.to_str().unwrap();
        let legacy = rendered_fixture_script();
        let dir =
            write_inject_extension_with_control(p, &legacy, "http://127.0.0.1:45678", "tok-secret")
                .unwrap();
        let ext = std::path::PathBuf::from(dir);
        let inject = std::fs::read_to_string(ext.join("inject.js")).unwrap();
        assert!(!inject.contains("Object.defineProperty(G, NS"));
        assert!(!inject.contains("G[NS]"));
        assert!(!inject.contains("win[NS]"));
        assert!(!inject.contains("EV_REQ"));
        assert!(!inject.contains("EV_ACK"));
        assert!(!inject.contains("HANDSHAKE_JS"));
        assert!(!inject.contains("NS + 'r'"));
        assert!(!inject.contains("NS + 'a'"));
        assert!(!inject.contains("HANDSHAKE"));
        assert!(inject.contains("var gateName = NS + 'g';"));
        assert!(inject.contains("document.addEventListener(gateName"));
        assert!(!inject.contains("whorl:"));
        assert!(js_delimiters_balanced(&inject));
        assert!(inject.ends_with("//# sourceURL=nxsrc-0123456789ab\n"));
        assert_eq!(crate::marker_key_of(&inject), "_nx0123456789ab");
        let bridge = std::fs::read_to_string(ext.join("bridge.js")).unwrap();
        assert!(bridge.contains("\"_nx0123456789ab\""));
        assert!(
            bridge.contains("rt.sendMessage({ type: 'whorl-verify', ns: NS }, function (resp)")
        );
        assert!(!bridge.contains("EV_REQ"));
        assert!(!bridge.contains("EV_ACK"));
        assert!(!bridge.contains("CustomEvent"));
        assert!(!bridge.contains("document.addEventListener"));
        assert!(!bridge.contains("whorl:"));
        // 防伪：只接受 SW 返回的原始值与 ok 标记，不监听任何 DOM 事件。
        assert!(
            bridge.contains("if (!failed && resp && resp.ok === true && validProof(resp.value))")
        );
        assert!(bridge.contains("if (p.ok !== true) return false;"));
        assert!(bridge.contains("if (p.webdriver !== false) return false;"));
        assert!(bridge.contains("typeof p.platform !== 'string' || p.platform.length === 0"));
        assert!(
            bridge.contains("typeof p.width !== 'number' || !isFinite(p.width) || p.width <= 0")
        );
        assert!(
            bridge.contains("if (p.platform !== EXPECT.platform || p.width !== EXPECT.width ||")
        );
        // EXPECT 必须是 JSON 对象字面量（不是二次编码的字符串），字段来自同一脚本的 CFG。
        let expect_line = bridge
            .lines()
            .find(|l| l.trim_start().starts_with("var EXPECT = "))
            .expect("bridge has EXPECT");
        let expect_json: Value = serde_json::from_str(
            expect_line
                .trim()
                .trim_start_matches("var EXPECT = ")
                .trim_end_matches(';'),
        )
        .expect("EXPECT is JSON");
        assert_eq!(expect_json["platform"], "Win32");
        assert_eq!(expect_json["width"], 1280);
        assert_eq!(expect_json["height"], 720);
        assert!(expect_json["availWidth"].as_i64().unwrap() > 0);
        assert!(expect_json["availHeight"].as_i64().unwrap() > 0);
        assert_eq!(expect_json["hardwareConcurrency"], 16);
        assert_eq!(expect_json["deviceMemory"], 8);
        assert!(
            expect_json["userAgent"]
                .as_str()
                .unwrap()
                .starts_with("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        );
        let sw = std::fs::read_to_string(ext.join("sw.js")).unwrap();
        // Getter/prototype provenance checks live in both templates.
        assert!(sw.contains("out.provenance = {"));
        assert!(sw.contains("navProtoIsCtor"));
        assert!(sw.contains("scrProtoIsCtor"));
        assert!(sw.contains("getOwnPropertyDescriptor(proto, prop)"));
        assert!(sw.contains("Object.getOwnPropertyNames(fn).sort()"));
        assert!(sw.contains("hasOwnProperty.call(fn, 'prototype')"));
        assert!(sw.contains("Object.getPrototypeOf(fn) === Function.prototype"));
        assert!(sw.contains("Function.prototype.toString"));
        assert!(sw.contains("Reflect.apply(g, inst, [])"));
        assert!(sw.contains("Reflect.apply(g, {}, [])"));
        assert!(sw.contains("inst.__lookupGetter__(prop)"));
        assert!(sw.contains("g.call(inst) === inst[prop]"));
        assert!(bridge.contains("function validProvenance(pv)"));
        assert!(bridge.contains("if (!validProvenance(p.provenance)) return false;"));
        assert!(bridge.contains(
            "if (pv.navProtoIsCtor !== true || pv.scrProtoIsCtor !== true) return false;"
        ));
        assert!(bridge.contains("if (r.rejectsWrongReceiver !== true) return false;"));
        assert!(bridge.contains("if (r.noOwnOnInstance !== true) return false;"));
        assert!(
            bridge.contains(
                "if (s.text !== 'function ' + name + '() { [native code] }') return false;"
            )
        );
        assert!(bridge.contains("if (p.availWidth !== EXPECT.availWidth || p.availHeight !== EXPECT.availHeight) return false;"));
        assert!(bridge.contains("if (p.hardwareConcurrency !== EXPECT.hardwareConcurrency ||"));
        assert!(bridge.contains("if (p.userAgent !== EXPECT.userAgent) return false;"));
        // Old DOM ack protocol must stay gone.
        assert!(!bridge.contains("CustomEvent"));
        assert!(!sw.contains("CustomEvent"));
        assert!(!bridge.contains("postMessage"));
        assert!(!sw.contains("postMessage"));
        // 未收到 SW 的有效证明时，超时只能报 false。
        assert!(!bridge.contains("report(true); }\n    }\n  }"));
        assert!(bridge.contains("setTimeout(function () { report(false); }, 2000);"));
        assert!(!bridge.contains("CustomEvent"));
        // SW 在请求帧 MAIN world 读取补丁后的可观察值。
        let sw = std::fs::read_to_string(ext.join("sw.js")).unwrap();
        assert!(sw.contains("chrome.runtime.onMessage.addListener"));
        assert!(sw.contains("chrome.scripting.executeScript"));
        assert!(sw.contains("target: { tabId: tabId, frameIds: [frameId] }"));
        assert!(sw.contains("world: 'MAIN'"));
        assert!(sw.contains("out.webdriver = nav.webdriver"));
        assert!(sw.contains("out.platform = nav.platform"));
        assert!(sw.contains("out.width = scr.width"));
        assert!(sw.contains("out.height = scr.height"));
        assert!(sw.contains("results.length !== 1"));
        assert!(bridge.contains("rt.sendMessage({\n          type: 'whorl-report'"));
        assert!(js_delimiters_balanced(&sw));
        // MAIN 脚本不再含任何页内握手：不含 challenge/proof、请求/应答事件名。
        assert!(!inject.contains("challenge"));
        assert!(!inject.contains("proof"));
        assert!(!inject.contains("NS + 'r'"));
        assert!(!inject.contains("NS + 'a'"));
        assert!(!inject.contains("document.addEventListener(EV_REQ"));
        assert!(!inject.contains("document.addEventListener(EV_ACK"));
        let pos_src = inject.find("//# sourceURL=nxsrc-0123456789ab").unwrap();
        assert!(inject.ends_with("//# sourceURL=nxsrc-0123456789ab\n"));
        assert!(pos_src > 0);

        write_inject_extension(p, &legacy).unwrap();
        assert_eq!(
            std::fs::read_to_string(ext.join("inject.js")).unwrap(),
            legacy
        );
        assert!(!ext.join("bridge.js").exists());
        assert!(!ext.join("sw.js").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn control_transform_leaves_non_template_scripts_untouched() {
        let plain =
            "var NS='x';\nfunction drillFrame(win) { if (win[NS]) return true; return false; }\n";
        let out = script_without_marker(plain);
        assert!(out.starts_with("var NS='x';"));
        assert!(out.contains("win[NS]"));
        assert!(js_delimiters_balanced(&out));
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
        // 薄 native 脚本里绝不能出现任何叠加型补丁（否则会盖掉 C++ persona / toString）。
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
        assert!(js_delimiters_balanced(&bridge));
        let sw = std::fs::read_to_string(ext.join("sw.js")).unwrap();
        assert!(sw.contains("whorlReadNativeMain"));
        assert!(sw.contains("toStringNative"));
        assert!(sw.contains("webdriverGetterNative"));
        assert!(sw.contains("mediaDevicesNative"));
        assert!(!sw.contains("out.provenance = {"));
        assert!(js_delimiters_balanced(&sw));
        let mf = std::fs::read_to_string(ext.join("manifest.json")).unwrap();
        assert!(mf.contains("bridge.js"));
        assert!(mf.contains("sw.js"));
        assert!(inject_ext_ready(&dir));

        // 无控制面：只写 no-op inject.js，不写 bridge.js/sw.js。
        let _ = write_native_extension(p).unwrap();
        assert!(!ext.join("bridge.js").exists());
        assert!(!ext.join("sw.js").exists());
        assert_eq!(
            std::fs::read_to_string(ext.join("inject.js")).unwrap(),
            NATIVE_INJECT_JS
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Locate a usable `node` executable for the Node-VM handshake regression.
    /// Honours `WHORL_NODE`, then PATH, then the per-user mise shim used on this host.
    fn node_exe() -> Option<std::path::PathBuf> {
        if let Ok(p) = std::env::var("WHORL_NODE") {
            let pb = std::path::PathBuf::from(&p);
            if !p.is_empty() && pb.is_file() {
                return Some(pb);
            }
        }
        if let Ok(paths) = std::env::var("PATH") {
            for dir in std::env::split_paths(&paths) {
                let cand = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        if cfg!(windows)
            && let Ok(up) = std::env::var("USERPROFILE")
        {
            let cand = std::path::PathBuf::from(up).join(r"AppData\Local\mise\shims\node.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
        None
    }

    /// Node VM regression for the provenance handshake: renders a real control-mode
    /// extension from the fixture script, then drives bridge.js/sw.js with simulated
    /// MAIN-world shapes (valid output, field mismatches, page overrides, timeout/retry).
    /// Skips (with a clear eprintln) only when no Node binary is available.
    #[test]
    fn provenance_handshake_vm_regression() {
        let Some(node) = node_exe() else {
            eprintln!("bridge_vm.cjs skipped: node not found (set WHORL_NODE to override)");
            return;
        };
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let script = rendered_fixture_script();
        let d = std::env::temp_dir().join(format!(
            "whorl-inject-vm-{}-{}",
            std::process::id(),
            crate::hash::rand_hex6()
        ));
        let ext = whorl_inject_vm_ext(&d, &script);
        let out = std::process::Command::new(&node)
            .arg(fixture.join("tests/fixtures/bridge_vm.cjs"))
            .arg(ext.join("bridge.js"))
            .arg(ext.join("sw.js"))
            .arg(ext.join("inject.js"))
            .output()
            .expect("spawn node bridge_vm.cjs");
        let _ = std::fs::remove_dir_all(&d);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "bridge_vm.cjs failed (status={:?})\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status
        );
        assert!(
            stdout.contains("bridge_vm.cjs: PASS"),
            "unexpected node output:\n{stdout}\n{stderr}"
        );
    }

    fn whorl_inject_vm_ext(d: &std::path::Path, script: &str) -> std::path::PathBuf {
        std::fs::create_dir_all(d).unwrap();
        let dir = write_inject_extension_with_control(
            d.to_str().unwrap(),
            script,
            "http://127.0.0.1:45678",
            "tok-secret",
        )
        .unwrap();
        std::path::PathBuf::from(dir)
    }
}
