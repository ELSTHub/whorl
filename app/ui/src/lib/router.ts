/* router.ts — 极简 Hash 路由 Hook + 窗口表单路由跳转兼容上下文（统一跳全页配置页）。 */

import {
  createContext, createElement, useCallback, useContext, useEffect, useMemo, useState, type ReactNode
} from 'react';
import type { ProfileMode } from './types';

export interface HashRouteState {
  /** 规范化路径，例如 '/windows'、'/settings'，不含 query。 */
  path: string;
  /** 完整哈希，例如 '#/windows?foo=1'。 */
  rawHash: string;
  /** 查询参数。 */
  query: URLSearchParams;
  /** 参数片段，例如 '#/windows/w1' → ['windows', 'w1']。 */
  segments: string[];
  /** 导航到指定 hash 路由（自动补 '#/' 前缀）。 */
  navigate: (to: string, opts?: { replace?: boolean }) => void;
}

export const WINDOW_FORM_NEW_PATH = '/windows/new';

export function parseHashRoute(hash: string): { path: string; query: URLSearchParams; segments: string[] } {
  const h = (hash || '').replace(/^#/, '') || '/windows';
  const qIdx = h.indexOf('?');
  const rawPath = qIdx === -1 ? h : h.slice(0, qIdx);
  const search = qIdx === -1 ? '' : h.slice(qIdx + 1);
  let normalized = rawPath.startsWith('/') ? rawPath : `/${rawPath}`;
  normalized = ('/' + normalized.split('/').filter(Boolean).join('/')) || '/';
  if (normalized === '/' || normalized === '/index.html') normalized = '/windows';
  return {
    path: normalized,
    query: new URLSearchParams(search),
    segments: normalized.split('/').filter(Boolean)
  };
}

export function navigateToHash(to: string, opts?: { replace?: boolean }): void {
  if (typeof window === 'undefined') return;
  let target = (to || '/windows').trim();
  if (!target.startsWith('#')) {
    if (target.startsWith('#/')) target = target.slice(1);
    else target = `#${target.startsWith('/') ? target : '/' + target}`;
  }
  const current = window.location.hash || '';
  if (opts?.replace) {
    const url = window.location.pathname + window.location.search + target;
    window.history.replaceState(null, '', url);
    window.dispatchEvent(new HashChangeEvent('hashchange'));
  } else if (current !== target) {
    window.location.hash = target;
    window.dispatchEvent(new HashChangeEvent('hashchange'));
  }
}

export function useHashRoute(): HashRouteState {
  const read = useCallback(() => parseHashRoute(typeof window !== 'undefined' ? window.location.hash : '#/windows'), []);
  const [state, setState] = useState(read);

  useEffect(() => {
    const sync = () => setState(read());
    sync();
    window.addEventListener('hashchange', sync);
    window.addEventListener('popstate', sync);
    return () => {
      window.removeEventListener('hashchange', sync);
      window.removeEventListener('popstate', sync);
    };
  }, [read]);

  const rawHash = typeof window !== 'undefined' ? window.location.hash : '#/windows';
  return useMemo(() => ({
    path: state.path,
    rawHash,
    query: state.query,
    segments: state.segments,
    navigate: navigateToHash
  }), [rawHash, state.path, state.query, state.segments]);
}

export function matchWindowEditRoute(path: string): { isNew: boolean; editId: string | null } {
  if (path === '/windows/new') return { isNew: true, editId: null };
  const m = /^\/windows\/([^/]+)$/.exec(path);
  if (m) {
    const raw = decodeURIComponent(m[1]);
    return { isNew: false, editId: raw === 'new' ? null : raw };
  }
  return { isNew: false, editId: null };
}

export interface OpenWindowDrawerOptions {
  editId?: string | null;
  presetMode?: ProfileMode;
  syncUrl?: boolean;
}

export interface WindowFormDrawerController {
  open: boolean;
  editId: string | null;
  presetMode?: ProfileMode;
  openNew: (presetMode?: ProfileMode) => void;
  openEdit: (id: string, presetMode?: ProfileMode) => void;
  openDrawer: (opts: OpenWindowDrawerOptions) => void;
  closeDrawer: () => void;
}

const WindowFormDrawerContext = createContext<WindowFormDrawerController | null>(null);

/** 非 React 位置触发新建：直接跳转全页 #/windows/new。 */
export function requestNewWindowDrawer(_presetMode?: ProfileMode): void {
  navigateToHash(WINDOW_FORM_NEW_PATH);
}

export function WindowFormDrawerProvider({ children }: { children: ReactNode }) {
  const route = useHashRoute();
  const [presetMode, setPresetMode] = useState<ProfileMode | undefined>(undefined);

  const closeDrawer = useCallback(() => {
    navigateToHash('/windows');
  }, []);

  const openDrawer = useCallback((opts: OpenWindowDrawerOptions) => {
    const editId = opts.editId || null;
    setPresetMode(opts.presetMode);
    navigateToHash(editId ? `/windows/${encodeURIComponent(editId)}` : WINDOW_FORM_NEW_PATH);
  }, []);

  const openNew = useCallback((presetMode?: ProfileMode) => {
    setPresetMode(presetMode);
    navigateToHash(WINDOW_FORM_NEW_PATH);
  }, []);

  const openEdit = useCallback((id: string, presetMode?: ProfileMode) => {
    setPresetMode(presetMode);
    navigateToHash(`/windows/${encodeURIComponent(id)}`);
  }, []);

  const value = useMemo<WindowFormDrawerController>(() => {
    const m = matchWindowEditRoute(route.path);
    return {
      open: m.isNew || Boolean(m.editId),
      editId: m.editId,
      presetMode,
      openNew,
      openEdit,
      openDrawer,
      closeDrawer
    };
  }, [route.path, presetMode, openNew, openEdit, openDrawer, closeDrawer]);

  return createElement(WindowFormDrawerContext.Provider, { value }, children);
}

export function useWindowFormDrawer(): WindowFormDrawerController {
  const ctx = useContext(WindowFormDrawerContext);
  if (!ctx) throw new Error('useWindowFormDrawer 必须在 <WindowFormDrawerProvider> 内使用');
  return ctx;
}
