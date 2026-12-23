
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
