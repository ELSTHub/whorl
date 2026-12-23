/* api.js — 数据层。真实后端优先，8s 超时后自动回落 mock。
   契约照 artifacts/REPORT.md §6 与本项目后端 app/core。 */

import * as seed from './mock.js';
import { normalize, denormalizeWindow, denormalizeProxy, denormalizeNetwork, index } from './normalize.js';
import { batchCreateBody } from './window-defaults.js';
import { shellKind, getBackendInfo } from './host.js';

const LS_BASE = 'whorl.baseUrl';
const LS_KEY = 'whorl.apiKey';
const LS_MOCK = 'whorl.mockPreferred';
const DEFAULT_BASE = 'http://127.0.0.1:52800';
const TIMEOUT = 8000;

function qs(name) {
  return new URLSearchParams(location.search).get(name);
}

const forced = qs('mock');

/* 桌面壳会把 base/key 作为 query 带进来（loadFile 的 query 参数）。
   壳用 `whorl apikey` 取到的 key 注入这里，避免 localStorage 为空 → 401
   → 静默回落 mock（"看起来跑起来了"其实全是假数据）。有值就落盘，后续导航不再带参。 */
const qBase = qs('base');
if (qBase) localStorage.setItem(LS_BASE, qBase.replace(/\/+$/, ''));
const qKey = qs('key');
if (qKey) localStorage.setItem(LS_KEY, qKey);
if (forced === '0') localStorage.setItem(LS_MOCK, '0');

export const state = {
  baseUrl: localStorage.getItem(LS_BASE) || DEFAULT_BASE,
  apiKey: localStorage.getItem(LS_KEY) || seed.apiKey.value,
  /* mockMode: 'on' | 'off' | 'auto' */
  mockMode: forced === '1' ? 'on' : forced === '0' ? 'off' : (localStorage.getItem(LS_MOCK) === '0' ? 'off' : 'auto'),
  degraded: false,
  lastError: null,
  backendVersion: null
};

export function setBaseUrl(v) {
  state.baseUrl = (v || DEFAULT_BASE).replace(/\/+$/, '');
  localStorage.setItem(LS_BASE, state.baseUrl);
}

export function setApiKey(v) {
  state.apiKey = v;
  localStorage.setItem(LS_KEY, v);
}

export function setMockMode(mode) {
  state.mockMode = mode;
  if (mode === 'off') localStorage.setItem(LS_MOCK, '0');
  else localStorage.removeItem(LS_MOCK);
  state.degraded = false;
}

/* Tauri 壳自动握手：Sidecar 刚拉起时 backend_info 可能还没 ready，短重试最多 ~6 秒。
   Electron 靠 query 注入 base/key，Web 指向本机默认地址，都原样返回 false 不打扰。 */
const HOST_HANDSHAKE_ATTEMPTS = 20;
const HOST_HANDSHAKE_DELAY_MS = 300;

export async function initHostConnection() {
  if (shellKind() !== 'tauri') return false;
  for (let i = 0; i < HOST_HANDSHAKE_ATTEMPTS; i += 1) {
    let info = null;
    try {
      info = await getBackendInfo();
    } catch (e) {
      info = null;
    }
    if (info && info.running && info.baseUrl) {
      setBaseUrl(info.baseUrl);
      if (info.apiKey) setApiKey(info.apiKey);
      state.degraded = false;
      state.lastError = null;
      return true;
    }
    if (i < HOST_HANDSHAKE_ATTEMPTS - 1) {
      await new Promise((r) => setTimeout(r, HOST_HANDSHAKE_DELAY_MS));
    }
  }
  return false;
}

export function isMock() {
  return state.mockMode === 'on' || state.degraded || state.mockMode === 'auto';
}

/* ── 本地可变 store（mock 模式下就是「数据库」） ── */
const db = {
  windows: structuredClone(seed.windows),
  proxies: structuredClone(seed.proxies),
  groups: structuredClone(seed.groups),
  kernels: structuredClone(seed.kernels),
  settings: structuredClone(seed.settings),
  apiKey: structuredClone(seed.apiKey),
  networkState: structuredClone(seed.networkState),
  extensions: structuredClone(seed.extensionsList),
};

let seqCounter = db.windows.length;

/* 单机版固定使用 default 工作空间。 */
let activeWorkspace = 'default';

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const nowIso = () => new Date().toISOString();

/* 导出/导入的 8 个类型：name 是接口里的固定类型名，key 是窗口对象上的开关字段。
   与 core 的 model.Window 字段一一对应；两边改名要一起改。 */
export const EXPORT_TYPES = [
  { name: 'bookmarks', key: 'bookSyncSwitch', label: '书签' },
  { name: 'history', key: 'historySyncSwitch', label: '历史记录' },
  { name: 'tabs', key: 'labelSyncSwitch', label: '活动标签' },
  { name: 'cookies', key: 'cookieSyncSwitch', label: 'Cookie' },
  { name: 'passwords', key: 'passwordSyncSwitch', label: '密码/表单' },
  { name: 'indexeddb', key: 'dbSyncSwitch', label: 'IndexedDB' },
  { name: 'storage', key: 'storageSyncSwitch', label: 'Local Storage' },
  { name: 'session', key: 'sessionSyncSwitch', label: 'Session' }
];

function recomputeGroups() {
  db.groups.forEach((g) => {
    g.count = db.windows.filter((w) => w.groupId === g.id).length;
  });
}

function proxyOf(w) {
  return db.proxies.find((p) => p.id === w.proxyId) || null;
}

function decorate(w) {
  const p = proxyOf(w);
  return Object.assign({}, w, {
    proxy: p,
    group: db.groups.find((g) => g.id === w.groupId) || null
  });
}

/* mockEffective 按当前 mode 编一个合理的"生效视图"。
 * 为什么 mock 也要算：
 * 开关文案与"当前生效"面板必须跟着模式变，否则 mock=1 下切模式看起来没反应 ——
 * 那正是这次要消灭的"演戏"手感。
 */
function mockEffective(st) {
  const mode = (st && st.mode) || 'system';
  if (mode === 'direct') {
    return { mode, proxyServer: '', noProxyServer: '--no-proxy-server', source: 'direct',
      relay: '', relayProtocol: 'socks5', target: '', envKey: '', warnings: [],
      args: ['--no-proxy-server'] };
  }
  if (mode === 'relay') {
    return { mode, proxyServer: 'socks5://127.0.0.1:39411', noProxyServer: '', source: 'relay-local',
      relay: '', relayHost: '127.0.0.1:18092', relayProtocol: 'socks5', target: 'http://127.0.0.1:7890',
      envKey: '', warnings: [],
      args: ['--proxy-server=socks5://127.0.0.1:39411'] };
  }
  return { mode: 'system', proxyServer: 'socks5://127.0.0.1:7890', noProxyServer: '',
    source: 'env:ALL_PROXY', relay: '', relayProtocol: 'socks5', target: '', envKey: 'ALL_PROXY',
    warnings: [], args: ['--proxy-server=socks5://127.0.0.1:7890'] };
}

/* ── mock 实现 ── */
const mock = {
  async health() {
    await wait(40);
    return { status: 'ok', version: '0.1.0-mock', kernel: 'chrome 131.0.6778.86', uptime: 8412 };
  },
  async listWindows() {
    await wait(120);
    recomputeGroups();
    /* mock 侧也按当前工作空间过滤，与真后端同一条语义 */
    return db.windows.filter((w) => (w.workspaceId || 'default') === activeWorkspace).map(decorate);
  },
  async getWindow(id) {
    await wait(60);
    const w = db.windows.find((x) => x.id === id);
    return w ? decorate(w) : null;
  },
  async createWindow(payload) {
    await wait(160);
    seqCounter += 1;
    const w = Object.assign({
      id: 'w' + seqCounter, seq: seqCounter, status: 'stopped', lastOpenAt: null,
      osType: 'windows', osVersion: 'Windows 11 23H2', coreVersion: '131.0.6778.86',
      coreType: 'chrome', userAgent: seed.windows[0].userAgent,
      webGlFirm: 'Google Inc. (NVIDIA)',
      webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
      deviceCpu: 12, deviceMemory: 16, maxTouchPoints: 'maxTouchPointsOff', webRtc: 'webRtcProxy',
      proxyId: '', groupId: 'g1', remark: '', pluginId: []
    }, payload);
    db.windows.push(w);
    recomputeGroups();
    return decorate(w);
  },
  async updateWindow(id, payload) {
    await wait(140);
    const i = db.windows.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('environment not found: ' + id);
    db.windows[i] = Object.assign({}, db.windows[i], payload);
    recomputeGroups();
    return decorate(db.windows[i]);
  },
  async deleteWindow(id) {
    await wait(100);
    db.windows = db.windows.filter((x) => x.id !== id);
    recomputeGroups();
    return { ok: true };
  },
  async openWindow(id) {
    await wait(420);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    w.status = 'running';
    w.lastOpenAt = nowIso();
    return { pid: 20480 + Math.floor(Math.random() * 900), port: 9200 + Math.floor(Math.random() * 90), cdp: 'ws://127.0.0.1:' + (9200 + Math.floor(Math.random() * 90)) + '/devtools/browser' };
  },
  async closeWindow(id) {
    await wait(220);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    w.status = 'stopped';
    return { ok: true };
  },
  /* 单窗口定位（演示态）：不真的移动系统窗口，原样回显目标矩形。 */
  async positionWindow(id, rect) {
    await wait(80);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    const r = rect || {};
    const left = r.left != null ? r.left : (r.x != null ? r.x : 0);
    const top = r.top != null ? r.top : (r.y != null ? r.y : 0);
    return {
      ok: true, windowId: id, engine: 'mock',
      left, top, width: r.width || 0, height: r.height || 0,
      readBack: { left, top, width: r.width || 0, height: r.height || 0, windowState: 'normal' }
    };
  },
  /* 批量停止（演示态）：把运行中的窗口状态置为 stopped，返回真实接口同形结构。 */
  async stopAllWindows(windowIds) {
    await wait(180);
    const ids = Array.isArray(windowIds) && windowIds.length
      ? windowIds
      : db.windows.filter((w) => w.status === 'running').map((w) => w.id);
    const closed = [];
    const failed = [];
    for (const id of ids) {
      const w = db.windows.find((x) => x.id === id);
      if (!w) { failed.push({ id, error: '窗口不存在: ' + id }); continue; }
      if (w.status === 'running') { w.status = 'stopped'; closed.push(id); }
    }
    return { ok: true, closed, failed, total: closed.length + failed.length };
  },
  async regenerate(id) {
    await wait(520);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    const cpus = [4, 6, 8, 12, 16];
    const mems = [8, 16, 32];
    w.deviceCpu = cpus[Math.floor(Math.random() * cpus.length)];
    w.deviceMemory = mems[Math.floor(Math.random() * mems.length)];
    w.webGlRandomSwitch = true;
    w.userAgent = w.osType === 'macos' ? seed.windows[1].userAgent : seed.windows[0].userAgent;
    return decorate(w);
  },
  async batchCreate({ count, namePrefix, osType }) {
    await wait(600);
    const out = [];
    for (let i = 0; i < count; i += 1) {
      seqCounter += 1;
      const w = Object.assign({}, seed.windows[0], {
        id: 'w' + seqCounter, seq: seqCounter, name: `${namePrefix}-${String(seqCounter).padStart(2, '0')}`,
        status: 'stopped', lastOpenAt: null, osType,
        userAgent: osType === 'macos' ? seed.windows[1].userAgent : seed.windows[0].userAgent,
        webGlFirm: osType === 'macos' ? 'Apple Inc.' : 'Google Inc. (NVIDIA)',
        webGlVersion: osType === 'macos' ? 'Apple M2' : 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
        proxyId: ''
      });
      db.windows.push(w);
      out.push(decorate(w));
    }
    recomputeGroups();
    return out;
  },
  async windowArgs(id) {
    await wait(80);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    return [
      '--user-data-dir=/data/profiles/' + w.id,
      '--fingerprint=' + w.id,
      '--fingerprint-platform=' + (w.osType === 'macos' ? 'macos' : 'windows'),
      '--fingerprint-hardware-concurrency=' + w.deviceCpu,
      '--fingerprint-device-memory=' + w.deviceMemory,
      '--fingerprint-brand=Chrome',
      '--fingerprint-noise=' + (w.fingerprintNoise ? 'on' : 'off'),
      '--remote-debugging-port=9222',
      '--no-first-run', '--no-default-browser-check'
    ];
  },
  async verify(id) {
    await wait(260);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    return {
      navigator: {
        userAgent: w.userAgent,
        platform: w.osType === 'macos' ? 'MacIntel' : 'Win32',
        hardwareConcurrency: w.deviceCpu,
        deviceMemory: w.deviceMemory,
        maxTouchPoints: w.maxTouchPoints === 'maxTouchPointsOff' ? 0 : Number(w.maxTouchPoints) || 0,
        languages: [w.languageView]
      },
      webgl: { vendor: w.webGlFirm || 'Google Inc. (NVIDIA)', renderer: w.webGlVersion || 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)' },
      timezone: w.timezone,
      webrtc: w.webRtc,
      checkedAt: nowIso()
    };
  },
  async listProxies() {
    await wait(90);
    return db.proxies.filter((p) => (p.workspaceId || 'default') === activeWorkspace);
  },
  async createProxy(p) {
    await wait(120);
    const item = Object.assign({
      id: 'p' + (db.proxies.length + 1), exitIp: '', country: '', region: '', city: '',
      flag: '', timezone: '', latency: 0, status: 'unknown', renewable: true, lastCheckAt: null
    }, p);
    db.proxies.push(item);
    return item;
  },
  async updateProxy(id, payload) {
    await wait(100);
    const i = db.proxies.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('proxy not found: ' + id);
    db.proxies[i] = Object.assign({}, db.proxies[i], payload);
    return db.proxies[i];
  },
  async deleteProxy(id) {
    await wait(80);
    db.proxies = db.proxies.filter((x) => x.id !== id);
    db.windows.forEach((w) => { if (w.proxyId === id) w.proxyId = ''; });
    return { ok: true };
  },
  async importProxies(list) {
    await wait(240);
    const added = list.map((p, i) => Object.assign({
      id: 'p' + (db.proxies.length + i + 1), exitIp: '', country: '', region: '', city: '',
      flag: '', timezone: '', latency: 0, status: 'unknown', renewable: true, lastCheckAt: null
    }, p));
    db.proxies.push(...added);
    return added;
  },
  async checkProxy(id) {
    await wait(900);
    const p = db.proxies.find((x) => x.id === id);
    if (!p) throw new Error('proxy not found: ' + id);
    const ok = Math.random() > 0.12;
    p.status = ok ? 'ok' : 'error';
    p.latency = ok ? 120 + Math.floor(Math.random() * 600) : 0;
    if (ok) {
      p.lastCheckAt = nowIso();
      p.exitIp = p.exitIp || '203.0.113.' + (10 + Math.floor(Math.random() * 200));
    }
    return p;
  },
  async listGroups() {
    await wait(50);
    recomputeGroups();
    return db.groups.filter((g) => (g.workspaceId || 'default') === activeWorkspace);
  },
  async createGroup(name) {
    await wait(80);
    const g = { id: 'g' + (db.groups.length + 1), name, count: 0 };
    db.groups.push(g);
    return g;
  },
  async bindExtension(id, windowId) {
    await wait(60);
    const xs = db.extensions.find((x) => x.id === id);
    if (!xs) throw new Error('扩展不存在: ' + id);
    const w = db.windows.find((x) => x.id === windowId);
    if (!w) throw new Error('环境不存在: ' + windowId);
    const list = Array.isArray(w.pluginId) ? w.pluginId : [];
    if (!list.includes(id)) w.pluginId = list.concat(id);
    return { ok: true, windowId, pluginId: w.pluginId };
  },
  async unbindExtension(id, windowId) {
    await wait(60);
    const w = db.windows.find((x) => x.id === windowId);
    if (!w) throw new Error('环境不存在: ' + windowId);
    w.pluginId = (Array.isArray(w.pluginId) ? w.pluginId : []).filter((x) => x !== id);
    return { ok: true, windowId, pluginId: w.pluginId };
  },
  async updateGroup(id, patch) {
    await wait(70);
    const g = db.groups.find((x) => x.id === id);
    if (!g) throw new Error('分组不存在: ' + id);
    Object.assign(g, patch || {});
    recomputeGroups();
    return g;
  },
  async deleteGroup(id) {
    await wait(70);
    const i = db.groups.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('分组不存在: ' + id);
    const [gone] = db.groups.splice(i, 1);
    // 与后端语义一致：删分组不删窗口，只把 groupId 清空。
    db.windows.forEach((w) => { if (w.groupId === id) w.groupId = ''; });
    recomputeGroups();
    return { ok: true, deleted: gone.id };
  },
  async kernelVersions() {
    await wait(90);
    return db.kernels.slice();
  },
  async getSettings() {
    await wait(50);
    return Object.assign({}, db.settings);
  },
  async saveSettings(payload) {
    await wait(120);
    db.settings = Object.assign({}, db.settings, payload);
    return db.settings;
  },
  async networkState() {
    await wait(40);
    return structuredClone(db.networkState);
  },
  async saveNetworkState(payload) {
    await wait(80);
    // 存进 mock 的形态必须和 seed 一致：relay 是**字符串 id**（视图按 id 比较选中项）。
    // denormalizeNetwork 给的是 core 形态（relay 对象），这里压回 id 再存。
    const next = Object.assign({}, db.networkState, payload);
    if (next.relay && typeof next.relay === 'object') {
      db.networkState.relayHost = [next.relay.host, next.relay.port].filter(Boolean).join(':');
      next.relay = next.relay.id || '';
    }
    db.networkState = next;
    db.networkState.effective = mockEffective(db.networkState);
    return structuredClone(db.networkState);
  },
  /* 窗口级导出：mock 给一个几字节的假 gzip（带正确的 gzip magic），
     头部按该窗口的 8 个开关算，行为与真实接口一致（true 进包、false 进 skipped）。 */
  async exportWindow(id, types) {
    await wait(180);
    const w = db.windows.find((x) => x.id === id);
    const want = Array.isArray(types) && types.length ? types : EXPORT_TYPES.filter((t) => !w || w[t.key] !== false);
    const skipped = EXPORT_TYPES
      .filter((t) => (w ? w[t.key] === false : false) && !want.includes(t.name))
      .map((t) => t.name);
    const bytes = new Uint8Array([0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00]);
    return {
      blob: new Blob([bytes], { type: 'application/gzip' }),
      headers: {
        types: want.join(','),
        skipped: skipped.join(','),
        note: 'mock 模式：这是占位字节，不是真实归档'
      },
      filename: `${id}-${Math.floor(Date.now() / 1000)}.tar.gz`
    };
  },
  async importWindow(id, arrayBuffer) {
    await wait(240);
    const size = arrayBuffer && arrayBuffer.byteLength ? arrayBuffer.byteLength : 0;
    if (!size) throw new Error('文件为空，没有可导入的字节');
    const w = db.windows.find((x) => x.id === id);
    const kept = EXPORT_TYPES.filter((t) => !w || w[t.key] !== false).map((t) => t.name);
    return {
      ok: true, types: kept.reduce((acc, n) => { acc[n] = 0; return acc; }, {}),
      files: 0, skipped: EXPORT_TYPES.length - kept.length, skippedTypes: EXPORT_TYPES.filter((t) => !kept.includes(t.name)).map((t) => t.name),
      mock: true
    };
  },
  /* 内核下载：mock 不演戏，直接 failed + 原因。 */
  async kernelDownload(version) {
    await wait(80);
    const err = new Error('mock 模式未联网，不会下载内核');
    err.mock = true;
    err.version = version;
    throw err;
  },
  async kernelDownloadStatus(jobId) {
    await wait(40);
    const err = new Error('mock 模式没有真实下载任务');
    err.mock = true;
    err.jobId = jobId;
    throw err;
  },
  async kernelIntegrity() {
    await wait(60);
    return { ok: false, version: '', path: '', digest: '', expectedDigest: '', chromeSha256: '', files: 0, sizeBytes: 0, checkedAt: new Date().toISOString(), elapsedMs: 0, error: 'mock 模式没有真实内核文件，无法校验', mock: true };
  },

  /* ── 扩展市场 ── */
  async listExtensions(filter) {
    await wait(90);
    const f = filter || {};
    const q = String(f.q || '').trim().toLowerCase();
    return db.extensions.filter((x) => {
      if (f.source && f.source !== 'all' && x.source !== f.source) return false;
      if (!q) return true;
      return (x.name + ' ' + x.description + ' ' + x.id).toLowerCase().includes(q);
    }).map((x) => Object.assign({}, x));
  },
  /* 上传：mock 不解 zip，只按文件名造一条 source:'upload' 的记录；
     大小取 File.size（真实数字），manifestVersion 标 3 并在 description 里写明是占位。 */
  async uploadExtension(file) {
    await wait(320);
    const name = (file && file.name ? file.name : 'extension.zip').replace(/\.(zip|crx)$/i, '');
    const id = 'mock_' + Math.random().toString(16).slice(2, 10);
    const item = {
      id, name, version: '0.0.0-mock',
      description: `mock 模式：未解析包内 manifest，按文件名 <${file && file.name ? file.name : '未命名'}> 生成占位记录。`,
      manifestVersion: 3, path: '/data/profiles/extensions/' + id + '/0.0.0-mock',
      source: file && /\.crx$/i.test(file.name) ? 'crx' : 'upload', sourceUrl: '',
      enabled: true, sizeBytes: (file && file.size) || 0, iconUrl: '',
      createdAt: Date.now()
    };
    db.extensions.unshift(item);
    return item;
  },
  async installExtension(storeId) {
    await wait(700);
    const hit = db.extensions.find((x) => x.id === storeId);
    if (hit) return { extension: Object.assign({}, hit), url: hit.sourceUrl, httpStatus: 200 };
    const item = {
      id: storeId, name: 'Web Store 扩展 ' + storeId.slice(0, 6), version: '1.0.0',
      description: 'mock 模式：按扩展 ID 造的占位记录，真实下载由 app/core 完成。',
      manifestVersion: 3, path: '/data/profiles/extensions/' + storeId + '/1.0.0',
      source: 'webstore', sourceUrl: 'https://chromewebstore.google.com/detail/' + storeId,
      enabled: true, sizeBytes: 524288, iconUrl: '', createdAt: Date.now()
    };
    db.extensions.unshift(item);
    return { extension: item, url: item.sourceUrl, httpStatus: 200 };
  },
  async getExtension(id) {
    await wait(50);
    const x = db.extensions.find((e) => e.id === id);
    if (!x) throw new Error('extension not found: ' + id);
    return Object.assign({}, x);
  },
  async updateExtension(id, patch) {
    await wait(110);
    const i = db.extensions.findIndex((e) => e.id === id);
    if (i < 0) throw new Error('extension not found: ' + id);
    db.extensions[i] = Object.assign({}, db.extensions[i], patch);
    return Object.assign({}, db.extensions[i]);
  },
  async deleteExtension(id) {
    await wait(90);
    const i = db.extensions.findIndex((e) => e.id === id);
    if (i < 0) throw new Error('extension not found: ' + id);
    db.extensions.splice(i, 1);
    return { deleted: id };
  },

  /* ── 更新检查（#25 的本地等价物）──
     诚信约定：mock 也要能看见真实结构，但数据是**演示用的三行**，
     字段语义与真后端一致（available 空串 = 没有新版本）。 */
  async updates() {
    await wait(90);
    return {
      items: [
        { component: 'client', current: '0.1.0', available: '', channel: 'local', downloaded: false, updateReady: false,
          source: 'mock', checkedAt: Date.now(), notes: '离线演示：本地清单里没有更高版本' },
        { component: 'kernel', current: db.kernels[0] ? db.kernels[0].version : '150.0.7871.186', available: '', channel: 'local',
          downloaded: false, updateReady: false, source: 'mock', checkedAt: Date.now(), notes: '离线演示：kernel/ 下没有更高版本' },
        { component: 'extension', current: '1.0', available: '', channel: 'local', downloaded: false, updateReady: false,
          source: 'mock', checkedAt: Date.now(), notes: '离线演示：内置注入扩展已是最新' }
      ],
      total: 3, updatable: 0, channel: 'local', source: 'mock', checkedAt: Date.now(),
      note: '离线演示数据：真后端会扫 <home>/kernel/ 与本地清单文件'
    };
  },

};

/* 真实优先 / 失败回落：更新检查与 IP 风险共用。 */
async function realOr(path, opts, mockFn) {
  if (state.mockMode === 'on') return mockFn();
  try {
    const data = await rawRequest(path, opts);
    state.degraded = false;
    state.lastError = null;
    return data;
  } catch (err) {
    state.lastError = err;
    // 同 call()：后端答复过的写操作直接上抛，否则 403 会被 mock 成功结果盖掉。
    const isWrite = opts && opts.method && String(opts.method).toUpperCase() !== 'GET';
    if (isWrite && err && err.status) throw err;
    if (state.mockMode === 'off') throw err;
    state.degraded = true;
    return mockFn();
  }
}

/* ── 真实请求 ── */
async function request(path, { method = 'GET', body } = {}) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), TIMEOUT);
  try {
    const res = await fetch(state.baseUrl + path, {
      method,
      headers: Object.assign({
        'Content-Type': 'application/json',
        Authorization: 'Bearer ' + state.apiKey
      }, workspaceHeaders()),
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: ctrl.signal
    });
    clearTimeout(timer);
    if (!res.ok) {
      const text = await res.text().catch(() => '');
      const err = new Error(`HTTP ${res.status} ${method} ${path}${text ? ' · ' + text.slice(0, 120) : ''}`);
      err.status = res.status;
      throw err;
    }
    const ct = res.headers.get('content-type') || '';
    return ct.includes('json') ? res.json() : res.text();
  } finally {
    clearTimeout(timer);
  }
}

/* call(path, opts, mockFn, shape, transform)
 *
 * shape 是 normalize 的语义标签（'windowList' / 'proxy' / …）。
 * transform 是"返回前对已归一的真实数据再加工"（如 verify 需要窗口上下文）。
 * mock 返回值**不**走 normalize：mock.js 本身就是 UI 形态，再翻译一次会掉字段。 */
async function call(path, opts, mockFn, shape, transform) {
  if (state.mockMode === 'on') {
    state.degraded = true;
    const local = await mockFn();
    return local;
  }
  try {
    const raw = await request(path, opts);
    state.degraded = false;
    state.lastError = null;
    const data = shape ? normalize(shape, raw) : raw;
    return transform ? transform(data, raw) : data;
  } catch (err) {
    state.lastError = err;
    // 只要后端**已经明确答复**（存在 HTTP 状态码 4xx/5xx，如 409 cdp_unavailable / 401 / 404），
    // 读写操作一律原样上抛，绝不静默回落 mock 或把健康后端误标成 degraded。
    // 只有"根本没连上后端"（网络异常/超时，无 err.status）才在 auto 模式下允许降级演示。
    if (err && err.status) throw err;
    if (state.mockMode === 'off') throw err;
    state.degraded = true;
    const local = await mockFn();
    return local;
  }
}

/* 请求体预处理：把 UI 形态洗成 core 形态（proxy/group 只读派生值、status 枚举、ISO→毫秒） */
function bodyFor(kind, p) {
  if (kind === 'window') return denormalizeWindow(p);
  if (kind === 'proxy') return denormalizeProxy(p);
  return p;
}

const q = (o) => {
  const p = new URLSearchParams();
  Object.entries(o || {}).forEach(([k, v]) => { if (v !== undefined && v !== null && v !== '') p.set(k, v); });
  const s = p.toString();
  return s ? '?' + s : '';
};

export const api = {
  health: () => call('/health', {}, () => mock.health(), 'health'),

  listWindows: (filter) => call('/windows' + q(filter), {}, () => mock.listWindows(), 'windowList'),
  getWindow: (id) => call('/windows/' + id, {}, () => mock.getWindow(id), 'window'),
  /* createWindow 返回**单条**窗口：表单保存后要 result.id 去 open()、要 result.name 做 toast。
     core 回的是 {items:[...]}，所以这里取首项。 */
  createWindow: (p) => call('/windows', { method: 'POST', body: bodyFor('window', Object.assign({ count: 1 }, p)) },
    () => mock.createWindow(p), 'windowList', (list) => list[0] || null),
  updateWindow: (id, p) => call('/windows/' + id, { method: 'PUT', body: bodyFor('window', p) },
    () => mock.updateWindow(id, p), 'window'),
  deleteWindow: (id) => call('/windows/' + id, { method: 'DELETE' }, () => mock.deleteWindow(id)),
  openWindow: (id) => call('/windows/' + id + '/open', { method: 'POST' }, () => mock.openWindow(id)),
  closeWindow: (id) => call('/windows/' + id + '/close', { method: 'POST' }, () => mock.closeWindow(id)),
  /* 单窗口定位/缩放：后端优先 CDP（Browser.setWindowBounds）并读回，零 CDP 回退 OS 顶层窗口。
     rect 支持 { left, top, width, height }，x/y 为 left/top 别名。
     后端明确拒绝（404 not_found / 409 window_not_running / 409 cdp_unavailable）原样上抛。 */
  positionWindow: (id, rect) => mutateJson('/windows/' + encodeURIComponent(id) + '/position',
    jsonOpts('POST', rect || {}),
    () => mock.positionWindow(id, rect)),
  /* 批量停止运行中的环境窗口：windowIds 省略或空 = 当前工作空间全部运行中的。 */
  stopAllWindows: (windowIds) => mutateJson('/windows/stop-all',
    jsonOpts('POST', Array.isArray(windowIds) && windowIds.length ? { windowIds } : {}),
    () => mock.stopAllWindows(windowIds)),
  regenerate: (id) => call('/windows/' + id + '/regenerate', { method: 'POST', body: {} },
    () => mock.regenerate(id), 'window'),
  /* 批量创建的请求体必须与「新建窗口」表单**同源**（FINAL-SIGNOFF Q1）。
     以前这里只发 {count,namePrefix,osType}，落到后端 DefaultWindowFingerprint 的
     默认值，而表单自带另一套默认值 → 两条入口产出的环境不一致。
     现在开始 batchCreateBody 把整份默认模型并进去，两条路走同一份常量
     （assets/window-defaults.js），差异只剩用户在这个弹窗里真正选的东西。 */
  batchCreate: (p) => call('/windows/batch-create',
    { method: 'POST', body: bodyFor('window', Object.assign({}, batchCreateBody(p), { name: p.namePrefix })) },
    () => mock.batchCreate(p), 'windowList'),
  /* args：core 回 {core:[...], compat:[...], explain:[...]}，mock 回裸数组。
     UI 的弹窗只要一串参数，这里挑 core 那套。 */
  windowArgs: (id) => call('/windows/' + id + '/args', {}, () => mock.windowArgs(id), null,
    (d) => (Array.isArray(d) ? d : (d.core || d.compat || []))),
  /* verify：core 的 actual 是扁平 values + rows，UI 弹窗要 navigator/webgl 分组 */
  verify: (id) => call('/windows/' + id + '/verify', {}, () => mock.verify(id), 'verify',
    (v) => Object.assign({}, v, { windowId: id })),

  listProxies: () => call('/proxies', {}, () => mock.listProxies(), 'proxyList'),
  createProxy: (p) => call('/proxies', { method: 'POST', body: bodyFor('proxy', p) },
    () => mock.createProxy(p), 'proxy'),
  updateProxy: (id, p) => call('/proxies/' + id, { method: 'PUT', body: bodyFor('proxy', p) },
    () => mock.updateProxy(id, p), 'proxy'),
  deleteProxy: (id) => call('/proxies/' + id, { method: 'DELETE' }, () => mock.deleteProxy(id)),
  /* importProxies：视图给的是解析后的对象数组；core 收 raw 文本或 {list:[...]} 都行。
     这里发 {list}（core 侧 handleImportProxies 之外的兼容分支见 api.js 底部 fallback）。 */
  /* core 的 /proxies/import 用 DisallowUnknownFields，只能送 {text, defaultScheme} —— 多带一个键就 400。 */
  importProxies: (list) => call('/proxies/import',
    { method: 'POST', body: { text: toProxyText(list) } },
    () => mock.importProxies(list), 'proxyList',
    (d) => (Array.isArray(d) ? d : (Array.isArray(d.imported) ? d.imported : []))),
  checkProxy: (id) => call('/proxies/' + id + '/check', { method: 'POST' }, () => mock.checkProxy(id), 'proxy',
    (p, raw) => {
      // core 回 {ok, proxy, error}；UI 只有"代理对象 + status"。错误信息挂到 lastError 上供 toast 用。
      if (raw && raw.ok === false && raw.error) p.lastError = raw.error;
      return p;
    }),

  listGroups: () => call('/groups', {}, () => mock.listGroups(), 'groupList'),
  createGroup: (name) => call('/groups', { method: 'POST', body: { name } },
    () => mock.createGroup(name), 'group'),

  kernelVersions: () => call('/kernel/versions', {}, () => mock.kernelVersions(), 'kernelList'),

  getSettings: () => call('/settings', {}, () => mock.getSettings(), 'settings'),
  saveSettings: (p) => call('/settings', { method: 'PUT', body: p }, () => mock.saveSettings(p), 'settings'),

  /* 分组改名/排序/删除：后端早就有（PUT/DELETE /groups/{id}），UI 之前只做了新建，
     于是"建错的分组删不掉"，只能去改 store —— 这正是空壳审计里的那 9 条之一。 */
  updateGroup: (id, p) => call('/groups/' + encodeURIComponent(id), { method: 'PUT', body: p },
    () => mock.updateGroup(id, p), 'group'),
  deleteGroup: (id) => call('/groups/' + encodeURIComponent(id), { method: 'DELETE' },
    () => mock.deleteGroup(id)),
  networkState: () => call('/network', {}, () => mock.networkState(), 'network'),
  /* 写路径必须洗成 core 形态：归一后的对象带 relayHost/relayPort/effective 这类派生键，
     core 的 PUT /network 用 DisallowUnknownFields 解码，原样回传会 400（mode 根本存不进去）。 */
  saveNetworkState: (p) => call('/network', { method: 'PUT', body: denormalizeNetwork(p) },
    () => mock.saveNetworkState(denormalizeNetwork(p)), 'network'),

  /* 窗口级导出/导入：直接用裸 fetch（要 blob、要响应头、要发原始字节），不走 call()。 */
  exportWindow: (id, types) => windowArchive.exportWindow(id, types),
  importWindow: (id, buf) => windowArchive.importWindow(id, buf),
  defaultExportTypes: (win) => windowArchive.defaultTypes(win),
  EXPORT_TYPES,

  /* 内核：真下载 + 真校验。mock 下直接报错，不演进度。 */
  kernelDownload: (version, force) => kernelOps.download(version, force),
  kernelDownloadStatus: (jobId) => kernelOps.status(jobId),
  startKernelDownload: (version, force) => kernelOps.download(version, force),
  getKernelDownload: (jobId) => kernelOps.status(jobId),
  kernelIntegrity: () => kernelOps.integrity()
};
Object.assign(api, {
  /* ---- 更新检查 ---- */
  updates: () => realOr('/updates', {}, () => mock.updates()),
  /* POST /updates/check 与 GET /updates 是同一个处理函数：区别只在语义
     （POST = "用户主动点检查"，GET = "页面加载时读现状"）。UI 的按钮走这条，
     这样在日志/审计里能分得清是谁触发的扫描。 */
  updatesCheck: () => realOr('/updates/check', { method: 'POST', body: {} }, () => mock.updates()),

  /* ---- IP 归属地：事件列表 + 立即重检 ----
     两个端点的数据是"每个环境各自的出口历史"，mock 侧没有等价物可言，
     所以降级时返回空列表/明确失败，不编造事件。 */
  riskEvents: (windowId) => realOr('/windows/' + encodeURIComponent(windowId) + '/risk-events', {},
    () => ({ windowId, count: 0, events: [], lastCountry: '', lastExitIp: '', mock: true })),
  riskCheck: (windowId, opts) => realOr('/windows/' + encodeURIComponent(windowId) + '/risk-check', { method: 'POST', body: opts && typeof opts === 'object' ? opts : {} }, () => ({ checked: false, exitIp: '', warning: null, baseline: false, from: '', to: '', country: '', city: '', isp: '', exitTimezone: '', declaredTimezone: '', timezoneMatch: false, declaredLocale: '', localeMatch: false, timezoneManual: false, autoTimezoneFromProxy: true, aligned: false, localeRepaired: false, restartRequired: false, alignNote: '', mock: true, error: '离线演示不做出口探测' }))
});

/* 代理数组 → 粘贴文本（core 的 import 走文本解析，保留一份可读原文更稳） */
function toProxyText(list) {
  return (list || []).map((p) => {
    const scheme = p.protocol || 'http';
    const auth = p.account || p.username ? `${p.account || p.username}:${p.password || ''}@` : '';
    const line = `${scheme}://${auth}${p.host}:${p.port}`;
    return p.remark ? `${line} ${p.remark}` : line;
  }).join('\n');
}

/* ── 窗口级导出 / 导入（裸 fetch：要读 blob、响应头和上传原始字节） ──
 *
 * 契约：
 *   GET  /windows/{id}/export?types=cookies,storage
 *        200 application/gzip；头 X-Whorl-Types / X-Whorl-Skipped / X-Whorl-Note
 *   POST /windows/{id}/import  body=tar.gz 原始字节；200 {ok,types,files,skipped,skippedTypes}
 *
 * mock 模式下直接走 mock 分支（真实 blob + 真实 header，页面不白屏）。
 * 真实模式失败时：mockMode==='off' 往上抛，否则回落 mock 并在 toast 里说明降级。 */

function pickHeader(res, names) {
  for (const n of names) {
    const v = res.headers.get(n);
    if (v) return v;
  }
  return '';
}

async function bareFetch(path, opts = {}) {
  if (!state.baseUrl) throw new Error('未配置 API 地址');
  const res = await fetch(state.baseUrl + path, opts);
  return res;
}

function authHeaders(extra) {
  return Object.assign({ Authorization: 'Bearer ' + state.apiKey }, extra || {});
}

export const windowArchive = {
  EXPORT_TYPES,

  /* 当前窗口的 8 个开关 → 默认勾选集合；窗口不存在时全勾。 */
  defaultTypes(win) {
    if (!win) return EXPORT_TYPES.map((t) => t.name);
    return EXPORT_TYPES.filter((t) => win[t.key] !== false).map((t) => t.name);
  },

  /* 返回 {blob, headers:{types,skipped,note}, filename, mock} */
  async exportWindow(id, types) {
    const list = Array.isArray(types) && types.length
      ? types.filter((n) => EXPORT_TYPES.some((t) => t.name === n))
      : [];
    const qs = list.length ? '?types=' + encodeURIComponent(list.join(',')) : '';

    if (state.mockMode === 'on') {
      const local = await mock.exportWindow(id, list);
      return Object.assign(local, { mock: true });
    }
    try {
      const res = await bareFetch('/windows/' + encodeURIComponent(id) + '/export' + qs, {
        method: 'GET',
        headers: authHeaders({ Accept: 'application/gzip' })
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(`HTTP ${res.status} GET /windows/${id}/export${text ? ' · ' + text.slice(0, 120) : ''}`);
      }
      /* 浏览器默认不暴露自定义头（core 的 CORS 没有 Access-Control-Expose-Headers），
         get() 拿不到时退回空串 —— 文件名再退回 <id>-<ts>.tar.gz，不编。 */
      const cd = pickHeader(res, ['content-disposition']);
      const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(cd || '');
      const blob = await res.blob();
      const headers = {
        types: pickHeader(res, ['x-whorl-types', 'X-Whorl-Types']),
        skipped: pickHeader(res, ['x-whorl-skipped', 'X-Whorl-Skipped']),
        note: pickHeader(res, ['x-whorl-note', 'X-Whorl-Note'])
      };
      const ts = Math.floor(Date.now() / 1000);
      return {
        blob,
        headers,
        filename: (m && m[1]) || `${id}-${ts}.tar.gz`,
        mock: false
      };
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      const local = await mock.exportWindow(id, list);
      return Object.assign(local, { mock: true, degraded: String(err && err.message ? err.message : err) });
    }
  },

  async importWindow(id, arrayBuffer) {
    if (state.mockMode === 'on') {
      const local = await mock.importWindow(id, arrayBuffer);
      return Object.assign(local, { mock: true });
    }
    try {
      const res = await bareFetch('/windows/' + encodeURIComponent(id) + '/import', {
        method: 'POST',
        headers: authHeaders({ 'Content-Type': 'application/gzip' }),
        body: arrayBuffer
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(`HTTP ${res.status} POST /windows/${id}/import${text ? ' · ' + text.slice(0, 120) : ''}`);
      }
      const ct = res.headers.get('content-type') || '';
      const data = ct.includes('json') ? await res.json() : {};
      state.degraded = false;
      state.lastError = null;
      return data;
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      const local = await mock.importWindow(id, arrayBuffer);
      return Object.assign(local, { mock: true, degraded: String(err && err.message ? err.message : err) });
    }
  }
};

/* 内核下载 / 校验：同样走裸 fetch（下载要用 POST 建任务、轮询；integrity 要 POST 强制重算）。 */
export const kernelOps = {
  async download(version, force) {
    if (state.mockMode === 'on') return mock.kernelDownload(version, force);
    const res = await bareFetch('/kernel/download', {
      method: 'POST',
      headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ version, force: Boolean(force) })
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok) throw new Error(`HTTP ${res.status} POST /kernel/download${data && data.error ? ' · ' + data.error : ''}`);
    return data;
  },
  async status(jobId) {
    if (state.mockMode === 'on') return mock.kernelDownloadStatus(jobId);
    const res = await bareFetch('/kernel/download/' + encodeURIComponent(jobId), {
      method: 'GET',
      headers: authHeaders()
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok) throw new Error(`HTTP ${res.status} GET /kernel/download/${jobId}${data && data.error ? ' · ' + data.error : ''}`);
    return data;
  },
  async integrity() {
    if (state.mockMode === 'on') return mock.kernelIntegrity();
    const res = await bareFetch('/kernel/integrity', {
      method: 'POST',
      headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: '{}'
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok && data && data.ok === undefined) {
      throw new Error(`HTTP ${res.status} POST /kernel/integrity${data && data.error ? ' · ' + data.error : ''}`);
    }
    return data;
  }
};

export { seed };

/* ══════════════════════ 扩展市场 / 账号池 / RPA ══════════════════════
 *
 * 这三个域和上面的窗口/代理走同一套写法，但**不用** call()+normalize：
 * 新接口的字段名和 UI 完全一致（小驼峰、毫秒时间戳），再翻译一次只会掉字段。
 * 所以直接 bareFetch + 手写 res.ok 检查，错误对象上挂 status 与后端 error.code，
 * 视图层拿 err.code 做分支、拿 err.message 做 toast。
 *
 * 网络层失败时：mockMode === 'off' 直接抛（视图显示错误态 + 重试），
 * 否则回落 mock 并在结果上打 {mock:true, degraded}。
 */
async function realJson(path, opts = {}) {
  const res = await bareFetch(path, opts);
  const ct = res.headers.get('content-type') || '';
  const data = ct.includes('json') ? await res.json().catch(() => null) : null;
  if (!res.ok) {
    const be = data && data.error;
    const msg = (be && be.message) || (data && data.message) || `HTTP ${res.status} ${opts.method || 'GET'} ${path}`;
    const err = new Error(msg);
    err.status = res.status;
    err.code = (be && be.code) || '';
    err.body = data;
    throw err;
  }
  return data === null ? {} : data;
}

function degraded(err) {
  return { mock: true, degraded: String(err && err.message ? err.message : err) };
}

/* mutateJson 是**写操作**的唯一请求入口（ACC-ALL P0-2）。
 *
 * 与 realJson 的区别只有一条，但它是整个 P0 的根：
 *
 *   **后端已经答复了（err.status 存在）就绝不再回落 mock。**
 *
 * 旧写法是 `try { realJson } catch { mock }`，于是后端 400「扩展包不合法」
 * 被 catch 吃掉、换成 mock 的成功结果、视图 toast「扩展已上传」——
 * 用户以为装上了，磁盘上什么都没有。四类写操作（扩展上传/商店安装、账号建改、
 * 脚本存）全中；同文件里的 extOps.update 等有 mockMode===.off.
 * 保护，说明这是漏改而不是设计。
 *
 * 只有"根本没连上后端"（fetch 抛 TypeError / AbortError，没有 status）才算
 * 可以降级的情况 —— 那时 mock 至少是个诚实的演示，且结果上带 degraded 标记。
 */
async function mutateJson(path, opts, mockFn) {
  if (state.mockMode === 'on') return mockFn();
  try {
    const d = await realJson(path, opts);
    state.degraded = false;
    state.lastError = null;
    return d;
  } catch (err) {
    state.lastError = err;
    if (err && err.status) {
      // 后端明确拒绝：原样上抛，视图 catch 里弹 error toast。
      throw err;
    }
    if (state.mockMode === 'off') throw err;
    state.degraded = true;
    return Object.assign({}, await mockFn(), degraded(err));
  }
}

/* J(body) 只产出**请求头**；body 必须由调用方放在 opts.body 上。
 *
 * 之前这里把 body 一起塞进了 headers 对象（`{..., body: JSON.stringify(x)}`），
 * 于是 fetch 会把 `body` 当成一个**自定义请求头**发给后端 →
 * 浏览器预检（OPTIONS）要求服务端在 Access-Control-Allow-Headers 里声明 `body`，
 * 而服务端只声明了 Authorization/Content-Type/X-Workspace/X-Role →
 * 预检失败、请求被 CORS 拦掉（实测 POST /extensions/{id}/bind 直接 ERR_FAILED）。
 * 更糟的是"写操作失败 → 走 mock 回落"那条旧路会把它盖成一次成功。
 *
 * 现在：J 只管头，body 显式传（jsonOpts(method, body) 一次拿全）。 */
const J = () => Object.assign({ 'Content-Type': 'application/json' }, authHeaders());

/* jsonOpts 是"写 JSON"的完整 opts：头 + 序列化后的 body。 */
const jsonOpts = (method, body) => ({ method, headers: J(), body: JSON.stringify(body === undefined ? {} : body) });

export const extOps = {
  async list(filter) {
    const qs = q(filter);
    if (state.mockMode === 'on') {
      const items = await mock.listExtensions(filter || {});
      return { items, total: items.length, mock: true };
    }
    try {
      const d = await realJson('/extensions' + qs, { method: 'GET', headers: authHeaders() });
      const items = Array.isArray(d) ? d : (d.items || []);
      state.degraded = false;
      state.lastError = null;
      return { items, total: Number(d.total || items.length) };
    } catch (err) {
      if (state.mockMode === 'off') throw err;
      const items = await mock.listExtensions(filter || {});
      return Object.assign({ items, total: items.length }, degraded(err));
    }
  },

  /* multipart：字段名必须是 file，且不能手动设 Content-Type（浏览器要自己带 boundary）。 */
  async upload(file) {
    if (state.mockMode === 'on') {
      const extension = await mock.uploadExtension(file);
      return { ok: true, extension, mock: true };
    }
    const fd = new FormData();
    fd.append('file', file, file && file.name ? file.name : 'extension.zip');
    // 写操作：后端 400（路径穿越 / 坏 manifest / 超限）一律上抛，不回落 mock。
    return mutateJson('/extensions/upload', { method: 'POST', headers: authHeaders(), body: fd },
      () => mock.uploadExtension(file).then((extension) => ({ ok: true, extension })));
  },

  /* 绑定 / 解绑到环境（写 window.pluginId）。
     与 window-form 的插件勾选是同一份数据的两个入口：那边是"给环境挑插件"，
     这边是"给插件挑环境"。后端 PUT /extensions/{id}/bind|unbind 一直有，
     但之前只有 window-form 一个方向，扩展页上看不出这个包被哪个环境用着。 */
  async bind(id, windowId) {
    if (state.mockMode === 'on') return mock.bindExtension(id, windowId);
    return mutateJson('/extensions/' + encodeURIComponent(id) + '/bind',
      jsonOpts('POST', { windowId }),
      () => mock.bindExtension(id, windowId));
  },

  async unbind(id, windowId) {
    if (state.mockMode === 'on') return mock.unbindExtension(id, windowId);
    return mutateJson('/extensions/' + encodeURIComponent(id) + '/unbind',
      jsonOpts('POST', { windowId }),
      () => mock.unbindExtension(id, windowId));
  },

  async installFromWebstore(storeId) {
    if (state.mockMode === 'on') {
      const r = await mock.installExtension(storeId);
      return Object.assign({ ok: true, mock: true }, r);
    }
    // 204/404（下架/区域限制）是后端明确答复，必须原样冒到 toast。
    return mutateJson('/extensions/webstore', jsonOpts('POST', { id: storeId }),
      () => mock.installExtension(storeId).then((r) => Object.assign({ ok: true }, r)));
  },

  async get(id) {
    if (state.mockMode === 'on') return mock.getExtension(id);
    try {
      const d = await realJson('/extensions/' + encodeURIComponent(id), { method: 'GET', headers: authHeaders() });
      state.degraded = false;
      return d.extension || d;
    } catch (err) {
      if (state.mockMode === 'off') throw err;
      state.degraded = true;
      return mock.getExtension(id);
    }
  },

  async update(id, patch) {
    if (state.mockMode === 'on') return mock.updateExtension(id, patch);
    const d = await mutateJson('/extensions/' + encodeURIComponent(id), jsonOpts('PUT', patch),
      () => mock.updateExtension(id, patch));
    return d.extension || d;
  },

  async remove(id) {
    if (state.mockMode === 'on') return mock.deleteExtension(id);
    try {
      const d = await realJson('/extensions/' + encodeURIComponent(id), { method: 'DELETE', headers: authHeaders() });
      state.degraded = false;
      return d;
    } catch (err) {
      if (state.mockMode === 'off') throw err;
      state.degraded = true;
      return mock.deleteExtension(id);
    }
  }
};

/* 单机版固定 default 工作空间；X-Workspace 头仍随请求发出，兼容多空间后端。 */
state.workspace = 'default';
state.role = 'owner';

function workspaceHeaders() {
  return state.workspace ? { 'X-Workspace': state.workspace } : {};
}

/* 真请求封装（更新检查 / IP 风险共用）：不走 call() 的 mock 回落，
   因为这几处 mock 由调用方自己给（见 api.xxx 里的条件分支）。 */
async function rawRequest(path, { method = 'GET', body, headers } = {}) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), TIMEOUT);
  try {
    const res = await fetch(state.baseUrl + path, {
      method,
      headers: Object.assign({
        'Content-Type': 'application/json',
        Authorization: 'Bearer ' + state.apiKey
      }, workspaceHeaders(), headers || {}),
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: ctrl.signal
    });
    clearTimeout(timer);
    const text = await res.text().catch(() => '');
    let data = null;
    try { data = text ? JSON.parse(text) : null; } catch { data = text; }
    if (!res.ok) {
      const err = new Error(`HTTP ${res.status} ${method} ${path}`);
      err.status = res.status;
      err.body = data;
      err.code = data && data.error ? data.error.code : '';
      err.message = data && data.error ? data.error.message : err.message;
      throw err;
    }
    return data;
  } finally {
    clearTimeout(timer);
  }
}
