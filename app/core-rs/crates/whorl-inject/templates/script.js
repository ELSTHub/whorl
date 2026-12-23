(function nxInject() {
  'use strict';
  var CFG = @@NXCFG@@;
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

@@NXSPEECH@@
@@NXWEBGPU@@
@@NXFONTS@@
@@NXTOUCH@@
@@NXGEO@@
@@NXSTORAGE@@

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
//# sourceURL=@@NXSRC@@
