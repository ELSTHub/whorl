/* format.ts — 时间与读数格式化、API 错误文案、状态文案映射、剪贴板复制。 */

import type { ApiError, ToastType } from './types';

export const TOAST_EVENT = 'whorl:toast';

export interface ToastEventDetail {
  title: string;
  desc?: string;
  type?: ToastType;
  ms?: number;
  dedupeKey?: string;
}

const pad = (n: number) => String(n).padStart(2, '0');

export function fmtTime(iso?: string | number | null): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const t = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (sameDay) return '今天 ' + t;
  const diff = Math.round((now.getTime() - d.getTime()) / 86400000);
  if (diff === 1) return '昨天 ' + t;
  if (diff > 1 && diff < 7) return `${diff} 天前`;
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${t}`;
}

/** 绝对时间 YYYY-MM-DD HH:mm（风险对账使用，跨天不用「N 天前」）。 */
export function fmtRiskTime(iso?: string | number | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function fmtLatency(ms?: number | null): string {
  if (!ms) return '—';
  return ms + 'ms';
}

export function fmtBytes(n?: number | null): string {
  const v = Number(n);
  if (!Number.isFinite(v) || v <= 0) return '0 B';
  const unit = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = v;
  let i = 0;
  while (val >= 1024 && i < unit.length - 1) { val /= 1024; i += 1; }
  return (i ? val.toFixed(1) : String(Math.round(val))) + ' ' + unit[i];
}

export function formatApiError(err: unknown, fallback = '操作失败'): string {
  const e = err as ApiError | null | undefined;
  const body = e?.body as { error?: { code?: string } } | undefined;
  const code = e?.code || body?.error?.code;
  const msg = (e && e.message) || (err ? String(err) : fallback);
  if (code === 'cdp_unavailable') {
    return `${msg}（当前为生产零 CDP 模式；如需调试端口请以 --debug-cdp 或 WHORL_DESKTOP_DEBUG_CDP=1 启动）`;
  }
  return msg || fallback;
}

export const statusText: Record<string, string> = {
  running: '运行中', stopped: '已停止', error: '异常', unknown: '未检测'
};

export const injectionLostText = '注入已断';
export const injectionLostTip = '注入已丢失，需重新打开：内核仍在运行，但后续导航会读到真实指纹';
export const protoText: Record<string, string> = { socks5: 'SOCKS5', http: 'HTTP', https: 'HTTPS' };
export const fallbackText = '兜底注入';
export const fallbackTip = '扩展注入未生效，当前由 CDP 兜底（每个新页面多两次导航，一次性 POST 结果页会丢内容）。检查内核是否支持 --load-extension。';

export function notifyToast(detail: ToastEventDetail): void {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent<ToastEventDetail>(TOAST_EVENT, { detail }));
  }
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    notifyToast({ title: '已复制到剪贴板', type: 'ok', ms: 2400, dedupeKey: 'copy-ok' });
    return true;
  } catch {
    notifyToast({ title: '复制失败', desc: '浏览器未授予剪贴板权限，请手动选择文本', type: 'error', dedupeKey: 'copy-err' });
    return false;
  }
}
