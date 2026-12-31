import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { AutoHideMagnifyDock } from '../ModernNavs';

function rectStub(el: Element) {
  el.getBoundingClientRect = () =>
    ({ left: 800, right: 1020, top: 880, bottom: 948, width: 220, height: 68, x: 800, y: 880, toJSON() {} }) as DOMRect;
}

describe('AutoHideMagnifyDock 展开与弹框联动', () => {
  afterEach(() => {
    cleanup();
  });

  it('默认收起，移入展开，原地不动不收起，移出立即收起', async () => {
    render(<AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />);
    const zone = screen.getByLabelText('移入展开导航栏').parentElement as HTMLElement;
    rectStub(zone);
    expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull();

    fireEvent.mouseEnter(zone);
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());

    fireEvent.mouseMove(window, { clientX: 910, clientY: 915 });
    await new Promise((r) => setTimeout(r, 400));
    expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy();

    fireEvent.mouseMove(window, { clientX: 300, clientY: 300 });
    await waitFor(() => expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull(), { timeout: 800 });
  });

  it('弹框打开收起；关弹框后鼠标在热区外保持收起，在热区内则恢复展开', async () => {
    const DialogStub = ({ open }: { open: boolean }) =>
      open ? <div role="dialog" aria-modal="true">弹框</div> : null;

    const { rerender } = render(
      <>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
        <DialogStub open={false} />
      </>
    );
    const zone = screen.getByLabelText('移入展开导航栏').parentElement as HTMLElement;
    rectStub(zone);

    fireEvent.mouseEnter(zone);
    fireEvent.mouseMove(window, { clientX: 910, clientY: 915 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());

    rerender(
      <>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
        <DialogStub open />
      </>
    );
    await waitFor(() => expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull(), { timeout: 1000 });

    fireEvent.mouseMove(window, { clientX: 400, clientY: 300 });
    rerender(
      <>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
        <DialogStub open={false} />
      </>
    );
    await new Promise((r) => setTimeout(r, 500));
    expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull();

    fireEvent.mouseMove(window, { clientX: 910, clientY: 915 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy(), { timeout: 1000 });
  });

  it('无指针事件时键盘激活展开，焦点移至首个导航按钮并在 DOM 变更与鼠标移出时保持展开', async () => {
    const onSelect = vi.fn();
    render(<AutoHideMagnifyDock route="windows" onSelect={onSelect} onNewWindow={() => {}} />);

    const restingBar = screen.getByRole('button', { name: '移入展开导航栏' });
    const zone = restingBar.parentElement as HTMLElement;
    rectStub(zone);

    restingBar.focus();
    fireEvent.click(restingBar, { detail: 0 });

    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());
    const windowsBtn = screen.getByRole('button', { name: '窗口' });
    const extensionsBtn = screen.getByRole('button', { name: '扩展' });
    await waitFor(() => expect(document.activeElement).toBe(windowsBtn));

    // DOM mutation should not collapse dock while keyboard focus is inside
    const marker = document.createElement('div');
    document.body.appendChild(marker);
    await new Promise((r) => setTimeout(r, 150));
    expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy();
    marker.remove();

    // Moving mouse outside zone should not collapse dock while keyboard focus remains inside
    fireEvent.mouseMove(window, { clientX: 100, clientY: 100 });
    await new Promise((r) => setTimeout(r, 150));
    expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy();

    // Moving focus to another dock button keeps dock open and allows route selection
    act(() => {
      extensionsBtn.focus();
    });
    fireEvent.click(extensionsBtn, { detail: 0 });
    expect(onSelect).toHaveBeenCalledWith('extensions');
    expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy();
  });

  it('按 Escape 收起导航栏并将焦点还原至底部触发条；焦点移出热区则自动收起', async () => {
    render(
      <>
        <button type="button">外部按钮</button>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
      </>
    );

    const restingBar = screen.getByRole('button', { name: '移入展开导航栏' });
    const zone = restingBar.parentElement as HTMLElement;
    rectStub(zone);

    restingBar.focus();
    fireEvent.click(restingBar, { detail: 0 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());
    const windowsBtn = screen.getByRole('button', { name: '窗口' });
    await waitFor(() => expect(document.activeElement).toBe(windowsBtn));

    // Escape collapses dock and restores focus to resting bar
    fireEvent.keyDown(windowsBtn, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull(), { timeout: 800 });
    const restoredBar = await screen.findByRole('button', { name: '移入展开导航栏' });
    await waitFor(() => expect(document.activeElement).toBe(restoredBar));

    // Re-open via keyboard, then blur outside zone -> dock collapses
    fireEvent.click(restoredBar, { detail: 0 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());
    const outsideBtn = screen.getByRole('button', { name: '外部按钮' });
    act(() => {
      outsideBtn.focus();
    });
    await waitFor(() => expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull(), { timeout: 800 });
  });

  it('激活路由暴露 aria-current="page"，键盘聚焦展示提示文字并在失焦后隐藏', async () => {
    render(<AutoHideMagnifyDock route="extensions" onSelect={() => {}} onNewWindow={() => {}} />);

    const restingBar = screen.getByRole('button', { name: '移入展开导航栏' });
    restingBar.focus();
    fireEvent.click(restingBar, { detail: 0 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());

    const windowsBtn = screen.getByRole('button', { name: '窗口' });
    const extensionsBtn = screen.getByRole('button', { name: '扩展' });
    const newWindowBtn = screen.getByRole('button', { name: '新建窗口' });

    expect(extensionsBtn.getAttribute('aria-current')).toBe('page');
    expect(windowsBtn.getAttribute('aria-current')).toBeNull();
    expect(newWindowBtn.getAttribute('aria-current')).toBeNull();

    // Focus-visible tooltip appears on focus and hides on blur
    act(() => {
      extensionsBtn.focus();
    });
    await waitFor(() => expect(screen.getByText('扩展')).toBeTruthy());
    fireEvent.blur(extensionsBtn);
    await waitFor(() => expect(screen.queryByText('扩展')).toBeNull(), { timeout: 800 });
  });

  it('键盘聚焦在导航栏内时打开弹框仍自动收起并清理焦点状态', async () => {
    const DialogStub = ({ open }: { open: boolean }) =>
      open ? <div role="dialog" aria-modal="true">弹框</div> : null;

    const { rerender } = render(
      <>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
        <DialogStub open={false} />
      </>
    );

    const restingBar = screen.getByRole('button', { name: '移入展开导航栏' });
    const zone = restingBar.parentElement as HTMLElement;
    rectStub(zone);

    restingBar.focus();
    fireEvent.click(restingBar, { detail: 0 });
    await waitFor(() => expect(screen.getByLabelText('底部磁吸放大导航栏')).toBeTruthy());

    rerender(
      <>
        <AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />
        <DialogStub open />
      </>
    );
    await waitFor(() => expect(screen.queryByLabelText('底部磁吸放大导航栏')).toBeNull(), { timeout: 1000 });
  });

  it('收起态触发条满足 >=24px 最小目标尺寸与 WCAG AA 对比度令牌', () => {
    render(<AutoHideMagnifyDock route="windows" onSelect={() => {}} onNewWindow={() => {}} />);
    const restingBar = screen.getByRole('button', { name: '移入展开导航栏' });
    expect(restingBar.className).toContain('min-h-[24px]');

    const pill = restingBar.querySelector('span') as HTMLSpanElement;
    expect(pill).toBeTruthy();
    expect(pill.style.background).toBe('var(--w-text-muted)');
  });
});
