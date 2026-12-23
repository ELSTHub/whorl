'use strict';
/**
 * tools/env-window-accept.js — 有头窗口 + 接管面板的可复现实测。
 *
 * 全程只碰壳的公开面：WHORL_CONTROL_PORT 的 localhost 钩子（测试专用）转发到
 * window.whorl.env.*，与 UI 上点「打开环境」走同一条 IPC。不 mock、不直接调 env-control。
 *
 * 证据（全部落 screenshots/env-window/）：
 *   panel.jpg          接管面板 + 一个真实 chromium 窗口并排
 *   thumbs-3.jpg       管理器 + 3 个环境窗口（3 缩略图对应的 3 个真窗口）
 *   after-close.jpg    全部关闭后的根窗口
 *   xvfb-root*.jpg     根窗口全景
 *   xdotool-*.txt      xdotool 窗口 id / 几何 / 窗口名 / ps 原文
 *   xwin-tree*.txt     xwininfo -root -tree 原文
 *   report.json        结构化证据
 *
 * 运行（需要 Xvfb；脚本不自己起，靠 xvfb-run 给 DISPLAY）：
 *   xvfb-run -a --server-args="-screen 0 1920x1080x24" node tools/env-window-accept.js
 *
 * 截图一律小 JPG（≤960 宽 / q80），原尺寸 PNG 只落盘存档。
 */

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn, execFileSync } = require('node:child_process');

const ROOT = path.resolve(__dirname, '..');
const OUT = path.join(ROOT, 'screenshots', 'env-window');
const ELECTRON = require('electron');
const { findFreePort } = require('./ports');
const { baseline, leftovers } = require('./procs');
const { IS_WIN, binName, killChildHard } = require('../src/platform');
const win32 = require('../src/win32-window');

const DISPLAY = process.env.DISPLAY;
const HOME = process.env.WHORL_HOME || path.resolve(ROOT, '..', '..', 'data-desk');
function resolveRustBin() {
  for (const d of ['release', 'debug']) {
    const p = path.resolve(ROOT, '..', 'core-rs', 'target', d, binName('whorl'));
    try { if (require('node:fs').statSync(p).isFile()) return p; } catch { /* next */ }
  }
  return path.resolve(ROOT, '..', 'core-rs', 'target', 'release', binName('whorl'));
}
const CLI = resolveRustBin();
const ENV_BIN = IS_WIN ? require('electron') : path.resolve(ROOT, 'node_modules', 'electron', 'dist', 'electron');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const report = { startedAt: new Date().toISOString(), platform: process.platform, display: DISPLAY, home: HOME, steps: [] };

function sh(cmd, args, timeout = 20000) {
  try {
    return {
      ok: true,
      out: execFileSync(cmd, args, {
        encoding: 'utf8', timeout, env: { ...process.env, DISPLAY, WHORL_HOME: HOME },
      }).trim(),
    };
  } catch (e) {
    return { ok: false, out: String(e.stdout || '').trim(), err: e.message };
  }
}

const write = (name, text) => fs.writeFileSync(path.join(OUT, name), text);

/** 窗口几何：Windows 走 Win32 GetWindowRect，Linux 走 xdotool。 */
function geomOf(wid) {
  if (IS_WIN) {
    const r = win32.listSync({ timeout: 10000 });
    if (!r.ok) return null;
    const w = r.windows.find((x) => x.hwnd === Number(wid) || x.hex === wid);
    return w ? { x: w.x, y: w.y, width: w.width, height: w.height } : null;
  }
  const g = sh('xdotool', ['getwindowgeometry', '--shell', String(wid)]).out;
  const m = /X=(-?\d+)\nY=(-?\d+)\nWIDTH=(\d+)\nHEIGHT=(\d+)/.exec(g);
  return m ? { x: Number(m[1]), y: Number(m[2]), width: Number(m[3]), height: Number(m[4]) } : null;
}

/** 找某 pid 下面积最大的可见窗口（Electron 的窗口也走这条）。 */
function biggestWindowOf(pid) {
  if (IS_WIN) {
    const r = win32.listSync({ timeout: 10000 });
    if (!r.ok) return null;
    let best = null;
    for (const w of r.windows) {
      if (Number(w.pid) !== Number(pid)) continue;
      if (w.width < 200 || w.height < 200) continue;
      const area = w.width * w.height;
      if (!best || area > best.area) {
        best = { id: w.hwnd, hex: w.hex, geometry: { x: w.x, y: w.y, width: w.width, height: w.height }, area };
      }
    }
    return best;
  }
  const ids = sh('xdotool', ['search', '--onlyvisible', '--pid', String(pid)]).out.split('\n').filter(Boolean).map(Number);
  let best = null;
  for (const id of ids) {
    const g = geomOf(id);
    if (!g || g.width < 200 || g.height < 200) continue;
    const area = g.width * g.height;
    if (!best || area > best.area) best = { id, hex: `0x${id.toString(16)}`, geometry: g, area };
  }
  return best;
}

function moveWindow(wid, rect) {
  if (!wid) return null;
  if (IS_WIN) {
    const r = win32.moveManySync([{
      hwnd: Number(wid),
      x: rect.x == null ? null : rect.x,
      y: rect.y == null ? null : rect.y,
      width: rect.width || null,
      height: rect.height || null,
    }], { timeout: 10000 });
    if (!r.ok) {
      report.steps.push({ step: 'move', wid, error: r.reason });
      return null;
    }
    return geomOf(wid);
  }
  if (rect.width && rect.height) sh('xdotool', ['windowsize', String(wid), String(rect.width), String(rect.height)]);
  if (rect.x != null && rect.y != null) sh('xdotool', ['windowmove', String(wid), String(rect.x), String(rect.y)]);
  return geomOf(wid);
}

/**
 * 截图。Linux：本机没有 xwd，`import -window <id>` 在 Electron/Chromium 窗口上会挂住
 * （等不到完整重绘）。可行路径是 ffmpeg x11grab：给定矩形，从根窗口裁出那块。
 * Windows：PowerShell System.Drawing CopyFromScreen 截主屏，再按矩形裁剪/缩放。
 * 输出永远是小 JPG；原尺寸 PNG 另存。
 */
function capture(rect, file) {
  const png = path.join(OUT, file.replace(/\.jpg$/, '.png'));
  const jpg = path.join(OUT, file);
  const r = rect || (IS_WIN ? { x: 0, y: 0, width: 0, height: 0 } : { x: 0, y: 0, width: 1920, height: 1080 });
  if (IS_WIN) {
    const script = [
      "$ErrorActionPreference='Stop'",
      'Add-Type -AssemblyName System.Windows.Forms, System.Drawing',
      '$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds',
      'if ($b.Width -le 0 -or $b.Height -le 0) { throw "no primary screen" }',
      '$full=New-Object System.Drawing.Bitmap $b.Width,$b.Height',
      '$gf=[System.Drawing.Graphics]::FromImage($full)',
      '$gf.CopyFromScreen($b.X,$b.Y,0,0,$full.Size)',
      `$rx=${r.width > 0 ? Math.max(0, Math.round(r.x)) : 0}; $ry=${r.height > 0 ? Math.max(0, Math.round(r.y)) : 0}`,
      `$rw=${r.width > 0 ? Math.round(r.width) : '$($b.Width)'}; $rh=${r.height > 0 ? Math.round(r.height) : '$($b.Height)'}`,
      '$rw=[Math]::Min([int]$rw,$full.Width); $rh=[Math]::Min([int]$rh,$full.Height)',
      '$crop=$full.Clone((New-Object System.Drawing.Rectangle([int]$rx,[int]$ry,[int]$rw,[int]$rh)),$full.PixelFormat)',
      `$crop.Save('${png.replace(/'/g, "''")}', [System.Drawing.Imaging.ImageFormat]::Png)`,
      '$tw=960; $th=[int]($crop.Height*$tw/$crop.Width)',
      '$small=New-Object System.Drawing.Bitmap $tw,$th',
      '$gs=[System.Drawing.Graphics]::FromImage($small)',
      '$gs.InterpolationMode=[System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic',
      '$gs.DrawImage($crop,0,0,$tw,$th)',
      `$small.Save('${jpg.replace(/'/g, "''")}', [System.Drawing.Imaging.ImageFormat]::Jpeg)`,
      '$gf.Dispose(); $gs.Dispose(); $full.Dispose(); $crop.Dispose(); $small.Dispose()',
    ].join('\n');
    try {
      const encoded = Buffer.from(script, 'utf16le').toString('base64');
      execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
        `$s=[System.Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('${encoded}')); Invoke-Expression $s`],
      { timeout: 30000, windowsHide: true });
      return { png, jpg, bytes: fs.statSync(jpg).size, rect: r };
    } catch (e) {
      report.steps.push({ step: 'capture', file, error: e.message });
      return null;
    }
  }
  const env = { ...process.env, DISPLAY };
  const size = `${Math.max(8, r.width)}x${Math.max(8, r.height)}`;
  const num = (DISPLAY.match(/:(\d+)/) || [])[1] || '99';
  const pos = `:${num}+${Math.max(0, r.x)},${Math.max(0, r.y)}`;
  try {
    execFileSync('ffmpeg', ['-hide_banner', '-loglevel', 'error',
      '-f', 'x11grab', '-video_size', size, '-i', pos, '-frames:v', '1', '-y', png],
    { timeout: 20000, env });
    execFileSync('convert', [png, '-resize', '960x>', '-quality', '80', jpg], { timeout: 20000, env });
    return { png, jpg, bytes: fs.statSync(jpg).size, rect: r };
  } catch (e) {
    report.steps.push({ step: 'capture', file, error: e.message });
    return null;
  }
}

function control(port, p, body = {}, timeout = 180000) {
  return new Promise((resolve, reject) => {
    const payload = JSON.stringify(body);
    const req = http.request({
      host: '127.0.0.1', port, path: p, method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) },
      timeout,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* text */ }
        if (!json || json.ok !== true) { reject(new Error(`${p}: ${text.slice(0, 400)}`)); return; }
        resolve(json.data);
      });
    });
    req.setTimeout(timeout, () => req.destroy(new Error(`timeout ${p}`)));
    req.on('error', reject);
    req.write(payload);
    req.end();
  });
}

function listWindows() {
  // 必须走 WHORL_HOME（在 sh() 里注入）：脚本 cwd 是 app/desktop，CLI 默认
  // home 是仓库 data/，而壳这边用的是 data-desk —— 不传就会"壳里 3 个、脚本里 0 个"。
  const r = sh(CLI, ['list', '--json'], 20000);
  if (!r.ok) throw new Error(`whorl list failed: ${r.err}`);
  let items = JSON.parse(r.out).items || [];
  if (!items.length) {
    const c = sh(CLI, ['create', '--name', 'desk', '--os', 'windows', '--count', '3', '--json'], 60000);
    if (!c.ok) throw new Error(`建环境失败: ${c.err}\n${c.out}`);
    items = JSON.parse(c.out);
    report.steps.push({ step: 'fixtures-created', count: items.length });
  }
  return items;
}

async function waitForControl(port, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const body = await new Promise((resolve, reject) => {
        const req = http.get({ host: '127.0.0.1', port, path: '/ping', timeout: 2000 }, (res) => {
          const c = []; res.on('data', (x) => c.push(x)); res.on('end', () => resolve(Buffer.concat(c).toString()));
        });
        req.on('error', reject);
        req.on('timeout', () => req.destroy(new Error('t')));
      });
      if (JSON.parse(body).ok) return true;
    } catch { /* not yet */ }
    // eslint-disable-next-line no-await-in-loop
    await sleep(600);
  }
  return false;
}

async function main() {
  if (!IS_WIN && !DISPLAY) throw new Error('需要 DISPLAY（用 xvfb-run 包一层）');
  fs.mkdirSync(OUT, { recursive: true });
  fs.mkdirSync(HOME, { recursive: true });
  const base = baseline();

  /** 某 pid 的可见窗口列表（Windows: Win32；Linux: xdotool）。 */
  function windowsOfPid(pid) {
    if (IS_WIN) {
      const r = win32.listSync({ timeout: 10000 });
      if (!r.ok) return { ok: false, out: '', reason: r.reason, list: [] };
      const ws = r.windows.filter((w) => Number(w.pid) === Number(pid));
      return { ok: true, out: ws.map((w) => `${w.hex} ${w.title}`).join('\n'), list: ws };
    }
    const r = sh('xdotool', ['search', '--onlyvisible', '--pid', String(pid)]);
    return { ok: r.ok, out: r.out, list: [] };
  }

  function findWindowByTitle(substr) {
    if (IS_WIN) {
      const r = win32.listSync({ timeout: 10000 });
      if (!r.ok) return null;
      const w = r.windows.find((x) => (x.title || '').includes(substr));
      return w ? w.hwnd : null;
    }
    const r = sh('xdotool', ['search', '--onlyvisible', '--name', substr]);
    return r.out.split('\n').filter(Boolean).map(Number)[0] || null;
  }

  function showWindow(wid, show) {
    if (IS_WIN) { win32.showWindow(wid, show).catch(() => {}); return; }
    sh('xdotool', [show ? 'windowmap' : 'windowunmap', String(wid)]);
  }

  function windowEvidence(pid) {
    if (IS_WIN) {
      const r = win32.listSync({ timeout: 10000 });
      const ws = r.ok ? r.windows.filter((w) => Number(w.pid) === Number(pid)) : [];
      return ws.map((w) => `${w.hex} pid=${w.pid} ${w.x},${w.y} ${w.width}x${w.height} "${w.title}"`).join('\n');
    }
    return [
      `$ xdotool search --onlyvisible --pid ${pid}`,
      sh('xdotool', ['search', '--onlyvisible', '--pid', String(pid)]).out,
    ].join('\n');
  }

  const cdpport = await findFreePort(9450);
  const ctrl = await findFreePort(9470);
  const corePort = process.env.WHORL_CORE_PORT || String(await findFreePort(53950));
  const ud = path.join(HOME, 'electron-profile-accept');

  Object.assign(report, { cdpPort: cdpport, controlPort: ctrl, corePort });

  const childEnv = {
    ...process.env,
    ...(DISPLAY ? { DISPLAY } : {}),
    WHORL_HOME: HOME,
    WHORL_USER_DATA: ud,
    WHORL_CDP_PORT: String(cdpport),
    WHORL_CONTROL_PORT: String(ctrl),
    WHORL_CORE_PORT: corePort,
    ELECTRON_DISABLE_SECURITY_WARNINGS: '1',
  };
  delete childEnv.ELECTRON_RUN_AS_NODE;
  const child = spawn(ENV_BIN, [ROOT, '--no-sandbox'], {
    cwd: ROOT,
    env: childEnv,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  let log = '';
  child.stdout.on('data', (d) => { log += d; });
  child.stderr.on('data', (d) => { log += d; });
  report.electronPid = child.pid;

  try {
    if (!(await waitForControl(ctrl, 90000))) throw new Error('壳的 control 钩子没起来');
    await sleep(3500);                                  // 等 UI 首帧
    report.steps.push({ step: 'shell-up', electronPid: child.pid, controlPort: ctrl, corePort });

    // 管理器窗口挪到左上、缩到 1180 宽，给右边留出环境窗口的位置
    const shell0 = biggestWindowOf(child.pid);
    report.shellWindow = shell0;
    report.shellRect = shell0 ? moveWindow(shell0.id, { x: 0, y: 0, width: 1180, height: 980 }) : null;

    const items = listWindows();
    const ids = items.slice(0, 3).map((w) => w.id);
    report.envIds = ids;
    report.steps.push({ step: 'fixtures', ids });

    // ---- 1. 有头打开第一个环境 ----
    const open1 = await control(ctrl, '/env/open', { id: ids[0], headful: true });
    report.open1 = open1;
    report.steps.push({
      step: 'env-open', id: ids[0], pid: open1.pid, port: open1.port,
      window: open1.window, headlessInCmdline: open1.headlessInCmdline, via: open1.via,
    });
    if (!open1.window) throw new Error(`有头启动后没有出现 ${IS_WIN ? 'Win32 窗口' : 'X 窗口'}（这是本任务的核心验收项）`);

    if (IS_WIN) {
      write('win32-windows.txt', windowEvidence(child.pid) + '\n' + windowEvidence(open1.pid));
      write(`win32-${ids[0]}.txt`, [
        `$ Win32 EnumWindows pid=${child.pid}`,
        windowEvidence(child.pid),
        '',
        `$ Win32 EnumWindows pid=${open1.pid}`,
        windowEvidence(open1.pid),
      ].join('\n'));
    } else {
      write('xwin-tree.txt', sh('xwininfo', ['-root', '-tree']).out || '');
      write(`xdotool-${ids[0]}.txt`, [
        `$ xdotool search --onlyvisible --pid ${open1.pid}`,
        sh('xdotool', ['search', '--onlyvisible', '--pid', String(open1.pid)]).out,
        '', `$ xdotool getwindowgeometry --shell ${open1.window.id}`,
        sh('xdotool', ['getwindowgeometry', '--shell', String(open1.window.id)]).out,
        '', '$ xdotool getwindowname',
        sh('xdotool', ['getwindowname', String(open1.window.id)]).out,
        '', `$ ps -o pid=,args= -p ${open1.pid}`,
        sh('ps', ['-o', 'pid=,args=', '-p', String(open1.pid)]).out,
        '', '$ xwininfo -id <wid>（几何/映射状态原文）',
        sh('xwininfo', ['-id', String(open1.window.id)]).out,
      ].join('\n'));
    }

    // ---- 2. 接管面板：截图 / 导航 / eval / verify ----
    //
    // 先导航到真实页面再截面板：面板里的实时画面必须是网页，不是新标签页的空壳。
    const nav = await control(ctrl, '/env/navigate', { id: ids[0], url: 'https://example.com/' }, 60000);
    report.navigate = nav;

    // 先把环境窗口放到左边、面板放右边，两个都完整可见再截。
    report.pos1 = await control(ctrl, '/env/position', { id: ids[0], rect: { x: 0, y: 0, width: 900, height: 760 } }, 30000);
    const panel = await control(ctrl, '/env/openPanel', { id: ids[0] }, 30000);
    report.panel = panel;
    await sleep(3500);                                   // 面板先抓到第一帧
    const panelWid = findWindowByTitle('接管控制');
    report.panelWindow = panelWid ? {
      id: panelWid,
      hex: IS_WIN ? `0x${Number(panelWid).toString(16)}` : `0x${panelWid.toString(16)}`,
      geometry: geomOf(panelWid),
    } : null;
    report.panelRect = panelWid ? moveWindow(panelWid, { x: 905, y: 0, width: 1000, height: 1000 }) : null;
    await sleep(1200);
    report.capturePanel = capture({ x: 0, y: 0, width: 1910, height: 1010 }, 'panel.jpg');
    report.captureRoot = capture(null, 'xvfb-root.jpg');

    const shot = await control(ctrl, '/env/screenshot', { id: ids[0], quality: 70 }, 30000);
    fs.writeFileSync(path.join(OUT, `shot-${ids[0]}.jpg`), Buffer.from(shot.data, 'base64'));
    report.screenshot = { bytes: shot.bytes, format: shot.format, window: shot.window };


    const ev = await control(ctrl, '/env/eval', { id: ids[0], code: 'document.title' }, 30000);
    report.eval = ev;

    const ev2 = await control(ctrl, '/env/eval', {
      id: ids[0],
      code: 'JSON.stringify({title:document.title,url:location.href,ua:navigator.userAgent,lang:navigator.languages,tz:Intl.DateTimeFormat().resolvedOptions().timeZone,hc:navigator.hardwareConcurrency,win:window.innerWidth+"x"+window.innerHeight})',
    }, 30000);
    report.evalFingerprint = ev2;

    const ver = await control(ctrl, '/env/verify', { id: ids[0] }, 180000);
    report.verify = { pass: ver.pass, total: ver.total, fail: ver.fail, ephemeral: ver.ephemeral, rows: (ver.rows || []).slice(0, 10) };

    // ---- 3. 三个环境同时开，三个缩略图 ----
    const open2 = await control(ctrl, '/env/open', { id: ids[1], headful: true });
    const open3 = await control(ctrl, '/env/open', { id: ids[2], headful: true });
    report.open2 = { pid: open2.pid, port: open2.port, window: open2.window };
    report.open3 = { pid: open3.pid, port: open3.port, window: open3.window };

    // 每个环境导航到**不同**的真实页面，缩略图才不是三张一样的图。
    // 全部走网络（本机可达 example.com / w3.org / iana.org），不塞 data: URL ——
    // 缩略图的意义是三个环境各在看不同的东西。
    const navUrls = [
      'https://example.com/',
      'https://www.w3.org/',
      'https://www.iana.org/help/example-domains',
    ];
    const navs = {};
    for (let i = 0; i < ids.length; i++) {
      // eslint-disable-next-line no-await-in-loop
      navs[ids[i]] = await control(ctrl, '/env/navigate', { id: ids[i], url: navUrls[i] }, 60000).catch((e) => ({ error: e.message }));
    }
    report.navigate3 = navs;
    await sleep(2000);

    // 面板让位：把 3 个环境窗口平铺到右半屏，管理器留在左边
    if (panelWid) showWindow(panelWid, false);
    const tile = await control(ctrl, '/env/tile', {
      ids, opts: { columns: 1, gap: 8, area: { x: 1180, y: 0, width: 740, height: 1080 } },
    }, 40000);
    report.tile3 = tile;
    await sleep(1500);
    report.list3 = await control(ctrl, '/env/list', {}, 30000);
    report.captureThumbs = capture({ x: 0, y: 0, width: 1910, height: 1070 }, 'thumbs-3.jpg');
    report.captureRoot3 = capture(null, 'xvfb-root-3.jpg');
    if (!IS_WIN) write('xwin-tree-3.txt', sh('xwininfo', ['-root', '-tree']).out || '');

    // 三张缩略图各自的 CDP 帧（证明是三个不同的页面，不是同一张复读）
    const thumbs = {};
    for (const id of ids) {
      // eslint-disable-next-line no-await-in-loop
      const s = await control(ctrl, '/env/screenshot', { id, quality: 45 }, 30000);
      fs.writeFileSync(path.join(OUT, `thumb-${id}.jpg`), Buffer.from(s.data, 'base64'));
      thumbs[id] = { bytes: s.bytes };
    }
    report.thumbShots = thumbs;
    if (panelWid) showWindow(panelWid, true);

    // ---- 4. 关闭：X 窗口消失 + 进程退出 ----
    const closes = [];
    for (const e of [{ id: ids[0], pid: open1.pid }, { id: ids[1], pid: open2.pid }, { id: ids[2], pid: open3.pid }]) {
      // eslint-disable-next-line no-await-in-loop
      const c = await control(ctrl, '/env/close', { id: e.id }, 60000);
      const after = windowsOfPid(e.pid);
      let alive = true;
      try { process.kill(e.pid, 0); } catch { alive = false; }
      closes.push({
        id: e.id, pid: e.pid, windowGone: c.windowGone, processGone: c.processGone,
        pidAliveAfter: alive, xdotoolAfter: after.out || '(空)',
        ...(IS_WIN ? { win32After: after.out || '(空)' } : {}),
      });
    }
    report.closes = closes;
    if (!IS_WIN) {
      report.xwinTreeAfterClose = sh('xwininfo', ['-root', '-tree']).out || '';
      write('xwin-tree-after-close.txt', report.xwinTreeAfterClose);
    }
    await sleep(1200);
    report.captureAfterClose = capture(null, 'after-close.jpg');

    // ---- 5. 收尾 ----
    await control(ctrl, '/shutdown', {}, 15000).catch(() => {});
    await sleep(5000);
  } finally {
    if (IS_WIN) {
      if (child.exitCode == null) killChildHard(child);
    } else {
      try { child.kill('SIGTERM'); } catch { /* gone */ }
    }
    await sleep(2500);
    if (!IS_WIN) {
      try { if (child.exitCode == null) child.kill('SIGKILL'); } catch { /* gone */ }
    }
    report.leftovers = leftovers(base);
    if (IS_WIN) {
      const ps = require('./procs');
      report.pgrep = {
        xvfb: '',
        chrome: ps.pgrep('chrome\\.exe').join('\n'),
        electron: ps.pgrep('electron\\.exe').join('\n'),
        whorl: ps.pgrep('whorl\\.exe').join('\n'),
      };
    } else {
      report.pgrep = {
        xvfb: sh('pgrep', ['-af', 'Xvfb']).out,
        chrome: sh('pgrep', ['-af', 'ungoogled-chromium']).out,
        electron: sh('pgrep', ['-af', 'electron/dist/electron']).out,
        whorl: sh('pgrep', ['-af', '/bin/whorl serve']).out,
      };
    }
    // 本机还有别的 agent 在跑 vendor 内核（data-real / data）；留没留垃圾要按
    // 自己的 profile 路径判，否则会把别人的进程算成自己的尾巴。
    const chromeAll = (report.pgrep.chrome || '').split('\n').filter(Boolean);
    report.leftoversMine = {
      chrome: chromeAll.filter((x) => x.includes(`${HOME}/profiles`)),
      electron: (report.pgrep.electron || '').split('\n').filter(Boolean),
      whorl: (report.pgrep.whorl || '').split('\n').filter(Boolean),
    };
    report.pgrepChromeAll = chromeAll.length;
    report.finishedAt = new Date().toISOString();
    write('electron.log', log);
    fs.writeFileSync(path.join(OUT, 'report.json'), JSON.stringify(report, null, 2));
    console.log(JSON.stringify({
      ok: !report.error,
      open1: report.open1 && { pid: report.open1.pid, port: report.open1.port, window: report.open1.window, headlessInCmdline: report.open1.headlessInCmdline },
      eval: report.eval, verify: report.verify && { pass: report.verify.pass, total: report.verify.total, fail: report.verify.fail },
      closes: report.closes, leftoversMine: report.leftoversMine,
    }, null, 2));
  }
}

main().catch((e) => {
  report.error = e.stack || e.message;
  try {
    fs.mkdirSync(OUT, { recursive: true });
    fs.writeFileSync(path.join(OUT, 'report.json'), JSON.stringify(report, null, 2));
  } catch { /* noop */ }
  console.error('ACCEPTANCE FAILED:', e.stack || e.message);
  process.exit(1);
});
