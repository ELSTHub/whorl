'use strict';
/**
 * Rust service supervisor.
 *
 *  - probes GET /health on http://127.0.0.1:<port>
 *  - if down, spawns `whorl serve --port <port> --home <dir>`
 *      生产默认零 CDP：所有平台都不追加 `--debug-cdp`；
 *      `WHORL_DESKTOP_DEBUG_CDP=1` 显式开启 `--debug-cdp`（供接管控制面板走 CDP）；
 *      `WHORL_DESKTOP_ZERO_CDP=1` 强制关闭该标志（优先于 DEBUG_CDP）。
 *      resolve order: WHORL_BACKEND_BIN -> ../core/bin/whorl -> ../core/whorl
 *                     -> ../core-rs/target/release/whorl -> ../core-rs/target/debug/whorl
 *                     -> stub/bin/whorl (boot-test stand-in)
 *      (win32: every `whorl` above is `whorl.exe`; see ./platform.js)
 *  - reads the api-key with `whorl apikey --home <dir>` so the renderer can
 *    authenticate (the /apiKey endpoint itself needs the key; the CLI does not)
 *  - forwards child stdout/stderr into <userData>/logs/backend.log (secrets masked)
 *  - on unexpected child exit: emits 'down', waits 2s, restarts exactly once
 */

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn } = require('node:child_process');
const { EventEmitter } = require('node:events');
const { redact } = require('./log-util');
const {
  IS_WIN, binName, isExecutableFile, killProcessTree, killChildHard,
} = require('./platform');

/** Real CLI/service executable name for this platform: `whorl` / `whorl.exe`. */
const WHORL_BIN = binName('whorl');

const DEFAULT_HOST = '127.0.0.1';
const DEFAULT_PORT = 52800;
const HEALTH_TIMEOUT = 15_000;
const HEALTH_POLL_MS = 250;
const MAX_RETRIES = 3;
const RESTART_BACKOFF_MS = 2_000;

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function httpRequest({ host, port, method = 'GET', path: p = '/', headers = {}, body, timeout = HEALTH_TIMEOUT }) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const req = http.request({ host, port, method, path: p, headers }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        if (settled) return;
        settled = true;
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* not json */ }
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.setTimeout(timeout, () => {
      if (settled) return;
      settled = true;
      req.destroy(new Error(`timeout ${timeout}ms ${method} ${p}`));
    });
    req.on('error', (e) => {
      if (settled) return;
      settled = true;
      reject(e);
    });
    if (body) req.write(body);
    req.end();
  });
}

/** GET a JSON endpoint with 15s timeout / 3 attempts (4xx is not retried). */
async function getJson(host, port, p, { headers = {}, timeout = HEALTH_TIMEOUT } = {}) {
  let lastErr;
  for (let attempt = 1; attempt <= MAX_RETRIES; attempt++) {
    try {
      const r = await httpRequest({ host, port, method: 'GET', path: p, headers, timeout });
      if (r.status >= 400 && r.status < 500) {
        const e = new Error(`HTTP ${r.status} ${p}`);
        e.status = r.status;
        throw e;
      }
      if (r.status >= 500) throw new Error(`HTTP ${r.status} ${p}`);
      return r.json !== null ? r.json : r.text;
    } catch (e) {
      lastErr = e;
      if (e.status && e.status >= 400 && e.status < 500) throw e;
      if (attempt < MAX_RETRIES) await sleep(400 * 2 ** (attempt - 1));
    }
  }
  throw lastErr;
}

class Backend extends EventEmitter {
  constructor(opts) {
    super();
    this.host = opts.host || DEFAULT_HOST;
    this.port = Number(opts.port || DEFAULT_PORT);
    this.coreDir = opts.coreDir;
    this.home = opts.home || null;             // resolved lazily in resolveHome()
    this.userDataDir = opts.userDataDir;
    this.log = opts.log || (() => {});
    this.child = null;
    this.state = 'init';          // init | up | down | starting
    this.restarted = false;       // only one automatic restart
    this.stopping = false;
    this.version = null;
    this.apiKey = null;           // filled by ensureApiKey() after the service is up
    this._logStream = null;
    this._logPath = null;
    this._healthTimer = null;
  }

  get baseUrl() {
    return `http://${this.host}:${this.port}`;
  }

  logPath() {
    if (this._logPath) return this._logPath;
    const dir = path.join(this.userDataDir, 'logs');
    fs.mkdirSync(dir, { recursive: true });
    this._logPath = path.join(dir, 'backend.log');
    return this._logPath;
  }

  _logStreamOpen() {
    if (this._logStream) return this._logStream;
    this._logStream = fs.createWriteStream(this.logPath(), { flags: 'a' });
    return this._logStream;
  }

  _emitLog(line) {
    this.log(`[backend] ${redact(line)}`);
    try {
      this._logStreamOpen().write(`${new Date().toISOString()} ${redact(line)}\n`);
    } catch { /* disk full etc. */ }
  }

  async health(timeout = 2000) {
    try {
      const json = await httpRequest({ host: this.host, port: this.port, path: '/health', timeout });
      const ok = json.status === 200;
      if (ok && json.json && json.json.version) this.version = json.json.version;
      return { ok, url: this.baseUrl, version: this.version, status: json.status, body: json.json || json.text };
    } catch (e) {
      return { ok: false, url: this.baseUrl, version: this.version, error: e.message };
    }
  }

  /**
   * Data directory handed to `whorl serve --home`. Kept out of the Electron
   * userData dir on purpose: the CLI (list/create/verify/apikey) must see the
   * same store the UI talks to, and operators run those commands from a shell.
   */
  resolveHome() {
    if (this.home) return this.home;
    const env = process.env.WHORL_HOME || process.env.WHORL_CORE_HOME;
    if (env) { this.home = env; return this.home; }
    // app/<backend dir> -> app -> repo root -> data/
    const guess = path.resolve(this.coreDir, '..', '..', 'data');
    this.home = guess;
    return this.home;
  }

  /**
   * Binary resolution. Returns {kind, cmd, args, cwd, path}.
   */
  /**
   * Working directory the child runs in. app/core is owned by another component
   * and may not exist yet; fall back to the desktop dir (which holds stub/, the
   * boot-test stand-in) and finally to the process cwd.
   */
  resolveCwd() {
    const desktopDir = path.resolve(__dirname, '..');
    const candidates = [this.coreDir, path.join(desktopDir, 'stub'), desktopDir, process.cwd()];
    for (const c of candidates) {
      try { if (fs.statSync(c).isDirectory()) return c; } catch { /* next */ }
    }
    return process.cwd();
  }

  /** 是否追加 `--debug-cdp`：默认零 CDP，仅显式 opt-in；ZERO_CDP=1 强制关闭。 */
  _debugCdpEnabled() {
    if (process.env.WHORL_DESKTOP_ZERO_CDP === '1') return false;
    return process.env.WHORL_DESKTOP_DEBUG_CDP === '1';
  }

  _cdpModeLog() {
    if (process.env.WHORL_DESKTOP_ZERO_CDP === '1') {
      return 'zero-cdp（WHORL_DESKTOP_ZERO_CDP=1 强制关闭，不追加 --debug-cdp）';
    }
    if (process.env.WHORL_DESKTOP_DEBUG_CDP === '1') {
      return 'debug-cdp（WHORL_DESKTOP_DEBUG_CDP=1 显式开启，追加 --debug-cdp，供接管控制面板使用）';
    }
    return 'zero-cdp（默认不追加 --debug-cdp；需要调试端口时设 WHORL_DESKTOP_DEBUG_CDP=1）';
  }

  /** `serve` argv for the real Rust binary: only flags it actually declares. */
  _serveArgs() {
    const args = ['serve', '--port', String(this.port), '--home', this.resolveHome()];
    if (this._debugCdpEnabled()) args.push('--debug-cdp');
    return args;
  }

  resolveBinary() {
    const cwd = this.resolveCwd();
    const candidates = [];
    // explicit override wins (used by smoke tests and by portable installs)
    if (process.env.WHORL_BACKEND_BIN) candidates.push(process.env.WHORL_BACKEND_BIN);
    candidates.push(
      path.join(this.coreDir, 'bin', WHORL_BIN),
      path.join(this.coreDir, WHORL_BIN),
    );
    // Rust 工作区产物（cargo build --release --bin whorl / cargo build --bin whorl）
    const rustRoot = path.join(this.coreDir, '..', 'core-rs');
    candidates.push(
      path.join(rustRoot, 'target', 'release', WHORL_BIN),
      path.join(rustRoot, 'target', 'debug', WHORL_BIN),
    );
    for (const p of candidates) {
      // Windows: fs.statSync().mode carries no exec bit, so the POSIX
      // `mode & 0o111` test silently rejected a perfectly good whorl.exe and
      // dropped through to `go run` (compiling on every launch). See platform.js.
      if (isExecutableFile(p)) return { kind: 'binary', cmd: p, args: this._serveArgs(), cwd, path: p };
    }
    // Boot-test stand-in: whorl serve semantics on the same port. It reads
    // WHORL_CORE_PORT/WHORL_CORE_HOST from the environment and only knows -port/-host.
    const stub = path.resolve(__dirname, '..', 'stub', 'bin', WHORL_BIN);
    if (isExecutableFile(stub)) {
      return {
        kind: 'stub-binary',
        cmd: stub,
        args: ['serve', '-port', String(this.port)],
        cwd: path.dirname(path.dirname(stub)),
        path: stub,
      };
    }
    return {
      kind: 'missing',
      cmd: WHORL_BIN,
      args: this._serveArgs(),
      cwd,
      path: null,
    };
  }

  /**
   * Current api-key, straight from the CLI.
   *
   * `GET /apiKey` cannot be used here: it sits behind the same Bearer check that
   * the key is needed for. `whorl apikey --home <dir>` opens the store, prints
   * exactly one line, and does not touch a running serve process.
   */
  async fetchApiKey() {
    const bin = this._resolveCliBinary();
    if (!bin) return { ok: false, error: 'whorl binary not found (cannot read api-key)' };
    return new Promise((resolve) => {
      let out = '';
      let err = '';
      let child;
      try {
        child = spawn(bin, ['apikey', '--home', this.resolveHome()], {
          cwd: path.dirname(path.dirname(bin)),
          env: process.env,
          stdio: ['ignore', 'pipe', 'pipe'],
        });
      } catch (e) {
        resolve({ ok: false, error: e.message });
        return;
      }
      const timer = setTimeout(() => {
        // win32: no SIGKILL semantics — killChildHard() falls back to taskkill /T /F.
        killChildHard(child);
        resolve({ ok: false, error: 'apikey CLI timeout 8s' });
      }, 8000);
      child.stdout.on('data', (d) => { out += d; });
      child.stderr.on('data', (d) => { err += d; });
      child.on('error', (e) => {
        clearTimeout(timer);
        resolve({ ok: false, error: e.message });
      });
      child.on('exit', (code) => {
        clearTimeout(timer);
        const key = out.trim().split('\n').pop().trim();
        if (code !== 0) { resolve({ ok: false, error: err.trim() || `apikey exited ${code}` }); return; }
        if (!key) { resolve({ ok: false, error: 'apikey printed nothing' }); return; }
        resolve({ ok: true, key, bin });
      });
    });
  }

  /** Absolute path of the real CLI, or null. Never the stub: it has no apikey cmd. */
  _resolveCliBinary() {
    const list = [];
    if (process.env.WHORL_BACKEND_BIN) list.push(process.env.WHORL_BACKEND_BIN);
    list.push(path.join(this.coreDir, 'bin', WHORL_BIN), path.join(this.coreDir, WHORL_BIN));
    const rustRoot = path.join(this.coreDir, '..', 'core-rs');
    list.push(path.join(rustRoot, 'target', 'release', WHORL_BIN), path.join(rustRoot, 'target', 'debug', WHORL_BIN));
    for (const p of list) {
      if (isExecutableFile(p)) return p; // win32-safe exec bit test, see platform.js
    }
    return null;
  }

  /** Probe; spawn only if needed. Resolves with {ok, how, ...}. */
  async ensure() {
    const h = await this.health(1200);
    if (h.ok) {
      this.state = 'up';
      this._emitLog(`health ok (already running) url=${this.baseUrl} version=${this.version || '?'} home=${this.resolveHome()}`);
      this._emitLog(`cdp mode: shell preference=${this._cdpModeLog()}（复用已有 backend，不会改写它的启动参数）`);
      await this.ensureApiKey();
      this.emit('up', h);
      return { ok: true, how: 'already-running', ...h, apiKey: this.apiKey };
    }
    return this.start();
  }

  /**
   * Read the api-key once the service is reachable. Idempotent: callers may ask
   * repeatedly (UI boot, window reload) and only the first call shells out.
   */
  async ensureApiKey() {
    if (this.apiKey) return { ok: true, key: this.apiKey, cached: true };
    const r = await this.fetchApiKey();
    if (r.ok) {
      this.apiKey = r.key;
      this._emitLog(`api-key resolved via CLI (${r.key.slice(0, 8)}…, home=${this.resolveHome()})`);
    } else {
      this._emitLog(`api-key resolution failed: ${r.error}`);
    }
    return r;
  }

  async start() {
    if (this.child) return { ok: true, how: 'already-spawned', url: this.baseUrl };
    const bin = this.resolveBinary();
    this.state = 'starting';
    const env = {
      ...process.env,
      WHORL_CORE_PORT: String(this.port),
      WHORL_CORE_HOST: this.host,
    };
    this._emitLog(`cdp mode: ${this._cdpModeLog()}`);
    this._emitLog(`spawning backend: ${bin.kind} ${bin.cmd} ${bin.args.join(' ')} (cwd=${bin.cwd})`);
    let child;
    try {
      child = spawn(bin.cmd, bin.args, {
        cwd: bin.cwd,
        env,
        detached: false,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
    } catch (e) {
      this.state = 'down';
      this._emitLog(`spawn failed: ${e.message}`);
      this.emit('down', { reason: 'spawn-failed', error: e.message });
      return { ok: false, how: bin.kind, error: e.message };
    }

    this.child = child;
    this._pipe(child.stdout, 'out');
    this._pipe(child.stderr, 'err');

    child.on('error', (e) => this._emitLog(`child error: ${e.message}`));
    child.on('exit', (code, signal) => this._handleExit(code, signal));

    const ok = await this.waitHealthy(15_000);
    if (ok) {
      this.state = 'up';
      this._emitLog(`backend up after spawn (${bin.kind}) url=${this.baseUrl} home=${this.resolveHome()}`);
      await this.ensureApiKey();
      this.emit('up', { ok: true, url: this.baseUrl, version: this.version });
      return { ok: true, how: bin.kind, url: this.baseUrl, version: this.version, apiKey: this.apiKey };
    }
    this._emitLog('backend did not become healthy within 15s; leaving child alive for inspection');
    return { ok: false, how: bin.kind, error: 'health timeout' };
  }

  _pipe(stream, tag) {
    if (!stream) return;
    let buf = '';
    stream.setEncoding('utf8');
    stream.on('data', (chunk) => {
      buf += chunk;
      let idx;
      // eslint-disable-next-line no-cond-assign
      while ((idx = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, idx);
        buf = buf.slice(idx + 1);
        if (line.trim()) this._emitLog(`[${tag}] ${line}`);
      }
      if (buf.length > 8192) { this._emitLog(`[${tag}] ${buf}`); buf = ''; }
    });
  }

  _handleExit(code, signal) {
    const wasStopping = this.stopping;
    this.child = null;
    if (wasStopping) {
      this._emitLog(`backend stopped (code=${code} signal=${signal})`);
      return;
    }
    this.state = 'down';
    this._emitLog(`backend exited unexpectedly code=${code} signal=${signal}`);
    this.emit('down', { reason: 'exit', code, signal });
    if (!this.restarted) {
      this.restarted = true;
      this._emitLog(`auto-restart in ${RESTART_BACKOFF_MS}ms (single attempt)`);
      this._healthTimer = setTimeout(async () => {
        if (this.stopping) return;
        const r = await this.start();
        this._emitLog(`auto-restart ${r.ok ? 'succeeded' : `failed: ${r.error || 'unknown'}`}`);
        this.emit(r.ok ? 'up' : 'down', r);
      }, RESTART_BACKOFF_MS);
    }
  }

  async waitHealthy(timeoutMs) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const h = await this.health(1000);
      if (h.ok) { this.version = h.version; return true; }
      if (!this.child && this.state === 'down') return false; // child already died
      await sleep(HEALTH_POLL_MS);
    }
    return false;
  }

  async restart() {
    this._emitLog('restart requested');
    await this.stop();
    this.restarted = false;
    return this.start();
  }

  async stop() {
    this.stopping = true;
    if (this._healthTimer) { clearTimeout(this._healthTimer); this._healthTimer = null; }
    const child = this.child;
    if (!child) return;
    this._emitLog(`stopping backend pid=${child.pid}`);

    // ## Windows 没有优雅退出（这一点不粉饰）
    //
    // POSIX 上下面这一段是"先 SIGTERM 等 3s，再 SIGKILL"——Go 服务收到 SIGTERM
    // 有机会落盘 runtime.json、释放端口锁。Windows 上 CreateProcess 不接受信号，
    // Node 的 kill('SIGTERM') 与 kill('SIGKILL') 都退化成 TerminateProcess：
    // **根本没有让进程跑收尾逻辑的机会**，两个信号一模一样。
    //
    // 所以 win32 直接走一次 taskkill /T /F。用 /T 是因为 Windows 上没有进程组
    // 信号，不带 /T 的硬杀会把 chrome 之类的孙进程留成孤儿——那才是真问题。
    // 残留的 runtime.json / 端口锁由下一次启动的 healStaleHeadful() 与 Go 侧的
    // 存活探测收敛（见 env-control.js），不靠"here 假装优雅退出"。
    if (IS_WIN) {
      const r = killProcessTree(child.pid, { force: true });
      this._emitLog(`windows stop: ${r.how}${r.reason ? ` -> ${r.reason}` : ''}`);
      // TerminateProcess 是同步的，但 child 的 'exit' 事件要等下一轮事件循环。
      // 等它一下，好让 _handleExit 把 child 置空、日志里的时序保持可读。
      const dead = await new Promise((resolve) => {
        const t = setTimeout(() => resolve(false), 3000);
        child.once('exit', () => { clearTimeout(t); resolve(true); });
      });
      if (!dead) this._emitLog('windows stop: child exit event not seen within 3s (taskkill already ran)');
      this.child = null;
      return;
    }

    try { child.kill('SIGTERM'); } catch { /* gone */ }
    const dead = await new Promise((resolve) => {
      const t = setTimeout(() => resolve(false), 3000);
      child.once('exit', () => { clearTimeout(t); resolve(true); });
    });
    if (!dead) {
      this._emitLog('SIGTERM ignored, sending SIGKILL');
      try { child.kill('SIGKILL'); } catch { /* gone */ }
      await sleep(200);
    }
    this.child = null;
  }

  /** Close the log stream (called on quit). */
  dispose() {
    if (this._logStream) { try { this._logStream.end(); } catch { /* noop */ } this._logStream = null; }
  }

  /** Proxy credentials from the Go service (OPENSOURCE.md §6.3). */
  async fetchProxies() {
    return getJson(this.host, this.port, '/proxies', { timeout: HEALTH_TIMEOUT });
  }

  /**
   * Authenticated GET for shell-side callers (menu, control panel, env-control).
   * Uses the api-key this supervisor already resolved; throws on 4xx instead of
   * silently returning an object the caller would misread as data.
   */
  async getJsonSafe(p, { timeout = 15000 } = {}) {
    return this.requestJsonSafe('GET', p, undefined, { timeout });
  }

  /**
   * Authenticated JSON request (GET/POST/...) for shell-side callers. The HTTP
   * status + backend error envelope are attached to the thrown Error so callers
   * (e.g. sync:start 409 cdp_unavailable) can surface the real reason.
   */
  async requestJsonSafe(method, p, body, { timeout = 15000 } = {}) {
    const k = this.apiKey || (await this.ensureApiKey());
    const key = this.apiKey || (k && k.key);
    const headers = {};
    if (key) headers.Authorization = `Bearer ${key}`;
    const text = body === undefined ? undefined : JSON.stringify(body);
    if (text !== undefined) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = Buffer.byteLength(text);
    }
    const r = await httpRequest({ host: this.host, port: this.port, method, path: p, headers, body: text, timeout });
    if (r.status >= 400) {
      const be = r.json && r.json.error ? r.json.error : null;
      const msg = (be && be.message) || (r.json && r.json.message) || `HTTP ${r.status} ${method} ${p}`;
      const e = new Error(msg);
      e.status = r.status;
      e.code = (be && be.code) || '';
      throw e;
    }
    return r.json !== null ? r.json : r.text;
  }
}

module.exports = { Backend, getJson, httpRequest, DEFAULT_PORT, DEFAULT_HOST };
