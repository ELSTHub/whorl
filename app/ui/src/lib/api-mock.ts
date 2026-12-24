/* api-mock.ts — 离线内存数据库与 mock 分支实现（逻辑 1:1 对齐 api.js mock 对象）。 */

import * as seed from './mock';
import type { PositionRect, PositionResult, ProxyModel, StopAllResult } from './types';
import { EXPORT_TYPES } from './api-core';
import { mockExt } from './api-mock-ext';
export { toProxyText } from './api-mock-ext';
const clone = <T,>(v: T): T => structuredClone(v);
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const nowIso = () => new Date().toISOString();

export const db = {
  windows: clone(seed.windows),
  proxies: clone(seed.proxies),
  groups: clone(seed.groups),
  kernels: clone(seed.kernels),
  settings: clone(seed.settings),
  apiKey: clone(seed.apiKey),
  networkState: clone(seed.networkState),
  extensions: clone(seed.extensionsList)
};

let seqCounter = db.windows.length;
let activeWorkspace = 'default';

export function setActiveWorkspace(id: string): void {
  activeWorkspace = id || 'default';
}

export function mockEffective(st: { mode?: string } | null | undefined) {
  const mode = (st && st.mode) || 'system';
  if (mode === 'direct') {
    return { mode, proxyServer: '', noProxyServer: '--no-proxy-server', source: 'direct',
      relay: '', relayProtocol: 'socks5', target: '', envKey: '', warnings: [], args: ['--no-proxy-server'] };
  }
  if (mode === 'relay') {
    return { mode, proxyServer: 'socks5://127.0.0.1:39411', noProxyServer: '', source: 'relay-local',
      relay: '', relayHost: '127.0.0.1:18092', relayProtocol: 'socks5', target: 'http://127.0.0.1:7890',
      envKey: '', warnings: [], args: ['--proxy-server=socks5://127.0.0.1:39411'] };
  }
  return { mode: 'system', proxyServer: 'socks5://127.0.0.1:7890', noProxyServer: '',
    source: 'env:ALL_PROXY', relay: '', relayProtocol: 'socks5', target: '', envKey: 'ALL_PROXY',
    warnings: [], args: ['--proxy-server=socks5://127.0.0.1:7890'] };
}

function recomputeGroups(): void {
  db.groups.forEach((g) => { g.count = db.windows.filter((w) => w.groupId === g.id).length; });
}
function proxyOf(w: { proxyId?: string }) {
  return db.proxies.find((p) => p.id === w.proxyId) || null;
}
function decorate(w: (typeof db.windows)[number]) {
  return Object.assign({}, w, {
    proxy: proxyOf(w),
    group: db.groups.find((g) => g.id === w.groupId) || null
  });
}

function mockProxyDefaults() {
  return { exitIp: '', country: '', region: '', city: '', flag: '', timezone: '', latency: 0, status: 'unknown', renewable: true, lastCheckAt: null };
}

function makeMockError(message: string, extra: Record<string, unknown>): Error {
  const err = new Error(message) as Error & Record<string, unknown>;
  Object.assign(err, extra, { mock: true });
  return err;
}

const mockCore = {
  async health() {
    await wait(40);
    return { status: 'ok', version: '0.1.0-mock', kernel: 'chrome 131.0.6778.86', uptime: 8412 };
  },
  async listWindows() {
    await wait(120);
    recomputeGroups();
    return db.windows.filter((w) => (w.workspaceId || 'default') === activeWorkspace).map(decorate);
  },
  async getWindow(id: string) {
    await wait(60);
    const w = db.windows.find((x) => x.id === id);
    return w ? decorate(w) : null;
  },
  async createWindow(payload: Record<string, unknown>) {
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
    db.windows.push(w as unknown as (typeof db.windows)[number]);
    recomputeGroups();
    return decorate(db.windows[db.windows.length - 1]);
  },
  async updateWindow(id: string, payload: Record<string, unknown>) {
    await wait(140);
    const i = db.windows.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('environment not found: ' + id);
    db.windows[i] = Object.assign({}, db.windows[i], payload) as (typeof db.windows)[number];
    recomputeGroups();
    return decorate(db.windows[i]);
  },
  async deleteWindow(id: string) {
    await wait(100);
    db.windows = db.windows.filter((x) => x.id !== id);
    recomputeGroups();
    return { ok: true };
  },
  async openWindow(id: string) {
    await wait(420);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    w.status = 'running';
    w.lastOpenAt = nowIso();
    return { pid: 20480 + Math.floor(Math.random() * 900), port: 9200 + Math.floor(Math.random() * 90), cdp: 'ws://127.0.0.1:' + (9200 + Math.floor(Math.random() * 90)) + '/devtools/browser' };
  },
  async closeWindow(id: string) {
    await wait(220);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    w.status = 'stopped';
    return { ok: true };
  },
  async positionWindow(id: string, rect?: PositionRect): Promise<PositionResult> {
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
  async stopAllWindows(windowIds?: string[]): Promise<StopAllResult> {
    await wait(180);
    const ids = Array.isArray(windowIds) && windowIds.length
      ? windowIds
      : db.windows.filter((w) => w.status === 'running').map((w) => w.id);
    const closed: string[] = [];
    const failed: Array<{ id: string; error: string }> = [];
    for (const id of ids) {
      const w = db.windows.find((x) => x.id === id);
      if (!w) { failed.push({ id, error: '窗口不存在: ' + id }); continue; }
      if (w.status === 'running') { w.status = 'stopped'; closed.push(id); }
    }
    return { ok: true, closed, failed, total: closed.length + failed.length };
  },
  async regenerate(id: string) {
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
  async batchCreate({ count, namePrefix, osType }: { count: number; namePrefix: string; osType?: string }) {
    await wait(600);
    const out = [];
    for (let i = 0; i < count; i += 1) {
      seqCounter += 1;
      const w = Object.assign({}, seed.windows[0], {
        id: 'w' + seqCounter, seq: seqCounter, name: `${namePrefix}-${String(seqCounter).padStart(2, '0')}`,
        status: 'stopped' as const, lastOpenAt: null, osType,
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
  async windowArgs(id: string): Promise<string[]> {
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
  async verify(id: string) {
    await wait(260);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw new Error('environment not found: ' + id);
    return {
      navigator: {
        userAgent: w.userAgent || '', platform: w.osType === 'macos' ? 'MacIntel' : 'Win32',
        hardwareConcurrency: w.deviceCpu || 0, deviceMemory: w.deviceMemory || 0,
        maxTouchPoints: w.maxTouchPoints === 'maxTouchPointsOff' ? 0 : Number(w.maxTouchPoints) || 0,
        languages: [w.languageView || 'en-US']
      },
      webgl: { vendor: w.webGlFirm || 'Google Inc. (NVIDIA)', renderer: w.webGlVersion || 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)' },
      timezone: w.timezone || '', webrtc: w.webRtc || '', checkedAt: nowIso()
    };
  },
  async listProxies() {
    await wait(90);
    return db.proxies.filter((p) => (p.workspaceId || 'default') === activeWorkspace).map((p) => Object.assign({}, p));
  },
  async createProxy(p: Partial<ProxyModel>) {
    await wait(120);
    const item = Object.assign({ id: 'p' + (db.proxies.length + 1) }, mockProxyDefaults(), p);
    db.proxies.push(item as ProxyModel);
    return item;
  },
  async updateProxy(id: string, payload: Partial<ProxyModel>) {
    await wait(100);
    const i = db.proxies.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('proxy not found: ' + id);
    db.proxies[i] = Object.assign({}, db.proxies[i], payload);
    return db.proxies[i];
  },
  async deleteProxy(id: string) {
    await wait(80);
    db.proxies = db.proxies.filter((x) => x.id !== id);
    db.windows.forEach((w) => { if (w.proxyId === id) w.proxyId = ''; });
    return { ok: true };
  },
  async importProxies(list: Array<Partial<ProxyModel>>) {
    await wait(240);
    const added = list.map((p, i) => Object.assign({ id: 'p' + (db.proxies.length + i + 1) }, mockProxyDefaults(), p));
    db.proxies.push(...(added as ProxyModel[]));
    return added;
  },
  async checkProxy(id: string) {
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
    return db.groups.filter((g) => (g.workspaceId || 'default') === activeWorkspace).map((g) => ({ ...g }));
  },
  async createGroup(name: string) {
    await wait(80);
    const g = { id: 'g' + (db.groups.length + 1), name, count: 0 };
    db.groups.push(g);
    return { ...g };
  },
  async bindExtension(id: string, windowId: string) {
    await wait(60);
    const xs = db.extensions.find((x) => x.id === id);
    if (!xs) throw new Error('扩展不存在: ' + id);
    const w = db.windows.find((x) => x.id === windowId);
    if (!w) throw new Error('环境不存在: ' + windowId);
    const list = Array.isArray(w.pluginId) ? w.pluginId : [];
    if (!list.includes(id)) w.pluginId = list.concat(id);
    return { ok: true, windowId, pluginId: w.pluginId };
  },
  async unbindExtension(id: string, windowId: string) {
    await wait(60);
    const w = db.windows.find((x) => x.id === windowId);
    if (!w) throw new Error('环境不存在: ' + windowId);
    w.pluginId = (Array.isArray(w.pluginId) ? w.pluginId : []).filter((x) => x !== id);
    return { ok: true, windowId, pluginId: w.pluginId };
  },
  async updateGroup(id: string, patch?: Record<string, unknown>) {
    await wait(70);
    const g = db.groups.find((x) => x.id === id);
    if (!g) throw new Error('分组不存在: ' + id);
    Object.assign(g, patch || {});
    recomputeGroups();
    return { ...g };
  },
  async deleteGroup(id: string) {
    await wait(70);
    const i = db.groups.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('分组不存在: ' + id);
    const [gone] = db.groups.splice(i, 1);
    db.windows.forEach((w) => { if (w.groupId === id) w.groupId = ''; });
    recomputeGroups();
    return { ok: true, deleted: gone.id };
  },
  async kernelVersions() {
    await wait(90);
    return db.kernels.map((k) => ({ ...k }));
  },
  async getSettings() {
    await wait(50);
    return Object.assign({}, db.settings);
  },
  async saveSettings(payload: Record<string, unknown>) {
    await wait(120);
    db.settings = Object.assign({}, db.settings, payload);
    return Object.assign({}, db.settings);
  },
  async networkState() {
    await wait(40);
    return clone(db.networkState);
  },
  async saveNetworkState(payload: Record<string, unknown>) {
    await wait(80);
    const next: Record<string, unknown> = Object.assign({}, db.networkState, payload);
    if (next.relay && typeof next.relay === 'object') {
      const r = next.relay as { id?: string; host?: string; port?: number };
      db.networkState.relayHost = [r.host, r.port].filter(Boolean).join(':');
      next.relay = r.id || '';
    }
    db.networkState = next as unknown as typeof db.networkState;
    db.networkState.effective = mockEffective(db.networkState as { mode?: string });
    return clone(db.networkState);
  },
  async exportWindow(id: string, types?: string[]) {
    await wait(180);
    const w = db.windows.find((x) => x.id === id) as Record<string, unknown> | undefined;
    const want = Array.isArray(types) && types.length ? types : EXPORT_TYPES.filter((t) => !w || w[t.key] !== false).map((t) => t.name);
    const skipped = EXPORT_TYPES.filter((t) => (w ? w[t.key] === false : false) && !want.includes(t.name)).map((t) => t.name);
    const bytes = new Uint8Array([0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00]);
    return {
      blob: new Blob([bytes], { type: 'application/gzip' }),
      headers: { types: want.join(','), skipped: skipped.join(','), note: 'mock 模式：这是占位字节，不是真实归档' },
      filename: `${id}-${Math.floor(Date.now() / 1000)}.tar.gz`
    };
  },
  async importWindow(_id: string, arrayBuffer: ArrayBuffer) {
    await wait(240);
    const size = arrayBuffer && arrayBuffer.byteLength ? arrayBuffer.byteLength : 0;
    if (!size) throw new Error('文件为空，没有可导入的字节');
    const w = db.windows.find((x) => x.id === _id) as Record<string, unknown> | undefined;
    const kept = EXPORT_TYPES.filter((t) => !w || w[t.key] !== false).map((t) => t.name);
    const types: Record<string, number> = {};
    kept.forEach((n) => { types[n] = 0; });
    return {
      ok: true, types, files: 0, skipped: EXPORT_TYPES.length - kept.length,
      skippedTypes: EXPORT_TYPES.filter((t) => !kept.includes(t.name)).map((t) => t.name), mock: true
    };
  },
  async kernelDownload(_version?: string, _force?: boolean): Promise<never> {
    await wait(80);
    throw makeMockError('mock 模式未联网，不会下载内核', { version: _version });
  },
  async kernelDownloadStatus(_jobId: string): Promise<never> {
    await wait(40);
    throw makeMockError('mock 模式没有真实下载任务', { jobId: _jobId });
  },
  async kernelIntegrity() {
    await wait(60);
    return { ok: false, version: '', path: '', digest: '', expectedDigest: '', chromeSha256: '', files: 0, sizeBytes: 0, checkedAt: nowIso(), elapsedMs: 0, error: 'mock 模式没有真实内核文件，无法校验', mock: true };
  },
};

export const mock = Object.assign({}, mockCore, mockExt);