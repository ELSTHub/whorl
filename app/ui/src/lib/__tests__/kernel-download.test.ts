import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { DEFAULT_KERNEL_LABEL, DEFAULT_KERNEL_VERSION, downloadDefaultKernel, isDefaultKernelReady } from '../kernel-download';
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
    expect(DEFAULT_KERNEL_LABEL).toBe('aliasmode-chromium 159.0.8154.34');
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
