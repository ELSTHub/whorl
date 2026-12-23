/**
 * 02-webgl.js — WebGL 指纹注入骨架（可 node 运行）
 *
 * WebGL 指纹两大来源：
 *   A) getParameter() 返回的字符串：VENDOR / RENDERER / 以及
 *      UNMASKED_VENDOR_WEBGL / UNMASKED_RENDERER_WEBGL（debug_renderer_info 扩展）
 *   B) readPixels() 读回的像素 + getShaderPrecisionFormat 的精度参数
 *
 * 注入要点：
 *   - 必须同时 patch WebGLRenderingContext 和 WebGL2RenderingContext
 *   - getExtension('WEBGL_debug_renderer_info') 要返回一个**假但结构正确**的对象，
 *     并把里面的两个枚举常量也映射到我们要返回的字符串
 *   - 字符串要跟 UA 的平台自洽（Windows 配 Direct3D11，macOS 配 Metal/Apple）
 *
 * 用法: require('./02-webgl.js').build({ vendor, renderer })
 */
'use strict';

/**
 * @param {{vendor:string, renderer:string, seed?:number, noise?:number}} cfg
 * @returns {string}
 */
function build(cfg) {
  const vendor = JSON.stringify((cfg && cfg.vendor) || 'Google Inc. (NVIDIA)');
  const renderer = JSON.stringify((cfg && cfg.renderer) || 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)');
  const seed = ((cfg && cfg.seed) | 0) || 1;
  const noise = (cfg && typeof cfg.noise === 'number') ? cfg.noise : 1;

  return `(function(){
  var VENDOR = ${vendor};
  var RENDERER = ${renderer};
  var SEED = ${seed} | 0;
  var NOISE = ${noise};

  // WebGL 常量（这些值在规范里是固定的，写死安全）
  var VENDOR_ENUM = 0x1F00;            // gl.VENDOR
  var RENDERER_ENUM = 0x1F01;          // gl.RENDERER
  var UVENDOR_ENUM = 0x9245;           // UNMASKED_VENDOR_WEBGL
  var URENDERER_ENUM = 0x9246;         // UNMASKED_RENDERER_WEBGL

  function mkRng(s){var x=(s|0)||0x9e3779b9;return function(){x^=x<<13;x|=0;x^=x>>>17;x^=x<<5;x|=0;return (x>>>0)/4294967296;};}

  function patchProto(P){
    if (!P) return;
    var og = P.getParameter;
    if (og && !og.__fpPatched) {
      var np = function(pname){
        if (pname === VENDOR_ENUM)   return 'WebKit';
        if (pname === RENDERER_ENUM) return 'WebKit WebGL';
        if (pname === UVENDOR_ENUM)  return VENDOR;
        if (pname === URENDERER_ENUM) return RENDERER;
        return og.apply(this, arguments);
      };
      np.__fpPatched = true;
      P.getParameter = np;
    }

    // 伪造 debug_renderer_info 扩展对象
    var oge = P.getExtension;
    if (oge && !oge.__fpPatched) {
      var ne = function(name){
        if (name === 'WEBGL_debug_renderer_info') {
          return { UNMASKED_VENDOR_WEBGL: UVENDOR_ENUM, UNMASKED_RENDERER_WEBGL: URENDERER_ENUM };
        }
        return oge.apply(this, arguments);
      };
      ne.__fpPatched = true;
      P.getExtension = ne;
    }

    // readPixels 像素微扰（比 getImageData 更狠，很多高端检测只看这个）
    var orp = P.readPixels;
    if (orp && !orp.__fpPatched && NOISE > 0) {
      var nrp = function(x, y, w, h, fmt, type, pixels){
        var r = orp.apply(this, arguments);
        try {
          if (pixels && pixels.length) {
            var rng = mkRng(SEED ^ (w|0) ^ ((h|0) << 8));
            for (var i = 0; i < pixels.length; i++) {
              if (typeof pixels[i] === 'number') {
                var d = (rng() * 2 - 1) * NOISE;
                pixels[i] = Math.max(0, Math.min(255, pixels[i] + d));
              }
            }
          }
        } catch (e) {}
        return r;
      };
      nrp.__fpPatched = true;
      P.readPixels = nrp;
    }
  }

  patchProto(window.WebGLRenderingContext && WebGLRenderingContext.prototype);
  patchProto(window.WebGL2RenderingContext && WebGL2RenderingContext.prototype);
})();`;
}

module.exports = { build };

if (require.main === module) {
  const code = build({
    vendor: 'Google Inc. (NVIDIA)',
    renderer: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    seed: 12345,
  });
  console.log('[02-webgl] generated', code.length, 'bytes');
  console.log(code.slice(0, 380) + '\n...');
}
