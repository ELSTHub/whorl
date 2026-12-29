'use strict';

const CTRL_URL = "@@NXCTRL@@";
const TOKEN = "@@NXTOKEN@@";

const KEEPALIVE_ALARM = 'whorl-keepalive';
const HEARTBEAT_MS = 20000;
const BACKOFF_MIN_MS = 500;
const BACKOFF_MAX_MS = 8000;

let activeCtrlUrl = CTRL_URL;
let activeToken = TOKEN;
let activeWsUrl = '';
let ws = null;
let backoffMs = BACKOFF_MIN_MS;
let reconnectTimer = null;
let heartbeatTimer = null;
let handshakeDone = false;

function isValidCtrlUrl(ctrl) {
  return typeof ctrl === 'string' && /^http:\/\/127\.0\.0\.1:\d+$/.test(ctrl);
}

function buildWsUrl(ctrl, token) {
  return ctrl.replace(/^http:\/\//, 'ws://') + '/v1/control/ws?token=' + encodeURIComponent(token);
}

function updateControlEndpoint(ctrl, token) {
  if (!isValidCtrlUrl(ctrl) || typeof token !== 'string' || !token) return;
  const nextWsUrl = buildWsUrl(ctrl, token);
  const endpointChanged = ctrl !== activeCtrlUrl || token !== activeToken;
  const changed = nextWsUrl !== activeWsUrl;
  if (endpointChanged) handshakeDone = false;
  activeCtrlUrl = ctrl;
  activeToken = token;
  if (!changed && ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  if (reconnectTimer !== null) { clearTimeout(reconnectTimer); reconnectTimer = null; }
  backoffMs = BACKOFF_MIN_MS;
  if (ws && changed) {
    const stale = ws;
    ws = null;
    stopHeartbeat();
    try { stale.close(); } catch (_) {}
  }
  connectWs();
}

class CmdError extends Error {
  constructor(code, message) {
    super(String(message || 'unknown error'));
    this.code = code || 'execution';
  }
}

/* ==================== Zero-CDP Native Handshake ==================== */

function whorlPostReady(ctrl, token, rep, sendResponse) {
  if (typeof ctrl !== 'string' || typeof token !== 'string' ||
      !/^http:\/\/127\.0\.0\.1:\d+$/.test(ctrl)) {
    sendResponse({ ok: false, error: 'bad-ctrl' });
    return;
  }
  const src = (rep && typeof rep === 'object') ? rep : {};
  const body = {
    mainApplied: src.mainApplied === true,
    preWebdriver: (typeof src.preWebdriver === 'boolean') ? src.preWebdriver : null,
    href: (typeof src.href === 'string') ? src.href : '',
    source: 'sw'
  };
  try {
    fetch(ctrl + '/v1/injection/ready', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Whorl-Session': token },
      body: JSON.stringify(body)
    })
      .then((res) => {
        if (body.mainApplied === true && res && res.ok) handshakeDone = true;
        sendResponse({ ok: true });
      })
      .catch((e) => sendResponse({ ok: false, error: String((e && e.message) || e) }));
  } catch (e) {
    sendResponse({ ok: false, error: String((e && e.message) || e) });
  }
}

function whorlReadNativeMain() {
  try {
    const nav = (typeof navigator !== 'undefined') ? navigator : null;
    const scr = (typeof screen !== 'undefined') ? screen : null;
    const out = {
      ok: true, webdriver: null, platform: null, width: null, height: null,
      availWidth: null, availHeight: null, hardwareConcurrency: null,
      deviceMemory: null, userAgent: null, timeZone: null,
      toStringNative: false, webdriverGetterNative: false, mediaDevicesNative: false
    };
    if (nav) {
      for (const k of ['webdriver', 'platform', 'hardwareConcurrency', 'deviceMemory', 'userAgent']) {
        try { out[k] = nav[k]; } catch (_) {}
      }
    }
    if (scr) {
      for (const k of ['width', 'height', 'availWidth', 'availHeight']) {
        try { out[k] = scr[k]; } catch (_) {}
      }
    }
    try { out.timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (_) {}
    const strTok = Function.prototype.toString;
    const isNat = (fn, name) => {
      try {
        return typeof fn === 'function' && strTok.call(fn).indexOf('[native code]') >= 0 &&
          (!name || fn.name === name);
      } catch (_) { return false; }
    };
    try { out.toStringNative = isNat(Function.prototype.toString, 'toString'); } catch (_) {}
    try {
      const np = nav ? Object.getPrototypeOf(nav) : null;
      const wd = np ? Object.getOwnPropertyDescriptor(np, 'webdriver') : null;
      out.webdriverGetterNative = !!(wd && isNat(wd.get, 'get webdriver'));
    } catch (_) {}
    try {
      const md = nav && nav.mediaDevices;
      let mediaOk = true;
      if (md) {
        mediaOk = isNat(md.enumerateDevices, 'enumerateDevices');
        if (typeof MediaDeviceInfo !== 'undefined' && MediaDeviceInfo.prototype) {
          const dd = Object.getOwnPropertyDescriptor(MediaDeviceInfo.prototype, 'deviceId');
          if (dd && dd.get) mediaOk = mediaOk && isNat(dd.get, 'get deviceId');
        }
      }
      out.mediaDevicesNative = mediaOk;
    } catch (_) {}
    return out;
  } catch (e) {
    return { ok: false, error: String((e && e.message) || e) };
  }
}

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (!msg || typeof msg !== 'object') return;
  if (sender && sender.id && sender.id !== chrome.runtime.id) return;
  if (msg.type === 'whorl-report') {
    updateControlEndpoint(msg.ctrl, msg.token);
    if (handshakeDone === true) {
      sendResponse({ ok: true, alreadyReady: true });
      return;
    }
    whorlPostReady(msg.ctrl, msg.token, msg.report, sendResponse);
    return true;
  }
  if (msg.type !== 'whorl-verify') return;
  if (handshakeDone === true) {
    sendResponse({ ok: true, alreadyReady: true });
    return;
  }
  const tabId = sender && sender.tab && sender.tab.id;
  const frameId = sender && typeof sender.frameId === 'number' ? sender.frameId : 0;
  if (typeof tabId !== 'number' || tabId < 0 || frameId < 0) { sendResponse({ ok: false, error: 'no-sender-frame' }); return; }
  try {
    chrome.scripting.executeScript({ target: { tabId, frameIds: [frameId] }, world: 'MAIN', func: whorlReadNativeMain })
      .then((results) => {
        if (!Array.isArray(results) || results.length !== 1 || !results[0] || typeof results[0].result === 'undefined') {
          sendResponse({ ok: false, error: 'no-main-result' });
        } else {
          sendResponse({ ok: true, value: results[0].result });
        }
      })
      .catch((e) => sendResponse({ ok: false, error: String((e && e.message) || e) }));
  } catch (e) { sendResponse({ ok: false, error: String((e && e.message) || e) }); }
  return true;
});

/* ==================== Helpers & Command Router ==================== */

function mapTab(t) {
  return {
    id: (t && typeof t.id === 'number') ? t.id : -1,
    windowId: (t && typeof t.windowId === 'number') ? t.windowId : -1,
    index: (t && typeof t.index === 'number') ? t.index : 0,
    url: String((t && (t.url || t.pendingUrl)) || ''),
    title: String((t && t.title) || ''),
    active: Boolean(t && t.active)
  };
}

async function getActiveTab() {
  let tabs = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  if (!tabs || tabs.length === 0) tabs = await chrome.tabs.query({ active: true });
  if (!tabs || tabs.length === 0) tabs = await chrome.tabs.query({});
  const tab = tabs && tabs.find((t) => typeof t.id === 'number');
  if (!tab) throw new CmdError('execution', 'no active tab found');
  return tab;
}

async function waitTabComplete(tabId, timeoutMs) {
  const limit = timeoutMs > 0 ? timeoutMs : 15000;
  await new Promise((resolve, reject) => {
    const done = (err) => {
      chrome.tabs.onUpdated.removeListener(onUpdated);
      chrome.tabs.onRemoved.removeListener(onRemoved);
      clearTimeout(timer);
      if (err) reject(err);
      else resolve();
    };
    const check = (tab) => {
      if (tab.status === 'complete' && !tab.pendingUrl) done();
    };
    const onUpdated = (id, info, tab) => {
      if (id === tabId && info.status === 'complete') check(tab);
    };
    const onRemoved = (id) => {
      if (id === tabId) done(new CmdError('execution', 'tab closed during navigation'));
    };
    const timer = setTimeout(() => done(new CmdError('execution', 'page load timeout after ' + limit + 'ms')), limit);
    chrome.tabs.onUpdated.addListener(onUpdated);
    chrome.tabs.onRemoved.addListener(onRemoved);
    chrome.tabs.get(tabId).then(check).catch(done);
  });
  // Chromium also marks network error pages complete. Check the top frame only.
  const frame = await chrome.webNavigation.getFrame({ tabId, frameId: 0 });
  if (!frame || frame.errorOccurred) {
    throw new CmdError('execution', 'main frame navigation failed');
  }
}

async function runDomOp(fnName, opArgs) {
  const tab = await getActiveTab();
  await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['dom_ops.js'] });
  const results = await chrome.scripting.executeScript({
    target: { tabId: tab.id },
    func: async (name, args) => {
      const api = globalThis.__whorlDomOps;
      if (!api || typeof api[name] !== 'function') {
        return { ok: false, error: { code: 'execution', message: 'dom_ops missing: ' + name } };
      }
      try {
        return await api[name].apply(api, args || []);
      } catch (e) {
        return { ok: false, error: { code: 'execution', message: String((e && e.message) || e) } };
      }
    },
    args: [fnName, opArgs || []]
  });
  const payload = Array.isArray(results) && results[0] ? results[0].result : null;
  if (!payload || typeof payload !== 'object') throw new CmdError('execution', 'empty result from dom_ops.' + fnName);
  if (!payload.ok) {
    const err = payload.error || {};
    throw new CmdError(err.code || 'execution', err.message || ('dom_ops.' + fnName + ' failed'));
  }
  return payload.result;
}

function normalizeSameSite(raw) {
  if (typeof raw !== 'string' || !raw) return undefined;
  const s = raw.toLowerCase();
  if (s === 'strict' || s === 'lax' || s === 'unspecified') return s;
  return (s === 'none' || s === 'no_restriction') ? 'no_restriction' : undefined;
}

async function handleCookieSet(cookie) {
  if (!cookie || typeof cookie !== 'object' || typeof cookie.name !== 'string' || !cookie.name) {
    throw new CmdError('invalidParams', 'cookie.name is required');
  }
  const rawDomain = typeof cookie.domain === 'string' ? cookie.domain.trim() : '';
  const path = (typeof cookie.path === 'string' && cookie.path.startsWith('/')) ? cookie.path : '/';
  const isHostPrefix = cookie.name.startsWith('__Host-');
  const isSecurePrefix = cookie.name.startsWith('__Secure-');
  const sameSite = normalizeSameSite(cookie.sameSite);
  const secure = Boolean(cookie.secure) || isHostPrefix || isSecurePrefix || sameSite === 'no_restriction';
  let urlHost = rawDomain.replace(/^\./, '');
  if (urlHost.includes(':') && !urlHost.startsWith('[')) urlHost = '[' + urlHost + ']';
  const url = urlHost
    ? (secure ? 'https://' : 'http://') + urlHost + (isHostPrefix ? '/' : path)
    : String((await getActiveTab()).url || '');
  if (!/^https?:\/\//i.test(url)) {
    throw new CmdError('invalidParams', 'cookie.domain or active http(s) tab is required');
  }
  const isIpOrLocalhost = /^(\d{1,3}\.){3}\d{1,3}$/.test(urlHost) ||
    urlHost.includes(':') || urlHost.toLowerCase() === 'localhost';
  const hostOnly = cookie.hostOnly === true || isHostPrefix || isIpOrLocalhost;
  const details = {
    url,
    path: isHostPrefix ? '/' : path,
    name: cookie.name,
    value: typeof cookie.value === 'string' ? cookie.value : '',
    secure,
    httpOnly: Boolean(cookie.httpOnly)
  };
  if (rawDomain && !hostOnly) details.domain = rawDomain;
  if (sameSite !== undefined) details.sameSite = sameSite;
  if (cookie.session !== true && typeof cookie.expires === 'number' && Number.isFinite(cookie.expires)) {
    details.expirationDate = cookie.expires;
  }
  if (typeof cookie.storeId === 'string' && cookie.storeId) details.storeId = cookie.storeId;
  if (cookie.partitionKey && typeof cookie.partitionKey === 'object' &&
      typeof cookie.partitionKey.topLevelSite === 'string' && cookie.partitionKey.topLevelSite) {
    details.partitionKey = { topLevelSite: cookie.partitionKey.topLevelSite };
    if (typeof cookie.partitionKey.hasCrossSiteAncestor === 'boolean') {
      details.partitionKey.hasCrossSiteAncestor = cookie.partitionKey.hasCrossSiteAncestor;
    }
  }
  const created = await chrome.cookies.set(details);
  if (created === null || created === undefined) {
    throw new CmdError('execution', 'chrome.cookies.set returned null');
  }
  return { ok: true };
}

async function dispatchCommand(msg) {
  switch (msg.type) {
    case 'navigate': {
      if (typeof msg.url !== 'string' || !msg.url) {
        throw new CmdError('invalidParams', 'navigate requires non-empty url');
      }
      const newTab = Boolean(msg.new_tab !== undefined ? msg.new_tab : msg.newTab);
      const tab = newTab
        ? await chrome.tabs.create({ url: msg.url, active: true })
        : await chrome.tabs.update((await getActiveTab()).id, { url: msg.url });
      if (!tab || typeof tab.id !== 'number') throw new CmdError('execution', 'navigation returned no tab');
      await waitTabComplete(tab.id, 15000);
      return { tabId: tab && tab.id, url: msg.url };
    }
    case 'snapshot':
      return runDomOp('snapshot', [msg.max_nodes !== undefined ? msg.max_nodes : msg.maxNodes]);
    case 'clickRef':
      if (typeof msg.ref !== 'string' || !msg.ref) throw new CmdError('invalidParams', 'clickRef requires ref');
      return runDomOp('clickRef', [msg.ref]);
    case 'typeRef':
      if (typeof msg.ref !== 'string' || !msg.ref || typeof msg.text !== 'string') {
        throw new CmdError('invalidParams', 'typeRef requires ref and text');
      }
      return runDomOp('typeRef', [msg.ref, msg.text]);
    case 'pressKey':
      if (typeof msg.key !== 'string' || !msg.key) throw new CmdError('invalidParams', 'pressKey requires key');
      return runDomOp('pressKey', [msg.key]);
    case 'locateRef':
      if (typeof msg.ref !== 'string' || !msg.ref) throw new CmdError('invalidParams', 'locateRef requires ref');
      return runDomOp('locateRef', [msg.ref]);
    case 'hoverRef':
      if (typeof msg.ref !== 'string' || !msg.ref) throw new CmdError('invalidParams', 'hoverRef requires ref');
      return runDomOp('hoverRef', [msg.ref]);
    case 'scroll': {
      const dx = (typeof msg.delta_x === 'number' && Number.isFinite(msg.delta_x)) ? msg.delta_x
        : ((typeof msg.deltaX === 'number' && Number.isFinite(msg.deltaX)) ? msg.deltaX : 0);
      const dy = (typeof msg.delta_y === 'number' && Number.isFinite(msg.delta_y)) ? msg.delta_y
        : ((typeof msg.deltaY === 'number' && Number.isFinite(msg.deltaY)) ? msg.deltaY : 0);
      return runDomOp('scrollPage', [dx, dy]);
    }
    case 'waitFor': {
      if (!msg.condition || typeof msg.condition !== 'object') {
        throw new CmdError('invalidParams', 'waitFor requires condition');
      }
      const rawMs = msg.timeout_ms !== undefined ? msg.timeout_ms : msg.timeoutMs;
      const totalMs = (typeof rawMs === 'number' && rawMs > 0) ? rawMs : 10000;
      const startedAt = Date.now();
      const deadline = startedAt + totalMs;
      const cond = msg.condition;
      if (cond.type === 'urlContains') {
        if (typeof cond.pattern !== 'string') {
          throw new CmdError('invalidParams', 'urlContains requires pattern');
        }
        const initialTab = await getActiveTab();
        while (true) {
          let cur = null;
          try { cur = await chrome.tabs.get(initialTab.id); } catch (_) { cur = await getActiveTab().catch(() => null); }
          const curUrl = String((cur && (cur.url || cur.pendingUrl)) || '');
          if (curUrl.indexOf(cond.pattern) >= 0) return { matched: true, type: 'urlContains', url: curUrl };
          if (Date.now() >= deadline) {
            throw new CmdError('execution', 'waitFor timeout after ' + totalMs + 'ms (urlContains: ' + cond.pattern + ', last=' + curUrl + ')');
          }
          await new Promise((resolve) => setTimeout(resolve, 50));
        }
      }
      if (cond.type === 'load') {
        const tab = await getActiveTab();
        await waitTabComplete(tab.id, totalMs);
      }
      while (true) {
        const remaining = Math.max(50, deadline - Date.now());
        try {
          return await runDomOp('waitFor', [cond, remaining]);
        } catch (e) {
          const m = String((e && e.message) || e);
          const transient = /Frame with ID|was removed|Execution context was destroyed|Cannot access|No tab with id|Receiving end does not exist/i.test(m);
          if (!transient || Date.now() >= deadline) throw e;
          await new Promise((resolve) => setTimeout(resolve, 60));
        }
      }
    }
    case 'screenshot': {
      const tab = await getActiveTab();
      const dataUrl = await chrome.tabs.captureVisibleTab(tab.windowId, { format: 'png' });
      if (typeof dataUrl !== 'string') throw new CmdError('execution', 'captureVisibleTab empty');
      return dataUrl.replace(/^data:[^;]+;base64,/, '');
    }
    case 'tabsList':
      return (await chrome.tabs.query({})).map(mapTab);
    case 'tabNew': {
      const url = (typeof msg.url === 'string' && msg.url) ? msg.url : 'about:blank';
      return mapTab(await chrome.tabs.create({ url, active: true }));
    }
    case 'tabActivate': {
      const tabId = msg.tab_id !== undefined ? msg.tab_id : msg.tabId;
      if (typeof tabId !== 'number' || !Number.isFinite(tabId)) {
        throw new CmdError('invalidParams', 'tabActivate requires numeric tab_id');
      }
      const tab = await chrome.tabs.update(tabId, { active: true });
      if (tab && typeof tab.windowId === 'number' && chrome.windows && chrome.windows.update) {
        try { await chrome.windows.update(tab.windowId, { focused: true }); } catch (_) {}
      }
      return mapTab(tab);
    }
    case 'tabClose': {
      const tabId = msg.tab_id !== undefined ? msg.tab_id : msg.tabId;
      if (typeof tabId !== 'number' || !Number.isFinite(tabId)) {
        throw new CmdError('invalidParams', 'tabClose requires numeric tab_id');
      }
      await chrome.tabs.remove(tabId);
      return { closed: true, tabId };
    }
    case 'cookiesGet': {
      const filter = (typeof msg.url === 'string' && msg.url) ? { url: msg.url } : {};
      return (await chrome.cookies.getAll(filter)).map((c) => {
        const item = {
          name: String(c.name || ''), value: String(c.value || ''),
          domain: String(c.domain || ''), path: String(c.path || '/'),
          secure: Boolean(c.secure), httpOnly: Boolean(c.httpOnly)
        };
        if (typeof c.sameSite === 'string') item.sameSite = c.sameSite;
        if (typeof c.expirationDate === 'number') item.expires = c.expirationDate;
        if (typeof c.hostOnly === 'boolean') item.hostOnly = Boolean(c.hostOnly);
        if (typeof c.session === 'boolean') item.session = Boolean(c.session);
        if (typeof c.storeId === 'string' && c.storeId) item.storeId = String(c.storeId);
        if (c.partitionKey && typeof c.partitionKey === 'object') item.partitionKey = c.partitionKey;
        return item;
      });
    }
    case 'cookiesSet':
      return handleCookieSet(msg.cookie);
    case 'cookiesDelete':
      if (typeof msg.name !== 'string' || !msg.name || typeof msg.url !== 'string' || !msg.url) {
        throw new CmdError('invalidParams', 'cookiesDelete requires name and url');
      }
      await chrome.cookies.remove({ name: msg.name, url: msg.url });
      return { deleted: true };
    case 'downloadsList':
      return (await chrome.downloads.search({})).map((d) => ({
        id: typeof d.id === 'number' ? d.id : 0,
        url: String(d.finalUrl || d.url || ''),
        filename: String(d.filename || ''),
        state: String(d.state || ''),
        bytesReceived: typeof d.bytesReceived === 'number' ? d.bytesReceived : 0,
        totalBytes: typeof d.totalBytes === 'number' ? d.totalBytes : 0,
        paused: Boolean(d.paused)
      }));
    case 'browserClose': {
      const wins = (chrome.windows && chrome.windows.getAll) ? await chrome.windows.getAll() : [];
      if (wins.length > 0) {
        setTimeout(() => {
          Promise.all(wins.map((w) => chrome.windows.remove(w.id).catch(() => {})));
        }, 25);
      }
      return { closing: wins.length > 0, windows: wins.length };
    }
    default:
      throw new CmdError('protocol', 'unknown command type: ' + String(msg.type));
  }
}

/* ==================== WebSocket Lifecycle & Keepalive ==================== */

function sendFrame(obj) {
  if (ws && ws.readyState === WebSocket.OPEN) {
    try { ws.send(JSON.stringify(obj)); } catch (_) {}
  }
}

function handleWsMessage(raw) {
  let msg;
  try { msg = JSON.parse(typeof raw === 'string' ? raw : String(raw)); } catch (_) { return; }
  if (!msg || typeof msg !== 'object') return;
  if (msg.type === 'ping') { sendFrame({ type: 'pong', ts: Date.now() }); return; }
  if (msg.type === 'pong') return;
  const id = typeof msg.id === 'string' ? msg.id : '';
  if (!id) return;
  if (msg.v !== undefined && msg.v !== 1) {
    sendFrame({ id, ok: false, error: { code: 'protocol', message: 'unsupported version: ' + msg.v } });
    return;
  }
  dispatchCommand(msg).then(
    (result) => sendFrame({ id, ok: true, result: result === undefined ? null : result }),
    (err) => sendFrame({
      id, ok: false,
      error: {
        code: (err instanceof CmdError && err.code) ? err.code : 'execution',
        message: String((err && err.message) || err)
      }
    })
  );
}

function stopHeartbeat() {
  if (heartbeatTimer !== null) { clearInterval(heartbeatTimer); heartbeatTimer = null; }
}

function startHeartbeat() {
  stopHeartbeat();
  heartbeatTimer = setInterval(() => sendFrame({ type: 'ping', ts: Date.now() }), HEARTBEAT_MS);
}

function scheduleReconnect() {
  if (reconnectTimer !== null) return;
  const delay = backoffMs;
  backoffMs = Math.min(backoffMs * 2, BACKOFF_MAX_MS);
  reconnectTimer = setTimeout(() => { reconnectTimer = null; connectWs(); }, delay);
}

function connectWs() {
  if (!isValidCtrlUrl(activeCtrlUrl) || !activeToken) return;
  const url = buildWsUrl(activeCtrlUrl, activeToken);
  if (ws && url === activeWsUrl && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) return;
  activeWsUrl = url;
  let sock;
  try { sock = new WebSocket(url); } catch (_) { scheduleReconnect(); return; }
  ws = sock;
  sock.onopen = () => {
    if (ws !== sock) { try { sock.close(); } catch (_) {} return; }
    backoffMs = BACKOFF_MIN_MS;
    if (reconnectTimer !== null) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    startHeartbeat();
  };
  sock.onmessage = (ev) => { if (ws === sock) handleWsMessage(ev && ev.data); };
  sock.onerror = () => { try { sock.close(); } catch (_) {} };
  sock.onclose = () => { if (ws === sock) { ws = null; stopHeartbeat(); scheduleReconnect(); } };
}

function initKeepalive() {
  try {
    if (chrome.alarms && typeof chrome.alarms.create === 'function') {
      chrome.alarms.create(KEEPALIVE_ALARM, { periodInMinutes: 0.4 });
    }
  } catch (_) {}
}

if (chrome.alarms && chrome.alarms.onAlarm) {
  chrome.alarms.onAlarm.addListener((alarm) => {
    if (!alarm || alarm.name !== KEEPALIVE_ALARM) return;
    if (ws && ws.readyState === WebSocket.OPEN) sendFrame({ type: 'ping', ts: Date.now() });
    else connectWs();
  });
}
const boot = () => { initKeepalive(); connectWs(); };
if (chrome.runtime && chrome.runtime.onStartup) chrome.runtime.onStartup.addListener(boot);
if (chrome.runtime && chrome.runtime.onInstalled) chrome.runtime.onInstalled.addListener(boot);
boot();
