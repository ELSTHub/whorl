import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ExtensionsView } from '../ExtensionsView';
import { api } from '../../lib/api';
import * as host from '../../lib/host';

const refetchLibrary = vi.fn().mockResolvedValue(undefined);
const setDeveloperMode = vi.fn().mockResolvedValue(undefined);

vi.mock('../../lib/extension-store', () => ({
  useExtensionLibrary: () => ({
    extensions: [],
    developerMode: true,
    setDeveloperMode,
    removeExtension: vi.fn(),
    refetch: refetchLibrary
  })
}));

vi.mock('../../lib/api', () => ({
  api: {
    uploadExtension: vi.fn(),
    extensions: {
      importLocal: vi.fn()
    }
  }
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

describe('导入扩展 - 本地目录', () => {
  it('桌面壳用原生目录选择结果直接调 importLocal，不走 ZIP 上传', async () => {
    vi.spyOn(host, 'pickFolder').mockResolvedValue('F:\\Extensions\\my-extension');
    (api.extensions.importLocal as unknown as ReturnType<typeof vi.fn>).mockResolvedValue({
      ok: true,
      extension: { name: 'Cometix Translate' }
    });

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={qc}>
        <ExtensionsView />
      </QueryClientProvider>
    );

    fireEvent.click(screen.getByRole('button', { name: /导入扩展/ }));
    fireEvent.click(await screen.findByRole('button', { name: '本地目录' }));
    fireEvent.click(screen.getByRole('button', { name: /选择本地文件夹/ }));

    const input = await screen.findByPlaceholderText('输入绝对路径，如 F:\\Extensions\\my-extension');
    await waitFor(() => expect(input).toHaveValue('F:\\Extensions\\my-extension'));

    fireEvent.click(screen.getByRole('button', { name: '确定' }));
    await waitFor(() => {
      expect(api.extensions.importLocal).toHaveBeenCalledWith('F:\\Extensions\\my-extension');
    });
    expect(api.uploadExtension).not.toHaveBeenCalled();
  });

  it('扩展数量与空搜索结果通过 polite LiveStatus 播报', () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={qc}>
        <ExtensionsView />
      </QueryClientProvider>
    );

    const statuses = screen.getAllByRole('status');
    expect(statuses.some((el) => el.getAttribute('aria-live') === 'polite' && el.textContent?.includes('已安装 0 个扩展'))).toBe(true);
    expect(statuses.some((el) => el.getAttribute('aria-live') === 'polite' && el.textContent?.includes('没有匹配的扩展'))).toBe(true);
  });
});
