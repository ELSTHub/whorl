'use strict';
/**
 * Boot smoke test, no external deps.
 *
 * Launches the app under the already-running X display (or xvfb, which the npm
 * script supplies) on Linux; on Windows directly on the desktop. Waits for the
 * main window, captures a screenshot of the primary screen (Linux: ImageMagick
 * `import` + `convert`; Windows: PowerShell System.Drawing CopyFromScreen, no
 * third-party tool), writes screenshots/desktop-<W>.png, then quits and verifies
 * no stray processes.
 *
 * Usage:
 *   xvfb-run -a --server-args="-screen 0 1600x1000x24" node tools/smoke.js
 *   node tools/smoke.js              (Windows)
 * Env:
 *   WHORL_SCREEN_W / WHORL_SCREEN_H  screenshot width label (default 1600x1000)
 *   WHORL_KEEP=1                   leave the app running after capture (debug)
 */

const fs = require('node:fs');
const path = require('node:path');
const { spawn, execFileSync } = require('node:child_process');
const { baseline, leftovers, descendantsOf, attribute } = require('./procs');
const { IS_WIN, killChildHard } = require('../src/platform');
const { findFreePort } = require('./ports');

const ROOT = path.resolve(__dirname, '..');
const ELECTRON = require('electron'); // path to the binary when required from node
const SHOTS = path.join(ROOT, 'screenshots');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function electronEnv(extra) {
  const env = { ...process.env, ...extra };
  // ELECTRON_RUN_AS_NODE=1 makes electron.exe run as plain Node (no BrowserWindow).
  delete env.ELECTRON_RUN_AS_NODE;
  return env;
}

/** Linux: ImageMagick import on the X display. */
async function captureWithImport(display, width) {
  const target = path.join(SHOTS, `_raw-${width}.png`);
  try {
    execFileSync('import', ['-display', display, '-window', 'root', target], { timeout: 20000 });
    if (fs.existsSync(target) && fs.statSync(target).size > 1000) return { ok: true, file: target, tool: 'import' };
    return { ok: false, reason: 'import produced an empty file' };
  } catch (e) {
    return { ok: false, reason: `import failed: ${e.message}` };
  }
}

/**
 * Windows: grab the primary screen with System.Drawing (CopyFromScreen) and
 * scale to <width> wide. No ImageMagick, no npm package. Returns {ok,file,tool}
 * or {ok:false,reason} — never pretends a missing desktop is a success.
 */
function captureWithWin32(width, screenW, screenH) {
  const target = path.join(SHOTS, `desktop-${width}.png`);
  const script = [
    "$ErrorActionPreference='Stop'",
    'Add-Type -AssemblyName System.Windows.Forms, System.Drawing',
    '$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds',
    'if ($b.Width -le 0 -or $b.Height -le 0) { throw "no primary screen (no desktop session?)" }',
    '$bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height',
    '$g=[System.Drawing.Graphics]::FromImage($bmp)',
    '$g.CopyFromScreen($b.X,$b.Y,0,0,$bmp.Size)',
    `$tw=${Math.round(width)}; $th=[int]($bmp.Height * $tw / $bmp.Width)`,
    '$out=New-Object System.Drawing.Bitmap $tw,$th',
    '$g2=[System.Drawing.Graphics]::FromImage($out)',
    '$g2.InterpolationMode=[System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic',
    '$g2.DrawImage($bmp,0,0,$tw,$th)',
    `$out.Save('${target.replace(/'/g, "''")}', [System.Drawing.Imaging.ImageFormat]::Png)`,
    '$g.Dispose(); $g2.Dispose(); $bmp.Dispose(); $out.Dispose()',
  ].join('\n');
  try {
    const encoded = Buffer.from(script, 'utf16le').toString('base64');
    execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
      `[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $s=[System.Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('${encoded}')); Invoke-Expression $s`],
    { timeout: 30000, encoding: 'utf8', windowsHide: true });
    if (fs.existsSync(target) && fs.statSync(target).size > 1000) return { ok: true, file: target, tool: 'win32-copyfromscreen' };
    return { ok: false, reason: 'CopyFromScreen produced an empty file' };
  } catch (e) {
    return { ok: false, reason: `windows screen capture failed: ${e.message}` };
  }
}

async function main() {
  fs.mkdirSync(SHOTS, { recursive: true });
  const display = process.env.DISPLAY || (IS_WIN ? null : ':99');
  const screenW = Number(process.env.WHORL_SCREEN_W || 1600);
  const screenH = Number(process.env.WHORL_SCREEN_H || 1000);
  const OUT = path.join(SHOTS, `desktop-${screenW}.png`);
  const logPath = path.join(SHOTS, 'smoke.log');
  const logFd = fs.openSync(logPath, 'w');

  // Windows has no SIGTERM: the only graceful quit path is the control hook's
  // /shutdown (taskkill would either be ignored by tray-minimize or hard-kill).
  let controlPort = process.env.WHORL_CONTROL_PORT ? Number(process.env.WHORL_CONTROL_PORT) : null;
  if (!controlPort) {
    try { controlPort = await findFreePort(9360); } catch { controlPort = null; }
  }

  const env = electronEnv({
    ...(display ? { DISPLAY: display } : {}),
    ...(controlPort ? { WHORL_CONTROL_PORT: String(controlPort) } : {}),
    WHORL_NO_SANDBOX: '1',
    WHORL_SMOKE: '1',
    WHORL_USER_DATA: process.env.WHORL_USER_DATA || path.join(ROOT, '.smoke-userdata'),
    ELECTRON_ENABLE_LOGGING: '1',
  });

  console.log(`[smoke] electron: ${ELECTRON}`);
  console.log(`[smoke] display: ${display || '(win32 native desktop)'} ${screenW}x${screenH}`);
  const child = spawn(ELECTRON, ['.', '--no-sandbox', '--disable-gpu'], {
    cwd: ROOT,
    env,
    stdio: ['ignore', logFd, logFd],
  });
  console.log(`[smoke] pid=${child.pid} log=${logPath}`);
  const base = baseline();   // other agents run their own Chromium; do not blame them
  const treeBefore = descendantsOf(child.pid);

  let exited = null;
  child.on('exit', (code, signal) => { exited = { code, signal }; });

  const startedAt = Date.now();
  let windowUp = false;
  // wait up to 25s for the main.log to report the window being shown
  const mainLog = path.join(env.WHORL_USER_DATA, 'logs', 'main.log');
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    if (exited) break;
    if (fs.existsSync(mainLog)) {
      const txt = fs.readFileSync(mainLog, 'utf8');
      if (/main window shown/.test(txt)) { windowUp = true; break; }
    }
    await sleep(250);
  }
  const bootMs = Date.now() - startedAt;
  console.log(`[smoke] window up: ${windowUp} in ${bootMs}ms`);

  if (!windowUp) {
    console.log('[smoke] FAIL: window never reported ready-to-show');
    console.log('--- main.log tail ---');
    try { console.log(fs.readFileSync(mainLog, 'utf8').split('\n').slice(-40).join('\n')); } catch { /* none */ }
    try { killChildHard(child); } catch { /* noop */ }
    process.exit(2);
  }

  // let the renderer finish its first paint (fonts, layout, IPC round-trips)
  await sleep(2500);
  const shot = IS_WIN
    ? captureWithWin32(screenW, screenW, screenH)
    : await captureWithImport(display, screenW);
  console.log(`[smoke] capture: ${JSON.stringify(shot)}`);

  let final = null;
  if (shot.ok) {
    if (IS_WIN) {
      final = shot.file;
      console.log(`[smoke] screenshot: ${OUT} (${fs.statSync(final).size} bytes)`);
    } else {
      // crop to the app window region and normalise to 1600-wide PNG
      try {
        execFileSync('convert', [shot.file, '-resize', `${screenW}x${screenH}`, OUT], { timeout: 30000 });
        final = OUT;
        console.log(`[smoke] screenshot: ${OUT} (${fs.statSync(OUT).size} bytes)`);
      } catch (e) {
        console.log(`[smoke] convert failed: ${e.message}`);
      }
    }
  } else {
    console.log(`[smoke] screenshot skipped: ${shot.reason}`);
  }

  // health / backend evidence straight from the app's own log
  let mainLogTxt = '';
  try { mainLogTxt = fs.readFileSync(mainLog, 'utf8'); } catch { /* none */ }
  const backendLog = path.join(env.WHORL_USER_DATA, 'logs', 'backend.log');
  let backendLogTxt = '';
  try { backendLogTxt = fs.readFileSync(backendLog, 'utf8'); } catch { /* none */ }
  console.log(`[smoke] main.log backend lines:`);
  for (const line of mainLogTxt.split('\n').filter((l) => /backend|health|proxy-auth|kernel|UI loaded/.test(l))) {
    console.log('   ' + line);
  }
  if (backendLogTxt) {
    console.log(`[smoke] backend.log tail:`);
    for (const line of backendLogTxt.split('\n').slice(-8)) console.log('   ' + line);
  }

  // graceful shutdown -> then verify nothing is left behind
  console.log('[smoke] requesting graceful quit');
  let quitViaControl = false;
  if (controlPort) {
    quitViaControl = await new Promise((resolve) => {
      try {
        const payload = '{}';
        const req = require('node:http').request({
          host: '127.0.0.1', port: controlPort, path: '/shutdown', method: 'POST',
          headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) },
          timeout: 5000,
        }, (res) => { res.resume(); res.on('end', () => resolve(res.statusCode === 200)); });
        req.on('error', () => resolve(false));
        req.on('timeout', () => { req.destroy(); resolve(false); });
        req.write(payload);
        req.end();
      } catch { resolve(false); }
    });
    console.log(`[smoke] control /shutdown on :${controlPort} -> ${quitViaControl}`);
  }
  if (!quitViaControl) {
    try { child.kill('SIGTERM'); } catch { /* noop */ }
  }
  const quitDeadline = Date.now() + 15000;
  while (Date.now() < quitDeadline && !exited) await sleep(150);
  if (!exited) {
    console.log('[smoke] still alive after 15s, killing tree');
    killChildHard(child);
  }
  await sleep(1500);
  console.log(`[smoke] electron exit: ${JSON.stringify(exited)}`);

  const leftover = leftovers(base);
  const survivingOwn = treeBefore.filter((pid) => { try { process.kill(pid, 0); return true; } catch { return false; } });
  console.log('[smoke] leftover processes (new since baseline, attributed):');
  const oursByFamily = {};
  let oursTotal = 0;
  for (const [k, v] of Object.entries(leftover)) {
    const { mine, foreign } = attribute(v, child.pid);
    oursByFamily[k] = mine.length;
    oursTotal += mine.length;
    console.log(`   ${k}: ours=${mine.length} other-agent=${foreign.length}${mine.length ? ` -> ${mine.join(' | ').slice(0, 140)}` : ''}`);
  }
  console.log(`[smoke] own process tree pids still alive: ${survivingOwn.length ? survivingOwn.join(',') : 'none'}`);

  const report = {
    ok: windowUp && !!final,
    platform: process.platform,
    bootMs,
    screenshot: final,
    screenshotSkipped: final ? null : (shot.reason || 'capture failed'),
    exit: exited,
    leftoverOurs: oursByFamily,
    leftoverOursTotal: oursTotal,
    survivingOwnPids: survivingOwn,
    uiSource: (/UI loaded from (.*)/.exec(mainLogTxt) || [])[1] || null,
  };
  fs.writeFileSync(path.join(SHOTS, 'smoke-report.json'), JSON.stringify(report, null, 2));
  console.log('[smoke] report:', JSON.stringify(report));
  try { fs.closeSync(logFd); } catch { /* noop */ }
  process.exit(report.ok ? 0 : 3);
}

main().catch((e) => { console.error('[smoke] fatal', e); process.exit(1); });
