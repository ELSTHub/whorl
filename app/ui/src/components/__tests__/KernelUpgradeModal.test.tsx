import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { KernelUpgradeModal } from '../KernelUpgradeModal';
import { api } from '../../lib/api';

vi.mock('../ui/message', () => ({
  message: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(() => 1), dismiss: vi.fn() }
}));

vi.mock('../../lib/api', () => ({
  api: {
    kernelVersions: vi.fn(),
    kernelDownload: vi.fn(),
    kernelDownloadStatus: vi.fn(),
    kernelDownloadCancel: vi.fn(),
    listWindows: vi.fn(),
    stopAllWindows: vi.fn(),
    saveSettings: vi.fn(),
    openWindow: vi.fn()
  }
}));

const mocked = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('KernelUpgradeModal 取消与延迟替换', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mocked.listWindows.mockResolvedValue([]);
    mocked.openWindow.mockResolvedValue({});
    mocked.saveSettings.mockResolvedValue({});
  });

  it('下载过程中可点击取消并二次确认，取消后清理且不切换内核', async () => {
    mocked.kernelVersions.mockResolvedValue([]);
    mocked.kernelDownload.mockResolvedValue({ jobId: 'job-ui-1', state: 'running' });
    mocked.kernelDownloadStatus.mockResolvedValue({ state: 'running', percent: 30 });
    mocked.kernelDownloadCancel.mockResolvedValue({ state: 'failed', error: 'context canceled' });

    const onClose = vi.fn();
    wrap(<KernelUpgradeModal open targetVersion="159.0.8154.113" onClose={onClose} />);
    fireEvent.click(screen.getByRole('button', { name: '立即升级' }));

    const cancelBtn = await screen.findByRole('button', { name: '取消升级' });
    expect((cancelBtn as HTMLButtonElement).disabled).toBe(false);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status.textContent).toBeTruthy();
    fireEvent.click(cancelBtn);

    expect(screen.getAllByRole('dialog')).toHaveLength(1);
    expect(screen.getAllByRole('dialog', { hidden: true })).toHaveLength(2);
    expect(screen.getByRole('dialog', { name: '确定取消本次内核升级？' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '确认取消' }));

    await waitFor(() => expect(mocked.kernelDownloadCancel).toHaveBeenCalledWith('job-ui-1'));
    expect(mocked.saveSettings).not.toHaveBeenCalled();
    expect(mocked.stopAllWindows).not.toHaveBeenCalled();
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it('下载完成后进入替换阶段时取消按钮禁用', async () => {
    mocked.kernelVersions
      .mockResolvedValueOnce([])
      .mockResolvedValue([{ version: '159.0.8154.113', installed: true, status: 'installed', path: '/k/113/chrome', sizeBytes: 100 }]);
    mocked.kernelDownload.mockResolvedValue({ jobId: 'job-ui-2', state: 'running' });
    mocked.kernelDownloadStatus.mockImplementation(async () => {
      await new Promise((r) => setTimeout(r, 10));
      return { state: 'done', percent: 100, chromePath: '/k/113/chrome' };
    });
    mocked.listWindows.mockResolvedValue([{ id: 'w-run', status: 'running' }]);
    let stopResolve!: (v: unknown) => void;
    mocked.stopAllWindows.mockImplementation(
      () => new Promise((r) => { stopResolve = r; })
    );

    wrap(<KernelUpgradeModal open targetVersion="159.0.8154.113" onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: '立即升级' }));

    const switchingBtn = await screen.findByRole('button', { name: '正在替换…' });
    expect((switchingBtn as HTMLButtonElement).disabled).toBe(true);

    stopResolve({ ok: true, closed: [], failed: [], total: 0 });
    await waitFor(() => expect(mocked.saveSettings).toHaveBeenCalledWith({ kernelPath: '/k/113/chrome' }));
  });

  it('下载失败时弹框常驻显示失败原因与设置页重试提示', async () => {
    mocked.kernelVersions.mockResolvedValue([]);
    mocked.kernelDownload.mockRejectedValue(new Error('请求超时（8s），请检查代理连通性'));

    wrap(<KernelUpgradeModal open targetVersion="159.0.8154.113" onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: '立即升级' }));

    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('请求超时'));
    expect(screen.getByRole('alert').textContent).toContain('更新代理');
    expect(screen.getByRole('button', { name: '重试升级' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '关闭' })).toBeTruthy();
  });
});
