import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ExtensionsView } from '../ExtensionsView';
import { api } from '../../lib/api';
import * as host from '../../lib/host';

const refetchLibrary = vi.fn().mockResolvedValue(undefined);
const setDeveloperMode = vi.fn().mockResolvedValue(undefined);
let mockedExtensions: Array<{
  id: string;
  name: string;
  version: string;
  manifestVersion?: number;
  sizeBytes?: number;
  description?: string;
}> = [];

vi.mock('../../lib/extension-store', () => ({
  useExtensionLibrary: () => ({
    extensions: mockedExtensions,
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
  mockedExtensions = [];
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

  it('无障碍标题层级：h1 视图标题下扩展卡片使用 h2，不跳级到 h3', () => {
    mockedExtensions = [
      { id: 'ext_1', name: 'uBlock Origin', version: '1.60.0', manifestVersion: 3, sizeBytes: 1024, description: 'Ad blocker' }
    ];

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { container } = render(
      <QueryClientProvider client={qc}>
        <ExtensionsView />
      </QueryClientProvider>
    );

    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 1, name: '扩展管理' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'uBlock Origin' })).toBeInTheDocument();
    expect(container.querySelectorAll('h3')).toHaveLength(0);
  });

  it('搜索框和空状态提供可访问名称及播报', () => {
    mockedExtensions = [];
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(<QueryClientProvider client={qc}><ExtensionsView /></QueryClientProvider>);
    const searchInput = screen.getByRole('textbox', { name: '搜索名称或描述' });
    expect(searchInput).toBeInTheDocument();
    const icon = searchInput.parentElement?.querySelector('svg');
    expect(icon).toHaveAttribute('aria-hidden', 'true');
    const statuses = screen.getAllByRole('status');
    expect(statuses.some((el) => el.getAttribute('aria-live') === 'polite' && el.textContent?.includes('已安装 0 个扩展'))).toBe(true);
    expect(statuses.some((el) => el.getAttribute('aria-live') === 'polite' && el.textContent?.includes('没有匹配的扩展'))).toBe(true);
  });
});
