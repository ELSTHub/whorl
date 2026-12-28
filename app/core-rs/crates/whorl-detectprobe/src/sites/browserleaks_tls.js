// site: browserleaks-tls
(function () {
  var raw = (document.body && (document.body.innerText || document.body.textContent)) || "";
  raw = raw.trim();
  if (!raw || raw.charAt(0) !== "{") return null;
  var data = null;
  try { data = JSON.parse(raw); } catch (e) { return null; }
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  var ja4 = typeof data.ja4 === "string" ? data.ja4 : (typeof data.ja4_hash === "string" ? data.ja4_hash : "");
  var ja3Hash = typeof data.ja3_hash === "string" ? data.ja3_hash : "";
  var akamaiHash = typeof data.akamai_hash === "string" ? data.akamai_hash : "";
  var tlsVersion = typeof data.tls_version === "string" ? data.tls_version : "";
  var ua = typeof data.user_agent === "string" ? data.user_agent : "";
  if (!ja4 && !ja3Hash && !tlsVersion) return null;
  return JSON.stringify({
    ready: true,
    url: location.href,
    ja3_hash: ja3Hash,
    ja4: ja4,
    akamai_hash: akamaiHash,
    tls_version: tlsVersion,
    user_agent: ua
  });
})()
