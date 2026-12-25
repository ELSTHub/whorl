import { api } from './api';
import type { KernelDownloadJob, KernelVersion, SettingsModel } from './types';

export const DEFAULT_KERNEL_VERSION = '159.0.8154.34';
export const DEFAULT_KERNEL_LABEL = `aliasmode-chromium ${DEFAULT_KERNEL_VERSION}`;

const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

export function isKernelRowInstalled(k: Partial<KernelVersion> | null | undefined): boolean {
  if (!k || !(k.installed || k.status === 'installed')) return false;
  if (k.path !== undefined && !k.path) return false;
  if (k.sizeBytes !== undefined && Number(k.sizeBytes) <= 0) return false;
  return true;
}

/** 默认 aliasmode-chromium 159.0.8154.34 是否已就绪（结合 kernelVersions 与 settings.kernelPath）。 */
export function isDefaultKernelReady(
  rows: Array<Partial<KernelVersion>> | null | undefined,
  settings?: SettingsModel | Record<string, unknown> | null
): boolean {
  if (rows && rows.length > 0) {
    const exact = rows.find((k) => k && (k.version === DEFAULT_KERNEL_VERSION || k.id === DEFAULT_KERNEL_VERSION));
    if (exact) return isKernelRowInstalled(exact);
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

export async function downloadDefaultKernel(
  force: boolean,
  opts: {
    signal?: AbortSignal;
    onProgress?: (percent: number, note: string) => void;
  } = {}
): Promise<void> {
  const { signal, onProgress } = opts;
  const startedAt = Date.now();
  const sleep = (ms: number) =>
    new Promise<void>((resolve, reject) => {
      const t = setTimeout(() => {
        signal?.removeEventListener('abort', onAbort);
        resolve();
      }, ms);
      const onAbort = () => {
        clearTimeout(t);
        reject(new DOMException('Aborted', 'AbortError'));
      };
      if (signal?.aborted) { onAbort(); return; }
      signal?.addEventListener('abort', onAbort, { once: true });
    });

  const pollJob = async (jobId: string): Promise<void> => {
    for (;;) {
      if (signal?.aborted) throw new DOMException('Aborted', 'AbortError');
      if (Date.now() - startedAt > POLL_MAX_MS) throw new Error('内核下载超时（15 分钟未完成）');
      const st = (await api.kernelDownloadStatus(jobId, signal || null)) as KernelDownloadJob;
      const pct = jobPercent(st);
      if (st.state === 'done') {
        onProgress?.(100, '下载并校验完成');
        return;
      }
      if (st.state === 'failed' || st.state === 'error') {
        throw new Error(st.error || '内核下载失败');
      }
      const phaseText = st.state === 'verifying' || st.state === 'verify' ? 'SHA256 校验中'
        : st.state === 'extracting' || st.state === 'extract' || st.state === 'installing' ? '解压安装中'
        : '下载内核包中';
      onProgress?.(pct, `${phaseText} · ${pct}%`);
      await sleep(POLL_MS);
    }
  };

  onProgress?.(0, '正在提交内核下载任务…');
  let initial: KernelDownloadJob;
  try {
    initial = (await api.kernelDownload(DEFAULT_KERNEL_VERSION, force, signal || null)) as KernelDownloadJob;
  } catch (err) {
    const jobId = (err as { jobId?: string } | null)?.jobId;
    if (jobId) {
      await pollJob(jobId);
      return;
    }
    throw err;
  }

  if (initial?.state === 'done') {
    onProgress?.(100, '下载并校验完成');
    return;
  }
  if (!initial?.jobId) throw new Error('后端未返回下载任务 jobId');
  await pollJob(initial.jobId);
}
