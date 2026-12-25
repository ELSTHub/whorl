/* BasicProxyTab.tsx — Tab 1：基础与代理（1:1 还原 whorl_2 卡片层次与语义色 token）。 */

import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { BadgeCheck, ChevronDown, ChevronRight, Gauge } from 'lucide-react';
import { api } from '../../lib/api';
import type { ExtensionModel, KernelVersion, ProxyModel, RiskCheckResult, GroupModel } from '../../lib/types';
import { useExtensions, useGroups, useKernels, useProxies, useSettings } from '../../queries/hooks';
import { queryKeys } from '../../queries/keys';
import { Checkbox, Switch, toast } from '../../components/ui';
import { cn } from '../../components/ui/cn';
import {
  ANCHORS, CLEAN_SWITCHES, DEFAULT_CORE_LABEL, SYNC_SWITCHES, detectHostOs, type HeadlessChoice, type ProxyModeChoice, type WindowFormState
} from './formState';

export const cardCls = 'rounded-md bg-surface-container-lowest border border-outline-variant p-gutter-lg flex flex-col gap-gutter-md';
export const cardTitleCls = 'font-headline text-headline-md text-on-surface';
export const labelCls = 'font-label text-label-md text-on-surface';
export const inputCls = 'w-full rounded bg-surface-container-lowest border border-outline-variant px-gutter-md py-gutter-sm text-body-md text-on-surface transition-colors duration-state-change placeholder:text-on-surface-variant/60 focus:outline-none focus:border-primary focus:ring-1 focus:ring-primary disabled:opacity-60';
export const monoInputCls = `${inputCls} font-mono text-mono-md`;

export interface ProbeStatus {
  loading: boolean; note?: string; result?: RiskCheckResult | null; proxy?: ProxyModel | null; error?: string;
}

export interface BasicProxyTabProps {
  form: WindowFormState;
  update: (patch: Partial<WindowFormState>) => void;
  editId: string | null;
  nameError?: string;
  probe: ProbeStatus;
  setProbe: (p: ProbeStatus) => void;
  onExitObserved?: (info: { exitTimezone?: string; exitIp?: string }) => void;
}

function proxyModeLabel(m: ProxyModeChoice): string {
  if (m === 'direct') return 'direct · 直连';
  if (m === 'system') return 'system · 系统代理';
  if (m === 'http') return 'relay · HTTP';
  if (m === 'https') return 'relay · HTTPS';
  return 'relay · SOCKS5';
}

export function BasicProxyTab({ form, update, editId, nameError, probe, setProbe, onExitObserved }: BasicProxyTabProps) {
  const groups = useGroups();
  const kernels = useKernels();
  const proxiesQ = useProxies();
  const extQ = useExtensions();
  const settingsQ = useSettings();
  const globalHeadless = settingsQ.data?.headless !== false;
  const qc = useQueryClient();
  const [advOpen, setAdvOpen] = useState(false);
  const hostOs = detectHostOs();

  const groupsList: GroupModel[] = (groups.data as GroupModel[] | undefined) || [];
  const proxiesList: ProxyModel[] = (proxiesQ.data as ProxyModel[] | undefined) || [];
  const kernelsList: KernelVersion[] = (kernels.data as KernelVersion[] | undefined) || [];
  const installedKernels = kernelsList.filter((k: KernelVersion) => k.status === 'installed' || k.installed);
  const isMiniblink = form.coreType === 'miniblink';
  const installedMb = installedKernels.find((k: KernelVersion) => k.coreType === 'miniblink');
  const kernelVersions: string[] = Array.from(new Set<string>([form.coreVersion || '159.0.8154.34', ...installedKernels.map((k: KernelVersion) => k.version)]));
  if (!kernelVersions.includes('159.0.8154.34')) kernelVersions.unshift('159.0.8154.34');
  const boundProxy = proxiesList.find((p) => p.id === form.proxyId) || null;
  const isRelay = form.proxyMode === 'socks5' || form.proxyMode === 'http' || form.proxyMode === 'https';

  const handlePickExisting = (id: string) => {
    if (!id) return update({ proxyId: '', proxyMode: 'direct' });
    const p = proxiesList.find((x) => x.id === id);
    if (!p) return;
    const proto = p.protocol === 'https' ? 'https' : p.protocol === 'http' ? 'http' : 'socks5';
    update({ proxyId: p.id, proxyMode: proto, proxyHost: p.host, proxyPort: String(p.port) });
  };

  const handleProbe = async () => {
    if (probe.loading) return;
    setProbe({ loading: true });
    try {
      if (editId) {
        const res = await api.riskCheck(editId, { align: true, force: true });
        setProbe({ loading: false, result: res });
        onExitObserved?.({ exitTimezone: res.exitTimezone || undefined, exitIp: res.exitIp || undefined });
        if (res.declaredTimezone && res.aligned) update({ timezone: res.declaredTimezone, timezoneAuto: true });
        if (!res.error && res.localeRepaired && res.declaredLocale) update({ languageView: res.declaredLocale });
        void qc.invalidateQueries({ queryKey: queryKeys.windows.all });
        void qc.invalidateQueries({ queryKey: queryKeys.proxies.all });
        toast(res.error ? '出口探测未通过' : '出口校验完成', { desc: res.error || res.alignNote || `出口 IP: ${res.exitIp || '未返回'}`, type: res.error ? 'warning' : 'ok' });
        return;
      }
      if (form.proxyId) {
        const p = await api.checkProxy(form.proxyId) as unknown as ProxyModel;
        setProbe({ loading: false, proxy: p, error: p.lastError || undefined });
        onExitObserved?.({ exitTimezone: p.timezone || undefined, exitIp: p.exitIp || undefined });
        void qc.invalidateQueries({ queryKey: queryKeys.proxies.all });
        toast(p.status === 'error' ? '代理探测失败' : '代理出口探测完成', {
          desc: p.status === 'error' ? (p.lastError || '连接失败') : `${p.exitIp || '未返回 IP'} · ${p.timezone || '时区待返回'}`, type: p.status === 'error' ? 'warning' : 'ok'
        });
        return;
      }
      setProbe({
        loading: false,
        note: isRelay
          ? `自定义代理 ${form.proxyHost || '(未填主机)'}:${form.proxyPort || '(端口)'} 将在保存后生效；保存窗口后点击「校验/对齐出口」可真实探测公网出口。`
          : `当前使用${proxyModeLabel(form.proxyMode)}，出口即宿主机网络出口；保存窗口后可执行出口风险校验。`
      });
    } catch (err) {
      const msg = String(err instanceof Error ? err.message : err);
      setProbe({ loading: false, error: msg });
      toast('校验/对齐出口失败', { desc: msg, type: 'error' });
    }
  };

  const extRaw = extQ.data as unknown;
  const extItems: ExtensionModel[] = Array.isArray(extRaw) ? (extRaw as ExtensionModel[]) : ((extRaw as { items?: ExtensionModel[] } | undefined)?.items || []);
  const extensionsList = extItems.map((e: ExtensionModel) => ({ id: e.id, name: e.name, sub: e.version ? `v${e.version}` : String(e.source || '') }));
  const proxyStatusText = probe.result
    ? (probe.result.error ? `探测未通过: ${probe.result.error}` : `严格经代理探测: ${probe.result.exitIp || '未返回 IP'} · ${[probe.result.country, probe.result.city].filter(Boolean).join(' ') || '位置未知'} (fail-closed)`)
    : probe.proxy
      ? (probe.proxy.status === 'error' ? `代理探测失败: ${probe.proxy.lastError || '连接异常'}` : probe.proxy.exitIp ? `已绑定代理出口: ${probe.proxy.exitIp} · ${[probe.proxy.country, probe.proxy.city].filter(Boolean).join(' ') || '未知地区'}` : `代理已绑定 ${probe.proxy.host}:${probe.proxy.port}，尚未返回公网出口`)
      : probe.error ? `探测失败: ${probe.error}`
        : probe.note || (isRelay ? (form.proxyHost ? `${form.proxyId ? '已绑定' : '自定义'}代理 ${form.proxyHost}:${form.proxyPort || '未填端口'}（保存后探测出口）` : '未配置代理主机，不伪造公网出口') : `当前为${proxyModeLabel(form.proxyMode)}，出口即本机网络`);
  const proxyRightText = probe.result
    ? (probe.result.exitTimezone ? `${probe.result.timezoneMatch ? '已对齐' : '出口时区'} ${probe.result.exitTimezone}` : '实时探测')
    : probe.proxy
      ? `${probe.proxy.latency || probe.proxy.latencyMs || 0} ms${probe.proxy.timezone ? ` · ${probe.proxy.timezone}` : ''}`
      : boundProxy?.timezone ? `时区 ${boundProxy.timezone}` : 'fail-closed';

  const extraSwitches: Array<[string, keyof WindowFormState, string]> = [
    ['sw-startupWorkbench', 'startupWorkbenchSwitch', '启动工作台'], ['sw-audio', 'audioSwitch', '允许音频'],
    ['sw-pic', 'pictureSwitch', '加载图片'], ['sw-video', 'videoSwitch', '允许视频'],
    ['sw-ipPause', 'ipLocationPauseSwitch', 'IP 归属地变更提醒'], ['sw-ipNotice', 'ipChangeNoticeSwitch', 'IP 变更通知'],
    ['sw-portable', 'portableCookies', '跨版本迁移 Cookie'], ['sw-tls', 'deviceTlsErrorIgnoreSwitch', '忽略 TLS 错误'],
    ['sw-canvas', 'canvasRandomSwitch', 'Canvas 随机种子'], ['sw-font', 'fontRandomSwitch', '字体按种子抽样'],
    ['sw-noise', 'fingerprintNoise', '--fingerprint-noise 总开关']
  ];

  return (
    <>
      {/* 卡片 1：环境引擎与基础信息 */}
      <div className={cardCls}>
        <h2 className={cardTitleCls}>环境引擎与基础信息</h2>
        <div className="flex flex-col gap-gutter-xs">
          <span className={labelCls}>运行引擎 (Engine)</span>
          {isMiniblink ? (
            <div data-testid="stealth-engine-card" aria-pressed="true" className="text-left rounded bg-surface-container-low border border-primary p-gutter-md flex flex-wrap items-center justify-between gap-gutter-md">
              <div className="flex flex-col gap-1 min-w-0">
                <span className="font-title text-title-sm text-primary">MiniBlink 兼容内核 · miniblink</span>
                <span className="font-body text-body-sm text-on-surface-variant">MiniBlink 132 嵌入式 DLL（Windows）· 宿主进程 · 文档就绪后引导脚本注入</span>
              </div>
              <span className="rounded-full bg-primary text-on-primary px-2.5 py-0.5 font-label text-label-sm">兼容模式</span>
            </div>
          ) : (
            <div data-testid="stealth-engine-card" aria-pressed="true" className="text-left rounded bg-surface-container-low border border-primary p-gutter-md flex flex-wrap items-center justify-between gap-gutter-md">
              <div className="flex flex-col gap-1 min-w-0">
                <span className="font-title text-title-sm text-primary">Stealth 防关联内核 · aliasmode-chromium</span>
                <span className="font-body text-body-sm text-on-surface-variant">aliasmode-chromium 159 · splitmix64 确定性指纹 · 零 CDP</span>
              </div>
              <span className="rounded-full bg-primary text-on-primary px-2.5 py-0.5 font-label text-label-sm">默认启用</span>
            </div>
          )}
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
          <label className="flex flex-col gap-gutter-xs" htmlFor="profile-name">
            <span className={labelCls}>环境名称 <span className="text-error">*</span></span>
            <input id="profile-name" type="text" value={form.name} placeholder="例如 Google-Personal-05" autoComplete="off" aria-required="true" aria-invalid={Boolean(nameError) || undefined} aria-describedby={nameError ? 'err-profile-name' : undefined} onChange={(e) => update({ name: e.target.value })} className={cn(inputCls, nameError && 'border-error focus:border-error focus:ring-error/20')} />
            {nameError && <span id="err-profile-name" role="alert" className="text-body-sm text-error">{nameError}</span>}
          </label>
          <label className="flex flex-col gap-gutter-xs" htmlFor="core-type-select">
            <span className={labelCls}>内核类型</span>
            <select
              id="core-type-select"
              value={form.coreType}
              onChange={(e) => {
                const next = e.target.value;
                update(next === 'miniblink'
                  ? { coreType: next, coreVersion: '132.20250707.0.0' }
                  : { coreType: next, coreVersion: '159.0.8154.34' });
              }}
              className={inputCls}
            >
              <option value="chrome">aliasmode-chromium（默认 · 原生 persona）</option>
              <option value="miniblink">MiniBlink 132（Windows 嵌入式 DLL · 兼容模式）</option>
            </select>
          </label>
          {!isMiniblink && (
            <label className="flex flex-col gap-gutter-xs" htmlFor="kernel-select">
              <span className={labelCls}>浏览器内核</span>
              <select id="kernel-select" value={form.coreVersion} onChange={(e) => update({ coreVersion: e.target.value })} className={monoInputCls}>
                {kernelVersions.map((v) => <option key={v} value={v}>{v === '159.0.8154.34' ? DEFAULT_CORE_LABEL : `aliasmode-chromium ${v} (已安装)`}</option>)}
              </select>
            </label>
          )}
          {isMiniblink && (
            <div className="flex flex-col gap-gutter-xs" data-testid="miniblink-kernel-info">
              <span className={labelCls}>MiniBlink DLL</span>
              <span className="font-body text-body-sm text-on-surface-variant">
                {installedMb?.path ? `已安装：${installedMb.path}` : '需提供 mb132_x64.dll（放入 <home>/kernel/ 或设置 WHORL_MINIBLINK_DLL）'}
              </span>
            </div>
          )}
          <label className="flex flex-col gap-gutter-xs" htmlFor="group-select">
            <span className={labelCls}>窗口分组</span>
            <select id="group-select" value={form.groupId} onChange={(e) => update({ groupId: e.target.value })} className={inputCls}>
              <option value="">未分组</option>
              {groupsList.map((g) => <option key={g.id} value={g.id}>{g.name}{g.count !== undefined ? `（${g.count}）` : ''}</option>)}
            </select>
          </label>
          <label className="flex flex-col gap-gutter-xs" htmlFor="profile-remark">
            <span className={labelCls}>备注</span>
            <input id="profile-remark" type="text" value={form.remark} placeholder="选填，仅本机可见，不参与指纹计算" onChange={(e) => update({ remark: e.target.value })} className={inputCls} />
          </label>
        </div>

        <div className="rounded bg-surface-container-low border border-outline-variant px-gutter-md py-gutter-sm flex flex-wrap items-center justify-between gap-gutter-sm">
          <div className="flex items-center gap-gutter-sm">
            <BadgeCheck className="size-[18px] text-primary" aria-hidden="true" />
            <span className="font-label text-label-md text-on-surface">宿主机系统锁定（NativePersona）· {hostOs.label}</span>
          </div>
          <span className="font-body text-body-sm text-on-surface-variant">禁止跨 OS 伪装，避免渲染栈冲突</span>
        </div>

        <div className="rounded bg-surface-container-low border border-outline-variant px-gutter-md py-gutter-sm flex flex-col gap-gutter-xs">
          <div className="flex flex-col gap-gutter-xs sm:flex-row sm:items-center sm:justify-between sm:gap-gutter-md">
            <div className="flex flex-col gap-0.5 min-w-0">
              <label className="font-title text-title-sm text-on-surface" htmlFor="window-headless-mode">显示模式</label>
              <span className="font-body text-body-sm text-on-surface-variant">仅对本窗口生效；已在运行的环境在下次启动时生效</span>
            </div>
            <select
              id="window-headless-mode"
              aria-label="窗口显示模式"
              value={form.headlessMode}
              onChange={(e) => update({ headlessMode: e.target.value as HeadlessChoice })}
              className={cn(inputCls, 'sm:w-80 sm:shrink-0')}
            >
              <option value="default">跟随全局默认（{globalHeadless ? '无头 · 后台运行' : '有头 · 弹出窗口'}）</option>
              <option value="headful">弹出可见窗口（有头模式）</option>
              <option value="headless">后台无头运行（不弹窗口）</option>
            </select>
          </div>
        </div>
      </div>

      {/* 卡片 2：独立代理与出口对齐 */}
      <div className={cardCls}>
        <div className="flex items-center justify-between gap-gutter-md">
          <h2 className={cardTitleCls}>独立代理与出口对齐</h2>
          <button type="button" onClick={() => void handleProbe()} disabled={probe.loading} className="inline-flex items-center gap-gutter-xs rounded-full bg-surface-container-low border border-outline-variant px-gutter-md py-1 font-label text-label-md text-on-surface transition-colors duration-state-change hover:bg-surface-container disabled:opacity-60">
            <Gauge className={cn('size-[16px] text-tertiary', probe.loading && 'animate-pulse')} aria-hidden="true" />
            <span>{probe.loading ? '探测中…' : '校验/对齐出口'}</span>
          </button>
        </div>

        <label className="flex flex-col gap-gutter-xs" htmlFor="existing-proxy-select">
          <span className={labelCls}>选择已有代理</span>
          <select id="existing-proxy-select" value={form.proxyId} onChange={(e) => handlePickExisting(e.target.value)} className={inputCls}>
            <option value="">不绑定代理库节点（按下方模式直接配置）</option>
            {proxiesList.map((p) => <option key={p.id} value={p.id}>{`${p.flag ? `${p.flag} ` : ''}${p.country ? `${p.country} · ` : ''}${p.host}:${p.port}${p.timezone ? ` · ${p.timezone}` : ''}`}</option>)}
          </select>
        </label>

        <div className="grid grid-cols-1 md:grid-cols-4 gap-gutter-md">
          <label className="flex flex-col gap-gutter-xs" htmlFor="proxy-mode-select">
            <span className={labelCls}>代理模式</span>
            <select id="proxy-mode-select" value={form.proxyMode} onChange={(e) => { const v = e.target.value as ProxyModeChoice; update(v === 'direct' || v === 'system' ? { proxyMode: v, proxyId: '' } : { proxyMode: v }); }} className={monoInputCls}>
              <option value="socks5">relay · SOCKS5</option><option value="https">relay · HTTPS</option>
              <option value="http">relay · HTTP</option><option value="system">system · 系统代理</option><option value="direct">direct · 直连</option>
            </select>
          </label>
          <label className="md:col-span-2 flex flex-col gap-gutter-xs" htmlFor="proxy-host-input">
            <span className={labelCls}>代理主机 (IP / 域名)</span>
            <input id="proxy-host-input" type="text" value={form.proxyHost} disabled={!isRelay} placeholder={isRelay ? '198.51.100.20 或 proxy.example.com' : proxyModeLabel(form.proxyMode)} onChange={(e) => update({ proxyHost: e.target.value, proxyId: '' })} className={monoInputCls} />
          </label>
          <label className="flex flex-col gap-gutter-xs" htmlFor="proxy-port-input">
            <span className={labelCls}>端口</span>
            <input id="proxy-port-input" type="text" inputMode="numeric" value={form.proxyPort} disabled={!isRelay} placeholder="1080" onChange={(e) => update({ proxyPort: e.target.value, proxyId: '' })} className={`${monoInputCls} tabular-nums`} />
          </label>
        </div>

        {isRelay && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
            <label className="flex flex-col gap-gutter-xs" htmlFor="proxy-user-input"><span className={labelCls}>代理账号（可选）</span><input id="proxy-user-input" type="text" autoComplete="off" value={form.proxyUsername} onChange={(e) => update({ proxyUsername: e.target.value, proxyId: '' })} placeholder="用户名" className={monoInputCls} /></label>
            <label className="flex flex-col gap-gutter-xs" htmlFor="proxy-pass-input"><span className={labelCls}>代理密码（可选）</span><input id="proxy-pass-input" type="password" autoComplete="new-password" value={form.proxyPassword} onChange={(e) => update({ proxyPassword: e.target.value, proxyId: '' })} placeholder="密码" className={monoInputCls} /></label>
          </div>
        )}

        <div id="proxy-result" className="rounded bg-surface-container-low border border-outline-variant px-gutter-md py-gutter-sm flex flex-wrap items-center justify-between gap-gutter-sm">
          <div className="flex items-center gap-gutter-sm min-w-0">
            <span className={cn('w-2 h-2 shrink-0 rounded-full', probe.error || probe.result?.error ? 'bg-warning' : 'bg-tertiary')} aria-hidden="true" />
            <span className="font-mono text-mono-sm text-on-surface break-all">{proxyStatusText}</span>
          </div>
          <span className="font-mono text-mono-sm text-tertiary tabular-nums">{proxyRightText}</span>
        </div>
        {!form.languageAuto && (
          <div role="status" className="rounded bg-surface-container-low border border-warning/40 px-gutter-md py-gutter-sm flex flex-wrap items-center justify-between gap-gutter-sm">
            <span className="font-body text-body-sm text-on-surface">
              语言已手动锁定为 <span className="font-mono text-mono-sm">{form.languageView}</span>，切换直连或代理出口时不会自动跟随。
            </span>
            <button
              type="button"
              onClick={() => update({ languageAuto: true })}
              className="rounded-full border border-outline-variant bg-surface-container-lowest px-gutter-md py-1 font-label text-label-sm text-primary hover:border-primary transition-colors duration-state-change"
            >
              切回自动跟随
            </button>
          </div>
        )}
      </div>

      {/* 卡片 3：安全与防关联默认策略 */}
      <div className={cardCls}>
        <h2 className={cardTitleCls}>安全与防关联默认策略</h2>
        <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
          <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md flex items-center justify-between gap-gutter-md">
            <div className="flex flex-col gap-0.5 min-w-0">
              <span className="font-title text-title-sm text-on-surface">生产零 CDP 隔离</span>
              <span className="font-body text-body-sm text-on-surface-variant">port=0，通过 whorl-extctl 原生消息控制</span>
            </div>
            <span className="shrink-0 w-max rounded-full bg-tertiary-container text-on-tertiary-container px-gutter-sm py-0.5 font-label text-label-sm">已启用</span>
          </div>
          <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md flex items-center justify-between gap-gutter-md">
            <div className="flex flex-col gap-0.5 min-w-0">
              <span className="font-title text-title-sm text-on-surface">--fingerprint-noise</span>
              <span className="font-body text-body-sm text-on-surface-variant">默认关闭，避免低熵画布异常特征</span>
            </div>
            <button type="button" aria-pressed={form.fingerprintNoise} title="点击切换 --fingerprint-noise 开关" onClick={() => update({ fingerprintNoise: !form.fingerprintNoise })} className={cn('shrink-0 w-max rounded-full px-gutter-sm py-0.5 font-label text-label-sm transition-colors duration-state-change', form.fingerprintNoise ? 'bg-tertiary-container text-on-tertiary-container' : 'bg-surface-container border border-outline-variant text-on-surface-variant')}>
              {form.fingerprintNoise ? '已开启' : '默认关闭'}
            </button>
          </div>
        </div>

        <div className="border-t border-outline-variant pt-gutter-sm">
          <button type="button" aria-expanded={advOpen} aria-controls="advanced-prefs-panel" onClick={() => setAdvOpen((v) => !v)} className="w-full flex items-center justify-between rounded px-gutter-sm py-gutter-sm text-left font-label text-label-lg text-on-surface hover:bg-surface-container-low">
            <span>高级启动与导出偏好</span>
            <span className="flex items-center gap-1 font-label text-label-md text-on-surface-variant">
              <span>{advOpen ? '收起' : '展开导出范围、窗口布局与插件'}</span>
              {advOpen ? <ChevronDown className="size-4" /> : <ChevronRight className="size-4" />}
            </span>
          </button>

          {advOpen && (
            <div id="advanced-prefs-panel" className="mt-gutter-md flex flex-col gap-gutter-lg">
              <section className="flex flex-col gap-gutter-md">
                <h3 className="font-title text-title-sm text-on-surface">窗口停靠与尺寸</h3>
                <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
                  <div className="flex flex-col gap-gutter-xs">
                    <span className={labelCls}>起始位置（九宫格）</span>
                    <div className="grid grid-cols-3 gap-1.5 w-max" role="group" aria-label="窗口停靠九宫格">
                      {ANCHORS.map((a) => (
                        <button key={a.value} type="button" aria-pressed={form.screenLocation === a.value} onClick={() => update({ screenLocation: a.value })} className={cn('px-3 py-1.5 rounded text-label-md border transition-colors duration-state-change', form.screenLocation === a.value ? 'bg-surface-low border-primary text-primary' : 'bg-surface-container-lowest border-outline-variant text-on-surface hover:bg-surface-low')}>{a.label}</button>
                      ))}
                    </div>
                  </div>
                  <div className="flex flex-col gap-gutter-sm">
                    <div className="flex items-center gap-2">
                      <input aria-label="窗口宽度" type="number" min={320} max={10000} value={form.windowWidth} onChange={(e) => update({ windowWidth: Number(e.target.value) || 0 })} className={monoInputCls} />
                      <span className="text-on-surface-variant">×</span>
                      <input aria-label="窗口高度" type="number" min={240} max={10000} value={form.windowHeight} onChange={(e) => update({ windowHeight: Number(e.target.value) || 0 })} className={monoInputCls} />
                      <span className="text-body-sm text-on-surface-variant">px</span>
                    </div>
                    {form.screenLocation === 'CUSTOM' && (
                      <div className="flex items-center gap-2">
                        <input aria-label="起始 X" type="number" value={form.windowX} onChange={(e) => update({ windowX: Number(e.target.value) || 0 })} className={monoInputCls} />
                        <input aria-label="起始 Y" type="number" value={form.windowY} onChange={(e) => update({ windowY: Number(e.target.value) || 0 })} className={monoInputCls} />
                      </div>
                    )}
                  </div>
                  <label className="flex flex-col gap-gutter-xs" htmlFor="startup-url"><span className={labelCls}>启动页</span><input id="startup-url" value={form.startupUrl} onChange={(e) => update({ startupUrl: e.target.value })} className={monoInputCls} /></label>
                  <label className="flex flex-col gap-gutter-xs" htmlFor="link-engine">
                    <span className={labelCls}>搜索引擎</span>
                    <select id="link-engine" value={form.linkEngine} onChange={(e) => update({ linkEngine: e.target.value })} className={inputCls}>
                      <option value="linkEngineGoogle">Google</option><option value="linkEngineBaidu">百度</option><option value="linkEngineBing">Bing</option><option value="linkEngineYandex">Yandex</option><option value="linkEngineDuck">DuckDuckGo</option>
                    </select>
                  </label>
                </div>
              </section>

              <section className="flex flex-col gap-gutter-sm">
                <h3 className="font-title text-title-sm text-on-surface">导出/导入范围（7 项可跨机迁移，密码受系统加密保护除外）</h3>
                <p className="text-body-sm text-on-surface-variant">此处开关同时控制环境默认同步范围与 .whorl 加密包默认勾选类型；跨机导出包使用口令加密保护。</p>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-gutter-sm">
                  {SYNC_SWITCHES.map((s) => <div key={String(s.key)} className="rounded bg-surface-container-low border border-outline-variant p-gutter-sm"><Switch id={`sw-${String(s.key)}`} label={s.label} description={s.desc} checked={Boolean(form[s.key])} onCheckedChange={(v) => update({ [s.key]: v })} /></div>)}
                </div>
              </section>

              <section className="flex flex-col gap-gutter-sm">
                <h3 className="font-title text-title-sm text-on-surface">启动清理与媒体/指纹开关</h3>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-gutter-sm">
                  {CLEAN_SWITCHES.map((s) => <Switch key={String(s.key)} id={`sw-${String(s.key)}`} label={s.label} checked={Boolean(form[s.key])} onCheckedChange={(v) => update({ [s.key]: v })} />)}
                  {extraSwitches.map(([id, key, text]) => <Switch key={id} id={id} label={text} checked={Boolean(form[key])} onCheckedChange={(v) => update({ [key]: v })} />)}
                </div>
              </section>

              <section className="flex flex-col gap-gutter-sm">
                <h3 className="font-title text-title-sm text-on-surface">扩展插件多选</h3>
                {extensionsList.length ? (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-gutter-sm">
                    {extensionsList.map((e) => <Checkbox key={e.id} label={e.name} description={e.sub} checked={form.pluginId.includes(e.id)} onCheckedChange={(v) => update({ pluginId: v === true ? Array.from(new Set([...form.pluginId, e.id])) : form.pluginId.filter((x) => x !== e.id) })} />)}
                  </div>
                ) : <p className="text-body-sm text-on-surface-variant">暂无已安装扩展，可在「扩展市场」安装后在此绑定。</p>}
                <label className="flex flex-col gap-gutter-xs pt-gutter-xs" htmlFor="platform-id"><span className={labelCls}>平台标签备注 (platformId)</span><input id="platform-id" value={form.platformId} onChange={(e) => update({ platformId: e.target.value })} placeholder="例如 fb_8812（不参与指纹计算）" className={monoInputCls} /></label>
              </section>
            </div>
          )}
        </div>
      </div>
    </>
  );
}
