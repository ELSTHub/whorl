const { chromium } = require('playwright-core');
const EXE = process.env.CHROME_EXE;
const extra = process.argv.slice(2);
(async () => {
  const ctx = await chromium.launchPersistentContext('/tmp/pwrtc-' + Date.now(), {
    executablePath: EXE, headless: false, args: ['--no-sandbox', ...extra],
  });
  const p = await ctx.newPage();
  await p.goto('about:blank');
  const cands = await p.evaluate(async () => {
    const out = [];
    const pc = new RTCPeerConnection({ iceServers: [] });
    pc.createDataChannel('d');
    pc.onicecandidate = e => { if (e.candidate) out.push(e.candidate.candidate); };
    const off = await pc.createOffer();
    await pc.setLocalDescription(off);
    await new Promise(r => setTimeout(r, 3000));
    pc.close();
    return out;
  });
  console.log('candidate_count=' + cands.length);
  cands.slice(0, 6).forEach(c => console.log('  ' + c));
  await ctx.close();
})().catch(e => { console.error('ERR', e.message); process.exit(1); });
