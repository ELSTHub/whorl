'use strict';
/**
 * preload.js - contextBridge surface for window.whorl
 *
 * contextIsolation: true, nodeIntegration: false, sandbox: false (set in main.js
 * so this file may use node builtins for tiny local reads).
 * Only whitelisted IPC channels are reachable; the renderer never sees
 * ipcRenderer, require, or process beyond the constants below.
 */

const { contextBridge, ipcRenderer } = require('electron');

const INVOKE_CHANNELS = new Set([
  'backend:health',
  'backend:restart',
  'app:openDataDir',
  'app:versions',
  'window:arrange',
  'window:list',
  'window:newAux',
  'window:closeAux',
  'sync:start',
  'sync:stop',
  'sync:status',
  'kernel:info',
  'kernel:selfCheck',
  'proxy:refresh',
  'proxy:stats',
  'ui:config',
  'env:open',
  'env:close',
  'env:list',
  'env:screenshot',
  'env:navigate',
  'env:eval',
  'env:verify',
  'env:display',
  'env:openPanel',
  'env:position',
  'env:tile',
]);

const EVENT_CHANNELS = new Set([
  'backend-down',
  'backend-up',
  'backend-starting',
  'window-count',
  'sync-state',
  'app-message',
  'env-open',
  'env-close',
  'control-target',
]);

function invoke(channel, ...args) {
  if (!INVOKE_CHANNELS.has(channel)) return Promise.reject(new Error(`ipc channel not exposed: ${channel}`));
  return ipcRenderer.invoke(channel, ...args);
}

const registry = new Map(); // event -> Set<{ wrapped, cb }>

function on(event, cb) {
  if (!EVENT_CHANNELS.has(event)) throw new Error(`event not exposed: ${event}`);
  if (typeof cb !== 'function') throw new Error('cb must be a function');
  const wrapped = (_evt, payload) => {
    try { cb(payload); } catch (e) { console.error('[whorl] listener error', e); }
  };
  ipcRenderer.on(`whorl:${event}`, wrapped);
  if (!registry.has(event)) registry.set(event, new Set());
  const entry = { wrapped, cb };
  registry.get(event).add(entry);
  const dispose = () => {
    ipcRenderer.removeListener(`whorl:${event}`, wrapped);
    const s = registry.get(event);
    if (s) s.delete(entry);
    return true;
  };
  return dispose;
}

function once(event, cb) {
  const dispose = on(event, (payload) => { dispose(); cb(payload); });
  return dispose;
}

function off(event, cb) {
  const s = registry.get(event);
  if (!s) return false;
  for (const entry of [...s]) {
    if (!cb || entry.cb === cb) {
      ipcRenderer.removeListener(`whorl:${event}`, entry.wrapped);
      s.delete(entry);
    }
  }
  return true;
}

// --- version block: main passes JSON through additionalArguments ------------
function readVersions() {
  const fallback = {
    app: 'unknown',
    electron: process.versions.electron || 'unknown',
    chrome: process.versions.chrome || 'unknown',
  };
  const raw = process.argv.find((a) => a.startsWith('--whorl-versions='));
  if (!raw) return fallback;
  try {
    return { ...fallback, ...JSON.parse(decodeURIComponent(raw.slice('--whorl-versions='.length))) };
  } catch {
    return fallback;
  }
}

const versions = Object.freeze(readVersions());

const api = Object.freeze({
  version: versions,
  versions: () => invoke('app:versions'),

  backend: {
    health: () => invoke('backend:health'),
    restart: () => invoke('backend:restart'),
    status: () => invoke('backend:health'),
  },

  openDataDir: () => invoke('app:openDataDir'),

  arrange: (opts) => invoke('window:arrange', opts || {}),
  listWindows: () => invoke('window:list'),
  newAuxWindow: (opts) => invoke('window:newAux', opts || {}),
  closeAuxWindows: () => invoke('window:closeAux'),

  sync: {
    start: (masterId, slaveIds, opts) => invoke('sync:start', { masterId, slaveIds, opts: opts || {} }),
    stop: () => invoke('sync:stop'),
    status: () => invoke('sync:status'),
  },

  kernel: {
    info: () => invoke('kernel:info'),
    selfCheck: () => invoke('kernel:selfCheck'),
  },

  proxy: {
    refresh: () => invoke('proxy:refresh'),
    stats: () => invoke('proxy:stats'),
  },

  ui: {
    config: () => invoke('ui:config'),
  },

  /* 环境窗口：有头启动 + 接管。
     所有平台默认无头；显式传 headful:true（或会话级 WHORL_WINDOWS_HEADFUL=1）时，
     Windows 走原生窗口（无 Xvfb），Linux 按需确保 X display 并以 headful 启动。
     open 随后确认真的出现原生/X 窗口；返回值里的 window 就是证据（id/几何）。 */
  env: {
    open: (id, opts) => invoke('env:open', { id, ...(opts || {}) }),
    close: (id) => invoke('env:close', { id }),
    list: () => invoke('env:list'),
    screenshot: (id, opts) => invoke('env:screenshot', { id, ...(opts || {}) }),
    navigate: (id, url) => invoke('env:navigate', { id, url }),
    eval: (id, code) => invoke('env:eval', { id, code }),
    verify: (id) => invoke('env:verify', { id }),
    display: () => invoke('env:display'),
    openPanel: (id) => invoke('env:openPanel', { id }),
    position: (id, rect) => invoke('env:position', { id, rect: rect || {} }),
    tile: (ids, opts) => invoke('env:tile', { ids, opts: opts || {} }),
  },

  on,
  once,
  off,

  platform: process.platform,
  arch: process.arch,
});

try {
  contextBridge.exposeInMainWorld('whorl', api);
  contextBridge.exposeInMainWorld('whorlDesktop', Object.freeze({ present: true, api: 'window.whorl' }));
} catch (e) {
  // contextIsolation disabled (dev only): export directly
  try {
    window.whorl = api;
    window.whorlDesktop = Object.freeze({ present: true, api: 'window.whorl' });
  } catch { /* nothing left to do */ }
  console.error('[whorl] contextBridge unavailable, fell back to globals:', e.message);
}
