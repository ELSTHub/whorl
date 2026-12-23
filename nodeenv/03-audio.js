/**
 * 03-audio.js — Audio 指纹注入骨架（可 node 运行）
 *
 * AudioContext 指纹原理：DynamicsCompressorNode 的输出在做浮点运算时，
 * 不同平台/CPU 的浮点实现给出极微小差异，browserleaks 等把这段 buffer 求和当指纹。
 *
 * 注入策略（两种，必须二选一，别都上）：
 *   A) 温和派：hook AnalyserNode.getFloatFrequencyData / getByteFrequencyData，
 *      在结果上加 seed 派生的确定性微扰。兼容性最好。
 *   B) 彻底派：让 OfflineAudioContext.startRendering 返回一份**预烘焙**的 buffer。
 *      最干净（彻底消除真实设备差异），但要按 sampleRate 分桶预制。
 *
 * 本骨架给 A 方案（稳），并给出 B 方案的钩子位置说明。
 *
 * 用法: require('./03-audio.js').build({ seed, noise })
 */
'use strict';

function build(cfg) {
  const seed = ((cfg && cfg.seed) | 0) || 1;
  const noise = (cfg && typeof cfg.noise === 'number') ? cfg.noise : 1e-7;

  return `(function(){
  var SEED = ${seed} | 0;
  var NOISE = ${noise};

  function mkRng(s){var x=(s|0)||0x9e3779b9;return function(){x^=x<<13;x|=0;x^=x>>>17;x^=x<<5;x|=0;return (x>>>0)/4294967296;};}

  var AN = window.AnalyserNode && AnalyserNode.prototype;
  if (AN && AN.getFloatFrequencyData && !AN.getFloatFrequencyData.__fpPatched) {
    var of = AN.getFloatFrequencyData;
    var nf = function(arr){
      var r = of.apply(this, arguments);
      try {
        if (arr && typeof arr.length === 'number') {
          var rng = mkRng(SEED ^ arr.length);
          for (var i = 0; i < arr.length; i++) {
            // -Infinity 表示静音频点，不能动，动了反而暴露
            if (isFinite(arr[i])) arr[i] = arr[i] + (rng() * 2 - 1) * NOISE;
          }
        }
      } catch (e) {}
      return r;
    };
    nf.__fpPatched = true;
    AN.getFloatFrequencyData = nf;
  }

  if (AN && AN.getByteFrequencyData && !AN.getByteFrequencyData.__fpPatched) {
    var ob = AN.getByteFrequencyData;
    var nb = function(arr){
      var r = ob.apply(this, arguments);
      try {
        if (arr && typeof arr.length === 'number') {
          var rng = mkRng(SEED ^ (arr.length << 1));
          for (var i = 0; i < arr.length; i++) {
            var d = Math.round((rng() * 2 - 1) * 1);
            arr[i] = Math.max(0, Math.min(255, arr[i] + d));
          }
        }
      } catch (e) {}
      return r;
    };
    nb.__fpPatched = true;
    AN.getByteFrequencyData = nb;
  }

  // ---- 方案 B 的钩子位置（如需彻底隔离，把下面注释打开并注入预制 buffer） ----
  // var OAC = window.OfflineAudioContext || window.webkitOfflineAudioContext;
  // if (OAC && OAC.prototype.startRendering) {
  //   var osr = OAC.prototype.startRendering;
  //   OAC.prototype.startRendering = function(){
  //     var self = this;
  //     return osr.apply(this, arguments).then(function(buf){
  //       // 用 PRECOMPUTED[ buf.length + ':' + buf.sampleRate ] 覆盖 buf 的 channelData
  //       return buf;
  //     });
  //   };
  // }

  // AudioBuffer.getChannelData 也可加噪声（更底层，覆盖面更大）
  var AB = window.AudioBuffer && AudioBuffer.prototype;
  if (AB && AB.getChannelData && !AB.getChannelData.__fpPatched && NOISE > 0) {
    var og = AB.getChannelData;
    var ng = function(ch){
      var d = og.apply(this, arguments);
      try {
        if (d && d.length && this.length > 4096) { // 只动大 buffer，避免影响音效播放
          var rng = mkRng(SEED ^ (ch | 0) ^ this.length);
          for (var i = 0; i < d.length; i += 97) { // 稀疏扰动，性能友好
            d[i] = d[i] + (rng() * 2 - 1) * NOISE;
          }
        }
      } catch (e) {}
      return d;
    };
    ng.__fpPatched = true;
    AB.getChannelData = ng;
  }
})();`;
}

module.exports = { build };

if (require.main === module) {
  const code = build({ seed: 12345, noise: 1e-7 });
  console.log('[03-audio] generated', code.length, 'bytes');
  console.log(code.slice(0, 360) + '\n...');
}
