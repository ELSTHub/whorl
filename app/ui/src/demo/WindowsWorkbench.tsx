import { useEffect, useMemo, useRef, useState } from 'react';
import NumberFlow from '@number-flow/react';
import {
  AlertTriangle,
  AppWindow,
  Archive,
  ArrowLeft,
  ChevronUp,
  Globe,
  Loader2,
  Monitor,
  MoreHorizontal,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Trash2,
  Upload,
  X
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { fmtDemoBytes, type V01WindowProfile } from './mockData';
import { EASE_OUT, SPRING_GLIDE, SPRING_POP, staggerDelay } from './motion';
import {
  TrashBanner,
  TrashListView,
  getWindowProfileBytes,
  type TrashOpenMode,
  type TrashRetention
} from './TrashDemoPanel';

export type StatusFilter = 'all' | 'running';

export interface WindowsWorkbenchProps {
  windows: V01WindowProfile[];
  pendingIds: Set<string>;
  pulseId: string | null;
  backendDown: boolean;
  restartingBackend: boolean;
  onRestartBackend: () => void;
  onToggleRun: (win: V01WindowProfile) => void;
  onNewWindow: () => void;
  onEditWindow: (win: V01WindowProfile) => void;
  onRiskCheck: (win: V01WindowProfile) => void;
  onExportBundle: (win: V01WindowProfile) => void;
  onImportBundle: () => void;
  onRequestDelete: (win: V01WindowProfile) => void;
  // Trash linkage (optional so original callers keep compiling)
  trashWindows?: V01WindowProfile[];
  trashOpenMode?: TrashOpenMode;
  onChangeTrashOpenMode?: (mode: TrashOpenMode) => void;
  trashOpen?: boolean;
  onChangeTrashOpen?: (open: boolean) => void;
  retentionDays?: TrashRetention;
  onChangeRetention?: (value: TrashRetention) => void;
  onRestoreWindow?: (id: string) => void;
  onRestoreBatch?: (ids: string[]) => void;
  onRequestPermanentDelete?: (ids: string[]) => void;
  onRequestEmptyTrash?: () => void;
  statusFilter?: StatusFilter;
  onChangeStatusFilter?: (filter: StatusFilter) => void;
}

function formatProxyLine(w: V01WindowProfile): string {
  if (w.proxyMode === 'direct') return '直连';
  if (w.proxyMode === 'system') return '系统代理';
  return `${w.proxyMode.toUpperCase()} · ${w.proxyHost}:${w.proxyPort}`;
}

/**
 * §3.1 Main View A: Windows Workbench (/)
 * - Single-row toolbar: Search (Ctrl/Cmd+K focuses here) + All/Running segmented filter
 * - Right toolbar: Import + Recycle Bin (badge, always visible) + New Window
 * - Trash open modes: modal (handled by DemoApp) / page (standalone view) / inline (expandable card)
 */
export function WindowsWorkbench({
  windows,
  pendingIds,
  pulseId,
  backendDown,
  restartingBackend,
  onRestartBackend,
  onToggleRun,
  onNewWindow,
  onEditWindow,
  onRiskCheck,
  onExportBundle,
  onImportBundle,
  onRequestDelete,
  trashWindows = [],
  trashOpenMode = 'modal',
  onChangeTrashOpenMode,
  trashOpen: controlledTrashOpen,
  onChangeTrashOpen,
  retentionDays = 'manual',
  onChangeRetention,
  onRestoreWindow,
  onRestoreBatch,
  onRequestPermanentDelete,
  onRequestEmptyTrash,
  statusFilter,
  onChangeStatusFilter
}: WindowsWorkbenchProps) {
  const [internalFilter, setInternalFilter] = useState<StatusFilter>('all');
  const filter: StatusFilter = statusFilter ?? internalFilter;
  const setFilter = (next: StatusFilter) => {
    setInternalFilter(next);
    onChangeStatusFilter?.(next);
  };
  const [internalTrashOpen, setInternalTrashOpen] = useState(false);
  const trashOpen = controlledTrashOpen ?? internalTrashOpen;
  const setTrashOpen = (open: boolean) => {
    setInternalTrashOpen(open);
    onChangeTrashOpen?.(open);
  };
  const closeTrash = () => setTrashOpen(false);

  const handleTrashButtonClick = () => {
    if (trashOpenMode === 'modal') {
      setTrashOpen(true);
    } else {
      setTrashOpen(!trashOpen);
    }
  };

  const [query, setQuery] = useState('');
  const [trashSelectedIds, setTrashSelectedIds] = useState<Set<string>>(() => new Set());
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const openMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setTrashSelectedIds((prev) => {
      const valid = new Set(trashWindows.map((w) => w.id));
      const next = new Set(Array.from(prev).filter((id) => valid.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [trashWindows]);

  useEffect(() => {
    if (!openMenuId) return;
    const onPointerDown = (e: PointerEvent) => {
      if (openMenuRef.current && !openMenuRef.current.contains(e.target as Node)) {
        setOpenMenuId(null);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpenMenuId(null);
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [openMenuId]);

  // §3.1 Ctrl/Cmd+K focuses the search box directly (no CommandPalette!)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const runningCount = useMemo(
    () => windows.filter((w) => w.status === 'running').length,
    [windows]
  );

  const visibleRows = useMemo(() => {
    const q = query.trim().toLowerCase();
    return windows
      .filter((w) => {
        if (filter === 'running' && w.status !== 'running') return false;
        if (!q) return true;
        return `${w.name} ${w.remark} ${w.proxyHost} ${w.exitCity} ${w.exitTimezone}`.toLowerCase().includes(q);
      })
      .sort((a, b) => (a.status === 'running' ? -1 : 1) - (b.status === 'running' ? -1 : 1));
  }, [windows, filter, query]);

  const trashTotalBytes = useMemo(
    () => trashWindows.reduce((sum, w) => sum + getWindowProfileBytes(w), 0),
    [trashWindows]
  );

  const visibleTrashRows = useMemo(() => {
    const q = query.trim().toLowerCase();
    return trashWindows
      .filter((w) => {
        if (!q) return true;
        return `${w.name} ${w.remark} ${w.proxyHost} ${w.proxyPort} ${w.exitIp} ${w.exitCity}`
          .toLowerCase()
          .includes(q);
      })
      .slice()
      .sort((a, b) => (b.deletedAt ?? 0) - (a.deletedAt ?? 0));
  }, [trashWindows, query]);

  const handleToggleTrashSelect = (id: string) => {
    setTrashSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleToggleTrashSelectAll = () => {
    const allChecked =
      visibleTrashRows.length > 0 &&
      visibleTrashRows.every((w) => trashSelectedIds.has(w.id));
    setTrashSelectedIds((prev) => {
      const next = new Set(prev);
      if (allChecked) {
        visibleTrashRows.forEach((w) => next.delete(w.id));
      } else {
        visibleTrashRows.forEach((w) => next.add(w.id));
      }
      return next;
    });
  };

  const handleRestoreTrashOne = (id: string) => {
    onRestoreWindow?.(id);
    setTrashSelectedIds((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  };

  const selectedTrashArray = Array.from(trashSelectedIds);
  const trashRestoredFromSelection = (ids: string[]) => {
    if (ids.length === 0) return;
    onRestoreBatch?.(ids);
    setTrashSelectedIds((prev) => {
      const next = new Set(prev);
      ids.forEach((id) => next.delete(id));
      return next;
    });
  };

  const statusTabs: Array<{ id: StatusFilter; label: string; count: number }> = [
    { id: 'all', label: '全部', count: windows.length },
    { id: 'running', label: '运行中', count: runningCount }
  ];

  const isTrashPage = trashOpenMode === 'page' && trashOpen;
  const isTrashInline = trashOpenMode === 'inline' && trashOpen;

  const bannerProps = {
    totalCount: trashWindows.length,
    totalBytes: trashTotalBytes,
    retention: retentionDays,
    onChangeRetention: (v: TrashRetention) => onChangeRetention?.(v),
    selectedCount: trashSelectedIds.size,
    onRestoreSelected: () => trashRestoredFromSelection(selectedTrashArray),
    onDeleteSelected: () => onRequestPermanentDelete?.(selectedTrashArray),
    onRequestEmptyTrash: () => onRequestEmptyTrash?.(),
    embedded: true
  };

  const listProps = {
    items: visibleTrashRows,
    totalCount: trashWindows.length,
    retention: retentionDays,
    selectedIds: trashSelectedIds,
    onToggleSelect: handleToggleTrashSelect,
    onToggleSelectAll: handleToggleTrashSelectAll,
    onRestore: handleRestoreTrashOne,
    onRequestPermanentDelete: (ids: string[]) => onRequestPermanentDelete?.(ids),
    onClearQuery: query ? () => setQuery('') : undefined,
    embedded: true
  };

  return (
    <div className="mx-auto flex w-full max-w-[1120px] flex-col gap-4 px-5 py-5">
      {/* §3.1 Backend Disconnected Non-Blocking Banner */}
      <AnimatePresence>
        {backendDown && (
          <motion.div
            initial={{ opacity: 0, y: -8, height: 0 }}
            animate={{ opacity: 1, y: 0, height: 'auto' }}
            exit={{ opacity: 0, y: -6, height: 0 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="overflow-hidden"
          >
            <div
              className="flex flex-wrap items-center justify-between gap-3 rounded-[12px] px-4 py-2.5 text-[13px]"
              style={{
                background: 'var(--w-danger-soft)',
                border: '1px solid var(--w-danger)',
                color: 'var(--w-danger)'
              }}
            >
              <div className="flex items-center gap-2 font-medium">
                <AlertTriangle className="size-4 shrink-0" />
                <span>本地服务未响应（127.0.0.1:52800），窗口启停与配置写入暂不可用。</span>
              </div>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={restartingBackend}
                onClick={onRestartBackend}
                className="inline-flex items-center gap-1.5 rounded-[8px] px-3 py-1 text-[12px] font-medium text-white disabled:opacity-60"
                style={{ background: 'var(--w-danger)' }}
              >
                <RefreshCw className={`size-3.5 ${restartingBackend ? 'animate-spin' : ''}`} />
                <span>{restartingBackend ? '重启中…' : '重启后端'}</span>
              </motion.button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Lightweight Demo Open-Mode Switcher (居中弹窗 / 独立页面 / 内嵌展开) */}
      {onChangeTrashOpenMode && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[11px]" style={{ color: 'var(--w-text-faint)' }}>
            <span>回收站打开方式</span>
            <div
              role="group"
              aria-label="回收站打开方式切换"
              className="inline-flex items-center gap-0.5 rounded-[7px] p-0.5"
              style={{
                background: 'var(--w-surface-subtle)',
                border: '1px solid var(--w-border)'
              }}
            >
              {(
                [
                  { id: 'modal', label: '居中弹窗' },
                  { id: 'page', label: '独立页面' },
                  { id: 'inline', label: '内嵌展开' }
                ] as const
              ).map((item) => {
                const active = trashOpenMode === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => onChangeTrashOpenMode(item.id)}
                    className="rounded-[5px] px-2.5 py-0.5 text-[11px] font-medium transition-colors"
                    style={{
                      background: active ? 'var(--w-surface)' : 'transparent',
                      color: active ? 'var(--w-text)' : 'var(--w-text-muted)',
                      boxShadow: active ? '0 1px 2px rgba(0,0,0,0.06)' : undefined
                    }}
                  >
                    {item.label}
                  </button>
                );
              })}
            </div>
          </div>
          <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>
            回收站 {trashWindows.length} 项 · 共占 {fmtDemoBytes(trashTotalBytes)}
          </span>
        </div>
      )}

      <AnimatePresence mode="wait" initial={false}>
        {isTrashPage ? (
          /* 方式 2：独立页面（风格对齐 SettingsView） */
          <motion.div
            key="trash-page-body"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="flex flex-col gap-4"
          >
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-3">
                <motion.button
                  type="button"
                  whileTap={{ scale: 0.96 }}
                  onClick={closeTrash}
                  className="inline-flex items-center gap-1.5 rounded-[8px] px-2.5 py-1.5 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-secondary)' }}
                >
                  <ArrowLeft className="size-3.5" />
                  <span>返回窗口列表</span>
                </motion.button>
                <div className="flex items-center gap-2">
                  <h2 className="text-[17px] font-semibold" style={{ color: 'var(--w-text)' }}>
                    回收站
                  </h2>
                  <span
                    className="t-nums inline-flex min-w-[22px] items-center justify-center rounded-full px-1.5 py-0.5 text-[11px] font-semibold"
                    style={{
                      background: trashWindows.length > 0 ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                      color: trashWindows.length > 0 ? 'var(--w-brand)' : 'var(--w-text-muted)'
                    }}
                  >
                    <NumberFlow value={trashWindows.length} />
                  </span>
                </div>
              </div>

              <div className="relative flex w-64 items-center">
                <Search
                  className="pointer-events-none absolute left-3 size-3.5"
                  style={{ color: 'var(--w-text-faint)' }}
                />
                <input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder="搜索回收站窗口…"
                  aria-label="搜索回收站窗口"
                  className="w-full rounded-[9px] py-1.5 pl-8 pr-8 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                  style={{
                    background: 'var(--w-surface)',
                    color: 'var(--w-text)',
                    border: '1px solid var(--w-border)'
                  }}
                />
                {query && (
                  <button
                    type="button"
                    aria-label="清空搜索"
                    onClick={() => setQuery('')}
                    className="absolute right-2.5 rounded p-0.5 hover:bg-[var(--w-surface-subtle)]"
                    style={{ color: 'var(--w-text-muted)' }}
                  >
                    <X className="size-3.5" />
                  </button>
                )}
              </div>
            </div>

            <div className="v01-card overflow-hidden">
              <TrashBanner {...bannerProps} showBackButton={false} onBack={closeTrash} backLabel="返回窗口列表" />
              <div style={{ borderTop: '1px solid var(--w-border)' }}>
                <TrashListView
                  {...listProps}
                  onBackToList={closeTrash}
                  backLabel="返回窗口列表"
                />
              </div>
            </div>
          </motion.div>
        ) : (
          /* 正常工作台主体（modal / inline 模式共用） */
          <motion.div
            key="workbench-body"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="flex flex-col gap-4"
          >
            {/* §3.1 Single-Row Toolbar */}
            <div className="flex flex-wrap items-center justify-between gap-3">
              {/* Left: Instant Search (⌘K) + Segmented Filter (全部 / 运行中) */}
              <div className="flex flex-wrap items-center gap-2.5">
                <div className="relative flex w-72 items-center">
                  <Search
                    className="pointer-events-none absolute left-3 size-3.5"
                    style={{ color: 'var(--w-text-faint)' }}
                    aria-hidden="true"
                  />
                  <input
                    ref={searchRef}
                    type="search"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    placeholder="搜索窗口、备注或代理…"
                    aria-label="搜索窗口"
                    className="w-full rounded-[9px] py-1.5 pl-8 pr-12 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                    style={{
                      background: 'var(--w-surface)',
                      color: 'var(--w-text)',
                      border: '1px solid var(--w-border)'
                    }}
                  />
                  {query ? (
                    <button
                      type="button"
                      aria-label="清空搜索"
                      onClick={() => setQuery('')}
                      className="absolute right-2.5 rounded p-0.5 hover:bg-[var(--w-surface-subtle)]"
                      style={{ color: 'var(--w-text-muted)' }}
                    >
                      <X className="size-3.5" />
                    </button>
                  ) : (
                    <kbd
                      className="t-mono pointer-events-none absolute right-2 rounded px-1.5 py-0.5 text-[10.5px]"
                      style={{
                        background: 'var(--w-surface-subtle)',
                        color: 'var(--w-text-faint)'
                      }}
                    >
                      ⌘K
                    </kbd>
                  )}
                </div>

                <div
                  role="tablist"
                  aria-label="窗口状态筛选"
                  className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5"
                  style={{
                    background: 'var(--w-surface-subtle)',
                    border: '1px solid var(--w-border)'
                  }}
                >
                  {statusTabs.map((item) => {
                    const active = filter === item.id;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        role="tab"
                        aria-selected={active}
                        onClick={() => setFilter(item.id)}
                        className="relative inline-flex items-center gap-1.5 rounded-[7px] px-3 py-1 text-[12.5px] font-medium transition-colors"
                        style={{ color: active ? 'var(--w-text)' : 'var(--w-text-muted)' }}
                      >
                        {active && (
                          <motion.span
                            layoutId="v01-status-filter-pill"
                            transition={SPRING_GLIDE}
                            className="absolute inset-0 rounded-[7px]"
                            style={{
                              background: 'var(--w-surface)',
                              boxShadow: '0 1px 2px rgba(0,0,0,0.06)'
                            }}
                          />
                        )}
                        <span className="relative z-10">{item.label}</span>
                        <span
                          className="t-nums relative z-10 text-[11.5px]"
                          style={{
                            color:
                              item.id === 'running' && item.count > 0
                                ? 'var(--w-running)'
                                : 'var(--w-text-faint)'
                          }}
                        >
                          (<NumberFlow value={item.count} />)
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Right: Import Backup + Recycle Bin + Primary New Window */}
              <div className="flex items-center gap-2">
                <motion.button
                  type="button"
                  whileTap={{ scale: 0.97 }}
                  onClick={onImportBundle}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-hover)]"
                  style={{
                    background: 'var(--w-surface)',
                    color: 'var(--w-text-secondary)',
                    border: '1px solid var(--w-border)'
                  }}
                >
                  <Upload className="size-3.5" />
                  <span>导入备份</span>
                </motion.button>

                <motion.button
                  type="button"
                  whileTap={{ scale: 0.97 }}
                  onClick={handleTrashButtonClick}
                  aria-pressed={trashOpen}
                  aria-expanded={trashOpenMode === 'modal' ? undefined : trashOpen}
                  className="relative inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-hover)]"
                  style={{
                    background: trashOpen ? 'var(--w-brand-soft)' : 'var(--w-surface)',
                    color: trashOpen ? 'var(--w-brand)' : 'var(--w-text-secondary)',
                    border: trashOpen ? '1px solid var(--w-brand)' : '1px solid var(--w-border)'
                  }}
                >
                  <Trash2 className="size-3.5" />
                  <span>回收站</span>
                  <span
                    className="t-nums ml-0.5 inline-flex min-w-[20px] items-center justify-center rounded-full px-1.5 text-[11px] font-semibold"
                    style={{
                      background: trashWindows.length > 0
                        ? (trashOpen ? 'var(--w-surface)' : 'var(--w-brand-soft)')
                        : 'var(--w-surface-subtle)',
                      color: trashWindows.length > 0 ? 'var(--w-brand)' : 'var(--w-text-muted)'
                    }}
                  >
                    <NumberFlow value={trashWindows.length} />
                  </span>
                </motion.button>

                <motion.button
                  type="button"
                  whileHover={{ y: -0.5 }}
                  whileTap={{ scale: 0.97 }}
                  transition={SPRING_POP}
                  onClick={onNewWindow}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium"
                  style={{
                    background: 'var(--w-accent)',
                    color: 'var(--w-accent-fg)'
                  }}
                >
                  <Plus className="size-4" />
                  <span>新建窗口</span>
                </motion.button>
              </div>
            </div>

            {/* 方式 3：内嵌展开卡片（正常列表上方，上下对照） */}
            <AnimatePresence initial={false}>
              {isTrashInline && (
                <motion.div
                  key="trash-inline-card"
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: 'auto' }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ duration: 0.24, ease: EASE_OUT }}
                  className="overflow-hidden"
                >
                  <section className="v01-card overflow-hidden" aria-label="回收站内嵌面板">
                    <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
                      <div className="flex flex-wrap items-center gap-2.5">
                        <h3 className="flex items-center gap-1.5 text-[13.5px] font-semibold" style={{ color: 'var(--w-text)' }}>
                          <span>回收站</span>
                          <span className="font-normal" style={{ color: 'var(--w-text-faint)' }}>·</span>
                          <span className="t-nums">
                            <NumberFlow value={trashWindows.length} />
                          </span>
                          <span className="text-[12.5px] font-medium" style={{ color: 'var(--w-text-muted)' }}>项</span>
                        </h3>
                        {query.trim() && (
                          <span
                            className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px]"
                            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-muted)' }}
                          >
                            <span>已同步搜索「{query.trim()}」</span>
                            <button
                              type="button"
                              aria-label="清除同步搜索"
                              onClick={() => setQuery('')}
                              className="hover:text-[var(--w-text)]"
                            >
                              <X className="size-3" />
                            </button>
                          </span>
                        )}
                      </div>

                      <button
                        type="button"
                        onClick={closeTrash}
                        className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-[12px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                        style={{ color: 'var(--w-text-secondary)' }}
                      >
                        <ChevronUp className="size-3.5" />
                        <span>收起</span>
                      </button>
                    </div>

                    <div style={{ borderTop: '1px solid var(--w-border)' }}>
                      <TrashBanner {...bannerProps} showBackButton={false} onBack={closeTrash} backLabel="收起" />
                    </div>
                    <div style={{ borderTop: '1px solid var(--w-border)' }}>
                      <TrashListView
                        {...listProps}
                        onBackToList={closeTrash}
                        backLabel="收起"
                      />
                    </div>
                  </section>
                </motion.div>
              )}
            </AnimatePresence>

            {/* §3.1 Empty State vs 5-Column Window List */}
            {windows.length === 0 ? (
              <motion.div
                initial={{ opacity: 0, y: 10 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.24, ease: EASE_OUT }}
                className="v01-card flex flex-col items-center justify-center px-6 py-20 text-center"
              >
                <div
                  className="flex size-12 items-center justify-center rounded-[14px]"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-muted)' }}
                >
                  <Monitor className="size-6" />
                </div>
                <h2 className="mt-4 text-[16px] font-semibold">还没有隔离浏览器窗口</h2>
                <p className="mt-1.5 max-w-[360px] text-[13px]" style={{ color: 'var(--w-text-muted)' }}>
                  每个窗口拥有独立的本地 Profile、确定性硬件指纹与代理出口，互不串号、零云端上传。
                </p>
                <motion.button
                  type="button"
                  whileHover={{ scale: 1.02 }}
                  whileTap={{ scale: 0.97 }}
                  onClick={onNewWindow}
                  className="mt-6 inline-flex items-center gap-2 rounded-[10px] px-5 py-2.5 text-[13.5px] font-medium"
                  style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                >
                  <Plus className="size-4" />
                  <span>创建第一个窗口</span>
                </motion.button>
              </motion.div>
            ) : (
              <section className="v01-card overflow-visible">
                {/* 5-Column Header */}
                <div
                  className="hidden grid-cols-12 items-center gap-3 px-4 py-2.5 text-[11.5px] font-medium md:grid"
                  style={{
                    color: 'var(--w-text-faint)',
                    borderBottom: '1px solid var(--w-border)'
                  }}
                >
                  <div className="col-span-4">状态与名称</div>
                  <div className="col-span-3">网络与出口</div>
                  <div className="col-span-3">环境摘要</div>
                  <div className="col-span-2 text-right">操作</div>
                </div>

                <div className="divide-y" style={{ borderColor: 'var(--w-border)' }}>
                  <AnimatePresence initial={false} mode="popLayout">
                    {visibleRows.length === 0 ? (
                      <motion.div
                        key="no-match"
                        initial={{ opacity: 0 }}
                        animate={{ opacity: 1 }}
                        exit={{ opacity: 0 }}
                        className="py-14 text-center text-[13px]"
                        style={{ color: 'var(--w-text-muted)' }}
                      >
                        没有符合筛选条件的窗口
                      </motion.div>
                    ) : (
                      visibleRows.map((w, idx) => {
                        const isRunning = w.status === 'running';
                        const isPending = pendingIds.has(w.id);
                        const isPulsing = pulseId === w.id;
                        const menuOpen = openMenuId === w.id;

                        return (
                          <motion.div
                            key={w.id}
                            layout="position"
                            initial={{ opacity: 0, y: 6 }}
                            animate={{ opacity: 1, y: 0 }}
                            exit={{ opacity: 0, height: 0, overflow: 'hidden', transition: { duration: 0.2, ease: EASE_OUT } }}
                            transition={{ duration: 0.2, delay: staggerDelay(idx), ease: EASE_OUT }}
                            onDoubleClick={() => onEditWindow(w)}
                            className="grid min-h-[58px] grid-cols-1 items-center gap-3 px-4 py-2.5 transition-colors hover:bg-[var(--w-surface-hover)] md:grid-cols-12"
                            style={{ borderColor: 'var(--w-border)' }}
                          >
                            {/* Col 1: Status Dot + Name + Optional Remark */}
                            <div className="col-span-4 flex min-w-0 items-center gap-3">
                              <span
                                aria-label={isRunning ? '运行中' : '已停止'}
                                className={`size-2 shrink-0 rounded-full ${isRunning ? 'dot-running' : ''} ${isPulsing ? 'animate-pulse-confirm' : ''}`}
                                style={{ background: isRunning ? 'var(--w-running)' : 'var(--w-stopped)' }}
                              />
                              <div className="min-w-0 flex-1">
                                <p className="truncate text-[13.5px] font-medium leading-snug" style={{ color: 'var(--w-text)' }}>
                                  {w.name}
                                </p>
                                {w.remark && (
                                  <p className="truncate text-[11.5px] leading-snug" style={{ color: 'var(--w-text-faint)' }}>
                                    {w.remark}
                                  </p>
                                )}
                              </div>
                            </div>

                            {/* Col 2: Network & Exit + Risk Chip */}
                            <div className="col-span-3 flex min-w-0 flex-col gap-0.5">
                              <div className="flex items-center gap-1.5 min-w-0">
                                <span className="t-mono truncate text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                                  {formatProxyLine(w)}
                                </span>
                                {w.riskChanged && (
                                  <motion.button
                                    type="button"
                                    whileTap={{ scale: 0.95 }}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      onRiskCheck(w);
                                    }}
                                    className="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                                    style={{
                                      background: 'var(--w-warning-soft)',
                                      color: 'var(--w-warning)'
                                    }}
                                  >
                                    出口变化
                                  </motion.button>
                                )}
                              </div>
                              <span className="t-mono truncate text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>
                                {w.exitCity} · {w.exitTimezone}
                              </span>
                            </div>

                            {/* Col 3: Read-Only Environment Summary (strictly NO Seed) */}
                            <div className="col-span-3 flex flex-col items-start gap-0.5">
                              <span
                                className="t-mono text-[12px] font-medium"
                                style={{ color: 'var(--w-text-secondary)' }}
                              >
                                {w.screen.osLabel} · {w.screen.displayLabel}
                              </span>
                              <span
                                title={`浏览器启动窗口大小：${w.windowWidth} × ${w.windowHeight}`}
                                className="t-mono inline-flex items-center gap-1 text-[11.5px]"
                                style={{ color: 'var(--w-text-faint)' }}
                              >
                                <AppWindow className="size-3 shrink-0 opacity-80" aria-hidden="true" />
                                <span>{w.windowWidth}×{w.windowHeight}</span>
                              </span>
                            </div>

                            {/* Col 4 & 5: Primary Open/Close Action + More (...) Menu */}
                            <div className="col-span-2 flex items-center justify-end gap-1.5">
                              <motion.button
                                type="button"
                                disabled={isPending || backendDown}
                                whileTap={{ scale: 0.95 }}
                                transition={SPRING_POP}
                                onClick={() => onToggleRun(w)}
                                className="inline-flex min-w-[62px] items-center justify-center gap-1.5 rounded-[8px] px-3 py-1.5 text-[12.5px] font-medium transition-colors disabled:opacity-50"
                                style={{
                                  background: isRunning ? 'var(--w-danger-soft)' : 'var(--w-accent)',
                                  color: isRunning ? 'var(--w-danger)' : 'var(--w-accent-fg)'
                                }}
                              >
                                {isPending && <Loader2 className="size-3 animate-spin" />}
                                <span>{isPending ? '处理' : isRunning ? '关闭' : '打开'}</span>
                              </motion.button>

                              {/* More dropdown */}
                              <div ref={menuOpen ? openMenuRef : undefined} className="relative">
                                <motion.button
                                  type="button"
                                  whileTap={{ scale: 0.92 }}
                                  aria-label={`更多操作 ${w.name}`}
                                  aria-expanded={menuOpen}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setOpenMenuId(menuOpen ? null : w.id);
                                  }}
                                  className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                                  style={{ color: 'var(--w-text-muted)' }}
                                >
                                  <MoreHorizontal className="size-4" />
                                </motion.button>

                                <AnimatePresence>
                                  {menuOpen && (
                                    <motion.div
                                      role="menu"
                                      initial={{ opacity: 0, scale: 0.94, y: -4 }}
                                      animate={{ opacity: 1, scale: 1, y: 0 }}
                                      exit={{ opacity: 0, scale: 0.95, y: -4 }}
                                      transition={{ duration: 0.14, ease: EASE_OUT }}
                                      style={{ transformOrigin: 'top right' }}
                                      className="v01-popover absolute right-0 top-9 z-50 w-[168px] p-1"
                                    >
                                      <button
                                        type="button"
                                        role="menuitem"
                                        onClick={() => { setOpenMenuId(null); onEditWindow(w); }}
                                        className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                                      >
                                        <Pencil className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
                                        <span>编辑窗口</span>
                                      </button>
                                      <button
                                        type="button"
                                        role="menuitem"
                                        onClick={() => { setOpenMenuId(null); onRiskCheck(w); }}
                                        className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                                      >
                                        <Globe className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
                                        <span>核验出口 IP</span>
                                      </button>
                                      <button
                                        type="button"
                                        role="menuitem"
                                        onClick={() => { setOpenMenuId(null); onExportBundle(w); }}
                                        className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                                      >
                                        <Archive className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
                                        <span>导出备份 (.whorl)</span>
                                      </button>

                                      <div className="my-1 h-px" style={{ background: 'var(--w-border)' }} />

                                      <button
                                        type="button"
                                        role="menuitem"
                                        onClick={() => { setOpenMenuId(null); onRequestDelete(w); }}
                                        className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-danger-soft)]"
                                        style={{ color: 'var(--w-danger)' }}
                                      >
                                        <Trash2 className="size-3.5" />
                                        <span>删除窗口</span>
                                      </button>
                                    </motion.div>
                                  )}
                                </AnimatePresence>
                              </div>
                            </div>
                          </motion.div>
                        );
                      })
                    )}
                  </AnimatePresence>
                </div>
              </section>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
