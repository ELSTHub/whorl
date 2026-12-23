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
  var FONT_MONOSPACE = @@NXTABLE_MONO@@;
  var FONT_PROPORTIONAL = @@NXTABLE_PROP@@;
  var FONT_CANON = @@NXTABLE_CANON@@;
  var FONT_SYMBOL = @@NXTABLE_SYMBOL@@;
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