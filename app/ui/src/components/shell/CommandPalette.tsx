import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Command } from 'cmdk';
import { useQueryClient } from '@tanstack/react-query';
import {
  Monitor, Moon, Play, Plus, Search, Settings, Square, Sun, Workflow
} from 'lucide-react';
import { Command as CommandIcon } from 'lucide-react';
import { api } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import { navigateToHash } from '../../lib/router';
import { setTheme } from '../../lib/theme';
import type { WindowModel } from '../../lib/types';
import { queryKeys } from '../../queries/keys';
import { useWindows } from '../../queries/hooks';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '../ui/Dialog';
import { toast } from '../ui/Toast';
import { cn } from '../ui/cn';

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

const PAGES = [
  { label: '窗口管理', path: '/windows', Icon: Monitor, keywords: 'windows 窗口 环境' },
  { label: '系统设置', path: '/settings', Icon: Settings, keywords: 'settings 设置 偏好' }
];

function Item({ value, keywords, onSelect, icon, children, className }: {
  value: string; keywords?: string[]; onSelect: () => void;
  icon?: ReactNode; children: ReactNode; className?: string;
}) {
  return (
    <Command.Item
      value={value}
      keywords={keywords}
      onSelect={onSelect}
      className={cn(
        'flex cursor-pointer select-none items-center gap-3 rounded-md px-3 py-2 text-body-sm text-on-surface outline-none',
        'data-[selected=true]:bg-surface-container-low data-[selected=true]:text-primary',
        className
      )}
    >
      {icon && <span className="shrink-0 text-on-surface-variant [&_svg]:size-4">{icon}</span>}
      {children}
    </Command.Item>
  );
}

export function CommandPalette({ open, onOpenChange }: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const qc = useQueryClient();

  useEffect(() => {
    if (open) setQuery('');
  }, [open]);

  const run = async (fn: () => Promise<unknown>, okTitle: string, dedupeKey?: string, invalidateWindows = false) => {
    if (busy) return;
    setBusy(true);
    try {
      await fn();
      if (invalidateWindows) {
        await Promise.all([
          qc.invalidateQueries({ queryKey: queryKeys.windows.all }),
          qc.invalidateQueries({ queryKey: queryKeys.groups.all })
        ]);
      }
      toast(okTitle, { type: 'ok', dedupeKey: dedupeKey || `cmd-${okTitle}` });
      onOpenChange(false);
    } catch (e) {
      toast('操作失败', { desc: formatApiError(e), type: 'error', dedupeKey: dedupeKey || 'cmd-err' });
    } finally {
      setBusy(false);
    }
  };

  const toggleWindow = (w: WindowModel) => {
    const running = w.status === 'running';
    void run(
      () => (running ? api.closeWindow(w.id) : api.openWindow(w.id)),
      `${running ? '已停止' : '已启动'}「${w.name}」`,
      `cmd-win-${w.id}-${running ? 'stop' : 'start'}`,
      true
    );
  };

  const openNew = () => {
    onOpenChange(false);
    navigateToHash('/windows/new');
  };

  const openEdit = (id: string) => {
    onOpenChange(false);
    navigateToHash(`/windows/${encodeURIComponent(id)}`);
  };

  const goPage = (path: string) => {
    onOpenChange(false);
    navigateToHash(path);
  };

  const itemsClass = useMemo(() => ({
    group: '[&_[cmdk-group-heading]]:px-3 [&_[cmdk-group-heading]]:py-1.5 [&_[cmdk-group-heading]]:text-label-sm [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-on-surface-variant'
  }), []);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent size="lg" hideClose className="p-0 gap-0 top-[22%] translate-y-0 data-[state=open]:animate-overlay-in">
        <DialogTitle className="sr-only">全局命令面板</DialogTitle>
        <DialogDescription className="sr-only">搜索窗口环境或执行全局命令</DialogDescription>
        <Command loop label="全局命令面板" className="flex max-h-[60vh] flex-col bg-surface-lowest">
          <div className="flex items-center gap-3 border-b border-outline-variant px-4 py-3">
            <Search className="size-4 shrink-0 text-on-surface-variant" aria-hidden="true" />
            <Command.Input
              ref={inputRef}
              value={query}
              onValueChange={setQuery}
              placeholder="搜索账号环境、端口号或命令…"
              className="w-full bg-transparent text-body-md text-on-surface outline-none placeholder:text-on-surface-variant/70"
              autoFocus
            />
            <kbd className="rounded border border-outline-variant bg-surface-low px-1.5 py-0.5 font-mono text-[10px] text-on-surface-variant">ESC</kbd>
          </div>

          <Command.List className="flex-1 overflow-y-auto p-2">
            <Command.Empty className="py-10 text-center text-body-sm text-on-surface-variant">
              未找到匹配「{query}」的环境或命令
            </Command.Empty>

            <Command.Group heading="快捷操作" className={itemsClass.group}>
              <Item value="新建隔离窗口 新建窗口 创建环境 new stealth 隐私内核" icon={<Plus />} onSelect={openNew}>新建隔离窗口</Item>
              <Item
                value="全部停止 批量关闭 stop all"
                icon={<Square />}
                onSelect={() => void run(
                  () => api.stopAllWindows(),
                  '已执行全部停止',
                  'cmd-stop-all',
                  true
                )}
              >全部停止（关闭所有运行中窗口）</Item>
            </Command.Group>

            <Command.Group heading="页面导航" className={itemsClass.group}>
              {PAGES.map(({ label, path, Icon, keywords }) => (
                <Item key={path} value={`跳转 ${label} ${keywords}`} icon={<Icon />} onSelect={() => goPage(path)}>
                  前往 {label}
                </Item>
              ))}
            </Command.Group>

            <WindowsGroup query={query} onToggle={toggleWindow} onEdit={openEdit} />

            <Command.Group heading="主题与设置" className={itemsClass.group}>
              <Item value="主题 浅色 light" icon={<Sun />} onSelect={() => { setTheme('light'); onOpenChange(false); }}>切换浅色主题</Item>
              <Item value="主题 深色 dark" icon={<Moon />} onSelect={() => { setTheme('dark'); onOpenChange(false); }}>切换深色主题</Item>
              <Item value="主题 跟随系统 system auto" icon={<Workflow />} onSelect={() => { setTheme('system'); onOpenChange(false); }}>主题跟随系统</Item>
              <Item value="设置 连接 API 数据模式" icon={<Settings />} onSelect={() => goPage('/settings')}>数据模式与后端连接设置</Item>
            </Command.Group>
          </Command.List>

          <div className="flex items-center justify-between border-t border-outline-variant bg-surface-low px-4 py-2 text-label-sm text-on-surface-variant">
            <span className="flex items-center gap-2"><CommandIcon className="size-3" /> ↑↓ 选择 · Enter 执行</span>
            <span>ESC 关闭</span>
          </div>
        </Command>
      </DialogContent>
    </Dialog>
  );
}

function WindowsGroup({ query, onToggle, onEdit }: { query: string; onToggle: (w: WindowModel) => void; onEdit: (id: string) => void }) {
  // 直接订阅 TanStack Query 缓存：打字只本地过滤，不重复调用 api.listWindows()
  const { data } = useWindows();
  const windows: WindowModel[] = useMemo(() => data || [], [data]);
  const q = query.trim().toLowerCase();

  const filtered = q
    ? windows.filter((w) => {
      const text = `${w.name} ${w.remark || ''} ${w.proxy?.host || ''} ${w.proxy?.port || ''} ${w.proxy?.exitIp || ''} ${w.proxy?.remark || ''}`.toLowerCase();
      return text.includes(q);
    }).slice(0, 12)
    : windows.slice(0, 8);

  if (!filtered.length) return null;
  return (
    <Command.Group heading="窗口环境" className="[&_[cmdk-group-heading]]:px-3 [&_[cmdk-group-heading]]:py-1.5 [&_[cmdk-group-heading]]:text-label-sm [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-on-surface-variant">
      {filtered.map((w) => {
        const running = w.status === 'running';
        const meta = [w.proxy?.exitIp || w.proxy?.host, w.proxy?.port, '防关联']
          .filter(Boolean).join(' · ');
        return (
          <Command.Item
            key={w.id}
            value={`窗口 ${w.name} ${w.remark || ''} ${w.proxy?.host || ''} ${w.proxy?.port || ''} ${w.proxy?.exitIp || ''} ${w.id}`}
            keywords={[w.name, w.remark || '', w.proxy?.host || '', String(w.proxy?.port || ''), w.proxy?.exitIp || '']}
            onSelect={() => onToggle(w)}
            className="group flex cursor-pointer select-none items-center justify-between gap-3 rounded-md px-3 py-2 text-body-sm text-on-surface outline-none data-[selected=true]:bg-surface-container-low"
          >
            <span className="flex min-w-0 items-center gap-2.5">
              {running ? <Square className="size-3.5 shrink-0 text-error" /> : <Play className="size-3.5 shrink-0 text-tertiary" />}
              <span className="min-w-0">
                <span className="block truncate font-medium">{running ? '停止' : '启动'} · {w.name}</span>
                {meta && <span className="block truncate font-mono text-mono-sm text-on-surface-variant">{meta}</span>}
              </span>
            </span>
            <span
              role="button"
              tabIndex={-1}
              aria-label={`编辑 ${w.name}`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); onEdit(w.id); }}
              onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.stopPropagation(); onEdit(w.id); } }}
              className="rounded-full border border-outline-variant bg-surface-lowest px-2.5 py-0.5 text-label-sm text-on-surface transition-colors duration-state-change hover:bg-surface-container"
            >
              编辑
            </span>
          </Command.Item>
        );
      })}
    </Command.Group>
  );
}
