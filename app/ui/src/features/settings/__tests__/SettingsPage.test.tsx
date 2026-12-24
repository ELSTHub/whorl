import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { api, state as apiState, setMockMode } from '../../../lib/api';
import { setTheme } from '../../../lib/theme';
import { clearAllToasts, toast } from '../../../components/ui';
import * as ToastModule from '../../../components/ui/Toast';
import { SettingsPage } from '../SettingsPage';

const TEST_KEY = 'test_api_key_0123456789abcdef';

function renderPage(initialTab?: 'general' | 'connection' | 'storage' | 'updates'): HTMLElement {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0, staleTime: 0 }, mutations: { retry: 0 } }
  });
  const view = render(
    <QueryClientProvider client={client}>
      <SettingsPage initialTab={initialTab} />
    </QueryClientProvider>
  );
  return view.container;
}

describe('SettingsPage (whorl_1)', () => {
  beforeEach(() => {
    localStorage.clear();
    clearAllToasts();
    setMockMode('off');
    setTheme('light');
    apiState.baseUrl = 'http://127.0.0.1:52800';
    apiState.apiKey = TEST_KEY;
    apiState.degraded = false;

    vi.spyOn(api, 'getSettings').mockResolvedValue({
      home: '/srv/whorl',
      cacheDir: '',
      cleanCycle: 7,
      autoStart: false,
      shortcut: 'Ctrl+Shift+O',
      diskLimit: 40,
      memoryLimit: 3072,
      language: 'zh-CN',
      ipCheckService: 'https://ip-api.com/json'
    } as Record<string, unknown>);
    vi.spyOn(api, 'health').mockResolvedValue({ status: 'ok', version: '0.1.0' });
    vi.spyOn(api, 'kernelVersions').mockResolvedValue([
      { id: 'k1', version: '159.0.8154.34', coreType: 'chrome', status: 'installed', installed: true, available: false, path: '/opt/whorl/chrome' }
    ]);
    vi.spyOn(api, 'updatesCheck').mockResolvedValue({
      items: [], total: 0, updatable: 0, channel: 'local', checkedAt: Date.now()
    });
    vi.spyOn(api, 'saveSettings').mockImplementation(async (p) => ({ ...p }));
  });

  afterEach(() => {
    cleanup();
    delete (window as unknown as { __TAURI__?: unknown }).__TAURI__;
    clearAllToasts();
    setTheme('light');
    setMockMode('auto');
    apiState.degraded = false;
  });

  it('1:1 渲染左 3 列锚点导航与右 9 列 4 张分区卡片', async () => {
    renderPage();
    expect(screen.getByRole('heading', { name: '系统设置', level: 1 })).toBeTruthy();
    expect(screen.getByText('全局运行偏好、数据目录与本地服务接口')).toBeTruthy();

    const nav = screen.getByRole('complementary', { name: '设置分类' });
    for (const label of ['常规与窗口', '数据与存储', '本地接口与端口', '内核与更新']) {
      expect(within(nav).getByRole('button', { name: label })).toBeTruthy();
    }

    expect(screen.getByRole('heading', { name: '常规与窗口行为' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: '数据与存储路径' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: '本地服务接口与端口' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: '内核与版本更新' })).toBeTruthy();

    const dirInput = screen.getByLabelText('环境配置与缓存根目录') as HTMLInputElement;
    await waitFor(() => expect(dirInput.value).toBe('/srv/whorl/profiles'));
    expect(await screen.findByText('Chromium 159.0.8154.34')).toBeTruthy();
    expect(screen.getByText('当前版本 Web 模式')).toBeTruthy();

    fireEvent.click(within(nav).getByRole('button', { name: '本地接口与端口' }));
    expect(within(nav).getByRole('button', { name: '本地接口与端口' }).getAttribute('aria-current')).toBe('location');
  });

  it('主题外观切换浅色/深色/跟随系统即时写入根节点与 localStorage', () => {
    renderPage();
    const select = screen.getByLabelText('主题外观') as HTMLSelectElement;
    expect(select.value).toBe('light');

    fireEvent.change(select, { target: { value: 'dark' } });
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(localStorage.getItem('whorl.theme')).toBe('dark');

    fireEvent.change(select, { target: { value: 'system' } });
    expect(document.documentElement.dataset.theme).toBe('system');
    expect(localStorage.getItem('whorl.theme')).toBe('system');

    fireEvent.change(select, { target: { value: 'light' } });
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(localStorage.getItem('whorl.theme')).toBe('light');
  });

  it('从 state.baseUrl 解析监听地址/端口，保存时回写 setBaseUrl 与 api.saveSettings', async () => {
    renderPage();
    const hostInput = screen.getByLabelText('监听地址') as HTMLInputElement;
    const portInput = screen.getByLabelText('服务端口') as HTMLInputElement;
    expect(hostInput.value).toBe('127.0.0.1');
    expect(portInput.value).toBe('52800');

    fireEvent.change(hostInput, { target: { value: '192.0.2.10' } });
    fireEvent.change(portInput, { target: { value: '53888' } });
    await waitFor(() => expect(screen.getByRole('switch', { name: '自动清理临时缓存' }).getAttribute('aria-checked')).toBe('true'));
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }));

    await waitFor(() => {
      expect(apiState.baseUrl).toBe('http://192.0.2.10:53888');
    });
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://192.0.2.10:53888');
    expect(api.saveSettings).toHaveBeenCalledTimes(1);
    expect(vi.mocked(api.saveSettings).mock.calls[0][0]).toMatchObject({ cleanCycle: 7, autoStart: false });
  });

  it('端口非法或后端拒绝保存时弹出错误提示，不静默成功', async () => {
    const errSpy = vi.spyOn(ToastModule, 'toast');
    renderPage();

    const portInput = screen.getByLabelText('服务端口') as HTMLInputElement;
    fireEvent.change(portInput, { target: { value: '99999' } });
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    expect(errSpy).toHaveBeenCalledWith('保存失败', expect.objectContaining({ type: 'error' }));
    expect(api.saveSettings).not.toHaveBeenCalled();

    fireEvent.change(portInput, { target: { value: '52800' } });
    vi.mocked(api.saveSettings).mockRejectedValueOnce(new Error('HTTP 500 拒绝写入'));
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    await waitFor(() => {
      expect(errSpy).toHaveBeenCalledWith('设置保存失败', expect.objectContaining({ desc: 'HTTP 500 拒绝写入' }));
    });
  });

  it('数据模式三档切换调用 setMockMode 并更新连接状态胶囊', async () => {
    renderPage();
    const group = screen.getByRole('group', { name: '数据模式' });
    const badge = screen.getByTestId('api-status-badge');

    fireEvent.click(within(group).getByRole('button', { name: '离线演示' }));
    expect(apiState.mockMode).toBe('on');
    expect(badge.textContent).toContain('离线演示');

    fireEvent.click(within(group).getByRole('button', { name: '只连后端' }));
    expect(apiState.mockMode).toBe('off');

    fireEvent.click(within(group).getByRole('button', { name: '自动回落' }));
    expect(apiState.mockMode).toBe('auto');
    await waitFor(() => {
      expect(badge.textContent).toContain('监听中');
    });
  });

  it('点击「检查更新」真实调用 api.updatesCheck', async () => {
    renderPage();
    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    await waitFor(() => {
      expect(api.updatesCheck).toHaveBeenCalledTimes(1);
    });
  });

  it('接口访问令牌支持打码、显隐切换与复制到剪贴板', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    renderPage();
    const keyInput = screen.getByLabelText('接口访问令牌') as HTMLInputElement;
    expect(keyInput.type).toBe('password');
    expect(keyInput.value).toBe(TEST_KEY);

    fireEvent.click(screen.getByRole('button', { name: '显示令牌' }));
    expect(keyInput.type).toBe('text');

    fireEvent.click(screen.getByRole('button', { name: '隐藏令牌' }));
    expect(keyInput.type).toBe('password');

    fireEvent.click(screen.getByRole('button', { name: '复制令牌' }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(TEST_KEY);
    });
  });

  it('内核未安装时支持一键下载轮询，且组件卸载后不再触发后续轮询', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: false });
    try {
      vi.mocked(api.kernelVersions).mockResolvedValue([
        { id: 'k1', version: '159.0.8154.34', coreType: 'chrome', status: 'available', installed: false, available: true } as never
      ]);
      vi.spyOn(api, 'kernelDownload').mockResolvedValue({ jobId: 'job-1', state: 'queued' } as never);
      const stSpy = vi.spyOn(api, 'kernelDownloadStatus').mockResolvedValue({ jobId: 'job-1', state: 'running', percent: 42 } as never);

      const view = render(
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <SettingsPage />
        </QueryClientProvider>
      );

      await act(async () => {
        await vi.advanceTimersByTimeAsync(10);
      });
      const btn = screen.getByRole('button', { name: /一键下载内核/ });
      fireEvent.click(btn);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5);
      });
      expect(stSpy).toHaveBeenCalledTimes(1);

      view.unmount();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(stSpy).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('默认无头模式开关从后端回显，切换后保存写入 settings.headless', async () => {
    vi.mocked(api.getSettings).mockResolvedValue({
      home: '/srv/whorl',
      cacheDir: '',
      cleanCycle: 0,
      autoStart: false,
      headless: false,
      shortcut: 'Ctrl+Shift+O'
    } as Record<string, unknown>);
    renderPage();

    const toggle = await waitFor(() => {
      const el = screen.getByRole('switch', { name: '默认无头模式' });
      expect(el.getAttribute('aria-checked')).toBe('false');
      return el;
    });

    fireEvent.click(toggle);
    expect(screen.getByRole('switch', { name: '默认无头模式' }).getAttribute('aria-checked')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: '保存设置' }));

    await waitFor(() => expect(api.saveSettings).toHaveBeenCalledTimes(1));
    expect(vi.mocked(api.saveSettings).mock.calls[0][0]).toMatchObject({ headless: true });
  });

  it('「恢复默认」重置未保存表单并回到浅色主题', () => {
    renderPage();
    const themeSelect = screen.getByLabelText('主题外观') as HTMLSelectElement;
    fireEvent.change(themeSelect, { target: { value: 'dark' } });
    expect(document.documentElement.classList.contains('dark')).toBe(true);

    const portInput = screen.getByLabelText('服务端口') as HTMLInputElement;
    fireEvent.change(portInput, { target: { value: '54000' } });

    fireEvent.click(screen.getByRole('button', { name: '恢复默认' }));
    expect(themeSelect.value).toBe('light');
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(portInput.value).toBe('52800');
    expect(api.saveSettings).not.toHaveBeenCalled();
  });

  it('开发模式下设置页不显示版本号，只展示开发模式内容', async () => {
    (window as unknown as { __TAURI__?: unknown }).__TAURI__ = {
      core: {
        invoke: vi.fn(async (cmd: string) => {
          if (cmd === 'host_versions') return { app: '0.1.0', shell: 'tauri', dev: true };
          if (cmd === 'ui_config') return { shell: 'tauri', minimizeToTray: true, autoUpdate: true };
          return null;
        })
      }
    };
    renderPage();
    const label = await screen.findByTestId('app-version-label');
    await waitFor(() => expect(label.textContent).toContain('开发模式'));
    expect(label.textContent).not.toContain('0.1.0');
    const badge = screen.getByTestId('app-update-badge');
    expect(badge.textContent).toBe('开发模式');
    const toggle = screen.getByRole('switch', { name: '自动更新桌面客户端' });
    expect(toggle.getAttribute('aria-checked')).toBe('false');
    expect((toggle as HTMLButtonElement).disabled).toBe(true);
  });

  it('正式版设置页显示 tag 版本号，自动更新开关切换后即时持久化到桌面壳', async () => {
    const invokeMock = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'host_versions') return { app: '0.2.0-20261225.abcdef0', shell: 'tauri', dev: false };
      if (cmd === 'ui_config') return { shell: 'tauri', minimizeToTray: true, autoUpdate: false };
      if (cmd === 'set_ui_config') return { shell: 'tauri', autoUpdate: (args?.patch as Record<string, unknown>)?.autoUpdate };
      if (cmd === 'check_update') return { available: false, dev: false, reason: 'up_to_date' };
      return null;
    });
    (window as unknown as { __TAURI__?: unknown }).__TAURI__ = { core: { invoke: invokeMock } };
    renderPage();

    const label = await screen.findByTestId('app-version-label');
    await waitFor(() => expect(label.textContent).toBe('当前版本 v0.2.0-20261225.abcdef0'));

    const toggle = await waitFor(() => {
      const el = screen.getByRole('switch', { name: '自动更新桌面客户端' });
      expect((el as HTMLButtonElement).disabled).toBe(false);
      return el;
    });
    expect(toggle.getAttribute('aria-checked')).toBe('false');
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle.getAttribute('aria-checked')).toBe('true'));
    expect(invokeMock).toHaveBeenCalledWith('set_ui_config', { patch: { autoUpdate: true } });

    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === 'check_update')).toBe(true));
  });

  it('正式版发现新版本后可点击「下载并更新」调用 install_update', async () => {
    const invokeMock = vi.fn(async (cmd: string) => {
      if (cmd === 'host_versions') return { app: '0.2.0', shell: 'tauri', dev: false };
      if (cmd === 'ui_config') return { shell: 'tauri', minimizeToTray: true, autoUpdate: true };
      if (cmd === 'check_update') return { available: true, dev: false, version: '0.3.0', currentVersion: '0.2.0' };
      if (cmd === 'install_update') return { available: false, dev: false, reason: 'up_to_date' };
      return null;
    });
    (window as unknown as { __TAURI__?: unknown }).__TAURI__ = { core: { invoke: invokeMock } };
    renderPage();

    await waitFor(() => expect(screen.getByTestId('app-version-label').textContent).toBe('当前版本 v0.2.0'));
    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));

    const installBtn = await screen.findByRole('button', { name: /下载并更新/ });
    expect(installBtn.textContent).toContain('v0.3.0');
    fireEvent.click(installBtn);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('install_update'));
  });
});
