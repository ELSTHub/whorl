'use strict';
/**
 * DEPRECATED: no longer wired into main.js. Credentialed proxies for
 * fingerprint profiles are handled by whorl-proxybridge in the kernel
 * launcher; the Electron shell itself opens no proxied session. Kept only
 * for tools/test-proxy-auth.js and parse/redact unit coverage.
 *
 * Proxy 407 authentication bridge (OPENSOURCE.md §6.3).
 *
 * Chromium's --proxy-server does not accept `user:pass@host`. In Electron the 407
 * challenge surfaces as `app.on('login', ...)` with authInfo.isProxy === true.
 * We answer it from a credential cache pulled out of the Go service's GET /proxies.
 *
 * Rules implemented here:
 *   - cache is keyed by `host:port`, refreshed when older than TTL (5 min)
 *   - only `isProxy` challenges are handled; everything else is left to Chromium
 *   - every password in logs is masked via log-util.redact
 *   - a per-host failure counter caps retries; after MAX_FAILURES the bridge
 *     stops answering that host so Chromium can surface the auth error instead of
 *     looping forever
 */

const { redact, mask } = require('./log-util');

const TTL_MS = 5 * 60 * 1000;
const MAX_FAILURES = 3;
// A healthy proxy challenges once per connection. Seeing the same host challenged
// again within this window means Chromium is re-trying with credentials we already
// handed over, i.e. they are wrong - that is the loop we cap.
const FAILURE_WINDOW_MS = 5000;

function normalizeHostPort(s) {
  if (!s) return null;
  let h = String(s).trim().toLowerCase();
  h = h.replace(/^[a-z][a-z0-9+.-]*:\/\//, ''); // strip scheme
  h = h.replace(/\/.*$/, '');                   // strip path
  h = h.replace(/^.*@/, '');                    // strip userinfo
  const m = h.match(/^(\[[0-9a-f:]+\]|[^:]+)(?::(\d+))?$/i);
  if (!m) return null;
  const host = m[1].replace(/^\[|\]$/g, '');
  const port = m[2] || '0';
  return `${host}:${port}`;
}

function parseProxyEntry(entry) {
  // Accepts: {host, port, username, password} | {url|server: "http://u:p@h:p"} | "http://u:p@h:p"
  if (!entry) return null;
  if (typeof entry === 'string') return parseProxyUrl(entry);
  const raw = entry.url || entry.server || entry.proxy || entry.address;
  if (raw) {
    const parsed = parseProxyUrl(raw);
    if (parsed) {
      if (entry.username && !parsed.username) parsed.username = entry.username;
      if (entry.password && !parsed.password) parsed.password = entry.password;
      return parsed;
    }
  }
  if (entry.host) {
    return {
      key: normalizeHostPort(`${entry.host}:${entry.port || 0}`),
      host: entry.host,
      port: Number(entry.port || 0),
      username: entry.username || entry.user || '',
      password: entry.password || entry.pass || '',
    };
  }
  return null;
}

function parseProxyUrl(url) {
  const m = String(url).trim().match(/^([a-z][a-z0-9+.-]*):\/\/(?:([^:@/\s]*):?([^@/\s]*)@)?([^:/\s]+):(\d+)\/?$/i);
  if (!m) {
    // host:port without scheme
    const m2 = String(url).trim().match(/^([^:@/\s]+):(\d+)$/);
    if (!m2) return null;
    return { key: normalizeHostPort(`${m2[1]}:${m2[2]}`), host: m2[1], port: Number(m2[2]), username: '', password: '' };
  }
  const [, , user = '', pass = '', host, port] = m;
  return {
    key: normalizeHostPort(`${host}:${port}`),
    host,
    port: Number(port),
    username: decodeURIComponent(user),
    password: decodeURIComponent(pass),
  };
}

class ProxyAuthBridge {
  /**
   * @param {object} opts
   * @param {(path: string) => Promise<any>} opts.fetchProxies  returns Go /proxies payload
   * @param {(line: string) => void} opts.log
   */
  constructor(opts = {}) {
    this.fetchProxies = opts.fetchProxies || (async () => []);
    this.log = opts.log || (() => {});
    this.cache = new Map();     // host:port -> {username, password, label}
    this.loadedAt = 0;
    this.loading = null;
    this.failures = new Map();  // host:port -> {count, at}
    this.stats = { challenges: 0, answered: 0, unknownHost: 0, blocked: 0, refreshes: 0 };
    this._debug = [];
  }

  _record(kind, detail) {
    this._debug.push({ at: Date.now(), kind, detail: redact(detail) });
    if (this._debug.length > 200) this._debug.shift();
  }

  recent() {
    return this._debug.slice(-50);
  }

  /** Force a refresh regardless of TTL. */
  async refresh() {
    if (this.loading) return this.loading;
    this.loading = (async () => {
      try {
        const payload = await this.fetchProxies();
        const list = Array.isArray(payload)
          ? payload
          : (payload && (payload.proxies || payload.items || payload.data)) || [];
        const next = new Map();
        for (const item of list) {
          const p = parseProxyEntry(item);
          if (!p || !p.key) continue;
          if (!p.username && !p.password) continue; // unauthenticated proxy, nothing to answer
          next.set(p.key, { username: p.username, password: p.password, key: p.key });
        }
        this.cache = next;
        this.loadedAt = Date.now();
        this.stats.refreshes += 1;
        this.log(`proxy-auth: cached ${next.size} credential(s) from /proxies [${[...next.keys()].join(', ') || 'none'}]`);
        this._record('refresh', `${next.size} entries`);
      } catch (e) {
        // keep the stale cache rather than dropping auth for live traffic
        this.log(`proxy-auth: /proxies refresh failed (${redact(e.message)}); keeping ${this.cache.size} stale entries`);
        this._record('refresh-failed', e.message);
      } finally {
        this.loading = null;
      }
      return this.cache;
    })();
    return this.loading;
  }

  async ensureFresh() {
    if (Date.now() - this.loadedAt > TTL_MS) await this.refresh();
    return this.cache;
  }

  /** Look up credentials by request URL or by explicit host:port. */
  async lookup(requestUrlOrHostPort) {
    await this.ensureFresh();
    const key = normalizeHostPort(requestUrlOrHostPort);
    if (!key) return null;
    if (this.cache.has(key)) return this._decorate(key, this.cache.get(key));
    // fall back: match on host with any port, then on port-only wildcards
    const hostPart = key.split(':')[0];
    for (const [k, v] of this.cache) {
      if (k.split(':')[0] === hostPart) return this._decorate(k, v);
    }
    return null;
  }

  _decorate(key, v) {
    return { key, username: v.username, password: v.password };
  }

  /** Credentials for the host:port the 407 actually came from. */
  async lookupForAuthInfo(authInfo, requestUrl) {
    const candidates = [];
    if (authInfo && authInfo.host) candidates.push(`${authInfo.host}:${authInfo.port || 0}`);
    if (requestUrl) candidates.push(requestUrl);
    for (const c of candidates) {
      const cred = await this.lookup(c);
      if (cred) return cred;
    }
    return null;
  }

  /**
   * The Electron handler body. Kept separate so it can be unit-tested without
   * touching Electron.
   * @returns {Promise<{handled: boolean, reason?: string}>}
   */
  async handle({ authInfo, requestUrl, url }) {
    this.stats.challenges += 1;
    if (!authInfo || !authInfo.isProxy) return { handled: false, reason: 'not-proxy' };
    const target = requestUrl || url || '';
    const key = normalizeHostPort(authInfo.host ? `${authInfo.host}:${authInfo.port || 0}` : target);
    const answered = key ? (this.failures.get(key) || { count: 0 }) : { count: 0 };
    const recentAnswers = (Date.now() - (answered.at || 0)) < FAILURE_WINDOW_MS ? answered.count : 0;
    if (key && recentAnswers >= MAX_FAILURES) {
      this.stats.blocked += 1;
      this.log(`proxy-auth: ${key} re-challenged ${MAX_FAILURES}x in ${FAILURE_WINDOW_MS}ms, giving up (letting Chromium surface the 407)`);
      this._record('blocked', key);
      return { handled: false, reason: 'retry-cap' };
    }
    const cred = await this.lookupForAuthInfo(authInfo, target);
    if (!cred) {
      this.stats.unknownHost += 1;
      this.log(`proxy-auth: no credential for ${redact(target || `${authInfo.host}:${authInfo.port}`)} (scheme=${authInfo.scheme || '?'})`);
      this._record('unknown', target);
      return { handled: false, reason: 'no-credential' };
    }
    // Every answer within a short window counts as an attempt: Chromium re-asks
    // for the same host when the credentials it was handed did not work, and an
    // uncapped loop looks like a hang rather than an auth failure. A gap longer
    // than FAILURE_WINDOW_MS means normal traffic again, so the count resets.
    if (key) {
      const prev = this.failures.get(key);
      const recent = prev && (Date.now() - prev.at) < FAILURE_WINDOW_MS ? prev.count : 0;
      this.failures.set(key, { count: recent + 1, at: Date.now() });
    }
    this.stats.answered += 1;
    this.log(`proxy-auth: answering 407 for ${redact(target || key)} user=${mask(cred.username)} pass=${mask(cred.password)}`);
    this._record('answer', `${key} user=${cred.username}`);
    return { handled: true, username: cred.username, password: cred.password, key };
  }

  /** Install the Electron app.on('login') handler. */
  attachToApp(app) {
    if (!app) throw new Error('attachToApp needs the electron app');
    this._app = app;
    app.on('login', async (event, webContents, request, authInfo, callback) => {
      if (!authInfo || !authInfo.isProxy) return; // let other auth (site HTTP basic) work normally
      event.preventDefault();
      try {
        const r = await this.handle({ authInfo, requestUrl: request && request.url });
        if (r.handled) {
          callback(r.username, r.password);
        } else {
          callback(); // explicit empty = fail this challenge once
        }
      } catch (e) {
        this.log(`proxy-auth: handler error ${redact(e.message)}`);
        try { callback(); } catch { /* already answered */ }
      }
    });
    // prime the cache; failure is non-fatal (TTL retry will pick it up)
    this.refresh().catch(() => {});
    return this;
  }
}

module.exports = { ProxyAuthBridge, parseProxyUrl, parseProxyEntry, normalizeHostPort, TTL_MS, MAX_FAILURES };
