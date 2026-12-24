/* theme.ts — 浅色（默认）/ 深色 / 跟随系统三态读写与系统主题监听。 */

import type { ThemeMode } from './types';

export const THEME_STORAGE_KEY = 'whorl.theme';
const MEDIA_QUERY = '(prefers-color-scheme: dark)';

type ThemeListener = (mode: ThemeMode, resolved: 'light' | 'dark') => void;
const listeners = new Set<ThemeListener>();
let mediaBound = false;

function media(): MediaQueryList | null {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return null;
  return window.matchMedia(MEDIA_QUERY);
}

export function resolveTheme(mode: ThemeMode): 'light' | 'dark' {
  if (mode === 'dark') return 'dark';
  if (mode === 'light') return 'light';
  return media()?.matches ? 'dark' : 'light';
}

export function getTheme(): ThemeMode {
  try {
    const raw = localStorage.getItem(THEME_STORAGE_KEY);
    if (raw === 'light' || raw === 'dark' || raw === 'system') return raw;
  } catch {
    // 存储不可用时回落默认浅色
  }
  return 'light';
}

export function applyTheme(mode: ThemeMode): 'light' | 'dark' {
  const resolved = resolveTheme(mode);
  if (typeof document !== 'undefined') {
    const root = document.documentElement;
    root.classList.toggle('dark', resolved === 'dark');
    root.dataset.theme = mode;
    root.style.colorScheme = resolved;
  }
  return resolved;
}

function ensureMediaListener() {
  if (mediaBound) return;
  const mql = media();
  if (!mql) return;
  const onChange = () => {
    const mode = getTheme();
    if (mode === 'system') {
      const resolved = applyTheme(mode);
      listeners.forEach((fn) => fn(mode, resolved));
    }
  };
  if (typeof mql.addEventListener === 'function') mql.addEventListener('change', onChange);
  else if (typeof (mql as MediaQueryList & { addListener?: (cb: () => void) => void }).addListener === 'function') {
    (mql as MediaQueryList & { addListener: (cb: () => void) => void }).addListener(onChange);
  }
  mediaBound = true;
}

export function setTheme(mode: ThemeMode): ThemeMode {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, mode);
  } catch {
    // 忽略持久化失败，仍在当前会话生效
  }
  const resolved = applyTheme(mode);
  ensureMediaListener();
  listeners.forEach((fn) => fn(mode, resolved));
  return mode;
}

export function cycleTheme(mode: ThemeMode = getTheme()): ThemeMode {
  const next: ThemeMode = mode === 'light' ? 'dark' : mode === 'dark' ? 'system' : 'light';
  return setTheme(next);
}

export function subscribeTheme(listener: ThemeListener): () => void {
  ensureMediaListener();
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function initTheme(): ThemeMode {
  const mode = getTheme();
  applyTheme(mode);
  ensureMediaListener();
  return mode;
}
