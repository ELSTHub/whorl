/**
 * 04-navigator.js — navigator / screen / Intl 属性注入骨架（可 node 运行）
 *
 * 覆盖：hardwareConcurrency, deviceMemory, platform, userAgent, userAgentData,
 *       languages, language, plugins, mimeTypes, webdriver, maxTouchPoints,
 *       screen.width/height/availWidth/availHeight/colorDepth/pixelDepth,
 *       devicePixelRatio, Intl.DateTimeFormat().resolvedOptions().timeZone
 *
 * 关键技术点：
 *   1) 用 Object.defineProperty 的 getter 覆盖，且必须重写 toString，
 *      否则 (navigator.hardwareConcurrency+'').toString() 会暴露 "function ..."
 *   2) 属性要在 Navigator.prototype 上改，不是实例上——实例上 defineProperty
 *      会让 Object.getOwnPropertyNames(navigator) 多出条目，直接被检测。
 *   3) Intl 时区：Chrome 的 resolvedOptions 走 ICU，patch 要连
 *      DateTimeFormat.prototype.resolvedOptions 和 format 一起处理比较稳；
 *      这里给 resolvedOptions 的稳定覆盖 + 说明时区偏移必须同步。
 */
'use strict';

/**
 * @param {object} fp  指纹配置
 * @returns {string}
 */
function build(fp) {
  const c = fp || {};
  const cfg = {
    hardwareConcurrency: c.hardwareConcurrency != null ? c.hardwareConcurrency : 8,
    deviceMemory: c.deviceMemory != null ? c.deviceMemory : 8,
    platform: c.platform || 'Win32',
    userAgent: c.userAgent || null,
    languages: c.languages || ['en-US', 'en'],
    webdriver: c.webdriver != null ? c.webdriver : false,
    maxTouchPoints: c.maxTouchPoints != null ? c.maxTouchPoints : 0,
    screen: c.screen || { width: 1920, height: 1080, availWidth: 1920, availHeight: 1040, colorDepth: 24, pixelDepth: 24 },
    devicePixelRatio: c.devicePixelRatio != null ? c.devicePixelRatio : 1,
    timezone: c.timezone || 'America/New_York',
    timezoneOffset: c.timezoneOffset != null ? c.timezoneOffset : 300, // 分钟，正数=西经
  };

  return `(function(){
  var CFG = ${JSON.stringify(cfg)};

  // 把 getter 伪装成原生函数：toString 返回 native code 形式
  var _toString = Function.prototype.toString;
  var fakeNative = new WeakMap();
  Function.prototype.toString = function () {
    if (fakeNative.has(this)) return fakeNative.get(this);
    return _toString.call(this);
  };
  function asNative(fn, name) {
    fakeNative.set(fn, 'function ' + name + '() { [native code] }');
    return fn;
  }

  function defGetter(obj, prop, getter) {
    try {
      var d = Object.getOwnPropertyDescriptor(obj, prop);
      Object.defineProperty(obj, prop, {
        configurable: true,
        enumerable: d ? d.enumerable : true,
        get: asNative(getter, 'get ' + prop),
        set: d && d.set ? d.set : undefined,
      });
    } catch (e) {}
  }

  // ---------- Navigator.prototype（不是实例！） ----------
  var NP = window.Navigator && Navigator.prototype;
  if (NP) {
    defGetter(NP, 'hardwareConcurrency', function () { return CFG.hardwareConcurrency; });
    defGetter(NP, 'deviceMemory', function () { return CFG.deviceMemory; });
    defGetter(NP, 'platform', function () { return CFG.platform; });
    defGetter(NP, 'webdriver', function () { return CFG.webdriver; });
    defGetter(NP, 'maxTouchPoints', function () { return CFG.maxTouchPoints; });
    defGetter(NP, 'language', function () { return CFG.languages[0]; });
    defGetter(NP, 'languages', function () { return Object.freeze(CFG.languages.slice()); });
    if (CFG.userAgent) {
      defGetter(NP, 'userAgent', function () { return CFG.userAgent; });
      defGetter(NP, 'appVersion', function () {
        return CFG.userAgent.replace(/^Mozilla\\//, '');
      });
    }

    // userAgentData（Client Hints）——品牌/平台要跟 UA 自洽
    // 注意：真实实现里 brands 顺序有讲究（GREASE 项 "Not;A=Brand" 必须存在）
    if ('userAgentData' in navigator || true) {
      var uaData = {
        brands: CFG.uaBrands || [
          { brand: 'Not;A=Brand', version: '8' },
          { brand: 'Chromium', version: '150' },
        ],
        mobile: false,
        platform: CFG.uaPlatform || 'Windows',
        getHighEntropyValues: asNative(function (hints) {
          var self = this;
          return Promise.resolve({
            architecture: 'x86',
            bitness: '64',
            brands: self.brands,
            fullVersionList: self.brands,
            mobile: false,
            model: '',
            platform: self.platform,
            platformVersion: CFG.platformVersion || '10.0.0',
            uaFullVersion: CFG.uaFullVersion || '150.0.0.0',
            wow64: false,
          });
        }, 'getHighEntropyValues'),
        toJSON: asNative(function () {
          return { brands: this.brands, mobile: this.mobile, platform: this.platform };
        }, 'toJSON'),
      };
      defGetter(NP, 'userAgentData', function () { return uaData; });
    }

    // plugins / mimeTypes：Chrome 133+ 固定 5 个 PDF 插件，别造花哨列表
    var mkPlugins = function () {
      var names = ['PDF Viewer', 'Chrome PDF Viewer', 'Chromium PDF Viewer', 'Microsoft Edge PDF Viewer', 'WebKit built-in PDF'];
      var arr = names.map(function (n) {
        return { name: n, filename: 'internal-pdf-viewer', description: 'Portable Document Format', length: 1 };
      });
      arr.item = function (i) { return this[i] || null; };
      arr.namedItem = function (n) { return this.find(function (p) { return p.name === n; }) || null; };
      return arr;
    };
    defGetter(NP, 'plugins', function () { return mkPlugins(); });
  }

  // ---------- Screen ----------
  var SP = window.Screen && Screen.prototype;
  if (SP) {
    defGetter(SP, 'width', function () { return CFG.screen.width; });
    defGetter(SP, 'height', function () { return CFG.screen.height; });
    defGetter(SP, 'availWidth', function () { return CFG.screen.availWidth; });
    defGetter(SP, 'availHeight', function () { return CFG.screen.availHeight; });
    defGetter(SP, 'colorDepth', function () { return CFG.screen.colorDepth; });
    defGetter(SP, 'pixelDepth', function () { return CFG.screen.pixelDepth; });
  }
  defGetter(window, 'devicePixelRatio', function () { return CFG.devicePixelRatio; });

  // ---------- 窗口内尺寸：必须 <= screen.avail*，否则自相矛盾 ----------
  defGetter(window, 'outerWidth', function () { return CFG.screen.availWidth; });
  defGetter(window, 'outerHeight', function () { return CFG.screen.availHeight; });

  // ---------- Intl 时区 ----------
  var DTF = window.Intl && Intl.DateTimeFormat && Intl.DateTimeFormat.prototype;
  if (DTF && DTF.resolvedOptions) {
    var orr = DTF.resolvedOptions;
    DTF.resolvedOptions = asNative(function () {
      var r = orr.apply(this, arguments);
      try {
        r.timeZone = CFG.timezone;
        if (CFG.locale) r.locale = CFG.locale;
      } catch (e) {}
      return r;
    }, 'resolvedOptions');
  }
  // Date.getTimezoneOffset 必须同步，否则「时区=NY 但 offset=480」直接矛盾
  var odp = Date.prototype.getTimezoneOffset;
  Date.prototype.getTimezoneOffset = asNative(function () {
    return CFG.timezoneOffset;
  }, 'getTimezoneOffset');
})();`;
}

module.exports = { build };

if (require.main === module) {
  const code = build({ hardwareConcurrency: 16, screen: { width: 2560, height: 1440, availWidth: 2560, availHeight: 1400, colorDepth: 24, pixelDepth: 24 }, timezone: 'Europe/Berlin', timezoneOffset: -60 });
  console.log('[04-navigator] generated', code.length, 'bytes');
  console.log(code.slice(0, 380) + '\n...');
}
