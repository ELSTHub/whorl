// site: browserleaks-webrtc
(function () {
  var kv = {};
  var trs = document.querySelectorAll("table tr");
  for (var i = 0; i < trs.length; i++) {
    var tds = trs[i].children;
    if (!tds || tds.length < 2) continue;
    var k = (tds[0].innerText || "").replace(/\s+/g, " ").trim();
    var v = (tds[1].innerText || "").replace(/\s+/g, " ").trim();
    if (k && !(k in kv)) kv[k] = v;
  }
  if (!("WebRTC Leak Test" in kv) || !("Local IP Address" in kv) || !("Public IP Address" in kv)) return null;
  if (!/leak/i.test(kv["WebRTC Leak Test"])) return null;
  if (kv["Public IP Address"] === undefined) return null;
  return JSON.stringify({
    ready: true,
    url: location.href,
    leakTest: kv["WebRTC Leak Test"],
    localIp: kv["Local IP Address"],
    publicIp: kv["Public IP Address"],
    sdpLog: kv["SDP Log"] || ""
  });
})()
