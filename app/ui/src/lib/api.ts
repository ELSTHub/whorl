/* api.ts — 统一 API 门面（100% 保留原 api.js 导出与 api.* 全部方法，并补充 api.extensions 集合与超时/AbortSignal 支持）。 */

import * as seed from './mock';
import {
  EXPORT_TYPES, J, authHeaders, bareFetch, call, degraded, jsonOpts, makeHttpError,
  mutateJson, q, realJson, realOr, setApiKey, setBaseUrl, setMockMode, state, subscribeApiState, initHostConnection, isMock
} from './api-core';
import { denormalizeNetwork, denormalizeProxy, denormalizeWindow } from './normalize';
import { batchCreateBody } from './window-defaults';
import { mock, toProxyText } from './api-mock';
import type {
  ExtensionFilter, ExtensionModel, ImportWindowResult, PositionRect, RiskCheckResult, RiskEventsResult, WindowFilter
} from './types';

export {
  state, setBaseUrl, setApiKey, setMockMode, initHostConnection, isMock, subscribeApiState, EXPORT_TYPES, seed
};

type BodyKind = 'window' | 'proxy' | 'none';
function bodyFor(kind: BodyKind, p: unknown): unknown {
  if (kind === 'window') return denormalizeWindow(p);
  if (kind === 'proxy') return denormalizeProxy(p);
  return p;
}

function pickHeader(res: Response, names: string[]): string {
  for (const n of names) {
    const v = res.headers.get(n);
    if (v) return v;
  }
  return '';
}

export const windowArchive = {
  EXPORT_TYPES,
  defaultTypes(win?: Record<string, unknown> | null): string[] {
    if (!win) return EXPORT_TYPES.map((t) => t.name);
    return EXPORT_TYPES.filter((t) => win[t.key] !== false).map((t) => t.name);
  },

  async exportWindow(id: string, types?: string[], signal?: AbortSignal | null) {
    const list = Array.isArray(types) && types.length ? types.filter((n) => EXPORT_TYPES.some((t) => t.name === n)) : [];
    const query = list.length ? '?types=' + encodeURIComponent(list.join(',')) : '';
    if (state.mockMode === 'on') {
      const local = await mock.exportWindow(id, list);
      return Object.assign(local, { mock: true });
    }
    try {
      const res = await bareFetch('/windows/' + encodeURIComponent(id) + '/export' + query, {
        method: 'GET', headers: authHeaders({ Accept: 'application/gzip' }), signal: signal || undefined
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw makeHttpError(`HTTP ${res.status} GET /windows/${id}/export${text ? ' · ' + text.slice(0, 120) : ''}`, res.status);
      }
      const cd = pickHeader(res, ['content-disposition']);
      const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(cd || '');
      const blob = await res.blob();
      const headers = {
        types: pickHeader(res, ['x-whorl-types', 'X-Whorl-Types']),
        skipped: pickHeader(res, ['x-whorl-skipped', 'X-Whorl-Skipped']),
        note: pickHeader(res, ['x-whorl-note', 'X-Whorl-Note'])
      };
      const ts = Math.floor(Date.now() / 1000);
      return { blob, headers, filename: (m && m[1]) || `${id}-${ts}.tar.gz`, mock: false };
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      const local = await mock.exportWindow(id, list);
      return Object.assign(local, { mock: true, degraded: String(err instanceof Error ? err.message : err) });
    }
  },

  async importWindow(id: string, arrayBuffer: ArrayBuffer, signal?: AbortSignal | null): Promise<ImportWindowResult> {
    if (state.mockMode === 'on') return Object.assign(await mock.importWindow(id, arrayBuffer), { mock: true });
    try {
      const res = await bareFetch('/windows/' + encodeURIComponent(id) + '/import', {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/gzip' }),
        body: arrayBuffer, signal: signal || undefined
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw makeHttpError(`HTTP ${res.status} POST /windows/${id}/import${text ? ' · ' + text.slice(0, 120) : ''}`, res.status);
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
      return Object.assign(local, { mock: true, degraded: String(err instanceof Error ? err.message : err) });
    }
  }
};

export const kernelOps = {
  async download(version: string, force?: boolean, signal?: AbortSignal | null) {
    if (state.mockMode === 'on') return mock.kernelDownload(version, force);
    const res = await bareFetch('/kernel/download', {
      method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ version, force: Boolean(force) }), signal: signal || undefined
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok) throw new Error(`HTTP ${res.status} POST /kernel/download${data && (data as { error?: string }).error ? ' · ' + (data as { error?: string }).error : ''}`);
    return data;
  },
  async status(jobId: string, signal?: AbortSignal | null) {
    if (state.mockMode === 'on') return mock.kernelDownloadStatus(jobId);
    const res = await bareFetch('/kernel/download/' + encodeURIComponent(jobId), {
      method: 'GET', headers: authHeaders(), signal: signal || undefined
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok) throw new Error(`HTTP ${res.status} GET /kernel/download/${jobId}${data && (data as { error?: string }).error ? ' · ' + (data as { error?: string }).error : ''}`);
    return data;
  },
  async integrity(signal?: AbortSignal | null) {
    if (state.mockMode === 'on') return mock.kernelIntegrity();
    const res = await bareFetch('/kernel/integrity', {
      method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: '{}', signal: signal || undefined
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok && data && (data as { ok?: boolean }).ok === undefined) {
      throw new Error(`HTTP ${res.status} POST /kernel/integrity${data && (data as { error?: string }).error ? ' · ' + (data as { error?: string }).error : ''}`);
    }
    return data;
  }
};

export const extOps = {
  async list(filter?: ExtensionFilter) {
    const query = q(filter as Record<string, unknown> | undefined);
    if (state.mockMode === 'on') {
      const items = await mock.listExtensions(filter || {});
      return { items, total: items.length, mock: true };
    }
    try {
      const d = await realJson<Record<string, unknown> | ExtensionModel[]>('/extensions' + query, { method: 'GET', headers: authHeaders() });
      const items = Array.isArray(d) ? d : ((d.items as ExtensionModel[]) || []);
      state.degraded = false;
      state.lastError = null;
      return { items, total: Array.isArray(d) ? items.length : Number(d.total || items.length) };
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      const items = await mock.listExtensions(filter || {});
      return Object.assign({ items, total: items.length }, degraded(err));
    }
  },
  async upload(file: File) {
    if (state.mockMode === 'on') {
      const extension = await mock.uploadExtension(file);
      return { ok: true, extension, mock: true };
    }
    const fd = new FormData();
    fd.append('file', file, file && file.name ? file.name : 'extension.zip');
    return mutateJson('/extensions/upload', { method: 'POST', headers: authHeaders(), body: fd },
      () => mock.uploadExtension(file).then((extension) => ({ ok: true, extension })));
  },
  async bind(id: string, windowId: string) {
    if (state.mockMode === 'on') return mock.bindExtension(id, windowId);
    return mutateJson('/extensions/' + encodeURIComponent(id) + '/bind',
      jsonOpts('POST', { windowId }), () => mock.bindExtension(id, windowId));
  },
  async unbind(id: string, windowId: string) {
    if (state.mockMode === 'on') return mock.unbindExtension(id, windowId);
    return mutateJson('/extensions/' + encodeURIComponent(id) + '/unbind',
      jsonOpts('POST', { windowId }), () => mock.unbindExtension(id, windowId));
  },
  async installFromWebstore(storeId: string) {
    if (state.mockMode === 'on') return Object.assign({ ok: true, mock: true }, await mock.installExtension(storeId));
    return mutateJson('/extensions/webstore', jsonOpts('POST', { id: storeId }),
      () => mock.installExtension(storeId).then((r) => Object.assign({ ok: true }, r)));
  },
  async get(id: string) {
    if (state.mockMode === 'on') return mock.getExtension(id);
    try {
      const d = await realJson<Record<string, unknown>>('/extensions/' + encodeURIComponent(id), { method: 'GET', headers: authHeaders() });
      state.degraded = false;
      return d.extension || d;
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      state.degraded = true;
      return mock.getExtension(id);
    }
  },
  async update(id: string, patch: Partial<ExtensionModel>) {
    if (state.mockMode === 'on') return mock.updateExtension(id, patch);
    const d = await mutateJson<Record<string, unknown>>('/extensions/' + encodeURIComponent(id), jsonOpts('PUT', patch),
      () => mock.updateExtension(id, patch));
    return d.extension || d;
  },
  async remove(id: string) {
    if (state.mockMode === 'on') return mock.deleteExtension(id);
    try {
      return await realJson('/extensions/' + encodeURIComponent(id), { method: 'DELETE', headers: authHeaders() });
    } catch (err) {
      state.lastError = err;
      if (state.mockMode === 'off') throw err;
      return mock.deleteExtension(id);
    }
  }
};

/* extensions 同时支持 extOps 命名（list/upload/remove）与 api 顶层命名（listExtensions/uploadExtension/deleteExtension）。 */
export const extensionsApi = Object.assign({}, extOps, {
  listExtensions: extOps.list,
  uploadExtension: extOps.upload,
  installExtension: extOps.installFromWebstore,
  installFromStore: extOps.installFromWebstore,
  getExtension: extOps.get,
  updateExtension: extOps.update,
  deleteExtension: extOps.remove,
  bindExtension: extOps.bind,
  unbindExtension: extOps.unbind
});

export const api = {
  health: () => call('/health', {}, () => mock.health(), 'health'),
  listWindows: (filter?: WindowFilter, signal?: AbortSignal | null) => call('/windows' + q(filter as Record<string, unknown> | undefined), { signal }, () => mock.listWindows(), 'windowList'),
  getWindow: (id: string, signal?: AbortSignal | null) => call('/windows/' + id, { signal }, () => mock.getWindow(id), 'window'),
  createWindow: (p: Record<string, unknown>) => call('/windows', { method: 'POST', body: bodyFor('window', Object.assign({ count: 1 }, p)) },
    () => mock.createWindow(p), 'windowList', (list) => list[0] || null),
  updateWindow: (id: string, p: Record<string, unknown>) => call('/windows/' + id, { method: 'PUT', body: bodyFor('window', p) },
    () => mock.updateWindow(id, p), 'window'),
  deleteWindow: (id: string) => call('/windows/' + id, { method: 'DELETE' }, () => mock.deleteWindow(id)),
  openWindow: (id: string) => call('/windows/' + id + '/open', { method: 'POST', timeoutMs: 50_000 }, () => mock.openWindow(id)),
  closeWindow: (id: string) => call('/windows/' + id + '/close', { method: 'POST' }, () => mock.closeWindow(id)),
  positionWindow: (id: string, rect?: PositionRect) => mutateJson('/windows/' + encodeURIComponent(id) + '/position',
    jsonOpts('POST', rect || {}), () => mock.positionWindow(id, rect)),
  stopAllWindows: (windowIds?: string[]) => mutateJson('/windows/stop-all',
    jsonOpts('POST', Array.isArray(windowIds) && windowIds.length ? { windowIds } : {}), () => mock.stopAllWindows(windowIds)),
  regenerate: (id: string) => call('/windows/' + id + '/regenerate', { method: 'POST', body: {} },
    () => mock.regenerate(id), 'window'),
  batchCreate: (p: { count: number; namePrefix: string; osType?: string }) => call('/windows/batch-create',
    { method: 'POST', body: bodyFor('window', Object.assign({}, batchCreateBody(p), { name: p.namePrefix })) },
    () => mock.batchCreate(p), 'windowList'),
  windowArgs: (id: string): Promise<string[]> => call('/windows/' + id + '/args', {}, () => mock.windowArgs(id), null,
    (d) => (Array.isArray(d) ? d : (d.core || d.compat || []))),

  verify: (id: string) => call('/windows/' + id + '/verify', { timeoutMs: 95_000 }, () => mock.verify(id), 'verify',
    (v: Record<string, unknown>) => Object.assign({}, v, { windowId: id })),

  listProxies: (signal?: AbortSignal | null) => call('/proxies', { signal }, () => mock.listProxies(), 'proxyList'),
  createProxy: (p: Record<string, unknown>) => call('/proxies', { method: 'POST', body: bodyFor('proxy', p) },
    () => mock.createProxy(p), 'proxy'),
  updateProxy: (id: string, p: Record<string, unknown>) => call('/proxies/' + id, { method: 'PUT', body: bodyFor('proxy', p) },
    () => mock.updateProxy(id, p), 'proxy'),
  deleteProxy: (id: string) => call('/proxies/' + id, { method: 'DELETE' }, () => mock.deleteProxy(id)),
  importProxies: (list: Array<Record<string, unknown>>) => call('/proxies/import',
    { method: 'POST', body: { text: toProxyText(list) } },
    () => mock.importProxies(list), 'proxyList',
    (d: Record<string, unknown>) => (Array.isArray(d) ? d : (Array.isArray(d?.imported) ? d.imported : []))),
  checkProxy: (id: string) => call('/proxies/' + id + '/check', { method: 'POST', timeoutMs: 45_000 }, () => mock.checkProxy(id), 'proxy',
    (p: Record<string, unknown>, raw: { ok?: boolean; error?: string }) => {
      if (raw && raw.ok === false && raw.error) p.lastError = raw.error;
      return p;
    }),

  listGroups: (signal?: AbortSignal | null) => call('/groups', { signal }, () => mock.listGroups(), 'groupList'),
  createGroup: (name: string) => call('/groups', { method: 'POST', body: { name } }, () => mock.createGroup(name), 'group'),
  updateGroup: (id: string, p: Record<string, unknown>) => call('/groups/' + encodeURIComponent(id), { method: 'PUT', body: p },
    () => mock.updateGroup(id, p), 'group'),
  deleteGroup: (id: string) => call('/groups/' + encodeURIComponent(id), { method: 'DELETE' },
    () => mock.deleteGroup(id)),

  kernelVersions: (signal?: AbortSignal | null) => call('/kernel/versions', { signal }, () => mock.kernelVersions(), 'kernelList'),
  getSettings: (signal?: AbortSignal | null) => call('/settings', { signal }, () => mock.getSettings(), 'settings'),
  saveSettings: (p: Record<string, unknown>) => call('/settings', { method: 'PUT', body: p }, () => mock.saveSettings(p), 'settings'),
  networkState: (signal?: AbortSignal | null) => call('/network', { signal }, () => mock.networkState(), 'network'),
  saveNetworkState: (p: Record<string, unknown>) => call('/network', { method: 'PUT', body: denormalizeNetwork(p) },
    () => mock.saveNetworkState(denormalizeNetwork(p)), 'network'),

  exportWindow: windowArchive.exportWindow.bind(windowArchive),
  importWindow: windowArchive.importWindow.bind(windowArchive),
  defaultExportTypes: windowArchive.defaultTypes.bind(windowArchive),
  EXPORT_TYPES,

  kernelDownload: (version: string, force?: boolean, signal?: AbortSignal | null) => kernelOps.download(version, force, signal),
  kernelDownloadStatus: (jobId: string, signal?: AbortSignal | null) => kernelOps.status(jobId, signal),
  startKernelDownload: (version: string, force?: boolean, signal?: AbortSignal | null) => kernelOps.download(version, force, signal),
  getKernelDownload: (jobId: string, signal?: AbortSignal | null) => kernelOps.status(jobId, signal),
  kernelIntegrity: (signal?: AbortSignal | null) => kernelOps.integrity(signal),

  updates: (signal?: AbortSignal | null) => realOr('/updates', { signal }, () => mock.updates()),
  updatesCheck: (signal?: AbortSignal | null) => realOr('/updates/check', { method: 'POST', body: {}, signal }, () => mock.updates()),

  riskEvents: (windowId: string, signal?: AbortSignal | null): Promise<RiskEventsResult> => realOr('/windows/' + encodeURIComponent(windowId) + '/risk-events', { signal },
    async () => ({ windowId, count: 0, events: [], lastCountry: '', lastExitIp: '', mock: true })),
  riskCheck: (windowId: string, opts?: Record<string, unknown>): Promise<RiskCheckResult> => realOr('/windows/' + encodeURIComponent(windowId) + '/risk-check',
    { method: 'POST', body: opts && typeof opts === 'object' ? opts : {}, timeoutMs: 25_000 },
    async () => ({
      checked: false, exitIp: '', warning: null, baseline: false, from: '', to: '', country: '', city: '', isp: '',
      exitTimezone: '', declaredTimezone: '', timezoneMatch: false, declaredLocale: '', localeMatch: false,
      timezoneManual: false, autoTimezoneFromProxy: true, aligned: false, localeRepaired: false, restartRequired: false,
      alignNote: '', mock: true, error: '离线演示不做出口探测'
    })),

  extensions: extensionsApi,
  listExtensions: (filter?: ExtensionFilter) => extOps.list(filter).then((r) => r.items),
  uploadExtension: async (file: File) => (await extOps.upload(file)).extension,
  updateExtension: extOps.update,
  deleteExtension: extOps.remove,
  installExtension: extOps.installFromWebstore,
  bindExtension: extOps.bind,
  unbindExtension: extOps.unbind
};
