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

function wrap(win: WindowModel) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <WindowExtensionsModal window={win} onClose={() => {}} />
    </QueryClientProvider>
  );
}

describe('WindowExtensionsModal pluginAll 开关', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockedGetWindow.mockResolvedValue({ id: 'w1', pluginAll: true, pluginId: [] });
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

  it('搜索输入框具备显式 aria-label，扩展行暴露 checkbox 角色与 aria-checked 状态', async () => {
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
