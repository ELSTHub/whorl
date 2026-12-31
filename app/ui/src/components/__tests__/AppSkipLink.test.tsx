import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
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

describe('App 跳过导航链接与主内容地标', () => {
  beforeEach(() => {
    cleanup();
    window.location.hash = '#/settings';
  });

  afterEach(() => {
    window.location.hash = '';
    cleanup();
  });

  it('在标题栏之前渲染可聚焦跳过链接，激活后聚焦 main 且不破坏当前路由', async () => {
    const { container } = render(<App />);

    const skipLink = screen.getByRole('link', { name: '跳到主要内容' });
    const header = container.querySelector('header');
    const main = container.querySelector('main');

    expect(skipLink).toHaveAttribute('href', '#main-content');
    expect(skipLink.className).toContain('sr-only');
    expect(skipLink.className).toContain('focus:not-sr-only');
    expect(header).not.toBeNull();
    expect(main).not.toBeNull();
    expect(main).toHaveAttribute('id', 'main-content');
    expect(main).toHaveAttribute('tabindex', '-1');

    // Skip link appears before header in DOM order so first Tab hits it
    expect(skipLink.compareDocumentPosition(header!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    fireEvent.click(skipLink);
    expect(document.activeElement).toBe(main);
    expect(window.location.hash).toBe('#/settings');
  });
});
