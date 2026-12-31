import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { V01Titlebar } from '../Titlebar';

const hostMocks = vi.hoisted(() => ({
  isDesktopShell: vi.fn(() => true),
  getHostVersions: vi.fn(async () => ({ shell: 'tauri', app: '0.1.0', platform: 'windows' })),
  minimizeWindow: vi.fn(async () => true),
  toggleMaximizeWindow: vi.fn(async () => true),
  closeWindow: vi.fn(async () => true),
  startWindowDragging: vi.fn(async () => true),
  windowIsMaximized: vi.fn(async () => false),
  shellKind: vi.fn(() => 'tauri')
}));

vi.mock('../../lib/host', () => hostMocks);

vi.mock('../../lib/api', () => ({
  state: { baseUrl: 'http://127.0.0.1:52800', mockMode: 'off', degraded: false },
  subscribeApiState: () => () => {}
}));

vi.mock('../../queries/hooks', () => ({
  useHealth: () => ({ data: { ok: true }, isError: false })
}));

const originalPlatform = navigator.platform;

function setPlatform(value: string) {
  Object.defineProperty(navigator, 'platform', { value, configurable: true });
}

function renderTitlebar() {
  const props = {
    route: 'windows' as const,
    themeId: 'light' as const,
    resolvedDark: false,
    onNavigate: vi.fn(),
    onClickUpdatePill: vi.fn(),
    onSelectTheme: vi.fn(),
    onToggleLightDark: vi.fn()
  };
  return render(<V01Titlebar {...props} /> as ReactNode);
}

describe('V01Titlebar 平台窗口控制按钮', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    hostMocks.isDesktopShell.mockReturnValue(true);
    hostMocks.shellKind.mockReturnValue('tauri');
    hostMocks.windowIsMaximized.mockResolvedValue(false);
  });

  afterEach(() => {
    setPlatform(originalPlatform);
    cleanup();
  });

  it('macOS 桌面端隐藏右上角自定义三键与分隔符，并留出左侧安全内边距', async () => {
    setPlatform('MacIntel');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: '0.1.0', platform: 'macos' });

    const { container } = renderTitlebar();
    expect(screen.queryByLabelText('最小化窗口')).toBeNull();
    expect(screen.queryByLabelText('最大化窗口')).toBeNull();
    expect(screen.queryByLabelText('关闭窗口')).toBeNull();

    await waitFor(() => {
      expect(screen.getByTestId('titlebar-inner').className).toContain('pl-[84px]');
    });
    expect(screen.getByTestId('titlebar-inner').className).toContain('pr-4');
    expect(screen.getByText('Whorl')).toBeInTheDocument();

    // 原生 Overlay 下仍保留拖拽与双击最大化
    fireEvent.mouseDown(container.querySelector('header')!, { button: 0, detail: 1 });
    expect(hostMocks.startWindowDragging).toHaveBeenCalled();
    await act(async () => {
      fireEvent.doubleClick(container.querySelector('header')!);
    });
    expect(hostMocks.toggleMaximizeWindow).toHaveBeenCalled();
  });

  it('navigator.platform 未识别时由 getHostVersions().platform === macos 精确校正', async () => {
    setPlatform('Linux x86_64');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: '0.1.0', platform: 'macos' });

    renderTitlebar();
    expect(screen.getByLabelText('最小化窗口')).toBeInTheDocument();

    await waitFor(() => expect(screen.queryByLabelText('最小化窗口')).toBeNull());
    expect(screen.queryByLabelText('最大化窗口')).toBeNull();
    expect(screen.queryByLabelText('关闭窗口')).toBeNull();
    expect(screen.getByTestId('titlebar-inner').className).toContain('pl-[84px]');
    expect(screen.getByTestId('titlebar-inner').className).not.toContain('px-4');
  });

  it('v.platform 存在且非 macos 时以 v.platform 为准（纠正误判的 navigator.platform）', async () => {
    setPlatform('MacIntel');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: '0.1.0', platform: 'windows' });

    renderTitlebar();
    await waitFor(() => expect(screen.getByLabelText('最小化窗口')).toBeInTheDocument());
    expect(screen.getByLabelText('最大化窗口')).toBeInTheDocument();
    expect(screen.getByLabelText('关闭窗口')).toBeInTheDocument();
    expect(screen.getByTestId('titlebar-inner').className).toContain('px-4');
  });

  it('Windows / Linux 桌面端完整保留最小化 / 最大化 / 关闭三个自定义按钮', async () => {
    setPlatform('Win32');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: '0.1.0', platform: 'windows' });

    renderTitlebar();
    await waitFor(() => expect(hostMocks.getHostVersions).toHaveBeenCalled());

    const minBtn = screen.getByLabelText('最小化窗口');
    const maxBtn = screen.getByLabelText('最大化窗口');
    const closeBtn = screen.getByLabelText('关闭窗口');
    expect(maxBtn).toBeInTheDocument();
    expect(closeBtn).toBeInTheDocument();
    expect(screen.getByTestId('titlebar-inner').className).toContain('px-4');

    fireEvent.click(minBtn);
    expect(hostMocks.minimizeWindow).toHaveBeenCalledTimes(1);
    fireEvent.click(closeBtn);
    expect(hostMocks.closeWindow).toHaveBeenCalledTimes(1);
  });

  it('最大化切换后按钮切换为还原图标与标签', async () => {
    setPlatform('Win32');
    hostMocks.windowIsMaximized.mockResolvedValue(false);
    renderTitlebar();
    const maxBtn = await screen.findByLabelText('最大化窗口');

    hostMocks.toggleMaximizeWindow.mockImplementationOnce(async () => {
      hostMocks.windowIsMaximized.mockResolvedValue(true);
      return true;
    });
    fireEvent.click(maxBtn);

    await waitFor(() => expect(screen.getByLabelText('还原窗口')).toBeInTheDocument());
    expect(screen.getByTitle('还原')).toBeInTheDocument();
  });

  it('Web 浏览器模式不渲染窗口控制三键，也没有 mac 左内边距', async () => {
    setPlatform('MacIntel');
    hostMocks.isDesktopShell.mockReturnValue(false);
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'web', app: '', platform: 'macos' });

    renderTitlebar();
    expect(await screen.findByText('Web')).toBeInTheDocument();
    expect(screen.queryByLabelText('最小化窗口')).toBeNull();
    expect(screen.getByTestId('titlebar-inner').className).toContain('px-4');
  });

  it('版本状态胶囊为可聚焦按钮，支持键盘/点击展开浮层、悬停内容不关闭及 Escape 关闭回焦', async () => {
    setPlatform('Win32');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: 'v0.1.10-20261228.abc1234', platform: 'windows' });

    renderTitlebar();
    const trigger = await screen.findByRole('button', { name: /版本与服务状态/ });
    expect(trigger).toHaveAttribute('type', 'button');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(trigger.closest('.hidden')).toBeNull();

    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    // Activate via click (keyboard Enter/Space also triggers native button click)
    fireEvent.click(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');

    const serviceBadge = await screen.findByText('服务正常');
    const popoverContent = serviceBadge.closest('[data-radix-popper-content-wrapper]')?.firstElementChild as HTMLElement;
    expect(popoverContent).toBeTruthy();
    expect(popoverContent.className).not.toContain('pointer-events-none');
    expect(screen.getByText('Whorl 桌面端')).toBeInTheDocument();
    expect(screen.getByText('127.0.0.1:52800')).toBeInTheDocument();

    // Hovering over popover content keeps it open
    fireEvent.mouseEnter(popoverContent);
    fireEvent.mouseMove(popoverContent);
    expect(screen.getByText('服务正常')).toBeInTheDocument();

    // Escape closes popover and returns focus to trigger
    fireEvent.keyDown(popoverContent, { key: 'Escape', code: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Whorl 桌面端')).toBeNull());
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    await waitFor(() => expect(document.activeElement).toBe(trigger));
  });

  it('无障碍属性：隐藏 logo 不含 tabindex，主题按钮包含可见名称且选项暴露 radiogroup/radio 状态', async () => {
    const { container } = renderTitlebar();

    const logoBtn = screen.getByRole('button', { name: 'Whorl' });
    const hiddenNodes = logoBtn.querySelectorAll('[aria-hidden="true"]');
    expect(hiddenNodes.length).toBeGreaterThan(0);
    for (const node of hiddenNodes) {
      expect(node).not.toHaveAttribute('tabindex');
    }

    const themeBtn = screen.getByRole('button', { name: /^经典极简，切换主题色板$/ });
    expect(themeBtn).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(themeBtn);
    expect(themeBtn).toHaveAttribute('aria-expanded', 'true');

    const group = screen.getByRole('radiogroup', { name: '主题色板' });
    expect(group).toBeInTheDocument();
    const activeOption = screen.getByRole('radio', { name: '经典极简' });
    const inactiveOption = screen.getByRole('radio', { name: '经典暗夜' });
    expect(activeOption).toHaveAttribute('aria-checked', 'true');
    expect(inactiveOption).toHaveAttribute('aria-checked', 'false');
    expect(container.querySelectorAll('[aria-hidden="true"][tabindex]').length).toBe(0);
  });
});

describe('V01Titlebar 最大化状态事件刷新（无空闲轮询）', () => {
  const originalVisibilityState = Object.getOwnPropertyDescriptor(document, 'visibilityState');

  function setVisibilityState(value: DocumentVisibilityState) {
    Object.defineProperty(document, 'visibilityState', { value, configurable: true });
  }

  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    vi.useFakeTimers();
    setPlatform('Win32');
    hostMocks.isDesktopShell.mockReturnValue(true);
    hostMocks.shellKind.mockReturnValue('tauri');
    hostMocks.getHostVersions.mockResolvedValue({ shell: 'tauri', app: '0.1.0', platform: 'windows' });
    hostMocks.windowIsMaximized.mockResolvedValue(false);
    setVisibilityState('visible');
  });

  afterEach(() => {
    if (originalVisibilityState) {
      Object.defineProperty(document, 'visibilityState', originalVisibilityState);
    } else {
      Reflect.deleteProperty(document, 'visibilityState');
    }
    setPlatform(originalPlatform);
    cleanup();
    vi.useRealTimers();
  });

  it('空闲 10 秒内不再定时轮询 windowIsMaximized', async () => {
    renderTitlebar();
    await act(async () => {
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(1);
  });

  it('在 resize、focus 与 visibilitychange(visible) 时刷新最大化状态', async () => {
    renderTitlebar();
    await act(async () => {
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText('最大化窗口')).toBeInTheDocument();

    hostMocks.windowIsMaximized.mockResolvedValueOnce(true);
    await act(async () => {
      window.dispatchEvent(new Event('resize'));
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(2);
    expect(screen.getByLabelText('还原窗口')).toBeInTheDocument();

    hostMocks.windowIsMaximized.mockResolvedValueOnce(false);
    await act(async () => {
      window.dispatchEvent(new Event('focus'));
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(3);
    expect(screen.getByLabelText('最大化窗口')).toBeInTheDocument();

    // hidden 时不触发刷新
    setVisibilityState('hidden');
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(3);

    // 切回 visible 时触发刷新
    hostMocks.windowIsMaximized.mockResolvedValueOnce(true);
    setVisibilityState('visible');
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
      await Promise.resolve();
    });
    expect(hostMocks.windowIsMaximized).toHaveBeenCalledTimes(4);
    expect(screen.getByLabelText('还原窗口')).toBeInTheDocument();
  });
});
