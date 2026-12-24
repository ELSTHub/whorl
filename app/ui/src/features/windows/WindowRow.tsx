import { memo, type CSSProperties, type Ref } from 'react';
import {
  Copy, Download, FolderInput, Globe, MoreHorizontal,
  ShieldCheck, Shuffle, Terminal, Trash2
} from 'lucide-react';
import type { WindowModel } from '../../lib/types';
import { fallbackTip, fmtRiskTime, injectionLostText, injectionLostTip } from '../../lib/format';
import {
  Checkbox, DropdownMenu, DropdownMenuContent, DropdownMenuItem,
  DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger
} from '../../components/ui';
import { isWindowRunning } from './window-utils';

export interface WindowRowProps {
  win: WindowModel;
  index?: number;
  selected: boolean;
  pending: boolean;
  rowRef?: Ref<HTMLDivElement>;
  style?: CSSProperties;
  onToggleSelect: (id: string, checked: boolean) => void;
  onToggleRun: (win: WindowModel) => void;
  onEdit: (id: string) => void;
  onOpenArgs: (id: string) => void;
  onOpenVerify: (id: string) => void;
  onOpenRisk: (id: string) => void;
  onResetFingerprint: (ids: string[]) => void;
  onDuplicate: (win: WindowModel) => void;
  onExport: (win: WindowModel) => void;
  onMoveGroup: (ids: string[]) => void;
  onDelete: (ids: string[], label: string) => void;
}

function riskTipOf(w: WindowModel): string {
  const r = w.risk;
  const l = r?.last;
  if (!l || !l.from) return `${Number(r?.count) || 0} 次出口变化`;
  const at = fmtRiskTime(l.at);
  return `最后一次：${l.from} → ${l.to || '?'}${at ? `（${at}）` : ''}`;
}

export function proxySummary(w: WindowModel): { text: string; error: boolean; title: string } {
  const p = w.proxy;
  if (!p) return { text: '直连 · 本机网络', error: false, title: '未绑定代理，直连本机网络' };
  const lat = Number(p.latencyMs ?? p.latency ?? 0);
  const tail = p.status === 'error' ? ' · 异常' : lat > 0 ? ` · ${lat}ms` : '';
  const text = `中继 · ${p.exitIp || p.host || '未知'}${tail}`;
  const title = [p.remark || p.name, p.country, `${p.host}:${p.port}`].filter(Boolean).join(' · ');
  return { text, error: p.status === 'error', title };
}

const rowCls =
  'md:h-[64px] grid grid-cols-1 md:grid-cols-12 gap-gutter-sm items-center px-gutter-md py-gutter-sm ' +
  'bg-surface-container-lowest border-b border-outline-variant ' +
  'transition-colors duration-state-change ease-state hover:bg-surface-container-low';

export const WindowRow = memo(function WindowRow({
  win, index, selected, pending, rowRef, style,
  onToggleSelect, onToggleRun, onEdit, onOpenArgs, onOpenVerify, onOpenRisk,
  onResetFingerprint, onDuplicate, onExport, onMoveGroup, onDelete
}: WindowRowProps) {
  const running = isWindowRunning(win);
  const riskCount = Number(win.risk?.count) || 0;
  const initial = Array.from((win.name || '').trim())[0] || '窗';
  const major = String(win.coreVersion || '').split('.')[0] || '159';
  const osLabel = win.osType === 'macos' ? 'macOS' : win.osType === 'linux' ? 'Linux' : 'Windows';
  const cpu = Number(win.deviceCpu) || 0;
  const mem = Number(win.deviceMemory) || 0;
  const proxy = proxySummary(win);
  const groupName = win.group?.name;

  return (
    <div
      ref={rowRef}
      data-index={index}
      role="row"
      data-window-id={win.id}
      data-testid={`window-row-${win.id}`}
      data-running={running ? 'true' : 'false'}
      style={style}
      className={selected ? `${rowCls} bg-surface-low` : rowCls}
    >
      <div className="md:col-span-4 flex items-center gap-gutter-sm min-w-0">
        <Checkbox checked={selected} onCheckedChange={(c) => onToggleSelect(win.id, c === true)} aria-label={`选择 ${win.name}`} />
        <span
          aria-hidden="true"
          className={`w-8 h-8 rounded-full inline-flex items-center justify-center font-headline text-label-md shrink-0 ${
            running ? 'bg-primary text-on-primary' : 'bg-surface-container-high text-on-surface'
          }`}
        >
          {initial}
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 min-w-0 flex-nowrap overflow-hidden">
            <p className="font-title text-title-sm text-on-surface truncate" title={win.name}>{win.name}</p>
            {win.injectionLost ? (
              <span role="status" title={injectionLostTip} className="shrink-0 rounded-full px-2 py-0.5 font-label text-label-sm leading-4 bg-warning-container text-on-warning-container">
                {injectionLostText}
              </span>
            ) : null}
            {win.injectionMode === 'fallback' ? (
              <span role="status" title={fallbackTip} className="shrink-0 rounded-full px-2 py-0.5 font-label text-label-sm leading-4 bg-surface-low border border-outline-variant text-on-surface-variant">
                CDP 兜底
              </span>
            ) : null}
            {riskCount > 0 ? (
              <button
                type="button"
                title={riskTipOf(win)}
                onClick={() => onOpenRisk(win.id)}
                className="shrink-0 rounded-full px-2 py-0.5 font-label text-label-sm leading-4 bg-warning-container text-on-warning-container hover:brightness-95 transition-colors duration-state-change"
              >
                出口变化 {riskCount}
              </button>
            ) : null}
          </div>
          <p
            className="text-body-sm text-on-surface-variant truncate"
            title={groupName ? `分组：${groupName}` : (win.remark || '')}
          >
            {win.remark || '无备注'}
          </p>
        </div>
      </div>

      <div className="md:col-span-2 flex flex-col items-start gap-1 min-w-0">
        <span className="w-max rounded-full bg-surface-container-low border border-outline-variant px-2.5 py-0.5 font-mono text-mono-sm text-primary">
          内核 {major}
        </span>
        <span
          className="font-mono text-mono-sm text-on-surface-variant truncate max-w-full"
          title={`${win.osVersion || osLabel} · ${win.coreVersion || major}`}
        >
          {osLabel} · {cpu}C/{mem}G
        </span>
      </div>

      <div
        className={`md:col-span-3 font-mono text-mono-sm tabular-nums truncate ${proxy.error ? 'text-error' : win.proxy ? 'text-on-surface' : 'text-on-surface-variant'}`}
        title={proxy.title}
      >
        {proxy.text}
      </div>

      {running ? (
        <span className="md:col-span-1 justify-self-start inline-flex items-center rounded-full px-2 py-0.5 font-label text-label-sm leading-4 bg-running text-on-running">运行中</span>
      ) : win.status === 'error' ? (
        <span className="md:col-span-1 justify-self-start inline-flex items-center rounded-full px-2 py-0.5 font-label text-label-sm leading-4 bg-error-container text-on-error-container">异常</span>
      ) : (
        <span className="md:col-span-1 justify-self-start inline-flex items-center rounded-full bg-surface-low border border-outline-variant px-2 py-0.5 font-label text-label-sm leading-4 text-on-surface-variant">已停止</span>
      )}

      <div className="md:col-span-2 flex items-center justify-end gap-gutter-xs">
        <button
          type="button"
          onClick={() => onEdit(win.id)}
          title={`编辑 ${win.name} 指纹与设置`}
          className="shrink-0 rounded-full bg-surface-container-low border border-outline-variant px-gutter-sm py-1 font-label text-label-sm text-on-surface hover:bg-surface-container transition-colors duration-state-change"
        >
          指纹
        </button>
        <button
          type="button"
          disabled={pending}
          aria-busy={pending || undefined}
          onClick={() => onToggleRun(win)}
          className={`shrink-0 inline-flex items-center justify-center rounded-full px-gutter-md py-1 font-label text-label-sm transition-colors duration-state-change disabled:opacity-60 ${
            running
              ? 'bg-error-container text-on-error-container hover:brightness-95'
              : 'bg-primary text-on-primary hover:bg-primary-container'
          }`}
        >
          {pending ? '处理中' : running ? '停止' : '启动'}
        </button>
        <DropdownMenu>
          <DropdownMenuTrigger
            aria-label={`更多操作 ${win.name}`}
            title="更多操作"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-full text-on-surface-variant hover:bg-surface-container hover:text-on-surface transition-colors duration-state-change focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
          >
            <MoreHorizontal className="size-4" aria-hidden="true" />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-[200px]">
            <DropdownMenuLabel>{win.name}</DropdownMenuLabel>
            <DropdownMenuItem icon={<Terminal />} onSelect={() => onOpenArgs(win.id)}>读取启动参数</DropdownMenuItem>
            <DropdownMenuItem icon={<ShieldCheck />} onSelect={() => onOpenVerify(win.id)}>校验实际指纹</DropdownMenuItem>
            <DropdownMenuItem icon={<Globe />} onSelect={() => onOpenRisk(win.id)}>校验/对齐出口</DropdownMenuItem>
            <DropdownMenuItem icon={<Shuffle />} onSelect={() => onResetFingerprint([win.id])}>重新随机指纹</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem icon={<Copy />} onSelect={() => onDuplicate(win)}>复制环境</DropdownMenuItem>
            <DropdownMenuItem icon={<Download />} onSelect={() => onExport(win)}>导出环境</DropdownMenuItem>
            <DropdownMenuItem icon={<FolderInput />} onSelect={() => onMoveGroup([win.id])}>移动到分组</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem danger icon={<Trash2 />} onSelect={() => onDelete([win.id], win.name)}>删除窗口</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </div>
  );
});
