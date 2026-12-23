var c = new OffscreenCanvas(220, 64);
var x = c.getContext('2d');
x.fillStyle = '#f60'; x.fillRect(0,0,220,64);
x.fillStyle = '#069'; x.fillRect(11,7,83,31);
x.fillStyle = 'rgba(102,204,0,0.7)'; x.fillRect(63,23,121,19);
x.fillStyle = '#123456'; x.fillRect(150,2,9,9);
x.fillStyle = '#000'; x.font='16px sans-serif'; x.fillText('acc4-probe',4,58);
var d = x.getImageData(0,0,220,64).data, h = 0x811c9dc5;
for (var i=0;i<d.length;i++){ h ^= d[i]; h = Math.imul(h,0x01000193)>>>0; }
postMessage({
  hasWhorl: !!(self.__fpv1__ && self.__fpv1__.applied),
  canvas: h.toString(16),
  platform: navigator.platform,
  hwc: navigator.hardwareConcurrency,
  ua: navigator.userAgent,
  tz: (function(){try{return Intl.DateTimeFormat().resolvedOptions().timeZone;}catch(e){return null;}})()
});
