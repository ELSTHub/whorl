import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { CheckCircle2, Cpu, Download, Loader2, RefreshCw } from 'lucide-react';
import { api, state } from '../../lib/api';
import { fmtBytes, formatApiError } from '../../lib/format';
import { navigateToHash } from '../../lib/router';
import type { KernelDownloadJob, KernelVersion } from '../../lib/types';
import { useKernels } from '../../queries/hooks';
import { queryKeys } from '../../queries/keys';
import { Button } from '../ui/Button';
import { Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '../ui/Dialog';
import { ErrorBox } from '../ui/States';
import { toast } from '../ui/Toast';

const SESSION_DISMISS = 'whorl.kernelOnboardingDismissed';
const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

const STAGE_LABEL: Record<string, string> = {
  download: '下载中', verify: 'SHA256 校验', extract: '解压安装', install: '解压安装',
  running: '下载中', verifying: 'SHA256 校验', extracting: '解压安装', installing: '解压安装'
};

function dismissedThisSession(): boolean {
  try { return sessionStorage.getItem(SESSION_DISMISS) === '1'; } catch { return false; }
}

function rememberDismiss(): void {
  try { sessionStorage.setItem(SESSION_DISMISS, '1'); } catch { /* 存储不可用忽略 */ }
}

/** 可用内核判定：首行「当前内核」占位可能 installed:true，必须同时满足 path 非空且 sizeBytes > 0。 */
export function hasUsableKernel(rows: Array<Partial<KernelVersion> & { sizeBytes?: number; path?: string }> | null | undefined): boolean {
  return (rows || []).some((k) => k && k.installed && Boolean(k.path) && Number(k.sizeBytes) > 0);
}

export function downloadable(rows: KernelVersion[] | null | undefined): KernelVersion | null {
  return (rows || []).find((k) => k && (k.available === true || k.downloadReady === true)) || null;
}

export function stageLabel(d: KernelDownloadJob): string {
  const stages = Array.isArray(d.stages) ? d.stages : [];
  const running = stages.find((s) => s.state === 'running');
  if (running && STAGE_LABEL[running.name]) return STAGE_LABEL[running.name];
  const lastDone = [...stages].reverse().find((s) => s.state === 'done');
  if (lastDone && STAGE_LABEL[lastDone.name]) return STAGE_LABEL[lastDone.name];
  if (STAGE_LABEL[d.state]) return STAGE_LABEL[d.state];
  return '处理中';
}

export function KernelOnboardingModal() {
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [target, setTarget] = useState<KernelVersion | null>(null);
  const [phase, setPhase] = useState<'idle' | 'downloading' | 'done' | 'error'>('idle');
  const [percent, setPercent] = useState(0);
  const [note, setNote] = useState('准备下载…');
  const [errMsg, setErrMsg] = useState('');
  const [errExtra, setErrExtra] = useState('');
  const [doneText, setDoneText] = useState('');

  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);
  const runGenRef = useRef(0);
  const checkedOnceRef = useRef(false);

  const kernelsQuery = useKernels();
  const queryEnabled = state.mockMode !== 'on' && !dismissedThisSession();

  const stopPolling = useCallback(() => {
    runGenRef.current += 1;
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

  // 订阅内核查询结果：冷启动首拉或 Tauri 握手后 invalidateAllAfterModeChange 重拉成功都会触发。
  useEffect(() => {
    if (!queryEnabled || checkedOnceRef.current || open) return;
    if (state.degraded) return;
    if (!kernelsQuery.isSuccess) return;
    const rows = kernelsQuery.data;
    if (hasUsableKernel(rows)) return;
    checkedOnceRef.current = true;
    setTarget(downloadable(rows));
    setPhase('idle');
    setOpen(true);
  }, [queryEnabled, kernelsQuery.isSuccess, kernelsQuery.data, open]);

  const closeModal = useCallback((dismissForSession: boolean) => {
    stopPolling();
    if (dismissForSession) rememberDismiss();
    setOpen(false);
  }, [stopPolling]);

  const showError = useCallback((msg: string, extra = '') => {
    stopPolling();
    if (!mountedRef.current) return;
    setPhase('error');
    setNote('安装失败');
    setErrMsg(msg);
    setErrExtra(extra);
  }, [stopPolling]);

  const startDownload = useCallback(async () => {
    if (!target || phase === 'downloading') return;
    stopPolling();
    const gen = runGenRef.current;
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    const isAlive = () => mountedRef.current && !ctrl.signal.aborted && runGenRef.current === gen;
    const startedAt = Date.now();
    const version = target.version;

    setPhase('downloading');
    setPercent(0);
    setErrMsg('');
    setErrExtra('');
    setNote('正在提交下载任务…');

    const tick = async (jobId: string): Promise<void> => {
      if (!isAlive()) return;
      if (Date.now() - startedAt > POLL_MAX_MS) {
        showError('下载超时', '15 分钟内没有到达终态，已停止轮询；可稍后在内核管理页查看。');
        return;
      }
      let d: KernelDownloadJob;
      try {
        d = await api.getKernelDownload(jobId, ctrl.signal);
      } catch (e) {
        if (!isAlive()) return;
        showError(formatApiError(e, '查询下载状态失败'));
        return;
      }
      if (!isAlive()) return;
      if (!d) { showError('任务状态为空', '后端没有返回 job 状态。'); return; }

      const pct = Number.isFinite(Number(d.percent)) ? Math.max(0, Math.min(100, Math.round(Number(d.percent)))) : 0;
      setPercent(pct);
      const bytes = Number(d.totalBytes) > 0 ? ` · ${fmtBytes(Number(d.downloadedBytes))} / ${fmtBytes(Number(d.totalBytes))}` : '';
      setNote(`${stageLabel(d)}（${pct}%）${bytes}`);

      if (d.state === 'done') {
        stopPolling();
        if (!mountedRef.current) return;
        setPhase('done');
        setDoneText([version, d.installedPath || '', fmtBytes(Number(d.totalBytes))].filter(Boolean).join(' · '));
        toast('内核已就绪', { desc: [version, d.installedPath || ''].filter(Boolean).join(' · '), type: 'ok', dedupeKey: 'kernel-onboarding-ready' });
        void qc.invalidateQueries({ queryKey: queryKeys.kernels.all });
        void qc.invalidateQueries({ queryKey: queryKeys.updates.all });
        return;
      }
      if (d.state === 'failed') {
        showError(d.error || '后端返回 failed 但没有 error 字段', d.computedSha256 ? `实测 sha256 ${d.computedSha256}` : '');
        return;
      }
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        void tick(jobId);
      }, POLL_MS);
    };

    try {
      const job = await api.startKernelDownload(version, false, ctrl.signal) as KernelDownloadJob;
      if (!isAlive()) return;
      if (!job || !job.jobId) throw new Error('后端没有返回 jobId');
      if (job.state === 'failed') throw new Error(job.error || '下载任务创建失败');
      setNote('下载中（0%）');
      await tick(job.jobId);
    } catch (e) {
      if (!isAlive()) return;
      showError(formatApiError(e, '下载任务启动失败'));
    }
  }, [target, phase, stopPolling, showError, qc]);

  const version = target?.version || '';
  const sizeText = target && Number(target.size) > 0 ? `${target.size} MB` : '';

  const goKernelSettings = () => {
    closeModal(phase !== 'done');
    navigateToHash('/settings');
    let attempts = 0;
    const tryScroll = () => {
      const el = document.getElementById('sec-kernel');
      if (el) {
        el.scrollIntoView({ behavior: 'smooth', block: 'start' });
        return;
      }
      attempts += 1;
      if (attempts < 20) setTimeout(tryScroll, 50);
    };
    if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
      window.requestAnimationFrame(tryScroll);
    } else {
      setTimeout(tryScroll, 50);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && phase !== 'downloading') closeModal(phase !== 'done'); }}>
      <DialogContent size="sm" hideClose={phase === 'downloading'} onEscapeKeyDown={(e) => { if (phase === 'downloading') e.preventDefault(); }}>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <span className="inline-flex size-8 items-center justify-center rounded-md bg-surface-low text-primary">
              {phase === 'done' ? <CheckCircle2 className="size-4" /> : <Cpu className="size-4" />}
            </span>
            {phase === 'done' ? '内核已就绪' : '首次启动 · 下载 Chromium 内核'}
          </DialogTitle>
          {phase !== 'done' && (
            <DialogDescription>未检测到本地可用的 Chromium 内核，需要先下载一份才能启动环境。</DialogDescription>
          )}
        </DialogHeader>

        <DialogBody className="space-y-4">
          <div className="flex items-start gap-3">
            <Download className="mt-0.5 size-4 shrink-0 text-primary" aria-hidden="true" />
            <div className="space-y-1.5 text-body-sm leading-relaxed">
              <p className="text-on-surface">
                {phase === 'done'
                  ? '内核已下载、SHA256 校验通过并安装完成，现在可以正常创建与启动环境。'
                  : target
                    ? <>将按当前平台自动下载内核 <b className="font-mono text-on-surface">{version}</b>{sizeText ? `（约 ${sizeText}）` : ''}，下载完成后自动校验 SHA256 并解压安装。</>
                    : '本机构建未提供可下载的内核清单，无法自动下载；请前往系统设置手动指定内核目录。'}
              </p>
              {phase !== 'done' && (
                <p className="text-body-sm text-on-surface-variant">下载与校验由本机后端完成（POST /kernel/download），不经过第三方镜像。</p>
              )}
            </div>
          </div>

          {(phase === 'downloading' || phase === 'error') && (
            <div className="space-y-2">
              <div
                role="progressbar"
                aria-label="内核下载进度"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={percent}
                className="h-2 w-full overflow-hidden rounded-full bg-surface-container"
              >
                <div
                  className="h-full rounded-full bg-primary transition-[width] duration-surface-enter ease-surface"
                  style={{ width: `${percent}%` }}
                />
              </div>
              <p className="font-mono text-mono-sm text-on-surface-variant tabular-nums">{note}</p>
            </div>
          )}

          {phase === 'error' && errMsg && <ErrorBox title={errMsg} description={errExtra || undefined} compact />}

          {phase === 'done' && (
            <div className="flex items-start gap-3 rounded-md border border-tertiary/30 bg-tertiary-container/20 p-3 text-on-surface">
              <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-tertiary" aria-hidden="true" />
              <div className="min-w-0">
                <div className="text-title-sm">内核已安装并校验通过</div>
                {doneText && <div className="mt-0.5 font-mono text-mono-sm text-on-surface-variant break-all">{doneText}</div>}
              </div>
            </div>
          )}
        </DialogBody>

        <DialogFooter className="justify-between sm:justify-between gap-2">
          {phase !== 'done' ? (
            <Button variant="ghost" onClick={() => closeModal(true)} disabled={phase === 'downloading'}>
              暂不安装
            </Button>
          ) : <span />}
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              onClick={phase === 'done' ? () => closeModal(false) : goKernelSettings}
            >
              {phase === 'done' ? '完成' : '前往系统设置查看内核'}
            </Button>
            {phase !== 'done' && (
              <Button
                variant="primary"
                disabled={!target || phase === 'downloading'}
                loading={phase === 'downloading'}
                onClick={() => void startDownload()}
                icon={phase === 'error' ? <RefreshCw className="size-3.5" /> : phase === 'downloading' ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
              >
                {phase === 'downloading' ? '下载中' : phase === 'error' ? '重试下载' : '一键下载并安装内核'}
              </Button>
            )}
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
