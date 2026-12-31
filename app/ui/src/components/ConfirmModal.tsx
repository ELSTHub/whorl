import { useEffect, useState, type ReactNode } from 'react';
import { AlertTriangle, HelpCircle, Loader2, Trash2 } from 'lucide-react';
import { motion } from 'motion/react';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from './ui/Dialog';

export interface ConfirmModalProps {
  open: boolean;
  title: string;
  description?: ReactNode;
  note?: ReactNode;
  ariaLabel?: string;
  tone?: 'default' | 'warning' | 'danger';
  confirmText?: string;
  cancelText?: string;
  onClose: () => void;
  onConfirm: () => void | Promise<void>;
}

export function ConfirmModal({
  open,
  title,
  description,
  note,
  tone = 'default',
  confirmText = '确定',
  cancelText = '取消',
  onClose,
  onConfirm
}: ConfirmModalProps) {
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) setBusy(false);
  }, [open]);

  const handleConfirm = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await onConfirm();
    } finally {
      setBusy(false);
    }
  };

  const iconBoxStyle =
    tone === 'danger'
      ? { background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }
      : tone === 'warning'
        ? { background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }
        : { background: 'var(--w-surface-subtle)', color: 'var(--w-accent)' };

  const confirmStyle =
    tone === 'danger'
      ? { background: 'var(--w-danger)', color: '#fff' }
      : { background: 'var(--w-accent)', color: 'var(--w-accent-fg)' };

  const Icon = tone === 'danger' ? Trash2 : tone === 'warning' ? AlertTriangle : HelpCircle;

  return (
    <Dialog open={open} onOpenChange={(next) => { if (!next && !busy) onClose(); }}>
      <DialogContent
        animated
        variant="v01"
        size="400"
        hideClose
        preventClose={busy}
        className="p-5"
        {...(description ? {} : { 'aria-describedby': undefined })}
      >
            <div className="flex items-start gap-3">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-[10px]" style={iconBoxStyle}>
                <Icon className="size-4" />
              </div>
              <div className="min-w-0">
                <DialogTitle className="text-title-md font-semibold leading-snug text-inherit">{title}</DialogTitle>
                {description && (
                  <DialogDescription className="mt-1.5 text-body-sm leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                    {description}
                  </DialogDescription>
                )}
                {note && <div className="mt-2">{note}</div>}
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-body-sm font-medium transition-colors hover:bg-[var(--w-surface-subtle)] disabled:opacity-60"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                {cancelText}
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.97 }}
                disabled={busy}
                onClick={() => void handleConfirm()}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-body-sm font-medium disabled:opacity-60"
                style={confirmStyle}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>{confirmText}</span>
              </motion.button>
            </div>
      </DialogContent>
    </Dialog>
  );
}