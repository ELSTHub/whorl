import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { ConfirmModal } from '../ConfirmModal';
import { WindowFormModal } from '../WindowFormModal';
import { Dialog, DialogContent, DialogTitle } from '../ui/Dialog';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={qc}>{ui}</QueryClientProvider>;
}

describe('弹框遮罩点击不关闭', () => {
  it('ConfirmModal 点遮罩不关闭，点取消关闭', () => {
    const onClose = vi.fn();
    render(
      <ConfirmModal open title="确认删除" description="确定删除吗" onClose={onClose} onConfirm={() => {}} />
    );
    const overlay = document.querySelector('[data-state="open"].fixed.inset-0') as HTMLElement;
    expect(overlay).toBeTruthy();
    fireEvent.pointerDown(overlay);
    fireEvent.click(overlay);
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('WindowFormModal 点遮罩不关闭，点取消关闭', () => {
    const onClose = vi.fn();
    render(wrap(<WindowFormModal open onClose={onClose} />));
    const overlay = document.querySelector('[data-state="open"].fixed.inset-0') as HTMLElement;
    expect(overlay).toBeTruthy();
    fireEvent.pointerDown(overlay);
    fireEvent.click(overlay);
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('Radix Dialog 点遮罩不触发关闭', () => {
    const onOpenChange = vi.fn();
    render(
      <Dialog open onOpenChange={onOpenChange}>
        <DialogContent>
          <DialogTitle>标题</DialogTitle>
        </DialogContent>
      </Dialog>
    );
    const overlay = document.querySelector('[data-state="open"].fixed.inset-0') as HTMLElement;
    expect(overlay).toBeTruthy();
    fireEvent.pointerDown(overlay);
    fireEvent.click(overlay);
    expect(onOpenChange).not.toHaveBeenCalledWith(false);
  });
});
