/**
 * 旧版自定义 Toast（仅保留兼容现有单测）。
 * 【写死规定】业务代码一律使用 './message' 导出的 message()，禁止直接调用 sonner 的 toast 或传 description 拼双行提示。
 * 提示文案必须是一行短句，格式「动作 + 对象」或「动作：原因」，详情见 ./message.ts 顶部注释。
 */

import { useEffect, useState } from 'react';
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from 'lucide-react';
import { TOAST_EVENT, type ToastEventDetail } from '../../lib/format';
import type { ToastType } from '../../lib/types';
import { cn } from './cn';

export interface ToastItem {
  id: number;
  title: string;
  desc?: string;
  type: ToastType;
  ms: number;
  dedupeKey?: string;
  createdAt: number;
}

export const TOAST_MAX_VISIBLE = 4;

/**
 * 纯函数 Toast 去重/合并：
 * 1. 显式传了 dedupeKey 时，命中同 key 的旧条目就原地更新并重置计时（不叠加新条目）；
 * 2. 未传 dedupeKey 且是 error 类型时，相同 title 自动折叠（防轮询报错刷屏）；
 * 3. 列表长度超过 TOAST_MAX_VISIBLE 时淘汰最旧条目。
 */
export function upsertToast(list: ToastItem[], item: ToastItem, max = TOAST_MAX_VISIBLE): ToastItem[] {
  const matchKey = item.dedupeKey || (item.type === 'error' ? `title:${item.title}` : undefined);
  if (matchKey) {
    const idx = list.findIndex((t) => (t.dedupeKey || `title:${t.title}`) === matchKey);
    if (idx !== -1) {
      const next = list.slice();
      next.splice(idx, 1);
      next.push(Object.assign({}, item, { id: list[idx].id }));
      return next.slice(-max);
    }
  }
  return [...list, item].slice(-max);
}

export function dismissToastItem(list: ToastItem[], id: number): ToastItem[] {
  return list.filter((t) => t.id !== id);
}

type Listener = (list: ToastItem[]) => void;

let nextId = 1;
let current: ToastItem[] = [];
const listeners = new Set<Listener>();
const timers = new Map<number, ReturnType<typeof setTimeout>>();

function emit() {
  listeners.forEach((fn) => fn(current.slice()));
}

function clearTimer(id: number) {
  const t = timers.get(id);
  if (t !== undefined) {
    clearTimeout(t);
    timers.delete(id);
  }
}

export function dismissToast(id: number): void {
  clearTimer(id);
  current = dismissToastItem(current, id);
  emit();
}

export function clearAllToasts(): void {
  timers.forEach((t) => clearTimeout(t));
  timers.clear();
  current = [];
  emit();
}

export interface ToastOptions {
  desc?: string;
  description?: string;
  type?: ToastType;
  ms?: number;
  dedupeKey?: string;
}

export function pushToast(title: string, opts: ToastOptions = {}): number {
  const id = nextId++;
  const ms = opts.ms === undefined ? 3600 : opts.ms;
  const item: ToastItem = {
    id,
    title: String(title || ''),
    desc: opts.desc ?? opts.description ?? '',
    type: opts.type || 'info',
    ms,
    dedupeKey: opts.dedupeKey,
    createdAt: Date.now()
  };
  const before = current;
  current = upsertToast(current, item);
  // 若被合并/替换的旧条目有计时器，一律清掉再统一重排
  before.forEach((old) => { if (!current.some((n) => n.id === old.id)) clearTimer(old.id); });
  const effective = current.find((t) => (item.dedupeKey && t.dedupeKey === item.dedupeKey) || t.id === id) || item;
  if (effective.ms > 0) {
    clearTimer(effective.id);
    timers.set(effective.id, setTimeout(() => dismissToast(effective.id), effective.ms));
  }
  emit();
  return effective.id;
}

/** 兼容旧代码调用签名：toast('标题', { desc, type, ms, dedupeKey }) */
export const toast = Object.assign(
  (title: string, opts?: ToastOptions) => pushToast(title, opts),
  {
    info: (title: string, desc?: string, dedupeKey?: string) => pushToast(title, { type: 'info', desc, dedupeKey }),
    ok: (title: string, desc?: string, dedupeKey?: string) => pushToast(title, { type: 'ok', desc, dedupeKey }),
    success: (title: string, desc?: string, dedupeKey?: string) => pushToast(title, { type: 'ok', desc, dedupeKey }),
    error: (title: string, desc?: string, dedupeKey?: string) => pushToast(title, { type: 'error', desc, dedupeKey }),
    warning: (title: string, desc?: string, dedupeKey?: string) => pushToast(title, { type: 'warning', desc, dedupeKey }),
    dismiss: dismissToast
  }
);

let bridgeBound = false;
function bindWindowToastBridge() {
  if (bridgeBound || typeof window === 'undefined') return;
  bridgeBound = true;
  window.addEventListener(TOAST_EVENT, (ev) => {
    const d = (ev as CustomEvent<ToastEventDetail>).detail;
    if (d && d.title) pushToast(d.title, { desc: d.desc, type: d.type, ms: d.ms, dedupeKey: d.dedupeKey });
  });
}

export function useToastStore(): ToastItem[] {
  const [list, setList] = useState<ToastItem[]>(current);
  useEffect(() => {
    bindWindowToastBridge();
    const fn: Listener = (next) => setList(next);
    listeners.add(fn);
    return () => { listeners.delete(fn); };
  }, []);
  return list;
}

const iconMap: Record<ToastType, typeof Info> = {
  info: Info, ok: CheckCircle2, error: XCircle, warning: AlertTriangle
};
const accentMap: Record<ToastType, string> = {
  info: 'text-primary', ok: 'text-tertiary', error: 'text-error', warning: 'text-warning'
};

/** 顶部居中（Topbar 下方 top-[64px]）：永不遮挡右侧抽屉底部操作栏与底部悬浮 Dock。 */
export function Toaster({ className }: { className?: string }) {
  const list = useToastStore();
  return (
    <div
      role="status"
      aria-live="polite"
      aria-label="系统通知"
      className={cn(
        'pointer-events-none fixed left-1/2 top-[64px] z-[130] flex w-full max-w-[460px] -translate-x-1/2 flex-col items-center gap-2 px-4',
        className
      )}
    >
      {list.map((t) => {
        const Icon = iconMap[t.type] || Info;
        return (
          <div
            key={t.id}
            data-toast-id={t.id}
            className="pointer-events-auto flex w-full items-start gap-2.5 rounded-md border border-outline-variant bg-surface-lowest px-3.5 py-2.5 text-on-surface shadow-pop animate-toast-in"
          >
            <Icon className={cn('mt-0.5 size-4 shrink-0', accentMap[t.type] || 'text-primary')} aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <p className="text-title-sm text-on-surface break-words">{t.title}</p>
              {t.desc && <p className="mt-0.5 text-body-sm text-on-surface-variant break-words">{t.desc}</p>}
            </div>
            <button
              type="button"
              aria-label="关闭提示"
              onClick={() => dismissToast(t.id)}
              className="inline-flex size-6 shrink-0 items-center justify-center rounded-full text-on-surface-variant transition-colors duration-state-change hover:bg-surface-container hover:text-on-surface"
            >
              <X className="size-3.5" aria-hidden="true" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
