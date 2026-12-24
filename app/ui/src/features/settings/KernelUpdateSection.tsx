import { useCallback, useEffect, useRef, useState, type Ref } from 'react';
import { Download, RefreshCw, ShieldCheck } from 'lucide-react';
import { api, state as apiState } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import * as host from '../../lib/host';
import { formatTagVersion, isDevMode } from '../../lib/appVersion';
import type { KernelDownloadJob, KernelVersion, ShellKind, UpdatesState } from '../../lib/types';
import { useHostVersions, useKernels } from '../../queries/hooks';
import { queryKeys } from '../../queries/keys';
import { queryClient } from '../../queries/client';
import { toast, cn } from '../../components/ui';
import { SectionCard, SwitchRow } from './settings-shared';

const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

export function isKernelInstalled(k: Partial<KernelVersion>): boolean {
  if (!k || !k.installed) return false;
  if (k.sizeBytes !== undefined) return Boolean(k.path) && Number(k.sizeBytes) > 0;
  if (k.path !== undefined) return Boolean(k.path);
  return true;
}

export function pickInstalledKernel(rows: KernelVersion[] | undefined): KernelVersion | undefined {
  return (rows || []).find(isKernelInstalled) || undefined;
}

export function pickDownloadableKernel(rows: KernelVersion[] | undefined): KernelVersion | undefined {
  return (rows || []).find((k) => k && (k.available === true || k.downloadReady === true));
}

export function KernelUpdateSection({
  shell, sectionRef
}: {
  shell: ShellKind;
  sectionRef?: Ref<HTMLElement>;
}) {
  const kernelsQuery = useKernels();
  const hostVersionsQuery = useHostVersions();
  const hostVersions = hostVersionsQuery.data;
  const devMode = isDevMode(hostVersions);
  const tagVersion = formatTagVersion(hostVersions?.app);
  const appVersionText = devMode
    ? '开发模式'
    : (tagVersion && tagVersion !== 'vweb' && tagVersion !== 'vunknown' ? tagVersion : shell === 'web' ? 'Web 模式' : '读取中…');

  const [autoUpdate, setAutoUpdate] = useState(false);
  const [autoUpdateSaving, setAutoUpdateSaving] = useState(false);
  const [checking, setChecking] = useState(false);
  const [appUpdateAvailable, setAppUpdateAvailable] = useState(false);
  const [latestVersion, setLatestVersion] = useState('');
  const [installing, setInstalling] = useState(false);
  const [updateNote, setUpdateNote] = useState('');
  const [verifying, setVerifying] = useState(false);

  const [downloading, setDownloading] = useState(false);
  const [downloadNote, setDownloadNote] = useState('');

  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);
  const genRef = useRef(0);

  const stopPolling = useCallback(() => {
    genRef.current += 1;
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    if (abortRef.current) {
      abortRef.current.abort();
      abortRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopPolling();
    };
  }, [stopPolling]);

  useEffect(() => {
    if (shell !== 'tauri') return;
    let alive = true;
    void host.getUiConfig().then((cfg) => {
      if (alive && typeof cfg?.autoUpdate === 'boolean') setAutoUpdate(cfg.autoUpdate);
    });
    const unsub = host.onUpdateProgress((p) => {
      if (!alive) return;
      if (p.phase === 'downloading') {
        const pct = p.total && p.total > 0 ? ` · ${Math.min(100, Math.round(((p.downloaded || 0) / p.total) * 100))}%` : '';
        setInstalling(true);
        setUpdateNote(`正在下载桌面端更新 ${formatTagVersion(p.version)}${pct}`);
      } else if (p.phase === 'installing') {
        setInstalling(true);
        setUpdateNote(`正在安装 ${formatTagVersion(p.version)}，即将停止后端并重启…`);
      } else if (p.phase === 'error' && p.message) {
        setInstalling(false);
        setUpdateNote(`自动更新失败：${p.message}`);
      }
    });
    return () => {
      alive = false;
      unsub();
    };
  }, [shell]);

  const onAutoUpdateToggle = async (next: boolean) => {
    if (autoUpdateSaving || devMode) return;
    if (shell !== 'tauri') {
      toast('仅桌面客户端支持自动更新', { desc: '当前运行在 Web 模式，桌面自动更新只在 Tauri 桌面壳内生效', type: 'info' });
      return;
    }
    setAutoUpdateSaving(true);
    try {
      const res = await host.setUiConfig({ autoUpdate: next });
      if (res && res.ok === false) throw new Error(String(res.error || '写入桌面配置失败'));
      setAutoUpdate(next);
      toast(next ? '已开启自动更新' : '已关闭自动更新', {
        desc: next ? '桌面端每次启动将自动检查并下载安装新版本（开发模式永不自动安装）' : '之后需要手动点击「检查更新」获取新版本',
        type: 'ok'
      });
    } catch (e) {
      toast('自动更新开关保存失败', { desc: formatApiError(e, '写入失败'), type: 'error' });
    } finally {
      if (mountedRef.current) setAutoUpdateSaving(false);
    }
  };

  const onCheckUpdate = async () => {
    if (checking) return;
    setChecking(true);
    try {
      const results = await Promise.allSettled([
        api.updatesCheck(),
        shell === 'tauri' ? host.checkUpdate() : Promise.resolve(null)
      ]);
      if (!mountedRef.current) return;

      const remoteRes = results[0];
      const hostRes = results[1];
      const hostUpdate = hostRes.status === 'fulfilled' && hostRes.value ? hostRes.value : null;
      const hostError = hostUpdate?.error;

      if (devMode) {
        setAppUpdateAvailable(false);
        setLatestVersion('');
        setUpdateNote('当前为开发模式（tauri dev），代码修改通过 HMR 自动更新到桌面窗口，不检查也不安装版本更新。');
        toast('当前处于开发模式', { desc: '开发模式不显示版本号，代码修改实时热更新；正式安装包才会检查版本更新。', type: 'info' });
        return;
      }

      if (remoteRes.status === 'rejected' && (!hostUpdate || hostError)) {
        const msg = formatApiError(remoteRes.reason, '检查更新失败');
        setUpdateNote(msg);
        toast('检查更新失败', { desc: msg, type: 'error' });
        return;
      }

      const payload: UpdatesState | undefined = remoteRes.status === 'fulfilled' ? remoteRes.value : undefined;
      const items = payload?.items || [];
      const anyReady = Number(payload?.updatable || 0) > 0 || items.some((it) => Boolean(it.updateReady));
      const desktopReady = Boolean(hostUpdate?.available);
      const ver = (hostUpdate?.version || '').trim();
      setAppUpdateAvailable(desktopReady);
      setLatestVersion(ver);
      void queryClient.invalidateQueries({ queryKey: queryKeys.updates.list });

      const noteParts: string[] = [];
      if (desktopReady && ver) noteParts.push(`发现桌面端新版本 ${formatTagVersion(ver)}，点击下方「下载并更新」安装`);
      if (!desktopReady && shell === 'tauri') {
        const reason = hostUpdate?.reason || '';
        if (reason === 'up_to_date') noteParts.push(`当前已是最新版本${tagVersion ? `（${tagVersion}）` : ''}`);
        else if (reason === 'updater_not_configured') noteParts.push('当前安装包未配置自动更新源（updater 未启用）');
        else if (reason.startsWith('check_failed:')) noteParts.push(`桌面更新源检查失败：${reason.slice('check_failed:'.length).trim()}`);
      }
      if (payload?.note && !payload.mock) noteParts.push(payload.note);
      if (!noteParts.length && (anyReady)) noteParts.push('本地组件清单存在可更新项');
      if (payload?.mock || apiState.mockMode === 'on' || stateDegradedFallback()) noteParts.push('当前为离线演示数据，不代表线上最新版本');
      setUpdateNote(noteParts.filter(Boolean).join('；'));

      toast(desktopReady || anyReady ? '发现可用更新' : '版本检查完成', {
        desc: desktopReady
          ? `桌面端可更新至 ${formatTagVersion(ver)}`
          : anyReady ? '客户端或内核组件存在可更新项' : (noteParts[0] || '本地清单与桌面更新源中均未发现更高版本'),
        type: 'ok'
      });
    } catch (e) {
      if (!mountedRef.current) return;
      const msg = formatApiError(e, '检查更新异常');
      setUpdateNote(msg);
      toast('检查更新失败', { desc: msg, type: 'error' });
    } finally {
      if (mountedRef.current) setChecking(false);
    }
  };

  const onInstallAppUpdate = async () => {
    if (installing || devMode) return;
    if (shell !== 'tauri') {
      toast('请在桌面客户端内更新', { desc: 'Web 页面不能替换桌面安装包', type: 'info' });
      return;
    }
    setInstalling(true);
    setUpdateNote(`正在准备下载桌面端更新${latestVersion ? `（${formatTagVersion(latestVersion)}）` : ''}…`);
    try {
      const res = await host.installUpdate();
      if (!mountedRef.current) return;
      if (res.reason === 'restarting') {
        setUpdateNote('更新已下载完成，程序即将重启');
        return;
      }
      if (res.reason === 'up_to_date') {
        setAppUpdateAvailable(false);
        setLatestVersion('');
        setUpdateNote('当前已是最新版本');
        return;
      }
      const msg = res.error || res.reason || res.body || '下载安装失败';
      setUpdateNote(`更新失败：${msg}`);
      toast('下载并安装更新失败', { desc: msg, type: 'error' });
    } finally {
      if (mountedRef.current) setInstalling(false);
    }
  };

  const onIntegrity = async () => {
    setVerifying(true);
    try {
      const r = await api.kernelIntegrity();
      if (!mountedRef.current) return;
      if (r.ok) {
        toast('内核校验通过', { desc: r.version ? `Chromium ${r.version} 文件摘要一致` : '文件摘要与内置清单一致', type: 'ok' });
      } else {
        toast('内核完整性校验未通过', { desc: r.error || '磁盘文件摘要与清单不一致', type: 'warning' });
      }
    } catch (e) {
      if (mountedRef.current) toast('校验请求失败', { desc: formatApiError(e, '无法完成完整性校验'), type: 'error' });
    } finally {
      if (mountedRef.current) setVerifying(false);
    }
  };

  const startDownload = async (target: KernelVersion) => {
    if (downloading) return;
    stopPolling();
    const gen = genRef.current;
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    const alive = () => mountedRef.current && !ctrl.signal.aborted && genRef.current === gen;
    const startedAt = Date.now();

    setDownloading(true);
    setDownloadNote(`准备下载 Chromium ${target.version}…`);

    const tick = async (jobId: string): Promise<void> => {
      if (!alive()) return;
      if (Date.now() - startedAt > POLL_MAX_MS) {
        stopPolling();
        if (mountedRef.current) {
          setDownloading(false);
          setDownloadNote('下载超时（15 分钟未达终态），已停止轮询');
        }
        return;
      }
      let job: KernelDownloadJob;
      try {
        job = (await api.kernelDownloadStatus(jobId, ctrl.signal)) as KernelDownloadJob;
      } catch (e) {
        if (!alive()) return;
        stopPolling();
        if (mountedRef.current) {
          setDownloading(false);
          setDownloadNote(formatApiError(e, '查询内核下载进度失败'));
        }
        return;
      }
      if (!alive()) return;
      const pct = Number.isFinite(Number(job?.percent)) ? Math.round(Number(job.percent)) : 0;
      setDownloadNote(`下载 Chromium ${target.version} · ${Math.max(0, Math.min(100, pct))}%`);

      if (job?.state === 'done') {
        stopPolling();
        if (mountedRef.current) {
          setDownloading(false);
          setDownloadNote(`Chromium ${target.version} 已下载并通过校验`);
          toast('内核下载完成', { desc: `Chromium ${target.version} 已就绪`, type: 'ok' });
          void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
        }
        return;
      }
      if (job?.state === 'failed') {
        stopPolling();
        if (mountedRef.current) {
          setDownloading(false);
          setDownloadNote(job.error || '内核下载失败');
          toast('内核下载失败', { desc: job.error || '后端返回失败状态', type: 'error' });
        }
        return;
      }
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        void tick(jobId);
      }, POLL_MS);
    };

    try {
      const job = (await api.kernelDownload(target.version, false, ctrl.signal)) as KernelDownloadJob;
      if (!alive()) return;
      if (!job?.jobId) throw new Error('后端未返回下载任务 jobId');
      await tick(job.jobId);
    } catch (e) {
      if (!alive()) return;
      stopPolling();
      if (mountedRef.current) {
        setDownloading(false);
        const msg = formatApiError(e, '启动内核下载失败');
        setDownloadNote(msg);
        toast('内核下载失败', { desc: msg, type: 'error' });
      }
    }
  };

  const installed = pickInstalledKernel(kernelsQuery.data);
  const downloadable = pickDownloadableKernel(kernelsQuery.data);
  const kernelVersionText = installed
    ? `Chromium ${installed.version}`
    : kernelsQuery.isLoading
      ? '正在读取内核信息…'
      : 'Chromium 未安装';

  return (
    <SectionCard
      id="sec-kernel"
      title="内核与版本更新"
      sectionRef={sectionRef}
      right={
        <button
          type="button"
          onClick={onCheckUpdate}
          disabled={checking}
          aria-busy={checking}
          className="shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-surface-low border border-outline-variant px-gutter-md py-1 font-label text-label-sm text-on-surface hover:bg-surface-container disabled:opacity-50"
        >
          <RefreshCw className={cn('size-3.5 text-primary', checking && 'animate-spin')} aria-hidden="true" />
          <span>{checking ? '检查中…' : '检查更新'}</span>
        </button>
      }
    >
      <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
        <div className="rounded bg-surface-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-sm">
          <div className="flex items-center justify-between gap-gutter-md">
            <div className="flex flex-col gap-0.5 min-w-0">
              <span className="font-title text-title-sm text-on-surface">Whorl 桌面端</span>
              {devMode ? (
                <span className="font-body text-body-sm text-on-surface-variant" data-testid="app-version-label">
                  开发模式 · 代码改动实时热更新（不显示版本号）
                </span>
              ) : (
                <span className="font-mono text-mono-sm text-on-surface-variant tabular-nums" data-testid="app-version-label">当前版本 {appVersionText}</span>
              )}
            </div>
            <span
              data-testid="app-update-badge"
              className={cn(
                'shrink-0 w-max rounded-full px-gutter-sm py-0.5 font-label text-label-sm',
                devMode
                  ? 'bg-warning-container text-on-warning-container'
                  : appUpdateAvailable
                    ? 'bg-warning-container text-on-warning-container'
                    : 'bg-running text-on-running'
              )}
            >
              {devMode ? '开发模式' : appUpdateAvailable ? '有新版本' : '已是最新'}
            </span>
          </div>
          {appUpdateAvailable && !devMode && (
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => { void onInstallAppUpdate(); }}
                disabled={installing}
                className="shrink-0 inline-flex items-center gap-1 rounded-full bg-primary text-on-primary px-gutter-md py-1 font-label text-label-sm hover:bg-primary-container disabled:opacity-60"
              >
                <Download className="size-3.5" aria-hidden="true" />
                <span>{installing ? '下载安装中…' : `下载并更新${latestVersion ? `至 ${formatTagVersion(latestVersion)}` : ''}`}</span>
              </button>
              <span className="font-body text-[12px] text-on-surface-variant">更新包将通过签名验证，完成后自动重启</span>
            </div>
          )}
        </div>

        <div className="rounded bg-surface-low border border-outline-variant p-gutter-md flex flex-col gap-2">
          <div className="flex items-center justify-between gap-gutter-md">
            <div className="flex flex-col gap-0.5 min-w-0">
              <span className="font-title text-title-sm text-on-surface">防关联内核</span>
              <span className="font-mono text-mono-sm text-on-surface-variant tabular-nums">{kernelVersionText}</span>
            </div>
            <span
              className={cn(
                'shrink-0 w-max rounded-full px-gutter-sm py-0.5 font-label text-label-sm',
                installed
                  ? 'bg-surface-container border border-outline-variant text-on-surface'
                  : 'bg-warning-container text-on-warning-container'
              )}
            >
              {installed ? '已就绪' : '未安装'}
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            {installed ? (
              <button
                type="button"
                onClick={onIntegrity}
                disabled={verifying}
                className="shrink-0 inline-flex items-center gap-1 rounded-full bg-surface-lowest border border-outline-variant px-2.5 py-0.5 font-label text-label-sm text-on-surface hover:bg-surface-container disabled:opacity-50"
              >
                <ShieldCheck className="size-3" aria-hidden="true" />
                <span>{verifying ? '校验中…' : '校验完整性'}</span>
              </button>
            ) : downloadable ? (
              <button
                type="button"
                onClick={() => { void startDownload(downloadable); }}
                disabled={downloading}
                className="shrink-0 inline-flex items-center gap-1 rounded-full bg-primary text-on-primary px-2.5 py-0.5 font-label text-label-sm hover:bg-primary-container disabled:opacity-50"
              >
                <Download className="size-3" aria-hidden="true" />
                <span>{downloading ? '下载中…' : '一键下载内核'}</span>
              </button>
            ) : (
              <span className="font-body text-[12px] text-on-surface-variant">
                {kernelsQuery.isError ? '内核列表读取失败' : '当前无可自动下载的内核包'}
              </span>
            )}
          </div>
        </div>
      </div>

      <SwitchRow
        title="自动更新桌面客户端"
        desc={devMode
          ? '开发模式（tauri dev）下不会自动下载或覆盖安装，始终保持本地源码编译结果。'
          : shell === 'tauri'
            ? '开启后，正式安装版每次启动将自动检查 GitHub Release，发现新版本时自动下载、验签、安装并重启。'
            : '开启后桌面客户端启动时自动下载并安装新版本；当前在 Web 模式下仅桌面壳内可切换。'}
        checked={autoUpdate && !devMode}
        onChange={(next) => { void onAutoUpdateToggle(next); }}
        disabled={devMode || shell !== 'tauri'}
        label="自动更新桌面客户端"
      />

      {(downloadNote || updateNote) && (
        <div className="flex flex-col gap-1 font-body text-body-sm text-on-surface-variant" aria-live="polite">
          {downloadNote && <p data-testid="kernel-download-note">{downloadNote}</p>}
          {updateNote && <p data-testid="update-check-note">{updateNote}</p>}
        </div>
      )}
    </SectionCard>
  );
}

function stateDegradedFallback(): boolean {
  return Boolean(apiState.degraded);
}

export default KernelUpdateSection;
