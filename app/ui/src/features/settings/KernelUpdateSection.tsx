import { useCallback, useEffect, useRef, useState, type Ref } from 'react';
import { Download, RefreshCw, ShieldCheck } from 'lucide-react';
import { api, state as apiState } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import * as host from '../../lib/host';
import type { KernelDownloadJob, KernelVersion, ShellKind, UpdatesState } from '../../lib/types';
import { useKernels } from '../../queries/hooks';
import { queryKeys } from '../../queries/keys';
import { queryClient } from '../../queries/client';
import { toast, cn } from '../../components/ui';
import { SectionCard } from './settings-shared';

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
  const [appVersion, setAppVersion] = useState('0.1.0');
  const [checking, setChecking] = useState(false);
  const [appUpdateAvailable, setAppUpdateAvailable] = useState(false);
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
    host.getHostVersions()
      .then((v) => { if (mountedRef.current && v?.app && v.app !== 'web' && v.app !== 'unknown') setAppVersion(v.app); })
      .catch(() => {});
    return () => {
      mountedRef.current = false;
      stopPolling();
    };
  }, [stopPolling]);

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
      const hostUpdate = hostRes.status === 'fulfilled' && hostRes.value
        ? (hostRes.value as { available?: boolean; version?: string; error?: string })
        : null;
      const hostError = hostUpdate?.error;

      if (remoteRes.status === 'rejected' && (!hostUpdate || hostError)) {
        const msg = formatApiError(remoteRes.reason, '检查更新失败');
        setUpdateNote(msg);
        toast('检查更新失败', { desc: msg, type: 'error' });
        return;
      }

      const payload: UpdatesState | undefined = remoteRes.status === 'fulfilled' ? remoteRes.value : undefined;
      const items = payload?.items || [];
      const anyReady = Number(payload?.updatable || 0) > 0 || items.some((it) => Boolean(it.updateReady));
      const desktopReady = Boolean(hostUpdate?.available) || (remoteRes.status === 'fulfilled' && items
        .filter((it) => it.component === 'client')
        .some((it) => Boolean(it.updateReady)));
      setAppUpdateAvailable(Boolean(desktopReady));
      void queryClient.invalidateQueries({ queryKey: queryKeys.updates.list });

      const noteParts: string[] = [];
      if (hostUpdate?.available) noteParts.push(`桌面壳新版本 ${hostUpdate.version || ''}`.trim());
      if (payload?.note && !payload.mock) noteParts.push(payload.note);
      if (payload?.mock || apiState.mockMode === 'on' || stateDegradedFallback()) noteParts.push('当前为离线演示数据，不代表线上最新版本');
      setUpdateNote(noteParts.filter(Boolean).join('；'));

      toast(anyReady || desktopReady ? '发现可用更新' : '版本检查完成', {
        desc: anyReady || desktopReady
          ? `客户端或内核组件存在可更新项${hostUpdate?.available ? `（桌面壳 ${hostUpdate.version || '新版'}）` : ''}`
          : '本地清单与桌面更新源中均未发现更高版本',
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
        <div className="rounded bg-surface-low border border-outline-variant p-gutter-md flex items-center justify-between gap-gutter-md">
          <div className="flex flex-col gap-0.5 min-w-0">
            <span className="font-title text-title-sm text-on-surface">Whorl 桌面端</span>
            <span className="font-mono text-mono-sm text-on-surface-variant tabular-nums">当前版本 {appVersion}</span>
          </div>
          <span
            data-testid="app-update-badge"
            className={cn(
              'shrink-0 w-max rounded-full px-gutter-sm py-0.5 font-label text-label-sm',
              appUpdateAvailable ? 'bg-warning-container text-on-warning-container' : 'bg-running text-on-running'
            )}
          >
            {appUpdateAvailable ? '有新版本' : '已是最新'}
          </span>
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
