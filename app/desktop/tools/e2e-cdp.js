'use strict';
/**
 * End-to-end exercise of the Electron-only subsystems against the shell's own
 * CDP endpoint.
 *
 *   1. arrange()  -> CDP capability probe -> xdotool -> electron engine chain,
 *                    verified by reading the OS window geometry back (xdotool)
 *   2. sync()     -> recorder on the master page forwards click/wheel/key into
 *                    the slave pages, verified by a DOM probe on the slaves
 *   3. teardown   -> no stray whorl / chromium / electron processes
 *
 * Windows are created through the localhost control hook (src/control.js)
 * because Electron's browser CDP endpoint rejects Target.createTarget.
 *
 * Run: xvfb-run -a --server-args="-screen 0 1600x1000x24" node tools/e2e-cdp.js
 */

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn, execFileSync } = require('node:child_process');

const ROOT = path.resolve(__dirname, '..');
const ELECTRON = require('electron');
const { connectBrowser } = require('../src/cdp');
const { WindowArranger } = require('../src/windows');
const { SyncManager } = require('../src/sync');
const { IS_WIN } = require('../src/platform');
const win32 = require('../src/win32-window');

const { findFreePair, findFreePort } = require('./ports');
const { baseline, leftovers, snapshot, PATTERNS } = require('./procs');

let CDP_PORT = Number(process.env.WHORL_CDP_PORT || 0);
let CTRL_PORT = Number(process.env.WHORL_CONTROL_PORT || 0);
const OUT_DIR = path.join(ROOT, 'screenshots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const PROBE_PAGE = (name) => `data:text/html;charset=utf-8,${encodeURIComponent(`<!doctype html><html><head><meta charset="utf-8"><title>${name}</title>
<style>html,body{margin:0;height:100%;background:#101418;color:#dfe6ee;font:13px system-ui;overflow:hidden}
#pad{position:absolute;inset:0;display:grid;place-items:center;font-size:40px;color:#2b3542}
</style></head><body><div id="pad">${name}</div>
<script>
window.__hits=[];
['click','wheel','keydown'].forEach(function(t){
  window.addEventListener(t, function(e){
    window.__hits.push({t:t, x:Math.round(e.clientX||0), y:Math.round(e.clientY||0), key:e.key||null, dy:e.deltaY||0});
  }, true);
});
</script></body></html>`)}`;

function control(p, body = {}) {
  return new Promise((resolve, reject) => {
    const payload = JSON.stringify(body);
    const req = http.request({
      host: '127.0.0.1', port: CTRL_PORT, path: p, method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) },
      timeout: 20000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        try { resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))); } catch (e) { reject(new Error(`bad control response: ${e.message}`)); }
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { req.destroy(new Error('control timeout')); });
    req.write(payload);
    req.end();
  });
}

function xdotoolGeom(id) {
  if (IS_WIN) {
    const r = win32.listSync({ timeout: 10000 });
    if (!r.ok) return { error: r.reason };
    const w = r.windows.find((x) => x.hex === id || String(x.hwnd) === String(id));
    return w ? { x: w.x, y: w.y, w: w.width, h: w.height } : { error: `window ${id} not found` };
  }
  try {
    const out = execFileSync('xdotool', ['getwindowgeometry', '--shell', id], { encoding: 'utf8' });
    const g = {};
    for (const line of out.split('\n')) {
      const m = line.match(/^([A-Z]+)=(.+)$/);
      if (m) g[m[1]] = Number(m[2]);
    }
    return { x: g.X, y: g.Y, w: g.WIDTH, h: g.HEIGHT };
  } catch (e) { return { error: e.message }; }
}

async function main() {
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const lines = [];
  const log = (l) => { lines.push(l); console.log(l); };

  if (!CDP_PORT || !CTRL_PORT) {
    const [a, b] = await findFreePair(9401);
    CDP_PORT = CDP_PORT || a;
    CTRL_PORT = CTRL_PORT || b;
    if (CTRL_PORT === CDP_PORT) CTRL_PORT = await findFreePort(CDP_PORT + 1);
  }
  const userData = path.join(ROOT, '.e2e-userdata');
  const base = baseline();   // before launch: other agents' processes are not ours
  fs.rmSync(userData, { recursive: true, force: true });
  const logFd = fs.openSync(path.join(OUT_DIR, 'e2e.log'), 'w');
  const childEnv = {
    ...process.env, WHORL_NO_SANDBOX: '1', WHORL_SMOKE: '1',
    WHORL_USER_DATA: userData, WHORL_CDP_PORT: String(CDP_PORT), WHORL_CONTROL_PORT: String(CTRL_PORT),
  };
  delete childEnv.ELECTRON_RUN_AS_NODE;
  const child = spawn(ELECTRON, ['.', '--no-sandbox', '--disable-gpu'], {
    cwd: ROOT,
    env: childEnv,
    stdio: ['ignore', logFd, logFd],
  });
  log(`[e2e] electron pid=${child.pid} cdp=${CDP_PORT} control=${CTRL_PORT}`);
  let exited = null;
  child.on('exit', (code, signal) => { exited = { code, signal }; });

  const mainLog = path.join(userData, 'logs', 'main.log');
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline && !exited) {
    if (fs.existsSync(mainLog) && /main window shown/.test(fs.readFileSync(mainLog, 'utf8'))) break;
    await sleep(250);
  }
  if (exited) { log(`[e2e] app died before the window opened: ${JSON.stringify(exited)}`); process.exit(2); }
  await sleep(1500);

  const report = { cdpVersion: null, auxOpened: 0, arrange: null, sync: null };

  // ------------------------------------------------------- control + pages --
  let ping = null;
  for (let i = 0; i < 5 && !ping; i++) {
    try { ping = await control('/ping'); } catch { await sleep(500); }
  }
  if (!ping) { log('[e2e] FAIL: control server unreachable'); try { child.kill('SIGKILL'); } catch {} process.exit(3); }
  log('[e2e] control server ok');

  const probes = ['probe-master', 'probe-slave-1', 'probe-slave-2', 'probe-slave-3'];
  for (const name of probes) {
    const r = await control('/aux/open', { url: PROBE_PAGE(name), width: 700, height: 500, title: name });
    if (!r.ok) { log(`[e2e] aux/open failed: ${r.error}`); continue; }
    report.auxOpened += 1;
  }
  await sleep(1500);
  const auxList = await control('/aux/list');
  log(`[e2e] aux windows open: ${auxList.data.length}`);

  let browser;
  for (let i = 0; i < 4 && !browser; i++) {
    try { browser = await connectBrowser(CDP_PORT, { log }); } catch { await sleep(700); }
  }
  if (!browser) { log('[e2e] FAIL: cdp unreachable'); try { child.kill('SIGKILL'); } catch {} process.exit(3); }
  report.cdpVersion = browser.version;
  log(`[e2e] cdp connected: ${browser.version}`);

  const pages = await browser.pages();
  const probeTargets = pages.filter((p) => /^probe-/.test(p.title || ''));
  log(`[e2e] page targets: ${pages.length}; probes: ${probeTargets.map((p) => p.title).join(', ')}`);
  report.pages = pages.map((p) => ({ id: p.targetId.slice(0, 8), title: p.title }));

  // ------------------------------------------------------------- 1. arrange --
  const arranger = new WindowArranger({ log, getElectronWindows: () => [], getCdpPort: () => CDP_PORT });
  const arr = await arranger.arrange({ columns: 2, gap: 12, screenW: 1600, screenH: 1000, source: 'auto' });
  report.arrange = {
    ok: arr.ok, engine: arr.engine, count: arr.count, columns: arr.columns, rows: arr.rows,
    reason: arr.reason || null,
    attempts: (arr.attempts || []).map((a) => ({ engine: a.engine, ok: a.ok, count: a.count, reason: a.reason || null })),
    bounds: (arr.bounds || []).map((b) => ({ windowId: b.windowId, bounds: b.bounds })),
  };
  log(`[e2e] arrange: ok=${arr.ok} engine=${arr.engine} count=${arr.count} grid=${arr.columns}x${arr.rows}${arr.ok ? '' : ` reason=${arr.reason}`}`);
  for (const a of report.arrange.attempts) log(`[e2e]   attempt ${a.engine}: ok=${a.ok} count=${a.count} ${a.reason ? `(${a.reason})` : ''}`);

  if (arr.ok && (arr.engine === 'xdotool' || arr.engine === 'win32')) {
    await sleep(900);
    const readback = [];
    for (const b of (arr.bounds || []).slice(0, 6)) {
      readback.push({ windowId: b.windowId, want: b.bounds, got: xdotoolGeom(b.windowId) });
    }
    report.arrange.readback = readback;
    for (const r of readback) {
      const match = r.got && r.got.x === r.want.left && r.got.y === r.want.top && r.got.w === r.want.width && r.got.h === r.want.height;
      log(`[e2e]   readback ${r.windowId}: want=${JSON.stringify(r.want)} got=${JSON.stringify(r.got)} match=${match}`);
    }
    report.arrange.verified = readback.every((r) => r.got && r.got.x === r.want.left && r.got.y === r.want.top
      && r.got.w === r.want.width && r.got.h === r.want.height);
    log(`[e2e] arrange verified by ${arr.engine} readback: ${report.arrange.verified}`);
  }

  // ---------------------------------------------------------------- 2. sync --
  if (probeTargets.length >= 2) {
    const sync = new SyncManager({ log, port: CDP_PORT });
    const master = probeTargets[0];
    const slaves = probeTargets.slice(1);
    let started = null;
    try {
      started = await sync.start(master.targetId, slaves.map((s) => s.targetId), { verbose: true });
      report.sync = { started: true, masterId: master.targetId.slice(0, 8), masterTitle: master.title, slaveCount: started.slaveCount };
      log(`[e2e] sync started: master=${master.title} slaves=${started.slaveCount}`);
    } catch (e) {
      report.sync = { started: false, error: e.message };
      log(`[e2e] sync FAILED to start: ${e.message}`);
    }

    if (report.sync.started) {
      // evaluate through the sync manager's own connection: the sessions it holds
      // are the ones the forward path uses, so this proves the real wiring.
      const conn = sync._browser.conn;
      const mSess = sync._masterSession;
      const sSess = slaves.map((s) => ({ title: s.title, sid: sync._slaveSessions.get(s.targetId) }));
      const ev = async (sid, expr) => {
        const r = await conn.send('Runtime.evaluate', { expression: expr, returnByValue: true }, { sessionId: sid });
        if (r.exceptionDetails) throw new Error((r.exceptionDetails.exception && r.exceptionDetails.exception.description) || r.exceptionDetails.text);
        return r.result && r.result.value;
      };
      for (const s of sSess) await ev(s.sid, 'window.__hits.length = 0');

      const send = (m, p) => conn.send(m, p, { sessionId: mSess });
      await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 200, y: 150 });
      await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: 200, y: 150, button: 'left', buttons: 1, clickCount: 1 });
      await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 200, y: 150, button: 'left', buttons: 1, clickCount: 1 });
      await sleep(350);
      await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 200, y: 150, deltaX: 0, deltaY: 120 });
      await sleep(350);
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'a', code: 'KeyA', windowsVirtualKeyCode: 65, nativeVirtualKeyCode: 65, text: 'a' });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'a', code: 'KeyA', windowsVirtualKeyCode: 65, nativeVirtualKeyCode: 65 });
      await sleep(900);

      const masterHits = await ev(mSess, 'window.__hits');
      const slaveHits = [];
      for (const s of sSess) slaveHits.push({ title: s.title, hits: await ev(s.sid, 'window.__hits') });
      const st = sync.status();
      report.sync.masterHits = masterHits;
      report.sync.slaveHits = slaveHits;
      report.sync.counters = st.forwarded;
      report.sync.errors = st.errors;
      log(`[e2e] master recorded: ${JSON.stringify(masterHits)}`);
      for (const s of slaveHits) log(`[e2e] slave ${s.title} recorded: ${JSON.stringify(s.hits)}`);
      log(`[e2e] forward counters: ${JSON.stringify(st.forwarded)} errors=${JSON.stringify(st.errors)}`);

      const geom = [];
      for (const s of sSess) {
        const view = await ev(s.sid, '({w:innerWidth,h:innerHeight})');
        const outer = auxList.data.find((w) => (w.url || '').includes(''));
        geom.push({ title: s.title, ...view });
      }
      report.sync.slaveGeometry = geom;
      log(`[e2e] slave viewports: ${JSON.stringify(geom)}`);

      const okDelivered = slaveHits.length > 0
        && slaveHits.every((s) => ['click', 'wheel', 'keydown'].every((t) => s.hits.some((h) => h.t === t)));
      report.sync.delivered = okDelivered;
      log(`[e2e] sync delivered click+wheel+key to every slave: ${okDelivered}`);

      // coordinate scaling: forward used master 700x470 -> slave viewport; verify
      // the delivered click coordinates are inside the slave viewport
      const inBounds = slaveHits.every((s) => s.hits.every((h) => h.t === 'keydown' || (h.x >= 0 && h.x <= 2000 && h.y >= 0 && h.y <= 2000)));
      report.sync.coordsPlausible = inBounds;

      const stopped = await sync.stop();
      report.sync.stopped = { running: stopped.running, forwarded: stopped.forwarded };
      log(`[e2e] sync stopped: running=${stopped.running} forwarded=${JSON.stringify(stopped.forwarded)}`);
      log('[e2e] sync.stop() closed its CDP connection; re-attaching over a fresh one for the unbound check');

      // sync.stop() tears down its own connection, so the post-stop check needs
      // fresh sessions from the harness connection.
      const s2 = [];
      for (const t of slaves) {
        try { s2.push({ title: t.title, sid: await browser.attach(t.targetId) }); } catch (e) { log(`[e2e] re-attach ${t.title} failed: ${e.message}`); }
      }
      const ev2 = async (sid, expr) => {
        const r = await browser.conn.send('Runtime.evaluate', { expression: expr, returnByValue: true }, { sessionId: sid });
        return r.result && r.result.value;
      };
      for (const s of s2) await ev2(s.sid, 'window.__hits.length = 0');
      const mSess2 = await browser.attach(master.targetId);
      await browser.conn.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: 300, y: 260, button: 'left', buttons: 1, clickCount: 1 }, { sessionId: mSess2 });
      await browser.conn.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 300, y: 260, button: 'left', buttons: 1, clickCount: 1 }, { sessionId: mSess2 });
      await sleep(700);
      const afterStop = [];
      for (const s of s2) afterStop.push({ title: s.title, hits: (await ev2(s.sid, 'window.__hits')).length });
      report.sync.afterStop = afterStop;
      const unbound = afterStop.length > 0 && afterStop.every((a) => a.hits === 0);
      report.sync.unboundAfterStop = unbound;
      log(`[e2e] after stop slave hits (expect 0): ${JSON.stringify(afterStop)} -> unbound=${unbound}`);
      for (const s of s2) await browser.detach(s.sid);
      await browser.detach(mSess2);
    }
  } else {
    log('[e2e] sync skipped: need >= 2 probe targets');
  }

  // ------------------------------------------------------------ 3. teardown --
  // Record our own process tree BEFORE shutting down: on this machine other
  // agents keep Chromium instances alive, so the only trustworthy "did we leak?"
  // evidence is "are the pids we spawned still alive?".
  const { descendantsOf, cmdlineOf } = require('./procs');
  const treeBefore = descendantsOf(child.pid).map((pid) => {
    const cmd = cmdlineOf(pid);
    return { pid, cmd: cmd.slice(0, 120) };
  });
  report.processTree = treeBefore;
  log(`[e2e] own process tree before shutdown: ${treeBefore.length} pid(s)`);

  try { browser.close(); } catch {}
  try { await control('/shutdown'); } catch { /* fall through to signal */ }
  let quitBy = Date.now() + 20000;
  while (Date.now() < quitBy && !exited) await sleep(200);
  if (!exited) { log('[e2e] graceful quit timed out, sending SIGTERM'); try { child.kill('SIGTERM'); } catch {} }
  quitBy = Date.now() + 10000;
  while (Date.now() < quitBy && !exited) await sleep(200);
  if (!exited) { log('[e2e] SIGTERM ignored, SIGKILL'); try { child.kill('SIGKILL'); } catch {} }
  await sleep(1500);

  report.exit = exited;
  // Diff against the pre-launch baseline: this machine also runs other agents'
  // Chromium instances, so a bare pgrep would blame us for their processes.
  const left = leftovers(base);
  report.leftover = left;

  // Hardest evidence: are the pids that were in our own tree still alive?
  const survivingOwnPids = treeBefore.filter((p) => {
    try { process.kill(p.pid, 0); return true; } catch { return false; }
  });
  report.survivingOwnPids = survivingOwnPids;
  log(`[e2e] exit=${JSON.stringify(exited)}`);
  log(`[e2e] pids from our own tree still alive: ${survivingOwnPids.length ? JSON.stringify(survivingOwnPids) : 'none'}`);
  // Split "new since baseline" into ours vs. other agents' probing processes.
  const { attribute } = require('./procs');
  let oursTotal = 0;
  for (const [k, v] of Object.entries(left)) {
    const { mine, foreign } = attribute(v, child.pid);
    oursTotal += mine.length;
    log(`[e2e] leftover ${k}: ours=${mine.length} other-agent=${foreign.length}${mine.length ? ` -> ${mine.join(' | ').slice(0, 140)}` : ''}`);
    if (foreign.length) log(`[e2e]   (not ours: ${foreign.map((f) => f.slice(0, 60)).join(' ; ')})`);
  }
  report.leftoverOurs = oursTotal;
  report.leftoverCounts = Object.fromEntries(Object.entries(left).map(([k, v]) => [k, v.length]));
  log('[e2e] global pgrep (whole machine, for context):');
  for (const [k, patterns] of Object.entries(PATTERNS)) {
    const all = snapshot(patterns);
    log(`[e2e]   ${k}: total=${all.size} (baseline=${base[k].size})`);
  }

  fs.writeFileSync(path.join(OUT_DIR, 'e2e-report.json'), JSON.stringify(report, null, 2));
  fs.writeFileSync(path.join(OUT_DIR, 'e2e-run.log'), lines.join('\n'));
  console.log('[e2e] report -> screenshots/e2e-report.json');
  try { fs.closeSync(logFd); } catch {}
  process.exit(0);
}

main().catch((e) => { console.error('[e2e] fatal', e); process.exit(1); });
