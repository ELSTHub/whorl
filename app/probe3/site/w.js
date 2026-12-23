// acc3 worker probe —— 在 Worker 里跑 OffscreenCanvas，读像素 hash 与 navigator/Intl。
// 宿主无关：只依赖 self / OffscreenCanvas / navigator / Intl。
self.onmessage = function (ev) {
  var R = { tag: ev.data || null };
  R.hasWhorl = !!(self.__fpv1__ && self.__fpv1__.applied);
  R.whorlSeed = self.__fpv1__ ? self.__fpv1__.seed : null;
  R.platform = (self.navigator && navigator.platform) || null;
  R.hwc = (self.navigator && navigator.hardwareConcurrency) || null;
  try { R.tz = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) { R.tz = 'err'; }
  try { R.off = new Date(2026, 0, 15, 12, 0, 0).getTimezoneOffset(); } catch (e) { R.off = 'err'; }

  try {
    var off = new OffscreenCanvas(220, 64);
    var x = off.getContext('2d');
    x.fillStyle = '#f60'; x.fillRect(0, 0, 220, 64);
    x.fillStyle = '#069'; x.fillRect(11, 7, 83, 31);
    x.fillStyle = 'rgba(102,204,0,0.7)'; x.fillRect(63, 23, 121, 19);
    x.fillStyle = '#123456'; x.fillRect(150, 2, 9, 9);
    x.fillStyle = '#000'; x.font = '16px sans-serif'; x.fillText('acc3-probe', 4, 58);
    var d = x.getImageData(0, 0, off.width, off.height).data;
    var h = 0x811c9dc5;
    for (var i = 0; i < d.length; i++) { h ^= d[i]; h = Math.imul(h, 0x01000193) >>> 0; }
    R.canvas = h.toString(16);
  } catch (e) { R.canvas = 'err:' + e.message; }

  self.postMessage(R);
};

// 立刻自报一次（不依赖主页面 postMessage 的时序）
self.postMessage({
  tag: 'boot',
  hasWhorl: !!(self.__fpv1__ && self.__fpv1__.applied),
  platform: (self.navigator && navigator.platform) || null,
  tz: (function () { try { return Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) { return 'err'; } })()
});
