// shared probe core (loaded by probe.html / csp.html as external script)
(function () {
  var COLLECT = 'http://127.0.0.1:8899/collect';
  function canvasHash() {
    var c = document.createElement('canvas'); c.width = 220; c.height = 64;
    var x = c.getContext('2d');
    x.fillStyle = '#f60'; x.fillRect(0, 0, 220, 64);
    x.fillStyle = '#069'; x.fillRect(11, 7, 83, 31);
    x.fillStyle = 'rgba(102,204,0,0.7)'; x.fillRect(63, 23, 121, 19);
    x.fillStyle = '#123456'; x.fillRect(150, 2, 9, 9);
    x.fillStyle = '#000'; x.font = '16px sans-serif'; x.fillText('acc4-probe', 4, 58);
    var d = x.getImageData(0, 0, 220, 64).data, h = 0x811c9dc5;
    for (var i = 0; i < d.length; i++) { h ^= d[i]; h = Math.imul(h, 0x01000193) >>> 0; }
    return h.toString(16);
  }
  function read(who, stage) {
    var R = { who: who, stage: stage, href: location.href, at: Date.now() };
    try { R.canvas = canvasHash(); } catch (e) { R.canvas = 'ERR:' + e; }
    try { R.screen = [screen.width, screen.height, screen.availWidth, screen.availHeight, screen.colorDepth]; } catch (e) {}
    try { R.dpr = devicePixelRatio; } catch (e) {}
    try { R.win = [innerWidth, innerHeight, outerWidth, outerHeight]; } catch (e) {}
    try { R.client = [document.documentElement.clientWidth, document.documentElement.clientHeight]; } catch (e) {}
    try { R.mq1280 = matchMedia('(min-width:1280px)').matches; } catch (e) {}
    try { R.mqInner = matchMedia('(width: ' + innerWidth + 'px)').matches; } catch (e) {}
    try { R.platform = navigator.platform; } catch (e) {}
    try { R.hwc = navigator.hardwareConcurrency; } catch (e) {}
    try { R.dm = navigator.deviceMemory; } catch (e) {}
    try { R.tz = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) {}
    try { R.off = new Date().getTimezoneOffset(); } catch (e) {}
    try { R.ua = navigator.userAgent; } catch (e) {}
    try { R.lang = navigator.languages.join(','); } catch (e) {}
    try { R.hasWhorl = !!(window.__fpv1__ && window.__fpv1__.applied); } catch (e) { R.hasWhorl = 'ERR'; }
    try { R.whorlSeed = window.__fpv1__ ? window.__fpv1__.seed : null; } catch (e) {}
    try { R.bodyLen = document.body ? document.body.innerText.trim().length : -1; } catch (e) {}
    try { R.readyState = document.readyState; } catch (e) {}
    try { R.histLen = history.length; } catch (e) {}
    try { R.referrer = document.referrer; } catch (e) {}
    try { R.script_count = document.querySelectorAll('script').length; } catch (e) {}
    try {
      R.chromeKeys = Object.keys(window.chrome || {});
      R.hasChromeRuntime = !!(window.chrome && window.chrome.runtime);
      R.rtId = (window.chrome && window.chrome.runtime && window.chrome.runtime.id) || null;
    } catch (e) {}
    try { R.pluginsLen = navigator.plugins.length; R.mimesLen = navigator.mimeTypes.length; } catch (e) {}
    try {
      var sus = [], names = Object.getOwnPropertyNames(window);
      for (var i = 0; i < names.length; i++) if (/whorl|inject|acc4|__/i.test(names[i])) sus.push(names[i]);
      R.susGlobals = sus;
    } catch (e) {}
    try { R.marker = window.__acc4marker || null; } catch (e) {}
    window.__acc4_last = R;
    try { new Image().src = COLLECT + '?d=' + encodeURIComponent(JSON.stringify(R)); } catch (e) {}
    var el = document.getElementById('out');
    if (el) el.textContent = JSON.stringify(R, null, 1);
    return R;
  }
  window.__acc4read = read;
  read(location.search.match(/via=([a-z0-9]+)/i) ? RegExp.$1 : 'probe', 'sync');
  document.addEventListener('DOMContentLoaded', function () { read('probe', 'dcl'); });
  window.addEventListener('load', function () { read('probe', 'load'); });
})();
