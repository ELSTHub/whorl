import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { DEFAULT_KERNEL_LABEL, DEFAULT_KERNEL_VERSION, downloadDefaultKernel, getKernelUpdateInfo, isDefaultKernelReady, upgradeKernelWithRestart } from '../kernel-download';
import type { KernelVersion } from '../types';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('kernel-download 默认内核就绪判定', () => {
  it('k1 空路径占位行在前、k2 已安装 159.0.8154.34 在后时返回 true', () => {
    const rows: Array<Partial<KernelVersion>> = [
      { id: 'k1', version: DEFAULT_KERNEL_VERSION, installed: false, status: 'not_installed', path: '', sizeBytes: 0 },
      { id: 'k2', version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/opt/whorl/159/chrome', sizeBytes: 180_000_000 }
    ];
    expect(isDefaultKernelReady(rows)).toBe(true);
    expect(isDefaultKernelReady(rows, {})).toBe(true);
  });

  it('首行 installed=true 但 path 为空、次行真正安装完成时仍返回 true', () => {
    const rows: Array<Partial<KernelVersion>> = [
      { id: DEFAULT_KERNEL_VERSION, version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '', sizeBytes: 0 },
      { id: 'k2', version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: 'C:\\whorl\\chrome.exe', sizeBytes: 200_000_000 }
    ];
    expect(isDefaultKernelReady(rows)).toBe(true);
  });

  it('版本/id 匹配时通过 id === DEFAULT_KERNEL_VERSION 也可命中', () => {
    const rows: Array<Partial<KernelVersion>> = [
      { id: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/opt/chrome', sizeBytes: 10 }
    ];
    expect(isDefaultKernelReady(rows)).toBe(true);
  });

  it('无已安装行时回退 settings.kernelPath，全空则返回 false', () => {
    const rows: Array<Partial<KernelVersion>> = [
      { id: 'k1', version: DEFAULT_KERNEL_VERSION, installed: false, path: '', sizeBytes: 0 }
    ];
    expect(isDefaultKernelReady(rows, { kernelPath: '  ' })).toBe(false);
    expect(isDefaultKernelReady(rows, { kernelPath: '/custom/chrome' })).toBe(true);
    expect(isDefaultKernelReady([], { kernelPath: '/custom/chrome' })).toBe(true);
    expect(isDefaultKernelReady(null, null)).toBe(false);
  });

  it('标签常量保持稳定', () => {
    expect(DEFAULT_KERNEL_LABEL).toBe('aliasmode-chromium 159.0.8154.113');
  });
});

describe('downloadDefaultKernel 进度文案', () => {
  it('按阶段输出精简的「下载中 / 校验中 / 安装中 · N%」与「安装完成」', async () => {
    vi.useFakeTimers();
    try {
      const states = [
        { state: 'running', percent: 40 },
        { state: 'verifying', percent: 100 },
        { state: 'extracting', percent: 100 },
        { state: 'done', percent: 100 }
      ];
      vi.spyOn(api, 'kernelDownload').mockResolvedValue({ jobId: 'job-ok', state: 'running' } as never);
      vi.spyOn(api, 'kernelDownloadStatus').mockImplementation(async () => states.shift() as never);

      const notes: string[] = [];
      const promise = downloadDefaultKernel(false, { onProgress: (_pct, note) => notes.push(note) });
      for (let i = 0; i < 5; i += 1) {
        await vi.advanceTimersByTimeAsync(500);
      }
      await promise;

      expect(notes).toEqual([
        '下载中 · 0%',
        '下载中 · 40%',
        '校验中 · 100%',
        '安装中 · 100%',
        '安装完成'
      ]);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('getKernelUpdateInfo', () => {
  it.each([
    ['159.0.8154.34', true], [DEFAULT_KERNEL_VERSION, false],
    ['159.0.8154.114', false], ['160.0.0.1', false], ['unknown', false]
  ] as const)('当前 %s 时按版本数字判断升级', (currentVersion, expected) => {
    const rows = [{ version: currentVersion }, { version: DEFAULT_KERNEL_VERSION, available: true }];
    expect(getKernelUpdateInfo(rows).available).toBe(expected);
    expect(getKernelUpdateInfo(rows, { kernelUpdate: { currentVersion, available: true } }).available).toBe(expected);
  });
});

describe('upgradeKernelWithRestart', () => {
  it('下载阶段失败时不关闭任何窗口、不改 kernelPath', async () => {
    const list = vi.spyOn(api, 'listWindows').mockResolvedValue([{ id: 'a', status: 'running' }] as never);
    vi.spyOn(api, 'kernelVersions').mockResolvedValue([] as never);
    const stop = vi.spyOn(api, 'stopAllWindows');
    const save = vi.spyOn(api, 'saveSettings');
    vi.spyOn(api, 'kernelDownload').mockRejectedValue(new Error('offline'));

    await expect(upgradeKernelWithRestart()).rejects.toThrow('offline');
    expect(stop).not.toHaveBeenCalled();
    expect(save).not.toHaveBeenCalled();
    expect(list).not.toHaveBeenCalled();
  });

  it('下载中途取消：调用后端取消接口、清理并抛取消错误，不关窗口不切内核', async () => {
    vi.spyOn(api, 'kernelVersions').mockResolvedValue([] as never);
    const stop = vi.spyOn(api, 'stopAllWindows');
    const save = vi.spyOn(api, 'saveSettings');
    vi.spyOn(api, 'kernelDownload').mockResolvedValue({ jobId: 'job-cancel', state: 'running' } as never);
    vi.spyOn(api, 'kernelDownloadStatus').mockResolvedValue({ state: 'running', percent: 20 } as never);
    const cancel = vi.spyOn(api, 'kernelDownloadCancel').mockResolvedValue({} as never);
    const ctrl = new AbortController();

    const pending = upgradeKernelWithRestart({ signal: ctrl.signal });
    setTimeout(() => ctrl.abort(), 50);
    await expect(pending).rejects.toThrow(/已取消/);
    expect(cancel).toHaveBeenCalledWith('job-cancel');
    expect(stop).not.toHaveBeenCalled();
    expect(save).not.toHaveBeenCalled();
  });

  it('先完整下载新版内核到暂存目录，下载完成后才关闭窗口、切换 kernelPath 并重开窗口', async () => {
    const calls: string[] = [];
    vi.spyOn(api, 'kernelVersions')
      .mockResolvedValueOnce([] as never)
      .mockResolvedValue([
        { id: 'k2', version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/k/113/chrome', sizeBytes: 100 }
      ] as never);
    vi.spyOn(api, 'kernelDownload').mockImplementation(async () => {
      calls.push('download');
      return { jobId: 'job-1', state: 'running' } as never;
    });
    vi.spyOn(api, 'kernelDownloadStatus').mockImplementation(async () => {
      calls.push('poll');
      return { state: 'done', percent: 100, chromePath: '/k/113/chrome' } as never;
    });
    vi.spyOn(api, 'listWindows').mockResolvedValue([
      { id: 'w1', status: 'running' },
      { id: 'w2', status: 'idle' }
    ] as never);
    vi.spyOn(api, 'stopAllWindows').mockImplementation(async (ids) => {
      calls.push(`stop:${(ids || []).join(',')}`);
      return { ok: true, closed: ids || [], failed: [], total: (ids || []).length } as never;
    });
    vi.spyOn(api, 'saveSettings').mockImplementation(async (p) => {
      calls.push(`save:${String(p.kernelPath)}`);
      return {} as never;
    });
    vi.spyOn(api, 'openWindow').mockImplementation(async (id) => {
      calls.push(`open:${id}`);
      return { ok: true } as never;
    });

    const res = await upgradeKernelWithRestart();

    expect(calls[0]).toBe('download');
    expect(calls).toContain('poll');
    const stopIdx = calls.indexOf('stop:w1');
    const saveIdx = calls.indexOf('save:/k/113/chrome');
    expect(stopIdx).toBeGreaterThan(calls.indexOf('poll'));
    expect(saveIdx).toBeGreaterThan(stopIdx);
    expect(calls.slice(saveIdx + 1).sort()).toEqual(['open:w1']);
    expect(res).toEqual({ closed: 1, reopened: 1, reopenFailed: 0 });
  });

  it('下载完成后 signal abort 不会中断内核替换，会正常切换并重开窗口', async () => {
    vi.spyOn(api, 'kernelVersions')
      .mockResolvedValueOnce([] as never)
      .mockResolvedValue([{ version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/k/113/chrome', sizeBytes: 100 }] as never);
    const ctrl = new AbortController();
    vi.spyOn(api, 'kernelDownload').mockResolvedValue({ jobId: 'j', state: 'running' } as never);
    vi.spyOn(api, 'kernelDownloadStatus').mockImplementation(async () => {
      return { state: 'done', percent: 100, chromePath: '/k/113/chrome' } as never;
    });
    const onDone = vi.fn(() => ctrl.abort());
    vi.spyOn(api, 'listWindows').mockResolvedValue([{ id: 'a', status: 'running' }] as never);
    vi.spyOn(api, 'stopAllWindows').mockResolvedValue({ ok: true, closed: ['a'], failed: [], total: 1 });
    const open = vi.spyOn(api, 'openWindow').mockResolvedValue({} as never);
    vi.spyOn(api, 'saveSettings').mockResolvedValue({} as never);

    await expect(upgradeKernelWithRestart({ signal: ctrl.signal, onDownloadDone: onDone })).resolves.toMatchObject({ reopened: 1 });
    expect(open).toHaveBeenCalledWith('a');
  });

  it('本地已有新版内核时，关闭失败仅恢复已关闭窗口且不切换', async () => {
    vi.spyOn(api, 'listWindows').mockResolvedValue(['a', 'b'].map((id) => ({ id, status: 'running' })) as never);
    vi.spyOn(api, 'kernelVersions').mockResolvedValue([
      { version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/k/113/chrome', sizeBytes: 100 }
    ] as never);
    vi.spyOn(api, 'stopAllWindows').mockResolvedValue({ ok: true, closed: ['a'], failed: [{ id: 'b', error: 'busy' }], total: 2 });
    const open = vi.spyOn(api, 'openWindow').mockResolvedValue({} as never);
    const save = vi.spyOn(api, 'saveSettings');
    await expect(upgradeKernelWithRestart()).rejects.toThrow('未能正常关闭');
    expect(open.mock.calls).toEqual([['a']]);
    expect(save).not.toHaveBeenCalled();
  });
});
