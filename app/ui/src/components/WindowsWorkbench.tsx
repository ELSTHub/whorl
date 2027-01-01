import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import NumberFlow from '@number-flow/react';
import {
  AlertTriangle,
  AppWindow,
  Archive,
  ArrowDown,
  ArrowUp,
  Globe,
  GripVertical,
  Loader2,
  Monitor,
  MoreHorizontal,
  Pencil,
  Pin,
  PinOff,
  LayoutTemplate,
  Plus,
  Puzzle,
  RefreshCw,
  Search,
  ShieldCheck,
  StickyNote,
  Trash2,
  Upload,
  X
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import {
  LiveStatus,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  AriaTable,
  AriaTableCell,
  AriaTableColumnHeader,
  AriaTableRow,
  AriaTableRowGroup,
  ScrollArea,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger
} from './ui';
import { message } from './ui/message';
import { api, initHostConnection } from '../lib/api';
import { formatApiError, isKernelMissingError } from '../lib/format';
import { restartBackend } from '../lib/host';
import { formatScreenLabel, osLabelOf } from '../lib/v01';
import type { ProxyModel, WindowModel, WindowTemplate } from '../lib/types';
import { useProxies, useSettings, useTrash, useWindows } from '../queries/hooks';
import { queryKeys } from '../queries/keys';
import { EASE_OUT, SPRING_GLIDE, SPRING_POP } from './motion';
import { INITIAL_VIRTUAL_RECT, measureVirtualRowElement, observeVirtualContainerRect } from '../lib/virtual';
import { WindowFormModal } from './WindowFormModal';
import { WindowExtensionsModal, normalizeDemoPluginIds } from './WindowExtensionsModal';
import { useExtensionLibrary } from '../lib/extension-store';
import { BundleModal, DeleteConfirmModal, RiskCheckModal } from './SecondaryModals';
import { ConfirmModal } from './ConfirmModal';
import { SimilarityModal } from './SimilarityModal';
import { TemplatesModal } from './TemplatesModal';
import { TrashView } from './TrashView';

type StatusFilter = 'all' | 'running';

export interface WindowsWorkbenchProps {
  trashOpen?: boolean;
  onTrashOpenChange?: (open: boolean) => void;
  onNewWindow?: () => void;
  onEditWindow?: (win: WindowModel) => void;
  onRiskCheck?: (win: WindowModel) => void;
  onExportBundle?: (win: WindowModel) => void;
  onImportBundle?: () => void;
  onRequestDelete?: (win: WindowModel) => void;
  onOpenKernelSetup?: () => void;
  onApplyTemplate?: (tpl: WindowTemplate) => void;
}

export function isWindowRunning(w: WindowModel): boolean {
  return w.status === 'running' || w.running === true;
}

function formatProxyLine(p: ProxyModel | null | undefined): string {
  if (!p || !p.host) return '跟随全局网络设置';
  const proto = String(p.protocol || 'http').toUpperCase();
  return `${proto} · ${p.host}:${p.port}`;
}

export function WindowsWorkbench({
  trashOpen: trashOpenProp,
  onTrashOpenChange,
  onNewWindow,
  onEditWindow,
  onRiskCheck,
  onExportBundle,
  onImportBundle,
  onRequestDelete,
  onOpenKernelSetup,
  onApplyTemplate
}: WindowsWorkbenchProps) {
  const queryClient = useQueryClient();
  const windowsQuery = useWindows();
  const settingsQuery = useSettings();
  const proxiesQuery = useProxies();
  const trashQuery = useTrash();

  const [localTrashOpen, setLocalTrashOpen] = useState(false);
  const trashOpen = trashOpenProp ?? localTrashOpen;
  const setTrashOpen = (next: boolean) => {
    onTrashOpenChange?.(next);
    if (trashOpenProp === undefined) {
      setLocalTrashOpen(next);
    }
  };

  const [filter, setFilter] = useState<StatusFilter>('all');
  const [query, setQuery] = useState('');
  const [pendingIds, setPendingIds] = useState<Set<string>>(() => new Set());
  const [pulseId, setPulseId] = useState<string | null>(null);
  const [draggingId, setDraggingId] = useState<string | null>(null);
  const [dragPreviewIds, setDragPreviewIds] = useState<string[] | null>(null);
  const [grabbedId, setGrabbedId] = useState<string | null>(null);
  const [reorderStatus, setReorderStatus] = useState('');
  const dragSessionRef = useRef<{
    sourceId: string;
    startY: number;
    active: boolean;
    ids: string[];
  } | null>(null);
  const [aligningId, setAligningId] = useState<string | null>(null);
  const [exitConfirm, setExitConfirm] = useState<{
    win: WindowModel;
    message: string;
    fromLabel: string;
    toLabel: string;
  } | null>(null);
  const [restartingBackend, setRestartingBackend] = useState(false);
  const [remarkEdit, setRemarkEdit] = useState<{
    id: string;
    value: string;
    returnFocusToMenu?: boolean;
  } | null>(null);

  // 独立渲染时的本地弹窗兜底（App 传入回调时由 App 统一托管）
  const [localForm, setLocalForm] = useState<{
    open: boolean;
    editing: WindowModel | null;
  }>({ open: false, editing: null });
  const [localRisk, setLocalRisk] = useState<WindowModel | null>(null);
  const [localBundle, setLocalBundle] = useState<{
    mode: 'import' | 'export' | null;
    win: WindowModel | null;
  }>({ mode: null, win: null });
  const [localDelete, setLocalDelete] = useState<WindowModel | null>(null);
  const [extTarget, setExtTarget] = useState<WindowModel | null>(null);
  const [similarityOpen, setSimilarityOpen] = useState(false);
  const [templatesOpen, setTemplatesOpen] = useState(false);
  const [presetTemplate, setPresetTemplate] = useState<WindowTemplate | null>(null);

  const searchRef = useRef<HTMLInputElement>(null);
  const dragHandleRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const menuTriggerRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const remarkInputRef = useRef<HTMLInputElement | null>(null);
  const pendingHandleFocusIdRef = useRef<string | null>(null);
  const pendingRemarkFocusIdRef = useRef<string | null>(null);
  const pendingMenuTriggerFocusIdRef = useRef<string | null>(null);
  const scrollAreaRef = useRef<HTMLDivElement | null>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);


  useEffect(() => () => {
    dragCleanupRef.current?.();
  }, []);

  const windows = useMemo(() => windowsQuery.data ?? [], [windowsQuery.data]);
  const hasRunningWindows = useMemo(() => windows.some(isWindowRunning), [windows]);
  const { extensions: demoExtensions } = useExtensionLibrary({ poll: hasRunningWindows });
  const demoExtensionIdSet = useMemo(() => new Set(demoExtensions.map((e) => e.id)), [demoExtensions]);
  const backendDown = windowsQuery.isError;
  const settings = settingsQuery.data;

  useEffect(() => {
    if (!remarkEdit) {
      const triggerId = pendingMenuTriggerFocusIdRef.current;
      if (triggerId) {
        pendingMenuTriggerFocusIdRef.current = null;
        menuTriggerRefs.current.get(triggerId)?.focus();
      }
      return;
    }
    remarkInputRef.current?.focus();
  }, [remarkEdit?.id]);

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

  const proxiesById = useMemo(() => {
    const m = new Map<string, ProxyModel>();
    (proxiesQuery.data || []).forEach((p) => m.set(p.id, p));
    return m;
  }, [proxiesQuery.data]);

  const proxyOf = (w: WindowModel): ProxyModel | null =>
    w.proxy || (w.proxyId ? proxiesById.get(w.proxyId) || null : null);

  const runningCount = useMemo(() => windows.filter((w) => isWindowRunning(w)).length, [windows]);

  const visibleRows = useMemo(() => {
    const q = query.trim().toLowerCase();
    return windows
      .filter((w) => {
        const running = isWindowRunning(w);
        if (filter === 'running' && !running) return false;
        if (!q) return true;
        const p = proxyOf(w);
        return `${w.name} ${w.remark || ''} ${p?.host || ''} ${p?.city || ''} ${p?.timezone || w.timezone || ''}`
          .toLowerCase()
          .includes(q);
      })
      .sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (a.seq ?? 0) - (b.seq ?? 0));
  }, [windows, filter, query, proxiesById]);

  const displayRows = useMemo(() => {
    if (!dragPreviewIds) return visibleRows;
    const byId = new Map(visibleRows.map((w) => [w.id, w]));
    const previewSet = new Set(dragPreviewIds);
    const out: WindowModel[] = [];
    for (const id of dragPreviewIds) {
      const w = byId.get(id);
      if (w) out.push(w);
    }
    for (const w of visibleRows) {
      if (!previewSet.has(w.id)) out.push(w);
    }
    return out;
  }, [visibleRows, dragPreviewIds]);

  useEffect(() => {
    const handleId = pendingHandleFocusIdRef.current;
    if (!handleId) return;
    pendingHandleFocusIdRef.current = null;
    const el = dragHandleRefs.current.get(handleId);
    if (el && document.activeElement !== el) {
      el.focus();
    }
  }, [displayRows]);
  const displayRowsRef = useRef<WindowModel[]>(displayRows);
  displayRowsRef.current = displayRows;

  const rowVirtualizer = useVirtualizer({
    count: displayRows.length,
    getScrollElement: () => scrollAreaRef.current,
    estimateSize: () => 60,
    overscan: 6,
    getItemKey: (index) => displayRows[index]?.id ?? index,
    initialRect: INITIAL_VIRTUAL_RECT,
    observeElementRect: observeVirtualContainerRect,
    measureElement: measureVirtualRowElement
  });

  const handleTogglePin = async (win: WindowModel) => {
    const nextPinned = !win.pinned;
    try {
      await api.updateWindow(win.id, { pinned: nextPinned });
      queryClient.setQueriesData<WindowModel[]>({ queryKey: queryKeys.windows.all }, (old) =>
        Array.isArray(old)
          ? old
              .map((w) => (w.id === win.id ? { ...w, pinned: nextPinned } : w))
              .sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (a.seq ?? 0) - (b.seq ?? 0))
          : old
      );
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      message.success(nextPinned ? '已置顶' : '已取消置顶');
    } catch (err) {
      message.error(formatApiError(err) || '置顶失败');
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
    }
  };

  const orderPending = useRef(false);
  const persistOrder = async (sourceId: string, ids: string[], nextPinned?: boolean) => {
    if (orderPending.current) return false;
    orderPending.current = true;
    try {
      await api.updateWindow(sourceId, {
        orderedIds: ids,
        ...(nextPinned !== undefined ? { pinned: nextPinned } : {})
      });
      queryClient.setQueriesData<WindowModel[]>({ queryKey: queryKeys.windows.all }, (old) => {
        if (!Array.isArray(old)) return old;
        const seqOf = new Map(ids.map((id, i) => [id, i + 1]));
        return old.map((w) => {
          if (!seqOf.has(w.id)) return w;
          const next = { ...w, seq: seqOf.get(w.id)! };
          if (w.id === sourceId && nextPinned !== undefined) next.pinned = nextPinned;
          return next;
        });
      });
      return true;
    } catch (err) {
      pendingHandleFocusIdRef.current = null;
      setReorderStatus('排序失败');
      message.error(formatApiError(err) || '排序失败');
      return false;
    } finally {
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      orderPending.current = false;
    }
  };

  const moveWindowByDelta = async (
    win: WindowModel,
    delta: -1 | 1,
    options?: { focusHandle?: boolean }
  ): Promise<boolean> => {
    if (orderPending.current || dragSessionRef.current) return false;
    const visibleIdx = visibleRows.findIndex((item) => item.id === win.id);
    const targetVisibleIdx = visibleIdx + delta;
    if (visibleIdx < 0 || targetVisibleIdx < 0 || targetVisibleIdx >= visibleRows.length) {
      return false;
    }
    const targetRow = visibleRows[targetVisibleIdx];
    const orderedBase = [...windows].sort(
      (a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (a.seq ?? 0) - (b.seq ?? 0)
    );
    const nextIds = orderedBase.map((item) => item.id).filter((id) => id !== win.id);
    const targetPos = nextIds.indexOf(targetRow.id);
    if (targetPos < 0) return false;
    const insertAt = delta > 0 ? targetPos + 1 : targetPos;
    nextIds.splice(insertAt, 0, win.id);

    const nextPinned =
      Boolean(targetRow.pinned) !== Boolean(win.pinned) ? Boolean(targetRow.pinned) : undefined;

    if (options?.focusHandle) {
      pendingHandleFocusIdRef.current = win.id;
    }
    if (!(await persistOrder(win.id, nextIds, nextPinned))) return false;
    setReorderStatus(`已将「${win.name}」移至第 ${targetVisibleIdx + 1} 位（共 ${visibleRows.length} 项）`);
    return true;
  };

  const handleDragHandleKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>, w: WindowModel, idx: number) => {
    if (orderPending.current) {
      if (['ArrowUp', 'ArrowDown', ' ', 'Enter'].includes(e.key)) e.preventDefault();
      return;
    }
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      const delta: -1 | 1 = e.key === 'ArrowUp' ? -1 : 1;
      void moveWindowByDelta(w, delta, { focusHandle: true });
      return;
    }

    if (e.key === ' ' || e.key === 'Enter') {
      e.preventDefault();
      if (grabbedId === w.id) {
        setGrabbedId(null);
        setReorderStatus(`已完成「${w.name}」排序，当前第 ${idx + 1} 位（共 ${displayRows.length} 项）`);
      } else {
        setGrabbedId(w.id);
        setReorderStatus(
          `已抓取「${w.name}」，当前第 ${idx + 1} 位（共 ${displayRows.length} 项），按上下方向键移动，按空格或回车完成`
        );
      }
      return;
    }

    if (grabbedId === w.id) {
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        e.preventDefault();
        const delta: -1 | 1 = e.key === 'ArrowUp' ? -1 : 1;
        void moveWindowByDelta(w, delta, { focusHandle: true });
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        setGrabbedId(null);
        setReorderStatus(`已完成「${w.name}」排序，当前第 ${idx + 1} 位（共 ${displayRows.length} 项）`);
      }
    }
  };

  const startRemarkEditFromMenu = (w: WindowModel) => {
    pendingRemarkFocusIdRef.current = w.id;
  };

  const beginHandleDrag = (e: React.PointerEvent, w: WindowModel) => {
    if (orderPending.current || (e.button != null && e.button !== 0)) return;
    e.preventDefault();
    e.stopPropagation();
    dragCleanupRef.current?.();

    const orderedBase = [...windows].sort(
      (a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (a.seq ?? 0) - (b.seq ?? 0)
    );
    const baseIds = orderedBase.map((item) => item.id);
    const session = { sourceId: w.id, startY: e.clientY, active: false, ids: baseIds };
    dragSessionRef.current = session;

    let rafId: number | null = null;
    let pendingClientY = e.clientY;
    let hasPendingMove = false;
    const EDGE_ZONE = 44;
    const MAX_SCROLL_STEP = 14;

    const applyDragPosition = (clientY: number) => {
      if (Math.abs(clientY - session.startY) < 4 && !session.active) return;
      if (!session.active) {
        session.active = true;
        setDraggingId(session.sourceId);
      }

      const scrollEl = scrollAreaRef.current;
      const containerTop = scrollEl ? scrollEl.getBoundingClientRect().top : 0;
      const scrollTop = scrollEl ? scrollEl.scrollTop : 0;
      const totalSize = rowVirtualizer.getTotalSize();
      if (totalSize <= 0) return;

      const pointerOffsetY = Math.max(0, Math.min(totalSize - 1, clientY - containerTop + scrollTop));
      const hitItem = rowVirtualizer.getVirtualItemForOffset(pointerOffsetY);
      const targetId = hitItem ? displayRowsRef.current[hitItem.index]?.id ?? null : null;
      if (!targetId || targetId === session.sourceId) return;

      const sourceIdx = session.ids.indexOf(session.sourceId);
      const currentTargetIdx = session.ids.indexOf(targetId);
      if (sourceIdx === -1 || currentTargetIdx === -1) return;

      const movingDown = sourceIdx < currentTargetIdx;
      const nextIds = session.ids.filter((id) => id !== session.sourceId);
      const insertAt = nextIds.indexOf(targetId) + (movingDown ? 1 : 0);
      if (insertAt === sourceIdx) return;

      nextIds.splice(insertAt, 0, session.sourceId);
      session.ids = nextIds;
      setDragPreviewIds(nextIds);
    };

    const stepFrame = () => {
      rafId = null;
      hasPendingMove = false;
      const scrollEl = scrollAreaRef.current;
      if ((session.active || Math.abs(pendingClientY - session.startY) >= 4) && scrollEl) {
        const rect = scrollEl.getBoundingClientRect();
        if (rect.height > 0) {
          let scrollDelta = 0;
          const distTop = pendingClientY - rect.top;
          const distBottom = rect.bottom - pendingClientY;
          if (distTop < EDGE_ZONE && scrollEl.scrollTop > 0) {
            const ratio = Math.max(0, Math.min(1, (EDGE_ZONE - distTop) / EDGE_ZONE));
            scrollDelta = -Math.ceil(Math.max(2, ratio * MAX_SCROLL_STEP));
          } else if (distBottom < EDGE_ZONE && scrollEl.scrollTop + scrollEl.clientHeight < scrollEl.scrollHeight) {
            const ratio = Math.max(0, Math.min(1, (EDGE_ZONE - distBottom) / EDGE_ZONE));
            scrollDelta = Math.ceil(Math.max(2, ratio * MAX_SCROLL_STEP));
          }
          if (scrollDelta !== 0) {
            scrollEl.scrollTop += scrollDelta;
            rafId = window.requestAnimationFrame(stepFrame);
          }
        }
      }
      applyDragPosition(pendingClientY);
    };

    const onMove = (ev: PointerEvent) => {
      pendingClientY = ev.clientY;
      hasPendingMove = true;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(stepFrame);
      }
    };

    const teardown = () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
      if (dragCleanupRef.current === teardown) {
        dragCleanupRef.current = null;
      }
    };

    const onUp = (ev: PointerEvent) => {
      const shouldFlush = hasPendingMove;
      hasPendingMove = false;
      teardown();
      if (shouldFlush && ev.type !== 'pointercancel') {
        applyDragPosition(pendingClientY);
      }
      dragSessionRef.current = null;
      setDraggingId(null);
      setDragPreviewIds(null);
      if (!session.active || ev.type === 'pointercancel' || session.ids === baseIds) return;
      const byId = new Map(orderedBase.map((item) => [item.id, item]));
      const selfIdx = session.ids.indexOf(w.id);
      const prevItem = selfIdx > 0 ? byId.get(session.ids[selfIdx - 1]) : undefined;
      const nextItem = selfIdx + 1 < session.ids.length ? byId.get(session.ids[selfIdx + 1]) : undefined;
      const neighbor = prevItem || nextItem;
      const nextPinned = neighbor && Boolean(neighbor.pinned) !== Boolean(w.pinned) ? Boolean(neighbor.pinned) : undefined;
      void persistOrder(w.id, session.ids, nextPinned);
    };

    dragCleanupRef.current = teardown;
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  };

  const refreshWindows = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.proxies.all })
    ]);

  const describeExitChange = (err: unknown) => {
    const body = (err as { body?: Record<string, unknown> } | null)?.body || {};
    const ec = (body.exitChange || {}) as Record<string, unknown>;
    const w = (body.warning || {}) as Record<string, unknown>;
    const fromCountry = String(ec.from || w.from || '').trim();
    const toCountry = String(ec.to || w.to || '').trim();
    const fromIp = String(ec.fromIp || '').trim();
    const toIp = String(ec.exitIp || ec.toIp || w.exitIp || '').trim();
    const fromLabel = fromIp ? `${fromIp}${fromCountry ? `（${fromCountry}）` : ''}` : fromCountry;
    const toLabel = toIp ? `${toIp}${toCountry ? `（${toCountry}）` : ''}` : toCountry;
    const tz = String(ec.timezone || '').trim();
    const msg = formatApiError(err, '网络出口与上次不一致');
    return { message: msg, fromLabel, toLabel, tz };
  };

  const runOpen = async (win: WindowModel, opts: { confirmExitChange?: boolean } | undefined, toastId: string | number): Promise<boolean> => {
    const confirmOpened = async (): Promise<boolean> => {
      for (let i = 0; i < 6; i += 1) {
        try {
          const list = await api.listWindows();
          const fresh = (Array.isArray(list) ? list : []).find((w) => w.id === win.id);
          if (fresh && isWindowRunning(fresh)) return true;
        } catch {
          // keep polling within the confirmation window
        }
        await new Promise((r) => setTimeout(r, 1500));
      }
      return false;
    };
    let recovered = false;
    try {
      if (opts) await api.openWindow(win.id, opts);
      else await api.openWindow(win.id);
    } catch (openErr) {
      const e = openErr as { code?: string; name?: string; message?: string; status?: number };
      if (!opts?.confirmExitChange && e?.status === 409 && (e?.code === 'exit_change_confirm' || (e?.code === 'invalid_proxy' && String(e?.message || '').includes('出口归属地发生变化')))) {
        const info = describeExitChange(openErr);
        message.dismiss(toastId);
        setExitConfirm({ win, message: info.message, fromLabel: info.fromLabel, toLabel: info.toLabel });
        return false;
      }
      const uncertain = e?.code === 'already_running' || e?.name === 'AbortError' || String(e?.message || '').includes('请求超时');
      if (!uncertain || !(await confirmOpened())) throw openErr;
      recovered = true;
    }
    setPulseId(win.id);
    window.setTimeout(() => setPulseId((cur) => (cur === win.id ? null : cur)), 700);
    if (recovered) {
      message.info(`窗口「${win.name}」已在运行，本次操作未完成`, { id: toastId, duration: 6000 });
    } else {
      message.success(`已打开「${win.name}」 · ${win.windowWidth || 1280}×${win.windowHeight || 800}`, { id: toastId });
    }
    return true;
  };

  const handleToggleRun = async (win: WindowModel) => {
    if (pendingIds.has(win.id)) return;
    const wasRunning = isWindowRunning(win);
    setPendingIds((prev) => new Set(prev).add(win.id));
    const toastId = message.loading(wasRunning ? `正在关闭「${win.name}」…` : `正在打开「${win.name}」…`);
    try {
      if (wasRunning) {
        await api.closeWindow(win.id);
        message.success(`已关闭「${win.name}」`, { id: toastId });
      } else {
        await runOpen(win, undefined, toastId);
      }
    } catch (err) {
      if (isKernelMissingError(err)) {
        message.error(`打开「${win.name}」失败：尚未安装浏览器内核`, {
          id: toastId,
          ...(onOpenKernelSetup
            ? { action: { label: '去下载', onClick: () => onOpenKernelSetup() } }
            : { duration: 6000 })
        });
      } else {
        message.error(`${wasRunning ? '关闭' : '打开'}「${win.name}」失败：${formatApiError(err)}`, { id: toastId, duration: 5000 });
      }
    } finally {
      await refreshWindows();
      setPendingIds((prev) => {
        const next = new Set(prev);
        next.delete(win.id);
        return next;
      });
    }
  };

  const handleConfirmExitChange = async () => {
    const target = exitConfirm?.win;
    if (!target || pendingIds.has(target.id)) return;
    setPendingIds((prev) => new Set(prev).add(target.id));
    const toastId = message.loading(`正在按当前出口对齐「${target.name}」的时区与语言并打开…`);
    try {
      await runOpen(target, { confirmExitChange: true }, toastId);
    } catch (err) {
      message.error(`打开「${target.name}」失败：${formatApiError(err)}`, { id: toastId, duration: 6000 });
    } finally {
      await refreshWindows();
      setPendingIds((prev) => {
        const next = new Set(prev);
        next.delete(target.id);
        return next;
      });
    }
  };

  const handleAlignExit = async (win: WindowModel) => {
    if (aligningId === win.id) return;
    setAligningId(win.id);
    const toastId = message.loading(`正在按出口 IP 对齐「${win.name}」的时区与语言…`);
    try {
      const r = await api.riskCheck(win.id, {
        force: true,
        align: true,
        overrideManual: true
      });
      if (r?.error) {
        message.error(`对齐失败：${String(r.error)}`, {
          id: toastId,
          duration: 6000
        });
      } else {
        const parts: string[] = [];
        if (r.declaredTimezone) parts.push(r.declaredTimezone);
        if (r.declaredLocale) parts.push(r.declaredLocale);
        const suffix = parts.length ? `（${parts.join(' · ')}）` : '';
        if (r.restartRequired || (isWindowRunning(win) && (r.aligned || r.localeRepaired))) {
          message.info(`已对齐「${win.name}」${suffix}，重启窗口后生效`, {
            id: toastId,
            duration: 5000
          });
        } else {
          message.success(`已按出口 IP 对齐「${win.name}」${suffix}`, {
            id: toastId
          });
        }
      }
      await refreshWindows();
      await queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
    } catch (err) {
      message.error(`对齐失败：${formatApiError(err)}`, {
        id: toastId,
        duration: 6000
      });
    } finally {
      setAligningId((cur) => (cur === win.id ? null : cur));
    }
  };

  const handleRestartBackend = async () => {
    if (restartingBackend) return;
    setRestartingBackend(true);
    try {
      await restartBackend();
      await initHostConnection();
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      await queryClient.invalidateQueries({ queryKey: queryKeys.trash.all });
      await queryClient.invalidateQueries({ queryKey: queryKeys.groups.all });
      await queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      await windowsQuery.refetch();
      message.success('本地服务重启指令已执行');
    } catch (err) {
      message.error(`重启后端失败：${formatApiError(err)}`);
    } finally {
      setRestartingBackend(false);
    }
  };

  const commitRemark = async (win: WindowModel) => {
    if (!remarkEdit || remarkEdit.id !== win.id) return;
    const next = remarkEdit.value.trim();
    setRemarkEdit(null);
    if (next === String(win.remark || '').trim()) return;
    try {
      await api.updateWindow(win.id, { remark: next });
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      message.success('备注已更新');
    } catch (err) {
      message.error(`备注保存失败：${formatApiError(err)}`);
    }
  };

  const openNew = () => {
    if (onNewWindow) onNewWindow();
    else setLocalForm({ open: true, editing: null });
  };
  const openEdit = (w: WindowModel) => {
    if (onEditWindow) onEditWindow(w);
    else setLocalForm({ open: true, editing: w });
  };
  const openRisk = (w: WindowModel) => {
    if (onRiskCheck) onRiskCheck(w);
    else setLocalRisk(w);
  };
  const openExport = (w: WindowModel) => {
    if (onExportBundle) onExportBundle(w);
    else setLocalBundle({ mode: 'export', win: w });
  };
  const openImport = () => {
    if (onImportBundle) onImportBundle();
    else setLocalBundle({ mode: 'import', win: null });
  };
  const openDelete = (w: WindowModel) => {
    if (onRequestDelete) onRequestDelete(w);
    else setLocalDelete(w);
  };

  const trashCount = trashQuery.data?.total ?? trashQuery.data?.items?.length ?? 0;

  if (trashOpen) {
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <TrashView onBack={() => setTrashOpen(false)} />
      </div>
    );
  }

  return (
    <div className="mx-auto flex min-h-0 w-full max-w-[1120px] flex-1 flex-col gap-4 px-3 pt-4 pb-5 sm:px-5 sm:pt-5">
      <h1 className="sr-only">浏览器窗口</h1>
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
              role="alert"
              className="flex flex-wrap items-center justify-between gap-3 rounded-[12px] px-4 py-2.5 text-body-sm"
              style={{
                background: 'var(--w-danger-soft)',
                border: '1px solid var(--w-danger)',
                color: 'var(--w-danger)'
              }}
            >
              <div className="flex items-center gap-2 font-medium">
                <AlertTriangle className="size-4 shrink-0" />
                <span>本地服务未响应，窗口启停与配置写入暂不可用。</span>
              </div>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={restartingBackend}
                onClick={() => void handleRestartBackend()}
                className="inline-flex items-center gap-1.5 rounded-[8px] px-3 py-1 text-label-md font-medium text-white disabled:opacity-60"
                style={{ background: 'var(--w-danger)' }}
              >
                <RefreshCw className={`size-3.5 ${restartingBackend ? 'animate-spin' : ''}`} />
                <span>{restartingBackend ? '重启中…' : '重启后端'}</span>
              </motion.button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <Tabs
        value={filter}
        onValueChange={(v) => setFilter(v as StatusFilter)}
        className="flex min-h-0 flex-1 flex-col gap-4"
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex w-full flex-wrap items-center gap-2.5 sm:w-auto">
            <div className="relative flex w-full items-center sm:w-72">
              <Search
                className="pointer-events-none absolute left-3 size-3.5"
                style={{ color: 'var(--w-text-faint)' }}
                aria-hidden="true"
              />
              <input
                ref={searchRef}
                type="search"
                autoComplete="off"
                spellCheck={false}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="搜索窗口、备注或代理…"
                aria-label="搜索窗口"
                className={`w-full rounded-[9px] py-1.5 pl-8 text-body-sm outline-none transition-colors ${query ? 'pr-8' : 'pr-12'}`}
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
                  className="hit-target-24 absolute right-2.5 inline-flex items-center justify-center rounded p-0.5 hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  <X className="size-3.5" />
                </button>
              ) : (
                <kbd
                  className="t-mono pointer-events-none absolute right-2 rounded px-1.5 py-0.5 text-mono-sm"
                  style={{
                    background: 'var(--w-surface-subtle)',
                    color: 'var(--w-text-faint)'
                  }}
                >
                  ⌘K
                </kbd>
              )}
            </div>

            <TabsList
              aria-label="窗口状态筛选"
              className="inline-flex flex-nowrap items-center gap-0.5 rounded-[9px] p-0.5"
              style={{
                background: 'var(--w-surface-subtle)',
                border: '1px solid var(--w-border)'
              }}
            >
              {(
                [
                  { id: 'all', label: '全部', count: windows.length },
                  { id: 'running', label: '运行中', count: runningCount }
                ] as const
              ).map((item) => {
                const active = filter === item.id;
                return (
                  <TabsTrigger
                    key={item.id}
                    value={item.id}
                    onClick={() => setFilter(item.id)}
                    className="relative inline-flex items-center gap-1.5 rounded-[7px] px-3 py-1 text-body-sm font-medium transition-colors data-[state=active]:border-0 data-[state=active]:bg-transparent data-[state=active]:shadow-none"
                    style={{
                      color: active ? 'var(--w-text)' : 'var(--w-text-muted)'
                    }}
                  >
                    {active && (
                      <motion.span
                        layoutId="v01-status-filter-pill"
                        transition={SPRING_GLIDE}
                        aria-hidden="true"
                        className="absolute inset-0 rounded-[7px]"
                        style={{
                          background: 'var(--w-surface)',
                          boxShadow: '0 1px 2px rgba(0,0,0,0.06)'
                        }}
                      />
                    )}
                    <span className="relative z-10">{item.label}</span>
                    <span
                      className="t-nums relative z-10 text-label-sm"
                      style={{
                        color: item.id === 'running' && item.count > 0 ? 'var(--w-running)' : 'var(--w-text-faint)'
                      }}
                    >
                      (<NumberFlow value={item.count} />)
                    </span>
                  </TabsTrigger>
                );
              })}
            </TabsList>
          </div>

        <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto">
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={() => setSimilarityOpen(true)}
            className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-[9px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-hover)] sm:px-3.5"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            <ShieldCheck className="size-3.5 shrink-0" />
            <span>相似度检查</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={() => setTemplatesOpen(true)}
            className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-[9px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-hover)] sm:px-3.5"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            <LayoutTemplate className="size-3.5 shrink-0" />
            <span>模板</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={openImport}
            className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-[9px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-hover)] sm:px-3.5"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            <Upload className="size-3.5 shrink-0" />
            <span>导入备份</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={() => {
              setTrashOpen(true);
            }}
            className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-[9px] px-3 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-hover)] sm:px-3.5"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            <Trash2 className="size-3.5 shrink-0" />
            <span>回收站</span>
            <span
              data-testid="workbench-trash-badge"
              className="t-nums inline-flex min-w-[20px] items-center justify-center rounded-full px-1.5 py-0.5 text-label-sm font-semibold"
              style={{
                background: trashCount > 0 ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                color: trashCount > 0 ? 'var(--w-brand)' : 'var(--w-text-muted)'
              }}
            >
              <NumberFlow value={trashCount} />
            </span>
          </motion.button>

          <motion.button
            type="button"
            whileHover={{ y: -0.5 }}
            whileTap={{ scale: 0.97 }}
            transition={SPRING_POP}
            onClick={openNew}
            className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-[9px] px-4 py-1.5 text-body-sm font-medium"
            style={{
              background: 'var(--w-accent)',
              color: 'var(--w-accent-fg)'
            }}
          >
            <Plus className="size-4 shrink-0" />
            <span>新建窗口</span>
          </motion.button>
        </div>
      </div>

      <TabsContent value={filter} className="mt-0 flex min-h-0 flex-1 flex-col">
        {!windowsQuery.isLoading && windows.length === 0 ? (
        <motion.div
          initial={{ opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.24, ease: EASE_OUT }}
          className="v01-card flex flex-col items-center justify-center px-6 py-20 text-center"
        >
          <div
            className="flex size-12 items-center justify-center rounded-[14px]"
            style={{
              background: 'var(--w-surface-subtle)',
              color: 'var(--w-text-muted)'
            }}
          >
            <Monitor className="size-6" />
          </div>
          <h2 className="mt-4 text-title-md font-semibold">还没有隔离浏览器窗口</h2>
          <p className="mt-1.5 max-w-[360px] text-body-sm" style={{ color: 'var(--w-text-muted)' }}>
            每个窗口拥有独立的本地 Profile、确定性硬件指纹与代理出口，互不串号、零云端上传。
          </p>
          <motion.button
            type="button"
            whileHover={{ scale: 1.02 }}
            whileTap={{ scale: 0.97 }}
            onClick={openNew}
            className="mt-6 inline-flex items-center gap-2 rounded-[10px] px-5 py-2.5 text-body-md font-medium"
            style={{
              background: 'var(--w-accent)',
              color: 'var(--w-accent-fg)'
            }}
          >
            <Plus className="size-4" />
            <span>创建第一个窗口</span>
          </motion.button>
        </motion.div>
      ) : (
        <section aria-label="浏览器窗口列表" className="v01-card flex min-h-0 flex-1 flex-col overflow-hidden">
          <AriaTable
            aria-label="浏览器窗口列表"
            rowCount={1 + Math.max(displayRows.length, 1)}
            colCount={4}
            className="flex min-h-0 flex-1 flex-col overflow-hidden"
          >
            <AriaTableRowGroup className="hidden shrink-0 md:block">
              <AriaTableRow
                rowIndex={1}
                className="grid grid-cols-12 items-center gap-3 px-4 py-2.5 text-label-sm font-medium"
                style={{
                  color: 'var(--w-text-faint)',
                  borderBottom: '1px solid var(--w-border)'
                }}
              >
                <AriaTableColumnHeader className="col-span-4">状态与名称</AriaTableColumnHeader>
                <AriaTableColumnHeader className="col-span-3">网络与出口</AriaTableColumnHeader>
                <AriaTableColumnHeader className="col-span-3">环境摘要</AriaTableColumnHeader>
                <AriaTableColumnHeader className="col-span-2 text-right">操作</AriaTableColumnHeader>
              </AriaTableRow>
            </AriaTableRowGroup>

          <ScrollArea responsive role="rowgroup" ref={scrollAreaRef} style={{ borderColor: 'var(--w-border)' }}>
            {displayRows.length === 0 ? (
              <AriaTableRow rowIndex={2}>
                    <AriaTableCell
                      colSpan={4}
                      className="py-14 text-center text-body-sm"
                      style={{ color: 'var(--w-text-muted)' }}
                    >
                      <LiveStatus>{windowsQuery.isLoading ? '正在加载窗口…' : '没有符合筛选条件的窗口'}</LiveStatus>
                    </AriaTableCell>
              </AriaTableRow>
            ) : (
              <div
                style={{
                  height: `${rowVirtualizer.getTotalSize()}px`,
                  width: '100%',
                  position: 'relative'
                }}
              >
                {rowVirtualizer.getVirtualItems().map((virtualRow) => {
                  const w = displayRows[virtualRow.index];
                  if (!w) return null;
                  const idx = virtualRow.index;
                  const isRunning = isWindowRunning(w);
                  const isPending = pendingIds.has(w.id);
                  const isPulsing = pulseId === w.id;
                  const isGrabbed = grabbedId === w.id;
                  const canMoveUp = idx > 0;
                  const canMoveDown = idx < displayRows.length - 1;
                  const proxy = proxyOf(w);
                  const screenLabel = formatScreenLabel(
                    (
                      w as WindowModel & {
                        expectedScreen?: {
                          width?: number;
                          height?: number;
                          devicePixelRatio?: number;
                          physicalWidth?: number;
                          physicalHeight?: number;
                          dpr?: number;
                        };
                      }
                    ).expectedScreen
                  );
                  const tz = proxy?.timezone || w.timezone || '';
                  const noiseOffLegacy =
                    w.coreType !== 'miniblink' &&
                    w.fingerprintNoise === false &&
                    !w.hideMediaDevices &&
                    !(Array.isArray(w.allowedLocalFonts) && w.allowedLocalFonts.length > 0);
                  const city = proxy ? proxy.city || proxy.region || proxy.country || proxy.exitIp || '' : '';
                  const boundExtCount = w.pluginAll
                    ? demoExtensions.length
                    : normalizeDemoPluginIds(w.pluginId).filter((id) => demoExtensionIdSet.has(id)).length;

                  return (
                    <div
                      key={w.id}
                      ref={rowVirtualizer.measureElement}
                      data-index={virtualRow.index}
                      role="row"
                      aria-rowindex={idx + 2}
                      data-window-row={w.id}
                      className="grid min-h-[58px] grid-cols-1 items-center gap-3 overflow-hidden px-4 py-2.5 transition-colors hover:bg-[var(--w-surface-hover)] md:grid-cols-12"
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        transform: `translateY(${virtualRow.start}px)`,
                        borderTop: virtualRow.index > 0 ? '1px solid var(--w-border)' : undefined,
                        opacity: draggingId === w.id ? 0.55 : 1,
                        zIndex: draggingId === w.id ? 2 : undefined
                      }}
                    >
                      <AriaTableCell className="flex min-w-0 items-center gap-2.5 md:col-span-4">
                        <button
                          ref={(el) => {
                            if (el) dragHandleRefs.current.set(w.id, el);
                            else dragHandleRefs.current.delete(w.id);
                          }}
                          type="button"
                          aria-label={`拖拽排序 ${w.name}`}
                          aria-pressed={isGrabbed}
                          aria-roledescription="可排序手柄"
                          aria-description="按空格或回车抓取后使用上下方向键移动，或按 Alt 加方向键快速排序"
                          title="按住拖拽调整顺序，或按空格键后使用上下方向键排序"
                          onPointerDown={(e) => beginHandleDrag(e, w)}
                          onKeyDown={(e) => handleDragHandleKeyDown(e, w, idx)}
                          onBlur={() => {
                            if (grabbedId === w.id && pendingHandleFocusIdRef.current !== w.id) {
                              setGrabbedId(null);
                            }
                          }}
                          className={`inline-flex size-6 shrink-0 touch-none select-none cursor-grab items-center justify-center rounded-[6px] active:cursor-grabbing hover:bg-[var(--w-surface-subtle)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--w-brand)] ${
                            isGrabbed ? 'bg-[var(--w-brand-soft)] ring-2 ring-[var(--w-brand)]' : ''
                          }`}
                          style={{ color: isGrabbed ? 'var(--w-brand)' : 'var(--w-text-faint)' }}
                        >
                          <GripVertical className="size-3.5" />
                        </button>
                        <span
                          role="img"
                          aria-label={isRunning ? '运行中' : '已停止'}
                          title={isRunning ? '运行中' : '已停止'}
                          data-status={isRunning ? 'running' : 'stopped'}
                          className={`size-2 shrink-0 rounded-full ${isRunning ? 'dot-running' : ''} ${isPulsing ? 'animate-pulse-confirm' : ''}`}
                          style={
                            isRunning
                              ? { background: 'var(--w-running)' }
                              : { background: 'transparent', border: '2px solid var(--w-stopped)' }
                          }
                        />
                        <div
                          className="min-w-0 flex-1"
                          title="双击编辑备注"
                          onDoubleClick={(e) => {
                            e.stopPropagation();
                            setRemarkEdit({ id: w.id, value: w.remark || '', returnFocusToMenu: false });
                          }}
                        >
                          <p
                            className="flex items-center gap-1 truncate text-body-md font-medium leading-snug"
                            style={{ color: 'var(--w-text)' }}
                          >
                            {w.pinned && <Pin className="size-3 shrink-0" style={{ color: 'var(--w-brand)' }} aria-label="已置顶" />}
                            <span className="truncate">{w.name}</span>
                          </p>
                          {remarkEdit?.id === w.id ? (
                            <input
                              ref={remarkInputRef}
                              autoFocus
                              autoComplete="off"
                              aria-label={`编辑备注 ${w.name}`}
                              value={remarkEdit.value}
                              onChange={(e) =>
                                setRemarkEdit((prev) => (prev ? { ...prev, value: e.target.value } : prev))
                              }
                              onBlur={() => void commitRemark(w)}
                              onKeyDown={(e) => {
                                if (e.key === 'Enter') {
                                  e.preventDefault();
                                  if (remarkEdit.returnFocusToMenu) {
                                    pendingMenuTriggerFocusIdRef.current = w.id;
                                  }
                                  void commitRemark(w);
                                }
                                if (e.key === 'Escape') {
                                  e.preventDefault();
                                  if (remarkEdit.returnFocusToMenu) {
                                    pendingMenuTriggerFocusIdRef.current = w.id;
                                  }
                                  setRemarkEdit(null);
                                }
                              }}
                              className="mt-0.5 w-full rounded border px-1 py-0.5 text-label-sm outline-none"
                              style={{
                                background: 'var(--w-surface)',
                                borderColor: 'var(--w-brand)',
                                color: 'var(--w-text)'
                              }}
                            />
                          ) : (
                            <p className="truncate text-label-sm leading-snug" style={{ color: 'var(--w-text-faint)' }}>
                              {w.remark || '双击添加备注'}
                            </p>
                          )}
                        </div>
                      </AriaTableCell>

                      <AriaTableCell className="flex min-w-0 flex-col gap-1.5 md:col-span-3">
                        <div className="flex min-w-0 flex-wrap items-center gap-1.5 md:flex-nowrap">
                          <span
                            className="t-mono break-words [overflow-wrap:anywhere] text-mono-sm font-medium md:truncate"
                            style={{ color: 'var(--w-text-secondary)' }}
                          >
                            {formatProxyLine(proxy)}
                          </span>
                          {(w.risk?.changed ?? (w.risk?.count ?? 0) > 0) && (
                            <motion.button
                              type="button"
                              whileTap={{ scale: 0.95 }}
                              onClick={(e) => {
                                e.stopPropagation();
                                openRisk(w);
                              }}
                              className="hit-target-24 shrink-0 rounded-full px-2 py-0.5 text-label-sm font-medium"
                              style={{
                                background: 'var(--w-warning-soft)',
                                color: 'var(--w-warning)'
                              }}
                            >
                              出口变化
                            </motion.button>
                          )}
                        </div>
                        <div className="flex min-w-0 items-center gap-1">
                          <span className="t-mono truncate text-mono-sm" style={{ color: 'var(--w-text-faint)' }}>
                            {proxy
                              ? [city, tz].filter(Boolean).join(' · ') || '出口待探测'
                              : tz || '出口待探测'}
                          </span>
                          <button
                            type="button"
                            disabled={aligningId === w.id}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleAlignExit(w);
                            }}
                            title="按当前出口 IP 重新探测并对齐时区与语言"
                            aria-label={`按出口对齐时区与语言 ${w.name}`}
                            className="hit-target-24 inline-flex shrink-0 items-center justify-center rounded-[6px] p-0.5 transition-colors hover:bg-[var(--w-surface-subtle)] disabled:opacity-60"
                            style={{ color: 'var(--w-text-faint)' }}
                          >
                            <RefreshCw className={`size-3 ${aligningId === w.id ? 'animate-spin' : ''}`} />
                          </button>
                        </div>
                      </AriaTableCell>

                      <AriaTableCell className="flex min-w-0 flex-col items-start gap-1.5 md:col-span-3">
                        <span className="t-mono text-mono-sm font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                          {[osLabelOf(w.osType), screenLabel].filter(Boolean).join(' · ')}
                        </span>
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span
                            title={`启动窗口大小：${w.windowWidth || 1280} × ${w.windowHeight || 800}${settings?.headless ? '（默认无头模式）' : ''}`}
                            className="t-mono inline-flex items-center gap-1 text-mono-sm"
                            style={{ color: 'var(--w-text-faint)' }}
                          >
                            <AppWindow className="size-3 shrink-0 opacity-80" aria-hidden="true" />
                            <span>
                              窗 {w.windowWidth || 1280}×{w.windowHeight || 800}
                            </span>
                          </span>
                          {noiseOffLegacy && (
                            <button
                              type="button"
                              title="旧版创建的窗口未开启指纹噪声，多窗并发易关联；已登录重要账号建议保持原样，其他窗口可在「编辑窗口 → 高级选项 → 内核能力」中手动开启"
                              onClick={(e) => {
                                e.stopPropagation();
                                openEdit(w);
                              }}
                              className="hit-target-24 shrink-0 rounded-full px-2 py-0.5 text-label-sm font-medium"
                              style={{
                                background: 'var(--w-warning-soft)',
                                color: 'var(--w-warning)'
                              }}
                            >
                              未开噪声
                            </button>
                          )}
                        </div>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setExtTarget(w);
                          }}
                          title="扩展管理"
                          aria-label={`${w.pluginAll ? '扩展 全部' : `扩展 ${boundExtCount}`}，管理 ${w.name}`}
                          className="hit-target-24 group inline-flex w-fit items-center gap-1 whitespace-nowrap py-0.5 text-left text-label-sm leading-4 transition-colors"
                          style={{
                            background: 'transparent',
                            color: w.pluginAll || boundExtCount > 0 ? 'var(--w-brand)' : 'var(--w-text-faint)'
                          }}
                        >
                          <Puzzle className="size-3 shrink-0 opacity-80" aria-hidden="true" />
                          <span className="group-hover:underline group-hover:underline-offset-2">
                            {w.pluginAll ? '扩展 全部' : `扩展 ${boundExtCount}`}
                          </span>
                        </button>
                      </AriaTableCell>

                      <AriaTableCell className="flex items-center justify-end gap-1.5 md:col-span-2">
                        <motion.button
                          type="button"
                          whileTap={{ scale: 0.92 }}
                          aria-label={`${w.pinned ? '取消置顶' : '置顶'} ${w.name}`}
                          aria-pressed={Boolean(w.pinned)}
                          title={w.pinned ? '取消置顶' : '置顶'}
                          onClick={() => void handleTogglePin(w)}
                          className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                          style={{ color: w.pinned ? 'var(--w-brand)' : 'var(--w-text-muted)' }}
                        >
                          {w.pinned ? <PinOff className="size-4" /> : <Pin className="size-4" />}
                        </motion.button>
                        <motion.button
                          type="button"
                          disabled={isPending || backendDown}
                          whileTap={{ scale: 0.95 }}
                          transition={SPRING_POP}
                          onClick={() => void handleToggleRun(w)}
                          className="inline-flex min-w-[62px] shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-[8px] px-3 py-1.5 text-body-sm font-medium disabled:cursor-not-allowed"
                          style={
                            isPending
                              ? {
                                  background: 'var(--w-surface-2)',
                                  color: 'var(--w-text-secondary)'
                                }
                              : isRunning
                                ? {
                                    background: 'var(--w-danger-soft)',
                                    color: 'var(--w-danger)'
                                  }
                                : {
                                    background: 'var(--w-accent)',
                                    color: 'var(--w-accent-fg)',
                                    opacity: backendDown ? 0.5 : 1
                                  }
                          }
                        >
                          {isPending && <Loader2 className="size-3 animate-spin" />}
                          <span>{isPending ? '处理' : isRunning ? '关闭' : '打开'}</span>
                        </motion.button>

                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <button
                              ref={(el) => {
                                if (el) menuTriggerRefs.current.set(w.id, el);
                                else menuTriggerRefs.current.delete(w.id);
                              }}
                              type="button"
                              aria-label={`更多操作 ${w.name}`}
                              onClick={(e) => e.stopPropagation()}
                              className="inline-flex size-8 items-center justify-center rounded-[8px] transition-all active:scale-90 hover:bg-[var(--w-surface-subtle)]"
                              style={{ color: 'var(--w-text-muted)' }}
                            >
                              <MoreHorizontal className="size-4" />
                            </button>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent
                            align="end"
                            className="z-[120] w-[176px]"
                            onCloseAutoFocus={(e) => {
                              if (pendingRemarkFocusIdRef.current === w.id) {
                                e.preventDefault();
                                pendingRemarkFocusIdRef.current = null;
                                setRemarkEdit({ id: w.id, value: w.remark || '', returnFocusToMenu: true });
                              }
                            }}
                          >
                            <DropdownMenuItem icon={<Pencil />} onSelect={() => openEdit(w)}>
                              编辑窗口
                            </DropdownMenuItem>
                            <DropdownMenuItem icon={<StickyNote />} onSelect={() => startRemarkEditFromMenu(w)}>
                              编辑备注
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              icon={w.pinned ? <PinOff /> : <Pin />}
                              onSelect={() => void handleTogglePin(w)}
                            >
                              {w.pinned ? '取消置顶' : '置顶'}
                            </DropdownMenuItem>

                            <DropdownMenuSeparator />

                            <DropdownMenuItem
                              icon={<ArrowUp />}
                              disabled={!canMoveUp}
                              onSelect={() => void moveWindowByDelta(w, -1)}
                            >
                              上移
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              icon={<ArrowDown />}
                              disabled={!canMoveDown}
                              onSelect={() => void moveWindowByDelta(w, 1)}
                            >
                              下移
                            </DropdownMenuItem>

                            <DropdownMenuSeparator />

                            <DropdownMenuItem icon={<Globe />} onSelect={() => openRisk(w)}>
                              核验出口 IP
                            </DropdownMenuItem>
                            <DropdownMenuItem icon={<Archive />} onSelect={() => openExport(w)}>
                              导出备份 (.whorl)
                            </DropdownMenuItem>

                            <DropdownMenuSeparator />

                            <DropdownMenuItem
                              danger
                              icon={<Trash2 className="text-error" />}
                              onSelect={() => openDelete(w)}
                            >
                              删除窗口
                            </DropdownMenuItem>
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </AriaTableCell>
                    </div>
                  );
                })}
              </div>
            )}
          </ScrollArea>
          </AriaTable>
        </section>
      )}
      </TabsContent>
      </Tabs>

      {!onNewWindow && (
        <WindowFormModal
          open={localForm.open}
          editing={localForm.editing}
          templatePreset={!localForm.editing ? presetTemplate : null}
          nextAutoNumber={windows.length + 1}
          onClose={() => {
            setLocalForm({ open: false, editing: null });
            setPresetTemplate(null);
          }}
        />
      )}
      <SimilarityModal open={similarityOpen} onClose={() => setSimilarityOpen(false)} />
      <TemplatesModal
        open={templatesOpen}
        onClose={() => setTemplatesOpen(false)}
        onUseTemplate={(tpl) => {
          setTemplatesOpen(false);
          if (onApplyTemplate) {
            onApplyTemplate(tpl);
          } else {
            setPresetTemplate(tpl);
            setLocalForm({ open: true, editing: null });
          }
        }}
      />
      {!onRiskCheck && <RiskCheckModal target={localRisk} onClose={() => setLocalRisk(null)} />}
      {!onExportBundle && !onImportBundle && (
        <BundleModal
          mode={localBundle.mode}
          targetWindow={localBundle.win}
          targetName={localBundle.win?.name}
          onClose={() => setLocalBundle({ mode: null, win: null })}
        />
      )}
      {!onRequestDelete && <DeleteConfirmModal target={localDelete} onClose={() => setLocalDelete(null)} />}
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {reorderStatus}
      </div>
      <WindowExtensionsModal
        window={extTarget ? windows.find((item) => item.id === extTarget.id) ?? extTarget : null}
        onClose={() => setExtTarget(null)}
        onSaved={async () => {
          await windowsQuery.refetch();
        }}
      />
      <ConfirmModal
        open={Boolean(exitConfirm)}
        ariaLabel="确认网络出口变更"
        title="网络出口与上次使用不一致"
        description={exitConfirm
          ? `窗口「${exitConfirm.win.name}」${
              exitConfirm.fromLabel || exitConfirm.toLabel
                ? `的上次出口为 ${exitConfirm.fromLabel || '未知'}，当前出口为 ${exitConfirm.toLabel || '未知'}`
                : `：${exitConfirm.message}`
            }。继续打开会先按当前出口更新窗口的时区与语言，再启动浏览器。`
          : ''}
        confirmText="对齐并打开"
        cancelText="取消"
        onClose={() => setExitConfirm(null)}
        onConfirm={async () => {
          await handleConfirmExitChange();
          setExitConfirm(null);
        }}
      />
    </div>
  );
}
