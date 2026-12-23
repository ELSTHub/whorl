import { ensureModel, generate, trace } from 'fpgen-js';
await ensureModel();
// 关键：约束到我们想要的画像，其余由贝叶斯网络自洽补齐
const fp = generate({
  browser: 'Chrome',
  os: new Set(['Windows','macOS']),
  'screen.width': (w) => w >= 1920,
  'navigator.hardwareConcurrency': (c) => c >= 8,
});
console.log('--- constrained fp (self-consistent subset) ---');
console.log(JSON.stringify({
  ua: fp.navigator.userAgent,
  platform: fp.navigator.platform,
  hwc: fp.navigator.hardwareConcurrency,
  mem: fp.navigator.deviceMemory,
  langs: fp.navigator.languages,
  screen: fp.screen,
  dpr: fp.window && fp.window.devicePixelRatio,
  gpu: fp.gpu,
  tz: fp.intl && fp.intl.timeZone,
  locale: fp.intl && fp.intl.locale,
  fonts: (fp.fonts||[]).slice(0,10),
}, null, 1));

console.log('\n--- trace: screen.width distribution given Windows ---');
for (const r of trace('screen.width', { os: 'Windows', browser: 'Chrome' }).slice(0, 8)) {
  console.log('  ', r.value, (r.probability*100).toFixed(2)+'%');
}
