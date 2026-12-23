// 用 playwright-core 的 connectOverCDP → context.newPage() 验证"外部客户端开页"。
// 这是真实用户路径（Playwright 是这类指纹浏览器最常见的消费者）。
import { chromium } from '../../../nodeenv/node_modules/playwright-core/index.mjs';

const ports = process.argv.slice(2).map(Number);
const JS = `(() => {
  const c = document.createElement('canvas'); c.width=220; c.height=64;
  const x = c.getContext('2d');
  x.fillStyle='#f60'; x.fillRect(0,0,220,64);
  x.fillStyle='#069'; x.fillRect(11,7,83,31);
  x.fillStyle='rgba(102,204,0,0.7)'; x.fillRect(63,23,121,19);
  x.fillStyle='#123456'; x.fillRect(150,2,9,9);
  x.fillStyle='#000'; x.font='16px sans-serif'; x.fillText('acc4-probe',4,58);
  const d = x.getImageData(0,0,220,64).data; let h = 0x811c9dc5;
  for (let i=0;i<d.length;i++){ h^=d[i]; h=Math.imul(h,0x01000193)>>>0; }
  return { whorl: !!(window.__fpv1__ && window.__fpv1__.applied),
    canvas: h.toString(16), screen: [screen.width, screen.height],
    platform: navigator.platform, hwc: navigator.hardwareConcurrency,
    tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
    ua: navigator.userAgent.slice(0,60), href: location.href,
    chromeKeys: Object.keys(window.chrome||{}),
    hasRt: !!(window.chrome && window.chrome.runtime),
    rtId: (window.chrome && window.chrome.runtime && window.chrome.runtime.id) || null,
    plugins: navigator.plugins.length, mimes: navigator.mimeTypes.length,
    scriptCount: document.querySelectorAll('script').length,
    readyState: document.readyState };
})()`;

const out = [];
for (const port of ports) {
  const rec = { port };
  let b;
  try {
    b = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    const ctx = b.contexts()[0];
    rec.contexts = b.contexts().length;
    // 主 tab 读数
    const pages0 = ctx.pages();
    rec.mainBefore = pages0.length;
    const p = await ctx.newPage();
    // 关键：newPage() 内部就是 Target.createTarget({url:'about:blank'})
    await p.goto(`http://127.0.0.1:8899/probe.html?via=pw-${port}`, { waitUntil: 'domcontentloaded' });
    rec.afterGoto = await p.evaluate(JS);
    // 再来一次：newPage 后不 goto，直接读 about:blank（match_about_blank 路径）
    const p2 = await ctx.newPage();
    rec.aboutBlank = await p2.evaluate(JS);
    await p2.close(); await p.close();
  } catch (e) {
    rec.error = String(e).slice(0, 300);
  } finally {
    if (b) await b.close().catch(() => {});
  }
  out.push(rec);
}
console.log(JSON.stringify(out, null, 2));
