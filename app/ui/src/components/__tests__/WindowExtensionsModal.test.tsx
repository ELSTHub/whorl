import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { WindowExtensionsModal } from '../WindowExtensionsModal';
import { api } from '../../lib/api';
import type { WindowModel } from '../../lib/types';

vi.mock('../../lib/api', () => ({
  api: {
    getWindow: vi.fn(),
    updateWindow: vi.fn(),
    getSettings: vi.fn(async () => ({ developerMode: true })),
    extensions: {
      list: vi.fn(async () => ({ items: [] })),
      openStoreBrowser: vi.fn()
    }
  }
}));

const mockedGetWindow = api.getWindow as unknown as ReturnType<typeof vi.fn>;
const mockedExtList = api.extensions.list as unknown as ReturnType<typeof vi.fn>;
const mockedOpenStoreBrowser = api.extensions.openStoreBrowser as unknown as ReturnType<typeof vi.fn>;

function wrap(win: WindowModel) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const utils = render(
    <QueryClientProvider client={qc}>
      <WindowExtensionsModal window={win} onClose={() => {}} />
    </QueryClientProvider>
  );
  return {
    ...utils,
    rerenderWindow(nextWin: WindowModel | null) {
      utils.rerender(
        <QueryClientProvider client={qc}>
          <WindowExtensionsModal window={nextWin} onClose={() => {}} />
        </QueryClientProvider>
      );
    }
  };
}

describe('WindowExtensionsModal pluginAll 开关', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockedGetWindow.mockResolvedValue({ id: 'w1', pluginAll: true, pluginId: [] });
    mockedExtList.mockResolvedValue({ items: [] });
    mockedOpenStoreBrowser.mockResolvedValue({ mode: 'window' });
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('后端仍是 pluginAll=true 时，手动取消后不会被轮询自动改回开启', async () => {
    wrap({ id: 'w1', name: '测试窗口', status: 'stopped', pluginAll: true, pluginId: [] } as WindowModel);

    const sw = await screen.findByRole('switch', { name: '全部扩展' });
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'true'));

    fireEvent.click(sw);
    expect(sw).toHaveAttribute('aria-checked', 'false');

    await act(async () => { await vi.advanceTimersByTimeAsync(6500); });
    expect(sw).toHaveAttribute('aria-checked', 'false');
  });

  it('目标窗口未运行且未打开商店时，10 秒内不额外轮询 GET /extensions', async () => {
    wrap({ id: 'w1', name: '测试窗口', status: 'stopped', running: false, pluginAll: false, pluginId: [] } as WindowModel);

    await waitFor(() => expect(mockedExtList).toHaveBeenCalledTimes(1));

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(mockedExtList).toHaveBeenCalledTimes(1);
  });

  it('目标窗口运行中或打开商店后启用 3 秒扩展库轮询', async () => {
    wrap({ id: 'w1', name: '测试窗口', status: 'stopped', running: false, pluginAll: false, pluginId: [] } as WindowModel);

    await waitFor(() => expect(mockedExtList).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole('button', { name: '商店安装' }));
    await waitFor(() => expect(mockedOpenStoreBrowser).toHaveBeenCalledTimes(1));

    await act(async () => {
      await vi.advanceTimersByTimeAsync(6_500);
    });
    expect(mockedExtList.mock.calls.length).toBeGreaterThanOrEqual(3);
  });

  it('父组件传入同 id 的新对象引用时，不重建 2 秒 getWindow 定时器', async () => {
    const setIntervalSpy = vi.spyOn(window, 'setInterval');
    const clearIntervalSpy = vi.spyOn(window, 'clearInterval');

    const { rerenderWindow } = wrap({
      id: 'w1',
      name: '测试窗口',
      status: 'running',
      running: true,
      pluginAll: false,
      pluginId: []
    } as WindowModel);

    await waitFor(() => expect(mockedExtList).toHaveBeenCalledTimes(1));
    const timerIndex = setIntervalSpy.mock.calls.findIndex((call) => call[1] === 2000);
    expect(timerIndex).toBeGreaterThanOrEqual(0);
    const modalTimerId = setIntervalSpy.mock.results[timerIndex]?.value;
    expect(setIntervalSpy.mock.calls.filter((call) => call[1] === 2000).length).toBe(1);

    // 模拟父组件每隔 1 秒刷新对象引用（同 id）
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    rerenderWindow({
      id: 'w1',
      name: '测试窗口',
      status: 'running',
      running: true,
      pluginAll: false,
      pluginId: []
    } as WindowModel);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1100);
    });

    // 2 秒定时器不应被重建或提前清理，且在 2.1 秒处正常触发 1 次
    expect(setIntervalSpy.mock.calls.filter((call) => call[1] === 2000).length).toBe(1);
    expect(clearIntervalSpy).not.toHaveBeenCalledWith(modalTimerId);
    expect(mockedGetWindow).toHaveBeenCalledTimes(1);
  });

  it('搜索输入框具备显式 aria-label，扩展行暴露 checkbox 角色与 aria-checked 状态', async () => {
    vi.useRealTimers();
    mockedGetWindow.mockResolvedValue({ id: 'w1', pluginAll: false, pluginId: ['ext-1'] });
    (api.extensions.list as unknown as ReturnType<typeof vi.fn>).mockResolvedValueOnce({
      items: [
        { id: 'ext-1', name: 'MetaMask', version: '12.0.0', description: 'Wallet', enabled: true },
        { id: 'ext-2', name: 'uBlock', version: '1.58.0', description: 'Blocker', enabled: true }
      ]
    });

    wrap({ id: 'w1', name: '测试窗口', status: 'stopped', pluginAll: false, pluginId: ['ext-1'] } as WindowModel);

    const searchInput = await screen.findByRole('textbox', { name: '搜索扩展' });
    expect(searchInput.parentElement?.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const mmRow = await screen.findByRole('checkbox', { name: /MetaMask/ });
    const ubRow = screen.getByRole('checkbox', { name: /uBlock/ });
    expect(mmRow).toHaveAttribute('aria-checked', 'true');
    expect(ubRow).toHaveAttribute('aria-checked', 'false');

    fireEvent.click(ubRow);
    expect(ubRow).toHaveAttribute('aria-checked', 'true');
  });
});
