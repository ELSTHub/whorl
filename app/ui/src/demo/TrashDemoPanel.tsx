import { useEffect, useId, useMemo, useState, type CSSProperties } from 'react';
import NumberFlow from '@number-flow/react';
import {
  AlertTriangle,
  ArrowLeft,
  ChevronUp,
  HardDrive,
  RotateCcw,
  Search,
  Trash2,
  X
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { fmtDemoBytes, type V01WindowProfile } from './mockData';
import { EASE_OUT, SPRING_POP, staggerDelay } from './motion';

export type TrashRetention = 'manual' | '7' | '30';
export type TrashOpenMode = 'modal' | 'page' | 'inline';
export type PermanentDeleteMode = 'single' | 'batch' | 'empty';

export interface PermanentDeleteTarget {
  mode: PermanentDeleteMode;
  ids: string[];
}

export type TrashBadgeTone = 'neutral' | 'warning' | 'danger';

export interface TrashRetentionBadgeInfo {
  label: string;
  tone: TrashBadgeTone;
  remainingDays: number | null;
}

export const TRASH_RETENTION_OPTIONS: Array<{ value: TrashRetention; label: string }> = [
  { value: 'manual', label: '手动清理（默认）' },
  { value: '7', label: '7 天后提示清理' },
  { value: '30', label: '30 天后提示清理' }
];

const DAY_MS = 24 * 60 * 60 * 1000;
const DEFAULT_PROFILE_BYTES = 256 * 1024 * 1024;

export function getWindowProfileBytes(w: Pick<V01WindowProfile, 'profileSizeBytes'>): number {
  return w.profileSizeBytes ?? DEFAULT_PROFILE_BYTES;
}

/** Retention status badge text & tone for a trashed window */
export function getTrashRetentionBadge(
  item: Pick<V01WindowProfile, 'deletedAt'>,
  retention: TrashRetention,
  now: number = Date.now()
): TrashRetentionBadgeInfo {
  if (retention === 'manual') {
    return { label: '手动清理 · 永久保留', tone: 'neutral', remainingDays: null };
  }
  const limitDays = retention === '7' ? 7 : 30;
  const deletedAt = item.deletedAt ?? now;
  const remainingDays = limitDays - Math.max(0, now - deletedAt) / DAY_MS;
  if (remainingDays <= 0) {
    return { label: '已到期（建议清理）', tone: 'danger', remainingDays };
  }
  if (remainingDays <= 5) {
    return { label: `仅剩 ${Math.max(1, Math.ceil(remainingDays))} 天`, tone: 'warning', remainingDays };
  }
  return { label: `剩余 ${Math.ceil(remainingDays)} 天`, tone: 'neutral', remainingDays };
}

/** Relative deletion time label (刚刚 / N 分钟前 / N 小时前 / N 天前) */
export function formatDeletedRelativeTime(deletedAt?: number, now: number = Date.now()): string {
  if (!deletedAt || !Number.isFinite(deletedAt)) return '刚刚';
  const elapsedMin = Math.floor(Math.max(0, now - deletedAt) / (60 * 1000));
  if (elapsedMin < 1) return '刚刚';
  if (elapsedMin < 60) return `${elapsedMin} 分钟前`;
  const hours = Math.floor(elapsedMin / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

function badgeStyle(tone: TrashBadgeTone): CSSProperties {
  if (tone === 'danger') {
    return { background: 'var(--w-danger-soft)', color: 'var(--w-danger)' };
  }
  if (tone === 'warning') {
    return { background: 'var(--w-warning-soft)', color: 'var(--w-warning)' };
  }
  return {
    background: 'var(--w-surface-subtle)',
    color: 'var(--w-text-muted)',
    border: '1px solid var(--w-border)'
  };
}

function formatProxyLine(w: V01WindowProfile): string {
  if (w.proxyMode === 'direct') return '直连';
  if (w.proxyMode === 'system') return '系统代理';
  return `${w.proxyMode.toUpperCase()} · ${w.proxyHost}:${w.proxyPort}`;
}

function RetentionSelect({
  value,
  onChange,
  id
}: {
  value: TrashRetention;
  onChange: (value: TrashRetention) => void;
  id?: string;
}) {
  return (
    <label className="inline-flex items-center gap-1.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }} htmlFor={id}>
      <span>保留策略</span>
      <select
        id={id}
        value={value}
        onChange={(e) => onChange(e.target.value as TrashRetention)}
        className="cursor-pointer rounded-[8px] px-2.5 py-1 text-[12px] font-medium outline-none transition-colors focus:border-[var(--w-brand)]"
        style={{
          background: 'var(--w-surface)',
          color: 'var(--w-text)',
          border: '1px solid var(--w-border-strong)'
        }}
      >
        {TRASH_RETENTION_OPTIONS.map((opt) => (
          <option key={opt.value} value={opt.value}>
            {opt.label}
          </option>
        ))}
      </select>
    </label>
  );
}

/* ==========================================================================
   TrashBanner — 顶部概览 + 保留策略 + 批量操作（可嵌入弹窗 / 独立页 / 内嵌卡）
   ========================================================================== */
export interface TrashBannerProps {
  totalCount: number;
  totalBytes: number;
  retention: TrashRetention;
  onChangeRetention: (value: TrashRetention) => void;
  selectedCount: number;
  onRestoreSelected: () => void;
  onDeleteSelected: () => void;
  onRequestEmptyTrash: () => void;
  showBackButton?: boolean;
  backLabel?: string;
  onBack?: () => void;
  /** Render without outer v01-card border/shadow so it nests cleanly in another container */
  embedded?: boolean;
}

export function TrashBanner({
  totalCount,
  totalBytes,
  retention,
  onChangeRetention,
  selectedCount,
  onRestoreSelected,
  onDeleteSelected,
  onRequestEmptyTrash,
  showBackButton,
  backLabel = '返回列表',
  onBack,
  embedded = false
}: TrashBannerProps) {
  const selectId = useId();
  const shouldShowBack = showBackButton ?? Boolean(onBack);

  return (
    <motion.section
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: EASE_OUT }}
      className={embedded ? 'overflow-hidden' : 'v01-card overflow-hidden'}
      aria-label="回收站概览"
    >
      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
          <div className="flex items-center gap-2.5">
            <div
              className="flex size-8 items-center justify-center rounded-[9px]"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)' }}
            >
              <Trash2 className="size-4" />
            </div>
            <div>
              <div className="flex items-center gap-1.5 text-[13px] font-semibold" style={{ color: 'var(--w-text)' }}>
                <span>已暂存</span>
                <span className="t-nums">
                  <NumberFlow value={totalCount} />
                </span>
                <span>个窗口</span>
              </div>
              <p className="t-mono text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                总占用 {fmtDemoBytes(totalBytes)}
              </p>
            </div>
          </div>

          <RetentionSelect value={retention} onChange={onChangeRetention} id={selectId} />
        </div>

        <div className="flex items-center gap-2">
          {shouldShowBack && onBack && (
            <button
              type="button"
              onClick={onBack}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1.5 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
              style={{ color: 'var(--w-text-secondary)' }}
            >
              {backLabel === '收起' ? <ChevronUp className="size-3.5" /> : <ArrowLeft className="size-3.5" />}
              <span>{backLabel}</span>
            </button>
          )}
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            disabled={totalCount === 0}
            onClick={onRequestEmptyTrash}
            className="inline-flex items-center gap-1.5 rounded-[8px] px-3 py-1.5 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-danger-soft)] disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent"
            style={{
              color: 'var(--w-danger)',
              border: '1px solid var(--w-border-strong)'
            }}
          >
            <Trash2 className="size-3.5" />
            <span>清空回收站</span>
          </motion.button>
        </div>
      </div>

      <AnimatePresence initial={false}>
        {selectedCount > 0 && (
          <motion.div
            key="trash-selection-bar"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: 'auto' }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="overflow-hidden"
          >
            <div
              className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 text-[12.5px]"
              style={{
                background: 'var(--w-brand-soft)',
                borderTop: '1px solid var(--w-border)',
                color: 'var(--w-text-secondary)'
              }}
            >
              <div className="flex flex-wrap items-center gap-2">
                <span className="font-medium" style={{ color: 'var(--w-text)' }}>
                  已选 <span className="t-nums"><NumberFlow value={selectedCount} /></span> 项
                </span>
                <span style={{ color: 'var(--w-text-faint)' }}>·</span>
                <button
                  type="button"
                  onClick={onRestoreSelected}
                  className="inline-flex items-center gap-1 rounded-[6px] px-2 py-0.5 font-medium transition-colors hover:bg-[var(--w-surface)]"
                  style={{ color: 'var(--w-brand)' }}
                >
                  <RotateCcw className="size-3" />
                  <span>恢复选中</span>
                </button>
                <span style={{ color: 'var(--w-text-faint)' }}>·</span>
                <button
                  type="button"
                  onClick={onDeleteSelected}
                  className="inline-flex items-center gap-1 rounded-[6px] px-2 py-0.5 font-medium transition-colors hover:bg-[var(--w-danger-soft)]"
                  style={{ color: 'var(--w-danger)' }}
                >
                  <Trash2 className="size-3" />
                  <span>彻底删除</span>
                </button>
              </div>
              <span className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                恢复后保留原指纹、Cookie 与代理配置
              </span>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.section>
  );
}

/* ==========================================================================
   TrashListView — 12 列回收站列表（3 / 3 / 3 / 1 / 2）
   ========================================================================== */
export interface TrashListViewProps {
  items: V01WindowProfile[];
  totalCount: number;
  retention: TrashRetention;
  selectedIds: Set<string>;
  onToggleSelect: (id: string) => void;
  onToggleSelectAll: () => void;
  onRestore: (id: string) => void;
  onRequestPermanentDelete: (ids: string[]) => void;
  onBackToList?: () => void;
  backLabel?: string;
  onClearQuery?: () => void;
  embedded?: boolean;
}

export function TrashListView({
  items,
  totalCount,
  retention,
  selectedIds,
  onToggleSelect,
  onToggleSelectAll,
  onRestore,
  onRequestPermanentDelete,
  onBackToList,
  backLabel = '返回窗口列表',
  onClearQuery,
  embedded = false
}: TrashListViewProps) {
  const selectedVisibleCount = items.filter((w) => selectedIds.has(w.id)).length;
  const allSelected = items.length > 0 && selectedVisibleCount === items.length;

  if (totalCount === 0) {
    return (
      <motion.div
        initial={{ opacity: 0, y: 10 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.24, ease: EASE_OUT }}
        className={
          embedded
            ? 'flex flex-col items-center justify-center px-6 py-12 text-center'
            : 'v01-card flex flex-col items-center justify-center px-6 py-20 text-center'
        }
      >
        <div
          className="flex size-12 items-center justify-center rounded-[14px]"
          style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-muted)' }}
        >
          <Trash2 className="size-6" />
        </div>
        <h2 className="mt-4 text-[16px] font-semibold">回收站为空</h2>
        <p className="mt-1.5 max-w-[380px] text-[13px]" style={{ color: 'var(--w-text-muted)' }}>
          删除窗口后会先移入这里，本地 Profile（Cookie、登录态与指纹）会被保留，可随时恢复。
        </p>
        {onBackToList && (
          <motion.button
            type="button"
            whileHover={{ scale: 1.02 }}
            whileTap={{ scale: 0.97 }}
            transition={SPRING_POP}
            onClick={onBackToList}
            className="mt-6 inline-flex items-center gap-2 rounded-[10px] px-5 py-2.5 text-[13px] font-medium"
            style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
          >
            <ArrowLeft className="size-4" />
            <span>{backLabel}</span>
          </motion.button>
        )}
      </motion.div>
    );
  }

  return (
    <section className={embedded ? 'overflow-hidden' : 'v01-card overflow-hidden'} aria-label="回收站窗口列表">
      <div
        className="hidden grid-cols-12 items-center gap-3 px-4 py-2.5 text-[11.5px] font-medium md:grid"
        style={{
          color: 'var(--w-text-faint)',
          borderBottom: '1px solid var(--w-border)'
        }}
      >
        <div className="col-span-3 flex items-center gap-2.5">
          <input
            type="checkbox"
            aria-label="全选回收站窗口"
            checked={allSelected}
            ref={(el) => {
              if (el) el.indeterminate = selectedVisibleCount > 0 && !allSelected;
            }}
            onChange={onToggleSelectAll}
            className="size-3.5 shrink-0 cursor-pointer accent-[var(--w-accent)]"
          />
          <span>窗口与原备注</span>
        </div>
        <div className="col-span-3">原代理</div>
        <div className="col-span-3">删除时间与保留状态</div>
        <div className="col-span-1">占用空间</div>
        <div className="col-span-2 text-right">操作</div>
      </div>

      {/* Mobile select-all bar */}
      {items.length > 0 && (
        <div
          className="flex items-center gap-2 px-4 py-2 text-[12px] md:hidden"
          style={{ color: 'var(--w-text-muted)', borderBottom: '1px solid var(--w-border)' }}
        >
          <input
            type="checkbox"
            aria-label="全选回收站窗口"
            checked={allSelected}
            onChange={onToggleSelectAll}
            className="size-3.5 accent-[var(--w-accent)]"
          />
          <span>全选（{items.length}）</span>
        </div>
      )}

      <div className="divide-y" style={{ borderColor: 'var(--w-border)' }}>
        <AnimatePresence initial={false} mode="popLayout">
          {items.length === 0 ? (
            <motion.div
              key="trash-no-match"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              className="flex flex-col items-center gap-2.5 py-12 text-center text-[13px]"
              style={{ color: 'var(--w-text-muted)' }}
            >
              <span>没有符合搜索条件的已删窗口</span>
              {onClearQuery && (
                <button
                  type="button"
                  onClick={onClearQuery}
                  className="text-[12px] font-medium hover:underline"
                  style={{ color: 'var(--w-brand)' }}
                >
                  清除搜索条件
                </button>
              )}
            </motion.div>
          ) : (
            items.map((w, idx) => {
              const badge = getTrashRetentionBadge(w, retention);
              const checked = selectedIds.has(w.id);
              return (
                <motion.div
                  key={w.id}
                  layout="position"
                  initial={{ opacity: 0, y: 6 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{
                    opacity: 0,
                    height: 0,
                    overflow: 'hidden',
                    transition: { duration: 0.18, ease: EASE_OUT }
                  }}
                  transition={{ duration: 0.2, delay: staggerDelay(idx), ease: EASE_OUT }}
                  className="grid min-h-[60px] grid-cols-1 items-center gap-2.5 px-4 py-2.5 transition-colors hover:bg-[var(--w-surface-hover)] md:grid-cols-12 md:gap-3"
                  style={{
                    borderColor: 'var(--w-border)',
                    background: checked ? 'var(--w-surface-subtle)' : undefined
                  }}
                >
                  {/* Name + Remark */}
                  <div className="col-span-3 flex min-w-0 items-center gap-2.5">
                    <input
                      type="checkbox"
                      aria-label={`选择 ${w.name}`}
                      checked={checked}
                      onChange={() => onToggleSelect(w.id)}
                      className="size-3.5 shrink-0 cursor-pointer accent-[var(--w-accent)]"
                    />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13.5px] font-medium leading-snug" style={{ color: 'var(--w-text)' }}>
                        {w.name}
                      </p>
                      <p className="truncate text-[11.5px] leading-snug" style={{ color: 'var(--w-text-faint)' }}>
                        {w.remark || '无备注'}
                      </p>
                    </div>
                  </div>

                  {/* Original Proxy */}
                  <div className="col-span-3 min-w-0">
                    <span
                      className="t-mono block truncate text-[11.5px]"
                      title={formatProxyLine(w)}
                      style={{ color: 'var(--w-text-secondary)' }}
                    >
                      {formatProxyLine(w)}
                    </span>
                  </div>

                  {/* Deleted Time + Retention Badge */}
                  <div className="col-span-3 flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="shrink-0 text-[12px]" style={{ color: 'var(--w-text-secondary)' }}>
                      {formatDeletedRelativeTime(w.deletedAt)}
                    </span>
                    <span
                      className="inline-flex items-center whitespace-nowrap rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                      style={badgeStyle(badge.tone)}
                    >
                      {badge.label}
                    </span>
                  </div>

                  {/* Size */}
                  <div className="col-span-1">
                    <span className="t-mono whitespace-nowrap text-[12px]" style={{ color: 'var(--w-text-secondary)' }}>
                      {fmtDemoBytes(getWindowProfileBytes(w))}
                    </span>
                  </div>

                  {/* Actions */}
                  <div className="col-span-2 flex items-center justify-end gap-1.5">
                    <motion.button
                      type="button"
                      whileTap={{ scale: 0.95 }}
                      transition={SPRING_POP}
                      onClick={() => onRestore(w.id)}
                      className="inline-flex items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[12px] font-medium"
                      style={{
                        background: 'var(--w-accent-soft)',
                        color: 'var(--w-text)'
                      }}
                    >
                      <RotateCcw className="size-3" />
                      <span>恢复</span>
                    </motion.button>
                    <motion.button
                      type="button"
                      whileTap={{ scale: 0.95 }}
                      transition={SPRING_POP}
                      onClick={() => onRequestPermanentDelete([w.id])}
                      className="inline-flex items-center gap-1 whitespace-nowrap rounded-[8px] px-2 py-1 text-[12px] font-medium transition-colors hover:bg-[var(--w-danger-soft)]"
                      style={{ color: 'var(--w-danger)' }}
                    >
                      <Trash2 className="size-3" />
                      <span>彻底删除</span>
                    </motion.button>
                  </div>
                </motion.div>
              );
            })
          )}
        </AnimatePresence>
      </div>
    </section>
  );
}

/* ==========================================================================
   TrashModal — 方式 1：居中大弹窗（max-w-[980px] / max-h-[82vh]）
   ========================================================================== */
export interface TrashModalProps {
  open: boolean;
  items: V01WindowProfile[];
  retention: TrashRetention;
  onChangeRetention: (value: TrashRetention) => void;
  onClose: () => void;
  onRestore: (id: string) => void;
  onRestoreBatch: (ids: string[]) => void;
  onRequestPermanentDelete: (ids: string[]) => void;
  onRequestEmptyTrash: () => void;
  disableEscape?: boolean;
}

export function TrashModal({
  open,
  items,
  retention,
  onChangeRetention,
  onClose,
  onRestore,
  onRestoreBatch,
  onRequestPermanentDelete,
  onRequestEmptyTrash,
  disableEscape = false
}: TrashModalProps) {
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [query, setQuery] = useState('');

  // Prune stale selection when items leave trash
  useEffect(() => {
    setSelectedIds((prev) => {
      const valid = new Set(items.map((w) => w.id));
      const next = new Set(Array.from(prev).filter((id) => valid.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [items]);

  // Reset local search & selection when closed
  useEffect(() => {
    if (!open) {
      setSelectedIds(new Set());
      setQuery('');
    }
  }, [open]);

  // Esc closes TrashModal unless a higher-layer modal is open
  useEffect(() => {
    if (!open || disableEscape) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (disableEscape || document.querySelector('[data-modal-layer]')) return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, disableEscape, onClose]);

  const totalBytes = useMemo(
    () => items.reduce((sum, w) => sum + getWindowProfileBytes(w), 0),
    [items]
  );

  const visibleItems = useMemo(() => {
    const q = query.trim().toLowerCase();
    return items
      .filter((w) =>
        q
          ? `${w.name} ${w.remark} ${w.proxyHost} ${w.proxyPort} ${w.exitIp} ${w.exitCity}`
              .toLowerCase()
              .includes(q)
          : true
      )
      .slice()
      .sort((a, b) => (b.deletedAt ?? 0) - (a.deletedAt ?? 0));
  }, [items, query]);

  const toggleOne = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggleAllVisible = () => {
    const allVisibleSelected =
      visibleItems.length > 0 && visibleItems.every((w) => selectedIds.has(w.id));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        visibleItems.forEach((w) => next.delete(w.id));
      } else {
        visibleItems.forEach((w) => next.add(w.id));
      }
      return next;
    });
  };

  const handleRestoreOne = (id: string) => {
    onRestore(id);
    setSelectedIds((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  };

  const handleRestoreSelected = () => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    onRestoreBatch(ids);
    setSelectedIds(new Set());
  };

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4" role="presentation">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            onClick={onClose}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />

          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="回收站"
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="v01-modal relative z-10 flex max-h-[82vh] w-full max-w-[980px] flex-col overflow-hidden"
          >
            {/* Modal Header */}
            <div
              className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5"
              style={{ borderBottom: '1px solid var(--w-border)' }}
            >
              <div className="flex items-center gap-3">
                <div
                  className="flex size-9 items-center justify-center rounded-[10px]"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)' }}
                >
                  <Trash2 className="size-4" />
                </div>
                <div>
                  <div className="flex items-center gap-2">
                    <h2 className="text-[15.5px] font-semibold leading-tight" style={{ color: 'var(--w-text)' }}>
                      回收站
                    </h2>
                    <span
                      className="t-nums inline-flex min-w-[22px] items-center justify-center rounded-full px-1.5 py-0.5 text-[11px] font-semibold"
                      style={{
                        background: items.length > 0 ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                        color: items.length > 0 ? 'var(--w-brand)' : 'var(--w-text-muted)'
                      }}
                    >
                      <NumberFlow value={items.length} />
                    </span>
                  </div>
                  <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                    已删窗口的 Profile 暂存于此
                  </p>
                </div>
              </div>

              <div className="flex items-center gap-2">
                <div className="relative flex w-52 items-center">
                  <Search
                    className="pointer-events-none absolute left-2.5 size-3.5"
                    style={{ color: 'var(--w-text-faint)' }}
                  />
                  <input
                    type="search"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    placeholder="搜索已删窗口…"
                    aria-label="搜索回收站窗口"
                    className="w-full rounded-[8px] py-1.5 pl-8 pr-7 text-[12px] outline-none focus:border-[var(--w-brand)]"
                    style={{
                      background: 'var(--w-surface-subtle)',
                      color: 'var(--w-text)',
                      border: '1px solid var(--w-border)'
                    }}
                  />
                  {query && (
                    <button
                      type="button"
                      aria-label="清空回收站搜索"
                      onClick={() => setQuery('')}
                      className="absolute right-2 rounded p-0.5 hover:bg-[var(--w-surface)]"
                      style={{ color: 'var(--w-text-muted)' }}
                    >
                      <X className="size-3" />
                    </button>
                  )}
                </div>

                <button
                  type="button"
                  aria-label="关闭回收站"
                  onClick={onClose}
                  className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  <X className="size-4" />
                </button>
              </div>
            </div>

            {/* Modal Body (internal scroll) */}
            <div className="whorl-scroll flex flex-1 flex-col gap-3 overflow-y-auto px-4 py-3.5">
              <TrashBanner
                embedded
                totalCount={items.length}
                totalBytes={totalBytes}
                retention={retention}
                onChangeRetention={onChangeRetention}
                selectedCount={selectedIds.size}
                onRestoreSelected={handleRestoreSelected}
                onDeleteSelected={() => onRequestPermanentDelete(Array.from(selectedIds))}
                onRequestEmptyTrash={onRequestEmptyTrash}
                showBackButton={false}
                backLabel="返回列表"
                onBack={onClose}
              />
              <div
                className="overflow-hidden rounded-[10px] border"
                style={{ borderColor: 'var(--w-border)' }}
              >
                <TrashListView
                  embedded
                  items={visibleItems}
                  totalCount={items.length}
                  retention={retention}
                  selectedIds={selectedIds}
                  onToggleSelect={toggleOne}
                  onToggleSelectAll={toggleAllVisible}
                  onRestore={handleRestoreOne}
                  onRequestPermanentDelete={onRequestPermanentDelete}
                  onBackToList={onClose}
                  backLabel="返回窗口列表"
                  onClearQuery={query ? () => setQuery('') : undefined}
                />
              </div>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   PermanentDeleteModal — 彻底删除二次确认（单条 / 批量 / 清空）
   ========================================================================== */
export interface PermanentDeleteModalProps {
  target: PermanentDeleteTarget | null;
  trashWindows: V01WindowProfile[];
  onClose: () => void;
  onConfirm: (target: PermanentDeleteTarget) => void;
}

export function PermanentDeleteModal({
  target,
  trashWindows,
  onClose,
  onConfirm
}: PermanentDeleteModalProps) {
  useEffect(() => {
    if (!target) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [target, onClose]);

  const victims = useMemo(() => {
    if (!target) return [];
    if (target.mode === 'empty') return trashWindows;
    const ids = new Set(target.ids);
    return trashWindows.filter((w) => ids.has(w.id));
  }, [target, trashWindows]);

  const totalBytes = useMemo(
    () => victims.reduce((sum, w) => sum + getWindowProfileBytes(w), 0),
    [victims]
  );

  const count = victims.length;
  const mode = target?.mode ?? 'single';
  const title =
    mode === 'empty'
      ? '清空回收站？'
      : mode === 'batch'
        ? `彻底删除选中的 ${count} 个窗口？`
        : `彻底删除「${victims[0]?.name ?? target?.ids[0] ?? ''}」？`;

  const confirmLabel =
    mode === 'empty' ? '确认清空' : mode === 'batch' ? `彻底删除 ${count} 项` : '彻底删除';

  return (
    <AnimatePresence>
      {target && (
        <div className="fixed inset-0 z-[60] flex items-center justify-center p-4" data-modal-layer="true">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={onClose}
            className="fixed inset-0 bg-black/40 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={title}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[420px] p-5"
          >
            <div className="flex items-start gap-3">
              <div
                className="flex size-9 shrink-0 items-center justify-center rounded-[10px]"
                style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}
              >
                <Trash2 className="size-4" />
              </div>
              <div className="min-w-0 flex-1">
                <h2 className="text-[15px] font-semibold" style={{ color: 'var(--w-text)' }}>
                  {title}
                </h2>
                <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  {mode === 'empty'
                    ? `回收站中全部 ${count} 个已删窗口的本地 Profile 将被清除。`
                    : mode === 'batch'
                      ? `选中的 ${count} 个已删窗口的本地 Profile 将被清除。`
                      : '该窗口的本地 Profile 目录（Cookie、登录态与指纹）将被永久清除。'}
                </p>
              </div>
            </div>

            {/* Target preview for batch / empty */}
            {(mode === 'batch' || mode === 'empty') && victims.length > 0 && (
              <div
                className="mt-3.5 flex flex-wrap gap-1.5 rounded-[10px] p-2.5"
                style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}
              >
                {victims.slice(0, 5).map((w) => (
                  <span
                    key={w.id}
                    className="max-w-[180px] truncate rounded-[6px] px-2 py-0.5 text-[11.5px]"
                    style={{ background: 'var(--w-surface)', color: 'var(--w-text-secondary)' }}
                  >
                    {w.name}
                  </span>
                ))}
                {victims.length > 5 && (
                  <span className="px-1.5 py-0.5 text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                    等 {count} 个窗口
                  </span>
                )}
              </div>
            )}

            {/* Expected disk space release */}
            <div
              className="mt-4 flex items-center justify-between rounded-[10px] px-3.5 py-2.5"
              style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}
            >
              <span className="inline-flex items-center gap-2 text-[12.5px]" style={{ color: 'var(--w-text-secondary)' }}>
                <HardDrive className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
                预计释放磁盘空间
              </span>
              <span className="t-mono text-[15px] font-semibold" style={{ color: 'var(--w-text)' }}>
                {fmtDemoBytes(totalBytes)}
              </span>
            </div>

            {/* Irreversible warning */}
            <div
              className="mt-3 flex items-start gap-2 rounded-[10px] px-3 py-2.5 text-[12px] leading-relaxed"
              style={{
                background: 'var(--w-danger-soft)',
                color: 'var(--w-danger)'
              }}
            >
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>
                <strong className="font-semibold">不可恢复：</strong>
                删除后 Cookie、登录态与指纹数据将无法找回，建议先导出 .whorl 备份。
              </span>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={count === 0}
                onClick={() => onConfirm(target)}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium text-white disabled:opacity-50"
                style={{ background: 'var(--w-danger)' }}
              >
                <Trash2 className="size-3.5" />
                <span>{confirmLabel}</span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
