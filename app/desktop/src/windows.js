'use strict';
/**
 * Window arrangement ("一键排列").
 *
 * Grid math is shared by all three engines. Order of attempts:
 *
 *   1. CDP  (primary)   Browser.getWindowForTarget -> Browser.setWindowBounds
 *                       Works for any Chromium started with --remote-debugging-port,
 *                       including the vendor fingerprint kernel.
 *   2. OS backup         win32: PowerShell + user32 P/Invoke (EnumWindows /
 *                        SetWindowPos) via ./win32-window.js.
 *                        Linux: xdotool windowmove/windowsize (X11).
 *                        Used for windows Chromium refuses to resize over CDP
 *                        (e.g. --headless has no real window), or when only an
 *                        OS windows list is available.
 *   3. electron (final) setBounds() on the shell's own auxiliary BrowserWindows.
 *                       Always available; only affects our own windows.
 */

const { execFile } = require('node:child_process');
const path = require('node:path');
const { IS_WIN } = require('./platform');
const win32 = require('./win32-window');

function exec(cmd, args, timeout = 10_000) {
  return new Promise((resolve) => {
    execFile(cmd, args, { timeout, encoding: 'utf8' }, (err, stdout, stderr) => {
      resolve({ ok: !err, stdout: stdout || '', stderr: stderr || '', error: err ? err.message : null });
    });
  });
}

/** cols x rows grid over a screenW x screenH area. */
function grid(count, { columns = 3, gap = 8, screenW = 1600, screenH = 1000 } = {}) {
  const n = Math.max(0, count | 0);
  if (n === 0) return { columns: 0, rows: 0, cells: [] };
  const cols = Math.max(1, Math.min(columns | 0 || 1, n));
  const rows = Math.ceil(n / cols);
  const cellW = Math.max(64, Math.floor((screenW - gap * (cols + 1)) / cols));
  const cellH = Math.max(64, Math.floor((screenH - gap * (rows + 1)) / rows));
  const cells = [];
  for (let i = 0; i < n; i++) {
    const r = Math.floor(i / cols);
    const c = i % cols;
    cells.push({
      index: i,
      row: r,
      col: c,
      left: gap + c * (cellW + gap),
      top: gap + r * (cellH + gap),
      width: cellW,
      height: cellH,
    });
  }
  return { columns: cols, rows, cells, cellW, cellH };
}

async function hasXdotool() {
  const r = await exec('which', ['xdotool'], 3000);
  return r.ok && r.stdout.trim().length > 0;
}

class WindowArranger {
  /**
   * @param {object} opts
   * @param {(line:string)=>void} opts.log
   * @param {() => any[]} opts.getElectronWindows  shell's own BrowserWindows
   * @param {() => string|null} opts.getCdpPort      remote debugging port of the shell
   */
  constructor(opts = {}) {
    this.log = opts.log || (() => {});
    this.getElectronWindows = opts.getElectronWindows || (() => []);
    this.getCdpPort = opts.getCdpPort || (() => null);
    this.lastResult = null;
  }

  async arrange(opts = {}) {
    const cfg = {
      columns: opts.columns || 3,
      gap: opts.gap == null ? 8 : opts.gap,
      screenW: opts.screenW || 1600,
      screenH: opts.screenH || 1000,
      source: opts.source || 'auto',      // auto | cdp | win32 | xdotool | electron
      cdpPort: opts.cdpPort || this.getCdpPort(),
      xdotoolPattern: opts.xdotoolPattern || null,
      win32Pattern: opts.win32Pattern || process.env.WHORL_WIN32_PATTERN || null,
      pid: opts.pid || null,              // win32: restrict to a process tree root
      dryRun: !!opts.dryRun,
    };
    const attempts = [];
    const backupEngine = IS_WIN ? 'win32' : 'xdotool';
    const order = cfg.source === 'auto'
      ? ['cdp', backupEngine, 'electron']
      : [cfg.source];

    for (const engine of order) {
      const r = await this._tryEngine(engine, cfg);
      attempts.push({ engine, ok: r.ok, reason: r.reason, count: r.count, detail: r.detail });
      if (r.ok && r.count > 0) {
        const out = { ...r, engine, attempts, requested: cfg };
        this.lastResult = out;
        this.log(`arrange: engine=${engine} windows=${r.count} grid=${r.columns}x${r.rows} gap=${r.gap}`);
        return out;
      }
      if (r.ok === false && r.reason) this.log(`arrange: ${engine} skipped -> ${r.reason}`);
    }

    const out = {
      ok: false,
      engine: null,
      count: 0,
      attempts,
      requested: cfg,
      reason: attempts.map((a) => `${a.engine}: ${a.reason || 'no windows'}`).join('; ') || 'no engine available',
    };
    this.lastResult = out;
    this.log(`arrange: DEGRADED - ${out.reason}`);
    return out;
  }

  async _tryEngine(engine, cfg) {
    if (engine === 'cdp') return this._viaCdp(cfg);
    if (engine === 'win32') return this._viaWin32(cfg);
    if (engine === 'xdotool') return this._viaXdotool(cfg);
    if (engine === 'electron') return this._viaElectron(cfg);
    return { ok: false, reason: `unknown engine ${engine}`, count: 0 };
  }

  /**
   * Windows 备份引擎：PowerShell 内嵌 user32 P/Invoke（EnumWindows/GetWindowRect/
   * SetWindowPos）。按 pid 或标题/进程名匹配可见顶层窗口，再按 grid 摆放。
   * 任何失败（非 Windows、PowerShell 不可用、无桌面会话、无匹配窗口）都返回
   * { ok:false, reason, count:0 }，不抛。
   */
  async _viaWin32(cfg) {
    if (!IS_WIN) return { ok: false, reason: `win32 engine is Windows-only (platform=${process.platform})`, count: 0 };
    const listed = await win32.list({ timeout: 15000 });
    if (!listed.ok) return { ok: false, reason: listed.reason, count: 0 };
    const visible = listed.windows.filter((w) => w.width >= 64 && w.height >= 64);
    let matched;
    let usedPattern = null;
    if (cfg.pid) {
      const rootPid = Number(cfg.pid);
      matched = visible.filter((w) => w.pid === rootPid);
      usedPattern = `pid:${rootPid}`;
    } else {
      const patterns = cfg.win32Pattern
        ? String(cfg.win32Pattern).split('|')
        : ['Whorl', 'chrome', 'chromium', 'electron'];
      matched = [];
      for (const pattern of patterns) {
        const needle = pattern.toLowerCase();
        const hit = visible.filter((w) => (w.title || '').toLowerCase().includes(needle)
          || (w.process || '').toLowerCase().includes(needle));
        if (hit.length) { matched = hit; usedPattern = pattern; break; }
      }
    }
    if (!matched.length) {
      return {
        ok: false,
        reason: `no visible windows matching ${usedPattern || (cfg.win32Pattern || 'Whorl / chrome / chromium / electron')}`,
        count: 0,
      };
    }
    const g = grid(matched.length, cfg);
    if (cfg.dryRun) {
      const bounds = matched.map((w, i) => ({
        windowId: w.hex, hwnd: w.hwnd, pid: w.pid, title: w.title, bounds: g.cells[i],
      }));
      return { ok: true, count: bounds.length, columns: g.columns, rows: g.rows, gap: cfg.gap, bounds, pattern: usedPattern, dryRun: true };
    }
    const moves = matched.map((w, i) => ({
      hwnd: w.hwnd,
      x: g.cells[i].left,
      y: g.cells[i].top,
      width: g.cells[i].width,
      height: g.cells[i].height,
    }));
    const r = await win32.moveMany(moves, { timeout: 20000 });
    if (!r.ok) return { ok: false, reason: r.reason, count: 0 };
    const applied = r.moves.map((m, i) => {
      const w = matched[i] || {};
      const cell = g.cells[i];
      return {
        windowId: m.hex || w.hex,
        hwnd: m.hwnd,
        pid: w.pid,
        title: w.title,
        bounds: { left: cell.left, top: cell.top, width: cell.width, height: cell.height },
        actual: { x: m.x, y: m.y, width: m.width, height: m.height },
        error: m.ok ? null : (m.reason || 'SetWindowPos failed'),
      };
    });
    const failed = applied.filter((a) => a.error);
    if (applied.length === failed.length) {
      return { ok: false, reason: `move failed (${failed[0].error})`, count: 0 };
    }
    return {
      ok: true,
      count: applied.length,
      columns: g.columns,
      rows: g.rows,
      gap: cfg.gap,
      bounds: applied,
      partialErrors: failed.length,
      pattern: usedPattern,
      screen: listed.screen,
    };
  }

  async _viaCdp(cfg) {
    const port = cfg.cdpPort;
    if (!port) return { ok: false, reason: 'no cdp port configured', count: 0 };
    let cdp;
    try {
      // lazy require: cdp.js pulls in `ws`, keep startup cheap
      cdp = require('./cdp');
    } catch (e) {
      return { ok: false, reason: `cdp module unavailable: ${e.message}`, count: 0 };
    }
    let browser;
    try {
      browser = await cdp.connectBrowser(Number(port), { log: this.log });
    } catch (e) {
      return { ok: false, reason: `cdp connect failed on :${port}: ${e.message}`, count: 0 };
    }
    try {
      const pages = await browser.pages();
      if (!pages.length) return { ok: false, reason: 'cdp: no page targets', count: 0 };
      // Electron's CDP server ships a reduced Browser domain: getWindowForTarget
      // / setWindowBounds are absent. Probe once instead of failing per target.
      let supportsWindowApi = true;
      let probeError = null;
      try {
        await browser.conn.send('Browser.getWindowForTarget', { targetId: pages[0].targetId });
      } catch (e) {
        if (/-32601|wasn't found|not found|not implemented/i.test(e.message)) {
          supportsWindowApi = false;
          probeError = e.message;
        }
      }
      if (!supportsWindowApi) {
        return {
          ok: false,
          reason: `cdp: Browser.getWindowForTarget absent on this endpoint (${browser.version}: ${probeError}) - Electron ships a reduced Browser domain; falling back to OS window engine`,
          count: 0,
          capability: 'browser-window-api-missing',
        };
      }
      if (!pages.length) return { ok: false, reason: 'cdp: no page targets', count: 0 };
      // one cell per OS window, not per tab
      const seen = new Set();
      const windows = [];
      for (const p of pages) {
        try {
          const { windowId, bounds } = await browser.getWindowForTarget(p.targetId);
          if (seen.has(windowId)) continue;
          seen.add(windowId);
          windows.push({ windowId, targetId: p.targetId, bounds, title: p.title });
        } catch (e) {
          this.log(`arrange: getWindowForTarget(${p.targetId}) failed: ${e.message}`);
        }
      }
      if (!windows.length) return { ok: false, reason: 'cdp: Browser.getWindowForTarget returned nothing (headless window?)', count: 0 };
      const g = grid(windows.length, cfg);
      const applied = [];
      for (let i = 0; i < windows.length; i++) {
        const w = windows[i];
        const cell = g.cells[i];
        const bounds = { left: cell.left, top: cell.top, width: cell.width, height: cell.height };
        // state must be 'normal' before resizing, otherwise bounds are ignored
        try {
          if (w.bounds && (w.bounds.windowState === 'minimized' || w.bounds.windowState === 'maximized')) {
            await browser.setWindowBounds(w.windowId, { windowState: 'normal' });
          }
        } catch { /* older builds */ }
        if (!cfg.dryRun) {
          try {
            await browser.setWindowBounds(w.windowId, bounds);
          } catch (e) {
            applied.push({ ...w, bounds, error: e.message });
            continue;
          }
        }
        applied.push({ windowId: w.windowId, targetId: w.targetId, title: w.title, bounds });
      }
      const failed = applied.filter((a) => a.error);
      if (applied.length === failed.length) {
        return { ok: false, reason: `cdp: all setWindowBounds failed (${failed[0].error})`, count: 0 };
      }
      return { ok: true, count: applied.length, columns: g.columns, rows: g.rows, gap: cfg.gap, bounds: applied, partialErrors: failed.length };
    } finally {
      browser.close();
    }
  }

  async _viaXdotool(cfg) {
    if (!process.env.DISPLAY) return { ok: false, reason: 'no DISPLAY (xdotool needs X11)', count: 0 };
    if (!(await hasXdotool())) return { ok: false, reason: 'xdotool not installed', count: 0 };
    // Electron sets WM_CLASS from the app name; the vendor kernel uses
    // chrome/chromium. Try the configured pattern, then the Electron class, so
    // the shell's own windows are reachable without configuration.
    const patterns = cfg.xdotoolPattern
      ? [cfg.xdotoolPattern]
      : [process.env.WHORL_WM_CLASS || 'whorl-desktop', 'chrome|chromium'];
    let ids = [];
    let usedPattern = null;
    for (const pattern of patterns) {
      const search = await exec('xdotool', ['search', '--onlyvisible', '--class', pattern], 5000);
      ids = search.stdout.split('\n').map((s) => s.trim()).filter(Boolean);
      if (!ids.length) {
        const byName = await exec('xdotool', ['search', '--onlyvisible', '--name', pattern], 5000);
        ids = byName.stdout.split('\n').map((s) => s.trim()).filter(Boolean);
      }
      if (ids.length) { usedPattern = pattern; break; }
    }
    if (!ids.length) return { ok: false, reason: `xdotool: no windows matching ${patterns.join(' / ')}`, count: 0 };

    const g = grid(ids.length, cfg);
    const applied = [];
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i];
      const c = g.cells[i];
      if (cfg.dryRun) { applied.push({ windowId: id, bounds: c }); continue; }
      const mv = await exec('xdotool', ['windowmove', id, String(c.left), String(c.top)], 5000);
      const sz = await exec('xdotool', ['windowsize', id, String(c.width), String(c.height)], 5000);
      // some WMs need re-apply after the resize to land the position
      await exec('xdotool', ['windowmove', id, String(c.left), String(c.top)], 5000);
      applied.push({ windowId: id, bounds: c, error: mv.ok && sz.ok ? null : `${mv.error || ''} ${sz.error || ''}`.trim() });
    }
    const failed = applied.filter((a) => a.error);
    if (applied.length === failed.length) return { ok: false, reason: `xdotool: move/size failed (${failed[0].error})`, count: 0 };
    return { ok: true, count: applied.length, columns: g.columns, rows: g.rows, gap: cfg.gap, bounds: applied, partialErrors: failed.length, pattern: usedPattern };
  }

  _viaElectron(cfg) {
    const wins = (this.getElectronWindows() || []).filter((w) => w && !w.isDestroyed());
    if (!wins.length) return { ok: false, reason: 'electron: no auxiliary windows open', count: 0 };
    const g = grid(wins.length, cfg);
    const applied = [];
    for (let i = 0; i < wins.length; i++) {
      const w = wins[i];
      const c = g.cells[i];
      if (!cfg.dryRun) {
        try {
          w.setBounds({ x: c.left, y: c.top, width: c.width, height: c.height });
        } catch (e) {
          applied.push({ windowId: w.id, bounds: c, error: e.message });
          continue;
        }
      }
      applied.push({ windowId: w.id, bounds: c, title: w.getTitle ? w.getTitle() : '' });
    }
    return { ok: applied.length > 0, count: applied.length, columns: g.columns, rows: g.rows, gap: cfg.gap, bounds: applied };
  }

  /** Enumerate windows visible through the best available engine (for previews). */
  async list() {
    const out = { cdp: [], win32: [], win32Error: null, xdotool: [], electron: [] };
    out.electron = (this.getElectronWindows() || []).filter((w) => w && !w.isDestroyed()).map((w) => ({ id: w.id, title: w.getTitle ? w.getTitle() : '' }));
    const port = this.getCdpPort();
    if (port) {
      try {
        const cdp = require('./cdp');
        const b = await cdp.connectBrowser(Number(port), { log: this.log });
        try {
          const seen = new Set();
          for (const p of await b.pages()) {
            try {
              const { windowId, bounds } = await b.getWindowForTarget(p.targetId);
              if (seen.has(windowId)) continue;
              seen.add(windowId);
              out.cdp.push({ windowId, targetId: p.targetId, title: p.title, url: p.url, bounds });
            } catch { /* skip */ }
          }
        } finally { b.close(); }
      } catch (e) {
        out.cdpError = e.message;
      }
    } else out.cdpError = 'no cdp port';
    if (IS_WIN) {
      const r = await win32.list({ timeout: 15000 });
      if (r.ok) {
        out.win32 = r.windows.map((w) => ({
          windowId: w.hex, hwnd: w.hwnd, pid: w.pid, process: w.process, title: w.title,
          bounds: { left: w.x, top: w.y, width: w.width, height: w.height }, minimized: w.minimized,
        }));
        out.screen = r.screen;
      } else out.win32Error = r.reason;
    } else if (process.env.DISPLAY && (await hasXdotool())) {
      const r = await exec('xdotool', ['search', '--onlyvisible', '--class', 'chrome|chromium'], 5000);
      out.xdotool = r.stdout.split('\n').map((s) => s.trim()).filter(Boolean);
      out.xdotool = await Promise.all(out.xdotool.map(async (id) => {
        const geo = await exec('xdotool', ['getwindowgeometry', '--shell', id], 3000);
        return { id, geometry: geo.stdout.trim().replace(/\n/g, ' ') };
      }));
    } else out.xdotoolError = process.env.DISPLAY ? 'xdotool missing' : 'no DISPLAY';
    return out;
  }
}

module.exports = { WindowArranger, grid, hasXdotool, exec };
