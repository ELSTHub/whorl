import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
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
});
