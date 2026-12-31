/* v01.ts — V0.1 极简桌面 UI 纯函数常量与工具（主题、版本标签、屏幕格式化、代理粘贴解析）。 */

import { parseProxyLine } from './parse-proxy';

export type ProxyMode = 'direct' | 'socks5' | 'http' | 'https' | 'system';
export type WebRtcPolicy = 'webRtcProxy' | 'webRtcDisabled' | 'webRtcReal';

export function splitVersionTag(raw: string): { short: string; build: string | null; full: string } {
  const full = String(raw || '').trim();
  const idx = full.indexOf('-');
  if (idx === -1) return { short: full, build: null, full };
  return {
    short: full.slice(0, idx),
    build: full.slice(idx + 1) || null,
    full
  };
}

export type ThemeId =
  | 'light'
  | 'high-contrast-light'
  | 'glacier-slate'
  | 'birch-paper'
  | 'dark'
  | 'high-contrast-dark'
  | 'deep-reef'
  | 'midnight-pine'
  | 'volcanic-basalt';

export interface ThemeMeta {
  id: ThemeId;
  label: string;
  mode: 'light' | 'dark';
  contrast: string;
  desc: string;
  swatches: [string, string, string];
}

export const V01_THEME_STORAGE_KEY = 'whorl.v01.theme';

export const V01_THEMES: ThemeMeta[] = [
  { id: 'light', label: '经典极简', mode: 'light', contrast: 'AAA 16.4:1', desc: '中性冷灰白底 + 纯黑主按钮', swatches: ['#F7F8FA', '#FFFFFF', '#18181B'] },
  { id: 'high-contrast-light', label: '高对比浅色', mode: 'light', contrast: 'AAA 21.0:1', desc: '纯白高对比底色，满足 WCAG AAA 7:1 增强阅读标准', swatches: ['#FFFFFF', '#F2F4F7', '#004099'] },
  { id: 'glacier-slate', label: '冰川板岩', mode: 'light', contrast: 'AAA 13.7:1', desc: '清爽冰蓝灰 + 冷静青蓝强调', swatches: ['#F2F6F9', '#E1EAF0', '#1F6F8B'] },
  { id: 'birch-paper', label: '白桦暖纸', mode: 'light', contrast: 'AAA 15.2:1', desc: '柔和纸质米白，长时专注护眼', swatches: ['#FAF8F2', '#EFEADC', '#7A5D0F'] },
  { id: 'dark', label: '经典暗夜', mode: 'dark', contrast: 'AAA 15.6:1', desc: '纯净深炭灰 + 高对比素白强调', swatches: ['#111318', '#181B22', '#F1F5F9'] },
  { id: 'high-contrast-dark', label: '高对比深色', mode: 'dark', contrast: 'AAA 21.0:1', desc: '纯黑高对比底色，满足 WCAG AAA 7:1 增强阅读标准', swatches: ['#000000', '#0A0D12', '#67E8F9'] },
  { id: 'deep-reef', label: '深海暗礁', mode: 'dark', contrast: 'AAA 15.1:1', desc: '深海蓝底 + 冰青色 AI 工具感', swatches: ['#0C1620', '#13222F', '#3FD0C9'] },
  { id: 'midnight-pine', label: '午夜松林', mode: 'dark', contrast: 'AAA 15.3:1', desc: '极客松针深绿 + 翡翠青绿点缀', swatches: ['#0E1714', '#172420', '#5FC79A'] },
  { id: 'volcanic-basalt', label: '火山玄武岩', mode: 'dark', contrast: 'AAA 14.9:1', desc: '沉稳深灰玄武岩 + 暖橙强调', swatches: ['#15171A', '#1F2328', '#F0915A'] }
];

export function isThemeId(v: unknown): v is ThemeId {
  return typeof v === 'string' && V01_THEMES.some((t) => t.id === v);
}

export function getV01Theme(): ThemeId {
  try {
    const raw = localStorage.getItem(V01_THEME_STORAGE_KEY);
    if (isThemeId(raw)) return raw;
  } catch { /* ignore */ }
  try {
    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      if (window.matchMedia('(prefers-contrast: more)').matches) {
        return window.matchMedia('(prefers-color-scheme: dark)').matches
          ? 'high-contrast-dark'
          : 'high-contrast-light';
      }
    }
  } catch { /* ignore */ }
  return 'light';
}

export function persistV01Theme(id: ThemeId): void {
  try { localStorage.setItem(V01_THEME_STORAGE_KEY, id); } catch { /* ignore */ }
  if (typeof document !== 'undefined') {
    document.documentElement.setAttribute('data-v01-theme', id);
    const meta = V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0];
    document.documentElement.style.colorScheme = meta.mode;
    document.documentElement.classList.toggle('dark', meta.mode === 'dark');
  }
}

export type WindowSizePresetId = 'compact' | 'regular' | 'wide' | 'custom';

export interface WindowSizePreset {
  id: Exclude<WindowSizePresetId, 'custom'>;
  label: string;
  desc: string;
  width: number;
  height: number;
}

export const WINDOW_SIZE_PRESETS: WindowSizePreset[] = [
  { id: 'compact', label: '1280 × 800', desc: '默认 · 紧凑', width: 1280, height: 800 },
  { id: 'regular', label: '1440 × 900', desc: '常规', width: 1440, height: 900 },
  { id: 'wide', label: '1600 × 960', desc: '宽屏', width: 1600, height: 960 }
];

export const COMMON_TIMEZONES = [
  'Asia/Shanghai',
  'Asia/Tokyo',
  'Asia/Singapore',
  'America/Los_Angeles',
  'America/New_York',
  'Europe/London',
  'Europe/Berlin',
  'Europe/Amsterdam'
];

export type ProxyProtocolMode = Exclude<ProxyMode, 'direct' | 'system'>;

export function parseProxyPaste(raw: string): {
  mode?: ProxyProtocolMode;
  host: string;
  port: string;
  user?: string;
  pass?: string;
} | null {
  const text = String(raw || '').trim();
  if (!text) return null;

  if (text.includes('://')) {
    const r = parseProxyLine(text, 1);
    if (!r.ok) return null;
    if (r.value.protocol !== 'http' && r.value.protocol !== 'https' && r.value.protocol !== 'socks5') return null;
    return {
      mode: r.value.protocol,
      host: r.value.host,
      port: String(r.value.port),
      user: r.value.account || '',
      pass: r.value.password || ''
    };
  }

  const parts = text.split(':');
  if (parts.length === 2 && parts[0].trim() && /^\d{1,5}$/.test(parts[1].trim())) {
    return { host: parts[0].trim(), port: parts[1].trim() };
  }
  if (parts.length === 4 && parts[0].trim() && /^\d{1,5}$/.test(parts[1].trim())) {
    return { host: parts[0].trim(), port: parts[1].trim(), user: parts[2], pass: parts[3] };
  }
  return null;
}

export function randomSeed(): number {
  const cryptoObj = typeof globalThis !== 'undefined' ? globalThis.crypto : undefined;
  if (cryptoObj?.getRandomValues) {
    const arr = new Uint32Array(1);
    cryptoObj.getRandomValues(arr);
    return 10000 + (arr[0] % 900000);
  }
  return 10000 + Math.floor(Math.random() * 900000);
}

export function detectHostOsType(): 'windows' | 'macos' | 'linux' {
  const ua = typeof navigator !== 'undefined' ? String(navigator.userAgent || '') : '';
  if (/Mac OS X|Macintosh|MacIntel/i.test(ua)) return 'macos';
  if (/Linux/i.test(ua) && !/Windows/i.test(ua)) return 'linux';
  return 'windows';
}

export function hostOsVersion(osType: string): string {
  if (osType === 'macos') return 'macOS 15.1 Sequoia';
  if (osType === 'linux') return 'Ubuntu 24.04';
  return 'Windows 11 23H2';
}

export function osLabelOf(osType: string | undefined): string {
  if (osType === 'macos') return 'macOS';
  if (osType === 'linux') return 'Linux';
  return 'Windows';
}

export interface ExpectedScreenLike {
  width?: number;
  height?: number;
  devicePixelRatio?: number;
  physicalWidth?: number;
  physicalHeight?: number;
  dpr?: number;
  scaleFactor?: number;
}

/** expectedScreen（逻辑 DIP + DPR/物理像素）→ 展示标签（2K 125% / 4K 150% / 1920×1080 等）。 */
export function formatScreenLabel(screen: ExpectedScreenLike | null | undefined): string | null {
  if (!screen) return null;
  const width = Number(screen.width ?? 0);
  const height = Number(screen.height ?? 0);
  if (!(width > 0)) return null;
  const dpr = Number(screen.devicePixelRatio ?? screen.dpr ?? screen.scaleFactor ?? 1) || 1;
  const pct = Math.round(dpr * 100);
  if (dpr === 1) return `${width}×${height}`;

  const physW = Number(screen.physicalWidth ?? 0) > 0 ? Number(screen.physicalWidth) : Math.round(width * dpr);
  const physH = Number(screen.physicalHeight ?? 0) > 0 ? Number(screen.physicalHeight) : Math.round(height * dpr);
  if (physW === 2560 && physH === 1440) return `2K ${pct}%`;
  if (physW === 3840 && physH === 2160) return `4K ${pct}%`;
  return `${width}×${height} ${pct}%`;
}
