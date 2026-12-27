// 独立检测探针：在目标页面上下文里运行，返回 {items, context, limits}。
// 这段代码是 detectprobe 自己写的，不引用、不 import 项目注入层生成的任何脚本或 CFG。
// 注意：本文件同时用于 //go:embed，必须是纯 JS（无模板占位符）。
(async function () {
  var topToString = Function.prototype.toString;
  var NATIVE = /\{\s*\[native code\]\s*\}/;

  function safe(fn) { try { return fn(); } catch (e) { return "ERR:" + e; } }
  function srcOf(fn) { try { return topToString.call(fn); } catch (e) { return "ERR:" + e; } }
  function trim(s) { s = String(s); return s.length > 140 ? s.slice(0, 137) + "..." : s; }

  // 同步空白 iframe 的 realm：用它的 Function.prototype.toString 交叉验证
  // 顶层 toString 是否在说谎（若该 realm 未被注入层改写）。
  var foreignToString = null;
  var probeFrame = null;
  try {
    probeFrame = document.createElement("iframe");
    probeFrame.style.display = "none";
    (document.body || document.documentElement).appendChild(probeFrame);
    var fw = probeFrame.contentWindow;
    if (fw && fw.Function && fw.Function.prototype && typeof fw.Function.prototype.toString === "function") {
      foreignToString = fw.Function.prototype.toString;
    }
  } catch (e) {}

  function descOf(obj, proto, prop) {
    try {
      var d = Object.getOwnPropertyDescriptor(obj, prop);
      if (d) return { d: d, where: "instance" };
      if (proto) {
        d = Object.getOwnPropertyDescriptor(proto, prop);
        if (d) return { d: d, where: "prototype" };
      }
    } catch (e) {}
    return null;
  }
  function getterFn(obj, proto, prop) {
    var r = descOf(obj, proto, prop);
    return r && r.d && typeof r.d.get === "function" ? r.d.get : null;
  }

  var nav = window.navigator || {};
  var items = [];

  // ---- 1. 原生函数 toString 痕迹 ----
  var targets = [];
  function pushTarget(name, fn) { targets.push({ name: name, fn: fn || null }); }

  pushTarget("Function.prototype.toString", topToString);
  pushTarget("Navigator.prototype.userAgent (getter)", getterFn(nav, window.Navigator && Navigator.prototype, "userAgent"));
  pushTarget("Navigator.prototype.platform (getter)", getterFn(nav, window.Navigator && Navigator.prototype, "platform"));
  pushTarget("Navigator.prototype.hardwareConcurrency (getter)", getterFn(nav, window.Navigator && Navigator.prototype, "hardwareConcurrency"));
  pushTarget("Screen.prototype.width (getter)", getterFn(window.screen, window.Screen && Screen.prototype, "width"));
  pushTarget("Screen.prototype.height (getter)", getterFn(window.screen, window.Screen && Screen.prototype, "height"));
  pushTarget("window.devicePixelRatio (getter)", getterFn(window, window.Window && Window.prototype, "devicePixelRatio"));
  pushTarget("CanvasRenderingContext2D.prototype.fillText", window.CanvasRenderingContext2D && CanvasRenderingContext2D.prototype && CanvasRenderingContext2D.prototype.fillText);
  pushTarget("WebGLRenderingContext.prototype.getParameter", window.WebGLRenderingContext && WebGLRenderingContext.prototype && WebGLRenderingContext.prototype.getParameter);
  pushTarget("AudioContext", window.AudioContext || window.webkitAudioContext);
  pushTarget("window.matchMedia", typeof window.matchMedia === "function" ? window.matchMedia : null);
  pushTarget("RTCPeerConnection", window.RTCPeerConnection);
  pushTarget("HTMLCanvasElement.prototype.toDataURL", window.HTMLCanvasElement && HTMLCanvasElement.prototype && HTMLCanvasElement.prototype.toDataURL);

  var nonNative = [];
  var crossLie = [];
  var presentCount = 0;
  for (var i = 0; i < targets.length; i++) {
    var t = targets[i];
    if (!t.fn) { nonNative.push(t.name + " (missing)"); continue; }
    presentCount++;
    var topS = srcOf(t.fn);
    var nativeTop = NATIVE.test(topS);
    if (!nativeTop) nonNative.push(t.name + " -> " + trim(topS));
    if (foreignToString) {
      var fS;
      try { fS = foreignToString.call(t.fn); } catch (e) { fS = "ERR:" + e; }
      if (typeof fS === "string" && NATIVE.test(topS) && !NATIVE.test(fS)) {
        crossLie.push(t.name + " -> foreign: " + trim(fS));
      }
    }
  }
  items.push({
    id: "native.functions",
    ok: nonNative.length === 0,
    detail: nonNative.length
      ? ("non-native: " + nonNative.join(" | "))
      : (presentCount + " functions report [native code] via toString")
  });

  // Function.prototype.toString 本身的形状与 native 痕迹
  var fpsDesc = null;
  try { fpsDesc = Object.getOwnPropertyDescriptor(Function.prototype, "toString"); } catch (e) {}
  var fpsNative = NATIVE.test(srcOf(topToString));
  var fpsShapeOk = !!fpsDesc && typeof fpsDesc.value === "function" &&
    fpsDesc.writable === true && fpsDesc.enumerable === false && fpsDesc.configurable === true;
  items.push({
    id: "toString.function.prototype",
    ok: fpsNative && fpsShapeOk,
    detail: "native=" + fpsNative + ", ownDescriptor(writable=" + (fpsDesc && fpsDesc.writable) +
      ", enumerable=" + (fpsDesc && fpsDesc.enumerable) + ", configurable=" + (fpsDesc && fpsDesc.configurable) + ")"
  });

  items.push({
    id: "toString.crossrealm",
    ok: crossLie.length === 0,
    detail: foreignToString
      ? (crossLie.length
        ? ("top toString claims native but blank-iframe realm toString shows non-native: " + crossLie.join(" | "))
        : "top-level and blank-iframe realm toString agree on all targets")
      : "blank-iframe realm toString unavailable; cross-realm check not evaluated"
  });

  // getter 对错误 receiver 的原生 Illegal invocation 行为（补丁版常忽略 this）
  var receiverIssues = [];
  var getterChecks = [];
  try {
    getterChecks.push(["navigator.userAgent", getterFn(nav, Navigator.prototype, "userAgent")]);
    getterChecks.push(["navigator.platform", getterFn(nav, Navigator.prototype, "platform")]);
    getterChecks.push(["navigator.hardwareConcurrency", getterFn(nav, Navigator.prototype, "hardwareConcurrency")]);
    getterChecks.push(["screen.width", getterFn(screen, Screen.prototype, "width")]);
    getterChecks.push(["screen.height", getterFn(screen, Screen.prototype, "height")]);
    getterChecks.push(["window.devicePixelRatio", getterFn(window, Window.prototype, "devicePixelRatio")]);
  } catch (e) { receiverIssues.push("setup error: " + e); }
  for (var g = 0; g < getterChecks.length; g++) {
    var gname = getterChecks[g][0];
    var gfn = getterChecks[g][1];
    if (!gfn) { receiverIssues.push(gname + ": getter missing"); continue; }
    var foreignAccepted = false;
    var got;
    try {
      got = gfn.call({});
      foreignAccepted = true;
    } catch (e) { foreignAccepted = false; }
    if (foreignAccepted) receiverIssues.push(gname + " accepted foreign receiver -> " + trim(got));
  }
  items.push({
    id: "native.receiver",
    ok: receiverIssues.length === 0,
    detail: receiverIssues.length
      ? ("getter did not reject foreign receiver: " + receiverIssues.join(" | "))
      : "checked getters throw on foreign receiver (native Illegal invocation behavior)"
  });

  // ---- 2. 属性描述符一致性 ----
  var anomalies = [];
  function checkAccessor(obj, proto, prop, whereName) {
    var r = descOf(obj, proto, prop);
    if (!r) { anomalies.push(whereName + "." + prop + ": missing"); return; }
    var d = r.d;
    if (typeof d.get !== "function") anomalies.push(whereName + "." + prop + ": no getter");
    if (d.enumerable !== true) anomalies.push(whereName + "." + prop + ": enumerable=" + d.enumerable);
    if (d.configurable !== true) anomalies.push(whereName + "." + prop + ": configurable=" + d.configurable);
  }
  // 期望的 enumerable：原型上的方法/访问器为 true；window 上的全局构造器
  // （RTCPeerConnection / AudioContext）在原生里为 false；window.matchMedia
  // 是 Window 接口方法，实测 Chrome 150 原生为 enumerable:true（与注入层注释相反）。
  function checkMethod(obj, proto, prop, whereName, wantEnumerable) {
    var r = descOf(obj, proto, prop);
    if (!r) { anomalies.push(whereName + "." + prop + ": missing"); return; }
    var d = r.d;
    if (typeof d.value !== "function") anomalies.push(whereName + "." + prop + ": not a function value");
    if (d.enumerable !== wantEnumerable) anomalies.push(whereName + "." + prop + ": enumerable=" + d.enumerable + " (expected " + wantEnumerable + ")");
    if (d.configurable !== true) anomalies.push(whereName + "." + prop + ": configurable=" + d.configurable);
    if (d.writable !== true) anomalies.push(whereName + "." + prop + ": writable=" + d.writable);
  }
  function guard(fn) { try { fn(); } catch (e) { anomalies.push("check error: " + e); } }

  guard(function () { checkAccessor(nav, Navigator.prototype, "userAgent", "navigator"); });
  guard(function () { checkAccessor(nav, Navigator.prototype, "platform", "navigator"); });
  guard(function () { checkAccessor(nav, Navigator.prototype, "hardwareConcurrency", "navigator"); });
  guard(function () { checkAccessor(screen, Screen.prototype, "width", "screen"); });
  guard(function () { checkAccessor(screen, Screen.prototype, "height", "screen"); });
  guard(function () { checkAccessor(window, Window.prototype, "devicePixelRatio", "window"); });
  guard(function () { checkMethod(window, Window.prototype, "matchMedia", "window", true); });
  guard(function () { checkMethod(CanvasRenderingContext2D.prototype, null, "fillText", "CanvasRenderingContext2D.prototype", true); });
  guard(function () { checkMethod(WebGLRenderingContext.prototype, null, "getParameter", "WebGLRenderingContext.prototype", true); });
  guard(function () { checkMethod(HTMLCanvasElement.prototype, null, "toDataURL", "HTMLCanvasElement.prototype", true); });
  guard(function () { checkMethod(window, null, "RTCPeerConnection", "window", false); });
  guard(function () {
    if (window.AudioContext) checkMethod(window, null, "AudioContext", "window", false);
    else if (window.webkitAudioContext) checkMethod(window, null, "webkitAudioContext", "window", false);
    else anomalies.push("window.AudioContext: missing");
  });

  items.push({
    id: "descriptors.shape",
    ok: anomalies.length === 0,
    detail: anomalies.length ? anomalies.join(" | ") : "accessor/method descriptors match WebIDL shape"
  });

  // ---- 3. 画布指纹辅助 ----
  function fnv(s) {
    var h = 2166136261 >>> 0;
    for (var k = 0; k < s.length; k++) { h ^= s.charCodeAt(k); h = Math.imul(h, 16777619) >>> 0; }
    return ("00000000" + h.toString(16)).slice(-8);
  }
  function canvasInfo() {
    try {
      var c = document.createElement("canvas");
      c.width = 200; c.height = 60;
      var x = c.getContext("2d");
      x.textBaseline = "top";
      x.font = "16px Arial";
      x.fillStyle = "#f60";
      x.fillRect(0, 0, 200, 60);
      x.fillStyle = "#069";
      x.fillText("detectprobe-\u03c0-\u03bb-\u4e2d\u6587-2026", 4, 8);
      var data = c.toDataURL();
      return { hash: fnv(data), len: data.length };
    } catch (e) { return { err: String(e) }; }
  }

  var topUA = safe(function () { return nav.userAgent; });
  var topPlatform = safe(function () { return nav.platform; });
  var topSW = safe(function () { return screen.width; });
  var topSH = safe(function () { return screen.height; });
  var topDPR = safe(function () { return window.devicePixelRatio; });
  var topCanvas = canvasInfo();

  // ---- 4. 跨上下文一致性：srcdoc iframe 再读一遍 ----
  var ctxFrame = document.createElement("iframe");
  ctxFrame.style.display = "none";
  var token = "dp-" + Math.random().toString(36).slice(2);
  var frameData = await new Promise(function (resolve) {
    var done = false;
    function finish(v) { if (done) return; done = true; clearTimeout(timer); window.removeEventListener("message", onMsg); resolve(v); }
    function onMsg(ev) {
      try {
        if (ev.source !== ctxFrame.contentWindow) return;
        var d = ev.data;
        if (!d || d.__detectprobe !== token) return;
        finish(d.data);
      } catch (e) {}
    }
    var timer = setTimeout(function () { finish({ error: "timeout waiting for srcdoc iframe" }); }, 3000);
    window.addEventListener("message", onMsg);
    var html = "<!doctype html><html><head><meta charset=\"utf-8\"></head><body><script>" +
      "(function(){" +
      "function fnv(s){var h=2166136261>>>0;for(var i=0;i<s.length;i++){h^=s.charCodeAt(i);h=Math.imul(h,16777619)>>>0;}return ('00000000'+h.toString(16)).slice(-8);}" +
      "function canvasInfo(){try{var c=document.createElement('canvas');c.width=200;c.height=60;var x=c.getContext('2d');x.textBaseline='top';x.font='16px Arial';x.fillStyle='#f60';x.fillRect(0,0,200,60);x.fillStyle='#069';x.fillText('detectprobe-\u03c0-\u03bb-\u4e2d\u6587-2026',4,8);var data=c.toDataURL();return {hash:fnv(data),len:data.length};}catch(e){return {err:String(e)};}}" +
      "var d={ua:navigator.userAgent,platform:navigator.platform,sw:screen.width,sh:screen.height,dpr:window.devicePixelRatio,canvas:canvasInfo()};" +
      "parent.postMessage({__detectprobe:'" + token + "',data:d},'*');" +
      "})();" +
      "<\/script></body></html>";
    ctxFrame.srcdoc = html;
    document.documentElement.appendChild(ctxFrame);
  });

  var mismatches = [];
  if (frameData && frameData.error) {
    mismatches.push("frame error: " + frameData.error);
  } else if (frameData) {
    if (frameData.ua !== topUA) mismatches.push("UA: top=" + topUA + " iframe=" + frameData.ua);
    if (frameData.platform !== topPlatform) mismatches.push("platform: top=" + topPlatform + " iframe=" + frameData.platform);
    if (frameData.sw !== topSW) mismatches.push("screen.width: top=" + topSW + " iframe=" + frameData.sw);
    if (frameData.sh !== topSH) mismatches.push("screen.height: top=" + topSH + " iframe=" + frameData.sh);
    if (frameData.dpr !== topDPR) mismatches.push("dpr: top=" + topDPR + " iframe=" + frameData.dpr);
    if (frameData.canvas && frameData.canvas.err) mismatches.push("iframe canvas error: " + frameData.canvas.err);
    else if (topCanvas && topCanvas.err) mismatches.push("top canvas error: " + topCanvas.err);
    else if (!frameData.canvas || frameData.canvas.hash !== topCanvas.hash || frameData.canvas.len !== topCanvas.len) {
      mismatches.push("canvas: top=" + (topCanvas && topCanvas.hash) + "/" + (topCanvas && topCanvas.len) +
        " iframe=" + (frameData.canvas && frameData.canvas.hash) + "/" + (frameData.canvas && frameData.canvas.len));
    }
  }
  items.push({
    id: "iframe.consistency",
    ok: mismatches.length === 0,
    detail: mismatches.length
      ? mismatches.join(" | ")
      : "ua/platform/screen/dpr/canvas hash match between top and srcdoc iframe"
  });
  try { ctxFrame.remove(); } catch (e) {}
  try { if (probeFrame) probeFrame.remove(); } catch (e) {}

  // ---- 5. screen.width/height 与 matchMedia 对账 ----
  // 局限：这是 JS matchMedia 的求值（注入层可能改写求值器），不是纯 CSS 样式表求值。
  var mmIssues = [];
  function mm(q) {
    try { return window.matchMedia(q).matches; } catch (e) { return null; }
  }
  var topIW = safe(function () { return window.innerWidth; });
  var topIH = safe(function () { return window.innerHeight; });
  // 注意 media query 语义：
  //   device-width / device-height 对 screen.width / screen.height；
  //   width / height 对 viewport 的 innerWidth / innerHeight。
  var mmChecks = [
    ["(device-width: " + topSW + "px)", true],
    ["(device-height: " + topSH + "px)", true],
    ["(device-width: " + (topSW + 1) + "px)", false],
    ["(max-device-width: " + topSW + "px)", true],
    ["(min-width: " + topIW + "px)", true],
    ["(min-width: " + (topIW + 1) + "px)", false],
    ["(max-width: " + topIW + "px)", true],
    ["(min-height: " + topIH + "px)", true],
    ["(min-height: " + (topIH + 1) + "px)", false],
    ["(max-height: " + topIH + "px)", true],
    ["(resolution: " + topDPR + "dppx)", true]
  ];
  for (var m = 0; m < mmChecks.length; m++) {
    var q = mmChecks[m][0];
    var want = mmChecks[m][1];
    var got = mm(q);
    if (got !== want) mmIssues.push(q + " => " + got + " (expected " + want + ")");
  }
  var viewportSelf = (topIW === safe(function () { return document.documentElement.clientWidth; })) &&
    (topIH === safe(function () { return document.documentElement.clientHeight; }));
  items.push({
    id: "matchmedia.consistency",
    ok: mmIssues.length === 0,
    detail: (mmIssues.length
      ? ("mismatches: " + mmIssues.join(" | "))
      : ("screen " + topSW + "x" + topSH + ", viewport " + topIW + "x" + topIH + ", dpr " + topDPR +
        " agree with JS matchMedia" + (viewportSelf ? " (inner* matches clientWidth/Height)" : " (inner* != clientWidth/Height)")))
      + " [limitation: JS matchMedia, not pure CSS stylesheet evaluation]"
  });

  // ---- 6. WebGL vendor/renderer 与 UA 平台自洽性 ----
  var glInfo = { vendor: null, renderer: null, error: null };
  try {
    var gc = document.createElement("canvas");
    var gl = gc.getContext("webgl") || gc.getContext("experimental-webgl");
    if (!gl) {
      glInfo.error = "no webgl context";
    } else {
      var ext = gl.getExtension("WEBGL_debug_renderer_info");
      if (ext) {
        glInfo.vendor = gl.getParameter(ext.UNMASKED_VENDOR_WEBGL);
        glInfo.renderer = gl.getParameter(ext.UNMASKED_RENDERER_WEBGL);
      } else {
        glInfo.vendor = gl.getParameter(gl.VENDOR);
        glInfo.renderer = gl.getParameter(gl.RENDERER);
      }
      glInfo.vendor = String(glInfo.vendor);
      glInfo.renderer = String(glInfo.renderer);
      var lose = gl.getExtension("WEBGL_lose_context");
      if (lose) lose.loseContext();
    }
  } catch (e) { glInfo.error = String(e); }

  var osFromUA = /Windows/i.test(String(topUA)) ? "windows"
    : (/Mac OS X|Macintosh/i.test(String(topUA)) ? "macos"
      : (/Android/i.test(String(topUA)) ? "android"
        : (/Linux/i.test(String(topUA)) ? "linux" : "unknown")));
  var glIssues = [];
  if (glInfo.error) {
    glIssues.push(glInfo.error);
  } else {
    var rl = String(glInfo.renderer || "").toLowerCase();
    if (osFromUA === "windows" && /(apple|metal|mali|adreno)/.test(rl)) glIssues.push("Windows UA but renderer looks non-Windows: " + glInfo.renderer);
    if (osFromUA === "macos" && /(direct3d|windows|mali|adreno)/.test(rl)) glIssues.push("macOS UA but renderer looks non-macOS: " + glInfo.renderer);
    if (osFromUA === "linux" && /(direct3d|apple)/.test(rl)) glIssues.push("Linux UA but renderer looks non-Linux: " + glInfo.renderer);
  }
  items.push({
    id: "webgl.platform",
    ok: glIssues.length === 0,
    detail: "ua-os=" + osFromUA + ", vendor=" + glInfo.vendor + ", renderer=" + glInfo.renderer +
      (glIssues.length ? " | " + glIssues.join(" | ") : "") +
      " [heuristic: vendor/renderer vs UA platform, not exhaustive]"
  });

  var browserContracts = {};
  try {
    if (location.protocol !== 'http:' || location.hostname !== '127.0.0.1') {
      throw new Error('offline browser contracts require a loopback page');
    }
    var module = await import(new URL('/whorl-context/probe.js', location.href).href);
    browserContracts = await module.run();
  } catch (error) {
    browserContracts.error = String(error);
  }
  var crossContext = browserContracts.crossContext;
  var behaviorContracts = browserContracts.behaviorContracts;
  items.push({
    id: 'contexts.consistency',
    ok: crossContext?.passed === true,
    detail: crossContext
      ? `${crossContext.checkedContexts.length}/8 contexts; ${crossContext.disagreements} disagreements; controls: ${JSON.stringify(crossContext.negativeControl)}`
      : browserContracts.error
  });
  items.push({
    id: 'api.behavior',
    ok: behaviorContracts?.passed === true,
    detail: behaviorContracts ? JSON.stringify(behaviorContracts.cases) : browserContracts.error
  });

  var limits = [
    "matchMedia 检查走页面 JS 的 matchMedia（可能由注入层改写求值器），不是纯 CSS 样式表渲染求值；真实检测站用 CSS media query 规则判定时结果可能不同。",
    "原生函数检测依赖页面内 Function.prototype.toString；若注入层同时改写该函数并精确伪造 native 文本，页面内检查可能被蒙蔽（已用同步空白 iframe 的跨 realm toString 尝试交叉验证）。",
    "跨上下文一致性使用本机同源探针；AudioWorklet 只比较其可用的 Intl 字段，跨站点 iframe 和 WebGL2 未覆盖。",
    "未运行第三方检测集（creepjs/pixelscan/BrowserScan），本报告是启发式自评。"
  ];

  return {
    items: items,
    context: {
      url: safe(function () { return location.href; }),
      userAgent: topUA,
      platform: topPlatform,
      hardwareConcurrency: safe(function () { return nav.hardwareConcurrency; }),
      screen: { width: topSW, height: topSH },
      devicePixelRatio: topDPR,
      canvas: topCanvas,
      webgl: glInfo,
      foreignToStringAvailable: !!foreignToString,
      iframeConsistent: mismatches.length === 0,
      matchMediaConsistent: mmIssues.length === 0,
      crossContext,
      behaviorContracts
    },
    limits: limits
  };
})()
