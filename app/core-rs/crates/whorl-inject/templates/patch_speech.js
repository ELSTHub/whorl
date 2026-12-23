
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
