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