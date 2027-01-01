import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import App from '../../App';

vi.mock('../../lib/api', () => ({
  api: {
    listWindows: vi.fn(async () => []),
    listProxies: vi.fn(async () => []),
    listTrash: vi.fn(async () => ({ items: [], total: 0, totalBytes: 0 })),
    getSettings: vi.fn(async () => ({ headless: false })),
    kernelVersions: vi.fn(async () => [
      { id: 'k1', version: '159.0.0.0', coreType: 'chrome', status: 'installed', installed: true }
    ]),
    health: vi.fn(async () => ({ ok: true })),
    getApiKey: vi.fn(async () => ({ value: 'test-key', createdAt: '', lastUsedAt: null }))
  },
  initHostConnection: vi.fn(async () => false),
  subscribeApiState: vi.fn(() => () => {}),
  state: { baseUrl: 'http://127.0.0.1:52800', mockMode: 'on', degraded: false, apiKey: 'test-key' }
}));

vi.mock('../../lib/host', () => ({
  isDesktopShell: vi.fn(() => false),
  shellKind: vi.fn(() => 'web'),
  getHostVersions: vi.fn(async () => ({ shell: 'web', app: '', platform: 'linux' })),
  getUiConfig: vi.fn(async () => ({ minimizeToTray: true, autoUpdate: true })),
  getBackendInfo: vi.fn(async () => ({ baseUrl: 'http://127.0.0.1:52800', running: true })),
  onUpdateAvailable: vi.fn(() => () => {}),
  onUpdateProgress: vi.fn(() => () => {}),
  minimizeWindow: vi.fn(async () => true),
  toggleMaximizeWindow: vi.fn(async () => true),
  closeWindow: vi.fn(async () => true),
  startWindowDragging: vi.fn(async () => true),
  windowIsMaximized: vi.fn(async () => false),
  openDataDir: vi.fn(async () => ({ ok: true })),
  openExternalUrl: vi.fn(async () => true)
}));

describe('App document.title 随路由与回收站子视图同步', () => {
  beforeEach(() => {
    cleanup();
    window.location.hash = '#/windows';
    document.title = '';
  });

  afterEach(() => {
    window.location.hash = '';
    document.title = '';
    cleanup();
  });

  it('在路由切换和进出回收站时同步更新 document.title，切换路由时自动退出回收站', async () => {
    render(<App />);

    await waitFor(() => expect(document.title).toBe('窗口 — Whorl'));

    // 进入回收站子视图
    fireEvent.click(await screen.findByRole('button', { name: /回收站/ }));
    await waitFor(() => expect(document.title).toBe('回收站 — Whorl'));
    expect(await screen.findByText('回收站为空')).toBeInTheDocument();

    // 从回收站返回窗口列表
    fireEvent.click(screen.getByRole('button', { name: '← 返回窗口列表' }));
    await waitFor(() => expect(document.title).toBe('窗口 — Whorl'));

    // 再次进入回收站后，通过标题栏切换到设置，应自动退出回收站并更新标题
    fireEvent.click(await screen.findByRole('button', { name: /回收站/ }));
    await waitFor(() => expect(document.title).toBe('回收站 — Whorl'));

    fireEvent.click(screen.getByRole('button', { name: '打开系统设置' }));
    await waitFor(() => expect(document.title).toBe('设置 — Whorl'));

    // 通过 hashchange 切换到扩展，再切回窗口（不应残留回收站状态）
    act(() => {
      window.location.hash = '#/extensions';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    await waitFor(() => expect(document.title).toBe('扩展 — Whorl'));

    act(() => {
      window.location.hash = '#/windows';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });
    await waitFor(() => expect(document.title).toBe('窗口 — Whorl'));
  });
});
