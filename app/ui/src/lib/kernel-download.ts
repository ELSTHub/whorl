import { api } from './api';
import type { KernelDownloadJob, KernelVersion, SettingsModel, StopAllResult, WindowModel } from './types';

export const DEFAULT_KERNEL_VERSION = '159.0.8154.113';
export function defaultKernelVersion(): string {
  return DEFAULT_KERNEL_VERSION;
}

export const DEFAULT_KERNEL_LABEL = `aliasmode-chromium ${DEFAULT_KERNEL_VERSION}`;

const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

export class KernelUpgradeCanceledError extends Error {
  constructor(message = '已取消内核升级') {
    super(message);
    this.name = 'KernelUpgradeCanceledError';
  }
}

export function isKernelUpgradeCanceled(err: unknown): boolean {
  return err instanceof KernelUpgradeCanceledError || (err as { name?: string } | null)?.name === 'KernelUpgradeCanceledError';
}

export interface DownloadCallbacks {
  signal?: AbortSignal;
  activate?: boolean;
  onProgress?: (percent: number, note: string) => void;
  onJobCreated?: (jobId: string) => void;
  onDownloadDone?: (chromePath: string) => void;
}

export function isKernelRowInstalled(k: Partial<KernelVersion> | null | undefined): boolean {
  if (!k || !(k.installed || k.status === 'installed')) return false;
  if (k.path !== undefined && !k.path) return false;
  if (k.sizeBytes !== undefined && Number(k.sizeBytes) <= 0) return false;
  return true;
}

/** 默认内核版本 159.0.8154.113 是否已就绪。 */
export function isDefaultKernelReady(
  rows: Array<Partial<KernelVersion>> | null | undefined,
  settings?: SettingsModel | Record<string, unknown> | null
): boolean {
  if (rows && rows.length > 0) {
    const hit = rows.some(
      (k) => Boolean(k && (k.version === defaultKernelVersion() || k.id === defaultKernelVersion()) && isKernelRowInstalled(k))
    );
    if (hit) return true;
  }
  if (settings && typeof settings.kernelPath === 'string' && settings.kernelPath.trim()) return true;
  return false;
}

export function jobPercent(job: Partial<KernelDownloadJob>): number {
  if (typeof job.percent === 'number' && Number.isFinite(job.percent)) {
    return Math.max(0, Math.min(100, Math.round(job.percent)));
  }
  if (job.totalBytes && Number(job.totalBytes) > 0 && job.downloadedBytes !== undefined) {
    return Math.max(0, Math.min(100, Math.round((Number(job.downloadedBytes) / Number(job.totalBytes)) * 100)));
  }
  return 0;
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw new KernelUpgradeCanceledError();
}

function isCanceledErrorMessage(msg: string): boolean {
  return /context canceled|context cancelled|canceled|已取消/i.test(msg);
}

export async function downloadDefaultKernel(
  force: boolean,
  opts: DownloadCallbacks = {}
): Promise<string> {
  const { signal, onProgress, onJobCreated, onDownloadDone } = opts;
  const activate = opts.activate ?? true;
  const startedAt = Date.now();
  let activeJobId = '';
  let cancelRequested = false;

  const requestServerCancel = async (jobId: string) => {
    if (!jobId) return;
    try {
      await api.kernelDownloadCancel(jobId);
    } catch {
      // 后端已开始落位（409）或任务已结束时无需重试，服务端仍保证不破坏旧内核。
    }
  };

  const sleep = (ms: number) =>
    new Promise<void>((resolve, reject) => {
      const onAbort = () => {
        clearTimeout(t);
        cancelRequested = true;
        void requestServerCancel(activeJobId);
        reject(new KernelUpgradeCanceledError());
      };
      const t = setTimeout(() => {
        signal?.removeEventListener('abort', onAbort);
        resolve();
      }, ms);
      if (signal?.aborted) { onAbort(); return; }
      signal?.addEventListener('abort', onAbort, { once: true });
    });

  const finishDone = (st: Partial<KernelDownloadJob>) => {
    onProgress?.(100, '安装完成');
    const path = String(st.chromePath || '');
    onDownloadDone?.(path);
    return path;
  };

  const pollJob = async (jobId: string): Promise<string> => {
    activeJobId = jobId;
    for (;;) {
      if (signal?.aborted || cancelRequested) {
        await requestServerCancel(jobId);
        throw new KernelUpgradeCanceledError();
      }
      if (Date.now() - startedAt > POLL_MAX_MS) {
        await requestServerCancel(jobId);
        throw new Error('内核下载超时（15 分钟未完成），已取消下载任务，旧内核未受影响');
      }
      const st = (await api.kernelDownloadStatus(jobId, null).catch(async (err) => {
        if (signal?.aborted || cancelRequested) {
          await requestServerCancel(jobId);
          throw new KernelUpgradeCanceledError();
        }
        throw err;
      })) as KernelDownloadJob;
      const pct = jobPercent(st);
      if (st.state === 'done') {
        return finishDone(st);
      }
      if (st.state === 'failed' || st.state === 'error') {
        const msg = st.error || '内核下载失败';
        if (cancelRequested || signal?.aborted || isCanceledErrorMessage(msg)) {
          throw new KernelUpgradeCanceledError('已取消内核升级，临时下载文件已清理，旧内核未改动');
        }
        throw new Error(msg);
      }
      const phaseText = st.state === 'verifying' || st.state === 'verify' ? '校验中'
        : st.state === 'extracting' || st.state === 'extract' || st.state === 'installing' ? '安装中'
        : '下载中';
      onProgress?.(pct, `${phaseText} · ${pct}%`);
      await sleep(POLL_MS);
    }
  };

  throwIfAborted(signal);
  onProgress?.(0, '下载中 · 0%');
  let initial: KernelDownloadJob;
  try {
    initial = (await api.kernelDownload(defaultKernelVersion(), force, null, activate)) as KernelDownloadJob;
  } catch (err) {
    if (signal?.aborted) throw new KernelUpgradeCanceledError();
    const jobId = (err as { jobId?: string } | null)?.jobId;
    if (jobId) {
      activeJobId = jobId;
      onJobCreated?.(jobId);
      return pollJob(jobId);
    }
    throw err;
  }

  activeJobId = String(initial?.jobId || '');
  if (activeJobId) onJobCreated?.(activeJobId);
  if (signal?.aborted) {
    await requestServerCancel(activeJobId);
    throw new KernelUpgradeCanceledError();
  }
  if (initial?.state === 'done') {
    return finishDone(initial);
  }
  if (!initial?.jobId) throw new Error('后端未返回下载任务 jobId');
  return pollJob(initial.jobId);
}

export interface KernelUpdateInfo {
  currentVersion: string;
  targetVersion: string;
  available: boolean;
  downloaded: boolean;
}

function isKernelUpgrade(current: string, target: string): boolean {
  const version = /^\d+(?:\.\d+){3}$/;
  if (!version.test(current) || !version.test(target)) return false;
  const from = current.split('.').map(Number);
  const to = target.split('.').map(Number);
  const index = to.findIndex((part, i) => part !== from[i]);
  return index >= 0 && to[index] > from[index];
}

/** 从 /kernel/versions 与 /settings 计算是否有内核版本更新；不触发任何内核切换。 */
export function getKernelUpdateInfo(
  kernelRows: Array<Partial<KernelVersion>> | null | undefined,
  settings?: (SettingsModel & { kernelUpdate?: Partial<KernelUpdateInfo> }) | Record<string, unknown> | null
): KernelUpdateInfo {
  const ku = (settings as { kernelUpdate?: Partial<KernelUpdateInfo> } | null | undefined)?.kernelUpdate;
  if (ku && typeof ku === 'object') {
    const currentVersion = String(ku.currentVersion || '');
    const targetVersion = String(ku.targetVersion || DEFAULT_KERNEL_VERSION);
    return {
      currentVersion,
      targetVersion,
      available: Boolean(ku.available) && targetVersion === DEFAULT_KERNEL_VERSION && isKernelUpgrade(currentVersion, targetVersion),
      downloaded: Boolean(ku.downloaded)
    };
  }
  const rows = Array.isArray(kernelRows) ? kernelRows : [];
  const currentRow = rows[0];
  const curVer = String(currentRow?.version || '');
  const hit = rows.find((k) => k && k.version === DEFAULT_KERNEL_VERSION && isKernelRowInstalled(k));
  const available = Boolean(isKernelUpgrade(curVer, DEFAULT_KERNEL_VERSION) && (hit || rows.some((k) => k.version === DEFAULT_KERNEL_VERSION && k.available)));
  return {
    currentVersion: curVer,
    targetVersion: DEFAULT_KERNEL_VERSION,
    available,
    downloaded: Boolean(hit)
  };
}

function targetPathFromRows(rows: unknown): string {
  const list = (Array.isArray(rows) ? rows : ((rows as { items?: Array<Record<string, unknown>> })?.items || [])) as Array<Record<string, unknown>>;
  const target = list.find(
    (r) => r && r.version === DEFAULT_KERNEL_VERSION && r.path && isKernelRowInstalled(r as Partial<KernelVersion>)
  );
  return target && typeof target.path === 'string' ? target.path : '';
}

export interface KernelUpgradeResult {
  closed: number;
  reopened: number;
  reopenFailed: number;
}

export interface UpgradeCallbacks {
  signal?: AbortSignal;
  onProgress?: (percent: number, note: string) => void;
  onJobCreated?: (jobId: string) => void;
  /** 新内核已下载完成并准备切换/关窗，此后不可再取消。 */
  onDownloadDone?: () => void;
}

/** 先把新内核完整下载到暂存目录（不动当前内核、不关窗口）；下载完成后才关窗、切换内核并重开。 */
export async function upgradeKernelWithRestart(opts: UpgradeCallbacks = {}): Promise<KernelUpgradeResult> {
  const report = opts.onProgress ?? (() => {});
  const signal = opts.signal;

  // 1. 下载阶段：不关闭任何运行中的窗口，后端只写入独立 .staging 目录，不改 kernelPath。
  report(1, '检查本地是否已有新版内核…');
  const rows = await api.kernelVersions();
  throwIfAborted(signal);
  const existingPath = targetPathFromRows(rows);

  let targetPath = existingPath;
  if (!existingPath) {
    targetPath = await downloadDefaultKernel(true, {
      signal,
      activate: false,
      onJobCreated: opts.onJobCreated,
      onDownloadDone: (p) => {
        opts.onDownloadDone?.();
        report(80, '新内核下载完成，准备切换…');
        targetPath = p;
      },
      onProgress: (pct, note) => report(Math.round(pct * 0.8), note)
    });
  } else {
    opts.onDownloadDone?.();
    report(80, '新版内核已在本地，准备切换…');
  }

  // 下载完成后进入替换阶段，不再接受取消。
  report(82, '检查运行中的窗口…');
  const all = await api.listWindows();
  const runningIds = (Array.isArray(all) ? all : [])
    .filter((w) => w && (w.status === 'running' || w.running === true))
    .map((w) => String(w.id));

  let closed: string[] = [];
  const reopenAll = async () => {
    const failed: string[] = [];
    for (const [i, id] of closed.entries()) {
      report(92 + Math.round(((i + 1) / Math.max(1, closed.length)) * 7), `正在重开窗口 ${i + 1}/${closed.length}…`);
      try {
        await api.openWindow(id);
      } catch {
        failed.push(id);
      }
    }
    return failed;
  };

  try {
    if (runningIds.length > 0) {
      report(84, `正在关闭 ${runningIds.length} 个运行中的窗口…`);
      let result: StopAllResult;
      try {
        result = await api.stopAllWindows(runningIds);
        if (!Array.isArray(result?.closed) || !Array.isArray(result.failed)) {
          throw new Error('未收到完整的窗口关闭结果');
        }
      } catch (err) {
        const latest: WindowModel[] | null = await api.listWindows().catch(() => null);
        if (!latest) {
          throw new Error(`${err instanceof Error ? err.message : String(err)}，无法确认关闭结果，请检查窗口状态`);
        }
        const stopped = new Set(latest.filter((w) => w.status === 'stopped' && !w.running).map((w) => w.id));
        closed = runningIds.filter((id) => stopped.has(id));
        throw err;
      }
      const stopped = new Set(result.closed);
      closed = runningIds.filter((id) => stopped.has(id));
      if (result.failed.length > 0) {
        throw new Error(`${result.failed.length} 个窗口未能正常关闭，已取消升级`);
      }
    }

    report(89, '正在启用新版内核…');
    let finalPath = targetPath || '';
    if (!finalPath) {
      const latestRows = await api.kernelVersions();
      finalPath = targetPathFromRows(latestRows);
    }
    if (!finalPath) throw new Error('新内核路径无效，已保持原内核');
    await api.saveSettings({ kernelPath: finalPath });
  } catch (err) {
    const failed = await reopenAll();
    const base = err instanceof Error ? err.message : String(err);
    if (failed.length) {
      throw new Error(`${base}，请手动重开窗口：${failed.join('、')}`);
    }
    throw new Error(`${base}（已恢复原窗口）`);
  }

  const failed = await reopenAll();
  report(100, '内核升级完成');
  return { closed: closed.length, reopened: closed.length - failed.length, reopenFailed: failed.length };
}
