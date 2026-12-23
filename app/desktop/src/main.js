'use strict';
/**
 * Whorl desktop shell - Electron main process.
 *
 * Responsibilities:
 *   - single-instance lock
 *   - --no-sandbox / hardware accel switches (root-in-container baseline)
 *   - backend supervision (backend.js) + health gating before the UI is shown
 *   - main window loading ../ui/index.html (falls back to a built-in error page)
 *   - application menu (文件 / 视图 / 窗口 / 帮助)
 *   - tray with minimize-on-close behaviour
 *   - IPC surface backing window.whorl
 *   - window arrangement (windows.js),
 *     kernel self-check (updater.js); multi-window sync forwards to whorl-server /sync/*
 *   - deterministic shutdown of the Go child, aux windows and the CDP endpoint
 */

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const { execFileSync } = require('node:child_process');

const electron = require('electron');
const {
  app, BrowserWindow, Menu, shell, dialog, ipcMain, screen, session,
} = electron;

const { Backend } = require('./backend');
const { WindowArranger, grid } = require('./windows');
const { TrayController } = require('./tray');
const { KernelCheck } = require('./updater');
const { EnvControl, bootstrapDisplaySync } = require('./env-control');
const { binName, IS_WIN } = require('./platform');
const { redact } = require('./log-util');

// ---------------------------------------------------------------- paths ----
const DESKTOP_DIR = path.resolve(__dirname, '..');
const APP_DIR = path.resolve(DESKTOP_DIR, '..');            // .../app
const UI_DIR = path.resolve(APP_DIR, 'ui');
const UI_INDEX = path.join(UI_DIR, 'index.html');
const FALLBACK_INDEX = path.join(DESKTOP_DIR, 'resources', 'fallback-ui', 'index.html');
// Backend dir: packaged/legacy `app/core` (binary at bin/whorl) or Rust workspace
// `app/core-rs` (binary at target/release/whorl after `cargo build --release`).
const CORE_DIR = (() => {
  const legacy = path.resolve(APP_DIR, 'core');
  const rust = path.resolve(APP_DIR, 'core-rs');
  if (fs.existsSync(path.join(legacy, 'bin', binName('whorl')))) return legacy;
  if (fs.existsSync(path.join(APP_DIR, 'core', 'bin'))) return legacy;
  return rust;
})();
function resolveCliBin() {
  const names = [binName('whorl')];
  const dirs = [
    path.join(CORE_DIR, 'bin'),
    CORE_DIR,
    path.join(CORE_DIR, 'target', 'release'),
    path.join(CORE_DIR, 'target', 'debug'),
    path.join(APP_DIR, 'core', 'bin'),
  ];
  for (const d of dirs) for (const n of names) {
    const p = path.join(d, n);
    try { if (fs.statSync(p).isFile()) return p; } catch { /* next */ }
  }
  return path.join(CORE_DIR, 'bin', binName('whorl'));
}
const RESOURCES_DIR = path.join(DESKTOP_DIR, 'resources');
// 开发布局：APP_DIR=<repo>/app，上一级是仓库根 <repo>；
// 安装/分发布局：APP_DIR=<install>/resources/app，上一级是 <install>/resources。
// 优先从 vendor/ 动态发现最高版本内核目录（不再把版本号写死），缺失时回落默认目录名。
const REPO_ROOT = path.resolve(APP_DIR, '..');
const { discoverVendorKernel } = require('./updater');
const DISCOVERED_KERNEL = discoverVendorKernel(path.join(REPO_ROOT, 'vendor'));
const VENDOR_DIR = DISCOVERED_KERNEL.vendorDir;
const KERNEL_BIN = DISCOVERED_KERNEL.binPath;

const BACKEND_HOST = '127.0.0.1';
const BACKEND_PORT = Number(process.env.WHORL_CORE_PORT || 52800);
const DEFAULT_CDP_PORT = 9333;
const MINIMIZE_TO_TRAY_DEFAULT = true;

// --------------------------------------------------------------- switches --
const argvHas = (flag) => process.argv.includes(flag);
if (argvHas('--no-sandbox') || process.env.WHORL_NO_SANDBOX === '1' || process.getuid?.() === 0) {
  app.commandLine.appendSwitch('no-sandbox');
  app.commandLine.appendSwitch('disable-setuid-sandbox');
}
if (argvHas('--disable-gpu') || process.env.WHORL_DISABLE_GPU === '1') {
  app.commandLine.appendSwitch('disable-gpu');
  app.disableHardwareAcceleration();
}
// keep the shell's own debugging endpoint stable so arrange/sync can be exercised.
// If the preferred port is already taken (another Chromium may own it), pick the
// next free one - Chromium silently fails to bind otherwise, and arrange/sync
// would then talk to a completely different browser.
let _winBusyPortsCache = null;
function windowsListeningPorts() {
  if (_winBusyPortsCache) return _winBusyPortsCache;
  const set = new Set();
  try {
    const out = execFileSync('netstat', ['-ano', '-p', 'tcp'], {
      encoding: 'utf8',
      timeout: 3000,
      windowsHide: true,
    });
    for (const line of out.split(/\r?\n/)) {
      if (!/\bLISTENING\b/i.test(line)) continue;
      const cols = line.trim().split(/\s+/);
      const local = cols[1] || '';
      const m = /:(\d+)$/.exec(local);
      if (m) set.add(Number(m[1]));
    }
  } catch { /* netstat unavailable */ }
  _winBusyPortsCache = set;
  return set;
}

function isPortBusy(port) {
  if (IS_WIN) {
    return windowsListeningPorts().has(Number(port));
  }
  const hex = port.toString(16).toUpperCase().padStart(4, '0');
  for (const f of ['/proc/net/tcp', '/proc/net/tcp6']) {
    try {
      const txt = fs.readFileSync(f, 'utf8');
      for (const line of txt.split('\n').slice(1)) {
        const cols = line.trim().split(/\s+/);
        if (cols.length < 4) continue;
        const local = cols[1] || '';
        const state = cols[3];
        if (state !== '0A') continue;            // 0A = LISTEN
        if (local.split(':').pop() === hex) return true;
      }
    } catch { /* file absent on non-Linux */ }
  }
  return false;
}

function chooseCdpPort(preferred) {
  for (let p = preferred; p < preferred + 40; p++) {
    if (!isPortBusy(p)) return p;
  }
  return preferred; // give up; Chromium will report the failure
}

const cdpPortArg = process.argv.find((a) => a.startsWith('--remote-debugging-port='));
const PREFERRED_CDP_PORT = Number(process.env.WHORL_CDP_PORT || (cdpPortArg ? cdpPortArg.split('=')[1] : DEFAULT_CDP_PORT));
const CDP_PORT = process.env.WHORL_CDP_PORT ? PREFERRED_CDP_PORT : chooseCdpPort(PREFERRED_CDP_PORT);
if (CDP_PORT !== PREFERRED_CDP_PORT) {
  // logged later, once the logger exists
  process.env.WHORL_CDP_PORT_FALLBACK = `${PREFERRED_CDP_PORT}->${CDP_PORT}`;
}
app.commandLine.appendSwitch('remote-debugging-port', String(CDP_PORT));
app.commandLine.appendSwitch('remote-allow-origins', `http://${BACKEND_HOST}:${BACKEND_PORT}`);

// ------------------------------------------------------------- display ---
//
// 没有 DISPLAY 就自己拉一个 Xvfb，并且必须在 app ready 之前完成 ——
// Chromium 的 X11/Ozone 初始化读的是进程环境里**当时**的 DISPLAY，晚了就只能
// 要么起不来窗口、要么起来也是 EGL 全挂。见 env-control.bootstrapDisplaySync。
const DISPLAY_BOOT = (() => {
  if (process.platform !== 'linux') return { display: process.env.DISPLAY || null, owned: false, pid: null };
  const r = bootstrapDisplaySync({ display: process.env.WHORL_DISPLAY || process.env.DISPLAY });
  const x = { ...r };
  delete x.child;
  return x;
})();
if (DISPLAY_BOOT.display) process.env.DISPLAY = DISPLAY_BOOT.display;

// ------------------------------------------------------- userData 迁移 ---
/* 这一段必须在**任何** `app.getPath('userData')` 调用之前执行 —— 包括 :1xx 的
 * `WHORL_USER_DATA` 分支之后的 logs 路径（logPath）、以及 whenReady 里的那几处。
 *
 * 原因（这是本轮修掉的实质 bug）：`app.getPath('userData')` 本身**会创建目录**。
 * 旧实现先用它算目标路径、再 `existsSync(target)`，于是判断恒为真、迁移 0 次执行。
 * 现在只碰纯字符串路径：`app.getPath('appData')`（`~/.config` /
 * `~/Library/Application Support` / `%APPDATA%`，平台目录本身不因取路径而新建）、
 * 拼 `<appData>/whorl-desktop` 和旧名候选，先 existsSync 判、再 renameSync 搬，
 * 搬完才让后续代码走 `app.getPath('userData')`（那时 Electron 看到目录已存在，
 * 只是解析路径，不会再造一个空目录把迁移结果顶掉）。
 *
 * 完整语义在 ./userdata-migrate.js（纯函数，tools/test-userdata-migrate.js 单测）。
 */
const { migrateUserData } = require('./userdata-migrate');

const USERDATA_MIGRATION = process.env.WHORL_USER_DATA
  ? { migrated: false, reason: 'pinned-by-env' } // 目录是人给的，不猜
  : migrateUserData({
    appData: app.getPath('appData'),
    log: (line) => console.log(`[whorl] ${line}`),
  });

// --------------------------------------------------------------- logging ---
// isolated profiles (smoke tests, portable installs) may pin the data dir
if (process.env.WHORL_USER_DATA) {
  try {
    fs.mkdirSync(process.env.WHORL_USER_DATA, { recursive: true });
    app.setPath('userData', path.resolve(process.env.WHORL_USER_DATA));
  } catch { /* keep the platform default */ }
}

let logStream = null;
function logPath() {
  const dir = path.join(app.getPath('userData'), 'logs');
  fs.mkdirSync(dir, { recursive: true });
  return path.join(dir, 'main.log');
}
function log(line) {
  const text = redact(`[${new Date().toISOString()}] ${line}`);
  try { if (!logStream) logStream = fs.createWriteStream(logPath(), { flags: 'a' }); logStream.write(`${text}\n`); } catch { /* noop */ }
  // eslint-disable-next-line no-console
  console.log(text);
}

// ------------------------------------------------------------- app state ---
const state = {
  mainWindow: null,
  auxWindows: new Set(),
  backend: null,
  arranger: null,
  sync: null,
  tray: null,
  kernel: null,
  quitting: false,
  backendStatus: { ok: false, url: `http://${BACKEND_HOST}:${BACKEND_PORT}`, version: null },
  minimizeToTray: MINIMIZE_TO_TRAY_DEFAULT,
  lastArrange: null,
  spawnChrome: new Set(),   // pids of any chrome we launched for aux windows
  uiLoaded: false,
  env: null,                // EnvControl: headful launch + CDP takeover
  controlPanel: null,       // BrowserWindow for the takeover panel
  controlPanelId: null,     // env id currently shown in the panel
};

// ---------------------------------------------------------------- helpers --
const versions = () => ({
  app: app.getVersion(),
  electron: process.versions.electron,
  chrome: process.versions.chrome,
  node: process.versions.node,
  v8: process.versions.v8,
});

function send(event, payload) {
  if (!state.mainWindow || state.mainWindow.isDestroyed()) return;
  try { state.mainWindow.webContents.send(`whorl:${event}`, payload); } catch { /* window gone */ }
}

function broadcastWindowCount() {
  const count = countAllWindows();
  send('window-count', { count, aux: state.auxWindows.size, main: 1 });
  if (state.tray) state.tray.refresh({ windowCount: count });
}

function countAllWindows() {
  let aux = 0;
  for (const w of state.auxWindows) if (w && !w.isDestroyed()) aux += 1;
  return aux + 1; // + main window
}

function iconPath() {
  const p = path.join(RESOURCES_DIR, 'icon.png');
  return fs.existsSync(p) ? p : undefined;
}

function errorPageHtml({ title, detail, hint }) {
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  return `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<style>
  :root{color-scheme:dark}
  *{box-sizing:border-box}
  body{margin:0;height:100vh;display:grid;place-items:center;background:#0e1116;color:#e6e8eb;
       font:14px/1.6 -apple-system,"Segoe UI",Roboto,"Helvetica Neue",Arial,"Noto Sans SC",sans-serif}
  .card{max-width:560px;padding:40px 44px;border:1px solid #232833;border-radius:12px;background:#12161d}
  h1{margin:0 0 12px;font-size:18px;letter-spacing:.01em}
  .dot{display:inline-block;width:8px;height:8px;border-radius:50%;background:#f05252;margin-right:8px;vertical-align:1px}
  p{margin:0 0 10px;color:#9aa4b2}
  code{background:#1b2029;border:1px solid #262c38;border-radius:4px;padding:1px 6px;font-size:12px;color:#c9d1d9}
  .hint{margin-top:18px;padding-top:16px;border-top:1px solid #232833;font-size:12px;color:#6c7684}
</style></head><body><div class="card">
  <h1><span class="dot"></span>${esc(title)}</h1>
  <p>${esc(detail)}</p>
  ${hint ? `<div class="hint">${hint}</div>` : ''}
</div></body></html>`;
}

async function showErrorPage(title, detail, hint) {
  if (!state.mainWindow || state.mainWindow.isDestroyed()) return;
  const html = errorPageHtml({ title, detail, hint });
  await state.mainWindow.webContents.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`);
}

// ------------------------------------------------------------ the window ---
function createMainWindow() {
  const win = new BrowserWindow({
    width: 1280,
    height: 820,
    minWidth: 1024,
    minHeight: 640,
    backgroundColor: '#0e1116',
    show: false,
    title: 'Whorl',
    icon: iconPath(),
    titleBarStyle: process.platform === 'darwin' ? 'hiddenInset' : 'default',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,               // preload reads local files for version info
      webSecurity: true,
      spellcheck: false,
      additionalArguments: [`--whorl-versions=${encodeURIComponent(JSON.stringify(versions()))}`],
    },
  });

  win.once('ready-to-show', () => {
    win.show();
    log(`main window shown (${win.getBounds().width}x${win.getBounds().height})`);
  });

  // external links go to the system browser, never in-app
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//i.test(url) && !url.startsWith(`http://${BACKEND_HOST}:${BACKEND_PORT}`)) {
      shell.openExternal(url).catch(() => {});
      return { action: 'deny' };
    }
    return { action: 'deny' };
  });

  win.webContents.on('did-fail-load', (_e, code, desc, url) => {
    log(`did-fail-load ${code} ${desc} ${redact(url)}`);
    if (code === -3) return; // aborted, usually a redirect
    showErrorPage('界面加载失败', `${desc} (${code})`, `目标：<code>${redact(url)}</code>`).catch(() => {});
  });

  win.webContents.on('render-process-gone', (_e, details) => {
    log(`renderer gone: ${details.reason} (exitCode=${details.exitCode})`);
  });

  win.on('close', (e) => {
    if (state.quitting) return;
    if (state.minimizeToTray && state.tray && state.tray.tray) {
      e.preventDefault();
      win.hide();
      log('main window hidden to tray (close intercepted)');
    }
  });

  win.on('closed', () => {
    state.mainWindow = null;
  });

  state.mainWindow = win;
  return win;
}

let uiLoadPromise = null;
async function loadUi(win) {
  // Serialize: the backend 'up' event and the bootstrap both want to load the
  // UI. A second concurrent loadFile aborts the first (ERR_ABORTED) and leaves
  // whichever finished last on screen.
  if (uiLoadPromise) return uiLoadPromise;
  uiLoadPromise = (async () => {
    const url = `http://${BACKEND_HOST}:${BACKEND_PORT}/`;
    // mock=0 forces the real Go service; key/base come from the CLI so the
    // renderer never boots with an empty localStorage and silently falls back
    // to mock data (a 401 that "looks like it works" is the failure mode here).
    const key = state.backend ? await state.backend.ensureApiKey() : { ok: false };
    const query = {
      mock: '0',
      base: url.replace(/\/+$/, ''),
      apiBase: url,          // kept for resources/fallback-ui/index.html
      shell: 'desktop',
      ...(key && key.ok ? { key: key.key } : {}),
    };
    log(`UI query prepared: mock=0 base=${query.base} key=${key && key.ok ? `${key.key.slice(0, 8)}…` : 'MISSING'}`);
    if (fs.existsSync(UI_INDEX)) {
      try {
        await win.loadFile(UI_INDEX, { query });
        state.uiLoaded = true;
        log(`UI loaded from ${UI_INDEX}`);
        return { ok: true, source: 'file', path: UI_INDEX };
      } catch (e) {
        log(`loadFile(../ui) failed: ${e.message}`);
      }
    } else {
      log(`UI entry missing: ${UI_INDEX} (owned by app/ui; not created by this shell)`);
    }

    // Bundled fallback shell UI, so the app is never a blank window while app/ui
    // is still being written. It talks to window.whorl exactly like the real UI.
    if (fs.existsSync(FALLBACK_INDEX)) {
      try {
        await win.loadFile(FALLBACK_INDEX, { query: { ...query, fallback: '1' } });
        state.uiLoaded = true;
        log(`UI loaded from fallback ${FALLBACK_INDEX}`);
        return { ok: true, source: 'fallback', path: FALLBACK_INDEX };
      } catch (e) {
        log(`fallback loadFile failed: ${e.message}`);
      }
    }

    // Last resort: the Go service may serve the same static bundle. Only accept
    // it if it actually returns an HTML document (a bare dir listing is not a UI).
    try {
      const probe = await new Promise((resolve) => {
        const req = http.get(`${url}`, { timeout: 5000 }, (res) => {
          const chunks = [];
          res.on('data', (c) => chunks.push(c));
          res.on('end', () => resolve({ status: res.statusCode, type: res.headers['content-type'] || '', body: Buffer.concat(chunks).toString('utf8').slice(0, 2000) }));
        });
        req.on('error', (e) => resolve({ error: e.message }));
        req.on('timeout', () => { req.destroy(); resolve({ error: 'timeout' }); });
      });
      const looksLikeApp = probe.status === 200
        && /text\/html/i.test(probe.type)
        && /<html|<!doctype/i.test(probe.body)
        && !/Directory listing for/i.test(probe.body);
      if (looksLikeApp) {
        await win.loadURL(url);
        state.uiLoaded = true;
        log(`UI loaded from backend ${url}`);
        return { ok: true, source: 'backend', url };
      }
      log(`backend / is not an app entry (status=${probe.status} type=${probe.type}); refusing to load it`);
    } catch (e) {
      log(`loadURL(${url}) failed: ${e.message}`);
    }

    await showErrorPage(
      '未找到界面文件',
      `界面入口不在预期位置：<code>${UI_INDEX}</code>`,
      `API 基址仍指向 <code>${url}</code>。等 <code>app/ui</code> 就位后重新启动即可。`,
    );
    return { ok: false, source: 'error-page', path: UI_INDEX };
  })().finally(() => { uiLoadPromise = null; });
  return uiLoadPromise;
}

// ------------------------------------------------------------------ menu ---
function buildMenu() {
  const isMac = process.platform === 'darwin';
  const template = [
    ...(isMac ? [{ role: 'appMenu' }] : []),
    {
      label: '文件',
      submenu: [
        { label: '新建窗口', accelerator: 'CmdOrCtrl+N', click: () => openAuxWindow() },
        { label: '批量创建窗口…', accelerator: 'CmdOrCtrl+Shift+N', click: () => promptBatchCreate() },
        { type: 'separator' },
        { label: '导入窗口配置…', accelerator: 'CmdOrCtrl+O', click: () => importConfig() },
        { label: '导出窗口配置…', accelerator: 'CmdOrCtrl+S', click: () => exportConfig() },
        { type: 'separator' },
        isMac ? { role: 'close', label: '关闭窗口' } : { label: '退出', accelerator: 'CmdOrCtrl+Q', click: () => quitApp() },
      ],
    },
    {
      label: '视图',
      submenu: [
        { label: '刷新', accelerator: 'CmdOrCtrl+R', click: () => state.mainWindow?.reload() },
        { label: '强制刷新', accelerator: 'CmdOrCtrl+Shift+R', click: () => state.mainWindow?.webContents.reloadIgnoringCache() },
        { type: 'separator' },
        { role: 'toggleDevTools', label: '开发者工具', accelerator: 'F12' },
        { type: 'separator' },
        { role: 'zoomIn', label: '放大' },
        { role: 'zoomOut', label: '缩小' },
        { role: 'resetZoom', label: '实际大小' },
        { type: 'separator' },
        { role: 'togglefullscreen', label: '全屏' },
      ],
    },
    {
      label: '窗口',
      submenu: [
        { role: 'minimize', label: '最小化' },
        { label: '隐藏到托盘', accelerator: 'CmdOrCtrl+H', click: () => state.mainWindow?.hide() },
        { type: 'separator' },
        {
          label: '一键排列（当前全部窗口）',
          accelerator: 'CmdOrCtrl+Shift+A',
          click: () => runArrange({ columns: 3, gap: 8 }),
        },
        {
          label: '排列为 2 列',
          click: () => runArrange({ columns: 2, gap: 8 }),
        },
        { type: 'separator' },
        {
          label: '打开环境…（有头 + 接管）',
          accelerator: 'CmdOrCtrl+Shift+O',
          click: () => promptOpenEnv(),
        },
        {
          label: '接管控制面板',
          accelerator: 'CmdOrCtrl+Shift+K',
          click: () => openControlPanel(state.controlPanelId || undefined),
        },
        { type: 'separator' },
        { label: '关闭全部辅助窗口', click: () => closeAuxWindows() },
      ],
    },
    {
      label: '帮助',
      submenu: [
        {
          label: '关于 Whorl',
          click: () => {
            const v = versions();
            dialog.showMessageBox(state.mainWindow || undefined, {
              type: 'info',
              title: '关于 Whorl',
              message: 'Whorl Desktop',
              detail: [
                `应用 ${v.app}`,
                `Electron ${v.electron}`,
                `Chromium ${v.chrome}`,
                `Node ${v.node}`,
                '',
                `后端 ${state.backendStatus.ok ? '已连接' : '未连接'}：http://${BACKEND_HOST}:${BACKEND_PORT}`,
                `内核 ${state.kernel ? state.kernel.version : 'unknown'}`,
                `数据目录 ${app.getPath('userData')}`,
              ].join('\n'),
              buttons: ['好'],
            }).catch(() => {});
          },
        },
        { label: '打开数据目录', click: () => shell.openPath(app.getPath('userData')).catch(() => {}) },
        { label: '打开日志目录', click: () => shell.openPath(path.join(app.getPath('userData'), 'logs')).catch(() => {}) },
        { label: '内核自检', click: () => runKernelSelfCheck(true) },
      ],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

// ------------------------------------------------------------ aux windows --
function openAuxWindow(opts = {}) {
  const display = screen.getPrimaryDisplay().workAreaSize;
  const width = opts.width || 640;
  const height = opts.height || 480;
  const offset = state.auxWindows.size * 24;
  const win = new BrowserWindow({
    width,
    height,
    x: opts.x != null ? opts.x : Math.min(48 + offset, Math.max(0, display.width - width)),
    y: opts.y != null ? opts.y : Math.min(48 + offset, Math.max(0, display.height - height)),
    title: opts.title || `Whorl 辅助窗口 ${state.auxWindows.size + 1}`,
    parent: undefined,
    backgroundColor: '#0e1116',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
      additionalArguments: [`--whorl-versions=${encodeURIComponent(JSON.stringify(versions()))}`],
    },
  });
  state.auxWindows.add(win);
  win.on('closed', () => { state.auxWindows.delete(win); broadcastWindowCount(); });
  const target = opts.url || `http://${BACKEND_HOST}:${BACKEND_PORT}/`;
  win.loadURL(target).catch((e) => log(`aux window load failed: ${redact(e.message)}`));
  broadcastWindowCount();
  log(`aux window opened ${win.id} ${width}x${height} -> ${redact(target)}`);
  return { id: win.id, bounds: win.getBounds() };
}

function closeAuxWindows() {
  let n = 0;
  for (const w of [...state.auxWindows]) {
    if (w && !w.isDestroyed()) { try { w.destroy(); n += 1; } catch { /* noop */ } }
  }
  state.auxWindows.clear();
  broadcastWindowCount();
  log(`closed ${n} aux window(s)`);
  return n;
}

// -------------------------------------------------------- control panel ---
const CONTROL_INDEX = path.join(RESOURCES_DIR, 'control', 'index.html');

/**
 * 接管面板。独立 BrowserWindow（不是主窗口里的一个视图）——
 * 这样它可以和真实 chromium 窗口并排放，用户一边看网页一边截图/跑 JS。
 *
 * renderer 里的 window.whorl.env.* 走 preload（contextIsolation 保持开启），
 * 面板自身只做展示与输入；截图/导航/eval 全在主进程执行。
 */
function openControlPanel(envId) {
  if (state.controlPanel && !state.controlPanel.isDestroyed()) {
    state.controlPanelId = envId || state.controlPanelId;
    state.controlPanel.show();
    state.controlPanel.focus();
    try {
      state.controlPanel.webContents.send('whorl:control-target', { id: state.controlPanelId });
    } catch { /* renderer not ready yet */ }
    return { id: state.controlPanel.id, existing: true, envId: state.controlPanelId };
  }

  const disp = screen.getPrimaryDisplay().workAreaSize;
  const width = 720;
  const height = 620;
  const win = new BrowserWindow({
    width,
    height,
    x: Math.max(0, disp.width - width - 24),
    y: 48,
    title: envId ? `接管控制 · ${envId}` : '接管控制',
    backgroundColor: '#0e1116',
    icon: iconPath(),
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
      spellcheck: false,
      additionalArguments: [`--whorl-versions=${encodeURIComponent(JSON.stringify(versions()))}`],
    },
  });
  state.controlPanel = win;
  state.controlPanelId = envId || null;

  win.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//i.test(url)) shell.openExternal(url).catch(() => {});
    return { action: 'deny' };
  });
  win.on('closed', () => {
    state.controlPanel = null;
    state.controlPanelId = null;
    log('control panel closed');
  });

  const target = envId ? { id: envId } : {};
  if (fs.existsSync(CONTROL_INDEX)) {
    win.loadFile(CONTROL_INDEX, { query: { env: envId || '', shell: 'desktop', ...target } })
      .catch((e) => log(`control panel load failed: ${redact(e.message)}`));
  } else {
    win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(errorPageHtml({
      title: '接管面板缺失',
      detail: `找不到 <code>${CONTROL_INDEX}</code>`,
      hint: 'resources/control/ 属于桌面壳自身资源，应随安装包一起分发。',
    }))}`).catch(() => {});
  }
  win.once('ready-to-show', () => win.show());
  log(`control panel opened ${win.id} env=${envId || '(none)'}`);
  return { id: win.id, existing: false, envId: envId || null };
}

function closeControlPanel() {
  if (state.controlPanel && !state.controlPanel.isDestroyed()) {
    try { state.controlPanel.destroy(); } catch { /* noop */ }
  }
  state.controlPanel = null;
  state.controlPanelId = null;
}

/** 菜单入口：列出环境，选一个就有头打开并弹接管面板。 */
async function promptOpenEnv() {
  const base = `http://${BACKEND_HOST}:${BACKEND_PORT}`;
  let items = [];
  try {
    const list = await state.backend.getJsonSafe('/windows');
    items = (list && list.items) || [];
  } catch (e) {
    dialog.showMessageBox(state.mainWindow || undefined, {
      type: 'warning', title: '打开环境', message: '拿不到环境列表', detail: e.message, buttons: ['好'],
    }).catch(() => {});
    return;
  }
  if (!items.length) {
    dialog.showMessageBox(state.mainWindow || undefined, {
      type: 'info', title: '打开环境', message: '还没有环境',
      detail: `先用 CLI 创建：whorl create --name 测试 --os windows --count 3`,
      buttons: ['好'],
    }).catch(() => {});
    return;
  }
  const labels = items.slice(0, 40).map((w) => `${w.name || w.id}  ${w.id}  [${w.status || 'idle'}]`);
  const pick = await dialog.showMessageBox(state.mainWindow || undefined, {
    type: 'question', title: '打开环境（有头）', message: `选择要打开的环境（${base}）`,
    detail: IS_WIN
      ? '以 Windows 原生窗口启动 vendor chromium（无需 X display / Xvfb），并打开接管控制面板。'
      : '会先确保有 X display（无 DISPLAY 时自起 Xvfb），再以 headful 启动 vendor chromium 并打开接管控制面板。',
    buttons: [...labels, '取消'], cancelId: labels.length, defaultId: 0,
  }).catch(() => null);
  if (!pick || pick.response >= labels.length) return;
  const w = items[pick.response];
  try {
    const r = await state.env.open(w.id, { headful: true });
    openControlPanel(w.id);
    send('env-open', { id: r.id, pid: r.pid, port: r.port, window: r.window });
    log(`menu open env ${w.id} -> pid=${r.pid} window=${r.window ? r.window.hex : 'NONE'}`);
  } catch (e) {
    dialog.showMessageBox(state.mainWindow || undefined, {
      type: 'error', title: '打开失败', message: `环境 ${w.id} 启动失败`,
      detail: e.message, buttons: ['好'],
    }).catch(() => {});
  }
}

function promptBatchCreate() {
  if (!state.mainWindow) return;
  dialog.showMessageBox(state.mainWindow, {
    type: 'question',
    title: '批量创建窗口',
    message: '一次创建几个辅助窗口？',
    detail: '上限 8 个（本机内存约束）。每个窗口都是壳自己的 BrowserWindow，可直接参与「一键排列」。',
    buttons: ['取消', '创建'],
    defaultId: 1,
    cancelId: 0,
  }).then((r) => {
    if (r.response !== 1) return;
    const n = 4;
    for (let i = 0; i < n; i++) openAuxWindow({ title: `批量窗口 ${i + 1}` });
  }).catch(() => {});
}

// ------------------------------------------------------- import / export ---
function importConfig() {
  dialog.showOpenDialog(state.mainWindow, {
    title: '导入窗口配置',
    filters: [{ name: 'JSON', extensions: ['json'] }],
    properties: ['openFile'],
  }).then((r) => {
    if (r.canceled || !r.filePaths.length) return;
    try {
      const raw = fs.readFileSync(r.filePaths[0], 'utf8');
      const parsed = JSON.parse(raw);
      log(`import config: ${r.filePaths[0]} (${Array.isArray(parsed) ? parsed.length : 'object'} entries)`);
      send('app-message', { kind: 'import-ok', path: r.filePaths[0], count: Array.isArray(parsed) ? parsed.length : 1 });
    } catch (e) {
      log(`import failed: ${e.message}`);
      send('app-message', { kind: 'import-failed', error: e.message });
    }
  }).catch(() => {});
}

function exportConfig() {
  const target = path.join(app.getPath('userData'), 'profiles-export.json');
  const payload = {
    exportedAt: new Date().toISOString(),
    app: versions(),
    backend: state.backendStatus,
    kernel: state.kernel,
    windows: countAllWindows(),
  };
  try {
    fs.writeFileSync(target, JSON.stringify(payload, null, 2));
    log(`export config: ${target}`);
    send('app-message', { kind: 'export-ok', path: target });
    shell.showItemInFolder(target);
  } catch (e) {
    log(`export failed: ${e.message}`);
    send('app-message', { kind: 'export-failed', error: e.message });
  }
}

// --------------------------------------------------------------- arrange ---
async function runArrange(opts = {}) {
  const display = screen.getPrimaryDisplay();
  const work = opts.screenW && opts.screenH
    ? { width: opts.screenW, height: opts.screenH }
    : display.workAreaSize;
  const res = await state.arranger.arrange({
    columns: opts.columns || 3,
    gap: opts.gap == null ? 8 : opts.gap,
    screenW: work.width,
    screenH: work.height,
    source: opts.source || 'auto',
    dryRun: !!opts.dryRun,
    xdotoolPattern: opts.xdotoolPattern || null,
    win32Pattern: opts.win32Pattern || null,
  });
  state.lastArrange = res;
  log(`arrange result: ok=${res.ok} engine=${res.engine} count=${res.count} ` +
    (res.ok ? '' : `reason=${res.reason}`));
  return res;
}

// ---------------------------------------------------------------- kernel ---
function runKernelSelfCheck(showDialog = false) {
  const r = state.kernel.selfCheck();
  if (state.kernelResult) { /* keep history small */ }
  state.kernelResult = r;
  if (showDialog && state.mainWindow) {
    dialog.showMessageBox(state.mainWindow, {
      type: r.ok ? 'info' : 'warning',
      title: '内核自检',
      message: r.ok ? `内核正常：${r.info.version}` : '内核自检未通过',
      detail: r.ok
        ? `${r.info.path}\n${r.info.sizeBytes} 字节\n可执行：${r.info.executable}`
        : r.problems.join('\n'),
      buttons: ['好'],
    }).catch(() => {});
  }
  return r;
}

// -------------------------------------------------------- backend wiring ---
async function startBackendFlow() {
  log(`backend: probing http://${BACKEND_HOST}:${BACKEND_PORT}/health`);
  send('backend-starting', { url: `http://${BACKEND_HOST}:${BACKEND_PORT}` });
  const r = await state.backend.ensure();
  state.backendStatus = { ok: !!r.ok, url: `http://${BACKEND_HOST}:${BACKEND_PORT}`, version: r.version || null, how: r.how || null };
  if (r.ok) {
    log(`health ok via ${r.how} (version=${r.version || 'unknown'})`);
    send('backend-up', state.backendStatus);
  } else {
    log(`backend unavailable: ${redact(r.error || 'unknown')}`);
    send('backend-down', { ...state.backendStatus, error: r.error || 'unreachable' });
  }
  return r;
}

// ------------------------------------------------------------------- ipc ---
function registerIpc() {
  const guard = (fn) => async (evt, ...args) => {
    try {
      return { ok: true, data: await fn(...args) };
    } catch (e) {
      log(`ipc error: ${redact(e.message)}`);
      return { ok: false, error: e.message };
    }
  };

  ipcMain.handle('backend:health', guard(async () => {
    const h = await state.backend.health(3000);
    state.backendStatus = { ok: h.ok, url: h.url, version: h.version };
    return state.backendStatus;
  }));

  ipcMain.handle('backend:restart', guard(async () => {
    const r = await state.backend.restart();
    state.backendStatus = { ok: !!r.ok, url: `http://${BACKEND_HOST}:${BACKEND_PORT}`, version: r.version || null, how: r.how };
    send(r.ok ? 'backend-up' : 'backend-down', state.backendStatus);
    return state.backendStatus;
  }));

  ipcMain.handle('app:openDataDir', guard(async () => {
    const p = app.getPath('userData');
    const err = await shell.openPath(p);
    return { path: p, error: err || null };
  }));

  ipcMain.handle('app:versions', guard(async () => ({ ...versions(), kernel: state.kernel.info(), backend: state.backendStatus })));

  ipcMain.handle('window:arrange', guard(async (opts) => runArrange(opts || {})));
  ipcMain.handle('window:list', guard(async () => state.arranger.list()));
  ipcMain.handle('window:newAux', guard(async (opts) => openAuxWindow(opts || {})));
  ipcMain.handle('window:closeAux', guard(async () => ({ closed: closeAuxWindows() })));

  // 多窗口同步的运行时控制器已下沉到 whorl-server（/sync/start|stop|status）；
  // 这里只保留极薄的 HTTP 转发，不再在壳内维护第二套 CDP 同步引擎。
  const syncHttp = {
    status: () => state.backend.requestJsonSafe('GET', '/sync/status', undefined, { timeout: 5000 }),
    start: (masterId, slaveIds, opts) => state.backend.requestJsonSafe('POST', '/sync/start',
      { masterId, slaveIds: slaveIds || [], opts: opts || {} }, { timeout: 30000 }),
    stop: () => state.backend.requestJsonSafe('POST', '/sync/stop', {}, { timeout: 5000 }),
  };
  state.sync = syncHttp;

  ipcMain.handle('sync:start', guard(async ({ masterId, slaveIds, opts } = {}) => {
    const r = await syncHttp.start(masterId, slaveIds, opts || {});
    send('sync-state', r);
    return r;
  }));
  ipcMain.handle('sync:stop', guard(async () => {
    const r = await syncHttp.stop();
    send('sync-state', r);
    return r;
  }));
  ipcMain.handle('sync:status', guard(async () => syncHttp.status()));

  ipcMain.handle('kernel:info', guard(async () => state.kernel.info()));
  ipcMain.handle('kernel:selfCheck', guard(async () => runKernelSelfCheck(false)));

  // The Electron shell no longer runs a 407 bridge: credentialed proxies for
  // fingerprint profiles are handled by whorl-proxybridge inside the kernel
  // launcher. Keep both channels as empty compatible responses for stale UI.
  const EMPTY_PROXY_STATS = { challenges: 0, answered: 0, unknownHost: 0, blocked: 0, refreshes: 0 };
  ipcMain.handle('proxy:refresh', guard(async () => ({
    entries: 0,
    hosts: [],
    stats: { ...EMPTY_PROXY_STATS },
  })));
  ipcMain.handle('proxy:stats', guard(async () => ({
    stats: { ...EMPTY_PROXY_STATS },
    hosts: [],
    loadedAt: 0,
    recent: [],
  })));

  ipcMain.handle('ui:config', guard(async () => ({
    apiBase: `http://${BACKEND_HOST}:${BACKEND_PORT}`,
    cdpPort: CDP_PORT,
    shell: 'desktop',
    platform: process.platform,
    versions: versions(),
    minimizeToTray: state.minimizeToTray,
  })));

  // ------------------------------------------------------------ env ----
  //
  // 「打开环境」= 有头启动 + 窗口验证 + CDP 接管。window.whorl.env.*
  // 这一步是壳从"管理界面"变成"浏览器宿主"的地方，见 src/env-control.js 文件头。
  ipcMain.handle('env:open', guard(async ({ id, headful } = {}) => {
    if (!id) throw new Error('env:open 需要环境 id');
    // 默认跟随壳的会话档位（所有平台默认无头；显式 opt-in：
    // WHORL_WINDOWS_HEADFUL=1 或 --headful-windows），显式传 headful 时以传的为准。
    const wantHeadful = headful == null
      ? process.env.WHORL_WINDOWS_HEADFUL === '1'
      : headful !== false;
    const r = await state.env.open(id, { headful: wantHeadful });
    send('env-open', { id: r.id, pid: r.pid, port: r.port, window: r.window, warning: r.warning || null });
    return r;
  }));

  ipcMain.handle('env:close', guard(async ({ id } = {}) => {
    if (!id) throw new Error('env:close 需要环境 id');
    const r = await state.env.close(id);
    send('env-close', r);
    return r;
  }));

  ipcMain.handle('env:list', guard(async () => state.env.list()));

  ipcMain.handle('env:screenshot', guard(async ({ id, quality } = {}) => {
    if (!id) throw new Error('env:screenshot 需要环境 id');
    return state.env.screenshot(id, { quality });
  }));

  ipcMain.handle('env:navigate', guard(async ({ id, url } = {}) => {
    if (!id) throw new Error('env:navigate 需要环境 id');
    return state.env.navigate(id, url);
  }));

  ipcMain.handle('env:eval', guard(async ({ id, code } = {}) => {
    if (!id) throw new Error('env:eval 需要环境 id');
    if (!code || !String(code).trim()) throw new Error('env:eval 需要一段 JS');
    return state.env.evaluate(id, code);
  }));

  ipcMain.handle('env:verify', guard(async ({ id } = {}) => {
    if (!id) throw new Error('env:verify 需要环境 id');
    return state.env.verify(id);
  }));

  ipcMain.handle('env:display', guard(async () => ({
    display: state.env.display,
    owned: !!(state.env.displayInfo && state.env.displayInfo.owned),
    xvfbPid: state.env.xvfb ? state.env.xvfb.child.pid : null,
    info: state.env.displayInfo,
  })));

  ipcMain.handle('env:position', guard(async ({ id, rect } = {}) => {
    if (!id) throw new Error('env:position 需要环境 id');
    return state.env.position(id, rect || {});
  }));

  ipcMain.handle('env:tile', guard(async ({ ids, opts } = {}) => state.env.tile(ids || [], opts || {})));

  // 接管面板：一个独立 BrowserWindow，加载 resources/control/index.html
  ipcMain.handle('env:openPanel', guard(async ({ id } = {}) => openControlPanel(id)));
}

// ------------------------------------------------------------ lifecycle ----
function quitApp() {
  state.quitting = true;
  app.quit();
}

function killTrackedChrome() {
  for (const pid of [...state.spawnChrome]) {
    try { process.kill(pid, 'SIGKILL'); log(`killed tracked chrome pid=${pid}`); } catch { /* already gone */ }
    state.spawnChrome.delete(pid);
  }
}

async function shutdown() {
  log('shutdown: begin');
  // 环境窗口先关：X 窗口 + chromium 进程组，然后才轮到后端（关进程要用它）。
  if (state.env) {
    try {
      const r = await state.env.stopAll();
      log(`shutdown: env stopAll closed=${r.closed.length} display=${JSON.stringify(r.display)}`);
    } catch (e) { log(`shutdown: env stopAll failed ${e.message}`); }
    try { await state.env.restoreSettings(); } catch (e) { log(`shutdown: restore settings failed ${e.message}`); }
  }
  closeControlPanel();
  try { await state.sync.stop(); } catch (e) { log(`shutdown: sync stop failed ${e.message}`); }
  closeAuxWindows();
  try { await state.backend.stop(); } catch (e) { log(`shutdown: backend stop failed ${e.message}`); }
  state.backend.dispose();
  killTrackedChrome();
  try { state.tray?.destroy(); } catch { /* noop */ }
  log('shutdown: done');
  if (logStream) { try { logStream.end(); } catch { /* noop */ } logStream = null; }
}

// ------------------------------------------------------------- bootstrap ---
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  log('another instance holds the single-instance lock; exiting');
  app.quit();
} else {
  app.on('second-instance', (_e, argv) => {
    log(`second-instance argv=${redact(argv.join(' '))}`);
    if (state.mainWindow) {
      if (state.mainWindow.isMinimized()) state.mainWindow.restore();
      state.mainWindow.show();
      state.mainWindow.focus();
    }
  });

  app.whenReady().then(async () => {
    log(`app ready: ${JSON.stringify(versions())} userData=${app.getPath('userData')} migration=${JSON.stringify(USERDATA_MIGRATION)}`);
    log(`display: ${DISPLAY_BOOT.display || '(none)'} owned=${DISPLAY_BOOT.owned} xvfbPid=${DISPLAY_BOOT.pid || '-'}`);
    log(`cdp endpoint: http://127.0.0.1:${CDP_PORT}${process.env.WHORL_CDP_PORT_FALLBACK ? ` (preferred ${process.env.WHORL_CDP_PORT_FALLBACK.split('->')[0]} was busy)` : ''}`);
    fs.mkdirSync(path.join(app.getPath('userData'), 'logs'), { recursive: true });

    // Windows 桌面壳默认无头（与 Linux 一致，避免 CSS @media 泄漏真实分辨率）：
    // 只有显式 opt-in 才种下会话级 WHORL_WINDOWS_HEADFUL=1，不写持久 settings。
    // opt-in 方式：环境变量 WHORL_WINDOWS_HEADFUL=1 或启动参数 --headful-windows。
    // 显式 WHORL_WINDOWS_HEADFUL=0 保持强制无头。backend 在 startBackendFlow
    // 才 spawn，必须在它之前种下。
    if (IS_WIN) {
      const winHeadfulOptIn = process.env.WHORL_WINDOWS_HEADFUL === '1' || argvHas('--headful-windows');
      if (process.env.WHORL_WINDOWS_HEADFUL === '0') {
        // 显式无头优先：保持 WHORL_WINDOWS_HEADFUL=0，不被旧环境或参数改写。
      } else if (winHeadfulOptIn) {
        process.env.WHORL_WINDOWS_HEADFUL = '1';
      } else {
        delete process.env.WHORL_WINDOWS_HEADFUL;
      }
    }

    state.backend = new Backend({
      host: BACKEND_HOST,
      port: BACKEND_PORT,
      coreDir: CORE_DIR,
      userDataDir: app.getPath('userData'),
      log,
    });
    state.backend.on('down', (info) => {
      log(`backend down event: ${JSON.stringify(info)}`);
      state.backendStatus = { ...state.backendStatus, ok: false };
      send('backend-down', { ...state.backendStatus, ...info });
      showErrorPage(
        '后端已断开',
        `本地服务 <code>http://${BACKEND_HOST}:${BACKEND_PORT}</code> 没有响应。`,
        '壳会在 2 秒后自动重启一次；若仍失败，请查看日志目录里的 <code>backend.log</code>。',
      ).catch(() => {});
    });
    state.backend.on('up', (info) => {
      log(`backend up event: ${JSON.stringify(info)}`);
      state.backendStatus = { ok: true, url: `http://${BACKEND_HOST}:${BACKEND_PORT}`, version: info.version || null };
      send('backend-up', state.backendStatus);
      if (state.mainWindow && !state.uiLoaded) loadUi(state.mainWindow).catch((e) => log(`reload after backend up failed: ${e.message}`));
    });

    state.arranger = new WindowArranger({
      log,
      getElectronWindows: () => [...state.auxWindows],
      getCdpPort: () => CDP_PORT,
    });

    // EnvControl 需要后端已就绪才拿得到 api-key；ensureKey 在 startBackendFlow 之后补。
    state.env = new EnvControl({
      bootDisplay: DISPLAY_BOOT,
      host: BACKEND_HOST,
      port: BACKEND_PORT,
      home: state.backend.resolveHome(),
      cliBin: resolveCliBin(),
      log,
    });

    state.kernel = new KernelCheck({
      log,
      userDataDir: app.getPath('userData'),
      vendorDir: VENDOR_DIR,
      binPath: KERNEL_BIN,
      appVersion: app.getVersion(),
    });

    buildMenu();
    registerIpc();

    state.tray = new TrayController({
      log,
      resourcesDir: RESOURCES_DIR,
      onShow: () => { state.mainWindow?.show(); state.mainWindow?.focus(); },
      onOpenDataDir: () => shell.openPath(app.getPath('userData')).catch(() => {}),
      onQuit: () => quitApp(),
      onArrange: () => runArrange({ columns: 3, gap: 8 }).catch(() => {}),
      onNewWindow: () => openAuxWindow(),
    });
    state.tray.create();

    const win = createMainWindow();
    runKernelSelfCheck(false);

    // show the shell immediately with a loading page, then swap in the UI once
    // the backend is reachable - avoids a white window during `go run` builds
    const loading = errorPageHtml({
      title: 'Whorl 正在启动…',
      detail: `正在连接本地服务 <code>http://${BACKEND_HOST}:${BACKEND_PORT}</code>`,
      hint: '首次运行需要编译 Go 服务，可能要十几秒。',
    }).replace('background:#f05252', 'background:#e8b04b');
    await win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(loading)}`).catch(() => {});

    await startBackendFlow();
    // 后端就绪后把 api-key 交给 EnvControl（它要拿这个 key 调 /settings、/windows/{id}/open）。
    if (state.env) {
      const k = state.backend.apiKey || (await state.backend.ensureApiKey());
      if (k && k.ok === false) log(`env: api-key 未取到（${k.error}），env.open 会走 CLI 兜底`);
      state.env.setApiKey(state.backend.apiKey || (k && k.key) || null);

      // UI 里那个「打开环境」按钮打的是 POST /windows/{id}/open，Rust 服务端
      // 按 resolveOpenMode 读请求 display / WHORL_WINDOWS_HEADFUL / settings。
      // 所有平台默认无头（Windows 与 Linux 一致）：有头窗口的 CSS 引擎读的是
      // 真实显示几何（Windows 上是桌面分辨率，Linux X11 上是 X display 几何），
      // --ozone-override-screen-size 在两者上都不生效。需要窗口时显式 opt-in：
      // WHORL_WINDOWS_HEADFUL=1 或 --headful-windows（start.sh --headful-windows）。
      // Windows 走 Windows 原生窗口（无 Xvfb、无虚拟 display）；Linux 走 env-control
      // 的 per-window Xvfb 路径。
      //
      const wantHeadfulWindows = process.env.WHORL_WINDOWS_HEADFUL === '1';
      if (!wantHeadfulWindows) {
        if (IS_WIN) {
          log(process.env.WHORL_WINDOWS_HEADFUL === '0'
            ? 'env: Windows 显式无头（WHORL_WINDOWS_HEADFUL=0；不碰原生窗口 display）'
            : 'env: Windows 默认无头（与 Linux 一致；需要窗口时设 WHORL_WINDOWS_HEADFUL=1 或传 --headful-windows）');
        } else {
          log('env: 环境窗口默认无头（有头会漏 CSS 分辨率；需要窗口用 --headful-windows）');
        }
        // 顺手清掉历史残留：早期版本把 {headless:false, display:":107"} 持久化进
        // 加密 store，壳退出后 display 随 Xvfb 消失，之后绕开壳直连 open 就
        // Missing X server。Rust 侧会回落（fallbackReason），这里让 store 自己收敛。
        // Windows 没有 Xvfb / 残留 X display 问题，绝不把 settings heal 成无头。
        if (!IS_WIN && state.env.apiKey) {
          state.env.healStaleHeadful()
            .then((r) => { if (r.healed) log(`env: 清理残留有头设置 ${JSON.stringify(r.previous)}`); })
            .catch((e) => log(`env: heal stale headful failed: ${e.message}`));
        }
      } else if (IS_WIN && state.env.apiKey) {
        log('env: Windows 原生窗口有头已显式开启（WHORL_WINDOWS_HEADFUL=1 / --headful-windows；无 Xvfb、无虚拟 display）');
      } else if (state.env.apiKey) {
        // 有头默认档：**只走会话级环境变量**，不再 PUT /settings。
        //
        // 为什么改（FINAL-CHECK §五 A）：PUT /settings 是持久配置，壳被 kill -9
        // 或用户直接关终端时 restoreSettings() 跑不到，store 里就留着一个指向
        // 已死 Xvfb 的 display。环境变量只活在本次进程树里，Rust 的
        // resolveOpenMode 优先读它，`--headful-windows` 因此不再污染下一次启动。
        //
        // IPC 路径（env:open）仍按每个环境自己的几何走请求体 {display}，
        // 那条路本来就不碰 settings。
        const bootDisplay = process.env.WHORL_DISPLAY || process.env.DISPLAY || '';
        process.env.WHORL_WINDOWS_HEADFUL = '1';
        if (bootDisplay) process.env.WHORL_DISPLAY = bootDisplay;
        log(`env: headful 会话级档位 armed（WHORL_WINDOWS_HEADFUL=1, WHORL_DISPLAY=${bootDisplay || '（无）'}）；` +
          'HTTP 直连打开的环境共用这块 display，几何不符时 open 响应会带 cssLeak=true');
      }
    }
    await loadUi(win);
    broadcastWindowCount();

    // smoke hook: lets tools/smoke.js capture the window without guessing timing
    if (process.env.WHORL_SMOKE === '1') log('smoke mode: window ready for capture');

    // test/tooling hook: window creation for out-of-process harnesses (disabled
    // unless WHORL_CONTROL_PORT is explicitly set). See src/control.js.
    if (process.env.WHORL_CONTROL_PORT) {
      // eslint-disable-next-line global-require
      const { createControlServer } = require('./control');
      state.control = createControlServer({
        port: Number(process.env.WHORL_CONTROL_PORT),
        log,
        handlers: {
          '/aux/open': (body) => openAuxWindow(body || {}),
          '/aux/close': () => ({ closed: closeAuxWindows() }),
          '/aux/closeOne': (body) => {
            for (const w of [...state.auxWindows]) {
              if (w.id === Number(body.id)) { try { w.destroy(); } catch { /* noop */ } return { destroyed: w.id }; }
            }
            return { destroyed: null };
          },
          '/aux/list': () => [...state.auxWindows].filter((w) => w && !w.isDestroyed()).map((w) => ({ id: w.id, bounds: w.getBounds(), url: w.webContents.getURL() })),
          '/arrange': (body) => runArrange(body || {}),
          '/sync/start': (body) => state.sync.start(body.masterId, body.slaveIds, body.opts || {}),
          '/sync/stop': () => state.sync.stop(),
          '/sync/status': () => state.sync.status(),
          // env.* —— 与 UI 的 window.whorl.env.* 走同一条实现，测试不另开旁路
          '/env/open': (body) => state.env.open(body.id, { headful: body.headful === true || (body.headful == null && process.env.WHORL_WINDOWS_HEADFUL === '1') }),
          '/env/close': (body) => state.env.close(body.id),
          '/env/list': () => state.env.list(),
          '/env/screenshot': (body) => state.env.screenshot(body.id, { quality: body.quality }),
          '/env/navigate': (body) => state.env.navigate(body.id, body.url),
          '/env/eval': (body) => state.env.evaluate(body.id, body.code),
          '/env/verify': (body) => state.env.verify(body.id),
          '/env/display': () => ({
            display: state.env.display,
            owned: !!(state.env.displayInfo && state.env.displayInfo.owned),
            info: state.env.displayInfo,
          }),
          '/env/openPanel': (body) => openControlPanel(body.id),
          '/env/position': (body) => state.env.position(body.id, body.rect || {}),
          '/env/tile': (body) => state.env.tile(body.ids || [], body.opts || {}),
          '/shutdown': () => { setTimeout(() => quitApp(), 50); return { quitting: true }; },
        },
      });
    }
  }).catch((e) => {
    log(`fatal during startup: ${redact(e.stack || e.message)}`);
    dialog.showErrorBox('启动失败', String(e.stack || e.message));
    app.exit(1);
  });

  app.on('window-all-closed', () => {
    // tray keeps the app alive on Linux/Windows; mac keeps the dock
    if (process.platform !== 'darwin' && !state.tray?.tray) app.quit();
  });

  app.on('activate', () => {
    if (!state.mainWindow) { createMainWindow(); loadUi(state.mainWindow).catch(() => {}); }
    else state.mainWindow.show();
  });

  app.on('before-quit', (e) => {
    if (state.quitting && state._shutdownDone) return;
    e.preventDefault();
    state.quitting = true;
    if (state._shutdownOnce) return;
    state._shutdownOnce = true;
    shutdown().then(() => {
      state._shutdownDone = true;
      app.quit();
    }).catch(() => {
      state._shutdownDone = true;
      app.exit(0);
    });
  });

  process.on('SIGINT', () => { log('SIGINT received'); quitApp(); });
  process.on('SIGTERM', () => { log('SIGTERM received'); quitApp(); });
  process.on('uncaughtException', (e) => { log(`uncaughtException: ${redact(e.stack || e.message)}`); });
  process.on('unhandledRejection', (e) => { log(`unhandledRejection: ${redact(String(e))}`); });
}

module.exports = { versions, grid };
