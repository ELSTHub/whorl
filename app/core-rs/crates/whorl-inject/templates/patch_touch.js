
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
