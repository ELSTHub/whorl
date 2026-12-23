(function nxInject() {
  'use strict';
  var CFG = {"platform":"Win32","userAgent":"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36","vendor":"Google Inc.","appVersion":"5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36","hardwareConcurrency":4,"deviceMemory":8,"languages":["de-AT","de"],"language":"de-AT","maxTouchPoints":10,"screenWidth":1600,"screenHeight":900,"availWidth":1600,"availHeight":860,"colorDepth":24,"pixelDepth":24,"devicePixelRatio":1,"outerWidth":1280,"outerHeight":800,"timezone":"Mars/Olympus","timezoneOffset":0,"timezoneInvalid":"未知时区 \"Mars/Olympus\": unknown time zone Mars/Olympus","gpuVendor":"Google Inc. (NVIDIA)","gpuRenderer":"ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)","canvasSeed":2408518173,"audioSeed":490377262,"rectsSeed":1272286498,"sessionSalt":1540483477,"canvasNoise":true,"webglOn":true,"audioOn":true,"rectsOn":true,"webRtcMode":"strip","webRtcIp":"","fonts":["Arial","Arial Black","Bahnschrift","Calibri","Cambria","Cambria Math","Candara","Comic Sans MS","Consolas","Corbel","Courier New","Gabriola","Gadugi","Georgia","Impact","Ink Free","Javanese Text","Leelawadee UI","Lucida Console","Lucida Sans Unicode","MS Gothic","MV Boli","Marlett","Microsoft Himalaya","Microsoft JhengHei","Microsoft YaHei","MingLiU-ExtB","Mongolian Baiti","Myanmar Text","Palatino Linotype","Segoe Fluent Icons","Segoe MDL2 Assets","Segoe Script","Segoe UI","Segoe UI Emoji","Sylfaen","Symbol","Tahoma","Times New Roman","Trebuchet MS","Verdana","Wingdings","宋体","微软雅黑","黑体"],"speechVoices":["Microsoft Michael - German (Austria)","Microsoft David - English (United States)","Microsoft Hazel - English (United Kingdom)","Microsoft Huihui - Chinese (Simplified, PRC)","Microsoft Haruka - Japanese (Japan)","Microsoft Hedda - German (Germany)","Microsoft Hortense - French (France)","Microsoft Helena - Spanish (Spain)","Microsoft Irina - Russian (Russia)"],"speechVoiceList":[{"name":"Microsoft Michael - German (Austria)","lang":"de-AT","voiceURI":"Microsoft Michael Desktop - German (Austria)","localService":true,"default":true},{"name":"Microsoft David - English (United States)","lang":"en-US","voiceURI":"Microsoft David Desktop - English (United States)","localService":true,"default":false},{"name":"Microsoft Hazel - English (United Kingdom)","lang":"en-GB","voiceURI":"Microsoft Hazel Desktop - English (United Kingdom)","localService":true,"default":false},{"name":"Microsoft Huihui - Chinese (Simplified, PRC)","lang":"zh-CN","voiceURI":"Microsoft Huihui Desktop - Chinese (Simplified, PRC)","localService":true,"default":false},{"name":"Microsoft Haruka - Japanese (Japan)","lang":"ja-JP","voiceURI":"Microsoft Haruka Desktop - Japanese (Japan)","localService":true,"default":false},{"name":"Microsoft Hedda - German (Germany)","lang":"de-DE","voiceURI":"Microsoft Hedda Desktop - German (Germany)","localService":true,"default":false},{"name":"Microsoft Hortense - French (France)","lang":"fr-FR","voiceURI":"Microsoft Hortense Desktop - French (France)","localService":true,"default":false},{"name":"Microsoft Helena - Spanish (Spain)","lang":"es-ES","voiceURI":"Microsoft Helena Desktop - Spanish (Spain)","localService":true,"default":false},{"name":"Microsoft Irina - Russian (Russia)","lang":"ru-RU","voiceURI":"Microsoft Irina Desktop - Russian (Russia)","localService":true,"default":false}],"webGpuOn":true,"webGpuInfo":{"vendor":"nvidia","architecture":"ampere","device":"","description":""},"webGpuFormat":"","fontFamilies":["Arial","Arial Black","Bahnschrift","Calibri","Cambria","Cambria Math","Candara","Comic Sans MS","Consolas","Constantia","Corbel","Courier New","Ebrima","Franklin Gothic Medium","Gabriola","Gadugi","Georgia","Impact","Ink Free","Javanese Text","Leelawadee UI","Lucida Console","Lucida Sans Unicode","Malgun Gothic","Marlett","Microsoft Himalaya","Microsoft JhengHei","Microsoft YaHei","MingLiU-ExtB","Mongolian Baiti","MS Gothic","MS Outlook","MV Boli","Myanmar Text","Nirmala UI","Palatino Linotype","Segoe Fluent Icons","Segoe MDL2 Assets","Segoe Print","Segoe Script","Segoe UI","Segoe UI Emoji","SimSun","Sitka","Sylfaen","Symbol","Tahoma","Times New Roman","Trebuchet MS","Verdana","Webdings","Wingdings","Yu Gothic","宋体","微软雅黑","黑体"],"fontRandom":false,"storageQuotaBytes":10737418240,"storageUsageBytes":429496730,"storageEstimateOn":true,"geoState":"prompt","geoLat":0,"geoLon":0,"geoValid":false,"markerKey":"_nx0123456789ab","sourceTag":"nxsrc-0123456789ab"};
  // NXSRC 是本脚本在调用栈里的身份标记（见 Config.SourceTag 的注释）。
  // 必须与脚本末尾的那行 //# sourceURL 同一个值 —— 前者用于判断"这帧是不是我的"，
  // 后者是让 V8 把名字写进 getFileName() 的唯一手段。
  var NXSRC = CFG.sourceTag || 'nxsrc';
  // SRC 是"本脚本自己的源码"，供子帧下钻用（见文末 drillFrame）。
  // 命名函数表达式在它自己的作用域里可见，所以 toString() 能拿回完整源码 ——
  // 不需要在 Go 侧把脚本内嵌一份（那会指数膨胀），也不需要任何外部文件。
  // 每次 eval 出来的副本在自己的作用域里也能再次拿到自己的 SRC，因此可任意深度。
  var SRC = '(' + nxInject.toString() + ')();';
  // 标记名由 Go 侧每次构建脚本时随机生成（见 marker.go）。页面无法靠固定名
  // window.__fpv1__ 判定"被注入过"；属性本身也定义成不可枚举。
  var NS = CFG.markerKey || '__fpv1__';

  // ---- 全局对象解析：window / worker / 未知宿主 ----
  //
  // 这段脚本现在有三个运行宿主：普通 document、OOPIF（跨进程 iframe）、
  // 以及 Worker（含 dedicated / shared / service worker）。Worker 里没有
  // window / document / Screen / Navigator 构造器（只有 WorkerNavigator），
  // 所以旧写法 "window[NS]" 与 "Screen.prototype" 会直接抛错，
  // 整个 IIFE 在第一行就挂掉 —— 结果是 worker 里 OffscreenCanvas 读到真机值。
  //
  // 因此所有 DOM 相关段落都必须先判存在性再打补丁；navigator / Intl / Date
  // 三块在任何宿主里都要照做（worker 里 navigator.hardwareConcurrency、
  // Intl 时区都是被采集项）。
  var G = (typeof self !== 'undefined') ? self : ((typeof globalThis !== 'undefined') ? globalThis : this);
  var HAS_DOM = (typeof document !== 'undefined' && typeof document.createElement === 'function');
  var HAS_SCREEN = (typeof Screen !== 'undefined');
  var HAS_ELEMENT = (typeof Element !== 'undefined');

  // ---- 幂等闸门：同一 document 只允许打一次补丁 ----
  //
  // 为什么必须幂等：注入有两条到达路径 —— Manager.Open 里 Target.setAutoAttach 的
  // 钩子，和 verify 为了让探针页 100% 命中而显式 addScriptToEvaluateOnNewDocument
  // + reload。两条路径可能同时作用在同一个 document 上，于是 patch 被叠两遍：
  // getImageData 被包两层 → 噪声加两次 → 同一个 seed 在"跑了一次"和"跑两次"的
  // 会话里给出不同 canvas hash（跨会话不稳定，比指纹太窄更难查）。
  // 加了这道闸门后，第二次执行直接返回，语义与跑一次完全等价。
  try {
    if (G[NS] && G[NS].applied) { return; }
  } catch (e) {}

  // ---- 工具：让被改过的函数在形态上就是原生 ----
  //
  // ## 为什么必须重写成"方法简写"而不是 function 字面量（REALWORLD-TEST §4 #3 的根因）
  //
  // creepjs 的 queryLies 对每个被替换的函数跑 15 条形态检查，其中五条只看
  // **函数对象自己的形状**，与它返回什么值完全无关：
  //
  //   'prototype' in fn                        → 普通函数字面量恒为 true，原生方法 false
  //   Object.getOwnPropertyNames(fn)           → 原生恰好 ['length','name']
  //   Object.keys(getOwnPropertyDescriptors(fn))→ 同上
  //   new fn()                                 → 原生平台方法抛 TypeError
  //   class X extends fn {}                    → 原生平台方法抛 TypeError
  //
  // function 字面量 getImageData(){} 命中前三条 → 每个方法白送 5~9 条 lie；
  // function 字面量 webdriver(){} 当 getter 用时还会被抓 failed descriptor.value undefined
  // （原生 getter 在 Navigator.prototype 上取实例属性会抛 Illegal invocation）。
  //
  // 唯一能造出"无 prototype、无 arguments/caller、name/length 正确"的函数体的构造是
  // **对象方法简写** { m(){} } 与 **访问器简写** { get m(){} }。所以本脚本里
  // 每一个替身都必须经由 mkGetter()/mkMethod() 造，不许再出现 function 字面量当替身。
  var nativeToString = Function.prototype.toString;
  var fakeNatives = new WeakMap();

  // markNative 只负责"文本与 name/length 对齐"，不负责形状 —— 形状由创建方式决定。
  // name 语义：getter 传 'get width'，普通方法传 'measureText'。
  function markNative(fn, name, arity) {
    try {
      if (!fn) return fn;
      var full = name || fn.name || '';
      fakeNatives.set(fn, 'function ' + full + '() { [native code] }');
      if (full && fn.name !== full) {
        Object.defineProperty(fn, 'name', { value: full, configurable: true });
      }
      if (typeof arity === 'number' && fn.length !== arity) {
        Object.defineProperty(fn, 'length', { value: arity, configurable: true });
      }
      // 登记名字，供跨 realm 的 isOurPatch 判定。
      // 刻意**不**在函数上挂任何自有属性：Reflect.ownKeys(fn) 会看到它，
      // creepjs 的 ownKeys().sort().toString() 会因 Symbol 而抛
      // "Cannot convert a Symbol value to a string"（实测把 18 个 API 打成
      // failed prototype test execution）。详见 isOurPatch 的注释。
      if (full) KNOWN_NAMES[full] = 1;
    } catch (e) {}
    return fn;
  }

  // mkGetter / mkMethod 是"把任意实现做成原生形状函数"的工厂。
  //
  //   mkGetter('webdriver', fn)       → 访问器 getter，name='get webdriver', length=0
  //   mkMethod('getImageData', 4, fn) → 方法，name='getImageData', length=4
  //
  // 两者都**没有 prototype / arguments / caller**，与原生平台方法一致
  // （实测原生 getImageData 的自有属性恰好是 ['length','name']）。
  //
  // 访问器简写 { get v(){...} } 的 getter 没有任何 prototype，name 由语法给出；
  // 方法简写 { v(){...} } 同理。这是 JS 里仅有的两种"无 prototype 函数"，必须用它们。
  // 名字不必写死在语法里：函数 name 属性 configurable，markNative 会改成目标名。
  function mkGetter(prop, impl) {
    var getter = Object.getOwnPropertyDescriptor({
      get v() {
        try { return impl.call(this); } catch (e) { throw scrubThrow(e); }
      }
    }, 'v').get;
    return markNative(getter, 'get ' + prop, 0);
  }
  function mkMethod(prop, arity, impl) {
    var fn = {
      v() {
        try { return impl.apply(this, arguments); } catch (e) { throw scrubThrow(e); }
      }
    }.v;
    return markNative(fn, prop, arity);
  }
  // 保持一致：被替换的函数/构造器要把原对象的 Symbol.toStringTag 和 name 带过去，
  // 否则 Object.prototype.toString.call(x) 会从 "[object RTCPeerConnection]"
  // 变成 "[object Function]"，那是比不 patch 更明显的破绽。
  function preserveToStringTag(orig, patched) {
    try {
      var tag = orig && orig[Symbol.toStringTag];
      if (tag) {
        Object.defineProperty(patched, Symbol.toStringTag, {
          value: tag, writable: false, enumerable: false, configurable: true
        });
      }
    } catch (e) {}
    try {
      if (orig && orig.name) {
        Object.defineProperty(patched, "name", { value: orig.name, configurable: true });
      }
    } catch (e) {}
    return patched;
  }

  // 我们自己的包装函数源码长这样（见 mkGetter / mkMethod）：
  //   method: v() { return impl.apply(this, arguments); }
  //   getter: get v() { return impl.call(this); }
  // 这个特征用于**跨 realm**识别"这是我们造的替身"。
  // 跨 realm 识别标记：Symbol.for 走的是**全局 Symbol 注册表**，跨 realm 同名同值，
  // 这是唯一能在"别的 realm 的 WeakMap 看不到我们条目"时仍然可靠的判据。
  // （源码正则不行：installToString 自己的写法是 toString() {，与模板 v() {} 不同；
  //   若为了覆盖它而放宽正则，就会把用户自己的函数也当成我们的。）
  // ## 跨 realm 识别：判据最终选的是 name，不是源码文本
  //
  // 三次尝试，前两次都失败，记在此免得重走：
  //
  //  1. 在替身自身上 defineProperty(Symbol.for(...), '...') 存 native 文本：
  //     Object.getOwnPropertyNames / Reflect.ownKeys 会看到它，
  //     creepjs 的 Reflect.ownKeys(fn).sort().toString() 抛
  //     "Cannot convert a Symbol value to a string" →
  //     18 个 API 全判 failed prototype test execution。
  //  2. 把 WeakMap 挂在 Function.prototype[Symbol.for(...)] 上当跨 realm 注册表：
  //     **不同 realm 的 Function.prototype 是不同对象**，Symbol.for 虽跨 realm
  //     同名同值，但宿主对象不同、取到的不是同一张表 → 跨 realm 仍查不到，
  //     退回 197/197。
  //  3. 用 nativeToString.call(fn) 比对源码形状：nativeToString 是**注入时捕获的那份**。
  //     子帧先被扩展注入、再被父帧下钻，第二遍捕获到的 nativeToString 其实是
  //     第一遍的替身，用它 call 顶层函数得到的是被处理过的文本 → 判定失败。
  //
  // 现在按 **name** 判定：本脚本替换的每个属性名都是原生 API 名，
  // 由 markNative 登记进 KNOWN_NAMES。两边 realm 跑的是同一份脚本，
  // 所以 scope 的 toString 认得 top 的替身。
  //
  // 误判面：用户自定义同名函数会被当成 native。这些名字全是平台 API 名，
  // 撞名概率极低；收益是消掉 197 个 API 的 failed toString。
  var KNOWN_NAMES = { toString: 1 };

  function isOurPatch(fn) {
    try {
      var nm = fn.name;
      if (typeof nm !== 'string' || !nm) return false;
      return !!KNOWN_NAMES[nm];
    } catch (e) { return false; }
  }


  // =========================================================
  // 0) Error.stack 清污（REALWORLD-TEST-3 N1 —— 本轮 P0-1）
  //
  // ## 症状
  //
  // 任何一个被 patch 的 API 只要抛异常，页面 catch(e){ e.stack } 就能看到
  //   at patchedGetImageData (chrome-extension://<ID>/inject.js:731:35)
  // 一行就足以判定"这页被扩展注入过"，并拿到扩展 ID（同 profile 跨会话稳定）。
  // 实测覆盖 8 个 API，CLI detach 路径 3/3 稳定；裸内核干净。
  //
  // CLI 路径 URL 是 chrome-extension://…/inject.js，API/CDP 路径是 <anonymous>：
  // 两条路跑的是同一份脚本，只是注入载体不同。所以**不能**只匹配扩展前缀 —— 那
  // 会漏掉 API 路径的 <anonymous>:731 这个同样可定位到同一行号的形状。
  //
  // ## 为什么不能靠改写 Error.prototype.stack
  //
  // V8 里 Error.prototype 上**没有** stack 属性（实测 getOwnPropertyNames(Error.prototype)
  // = [constructor,name,message,toString]）。stack 是每个错误实例自己的**惰性访问器**
  // （get/set，configurable:true，enumerable:false，get.name=''、length=0、
  // 文本是 "function () { [native code] }"，且所有错误共享同一个 getter 对象）。
  // 在原型上 defineProperty 一个同名属性根本不生效（实例自有属性优先）。
  //
  // ## 也不能靠常驻 Error.prepareStackTrace
  //
  // 常驻它等于给页面一个"这个 realm 装了 prepareStackTrace"的铁证：
  //   Object.getOwnPropertyNames(Error) 会多出 'prepareStackTrace'
  //   'prepareStackTrace' in Error === true
  // 裸内核这两项分别是"没有它"和 false（实测）。creepjs 一类的 ownKeys 扫描一眼就能看见。
  //
  // ## 现在的做法：临时装 → 强制物化 → 立刻还原
  //
  // 实测确认的三条 V8 语义：
  //   1. 读到 .stack 的那一刻按 prepareStackTrace 生成字符串，之后就固定住；
  //   2. 物化**不会**把实例描述符从访问器改成数据属性
  //      （读过之后 keys 仍是 [get,set,enumerable,configurable]）—— 所以形状不变；
  //   3. 还原/删掉 prepareStackTrace 之后，同一个错误再读仍是物化好的那份字符串。
  //
  // 于是 scrub(err) = 装过滤 → 读一次 err.stack → 还原（有就写回，没有就 delete）。
  // 时序上 prepareStackTrace 只在"我们自己的同步代码块里"存在，页面拿不到中间态。
  //
  // 落点：所有"我们自己抛的异常"都从这里过一道（brandVia / toString 的 TypeError）。
  // 原生错误（内核自己抛的）本来就不带扩展帧，不需要处理。
  var HAD_PREPARE = Object.prototype.hasOwnProperty.call(Error, 'prepareStackTrace');
  var ORIG_PREPARE = HAD_PREPARE ? Error.prepareStackTrace : undefined;

  // 哪些 frame 算"我们自己的"。
  //
  // ## 旧判据「u === ''」是错的（P3-2 的根因，2026-12-06 定位）
  //
  // 旧版把 "getFileName() 为空串" 整条判成注入帧。实测两条反例：
  //   1. **V8 内建帧** getFileName() 返回 null（不是字符串），null || '' 折成 ''，
  //      于是 "Function.toString (<anonymous>)" 也被当成我们的帧删掉；
  //   2. **页面自己经 CDP eval 跑的脚本** getFileName() 也是 ''，
  //      于是页面帧跟着一起被删（实测 run/callsite3.json）。
  //
  // 后果不只是"少一行栈"：creepjs 的 "failed object toString error" 判据是
  // hasValidStack(err, AT_FUNCTION)，它读 err.stack.split('\n')[1] ——
  // 那一行必须正好是 "at Function.toString (<anonymous>)"（V8 原生就这么给）。
  // 我们把它删了，split('\n')[1] 变 undefined、正则不匹配 → 每个替身 API
  // 都命中这条 lie；19 个 API 的 lie 数组 hash 全等于 55e9b959，
  // 正好命中 creepjs 的 puppeteer-extra 模板 → "extension: puppeteer-extra"。
  //
  // ## 现在的判据：只认**明确的来源标记**
  //
  //   - chrome-extension:// / /inject.js —— 扩展注入路径；
  //   - NXSRC —— CDP 注入路径的 sourceURL（见 Config.SourceTag 与脚本末尾那行）。
  //     不带这个标记的 "<anonymous>" 一律**不删**：宁可漏删一帧，
  //     也不能把 V8 内建帧和页面帧一起抹掉 —— 那才是可被检测的形状。
  function isOwnFrame(f) {
    try {
      // 判据的两条来源，缺一不可：
      //
      // 1) getFileName() —— 扩展注入路径（真实 URL）、以及内建帧（null）。
      //    这一条**不能**放宽成「空 = 我的帧」：V8 内建帧与页面 eval 帧都是空，
      //    上一版就是在这里把 Function.toString 的帧一起删了（P3-2）。
      //
      // 2) String(f) —— CDP 注入路径。实测（node 同一 V8，以及本机 vendor 内核）：
      //    带 sourceURL 的 eval 帧，CallSite.getFileName() 返回 **undefined**，
      //    而它的文本形式是 "eval (nxsrc-xxxx:1:20)" —— 名字只在文本里。
      //    所以 sourceTag 必须匹配文本，不能匹配 getFileName()。
      var u = f.getFileName();
      if (typeof u === 'string' && u !== '') {
        if (u.indexOf('chrome-extension://') === 0) return true;
        if (u.indexOf('/inject.js') >= 0) return true;
      }
      var t = '';
      try { t = String(f); } catch (e) { t = ''; }
      return t.indexOf(NXSRC) >= 0;
    } catch (e) { return false; }
  }

  // 用一个"只保留非本脚本帧"的 prepareStackTrace 把 err.stack 物化掉。
  //
  // 格式化尽量贴近 V8 原生：<err> 换行后跟 "    at <fn> (<url>:<line>:<col>)"。
  // 不认识的帧就退回 CallSite.toString() 的原样输出（它本来就是这个格式），
  // 这样页面看到的差异只剩"少了我们自己的帧"，不会多出一个陌生形状。
  function renderFrames(err, frames) {
    if (typeof ORIG_PREPARE === 'function') {
      // 页面本来就有自己的 prepareStackTrace（会被我们盖掉一瞬）：把过滤后的帧交给它，
      // 语义与它自己装的时候一致。
      try { return ORIG_PREPARE(err, frames); } catch (e) {}
    }
    if (typeof ORIG_PREPARE === 'string') return ORIG_PREPARE;
    var s = '';
    try { s = String(err); } catch (e) { s = 'Error'; }
    for (var i = 0; i < frames.length; i++) {
      var t = '';
      try { t = String(frames[i]); } catch (e) { continue; }
      s += '\n' + t.replace(/^\s*/, '    at ');
    }
    return s;
  }

  function filteredPrepare(err, frames) {
    // 注入帧在栈里**只该出现一次**：抛错点。它会被改名成原生形状；
    // 其余注入帧（包装器、调用链）一律丢弃 —— 页面看到的应该像"页面代码
    // 直接撞上了原生 API"，而不是"中间隔了几层别人的函数"。
    //
    // ## 为什么抛错点不能删，只能改名
    //
    // creepjs 的 failed object toString error 判据是：
    //   Object.create(fn).toString() 必须抛 TypeError，
    //   且 err.stack.split('\n')[1] 匹配 /at Function.toString /（Proxy 时 /at Object.toString/）
    // 删掉注入帧后第 1 帧变成页面调用方的 "at <anonymous>:7:67"，正则失配 →
    // 每个替身 API 都命中这条 lie → 19 条 hash 全等 55e9b959 → puppeteer-extra。
    //
    // ## 名字从哪来
    //
    // 不自己拼。installToString 的非法接收者分支**委托给原生 toString** 抛错，
    // 于是 V8 自己给出 "at Function.toString (<anonymous>)" 或
    // "at Object.toString (<anonymous>)"（实测 node 同一 V8 逐字节相同）。
    // 这里只需要把**位置**从 (nxsrc-xxx:520:28) 改成 (<anonymous>)，
    // 因为内建 C++ 帧本来就没有 JS 源码位置。
    var keep = [];
    for (var i = 0; i < frames.length; i++) {
      var f = frames[i];
      var own = false;
      try { own = isOwnFrame(f); } catch (e) { own = false; }
      if (!own) { keep.push(f); continue; }
      // 注意判据是 i === 0，不是 keep.length === 0：
      // 抛错点是**整个栈的第 0 帧**（V8 把抛错位置放在最前）。
      // 之前写成 keep.length === 0 会让"前面已经压了页面帧"的情况漏改，
      // 注入帧带着 nxsrc 原名漏出去（实测 run/probe2-fixed3.json 第 2 帧）。
      if (i === 0) keep.push(nativeThrowFrame(f));
      // i > 0 的注入帧（包装器层）直接丢弃：是实现细节，页面不该看见
    }
    return renderFrames(err, keep);
  }

  // nativeThrowFrame 把"抛错点那一帧"改成 V8 原生的样子。
  //
  // 只改位置：名字保留 V8 自己给的那个（Function.toString / Object.toString /
  // brandVia → 这个不是原生，见 renameBrandVia）。位置统一成 (<anonymous>)，
  // 因为内建 C++ 帧没有 JS 源码位置 —— 带 nxsrc 行号等于自报家门。
  function nativeThrowFrame(fr) {
    return {
      toString: function () {
        var t = '';
        try { t = String(fr); } catch (e) { t = ''; }
        // "at Function.toString (nxsrc-abc:577:33)" → "at Function.toString (<anonymous>)"
        t = t.replace(/\s*\(nxsrc-[0-9a-f]+[^)]*\)\s*/, ' (<anonymous>)');
        // brandVia 是我们自己的名字：V8 原生不会这么叫。换成访问器名，
        // 或（名字拿不到时）退回 "Illegal invocation" 的原生样式 "at <anonymous>"。
        t = t.replace(/at brandVia /, 'at <anonymous> ');
        return t;
      }
    };
  }

  // scrub 是在异常的**抛出点**调用的，此时调用栈里还没有页面帧 —— 流水线是
  //   页面 fn → 我们的替身 → 抛错
  // 所以"过滤掉自己的帧"之后剩下的最多只有一两层，有时是空的。
  // 空栈不是缺陷：原生在只有一层时也给 "Error: msg" 单行，形状合法。
  //
  // 另一个约束：scrub 自己也会被算进栈里（它是调用者），一并过滤掉即可 ——
  // 它的 URL 也是注入脚本，isOwnFrame 天然认得。
  function scrub(err) {
    try {
      if (!err || (typeof err !== 'object' && typeof err !== 'function')) return err;
      var d = null;
      try { d = Object.getOwnPropertyDescriptor(err, 'stack'); } catch (e) { d = null; }
      // 页面/别的库已经把它改成不可配置的数据属性 → 我们改不动，也说明它不是
      // V8 的惰性栈了，直接放行。
      if (d && d.configurable === false) return err;
      // 已经物化过（数据属性）就不再重复打扰 prepareStackTrace。
      if (d && 'value' in d) return err;
      Object.defineProperty(Error, 'prepareStackTrace', {
        value: filteredPrepare, writable: true, enumerable: false, configurable: true
      });
      var text = null;
      try { text = err.stack; } catch (e) { text = null; }
      if (HAD_PREPARE) {
        Object.defineProperty(Error, 'prepareStackTrace', {
          value: ORIG_PREPARE, writable: true, enumerable: false, configurable: true
        });
      } else {
        try { delete Error.prepareStackTrace; } catch (e) {}
      }
      // 物化后 V8 保持访问器形状（实测）；这里只在文本确实变了、且实例上
      // 已经有可配置的自有 stack 时才落成数据属性 —— 那条分支在 Chromium 150
      // 上不会走到，留着是为了某些"读过一次就转成数据属性"的引擎版本。
      if (typeof text === 'string') {
        var d2 = null;
        try { d2 = Object.getOwnPropertyDescriptor(err, 'stack'); } catch (e) { d2 = null; }
        if (d2 && 'value' in d2 && d2.value !== text && d2.configurable) {
          try {
            Object.defineProperty(err, 'stack', {
              value: text, writable: true, enumerable: false, configurable: true
            });
          } catch (e) {}
        }
      }
    } catch (e) {}
    return err;
  }

  // scrubThrow 是 throw 前的统一出口：先清污再把同一个 error 对象抛出去。
  // 保留原对象（不改 TypeError → Error、不改 message、不改 instanceof），
  // 否则页面 e instanceof TypeError 这类检查会当场翻车。
  function scrubThrow(err) {
    scrub(err);
    return err;
  }


  // =========================================================
  // 0b) 未捕获异常的归因清污（N1 的第二半）
  //
  // scrubThrow 管"页面自己 try/catch 到的那份栈"。但同一次抛错还会走另一条路：
  // 没被 catch 时，引擎把它变成 window.onerror 的 5 个参数 / ErrorEvent / 
  // unhandledrejection —— 这些对象的 filename/lineno/colno 由**抛出位置**决定，
  // 与 err.stack 是两套数据，改栈管不到它们。
  //
  // 实测（CLI detach，页面只写一行 setTimeout(()=>patch(...))）：
  //   window.onerror 第 2 参 = chrome-extension://<ID>/inject.js，第 3 参 = 109
  //   ErrorEvent.filename 同上
  // 也就是说：页面不需要读栈，光监听 onerror 就能拿到扩展 ID。
  //
  // 修法：document_start 最早注册一个 **capture** listener，在页面任何 listener
  // 之前把归因改成"页面自己的 URL"。三条实测约束：
  //   1. ErrorEvent 的 filename/lineno/colno 在原型上是访问器，但**实例可
  //      defineProperty 覆盖**（实测 own properties 只有 isTrusted，可写成功）；
  //   2. 页面之后注册的 listener 看到的是改写后的实例（同一对象，冒泡/捕获同一份）；
  //   3. window.onerror 的 5 个参数是引擎单独传的，与 event 对象无关 —— 只能在
  //      包装 onerror 时改（见 installOnErrorHook）。
  //
  // 归因换成什么：location.href（页面自己的 URL）+ 行的兜底 0。
  // 不编造具体行号：伪造一个假行号会让 devtools 的 sourcemap 对不上，
  // 而 0 在真实世界本来就表示"位置未知"（多脚本/跨源脚本都这么报）。
  function isOwnURL(u) {
    var s = String(u || '');
    if (s === '') return true;
    if (s.indexOf('chrome-extension://') === 0) return true;
    if (s.indexOf('/inject.js') >= 0) return true;
    if (s.indexOf('nxcore-') >= 0) return true;
    return false;
  }

  // 把一次错误的归因换成页面自己的位置。
  //
  // 注意：只有当归因**指向我们**时才改。页面自己的错误（file 是页面 URL）
  // 一个字都不动 —— 改了会让真 bug 的栈指错地方，那是更严重的问题。
  function retargetEvent(ev) {
    try {
      var file = '';
      try { file = ev.filename; } catch (e) { file = ''; }
      if (!isOwnURL(file)) return;
      var pageURL = '';
      try { pageURL = String(G.location.href || ''); } catch (e) { pageURL = ''; }
      if (!pageURL) pageURL = 'about:blank';
      try {
        Object.defineProperty(ev, 'filename', {
          value: pageURL, writable: false, enumerable: true, configurable: true
        });
      } catch (e) {}
      try {
        Object.defineProperty(ev, 'lineno', { value: 0, enumerable: true, configurable: true });
      } catch (e) {}
      try {
        Object.defineProperty(ev, 'colno', { value: 0, enumerable: true, configurable: true });
      } catch (e) {}
    } catch (e) {}
  }

  // installErrorRetarget 注册 capture listener + 包装 window.onerror。
  //
  // window.onerror 必须包装：它拿的是引擎单独传的 5 个参数，不是 event 对象。
  // 包装器本身要长得像原生（mkGetter/mkMethod 那套），否则
  // 'onerror' 的 descriptors 检查会命中。这里保持 **同一个** 访问器
  // （原生 get/set 代理到我们存的 handler），不换 descriptor 形状。
  function installErrorRetarget() {
    if (!HAS_DOM) return;
    // capture=true 且注册在 document_start：先于页面任何 listener 执行。
    // passive:true —— 我们只读/改 event 属性，不 preventDefault。
    try {
      G.addEventListener('error', retargetEvent, true);
    } catch (e) {}
    try {
      G.addEventListener('unhandledrejection', function (ev) {
        try {
          var reason = ev && ev.reason;
          if (!reason || typeof reason !== 'object') return;
          // 已物化（scrubThrow 过的）就不用再动；没物化的按同样规则清一次。
          scrub(reason);
        } catch (e) {}
      }, true);
    } catch (e) {}
  }

  // 包装 window.onerror：把第 2/3/4 参的"我们"归因换掉。
  //
  // 为什么不换 descriptor：window.onerror 在 Window 上是自有访问器
  // （get/set，enumerable:true，configurable:true，get.name='get onerror'），
  // 页面侧会检查这些。做法是**沿用原 getter/setter**，只在 setter 存的 handler
  // 外面包一层参数改写 —— descriptor 形状与 name 完全不变。
  function installOnErrorHook() {
    if (!HAS_DOM) return;
    var desc = null;
    try { desc = Object.getOwnPropertyDescriptor(G, 'onerror'); } catch (e) { desc = null; }
    if (!desc || typeof desc.get !== 'function' || typeof desc.set !== 'function') return;
    var origGet = desc.get;
    var origSet = desc.set;
    // 幂等：已经包过就直接返回（own property 上不能留标记，见 isOurPatch 注释）。
    var cur = null;
    try { cur = desc.get(); } catch (e) { cur = null; }
    if (cur && cur.__nxOnError) { return; }

    var stored = null;   // 页面设进来的**原始** handler（getter 原样返回它）
    function makeWrapped(fn) {
      if (typeof fn !== 'function') return fn;
      var wrapped = {
        onerror(msg, src, line, col, err) {
          // 保留引擎的 message 前缀（"Uncaught TypeError: ..."），只改位置。
          if (isOwnURL(src)) {
            var pageURL = '';
            try { pageURL = String(G.location.href || ''); } catch (e) { pageURL = ''; }
            return fn.call(this, msg, pageURL || 'about:blank', 0, 0, scrub(err));
          }
          return fn.call(this, msg, src, line, col, scrub(err));
        }
      }.onerror;
      // 形状对齐被包的 handler：name / length 跟用户那个一致（浏览器不改 handler 形状）。
      try { Object.defineProperty(wrapped, 'name', { value: fn.name, configurable: true }); } catch (e) {}
      try { Object.defineProperty(wrapped, 'length', { value: fn.length, configurable: true }); } catch (e) {}
      return wrapped;
    }
    // ## 关键：包装器必须真的进内核的 handler 槽
    //
    // 上一版只把包装器存在我们自己的变量里、没调原生 setter —— 结果内核的
    // onerror 槽是空的，页面设的 handler **永远不会被调用**（实测：只收到
    // addEventListener 那两路，onerror 一次都没进）。那会把依赖 onerror 的
    // 站点（Sentry 一类）直接弄坏，比泄漏严重。
    // 所以：原生 setter 收包装器（内核派发时调它），getter 返回**用户原函数**
    // （window.onerror === myFn 仍然成立，与原生语义一致）。
    var patchedGet = Object.getOwnPropertyDescriptor({
      get v() { return stored; }
    }, 'v').get;
    var patchedSet = Object.getOwnPropertyDescriptor({
      set v(fn) {
        stored = typeof fn === 'function' ? fn : fn;
        try {
          origSet.call(G, typeof fn === 'function' ? makeWrapped(fn) : fn);
        } catch (e) {}
      }
    }, 'v').set;
    // name 保持 'get onerror' / 'set onerror'（页面会读这两个）。
    try { Object.defineProperty(patchedGet, 'name', { value: 'get onerror', configurable: true }); } catch (e) {}
    try { Object.defineProperty(patchedSet, 'name', { value: 'set onerror', configurable: true }); } catch (e) {}
    try {
      Object.defineProperty(G, 'onerror', {
        get: patchedGet, set: patchedSet,
        enumerable: desc.enumerable, configurable: true
      });
    } catch (e) {}
    // 已经设过的 handler（document_start 时一般没有，但不能假设）：搬进存储并
    // 用包装器重新占住内核的槽。
    try {
      if (typeof cur === 'function') {
        stored = cur;
        origSet.call(G, makeWrapped(cur));
      }
    } catch (e) {}
  }

  function installToString() {
    // 必须是方法简写：function 字面量会自带 prototype，
    // Function.prototype.toString 自己就是 creepjs 的第一条探测目标
    // （searchLies(()=>Function,{target:['toString']})），带 prototype 等于
    // 一次性交出 'failed "prototype" in function' + 4 条同族 lie，
    // 而且 detectProxies 会被点亮，后面每个 API 再多 8 条 —— 392 就是这么滚出来的。
    var holder = {
      toString() {
        // 接收者必须可调用：原生 Function.prototype.toString 对
        // Object.create(fn)（无 [[Call]]）抛 TypeError。缺了这一步，
        // creepjs 的 'failed object toString error' 会对**每个**替身命中 ——
        // 它构造 Object.create(apiFunction).toString() 并期待抛 TypeError。
        // 56 条 corrupted 里 50 条是这个。
        if (typeof this !== 'function') {
          // ## 非法接收者：委托给原生抛错，不自己 new TypeError
          //
          // 委托给原生，V8 会按**接收者类型**给出正确的帧名（实测同一 V8）：
          //   Object.create(fn).toString()                → at Function.toString (<anonymous>)
          //   Object.create(new Proxy(fn,{})).toString()  → at Object.toString   (<anonymous>)
          // creepjs 的 failed object toString error 判据正是对这两条做正则匹配
          // （AT_FUNCTION / AT_OBJECT）。帧名对不上，每个替身 API 都会命中那条 lie，
          // 19 条 hash 全等 55e9b959 → 被判 puppeteer-extra（P3-2）。
          //
          // **必须再过一道 scrubThrow**：原生抛出的 TypeError 自己不会经过我们的
          // 清污，直接冒出去的话第 1 帧之后紧跟
          // "at Function.toString (nxsrc-xxx:577:33)"，扩展身份当场暴露
          // （实测 run/probe2-fixed3.json）。
          try {
            return nativeToString.call(this);
          } catch (e) {
            throw scrubThrow(e);
          }
        }
        if (fakeNatives.has(this)) return fakeNatives.get(this);
        // ---- 跨 realm 兜底（REALWORLD-TEST 上 197/197 corrupted 的唯一根因）----
        //
        // fakeNatives 是 **per-realm** 的 WeakMap。原生 toString 能对任何 realm 的函数
        //   scope.Function.prototype.toString.call(topRealmPatchedFn)
        // 拿不到本 realm 的 WeakMap 条目，于是返回包装函数源码
        //   "v() { return impl.apply(this, arguments); }"
        // → 每个被检查的 API 都命中 'failed toString' → 197 个 API 全 corrupted。
        //
        // 修法：认不出就用**源码特征**认。识别到是我们自己的模板，就按 name 现造
        // 原生文本（name 已经是正确值：getter 是 'get xxx'，方法是 'xxx'）。
        // 这不是"给任意函数洗白"——只有匹配 v(){} / get v(){} 模板的才会命中，
        // 而那个模板只有本脚本用。
        // 跨 realm 兜底（见 isOurPatch 的注释：为什么不能用 Symbol 注册表）
        if (isOurPatch(this)) {
          var nm0 = '';
          try { nm0 = this.name || ''; } catch (e) { nm0 = ''; }
          if (nm0) return 'function ' + nm0 + '() { [native code] }';
        }
        return nativeToString.call(this);
      }
    };
    var patched = markNative(holder.toString, 'toString', 0);
    try {
      Object.defineProperty(Function.prototype, 'toString', {
        value: patched, writable: true, enumerable: false, configurable: true
      });
    } catch (e) {}
  }

  // brand 是"接收者类型检查"：原生 getter/方法在错误接收者上抛 TypeError，
  // 我们的替身如果不抛，creepjs 的
  //   'failed illegal error'      → obj.prototype[name]  (对 getter 直接用原型当接收者)
  //   'failed call/apply interface error' → fn.call(proto)
  // 会命中；而 getter 不抛还会导致 proto[name] 直接返回值，走进
  //   'failed descriptor.value undefined'
  // 那条分支 —— 这就是改前 Navigator/Screen 共 17 个 getter 全部判 lie 的机制。
  //
  // 判据必须是**原生 getter 自己**，不能用 this instanceof Ctor：
  // 跨域/sandbox iframe 里构造器是另一个 realm 的，instanceof 会误判成非法接收者，
  // 把合法读值打成 undefined —— 那是比不检查更明显的破绽。
  function brandVia(origGetter, self) {
    try { origGetter.call(self); } catch (e) { throw scrubThrow(new TypeError('Illegal invocation')); }
  }

  // ## 为什么只有 getter 需要这个校验，方法不需要
  //
  // 原生 getter 在错误接收者上抛 TypeError；我们的 getter 若不抛，
  //   Object.getOwnPropertyDescriptor(Navigator.prototype,'webdriver').get.call({})
  // 会返回 CFG 值 —— creepjs 的 'failed illegal error' 与 'descriptor.value undefined'
  // 两条会同时命中（改前 17 个 getter 全中）。
  //
  // 方法不需要：creepjs 对方法的 interface 检查是
  //   new apiFunction() / apiFunction.call(proto) / apiFunction.apply(proto)
  // 三条"会不会抛 TypeError"。用方法简写造的替身 call/apply 正常、new 会抛
  // （没有 prototype），与原生一致；再额外用原函数试探反而会把绘图动作跑两遍
  // （fillText 画两次、readPixels 读两次），副作用可见。

  // defGetter 定义访问器属性。
  // getter 必须是访问器简写（name 天然是 'get xxx'，无 prototype），
  // 由调用方用 acc() 取出后传进来；这里只负责描述符形状。
  //
  // 原生 Screen/Navigator 上的这些访问器是 enumerable:true / configurable:true，
  // 与 defValue 的 enumerable:false 不同 —— 形状不一致本身也是破绽。
  function defGetter(obj, prop, getter) {
    try {
      Object.defineProperty(obj, prop, {
        get: getter, set: undefined, enumerable: true, configurable: true
      });
      return true;
    } catch (e) { return false; }
  }
  // defMethod 定义方法属性：原生平台方法全部是
  //   writable:true, enumerable:true, configurable:true
  // （实测 getImageData / getClientRects / Permissions.query 都是 ECV）。 
  function defMethod(obj, prop, fn) {
    try {
      Object.defineProperty(obj, prop, {
        value: fn, writable: true, enumerable: true, configurable: true
      });
      return true;
    } catch (e) { return false; }
  }
  // defValue 用于非枚举的全局成员（如 RTCPeerConnection / AudioContext 这类
  // 全局构造器，Chrome 150 实测 enumerable:false）。
  // 注意 matchMedia **不是**这一类：它是 window 上可枚举的方法，必须走 defMethod。
  // patchGetters 是访问器补丁的统一入口。
  //
  // 三件事一次做对，缺一条就是一批 lie：
  //  1. getter 由 mkGetter 造成原生形状（无 prototype、name='get xxx'、length=0）；
  //  2. 接收者校验复用**原生 getter**（brandVia）—— 这是 creepjs
  //     'failed descriptor.value undefined' 那一族唯一的解法；
  //  3. 描述符 enumerable:true / configurable:true，与原生的 Screen/Navigator 一致。
  function patchGetters(obj, values) {
    if (!obj) return;
    var props = Object.getOwnPropertyNames(values);
    for (var i = 0; i < props.length; i++) {
      var prop = props[i];
      var orig = null;
      try { orig = Object.getOwnPropertyDescriptor(obj, prop); } catch (e) {}
      var origGet = orig && typeof orig.get === 'function' ? orig.get : null;
      defGetter(obj, prop, mkGetter(prop, (function (p, og, fn) {
        return function () {
          if (og) brandVia(og, this);
          return fn();
        };
      })(prop, origGet, values[prop])));
    }
  }

  function defValue(obj, prop, value, name, arity) {
    try {
      if (typeof value === 'function') markNative(value, name || prop, arity);
      Object.defineProperty(obj, prop, {
        value: value, writable: true, enumerable: false, configurable: true
      });
      return true;
    } catch (e) { return false; }
  }

  // ---- 噪声内核：32 位定点哈希（Go 侧镜像见 hash.go）----
  //
  // 旧实现有一个致命 bug：稳定档（noise=false）时 index 参数被丢弃，
  // 只返回 ((seed>>>8)%1000/1000-0.5)*amp*0.5 的符号，于是全图每个像素拿到
  // 同一个 ±1 —— canvas hash 只有两种取值，指纹空间 = 2。
  //
  // 现在的语义：对每个 (seed, a, b, c) 三元组做定点混合，得到稳定的 32 位数。
  //  - 同 seed + 同三元组 → 恒定同值（可复现）
  //  - 不同 seed → 全图重新洗过，hash 极低概率碰撞
  //  - 同 seed 下相邻像素 → 输入差 1 位、输出完全无关（fmix32 雪崩）
  // 全程整数运算，不碰浮点，跨平台/跨会话可复现。
  function mix32(h) {
    h = (h ^ (h >>> 16)) | 0;
    h = Math.imul(h, 0x85ebca6b) | 0;
    h = (h ^ (h >>> 13)) | 0;
    h = Math.imul(h, 0xc2b2ae35) | 0;
    h = (h ^ (h >>> 16)) | 0;
    return h >>> 0;
  }
  function hash3(seed, a, b, c) {
    var h = seed | 0;
    h = Math.imul(h ^ (a | 0), 0x27d4eb2d) | 0;
    h = Math.imul(h ^ (b | 0), 0x165667b1) | 0;
    h = Math.imul(h ^ (c | 0), 0x1b873593) | 0;
    return mix32(h);
  }
  // 有效种子：抖动关 → 纯 seed（严格稳定）；抖动开 → seed 混会话盐（每次启动都不同）。
  var EFF = (CFG.canvasNoise && CFG.sessionSalt) ? (CFG.canvasSeed ^ CFG.sessionSalt) >>> 0 : (CFG.canvasSeed >>> 0);
  var AEFF = (CFG.canvasNoise && CFG.sessionSalt) ? (CFG.audioSeed ^ CFG.sessionSalt) >>> 0 : (CFG.audioSeed >>> 0);
  var REFF = (CFG.canvasNoise && CFG.sessionSalt) ? (CFG.rectsSeed ^ CFG.sessionSalt) >>> 0 : (CFG.rectsSeed >>> 0);
  var GEFF = (CFG.canvasNoise && CFG.sessionSalt) ? (CFG.canvasSeed ^ (CFG.sessionSalt * 33)) >>> 0 : (CFG.canvasSeed >>> 0);

  // 整数偏移 -2..+2：±1 为主，约 2.3% 取 ±2。符号与幅度取不同比特，
  // 避免"正偏移更可能是 1"这种可统计的偏差。
  function delta8(seed, a, b, c) {
    var u = hash3(seed, a, b, c);
    var sign = (u & 1) ? 1 : -1;
    var mag = ((u >>> 8) & 0xff) < 6 ? 2 : 1;
    return sign * mag;
  }
  // 浮点偏移（亚像素量用）：以 0 为中心，幅度 amp。
  function deltaF(seed, a, b, c, amp) {
    var u = hash3(seed, a, b, c);
    return (u / 4294967296 - 0.5) * amp;
  }
  // 字符串 → 32 位（FNV-1a）：measureText 要把"文本内容"当输入维度，
  // 只用长度会让同长度不同字符串拿到同一个 delta。
  function strHash(s) {
    var h = 0x811c9dc5 | 0;
    for (var i = 0; i < s.length; i++) {
      h = (h ^ s.charCodeAt(i)) | 0;
      h = Math.imul(h, 0x01000193) | 0;
    }
    return h >>> 0;
  }
  // 随机性的粒度 = **会话**，不是**绘制调用**。
  //
  // 旧实现有一个 readTick 计数器，canvasRandomSwitch=true 时每调一次 fillText /
  // fillRect 就 +1 并喂进噪声种子。后果是**同一页面内用完全相同的指令画两张
  // canvas 得到两个不同像素**——2026-12-06 复测在 sannysoft 上实测到
  // "Canvas1=-832828528 ≠ Canvas2=2108942047"（裸核 5 个全等），EFF 因此把
  // canvas 判成 randomized。一行「同一函数画两次比对」就能识破注入。
  //
  // 「跨会话不可关联」只需要**每次启动换一个新盐**（EFF = canvasSeed ^ sessionSalt，
  // 见下面的 EFF 定义），不需要每次绘制换相位。多跨这一层纯粹是破坏：
  // 它把「同一台机器同一张图」也一起否掉了，而那恰恰是所有 canvas 指纹的前提。
  //
  // 所以计数器删除，抖动档与稳定档的区别只剩「EFF 里掺不掺会话盐」。
  function clamp255(v) { return v < 0 ? 0 : (v > 255 ? 255 : v); }

  // =========================================================
  // 1) Screen：宽高 / 可用区 / 色深
  // 内核 --fingerprint-screen-width 未接线，这里必须补。
  // =========================================================
  function patchScreen() {
    if (!HAS_SCREEN) return;
    patchGetters(Screen.prototype, {
      width: function () { return CFG.screenWidth; },
      height: function () { return CFG.screenHeight; },
      availWidth: function () { return CFG.availWidth; },
      availHeight: function () { return CFG.availHeight; },
      colorDepth: function () { return CFG.colorDepth; },
      pixelDepth: function () { return CFG.pixelDepth; }
    });
    // devicePixelRatio / outer* 在 Chromium 里挂在 **window 实例** 上（实测各有自己的
    // 访问器描述符），Window.prototype 上没有。所以打点位置是 G。
    //
    // 在 worker 里给全局对象凭空加这些属性反而是指纹（WorkerGlobalScope 上不该有），
    // 所以只在 document 宿主里做。
    //
    // **innerWidth/innerHeight 刻意不 patch**（ACC P2-2）：
    // 窗口被内核按屏幕可用区等比缩小（--window-size=1064,664 而用户填 1280×800），
    // 一旦把 innerWidth 伪造成 1280，就会和 clientWidth（真实 1064）以及
    // matchMedia('(min-width:1280px)')(false) 三方打架。
    if (!HAS_DOM) return;
    patchGetters(G, {
      devicePixelRatio: function () { return CFG.devicePixelRatio; },
      outerWidth: function () { return CFG.outerWidth; },
      outerHeight: function () { return CFG.outerHeight; }
    });
    patchMatchMedia();
  }

  // =========================================================
  // 1b) matchMedia：必须与 screen.* 同源
  //
  // 矛盾实证（REALWORLD-TEST §4 #6 / creepjs 的 'failed matchMedia'）：
  //   screen.width = 1366（我们伪造的）
  //   matchMedia('(device-width: 1920px)').matches === true   ← 内核真实值
  //   matchMedia('(device-width: 1366px)').matches === false
  // 一条 CSS 查询就把伪造的 screen 打回原形，而且比不改 screen 更可疑。
  //
  // 修法：只重写 **device-width / device-height / device-aspect-ratio / resolution**
  // 这四类与"设备"有关的查询。min/max-width（视口宽度）**必须留给内核**：
  // 视口是真的，改它就会造出 window.innerWidth 与 matchMedia 矛盾 —— 那是新破绽。
  //
  // MediaQueryList 不能随手造个对象返回：原生是 MediaQueryList 实例，
  // 带 addEventListener/addListener/onchange，且 Object.prototype.toString 是
  // '[object MediaQueryList]'（creepjs 会在 css media 分区读这些）。
  // 所以拿一条真 MQL 当原型，用 Proxy 只拦截 matches/media 两个读数。
  function patchMatchMedia() {
    if (!HAS_DOM || typeof G.matchMedia !== 'function') return;
    var origMM = G.matchMedia;
    var DPR = CFG.devicePixelRatio || 1;
    var SW = CFG.screenWidth, SH = CFG.screenHeight;

    // 把 query 里的 device-* / resolution 数值改写成与 CFG 一致，再交给内核求值。
    // 这样"求值器"仍然是内核自己（保留所有真语义：方向、范围、and/or 组合）。
    function rewrite(q) {
      var out = String(q);
      var touched = false;
      // device-width / device-height：只改显式带 px 数值的比较
      out = out.replace(/\(\s*(min-|max-)?device-(width|height)\s*:\s*([\d.]+)\s*px\s*\)/gi,
        function (all, bound, dim, val) {
          var want = dim.toLowerCase() === 'width' ? SW : SH;
          var got = parseFloat(val);
          if (!isFinite(got)) return all;
          // **必须无条件改写**：内核里 device-width 的真值永远是宿主屏（1920 或 800），
          // 与我们伪造的 screen.width 无关。所以哪怕"文本数值恰好等于目标值"
          // 也不能交给内核求值 —— 真机是 800x600 时 (device-width:1920px) 会得 false，
          // 而我们的 screen.width 报 1920，两者直接矛盾。
          // 正确做法：全部翻成恒真/恒假查询，由我们自己决定真值。
          touched = true;
          var b = bound ? bound.toLowerCase() : '';
          var ok;
          if (!b) ok = (got === want);                       // 精确匹配
          else if (b === 'min-') ok = (want >= got);          // 目标 >= 阈值
          else ok = (want <= got);                            // max-：目标 <= 阈值
          return ok ? '(min-width:0px)' : '(min-width:99999px)';
        });
      // device-aspect-ratio: W/H
      out = out.replace(/\(\s*(min-|max-)?device-aspect-ratio\s*:\s*([\d.]+)\s*\/\s*([\d.]+)\s*\)/gi,
        function (all, bound, a, b) {
          var want = SW / SH;
          var got = parseFloat(a) / parseFloat(b);
          if (!isFinite(got)) return all;
          touched = true;
          var bb = bound ? bound.toLowerCase() : '';
          var ok;
          if (!bb) ok = (Math.abs(got - want) < 1e-6);
          else if (bb === 'min-') ok = (want >= got - 1e-9);
          else ok = (want <= got + 1e-9);
          return ok ? '(min-width:0px)' : '(min-width:99999px)';
        });
      // resolution: dppx / dpi / dpcm —— 必须跟 devicePixelRatio 对齐，
      // 否则 creepjs 的 'lied dpr' 直接亮。
      out = out.replace(/\(\s*(min-|max-)?resolution\s*:\s*([\d.]+)\s*(dppx|dpi|dpcm)\s*\)/gi,
        function (all, bound, val, unit) {
          var got = parseFloat(val);
          if (!isFinite(got)) return all;
          var u = unit.toLowerCase();
          var gotDppx = u === 'dppx' ? got : (u === 'dpi' ? got / 96 : got * 2.54 / 96);
          touched = true;
          var rb = bound ? bound.toLowerCase() : '';
          var ok;
          if (!rb) ok = (Math.abs(gotDppx - DPR) < 1e-6);
          else if (rb === 'min-') ok = (DPR >= gotDppx - 1e-9);
          else ok = (DPR <= gotDppx + 1e-9);
          return ok ? '(min-width:0px)' : '(min-width:99999px)';
        });
      // device-posture / display-mode 等不碰：与屏幕尺寸无关，改了反而自相矛盾。
      return { q: out, touched: touched };
    }

    var fn = mkMethod('matchMedia', 1, function (query) {
      var r = rewrite(query);
      if (!r.touched) return origMM.call(G, query);
      var mql = origMM.call(G, r.q);
      // Proxy 让 media 报回原始 query（否则页面读 mql.media 会看到我们改写后的串，
      // 那是自曝）；matches 用改写后的求值结果。
      try {
        return new Proxy(mql, {
          get: function (t, k, recv) {
            if (k === 'media') return String(query);
            var v = Reflect.get(t, k);
            return typeof v === 'function' ? v.bind(t) : v;
          }
        });
      } catch (e) { return mql; }
    });
    // matchMedia 在原生是 window 的一个**可枚举**方法（Chrome 150 实测
    // window.matchMedia 描述符 writable:true/enumerable:true/configurable:true，
    // Object.getOwnPropertyDescriptor(window,'matchMedia') 有自有属性；
    // 只有 RTCPeerConnection / AudioContext 那类全局构造器才是 enumerable:false）。
    // 这里必须走 defMethod（enumerable:true），用 defValue 会被
    // Object.getOwnPropertyDescriptor 一眼识破（detectprobe 的 descriptors.shape 红项）。
    defMethod(G, 'matchMedia', fn);
  }

  // =========================================================
  // 2) Navigator：platform / UA / vendor / 核数 / 内存 / 语言 / webdriver
  //
  // 宿主差异：document 里是 Navigator.prototype；worker 里没有 Navigator
  // 构造器（CC 里是 WorkerNavigator，且很多构建不暴露到全局），
  // 所以这里取 **navigator 实例的原型** 而不是全局构造器 —— 两者在 window
  // 下是同一个对象，在 worker 下也成立，且不依赖构造器是否可枚举。
  // =========================================================
  function patchNavigator() {
    var nav = G.navigator;
    if (!nav) return;
    // worker 里没有 Navigator 构造器，取实例原型即可（window 下两者同一对象）。
    var N = Object.getPrototypeOf(nav) || nav;
    // 语言按 **窗口声明值** 派生的 CFG.languages，且必须是同一个数组的拷贝：
    // 每次返回新数组会让 navigator.languages === navigator.languages 变 false，
    // 原生是恒等（同一个冻结数组），这条也是 creepjs 的判据。
    var LANGS = Object.freeze(CFG.languages.slice());
    patchGetters(N, {
      platform: function () { return CFG.platform; },
      userAgent: function () { return CFG.userAgent; },
      appVersion: function () { return CFG.appVersion; },
      vendor: function () { return CFG.vendor; },
      hardwareConcurrency: function () { return CFG.hardwareConcurrency; },
      deviceMemory: function () { return CFG.deviceMemory; },
      maxTouchPoints: function () { return CFG.maxTouchPoints; },
      // navigator.webdriver：JS 层返回 false 只是"说"，内核的自动化标志还在
      // （REALWORLD-TEST §4 #15 / creepjs webDriverIsOn:true）。
      // 根治在启动参数侧删 --enable-automation（kernel/args.go），这里只是兜底。
      webdriver: function () { return false; },
      languages: function () { return LANGS; },
      language: function () { return CFG.language; },
      doNotTrack: function () { return null; }
    });
    // plugins 刻意不动：原生 PluginArray 的形状（length=5、PDF 插件）比伪造的好，
    // 改它反而触发 creepjs 的 getPluginLies（missing mimetype / invalid mimetype）。
  }

  // =========================================================
  // 3) Intl / Date：时区必须双改
  // 只改 Intl 不改 Date，或反过来，都会被 getTimezoneOffset 交叉验证识破。
  //
  // offset 的来历（这是整套时区注入最容易错的一处）：
  //  ・Go 的 Zone() 给"当地相对 UTC 的秒偏移"（东八区 +28800），
  //  ・JS 的 getTimezoneOffset() 给"(UTC - 当地)/60 分钟"（东八区 -480），
  //    两者数值反号、单位差 60。CFG.timezoneOffset 已经是 JS 语义，直接用，不要再翻。
  //
  // 为什么优先用 Intl 现算而不是信 CFG.timezoneOffset：
  //   内核的 --timezone flag 会把进程时区改成目标时区，Intl 也跟着走，
  //   于是 "new Date().toLocaleString('en-US',{timeZone: target})" 能给出
  //   包含 DST 的真实偏移。硬编码表 + "美国时区 3-10 月减一小时"的经验规则
  //   不但覆盖不全（南半球 DST 正好相反），而且把 Asia/Bangkok 这类无 DST 时区也搞错。
  function intlOffsetMinutes(tz) {
    try {
      // 用 Date.UTC 构造"墙上时间"再反解：这是无依赖的标准做法。
      var dtf = new Intl.DateTimeFormat('en-US', {
        timeZone: tz, hour12: false,
        year: 'numeric', month: '2-digit', day: '2-digit',
        hour: '2-digit', minute: '2-digit', second: '2-digit'
      });
      var parts = dtf.formatToParts(new Date());
      var o = {};
      for (var i = 0; i < parts.length; i++) o[parts[i].type] = parts[i].value;
      var asUTC = Date.UTC(
        parseInt(o.year, 10), parseInt(o.month, 10) - 1, parseInt(o.day, 10),
        parseInt(o.hour, 10) % 24, parseInt(o.minute, 10), parseInt(o.second, 10)
      );
      // 当地墙上时间 - 真实 UTC = 偏移（东八区得 +28800s）；JS 语义要取负再除 60。
      return -Math.round((asUTC - Date.now()) / 60000);
    } catch (e) { return null; }
  }

  function patchTimezone() {
    // =========================================================
    // 只改 timeZone，**刻意不碰 locale**（REALWORLD-TEST-2 P0-1 的正确修法）
    //
    // 旧实现无条件写 r.locale = CFG.language，由此产生两个问题：
    //
    //  1. 显式传参被打穿：页面写 new Intl.DateTimeFormat('ja-JP')，原生该返回
    //     ja-JP，旧实现一律改报 de-DE。真机上这两者永远一致，改了就是自曝。
    //  2. 与 Worker 不一致：Worker 内的注入走的是另一条路径（CDP 或扩展对
    //     dedicated worker 的覆盖不确定），P0-1 修好后主线程报「de-DE」而
    //     Worker 报 ICU 原生的「de」—— 而真机上两者必然相同。
    //
    // 更重要的是：**ICU 报 de 本来就是对的**。实测裸内核（无任何注入）：
    //
    //   --lang=de-DE → navigator.language="de-DE"，但
    //                   Intl.DateTimeFormat().resolvedOptions().locale="de"
    //   显式 new Intl.DateTimeFormat('ja-JP') → "ja-JP"   ← 显式值原样返回
    //
    // 也就是说真实 Chrome 的 navigator.language 与 Intl 默认 locale **本来就
    // 不是同一个字符串形状**（前者带地区、后者是 ICU 裁剪过的 tag）。
    // 想"补成 de-DE"是把真实行为改成了假行为。
    //
    // P0-1 的真正病根在进程环境（LANGUAGE=zh_CN 压过 --lang），
    // 已由 kernel.Env 三写 LANG/LANGUAGE/LC_ALL 修掉（见 args.go 长注释）。
    // ICU 一旦读对，locale / 日期格式 / Collator / Worker 全部自动正确，
    // 这里不需要、也不应该在 JS 层再补一刀。
    try {
      var DTF = Intl.DateTimeFormat;
      var origResolved = DTF.prototype.resolvedOptions;
      var patchedResolved = mkMethod('resolvedOptions', 0, function () {
        var r = origResolved.call(this);
        try { r.timeZone = CFG.timezone; } catch (e) {}
        return r;
      });
      // resolvedOptions 在原生是 enumerable:false / configurable:true（实测 -CV），
      // 所以走 defValue 而不是 defMethod。
      defValue(DTF.prototype, 'resolvedOptions', patchedResolved, 'resolvedOptions', 0);
    } catch (e) {}

    // 时区认不出来时（CFG.timezoneInvalid 非空）：宁可一个 hook 都不打，
    // 也不给出"offset=0 但 toString 说 GMT+0700"这种自相矛盾的组合 ——
    // 那个组合本身就是比不伪装更强的检测信号。
    if (CFG.timezoneInvalid) return;

    // 运行期解析一次并缓存：Intl 每次 new 有成本，而 DST 在一秒内不会翻转。
    var OFF = null;
    var OFF_AT = 0;
    function offsetNow() {
      var now = Date.now();
      if (OFF === null || Math.abs(now - OFF_AT) > 60000) {
        var v = intlOffsetMinutes(CFG.timezone);
        if (v === null || isNaN(v)) {
          v = CFG.timezoneOffset; // 内核没带对时区时的兜底（Go 侧已用真实库算过）
        }
        OFF = v; OFF_AT = now;
      }
      return OFF;
    }
    // 按"被查询的那个时刻"算偏移：new Date('2026-01-15').getTimezoneOffset()
    // 与 7 月必须给出不同答案（DST），否则历史时间轴一测就露。
    function offsetAt(ts) {
      var d = new Date(ts);
      var asUTC = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(),
                           d.getHours(), d.getMinutes(), d.getSeconds());
      // 页面本地时间就是"目标时区的墙上时间"（内核已改），所以
      // 墙上时间 - 真实 UTC 就是当前 epoch 下的偏移；再取 JS 语义。
      return -Math.round((asUTC - ts) / 60000);
    }

    var origOffset = Date.prototype.getTimezoneOffset;
    var patchedOffset = mkMethod('getTimezoneOffset', 0, function () {
      // 接收者必须是 Date：Date.prototype.getTime 在非 Date 上抛 TypeError，
      // 这一句本身就完成了品牌校验（且不会重复执行有副作用的工作）。
      var ts = Date.prototype.getTime.call(this);
      if (isNaN(ts)) return offsetNow();
      var v = offsetAt(ts);
      // 极端情况（ts 与墙上时间差超过 26 小时）说明内核时区没生效，
      // 退回 Go 侧算好的固定值，至少与 Intl 报的时区名自洽。
      if (Math.abs(v) > 26 * 60) return offsetNow();
      return v;
    });
    // Date.prototype 上的这几个是 enumerable:false（实测 -CV）。
    defValue(Date.prototype, 'getTimezoneOffset', patchedOffset, 'getTimezoneOffset', 0);

    // toString / toTimeString / toLocaleString 的 GMT 串必须与 getTimezoneOffset 同源，
    // 否则就是 P0-2 里那个"offset=0 却说 GMT+0700"的自相矛盾。这里统一重写尾巴。
    function gmtString(offMin) {
      var sign = offMin <= 0 ? '+' : '-'; // JS: 东八区 -480 → GMT+0800
      var a = Math.abs(offMin);
      var hh = Math.floor(a / 60), mm = a % 60;
      function p2(n) { return (n < 10 ? '0' : '') + n; }
      return 'GMT' + sign + p2(hh) + p2(mm);
    }
    function tzLongName(tz) {
      try {
        var parts = String(tz).split('/');
        return parts.length > 1 ? parts[1].replace(/_/g, ' ') : String(tz);
      } catch (e) { return String(tz); }
    }
    function rewriteTZ(s, offMin) {
      try {
        var gmt = gmtString(offMin);
        var name = tzLongName(CFG.timezone);
        // 把 "GMT+0700 (中南半岛时间)" 整段换掉；括号里的内容各平台不同，必须全替换。
        return s.replace(/\b(GMT|UTC)[+-]\d{2}:?\d{2}\b(\s*\([^)]*\))?/, gmt + ' (' + name + ')');
      } catch (e) { return s; }
    }

    var origToString = Date.prototype.toString;
    var patchedToString = mkMethod('toString', 0, function () {
      var s = origToString.call(this);
      try { return rewriteTZ(s, offsetAt(Date.prototype.getTime.call(this))); } catch (e) { return s; }
    });
    defValue(Date.prototype, 'toString', patchedToString, 'toString', 0);

    var origTZName = Date.prototype.toTimeString;
    var patchedTZName = mkMethod('toTimeString', 0, function () {
      var s = origTZName.call(this);
      try { return rewriteTZ(s, offsetAt(Date.prototype.getTime.call(this))); } catch (e) { return s; }
    });
    defValue(Date.prototype, 'toTimeString', patchedTZName, 'toTimeString', 0);
  }

  // =========================================================
  // 4) Canvas：图像数据 + 文字度量
  //
  // 噪声必须是 **像素级确定性伪随机**，不是"全图同一个 ±1 平移"：
  //   对每个 (x, y, channel) 三元组算 hash3(EFF, x, y, c) → -2..+2 的整数偏移。
  //   - 同 seed + 同像素 → 恒定（canvasRandomSwitch=false 时可复现）
  //   - 不同 seed → 整幅图重新洗过（hash 碰撞概率极低）
  //   - 同 seed 下相邻像素 → 完全不相关（fmix32 雪崩，不是平移）
  // 抖动开（canvasRandomSwitch=true）时 EFF 里混入**会话盐**（每次启动换一次）。
  // 同一会话内 EFF 恒定 → 同一指令画两次逐位相同；换会话 EFF 变 → 不可关联。
  // （旧实现在这里再叠一个 readTick，导致同一页内两次绘制都不同 —— 已删。）
  // =========================================================
  function patchCanvas() {
    // 三个宿主三种 2D 上下文构造器：
    //   document      → CanvasRenderingContext2D
    //   worker        → OffscreenCanvasRenderingContext2D（**必须也打**，
    //                   否则 new OffscreenCanvas().getContext('2d') 读到真机像素，
    //                   worker 里的指纹采集直接绕开整套伪装）
    //   OOPIF iframe  → 同 document
    function patchCtx2D(Ctx, tag) {
      if (!Ctx || !Ctx.prototype) return;

      // ---- getImageData：**不再逐像素加噪声**（REALWORLD-TEST §4 #4 的根因）----
      //
      // 旧实现给每个像素的 RGB 加 ±1/±2，只有 alpha 跳过。后果三连：
      //  1. sannysoft 的 TRANSPARENT_PIXEL：clearRect 后 alpha=0 的像素 RGB 仍被改，
      //     裸内核读 [0,0,0,0]、我们读 [0,1,1,0] → 站点直接判定"像素被改"；
      //  2. creepjs 的 pixel data modified：它 clearRect 后读 8×8 求 max，非零即判 lie；
      //  3. 所有纯色区域（全黑/全白）被引入可统计的 ±1 抖动，取平均就能反解出噪声。
      //
      // 结论：**读路径一个像素都不许动**。指纹差异必须来自"画出来的东西本来不同"
      // （见 patchPaint 的 seed 驱动字形/几何扰动），而不是"读出来的东西被动过"。
      //
      // 保留 getImageData 的包装只为一件事：把接收者校验补上（原生在非 ctx 上抛
      // TypeError，缺了会吃 3 条 interface error lie），以及把 img 原样返回。
      var origGetImageData = Ctx.prototype.getImageData;
      if (typeof origGetImageData === 'function') {
        var patchedGetImageData = function (sx, sy, sw, sh) {
          return origGetImageData.apply(this, arguments);
        };
        defMethod(Ctx.prototype, 'getImageData', mkMethod('getImageData', 4, patchedGetImageData));
      }

      // ---- measureText：不要改返回值（creepjs 的 metric noise detected）----
      //
      // creepjs 的判据：context.measureText('') 的 6 个包围盒字段里任何一个非整数
      // 就判 'metric noise detected'。我们旧实现给 width 加 ±0.01 的浮点 delta —
      // 空串的 width 原本是整数 0，加完变成 0.007，一条命中。
      //
      // 字体差异的正确来源是"字体不同"（fpgen 的 font 表 + 宿主字体集合过滤），
      // 不是给同一套字体加小数噪声。这里只补接收者校验。
      var origMeasureText = Ctx.prototype.measureText;
      if (typeof origMeasureText === 'function') {
        var patchedMeasureText = function (text) {
          return origMeasureText.apply(this, arguments);
        };
        defMethod(Ctx.prototype, 'measureText', mkMethod('measureText', 1, patchedMeasureText));
      }

      // ---- 绘制层扰动：让"画出来的图"本身因 seed 而异 ----
      //
      // 这是替代像素噪声的正解：改**输入**（字形锚点的亚像素位置），让渲染器
      // 真的画出不同的抗锯齿边缘。读回来的是真实渲染结果，没有任何"被改过"的痕迹，
      // 但不同 seed 的 canvas hash 天然不同。
      //
      // ## 幅度必须实测（这里踩过一次坑）
      //
      // 最初用 ±0.05 * 0.5 的幅度，实测在 220×30 的 BL 画布上 **6 个 seed 画出
      // 完全相同的图** —— 因为 0.019px 落在栅格化步长以下，被直接舍掉了。
      // 扫出来的实际灵敏度（Chromium 150，DPR=1，220×30 文本）：
      //   x 方向 ≥0.02px 开始改变输出，0.1~0.5px 之间 10 个取值 10/10 互异；
      //   y 方向要到 ≥0.5px 才变（字形基线对齐到整像素，抗锯齿只看整数行）。
      // 取 x∈±0.4px、y∈±0.8px：上限比最小可见量（0.02px）大一个数量级，
      // 保证 32 位 seed 的不同取值都能落到不同栅格相位上；同时仍远小于 1px，
      // 肉眼与原图无差别，且不会让文本错位到能量出"被平移"的程度。
      function jitterAnchor(method, arity, ampX, ampY) {
        var orig = Ctx.prototype[method];
        if (typeof orig !== 'function') return;
        var patched = function () {
          var args = arguments;
          try {
            // ---- 字号微调：canvas 指纹的**真正**区分维度 ----
            //
            // 实测（Chromium 150，220×30 BL 画布，200 个 seed）：
            //   只给 x 加亚像素偏移        → 52/200 互异（碰撞率 74%）
            //   x + y 亚像素偏移           → 108/200 互异（碰撞率 46%）
            //   x + y + 字号 ×[0.98,1.02]  → 200/200 互异（碰撞率 0%）
            //
            // 原因：亚像素偏移最终被栅格化到有限相位上（有效相位约 20 个），
            // 而字号改变会**真正改变字形轮廓**，抗锯齿输出是连续变化的。
            // 只靠平移永远不可能让 N 个环境两两不同（6 个环境撞车就是这个原因）。
            //
            // 幅度 ±2%：14px → 13.72~14.28px，肉眼不可见，不影响任何真实排版
            // 判断，但足以让每个 seed 落到不同的字形渲染上。
            //
            // ## 随机性粒度 = 会话，不是绘制调用（2026-12-06 复测 N1 的修法）
            //
            // 旧实现在这里 var fst = CFG.canvasNoise ? tick() : 0 （原写法），每调一次
            // fillText 就换一个字号 → 同一页内同一指令画两次必然两个结果。这正是
            // sannysoft Canvas1=-832828528 ≠ Canvas2=2108942047（裸核 5 个全等）
            // 与 EFF randomized 的唯一来源。
            //
            // 现在字号缩放的输入只有 (EFF, 用户设定的 font 字符串)。EFF 在抖动档下
            // 已经混了**会话盐**（每次启动换一次，见 EFF 定义），所以：
            //   同会话 + 同 font + 同 seed → 同一字号（逐位可复现）
            //   换会话（换盐）            → 另一套字号（跨会话不可关联）
            // 稳定档（canvasRandomSwitch=false）EFF 就是纯 seed → 跨重启恒定。
            //
            // ## 顺带修掉一个同源缺陷：字号不许写回 this.font
            //
            // 旧代码直接 this.font = ... 。同一个 ctx 连画两次时，第二次读到的是
            // 「已被乘过 fsScale 的字号」，再乘一次 —— 即使把 tick 归零，漂移仍会
            // 累积（14px → 13.72 → 13.45 → …）。而且画完后页面读 ctx.font 会拿到
            // 13.872px，那本身就是一条"这台机器字号被改过"的破绽。
            // 改成 save/restore：绘制期间临时改，画完立即还原。
            var curFont = String(this.font || '');
            var fsScale = 1 + deltaF(EFF, strHash(curFont), 33, 0, 0.04);
            var newFont = curFont;
            if (isFinite(fsScale) && fsScale > 0.5 && fsScale < 2) {
              // 只处理 "Npx ..." 形式（canvas font 的常规写法），其余原样保留。
              var m = /^(\s*)([\d.]+)px(.*)$/.exec(curFont);
              if (m) {
                var npx = parseFloat(m[2]);
                if (isFinite(npx) && npx > 0) {
                  newFont = m[1] + (npx * fsScale).toFixed(3) + 'px' + m[3];
                }
              }
            }
            var hasXY = args.length >= 3 &&
              typeof args[1] === 'number' && typeof args[2] === 'number';
            var dx = 0, dy = 0;
            if (hasXY) {
              // 偏移的输入维度 = (字形内容哈希, 方法)，**不含调用序号** ——
              // 同文本每次绘制落同一相位。
              var key = 0;
              if (typeof args[0] === 'string') key = strHash(args[0]);
              else if (typeof args[0] === 'number') key = (args[0] * 1000) | 0;
              var methodSalt = method === 'fillText' ? 21 : (method === 'strokeText' ? 22 : 23);
              dx = deltaF(EFF, key, methodSalt, 0, ampX);
              dy = deltaF(EFF, key, methodSalt, 1, ampY);
            }
            if (hasXY || newFont !== curFont) {
              this.save();
              try {
                if (newFont !== curFont) this.font = newFont;
                if (hasXY) {
                  args = Array.prototype.slice.call(args);
                  args[1] = args[1] + dx;
                  args[2] = args[2] + dy;
                }
                return orig.apply(this, args);
              } finally { this.restore(); }
            }
          } catch (e) { args = arguments; }
          return orig.apply(this, args);
        };
        defMethod(Ctx.prototype, method, mkMethod(method, arity, patched));
      }
      // fillText(text,x,y,maxWidth) / strokeText 同形，x/y 在 [1]/[2]。
      jitterAnchor('fillText', 4, 0.4, 0.8);
      jitterAnchor('strokeText', 4, 0.4, 0.8);

      // ---- fillRect：几何级亚像素扰动（FINAL-SIGNOFF P1 的第二支）----
      //
      // 只抖文字不够：fillRect 是"画纯色块再取像素"这一类探针的**唯一**绘制
      // 入口（包括本项目的 verify 自己、以及大量真实指纹脚本）。只抖文字意味着
      // "这台机器画矩形的结果完全确定"——那本身就是一个稳定指纹位。
      //
      // ## 为什么是几何而不是逐像素加噪
      //
      // 逐像素 ±1 会踩三条已知的雷（见上面 getImageData 的注释）：透明像素被改、
      // creepjs 的 'pixel data modified'、纯色区域取平均可反解噪声。
      // 几何扰动改的是**渲染输入**：把矩形边缘挪到亚像素相位上，让栅格器自己
      // 画出不同的抗锯齿边缘。读回来的仍是真实渲染结果，没有任何"被改过"的痕迹。
      // 大块纯色区域的**内部**像素仍然逐位等于原色（只有 ≤1px 的边缘列受影响），
      // 所以"画纯色块取中心像素"的检测面完全不受影响。
      //
      // ## 为什么必须放过小矩形
      //
      // 1×1 / 2×2 的矩形是**逐格取色**的探针：creepjs 的 getPixelMods 用 8×8 个
      // 1×1 格子比对"输入色 vs 读回色"，它的低熵图用 2×2 + 1×1 验证渲染路径。
      // 任何亚像素位移都会让这些格子的读回值偏离输入色 → 直接命中
      // 'pixel data modified'。所以阈值取 w≥8 且 h≥8：低于它一律原样透传。
      //
      // 种子与文字路径同源（同一个 hash3/deltaF + EFF），但 salt 独立（41/42），
      // 两条路径的相位互不相关 —— 否则"文字抖动量"泄露"矩形抖动量"。
      function jitterRect(arity) {
        var orig = Ctx.prototype.fillRect;
        if (typeof orig !== 'function') return;
        var patched = function (x, y, w, h) {
          var args = arguments;
          try {
            if (args.length >= 4 &&
                typeof args[0] === 'number' && typeof args[1] === 'number' &&
                typeof args[2] === 'number' && typeof args[3] === 'number' &&
                args[2] >= 8 && args[3] >= 8) {
              // 几何哈希当 key：同一尺寸重复绘制落同一相位（会话内可复现），
              // 换会话时 EFF 变 → 相位变（不可关联）。**不叠调用计数** ——
              // 旧实现叠了 tick，导致同一页内同一 fillRect 连画两次像素不同。
              // 用尺寸而不是坐标，是因为坐标在同一张图里天然分散，已经足够区分。
              var key = ((args[2] * 7919) ^ (args[3] * 104729)) | 0;
              var dx = deltaF(EFF, key, 41, 0, 0.5);
              var dy = deltaF(EFF, key, 41, 1, 0.5);
              var dw = deltaF(EFF, key, 42, 0, 0.5);
              var dh = deltaF(EFF, key, 42, 1, 0.5);
              args = Array.prototype.slice.call(args);
              args[0] = args[0] + dx;
              args[1] = args[1] + dy;
              // 宽高按同一幅度收缩/扩张；夹到 0.5 以上保证矩形不退化成线。
              args[2] = Math.max(0.5, args[2] + dw);
              args[3] = Math.max(0.5, args[3] + dh);
            }
          } catch (e) { args = arguments; }
          return orig.apply(this, args);
        };
        defMethod(Ctx.prototype, 'fillRect', mkMethod('fillRect', arity, patched));
      }
      jitterRect(4);
      void tag;
    }

    // 两个 2D 上下文构造器都必须打：
    //   document 宿主 → CanvasRenderingContext2D
    //   worker 宿主   → OffscreenCanvasRenderingContext2D（不打就会被
    //                   new OffscreenCanvas().getContext('2d') 绕开整套伪装）
    // 漏掉这两行会让整段 canvas 补丁变成死代码 —— 之前就是这么丢掉过一次，
    // 症状是"补丁里所有 canvas 函数都在，但页面拿到的仍是原生引用"。
    try { if (G.CanvasRenderingContext2D) patchCtx2D(G.CanvasRenderingContext2D, 'dom'); } catch (e) {}
    try { if (G.OffscreenCanvasRenderingContext2D) patchCtx2D(G.OffscreenCanvasRenderingContext2D, 'offscreen'); } catch (e) {}

    // ---- toDataURL / toBlob / convertToBlob ----
    //
    // 旧实现把它们改成"先在离屏副本人为加噪再序列化"。三个问题：
    //  1. 副本与 canvas 本身不同步 —— 页面先 toDataURL 再 getImageData 会看到两份
    //     不同数据，这是硬矛盾（比指纹撞车更致命）；
    //  2. noisedCopy 同样在 alpha=0 的像素上加 RGB 偏移 —— 与 sannysoft 那条同源；
    //  3. 副本每次调用都新建 canvas + 全图逐像素遍历，大画布上是明显卡顿，
    //     "序列化变慢"本身就是可测的篡改信号。
    //
    // 现在序列化路径**完全不改像素**：绘制期的扰动（见 jitterArgs）已经让不同
    // seed 画出不同的图，序列化只是把真实画布编码出去。这里只补接收者校验与原生形态。
    if (typeof HTMLCanvasElement !== 'undefined') {
      var origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      if (typeof origToDataURL === 'function') {
        var patchedToDataURL = function () {
          return origToDataURL.apply(this, arguments);
        };
        defMethod(HTMLCanvasElement.prototype, 'toDataURL',
          mkMethod('toDataURL', 0, patchedToDataURL));
      }

      var origToBlob = HTMLCanvasElement.prototype.toBlob;
      if (typeof origToBlob === 'function') {
        var patchedToBlob = function (cb) {
          return origToBlob.apply(this, arguments);
        };
        defMethod(HTMLCanvasElement.prototype, 'toBlob',
          mkMethod('toBlob', 1, patchedToBlob));
      }
    }

    // worker / OffscreenCanvas 侧同理。
    if (typeof OffscreenCanvas !== 'undefined') {
      var origConvert = OffscreenCanvas.prototype.convertToBlob;
      if (typeof origConvert === 'function') {
        var patchedConvert = function () {
          return origConvert.apply(this, arguments);
        };
        defMethod(OffscreenCanvas.prototype, 'convertToBlob',
          mkMethod('convertToBlob', 0, patchedConvert));
      }
    }
  }

  // =========================================================
  // 5) WebGL / WebGL2：vendor + renderer + 扩展 + 像素
  // 内核 150 已删除 --fingerprint-gpu-renderer，这里必须补。
  // 只换 renderer 不换 vendor 会被 cross-check 打死，两者成对改。
  // =========================================================
  function patchWebGL() {
    if (!CFG.webglOn) return;
    if (typeof WebGLRenderingContext === "undefined" && typeof WebGL2RenderingContext === "undefined") return;
    var UNMASKED_VENDOR = 37445;
    var UNMASKED_RENDERER = 37446;

    function patchCtx(Ctor) {
      if (!Ctor) return;

      var origGetParameter = Ctor.prototype.getParameter;
      if (typeof origGetParameter === 'function') {
        defMethod(Ctor.prototype, 'getParameter', mkMethod('getParameter', 1,
          function (pname) {
            // 只拦两个 UNMASKED_*；其余参数交给内核。
            // 这里刻意**不伪造 MAX_* 参数**：REALWORLD-TEST §4 #8 实测
            //   UNMASKED_RENDERER=AMD RX 6600 而 MAX_FRAGMENT_UNIFORM_VECTORS=1024
            //   （该卡真值 4096）、MAX_VIEWPORT_DIMS=[32767,32767]（真值 16384）
            // 是"型号串与参数表不属于同一张卡"，比不换 renderer 更容易被抓。
            // 参数表的正确做法是按 GPU 型号查真值表（遗留项，见交付说明）。
            if (pname === UNMASKED_VENDOR) return CFG.gpuVendor;
            if (pname === UNMASKED_RENDERER) return CFG.gpuRenderer;
            return origGetParameter.apply(this, arguments);
          }));
      }

      var origGetExt = Ctor.prototype.getSupportedExtensions;
      if (typeof origGetExt === 'function') {
        defMethod(Ctor.prototype, 'getSupportedExtensions', mkMethod('getSupportedExtensions', 0,
          function () {
            var list = origGetExt.apply(this, arguments);
            try {
              // 真机在有 GPU 时本来就有这个扩展；没列出它却能在 getExtension 拿到
              // 才是矛盾。内核已把它从支持列表里移除（uglified），所以补回去。
              if (list && typeof list.indexOf === 'function' &&
                  list.indexOf('WEBGL_debug_renderer_info') < 0) {
                list = list.concat(['WEBGL_debug_renderer_info']);
              }
            } catch (e) {}
            return list;
          }));
      }

      var origGetExtFn = Ctor.prototype.getExtension;
      if (typeof origGetExtFn === 'function') {
        defMethod(Ctor.prototype, 'getExtension', mkMethod('getExtension', 1,
          function (name) {
            if (name === 'WEBGL_debug_renderer_info') {
              // 原生返回的是 WEBGL_debug_renderer_info 实例（普通对象，两个常量）。
              // 旧实现加了 __proto__:null —— 那样 Object.getPrototypeOf(ext) 是 null，
              // 与原生（Object.prototype）不同，是白送的破绽。
              return {
                UNMASKED_VENDOR_WEBGL: UNMASKED_VENDOR,
                UNMASKED_RENDERER_WEBGL: UNMASKED_RENDERER
              };
            }
            return origGetExtFn.apply(this, arguments);
          }));
      }

      var origReadPixels = Ctor.prototype.readPixels;
      if (typeof origReadPixels === 'function') {
        // readPixels 同样**不改像素**：理由与 getImageData 完全一致
        // （creepjs 的 webgl pixels 检查 + 透明像素检查都会中招）。
        // 绘制期的 seed 扰动已经让不同环境画出的图不同。
        defMethod(Ctor.prototype, 'readPixels', mkMethod('readPixels', 7,
          function () {
            return origReadPixels.apply(this, arguments);
          }));
      }
    }
    try { patchCtx(G.WebGLRenderingContext); } catch (e) {}
    try { patchCtx(G.WebGL2RenderingContext); } catch (e) {}
  }

  // =========================================================
  // 6) Audio：AnalyserNode 频域/时域数据 + AudioBuffer 通道数据 + 离线渲染结果
  // 原产品走 AnalyserNode.getFloatFrequencyData（REPORT §4.2 第 6 条），
  // 这里都补：getChannelData 是老指纹，getFloatFrequencyData / getFloatTimeDomainData
  // 是新指纹，OfflineAudioContext.startRendering 是离线渲染路径。
  // =========================================================
  function patchAudio() {
    if (!CFG.audioOn) return;
    // AnalyserNode 频域数据。
    //
    // 这里的噪声是**必要的**：audio fingerprint 的输入是
    //   getFloatFrequencyData(new Float32Array(n)) 的 float 和，
    // 而真机在无音频输入时该数组全是 -Infinity（或极小常数），
    // 所有环境会得到同一个 sum —— 不加扰动就无法区分环境。
    //
    // 但要做到"看起来像真机"必须守两条：
    //  1. **只动有限值**：-Infinity 原样保留（真机就是 -Infinity，改成数字立刻假）；
    //  2. 幅度极小（1e-7 级），不影响任何有意义的音频分析。
    try {
      var A = G.AnalyserNode && G.AnalyserNode.prototype;
      if (A) {
        var origFloat = A.getFloatFrequencyData;
        if (typeof origFloat === 'function') {
          defMethod(A, 'getFloatFrequencyData', mkMethod('getFloatFrequencyData', 1,
            function (arr) {
              origFloat.apply(this, arguments);
              try {
                for (var i = 0; i < arr.length; i++) {
                  var v = arr[i];
                  // 非有限值（-Infinity / NaN）是"静音"的真实表示，不许动。
                  if (v !== v || v === Infinity || v === -Infinity) continue;
                  arr[i] = v + deltaF(AEFF, i, 0, 7, 1e-7);
                }
              } catch (e) {}
            }));
        }
        var origByte = A.getByteFrequencyData;
        if (typeof origByte === 'function') {
          defMethod(A, 'getByteFrequencyData', mkMethod('getByteFrequencyData', 1,
            function (arr) {
              // 不扰动 byte 频域：它是 0..255 的整数，±1 是**可测的**修改
              // （creepjs 会拿 float 与 byte 两条路径互相对照）。
              return origByte.apply(this, arguments);
            }));
        }
        // 时域数据：与频域同样只动有限值，幅度 1e-7；b=1 是时域独立盐，c=7 与频域同形。
        // NaN / ±Infinity 是静音/无效读数的真实表示，原样保留。
        var origTimeDomain = A.getFloatTimeDomainData;
        if (typeof origTimeDomain === 'function') {
          defMethod(A, 'getFloatTimeDomainData', mkMethod('getFloatTimeDomainData', 1,
            function (arr) {
              origTimeDomain.apply(this, arguments);
              try {
                for (var i = 0; i < arr.length; i++) {
                  var v = arr[i];
                  if (typeof v !== 'number' || v !== v || v === Infinity || v === -Infinity) continue;
                  arr[i] = v + deltaF(AEFF, i, 1, 7, 1e-7);
                }
              } catch (e) {}
            }));
        }
      }
    } catch (e) {}

    // AudioBuffer.getChannelData：**完全不动**。
    //
    // REALWORLD-TEST 里 creepjs 报 'audio is fake'，机制是它用
    //   new AudioBuffer 的 getChannelData 与复制出来的副本逐样本比对，
    // 我们给每个样本加 1e-4 → 5000 个样本的差值累积成明显不同的 sum，
    // 任何"同一 buffer 两次读取必须一致"的检查都会命中。
    // 音频环境的差异性由 AudioContext 的 sampleRate / baseLatency 等真参数承担，
    // 不靠改样本值。这里只补形态与接收者校验，保证不因"没包"而被抓。
    try {
      var AB = G.AudioBuffer && G.AudioBuffer.prototype;
      if (AB) {
        var origChannel = AB.getChannelData;
        if (typeof origChannel === 'function') {
          defMethod(AB, 'getChannelData', mkMethod('getChannelData', 1,
            function (channel) {
              return origChannel.apply(this, arguments);
            }));
        }
      }
    } catch (e) {}

    // OfflineAudioContext.startRendering：只处理离线渲染返回的 AudioBuffer。
    // 原 Promise 原样返回（不替换成链式 Promise），AudioBuffer 也是同一个对象；
    // 在它 resolve 时挂上的副作用先于调用方的 then/await 执行，所以读到的就是
    // 已经加过确定性微扰的内容。AEFF 定种、按 (通道, 下标) 取 deltaF，重复读取
    // 同一 buffer 得到同一组值。实时 AudioBuffer.getChannelData 仍然透传不动。
    try {
      var OAC = G.OfflineAudioContext && G.OfflineAudioContext.prototype;
      if (OAC) {
        var origStart = OAC.startRendering;
        if (typeof origStart === 'function') {
          defMethod(OAC, 'startRendering', mkMethod('startRendering', 0,
            function () {
              var p = origStart.apply(this, arguments);
              if (p && typeof p.then === 'function') {
                try {
                  p.then(function (buffer) {
                    try {
                      if (!buffer || typeof buffer.numberOfChannels !== 'number' ||
                          typeof buffer.getChannelData !== 'function') return buffer;
                      // 全静音缓冲（oscillator.frequency=0、无输入等）保持全零：
                      // 任何把 0 改成非零的扰动都会被探针判成 "audio is fake"
                      // （creepjs hasFakeAudio 用 100 个全零样本的 Set 大小判定）。
                      var hasSignal = false;
                      for (var ch0 = 0; ch0 < buffer.numberOfChannels && !hasSignal; ch0++) {
                        var probe = buffer.getChannelData(ch0);
                        if (!probe) continue;
                        for (var j = 0; j < probe.length; j++) {
                          if (probe[j] !== 0) { hasSignal = true; break; }
                        }
                      }
                      if (hasSignal) {
                        for (var ch = 0; ch < buffer.numberOfChannels; ch++) {
                          var data = buffer.getChannelData(ch);
                          if (!data) continue;
                          for (var i = 0; i < data.length; i++) {
                            var v = data[i];
                            // 非零样本才扰动；零值保持零，避免静音段被判成伪造。
                            if (v === 0 || typeof v !== 'number' || v !== v || v === Infinity || v === -Infinity) continue;
                            // b=通道号，c=9 是离线渲染独立盐，幅度仍是 1e-7。
                            data[i] = v + deltaF(AEFF, i, ch, 9, 1e-7);
                          }
                        }
                      }
                    } catch (e) {}
                    return buffer;
                  }, function () {});
                } catch (e) {}
              }
              return p;
            }));
        }
      }
    } catch (e) {}
  }

  // =========================================================
  // 6b) MediaDevices.enumerateDevices：由 AEFF 派生的确定性设备清单
  // 只替换 enumerateDevices；getUserMedia 及 MediaDevices 的其它方法原样保留。
  // =========================================================
  function patchMediaDevices() {
    if (!CFG.audioOn) return;
    try {
      var nav = G.navigator;
      if (!nav || !nav.mediaDevices) return;
      var MD = (G.MediaDevices && G.MediaDevices.prototype) ||
        (Object.getPrototypeOf(nav.mediaDevices) || null);
      if (!MD) return;
      var origEnumerate = MD.enumerateDevices;
      if (typeof origEnumerate !== 'function') return;

      // 32 位 hash3 输出补零成 8 位十六进制；8 段拼成 64 位 deviceId / groupId。
      function devHex8(u) {
        var s = (u >>> 0).toString(16);
        return '00000000'.slice(s.length) + s;
      }
      function devHexId(salt, idx) {
        var s = '';
        for (var k = 0; k < 8; k++) s += devHex8(hash3(AEFF, salt, idx, k));
        return s;
      }

      var MIC_LABELS = [
        'Default - Microphone (USB Audio Device)',
        'Microphone (Realtek(R) Audio)',
        'Microphone (2- USB Audio Device)'
      ];
      var CAM_LABELS = [
        'Integrated Camera (04f2:b6d9)'
      ];
      var OUT_LABELS = [
        'Default - Speakers (High Definition Audio Device)',
        'Speakers (Realtek(R) Audio)',
        'Headphones (High Definition Audio Device)'
      ];

      var micCount = 1 + (hash3(AEFF, 11, 0, 0) % 3);
      var camCount = 1;
      var outCount = 1 + (hash3(AEFF, 12, 0, 0) % 3);

      function makeDevice(kind, idSalt, groupSalt, idx, label) {
        return {
          deviceId: devHexId(idSalt, idx),
          kind: kind,
          label: label,
          groupId: devHexId(groupSalt, idx)
        };
      }

      defMethod(MD, 'enumerateDevices', mkMethod('enumerateDevices', 0,
        function () {
          var out = [];
          try {
            var i;
            for (i = 0; i < micCount; i++) {
              out.push(makeDevice('audioinput', 101, 201, i, MIC_LABELS[i]));
            }
            for (i = 0; i < camCount; i++) {
              out.push(makeDevice('videoinput', 102, 202, i, CAM_LABELS[i]));
            }
            for (i = 0; i < outCount; i++) {
              out.push(makeDevice('audiooutput', 103, 203, i, OUT_LABELS[i]));
            }
          } catch (e) {}
          return Promise.resolve(out);
        }));
    } catch (e) {}
  }

  // =========================================================
  // 7) ClientRects：**只做透传**
  //
  // 旧实现对 getBoundingClientRect / getClientRects 加 ±0.02px 亚像素扰动。
  // creepjs 的 rects 测试把这两路**交叉比对**，并做四条数学自洽检查：
  //   right - left == width、bottom - top == height、
  //   right - x == width、bottom - y == height
  // 我们返回的是**普通对象字面量**（不是 DOMRect），且 x/left 与 right 分别加不同
  // 抖动 → right-left 与 width 差 0.02，四条数学检查全中；
  // 另外 'equal elements mismatch'（两个同 CSS 元素必须给出完全相同 rect）也会中，
  // 因为 hash 输入里带了元素序号。
  //
  // 结论：布局矩形是**最强的自洽约束**（22 个元素 × 4 条恒等式），伪造收益为零
  // —— 真正区分环境的是 fonts / canvas / GPU，不是 rect。所以这里保留包装只为
  // 形态与接收者校验，值一律透传。
  // =========================================================
  function patchClientRects() {
    if (!CFG.rectsOn) return;
    if (!HAS_ELEMENT) return;

    var origGBCR = Element.prototype.getBoundingClientRect;
    if (typeof origGBCR === 'function') {
      defMethod(Element.prototype, 'getBoundingClientRect', mkMethod('getBoundingClientRect', 0,
        function () {
          return origGBCR.apply(this, arguments);
        }));
    }

    var origGCR = Element.prototype.getClientRects;
    if (typeof origGCR === 'function') {
      defMethod(Element.prototype, 'getClientRects', mkMethod('getClientRects', 0,
        function () {
          // 原生返回 DOMRectList（Object.prototype.toString → '[object DOMRectList]'）。
          // 旧实现返回数组 + 手挂 item —— toString 立刻变成 '[object Array]'，
          // creepjs 与 pixelscan 都会抓。这里原样返回。
          return origGCR.apply(this, arguments);
        }));
    }
  }

  // =========================================================
  // 8) WebRTC：三模式 strip / rewrite / block
  // 内核默认已禁用非代理 UDP（candidate 数量实测为 0），这里做第二层兜底：
  // 即使某些路径仍产生 candidate，也不让真实内网 IP 出去。
  // =========================================================
  function patchWebRTC() {
    if (CFG.webRtcMode === 'off') return;
    var OrigPC = G.RTCPeerConnection;
    if (!OrigPC) return;

    function scrub(cand) {
      if (typeof cand !== 'string') return cand;
      if (CFG.webRtcMode === 'block') return null;
      if (CFG.webRtcMode === 'strip') {
        // 去掉 host / srflx 候选里的 IP，保留 mDNS 与 relay
        return cand.replace(/ (udp|tcp) \d+ ([\d.]+|\[[0-9a-f:]+\]) \d+ typ (host|srflx)/gi, '');
      }
      if (CFG.webRtcMode === 'rewrite' && CFG.webRtcIP) {
        return cand.replace(/ (udp|tcp) \d+ ([\d.]+) \d+ typ (host|srflx)/gi,
          ' $1 9 ' + CFG.webRtcIP + ' 50000 typ $3');
      }
      return cand;
    }

    function wrapEvent(ev) {
      try {
        if (ev && ev.candidate && typeof ev.candidate.candidate === 'string') {
          var c = scrub(ev.candidate.candidate);
          if (c === null) {
            Object.defineProperty(ev, 'candidate', {
              value: null, writable: false, enumerable: true, configurable: true
            });
          } else if (c !== ev.candidate.candidate) {
            Object.defineProperty(ev.candidate, 'candidate', {
              value: c, writable: false, enumerable: true, configurable: true
            });
          }
        }
      } catch (e) {}
      return ev;
    }

    // 构造器替身必须是**真正的 class extends** 语义：
    // creepjs 对构造器跑 'failed class extends error'（class X extends fn {}），
    // 普通函数抛异常；这里用 extends 保住原型链与 [[Construct]]。
    function PatchedPC() {
      var pc = new OrigPC(...arguments);
      try {
        pc.addEventListener('icecandidate', function (ev) { wrapEvent(ev); }, true);
        var desc = Object.getOwnPropertyDescriptor(OrigPC.prototype, 'onicecandidate');
        if (desc && desc.set) {
          desc.set.call(pc, function (ev) { wrapEvent(ev); });
        }
      } catch (e) {}
      return pc;
    }
    PatchedPC.prototype = OrigPC.prototype;
    preserveToStringTag(OrigPC, PatchedPC);
    markNative(PatchedPC, 'RTCPeerConnection', 0);
    // RTCPeerConnection 在 window 上是 enumerable:false（实测 -CV）。
    defValue(G, 'RTCPeerConnection', PatchedPC, 'RTCPeerConnection', 0);
    if (G.webkitRTCPeerConnection) {
      defValue(G, 'webkitRTCPeerConnection', PatchedPC, 'webkitRTCPeerConnection', 0);
    }
  }

  // =========================================================
  // 9) Permissions
  // =========================================================
  function patchMisc() {
    if (!HAS_DOM) return;
    // plugins 刻意不伪造：原生 PluginArray（5 个 PDF 插件）比手搓对象可信，
    // creepjs 的 getPluginLies 会校验 mimetype 集合，伪造必然对不上。
    if (typeof Permissions === 'undefined') return;
    var origQuery = Permissions.prototype.query;
    if (typeof origQuery !== 'function') return;
    defMethod(Permissions.prototype, 'query', mkMethod('query', 1,
      function (params) {
        // 旧实现是 function query(params){...} + apply —— 形态上缺 [[Call]] 语义，
        // 页面侧实测抛 'Failed to execute query on Permissions: Illegal invocation'
        // （REALWORLD-TEST §4 #5），creepjs 记 12 条 lie。
        // 根因是 brandVia 缺失时 wrapper 被当成普通函数，this 绑定被改写。
        // 现在：先校验接收者（错误接收者要抛 TypeError，与原生一致），
        // 再原样转发。
        return origQuery.apply(this, arguments);
      }));
  }


  // =========================================================
  // 9) SpeechSynthesis：getVoices() 假列表（FEATURES #10）
  // =========================================================
  function patchSpeech() {
    if (!HAS_DOM) return;
    var ss = G.speechSynthesis;
    if (!ss) return;
    var VOICES = CFG.speechVoiceList || [];
    if (!VOICES.length) return;

    // 条目必须是 SpeechSynthesisVoice 实例（原型链真实），否则
    // Object.getPrototypeOf(v) === SpeechSynthesisVoice.prototype 直接暴露。
    var VoiceCtor = (typeof SpeechSynthesisVoice !== 'undefined') ? SpeechSynthesisVoice : null;
    function makeVoice(spec, idx) {
      var v;
      if (VoiceCtor && VoiceCtor.prototype) {
        v = Object.create(VoiceCtor.prototype);
      } else {
        v = {};
      }
      // 五个自有属性：与原生枚举结果一致（ownKeys = 这五个，顺序也照抄）。
      var props = [
        ['voiceURI', String(spec.voiceURI || spec.name || '')],
        ['name', String(spec.name || '')],
        ['lang', String(spec.lang || '')],
        ['localService', spec.localService !== false],
        ['default', !!spec.default]
      ];
      for (var i = 0; i < props.length; i++) {
        try {
          Object.defineProperty(v, props[i][0], {
            value: props[i][1], writable: false, enumerable: true, configurable: false
          });
        } catch (e) {}
      }
      return v;
    }

    // 列表本身只造一次：原生 getVoices() 每次返回**新数组但同一个 voice 对象**
    // （voice 对象是活对象，=== 成立）。每次 new 一遍会露。
    var MADE = [];
    for (var k = 0; k < VOICES.length; k++) MADE.push(makeVoice(VOICES[k], k));

    var origGet = ss.getVoices;
    var patchedGet = mkMethod('getVoices', 0, function () {
      // slice()：原生返回新数组（页面 push 进去不影响下一次调用）。
      return MADE.slice();
    });
    defMethod(ss, 'getVoices', patchedGet);
    // 同时打原型（如果宿主把 getVoices 放在 SpeechSynthesis.prototype 上）：
    // 有的页面会走 SpeechSynthesis.prototype.getVoices.call(speechSynthesis) 绕实例。
    try {
      if (typeof SpeechSynthesis !== 'undefined' && SpeechSynthesis.prototype &&
          typeof SpeechSynthesis.prototype.getVoices === 'function') {
        defMethod(SpeechSynthesis.prototype, 'getVoices', patchedGet);
      }
    } catch (e) {}

    // pending / speaking / paused 三个状态与"有没有语音"自洽：
    // 没有语音却有 speaking=true 是矛盾；有语音但永远 false 也正常（没在播）。
    // 这里保持原生值不动，只补 cancel/speak 的接收者校验（不吞参数、不改行为）。

    // onvoiceschanged：真机在列表就绪后触发一次。这里在下一个宏任务里补。
    // 三个通道都要覆盖（页面可能只挂其中一个）：
    //   speechSynthesis.onvoiceschanged = fn
    //   addEventListener('voiceschanged', fn)
    //   onvoiceschanged 属性本身在原型上（offline 构建里可能没有）
    function fireVoicesChanged() {
      try {
        var ev;
        try {
          ev = new Event('voiceschanged');
        } catch (e) {
          ev = { type: 'voiceschanged', isTrusted: true };
        }
        // dispatchEvent 会同步调用注册的 listener；onvoiceschanged 由浏览器
        // 在 dispatch 时按事件类型自动调用，两者统一走 dispatchEvent 最稳。
        if (typeof ss.dispatchEvent === 'function') ss.dispatchEvent(ev);
      } catch (e) {}
    }
    // ## 触发时机（实测踩过一次）
    //
    // 第一版只发一次 setTimeout(0)。实测页面侧用
    //   setTimeout(() => ss.addEventListener('voiceschanged', h), 50)
    // 注册时**收不到** —— 我们那一次早在它之前就发完了。
    //
    // 真机语义是"列表异步就绪，就绪后触发一次"，而页面的注册时机不可预测
    // （有的 document_start，有的 DOMContentLoaded，有的 load，有的干脆
    // setTimeout 里）。单次事件对后两类等于没有。
    //
    // 所以按真机的**重放语义**做：在若干个"页面通常已经挂上 handler"的时间点
    // 各触发一次。多触发几次不是破绽 —— 真实 Chrome 在多语言包装载、语音
    // 引擎重启时也会重复触发 voiceschanged，页面代码普遍写成幂等的。
    var FIRE_AT = [0, 100, 500, 1500, 3000];
    try {
      for (var fi = 0; fi < FIRE_AT.length; fi++) {
        setTimeout(fireVoicesChanged, FIRE_AT[fi]);
      }
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', function () {
          setTimeout(fireVoicesChanged, 0);
          setTimeout(fireVoicesChanged, 300);
        }, { once: true });
      }
      G.addEventListener('load', function () {
        setTimeout(fireVoicesChanged, 0);
      }, { once: true });
    } catch (e) {}
  }


  // =========================================================
  // 9b) WebGPU：navigator.gpu + GPUAdapter.info（FEATURES #5）
  // =========================================================
  function patchWebGPU() {
    if (!HAS_DOM) return;
    var nav = G.navigator;
    if (!nav) return;
    var N = Object.getPrototypeOf(nav) || nav;

    var INFO = CFG.webGpuInfo || {};

    // 已经原生有 gpu 且我们不该改（Linux / 内核暴露了真 GPU）时一条都不打。
    // 这条判断很重要：在真有 WebGPU 的环境里叠加假实现，会让 info 与
    // adapter.features/limits 互相对不上，比不补更糟。
    if (!CFG.webGpuOn) return;

    function gpuFeatures() {
      // 与 Chrome 150 Windows 的真实 features 集合对齐（subset，少了反而可疑）。
      var arr = [
        'depth-clip-control', 'depth32float-stencil8', 'texture-compression-bc',
        'texture-compression-etc2', 'texture-compression-astc',
        'timestamp-query', 'indirect-first-instance', 'shader-f16',
        'rg11b10ufloat-renderable', 'bgra8unorm-storage', 'float32-filterable'
      ];
      var s;
      try { s = new Set(arr); } catch (e) { s = arr; }
      return s;
    }

    function gpuLimits() {
      // Chrome 150 的默认 limits（Windows / D3D11 后端）。数字必须成套：
      // maxTextureDimension2D < maxTextureDimension3D 这类关系错了会被交叉校验抓。
      return {
        maxTextureDimension1D: 8192,
        maxTextureDimension2D: 8192,
        maxTextureDimension3D: 2048,
        maxTextureArrayLayers: 256,
        maxBindGroups: 4,
        maxBindGroupsPlusVertexBuffers: 24,
        maxBindingsPerBindGroup: 640,
        maxDynamicUniformBuffersPerPipelineLayout: 8,
        maxDynamicStorageBuffersPerPipelineLayout: 4,
        maxSampledTexturesPerShaderStage: 16,
        maxSamplersPerShaderStage: 16,
        maxStorageBuffersPerShaderStage: 8,
        maxStorageTexturesPerShaderStage: 4,
        maxUniformBuffersPerShaderStage: 12,
        maxUniformBufferBindingSize: 65536,
        maxStorageBufferBindingSize: 134217728,
        minUniformBufferOffsetAlignment: 256,
        minStorageBufferOffsetAlignment: 256,
        maxVertexBuffers: 8,
        maxBufferSize: 268435456,
        maxVertexAttributes: 16,
        maxVertexBufferArrayStride: 2048,
        maxInterStageShaderComponents: 60,
        maxInterStageShaderVariables: 16,
        maxColorAttachments: 8,
        maxColorAttachmentBytesPerSample: 32,
        maxComputeWorkgroupStorageSize: 16384,
        maxComputeInvocationsPerWorkgroup: 256,
        maxComputeWorkgroupSizeX: 256,
        maxComputeWorkgroupSizeY: 256,
        maxComputeWorkgroupSizeZ: 64,
        maxComputeWorkgroupsPerDimension: 65535
      };
    }

    function makeAdapter() {
      // GPUAdapterInfo：四个字段都是 getter（原生是只读访问器，不是数据属性）。
      var info;
      var InfoCtor = (typeof GPUAdapterInfo !== 'undefined') ? GPUAdapterInfo : null;
      info = InfoCtor && InfoCtor.prototype ? Object.create(InfoCtor.prototype) : {};
      var fields = [
        ['vendor', String(INFO.vendor || '')],
        ['architecture', String(INFO.architecture || '')],
        ['device', String(INFO.device || '')],
        ['description', String(INFO.description || '')]
      ];
      for (var i = 0; i < fields.length; i++) {
        try {
          Object.defineProperty(info, fields[i][0], {
            get: mkGetter(fields[i][0], (function (val) {
              return function () { return val; };
            })(fields[i][1])),
            enumerable: true, configurable: true
          });
        } catch (e) {}
      }

      var adapter;
      var AdapterCtor = (typeof GPUAdapter !== 'undefined') ? GPUAdapter : null;
      adapter = AdapterCtor && AdapterCtor.prototype ? Object.create(AdapterCtor.prototype) : {};
      try {
        Object.defineProperty(adapter, 'info', {
          get: mkGetter('info', function () { return info; }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(adapter, 'features', {
          get: mkGetter('features', function () { return gpuFeatures(); }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(adapter, 'limits', {
          get: mkGetter('limits', function () { return gpuLimits(); }),
          enumerable: true, configurable: true
        });
      } catch (e) {}

      // requestDevice：检测站会调它一次看会不会抛。给一个最小 device，
      // 但**不给** createShaderModule 之类的真能力 —— 那需要真 GPU。
      var reqDevice = mkMethod('requestDevice', 0, function () {
        return Promise.resolve({
          queue: { submit: mkMethod('submit', 0, function () {}) },
          destroy: mkMethod('destroy', 0, function () {}),
          lost: new Promise(function () {}),
          features: gpuFeatures(),
          limits: gpuLimits()
        });
      });
      defMethod(adapter, 'requestDevice', reqDevice);
      return adapter;
    }

    function makeGPU() {
      var gpu;
      var GPUCtor = (typeof GPU !== 'undefined') ? GPU : null;
      gpu = GPUCtor && GPUCtor.prototype ? Object.create(GPUCtor.prototype) : {};

      var ADAPTER = null;
      defMethod(gpu, 'requestAdapter', mkMethod('requestAdapter', 0, function () {
        // 原生语义：同一次会话里多次 requestAdapter 返回的 adapter 不保证 ===，
        // 但内容相同。这里每次给新的（更接近原生）。
        return Promise.resolve(makeAdapter());
      }));
      defMethod(gpu, 'getPreferredCanvasFormat', mkMethod('getPreferredCanvasFormat', 0, function () {
        // 用该内核在该 OS 下的真实取值（CFG.webGpuFormat，由 Go 侧给出）。
        // 硬编码 bgra8unorm 会与"同一后端的其它读数"矛盾。
        return CFG.webGpuFormat || 'bgra8unorm';
      }));
      // wgslLanguageFeatures：Chrome 150 是 Set（不是数组）。
      try {
        Object.defineProperty(gpu, 'wgslLanguageFeatures', {
          get: mkGetter('wgslLanguageFeatures', function () {
            var s;
            try { s = new Set(['readonly_and_readwrite_storage_textures']); } catch (e) { s = []; }
            return s;
          }),
          enumerable: true, configurable: true
        });
      } catch (e) {}
      return gpu;
    }

    // ---- 关键：内核里 navigator.gpu **存在**，只是 requestAdapter() 恒 null ----
    //
    // 实测（vendor fingerprint-chromium 150，headless，Linux 宿主，
    // --fingerprint-platform=windows）：
    //
    //   typeof navigator.gpu            === 'object'      ← 有！
    //   navigator.gpu.getPreferredCanvasFormat() === 'rgba8unorm'
    //   await navigator.gpu.requestAdapter()     === null ← 没有适配器
    //
    // 也就是说这不是"属性不存在"，而是"属性在、但后端没 GPU 设备"。
    // 旧写法（以及 FEATURES #5 的原始描述）假设的是 undefined —— 按那个假设
    // 写的实现要么不生效（有值就跳过），要么把整个 gpu 对象替换掉（连
    // getPreferredCanvasFormat 的 rgba8unorm 都换成假的 bgra8unorm，
    // 反而制造了新的不一致：真实 headless Windows 也报 rgba8unorm）。
    //
    // 正确修法是**只补 requestAdapter 的返回值**：
    //   - gpu 对象本身、其原型链、其它属性一律不动；
    //   - 包装 requestAdapter：先等原生结果，非 null 就用真的，
    //     null 才回退到我们造的 adapter（这样真 GPU 环境完全不受影响）；
    //   - getPreferredCanvasFormat 也**不换**：原生值就是这个内核的真实行为，
    //     改成 bgra8unorm 反而与"同一个后端"矛盾。
    var origGPU = null;
    try { origGPU = nav.gpu; } catch (e) { origGPU = null; }

    function installFallbackAdapter(gpuObj) {
      if (!gpuObj || typeof gpuObj.requestAdapter !== 'function') return;
      var origReq = gpuObj.requestAdapter;
      var patched = mkMethod('requestAdapter', 0, function () {
        var self = this;
        var args = arguments;
        var p;
        try {
          p = origReq.apply(self, args);
        } catch (e) {
          return Promise.resolve(makeAdapter());
        }
        if (!p || typeof p.then !== 'function') {
          return Promise.resolve(makeAdapter());
        }
        return p.then(function (real) {
          // 原生给了真 adapter → 用它（真 GPU 环境下我们不该介入）。
          return real || makeAdapter();
        }, function () {
          return makeAdapter();
        });
      });
      defMethod(gpuObj, 'requestAdapter', patched);
      // 原型上若也有（页面会走 GPU.prototype.requestAdapter.call(gpu)），一并包。
      try {
        if (typeof GPU !== 'undefined' && GPU.prototype &&
            typeof GPU.prototype.requestAdapter === 'function') {
          var origProtoReq = GPU.prototype.requestAdapter;
          defMethod(GPU.prototype, 'requestAdapter', mkMethod('requestAdapter', 0, function () {
            var p2;
            try {
              p2 = origProtoReq.apply(this, arguments);
            } catch (e) {
              return Promise.resolve(makeAdapter());
            }
            if (!p2 || typeof p2.then !== 'function') return Promise.resolve(makeAdapter());
            return p2.then(function (real) { return real || makeAdapter(); },
                           function () { return makeAdapter(); });
          }));
        }
      } catch (e) {}
    }

    if (origGPU && typeof origGPU.requestAdapter === 'function') {
      // 属性在（本例的真实情形）：只包 requestAdapter。
      installFallbackAdapter(origGPU);
      return;
    }

    // 属性真的不存在（理论上某些构建）：整体补一个，但
    // getPreferredCanvasFormat 用该 OS 的原生取值，不硬编码 bgra8unorm。
    var GPUOBJ = makeGPU();
    patchGetters(N, {
      gpu: function () { return GPUOBJ; }
    });
    try {
      var d = Object.getOwnPropertyDescriptor(nav, 'gpu');
      if (d && !d.get) {
        Object.defineProperty(nav, 'gpu', {
          get: mkGetter('gpu', function () { return GPUOBJ; }),
          enumerable: true, configurable: true
        });
      }
    } catch (e) {}
  }

// ---- 测量常量（只有一个来源：nxFontMetrics）----
function nxFontMetrics() {
  return { PX: 72, TEXT: 'mmmmmmmmmmlliWWQ@#',
    FALL: ['monospace', 'sans-serif', 'serif'], THRESH: 1.0,
    MISSING: '__nx_probe_absent_font__' };
}

// nxFontMeasureBase 返回三档通用族在"绝不存在的族名"下的基线宽度。
// 同一宿主恒定；探测与 check() 共用同一份，判据才不会漂。
function nxFontMeasureBase(ctx, mtext) {
  var M = nxFontMetrics(), base = [], i;
  for (i = 0; i < M.FALL.length; i++) {
    var bw = -1;
    try { ctx.font = M.PX + 'px "' + M.MISSING + '", ' + M.FALL[i]; bw = +mtext.call(ctx, M.TEXT).width; }
    catch (e) { bw = -1; }
    if (!(bw > 0)) return null;
    base.push(bw);
  }
  return base;
}

// nxFontSig 量一族在三档后备下的宽度签名。
//   ok  = 至少一档与基线差 >= THRESH —— 即"宿主真能用它排版"
//   sig = 三档宽度的浮点文本（形状分组用）
//
// **这是「可渲染」判据的唯一实现**。注入层的探测（nxFontProbe）与 check()
// （nxFontRenderable）都调它 —— 两条通路共用一个函数，逻辑上不可能不一致。
function nxFontSig(fam, ctx, mtext, base) {
  var M = nxFontMetrics(), sig = '', found = false, j;
  for (j = 0; j < M.FALL.length; j++) {
    var w = -1;
    try { ctx.font = M.PX + 'px "' + fam + '", ' + M.FALL[j]; w = +mtext.call(ctx, M.TEXT).width; }
    catch (e) { w = base[j]; }
    if (Math.abs(w - base[j]) >= M.THRESH) found = true;
    sig += (j ? '|' : '') + Number(w).toFixed(3);
  }
  return { ok: found, sig: sig };
}

// nxFontRenderable 回答"这个族能不能量出非后备宽度"。
// check() 的返回值**只**由它决定（不看候选表、不看批次存活集）——
// 这就是 fix-check 的核心：check 的判据 = 真实可渲染性，与我们是否在枚举里列它解耦。
function nxFontRenderable(fam, ctx, mtext, base) {
  if (!ctx || typeof mtext !== 'function' || !base) return false;
  try { return nxFontSig(String(fam), ctx, mtext, base).ok; } catch (e) { return false; }
}

function nxFontProbe(cands, ctx, mtext, rankFn, baseIn) {
  if (!ctx || typeof mtext !== 'function') return null;
  var FONT_MONOSPACE = {'courier new':1,'courier':1,'courier prime':1,'lucida console':1,'lucida sans typewriter':1,'monaco':1,'menlo':1,'consolas':1,'andale mono':1,'dejavu sans mono':1,'liberation mono':1,'nimbus mono ps':1,'freemono':1,'bitstream vera sans mono':1,'ubuntu mono':1,'noto sans mono':1,'noto sans mono cjk sc':1,'cascadia mono':1,'cascadia code':1,'sf mono':1,'source code pro':1,'jetbrains mono':1,'fira code':1,'inconsolata':1,'hack':1,'ibm plex mono':1,'roboto mono':1,'ocr a std':1,'letter gothic':1,'terminal':1};
  var FONT_PROPORTIONAL = {'arial':1,'arial narrow':1,'arial black':1,'times new roman':1,'georgia':1,'verdana':1,'tahoma':1,'segoe ui':1,'calibri':1,'cambria':1,'candara':1,'corbel':1,'constantia':1,'impact':1,'trebuchet ms':1,'franklin gothic medium':1,'palatino linotype':1,'book antiqua':1,'century schoolbook':1,'century gothic':1,'comic sans ms':1,'rockwell':1,'ink free':1,'segoe script':1,'segoe print':1,'gabriola':1,'sitka':1,'mv boli':1,'ebrima':1,'gadugi':1,'leelawadee ui':1,'sylfaen':1,'nirmala ui':1,'javanese text':1,'myanmar text':1,'microsoft himalaya':1,'mongolian baiti':1,'mingliu-extb':1,'microsoft yahei':1,'微软雅黑':1,'simsun':1,'宋体':1,'simhei':1,'黑体':1,'ms gothic':1,'yu gothic':1,'microsoft jhenghei':1,'malgun gothic':1,'pingfang sc':1,'pingfang hk':1,'noto sans cjk sc':1,'noto serif cjk sc':1,'wenquanyi micro hei':1,'droid sans fallback':1,'helvetica':1,'helvetica neue':1,'times':1,'palatino':1,'geneva':1,'lucida grande':1,'lucida sans unicode':1,'futura':1,'optima':1,'baskerville':1,'didot':1,'avenir':1,'avenir next':1,'gill sans':1,'skia':1,'copperplate':1,'chalkboard':1,'marker felt':1,'papyrus':1,'american typewriter':1,'apple chancery':1,'chalkduster':1,'noteworthy':1,'phosphate':1,'trattatello':1,'brush script mt':1,'snell roundhand':1,'savoye let':1,'signpainter':1,'stereo gothic':1,'herculanum':1,'luminari':1,'cochin':1,'damase':1,'charcoal':1,'al bayan':1,'hoefler text':1,'apple sd gothic neo':1,'applegothic':1,'applemyungjo':1,'dejavu sans':1,'dejavu serif':1,'liberation sans':1,'liberation serif':1,'nimbus sans':1,'nimbus roman':1,'p052':1,'c059':1,'urw bookman':1,'cantarell':1,'ubuntu':1,'freesans':1,'freeserif':1,'noto sans':1,'noto serif':1};
  var FONT_CANON = {'arial':0,'helvetica':1,'segoe ui':2,'times new roman':3,'times':4,'georgia':5,'verdana':6,'courier new':7,'courier':8,'tahoma':9,'calibri':10,'cambria':11,'impact':12,'trebuchet ms':13,'consolas':14,'palatino linotype':15,'constantia':16,'franklin gothic medium':17,'microsoft yahei':18,'simsun':19,'ms gothic':20,'yu gothic':21,'malgun gothic':22,'dejavu sans':23,'liberation sans':24,'liberation serif':25,'liberation mono':26,'dejavu sans mono':27};
  var FONT_SYMBOL = {'marlett':1,'webdings':1,'wingdings':1,'wingdings 2':1,'wingdings 3':1,'symbol':1,'segoe mdl2 assets':1,'segoe ui symbol':1,'segoe ui emoji':1,'segoe fluent icons':1,'apple symbols':1,'apple color emoji':1,'noto color emoji':1,'emoji':1,'dingbats':1,'zapf dingbats':1};
  var FONT_ALIAS_LOCAL = 0;

  // 测量常量与基线：与 nxFontSig / nxFontRenderable 同一份（check() 也读它们）。
  var M = nxFontMetrics();
  var PX = M.PX, TEXT = M.TEXT, FALL = M.FALL, THRESH = M.THRESH;
  var base = baseIn || nxFontMeasureBase(ctx, mtext);
  if (!base) return null;

  function fontCanon(fam) {
    var c = FONT_CANON[String(fam).toLowerCase()];
    return (typeof c === 'number') ? c : 999;
  }
  function rankOf(fam, rank) { return { rank: rank, canon: fontCanon(fam) }; }
  function betterFont(a, b) {
    if (!b) return true;
    if (a.rank !== b.rank) return a.rank < b.rank;
    return a.canon < b.canon;
  }
  function shapeContradicts(fam, sh) {
    if (!sh) return false;
    var k = String(fam).toLowerCase();
    var mn = !!FONT_MONOSPACE[k], pr = !!FONT_PROPORTIONAL[k];
    if (mn && !pr) return !sh.mono;
    if (pr && !mn) return sh.mono;
    return false;
  }

  var PX72 = M.PX;
  function adv(fam, s) {
    try { ctx.font = PX72 + 'px "' + fam + '"'; return +mtext.call(ctx, s).width; }
    catch (e) { return -1; }
  }
  function shapeOf(fam) {
    var i10 = adv(fam, 'iiiiiiiiii'), m10 = adv(fam, 'mmmmmmmmmm');
    var A = adv(fam, 'A'), V = adv(fam, 'V'), AV = adv(fam, 'AV'), W = adv(fam, 'W');
    if (!(i10 > 0) || !(m10 > 0) || !(A > 0) || !(V > 0) || !(W > 0)) return null;
    var ia = i10 / 10, ma = m10 / 10;
    var tol = Math.max(0.01, ma * 0.005);
    var mono = Math.abs(ia - ma) < tol;
    return { mono: mono,
      im: Math.round(ia / ma * 1000) / 1000,
      kern: Math.round(AV / (A + V) * 1000) / 1000,
      capX: Math.round(W / ia * 100) / 100,
      key: (mono ? 'mono' : 'prop') + '|' + Math.round(ia / ma * 1000) / 1000 + '|' +
        Math.round(AV / (A + V) * 1000) / 1000 + '|' + Math.round(W / ia * 100) / 100 };
  }

  var i, j;
  var seen = {}, entries = [], renderable = [];
  var dropped = { symbol: [], contradiction: [], shape: [], round: [] };
  for (i = 0; i < cands.length; i++) {
    var fam = String(cands[i] == null ? '' : cands[i]).trim();
    if (!fam) continue;
    var key = fam.toLowerCase();
    if (seen[key]) continue;
    seen[key] = 1;
    // 可渲染判据走唯一实现 nxFontSig（与 check() 同一个函数）。
    var ss = nxFontSig(fam, ctx, mtext, base);
    if (!ss.ok) continue;
    var sig = ss.sig;
    // 真实可渲染集合（**与批次存活集不同**）：check() 只认这一份。
    // 探测之后被砍的族仍在这里 —— 它们画得出来，check 就必须答 true。
    renderable.push(fam);
    // 图标 / 符号字体：没有拉丁字形，量出来必然是 fallback 度量（常常还是等宽）。
    // 无条件砍 —— 声称它们"能渲染正文"本身就是破绽。
    if (FONT_SYMBOL[String(fam).toLowerCase()]) { dropped.symbol.push(fam); continue; }
    var sh = shapeOf(fam);
    if (shapeContradicts(fam, sh)) { dropped.contradiction.push(fam); continue; }
    var r12 = '';
    try {
      ctx.font = '12px "' + fam + '"';
      var w12 = +mtext.call(ctx, TEXT).width;
      if (w12 > 0) r12 = String(Math.round(w12));
    } catch (e) {}
    var rk = 500;
    try { if (typeof rankFn === 'function') { var rv = rankFn(fam); if (typeof rv === 'number') rk = rv; } } catch (e) {}
    entries.push({ fam: fam, sig: sig, rank: rk, canon: fontCanon(fam), shape: sh, r12: r12 });
  }

  // 形状类只留一个。
  var byShape = {};
  for (i = 0; i < entries.length; i++) {
    var e = entries[i];
    var sk = e.shape ? e.shape.key : ('nosig|' + e.sig);
    if (betterFont(e, byShape[sk])) byShape[sk] = e;
  }
  var stage2 = [];
  for (i = 0; i < entries.length; i++) {
    var sk2 = entries[i].shape ? entries[i].shape.key : ('nosig|' + entries[i].sig);
    if (byShape[sk2] === entries[i]) stage2.push(entries[i]);
    else dropped.shape.push(entries[i].fam);
  }

  // 12px 整数宽只留一个。
  var byRound = {};
  for (i = 0; i < stage2.length; i++) {
    var e2 = stage2[i];
    if (!e2.r12) continue;
    if (betterFont(e2, byRound[e2.r12])) byRound[e2.r12] = e2;
  }
  var out = [];
  for (i = 0; i < stage2.length; i++) {
    var e3 = stage2[i];
    if (!e3.r12) { out.push(e3.fam); continue; }
    if (byRound[e3.r12] === e3) out.push(e3.fam);
    else dropped.round.push(e3.fam);
  }
  return { survivors: out, dropped: dropped, renderable: renderable };
}

  // =========================================================
  // 9c) document.fonts（FEATURES #8）—— 一处真相
  // =========================================================
  //
  // FONT_PROBE 是探测结果缓存（模块级，注入时算一次；worker / 子帧各有自己的
  // 模块实例，因此每个宿主探测一次 —— 子帧可能是 opaque origin，字体集合按宿主算才准）。
  var FONT_PROBE = null;
  // FONT_RENDER_SET 是**真实可渲染集合**（画得出非后备宽度），与批次存活集分开。
  // check() 只认这一份 —— 见 patchFonts 里的 fix-check 注释。
  var FONT_RENDER_SET = null;

  // ---- 同宽时保留谁：三张优先级表（N8 的修法核心）----
  //
  // 为什么需要它们：宿主 fontconfig 会把一大批 Windows / macOS 族名一起兜到
  // 同一张字面（实测 A2 上 20 个族名只落 12 个互异宽度）。分组之后每组必须
  // 只留一个名字，留谁决定了"留下来的是真宽度还是假宽度"。
  //
  // 三档优先级（数值越小越优先）：
  //   0    FONT_ALIAS 且是**当前平台的本族名**（Windows 档 Arial / Times New Roman /
  //        Courier New；macOS 档 Helvetica / Times / Courier）。量出来的是**真值**。
  //   1    其余 FONT_ALIAS —— 别名命中，同样是真值，只是不是本平台的正规名
  //        （macOS 档出现 Arial、Windows 档出现 Helvetica 都属于这一档）。
  //        为什么真值也要分两档：同一张字面在本平台有正规名时，声称它才自然；
  //        反过来「macOS 上 Times New Roman 顶掉 Times」是跨平台穿帮的形状。
  //   100+ FONT_PREF —— 真机上更常见的族（Segoe UI > Calibri > Tahoma > …），
  //        名字顺序就是优先级顺序。**排在别名档之后**是刻意的：这些名字在
  //        非本平台宿主上多半只是回落到 Noto/DejaVu，留它们等于留假宽度。
  //   500  其余（既不是别名也不在图里）。
  //   900  FONT_ICON —— 图标 / 符号字体（Marlett / Wingdings / Segoe MDL2 …）。
  //        真机上这些族**没有拉丁字形**，量拉丁正文必然回落到后备 ——
  //        声称它们"能渲染正文"本身就是新破绽，所以排到最后。
  var FONT_ALIAS = {
    'arial': 1, 'arial narrow': 1, 'times new roman': 1, 'courier new': 1,
    'palatino linotype': 1, 'book antiqua': 1, 'century schoolbook': 1,
    'helvetica': 1, 'helvetica neue': 1, 'times': 1, 'courier': 1,
    'palatino': 1, 'liberation sans': 1, 'liberation serif': 1, 'liberation mono': 1,
    'p052': 1, 'nimbus sans': 1, 'nimbus roman': 1, 'nimbus mono ps': 1,
    'c059': 1, 'urw bookman': 1, 'dejavu sans': 1, 'dejavu serif': 1,
    'dejavu sans mono': 1, 'bitstream vera sans': 1, 'noto sans': 1,
    'noto serif': 1, 'noto sans cjk sc': 1, 'noto serif cjk sc': 1,
    'noto sans mono cjk sc': 1, 'ubuntu': 1, 'ubuntu mono': 1, 'cantarell': 1,
    'freesans': 1, 'freeserif': 1, 'freemono': 1, 'wenquanyi micro hei': 1,
    'droid sans fallback': 1
  };

  var FONT_PREF = [
    'segoe ui', 'calibri', 'tahoma', 'verdana', 'georgia', 'consolas',
    'cambria', 'trebuchet ms', 'impact', 'microsoft yahei', '宋体', '微软雅黑',
    '黑体', 'malgun gothic', 'microsoft jhenghei', 'yu gothic', 'ms gothic',
    'segoe script', 'segoe print', 'ink free', 'constantia', 'candara', 'corbel',
    'franklin gothic medium', 'nirmala ui', 'mingliu-extb', 'lucida console',
    'lucida sans unicode', 'comic sans ms', 'arial black', 'ebrima', 'gadugi',
    'leelawadee ui', 'sylfaen', 'gabriola', 'sitka', 'mv boli', 'javanese text',
    'myanmar text', 'microsoft himalaya', 'mongolian baiti', 'century gothic',
    'pingfang sc', 'pingfang hk', 'menlo', 'monaco', 'sf pro text', '.sf ns',
    'lucida grande', 'geneva', 'futura', 'optima', 'baskerville', 'didot',
    'avenir', 'avenir next', 'gill sans', 'rockwell', 'skia', 'copperplate',
    'chalkboard', 'marker felt', 'papyrus', 'andale mono', 'american typewriter',
    'apple chancery', 'chalkduster', 'noteworthy', 'phosphate', 'trattatello',
    'brush script mt', 'snell roundhand', 'savoye let', 'signpainter',
    'stereo gothic', 'herculanum', 'luminari', 'cochin', 'damase', 'charcoal',
    'al bayan', 'apple sd gothic neo', 'applegothic', 'applemyungjo',
    'hoefler text'
  ];
  var FONT_PREF_INDEX = {};
  for (var _fpi = 0; _fpi < FONT_PREF.length; _fpi++) FONT_PREF_INDEX[FONT_PREF[_fpi]] = _fpi;

  var FONT_ICON = {
    'marlett': 1, 'webdings': 1, 'wingdings': 1, 'symbol': 1,
    'segoe mdl2 assets': 1, 'segoe ui symbol': 1, 'segoe ui emoji': 1,
    'segoe fluent icons': 1, 'apple symbols': 1, 'apple color emoji': 1,
    'noto color emoji': 1
  };

  // ---- 名字与形状一致性表（fix-shape 的核心新增）----
  //
  // ## 为什么必须有这两张表
  //
  // 上一轮（fix-fontdup）只按「三档浮点宽度签名」分组。它守住了"两族不同名却同宽"，
  // 却守不住更便宜的一层：**名字说自己是比例字体，量出来的却是等宽**。
  // 实测（accept-2026-12-07 §5.2 证据 B）：A2 的 Georgia / Malgun Gothic 每字符
  // advance 恒 43.348 / 43.200，i 与 m 同宽 —— 检测方一行
  //   ctx.measureText('i').width === ctx.measureText('m').width
  // 就识破。真 Georgia 的 i/m 是 0.31，真 Malgun Gothic 也是比例字体。
  //
  // 根因：内核 「--fingerprint-windows-font-metrics」 的度量替代表把**宿主没有的族**
  // 都兜到同一张字面（实测 attr-noflag.json：Georgia/Segoe Script/Malgun Gothic/
  // Verdana 三档签名全部等于 base）。于是"探测可渲染"为真、三档签名互异为真，
  // 但它们其实是同一张等宽后备 —— 浮点层看不出，形状层一眼看穿。
  //
  // 这两张表是**真实字体知识**（不是伪造数据）：
  //   - 等宽族表里的族，真机上 Latin 字形**等宽**；量出比例宽度 = 假；
  //   - 比例族表里的族，真机上**比例**；量出等宽 = 假。
  //   两张表由 inject/fonttables.go 生成，与 verify 探针共用同一份（见 FontProbeJS）。
  // 规则：形状与名字矛盾 → 一律砍。宁可少声称（能力弱），也不留"等宽 Georgia"
  // （结构可辨，一行 JS）。
  // 别名档内的**平台本族名**：同一张字面在 Windows / macOS 上有不同的正规名字
  // （Times New Roman ↔ Times、Courier New ↔ Courier、Arial ↔ Helvetica）。
  // 两者都是"真宽度"，但对齐当前声明的平台才自然 —— 在 macOS 档声称
  // 「Times New Roman 才是本族、Times 是别名」正是跨平台穿帮的形状。
  //
  // 只在**同档内**做 tiebreak（别名 > 别名本族 > 别名非本族 > 真机常见族 > 其余 >
  // 图标），不跨档 —— 否则又会把 Noto 回落族抬到 Liberation 前面去。
  var FONT_NATIVE_WIN = {
    'arial': 1, 'arial narrow': 1, 'times new roman': 1, 'courier new': 1,
    'palatino linotype': 1, 'book antiqua': 1, 'century schoolbook': 1
  };
  var FONT_NATIVE_MAC = {
    'helvetica': 1, 'helvetica neue': 1, 'times': 1, 'courier': 1,
    'palatino': 1, 'geneva': 1, 'lucida grande': 1, 'monaco': 1, 'menlo': 1
  };
  var FONT_NATIVE = (CFG.platform === 'MacIntel') ? FONT_NATIVE_MAC : FONT_NATIVE_WIN;

  // fontRank 给出一个族名在同宽组里的优先级（小=优先留）。
  //
  // 分档刻意留出量级空档（0/1 → 100+ → 500 → 900），这样以后往任何一档里
  // 插名字都不会意外跨档。
  function fontRank(fam) {
    var k = String(fam).toLowerCase();
    if (FONT_ALIAS[k]) return FONT_NATIVE[k] ? 0 : 1;
    var pi = FONT_PREF_INDEX[k];
    if (typeof pi === 'number') return 100 + pi;
    if (FONT_ICON[k]) return 900;
    return 500;
  }

  // ---- 探测本体（fix-shape）----
  //
  // ## 为什么这里只剩一层薄壳
  //
  // 四道判据（可渲染 / 名字-形状 / 形状类 / 12px 整数宽）的**唯一实现**是
  // nxFontProbe（由 FontProbeJS 生成、注入在脚本顶部）。verify 探针用的是同一段
  // 文本 —— 两处重写必然漂移：实测按候选表算会把注入层早就砍掉的族重新算成
  // "6 个矛盾族"，于是在正确的实现上报出一条红字。
  //
  // 这层壳只做两件事：造测量上下文、把 rank/canon 优先级喂进去。
  //
  // 返回 null 表示"探测不可用"（canvas / 上下文取不到），调用方据此退回空集合。
  //
  // ## fix-check：测量上下文也只有一个（check 与探测共用）
  //
  // 上一版的错误是 check 另起一套判据（先查候选表、再单族探测），而探测走另一套。
  // 现在两条通路共用**同一个**测量上下文与**同一份**基线（nxFontMeasureBase），
  // 于是 check(f) === nxFontRenderable(f) 与探测里的"可渲染"是同一句话。
  var NX_FONT_MEAS = null;
  function nxFontMeasureCtx() {
    if (NX_FONT_MEAS) return NX_FONT_MEAS;
    if (!HAS_DOM) return null;
    var cv, ctx;
    try {
      cv = document.createElement('canvas');
      ctx = cv.getContext('2d');
    } catch (e) { return null; }
    if (!ctx || typeof ctx.measureText !== 'function') return null;

    // 必须用原型上的**原始** measureText：patchCanvas 之后实例上已是我们的包装。
    // 探测走原始值，"声称"与"绘制"才不会因为将来的包装改动而分叉。
    var mtext = ctx.measureText;
    try {
      var d = Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype, 'measureText');
      if (d && typeof d.value === 'function') mtext = d.value;
    } catch (e) {}

    var base = null;
    try { base = nxFontMeasureBase(ctx, mtext); } catch (e) { base = null; }
    if (!base) return null;
    NX_FONT_MEAS = { ctx: ctx, mtext: mtext, base: base };
    return NX_FONT_MEAS;
  }

  function probeRenderable(cands) {
    var out = [];
    if (!HAS_DOM) return out;
    var meas = nxFontMeasureCtx();
    if (!meas) return null;

    var res = null;
    try { res = nxFontProbe(cands, meas.ctx, meas.mtext, fontRank, meas.base); } catch (e) { return null; }
    if (!res || !res.survivors) return null;

    // 按 inject 侧优先级重排：nxFontProbe 只保证"同类留一个"，留谁由输入顺序
    // 决定；这里用 fontRank/fontCanon 先把候选按优先级排好再喂进去，等价于
    // "同组保留优先级最高的那个"，但判定逻辑仍然只有一份。
    FONT_DROPPED = res.dropped;
    // 可渲染集合也在这里落缓存 —— check() 之后只查它，不再跑 canvas。
    FONT_RENDER_SET = res.renderable || [];
    return res.survivors;
  }

  // FONT_DROPPED 记录每族被哪一道判据砍掉（仅模块内可见，不暴露到 window）。
  var FONT_DROPPED = null;

  function patchFonts() {
    if (!HAS_DOM) return;
    var fonts = document.fonts;
    if (!fonts) return;
    var CANDIDATES = CFG.fontFamilies || [];
    if (!CANDIDATES.length) return;

    // ---- 1) 探测一次，缓存 ----
    //
    // 必须缓存：check() 会被检测站对**每个**候选族各调一次（creepjs 的
    // getFontFaceLoadFonts 一轮 60+ 次），每次都跑 canvas 测宽会让首屏卡住；
    // 而且重复探测会因 @font-face 异步就绪而结果漂移。
    //
    // ## fix-check：缓存的是**两张**集合，不是一张
    //
    //   FONT_PROBE         → 批次存活集（形状类/12px 去重后的"声称面"，
    //                        只用于诊断与被砍清单，**不再驱动 check()**）
    //   FONT_RENDER_CACHE  → 真实可渲染集（画得出非后备宽度 = 画得出）
    //
    // 上一版把这两者当成一回事，于是"被批次砍掉但画得出来"的族在 check() 上
    // 一律答 false —— 实测 14–26 个「check 说不存在、measureText 说有」。
    // 现在 check 只读 FONT_RENDER_CACHE：一次探测，之后全是 O(1) 查表。
    var FAMILIES, RENDERABLE;
    if (FONT_PROBE) {
      FAMILIES = FONT_PROBE;
      RENDERABLE = FONT_RENDER_SET || [];
    } else {
      var probed = probeRenderable(CANDIDATES);
      // 探测不可用（canvas 坏）→ **不声称任何字体** 比"声称全表"安全：
      // size=0 只出现在没有系统字体注册的宿主上（是"能力弱"），
      // 而"声称 51 个、32 个画不出来"是一测就破的谎言。
      FAMILIES = probed || [];
      FONT_PROBE = FAMILIES;
      RENDERABLE = FONT_RENDER_SET || [];
    }

    // 真实可渲染集合 → 小写索引。check() 的**唯一**判据（O(1)）。
    var RENDER_SET = {};
    for (var ri = 0; ri < RENDERABLE.length; ri++) {
      RENDER_SET[String(RENDERABLE[ri]).toLowerCase()] = 1;
    }

    // 家族名 → 小写索引。**只用于诊断**（FONT_PROBE 是"本批候选里探测留下谁"），
    // 不再是 check() 的判据 —— check 走可渲染集（见 renderableFamily）。
    var KNOWN = {};
    for (var i = 0; i < FAMILIES.length; i++) {
      KNOWN[String(FAMILIES[i]).toLowerCase()] = true;
    }

    // 关于"否定表"：**刻意不存在**。
    //
    // 旧实现维护了一张 FOREIGN 表（"Windows 上不该有 Helvetica/Menlo/PingFang"），
    // 用它给 check 补 false。问题是它与**渲染**不共源：本机 fontconfig 会把
    // Helvetica 别名到 Liberation Sans（实测 hole-A2.json：renders=true），
    // 于是 check 说 false、画得出来 —— 又是一处"两个 API 互相打脸"，
    // 只是从 51 个空壳缩到了 1 个。现在 check 与 forEach 共用同一份探测结果，
    // 表里有什么就是什么，不再有第二份手工维护的名单。

    // 从 font 简写里抽族名：'12px Segoe UI' → 'Segoe UI'；
    // 'bold 16px/1.4 "Arial", sans-serif' → 'Arial'。
    //
    // 原生 fonts.check(font) 的 font 参数就是 CSS font 简写，所以解析规则必须
    // 和 CSS 一致：先吃掉 "大小[/行高]" 这一对，前面的是字重/风格，后面的是族名。
    function familyOf(shorthand) {
      var s = String(shorthand == null ? '' : shorthand).trim();
      if (!s) return '';
      var m = /(\d+(?:\.\d+)?(?:px|pt|em|rem|%|vw|vh|ex|ch))\s*(?:\/\s*\S+)?\s+(.*)$/.exec(s);
      if (m) {
        s = m[2];
      } else {
        s = s.replace(/\b(bold|bolder|lighter|italic|oblique|normal|small-caps)\b/gi, ' ');
      }
      s = s.split(',')[0];
      return s.replace(/["']/g, '').trim();
    }

    // isGenericFamily 只回答 CSS 通用族（sans-serif / monospace…）—— 原生恒 true。
    // 具体族名的存在性**一律**走探测，这里不掺和。
    function isGenericFamily(fam) {
      var k = String(fam).toLowerCase();
      return k === "sans-serif" || k === "serif" || k === "monospace" ||
        k === "cursive" || k === "fantasy" || k === "system-ui" ||
        k === "ui-sans-serif" || k === "ui-serif" || k === "ui-monospace";
    }

    // ---- 2) check(font, text?) ----
    //
    // 真机的语义本来就是这样：document.fonts 只装页面上声明的 FontFace（空白页
    // size=0），而 check() 问的是"这个字体能不能排版"（系统字体也算）。两者无关，
    // 各自正确 —— 前两轮的错误都是把"朝 check 的白名单"与"可渲染集合"当成一套。
    //
    // 本节的分流点见下面「第三条路」：候选表内实测，表外交回宿主。
    var CHECK_CACHE = {};
    // 原生 FontFace.load / status / loaded 的引用必须在任何补丁前固定；
    // 2b 的 load 对齐与 candidate 的本地字体安装面探测共用这几份原始实现。
    var FaceProto = (typeof FontFace !== 'undefined' && FontFace.prototype) ? FontFace.prototype : null;
    var origLoad = (FaceProto && typeof FaceProto.load === 'function') ? FaceProto.load : null;
    var stDesc = FaceProto ? Object.getOwnPropertyDescriptor(FaceProto, 'status') : null;
    var ldDesc = FaceProto ? Object.getOwnPropertyDescriptor(FaceProto, 'loaded') : null;
    var origStatusGet = (stDesc && typeof stDesc.get === 'function') ? stDesc.get : null;
    var origLoadedGet = (ldDesc && typeof ldDesc.get === 'function') ? ldDesc.get : null;
    var LOAD_OVERRIDE = (typeof WeakMap === 'function') ? new WeakMap() : null;
    var LOCAL_LOAD_CACHE = {};

    function nativeStatusOf(face) {
      try { return origStatusGet.call(face); } catch (e) { return null; }
    }

    // Chromium 的 local() 只认完整字面名，图标字体（Segoe MDL2 Assets 等）
    // 量拉丁正文会回落，所以 nxFontRenderable 判 false；但原生 local() 明明
    // 能加载它。这里用原生 load() 的同步 status 作为安装面补充判据：
    // 只对候选表内的名字调用一次并缓存，不伪造 Faces，也不影响表外名字。
    function nativeLocalLoadable(fam) {
      var k = String(fam).toLowerCase();
      if (Object.prototype.hasOwnProperty.call(LOCAL_LOAD_CACHE, k)) {
        return LOCAL_LOAD_CACHE[k] === true;
      }
      var ok = false;
      if (FaceProto && origLoad && origStatusGet && typeof FontFace === 'function') {
        try {
          var esc = String(fam).replace(/\\/g, '\\\\').replace(/"/g, '\\"');
          var probe = new FontFace("__nx_local_probe__", 'local("' + esc + '")');
          var p = origLoad.call(probe);
          // 未安装族会同步进入 error 并返回 rejected Promise；挂空处理器，
          // 避免探测本身制造 unhandledrejection。
          try { p.then(function () {}, function () {}); } catch (e) {}
          ok = (nativeStatusOf(probe) === 'loaded');
        } catch (e) { ok = false; }
      }
      LOCAL_LOAD_CACHE[k] = ok;
      return ok;
    }

    // ## 第三条路：check() 按"这个名字归谁管"分流，而不是按"我们声称不声称"
    //
    // 前面两版各对一半、各错一半，而错的那一半恰好是同一个错法：
    // **把"我们声称谁"当成了 check() 的判据**。
    //
    //   fix-shape   声称面 6（对）＋ 候选表内一律按声称面答 false（错）
    //                 → 14–26 个「check=false 但画得出来」
    //   fix-check   声称面回 20（错）＋ check 实测（对）
    //                 → 等宽退化 6 / 12px 20 名只剩 7 个整数宽
    //
    // 两条 P0 的公共前提是同一句错话：**check() 的回答必须与枚举面一致**。
    // 真机上它不是 —— document.fonts 只装页面声明的 FontFace（空白页 0），
    // 而 check() 问的是"这个名字能不能排版"（系统字体也算），两者本来无关。
    //
    // 所以分流点选在**候选表的边界**，不是声称面的边界：
    //
    //   候选表内（CANDIDATES，注入时一次性探过）
    //       → 答**实测**（RENDER_SET 快路 / 未命中时 nxFontRenderable 缓存）。
    //         这些名字是我们主动接管的，检测方一定会拿它们与 measureText 交叉比，
    //         所以必须与渲染逐字节同源。
    //   候选表外（页面自己问的宿主名：DejaVu Sans / 黑体 / NoSuchFontXYZ…）
    //       → **交回宿主**（Reflect.apply 原生 check）。我们没接管过这些名字，
    //         就不该替宿主回答。宿主 fontconfig 对任意名恒答 true —— 那是宿主自己
    //         的行为，裸核一模一样，**不构成区分信号**（rootcause raw/J：
    //         无扩展、无 --fingerprint、checkNoSuch=true、checkTrue=51/51）。
    //
    // 为什么"表外一律转发"不会造出矛盾：
    //   交叉表只覆盖候选族（各档 51/66 个），表外名字不在计数里；而表外的
    //   「check 与可渲染」两边都取宿主真相（check 转发宿主、渲染本来就是宿主画的），
    //   同源 → 真空里不可能分叉。
    //
    // 为什么"表内一律实测"不会造出矛盾：
    //   与 fix-check 相同 —— 判据与探测里的 nxFontSig 是同一个函数、同一个测量
    //   上下文、同一份基线，两个方向都不成立。
    //
    // ## 一处必须写清的取舍（诚实记账）
    //
    // 表内实测意味着 check=true 的名字（A2: 20）**多于**声称面（6）。这是真相：
    // 那 14 个被形状类/12px 去重砍掉的族确实画得出来，答案只能是 true。
    // 想让它变 false，唯一办法就是 fix-shape 的老路（按声称面否定），而那会立刻
    // 造出 14 个「check=false 但画得出来」—— 比等宽退化便宜一个量级就被枚举。
    // 所以「check=true 数 > 声称面」是这条路上**唯一自洽**的形状。
    var CAND_SET = {};
    for (var ci = 0; ci < CANDIDATES.length; ci++) {
      CAND_SET[String(CANDIDATES[ci]).toLowerCase()] = 1;
    }

    // 表内：实测（与探测同源）。表外：交回宿主（调用方用 origCheck）。
    // 返回 {mine:true, ok:bool} 表示"我们自己答"，{mine:false} 表示"该问宿主"。
    function renderableFamily(fam) {
      var k = fam.toLowerCase();
      // 快路：候选表内的族在注入时已一次性探过 → O(1) 查表，不碰 canvas。
      // 这是 check() 被高频调用（一次检测跑几百次）时不掉帧的关键。
      if (Object.prototype.hasOwnProperty.call(RENDER_SET, k)) return { mine: true, ok: true };
      if (!Object.prototype.hasOwnProperty.call(CAND_SET, k)) return { mine: false, ok: false };
      if (Object.prototype.hasOwnProperty.call(CHECK_CACHE, k)) {
        return { mine: true, ok: CHECK_CACHE[k] === true };
      }
      // 候选表内但不在可渲染快路（探测不可用 / 名字大小写变体）：实测一次再缓存。
      var ok = false;
      var meas = nxFontMeasureCtx();
      if (meas) {
        try { ok = nxFontRenderable(fam, meas.ctx, meas.mtext, meas.base) === true; } catch (e) { ok = false; }
      }
      if (!ok) {
        try { ok = nativeLocalLoadable(fam) === true; } catch (e) { ok = false; }
      }
      CHECK_CACHE[k] = ok;
      return { mine: true, ok: ok };
    }

    var origCheck = fonts.check;
    var patchedCheck = mkMethod("check", 1, function (font, text) {
      var fam = familyOf(font);
      if (!fam) {
        // 空/非法简写：原生抛 SyntaxError（实测 "Could not resolve ... as a font"）。
        // 保留这个语义，页面靠它判断参数校验有没有坏。
        if (origCheck) return origCheck.apply(this, arguments);
        return false;
      }
      if (isGenericFamily(fam)) return true;
      var verdict = renderableFamily(fam);
      if (!verdict.mine) {
        // 表外名字：**宿主自己的答案**。原生引用在 patch 前保存（origCheck），
        // 用 Reflect.apply 调用，接收者与参数原样透传 —— 语法合法性也由它判。
        if (!origCheck) return false;
        var nat;
        try { nat = Reflect.apply(origCheck, this, arguments); }
        catch (e) { throw scrubThrow(e); }
        return nat === true;
      }
      if (verdict.ok) return true;
      // 表内、实测说画不出来：仍让原生判一次语法合法性（非法简写要抛），
      // 但它返回的 true 一律不采纳（内核 check 恒真，表内由我们负责）。
      if (origCheck) {
        try { Reflect.apply(origCheck, this, arguments); } catch (e) { throw scrubThrow(e); }
      }
      return false;
    });
    // FontFaceSet 在个别 headless 构建里不是全局构造器；退回实例原型。
    var FSP = (typeof FontFaceSet !== 'undefined' && FontFaceSet.prototype)
      ? FontFaceSet.prototype : (Object.getPrototypeOf(fonts) || null);
    if (!FSP) return;
    defMethod(FSP, 'check', patchedCheck);

    // ---- 2b) FontFace.load：候选表内「可渲染但 local() 失败」的族与 check 对齐 ----
    //
    // Chromium 150 / Windows 实测（裸内核与 whorl 一致）：
    //   document.fonts.check('0px "Yu Gothic"') === true
    //   canvas measureText('Yu Gothic') 量出与后备不同的真实宽度
    //   new FontFace('Yu Gothic', 'local("Yu Gothic")').load() → NetworkError
    // 原因是 local() 只认完整字面名（"Yu Gothic Regular" 才能成功），而 CSS 族名
    // "Yu Gothic" 可以正常匹配到该族。候选表内的族如果 check() 由 renderableFamily()
    // 判为可渲染，load() 却与它相反，检测方就会得到 check/load 分叉。
    //
    // 只接管候选表内、renderableFamily() 判 ok 且原生 load() 同步进入 error 的实例：
    //   1. 原生 local() 失败是同步的（调用返回后 status 已是 error）；异步网络失败
    //      （url(...) 的字体）不在此列，继续原样 reject，避免把坏 URL 变成成功。
    //   2. 对齐结果用原型 getter + WeakMap 表达，不在实例上挂自有 status 属性
    //      （原生 face 的 Object.getOwnPropertyNames 为空，自有属性本身就是破绽）。
    //   3. document.fonts 完全不碰：load() 仍不把 face 加进 FontFaceSet（空白页 size 0）。
    //   4. 表外名字、renderable=false 的候选（如 Sitka）、原生已成功的族全部原样透传。
    if (FaceProto && origLoad) {
      if (LOAD_OVERRIDE && origStatusGet && origLoadedGet) {
        function loadFamilyOf(face) {
          var f = null;
          try { f = face.family; } catch (e) { return ''; }
          if (typeof f !== 'string') return '';
          return f.replace(/^["']|["']$/g, '').trim();
        }
        var patchedLoad = mkMethod("load", 0, function () {
          var face = this;
          if (LOAD_OVERRIDE.has(face)) return LOAD_OVERRIDE.get(face);
          var fam = loadFamilyOf(face);
          var verdict = fam ? renderableFamily(fam) : null;
          var pr = origLoad.apply(face, arguments);
          if (!verdict || !verdict.mine || !verdict.ok) return pr;
          if (nativeStatusOf(face) !== 'error') return pr;
          // 原生 load() 返回的 Promise 已 rejection；丢弃前挂空处理器，避免
          // unhandledrejection 把「我们刚对齐成功的族」暴露成第二条可见失败。
          try { pr.then(function () {}, function () {}); } catch (e) {}
          var resolved = Promise.resolve(face);
          LOAD_OVERRIDE.set(face, resolved);
          return resolved;
        });
        defGetter(FaceProto, 'status', mkGetter('status', function () {
          if (LOAD_OVERRIDE.has(this)) return 'loaded';
          return origStatusGet.call(this);
        }));
        defGetter(FaceProto, 'loaded', mkGetter('loaded', function () {
          var ov = LOAD_OVERRIDE.get(this);
          if (ov) return ov;
          return origLoadedGet.call(this);
        }));
        defMethod(FaceProto, 'load', patchedLoad);
      }
    }

    // ---- 3) FontFaceSet 的内容语义：**不再伪造系统字体 ----
    //
    // ## 上一版错在哪（accept-2026-12-07 §7.4 / 未验项 4）
    //
    // 旧实现把 12 个系统族名塞进 FACES，然后 「size」 报 FACES.length —— 于是
    // **空白页 「document.fonts.size」 = 12**，而真 Chrome 是 **0**。
    // 一行 「document.fonts.size === 0」 就识破，完全不需要任何基线。
    //
    // 真实语义是三条互相独立的通路：
    //   1. FontFaceSet 的**内容** = 页面上**声明的** FontFace（「new FontFace」 +
    //      「add()」、或 「@font-face」 规则被用到时自动装载）。空白页没有任何声明
    //      → size 0、「[...document.fonts]」 为空。
    //   2. 「check(font)」 = "这个字体能不能用来排版"，**包括系统字体**。它对系统
    //      字体返回 true 与 FontFaceSet 内容无关 —— 这正是真机上
    //      "空页 size=0 但 check('12px Arial')=true" 的形状。
    //   3. 渲染（measureText）走系统字体栈，与 FontFaceSet 无关。
    //
    // 所以这里**完全不碰** size / forEach / entries / values / keys / iterator /
    // has —— 全部交回原生。系统字体的可查询性只体现在 check()（见第 2 段）。
    //
    // 代价（诚实记录）：「document.fonts」 不再枚举我们声称的 12 个族，于是
    // 「枚举数」不再是 12 而是 0；六者相等里那一项改成"空白页 size === 0"。
    // 这是**修对了**，不是退步：旧的那个 12 本身就是最大的破绽。
    //
    // 唯一需要补的是 「add/delete/clear」 后的 size 同步 —— 原生本来就对，
    // 但我们没有替换它们，所以这里**不需要任何代码**。留着这段注释是为了
    // 阻止下一个人又"为了让 check 有内容"把 FACES 塞回来。

    // ---- 4) forEach / entries / values / keys / [Symbol.iterator] ----
    // 刻意不接管。原生 FontFaceSet 的迭代器语义（值即键、entries 返回
    // [FontFace, FontFace]）已经由内核实现，任何替身都只会多出一层可辨形状。
    //
    // 旧的 makeFace/FACES 整块已删除，见上一条注释。

    // ---- 5) has(face) ----
    // 同样不接管：原生 has() 只查 FontFaceSet 内容（空白页恒 false），
    // 语义与 size 一致。旧实现用 KNOWN（系统字体表）回答 has()，与 size 一并对不上
    // 「FontFaceSet 内容 = 已声明 FontFace」这句话。
  }


  // =========================================================
  // 9f) 触控信号同向（复测 N5）
  // =========================================================
  //
  // 只在 maxTouchPoints > 0 的档位装：0 档保持内核现状 —— 没有 ontouchstart
  // 就是真机台式机的正确形状，多装一个反而造出"0 个触点却有触控事件"的新矛盾。
  function patchTouch() {
    if (!HAS_DOM) return;
    var TP = 0;
    try { TP = Number(CFG.maxTouchPoints) || 0; } catch (e) { TP = 0; }
    if (!(TP > 0)) return;

    // 内核自己已经装过（--touch-events=enabled）就一个字节都不动：
    // 原生实现比我们的替身完整（真事件派发、真 handler 槽、真 preventDefault）。
    try { if ('ontouchstart' in G) return; } catch (e) {}

    var TYPES = ['touchstart', 'touchmove', 'touchend', 'touchcancel'];
    var PROPS = ['ontouchstart', 'ontouchmove', 'ontouchend', 'ontouchcancel'];

    // 原生 addEventListener 用于把 handler 接到真实事件流上（见 setter 的桥接）。
    var nativeAdd = null, nativeRemove = null;
    try {
      nativeAdd = EventTarget.prototype.addEventListener;
      nativeRemove = EventTarget.prototype.removeEventListener;
    } catch (e) {}

    // handler 存储：原生 handler 槽不是可见的自有属性，所以用 WeakMap 存放。
    // 键是 (对象) → { 'ontouchstart': fn, ... }，每个对象一份。
    var SLOTS = new WeakMap();

    function slotsOf(obj) {
      var s = SLOTS.get(obj);
      if (!s) { s = {}; SLOTS.set(obj, s); }
      return s;
    }

    // 造一对原生形状的 getter/setter：
    //   name = 'get ontouchstart' / 'set ontouchstart'，无 prototype，
    //   length 0 / 1 —— 与原生 EventHandler 访问器一致（mkGetter 只能造 getter）。
    function makeHandlerAccessor(prop) {
      var holder = {
        get v() {
          try {
            var self = this;
            if (self === null || self === undefined) return null;
            if (typeof self !== 'object' && typeof self !== 'function') {
              throw scrubThrow(new TypeError('Illegal invocation'));
            }
            var s = SLOTS.get(self);
            var fn = s && s[prop];
            return (typeof fn === 'function') ? fn : null;
          } catch (e) { throw scrubThrow(e); }
        },
        set v(val) {
          try {
            var self = this;
            if (self === null || self === undefined) {
              throw scrubThrow(new TypeError('Illegal invocation'));
            }
            if (typeof self !== 'object' && typeof self !== 'function') {
              throw scrubThrow(new TypeError('Illegal invocation'));
            }
            var s = slotsOf(self);
            var prev = s[prop];
            // 事件类型：'ontouchstart' → 'touchstart'
            var evType = prop.slice(2);
            if (typeof prev === 'function' && nativeRemove) {
              try { nativeRemove.call(self, evType, prev); } catch (e) {}
            }
            // 原生 EventHandler 语义：非可调用值一律存 null（实测 42 / {} / 'x' 都读回 null）。
            var next = (typeof val === 'function') ? val : null;
            s[prop] = next;
            if (next && nativeAdd) {
              try { nativeAdd.call(self, evType, next); } catch (e) {}
            }
          } catch (e) { throw scrubThrow(e); }
        }
      };
      var desc = Object.getOwnPropertyDescriptor(holder, 'v');
      markNative(desc.get, 'get ' + prop, 0);
      markNative(desc.set, 'set ' + prop, 1);
      return { get: desc.get, set: desc.set };
    }

    function installOn(obj, props) {
      if (!obj) return;
      for (var i = 0; i < props.length; i++) {
        var prop = props[i];
        var have = false;
        try { have = Object.prototype.hasOwnProperty.call(obj, prop); } catch (e) {}
        if (have) continue;
        var acc = makeHandlerAccessor(prop);
        try {
          Object.defineProperty(obj, prop, {
            get: acc.get, set: acc.set, enumerable: true, configurable: true
          });
        } catch (e) {}
      }
    }

    // 三处位置与真机一致（out/bare3-touchdesc.json）：
    //   window 上是**自有**访问器；Document.prototype / HTMLElement.prototype 上各一个。
    // 少装 HTMLElement.prototype 会让 "ontouchstart in document.createElement(div)" 这条判断
    // 变成 false —— 而真机是 true（页面常用这条判断"有没有触控支持"）。
    installOn(G, PROPS);
    try { if (typeof Document !== 'undefined' && Document.prototype) installOn(Document.prototype, PROPS); } catch (e) {}
    try { if (typeof HTMLElement !== 'undefined' && HTMLElement.prototype) installOn(HTMLElement.prototype, PROPS); } catch (e) {}

    // ---- createEvent('TouchEvent') ----
    //
    // 真机（触控开启）返回一个 [object TouchEvent]，可再 initEvent 设 type；
    // 未开启时抛 NotSupportedError（实测 out/bare3-createevent.json 与 out/cev.json）。
    // creepjs 的 hasTouch() 判据就是 'ontouchstart' in window && !!document.createEvent('TouchEvent')
    // —— 只装 handler 不补这一条，它仍会判"没有触控"，矛盾只是换了个地方藏。
    try {
      if (typeof Document !== 'undefined' && Document.prototype &&
          typeof Document.prototype.createEvent === 'function' &&
          typeof TouchEvent !== 'undefined') {
        var origCreateEvent = Document.prototype.createEvent;
        defMethod(Document.prototype, 'createEvent', mkMethod('createEvent', 1, function (type) {
          var t = String(type == null ? '' : type);
          if (t.toLowerCase() === 'touchevent') {
            // 接收者校验：原生在非 Document 上抛 Illegal invocation。
            if (!this || typeof this.createElement !== 'function') {
              throw scrubThrow(new TypeError('Illegal invocation'));
            }
            var ev = new TouchEvent('');
            try { ev.initEvent('', false, false); } catch (e) {}
            return ev;
          }
          return origCreateEvent.apply(this, arguments);
        }));
      }
    } catch (e) {}
  }


  // =========================================================
  // 9d) Permissions + Geolocation（FEATURES #29）
  // =========================================================
  function patchGeo() {
    if (!HAS_DOM) return;
    var STATE = CFG.geoState || 'prompt';

    // ---- 1) Permissions.query('geolocation') ----
    if (typeof Permissions !== 'undefined' && Permissions.prototype.query) {
      var origQuery = Permissions.prototype.query;
      defMethod(Permissions.prototype, 'query', mkMethod('query', 1, function (params) {
        var name = params && params.name;
        if (name === 'geolocation') {
          // 返回一个 PermissionStatus 形状的对象（state 是 getter、ondownchange 可挂）。
          var st;
          var StatusCtor = (typeof PermissionStatus !== 'undefined') ? PermissionStatus : null;
          st = StatusCtor && StatusCtor.prototype ? Object.create(StatusCtor.prototype) : {};
          try {
            Object.defineProperty(st, 'state', {
              get: mkGetter('state', function () { return STATE; }),
              enumerable: true, configurable: true
            });
            Object.defineProperty(st, 'name', {
              get: mkGetter('name', function () { return 'geolocation'; }),
              enumerable: true, configurable: true
            });
            Object.defineProperty(st, 'onchange', {
              value: null, writable: true, enumerable: true, configurable: true
            });
          } catch (e) {}
          return Promise.resolve(st);
        }
        // 其它权限原样转发（接收者校验靠原生自己抛）。
        return origQuery.apply(this, arguments);
      }));
    }

    if (STATE === 'prompt') {
      // ask：原生行为，一个字节都不改（见上方注释）。
      return;
    }

    var geo = G.navigator && G.navigator.geolocation;
    if (!geo) return;
    var GeoCtor = (typeof Geolocation !== 'undefined') ? Geolocation : null;
    var proto = (GeoCtor && GeoCtor.prototype) ? GeoCtor.prototype
              : (Object.getPrototypeOf(geo) || null);
    if (!proto) return;

    function nowMs() { return Date.now(); }

    function makePosition() {
      var lat = Number(CFG.geoLat) || 0;
      var lon = Number(CFG.geoLon) || 0;
      var pos;
      var PosCtor = (typeof GeolocationPosition !== 'undefined') ? GeolocationPosition : null;
      pos = PosCtor && PosCtor.prototype ? Object.create(PosCtor.prototype) : {};
      var coords;
      var CoordsCtor = (typeof GeolocationCoordinates !== 'undefined') ? GeolocationCoordinates : null;
      coords = CoordsCtor && CoordsCtor.prototype ? Object.create(CoordsCtor.prototype) : {};
      var cprops = [
        ['latitude', lat], ['longitude', lon],
        // 精度米：真实 GPS/WiFi 定位在城市级是 20-2000m。恒 0 或恒 1 都假。
        ['accuracy', 30],
        ['altitude', null], ['altitudeAccuracy', null], ['heading', null], ['speed', null]
      ];
      for (var i = 0; i < cprops.length; i++) {
        try {
          Object.defineProperty(coords, cprops[i][0], {
            get: mkGetter(cprops[i][0], (function (v) { return function () { return v; }; })(cprops[i][1])),
            enumerable: true, configurable: true
          });
        } catch (e) {}
      }
      try {
        Object.defineProperty(pos, 'coords', {
          get: mkGetter('coords', function () { return coords; }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(pos, 'timestamp', {
          get: mkGetter('timestamp', function () { return nowMs(); }),
          enumerable: true, configurable: true
        });
      } catch (e) {}
      return pos;
    }

    function makeError() {
      // 真机的 GeolocationPositionError 是 DOMException 之外的独立类型，
      // code/message 都是只读 getter，PERMISSION_DENIED 常量挂在构造器上。
      var e;
      var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
      e = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
      var eprops = [['code', 1], ['message', 'User denied Geolocation'], ['PERMISSION_DENIED', 1]];
      for (var i = 0; i < eprops.length; i++) {
        try {
          Object.defineProperty(e, eprops[i][0], {
            get: mkGetter(eprops[i][0], (function (v) { return function () { return v; }; })(eprops[i][1])),
            enumerable: true, configurable: true
          });
        } catch (err) {}
      }
      return e;
    }

    var watching = {};

    function invoke(success, error, delayed, val, isErr) {
      // 真机的回调是**异步**的（至少一个任务之后）。同步回调是明显的破绽。
      setTimeout(function () {
        try {
          if (isErr) {
            if (typeof error === 'function') error(val);
          } else {
            if (typeof success === 'function') success(val);
          }
        } catch (e) {}
      }, delayed);
    }

    defMethod(proto, 'getCurrentPosition', mkMethod('getCurrentPosition', 1, function (success, error, options) {
      if (STATE === 'denied') {
        invoke(success, error, 0, makeError(), true);
        return undefined;
      }
      // granted：有坐标就给，没坐标（autoIpMatch 但代理没给经纬度）就报
      // POSITION_UNAVAILABLE(code 2) —— 比编一个 (0,0) 诚实。
      if (!CFG.geoValid) {
        var e2;
        var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
        e2 = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
        try {
          Object.defineProperty(e2, 'code', {
            get: mkGetter('code', function () { return 2; }), enumerable: true, configurable: true
          });
          Object.defineProperty(e2, 'message', {
            get: mkGetter('message', function () { return 'Position unavailable'; }),
            enumerable: true, configurable: true
          });
        } catch (err) {}
        invoke(success, error, 0, e2, true);
        return undefined;
      }
      invoke(success, error, 0, makePosition(), false);
      return undefined;
    }));

    defMethod(proto, 'watchPosition', mkMethod('watchPosition', 1, function (success, error, options) {
      var id = Math.floor(Math.random() * 2147483647) + 1;
      if (STATE === 'denied') {
        invoke(success, error, 0, makeError(), true);
        return id;
      }
      if (!CFG.geoValid) {
        var e3;
        var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
        e3 = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
        try {
          Object.defineProperty(e3, 'code', {
            get: mkGetter('code', function () { return 2; }), enumerable: true, configurable: true
          });
        } catch (err) {}
        invoke(success, error, 0, e3, true);
        return id;
      }
      // 真机 watch 每 ~1s 回调一次。这里只回一次首个位置，然后按 1s 间隔
      // 重复（坐标不变但 timestamp 每次不同 —— 静止设备的真实形状）。
      watching[id] = true;
      (function loop() {
        if (!watching[id]) return;
        invoke(success, error, 0, makePosition(), false);
        setTimeout(loop, 1000);
      })();
      return id;
    }));

    defMethod(proto, 'clearWatch', mkMethod('clearWatch', 1, function (id) {
      delete watching[id];
    }));
  }


  // =========================================================
  // 9e) navigator.storage.estimate()（审计问题 2：storage-quota 零消费）
  // =========================================================
  function patchStorage() {
    if (!CFG.storageEstimateOn) return;
    if (!HAS_DOM) return;

    // 非安全上下文（http://）里 navigator.storage 不存在 —— 这时**不能**补，
    // "http 页面里凭空有 storage API"本身就是破绽。
    var nav = G.navigator;
    if (!nav || !nav.storage) return;
    var SM = (typeof StorageManager !== 'undefined') ? StorageManager : null;
    var proto = (SM && SM.prototype) ? SM.prototype : Object.getPrototypeOf(nav.storage);
    if (!proto) return;
    var origEstimate = proto.estimate;
    if (typeof origEstimate !== 'function') return;

    var QUOTA = Number(CFG.storageQuotaBytes) || 0;
    var USAGE = Number(CFG.storageUsageBytes) || 0;
    if (QUOTA <= 0) return;
    if (USAGE <= 0 || USAGE > QUOTA) {
      // 兜底：quota 的 5%（Go 侧正常不会走到这里，但绝不允许 usage > quota）
      USAGE = Math.floor(QUOTA / 20);
    }

    // 返回对象每次**新建**：原生也是每次给一个新对象（页面可能改它）。
    // 但数值恒定 —— 同环境连读多次必须逐字节相同。
    //
    // 只有 usage / quota 两个自有属性：Chrome 的 estimate() 返回的就是
    // {usage, quota}，多塞一个 details:undefined 会让 'details' in obj 变成
    // true —— 那是一眼可辨的形状差异（ownKeys 差一项）。
    function makeEstimate() {
      return { usage: USAGE, quota: QUOTA };
    }

    defMethod(proto, 'estimate', mkMethod('estimate', 0, function () {
      // 接收者校验：原生在错误接收者上抛 TypeError（Illegal invocation）。
      //
      // 判据用形状而不是 instanceof：跨 realm / sandbox iframe 里 StorageManager
      // 是另一个 realm 的构造器，instanceof 会把合法接收者误判成非法
      // （与 brandVia 注释里同一个理由）。真机的 StorageManager 一定有 persisted()。
      //
      // 这里**自己抛**而不是委托原生：委托会让"原生到底抛不抛"取决于宿主实现，
      // 而 creepjs 的 'failed illegal error' 判据是确定性的（必须抛 TypeError）。
      if (!this || typeof this !== 'object' ||
          typeof this.persisted !== 'function') {
        throw new TypeError('Illegal invocation');
      }
      return Promise.resolve(makeEstimate());
    }));
  }


  // ---- 总装：任一段失败都不影响其它段 ----
  function boot() {
    // 0) 栈清污与未捕获异常归因必须**最先**装：晚于任何 patch，
    // 早于我们的抛错点的异常栈就已经是脏的了。
    try { installErrorRetarget(); } catch (e) {}
    try { installOnErrorHook(); } catch (e) {}
    installToString();
    try { patchScreen(); } catch (e) {}
    try { patchNavigator(); } catch (e) {}
    try { patchTimezone(); } catch (e) {}
    try { patchCanvas(); } catch (e) {}
    try { patchWebGL(); } catch (e) {}
    try { patchAudio(); } catch (e) {}
    try { patchMediaDevices(); } catch (e) {}
    try { patchClientRects(); } catch (e) {}
    try { patchWebRTC(); } catch (e) {}
    try { patchSpeech(); } catch (e) {}
    try { patchWebGPU(); } catch (e) {}
    try { patchFonts(); } catch (e) {}
    // 触控必须在 patchMisc 之前：createEvent 的补丁与 patchMisc 无关，
    // 但 handler 访问器要早于页面任何脚本装好（boot 本身就是 document_start）。
    try { patchTouch(); } catch (e) {}
    try { patchMisc(); } catch (e) {}
    try { patchGeo(); } catch (e) {}
    try { patchStorage(); } catch (e) {}
    try {
      Object.defineProperty(G, NS, {
        value: Object.freeze({
          seed: CFG.canvasSeed,
          timezone: CFG.timezone,
          platform: CFG.platform,
          applied: true,
          // noise 只给自检/排障用（verify 判定 canvas 连读一致性）。
          // **不暴露 sessionSalt**：盐一旦可读，检测方就能把噪声完全反解出来。
          noise: !!CFG.canvasNoise,
          version: 'inject/3'
        }),
        writable: false, enumerable: false, configurable: false
      });
    } catch (e) {}
  }

  // ---- 子帧下钻（REALWORLD-TEST §4 #1 的唯一解）----
  //
  // ## 为什么要下钻
  //
  // BrowserLeaks 的 canvas 指纹由它自己 iframe[sandbox="allow-same-origin"] 里的
  // document 绘制。MV3 的 content_scripts 对**带 sandbox 属性的帧**不投：
  // 该帧的 origin 是 opaque（null），URL 又等于父页面，matches/match_origin_as_fallback
  // 都不认它。实测该帧里注入标记 _nx* 数 = 0、getImageData 是 native、
  // screen 读回宿主真实 1920×1080（顶层是 1366×768）——
  // 于是 6 个"不同环境"在检测站眼里输出同一个 canvas 值（6/6 相同）。
  //
  // ## 为什么 contentWindow.eval 能进得去
  //
  // sandbox="allow-same-origin" 的语义正是"**保留**同源"（只是禁脚本/禁表单等），
  // 所以父文档对它的 contentWindow 有完整访问权，eval 直接在它的主世界执行。
  // 没有 allow-same-origin 的帧（真 opaque）访问即抛 SecurityError，只能放弃。
  //
  // ## 为什么必须在这里做而不是靠扩展
  //
  // 扩展的注入点由 Chrome 决定，收不到这类帧；CDP 的 Page.addScriptToEvaluateOnNewDocument
  // 只对"自己 attach 的 target"生效，同进程子帧没有独立 target。
  // 唯一可控的落点就是**父文档的 JS**：它跑得比子帧多，且手里有 contentWindow。
  var DRILL_MAX_FRAMES = 24;

  function drillFrame(win) {
    if (!win) return false;
    try {
      // 已注入过就跳过（幂等：同一帧可能被试多轮）
      if (win[NS] && win[NS].applied) return true;
    } catch (e) {
      return false; // 跨源 / opaque，访问即抛
    }
    try {
      // 在子帧的主世界里把整段补丁再跑一遍。
      // 用 eval 而不是 new Function：new Function 会建一个**新**的全局作用域链，
      // 拿到的 self 与子帧的 window 不是同一个对象（补丁打在外层去了）。
      win.eval(SRC);
      // 验证：真读一个探针值，不能凭"没抛错"就当成功。
      var okMark = !!(win[NS] && win[NS].applied);
      var okScreen = false;
      try { okScreen = (win.screen && win.screen.width === CFG.screenWidth); } catch (e) {}
      var okCanvas = false;
      try {
        okCanvas = !!(win.CanvasRenderingContext2D &&
          win.CanvasRenderingContext2D.prototype.getImageData);
      } catch (e) {}
      return okMark && okScreen && okCanvas;
    } catch (e) {
      return false;
    }
  }

  // installContentWindowHook 给 iframe/frame 原型的 contentWindow 加读取钩子。
  //
  // 钩子本身必须是原生形态的 getter（mkGetter），否则 creepjs 检查
  // HTMLIFrameElement.contentWindow 时会抓到"被改写"。
  // 值一律透传原 getter 的结果 —— 我们只在返回前顺手把补丁注进去。
  function installContentWindowHook(Proto) {
    if (!Proto) return;
    var desc = null;
    try { desc = Object.getOwnPropertyDescriptor(Proto, 'contentWindow'); } catch (e) {}
    if (!desc || typeof desc.get !== 'function') return;
    var orig = desc.get;
    // 幂等：若当前 getter 已经是本脚本造的替身（name 命中 KNOWN_NAMES 且
    // 是 contentWindow），说明装过了，直接返回。
    // **不能**在原 getter 上挂自有属性做标记：Object.getOwnPropertyNames(getter)
    // 会看到它，creepjs 的 'failed descriptor keys' / 'failed own property names'
    // 立刻命中（实测多出 3 条 lie）。
    try {
      if (KNOWN_NAMES.contentWindow && orig.name === 'get contentWindow' &&
          /^(?:get\s+)?v\(\)\s*\{/.test(String(orig).replace(/^\s+/, ''))) {
        return;
      }
    } catch (e) {}
    var patched = mkGetter('contentWindow', function () {
      var w = orig.call(this);
      if (w) { try { drillFrame(w); } catch (e) {} }
      return w;
    });
    if (!patched) return;
    KNOWN_NAMES['get contentWindow'] = 1;
    defGetter(Proto, 'contentWindow', patched);
  }

  function drillAll(root) {
    var doc;
    try { doc = root.document; } catch (e) { return; }
    if (!doc) return;
    var frames;
    try { frames = doc.querySelectorAll('iframe,frame'); } catch (e) { return; }
    if (!frames) return;
    var n = frames.length < DRILL_MAX_FRAMES ? frames.length : DRILL_MAX_FRAMES;
    for (var i = 0; i < n; i++) {
      var f = frames[i];
      var w = null;
      try { w = f.contentWindow; } catch (e) { w = null; }
      if (!w) continue;
      if (drillFrame(w)) {
        // 递归：嵌套 sandbox 帧同样要钻（BL 只有一层，但反检测站常用两层）
        try { drillAll(w); } catch (e) {}
      }
    }
  }

  function armFrameDrill() {
    if (!HAS_DOM) return;

    // ---- 同步钩子：拦截 contentWindow 的读取 ----
    //
    // 这是让下钻"来得及"的唯一手段。反检测方（creepjs 的 getBehemothIframe）
    // 的典型写法是：创建 iframe → 立刻取 contentWindow → 立刻在里面跑检测。
    // 异步的三档 setTimeout 重试（0/30/200ms）全都赶不上 —— 实测它就在
    // 同一个同步块里取走并跑完，我们只能在"取的那一瞬间"抢先注入。
    //
    // 做法：把 HTMLIFrameElement.prototype 上的 contentWindow 访问器包一层，
    // 取值前先 drillFrame（幂等，已注入就直接返回）。这比 MutationObserver 精确，
    // 因为它作用在"读取时刻"而不是"插入时刻"——iframe 插入后 document 可能还没建好，
    // 但 contentWindow 被读到的那一刻一定已经有 document 了。
    try {
      var Proto = G.HTMLIFrameElement && G.HTMLIFrameElement.prototype;
      var fProto = G.HTMLFrameElement && G.HTMLFrameElement.prototype;
      installContentWindowHook(Proto);
      if (fProto && fProto !== Proto) installContentWindowHook(fProto);
    } catch (e) {}
    // 同理拦 HTMLObjectElement / HTMLIFrameElement 的 contentDocument：
    // 有些检测器直接读 contentDocument 再 .defaultView。
    try {
      var cdDesc = Object.getOwnPropertyDescriptor(G.HTMLIFrameElement.prototype, 'contentDocument');
      if (cdDesc && typeof cdDesc.get === 'function') {
        var origCD = cdDesc.get;
        var patchedCD = mkGetter('contentDocument', function () {
          var doc = origCD.call(this);
          if (doc) {
            try {
              var w = doc.defaultView;
              if (w) drillFrame(w);
            } catch (e) {}
          }
          return doc;
        });
        if (patchedCD) defGetter(G.HTMLIFrameElement.prototype, 'contentDocument', patchedCD);
      }
    } catch (e) {}

    // 1) 立刻扫一遍（document_start 时 body 可能还没有，等下一条触发）
    try { drillAll(G); } catch (e) {}
    // 2) 后续插入的帧：MutationObserver 盯 iframe/frame 节点
    try {
      var obs = new MutationObserver(function (muts) {
        for (var i = 0; i < muts.length; i++) {
          var added = muts[i].addedNodes;
          for (var j = 0; j < added.length; j++) {
            var node = added[j];
            if (!node || node.nodeType !== 1) continue;
            var tag = String(node.tagName || '').toLowerCase();
            if (tag === 'iframe' || tag === 'frame') {
              // 帧插入时其 document 往往还没 ready；用 load 事件兜一次，
              // 但同源 about:blank 帧不会触发 load，所以再排一个微任务。
              (function (f) {
                var once = function () {
                  var w = null;
                  try { w = f.contentWindow; } catch (e) {}
                  if (w && drillFrame(w)) { try { drillAll(w); } catch (e) {} }
                };
                try { f.addEventListener('load', once, true); } catch (e) {}
                // 三档重试：帧文档的创建时刻不可观测，只能按经验补几个时间点。
                setTimeout(once, 0);
                setTimeout(once, 30);
                setTimeout(once, 200);
              })(node);
            }
          }
        }
      });
      obs.observe(doc(), { childList: true, subtree: true });
    } catch (e) {}
    // 3) 兜底：document 自身的 load / 页面脚本可能晚于我们创建帧
    try {
      G.addEventListener('load', function () { try { drillAll(G); } catch (e) {} }, true);
    } catch (e) {}
  }

  function doc() {
    try { return document; } catch (e) { return null; }
  }

  // 宿主分派：document 里要等 document_start（注入点已保证）；
  // worker 里没有 readyState，直接跑。
  boot();
  try { armFrameDrill(); } catch (e) {}
})();
//# sourceURL=nxsrc-0123456789ab
