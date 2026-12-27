import { useEffect, useState, type ReactNode } from 'react';
import { AlertTriangle, HelpCircle, Loader2, Trash2 } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { EASE_OUT } from './motion';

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
  ariaLabel,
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

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, busy, onClose]);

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
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-[80] flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            onClick={() => { if (!busy) onClose(); }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={ariaLabel || title}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[400px] p-5"
          >
            <div className="flex items-start gap-3">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-[10px]" style={iconBoxStyle}>
                <Icon className="size-4" />
              </div>
              <div className="min-w-0">
                <h2 className="text-[15px] font-semibold leading-snug">{title}</h2>
                {description && (
                  <p className="mt-1.5 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                    {description}
                  </p>
                )}
                {note && <div className="mt-2">{note}</div>}
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)] disabled:opacity-60"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                {cancelText}
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.97 }}
                disabled={busy}
                onClick={() => void handleConfirm()}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium disabled:opacity-60"
                style={confirmStyle}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>{confirmText}</span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
