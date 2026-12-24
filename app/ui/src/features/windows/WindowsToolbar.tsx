import type { ReactNode } from 'react';
import {
  CheckSquare, Download, Folder, Layers, Search, Square, StopCircle,
  Trash2, Upload, X
} from 'lucide-react';
import type { GroupModel } from '../../lib/types';
import { Button, Checkbox, Tabs, TabsList, TabsTrigger } from '../../components/ui';
import type { TabKey } from './window-utils';

export interface WindowsHeaderProps {
  total: number;
  running: number;
  stopAllBusy: boolean;
  onBatchCreate: () => void;
  onImport: () => void;
  onStopAll: () => void;
}

export function WindowsHeader({ total, running, stopAllBusy, onBatchCreate, onImport, onStopAll }: WindowsHeaderProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-gutter-md">
      <div className="flex flex-wrap items-baseline gap-gutter-md">
        <h1 className="font-headline text-headline-lg text-on-surface">窗口管理</h1>
        <p className="font-body text-body-sm text-on-surface-variant tabular-nums" data-testid="windows-summary">
          共 {total} 个隔离环境 ·{' '}
          <span className="text-tertiary font-medium">{running} 个运行中</span>
        </p>
      </div>

      <div className="flex flex-wrap items-center gap-gutter-sm">
        <Button
          variant="secondary"
          icon={<Layers className="size-4 text-on-surface-variant" aria-hidden="true" />}
          onClick={onBatchCreate}
        >
          批量创建
        </Button>
        <Button
          variant="secondary"
          icon={<Upload className="size-4 text-on-surface-variant" aria-hidden="true" />}
          onClick={onImport}
        >
          导入配置
        </Button>
        <Button
          variant={running > 0 ? 'danger-soft' : 'secondary'}
          loading={stopAllBusy}
          icon={stopAllBusy ? undefined : <StopCircle className="size-4" aria-hidden="true" />}
          disabled={running === 0}
          onClick={onStopAll}
        >
          全部停止
        </Button>
      </div>
    </div>
  );
}

export interface WindowsBatchBarProps {
  count: number;
  busyAction: string | null;
  onOpen: () => void;
  onClose: () => void;
  onReset: () => void;
  onMove: () => void;
  onExport: () => void;
  onDelete: () => void;
  onClear: () => void;
}

export function WindowsBatchBar({
  count, busyAction, onOpen, onClose, onReset, onMove, onExport, onDelete, onClear
}: WindowsBatchBarProps) {
  if (count <= 0) return null;
  return (
    <div
      role="region"
      aria-label="批量操作"
      className="sticky top-16 z-20 flex flex-wrap items-center gap-2 rounded-full border border-outline-variant bg-surface-lowest px-4 py-2 shadow-dock"
    >
      <span className="flex items-center gap-1.5 text-label-md text-on-surface tabular-nums">
        <CheckSquare className="size-4 text-primary" aria-hidden="true" />
        已选 <b data-testid="selected-count">{count}</b> 个
      </span>
      <span className="h-4 w-px bg-outline-variant mx-1" aria-hidden="true" />
      <Button variant="secondary" size="sm" loading={busyAction === 'batch-open'} onClick={onOpen}>打开</Button>
      <Button variant="secondary" size="sm" loading={busyAction === 'batch-close'} onClick={onClose}>关闭</Button>
      <Button variant="secondary" size="sm" onClick={onReset}>重置指纹</Button>
      <Button variant="secondary" size="sm" icon={<Folder className="size-3.5" aria-hidden="true" />} onClick={onMove}>
        移动到分组
      </Button>
      <Button variant="secondary" size="sm" icon={<Download className="size-3.5" aria-hidden="true" />} onClick={onExport}>
        导出
      </Button>
      <Button variant="danger-soft" size="sm" icon={<Trash2 className="size-3.5" aria-hidden="true" />} onClick={onDelete}>
        删除
      </Button>
      <span className="h-4 w-px bg-outline-variant mx-1" aria-hidden="true" />
      <Button variant="ghost" size="sm" onClick={onClear}>取消选择</Button>
    </div>
  );
}

export interface DirectoryToolbarProps {
  tab: TabKey;
  counts: { total: number; running: number; stopped: number; risk: number };
  groupFilter: string;
  groups: GroupModel[];
  groupCounts: Map<string, number>;
  query: string;
  onTabChange: (tab: TabKey) => void;
  onGroupChange: (groupId: string) => void;
  onManageGroups: () => void;
  onExport: () => void;
  onQueryChange: (q: string) => void;
}

export function DirectoryToolbar({
  tab, counts, groupFilter, groups, groupCounts, query,
  onTabChange, onGroupChange, onManageGroups, onExport, onQueryChange
}: DirectoryToolbarProps) {
  return (
    <div className="px-gutter-md py-gutter-sm bg-surface-container-low border-b border-outline-variant flex flex-wrap items-center justify-between gap-gutter-md">
      <Tabs variant="pill" value={tab} onValueChange={(v) => onTabChange(v as TabKey)}>
        <TabsList aria-label="环境分类筛选">
          <TabsTrigger value="all" className="tabular-nums">全部环境 ({counts.total})</TabsTrigger>
          <TabsTrigger value="running" className="tabular-nums">运行中 ({counts.running})</TabsTrigger>
          <TabsTrigger value="stopped" className="tabular-nums">已停止 ({counts.stopped})</TabsTrigger>
          <TabsTrigger value="risk" className="tabular-nums">风险预警 ({counts.risk})</TabsTrigger>
        </TabsList>
      </Tabs>

      <div className="flex flex-wrap items-center gap-gutter-sm">
        <select
          aria-label="按分组筛选"
          value={groupFilter}
          onChange={(e) => onGroupChange(e.target.value)}
          className="rounded-full bg-surface-lowest border border-outline-variant px-3 py-1.5 text-label-md text-on-surface focus:outline-none focus:border-primary"
        >
          <option value="all">全部分组</option>
          <option value="none">未分组 ({groupCounts.get('') || 0})</option>
          {groups.map((g) => (
            <option key={g.id} value={g.id}>
              {g.name} ({groupCounts.has(g.id) ? groupCounts.get(g.id) : (g.count || 0)})
            </option>
          ))}
        </select>

        <Button variant="icon" size="sm" aria-label="管理分组" title="管理分组" onClick={onManageGroups}>
          <Folder className="size-4" aria-hidden="true" />
        </Button>
        <Button variant="icon" size="sm" aria-label="导出环境" title="导出环境" onClick={onExport}>
          <Download className="size-4" aria-hidden="true" />
        </Button>

        <div className="relative flex items-center w-56">
          <Search className="size-3.5 absolute left-2.5 text-on-surface-variant pointer-events-none" aria-hidden="true" />
          <input
            type="search"
            value={query}
            onChange={(e) => onQueryChange(e.target.value)}
            placeholder="实时筛选环境..."
            aria-label="搜索环境"
            autoComplete="off"
            className="w-full rounded-full bg-surface-lowest border border-outline-variant pl-8 pr-7 py-1.5 text-body-sm text-on-surface placeholder:text-on-surface-variant/70 focus:outline-none focus:border-primary focus:ring-1 focus:ring-primary"
          />
          {query ? (
            <button
              type="button"
              aria-label="清空搜索"
              onClick={() => onQueryChange('')}
              className="absolute right-2 inline-flex size-4 items-center justify-center rounded-full text-on-surface-variant hover:text-on-surface"
            >
              <X className="size-3" aria-hidden="true" />
            </button>
          ) : null}
        </div>

        <span className="hidden xl:inline font-mono text-mono-sm text-on-surface-variant tabular-nums whitespace-nowrap">
          按活跃状态置顶排序
        </span>
      </div>
    </div>
  );
}

export function DirectoryColumnHeader({ checked, onCheckAll }: { checked: boolean | 'indeterminate'; onCheckAll: (on: boolean) => void }) {
  return (
    <div className="hidden md:grid grid-cols-12 gap-gutter-sm px-gutter-md py-2 border-b border-outline-variant bg-surface-container-lowest font-label text-label-sm text-on-surface-variant">
      <div className="col-span-4 flex items-center gap-3">
        <Checkbox checked={checked} onCheckedChange={(c) => onCheckAll(c === true)} aria-label="全选当前列表" />
        <span>账号环境与备注</span>
      </div>
      <div className="col-span-2">内核与系统</div>
      <div className="col-span-3">代理出口 / 延迟</div>
      <div className="col-span-1">状态</div>
      <div className="col-span-2 text-right">操作</div>
    </div>
  );
}

export function WindowsSectionCard({ children }: { children: ReactNode }) {
  return (
    <section
      aria-label="全部账号环境目录"
      className="rounded-md bg-surface-container-lowest border border-outline-variant overflow-hidden flex flex-col"
    >
      {children}
    </section>
  );
}
