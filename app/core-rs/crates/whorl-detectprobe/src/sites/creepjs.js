// site: creepjs
(function () {
  var F = window.Fingerprint;
  var C = window.Creep;
  if (!F || !C || !F.lies || !F.headless || !F.headless.likeHeadless) return null;
  var H = F.headless;
  if (typeof F.lies.totalLies !== "number" || typeof H.headlessRating !== "number" ||
      typeof H.likeHeadlessRating !== "number" || typeof H.stealthRating !== "number") return null;
  var body = document.body ? document.body.innerText : "";
  if (!/FP ID\s*:/.test(body)) return null;
  var fonts = F.fonts || {};
  var m = body.match(/load \((\d+)\/(\d+)\)/);
  function boolTrue(o) {
    var out = [];
    if (!o || typeof o !== "object") return out;
    for (var k in o) {
      if (Object.prototype.hasOwnProperty.call(o, k) && o[k] === true) out.push(k);
    }
    return out;
  }
  return JSON.stringify({
    ready: true,
    url: location.href,
    totalLies: F.lies.totalLies,
    lieSections: Object.keys(F.lies.data || {}),
    headless: {
      headlessRating: H.headlessRating,
      likeHeadlessRating: H.likeHeadlessRating,
      stealthRating: H.stealthRating,
      trueFlags: boolTrue(H.headless).concat(boolTrue(H.stealth)),
      likeHeadlessTrue: boolTrue(H.likeHeadless)
    },
    resistance: F.resistance || null,
    fonts: {
      loaded: Array.isArray(fonts.fontFaceLoadFonts) ? fonts.fontFaceLoadFonts.length : null,
      reportedLoaded: m ? Number(m[1]) : null,
      reportedTotal: m ? Number(m[2]) : null
    },
    liedFlags: (function () {
      var out = {};
      var map = { screen: "screen", canvas2d: "canvas2d", canvasWebgl: "canvasWebgl", timezone: "timezone", offlineAudioContext: "offlineAudioContext" };
      for (var k in map) {
        out[k] = !!(F[map[k]] && F[map[k]].lied === true);
      }
      return out;
    })()
  });
})()
