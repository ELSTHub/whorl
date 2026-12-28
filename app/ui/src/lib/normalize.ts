/* normalize.ts — 后端契约 ↔ 前端视图模型 双向适配层（100% 无损迁移自 normalize.js）。
   只对真实后端响应做翻译；mock 返回值直接穿过。 */

import type { GroupModel, NetworkState, ProxyModel, WindowModel } from './types';

type Dict = Record<string, any>;

const STATUS_FROM_CORE: Record<string, string> = {
  idle: 'stopped', stopped: 'stopped', running: 'running', starting: 'running', error: 'error'
};
const STATUS_TO_CORE: Record<string, string> = {
  stopped: 'idle', idle: 'idle', running: 'running', error: 'error'
};

export function statusFromCore(s: unknown): string {
  if (!s) return 'stopped';
  return STATUS_FROM_CORE[String(s)] || 'stopped';
}

export function statusToCore(s: unknown): string | undefined {
  if (!s) return undefined;
  return STATUS_TO_CORE[String(s)];
}

function toIso(v: unknown): string | null {
  if (v === null || v === undefined || v === '') return null;
  if (typeof v === 'string') return v;
  if (typeof v === 'number') {
    if (v <= 0) return null;
    return new Date(v < 1e11 ? v * 1000 : v).toISOString();
  }
  return null;
}

const WINDOW_TIME_KEYS = ['createdAt', 'updatedAt', 'lastOpenAt'];
const PROXY_TIME_KEYS = ['createdAt', 'updatedAt', 'lastCheckAt'];

function fixTimes(obj: Dict, keys: string[]): Dict {
  keys.forEach((k) => { if (k in obj) obj[k] = toIso(obj[k]); });
  return obj;
}

export function unwrapList(data: unknown, altKey?: string): any[] {
  if (Array.isArray(data)) return data;
  if (!data || typeof data !== 'object') return [];
  const d = data as Dict;
  if (Array.isArray(d.items)) return d.items;
  if (altKey && Array.isArray(d[altKey])) return d[altKey];
  return [];
}

function normProxy<T>(p: T): T {
  if (!p || typeof p !== 'object') return p;
  const raw = p as Dict;
  const out: Dict = Object.assign({}, raw);
  if (!out.account && out.username) out.account = out.username;
  if (!out.username && out.account) out.username = out.account;
  out.password = '';
  if (!out.maskedPassword) out.maskedPassword = raw.hasPassword || out.account ? '••••••' : '';
  if (out.latency === undefined || out.latency === null) out.latency = Number(out.latencyMs || 0);
  if (!out.status) out.status = out.lastCheckOk ? 'ok' : out.lastCheckAt ? 'error' : 'unknown';
  if (!out.renewable) out.renewable = false;
  return fixTimes(out, PROXY_TIME_KEYS) as T;
}

function normGroup<T>(g: T): T {
  if (!g || typeof g !== 'object') return g;
  const out: Dict = Object.assign({}, g);
  if (typeof out.count !== 'number') out.count = 0;
  return out as T;
}

interface ProxyIndex { proxies: Map<string, ProxyModel>; groups: Map<string, GroupModel> }

function normWindow(w: unknown, idx?: ProxyIndex): Dict {
  if (!w || typeof w !== 'object') return w as Dict;
  const out: Dict = Object.assign({}, w);
  out.status = statusFromCore(out.status);
  if (!out.proxy && out.proxyId && idx?.proxies) out.proxy = idx.proxies.get(out.proxyId) || null;
  if (out.proxy) out.proxy = normProxy(out.proxy);
  if (out.proxy === undefined) out.proxy = null;
  if (!out.group && out.groupId && idx?.groups) out.group = idx.groups.get(out.groupId) || null;
  if (out.group) out.group = normGroup(out.group);
  if (out.group === undefined) out.group = null;
  if (out.running === true) out.status = 'running';
  if (!Array.isArray(out.pluginId)) out.pluginId = [];
  out.profileMode = String(out.profileMode || '').trim().toLowerCase() === 'daily' ? 'daily' : 'stealth';
  fixTimes(out, WINDOW_TIME_KEYS);
  if (out.risk && typeof out.risk === 'object') {
    const r: Dict = Object.assign({}, out.risk);
    r.count = Number(r.count) || 0;
    if (r.last && typeof r.last === 'object') {
      const l: Dict = Object.assign({}, r.last);
      if ('at' in l) l.at = toIso(l.at);
      r.last = l;
    }
    out.risk = r;
  }
  return out;
}

function normKernel(k: unknown): Dict {
  if (!k || typeof k !== 'object') return k as Dict;
  const out: Dict = Object.assign({}, k);
  if (!out.coreType) out.coreType = out.type || 'chrome';
  if (out.size === undefined || out.size === null) {
    out.size = out.sizeBytes ? Math.round((out.sizeBytes / 1048576) * 10) / 10 : 0;
  } else out.size = Math.round(Number(out.size) * 10) / 10;
  if (!out.status) out.status = out.installed ? 'installed' : 'available';
  if (!['installed', 'available', 'repair'].includes(out.status)) out.status = 'available';
  if (out.minMajor === undefined) out.minMajor = out.minKernelMajor || 0;
  if (!out.publishedAt) out.publishedAt = '';
  return out;
}

const SETTINGS_DEFAULTS: Dict = {
  theme: 'dark', ipCheckService: 'https://ip-api.com/json', cacheDir: '', cleanCycle: 7,
  diskLimit: 40, memoryLimit: 3072, autoStart: false, language: 'zh-CN',
  shortcut: 'Ctrl+Shift+O', headless: true, startPort: 9300, defaultOsType: 'windows', defaultCore: 'chrome'
};

function normSettings(d: unknown): Dict {
  const out: Dict = Object.assign({}, (d as Dict) || {});
  if (out.lockProxyFingerprint !== false) out.lockProxyFingerprint = true;
  Object.entries(SETTINGS_DEFAULTS).forEach(([k, v]) => {
    if (out[k] === undefined || out[k] === null || out[k] === '') {
      if (k === 'autoStart' || k === 'headless') {
        if (out[k] === undefined || out[k] === null) out[k] = v;
      } else out[k] = v;
    }
  });
  return out;
}

function normNetwork(d: unknown): Dict {
  const out: Dict = Object.assign({ mode: 'system' }, (d as Dict) || {});
  if (!['direct', 'system', 'relay'].includes(out.mode)) out.mode = 'system';
  if (out.relay && typeof out.relay === 'object') {
    out.relayHost = out.relay.host || '';
    out.relayPort = out.relay.port || 0;
    out.relayProtocol = out.relay.protocol || 'socks5';
    out.relay = out.relay.id || '';
  } else if (typeof out.relay !== 'string') {
    out.relay = '';
  }
  if (out.effective && typeof out.effective === 'object') {
    const e: Dict = Object.assign({}, out.effective);
    if (e.relay && typeof e.relay === 'object') {
      e.relayHost = e.relay.host || '';
      e.relayPort = e.relay.port || 0;
      e.relayProtocol = e.relayProtocol || e.relay.protocol || 'socks5';
      e.relay = e.relay.id || '';
    }
    if (!Array.isArray(e.warnings)) e.warnings = e.warnings ? [String(e.warnings)] : [];
    if (!Array.isArray(e.args)) e.args = e.args ? [String(e.args)] : [];
    out.effective = e;
  }
  return out;
}

function normVerify(d: unknown, windowModel?: Partial<WindowModel>): Dict {
  if (!d || typeof d !== 'object') return d as Dict;
  const raw = d as Dict;
  const out: Dict = Object.assign({}, raw);
  const v: Dict = (raw.actual && raw.actual.values) || raw.values || {};
  const num = (x: unknown) => (x === null || x === undefined ? 0 : Number(x));
  const rows = Array.isArray(raw.rows) ? raw.rows : [];
  let langs: unknown = v.languages;
  if (typeof langs === 'string') {
    try { langs = JSON.parse(langs); } catch { langs = langs ? [langs] : []; }
  }
  if (!Array.isArray(langs)) langs = [];
  out.navigator = {
    userAgent: v.userAgent || '', platform: v.platform || '',
    hardwareConcurrency: num(v.hardwareConcurrency), deviceMemory: num(v.deviceMemory),
    maxTouchPoints: num(v.maxTouchPoints), languages: langs, webdriver: v.webdriver
  };
  out.webgl = { vendor: v.gpuVendor || '', renderer: v.gpuRenderer || '' };
  out.timezone = v.timezone || '';
  out.locale = v.locale || '';
  out.webrtc = v.webrtc || v.webRtc || (windowModel ? windowModel.webRtc : '') || '';
  out.screen = {
    width: num(v.screenWidth), height: num(v.screenHeight),
    availHeight: num(v.availHeight), devicePixelRatio: num(v.devicePixelRatio)
  };
  out.checkedAt = new Date().toISOString();
  out.rows = rows.map((r: Dict) => ({
    field: r.field,
    expected: String(r.expected === undefined ? '' : r.expected),
    actual: String(r.actual === undefined ? '' : r.actual),
    pass: Boolean(r.pass), hard: Boolean(r.hard), note: r.note || ''
  }));
  out.fail = typeof raw.fail === 'number' ? raw.fail : out.rows.filter((r: Dict) => !r.pass).length;
  out.total = typeof raw.total === 'number' ? raw.total : out.rows.length;
  return out;
}

export const index: {
  proxies: Map<string, ProxyModel>;
  groups: Map<string, GroupModel>;
  reset: () => void;
  putProxies: (list?: ProxyModel[] | null) => void;
  putGroups: (list?: GroupModel[] | null) => void;
} = {
  proxies: new Map(),
  groups: new Map(),
  reset() { this.proxies.clear(); this.groups.clear(); },
  putProxies(list) { (list || []).forEach((p) => { if (p && p.id) this.proxies.set(p.id, p); }); },
  putGroups(list) { (list || []).forEach((g) => { if (g && g.id) this.groups.set(g.id, g); }); }
};

export function normalize(which: string, data: any): any {
  if (data === null || data === undefined) return data;
  switch (which) {
    case 'windowList': return unwrapList(data).map((w) => normWindow(w, index));
    case 'window': return normWindow(data.item || data.window || data, index);
    case 'proxyList': {
      const list = unwrapList(data).map(normProxy);
      index.putProxies(list);
      return list;
    }
    case 'proxy': return normProxy(data.proxy || data.item || data);
    case 'groupList': {
      const list = unwrapList(data).map(normGroup);
      index.putGroups(list);
      return list;
    }
    case 'group': return normGroup(data.group || data.item || data);
    case 'kernelList': return unwrapList(data, 'versions').map(normKernel);
    case 'settings': return normSettings(data.settings || data);
    case 'network': return normNetwork(data.network || data);
    case 'verify': return normVerify(data);
    case 'health':
    default: return data;
  }
}

const WINDOW_READONLY = ['proxy', 'group', 'running', 'port', 'risk', 'cdpWindowId', 'userAgentManual'];

export function denormalizeWindow<T extends object>(body: T): Record<string, unknown>;
export function denormalizeWindow<T>(body: T): T;
export function denormalizeWindow(body: unknown): unknown {
  if (!body || typeof body !== 'object') return body;
  const out: Dict = {};
  Object.entries(body as Dict).forEach(([k, v]) => {
    if (WINDOW_READONLY.includes(k)) return;
    if (k === 'newProxy') {
      out[k] = denormalizeProxy(v);
      return;
    }
    if (k === 'status') {
      const mapped = statusToCore(v);
      if (mapped && mapped !== 'idle') out.status = mapped;
      return;
    }
    if (WINDOW_TIME_KEYS.includes(k)) return;
    if (k === 'deviceMemory') {
      const n = Number(v) || 8;
      out.deviceMemory = n >= 8 ? 8 : n >= 4 ? 4 : n >= 2 ? 2 : 1;
      return;
    }
    if (k === 'brand' || k === 'brandVersion') {
      const b = (body as Dict).brand;
      if (!String(b || '').trim() || !String(v || '').trim()) return;
      out[k] = String(v).trim();
      return;
    }
    if (k === 'storageQuota' || k === 'taskbarHeight') {
      const n = Math.round(Number(v));
      if (!Number.isFinite(n)) return;
      out[k] = Math.max(0, n);
      return;
    }
    if (k === 'latitude' || k === 'longitude') {
      const n = Number(v);
      if (!Number.isFinite(n)) return;
      out[k] = k === 'latitude' ? Math.max(-90, Math.min(90, n)) : Math.max(-180, Math.min(180, n));
      return;
    }
    if (k === 'maxTouchPoints' && typeof v === 'string') {
      out.maxTouchPoints = v === 'maxTouchPointsOff' ? 0 : Number(v) || 0;
      return;
    }
    out[k] = v;
  });
  return out;
}

export function denormalizeProxy(body: unknown): unknown {
  if (!body || typeof body !== 'object') return body;
  const src = body as Dict;
  const out: Dict = {};
  const blocked = new Set([
    'account', 'raw', 'maskedPassword', 'status', 'latency', 'latencyMs', 'flag', 'renewable',
    'exitIp', 'country', 'region', 'city', 'timezone', 'lastCheckAt', 'lastCheckOk', 'lastError', 'isp', 'hasPassword'
  ]);
  Object.entries(src).forEach(([k, v]) => {
    if (blocked.has(k)) return;
    if (k === 'password' && !v) return;
    out[k] = v;
  });
  if (src.account !== undefined && out.username === undefined) out.username = src.account;
  return out;
}

export function denormalizeNetwork(body?: unknown, prev?: unknown): Record<string, unknown> {
  const b = (body || {}) as Dict;
  const p = (prev || null) as Dict | null;
  const out: Dict = { mode: ['direct', 'system', 'relay'].includes(b.mode) ? b.mode : 'system' };
  const id = typeof b.relay === 'string' ? b.relay : (b.relay && b.relay.id) || '';
  if (id) {
    const relay: Dict = { id };
    const same = !p || !p.relay || p.relay === id;
    if (same && typeof b.relay === 'object' && b.relay) {
      if (b.relay.host) relay.host = b.relay.host;
      if (b.relay.port) relay.port = Number(b.relay.port) || 0;
      if (b.relay.protocol) relay.protocol = b.relay.protocol;
    } else if (same && b.relayHost) {
      relay.host = b.relayHost;
      if (b.relayPort) relay.port = Number(b.relayPort) || 0;
      if (b.relayProtocol) relay.protocol = b.relayProtocol;
    }
    out.relay = relay;
  }
  return out;
}

export type NormalizedNetwork = NetworkState & { relay?: string | { id?: string } };
export type NormalizedProxy = ProxyModel;
export type NormalizedGroup = GroupModel;
export type NormalizedWindow = WindowModel;
