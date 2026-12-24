/* WindowConfigPage.tsx — 全页双栏「新建与指纹参数配置」工作台（1:1 还原 whorl_2 布局）。 */

import { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { QueryClientContext, QueryClientProvider } from '@tanstack/react-query';
import { ArrowLeft, Dices, Fingerprint, Rocket, Save, SlidersHorizontal, Terminal } from 'lucide-react';
import { api } from '../../lib/api';
import { navigateToHash } from '../../lib/router';
import type { ProxyModel, WindowModel } from '../../lib/types';
import { queryClient } from '../../queries/client';
import { queryKeys, useProxies, useWindow } from '../../queries/hooks';
import { SkeletonList, toast } from '../../components/ui';
import { cn } from '../../components/ui/cn';
import { BasicProxyTab, type ProbeStatus } from './BasicProxyTab';
import { FingerprintTab } from './FingerprintTab';
import { ApiVerifyTab } from './ApiVerifyTab';
import { FingerprintSummaryAside } from './FingerprintSummaryAside';
import { applySeedPreview, buildWindowPayload, createInitialFormState, randomSeed, type WindowFormState } from './formState';

export interface WindowConfigPageProps { editId: string | null }
type ConfigTab = 'basic' | 'fingerprint' | 'api';

const TABS: Array<{ id: ConfigTab; label: string; Icon: typeof SlidersHorizontal }> = [
  { id: 'basic', label: '基础与代理', Icon: SlidersHorizontal },
  { id: 'fingerprint', label: '指纹与一致性', Icon: Fingerprint },
  { id: 'api', label: '本地 API 与验证', Icon: Terminal }
];

function WindowConfigWorkbench({ editId }: WindowConfigPageProps) {
  const isEdit = Boolean(editId);
  const winQ = useWindow(editId);
  const proxiesQ = useProxies();
  const [form, setForm] = useState<WindowFormState>(() => createInitialFormState(null));
  const [activeTab, setActiveTab] = useState<ConfigTab>('basic');
  const [nameError, setNameError] = useState('');
  const [submitError, setSubmitError] = useState('');
  const [saving, setSaving] = useState<'save' | 'open' | null>(null);
  const savingRef = useRef(false);
  const loadedKeyRef = useRef<string>(editId ? '' : 'new');
  const [probe, setProbe] = useState<ProbeStatus>({ loading: false });
  const [exitObserved, setExitObserved] = useState<{ exitTimezone?: string; exitIp?: string }>({});

  // 初始化 / 路由 editId 切换 / 远端数据到达时同步表单（只初始化一次，避免覆盖用户输入）
  useEffect(() => {
    if (!editId) {
      if (loadedKeyRef.current !== 'new') {
        loadedKeyRef.current = 'new';
        setForm(createInitialFormState(null));
        setNameError('');
        setSubmitError('');
        setExitObserved({});
      }
      return;
    }
    const key = `edit:${editId}`;
    if (winQ.data && winQ.data.id === editId) {
      const dataKey = `${key}:${String(winQ.data.updatedAt || '')}`;
      if (loadedKeyRef.current !== dataKey) {
        loadedKeyRef.current = dataKey;
        const s = createInitialFormState(winQ.data);
        const px = winQ.data.proxy as ProxyModel | null | undefined;
        if (px && s.proxyId) {
          const proto = px.protocol === 'https' ? 'https' : px.protocol === 'http' ? 'http' : 'socks5';
          s.proxyMode = proto;
          s.proxyHost = px.host || '';
          s.proxyPort = px.port ? String(px.port) : '';
          if (px.exitIp) setExitObserved({ exitIp: px.exitIp, exitTimezone: px.timezone || undefined });
        }
        setForm(s);
        setNameError('');
        setSubmitError('');
      }
    } else if (!winQ.data && loadedKeyRef.current !== `${key}:loading`) {
      loadedKeyRef.current = `${key}:loading`;
      setForm((prev) => ({ ...prev, name: prev.name || '' }));
    }
  }, [editId, winQ.data]);

  // 用代理库数据补齐已绑定代理展示
  useEffect(() => {
    if (!editId || !proxiesQ.data || !form.proxyId) return;
    const pxList = (proxiesQ.data || []) as ProxyModel[];
    const px = pxList.find((p: ProxyModel) => p.id === form.proxyId);
    if (px) {
      setExitObserved((prev) => prev.exitIp ? prev : { exitIp: px.exitIp, exitTimezone: px.timezone });
    }
  }, [editId, proxiesQ.data, form.proxyId]);

  const update = useCallback((patch: Partial<WindowFormState>) => {
    setForm((prev) => ({ ...prev, ...patch }));
    if (patch.name !== undefined && patch.name.trim()) setNameError('');
  }, []);

  const handleRandomize = useCallback(() => {
    const nextSeed = randomSeed();
    setForm((prev) => applySeedPreview(prev, nextSeed));
    toast('已重生成指纹 Seed', { desc: `新 Seed #${nextSeed} 已同步 UA / CPU / 内存 / WebGL 预览`, type: 'info' });
  }, []);

  const focusNameInput = () => {
    setTimeout(() => {
      const el = document.getElementById('profile-name');
      el?.focus();
    }, 0);
  };

  const handleSubmit = async (openAfter: boolean) => {
    if (savingRef.current) return;
    setSubmitError('');
    if (!form.name.trim()) {
      setNameError('环境名称不能为空');
      setActiveTab('basic');
      focusNameInput();
      toast('环境名称不能为空', { desc: '请先在「基础与代理」中填写环境名称', type: 'error' });
      return;
    }
    const isCustomRelay = form.proxyMode === 'socks5' || form.proxyMode === 'http' || form.proxyMode === 'https';
    if (isCustomRelay && !form.proxyId) {
      const portNum = Number(form.proxyPort);
      if (!form.proxyHost.trim() || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
        setActiveTab('basic');
        toast('独立代理参数不完整', { desc: '请填写代理主机与 1-65535 之间的端口号，或改选已有代理/直连。', type: 'error' });
        return;
      }
    }

    savingRef.current = true;
    setSaving(openAfter ? 'open' : 'save');
    try {
      let proxyId = form.proxyMode === 'existing' ? form.proxyId : (isCustomRelay ? form.proxyId : '');
      if (isCustomRelay && form.proxyHost.trim() && !proxyId) {
        const createdProxy = await api.createProxy({
          name: `${form.name.trim()} · 独立代理`,
          protocol: form.proxyMode,
          host: form.proxyHost.trim(),
          port: Number(form.proxyPort),
          username: form.proxyUsername.trim() || undefined,
          password: form.proxyPassword || undefined
        }) as unknown as ProxyModel | null;
        proxyId = createdProxy?.id || '';
      }
      const payload = buildWindowPayload(form, { proxyIdOverride: proxyId });
      const saved = isEdit && editId
        ? await api.updateWindow(editId, payload)
        : await api.createWindow(payload);
      const savedWin = saved as WindowModel | null;
      const targetId = isEdit ? editId! : savedWin?.id;
      if (!targetId) throw new Error('服务端未返回有效的环境 ID');

      await Promise.allSettled([
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.proxies.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.groups.all })
      ]);

      if (openAfter) {
        try {
          await api.openWindow(targetId);
          toast(isEdit ? '已保存并启动' : '已创建并启动', { desc: `${form.name.trim()} 内核进程已拉起`, type: 'ok' });
        } catch (openErr) {
          const msg = String(openErr instanceof Error ? openErr.message : openErr);
          toast('已保存，但启动失败', { desc: msg, type: 'error' });
          setSubmitError(`环境已保存，但启动失败：${msg}`);
          navigateToHash('/windows');
          return;
        }
      } else {
        toast(isEdit ? '已保存修改' : '已创建窗口', { desc: form.name.trim(), type: 'ok' });
      }
      navigateToHash('/windows');
    } catch (err) {
      const msg = String(err instanceof Error ? err.message : err);
      setSubmitError(msg);
      toast(isEdit ? '保存修改失败' : '创建环境失败', { desc: msg, type: 'error' });
    } finally {
      savingRef.current = false;
      setSaving(null);
    }
  };

  const proxiesList: ProxyModel[] = useMemo(() => (proxiesQ.data || []) as ProxyModel[], [proxiesQ.data]);
  const idText = editId || '新建';

  return (
    <div className="flex flex-col gap-gutter-lg pb-gutter-xl">
      {/* 顶部上下文操作栏 */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-gutter-md">
        <div className="flex flex-wrap items-center gap-gutter-sm">
          <button
            type="button"
            aria-label="返回窗口管理"
            title="返回窗口管理"
            onClick={() => navigateToHash('/windows')}
            className="inline-flex size-9 shrink-0 items-center justify-center rounded-full bg-surface-container-lowest border border-outline-variant text-on-surface-variant hover:text-primary hover:border-primary transition-colors duration-state-change"
          >
            <ArrowLeft className="size-[18px]" aria-hidden="true" />
          </button>
          <div className="flex flex-wrap items-baseline gap-gutter-sm">
            <h1 className="font-headline text-headline-md text-on-surface m-0">{isEdit ? '编辑与指纹参数配置' : '新建与指纹参数配置'}</h1>
            <span data-testid="header-id-tag" className="font-mono text-mono-sm text-on-surface-variant">ID: {idText}</span>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-gutter-sm">
          <button
            type="button"
            onClick={handleRandomize}
            disabled={Boolean(saving)}
            className="shrink-0 w-max inline-flex items-center justify-center gap-gutter-xs rounded-full bg-surface-container-lowest border border-outline-variant text-on-surface px-gutter-md py-1.5 font-label text-label-lg transition-colors duration-state-change hover:bg-surface-container-low disabled:opacity-50"
          >
            <Dices className="size-[18px] text-primary" aria-hidden="true" />
            <span>重生成 Seed</span>
          </button>
          <button
            type="button"
            onClick={() => void handleSubmit(false)}
            disabled={Boolean(saving)}
            aria-busy={saving === 'save' || undefined}
            className="shrink-0 w-max inline-flex items-center justify-center gap-gutter-xs rounded-full bg-surface-container-lowest border border-outline-variant text-on-surface px-gutter-md py-1.5 font-label text-label-lg transition-colors duration-state-change hover:bg-surface-container-low disabled:opacity-60"
          >
            <Save className="size-[18px] text-primary" aria-hidden="true" />
            <span>{saving === 'save' ? '保存中…' : '仅保存'}</span>
          </button>
          <button
            type="button"
            onClick={() => void handleSubmit(true)}
            disabled={Boolean(saving)}
            aria-busy={Boolean(saving) || undefined}
            className="shrink-0 w-max inline-flex items-center justify-center gap-gutter-xs rounded-full bg-primary text-on-primary px-gutter-md py-1.5 font-label text-label-lg transition-colors duration-state-change hover:bg-primary-container focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-primary disabled:opacity-60"
          >
            <Rocket className="size-[18px]" aria-hidden="true" />
            <span>{saving === 'open' ? '启动中…' : '保存并启动'}</span>
          </button>
        </div>
      </div>

      {submitError && (
        <div role="alert" className="rounded bg-error-container/40 border border-error/40 px-gutter-md py-gutter-sm text-body-sm text-error">
          {submitError}
        </div>
      )}
      {isEdit && winQ.isError && (
        <div role="alert" className="rounded bg-warning-container/40 border border-warning/40 px-gutter-md py-gutter-sm text-body-sm text-on-warning-container">
          加载环境 {editId} 失败：{String(winQ.error instanceof Error ? winQ.error.message : winQ.error)}。可返回列表重试。
        </div>
      )}
      {isEdit && winQ.isLoading && (
        <div className="rounded-md bg-surface-container-lowest border border-outline-variant p-gutter-md">
          <SkeletonList rows={3} cols={2} />
        </div>
      )}

      {/* 非对称双栏：左 8 列 + 右 4 列粘性摘要 */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        <section aria-label="环境参数配置表单" className="lg:col-span-8 flex flex-col gap-gutter-lg">
          <div role="tablist" aria-label="指纹配置分类" className="flex flex-wrap items-center gap-gutter-md border-b border-outline-variant">
            {TABS.map(({ id, label, Icon }) => {
              const active = activeTab === id;
              return (
                <button
                  key={id}
                  id={`tab-${id}`}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  aria-controls={`panel-${id}`}
                  onClick={() => setActiveTab(id)}
                  onKeyDown={(e) => {
                    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
                    e.preventDefault();
                    const idx = TABS.findIndex((t) => t.id === id);
                    const next = TABS[(idx + (e.key === 'ArrowRight' ? 1 : TABS.length - 1)) % TABS.length];
                    setActiveTab(next.id);
                    document.getElementById(`tab-${next.id}`)?.focus();
                  }}
                  className={cn(
                    'inline-flex items-center gap-gutter-xs border-b-2 px-gutter-sm py-gutter-sm font-label text-label-lg transition-colors duration-state-change ease-state',
                    active ? 'border-primary text-primary' : 'border-transparent text-on-surface-variant hover:text-on-surface'
                  )}
                >
                  <Icon className="size-[18px]" aria-hidden="true" />
                  <span>{label}</span>
                </button>
              );
            })}
          </div>

          {activeTab === 'basic' && (
            <div id="panel-basic" role="tabpanel" aria-labelledby="tab-basic" className="flex flex-col gap-gutter-lg">
              <BasicProxyTab
                form={form}
                update={update}
                editId={editId}
                nameError={nameError}
                probe={probe}
                setProbe={setProbe}
                onExitObserved={(info) => setExitObserved((prev) => ({ ...prev, ...info }))}
              />
            </div>
          )}

          {activeTab === 'fingerprint' && (
            <div id="panel-fingerprint" role="tabpanel" aria-labelledby="tab-fingerprint" className="flex flex-col gap-gutter-lg">
              <FingerprintTab form={form} update={update} />
            </div>
          )}

          {activeTab === 'api' && (
            <div id="panel-api" role="tabpanel" aria-labelledby="tab-api" className="flex flex-col gap-gutter-lg">
              <ApiVerifyTab editId={editId} />
            </div>
          )}
        </section>

        <FingerprintSummaryAside
          form={form}
          proxies={proxiesList}
          exitTimezone={exitObserved.exitTimezone}
          exitIp={exitObserved.exitIp}
        />
      </div>
    </div>
  );
}

export function WindowConfigPage({ editId }: WindowConfigPageProps) {
  const client = useContext(QueryClientContext);
  if (client) return <WindowConfigWorkbench editId={editId} />;
  return (
    <QueryClientProvider client={queryClient}>
      <WindowConfigWorkbench editId={editId} />
    </QueryClientProvider>
  );
}

export default WindowConfigPage;
