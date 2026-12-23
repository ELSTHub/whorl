// site: browserleaks-canvas
(function () {
  var kv = {};
  var trs = document.querySelectorAll("table tr");
  for (var i = 0; i < trs.length; i++) {
    var tds = trs[i].children;
    if (!tds || tds.length < 2) continue;
    var k = (tds[0].innerText || "").replace(/\s+/g, " ").trim();
    var v = (tds[1].innerText || "").replace(/\s+/g, " ").trim();
    if (k && v && !(k in kv)) kv[k] = v;
  }
  var sig = kv["Signature"] || "";
  if (!/^[0-9A-Fa-f]{32}$/.test(sig)) return null;
  return JSON.stringify({
    ready: true,
    url: location.href,
    signature: sig,
    uniqueness: kv["Uniqueness"] || "",
    fileSize: kv["File Size"] || "",
    colors: kv["Number of Colors"] || ""
  });
})()
