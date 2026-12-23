/**
 * 01-canvas.js — Canvas 指纹注入骨架（可 node 运行）
 *
 * 原理：Canvas 指纹来自渲染管线（字体栅格化 + 抗锯齿 + 子像素）。
 * 纯 JS 层无法改 GPU 渲染结果，所以业界做法是在「读回」环节加确定性噪声：
 *   1) getImageData  -> 按 seed 派生 PRNG，对 R/G/B/A 做 ±noise 的微扰
 *   2) toDataURL / toBlob -> 先让 getImageData 污染过 canvas，再导出
 *   3) measureText 的宽度 -> 加亚像素偏移（CreepJS 会单独测这个）
 *
 * 关键约束（必须遵守，否则自相矛盾）：
 *   - 噪声必须由 seed 决定且**幂等**：同一 canvas 同一区域多次读取结果必须一致，
 *     否则页面第二次读就和第一次不同，反而成为更强指纹。
 *   - 只对 2D context 生效；webgl 的 canvas 由 02-webgl.js 处理。
 *   - 不要动 width/height，否则破坏布局。
 *
 * 用法（注入到页面，DOM 就绪前执行）:
 *   const code = require('./01-canvas.js').build({ seed: 12345, noise: 2 });
 *   然后 page.evaluateOnNewDocument / Page.addScriptToEvaluateOnNewDocument(code)
 */
'use strict';

/**
 * 生成要注入到页面的 IIFE 源码字符串。
 * @param {{seed:number, noise:number}} cfg
 * @returns {string}
 */
function build(cfg) {
  const seed = (cfg && cfg.seed) | 0 || 1;
  const noise = (cfg && typeof cfg.noise === 'number') ? cfg.noise : 2;
  return `(function(){
  var SEED = ${seed} | 0;
  var NOISE = ${noise};

  // xorshift32：确定性、无依赖
  function mkRng(s) {
    var x = (s | 0) || 0x9e3779b9;
    return function () {
      x ^= x << 13; x |= 0;
      x ^= x >>> 17;
      x ^= x << 5;  x |= 0;
      return (x >>> 0) / 4294967296;
    };
  }
  // 每个 (canvasId,w,h) 派生稳定子种子，保证不同 canvas 噪声不同但各自幂等
  function subSeed(a, b, c) {
    var h = 2166136261 ^ SEED;
    h = (h ^ a) * 16777619 | 0;
    h = (h ^ b) * 16777619 | 0;
    h = (h ^ c) * 16777619 | 0;
    return h >>> 0;
  }

  var C2D = window.CanvasRenderingContext2D && CanvasRenderingContext2D.prototype;
  if (!C2D) return;
  var origGet = C2D.getImageData;

  C2D.getImageData = function (sx, sy, sw, sh) {
    var d = origGet.apply(this, arguments);
    try {
      var cv = this.canvas || {};
      var w = cv.width | 0, h = cv.height | 0;
      var rng = mkRng(subSeed(w, h, (sx | 0) ^ (sy | 0)));
      var p = d.data;
      // 只扰动 RGB，A 不动（动 A 会让透明区域出现可见杂点）
      for (var i = 0; i < p.length; i += 4) {
        var n = Math.round((rng() * 2 - 1) * NOISE);
        p[i]     = Math.max(0, Math.min(255, p[i]     + n));
        p[i + 1] = Math.max(0, Math.min(255, p[i + 1] + n));
        p[i + 2] = Math.max(0, Math.min(255, p[i + 2] - n));
      }
    } catch (e) { /* 失败就返回原值，绝不抛错给页面 */ }
    return d;
  };

  // toDataURL / toBlob 走的是内部快照，不经过被 hook 的 getImageData，
  // 所以这里显式先「读一遍」把自己污染掉再导出。
  var HC = window.HTMLCanvasElement && HTMLCanvasElement.prototype;
  if (HC) {
    ['toDataURL', 'toBlob'].forEach(function (m) {
      var orig = HC[m];
      if (!orig) return;
      HC[m] = function () {
        try {
          var ctx = this.getContext('2d');
          if (ctx && this.width > 0 && this.height > 0) {
            ctx.getImageData(0, 0, 1, 1); // 触发一次噪声逻辑（本身不写回画布）
          }
        } catch (e) {}
        return orig.apply(this, arguments);
      };
    });

    // measureText 亚像素扰动：CreepJS / fingerprintjs 单独取这个值
    if (C2D.measureText) {
      var om = C2D.measureText;
      C2D.measureText = function (t) {
        var r = om.apply(this, arguments);
        try {
          var key = String(t).length + ':' + (this.font || '');
          var rng = mkRng(subSeed(key.length, this.font ? this.font.length : 0, 7));
          var delta = (rng() * 2 - 1) * 0.0001;
          var origW = r.width;
          Object.defineProperty(r, 'width', {
            configurable: true,
            get: function () { return origW + delta; }
          });
        } catch (e) {}
        return r;
      };
    }
  }
})();`;
}

module.exports = { build };

// 直接运行：打印生成的注入码前 400 字符，便于自检
if (require.main === module) {
  const code = build({ seed: 12345, noise: 2 });
  console.log('[01-canvas] generated', code.length, 'bytes');
  console.log(code.slice(0, 400) + '\n...');
}
