/* host.ts — 宿主桥接契约：完整兼容 host.js 的 10 个导出函数，并补充桌面窗口控制。 */

import type { BackendInfo, HostUiConfig, HostVersions, ShellKind } from './types';

type InvokeFn = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;

interface WhorlBridge {
  ui?: { config?: () => Promise<Record<string, unknown>> };
  version?: Record<string, unknown>;
  versions?: () => Promise<Record<string, unknown>>;
  openDataDir?: () => Promise<unknown>;
  backend?: { restart?: () => Promise<unknown> };
  newAuxWindow?: (opts: { route: string }) => Promise<unknown>;
  [key: string]: unknown;
}

interface TauriGlobal {
  core?: { invoke?: InvokeFn };
  invoke?: InvokeFn;
  event?: {
    listen?: (event: string, handler: (event: { payload: unknown }) => void) => Promise<() => void> | (() => void);
  };
  window?: {
    getCurrentWindow?: () => TauriWindowHandle;
    getCurrent?: () => TauriWindowHandle;
  };
  webviewWindow?: {
    getCurrentWebviewWindow?: () => TauriWindowHandle;
  };
}

interface TauriWindowHandle {
  minimize?: () => Promise<void>;
  toggleMaximize?: () => Promise<void>;
  isMaximized?: () => Promise<boolean>;
  close?: () => Promise<void>;
  startDragging?: () => Promise<void>;
}

interface HostWindow extends Window {
  whorl?: WhorlBridge;
  __TAURI__?: TauriGlobal;
  __TAURI_INTERNALS__?: { invoke?: InvokeFn };
}

function globalWindow(): HostWindow | null {
  return typeof window !== 'undefined' ? (window as HostWindow) : null;
}

function readWhorl(): WhorlBridge | null {
  const w = globalWindow();
  const whorl = w?.whorl;
  return whorl && typeof whorl === 'object' ? whorl : null;
}

function readTauriInvoke(): InvokeFn | null {
  const w = globalWindow();
  if (!w) return null;
  const t = w.__TAURI__;
  if (t) {
    if (t.core && typeof t.core.invoke === 'function') return t.core.invoke.bind(t.core);
    if (typeof t.invoke === 'function') return t.invoke.bind(t);
  }
  const internal = w.__TAURI_INTERNALS__?.invoke;
  return typeof internal === 'function' ? (internal as InvokeFn).bind(w.__TAURI_INTERNALS__) : null;
}

function errorMessage(e: unknown): string {
  return String(e instanceof Error ? e.message : e);
}

/** 当前是否运行在桌面壳里（Electron 或 Tauri）。 */
export function isDesktopShell(): boolean {
  return shellKind() !== 'web';
}

/** 宿主类型：'electron' | 'tauri' | 'web'。 */
export function shellKind(): ShellKind {
  if (readWhorl()) return 'electron';
  if (readTauriInvoke()) return 'tauri';
  return 'web';
}

export async function getUiConfig(): Promise<HostUiConfig> {
  const whorl = readWhorl();
  if (whorl?.ui && typeof whorl.ui.config === 'function') {
    try {
      const cfg = await whorl.ui.config();
      return Object.assign({ shell: 'electron' }, cfg || {});
    } catch (e) {
      return { minimizeToTray: false, shell: 'electron', error: errorMessage(e) };
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const cfg = (await invoke('ui_config')) as Record<string, unknown> | null;
      return Object.assign({ shell: 'tauri' }, cfg || {});
    } catch (e) {
      return { minimizeToTray: false, shell: 'tauri', error: errorMessage(e) };
    }
  }
  return { minimizeToTray: false, shell: 'web' };
}

export async function openDataDir(): Promise<{ ok: boolean; error?: string }> {
  const whorl = readWhorl();
  if (typeof whorl?.openDataDir === 'function') {
    try {
      await whorl.openDataDir();
      return { ok: true };
    } catch (e) {
      return { ok: false, error: errorMessage(e) };
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      await invoke('open_data_dir');
      return { ok: true };
    } catch (e) {
      const bridgeErr = errorMessage(e);
      try {
        const { api } = await import('./api');
        await api.openDataDirOnServer();
        return { ok: true };
      } catch (httpErr) {
        return { ok: false, error: `${bridgeErr}；后端兜底打开也失败：${errorMessage(httpErr)}` };
      }
    }
  }
  try {
    const { api } = await import('./api');
    await api.openDataDirOnServer();
    return { ok: true };
  } catch (e) {
    return { ok: false, error: errorMessage(e) || '当前环境不支持直接打开系统目录' };
  }
}

/** 原生选择本地目录：桌面壳返回选中的绝对路径（取消返回 null）；Web 或非 Windows 壳不支持时返回 undefined 走 <input> 兜底。 */
export async function pickFolder(): Promise<string | null | undefined> {
  const invoke = readTauriInvoke();
  if (!invoke) return undefined;
  try {
    const res = await invoke('pick_folder');
    return typeof res === 'string' && res.trim() ? res : null;
  } catch (e) {
    if (errorMessage(e).includes('pick_folder_unsupported')) return undefined;
    throw e;
  }
}

export async function getHostVersions(): Promise<HostVersions> {
  const whorl = readWhorl();
  if (whorl) {
    try {
      if (whorl.version && typeof whorl.version === 'object') return Object.assign({ shell: 'electron' }, whorl.version);
      if (typeof whorl.versions === 'function') return Object.assign({ shell: 'electron' }, (await whorl.versions()) || {});
    } catch {
      return { app: 'unknown', shell: 'electron' };
    }
    return { app: 'unknown', shell: 'electron' };
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const v = (await invoke('host_versions')) as Record<string, unknown> | null;
      return Object.assign({ shell: 'tauri' }, v || {});
    } catch {
      return { app: 'unknown', shell: 'tauri' };
    }
  }
  return { app: 'web', shell: 'web' };
}

export async function getBackendInfo(): Promise<BackendInfo | null> {
  const invoke = readTauriInvoke();
  if (!invoke) return null;
  try {
    const info = (await invoke('backend_info')) as Record<string, unknown> | null;
    if (!info || typeof info !== 'object') return null;
    return {
      baseUrl: String(info.baseUrl || ''),
      apiKey: String(info.apiKey || ''),
      port: Number(info.port || 0),
      running: Boolean(info.running),
      error: info.error ? String(info.error) : '',
      localApiActive: Boolean(info.localApiActive),
      localApiAddr: typeof info.localApiAddr === 'string' && info.localApiAddr ? info.localApiAddr : undefined,
      localApiFromEnv: Boolean(info.localApiFromEnv)
    };
  } catch (e) {
    return { baseUrl: '', apiKey: '', port: 0, running: false, error: errorMessage(e) };
  }
}

export async function refreshBackendApiKey(): Promise<BackendInfo | null> {
  const invoke = readTauriInvoke();
  if (!invoke) return null;
  try {
    const info = (await invoke('backend_refresh_api_key')) as Record<string, unknown> | null;
    if (!info || typeof info !== 'object') return null;
    return {
      baseUrl: String(info.baseUrl || ''),
      apiKey: String(info.apiKey || ''),
      port: Number(info.port || 0),
      running: Boolean(info.running),
      error: info.error ? String(info.error) : '',
      localApiActive: Boolean(info.localApiActive),
      localApiAddr: typeof info.localApiAddr === 'string' && info.localApiAddr ? info.localApiAddr : undefined,
      localApiFromEnv: Boolean(info.localApiFromEnv)
    };
  } catch (e) {
    return { baseUrl: '', apiKey: '', port: 0, running: false, error: errorMessage(e) };
  }
}

export async function setUiConfig(patch: Record<string, unknown>): Promise<Record<string, unknown>> {
  const invoke = readTauriInvoke();
  if (!invoke) return { ok: false };
  try {
    const r = (await invoke('set_ui_config', { patch: patch || {} })) as Record<string, unknown> | null;
    return r && typeof r === 'object' ? r : { ok: true };
  } catch (e) {
    return { ok: false, error: errorMessage(e) };
  }
}

export async function restartBackend(): Promise<Record<string, unknown>> {
  const whorl = readWhorl();
  if (typeof whorl?.backend?.restart === 'function') {
    try {
      const r = await whorl.backend.restart() as Record<string, unknown> | boolean | null;
      return r && typeof r === 'object' ? r : { ok: Boolean(r) };
    } catch (e) {
      return { ok: false, error: errorMessage(e) };
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const r = (await invoke('backend_restart')) as Record<string, unknown> | boolean | null;
      return r && typeof r === 'object' ? r : { ok: Boolean(r) };
    } catch (e) {
      return { ok: false, error: errorMessage(e) };
    }
  }
  return { ok: false };
}

export async function openAuxWindow(route = ''): Promise<boolean> {
  const whorl = readWhorl();
  if (typeof whorl?.newAuxWindow === 'function') {
    try { await whorl.newAuxWindow({ route: route || '' }); return true; } catch { return false; }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try { await invoke('open_aux_window', { route: route || '' }); return true; } catch { return false; }
  }
  return false;
}

export interface HostUpdateStatus {
  available: boolean;
  dev?: boolean;
  currentVersion?: string;
  version?: string;
  body?: string;
  reason?: string;
  error?: string;
}

export interface UpdateProgressPayload {
  phase?: string;
  version?: string;
  downloaded?: number;
  total?: number | null;
  message?: string;
}

export async function checkUpdate(): Promise<HostUpdateStatus> {
  const invoke = readTauriInvoke();
  if (!invoke) return { available: false };
  try {
    const r = (await invoke('check_update')) as Record<string, unknown> | null;
    return r && typeof r === 'object' ? (r as unknown as HostUpdateStatus) : { available: false };
  } catch (e) {
    return { available: false, error: errorMessage(e) };
  }
}

export async function installUpdate(): Promise<HostUpdateStatus> {
  const invoke = readTauriInvoke();
  if (!invoke) return { available: false, reason: 'not_desktop' };
  try {
    const r = (await invoke('install_update')) as Record<string, unknown> | null;
    return r && typeof r === 'object' ? (r as unknown as HostUpdateStatus) : { available: false };
  } catch (e) {
    return { available: false, error: errorMessage(e) };
  }
}

export interface UpdateAvailablePayload {
  version: string;
  body?: string | null;
  currentVersion?: string;
}

function subscribeTauriEvent<T>(eventName: string, cb: (payload: T) => void): () => void {
  const listen = globalWindow()?.__TAURI__?.event?.listen;
  if (typeof listen !== 'function') return () => {};
  let disposed = false;
  let unlisten: (() => void) | null = null;
  Promise.resolve(
    listen(eventName, (ev) => {
      cb((ev?.payload || {}) as T);
    })
  ).then((fn) => {
    if (disposed) fn?.();
    else unlisten = fn;
  }).catch(() => {});
  return () => {
    disposed = true;
    unlisten?.();
  };
}

export function onUpdateAvailable(cb: (payload: UpdateAvailablePayload) => void): () => void {
  return subscribeTauriEvent<UpdateAvailablePayload>('whorl://update-available', (payload) => {
    if (payload && payload.version) cb(payload);
  });
}

export async function openExternalUrl(url: string): Promise<boolean> {
  if (!url) return false;
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      await invoke('open_external_url', { url });
      return true;
    } catch {
      // Tauri 命令不可用时回落浏览器打开
    }
  }
  if (typeof window !== 'undefined' && typeof window.open === 'function') {
    window.open(url, '_blank', 'noopener,noreferrer');
    return true;
  }
  return false;
}

export function onUpdateProgress(cb: (payload: UpdateProgressPayload) => void): () => void {
  const listen = globalWindow()?.__TAURI__?.event?.listen;
  if (typeof listen !== 'function') return () => {};
  let disposed = false;
  let unlisten: (() => void) | null = null;
  Promise.resolve(
    listen('whorl://update-progress', (ev) => {
      cb((ev?.payload || {}) as UpdateProgressPayload);
    })
  ).then((fn) => {
    if (disposed) {
      fn?.();
    } else {
      unlisten = fn;
    }
  }).catch(() => {});
  return () => {
    disposed = true;
    unlisten?.();
  };
}

/* ── 桌面窗口控制：优先 Tauri 自定义命令（window_*），未注册命令或失败时回落 window.__TAURI__.window API，Web 静默降级 ── */

function currentTauriWindow(): TauriWindowHandle | null {
  const t = globalWindow()?.__TAURI__;
  try {
    const w = t?.window?.getCurrentWindow?.() || t?.window?.getCurrent?.() || t?.webviewWindow?.getCurrentWebviewWindow?.();
    return w || null;
  } catch {
    return null;
  }
}

async function withWindowFallback(
  command: string,
  method: keyof TauriWindowHandle,
  args?: Record<string, unknown>
): Promise<unknown> {
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      return await invoke(command, args);
    } catch {
      // 自定义 IPC 命令尚未在桌面壳注册时回落官方 window API
    }
  }
  const win = currentTauriWindow();
  const fn = win?.[method] as (() => Promise<unknown>) | undefined;
  if (win && typeof fn === 'function') {
    try { return await fn.call(win); } catch { return undefined; }
  }
  return undefined;
}

export async function windowMinimize(): Promise<boolean> {
  if (shellKind() !== 'tauri') return false;
  return (await withWindowFallback('window_minimize', 'minimize')) !== undefined;
}

export async function windowToggleMaximize(): Promise<boolean> {
  if (shellKind() !== 'tauri') return false;
  return (await withWindowFallback('window_toggle_maximize', 'toggleMaximize')) !== undefined;
}

export async function windowIsMaximized(): Promise<boolean> {
  if (shellKind() !== 'tauri') return false;
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const r = await invoke('window_is_maximized');
      if (typeof r === 'boolean') return r;
    } catch {
      // 回落 window API
    }
  }
  const win = currentTauriWindow();
  if (win && typeof win.isMaximized === 'function') {
    try { return Boolean(await win.isMaximized()); } catch { return false; }
  }
  return false;
}

export async function windowClose(): Promise<boolean> {
  if (shellKind() !== 'tauri') return false;
  return (await withWindowFallback('window_close', 'close')) !== undefined;
}

export async function windowStartDragging(): Promise<boolean> {
  if (shellKind() !== 'tauri') return false;
  return (await withWindowFallback('window_start_dragging', 'startDragging')) !== undefined;
}

export const minimizeWindow = windowMinimize;
export const toggleMaximizeWindow = windowToggleMaximize;
export const closeWindow = windowClose;
export const startWindowDragging = windowStartDragging;
