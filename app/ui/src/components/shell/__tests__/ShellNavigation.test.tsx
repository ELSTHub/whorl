import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../../App';
import { FloatingDock, DOCK_ITEMS } from '../FloatingDock';
import { KernelOnboardingModal } from '../KernelOnboardingModal';
import { Titlebar } from '../Titlebar';
import { TooltipProvider } from '../../ui/Tooltip';
import { WindowFormDrawerProvider, useWindowFormDrawer } from '../../../lib/router';
import { api, state } from '../../../lib/api';
import { queryClient } from '../../../queries/client';
import type { GroupModel, KernelVersion, WindowModel } from '../../../lib/types';

const HIDDEN_LABELS = ['代理中心', '网络设置', '扩展市场', '内核'];

const FIXTURE_WINDOWS: WindowModel[] = [
  { id: 'w1', seq: 1, name: 'Env-Alpha', status: 'stopped', groupId: 'g1', proxy: { id: 'p1', protocol: 'socks5', host: '127.0.0.1', port: 1080 } } as WindowModel
];
const FIXTURE_GROUPS: GroupModel[] = [{ id: 'g1', name: '默认分组', count: 1 }];

beforeEach(() => {
  window.history.replaceState(null, '', 'http://localhost:5173/#/windows');
  window.scrollTo = vi.fn();
  sessionStorage.setItem('whorl.kernelOnboardingDismissed', '1');
  queryClient.clear();
  vi.spyOn(api, 'listWindows').mockResolvedValue(FIXTURE_WINDOWS);
  vi.spyOn(api, 'listGroups').mockResolvedValue(FIXTURE_GROUPS);
  vi.spyOn(api, 'listProxies').mockResolvedValue([]);
  vi.spyOn(api, 'health').mockResolvedValue({ status: 'ok', version: '0.1.0' } as Awaited<ReturnType<typeof api.health>>);
  vi.spyOn(api, 'kernelVersions').mockResolvedValue([]);
});

afterEach(() => {
  cleanup();
  queryClient.clear();
});

describe('Shell 导航与路由收口', () => {
  it('Dock 只包含窗口管理与新建窗口，不包含系统设置及未开放页面入口', () => {
    expect(DOCK_ITEMS.map((i) => i.label)).toEqual(['窗口管理']);
    render(<FloatingDock currentPath="/windows" />);

    const nav = screen.getByRole('navigation', { name: '底部悬浮导航栏' });
    const links = within(nav).getAllByRole('link');
    expect(links.map((a) => a.textContent)).toEqual(['窗口管理']);
    expect(within(nav).getByRole('link', { name: '窗口管理' })).toHaveAttribute('href', '#/windows');
    expect(within(nav).queryByRole('link', { name: '系统设置' })).not.toBeInTheDocument();
    expect(nav.querySelector('a[href="#/settings"]')).toBeNull();
    expect(within(nav).getByRole('button', { name: '新建窗口' })).toBeInTheDocument();

    for (const label of [...HIDDEN_LABELS, '系统设置']) {
      expect(within(nav).queryByText(label)).not.toBeInTheDocument();
      expect(nav.innerHTML).not.toContain(label);
    }
    expect(nav.querySelector('a[href="#/proxies"]')).toBeNull();
    expect(nav.querySelector('a[href="#/network"]')).toBeNull();
    expect(nav.querySelector('a[href="#/extensions"]')).toBeNull();
    expect(nav.querySelector('a[href="#/kernel"]')).toBeNull();
  });

  it('窗口管理高亮仅限 / 与 /windows，编辑与新建页不双高亮；新建按钮在配置页高亮', () => {
    const { rerender } = render(<FloatingDock currentPath="/windows" />);
    expect(screen.getByRole('link', { name: '窗口管理' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('button', { name: '新建窗口' })).not.toHaveAttribute('aria-current');

    rerender(<FloatingDock currentPath="/windows/new" />);
    expect(screen.getByRole('link', { name: '窗口管理' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('button', { name: '新建窗口' })).toHaveAttribute('aria-current', 'page');

    rerender(<FloatingDock currentPath="/windows/w1" />);
    expect(screen.getByRole('link', { name: '窗口管理' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('button', { name: '新建窗口' })).toHaveAttribute('aria-current', 'page');
  });

  it.each(['/proxies', '/network', '/extensions', '/kernel', '/updates', '/unknown-page'])(
    '访问 %s 自动静默重定向回 /windows，不渲染 404',
    async (target) => {
      window.history.replaceState(null, '', `http://localhost:5173/#${target}`);
      render(<App />);

      await waitFor(() => {
        expect(window.location.hash).toBe('#/windows');
      });
      expect(await screen.findByRole('link', { name: '窗口管理' })).toHaveAttribute('aria-current', 'page');
      expect(screen.queryByText(/页面不存在|404/)).not.toBeInTheDocument();
      for (const label of HIDDEN_LABELS) {
        expect(screen.queryByRole('link', { name: label })).not.toBeInTheDocument();
      }
    }
  );

  it('点击 Dock「新建窗口」跳转 #/windows/new 并渲染全页 WindowConfigPage', async () => {
    render(<App />);
    expect(await screen.findByRole('link', { name: '窗口管理' })).toHaveAttribute('aria-current', 'page');

    fireEvent.click(screen.getByRole('button', { name: '新建窗口' }));

    await waitFor(() => {
      expect(window.location.hash).toBe('#/windows/new');
    });
    expect(await screen.findByRole('heading', { name: '新建与指纹参数配置' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: '窗口管理' })).not.toHaveAttribute('aria-current');
  });

  it('openEdit 直接导航 #/windows/:id 并渲染编辑态 WindowConfigPage', async () => {
    window.history.replaceState(null, '', 'http://localhost:5173/#/windows/w1');
    render(<App />);

    expect(await screen.findByRole('heading', { name: '编辑与指纹参数配置' })).toBeInTheDocument();
    expect(window.location.hash).toBe('#/windows/w1');
  });

  it('WindowFormDrawerProvider 保留导出名且 openNew/openEdit 走全页路由', async () => {    const Probe = () => {
      const ctrl = useWindowFormDrawer();
      return (
        <div>
          <button type="button" onClick={() => ctrl.openNew()}>触发新建</button>
          <button type="button" onClick={() => ctrl.openEdit('w 2')}>触发编辑</button>
          <button type="button" onClick={ctrl.closeDrawer}>关闭表单</button>
        </div>
      );
    };
    const client = new QueryClient();
    render(
      <QueryClientProvider client={client}>
        <WindowFormDrawerProvider>
          <Probe />
        </WindowFormDrawerProvider>
      </QueryClientProvider>
    );

    fireEvent.click(screen.getByRole('button', { name: '触发新建' }));
    expect(window.location.hash).toBe('#/windows/new');

    fireEvent.click(screen.getByRole('button', { name: '触发编辑' }));
    expect(window.location.hash).toBe('#/windows/w%202');

    fireEvent.click(screen.getByRole('button', { name: '关闭表单' }));
    expect(window.location.hash).toBe('#/windows');
  });

  it('KernelOnboardingModal：本地无可用内核且未跳过会话时自动弹出下载引导', async () => {
    sessionStorage.removeItem('whorl.kernelOnboardingDismissed');
    const prevMockMode = state.mockMode;
    const prevDegraded = state.degraded;
    state.mockMode = 'off';
    state.degraded = false;
    const rows: KernelVersion[] = [
      { id: 'k1', version: '131.0.6778.86', coreType: 'chromium', status: 'available', installed: false, available: true, size: 168 }
    ];
    const spy = vi.spyOn(api, 'kernelVersions').mockResolvedValue(rows);

    try {
      const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
      render(
        <QueryClientProvider client={client}>
          <KernelOnboardingModal />
        </QueryClientProvider>
      );

      expect(await screen.findByRole('dialog')).toBeInTheDocument();
      expect(screen.getByText('首次启动 · 下载 Chromium 内核')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: '一键下载并安装内核' })).toBeEnabled();
      expect(spy).toHaveBeenCalled();
    } finally {
      state.mockMode = prevMockMode;
      state.degraded = prevDegraded;
      sessionStorage.setItem('whorl.kernelOnboardingDismissed', '1');
    }
  });

  it('Titlebar 设置按钮在非设置页不选中、设置页选中且 placeholder 切换，非 Tauri 不显示窗口控制按钮', () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    window.history.replaceState(null, '', 'http://localhost:5173/#/windows');
    const { unmount } = render(
      <QueryClientProvider client={client}>
        <TooltipProvider>
          <Titlebar />
        </TooltipProvider>
      </QueryClientProvider>
    );
    expect(screen.getByRole('button', { name: '系统设置' })).not.toHaveAttribute('aria-current');
    expect(screen.getByText('搜索账号环境、代理节点或端口号...')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '关闭窗口' })).not.toBeInTheDocument();
    unmount();

    window.history.replaceState(null, '', 'http://localhost:5173/#/settings');
    render(
      <QueryClientProvider client={client}>
        <TooltipProvider>
          <Titlebar />
        </TooltipProvider>
      </QueryClientProvider>
    );
    const settingsBtn = screen.getByRole('button', { name: '系统设置' });
    expect(settingsBtn).toHaveAttribute('aria-current', 'page');
    expect(settingsBtn.className).toContain('bg-surface-container');
    expect(settingsBtn.className).toContain('text-primary');
    expect(screen.getByText('搜索设置项、存储路径或本地接口...')).toBeInTheDocument();
  });
});

describe('Titlebar 版本号与开发模式展示', () => {
  afterEach(() => {
    delete (window as unknown as { __TAURI__?: unknown }).__TAURI__;
  });

  it('开发模式（host_versions.dev=true）标题栏显示开发模式且不显示版本号', async () => {
    (window as unknown as { __TAURI__?: unknown }).__TAURI__ = {
      core: {
        invoke: vi.fn(async (cmd: string) => {
          if (cmd === 'host_versions') return { app: '0.1.0', shell: 'tauri', dev: true };
          if (cmd === 'window_is_maximized') return false;
          return null;
        })
      }
    };
    queryClient.clear();
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <TooltipProvider>
          <Titlebar />
        </TooltipProvider>
      </QueryClientProvider>
    );
    await waitFor(() => expect(screen.getByTestId('titlebar-version-badge').textContent).toContain('开发模式'));
    expect(screen.getByTestId('titlebar-version-badge').textContent).not.toContain('0.1.0');
  });

  it('正式包标题栏显示与 tag 一致的 v 前缀版本号', async () => {
    (window as unknown as { __TAURI__?: unknown }).__TAURI__ = {
      core: {
        invoke: vi.fn(async (cmd: string) => {
          if (cmd === 'host_versions') return { app: '0.0.1-20261224.631476d', shell: 'tauri', dev: false };
          if (cmd === 'window_is_maximized') return false;
          return null;
        })
      }
    };
    queryClient.clear();
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <TooltipProvider>
          <Titlebar />
        </TooltipProvider>
      </QueryClientProvider>
    );
    await waitFor(() => expect(screen.getByTestId('titlebar-version-badge').textContent).toBe('v0.0.1-20261224.631476d'));
  });
});
