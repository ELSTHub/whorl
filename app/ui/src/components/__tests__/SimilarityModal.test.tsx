import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { SimilarityModal } from '../SimilarityModal';
import { message } from '../ui/message';
import { api } from '../../lib/api';
import type { SimilarityReport } from '../../lib/types';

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
    getWindowSimilarity: vi.fn(),
    regenerateWindow: vi.fn(),
    regenerate: vi.fn()
  },
  state: { mockMode: 'off', degraded: false },
  initHostConnection: vi.fn().mockResolvedValue(false)
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

function makeReport(overrides: Partial<SimilarityReport> = {}): SimilarityReport {
  return {
    totalWindows: 3,
    checkedPairs: 3,
    threshold: 0.85,
    maxSimilarity: 1,
    highRiskPairs: [
      {
        windowA: 'w1',
        windowB: 'w2',
        windowAName: '东京一号',
        windowBName: '东京二号',
        score: 1,
        sameSeed: true,
        sharedAxes: ['seed']
      },
      {
        windowA: 'w1',
        windowB: 'w3',
        windowAName: '东京一号',
        windowBName: '美西三号',
        score: 0.9,
        sameSeed: false,
        sharedAxes: ['gpu', 'screen', 'cpuMemory']
      }
    ],
    ...overrides
  };
}

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('SimilarityModal', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getWindowSimilarity.mockResolvedValue(makeReport());
    mockedApi.regenerateWindow.mockResolvedValue({ ok: true });
  });

  it('展示检查统计、窗口名、同 Seed 标签与中文共享维度，切换阈值重新请求', async () => {
    wrap(<SimilarityModal open onClose={() => {}} />);

    expect(await screen.findByText(/东京一号 ↔ 东京二号/)).toBeInTheDocument();
    expect(mockedApi.getWindowSimilarity).toHaveBeenCalledWith({ threshold: 0.85, groupId: undefined });
    expect(screen.getByText('同 Seed')).toBeInTheDocument();
    expect(screen.getByText('相同 Seed')).toBeInTheDocument();
    expect(screen.getByText('显卡 GPU')).toBeInTheDocument();
    expect(screen.getByText('屏幕分辨率')).toBeInTheDocument();
    expect(screen.getByText('CPU 与内存')).toBeInTheDocument();
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('发现 2 对高关联风险窗口');

    const pressed = screen.getByRole('button', { name: '0.85' });
    expect(pressed).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: '0.95' }));
    await waitFor(() => {
      expect(mockedApi.getWindowSimilarity).toHaveBeenLastCalledWith({ threshold: 0.95, groupId: undefined });
    });
  });

  it('展示告警阈值标签与随阈值切换的说明文字', async () => {
    wrap(<SimilarityModal open onClose={() => {}} />);

    expect(screen.getByText('告警阈值')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: '告警阈值' })).toBeInTheDocument();
    expect(
      screen.getByText('相似度 ≥ 85% 即报高风险（默认，均衡） · 同 Seed 始终报高风险')
    ).toBeInTheDocument();

    await screen.findByText(/东京一号 ↔ 东京二号/);
    await waitFor(() => expect(screen.getByRole('button', { name: '0.70' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: '0.70' }));
    expect(
      screen.getByText('相似度 ≥ 70% 即报高风险（严格，硬件特征接近也会提示） · 同 Seed 始终报高风险')
    ).toBeInTheDocument();
    expect(
      screen.queryByText('相似度 ≥ 85% 即报高风险（默认，均衡） · 同 Seed 始终报高风险')
    ).not.toBeInTheDocument();

    await waitFor(() => expect(screen.getByRole('button', { name: '0.95' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: '0.95' }));
    expect(
      screen.getByText('相似度 ≥ 95% 即报高风险（宽松，几乎全维度雷同时提示） · 同 Seed 始终报高风险')
    ).toBeInTheDocument();
  });

  it('无高风险对时展示绿色通过状态', async () => {
    mockedApi.getWindowSimilarity.mockResolvedValueOnce(
      makeReport({ highRiskPairs: [], maxSimilarity: 0.5, totalWindows: 4, checkedPairs: 6 })
    );
    wrap(<SimilarityModal open onClose={() => {}} />);
    expect(await screen.findByText(/通过：未发现高关联风险窗口对/)).toBeInTheDocument();
    expect(screen.getByText('6')).toBeInTheDocument();
    expect(screen.getByText('50%')).toBeInTheDocument();
  });

  it('点击「重随 Seed」调用重随接口并刷新报告', async () => {
    let calls = 0;
    mockedApi.getWindowSimilarity.mockImplementation(async () => {
      calls += 1;
      if (calls === 1) return makeReport();
      return makeReport({ highRiskPairs: [], maxSimilarity: 0.3 });
    });

    wrap(<SimilarityModal open onClose={() => {}} />);
    await screen.findByText(/东京一号 ↔ 东京二号/);

    const regenButtons = screen.getAllByRole('button', { name: '重随 Seed' });
    fireEvent.click(regenButtons[0]);

    await waitFor(() => expect(mockedApi.regenerateWindow).toHaveBeenCalledWith('w2'));
    expect(message.success).toHaveBeenCalled();
    expect(await screen.findByText(/通过：未发现高关联风险窗口对/)).toBeInTheDocument();
  });

  it('全局锁定返回 409 时清晰提示解锁', async () => {
    mockedApi.regenerateWindow.mockRejectedValueOnce(
      Object.assign(new Error('proxy_fingerprint_locked'), { status: 409 })
    );
    wrap(<SimilarityModal open onClose={() => {}} />);
    await screen.findByText(/东京一号 ↔ 东京二号/);

    fireEvent.click(screen.getAllByRole('button', { name: '重随 Seed' })[0]);
    expect(await screen.findByRole('alert')).toHaveTextContent('请先在系统设置中关闭锁定');
    expect(mockedApi.getWindowSimilarity).toHaveBeenCalledTimes(1);
  });
});
