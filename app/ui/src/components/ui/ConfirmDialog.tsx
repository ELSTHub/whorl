import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from 'react';
import { AlertTriangle, HelpCircle } from 'lucide-react';
import { Button } from './Button';
import { Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from './Dialog';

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
      <Dialog open={Boolean(pending)} onOpenChange={(open) => { if (!open) settle(false); }}>
        <DialogContent
          size="sm"
          onEscapeKeyDown={() => settle(false)}
          onPointerDownOutside={() => settle(false)}
        >
          <DialogHeader className="flex-row items-start gap-3 space-y-0">
            <span className={`mt-0.5 inline-flex size-8 shrink-0 items-center justify-center rounded-full ${isDanger ? 'bg-error-container text-on-error-container' : 'bg-surface-container-low text-primary'}`}>
              {isDanger ? <AlertTriangle className="size-4" /> : <HelpCircle className="size-4" />}
            </span>
            <div className="min-w-0">
              <DialogTitle>{opts?.title || '确认操作'}</DialogTitle>
              {(opts?.description || opts?.desc) && (
                <DialogDescription className="mt-1">{opts.description || opts.desc}</DialogDescription>
              )}
            </div>
          </DialogHeader>
          {!opts?.description && !opts?.desc && <DialogBody className="sr-only">请确认是否继续此操作</DialogBody>}
          <DialogFooter>
            <Button variant="secondary" onClick={() => settle(false)}>{opts?.cancelText || '取消'}</Button>
            <Button variant={isDanger ? 'danger' : 'primary'} autoFocus onClick={() => settle(true)}>
              {opts?.confirmText || (isDanger ? '确认删除' : '确认')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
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
  open, title, description, confirmText = '确认', cancelText = '取消',
  danger = false, loading = false, onConfirm, onCancel
}: ConfirmDialogProps) {
  const footer = useMemo(() => (
    <>
      <Button variant="secondary" onClick={onCancel} disabled={loading}>{cancelText}</Button>
      <Button variant={danger ? 'danger' : 'primary'} loading={loading} onClick={onConfirm}>{confirmText}</Button>
    </>
  ), [cancelText, confirmText, danger, loading, onCancel, onConfirm]);

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !loading) onCancel(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          {description && <DialogDescription>{description}</DialogDescription>}
        </DialogHeader>
        <DialogFooter>{footer}</DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
