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

  // ---- 6. WebGL1/WebGL2 vendor/renderer 与 UA 平台及 WebGPU 跨层自洽性 ----
  function collectWebGl(kind) {
    var out = { vendor: null, renderer: null, maxTextureSize: null, maxRenderbufferSize: null, version: null, shadingLanguageVersion: null, error: null };
    try {
      var gc = document.createElement("canvas");
      var gl = kind === "webgl"
        ? (gc.getContext("webgl") || gc.getContext("experimental-webgl"))
        : gc.getContext(kind);
      if (!gl) {
        out.error = "no " + kind + " context";
      } else {
        var ext = gl.getExtension("WEBGL_debug_renderer_info");
        if (ext) {
          out.vendor = gl.getParameter(ext.UNMASKED_VENDOR_WEBGL);
          out.renderer = gl.getParameter(ext.UNMASKED_RENDERER_WEBGL);
        } else {
          out.vendor = gl.getParameter(gl.VENDOR);
          out.renderer = gl.getParameter(gl.RENDERER);
        }
        out.vendor = String(out.vendor);
        out.renderer = String(out.renderer);
        out.maxTextureSize = gl.getParameter(gl.MAX_TEXTURE_SIZE);
        out.maxRenderbufferSize = gl.getParameter(gl.MAX_RENDERBUFFER_SIZE);
        out.version = String(gl.getParameter(gl.VERSION));
        out.shadingLanguageVersion = String(gl.getParameter(gl.SHADING_LANGUAGE_VERSION));
        var lose = gl.getExtension("WEBGL_lose_context");
        if (lose) lose.loseContext();
      }
    } catch (e) { out.error = String(e); }
    return out;
  }

  var glInfo = collectWebGl("webgl");
  var gl2Info = collectWebGl("webgl2");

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

  function classifyGpuVendor(text) {
    var lower = String(text || "").toLowerCase();
    if (!lower) return "unknown";
    if (/swiftshader|llvmpipe|lavapipe|microsoft basic render|mesa offscreen|software|\bwarp\b/.test(lower)) return "software";
    if (/nvidia|geforce|quadro|tesla|\brtx\b|\bgtx\b|turing|ampere|blackwell|pascal|maxwell|\bada\b|\bhopper\b/.test(lower)) return "nvidia";
    if (/radeon|rdna|polaris|vega|\bamd\b|\bati\b|\bgcn\b/.test(lower)) return "amd";
    if (/intel|iris|uhd graphics|hd graphics|\buhd\b|\barc\b|gen-/.test(lower)) return "intel";
    if (/apple/.test(lower)) return "apple";
    if (/qualcomm|adreno/.test(lower)) return "qualcomm";
    if (/mali|\barm\b/.test(lower)) return "arm";
    return "unknown";
  }

  var webgpuInfo = {
    available: false,
    vendor: null,
    architecture: null,
    device: null,
    description: null,
    limits: null,
    features: [],
    error: null
  };
  try {
    if (!nav.gpu || typeof nav.gpu.requestAdapter !== "function") {
      webgpuInfo.error = "navigator.gpu unavailable";
    } else {
      var adapter = await nav.gpu.requestAdapter();
      if (!adapter) {
        webgpuInfo.error = "requestAdapter returned null";
      } else {
        webgpuInfo.available = true;
        var ainfo = adapter.info || (typeof adapter.requestAdapterInfo === "function" ? await adapter.requestAdapterInfo() : null);
        if (ainfo) {
          webgpuInfo.vendor = ainfo.vendor || "";
          webgpuInfo.architecture = ainfo.architecture || "";
          webgpuInfo.device = ainfo.device || "";
          webgpuInfo.description = ainfo.description || "";
        }
        if (adapter.limits) {
          webgpuInfo.limits = {
            maxTextureDimension2D: adapter.limits.maxTextureDimension2D,
            maxBufferSize: adapter.limits.maxBufferSize,
            maxComputeWorkgroupSizeX: adapter.limits.maxComputeWorkgroupSizeX,
            maxBindGroups: adapter.limits.maxBindGroups
          };
        }
        if (adapter.features) {
          webgpuInfo.features = Array.from(adapter.features).sort();
        }
      }
    }
  } catch (e) { webgpuInfo.error = String(e); }

  var gpuCrossIssues = [];
  if (!glInfo.error && !gl2Info.error) {
    if (glInfo.vendor !== gl2Info.vendor) {
      gpuCrossIssues.push("WebGL1/WebGL2 vendor mismatch: gl1=" + glInfo.vendor + " gl2=" + gl2Info.vendor);
    }
    if (glInfo.renderer !== gl2Info.renderer) {
      gpuCrossIssues.push("WebGL1/WebGL2 renderer mismatch: gl1=" + glInfo.renderer + " gl2=" + gl2Info.renderer);
    }
    if (glInfo.maxTextureSize !== gl2Info.maxTextureSize) {
      gpuCrossIssues.push("WebGL1/WebGL2 MAX_TEXTURE_SIZE mismatch: gl1=" + glInfo.maxTextureSize + " gl2=" + gl2Info.maxTextureSize);
    }
  }
  var glFamily = classifyGpuVendor((glInfo.vendor || "") + " " + (glInfo.renderer || ""));
  var gpuFamily = classifyGpuVendor(
    (webgpuInfo.vendor || "") + " " + (webgpuInfo.architecture || "") + " " +
    (webgpuInfo.device || "") + " " + (webgpuInfo.description || "")
  );
  if (webgpuInfo.available && !webgpuInfo.error && glFamily !== "unknown" && gpuFamily !== "unknown" && glFamily !== gpuFamily) {
    gpuCrossIssues.push(
      "WebGL vendor family (" + glFamily + ") contradicts WebGPU adapter (" + gpuFamily +
      "): gl=" + glInfo.renderer + ", gpu=" + webgpuInfo.vendor + "/" + webgpuInfo.architecture
    );
  }
  items.push({
    id: "webgl.webgpu.consistency",
    ok: gpuCrossIssues.length === 0,
    detail: gpuCrossIssues.length
      ? gpuCrossIssues.join(" | ")
      : (webgpuInfo.available
        ? ("webgl-family=" + glFamily + ", webgpu-family=" + gpuFamily + " (vendor=" + webgpuInfo.vendor + ", arch=" + webgpuInfo.architecture + ") consistent")
        : ("webgl-family=" + glFamily + ", webgpu unavailable (" + (webgpuInfo.error || "no adapter") + ")"))
  });

  // ---- 7. Client Hints HTTP ↔ JS 一致性 ----
  var isLoopbackHttp = location.protocol === "http:" && location.hostname === "127.0.0.1";
  var httpHeaders = null;
  var probeMeta = null;
  if (isLoopbackHttp) {
    try {
      var hr = await fetch(new URL("/whorl-context/headers", location.href).href, { cache: "no-store" });
      if (!hr.ok) throw new Error("HTTP " + hr.status);
      httpHeaders = await hr.json();
    } catch (e) { httpHeaders = { error: String(e) }; }
    try {
      var mr = await fetch(new URL("/whorl-context/meta.json", location.href).href, { cache: "no-store" });
      if (mr.ok) probeMeta = await mr.json();
    } catch (e) { probeMeta = { error: String(e) }; }
  }

  var jsUaData = {
    userAgent: String(topUA || ""),
    available: !!(nav.userAgentData),
    mobile: null,
    platform: null,
    platformVersion: null,
    architecture: null,
    model: null,
    brands: [],
    fullVersionList: [],
    error: null
  };
  try {
    if (nav.userAgentData) {
      jsUaData.mobile = nav.userAgentData.mobile;
      jsUaData.platform = nav.userAgentData.platform || "";
      jsUaData.brands = Array.isArray(nav.userAgentData.brands)
        ? nav.userAgentData.brands.map(function (b) { return { brand: b.brand, version: b.version }; })
        : [];
      if (typeof nav.userAgentData.getHighEntropyValues === "function") {
        var he = await nav.userAgentData.getHighEntropyValues([
          "platform", "platformVersion", "architecture", "model", "fullVersionList"
        ]);
        if (he.platform !== undefined) jsUaData.platform = he.platform;
        if (he.platformVersion !== undefined) jsUaData.platformVersion = he.platformVersion;
        if (he.architecture !== undefined) jsUaData.architecture = he.architecture;
        if (he.model !== undefined) jsUaData.model = he.model;
        if (Array.isArray(he.fullVersionList)) {
          jsUaData.fullVersionList = he.fullVersionList.map(function (b) { return { brand: b.brand, version: b.version }; });
        }
      }
    }
  } catch (e) { jsUaData.error = String(e); }

  function unquoteSf(s) {
    var t = String(s || "").trim();
    if (t.length >= 2 && t[0] === '"' && t[t.length - 1] === '"') t = t.slice(1, -1);
    return t.replace(/\\(.)/g, "$1");
  }
  function parseSfBrands(hdr) {
    var out = [];
    var parts = [];
    var cur = "";
    var inQ = false;
    var esc = false;
    for (var idx = 0; idx < hdr.length; idx++) {
      var ch = hdr[idx];
      if (esc) { cur += ch; esc = false; continue; }
      if (ch === "\\" && inQ) { cur += ch; esc = true; continue; }
      if (ch === '"') { inQ = !inQ; cur += ch; continue; }
      if (ch === "," && !inQ) { parts.push(cur); cur = ""; continue; }
      cur += ch;
    }
    if (cur.trim()) parts.push(cur);
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p].trim();
      var semi = seg.indexOf(";");
      if (semi === -1) continue;
      var brand = unquoteSf(seg.slice(0, semi));
      var rest = seg.slice(semi + 1).split(";");
      var ver = "";
      for (var r = 0; r < rest.length; r++) {
        var kv = rest[r].trim();
        if (kv.indexOf("v=") === 0) { ver = unquoteSf(kv.slice(2)); break; }
      }
      if (brand) out.push({ brand: brand, version: ver });
    }
    return out;
  }

  var chIssues = [];
  if (isLoopbackHttp && (!httpHeaders || httpHeaders.error || typeof httpHeaders.userAgent !== "string" || !httpHeaders.userAgent.trim())) {
    chIssues.push("HTTP capture unavailable: " + ((httpHeaders && httpHeaders.error) || "missing User-Agent"));
  }
  if (jsUaData.error) chIssues.push("userAgentData error: " + jsUaData.error);
  if (httpHeaders && !httpHeaders.error) {
    if (httpHeaders.userAgent && httpHeaders.userAgent !== jsUaData.userAgent) {
      chIssues.push("User-Agent HTTP vs JS mismatch: http=" + trim(httpHeaders.userAgent) + " js=" + trim(jsUaData.userAgent));
    }
    if (httpHeaders.secChUaPlatform != null && jsUaData.platform != null && unquoteSf(httpHeaders.secChUaPlatform) !== jsUaData.platform) {
      chIssues.push("Sec-CH-UA-Platform mismatch: http=" + unquoteSf(httpHeaders.secChUaPlatform) + " js=" + jsUaData.platform);
    }
    if (httpHeaders.secChUaPlatformVersion != null && jsUaData.platformVersion != null && unquoteSf(httpHeaders.secChUaPlatformVersion) !== jsUaData.platformVersion) {
      chIssues.push("Sec-CH-UA-Platform-Version mismatch: http=" + unquoteSf(httpHeaders.secChUaPlatformVersion) + " js=" + jsUaData.platformVersion);
    }
    if (httpHeaders.secChUaArch != null && jsUaData.architecture != null && unquoteSf(httpHeaders.secChUaArch) !== jsUaData.architecture) {
      chIssues.push("Sec-CH-UA-Arch mismatch: http=" + unquoteSf(httpHeaders.secChUaArch) + " js=" + jsUaData.architecture);
    }
    if (httpHeaders.secChUaModel != null && jsUaData.model != null && unquoteSf(httpHeaders.secChUaModel) !== jsUaData.model) {
      chIssues.push("Sec-CH-UA-Model mismatch: http=" + unquoteSf(httpHeaders.secChUaModel) + " js=" + jsUaData.model);
    }
    if (httpHeaders.secChUaMobile != null && jsUaData.mobile != null) {
      var wantMob = jsUaData.mobile ? "?1" : "?0";
      if (String(httpHeaders.secChUaMobile).trim() !== wantMob) {
        chIssues.push("Sec-CH-UA-Mobile mismatch: http=" + httpHeaders.secChUaMobile + " js=" + wantMob);
      }
    }
    if (httpHeaders.secChUa && jsUaData.brands.length > 0) {
      var parsedBrands = parseSfBrands(httpHeaders.secChUa);
      if (JSON.stringify(parsedBrands) !== JSON.stringify(jsUaData.brands)) {
        chIssues.push("Sec-CH-UA brands mismatch between HTTP and JS");
      }
    }
    if (httpHeaders.secChUaFullVersionList && jsUaData.fullVersionList.length > 0) {
      var parsedFvl = parseSfBrands(httpHeaders.secChUaFullVersionList);
      if (JSON.stringify(parsedFvl) !== JSON.stringify(jsUaData.fullVersionList)) {
        chIssues.push("Sec-CH-UA-Full-Version-List mismatch between HTTP and JS");
      }
    }
  }
  var uaMajorMatch = String(topUA || "").match(/Chrome\/(\d+)\./);
  if (uaMajorMatch && jsUaData.brands.length > 0) {
    var uaMajor = uaMajorMatch[1];
    for (var bIdx = 0; bIdx < jsUaData.brands.length; bIdx++) {
      var br = jsUaData.brands[bIdx];
      if ((br.brand === "Chromium" || br.brand === "Google Chrome") && br.version && br.version !== uaMajor) {
        chIssues.push("UA Chrome/" + uaMajor + " contradicts userAgentData " + br.brand + "=" + br.version);
      }
    }
  }
  if (jsUaData.platform) {
    var pl = String(jsUaData.platform).toLowerCase();
    if ((osFromUA === "windows" && pl !== "windows") ||
        (osFromUA === "macos" && pl !== "macos") ||
        (osFromUA === "linux" && pl !== "linux")) {
      chIssues.push("UA OS (" + osFromUA + ") contradicts userAgentData.platform (" + jsUaData.platform + ")");
    }
  }
  items.push({
    id: "clienthints.parity",
    ok: chIssues.length === 0,
    detail: chIssues.length
      ? chIssues.join(" | ")
      : ("HTTP Client Hints & User-Agent agree with JS userAgentData (platform=" + (jsUaData.platform || "n/a") +
        ", arch=" + (jsUaData.architecture || "n/a") +
        (httpHeaders && !httpHeaders.error ? ", http-captured=true" : ", http-captured=false") + ")")
  });

  // ---- 8. 跨源/跨站点 iframe 一致性 ----
  var xOriginToken = "dpx-" + Math.random().toString(36).slice(2);
  var xOriginFrame = document.createElement("iframe");
  xOriginFrame.style.display = "none";
  var xOriginUrl = probeMeta && probeMeta.crossOriginFrameUrl ? probeMeta.crossOriginFrameUrl : null;
  var xOriginData = await new Promise(function (resolve) {
    var done = false;
    function finish(v) { if (done) return; done = true; clearTimeout(timer); window.removeEventListener("message", onMsg); resolve(v); }
    function onMsg(ev) {
      try {
        if (ev.source !== xOriginFrame.contentWindow) return;
        var d = ev.data;
        if (!d || d.__detectprobe_xorigin !== xOriginToken) return;
        finish(d.data);
      } catch (e) {}
    }
    var timer = setTimeout(function () { finish({ error: "timeout waiting for cross-origin iframe" }); }, 4000);
    window.addEventListener("message", onMsg);
    if (xOriginUrl) {
      xOriginFrame.src = xOriginUrl + "?token=" + encodeURIComponent(xOriginToken);
    } else {
      xOriginFrame.setAttribute("sandbox", "allow-scripts");
      xOriginFrame.srcdoc = "<!doctype html><html><head><meta charset=\"utf-8\"></head><body><script>" +
        "(async function(){" +
        "function readGl(k){try{var c=document.createElement('canvas');var g=c.getContext(k);if(!g)return null;var e=g.getExtension('WEBGL_debug_renderer_info');var out={vendor:String(e?g.getParameter(e.UNMASKED_VENDOR_WEBGL):g.getParameter(g.VENDOR)),renderer:String(e?g.getParameter(e.UNMASKED_RENDERER_WEBGL):g.getParameter(g.RENDERER)),maxTextureSize:g.getParameter(g.MAX_TEXTURE_SIZE)};var l=g.getExtension('WEBGL_lose_context');if(l)l.loseContext();return out;}catch(e){return {error:String(e)};}}" +
        "var uaCh=null;try{if(navigator.userAgentData&&navigator.userAgentData.getHighEntropyValues){var he=await navigator.userAgentData.getHighEntropyValues(['platform','platformVersion','architecture','model']);uaCh={mobile:navigator.userAgentData.mobile,platform:he.platform||navigator.userAgentData.platform||'',platformVersion:he.platformVersion||'',architecture:he.architecture||'',model:he.model||''};}}catch(e){}" +
        "var ro={};try{ro=new Intl.DateTimeFormat().resolvedOptions();}catch(e){}" +
        "var d={origin:location.origin,userAgent:navigator.userAgent,platform:navigator.platform,language:navigator.language,languages:Array.from(navigator.languages||[]),hardwareConcurrency:navigator.hardwareConcurrency,timeZone:ro.timeZone||'',locale:ro.locale||'',tzOffset:new Date().getTimezoneOffset(),screenWidth:screen.width,screenHeight:screen.height,devicePixelRatio:window.devicePixelRatio,uaCh:uaCh,webgl1:readGl('webgl'),webgl2:readGl('webgl2')};" +
        "parent.postMessage({__detectprobe_xorigin:'" + xOriginToken + "',data:d},'*');" +
        "})();<\/script></body></html>";
    }
    (document.body || document.documentElement).appendChild(xOriginFrame);
  });
  try { xOriginFrame.remove(); } catch (e) {}

  var topResolved = safe(function () { return new Intl.DateTimeFormat().resolvedOptions(); }) || {};
  var topTzOffset = safe(function () { return new Date().getTimezoneOffset(); });
  var topLang = safe(function () { return nav.language; });
  var topLangs = safe(function () { return Array.from(nav.languages || []); });
  var topHC = safe(function () { return nav.hardwareConcurrency; });

  var xOriginIssues = [];
  if (!xOriginData || xOriginData.error) {
    xOriginIssues.push("cross-origin frame error: " + (xOriginData && xOriginData.error ? xOriginData.error : "missing"));
  } else {
    if (xOriginData.origin === location.origin) {
      xOriginIssues.push("cross-origin iframe was not isolated: same origin " + location.origin);
    }
    if (xOriginData.userAgent !== topUA) xOriginIssues.push("UA mismatch");
    if (xOriginData.platform !== topPlatform) xOriginIssues.push("platform mismatch");
    if (xOriginData.language !== topLang || JSON.stringify(xOriginData.languages) !== JSON.stringify(topLangs)) {
      xOriginIssues.push("languages mismatch");
    }
    if (xOriginData.hardwareConcurrency !== topHC) xOriginIssues.push("hardwareConcurrency mismatch");
    if (xOriginData.timeZone !== (topResolved.timeZone || "") || xOriginData.tzOffset !== topTzOffset) {
      xOriginIssues.push("timezone mismatch: top=" + topResolved.timeZone + "/" + topTzOffset + " xorigin=" + xOriginData.timeZone + "/" + xOriginData.tzOffset);
    }
    if (xOriginData.locale !== (topResolved.locale || "")) xOriginIssues.push("Intl locale mismatch");
    if (xOriginData.screenWidth !== topSW || xOriginData.screenHeight !== topSH || xOriginData.devicePixelRatio !== topDPR) {
      xOriginIssues.push("screen/dpr mismatch");
    }
    if (jsUaData.available && xOriginData.uaCh && !xOriginData.uaCh.error) {
      if (jsUaData.platform != null && xOriginData.uaCh.platform !== jsUaData.platform) xOriginIssues.push("UA-CH platform mismatch");
      if (jsUaData.platformVersion != null && xOriginData.uaCh.platformVersion !== jsUaData.platformVersion) xOriginIssues.push("UA-CH platformVersion mismatch");
      if (jsUaData.architecture != null && xOriginData.uaCh.architecture !== jsUaData.architecture) xOriginIssues.push("UA-CH architecture mismatch");
    }
    if (!glInfo.error && xOriginData.webgl1 && xOriginData.webgl1.renderer !== glInfo.renderer) {
      xOriginIssues.push("WebGL1 renderer mismatch");
    }
    if (!gl2Info.error && xOriginData.webgl2 && xOriginData.webgl2.renderer !== gl2Info.renderer) {
      xOriginIssues.push("WebGL2 renderer mismatch");
    }
  }
  items.push({
    id: "iframe.crossorigin.consistency",
    ok: xOriginIssues.length === 0,
    detail: xOriginIssues.length
      ? xOriginIssues.join(" | ")
      : ("cross-origin iframe (" + (xOriginData && xOriginData.origin) + " vs " + location.origin + ") matches navigator/UA-CH/timezone/screen/WebGL1+2")
  });

  // ---- 9. Timezone ↔ Intl ↔ Languages ↔ Voices 跨层自洽性 ----
  function expectedOffsetForTimeZone(tz) {
    try {
      var now = new Date();
      var parts = new Intl.DateTimeFormat("en-US", {
        timeZone: tz,
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
        hourCycle: "h23"
      }).formatToParts(now);
      var map = {};
      for (var p = 0; p < parts.length; p++) map[parts[p].type] = Number(parts[p].value);
      var tzAsUtc = Date.UTC(map.year, map.month - 1, map.day, map.hour, map.minute, map.second);
      var actualUtc = Date.UTC(
        now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate(),
        now.getUTCHours(), now.getUTCMinutes(), now.getUTCSeconds()
      );
      return -Math.round((tzAsUtc - actualUtc) / 60000);
    } catch (e) { return null; }
  }
  function primaryLangOf(tag) {
    return String(tag || "").trim().split(/[-_]/)[0].toLowerCase();
  }

  var voicesList = [];
  try {
    if (window.speechSynthesis && typeof window.speechSynthesis.getVoices === "function") {
      voicesList = Array.from(window.speechSynthesis.getVoices() || []).map(function (v) {
        return { name: String(v.name || ""), lang: String(v.lang || ""), default: !!v.default, localService: !!v.localService };
      });
    }
  } catch (e) {}

  var tzName = topResolved.timeZone || "";
  var intlLocale = topResolved.locale || "";
  var expectedTzOff = tzName ? expectedOffsetForTimeZone(tzName) : null;
  var localeTzIssues = [];

  if (!tzName) localeTzIssues.push("Intl timeZone is empty");
  if (expectedTzOff !== null && typeof topTzOffset === "number" && Math.abs(topTzOffset - expectedTzOff) > 1) {
    localeTzIssues.push("Date.getTimezoneOffset()=" + topTzOffset + " contradicts Intl timeZone " + tzName + " (expected " + expectedTzOff + ")");
  }
  if (Array.isArray(topLangs) && topLangs.length > 0 && topLang && String(topLangs[0]).toLowerCase() !== String(topLang).toLowerCase()) {
    localeTzIssues.push("navigator.language=" + topLang + " differs from navigator.languages[0]=" + topLangs[0]);
  }
  var navPrimary = primaryLangOf(topLang);
  var intlPrimary = primaryLangOf(intlLocale);
  if (navPrimary && intlPrimary && navPrimary !== intlPrimary) {
    localeTzIssues.push("Intl locale=" + intlLocale + " contradicts navigator.language=" + topLang);
  }
  if (httpHeaders && !httpHeaders.error && httpHeaders.acceptLanguage) {
    var firstAl = String(httpHeaders.acceptLanguage).split(",")[0].split(";")[0].trim();
    var alPrimary = primaryLangOf(firstAl);
    if (alPrimary && navPrimary && alPrimary !== navPrimary) {
      localeTzIssues.push("HTTP Accept-Language (" + firstAl + ") contradicts navigator.language (" + topLang + ")");
    }
  }
  if (voicesList.length > 0) {
    var hasMsVoice = voicesList.some(function (v) { return v.name.toLowerCase().indexOf("microsoft ") === 0; });
    var hasAppleVoice = voicesList.some(function (v) { return v.name.toLowerCase().indexOf("com.apple.") !== -1; });
    if (osFromUA === "macos" && hasMsVoice) localeTzIssues.push("macOS UA but speechSynthesis exposes Microsoft SAPI voices");
    if (osFromUA === "linux" && (hasMsVoice || hasAppleVoice)) localeTzIssues.push("Linux UA but speechSynthesis exposes Windows/macOS voices");
    if (osFromUA === "windows" && hasAppleVoice) localeTzIssues.push("Windows UA but speechSynthesis exposes Apple voices");
    if (navPrimary && !voicesList.some(function (v) { return primaryLangOf(v.lang) === navPrimary; })) {
      localeTzIssues.push("none of " + voicesList.length + " speechSynthesis voices match navigator.language primary=" + navPrimary);
    }
  }
  items.push({
    id: "locale.timezone.consistency",
    ok: localeTzIssues.length === 0,
    detail: localeTzIssues.length
      ? localeTzIssues.join(" | ")
      : ("tz=" + tzName + " (offset=" + topTzOffset + "), intlLocale=" + intlLocale + ", navLang=" + topLang + ", voices=" + voicesList.length)
  });

  var browserContracts = {};
  try {
    if (!isLoopbackHttp) {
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
    "跨上下文一致性覆盖同源 Worker/Worklet/iframe（含 WebGL1+WebGL2）以及独立回环端口的跨源 iframe；AudioWorklet 仅比较其可用的 Intl 字段。",
    "未运行第三方检测集（creepjs/pixelscan/BrowserScan），本报告是启发式自评。"
  ];

  return {
    items: items,
    context: {
      url: safe(function () { return location.href; }),
      userAgent: topUA,
      platform: topPlatform,
      hardwareConcurrency: topHC,
      screen: { width: topSW, height: topSH },
      devicePixelRatio: topDPR,
      canvas: topCanvas,
      webgl: glInfo,
      webgl2: gl2Info,
      webgpu: webgpuInfo,
      clientHints: { http: httpHeaders, js: jsUaData },
      crossOriginIframe: xOriginData,
      localeTimezone: {
        timeZone: tzName,
        intlLocale: intlLocale,
        tzOffset: topTzOffset,
        expectedTzOffset: expectedTzOff,
        language: topLang,
        languages: topLangs,
        voicesCount: voicesList.length
      },
      foreignToStringAvailable: !!foreignToString,
      iframeConsistent: mismatches.length === 0,
      crossOriginIframeConsistent: xOriginIssues.length === 0,
      matchMediaConsistent: mmIssues.length === 0,
      crossContext,
      behaviorContracts
    },
    limits: limits
  };
})()
