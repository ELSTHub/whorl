import { useEffect, useMemo, useRef, useState } from 'react';
import NumberFlow from '@number-flow/react';
import { AlertTriangle, ArrowLeft, HardDrive, Loader2, RotateCcw, Search, Trash2, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { useQueryClient } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { api } from '../lib/api';
import { fmtBytes, formatApiError } from '../lib/format';
import { INITIAL_VIRTUAL_RECT, measureVirtualRowElement, observeVirtualContainerRect } from '../lib/virtual';
import type { ProxyModel, WindowModel } from '../lib/types';
import { useProxies, useTrash } from '../queries/hooks';
import { queryKeys } from '../queries/keys';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from './ui/Dialog';
import { Checkbox, LiveStatus, ScrollArea } from './ui';
import {
  AriaTable,
  AriaTableCell,
  AriaTableColumnHeader,
  AriaTableRow,
  AriaTableRowGroup
} from './ui/AriaTable';
import { message } from './ui/message';
import { EASE_OUT, SPRING_POP } from './motion';

export type PermanentDeleteMode = 'single' | 'batch' | 'empty';
export interface PermanentDeleteTarget { mode: PermanentDeleteMode; items: WindowModel[] }
export interface TrashViewProps { onBack: () => void }

/** 相对删除时间（刚刚 / N 分钟前 / N 小时前 / N 天前）。 */
export function formatDeletedRelativeTime(deletedAt?: number, now: number = Date.now()): string {
  if (!deletedAt || !Number.isFinite(deletedAt)) return '刚刚';
  const elapsedMin = Math.floor(Math.max(0, now - deletedAt) / 60_000);
  if (elapsedMin < 1) return '刚刚';
  if (elapsedMin < 60) return `${elapsedMin} 分钟前`;
  const hours = Math.floor(elapsedMin / 60);
  return hours < 24 ? `${hours} 小时前` : `${Math.floor(hours / 24)} 天前`;
}

function formatTrashProxy(p: ProxyModel | null | undefined): string {
  if (!p || !p.host) return '跟随全局网络设置';
  return `${String(p.protocol || 'http').toUpperCase()} · ${p.host}:${p.port}`;
}

function profileBytesOf(w: WindowModel): number {
  const n = Number(w.profileBytes ?? 0);
  return Number.isFinite(n) && n > 0 ? n : 0;
}

const secondaryBtn = {
  background: 'var(--w-surface)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)'
} as const;

function PermanentDeleteModal({
  target, busy, onClose, onConfirm
}: {
  target: PermanentDeleteTarget | null;
  busy: boolean;
  onClose: () => void;
  onConfirm: (target: PermanentDeleteTarget) => void;
}) {
  const victims = target?.items ?? [];

  const totalBytes = victims.reduce((sum, w) => sum + profileBytesOf(w), 0);
  const count = victims.length;
  const mode = target?.mode ?? 'single';
  const title = mode === 'empty'
    ? '清空回收站？'
    : mode === 'batch'
      ? `彻底删除选中的 ${count} 个窗口？`
      : `彻底删除「${victims[0]?.name ?? victims[0]?.id ?? ''}」？`;
  const confirmLabel = mode === 'empty' ? '确认清空' : mode === 'batch' ? `彻底删除 ${count} 项` : '彻底删除';

  return (
    <Dialog open={Boolean(target)} onOpenChange={(next) => { if (!next && !busy) onClose(); }}>
      {target && (
        <DialogContent
          animated
          variant="v01"
          size="420"
          hideClose
          preventClose={busy}
          overlayClassName="bg-black/40"
          className="p-5"
        >
            <div className="flex items-start gap-3">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-[10px]" style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}>
                <Trash2 className="size-4" />
              </div>
              <div className="min-w-0 flex-1">
                <DialogTitle className="text-title-md font-semibold" style={{ color: 'var(--w-text)' }}>{title}</DialogTitle>
                <DialogDescription className="mt-1 text-body-sm leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  {mode === 'empty' ? `仅永久清除下列 ${count} 个窗口，之后移入的窗口会保留。` : mode === 'batch' ? `选中的 ${count} 个窗口将被永久清除。` : '该窗口将从回收站永久移除。'}
                </DialogDescription>
              </div>
            </div>

            {(mode === 'batch' || mode === 'empty') && victims.length > 0 && (
              <div className="whorl-scroll mt-3.5 flex max-h-32 flex-wrap gap-1.5 overflow-y-auto rounded-[10px] p-2.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
                {victims.map((w) => (
                  <span key={w.id} className="max-w-[180px] truncate rounded-[6px] px-2 py-0.5 text-label-sm" style={{ background: 'var(--w-surface)', color: 'var(--w-text-secondary)' }}>
                    {w.name}
                  </span>
                ))}
              </div>
            )}

            <div className="mt-4 flex items-center justify-between rounded-[10px] px-3.5 py-2.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
              <span className="inline-flex items-center gap-2 text-body-sm" style={{ color: 'var(--w-text-secondary)' }}>
                <HardDrive className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
                <span>预计释放空间</span>
              </span>
              <span className="t-mono text-title-md font-semibold" style={{ color: 'var(--w-text)' }}>{fmtBytes(totalBytes)}</span>
            </div>

            <div className="mt-3 flex items-start gap-2 rounded-[10px] px-3 py-2.5 text-label-md font-medium leading-relaxed" style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}>
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>永久删除本地 Profile 目录，不可恢复</span>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button type="button" disabled={busy} onClick={onClose} className="rounded-[9px] px-4 py-1.5 text-body-sm font-medium hover:bg-[var(--w-surface-subtle)] disabled:opacity-60" style={{ color: 'var(--w-text-secondary)' }}>
                取消
              </button>
              <motion.button
                type="button" whileTap={{ scale: 0.96 }} disabled={busy || count === 0} onClick={() => onConfirm(target)}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-body-sm font-medium text-white disabled:opacity-50" style={{ background: 'var(--w-danger)' }}
              >
                {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Trash2 className="size-3.5" />}
                <span>{confirmLabel}</span>
              </motion.button>
            </div>
        </DialogContent>
      )}
    </Dialog>
  );
}

export function TrashView({ onBack }: TrashViewProps) {
  const queryClient = useQueryClient();
  const trashQuery = useTrash();
  const proxiesQuery = useProxies();
  const [query, setQuery] = useState('');
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [permanentTarget, setPermanentTarget] = useState<PermanentDeleteTarget | null>(null);
  const [failures, setFailures] = useState<Map<string, string>>(() => new Map());
  const [busy, setBusy] = useState(false);
  const trashScrollRef = useRef<HTMLDivElement | null>(null);

  const items = useMemo(() => trashQuery.data?.items ?? [], [trashQuery.data]);
  const totalCount = trashQuery.data?.total ?? items.length;
  const totalBytes = trashQuery.data?.totalBytes ?? items.reduce((sum, w) => sum + profileBytesOf(w), 0);

  const proxiesById = useMemo(() => {
    const map = new Map<string, ProxyModel>();
    (proxiesQuery.data || []).forEach((p) => map.set(p.id, p));
    return map;
  }, [proxiesQuery.data]);

  useEffect(() => {
    const alive = new Set(items.map((w) => w.id));
    setSelectedIds((prev) => {
      const next = new Set(Array.from(prev).filter((id) => alive.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [items]);

  const visibleItems = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return items
      .filter((w) => {
        if (!needle) return true;
        const p = w.proxy || (w.proxyId ? proxiesById.get(w.proxyId) || null : null);
        return `${w.name} ${w.remark || ''} ${p?.protocol || ''} ${p?.host || ''} ${p?.port || ''}`.toLowerCase().includes(needle);
      })
      .sort((a, b) => Number(b.deletedAt || 0) - Number(a.deletedAt || 0));
  }, [items, query, proxiesById]);

  const selectedVisibleCount = visibleItems.filter((w) => selectedIds.has(w.id)).length;
  const allSelected = visibleItems.length > 0 && selectedVisibleCount === visibleItems.length;

  const trashVirtualizer = useVirtualizer({
    count: visibleItems.length,
    getScrollElement: () => trashScrollRef.current,
    estimateSize: () => 60,
    overscan: 6,
    getItemKey: (index) => visibleItems[index]?.id ?? index,
    initialRect: INITIAL_VIRTUAL_RECT,
    observeElementRect: observeVirtualContainerRect,
    measureElement: measureVirtualRowElement
  });

  const toggleOne = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  };

  const toggleAllVisible = () => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (allSelected) visibleItems.forEach((w) => next.delete(w.id));
      else visibleItems.forEach((w) => next.add(w.id));
      return next;
    });
  };

  const refreshAll = () => Promise.all([
    queryClient.invalidateQueries({ queryKey: queryKeys.trash.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.groups.all })
  ]);

  const handleRestore = async (ids: string[]) => {
    if (!ids.length || busy) return;
    setBusy(true);
    try {
      const res = await api.restoreTrash(ids);
      await refreshAll();
      const restoredSet = new Set(res.restoredIds);
      setSelectedIds((prev) => new Set(Array.from(prev).filter((id) => !restoredSet.has(id))));
      const failed = res.failed ?? [];
      setFailures(new Map(failed.map(({ id, error }) => [id, error])));
      if (res.count === 0 && failed.length) {
        message.error(`恢复失败：${failed[0].error}`);
      } else if (res.count === 0) {
        message.warning('未恢复任何窗口，所选窗口已不在回收站中');
      } else if (failed.length) {
        message.warning(`已恢复 ${res.count} 个窗口，${failed.length} 个失败：${failed[0].error}`);
      } else if (res.count < ids.length) {
        message.warning(`已恢复 ${res.count} 个窗口，另有 ${ids.length - res.count} 个已不在回收站中`);
      } else {
        message.success(res.count === 1 && res.restored[0]?.name ? `已恢复「${res.restored[0].name}」` : `已恢复 ${res.count} 个窗口`);
      }
    } catch (err) {
      message.error(`恢复失败：${formatApiError(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handlePermanentConfirm = async (target: PermanentDeleteTarget) => {
    if (busy) return;
    setBusy(true);
    try {
      const res = await api.purgeTrash(target.items.map((w) => w.id));
      await refreshAll();
      const done = new Set(res.purgedIds);
      setSelectedIds((prev) => new Set(Array.from(prev).filter((id) => !done.has(id))));
      setPermanentTarget(null);
      setFailures(new Map(res.failed.map(({ id, error }) => [id, error])));
      if (res.count === 0) {
        message.error(`未删除任何窗口：${res.failed[0]?.error || '所选窗口已不在回收站中'}`);
      } else if (res.failed.length) {
        message.warning(`已删除 ${res.count} 个 · 释放 ${fmtBytes(res.freedBytes)}，${res.failed.length} 个失败：${res.failed[0].error}`);
      } else {
        const singleName = target.mode === 'single' ? target.items[0]?.name : '';
        message.success(`${singleName ? `已彻底删除「${singleName}」` : `已彻底删除 ${res.count} 个窗口`} · 释放 ${fmtBytes(res.freedBytes)}`);
      }
    } catch (err) {
      message.error(`彻底删除失败：${formatApiError(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto flex min-h-0 w-full max-w-[1120px] flex-1 flex-col gap-4 px-3 pt-4 pb-5 sm:px-5 sm:pt-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <motion.button
            type="button" whileTap={{ scale: 0.97 }} onClick={onBack}
            className="inline-flex items-center gap-1 whitespace-nowrap rounded-[9px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={secondaryBtn}
          >
            <span>← 返回窗口列表</span>
          </motion.button>
          <div className="flex items-center gap-2">
            <Trash2 className="size-4" style={{ color: 'var(--w-text-muted)' }} />
            <h1 className="text-title-md font-semibold" style={{ color: 'var(--w-text)' }}>回收站</h1>
            <span
              data-testid="trash-count-badge"
              className="t-nums inline-flex min-w-[24px] items-center justify-center rounded-full px-2 py-0.5 text-label-sm font-semibold"
              style={{ background: totalCount > 0 ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)', color: totalCount > 0 ? 'var(--w-brand)' : 'var(--w-text-muted)' }}
            >
              <NumberFlow value={totalCount} />
            </span>
          </div>
        </div>

        <div className="relative flex w-full items-center sm:w-64">
          <Search className="pointer-events-none absolute left-2.5 size-3.5" style={{ color: 'var(--w-text-faint)' }} />
          <input
            type="search" value={query} onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索回收站窗口…" aria-label="搜索回收站窗口" autoComplete="off"
            className="w-full rounded-[9px] py-1.5 pl-8 pr-7 text-body-sm outline-none focus:border-[var(--w-brand)]"
            style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
          />
          {query && (
            <button type="button" aria-label="清空回收站搜索" onClick={() => setQuery('')} className="hit-target-24 absolute right-2 inline-flex items-center justify-center rounded p-0.5 hover:bg-[var(--w-surface-subtle)]" style={{ color: 'var(--w-text-muted)' }}>
              <X className="size-3" />
            </button>
          )}
        </div>
      </div>

      <motion.section initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.2, ease: EASE_OUT }} className="v01-card overflow-hidden" aria-label="回收站概览">
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-body-sm" style={{ color: 'var(--w-text)' }}>
            <span className="font-medium">已暂存 <span className="t-nums"><NumberFlow value={totalCount} /></span> 个窗口（压缩存储）</span>
            <span className="t-mono text-mono-sm" style={{ color: 'var(--w-text-muted)' }}>总占用 {fmtBytes(totalBytes)}</span>
          </div>

          <div className="flex flex-wrap items-center gap-3">
            {selectedIds.size > 0 && (
              <div className="flex flex-wrap items-center gap-2 text-body-sm" style={{ color: 'var(--w-text-secondary)' }}>
                <span className="font-medium" style={{ color: 'var(--w-text)' }}>已选 <span className="t-nums"><NumberFlow value={selectedIds.size} /></span> 项</span>
                <span style={{ color: 'var(--w-text-faint)' }}>·</span>
                <button
                  type="button" disabled={busy} onClick={() => void handleRestore(Array.from(selectedIds))}
                  className="inline-flex items-center gap-1 rounded-[6px] px-1.5 py-0.5 font-medium transition-colors hover:bg-[var(--w-brand-soft)] disabled:opacity-50"
                  style={{ color: 'var(--w-brand)' }}
                >
                  <RotateCcw className="size-3" />
                  <span>恢复选中</span>
                </button>
                <span style={{ color: 'var(--w-text-faint)' }}>·</span>
                <button
                  type="button" disabled={busy} onClick={() => setPermanentTarget({ mode: 'batch', items: items.filter((w) => selectedIds.has(w.id)) })}
                  className="inline-flex items-center gap-1 rounded-[6px] px-1.5 py-0.5 font-medium transition-colors hover:bg-[var(--w-danger-soft)] disabled:opacity-50"
                  style={{ color: 'var(--w-danger)' }}
                >
                  <Trash2 className="size-3" />
                  <span>彻底删除</span>
                </button>
              </div>
            )}
            <motion.button
              type="button" whileTap={{ scale: 0.97 }} disabled={totalCount === 0 || busy}
              onClick={() => setPermanentTarget({ mode: 'empty', items: [...items] })}
              className="inline-flex items-center gap-1.5 rounded-[8px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-danger-soft)] disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent"
              style={{ color: 'var(--w-danger)', border: '1px solid var(--w-border-strong)' }}
            >
              <Trash2 className="size-3.5" />
              <span>清空回收站</span>
            </motion.button>
          </div>
        </div>
      </motion.section>

      {!trashQuery.isLoading && items.length === 0 ? (
        <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.24, ease: EASE_OUT }} className="v01-card flex flex-col items-center justify-center px-6 py-20 text-center">
          <div className="flex size-12 items-center justify-center rounded-[14px]" style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-muted)' }}>
            <Trash2 className="size-6" />
          </div>
          <h2 className="mt-4 text-title-md font-semibold">回收站为空</h2>
          <p className="mt-1.5 max-w-[380px] text-body-sm" style={{ color: 'var(--w-text-muted)' }}>
            删除的窗口会压缩暂存在这里，保留 Cookie 与指纹，随时可以恢复。
          </p>
          <motion.button
            type="button" whileHover={{ scale: 1.02 }} whileTap={{ scale: 0.97 }} transition={SPRING_POP} onClick={onBack}
            className="mt-6 inline-flex items-center gap-2 rounded-[10px] px-5 py-2.5 text-body-sm font-medium"
            style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
          >
            <ArrowLeft className="size-4" />
            <span>返回窗口列表</span>
          </motion.button>
        </motion.div>
      ) : (
        <section className="v01-card flex min-h-0 flex-1 flex-col overflow-hidden" aria-label="回收站窗口列表">
          <AriaTable
            aria-label="回收站窗口列表"
            rowCount={1 + Math.max(visibleItems.length, 1)}
            colCount={5}
            className="flex min-h-0 flex-1 flex-col overflow-hidden"
          >
            <AriaTableRowGroup className="shrink-0">
              <div
                className="flex items-center justify-between gap-2 px-4 py-2.5 text-label-sm font-medium md:hidden"
                style={{ color: 'var(--w-text-faint)', borderBottom: '1px solid var(--w-border)' }}
              >
                <div className="flex items-center gap-2.5">
                  <Checkbox
                    aria-label="全选已删窗口"
                    checked={allSelected ? true : selectedVisibleCount > 0 ? 'indeterminate' : false}
                    onCheckedChange={() => toggleAllVisible()}
                  />
                  <span>全选 ({visibleItems.length})</span>
                </div>
              </div>
              <AriaTableRow
                rowIndex={1}
                className="hidden items-center gap-3 px-4 py-2.5 text-label-sm font-medium md:grid md:grid-cols-12"
                style={{ color: 'var(--w-text-faint)', borderBottom: '1px solid var(--w-border)' }}
              >
                <AriaTableColumnHeader className="flex items-center gap-2.5 md:col-span-4">
                  <Checkbox
                    aria-label="全选回收站窗口"
                    checked={allSelected ? true : selectedVisibleCount > 0 ? 'indeterminate' : false}
                    onCheckedChange={() => toggleAllVisible()}
                  />
                  <span>窗口与原备注</span>
                </AriaTableColumnHeader>
                <AriaTableColumnHeader className="md:col-span-3">原代理</AriaTableColumnHeader>
                <AriaTableColumnHeader className="md:col-span-2">删除时间</AriaTableColumnHeader>
                <AriaTableColumnHeader className="md:col-span-1">占用空间</AriaTableColumnHeader>
                <AriaTableColumnHeader className="text-right md:col-span-2">操作</AriaTableColumnHeader>
              </AriaTableRow>
            </AriaTableRowGroup>

            <ScrollArea responsive role="rowgroup" ref={trashScrollRef} style={{ borderColor: 'var(--w-border)' }}>
              {trashQuery.isLoading ? (
                <AriaTableRow rowIndex={2}>
                  <AriaTableCell colSpan={5} className="py-14 text-center text-body-sm" style={{ color: 'var(--w-text-muted)' }}>
                    <LiveStatus>正在加载回收站…</LiveStatus>
                  </AriaTableCell>
                </AriaTableRow>
              ) : visibleItems.length === 0 ? (
                <AriaTableRow rowIndex={2}>
                  <AriaTableCell colSpan={5} className="flex flex-col items-center gap-2 py-12 text-center text-body-sm" style={{ color: 'var(--w-text-muted)' }}>
                    <LiveStatus>没有符合搜索条件的已删窗口</LiveStatus>
                    <button type="button" onClick={() => setQuery('')} className="text-label-md font-medium hover:underline" style={{ color: 'var(--w-brand)' }}>
                      清除搜索条件
                    </button>
                  </AriaTableCell>
                </AriaTableRow>
              ) : (
                <div
                  style={{
                    height: `${trashVirtualizer.getTotalSize()}px`,
                    width: '100%',
                    position: 'relative'
                  }}
                >
                  {trashVirtualizer.getVirtualItems().map((virtualRow) => {
                    const w = visibleItems[virtualRow.index];
                    if (!w) return null;
                    const checked = selectedIds.has(w.id);
                    const p = w.proxy || (w.proxyId ? proxiesById.get(w.proxyId) || null : null);
                    const proxyText = formatTrashProxy(p);
                    const deletedText = formatDeletedRelativeTime(w.deletedAt);
                    const sizeText = fmtBytes(profileBytesOf(w));
                    return (
                      <div
                        key={w.id}
                        ref={trashVirtualizer.measureElement}
                        data-index={virtualRow.index}
                        role="row"
                        aria-rowindex={virtualRow.index + 2}
                        data-trash-row={w.id}
                        className="grid min-h-[60px] grid-cols-1 items-start gap-2 overflow-hidden px-4 py-3 transition-colors hover:bg-[var(--w-surface-hover)] md:grid-cols-12 md:items-center md:gap-3 md:py-2.5"
                        style={{
                          position: 'absolute',
                          top: 0,
                          left: 0,
                          width: '100%',
                          transform: `translateY(${virtualRow.start}px)`,
                          borderTop: virtualRow.index > 0 ? '1px solid var(--w-border)' : undefined,
                          background: checked ? 'var(--w-surface-subtle)' : undefined
                        }}
                      >
                        <div role="cell" className="flex min-w-0 items-center gap-2.5 md:col-span-4">
                          <Checkbox
                            aria-label={`选择 ${w.name}`}
                            checked={checked}
                            onCheckedChange={() => toggleOne(w.id)}
                          />
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-body-md font-medium leading-snug" style={{ color: 'var(--w-text)' }}>{w.name}</p>
                            <p className="truncate text-label-sm leading-snug" style={{ color: 'var(--w-text-faint)' }}>{w.remark || '无备注'}</p>
                            <LiveStatus politeness="assertive" active={failures.has(w.id)}>
                              {failures.has(w.id) && <p className="break-words [overflow-wrap:anywhere] text-label-sm leading-snug" style={{ color: 'var(--w-danger)' }}>{failures.get(w.id)}</p>}
                            </LiveStatus>
                          </div>
                        </div>
                        <div role="cell" aria-label={`原代理：${proxyText}`} className="min-w-0 pl-7 md:col-span-3 md:pl-0">
                          <span className="mr-1.5 text-label-sm md:hidden" style={{ color: 'var(--w-text-faint)' }}>原代理</span>
                          <span className="t-mono break-words [overflow-wrap:anywhere] text-mono-sm leading-snug" style={{ color: 'var(--w-text-secondary)' }}>{proxyText}</span>
                        </div>
                        <div role="cell" aria-label={`删除时间：${deletedText}`} className="pl-7 md:col-span-2 md:pl-0">
                          <span className="mr-1.5 text-label-sm md:hidden" style={{ color: 'var(--w-text-faint)' }}>删除时间</span>
                          <span className="whitespace-nowrap text-label-md" style={{ color: 'var(--w-text-secondary)' }}>{deletedText}</span>
                        </div>
                        <div role="cell" aria-label={`占用空间：${sizeText}`} className="pl-7 md:col-span-1 md:pl-0">
                          <span className="mr-1.5 text-label-sm md:hidden" style={{ color: 'var(--w-text-faint)' }}>占用空间</span>
                          <span className="t-mono whitespace-nowrap text-mono-sm" style={{ color: 'var(--w-text-secondary)' }}>{sizeText}</span>
                        </div>
                        <div role="cell" className="flex flex-wrap items-center justify-end gap-1.5 pt-1 md:col-span-2 md:pt-0">
                          <button
                            type="button" disabled={busy} aria-label={`恢复 ${w.name}`} onClick={() => void handleRestore([w.id])}
                            className="inline-flex items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-label-md font-medium disabled:opacity-50 md:px-2"
                            style={{ background: 'var(--w-accent-soft)', color: 'var(--w-text)' }}
                          >
                            <RotateCcw className="size-3 shrink-0" />
                            <span>恢复</span>
                          </button>
                          <button
                            type="button" disabled={busy} aria-label={`彻底删除 ${w.name}`} onClick={() => setPermanentTarget({ mode: 'single', items: [w] })}
                            className="inline-flex items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-label-md font-medium transition-colors hover:bg-[var(--w-danger-soft)] disabled:opacity-50 md:px-2"
                            style={{ color: 'var(--w-danger)' }}
                          >
                            <Trash2 className="size-3 shrink-0" />
                            <span>彻底删除</span>
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </ScrollArea>
          </AriaTable>
        </section>
      )}

      <PermanentDeleteModal
        target={permanentTarget} busy={busy}
        onClose={() => setPermanentTarget(null)}
        onConfirm={(t) => void handlePermanentConfirm(t)}
      />
    </div>
  );
}

export default TrashView;
