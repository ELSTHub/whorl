import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { BundleModal, KernelOnboardingModal, RiskCheckModal } from '../SecondaryModals';
import { api } from '../../lib/api';
import { downloadDefaultKernel } from '../../lib/kernel-download';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
    loading: vi.fn(),
    dismiss: vi.fn()
  })
}));

vi.mock('../../lib/api', () => ({
  api: {
    riskCheck: vi.fn(),
    exportWindowBundle: vi.fn(),
    importWindowBundle: vi.fn()
  }
}));

vi.mock('../../lib/kernel-download', () => ({
  DEFAULT_KERNEL_LABEL: 'Chromium 159.0.8154.113',
  downloadDefaultKernel: vi.fn()
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;
const mockedDownload = downloadDefaultKernel as unknown as ReturnType<typeof vi.fn>;

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('SecondaryModals accessibility primitives', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it('KernelOnboardingModal exposes role="progressbar" and live status updates during download and error', async () => {
    let rejectDownload!: (err: Error) => void;
    mockedDownload.mockImplementation((_force: boolean, opts: { onProgress?: (pct: number, note: string) => void }) => {
      opts.onProgress?.(50, '正在下载');
      return new Promise((_resolve, reject) => {
        rejectDownload = reject;
      });
    });

    wrap(<KernelOnboardingModal open onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: '立即下载' }));

    const bar = await screen.findByRole('progressbar', { name: '浏览器内核下载进度' });
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '100');
    expect(bar).toHaveAttribute('aria-valuenow', '50');
    const statuses = screen.getAllByRole('status');
    expect(statuses.some((el) => el.textContent?.includes('正在下载'))).toBe(true);

    rejectDownload(new Error('下载连接超时'));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveAttribute('aria-live', 'assertive');
    expect(alert).toHaveTextContent('下载连接超时');
  });

  it('RiskCheckModal announces probe loading and completion via LiveStatus', async () => {
    let resolveProbe!: (value: unknown) => void;
    mockedApi.riskCheck.mockImplementation(() => new Promise((r) => { resolveProbe = r; }));

    const target = { id: 'w1', name: '东京主号', status: 'stopped' } as WindowModel;
    wrap(<RiskCheckModal target={target} onClose={vi.fn()} />);

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('正在探测…');

    resolveProbe({ checked: true, exitIp: '203.0.113.8', country: 'Japan', city: 'Tokyo', baseline: true });
    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent('203.0.113.8');
      expect(screen.getByRole('status')).toHaveTextContent('已记录当前出口为基线');
    });
  });

  it('BundleModal links passphrase and confirm inputs to error alert via aria-invalid and aria-describedby', () => {
    const target = { id: 'w1', name: '测试窗口', status: 'stopped' } as WindowModel;
    wrap(<BundleModal mode="export" targetWindow={target} onClose={vi.fn()} />);

    const passInput = screen.getByLabelText('设置归档加密口令');
    const confirmInput = screen.getByLabelText('确认口令');
    expect(passInput).not.toHaveAttribute('aria-invalid');
    expect(confirmInput).not.toHaveAttribute('aria-invalid');

    fireEvent.click(screen.getByRole('button', { name: '加密导出 .whorl' }));

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('加密口令至少需要 8 个字符');
    expect(passInput).toHaveAttribute('aria-invalid', 'true');
    expect(confirmInput).toHaveAttribute('aria-invalid', 'true');
    expect(passInput).toHaveAttribute('aria-describedby', alert.id);
    expect(confirmInput).toHaveAttribute('aria-describedby', alert.id);
    expect(document.activeElement).toBe(passInput);

    fireEvent.change(passInput, { target: { value: '12345678' } });
    fireEvent.change(confirmInput, { target: { value: '87654321' } });
    fireEvent.click(screen.getByRole('button', { name: '加密导出 .whorl' }));

    const mismatchAlert = screen.getByRole('alert');
    expect(mismatchAlert).toHaveTextContent('两次输入的加密口令不一致');
    expect(document.activeElement).toBe(confirmInput);
  });
});
