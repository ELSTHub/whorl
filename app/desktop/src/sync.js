'use strict';
/**
 * Multi-window sync ("1 主 N 从", REPORT §7 #13).
 *
 * Mechanism: CDP event mirroring.
 *   - attach to the master page target (flat session)
 *   - record Input.dispatchMouseEvent / dispatchKeyEvent / mouseWheel by
 *     injecting a tiny recorder via Runtime.evaluate that listens on the page and
 *     reports through Runtime.addBinding -> we forward to the slave targets
 *   - coordinates are scaled per-window: (x / masterW * slaveW)
 *
 * Limitations (documented in README):
 *   - this is an approximation. Any DOM difference (element order, scroll
 *     container, CSS transforms, iframes) shifts hit targets. It mirrors
 *     pointers, not intentions.
 *   - cross-origin iframes inside the page cannot be recorded.
 *   - only click / wheel / key are forwarded, by design.
 *   - Chrome's `Input.dispatchMouseEvent` needs the target to be focused for
 *     keyboard events; we call Page.bringToFront? No - that would steal focus, so
 *     keys go to the slave's main frame regardless of OS focus.
 */

const { CDPConnection, connectBrowser } = require('./cdp');

const RECORDER_SOURCE = `(() => {
  if (window.__whorlSyncInstalled) { return 'already'; }
  window.__whorlSyncInstalled = true;
  const send = (payload) => {
    if (typeof window.__whorlSyncEmit === 'function') {
      try { window.__whorlSyncEmit(JSON.stringify(payload)); } catch (e) {}
    }
  };
  const xy = (e) => ({
    x: e.clientX,
    y: e.clientY,
    w: document.documentElement.clientWidth || window.innerWidth,
    h: document.documentElement.clientHeight || window.innerHeight,
  });
  window.addEventListener('mouseup', (e) => {
    if (e.button !== 0 && e.button !== 2) return;
    send({ type: 'click', ...xy(e), button: e.button, detail: e.detail });
  }, true);
  window.addEventListener('wheel', (e) => {
    send({ type: 'wheel', ...xy(e), dx: e.deltaX, dy: e.deltaY, mode: e.deltaMode });
  }, { capture: true, passive: true });
  window.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    send({ type: 'key', key: e.key, code: e.code, keyCode: e.keyCode, which: e.which,
           ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, meta: e.metaKey, repeat: e.repeat });
  }, true);
  return 'installed';
})()`;

const DEFAULTS = { scale: true, forwardClick: true, forwardWheel: true, forwardKey: true, clickHold: 80 };

class SyncManager {
  constructor(opts = {}) {
    this.log = opts.log || (() => {});
    this.port = opts.port || null;
    this.state = {
      running: false,
      masterId: null,
      slaveIds: [],
      startedAt: null,
      forwarded: { click: 0, wheel: 0, key: 0 },
      errors: [],
    };
    this._browser = null;
    this._masterSession = null;
    this._slaveSessions = new Map();  // targetId -> sessionId
    this._masterTarget = null;
    this._bindingName = '__whorlSyncEmit'; // must match the global the recorder calls
    this._unbindRuntime = null;
  }

  _err(msg) {
    const s = String(msg);
    this.state.errors.push(s);
    if (this.state.errors.length > 50) this.state.errors.shift();
    this.log(`sync: ${s}`);
  }

  async start(masterId, slaveIds, opts = {}) {
    if (this.state.running) await this.stop();
    const cfg = { ...DEFAULTS, ...opts };
    const port = cfg.port || this.port;
    if (!port) throw new Error('sync needs a CDP port');
    this.port = Number(port);

    const browser = await connectBrowser(this.port, { log: this.log });
    this._browser = browser;

    const targetIdFrom = (id) =>
      typeof id === 'string' && !/^\d+$/.test(id) ? id : null;

    // Resolve master. Accepts a targetId or an index into the page list.
    const pages = await browser.pages();
    if (!pages.length) throw new Error('sync: no page targets on the CDP endpoint');
    const masterTarget = this._resolve(pages, masterId) || pages[0];
    this._masterTarget = masterTarget;

    this._masterSession = await browser.attach(masterTarget.targetId);
    const slaves = (slaveIds || []).map((id) => this._resolve(pages, id)).filter(Boolean);
    const effectiveSlaves = slaves.length
      ? slaves
      : pages.filter((p) => p.targetId !== masterTarget.targetId && !(slaveIds || []).includes(p.targetId));

    for (const s of effectiveSlaves) {
      if (s.targetId === masterTarget.targetId) continue;
      try {
        const sid = await browser.attach(s.targetId);
        this._slaveSessions.set(s.targetId, sid);
      } catch (e) {
        this._err(`attach slave ${s.targetId} failed: ${e.message}`);
      }
    }
    if (!this._slaveSessions.size) {
      await this._cleanup();
      throw new Error('sync: no slave targets could be attached');
    }

    // master geometry for scaling
    const masterGeom = await this._geometry(this._masterSession);

    // Install the recorder: addBinding first, then the listener that calls it.
    await browser.conn.send('Runtime.enable', {}, { sessionId: this._masterSession });
    try {
      await browser.conn.send('Runtime.addBinding', { name: this._bindingName }, { sessionId: this._masterSession });
    } catch (e) {
      this._err(`Runtime.addBinding failed: ${e.message} (is this an Electron/Chromium >= 90 build?)`);
    }
    const bindingEvent = `Runtime.bindingCalled`;
    const unsub = browser.conn.on(bindingEvent, (params, sessionId) => {
      if (cfg.verbose) this.log(`sync: bindingCalled name=${params && params.name} session=${String(sessionId).slice(0, 8)} (master=${String(this._masterSession).slice(0, 8)})`);
      if (sessionId !== this._masterSession) return;
      if (!params || params.name !== this._bindingName) return;
      let evt;
      try { evt = JSON.parse(params.payload); } catch { return; }
      if (cfg.verbose) this.log(`sync: event ${evt.type} @${evt.x},${evt.y}`);
      this._forward(evt, cfg, masterGeom).catch((e) => this._err(`forward error: ${e.message}`));
    });
    this._unbindRuntime = unsub;

    const evalRes = await browser.conn.send('Runtime.evaluate', {
      expression: RECORDER_SOURCE,
      returnByValue: true,
      awaitPromise: false,
    }, { sessionId: this._masterSession });
    if (evalRes.exceptionDetails) {
      this._err(`recorder injection failed: ${evalRes.exceptionDetails.text || 'exception'}`);
    }

    // slave geometry for scaling
    this._slaveGeom = new Map();
    for (const [tid, sid] of this._slaveSessions) {
      try { this._slaveGeom.set(tid, await this._geometry(sid)); } catch { this._slaveGeom.set(tid, masterGeom); }
    }

    this.state.running = true;
    this.state.masterId = masterTarget.targetId;
    this.state.slaveIds = [...this._slaveSessions.keys()];
    this.state.startedAt = Date.now();
    this.state.forwarded = { click: 0, wheel: 0, key: 0 };
    this.log(`sync: started master=${masterTarget.targetId} slaves=${this.state.slaveIds.length} ` +
      `(${this.state.slaveIds.join(',')}) geom=${masterGeom.w}x${masterGeom.h}`);
    return this.status();
  }

  _resolve(pages, id) {
    if (id === null || id === undefined) return null;
    const s = String(id);
    if (/^\d+$/.test(s)) return pages[Number(s)] || null;      // index
    return pages.find((p) => p.targetId === s) || null;
  }

  async _geometry(sessionId) {
    const r = await this._browser.conn.send('Runtime.evaluate', {
      expression: `({w: document.documentElement.clientWidth || window.innerWidth, h: document.documentElement.clientHeight || window.innerHeight})`,
      returnByValue: true,
    }, { sessionId });
    const v = r.result && r.result.value;
    return { w: (v && v.w) || 1280, h: (v && v.h) || 800 };
  }

  _scale(evt, masterGeom, slaveGeom, cfg) {
    if (!cfg.scale) return { x: evt.x, y: evt.y };
    const sx = slaveGeom.w / (masterGeom.w || 1);
    const sy = slaveGeom.h / (masterGeom.h || 1);
    return { x: Math.round(evt.x * sx), y: Math.round(evt.y * sy) };
  }

  async _forward(evt, cfg, masterGeom) {
    if (!this._browser || !this.state.running) return;
    const sleeps = [];
    for (const [tid, sid] of this._slaveSessions) {
      const geom = this._slaveGeom.get(tid) || masterGeom;
      const { x, y } = this._scale(evt, masterGeom, geom, cfg);
      try {
        if (evt.type === 'click' && cfg.forwardClick) {
          const btn = evt.button === 2 ? 'right' : 'left';
          const base = { x, y, button: btn, clickCount: evt.detail || 1, buttons: evt.button === 2 ? 2 : 1 };
          await this._browser.conn.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, buttons: 0 }, { sessionId: sid });
          await this._browser.conn.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...base }, { sessionId: sid });
          await this._browser.conn.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...base }, { sessionId: sid });
          this.state.forwarded.click += 1;
        } else if (evt.type === 'wheel' && cfg.forwardWheel) {
          await this._browser.conn.send('Input.dispatchMouseEvent', {
            type: 'mouseWheel', x, y, deltaX: evt.dx || 0, deltaY: evt.dy || 0,
          }, { sessionId: sid });
          this.state.forwarded.wheel += 1;
        } else if (evt.type === 'key' && cfg.forwardKey) {
          if (evt.repeat) continue;
          const modifiers = (evt.alt ? 1 : 0) | (evt.ctrl ? 2 : 0) | (evt.meta ? 4 : 0) | (evt.shift ? 8 : 0);
          const base = {
            key: evt.key, code: evt.code, windowsVirtualKeyCode: evt.keyCode || 0,
            nativeVirtualKeyCode: evt.keyCode || 0, modifiers,
            text: (evt.key && evt.key.length === 1 && !evt.ctrl && !evt.meta && !evt.alt) ? evt.key : undefined,
          };
          await this._browser.conn.send('Input.dispatchKeyEvent', { type: 'keyDown', ...base }, { sessionId: sid });
          await this._browser.conn.send('Input.dispatchKeyEvent', { type: 'keyUp', ...base }, { sessionId: sid });
          this.state.forwarded.key += 1;
        }
      } catch (e) {
        this._err(`forward to ${tid.slice(0, 8)} failed: ${e.message}`);
      }
    }
    if (sleeps.length) await Promise.all(sleeps);
  }

  async stop() {
    if (!this.state.running) return { running: false };
    this.state.running = false;
    // remove the page-side recorder so no listeners stay bound
    try {
      if (this._browser && this._masterSession) {
        await this._browser.conn.send('Runtime.evaluate', {
          expression: `(() => { window.__whorlSyncInstalled = false; return true; })()`,
        }, { sessionId: this._masterSession });
        await this._browser.conn.send('Runtime.evaluate', {
          // listeners are capture-phase anonymous; reloading the page is the only
          // full unbind, so we mark the flag and let the page-level guard drop events
          expression: `(() => { window.__whorlSyncEmit = null; return true; })()`,
        }, { sessionId: this._masterSession });
      }
    } catch (e) {
      this._err(`master cleanup: ${e.message}`);
    }
    await this._cleanup();
    this.log(`sync: stopped (click=${this.state.forwarded.click} wheel=${this.state.forwarded.wheel} key=${this.state.forwarded.key})`);
    return this.status();
  }

  async _cleanup() {
    if (this._unbindRuntime) { try { this._unbindRuntime(); } catch { /* noop */ } this._unbindRuntime = null; }
    if (this._browser) {
      for (const [, sid] of this._slaveSessions) { await this._browser.detach(sid); }
      if (this._masterSession) await this._browser.detach(this._masterSession);
      try { this._browser.close(); } catch { /* noop */ }
    }
    this._browser = null;
    this._masterSession = null;
    this._slaveSessions.clear();
    this._slaveGeom = new Map();
    this.state.running = false;
    this.state.masterId = null;
    this.state.slaveIds = [];
  }

  status() {
    return {
      running: this.state.running,
      masterId: this.state.masterId,
      slaveIds: [...this.state.slaveIds],
      slaveCount: this.state.slaveIds.length,
      startedAt: this.state.startedAt,
      forwarded: { ...this.state.forwarded },
      errors: this.state.errors.slice(-5),
    };
  }
}

module.exports = { SyncManager, RECORDER_SOURCE };
