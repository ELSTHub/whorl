import { useEffect, useState, type Ref } from 'react';
import { Copy, Eye, EyeOff, RotateCcw } from 'lucide-react';
import { setMockMode, subscribeApiState, state as apiState } from '../../lib/api';
import { copyText } from '../../lib/format';
import * as host from '../../lib/host';
import type { MockMode, ShellKind } from '../../lib/types';
import { invalidateAllAfterModeChange, queryKeys } from '../../queries/hooks';
import { queryClient } from '../../queries/client';
import { toast, cn } from '../../components/ui';
import { SectionCard, monoInputCls, type SettingsDraft } from './settings-shared';

const MODE_OPTIONS: Array<{ value: MockMode; label: string }> = [
  { value: 'auto', label: '自动回落' },
  { value: 'off', label: '只连后端' },
  { value: 'on', label: '离线演示' }
];

export function ApiSection({
  draft, patch, shell, healthOk, sectionRef
}: {
  draft: SettingsDraft;
  patch: (p: Partial<SettingsDraft>) => void;
  shell: ShellKind;
  healthOk: boolean;
  sectionRef?: Ref<HTMLElement>;
}) {
  const [showKey, setShowKey] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [mode, setMode] = useState<MockMode>(apiState.mockMode);

  useEffect(() => subscribeApiState((s) => setMode(s.mockMode)), []);

  const statusLabel = mode === 'on' ? '离线演示' : healthOk ? '监听中' : '未连接';
  const statusRunning = mode !== 'on' && healthOk;

  const onModeChange = (next: MockMode) => {
    setMode(next);
    setMockMode(next);
    void invalidateAllAfterModeChange();
    toast('数据模式已切换', {
      desc: next === 'on' ? '正在使用内置演示数据' : next === 'off' ? '只连本机服务，失败时直接报错' : '优先连本机服务，网络失败时回落演示数据',
      type: 'ok'
    });
  };

  const onRestart = async () => {
    setRestarting(true);
    try {
      const r = (await host.restartBackend()) as { ok?: boolean; error?: string };
      if (r && r.ok === false) {
        toast('重启本地服务失败', { desc: r.error || '桌面壳未确认重启结果', type: 'error' });
      } else {
        toast('本地服务重启指令已发送', { desc: '正在重新连接后端服务', type: 'ok' });
        await queryClient.invalidateQueries({ queryKey: queryKeys.health.all });
      }
    } catch (e) {
      toast('重启本地服务异常', { desc: String(e instanceof Error ? e.message : e), type: 'error' });
    } finally {
      setRestarting(false);
    }
  };

  return (
    <SectionCard
      id="sec-api"
      title="本地服务接口与端口"
      sectionRef={sectionRef}
      right={
        <span
          data-testid="api-status-badge"
          className={cn(
            'shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full px-gutter-sm py-0.5 font-label text-label-sm',
            statusRunning
              ? 'bg-running text-on-running'
              : mode === 'on'
                ? 'bg-surface-container border border-outline-variant text-on-surface'
                : 'bg-warning-container text-on-warning-container'
          )}
        >
          <span
            className={cn('size-1.5 rounded-full', statusRunning ? 'bg-current' : 'bg-current opacity-80')}
            aria-hidden="true"
          />
          <span>{statusLabel}</span>
        </span>
      }
    >
      <div className="grid grid-cols-1 md:grid-cols-3 gap-gutter-md">
        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="settings-api-host" className="font-label text-label-md text-on-surface">监听地址</label>
          <input
            id="settings-api-host"
            type="text"
            value={draft.host}
            onChange={(e) => patch({ host: e.target.value })}
            className={monoInputCls}
            placeholder="127.0.0.1"
          />
        </div>

        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="settings-api-port" className="font-label text-label-md text-on-surface">服务端口</label>
          <input
            id="settings-api-port"
            type="text"
            inputMode="numeric"
            value={draft.port}
            onChange={(e) => patch({ port: e.target.value })}
            className={`${monoInputCls} tabular-nums`}
            placeholder="52800"
          />
        </div>

        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="settings-api-key" className="font-label text-label-md text-on-surface">接口访问令牌</label>
          <div className="flex items-center gap-gutter-xs">
            <input
              id="settings-api-key"
              type={showKey ? 'text' : 'password'}
              value={draft.apiKey}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => patch({ apiKey: e.target.value })}
              placeholder="输入访问令牌"
              className={`${monoInputCls} min-w-0 flex-1 !px-gutter-sm !text-mono-sm`}
            />
            <button
              type="button"
              aria-label={showKey ? '隐藏令牌' : '显示令牌'}
              title={showKey ? '隐藏令牌' : '显示令牌'}
              onClick={() => setShowKey((v) => !v)}
              className="shrink-0 w-9 h-9 rounded bg-surface-lowest border border-outline-variant inline-flex items-center justify-center text-on-surface-variant hover:bg-surface-low hover:text-on-surface"
            >
              {showKey ? <EyeOff className="size-4" aria-hidden="true" /> : <Eye className="size-4" aria-hidden="true" />}
            </button>
            <button
              type="button"
              aria-label="复制令牌"
              title="复制令牌"
              onClick={() => { void copyText(draft.apiKey); }}
              className="shrink-0 w-9 h-9 rounded bg-surface-lowest border border-outline-variant inline-flex items-center justify-center text-on-surface-variant hover:bg-surface-low hover:text-on-surface"
            >
              <Copy className="size-4" aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-gutter-md">
        <div className="flex flex-wrap items-center gap-gutter-sm">
          <span className="font-label text-label-md text-on-surface">数据模式</span>
          <div
            role="group"
            aria-label="数据模式"
            className="inline-flex items-center rounded-full bg-surface-low border border-outline-variant p-0.5"
          >
            {MODE_OPTIONS.map((opt) => {
              const active = mode === opt.value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onModeChange(opt.value)}
                  className={cn(
                    'rounded-full px-3 py-1 font-label text-label-md transition-colors duration-state-change',
                    active ? 'bg-primary text-on-primary' : 'text-on-surface-variant hover:text-on-surface'
                  )}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex items-center gap-gutter-sm">
          {shell === 'tauri' && (
            <button
              type="button"
              onClick={onRestart}
              disabled={restarting}
              aria-busy={restarting}
              className="shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-surface-lowest border border-outline-variant px-gutter-md py-1.5 font-label text-label-md text-on-surface hover:bg-surface-low disabled:opacity-50"
            >
              <RotateCcw className={cn('size-3.5 text-on-surface-variant', restarting && 'animate-spin')} aria-hidden="true" />
              <span>{restarting ? '重启中…' : '重启本地服务'}</span>
            </button>
          )}
        </div>
      </div>
      <p className="font-body text-[12px] text-on-surface-variant -mt-2">
        保存设置后按监听地址与端口重连本地服务；改端口后若后端未同步换绑，会自动回落演示数据。
      </p>
    </SectionCard>
  );
}

export default ApiSection;
