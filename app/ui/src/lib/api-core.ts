/* api-core.ts — API 请求底座：连接状态、query 注入、8s 超时 + AbortSignal、防假成功守卫。 */

import * as seed from './mock';
import { normalize } from './normalize';
import { shellKind, getBackendInfo } from './host';
import type { ApiError, ExportTypeDef, MockMode } from './types';

export const LS_BASE = 'whorl.baseUrl';
export const LS_KEY = 'whorl.apiKey';
export const LS_MOCK = 'whorl.mockPreferred';
export const DEFAULT_BASE = 'http://127.0.0.1:52800';
export const TIMEOUT = 8000;

export interface ApiState {
  baseUrl: string;
  apiKey: string;
  mockMode: MockMode;
  degraded: boolean;
  lastError: unknown;
  backendVersion: string | null;
  workspace: string;
  role: string;
  [key: string]: unknown;
}

function qs(name: string): string | null {
  if (typeof window === 'undefined' || !window.location) return null;
  return new URLSearchParams(window.location.search).get(name);
}

function storageGet(k: string): string | null {
  try { return localStorage.getItem(k); } catch { return null; }
}
function storageSet(k: string, v: string): void {
  try { localStorage.setItem(k, v); } catch { /* 存储不可用忽略 */ }
}
function storageRemove(k: string): void {
  try { localStorage.removeItem(k); } catch { /* ignore */ }
}

const TAURI_CUSTOM_PROTOCOL_RE = /^(?:whorl-api:\/\/|https?:\/\/whorl-api\.localhost(?:\/|$))/i;

function isLoopbackHostname(hostname: string): boolean {
  const h = hostname.toLowerCase();
  return h === '127.0.0.1' || h === 'localhost' || h === '[::1]' || h === '::1';
}

function parseOrigin(raw: string | null | undefined): string | null {
  if (!raw || typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const u = new URL(trimmed);
    if (u.origin && u.origin !== 'null') return u.origin;
    if (u.protocol && u.host) return `${u.protocol}//${u.host}`.toLowerCase();
    return null;
  } catch {
    return null;
  }
}

/** 校验并规范化 Web 模式下的 API base URL：仅允许 http/https 回环地址，拒绝内嵌凭据或 query/hash。 */
export function normalizeWebBaseUrl(raw: string | null | undefined): string | null {
  if (!raw || typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  let u: URL;
  try {
    u = new URL(trimmed);
  } catch {
    return null;
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
  if (u.username || u.password || u.search || u.hash) return null;
  if (!isLoopbackHostname(u.hostname)) return null;
  return `${u.origin}${u.pathname}`.replace(/\/+$/, '');
}

function normalizeBaseUrl(raw: string | null | undefined, opts?: { allowTauriProtocol?: boolean }): string | null {
  if (!raw || typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (shellKind() === 'tauri' || (opts?.allowTauriProtocol && TAURI_CUSTOM_PROTOCOL_RE.test(trimmed))) {
    return trimmed.replace(/\/+$/, '');
  }
  return normalizeWebBaseUrl(trimmed);
}

function isSameOriginAsWindow(candidate: string): boolean {
  if (typeof window === 'undefined' || !window.location) return false;
  const winOrigin = typeof window.location.origin === 'string' && window.location.origin !== 'null'
    ? window.location.origin
    : parseOrigin(window.location.href);
  if (!winOrigin) return false;
  const candOrigin = parseOrigin(candidate);
  return Boolean(candOrigin && candOrigin === winOrigin);
}

function clearStoredApiKey(): void {
  state.apiKey = '';
  storageRemove(LS_KEY);
}

function stripSensitiveQueryParams(): void {
  if (
    typeof window === 'undefined'
    || !window.location
    || typeof window.location.href !== 'string'
    || !window.history
    || typeof window.history.replaceState !== 'function'
  ) {
    return;
  }
  try {
    const url = new URL(window.location.href);
    if (!url.searchParams.has('base') && !url.searchParams.has('key')) return;
    url.searchParams.delete('base');
    url.searchParams.delete('key');
    const next = `${url.pathname}${url.search}${url.hash}`;
    window.history.replaceState(window.history.state, '', next);
  } catch {
    /* 忽略不支持 replaceState 的环境 */
  }
}

const storedBase = shellKind() === 'tauri' ? null : storageGet(LS_BASE);
const webBase = normalizeWebBaseUrl(storedBase);
if (storedBase !== null && !webBase) {
  storageRemove(LS_KEY);
  storageRemove(LS_BASE);
}

export const state: ApiState = {
  baseUrl: shellKind() === 'tauri' ? '' : webBase || DEFAULT_BASE,
  apiKey: shellKind() === 'tauri' || (storedBase !== null && !webBase) ? '' : storageGet(LS_KEY) || seed.apiKey.value,
  mockMode: 'auto',
  degraded: false,
  lastError: null,
  backendVersion: null,
  workspace: 'default',
  role: 'owner'
};

type StateListener = (snapshot: ApiState) => void;
const stateListeners = new Set<StateListener>();

export function subscribeApiState(listener: StateListener): () => void {
  stateListeners.add(listener);
  return () => stateListeners.delete(listener);
}

export function emitApiState(): void {
  stateListeners.forEach((fn) => { try { fn(state); } catch { /* 隔离监听器异常 */ } });
}

/** 解析 ?base=&key=&mock= 注入参数并持久化（模块加载与宿主重注入均可调用）。 */
export function applyQueryParams(): void {
  const forced = qs('mock');
  const qBase = qs('base');
  const qKey = qs('key');
  if (shellKind() !== 'tauri') {
    let baseRejected = false;
    if (qBase) {
      const validated = normalizeWebBaseUrl(qBase);
      const allowed = Boolean(validated && (isSameOriginAsWindow(validated) || qKey));
      if (validated && allowed) {
        const originChanged = parseOrigin(validated) !== parseOrigin(state.baseUrl);
        state.baseUrl = validated;
        storageSet(LS_BASE, state.baseUrl);
        if (originChanged && !qKey) {
          clearStoredApiKey();
        }
      } else {
        baseRejected = true;
      }
    }
    if (qKey && !baseRejected) {
      state.apiKey = qKey;
      storageSet(LS_KEY, qKey);
    }
  }
  if (qBase !== null || qKey !== null) {
    stripSensitiveQueryParams();
  }
  if (forced === '0') {
    state.mockMode = 'off';
    storageSet(LS_MOCK, '0');
  } else if (forced === '1') {
    state.mockMode = 'on';
  } else {
    state.mockMode = storageGet(LS_MOCK) === '0' ? 'off' : 'auto';
  }
}

applyQueryParams();

export function setBaseUrl(v: string): void {
  const next = normalizeBaseUrl(v || DEFAULT_BASE, { allowTauriProtocol: true });
  if (!next) return;
  const originChanged = parseOrigin(next) !== parseOrigin(state.baseUrl);
  state.baseUrl = next;
  if (shellKind() !== 'tauri') {
    storageSet(LS_BASE, state.baseUrl);
  }
  if (originChanged) {
    clearStoredApiKey();
  }
  emitApiState();
}

export function setApiKey(v: string): void {
  state.apiKey = v;
  if (shellKind() !== 'tauri') {
    storageSet(LS_KEY, v);
  }
  emitApiState();
}

export function setMockMode(mode: MockMode): void {
  state.mockMode = mode;
  if (mode === 'off') storageSet(LS_MOCK, '0');
  else storageRemove(LS_MOCK);
  state.degraded = false;
  emitApiState();
}

const HOST_HANDSHAKE_ATTEMPTS = 20;
const HOST_HANDSHAKE_DELAY_MS = 300;

let hostHandshakePromise: Promise<boolean> | null = null;

/** Tauri 壳在握手拿到真实 apiKey 前阻塞真实后端请求，避免 localStorage 旧 key 触发 401 或外泄。 */
export async function waitForHostConnection(): Promise<void> {
  if (shellKind() !== 'tauri') return;
  const ok = await initHostConnection();
  if (!ok) {
    const info = await getBackendInfo();
    throw new Error(info?.error || 'Tauri 宿主连接握手失败，未获取到后端 apiKey');
  }
}

export function initHostConnection(): Promise<boolean> {
  if (shellKind() !== 'tauri') return Promise.resolve(false);
  if (hostHandshakePromise) return hostHandshakePromise;
  hostHandshakePromise = (async () => {
    for (let i = 0; i < HOST_HANDSHAKE_ATTEMPTS; i += 1) {
      let info = null;
      try { info = await getBackendInfo(); } catch { info = null; }
      if (info && info.running && info.baseUrl && info.apiKey) {
        state.baseUrl = info.baseUrl;
        state.apiKey = info.apiKey;
        storageRemove(LS_BASE);
        storageRemove(LS_KEY);
        state.degraded = false;
        state.lastError = null;
        emitApiState();
        return true;
      }
      if (i < HOST_HANDSHAKE_ATTEMPTS - 1) {
        await new Promise((r) => setTimeout(r, HOST_HANDSHAKE_DELAY_MS));
      }
    }
    hostHandshakePromise = null;
    return false;
  })().catch((err) => {
    hostHandshakePromise = null;
    throw err;
  });
  return hostHandshakePromise;
}

export function isMock(): boolean {
  return state.mockMode === 'on' || state.degraded || state.mockMode === 'auto';
}

export const EXPORT_TYPES: ExportTypeDef[] = [
  { name: 'bookmarks', key: 'bookSyncSwitch', label: '书签', portable: true },
  { name: 'history', key: 'historySyncSwitch', label: '历史记录', portable: true },
  { name: 'tabs', key: 'labelSyncSwitch', label: '活动标签', portable: true },
  { name: 'cookies', key: 'cookieSyncSwitch', label: 'Cookie', portable: true },
  { name: 'passwords', key: 'passwordSyncSwitch', label: '密码/表单', portable: false, note: '受系统加密保护，暂不支持跨机明文导出' },
  { name: 'indexeddb', key: 'dbSyncSwitch', label: 'IndexedDB', portable: true },
  { name: 'storage', key: 'storageSyncSwitch', label: 'Local Storage', portable: true },
  { name: 'session', key: 'sessionSyncSwitch', label: 'Session', portable: true }
];

export function workspaceHeaders(): Record<string, string> {
  return state.workspace ? { 'X-Workspace': state.workspace } : {};
}

export function authHeaders(extra?: Record<string, string>): Record<string, string> {
  return Object.assign({ Authorization: 'Bearer ' + state.apiKey }, extra || {});
}

export function makeHttpError(message: string, status: number, body?: unknown): ApiError {
  const err: ApiError = new Error(message);
  err.status = status;
  if (body !== undefined) err.body = body;
  const b = body as { error?: { code?: string; message?: string } } | string | null | undefined;
  if (b && typeof b === 'object' && b.error) {
    if (b.error.code) err.code = b.error.code;
    if (b.error.message) err.message = b.error.message;
  }
  return err;
}

function combineSignal(ctrl: AbortController, external?: AbortSignal | null): () => void {
  if (!external) return () => {};
  if (external.aborted) { ctrl.abort(external.reason); return () => {}; }
  const onAbort = () => ctrl.abort(external.reason);
  external.addEventListener('abort', onAbort, { once: true });
  return () => external.removeEventListener('abort', onAbort);
}

function timeoutError(ms: number): Error {
  const err = new Error(`请求超时（${Math.round(ms / 1000)}s），请稍后重试或检查代理连通性`);
  err.name = 'AbortError';
  return err;
}

export interface RequestOpts {
  method?: string;
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal | null;
  rawBody?: boolean;
  timeoutMs?: number;
}

export async function request<T = any>(path: string, { method = 'GET', body, signal, timeoutMs }: RequestOpts = {}): Promise<T> {
  await waitForHostConnection();
  const limit = timeoutMs && timeoutMs > 0 ? timeoutMs : TIMEOUT;
  let timedOut = false;
  const ctrl = new AbortController();
  const timer = setTimeout(() => { timedOut = true; ctrl.abort(timeoutError(limit)); }, limit);
  const detach = combineSignal(ctrl, signal);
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
    if (!res.ok) {
      const text = await res.text().catch(() => '');
      let data: unknown = undefined;
      if (text) {
        try { data = JSON.parse(text); } catch { data = undefined; }
      }
      throw makeHttpError(`HTTP ${res.status} ${method} ${path}${text ? ' · ' + text.slice(0, 240) : ''}`, res.status, data);
    }
    const ct = res.headers.get('content-type') || '';
    return (ct.includes('json') ? res.json() : res.text()) as Promise<T>;
  } catch (err) {
    if (timedOut) throw timeoutError(limit);
    throw err;
  } finally {
    clearTimeout(timer);
    detach();
  }
}

export async function rawRequest<T = any>(path: string, { method = 'GET', body, headers, signal, timeoutMs }: RequestOpts = {}): Promise<T> {
  await waitForHostConnection();
  const limit = timeoutMs && timeoutMs > 0 ? timeoutMs : TIMEOUT;
  let timedOut = false;
  const ctrl = new AbortController();
  const timer = setTimeout(() => { timedOut = true; ctrl.abort(timeoutError(limit)); }, limit);
  const detach = combineSignal(ctrl, signal);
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
    const text = await res.text().catch(() => '');
    let data: unknown = null;
    try { data = text ? JSON.parse(text) : null; } catch { data = text; }
    if (!res.ok) throw makeHttpError(`HTTP ${res.status} ${method} ${path}`, res.status, data);
    return data as T;
  } catch (err) {
    if (timedOut) throw timeoutError(limit);
    throw err;
  } finally {
    clearTimeout(timer);
    detach();
  }
}

/** 是否走 Tauri 自定义协议（WebView2 在此协议下会丢弃 FormData 内 File/Blob 字节，需预序列化）。 */
export function isTauriCustomProtocol(): boolean {
  return shellKind() === 'tauri' || TAURI_CUSTOM_PROTOCOL_RE.test(state.baseUrl || '');
}

function makeMultipartBoundary(): string {
  const bytes = new Uint8Array(12);
  const c = globalThis.crypto;
  if (c && typeof c.getRandomValues === 'function') {
    c.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  let hex = '';
  for (let i = 0; i < bytes.length; i += 1) hex += bytes[i].toString(16).padStart(2, '0');
  return `----WhorlFormBoundary${hex}`;
}

/** RFC 7578 Content-Disposition 参数转义，防止引号与换行破坏头部。 */
function escapeDispositionParam(v: string): string {
  return String(v).replace(/\r/g, '%0D').replace(/\n/g, '%0A').replace(/"/g, '%22');
}

/** 读取 Blob/File 原始字节：优先 arrayBuffer()，兼容未实现它的 jsdom 环境（FileReader），最后兜底 Response。 */
export function readBlobBytes(blob: Blob): Promise<Uint8Array> {
  if (typeof blob.arrayBuffer === 'function') {
    return blob.arrayBuffer().then((buf) => new Uint8Array(buf));
  }
  if (typeof FileReader !== 'undefined') {
    return new Promise<Uint8Array>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const result = reader.result;
        resolve(result ? new Uint8Array(result as ArrayBuffer) : new Uint8Array(0));
      };
      reader.onerror = () => reject(reader.error || new Error('读取文件失败'));
      reader.onabort = () => reject(reader.error || new DOMException('Aborted', 'AbortError'));
      reader.readAsArrayBuffer(blob);
    });
  }
  return new Response(blob).arrayBuffer().then((buf) => new Uint8Array(buf));
}

/** 将 FormData 按 RFC 7578 序列化为连续字节流，附带完整字节与显式 Content-Type。 */
export async function serializeMultipartFormData(fd: FormData): Promise<{ body: Uint8Array; contentType: string }> {
  const boundary = makeMultipartBoundary();
  const encoder = new TextEncoder();
  const chunks: Uint8Array[] = [];
  for (const [rawName, value] of fd.entries()) {
    const name = escapeDispositionParam(rawName);
    if (typeof value === 'string') {
      chunks.push(encoder.encode(`--${boundary}\r\nContent-Disposition: form-data; name="${name}"\r\n\r\n`));
      chunks.push(encoder.encode(value));
      chunks.push(encoder.encode('\r\n'));
    } else {
      const rawFilename = typeof File !== 'undefined' && value instanceof File && value.name ? value.name : 'blob';
      const filename = escapeDispositionParam(rawFilename);
      const mime = (value.type || 'application/octet-stream').replace(/[\r\n]/g, '') || 'application/octet-stream';
      chunks.push(encoder.encode(
        `--${boundary}\r\nContent-Disposition: form-data; name="${name}"; filename="${filename}"\r\nContent-Type: ${mime}\r\n\r\n`
      ));
      chunks.push(await readBlobBytes(value));
      chunks.push(encoder.encode('\r\n'));
    }
  }
  chunks.push(encoder.encode(`--${boundary}--\r\n`));
  let total = 0;
  for (const c of chunks) total += c.byteLength;
  const body = new Uint8Array(total);
  let offset = 0;
  for (const c of chunks) {
    body.set(c, offset);
    offset += c.byteLength;
  }
  return { body, contentType: `multipart/form-data; boundary=${boundary}` };
}

/** 裸 fetch：统一超时（默认 8s）+ 外部 AbortSignal 透传；仅 Tauri 自定义协议下把 FormData 预序列化为字节流并显式写 Content-Type。 */
export async function bareFetch(path: string, opts: RequestInit & { timeoutMs?: number } = {}): Promise<Response> {
  await waitForHostConnection();
  if (!state.baseUrl) throw new Error('未配置 API 地址');
  const { timeoutMs, ...fetchOpts } = opts;
  const limit = timeoutMs && timeoutMs > 0 ? timeoutMs : TIMEOUT;
  let timedOut = false;
  const headers = new Headers(fetchOpts.headers || undefined);
  const auth = headers.get('Authorization');
  if (auth && /^Bearer(?:\s|$)/i.test(auth)) headers.set('Authorization', 'Bearer ' + state.apiKey);
  const ctrl = new AbortController();
  const timer = setTimeout(() => { timedOut = true; ctrl.abort(timeoutError(limit)); }, limit);
  const detach = combineSignal(ctrl, fetchOpts.signal || null);
  try {
    let body: BodyInit | null | undefined = fetchOpts.body;
    if (body instanceof FormData && isTauriCustomProtocol()) {
      if (fetchOpts.signal?.aborted) {
        throw fetchOpts.signal.reason || new DOMException('Aborted', 'AbortError');
      }
      const serialized = await serializeMultipartFormData(body);
      if (ctrl.signal.aborted) {
        throw timedOut ? timeoutError(limit) : (ctrl.signal.reason || new DOMException('Aborted', 'AbortError'));
      }
      body = serialized.body as BodyInit;
      headers.set('Content-Type', serialized.contentType);
    }
    return await fetch(state.baseUrl + path, Object.assign({}, fetchOpts, { body, headers, signal: ctrl.signal }));
  } catch (err) {
    if (timedOut) throw timeoutError(limit);
    throw err;
  } finally {
    clearTimeout(timer);
    detach();
  }
}

export async function realJson<T = any>(path: string, opts: RequestInit & { timeoutMs?: number } = {}): Promise<T> {
  const res = await bareFetch(path, opts);
  const ct = res.headers.get('content-type') || '';
  const data = ct.includes('json') ? await res.json().catch(() => null) : null;
  if (!res.ok) {
    const be = (data as { error?: { message?: string; code?: string } } | null)?.error;
    const msg = (be && be.message) || (data as { message?: string } | null)?.message || `HTTP ${res.status} ${opts.method || 'GET'} ${path}`;
    throw makeHttpError(msg, res.status, data);
  }
  return (data === null ? {} : data) as T;
}

export const q = (o?: Record<string, unknown> | null): string => {
  const p = new URLSearchParams();
  Object.entries(o || {}).forEach(([k, v]) => { if (v !== undefined && v !== null && v !== '') p.set(k, String(v)); });
  const s = p.toString();
  return s ? '?' + s : '';
};

/** DELETE /windows/{id}（默认压缩 profile 进回收站；permanent=true 直接彻底删除，不写 archives/）。 */
export function deleteWindowPath(id: string, opts?: { permanent?: boolean }): string {
  const base = `/windows/${encodeURIComponent(id)}`;
  return opts?.permanent ? `${base}?permanent=true` : base;
}

/** GET /windows/trash 路径（可选 q 关键字）。 */
export function trashListPath(query?: string): string {
  return '/windows/trash' + q({ q: query && query.trim() ? query.trim() : undefined });
}

export const J = (): Record<string, string> => Object.assign({ 'Content-Type': 'application/json' }, authHeaders());
export const jsonOpts = (method: string, body: unknown, signal?: AbortSignal | null): RequestInit => ({
  method, headers: J(), body: JSON.stringify(body === undefined ? {} : body), signal: signal || undefined
});

export function degraded(err: unknown): { mock: true; degraded: string } {
  return { mock: true, degraded: String(err instanceof Error ? err.message : err) };
}

const isHttpAnswered = (err: unknown): err is ApiError =>
  Boolean(err && typeof (err as ApiError).status === 'number');

/** 只有读取请求允许在网络不可达时自动降级。 */
export async function call<T = any>(
  path: string,
  opts: RequestOpts,
  mockFn: () => Promise<any>,
  shape?: string | null,
  transform?: (data: any, raw: any) => any
): Promise<T> {
  if (state.mockMode === 'on') {
    state.degraded = true;
    emitApiState();
    return mockFn();
  }
  try {
    const raw = await request(path, opts);
    state.degraded = false;
    state.lastError = null;
    const data = shape ? normalize(shape, raw) : raw;
    emitApiState();
    return transform ? transform(data, raw) : data as T;
  } catch (err) {
    state.lastError = err;
    emitApiState();
    if (isHttpAnswered(err) || (opts.method ?? 'GET').toUpperCase() !== 'GET') throw err;
    if (state.mockMode === 'off') throw err;
    state.degraded = true;
    emitApiState();
    return mockFn();
  }
}

export async function realOr<T = any>(path: string, opts: RequestOpts, mockFn: () => Promise<T>): Promise<T> {
  if (state.mockMode === 'on') return mockFn();
  try {
    const data = await rawRequest<T>(path, opts);
    state.degraded = false;
    state.lastError = null;
    emitApiState();
    return data;
  } catch (err) {
    state.lastError = err;
    const isWrite = Boolean(opts && opts.method && String(opts.method).toUpperCase() !== 'GET');
    if (isWrite || isHttpAnswered(err)) throw err;
    if (state.mockMode === 'off') throw err;
    state.degraded = true;
    emitApiState();
    return mockFn();
  }
}

export async function mutateJson<T = any>(path: string, opts: RequestInit & { timeoutMs?: number }, mockFn: () => Promise<T>): Promise<T> {
  if (state.mockMode === 'on') return mockFn();
  try {
    const d = await realJson<T>(path, opts);
    state.degraded = false;
    state.lastError = null;
    emitApiState();
    return d;
  } catch (err) {
    state.lastError = err;
    emitApiState();
    throw err;
  }
}
