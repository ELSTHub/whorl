// site: pixelscan
(function () {
  var cards = Array.prototype.slice.call(document.querySelectorAll("pxlscn-checker-card"));
  if (cards.length < 5) return null;
  var status = "";
  var nodes = document.querySelectorAll("span[class*='status']");
  for (var i = 0; i < nodes.length; i++) {
    var t = (nodes[i].innerText || "").trim().toLowerCase();
    if (t === "consistent" || t === "inconsistent") { status = t; break; }
  }
  if (!status) return null;
  var out = [];
  for (var j = 0; j < cards.length; j++) {
    var c = cards[j];
    var card = c.querySelector(".checker-card");
    var txt = ((card || c).innerText || "").replace(/\s+/g, " ").trim();
    var failed = card ? /(?:^|\s)checker-card--failed(?:\s|$)/.test(String(card.className || "")) : true;
    if (!txt) return null;
    out.push({ label: c.getAttribute("label") || "", failed: failed, text: txt.slice(0, 300) });
  }
  return JSON.stringify({ ready: true, url: location.href, status: status, cards: out });
})()
