// site: sannysoft
(function () {
  if (document.readyState !== "complete") return null;
  var trs = document.querySelectorAll("table tr");
  var rows = [];
  var passed = 0, failed = 0, warn = 0;
  for (var i = 0; i < trs.length; i++) {
    var tds = trs[i].children;
    if (!tds || tds.length < 2) continue;
    var name = (tds[0].innerText || "").replace(/\s+/g, " ").trim();
    var result = (tds[1].innerText || "").replace(/\s+/g, " ").trim();
    var cls = String(tds[1].className || "");
    var st = /\bfailed\b/.test(cls) ? "failed" : /\bwarn\b/.test(cls) ? "warn" : /\bpassed\b/.test(cls) ? "passed" : "";
    if (!st) continue;
    if (st === "failed") failed++; else if (st === "warn") warn++; else passed++;
    rows.push({ name: name.slice(0, 120), status: st, result: result.slice(0, 180) });
  }
  var hasVideo = rows.some(function (r) { return r.name === "VIDEO_CODECS"; });
  if (passed < 10 || !hasVideo) return null;
  return JSON.stringify({ ready: true, url: location.href, title: document.title, passed: passed, failed: failed, warn: warn, rows: rows });
})()
