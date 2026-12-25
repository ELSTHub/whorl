import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { SettingsView, GITHUB_RELEASES_URL } from '../SettingsView';
import { api } from '../../lib/api';
import * as host from '../../lib/host';

vi.mock('sonner', () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), loading: vi.fn() }),
  Toaster: () => null
}));

vi.mock('../../lib/api', () => ({
  api: {
    listWindows: vi.fn(),
    kernelVersions: vi.fn(),
    getSettings: vi.fn(),
    saveSettings: vi.fn(),
    kernelDownload: vi.fn(),
    kernelDownloadStatus: vi.fn(),
    kernelIntegrity: vi.fn(),
    stopAllWindows: vi.fn()
  },
  initHostConnection: vi.fn().mockResolvedValue(false),
  state: { mockMode: 'off', degraded: false }
}));

vi.mock('../../lib/host', () => ({
  getHostVersions: vi.fn(),
  getUiConfig: vi.fn(),
  setUiConfig: vi.fn(),
  checkUpdate: vi.fn(),
  installUpdate: vi.fn(),
  onUpdateAvailable: vi.fn(() => () => {}),
  onUpdateProgress: vi.fn(() => () => {}),
  openDataDir: vi.fn().mockResolvedValue(true),
  openExternalUrl: vi.fn().mockResolvedValue(true)
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;
const mockedHost = host as unknown as Record<string, ReturnType<typeof vi.fn>>;

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('SettingsView 真实接线', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.kernelVersions.mockResolvedValue([
      { id: 'k159', version: '159.0.8154.34', coreType: 'chrome', status: 'installed', installed: true, path: '/opt/whorl/chrome', sizeBytes: 180000000 }
    ]);
    mockedApi.getSettings.mockResolvedValue({ headless: false });
    mockedApi.saveSettings.mockResolvedValue({ headless: true });
    mockedApi.stopAllWindows.mockResolvedValue({ ok: true });
    mockedHost.getUiConfig.mockResolvedValue({ minimizeToTray: true, autoUpdate: true, updaterProxy: null });
    mockedHost.setUiConfig.mockResolvedValue({ ok: true });
    mockedHost.openExternalUrl.mockResolvedValue(true);
  });

  it('严格只渲染 3 张卡片且不包含任何 Demo 调试按钮', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261225.abc1234', dev: false, shell: 'tauri' });
    const { container } = wrap(<SettingsView onBack={() => {}} />);
    await screen.findByText('v0.1.0');
    const cards = container.querySelectorAll('section.v01-card');
    expect(cards.length).toBe(3);
    expect(screen.queryByText('模拟失败')).toBeNull();
    expect(screen.queryByText(/Demo 边界场景/)).toBeNull();
    expect(screen.queryByText('模拟后端未响应横幅')).toBeNull();
  });

  it('开发模式隐匿版本号并显示「开发模式」', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: '0.1.0', dev: true, shell: 'tauri' });
    wrap(<SettingsView />);
    expect(await screen.findByText('开发模式')).toBeInTheDocument();
    expect(screen.queryByText('0.1.0')).toBeNull();
  });

  it('运行中窗口拦截下载更新：先弹 UpdateGuardModal，确认后 stopAllWindows 再 installUpdate', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222', body: 'release notes' });
    mockedHost.installUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222' });
    mockedApi.listWindows.mockResolvedValue([
      { id: 'w1', name: '运行中窗口', status: 'running', running: true }
    ]);

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    await screen.findByText('下载并更新');

    fireEvent.click(screen.getByRole('button', { name: '下载并更新' }));
    expect(mockedHost.installUpdate).not.toHaveBeenCalled();
    expect(await screen.findByRole('dialog', { name: '安装更新前确认' })).toHaveTextContent('有 1 个浏览器窗口正在运行');

    fireEvent.click(screen.getByRole('button', { name: '关闭窗口并更新' }));
    await waitFor(() => expect(mockedHost.installUpdate).toHaveBeenCalledTimes(1));
    expect(mockedApi.stopAllWindows).toHaveBeenCalledTimes(1);
    expect(mockedApi.stopAllWindows.mock.invocationCallOrder[0]).toBeLessThan(mockedHost.installUpdate.mock.invocationCallOrder[0]);
  });

  it('检查更新失败时显示错误并可通过 openExternalUrl 打开 GitHub Releases 手动下载', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: false, error: '连接 GitHub Releases 超时' });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    const manualBtn = await screen.findByRole('button', { name: /前往 GitHub Releases 手动下载/ });
    expect(screen.getByText('连接 GitHub Releases 超时')).toBeInTheDocument();
    fireEvent.click(manualBtn);
    expect(mockedHost.openExternalUrl).toHaveBeenCalledWith(GITHUB_RELEASES_URL);
  });

  it('checkUpdate 返回 { available: false, reason: "check_failed: timeout" } 时显示错误与手动下载按钮', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: false, dev: false, reason: 'check_failed: timeout' });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    const manualBtn = await screen.findByRole('button', { name: /前往 GitHub Releases 手动下载/ });
    expect(screen.getByText(/check_failed: timeout/).textContent).not.toContain('当前已是最新版本');
    expect(screen.queryByText('当前已是最新版本')).toBeNull();
    fireEvent.click(manualBtn);
    expect(mockedHost.openExternalUrl).toHaveBeenCalledWith(GITHUB_RELEASES_URL);
  });

  it('installUpdate 返回下载失败 reason 时显示错误，返回 restarting 时不报错', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222' });
    mockedApi.listWindows.mockResolvedValue([]);

    mockedHost.installUpdate.mockResolvedValueOnce({ available: true, reason: '下载更新包失败: timeout', body: '下载更新包失败: timeout' });
    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    fireEvent.click(await screen.findByRole('button', { name: '下载并更新' }));

    await screen.findByText('下载更新包失败: timeout');
    expect(screen.getByRole('button', { name: /前往 GitHub Releases 手动下载/ })).toBeInTheDocument();

    cleanup();
    mockedHost.installUpdate.mockReset();
    mockedHost.installUpdate.mockResolvedValueOnce({ available: false, reason: 'restarting' });
    const { toast } = await import('sonner');
    (toast.success as ReturnType<typeof vi.fn>).mockClear();

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    fireEvent.click(await screen.findByRole('button', { name: '下载并更新' }));

    await waitFor(() => expect(mockedHost.installUpdate).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('更新流程已启动', expect.anything()));
    expect(screen.queryByRole('button', { name: /前往 GitHub Releases 手动下载/ })).toBeNull();
    expect(screen.queryByText('下载更新包失败: timeout')).toBeNull();
  });
});
