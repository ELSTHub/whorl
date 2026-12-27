import { createContext, useCallback, useContext, useRef, useState, type ReactNode } from 'react';
import { ConfirmModal } from '../ConfirmModal';

export interface ConfirmOptions {
  title: string;
  description?: string;
  desc?: string;
  confirmText?: string;
  cancelText?: string;
  tone?: 'default' | 'danger';
  danger?: boolean;
}

type ConfirmInput = string | ConfirmOptions;
type ConfirmFn = (input: ConfirmInput) => Promise<boolean>;

const ConfirmContext = createContext<ConfirmFn | null>(null);

interface PendingState {
  options: ConfirmOptions;
  resolve: (ok: boolean) => void;
}

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const [pending, setPending] = useState<PendingState | null>(null);
  const pendingRef = useRef<PendingState | null>(null);
  pendingRef.current = pending;

  const settle = useCallback((ok: boolean) => {
    const cur = pendingRef.current;
    if (!cur) return;
    pendingRef.current = null;
    setPending(null);
    cur.resolve(ok);
  }, []);

  const confirm = useCallback<ConfirmFn>((input) => {
    const options: ConfirmOptions = typeof input === 'string' ? { title: input } : input;
    if (pendingRef.current) {
      pendingRef.current.resolve(false);
      pendingRef.current = null;
    }
    return new Promise<boolean>((resolve) => {
      const next = { options, resolve };
      pendingRef.current = next;
      setPending(next);
    });
  }, []);

  const opts = pending?.options;
  const isDanger = Boolean(opts?.danger || opts?.tone === 'danger');

  return (
    <ConfirmContext.Provider value={confirm}>
      {children}
      <ConfirmModal
        open={Boolean(pending)}
        title={opts?.title || '确认操作'}
        description={opts?.description || opts?.desc}
        confirmText={opts?.confirmText || '确定'}
        cancelText={opts?.cancelText || '取消'}
        tone={isDanger ? 'danger' : 'default'}
        onClose={() => settle(false)}
        onConfirm={() => settle(true)}
      />
    </ConfirmContext.Provider>
  );
}

export function useConfirm(): ConfirmFn {
  const ctx = useContext(ConfirmContext);
  if (!ctx) throw new Error('useConfirm 必须在 <ConfirmProvider> 内使用');
  return ctx;
}

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description?: string;
  confirmText?: string;
  cancelText?: string;
  danger?: boolean;
  loading?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  open, title, description, confirmText = '确定', cancelText = '取消',
  danger = false, loading = false, onConfirm, onCancel
}: ConfirmDialogProps) {
  return (
    <ConfirmModal
      open={open}
      title={title}
      description={description}
      confirmText={confirmText}
      cancelText={cancelText}
      tone={danger ? 'danger' : 'default'}
      onClose={() => { if (!loading) onCancel(); }}
      onConfirm={onConfirm}
    />
  );
}
