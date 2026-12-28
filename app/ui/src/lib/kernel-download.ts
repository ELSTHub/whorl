import { api } from './api';
import type { KernelDownloadJob, KernelVersion, SettingsModel, StopAllResult, WindowModel } from './types';

export const DEFAULT_KERNEL_VERSION = '159.0.8154.113';
export function defaultKernelVersion(): string {
  return DEFAULT_KERNEL_VERSION;
}

export const DEFAULT_KERNEL_LABEL = `aliasmode-chromium ${DEFAULT_KERNEL_VERSION}`;

const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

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
        onProgress?.(100, '安装完成');
        return;
      }
      if (st.state === 'failed' || st.state === 'error') {
        throw new Error(st.error || '内核下载失败');
      }
      const phaseText = st.state === 'verifying' || st.state === 'verify' ? '校验中'
        : st.state === 'extracting' || st.state === 'extract' || st.state === 'installing' ? '安装中'
        : '下载中';
      onProgress?.(pct, `${phaseText} · ${pct}%`);
      await sleep(POLL_MS);
    }
  };

  onProgress?.(0, '下载中 · 0%');
  let initial: KernelDownloadJob;
  try {
    initial = (await api.kernelDownload(defaultKernelVersion(), force, signal || null)) as KernelDownloadJob;
  } catch (err) {
    const jobId = (err as { jobId?: string } | null)?.jobId;
    if (jobId) {
      await pollJob(jobId);
      return;
    }
    throw err;
  }

  if (initial?.state === 'done') {
    onProgress?.(100, '安装完成');
    return;
  }
  if (!initial?.jobId) throw new Error('后端未返回下载任务 jobId');
  await pollJob(initial.jobId);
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
  // 兜底（mock 或旧后端无 kernelUpdate 字段）：当前版本低于默认版本且有可下载的新版
  const currentRow = kernelRows?.[0];
  const curVer = String(currentRow?.version || '');
  const hit = kernelRows?.some(
    (k) => k && k.version === DEFAULT_KERNEL_VERSION && isKernelRowInstalled(k)
  );
  const available = Boolean(isKernelUpgrade(curVer, DEFAULT_KERNEL_VERSION) && (hit || kernelRows?.some((k) => k.version === DEFAULT_KERNEL_VERSION && k.available)));
  return {
    currentVersion: curVer,
    targetVersion: DEFAULT_KERNEL_VERSION,
    available,
    downloaded: Boolean(hit)
  };
}

/** 用户同意后：本地已有新版直接切换 kernelPath，否则下载后由后端自动切换。 */
export async function upgradeDefaultKernel(opts: {
  onProgress?: (percent: number, note: string) => void;
} = {}): Promise<void> {
  opts.onProgress?.(10, '检查本地内核…');
  const rows = await api.kernelVersions();
  const list = (Array.isArray(rows) ? rows : ((rows as { items?: Array<Record<string, unknown>> })?.items || [])) as Array<Record<string, unknown>>;
  const target = list.find(
    (r) => r && r.version === DEFAULT_KERNEL_VERSION && r.path && (isKernelRowInstalled(r as Partial<KernelVersion>) || r.status === 'installed')
  );
  if (target && typeof target.path === 'string') {
    opts.onProgress?.(50, '正在启用新版内核…');
    await api.saveSettings({ kernelPath: target.path });
    opts.onProgress?.(100, '内核已切换');
    return;
  }
  await downloadDefaultKernel(false, { onProgress: opts.onProgress });
}

export interface KernelUpgradeResult {
  closed: number;
  reopened: number;
  reopenFailed: number;
}

/** 优雅关闭全部运行中窗口 → 升级并切换内核 → 用新内核重开原窗口。 */
export async function upgradeKernelWithRestart(opts: {
  onProgress?: (percent: number, note: string) => void;
} = {}): Promise<KernelUpgradeResult> {
  const report = opts.onProgress ?? (() => {});
  report(2, '检查运行中的窗口…');
  const all = await api.listWindows();
  const runningIds = (Array.isArray(all) ? all : [])
    .filter((w) => w && (w.status === 'running' || w.running === true))
    .map((w) => String(w.id));

  let closed: string[] = [];
  const reopenAll = async () => {
    const failed: string[] = [];
    for (const [i, id] of closed.entries()) {
      report(90 + Math.round(((i + 1) / closed.length) * 10), `正在重开窗口 ${i + 1}/${closed.length}…`);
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
      report(5, `正在关闭 ${runningIds.length} 个运行中的窗口…`);
      let result: StopAllResult;
      try {
        result = await api.stopAllWindows(runningIds);
        if (!Array.isArray(result?.closed) || !Array.isArray(result.failed)) {
          throw new Error('未收到完整的窗口关闭结果');
        }
      } catch (err) {
        // 请求中断时服务端可能已关闭部分窗口，不能盲目重开全部实例。
        const latest: WindowModel[] | null = await api.listWindows().catch(() => null);
        if (!latest) {
          throw new Error(`${err instanceof Error ? err.message : String(err)}，无法确认关闭结果，请检查窗口状态`);
        }
        const stopped = new Set(latest.filter(w => w.status === 'stopped' && !w.running).map(w => w.id));
        closed = runningIds.filter(id => stopped.has(id));
        throw err;
      }
      const stopped = new Set(result.closed);
      closed = runningIds.filter(id => stopped.has(id));
      if (result.failed.length > 0) {
        throw new Error(`${result.failed.length} 个窗口未能正常关闭，已取消升级`);
      }
    }
    await upgradeDefaultKernel({
      onProgress: (pct, note) => report(10 + Math.round(pct * 0.8), note)
    });
  } catch (err) {
    const failed = await reopenAll();
    if (failed.length) {
      throw new Error(`${err instanceof Error ? err.message : String(err)}，请手动重开窗口：${failed.join('、')}`);
    }
    throw err;
  }

  const failed = await reopenAll();
  report(100, '内核升级完成');
  return { closed: closed.length, reopened: closed.length - failed.length, reopenFailed: failed.length };
}
