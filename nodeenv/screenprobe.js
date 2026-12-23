const { chromium } = require('playwright-core');
const EXE = process.env.CHROME_EXE;
const extra = process.argv.slice(2);
(async () => {
  const ctx = await chromium.launchPersistentContext('/tmp/pwprof-' + Date.now(), {
    executablePath: EXE, headless: false, args: ['--no-sandbox', ...extra],
  });
  const p = await ctx.newPage();
  await p.goto('file:///tmp/fpp/probe.html');
  await p.waitForTimeout(500);
  const t = await p.title();
  console.log(t.replace(/@@@/g, '').split('~').filter(l=>/^(screen|cd|avail|hwc|devMem|tz|lang|platform)/.test(l)).join('\n'));
  await ctx.close();
})().catch(e => { console.error('ERR', e.message); process.exit(1); });
