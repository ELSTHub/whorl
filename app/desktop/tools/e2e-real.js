'use strict';
/**
 * Desktop shell × real Go backend — end-to-end verification.
 *
 * Proves three things that a "the window opened" screenshot cannot:
 *
 *   1. the shell resolved the Rust backend binary (core-rs/target/{release,debug}/whorl)
 *   2. the renderer actually holds the api-key (localStorage whorl.apiKey non-empty)
 *      and therefore talks to the Go service instead of silently falling back to
 *      mock data on a 401
 *   3. the page shows a row that only exists in the Go store (a uniquely named
 *      environment created here), and window.__errs is empty
 *
 * Run:
 *   xvfb-run -a --server-args="-screen 0 1600x1000x24" node tools/e2e-real.js
 *
 * Env:
 *   WHORL_E2E_HOME   data dir for the run (default ../../data-desktop-e2e)
 *   WHORL_SCREEN_W   screenshot width, default 1600
 *   WHORL_KEEP=1     leave the shell running after the assertions (debug)
 */

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn } = require('node:child_process');

const { connectBrowser } = require('../src/cdp');
const { findFreePort } = require('./ports');
const { baseline, leftovers, descendantsOf, attribute } = require('./procs');
const { IS_WIN, binName, killChildHard } = require('../src/platform');

const ROOT = path.resolve(__dirname, '..');                       // app/desktop
const APP_DIR = path.resolve(ROOT, '..');                         // app/
function resolveRustBin() {
  const names = [binName('whorl')];
  const dirs = [path.join(APP_DIR, 'core-rs', 'target', 'release'), path.join(APP_DIR, 'core-rs', 'target', 'debug')];
  for (const d of dirs) for (const n of names) {
    const p = path.join(d, n);
    try { if (fs.statSync(p).isFile()) return p; } catch { /* next */ }
  }
  return path.join(APP_DIR, 'core-rs', 'target', 'release', binName('whorl'));
}
const CORE_BIN = resolveRustBin();
const ELECTRON = require('electron');
const SHOTS = path.join(ROOT, 'screenshots');
const HOME_DIR = process.env.WHORL_E2E_HOME || path.resolve(APP_DIR, '..', 'data-desktop-e2e');
const SCREEN_W = Number(process.env.WHORL_SCREEN_W || 1600);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** PNG IHDR dimensions straight from the bytes (no ImageMagick `identify`). */
function pngDimensions(file) {
  try {
    const fd = fs.openSync(file, 'r');
    const buf = Buffer.alloc(24);
    fs.readSync(fd, buf, 0, 24, 0);
    fs.closeSync(fd);
    if (buf.toString('ascii', 1, 4) !== 'PNG') return null;
    return `${buf.readUInt32BE(16)}x${buf.readUInt32BE(20)}`;
  } catch {
    return null;
  }
}

const results = [];
function pass(name, detail = '') { results.push(`PASS  ${name}${detail ? ' · ' + detail : ''}`); console.log(`\x1b[32mPASS\x1b[0m  ${name}${detail ? ' · ' + detail : ''}`); }
function fail(name, detail = '') { results.push(`FAIL  ${name}${detail ? ' · ' + detail : ''}`); console.log(`\x1b[31mFAIL\x1b[0m  ${name}${detail ? ' · ' + detail : ''}`); }
function info(line) { console.log(`      ${line}`); }

function httpJson(port, p, headers = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: '127.0.0.1', port, path: p, method: 'GET', headers, timeout: 10000 }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* not json */ }
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('timeout', () => req.destroy(new Error('timeout')));
    req.on('error', reject);
    req.end();
  });
}

function control(port, p, body = {}) {
  return new Promise((resolve, reject) => {
    const payload = JSON.stringify(body);
    const req = http.request({
      host: '127.0.0.1', port, path: p, method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) },
      timeout: 20000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        try { resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))); } catch (e) { reject(new Error(`bad control response: ${e.message}`)); }
      });
    });
    req.on('timeout', () => req.destroy(new Error('control timeout')));
    req.on('error', reject);
    req.write(payload);
    req.end();
  });
}

async function main() {
  fs.mkdirSync(SHOTS, { recursive: true });
  if (!fs.existsSync(CORE_BIN)) { console.error(`[e2e-real] missing backend binary: ${CORE_BIN}`); process.exit(2); }

  // ---- 0. isolate the run: own data dir, own ports, known content ----------
  fs.rmSync(HOME_DIR, { recursive: true, force: true });
  fs.mkdirSync(HOME_DIR, { recursive: true });

  // Only `serve` and `apikey` declare -home; every other subcommand reads
  // WHORL_HOME from the environment. Always pass it so the CLI and the
  // service agree on one store.
  const run = (args, env = {}) => new Promise((resolve, reject) => {
    const c = spawn(CORE_BIN, args, {
      env: { ...process.env, WHORL_HOME: HOME_DIR, ...env },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let out = ''; let err = '';
    c.stdout.on('data', (d) => { out += d; });
    c.stderr.on('data', (d) => { err += d; });
    c.on('exit', (code) => (code === 0 ? resolve(out) : reject(new Error(`${args.join(' ')} exited ${code}: ${err.slice(0, 300)}`))));
  });

  const API_KEY = (await run(['apikey', '--home', HOME_DIR])).trim();
  // Unique enough that mock.js can never contain it (mock seeds FB-美国-01 …).
  const WIN_NAME = 'DESKTOP-E2E';
  await run(['create', '--name', WIN_NAME, '--os', 'windows', '--remark', 'desktop shell e2e']);
  // `list` truncates the name column (DESKTOP-E…), so verify against --json.
  const listed = JSON.parse(await run(['list', '--json']));
  if (!listed.items.some((w) => w.name === WIN_NAME)) { console.error('[e2e-real] create did not persist'); process.exit(2); }
  info(`store seeded: ${WIN_NAME} id=${listed.items.find((w) => w.name === WIN_NAME).id} in ${HOME_DIR}`);

  const cdpPort = await findFreePort(9401);
  const ctrlPort = await findFreePort(cdpPort + 1);
  const userData = path.join(ROOT, '.e2e-real-userdata');
  fs.rmSync(userData, { recursive: true, force: true });

  const base = baseline();
  const logFd = fs.openSync(path.join(SHOTS, 'e2e-real.log'), 'w');
  const shellEnv = {
    ...process.env,
    WHORL_NO_SANDBOX: '1',
    WHORL_USER_DATA: userData,
    WHORL_HOME: HOME_DIR,          // shell -> `serve --home` + `apikey --home`
    WHORL_CDP_PORT: String(cdpPort),
    WHORL_CONTROL_PORT: String(ctrlPort),
    ELECTRON_ENABLE_LOGGING: '0',
  };
  // Electron must boot as an app, not as plain Node when the harness env carries it.
  delete shellEnv.ELECTRON_RUN_AS_NODE;
  const child = spawn(ELECTRON, ['.', '--no-sandbox', '--disable-gpu'], {
    cwd: ROOT,
    env: shellEnv,
    stdio: ['ignore', logFd, logFd],
  });
  info(`electron pid=${child.pid} cdp=${cdpPort} control=${ctrlPort} home=${HOME_DIR}`);

  let exited = null;
  child.on('exit', (code, signal) => { exited = { code, signal }; });

  const mainLog = path.join(userData, 'logs', 'main.log');
  const backendLog = path.join(userData, 'logs', 'backend.log');
  const readLog = (p) => { try { return fs.readFileSync(p, 'utf8'); } catch { return ''; } };

  const deadline = Date.now() + 60000;
  while (Date.now() < deadline && !exited) {
    if (/UI loaded from/.test(readLog(mainLog))) break;
    await sleep(250);
  }
  if (exited) {
    console.error(`[e2e-real] shell died before loading the UI: ${JSON.stringify(exited)}`);
    console.error(readLog(mainLog).split('\n').slice(-30).join('\n'));
    process.exit(2);
  }
  await sleep(2000);

  const mainLogTxt = readLog(mainLog);
  const backendLogTxt = readLog(backendLog);

  // ---- 1. which binary did the shell pick? --------------------------------
  const spawnLine = (backendLogTxt.match(/spawning backend: ([a-z-]+) (\S+) (.*?) \(cwd=/) || []);
  info(`backend.log spawn line: ${spawnLine[0] || '(none)'}`);
  if (spawnLine[1] === 'binary' && spawnLine[2] === CORE_BIN) {
    pass('后端解析 → core-rs target whorl', `kind=${spawnLine[1]} cmd=${spawnLine[2]}`);
  } else {
    fail('后端解析 → core-rs target whorl', `kind=${spawnLine[1] || '?'} cmd=${spawnLine[2] || '?'}`);
  }
  if (/-port|--port/.test(spawnLine[3] || '') && /--home/.test(spawnLine[3] || '')) {
    pass('serve 参数名对齐', (spawnLine[3] || '').trim());
  } else {
    fail('serve 参数名对齐', spawnLine[3] || '(no args)');
  }

  // ---- 2. renderer state over CDP ----------------------------------------
  let browser = null;
  for (let i = 0; i < 8 && !browser; i++) {
    try { browser = await connectBrowser(cdpPort); } catch { await sleep(600); }
  }
  if (!browser) { fail('CDP 连上主窗口', `127.0.0.1:${cdpPort}`); try { child.kill('SIGKILL'); } catch { /* */ } process.exit(3); }
  pass('CDP 连上主窗口', browser.version);

  const pages = await browser.pages();
  const uiPage = pages.find((p) => /index\.html/.test(p.url || '')) || pages[0];
  if (!uiPage) { fail('找到 UI 页面', 'no page target'); process.exit(3); }
  info(`page url: ${(uiPage.url || '').replace(/key=[^&]+/, 'key=***')}`);
  const sid = await browser.attach(uiPage.targetId);

  const ev = async (expression) => {
    const r = await browser.conn.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }, { sessionId: sid });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.text || 'eval failed');
    return r.result ? r.result.value : undefined;
  };

  // wait for the first render of the windows list
  for (let i = 0; i < 40; i++) {
    const ready = await ev('!!document.querySelector("#view .table tbody tr, #view .card")');
    if (ready) break;
    await sleep(300);
  }

  const probe = await ev(`(() => ({
    href: location.href.replace(/key=[^&]+/, 'key=***'),
    storedKey: localStorage.getItem('whorl.apiKey') || '',
    storedBase: localStorage.getItem('whorl.baseUrl') || '',
    mockPref: localStorage.getItem('whorl.mockPreferred'),
    errs: (window.__errs || []).slice(0, 5),
    errCount: (window.__errs || []).length,
    rows: [...document.querySelectorAll('#view .table tbody tr .cell-name__t')].map(e => e.textContent.trim()),
    navCount: document.querySelector('#nav-win-count')?.textContent || '',
    bodyHasName: document.body.textContent.includes(${JSON.stringify(WIN_NAME)}),
    apiKeyVisible: document.body.textContent.includes(${JSON.stringify(API_KEY)})
  }))()`);

  info(`location: ${probe.href}`);
  info(`localStorage whorl.apiKey = ${probe.storedKey ? probe.storedKey.slice(0, 8) + '…' + `(len ${probe.storedKey.length})` : '(empty)'}`);
  info(`localStorage whorl.baseUrl = ${probe.storedBase}`);
  info(`table rows: ${JSON.stringify(probe.rows.slice(0, 8))}`);
  info(`nav count: ${probe.navCount}`);

  if (probe.storedKey && probe.storedKey === API_KEY) pass('localStorage whorl.apiKey 已注入', `${probe.storedKey.slice(0, 8)}…${probe.storedKey.slice(-4)}`);
  else if (probe.storedKey) fail('localStorage whorl.apiKey 已注入', `值不匹配后端 key（页面 ${probe.storedKey.slice(0, 8)}… vs CLI ${API_KEY.slice(0, 8)}…）`);
  else fail('localStorage whorl.apiKey 已注入', 'localStorage 为空 → 会 401 并回落 mock');

  if (probe.errCount === 0) pass('window.__errs 为空', `0 errors`);
  else fail('window.__errs 为空', `${probe.errCount} error(s): ${probe.errs.join(' | ')}`);

  if (probe.bodyHasName) pass(`页面出现真实后端数据 ${WIN_NAME}`, `rows=${probe.rows.filter((r) => r.includes(WIN_NAME)).length}`);
  else fail(`页面出现真实后端数据 ${WIN_NAME}`, `rows=${JSON.stringify(probe.rows.slice(0, 8))}`);

  if (probe.rows.some((r) => r.includes('FB-美国-01'))) fail('页面不是 mock 数据', '出现 mock 种子 FB-美国-01');
  else pass('页面不是 mock 数据', '未见 mock 种子窗口名');

  if (probe.apiKeyVisible) fail('页面不泄露 api-key', 'DOM 文本里出现了完整 key');
  else pass('页面不泄露 api-key', 'DOM 文本无完整 key');

  // cross-check against the Go service behind the same key the page uses
  const viaApi = await httpJson(52800, '/windows', { Authorization: `Bearer ${probe.storedKey}` }).catch((e) => ({ status: 0, text: e.message }));
  info(`direct GET /windows with page key: HTTP ${viaApi.status}`);

  // ---- 3. screenshot (renderer, not the desktop) --------------------------
  // The BrowserWindow defaults to 1280x820; the deliverable is a 1600-wide
  // shot, so widen the OS window first and let the page reflow. Falls back to
  // an emulation override if the window manager refuses.
  const shot = path.join(SHOTS, 'desktop-real-backend-1600.png');
  try {
    try {
      const { windowId } = await browser.getWindowForTarget(uiPage.targetId);
      await browser.setWindowBounds(windowId, { width: SCREEN_W, height: 1000, windowState: 'normal' });
    } catch (e) { info(`setWindowBounds skipped: ${e.message}`); }
    await ev('window.dispatchEvent(new Event("resize"))');
    await sleep(1200);
    const vw = await ev('window.innerWidth');
    if (vw < SCREEN_W - 40) {
      await browser.conn.send('Emulation.setDeviceMetricsOverride',
        { width: SCREEN_W, height: 1000, deviceScaleFactor: 1, mobile: false }, { sessionId: sid });
      await sleep(600);
      info(`emulated viewport ${SCREEN_W}x1000 (window reported ${vw}px)`);
    }
    const cap = await browser.conn.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false }, { sessionId: sid });
    fs.writeFileSync(shot, Buffer.from(cap.data, 'base64'));
    const kb = Math.round(fs.statSync(shot).size / 1024);
    const dims = pngDimensions(shot) || '?';
    if (kb > 10) pass('截图落盘', `${path.relative(process.cwd(), shot)} (${dims}, ${kb} KB)`);
    else fail('截图落盘', `file too small (${kb} KB)`);
    info(`renderer viewport after widen: ${await ev('window.innerWidth')}x${await ev('window.innerHeight')}`);
  } catch (e) {
    fail('截图落盘', e.message);
  }

  await browser.detach(sid);
  try { browser.close(); } catch { /* */ }

  // ---- 4. teardown -------------------------------------------------------
  const treeBefore = descendantsOf(child.pid);
  if (process.env.WHORL_KEEP !== '1') {
    try { await control(ctrlPort, '/shutdown'); } catch { /* fall through */ }
    let by = Date.now() + 25000;
    while (Date.now() < by && !exited) await sleep(200);
    if (!exited) { if (IS_WIN) killChildHard(child); else try { child.kill('SIGTERM'); } catch { /* */ } }
    by = Date.now() + 10000;
    while (Date.now() < by && !exited) await sleep(200);
    if (!exited) { if (IS_WIN) killChildHard(child); else try { child.kill('SIGKILL'); } catch { /* */ } }
  }
  await sleep(1500);

  const stillAlive = treeBefore.filter((pid) => { try { process.kill(pid, 0); return true; } catch { return false; } });
  if (stillAlive.length === 0) pass('进程树收干净', `exit=${JSON.stringify(exited)}`);
  else fail('进程树收干净', `still alive: ${stillAlive.join(',')}`);

  const left = leftovers(base);
  let oursTotal = 0;
  for (const [k, v] of Object.entries(left)) {
    const { mine } = attribute(v, child.pid);
    oursTotal += mine.length;
    if (mine.length) info(`leftover ${k} ours=${mine.length}: ${mine.join(' | ').slice(0, 160)}`);
  }
  if (oursTotal === 0) pass('无遗留 whorl/chromium', 'ours=0');
  else fail('无遗留 whorl/chromium', `ours=${oursTotal}`);

  // ---- 5. report ---------------------------------------------------------
  const report = {
    ok: results.every((r) => r.startsWith('PASS')),
    backendBinary: { kind: spawnLine[1], cmd: spawnLine[2] },
    apiKeyPrefix: probe.storedKey ? `${probe.storedKey.slice(0, 12)}…` : null,
    rows: probe.rows,
    errs: probe.errs,
    screenshot: shot,
    exit: exited,
    leftoverOurs: oursTotal,
    results,
  };
  fs.writeFileSync(path.join(SHOTS, 'e2e-real-report.json'), JSON.stringify(report, null, 2));
  fs.writeFileSync(path.join(SHOTS, 'e2e-real-summary.log'), results.join('\n') + '\n');
  try { fs.closeSync(logFd); } catch { /* */ }

  const failed = results.filter((r) => r.startsWith('FAIL')).length;
  console.log(`\n[e2e-real] ${results.length - failed}/${results.length} passed -> screenshots/e2e-real-report.json`);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.error('[e2e-real] fatal', e); process.exit(1); });
