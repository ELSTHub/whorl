/* api.ts — 统一 API 门面（100% 保留原 api.js 导出与 api.* 全部方法，并补充 api.extensions 集合与超时/AbortSignal 支持）。 */

import * as seed from './mock';
import {
  EXPORT_TYPES, authHeaders, bareFetch, call, deleteWindowPath, degraded, emitApiState, jsonOpts, makeHttpError,
  mutateJson, q, realJson, realOr, setApiKey, setBaseUrl, setMockMode, state, subscribeApiState, initHostConnection, isMock, trashListPath
} from './api-core';
import { shellKind } from './host';
import { denormalizeNetwork, denormalizeProxy, denormalizeWindow, normalize } from './normalize';
import { batchCreateBody } from './window-defaults';
import { mock, toProxyText } from './api-mock';
import type {
  ApiKeyInfo, DeleteWindowResult, ExportBundleOptions, ExportBundleResult, ExtensionFilter, ExtensionModel, ImportBundleOptions, ImportBundleResult,
  KernelDownloadJob, PositionRect, RiskCheckResult, RiskEventsResult, SimilarityReport, TrashListResponse, TrashPurgeResult,
  TrashRestoreResult, WindowFilter, WindowModel, WindowTemplate
} from './types';

export {
  state, setBaseUrl, setApiKey, setMockMode, initHostConnection, isMock, subscribeApiState, EXPORT_TYPES, seed
};

type BodyKind = 'window' | 'proxy' | 'none';

export interface SimilarityQuery {
  threshold?: number;
  groupId?: string;
  ids?: string[] | string;
}

export interface BatchCreateInput {
  count: number;
  namePrefix: string;
  osType?: string;
  templateId?: string;
  [key: string]: unknown;
}

function extraBatchOverrides(p: BatchCreateInput): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(p)) {
    if (k === 'count' || k === 'namePrefix' || k === 'templateId' || v === undefined) continue;
    out[k] = v;
  }
  return out;
}

function bodyFor(kind: BodyKind, p: unknown): unknown {
  if (kind === 'window') return denormalizeWindow(p);
  if (kind === 'proxy') return denormalizeProxy(p);
  return p;
}

function pickHeader(res: Response, name: string): string | undefined {
  return res.headers.get(name) || undefined;
}

const isHttpAnswered = (err: unknown): err is { status: number } =>
  Boolean(err && typeof (err as { status?: unknown }).status === 'number');

function bundleTs(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

function parseDispositionFilename(cd: string | null): string {
  if (!cd) return '';
  const star = /filename\*\s*=\s*(?:UTF-8'')?([^;]+)/i.exec(cd);
  const plain = /filename\s*=\s*"([^"]*)"|filename\s*=\s*([^";]+)/i.exec(cd);
  const raw = (star && star[1]) || (plain && (plain[1] || plain[2])) || '';
  const clean = raw.trim().replace(/^"|"$/g, '');
  try { return decodeURIComponent(clean); } catch { return clean; }
}

async function parseHttpError(res: Response, method: string, path: string): Promise<Error> {
  const text = await res.text().catch(() => '');
  let data: unknown;
  if (text) { try { data = JSON.parse(text); } catch { data = undefined; } }
  const clean = extractJsonError(data);
  return makeHttpError(clean || `HTTP ${res.status} ${method} ${path}${text ? ' · ' + text.slice(0, 240) : ''}`, res.status, data);
}

/** 解包后端错误响应（{ error: { message, code } } / { error: string } / { message: string }），绝不拼出 [object Object]。 */
function extractJsonError(data: unknown): string {
  if (!data) return '';
  if (typeof data === 'string') return data.trim();
  if (typeof data !== 'object') return '';
  const rec = data as Record<string, unknown>;
  const rawErr = rec.error;
  if (typeof rawErr === 'string' && rawErr.trim()) return rawErr.trim();
  if (rawErr && typeof rawErr === 'object') {
    const nested = (rawErr as Record<string, unknown>).message;
    if (typeof nested === 'string' && nested.trim()) return nested.trim();
  }
  if (typeof rec.message === 'string' && rec.message.trim()) return rec.message.trim();
  return '';
}

async function kernelHttpError(res: Response, fallbackLabel: string): Promise<Error> {
  const text = await res.text().catch(() => '');
  let data: unknown = {};
  if (text) { try { data = JSON.parse(text); } catch { data = undefined; } }
  const msg = extractJsonError(data) || (text.trim() ? text.trim().slice(0, 200) : `HTTP ${res.status} ${fallbackLabel}`);
  return makeHttpError(msg || `HTTP ${res.status} ${fallbackLabel}`, res.status, data);
}

export const windowArchive = {
  EXPORT_TYPES,
  defaultTypes(win?: Record<string, unknown> | null): string[] {
    const portable = EXPORT_TYPES.filter((t) => t.portable !== false);
    if (!win) return portable.map((t) => t.name);
    return portable.filter((t) => win[t.key] !== false).map((t) => t.name);
  },

  async exportWindowBundle(id: string, opts: ExportBundleOptions, signal?: AbortSignal | null): Promise<ExportBundleResult> {
    if (state.mockMode === 'on') return Object.assign(await mock.exportWindowBundle(id, opts), { mock: true });
    const body: Record<string, unknown> = { passphrase: opts.passphrase, includeProxy: opts.includeProxy !== false };
    if (opts.types) body.types = opts.types;
    try {
      const res = await bareFetch(`/windows/${encodeURIComponent(id)}/bundle/export`, {
        method: 'POST',
        headers: authHeaders({ 'Content-Type': 'application/json', Accept: 'application/octet-stream' }),
        body: JSON.stringify(body),
        signal: signal || undefined,
        timeoutMs: 120_000
      });
      if (!res.ok) throw await parseHttpError(res, 'POST', `/windows/${encodeURIComponent(id)}/bundle/export`);
      const blob = await res.blob();
      const headers = {
        format: pickHeader(res, 'x-whorl-format'),
        types: pickHeader(res, 'x-whorl-types'),
        skipped: pickHeader(res, 'x-whorl-skipped'),
        cookies: pickHeader(res, 'x-whorl-cookies'),
        hasProxy: pickHeader(res, 'x-whorl-has-proxy'),
        note: pickHeader(res, 'x-whorl-note')
      };
      const filename = parseDispositionFilename(res.headers.get('content-disposition')) || `${id}-${bundleTs()}.whorl`;
      state.degraded = false;
      state.lastError = null;
      emitApiState();
      return { blob, headers, filename, mock: false };
    } catch (err) {
      state.lastError = err;
      if (!isHttpAnswered(err) && state.mockMode === 'auto') state.degraded = true;
      emitApiState();
      throw err;
    }
  },

  async importWindowBundle(opts: ImportBundleOptions, signal?: AbortSignal | null): Promise<ImportBundleResult> {
    if (state.mockMode === 'on') return Object.assign(await mock.importWindowBundle(opts), { mock: true });
    const fd = new FormData();
    const fallbackName = opts.filename || (opts.file instanceof File && opts.file.name ? opts.file.name : 'bundle.whorl');
    fd.append('file', opts.file, fallbackName);
    fd.append('passphrase', opts.passphrase);
    if (opts.targetWindowId) fd.append('targetWindowId', opts.targetWindowId);
    if (opts.newName) fd.append('newName', opts.newName);
    fd.append('includeProxy', opts.includeProxy !== false ? 'true' : 'false');
    if (opts.restoreConfig !== undefined) fd.append('restoreConfig', opts.restoreConfig ? 'true' : 'false');
    try {
      const res = await bareFetch('/windows/bundle/import', {
        method: 'POST',
        headers: authHeaders(),
        body: fd,
        signal: signal || undefined,
        timeoutMs: 180_000
      });
      if (!res.ok) throw await parseHttpError(res, 'POST', '/windows/bundle/import');
      const data = await res.json();
      state.degraded = false;
      state.lastError = null;
      emitApiState();
      return data as ImportBundleResult;
    } catch (err) {
      state.lastError = err;
      if (!isHttpAnswered(err) && state.mockMode === 'auto') state.degraded = true;
      emitApiState();
      throw err;
    }
  }
};

export const kernelOps = {
  async download(version: string, force?: boolean, signal?: AbortSignal | null, activate?: boolean) {
    if (state.mockMode === 'on') return mock.kernelDownload(version, force);
    const res = await bareFetch('/kernel/download', {
      method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ version, force: Boolean(force), ...(activate === undefined ? {} : { activate }) }), signal: signal || undefined
    });
    if (!res.ok) throw await kernelHttpError(res, `POST /kernel/download`);
    const ct = res.headers.get('content-type') || '';
    return ct.includes('json') ? res.json().catch(() => ({})) : {};
  },
  async cancel(jobId: string) {
    if (state.mockMode === 'on') throw makeHttpError('mock 模式没有真实下载任务', 400, { jobId });
    const res = await bareFetch('/kernel/download/' + encodeURIComponent(jobId) + '/cancel', {
      method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }), body: '{}'
    });
    if (!res.ok) throw await kernelHttpError(res, `POST /kernel/download/${jobId}/cancel`);
    return (await res.json().catch(() => ({}))) as KernelDownloadJob;
  },
  async status(jobId: string, signal?: AbortSignal | null) {
    if (state.mockMode === 'on') return mock.kernelDownloadStatus(jobId);
    const res = await bareFetch('/kernel/download/' + encodeURIComponent(jobId), {
      method: 'GET', headers: authHeaders(), signal: signal || undefined
    });
    if (!res.ok) throw await kernelHttpError(res, `GET /kernel/download/${jobId}`);
    const ct = res.headers.get('content-type') || '';
    return ct.includes('json') ? res.json().catch(() => ({})) : {};
  },
  async integrity(signal?: AbortSignal | null) {
    if (state.mockMode === 'on') return mock.kernelIntegrity();
    const res = await bareFetch('/kernel/integrity', {
      method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: '{}', signal: signal || undefined
    });
    const ct = res.headers.get('content-type') || '';
    const data = ct.includes('json') ? await res.json().catch(() => ({})) : {};
    if (!res.ok) throw makeHttpError(
      extractJsonError(data) || `HTTP ${res.status} POST /kernel/integrity`,
      res.status,
      data
    );
    return data;
  },
  async remove(signal?: AbortSignal | null): Promise<{ ok: boolean; removed?: string[]; freedBytes?: number }> {
    if (state.mockMode === 'on') return mock.kernelRemove();
    const res = await bareFetch('/kernel', {
      method: 'DELETE', headers: authHeaders(), signal: signal || undefined
    });
    if (!res.ok) throw await kernelHttpError(res, 'DELETE /kernel');
    return (await res.json().catch(() => ({ ok: true }))) as { ok: boolean; removed?: string[]; freedBytes?: number };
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
    return mutateJson<{ ok: boolean; extension: ExtensionModel }>(
      '/extensions/upload',
      { method: 'POST', headers: authHeaders(), body: fd, timeoutMs: 30_000 },
      () => mock.uploadExtension(file).then((extension) => ({ ok: true, extension }))
    );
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
  async importLocal(path: string) {
    if (state.mockMode === 'on') return Object.assign({ ok: true, mock: true }, await mock.importLocalExtension(path));
    const d = await mutateJson<{ ok?: boolean; extension: ExtensionModel }>('/extensions/import-local', jsonOpts('POST', { path }),
      () => mock.importLocalExtension(path).then((extension) => ({ ok: true, extension })));
    return d as { ok?: boolean; extension: ExtensionModel };
  },
  async openStoreBrowser(url?: string, windowId?: string) {
    if (state.mockMode === 'on') {
      return windowId
        ? Object.assign({ ok: true, mode: 'window', windowId, mock: true })
        : Object.assign({ ok: true, sessionId: 'mock-store', mock: true });
    }
    return mutateJson<{ ok: boolean; sessionId?: string; mode?: string; windowId?: string }>(
      '/extensions/webstore-open', jsonOpts('POST', { url: url || '', windowId: windowId || '' }),
      () => Promise.resolve({ ok: true, sessionId: 'mock-store' }));
  },
  async pollStoreBrowser(sessionId: string): Promise<{ status: string; extension?: ExtensionModel; storeId?: string; error?: string }> {
    if (state.mockMode === 'on') {
      const r = await mock.installExtension('cjpalhdlnbpafiamejdnhcphjbkeiagm');
      return { status: 'installed', extension: (r as { extension?: ExtensionModel }).extension, storeId: 'cjpalhdlnbpafiamejdnhcphjbkeiagm' };
    }
    return realJson<{ status: 'running' | 'installed' | 'closed'; extension?: ExtensionModel; storeId?: string; error?: string }>(
      '/extensions/webstore-poll', { method: 'POST', ...jsonOpts('POST', { sessionId }), body: JSON.stringify({ sessionId }) }
    );
  },
  async cancelStoreBrowser(sessionId: string) {
    if (state.mockMode === 'on') return { ok: true };
    return realJson<{ ok: boolean }>('/extensions/webstore-cancel', jsonOpts('POST', { sessionId }));
  },
  async installFromWebstore(storeId: string) {
    if (state.mockMode === 'on') return Object.assign({ ok: true, mock: true }, await mock.installExtension(storeId));
    return mutateJson<{ ok: boolean; extension: ExtensionModel }>('/extensions/webstore', jsonOpts('POST', { id: storeId }),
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
    return mutateJson('/extensions/' + encodeURIComponent(id), { method: 'DELETE', headers: authHeaders() },
      () => mock.deleteExtension(id));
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
  importLocalExtension: extOps.importLocal,
  openStoreBrowser: extOps.openStoreBrowser,
  pollStoreBrowser: extOps.pollStoreBrowser,
  cancelStoreBrowser: extOps.cancelStoreBrowser,
  unbindExtension: extOps.unbind
});

function batchCreateRequest(p: BatchCreateInput) {
  // 指定 templateId 时不注入 NEW_WINDOW_DEFAULTS 里的默认尺寸/指纹覆盖项，避免把模板参数盖回默认值。
  const raw = p.templateId
    ? Object.assign({}, { count: p.count, namePrefix: p.namePrefix, name: p.namePrefix }, extraBatchOverrides(p))
    : Object.assign({}, batchCreateBody(p), { name: p.namePrefix });
  return call('/windows/batch-create', { method: 'POST', body: bodyFor('window', raw) },
    () => mock.batchCreate(p), 'windowList');
}

const TRASH_OP_TIMEOUT_MS = 120_000;
const TRASH_BATCH_MAX_TIMEOUT_MS = 600_000;

function trashBatchTimeoutMs(count: number): number {
  return Math.min(TRASH_BATCH_MAX_TIMEOUT_MS, TRASH_OP_TIMEOUT_MS * Math.max(1, count));
}

export const api = {
  health: () => call('/health', {}, () => mock.health(), 'health'),
  getApiKey: async (signal?: AbortSignal | null): Promise<ApiKeyInfo> => {
    const res = await call<ApiKeyInfo>('/apiKey', { signal }, () => mock.getApiKey());
    return res && typeof res.value === 'string' ? res : { value: '' };
  },
  resetApiKey: async (): Promise<ApiKeyInfo> => {
    const res = await mutateJson<ApiKeyInfo>('/apiKey/reset', jsonOpts('POST', {}), () => mock.resetApiKey());
    if (res && typeof res.value === 'string' && res.value.trim()) {
      setApiKey(res.value);
      if (shellKind() === 'tauri') {
        try {
          const { refreshBackendApiKey } = await import('./host');
          await refreshBackendApiKey();
        } catch {
          // 宿主缓存同步失败不阻塞已生效的新 Key
        }
      }
    }
    return res && typeof res.value === 'string' ? res : { value: '' };
  },
  listWindows: (filter?: WindowFilter, signal?: AbortSignal | null) => call('/windows' + q(filter as Record<string, unknown> | undefined), { signal }, () => mock.listWindows(), 'windowList'),
  getWindow: (id: string, signal?: AbortSignal | null) => call('/windows/' + id, { signal }, () => mock.getWindow(id), 'window'),
  createWindow: (p: Record<string, unknown>) => call(p.newProxy ? '/windows/with-proxy' : '/windows', { method: 'POST', body: bodyFor('window', Object.assign({ count: 1 }, p)) },
    () => mock.createWindow(p), 'windowList', (list) => list[0] || null),
  updateWindow: (id: string, p: Record<string, unknown>) => call('/windows/' + id + (p.newProxy ? '/with-proxy' : ''), { method: 'PUT', body: bodyFor('window', p) },
    () => mock.updateWindow(id, p), 'window'),
  deleteWindow: (id: string, opts?: { permanent?: boolean }): Promise<DeleteWindowResult> =>
    mutateJson<DeleteWindowResult>(deleteWindowPath(id, opts), { method: 'DELETE', headers: authHeaders(), timeoutMs: TRASH_OP_TIMEOUT_MS },
      () => mock.deleteWindow(id, opts)),
  listTrash: (query?: string, signal?: AbortSignal | null): Promise<TrashListResponse> =>
    realOr<TrashListResponse>(trashListPath(query), { method: 'GET', signal: signal || undefined },
      () => mock.listTrash(query)).then((d) => {
      const items = Array.isArray(d?.items) ? (normalize('windowList', d.items) as WindowModel[]) : [];
      const fallbackBytes = items.reduce((sum, w) => sum + Number(w.profileBytes || 0), 0);
      return {
        items,
        total: Number(d?.total ?? items.length),
        totalBytes: Number(d?.totalBytes ?? fallbackBytes)
      };
    }),
  restoreTrash: (ids: string[]): Promise<TrashRestoreResult> => {
    const list = Array.isArray(ids) ? ids : [];
    return mutateJson<TrashRestoreResult>('/windows/trash/restore', {
      ...jsonOpts('POST', { ids: list }),
      timeoutMs: trashBatchTimeoutMs(list.length)
    }, () => mock.restoreTrash(list));
  },
  purgeTrash: (ids: string[]): Promise<TrashPurgeResult> => {
    const list = Array.isArray(ids) ? ids : [];
    return mutateJson<TrashPurgeResult>('/windows/trash/purge', {
      ...jsonOpts('POST', { ids: list }),
      timeoutMs: trashBatchTimeoutMs(list.length)
    }, () => mock.purgeTrash(list));
  },
  emptyTrash: (): Promise<TrashPurgeResult> =>
    mutateJson<TrashPurgeResult>('/windows/trash/empty', { ...jsonOpts('POST', {}), timeoutMs: TRASH_BATCH_MAX_TIMEOUT_MS }, () => mock.emptyTrash()),
  openWindow: (id: string, opts?: { ignoreRisk?: boolean; confirmExitChange?: boolean }) =>
    call('/windows/' + id + '/open', { method: 'POST', timeoutMs: 50_000, body: opts || {} }, () => mock.openWindow(id)),
  closeWindow: (id: string) => call('/windows/' + id + '/close', { method: 'POST', timeoutMs: 20_000 }, () => mock.closeWindow(id)),
  positionWindow: (id: string, rect?: PositionRect) => mutateJson('/windows/' + encodeURIComponent(id) + '/position',
    jsonOpts('POST', rect || {}), () => mock.positionWindow(id, rect)),
  stopAllWindows: (windowIds?: string[]) => mutateJson('/windows/stop-all', {
    ...jsonOpts('POST', Array.isArray(windowIds) && windowIds.length ? { windowIds } : {}),
    // 后端逐个关闭，按单窗口关闭的超时时间预留。
    timeoutMs: 20_000 * (windowIds?.length || 1)
  }, () => mock.stopAllWindows(windowIds)),
  regenerate: (id: string) => call('/windows/' + id + '/regenerate', { method: 'POST', body: {} },
    () => mock.regenerate(id), 'window'),
  regenerateWindow: (id: string) => call('/windows/' + id + '/regenerate', { method: 'POST', body: {} },
    () => mock.regenerate(id), 'window'),
  batchCreate: (p: BatchCreateInput) => batchCreateRequest(p),
  batchCreateWindows: (p: BatchCreateInput) => batchCreateRequest(p),

  getWindowSimilarity: (opts?: SimilarityQuery, signal?: AbortSignal | null): Promise<SimilarityReport> => {
    const params: Record<string, unknown> = {};
    if (opts?.threshold !== undefined && opts.threshold !== null) params.threshold = opts.threshold;
    if (opts?.groupId) params.groupId = opts.groupId;
    if (opts?.ids && (Array.isArray(opts.ids) ? opts.ids.length : String(opts.ids).trim())) {
      params.ids = Array.isArray(opts.ids) ? opts.ids.join(',') : opts.ids;
    }
    const query = q(params);
    return realOr<SimilarityReport>(
      '/windows/similarity' + query,
      { method: 'GET', signal: signal || undefined },
      () => mock.getWindowSimilarity(opts)
    );
  },

  listTemplates: async (signal?: AbortSignal | null): Promise<{ items: WindowTemplate[]; total: number }> => {
    const d = await call<{ items?: WindowTemplate[]; total?: number } | WindowTemplate[]>(
      '/templates',
      { method: 'GET', signal },
      () => mock.listTemplates(),
      null
    );
    const items = Array.isArray(d) ? d : (d?.items || []);
    return { items, total: Array.isArray(d) ? items.length : Number(d?.total ?? items.length) };
  },
  createTemplate: (body: Partial<WindowTemplate>): Promise<WindowTemplate> =>
    mutateJson('/templates', jsonOpts('POST', body || {}), () => mock.createTemplate(body || {})),
  updateTemplate: (id: string, body: Partial<WindowTemplate>): Promise<WindowTemplate> =>
    mutateJson('/templates/' + encodeURIComponent(id), jsonOpts('PUT', body || {}),
      () => mock.updateTemplate(id, body || {})),
  deleteTemplate: (id: string): Promise<{ deleted?: string }> =>
    mutateJson('/templates/' + encodeURIComponent(id), { method: 'DELETE', headers: authHeaders() },
      () => mock.deleteTemplate(id)),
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

  exportWindowBundle: windowArchive.exportWindowBundle.bind(windowArchive),
  importWindowBundle: windowArchive.importWindowBundle.bind(windowArchive),
  defaultExportTypes: windowArchive.defaultTypes.bind(windowArchive),
  EXPORT_TYPES,

  kernelDownload: (version: string, force?: boolean, signal?: AbortSignal | null, activate?: boolean) => kernelOps.download(version, force, signal, activate),
  kernelDownloadStatus: (jobId: string, signal?: AbortSignal | null) => kernelOps.status(jobId, signal),
  kernelDownloadCancel: (jobId: string) => kernelOps.cancel(jobId),
  openDataDirOnServer: () => bareFetch('/system/open-data-dir', {
    method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }), body: '{}'
  }).then(async (res) => {
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw makeHttpError(extractJsonError(data) || `HTTP ${res.status} 打开数据目录失败`, res.status, data);
    return data;
  }),
  startKernelDownload: (version: string, force?: boolean, signal?: AbortSignal | null) => kernelOps.download(version, force, signal),
  getKernelDownload: (jobId: string, signal?: AbortSignal | null) => kernelOps.status(jobId, signal),
  kernelIntegrity: (signal?: AbortSignal | null) => kernelOps.integrity(signal),
  removeKernel: (signal?: AbortSignal | null) => kernelOps.remove(signal),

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
