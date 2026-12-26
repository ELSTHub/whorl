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

export function isKernelMissingError(err: unknown): boolean {
  if (!err) return false;
  const e = err as ApiError & { body?: unknown };
  const body = e.body as { code?: string; error?: string | { code?: string } } | undefined;
  const bodyCode = body && typeof body === 'object'
    ? body.code || (body.error && typeof body.error === 'object' ? body.error.code : undefined)
    : undefined;
  if (e.code === 'kernel_not_found' || bodyCode === 'kernel_not_found') return true;
  const text = typeof err === 'string' ? err : `${e.message || ''}\n${typeof e.body === 'string' ? e.body : ''}`;
  return text.includes('未找到指纹内核') || text.includes('KernelPath 为空') || text.includes('kernel_not_found');
}

export function formatApiError(err: unknown, fallback = '操作失败'): string {
  if (isKernelMissingError(err)) {
    return '未安装浏览器内核，请前往「设置 → 浏览器内核」下载';
  }
  const e = err as ApiError | null | undefined;
  const body = e?.body as { error?: { code?: string; message?: string } | string } | undefined;
  const bodyErr = body?.error;
  const code = e?.code || (bodyErr && typeof bodyErr === 'object' ? bodyErr.code : undefined);
  const msg = (e && e.message)
    || (typeof bodyErr === 'string' ? bodyErr : bodyErr?.message)
    || (err ? String(err) : fallback);
  if (code === 'cdp_unavailable') {
    return `${msg}（当前为生产零 CDP 模式；如需调试端口请以 --debug-cdp 或 WHORL_DESKTOP_DEBUG_CDP=1 启动）`;
  }
  return msg || fallback;
}

/** 把 check_failed / reqwest 原始错误压缩成用户能看懂的中文原因。 */
export function formatUpdateError(reason: string): string {
  const raw = String(reason || '').trim();
  const lower = raw.toLowerCase();
  let cause = '';
  if (/timed\s*out|timeout|超时/.test(lower)) cause = '连接超时';
  else if (lower.includes('connection refused') || lower.includes('拒绝连接') || lower.includes('连接被拒绝')) cause = '连接被拒绝';
  else if (lower.includes('dns') || lower.includes('failed to lookup') || lower.includes('name or service not known') || lower.includes('解析失败')) cause = '域名解析失败';
  else if (lower.includes('certificate') || lower.includes('tls') || lower.includes('ssl')) cause = 'TLS 证书校验失败';
  else if (lower.includes('proxy')) cause = '代理连接失败';
  if (cause) return `检查更新失败：${cause}`;

  const cleaned = raw
    .replace(/^\s*check_failed\s*:\s*/i, '')
    .replace(/\(?for\s+url\s*\([^)]*\)\)?/gi, '')
    .replace(/https?:\/\/[^\s)]+/gi, '')
    .replace(/error\s+sending\s+request/gi, '')
    .replace(/\(os error \d+\)/gi, '')
    .replace(/[()]/g, ' ')
    .replace(/\s*[:：]\s*/g, '：')
    .replace(/\s{2,}/g, ' ')
    .replace(/^[\s,;:：·-]+|[\s,;:：·-]+$/g, '')
    .trim();

  if (!cleaned || /^(error|failed|failure)\s*[:：]?\s*$/i.test(cleaned)) {
    return '检查更新失败，请检查网络或更新代理后重试';
  }
  const summary = cleaned.length > 60 ? `${cleaned.slice(0, 60)}…` : cleaned;
  return `检查更新失败：${summary}`;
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
