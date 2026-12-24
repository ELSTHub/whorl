import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Monitor, Search } from 'lucide-react';
import { api, state as apiState } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import { useWindowFormDrawer } from '../../lib/router';
import type { GroupModel, ProxyModel, WindowModel } from '../../lib/types';
import { Button, EmptyState, ErrorBox, SkeletonList, toast } from '../../components/ui';
import { queryKeys, useGroups, useProxies, useWindows } from '../../queries/hooks';
import { WindowRow } from './WindowRow';
import { WindowsEmptyState } from './WindowsEmptyState';
import { WindowsModals, type ModalState } from './WindowsModals';
import {
  DirectoryColumnHeader, DirectoryToolbar, WindowsBatchBar, WindowsHeader, WindowsSectionCard
} from './WindowsToolbar';
import { useWindowVirtualList } from './useWindowVirtualList';
import {
  buildWindowIndex, isWindowRisk, isWindowRunning, markNoticeSeen, noticeSeen, readInitialQuery, type TabKey
} from './window-utils';

export interface WindowsPageProps {
  initialQuery?: string;
}

function notifyIpChanges(rows: WindowModel[]) {
  if (typeof window === 'undefined') return;
  const hits = rows.filter((w) =>
    w.ipChangeNoticeSwitch === true && w.risk && Number(w.risk.count) > 0 && w.risk.last
    && !noticeSeen(w.id, w.risk.last.at)
  );
  hits.slice(0, 3).forEach((w) => {
    const l = w.risk!.last!;
    toast('IP 归属地变化', {
      desc: `${w.name}：${l.from || '?'} → ${l.to || '?'}`,
      type: 'error',
      dedupeKey: `risk-${w.id}-${l.at}`
    });
    markNoticeSeen(w.id, l.at);
  });
  if (hits.length > 3) {
    toast(`另有 ${hits.length - 3} 个环境出口变化`, {
      desc: '列表中有「出口变化」标记，点击可查看对账',
      type: 'error',
      dedupeKey: 'risk-overflow-notice'
    });
    hits.slice(3).forEach((w) => markNoticeSeen(w.id, w.risk?.last?.at));
  }
}

export function WindowsPage(props: WindowsPageProps = {}) {
  const queryClient = useQueryClient();
  const drawer = useWindowFormDrawer();
  const { openNew, openEdit } = drawer;
  const windowsQuery = useWindows();
  const groupsQuery = useGroups();
  const proxiesQuery = useProxies();

  const windows = useMemo<WindowModel[]>(() => (windowsQuery.data as WindowModel[] | undefined) || [], [windowsQuery.data]);
  const groups = useMemo<GroupModel[]>(() => (groupsQuery.data as GroupModel[] | undefined) || [], [groupsQuery.data]);

  const [tab, setTab] = useState<TabKey>('all');
  const [groupFilter, setGroupFilter] = useState('all');
  const [query, setQuery] = useState(() => readInitialQuery(props.initialQuery));
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [pendingIds, setPendingIds] = useState<Set<string>>(() => new Set());
  const pendingRef = useRef<Set<string>>(new Set());
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [modal, setModal] = useState<ModalState>({ kind: 'none' });
  const refresh = useCallback(async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.groups.all })
    ]);
  }, [queryClient]);

  // 抽屉关闭后同步刷新列表（抽屉写库不经过本页）
  const prevDrawerOpenRef = useRef(drawer.open);
  useEffect(() => {
    const wasOpen = prevDrawerOpenRef.current;
    prevDrawerOpenRef.current = drawer.open;
    if (wasOpen && !drawer.open) void refresh();
  }, [drawer.open, refresh]);

  useEffect(() => {
    if (windowsQuery.data) notifyIpChanges(windowsQuery.data as WindowModel[]);
  }, [windowsQuery.data]);

  // 行内筛选受控状态，与 initialQuery / hash ?q= 同步
  useEffect(() => {
    setQuery(props.initialQuery !== undefined ? props.initialQuery : readInitialQuery());
  }, [props.initialQuery]);

  const counts = useMemo(() => {
    let running = 0, stopped = 0, risk = 0;
    for (const w of windows) {
      if (isWindowRunning(w)) running += 1;
      else stopped += 1;
      if (isWindowRisk(w)) risk += 1;
    }
    return { total: windows.length, running, stopped, risk };
  }, [windows]);

  const groupCounts = useMemo(() => {
    const m = new Map<string, number>();
    for (const w of windows) {
      const gid = w.groupId || '';
      m.set(gid, (m.get(gid) || 0) + 1);
    }
    return m;
  }, [windows]);

  const indexEntries = useMemo(
    () => buildWindowIndex(windows, (proxiesQuery.data as ProxyModel[] | undefined) || [], groups),
    [windows, proxiesQuery.data, groups]
  );

  const filteredRows = useMemo(() => {
    const q = query.trim().toLowerCase();
    return indexEntries.filter((e) => {
      if (tab === 'running' && !e.running) return false;
      if (tab === 'stopped' && e.running) return false;
      if (tab === 'risk' && !e.risk) return false;
      if (groupFilter === 'none' && e.groupId) return false;
      if (groupFilter !== 'all' && groupFilter !== 'none' && e.groupId !== groupFilter) return false;
      return !q || e.hay.includes(q);
    }).map((e) => e.win);
  }, [indexEntries, tab, groupFilter, query]);

  const { listRef, virtualizer, items: virtualItems, scrollMargin, totalSize } = useWindowVirtualList(
    filteredRows, [tab, groupFilter], [counts.total, tab, groupFilter]
  );

  const selectedVisibleCount = useMemo(
    () => filteredRows.reduce((acc, w) => acc + (selected.has(w.id) ? 1 : 0), 0),
    [filteredRows, selected]
  );

  const toggleSelect = useCallback((id: string, checked: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (checked) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const toggleAllVisible = useCallback((checked: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      filteredRows.forEach((w) => {
        if (checked) next.add(w.id);
        else next.delete(w.id);
      });
      return next;
    });
  }, [filteredRows]);

  const clearSelection = useCallback(() => setSelected(new Set()), []);

  const handleToggleRun = useCallback((win: WindowModel) => {
    if (pendingRef.current.has(win.id)) return;
    pendingRef.current.add(win.id);
    setPendingIds(new Set(pendingRef.current));
    const running = isWindowRunning(win);
    void (async () => {
      try {
        if (running) {
          await api.closeWindow(win.id);
          toast('已关闭窗口', { desc: win.name, type: 'ok', dedupeKey: `win-stop-${win.id}` });
        } else {
          const r = (await api.openWindow(win.id)) as { pid?: number; port?: number } | null;
          const cdpLabel = Number(r?.port) > 0 ? `调试端口 ${r!.port}` : '零 CDP 生产模式';
          toast('内核已启动', {
            desc: [win.name, r?.pid ? `pid ${r.pid}` : '', cdpLabel].filter(Boolean).join(' · '),
            type: 'ok',
            dedupeKey: `win-start-${win.id}`
          });
        }
        await refresh();
      } catch (err) {
        toast('操作失败', { desc: formatApiError(err), type: 'error', dedupeKey: `win-toggle-err-${win.id}` });
      } finally {
        pendingRef.current.delete(win.id);
        setPendingIds(new Set(pendingRef.current));
      }
    })();
  }, [refresh]);

  const openArgsFor = useCallback((id: string) => setModal({ kind: 'args', id }), []);
  const openVerifyFor = useCallback((id: string) => setModal({ kind: 'verify', id }), []);
  const openRiskFor = useCallback((id: string) => setModal({ kind: 'risk', id }), []);
  const openResetFor = useCallback((ids: string[]) => setModal({ kind: 'reset', ids }), []);
  const openExportFor = useCallback((w: WindowModel) => setModal({ kind: 'export', ids: [w.id] }), []);
  const openMoveFor = useCallback((ids: string[]) => setModal({ kind: 'move', ids }), []);
  const openDeleteFor = useCallback((ids: string[], label: string) => setModal({ kind: 'delete', ids, label }), []);

  const handleDuplicate = useCallback((row: WindowModel) => {
    void (async () => {
      try {
        const copy: Record<string, unknown> = { ...row };
        delete copy.proxy;
        delete copy.group;
        copy.name = row.name + '-副本';
        copy.status = 'stopped';
        copy.lastOpenAt = null;
        await api.createWindow(copy);
        toast('已复制环境', { desc: `${String(copy.name)} · 指纹逐字段沿用源环境`, type: 'ok' });
        await refresh();
      } catch (err) {
        toast('复制失败', { desc: formatApiError(err), type: 'error' });
      }
    })();
  }, [refresh]);

  const handleStopAll = async () => {
    if (busyAction || counts.running === 0) return;
    setBusyAction('stop-all');
    try {
      const r = (await api.stopAllWindows()) as { closed?: string[] } | null;
      await refresh();
      toast('已全部停止', {
        desc: `已关闭 ${r?.closed?.length ?? counts.running} 个运行中的环境`,
        type: 'ok',
        dedupeKey: 'stop-all-ok'
      });
    } catch (err) {
      toast('全部停止失败', { desc: formatApiError(err), type: 'error', dedupeKey: 'stop-all-err' });
    } finally {
      setBusyAction(null);
    }
  };

  const handleBatchRun = async (action: 'open' | 'close') => {
    const ids = Array.from(selected);
    if (!ids.length || busyAction) return;
    setBusyAction(`batch-${action}`);
    let ok = 0;
    for (const id of ids) {
      try {
        if (action === 'open') await api.openWindow(id);
        else await api.closeWindow(id);
        ok += 1;
      } catch { /* 单个失败不阻断整批 */ }
    }
    setBusyAction(null);
    setSelected(new Set());
    toast(action === 'open' ? '批量启动完成' : '批量关闭完成', {
      desc: `${ok}/${ids.length} 个环境执行成功`,
      type: ok === ids.length ? 'ok' : 'error',
      dedupeKey: `batch-${action}-result`
    });
    await refresh();
  };

  const clearFilters = () => {
    setQuery('');
    setGroupFilter('all');
    setTab('all');
  };

  const closeModal = useCallback(() => setModal({ kind: 'none' }), []);
  const handleModalChanged = useCallback(() => { void refresh(); }, [refresh]);
  const loadError = windowsQuery.isError ? formatApiError(windowsQuery.error, '本机服务没有响应') : null;
  const isEmpty = !windowsQuery.isLoading && !loadError && counts.total === 0;

  return (
    <section aria-label="窗口管理" className="w-full max-w-[1440px] mx-auto flex flex-col gap-gutter-md pb-20">
      {!isEmpty && (
        <WindowsHeader
          total={counts.total}
          running={counts.running}
          stopAllBusy={busyAction === 'stop-all'}
          onBatchCreate={() => setModal({ kind: 'batch' })}
          onImport={() => setModal({ kind: 'import' })}
          onStopAll={() => { void handleStopAll(); }}
        />
      )}

      {windowsQuery.isLoading ? (
        <SkeletonList rows={8} cols={5} />
      ) : loadError ? (
        <div className="flex flex-col gap-3">
          <ErrorBox
            title="环境列表加载失败"
            description={`本机服务 ${apiState.baseUrl} 没有响应。${loadError}`}
            onRetry={() => { void windowsQuery.refetch(); }}
            actionLabel="重新加载"
          />
          <EmptyState
            icon={<Monitor className="size-7" aria-hidden="true" />}
            title="本机 OpenAPI 服务未启动"
            description="在项目根目录运行 ./start.sh --web，或在设置页把数据模式切到「离线演示」使用内置数据。"
            action={<Button variant="primary" onClick={() => openNew()}>新建窗口</Button>}
          />
        </div>
      ) : isEmpty ? (
        <div className="flex flex-1 items-center justify-center min-h-[60vh]">
          <WindowsEmptyState
            onNew={() => openNew()}
            onImport={() => setModal({ kind: 'import' })}
            onBatch={() => setModal({ kind: 'batch' })}
          />
        </div>
      ) : (
        <>
          <WindowsBatchBar
            count={selected.size}
            busyAction={busyAction}
            onOpen={() => { void handleBatchRun('open'); }}
            onClose={() => { void handleBatchRun('close'); }}
            onReset={() => setModal({ kind: 'reset', ids: Array.from(selected) })}
            onMove={() => setModal({ kind: 'move', ids: Array.from(selected) })}
            onExport={() => setModal({ kind: 'export', ids: Array.from(selected) })}
            onDelete={() => setModal({ kind: 'delete', ids: Array.from(selected), label: `${selected.size} 个环境` })}
            onClear={clearSelection}
          />

          <WindowsSectionCard>
            <DirectoryToolbar
              tab={tab}
              counts={counts}
              groupFilter={groupFilter}
              groups={groups}
              groupCounts={groupCounts}
              query={query}
              onTabChange={setTab}
              onGroupChange={setGroupFilter}
              onManageGroups={() => setModal({ kind: 'groups' })}
              onExport={() => setModal({ kind: 'export', ids: null })}
              onQueryChange={setQuery}
            />
            <DirectoryColumnHeader
              checked={filteredRows.length > 0 && selectedVisibleCount === filteredRows.length
                ? true
                : selectedVisibleCount > 0 ? 'indeterminate' : false}
              onCheckAll={toggleAllVisible}
            />

            {filteredRows.length === 0 ? (
              <div className="p-gutter-md">
                <EmptyState
                  icon={<Search className="size-6" aria-hidden="true" />}
                  title="没有匹配的环境"
                  description={`当前搜索条件与状态筛选下没有任何环境，清空条件可以看到全部 ${counts.total} 个窗口。`}
                  compact
                  action={<Button variant="primary" size="sm" onClick={clearFilters}>清空筛选</Button>}
                />
              </div>
            ) : (
              <div
                ref={(node) => {
                  listRef.current = node;
                }}
                data-testid="virtual-list"
                className="relative"
                style={{ height: `${totalSize}px`, position: 'relative' }}
              >
                {virtualItems.map((item) => {
                  const win = filteredRows[item.index];
                  if (!win) return null;
                  return (
                    <WindowRow
                      key={item.key}
                      index={item.index}
                      rowRef={virtualizer.measureElement}
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        transform: `translateY(${item.start - scrollMargin}px)`
                      }}
                      win={win}
                      selected={selected.has(win.id)}
                      pending={pendingIds.has(win.id)}
                      onToggleSelect={toggleSelect}
                      onToggleRun={handleToggleRun}
                      onEdit={openEdit}
                      onOpenArgs={openArgsFor}
                      onOpenVerify={openVerifyFor}
                      onOpenRisk={openRiskFor}
                      onResetFingerprint={openResetFor}
                      onDuplicate={handleDuplicate}
                      onExport={openExportFor}
                      onMoveGroup={openMoveFor}
                      onDelete={openDeleteFor}
                    />
                  );
                })}
              </div>
            )}
          </WindowsSectionCard>
        </>
      )}

      <WindowsModals
        modal={modal}
        windows={windows}
        filteredRows={filteredRows}
        selected={selected}
        groups={groups}
        onClose={closeModal}
        onChanged={handleModalChanged}
        onClearSelection={clearSelection}
      />
    </section>
  );
}

export default WindowsPage;
