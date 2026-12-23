'use strict';
/**
 * Minimal CDP client over a raw WebSocket (Node >= 22 has a global WebSocket,
 * but `ws` is more predictable when the target is a Chromium build with a
 * non-standard handshake, so we prefer `ws` and fall back to the global).
 *
 * Responsibilities:
 *   - resolve the browser-level ws endpoint from http://127.0.0.1:<port>/json/version
 *   - open a session to a page target (Target.attachToTarget, flat mode)
 *   - request/response correlation with 15s timeout and <=3 retries
 *   - event subscription
 */

const http = require('node:http');
const crypto = require('node:crypto');

const REQUEST_TIMEOUT = 15_000;
const MAX_RETRIES = 3;
const RETRY_BASE = 500;

function httpJson(url, timeout = REQUEST_TIMEOUT) {
  return new Promise((resolve, reject) => {
    let done = false;
    const req = http.get(url, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        if (done) return;
        done = true;
        const body = Buffer.concat(chunks).toString('utf8');
        if (res.statusCode !== 200) {
          reject(new Error(`HTTP ${res.statusCode} from ${url}`));
          return;
        }
        try {
          resolve(JSON.parse(body));
        } catch (e) {
          reject(new Error(`bad JSON from ${url}: ${e.message}`));
        }
      });
    });
    req.setTimeout(timeout, () => {
      if (done) return;
      done = true;
      req.destroy(new Error(`timeout ${timeout}ms ${url}`));
    });
    req.on('error', (e) => {
      if (done) return;
      done = true;
      reject(e);
    });
  });
}

async function withRetry(fn, label) {
  let lastErr;
  for (let attempt = 1; attempt <= MAX_RETRIES; attempt++) {
    try {
      return await fn(attempt);
    } catch (err) {
      lastErr = err;
      if (attempt < MAX_RETRIES) {
        await new Promise((r) => setTimeout(r, RETRY_BASE * 2 ** (attempt - 1)));
      } else {
        err.message = `${label} failed after ${MAX_RETRIES} attempts: ${err.message}`;
      }
    }
  }
  throw lastErr;
}

function pickWebSocket() {
  try {
    // eslint-disable-next-line global-require
    return require('ws');
  } catch {
    if (typeof WebSocket === 'function') return WebSocket;
    throw new Error('no WebSocket implementation available (install `ws`)');
  }
}

class CDPConnection {
  constructor(ws, opts = {}) {
    this.ws = ws;
    this.log = opts.log || (() => {});
    this._id = 0;
    this._pending = new Map();
    this._listeners = new Map();
    this.closed = false;
    this.sessionId = null;

    ws.addEventListener('message', (ev) => {
      const raw = typeof ev.data === 'string' ? ev.data : Buffer.from(ev.data).toString('utf8');
      let msg;
      try {
        msg = JSON.parse(raw);
      } catch {
        return;
      }
      if (msg.id != null && this._pending.has(msg.id)) {
        const { resolve, reject, timer } = this._pending.get(msg.id);
        clearTimeout(timer);
        this._pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.message} (${msg.error.code})`));
        else resolve(msg.result);
        return;
      }
      if (msg.method) {
        const key = msg.method;
        const set = this._listeners.get(key);
        if (set) for (const cb of set) { try { cb(msg.params, msg.sessionId); } catch { /* noop */ } }
        const any = this._listeners.get('*');
        if (any) for (const cb of any) { try { cb(msg); } catch { /* noop */ } }
      }
    });

    ws.addEventListener('close', () => {
      this.closed = true;
      for (const [, { reject, timer }] of this._pending) {
        clearTimeout(timer);
        reject(new Error('CDP socket closed'));
      }
      this._pending.clear();
    });

    ws.addEventListener('error', (e) => {
      this.log(`cdp socket error: ${e && e.message ? e.message : e}`);
    });
  }

  static async connect(wsUrl, opts) {
    const WS = pickWebSocket();
    const ws = new WS(wsUrl, { perMessageDeflate: false, maxPayload: 64 * 1024 * 1024 });
    await new Promise((resolve, reject) => {
      const onOpen = () => { cleanup(); resolve(); };
      const onErr = (e) => { cleanup(); reject(new Error(`ws connect failed: ${e.message || e}`)); };
      const cleanup = () => {
        ws.removeEventListener?.('open', onOpen);
        ws.removeEventListener?.('error', onErr);
        if (ws.off) { ws.off('open', onOpen); ws.off('error', onErr); }
      };
      if (ws.on) { ws.on('open', onOpen); ws.on('error', onErr); } else {
        ws.addEventListener('open', onOpen);
        ws.addEventListener('error', onErr);
      }
      setTimeout(() => onErr(new Error('ws connect timeout')), REQUEST_TIMEOUT);
    }).catch((e) => { try { ws.close(); } catch { /* noop */ } throw e; });
    return new CDPConnection(ws, opts);
  }

  send(method, params = {}, opts = {}) {
    const sessionId = opts.sessionId !== undefined ? opts.sessionId : this.sessionId;
    return new Promise((resolve, reject) => {
      if (this.closed) { reject(new Error('CDP socket closed')); return; }
      const id = ++this._id;
      const payload = { id, method, params };
      if (sessionId) payload.sessionId = sessionId;
      const timer = setTimeout(() => {
        this._pending.delete(id);
        reject(new Error(`CDP timeout ${method} after ${REQUEST_TIMEOUT}ms`));
      }, opts.timeout || REQUEST_TIMEOUT);
      this._pending.set(id, { resolve, reject, timer });
      try {
        this.ws.send(JSON.stringify(payload));
      } catch (e) {
        clearTimeout(timer);
        this._pending.delete(id);
        reject(e);
      }
    });
  }

  on(method, cb) {
    if (!this._listeners.has(method)) this._listeners.set(method, new Set());
    this._listeners.get(method).add(cb);
    return () => this.off(method, cb);
  }

  off(method, cb) {
    const set = this._listeners.get(method);
    if (set) set.delete(cb);
  }

  close() {
    this.closed = true;
    try { this.ws.close(); } catch { /* noop */ }
  }
}

/** Resolve the browser websocket endpoint for a remote-debugging-port. */
async function browserWsUrl(port, host = '127.0.0.1') {
  const info = await withRetry(
    () => httpJson(`http://${host}:${port}/json/version`),
    `GET /json/version :${port}`,
  );
  const url = info.webSocketDebuggerUrl;
  if (!url) throw new Error('/json/version has no webSocketDebuggerUrl');
  return { url, info };
}

/**
 * Connect to the browser endpoint and return a small facade with helpers used by
 * windows.js / sync.js.
 */
async function connectBrowser(port, opts = {}) {
  const { url, info } = await browserWsUrl(port, opts.host);
  const conn = await CDPConnection.connect(url, { log: opts.log });
  const manager = new BrowserFacade(conn, info, opts);
  await manager.init();
  return manager;
}

class BrowserFacade {
  constructor(conn, info, opts) {
    this.conn = conn;
    this.info = info;             // { Browser, webSocketDebuggerUrl, ... }
    this.log = opts.log || (() => {});
    this.version = info.Browser || 'unknown';
    this._closers = [];
  }

  async init() {
    // flat session mode: every command can carry its own sessionId
    try {
      await this.conn.send('Target.setDiscoverTargets', { discover: true });
    } catch (e) {
      this.log(`Target.setDiscoverTargets failed: ${e.message}`);
    }
  }

  close() {
    for (const c of this._closers) { try { c(); } catch { /* noop */ } }
    this._closers = [];
    this.conn.close();
  }

  /** Attach to a target, return {sessionId}. */
  async attach(targetId) {
    const r = await this.conn.send('Target.attachToTarget', { targetId, flatten: true });
    return r.sessionId;
  }

  async detach(sessionId) {
    try { await this.conn.send('Target.detachFromTarget', { sessionId }); } catch { /* noop */ }
  }

  /** All page targets currently known to the browser. */
  async pages() {
    const { targetInfos } = await this.conn.send('Target.getTargets');
    return targetInfos.filter((t) => t.type === 'page');
  }

  /** Create a new page target (tab), returns {targetId}. */
  async newPage(url = 'about:blank') {
    const r = await this.conn.send('Target.createTarget', { url });
    return r.targetId;
  }

  /**
   * Window bounds. windowId is the CDP "window" (not the OS window handle).
   * browserWindowId only exists for tabbed/headless targets; for headful
   * Chromium each top-level window has its own browser window id.
   */
  async getWindowForTarget(targetId) {
    const { windowId, bounds } = await this.conn.send('Browser.getWindowForTarget', { targetId });
    return { windowId, bounds };
  }

  async setWindowBounds(windowId, bounds) {
    await this.conn.send('Browser.setWindowBounds', { windowId, bounds });
  }
}

function randomId() {
  return crypto.randomBytes(8).toString('hex');
}

module.exports = {
  CDPConnection,
  connectBrowser,
  browserWsUrl,
  httpJson,
  withRetry,
  REQUEST_TIMEOUT,
  MAX_RETRIES,
  randomId,
};
