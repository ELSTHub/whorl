/* api-mock.ts — 离线内存数据库与 mock 分支实现（逻辑 1:1 对齐 api.js mock 对象）。 */

import * as seed from './mock';
import type {
  ApiKeyInfo, DeleteWindowResult, ExtensionModel, ExportBundleOptions, ExportBundleResult, ImportBundleOptions, ImportBundleResult, PositionRect, PositionResult, ProxyModel, SimilarityReport, StopAllResult, TrashListResponse, TrashPurgeResult, TrashRestoreResult, WindowModel, WindowTemplate
} from './types';
import { EXPORT_TYPES, setApiKey } from './api-core';
import { mockExt } from './api-mock-ext';
export { toProxyText } from './api-mock-ext';
const clone = <T,>(v: T): T => structuredClone(v);
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const nowIso = () => new Date().toISOString();

export const db = {
  windows: clone(seed.windows) as WindowModel[],
  trashedWindows: [] as WindowModel[],
  proxies: clone(seed.proxies),
  groups: clone(seed.groups),
  kernels: clone(seed.kernels),
  settings: clone(seed.settings),
  apiKey: clone(seed.apiKey) as ApiKeyInfo,
  networkState: clone(seed.networkState),
  extensions: clone(seed.extensionsList),
  templates: [] as WindowTemplate[]
};

export const trashedWindows = db.trashedWindows;

function setTrashedWindows(next: WindowModel[]): void {
  db.trashedWindows.splice(0, db.trashedWindows.length, ...next);
}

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
  db.groups.forEach((g) => { g.count = db.windows.filter((w) => w.groupId === g.id && !isMockTrashed(w)).length; });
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

const DEFAULT_MOCK_PROFILE_BYTES = 256 * 1024 * 1024;
const mockProfileBytes = (w: { profileBytes?: number }) => Number(w.profileBytes ?? DEFAULT_MOCK_PROFILE_BYTES);
const isMockTrashed = (w: WindowModel) => Number(w.deletedAt || 0) > 0;

function decorateTrash(w: WindowModel): WindowModel {
  return Object.assign({}, clone(w), { profileBytes: mockProfileBytes(w) }, {
    proxy: proxyOf(w),
    group: db.groups.find((g) => g.id === w.groupId) || null
  });
}

function bindWindowProxy(payload: Record<string, unknown>) {
  const { newProxy, ...fields } = payload;
  if (!newProxy) return fields;
  const id = 'p-' + crypto.randomUUID();
  db.proxies.push(Object.assign(mockProxyDefaults(), newProxy, { id }) as ProxyModel);
  return { ...fields, proxyId: id };
}

function mockProxyDefaults() {
  return { exitIp: '', country: '', region: '', city: '', flag: '', timezone: '', latency: 0, status: 'unknown', renewable: true, lastCheckAt: null };
}

function makeMockError(message: string, extra: Record<string, unknown>): Error {
  const err = new Error(message) as Error & Record<string, unknown>;
  Object.assign(err, extra, { mock: true });
  return err;
}

function assertMockPassphrase(passphrase: string): void {
  if (typeof passphrase !== 'string' || [...passphrase].length < 8) {
    throw makeMockError('加密口令至少 8 个字符（400 invalid）', { code: 'invalid', status: 400 });
  }
  if (new TextEncoder().encode(passphrase).length > 1024) {
    throw makeMockError('加密口令过长（400 invalid）', { code: 'invalid', status: 400 });
  }
}

function applyTemplateToMockWindow(w: Record<string, unknown>, tpl: WindowTemplate): void {
  const keepKeys = new Set(['id', 'seq', 'name', 'seed', 'proxyId', 'remark', 'status', 'createdAt', 'lastOpenAt']);
  for (const [k, v] of Object.entries(tpl)) {
    if (keepKeys.has(k) || k === 'id' || k === 'createdAt' || k === 'updatedAt' || k === 'description' || k === 'fromWindowId') continue;
    if (v === undefined || v === null || v === '') continue;
    if ((k === 'windowWidth' || k === 'windowHeight' || k === 'deviceCpu' || k === 'deviceMemory') && typeof v === 'number' && v <= 0) continue;
    w[k] = clone(v);
  }
  if (w.hideMediaDevices || (Array.isArray(w.allowedLocalFonts) && (w.allowedLocalFonts as string[]).length > 0)) {
    w.fingerprintNoise = false;
    if (w.hideMediaDevices) w.screenPreset = null;
  }
}

let templateCounter = 0;
const nextMockSeed = () => Math.floor(100000 + Math.random() * 89999999);

function validateMockTemplate(t: WindowTemplate): void {
  const name = String(t.name || '').trim();
  if (!name) throw makeMockError('模板 name 不能为空', { status: 400, code: 'invalid' });
  if ([...name].length > 80) throw makeMockError('模板 name 最长 80 个字符', { status: 400, code: 'invalid' });
  if (t.osType && !['windows', 'macos', 'linux'].includes(t.osType)) {
    throw makeMockError('osType 必须是 windows|macos|linux', { status: 400, code: 'invalid' });
  }
  if (t.webRtc && !['webRtcProxy', 'webRtcDisabled', 'webRtcReal'].includes(t.webRtc)) {
    throw makeMockError('webRtc 取值非法', { status: 400, code: 'invalid' });
  }
}

const TEMPLATE_FIELDS = [
  'osType', 'coreType', 'brand', 'screenPreset', 'windowWidth', 'windowHeight', 'deviceCpu', 'deviceMemory',
  'languageView', 'timezone', 'autoTimezoneFromProxy', 'webRtc', 'fingerprintNoise', 'location', 'linkEngine',
  'startupUrl', 'groupId', 'headless', 'hostGpu', 'hideMediaDevices', 'allowedLocalFonts'
] as const;

function templateFromWindow(name: string, description: string, w: WindowModel): WindowTemplate {
  const tpl: WindowTemplate = { id: '', name, description };
  const src = w as unknown as Record<string, unknown>;
  for (const k of TEMPLATE_FIELDS) {
    const v = src[k];
    if (v !== undefined) (tpl as unknown as Record<string, unknown>)[k] = clone(v);
  }
  return tpl;
}

const mockCore = {
  async health() {
    await wait(40);
    return { status: 'ok', version: '0.1.0-mock', kernel: 'chrome 131.0.6778.86', uptime: 8412 };
  },
  async listWindows() {
    await wait(120);
    recomputeGroups();
    return db.windows
      .filter((w) => !isMockTrashed(w) && (w.workspaceId || 'default') === activeWorkspace)
      .slice()
      .sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (a.seq || 0) - (b.seq || 0))
      .map(decorate);
  },
  async getWindow(id: string) {
    await wait(60);
    const w = db.windows.find((x) => x.id === id && !isMockTrashed(x));
    return w ? decorate(w) : null;
  },
  async createWindow(payload: Record<string, unknown>) {
    await wait(160);
    seqCounter += 1;
    const tplId = String(payload.templateId || '').trim();
    const tpl = tplId ? db.templates.find((t) => t.id === tplId) : undefined;
    if (tplId && !tpl) throw makeMockError(`模板不存在: ${tplId}`, { status: 404, code: 'not_found' });
    const w = Object.assign({
      id: 'w' + seqCounter, seq: seqCounter, status: 'stopped', lastOpenAt: null,
      osType: 'windows', osVersion: 'Windows 11 23H2', coreVersion: '131.0.6778.86',
      coreType: 'chrome', userAgent: seed.windows[0].userAgent,
      webGlFirm: 'Google Inc. (NVIDIA)',
      webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
      deviceCpu: 12, deviceMemory: 16, maxTouchPoints: 'maxTouchPointsOff', webRtc: 'webRtcProxy',
      proxyId: '', groupId: 'g1', remark: '', pluginId: []
    }, bindWindowProxy(payload));
    const rec = w as unknown as Record<string, unknown>;
    if (tpl) {
      applyTemplateToMockWindow(rec, tpl);
      rec.seed = nextMockSeed();
      if (!payload.name && !tpl.name) rec.name = '窗口 ' + seqCounter;
    } else if (rec.seed === undefined || rec.seed === '') {
      rec.seed = nextMockSeed();
    }
    db.windows.push(w as unknown as (typeof db.windows)[number]);
    recomputeGroups();
    return decorate(db.windows[db.windows.length - 1]);
  },
  async updateWindow(id: string, payload: Record<string, unknown>) {
    await wait(140);
    if (Array.isArray(payload.orderedIds)) {
      const ids = payload.orderedIds as string[];
      let next = 0;
      ids.forEach((oid) => {
        const w = db.windows.find((x) => x.id === oid);
        if (w) {
          next += 1;
          w.seq = next;
          if (oid === id && typeof payload.pinned === 'boolean') w.pinned = payload.pinned;
        }
      });
      db.windows
        .filter((x) => !ids.includes(x.id))
        .sort((a, b) => (a.seq || 0) - (b.seq || 0))
        .forEach((w) => { next += 1; w.seq = next; });
      const first = db.windows.find((x) => x.id === ids[0]) || db.windows[0];
      return first ? decorate(first) : null;
    }
    const i = db.windows.findIndex((x) => x.id === id);
    if (i < 0) throw new Error('environment not found: ' + id);
    db.windows[i] = Object.assign({}, db.windows[i], bindWindowProxy(payload)) as (typeof db.windows)[number];
    recomputeGroups();
    return decorate(db.windows[i]);
  },
  async deleteWindow(id: string, opts?: { permanent?: boolean }): Promise<DeleteWindowResult> {
    await wait(100);
    const permanent = Boolean(opts?.permanent);
    const listIdx = db.windows.findIndex((x) => x.id === id);
    const trashIdx = db.trashedWindows.findIndex((x) => x.id === id);
    const existing = listIdx >= 0 ? db.windows[listIdx] : trashIdx >= 0 ? db.trashedWindows[trashIdx] : undefined;
    if (!existing) throw makeMockError('environment not found: ' + id, { status: 404, code: 'not_found' });

    if (!permanent && !isMockTrashed(existing)) {
      const ts = Date.now();
      const trashed: WindowModel = {
        ...existing, deletedAt: ts, updatedAt: new Date(ts).toISOString(), status: 'stopped', running: false
      };
      if (listIdx >= 0) db.windows[listIdx] = trashed;
      setTrashedWindows([trashed, ...db.trashedWindows.filter((x) => x.id !== id)]);
      recomputeGroups();
      return {
        deleted: id, trashed: true, deletedAt: ts, profileBytes: mockProfileBytes(existing),
        profileRemoved: false, archived: ''
      };
    }

    const profileBytes = mockProfileBytes(existing);
    db.windows = db.windows.filter((x) => x.id !== id);
    setTrashedWindows(db.trashedWindows.filter((x) => x.id !== id));
    recomputeGroups();
    return {
      deleted: id, trashed: false, archived: 'mock/archives/' + id + '.whorl',
      profileRemoved: true, profileBytes
    };
  },
  async listTrash(query?: string): Promise<TrashListResponse> {
    await wait(60);
    const needle = String(query || '').trim().toLowerCase();
    const all = db.trashedWindows
      .filter((w) => (w.workspaceId || 'default') === activeWorkspace)
      .slice()
      .sort((a, b) => Number(b.deletedAt || 0) - Number(a.deletedAt || 0));
    const totalBytes = all.reduce((sum, w) => sum + mockProfileBytes(w), 0);
    const filtered = needle
      ? all.filter((w) => {
          const p = proxyOf(w);
          return `${w.name} ${w.remark || ''} ${p?.host || ''} ${p?.port || ''} ${p?.protocol || ''}`
            .toLowerCase().includes(needle);
        })
      : all;
    return { items: filtered.map(decorateTrash), total: all.length, totalBytes };
  },
  async restoreTrash(ids: string[]): Promise<TrashRestoreResult> {
    await wait(80);
    const wanted = new Set(Array.isArray(ids) ? ids : []);
    const restored: WindowModel[] = [];
    const restoredIds: string[] = [];
    const keep: WindowModel[] = [];
    for (const w of db.trashedWindows) {
      if (wanted.has(w.id)) {
        const next: WindowModel = { ...w, deletedAt: 0, updatedAt: nowIso(), status: 'stopped', running: false };
        delete next.profileBytes;
        const i = db.windows.findIndex((x) => x.id === w.id);
        if (i >= 0) db.windows[i] = next;
        else db.windows.push(next);
        restored.push(decorate(next));
        restoredIds.push(w.id);
      } else {
        keep.push(w);
      }
    }
    setTrashedWindows(keep);
    recomputeGroups();
    return { restored, restoredIds, failed: [], count: restoredIds.length };
  },
  async purgeTrash(ids: string[]): Promise<TrashPurgeResult> {
    await wait(100);
    const wanted = new Set(Array.isArray(ids) ? ids : []);
    const victims = db.trashedWindows.filter((w) => wanted.has(w.id));
    const purgedIds = victims.map((w) => w.id);
    const freedBytes = victims.reduce((sum, w) => sum + mockProfileBytes(w), 0);
    setTrashedWindows(db.trashedWindows.filter((w) => !wanted.has(w.id)));
    db.windows = db.windows.filter((w) => !isMockTrashed(w) || !wanted.has(w.id));
    recomputeGroups();
    return { purgedIds, freedBytes, failed: [], count: purgedIds.length };
  },
  async emptyTrash(): Promise<TrashPurgeResult> {
    await wait(120);
    const purgedIds = db.trashedWindows.map((w) => w.id);
    const freedBytes = db.trashedWindows.reduce((sum, w) => sum + mockProfileBytes(w), 0);
    setTrashedWindows([]);
    db.windows = db.windows.filter((w) => !isMockTrashed(w));
    recomputeGroups();
    return { purgedIds, freedBytes, failed: [], count: purgedIds.length };
  },
  async openWindow(id: string) {
    await wait(420);
    const w = db.windows.find((x) => x.id === id && !isMockTrashed(x));
    if (!w) throw new Error('environment not found: ' + id);
    w.status = 'running';
    w.lastOpenAt = nowIso();
    return { pid: 20480 + Math.floor(Math.random() * 900), port: 9200 + Math.floor(Math.random() * 90), cdp: 'ws://127.0.0.1:' + (9200 + Math.floor(Math.random() * 90)) + '/devtools/browser' };
  },
  async closeWindow(id: string) {
    await wait(220);
    const w = db.windows.find((x) => x.id === id && !isMockTrashed(x));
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
    (w as unknown as Record<string, unknown>).seed = nextMockSeed();
    w.webGlRandomSwitch = true;
    w.userAgent = w.osType === 'macos' ? seed.windows[1].userAgent : seed.windows[0].userAgent;
    return decorate(w);
  },
  async batchCreate({ count, namePrefix, osType, templateId }: { count: number; namePrefix: string; osType?: string; templateId?: string }) {
    await wait(600);
    const tpl = templateId ? db.templates.find((t) => t.id === templateId) : undefined;
    if (templateId && !tpl) throw makeMockError(`模板不存在: ${templateId}`, { status: 404, code: 'not_found' });
    const out = [];
    for (let i = 0; i < count; i += 1) {
      seqCounter += 1;
      const w = Object.assign({}, seed.windows[0], {
        id: 'w' + seqCounter, seq: seqCounter, name: `${namePrefix || '窗口'}-${String(seqCounter).padStart(2, '0')}`,
        status: 'stopped' as const, lastOpenAt: null, osType: osType || tpl?.osType || 'windows',
        userAgent: (osType || tpl?.osType) === 'macos' ? seed.windows[1].userAgent : seed.windows[0].userAgent,
        webGlFirm: (osType || tpl?.osType) === 'macos' ? 'Apple Inc.' : 'Google Inc. (NVIDIA)',
        webGlVersion: (osType || tpl?.osType) === 'macos' ? 'Apple M2' : 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
        proxyId: ''
      }) as unknown as Record<string, unknown>;
      if (tpl) applyTemplateToMockWindow(w, tpl);
      w.seed = nextMockSeed();
      db.windows.push(w as unknown as (typeof db.windows)[number]);
      out.push(decorate(db.windows[db.windows.length - 1]));
    }
    recomputeGroups();
    return out;
  },
  async getWindowSimilarity(opts?: { threshold?: number; groupId?: string; ids?: string[] | string }): Promise<SimilarityReport> {
    await wait(60);
    const threshold = opts?.threshold ?? 0.85;
    if (!Number.isFinite(threshold) || threshold <= 0 || threshold > 1) {
      throw makeMockError('threshold 必须是 (0, 1] 区间内的有限数值', { status: 400, code: 'bad_request' });
    }
    const ids = opts?.ids
      ? (Array.isArray(opts.ids) ? opts.ids : opts.ids.split(',').map((s) => s.trim()).filter(Boolean))
      : null;
    const list = db.windows
      .filter((w) => !opts?.groupId || w.groupId === opts.groupId)
      .filter((w) => !ids || ids.includes(w.id));
    const highRiskPairs: SimilarityReport['highRiskPairs'] = [];
    let maxSimilarity = 0;
    for (let i = 0; i < list.length; i += 1) {
      for (let j = i + 1; j < list.length; j += 1) {
        const a = list[i] as unknown as Record<string, unknown>;
        const b = list[j] as unknown as Record<string, unknown>;
        const sa = Number(a.seed || 0);
        const sameSeed = sa !== 0 && sa === Number(b.seed || 0);
        const sharedAxes: string[] = [];
        if (sameSeed) {
          sharedAxes.push('seed');
        } else {
          if ((a.screenPreset || '') === (b.screenPreset || '') && (a.screenPreset || a.windowWidth)) sharedAxes.push('screen');
          if ((a.deviceCpu || 8) === (b.deviceCpu || 8) && (a.deviceMemory || 8) === (b.deviceMemory || 8)) sharedAxes.push('cpuMemory');
          if ((a.timezone || '') === (b.timezone || '') && (a.languageView || '') === (b.languageView || '')) sharedAxes.push('timezoneLocale');
          if ((a.windowWidth || 1280) === (b.windowWidth || 1280) && (a.windowHeight || 800) === (b.windowHeight || 800)) sharedAxes.push('windowSize');
          if ((a.webRtc || 'webRtcProxy') === (b.webRtc || 'webRtcProxy')) sharedAxes.push('webRtc');
          if ((a.osType || 'windows') === (b.osType || 'windows')) sharedAxes.push('platform');
          if ((a.webGlVersion || '') && a.webGlVersion === b.webGlVersion) sharedAxes.push('gpu');
        }
        const weights: Record<string, number> = { seed: 1, platform: 10, gpu: 25, screen: 20, cpuMemory: 15, timezoneLocale: 15, windowSize: 10, webRtc: 5 };
        const sum = sameSeed ? 100 : sharedAxes.reduce((acc, ax) => acc + (weights[ax] || 0), 0);
        const score = sameSeed ? 1 : sum / 100;
        if (score > maxSimilarity) maxSimilarity = score;
        if (sameSeed || score >= threshold) {
          highRiskPairs.push({
            windowA: list[i].id,
            windowB: list[j].id,
            windowAName: list[i].name,
            windowBName: list[j].name,
            score,
            sameSeed,
            sharedAxes
          });
        }
      }
    }
    return {
      totalWindows: list.length,
      checkedPairs: (list.length * (list.length - 1)) / 2,
      threshold,
      highRiskPairs,
      maxSimilarity
    };
  },
  async listTemplates(): Promise<{ items: WindowTemplate[]; total: number }> {
    await wait(50);
    const items = db.templates.map((t) => clone(t));
    return { items, total: items.length };
  },
  async createTemplate(body: Partial<WindowTemplate>): Promise<WindowTemplate> {
    await wait(80);
    let tpl: WindowTemplate;
    if (body.fromWindowId) {
      const src = db.windows.find((w) => w.id === body.fromWindowId);
      if (!src) throw makeMockError(`窗口不存在: ${body.fromWindowId}`, { status: 404, code: 'not_found' });
      tpl = templateFromWindow(String(body.name || src.name || '窗口模板'), String(body.description ?? ''), src as unknown as WindowModel);
    } else {
      tpl = { id: '', name: String(body.name || ''), description: String(body.description ?? '') };
      for (const k of TEMPLATE_FIELDS) {
        const v = (body as Record<string, unknown>)[k];
        if (v !== undefined) (tpl as unknown as Record<string, unknown>)[k] = clone(v);
      }
      tpl.osType = tpl.osType || 'windows';
      tpl.coreType = tpl.coreType || 'chrome';
      tpl.webRtc = tpl.webRtc || 'webRtcProxy';
    }
    tpl.name = tpl.name.trim();
    validateMockTemplate(tpl);
    templateCounter += 1;
    const now = Date.now();
    const saved: WindowTemplate = Object.assign({}, tpl, {
      id: `tpl_${Math.random().toString(16).slice(2, 8)}${templateCounter}`,
      createdAt: now,
      updatedAt: now
    });
    db.templates.push(saved);
    return clone(saved);
  },
  async updateTemplate(id: string, body: Partial<WindowTemplate>): Promise<WindowTemplate> {
    await wait(60);
    const idx = db.templates.findIndex((t) => t.id === id);
    if (idx < 0) throw makeMockError(`模板不存在: ${id}`, { status: 404, code: 'not_found' });
    const cur = db.templates[idx];
    const next: WindowTemplate = Object.assign({}, cur);
    for (const k of [...TEMPLATE_FIELDS, 'name', 'description'] as const) {
      if ((body as Record<string, unknown>)[k] !== undefined) {
        (next as unknown as Record<string, unknown>)[k] = clone((body as Record<string, unknown>)[k]);
      }
    }
    next.name = String(next.name || '').trim();
    validateMockTemplate(next);
    next.updatedAt = Date.now();
    db.templates[idx] = next;
    return clone(next);
  },
  async deleteTemplate(id: string): Promise<{ deleted: string }> {
    await wait(50);
    const idx = db.templates.findIndex((t) => t.id === id);
    if (idx < 0) throw makeMockError(`模板不存在: ${id}`, { status: 404, code: 'not_found' });
    db.templates.splice(idx, 1);
    return { deleted: id };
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
    db.trashedWindows.forEach((w) => { if (w.proxyId === id) w.proxyId = ''; });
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
  async importLocalExtension(path: string) {
    await wait(100);
    const clean = (path || '').trim();
    const seg = clean.split(/[\\/]/).filter(Boolean).pop() || 'local-ext';
    const item: Record<string, unknown> = {
      id: 'local_' + Math.random().toString(16).slice(2, 10),
      name: seg,
      version: '1.0.0',
      description: '',
      manifestVersion: 3,
      path: 'mock/extensions/' + seg,
      originPath: clean,
      source: 'local',
      enabled: true,
      sizeBytes: 102400,
      createdAt: Date.now()
    };
    db.extensions.push(item as unknown as (typeof db.extensions)[number]);
    return item as unknown as ExtensionModel;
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
  async exportWindowBundle(id: string, opts: ExportBundleOptions): Promise<ExportBundleResult> {
    await wait(180);
    assertMockPassphrase(opts.passphrase);
    const w = db.windows.find((x) => x.id === id);
    if (!w) throw makeMockError('environment not found: ' + id, { code: 'not_found' });
    const portable = EXPORT_TYPES.filter((t) => t.portable !== false);
    const want = opts.types
      ? opts.types.filter((n) => portable.some((t) => t.name === n))
      : portable.filter((t) => (w as unknown as Record<string, unknown>)[t.key] !== false).map((t) => t.name);
    const skippedNames = portable.map((t) => t.name).filter((n) => !want.includes(n));
    const includeProxy = opts.includeProxy !== false && Boolean(w.proxyId);
    const magic = new TextEncoder().encode('WHORLBDL');
    const bytes = new Uint8Array(magic.length + 32);
    bytes.set(magic, 0);
    const d = new Date();
    const p = (n: number) => String(n).padStart(2, '0');
    const stamp = `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
    return {
      blob: new Blob([bytes.buffer as ArrayBuffer], { type: 'application/octet-stream' }),
      headers: {
        format: 'whorl-bundle',
        types: want.join(','),
        skipped: skippedNames.join(','),
        cookies: want.includes('cookies') ? '12' : '0',
        hasProxy: includeProxy ? 'true' : 'false',
        note: 'mock 模式：这是 .whorl 占位字节，不是真实加密归档'
      },
      filename: `${id}-${stamp}.whorl`
    };
  },
  async importWindowBundle(opts: ImportBundleOptions): Promise<ImportBundleResult> {
    await wait(240);
    assertMockPassphrase(opts.passphrase);
    if (opts.targetWindowId) {
      const target = db.windows.find((x) => x.id === opts.targetWindowId);
      if (!target) throw makeMockError('目标环境不存在: ' + opts.targetWindowId, { code: 'not_found' });
      if (target.status === 'running') throw makeMockError('目标环境正在运行，请先关闭（409 already_running）', { code: 'already_running', status: 409 });
    }
    const size = opts.file && opts.file.size ? opts.file.size : 0;
    if (!size) throw makeMockError('文件为空，没有可导入的字节', { code: 'invalid_bundle' });
    const baseName = (opts.filename || (opts.file instanceof File ? opts.file.name : '') || '导入环境').replace(/\.whorl$/i, '') || '导入环境';
    const payload: Record<string, unknown> = {
      name: (opts.newName || baseName).slice(0, 80),
      cookieSyncSwitch: true, bookSyncSwitch: true, historySyncSwitch: true, labelSyncSwitch: true,
      dbSyncSwitch: true, storageSyncSwitch: true, sessionSyncSwitch: true
    };
    const proxy = db.proxies[0];
    if (opts.includeProxy !== false && proxy) payload.proxyId = proxy.id;
    const target = opts.targetWindowId
      ? decorate(db.windows.find((x) => x.id === opts.targetWindowId)!)
      : await mockCore.createWindow(payload);
    const types: Record<string, number> = {};
    EXPORT_TYPES.filter((t) => t.portable !== false).forEach((t) => { types[t.name] = 1; });
    const skippedReasons: Record<string, string> = { passwords: '受系统加密保护，不支持跨机导入' };
    const result: ImportBundleResult = {
      ok: true,
      window: target as unknown as WindowModel,
      windowId: target.id,
      created: !opts.targetWindowId,
      proxyBound: Boolean(opts.includeProxy !== false && proxy),
      proxyCreated: false,
      cookies: { total: 14, imported: 12, expired: 1, failed: 1, errors: ['mock: 1 条 Cookie 写入被拒绝'] },
      types,
      files: 12,
      skipped: 1,
      skippedReasons,
      bytes: size,
      warnings: ['mock 演示数据：非真实内核恢复结果'],
      mock: true
    };
    return result;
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
  async kernelRemove() {
    await wait(60);
    return { ok: true, removed: ['aliasmode-chromium-159.0.8154.34'], freedBytes: 180_000_000 };
  },
  async getApiKey(): Promise<ApiKeyInfo> {
    return clone(db.apiKey);
  },
  async resetApiKey(): Promise<ApiKeyInfo> {
    const bytes = new Uint8Array(24);
    crypto.getRandomValues(bytes);
    const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
    const next: ApiKeyInfo = {
      value: `whorl_${hex}`,
      createdAt: nowIso(),
      lastUsedAt: null
    };
    db.apiKey = next;
    db.settings.apiKey = next.value;
    setApiKey(next.value);
    return clone(next);
  },
};

export const mock = Object.assign({}, mockCore, mockExt);
