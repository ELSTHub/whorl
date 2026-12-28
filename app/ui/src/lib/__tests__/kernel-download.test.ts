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
  it('部分关闭失败时仅恢复已关闭窗口，跳过并发退出的窗口', async () => {
    vi.spyOn(api, 'listWindows').mockResolvedValue(['a', 'b', 'c'].map(id => ({ id, status: 'running' })) as never);
    vi.spyOn(api, 'stopAllWindows').mockResolvedValue({
      ok: true, closed: ['a'], failed: [{ id: 'b', error: 'busy' }], total: 2
    });
    const open = vi.spyOn(api, 'openWindow').mockResolvedValue({} as never);
    const versions = vi.spyOn(api, 'kernelVersions');
    await expect(upgradeKernelWithRestart()).rejects.toThrow('未能正常关闭');
    expect(open.mock.calls).toEqual([['a']]);
    expect(versions).not.toHaveBeenCalled();
  });

  it('关闭请求超时后重新查询，仅恢复确认停止的窗口并报告恢复失败 ID', async () => {
    vi.spyOn(api, 'listWindows')
      .mockResolvedValueOnce(['a', 'b'].map(id => ({ id, status: 'running' })) as never)
      .mockResolvedValueOnce([{ id: 'a', status: 'stopped' }, { id: 'b', status: 'running' }, { id: 'c', status: 'stopped' }] as never);
    vi.spyOn(api, 'stopAllWindows').mockRejectedValue(new Error('timeout'));
    const open = vi.spyOn(api, 'openWindow').mockRejectedValue(new Error('busy'));
    await expect(upgradeKernelWithRestart()).rejects.toThrow(/timeout.*手动重开.*a/);
    expect(open.mock.calls).toEqual([['a']]);
  });

  it('切换失败时恢复已关闭窗口并保留原始错误', async () => {
    vi.spyOn(api, 'listWindows').mockResolvedValue([{ id: 'a', status: 'running' }] as never);
    vi.spyOn(api, 'stopAllWindows').mockResolvedValue({ ok: true, closed: ['a'], failed: [], total: 1 });
    vi.spyOn(api, 'kernelVersions').mockRejectedValue(new Error('offline'));
    const open = vi.spyOn(api, 'openWindow').mockResolvedValue({} as never);
    await expect(upgradeKernelWithRestart()).rejects.toThrow('offline');
    expect(open.mock.calls).toEqual([['a']]);
  });

  it('先优雅停止全部运行窗口，切换已下载的新内核后重开这些窗口', async () => {
    const calls: string[] = [];
    vi.spyOn(api, 'listWindows').mockResolvedValue([
      { id: 'w1', status: 'running' },
      { id: 'w2', status: 'idle' },
      { id: 'w3', status: 'running' }
    ] as never);
    vi.spyOn(api, 'stopAllWindows').mockImplementation(async (ids) => {
      calls.push(`stop:${(ids || []).join(',')}`);
      return { ok: true, closed: ids || [], failed: [], total: (ids || []).length } as never;
    });
    vi.spyOn(api, 'kernelVersions').mockResolvedValue([
      { id: 'k1', version: '159.0.8154.34', installed: true, status: 'installed', path: '/k/34/chrome', sizeBytes: 100 },
      { id: 'k2', version: DEFAULT_KERNEL_VERSION, installed: true, status: 'installed', path: '/k/113/chrome', sizeBytes: 100 }
    ] as never);
    vi.spyOn(api, 'saveSettings').mockImplementation(async (p) => {
      calls.push(`save:${String(p.kernelPath)}`);
      return {} as never;
    });
    vi.spyOn(api, 'openWindow').mockImplementation(async (id) => {
      calls.push(`open:${id}`);
      return { ok: true } as never;
    });

    const res = await upgradeKernelWithRestart();

    expect(calls[0]).toBe('stop:w1,w3');
    expect(calls[1]).toBe('save:/k/113/chrome');
    expect(calls.slice(2).sort()).toEqual(['open:w1', 'open:w3']);
    expect(res).toEqual({ closed: 2, reopened: 2, reopenFailed: 0 });
  });

  it('关闭失败时不切内核也不重开', async () => {
    vi.spyOn(api, 'listWindows').mockResolvedValue([{ id: 'w1', status: 'running' }] as never);
    vi.spyOn(api, 'stopAllWindows').mockResolvedValue({ ok: true, closed: [], failed: [{ id: 'w1', error: 'timeout' }], total: 1 } as never);
    const kv = vi.spyOn(api, 'kernelVersions');
    const open = vi.spyOn(api, 'openWindow');

    await expect(upgradeKernelWithRestart()).rejects.toThrow('未能正常关闭');
    expect(kv).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
  });
});
