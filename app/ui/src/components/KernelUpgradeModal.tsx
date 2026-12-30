import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, Loader2 } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { formatApiError } from '../lib/format';
import { isKernelUpgradeCanceled, upgradeKernelWithRestart } from '../lib/kernel-download';
import { queryKeys } from '../queries/keys';
import { EASE_OUT } from './motion';
import { ConfirmModal } from './ConfirmModal';
import { message } from './ui/message';
import { LiveStatus } from './ui';

export interface KernelUpgradeModalProps {
  open: boolean;
  targetVersion: string;
  onClose: () => void;
  actionLabel?: string;
}

type Phase = 'idle' | 'downloading' | 'switching' | 'error';

export function KernelUpgradeModal({ open, targetVersion, onClose, actionLabel }: KernelUpgradeModalProps) {
  const queryClient = useQueryClient();
  const [phase, setPhase] = useState<Phase>('idle');
  const [note, setNote] = useState('');
  const [errorText, setErrorText] = useState('');
  const [confirmCancel, setConfirmCancel] = useState(false);
  const [canceling, setCanceling] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const jobIdRef = useRef('');

  useEffect(() => {
    if (open) return;
    abortRef.current?.abort();
    abortRef.current = null;
    setPhase('idle');
    setNote('');
    setErrorText('');
    setConfirmCancel(false);
    setCanceling(false);
    jobIdRef.current = '';
  }, [open]);

  useEffect(() => () => {
    abortRef.current?.abort();
  }, []);

  const refreshAll = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.windows.all })
    ]);

  const runUpgrade = async () => {
    if (phase === 'downloading' || phase === 'switching') return;
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    jobIdRef.current = '';
    setErrorText('');
    setConfirmCancel(false);
    setCanceling(false);
    setPhase('downloading');
    setNote('正在下载新版内核…');
    try {
      const res = await upgradeKernelWithRestart({
        signal: ctrl.signal,
        onProgress: (pct, n) => setNote(n),
        onJobCreated: (jobId) => { jobIdRef.current = jobId; },
        onDownloadDone: () => setPhase('switching')
      });
      setPhase('idle');
      await refreshAll();
      if (res.reopenFailed > 0) message.warning('内核已升级，部分窗口需要手动重新打开');
      else message.success('内核升级完成');
      onClose();
    } catch (err) {
      void refreshAll();
      if (isKernelUpgradeCanceled(err) || ctrl.signal.aborted) {
        setPhase('idle');
        setConfirmCancel(false);
        setCanceling(false);
        setNote('');
        onClose();
        message.info('已取消内核升级');
        return;
      }
      const msg = formatApiError(err, '网络异常或下载超时');
      setErrorText(msg);
      setNote('');
      setConfirmCancel(false);
      setPhase('error');
    }
  };

  const handleCancelUpgrade = () => {
    if (phase === 'switching') return;
    setConfirmCancel(true);
  };

  const confirmCancelUpgrade = () => {
    if (phase !== 'downloading' || canceling) return;
    setCanceling(true);
    setConfirmCancel(false);
    setNote('正在取消下载并清理临时文件…');
    abortRef.current?.abort();
  };

  const canClose = phase === 'idle' || phase === 'error';

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && canClose && !confirmCancel) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, canClose, confirmCancel, onClose]);

  const downloading = phase === 'downloading';
  const switching = phase === 'switching';

  return (
    <>
      <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-[80] flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="升级浏览器内核"
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[420px] p-5"
          >
            <div className="flex items-start gap-3">
              <div
                className="flex size-9 shrink-0 items-center justify-center rounded-[10px]"
                style={phase === 'error'
                  ? { background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }
                  : { background: 'var(--w-surface-subtle)', color: 'var(--w-accent)' }}
              >
                <AlertTriangle className="size-4" />
              </div>
              <div className="min-w-0 flex-1">
                <h2 className="text-[15px] font-semibold leading-snug">升级浏览器内核</h2>
                <p className="mt-1.5 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  {downloading
                    ? `正在下载 ${targetVersion}，完成后自动切换`
                    : switching
                      ? '正在关闭窗口并切换内核…'
                      : phase === 'error'
                        ? '升级未完成，旧内核未受影响。'
                        : `新版本 ${targetVersion}，下载完成后自动切换并重开窗口。`}
                </p>
                <LiveStatus politeness="polite">
                  {note && (downloading || switching) && (
                    <p className="mt-2 text-[12px]" style={{ color: 'var(--w-text-secondary)' }}>{note}</p>
                  )}
                </LiveStatus>
                <LiveStatus politeness="assertive" active={phase === 'error' && Boolean(errorText)}>
                  {phase === 'error' && errorText && (
                    <div
                      className="mt-3 rounded-[10px] px-3 py-2.5 text-[12px] leading-relaxed"
                      style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}
                    >
                      <p className="font-medium">失败原因：{errorText}</p>
                      <p className="mt-1" style={{ color: 'var(--w-text-secondary)' }}>
                        可检查网络或配置「更新代理」后重试。
                      </p>
                    </div>
                  )}
                </LiveStatus>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              {(phase === 'idle' || downloading || switching) && (
                <button
                  type="button"
                  disabled={switching}
                  title={switching ? '新内核已下载完成，正在替换，无法取消' : undefined}
                  onClick={switching || phase === 'idle' ? (switching ? undefined : onClose) : handleCancelUpgrade}
                  className="rounded-[9px] px-3.5 py-1.5 text-[13px] font-medium transition-colors disabled:opacity-45"
                  style={downloading
                    ? { background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }
                    : { color: 'var(--w-text-secondary)' }}
                >
                  {switching ? '正在替换…' : phase === 'idle' ? '暂不升级' : canceling ? '正在取消…' : '取消升级'}
                </button>
              )}

              {phase === 'error' && (
                <>
                  <button
                    type="button"
                    onClick={onClose}
                    className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium"
                    style={{ color: 'var(--w-text-secondary)' }}
                  >
                    关闭
                  </button>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.97 }}
                    onClick={() => void runUpgrade()}
                    className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium"
                    style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                  >
                    重试升级
                  </motion.button>
                </>
              )}

              {(phase === 'idle' || downloading || switching) && (
                <motion.button
                  type="button"
                  whileTap={{ scale: 0.97 }}
                  disabled={downloading || switching}
                  onClick={() => void runUpgrade()}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium disabled:opacity-60"
                  style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                >
                  {(downloading || switching) && <Loader2 className="size-3.5 animate-spin" />}
                  <span>{switching ? '正在切换…' : downloading ? '升级中…' : actionLabel === '下载内核' ? '开始下载' : actionLabel || '立即升级'}</span>
                </motion.button>
              )}
            </div>
          </motion.div>
        </div>
      )}
      </AnimatePresence>
      {confirmCancel && downloading && (
        <div className="relative z-[90]">
          <ConfirmModal
            open
            tone="danger"
            title="确定取消本次内核升级？"
            description="取消后删除已下载内容，不影响当前内核。"
            confirmText="确认取消"
            cancelText="继续下载"
            onClose={() => setConfirmCancel(false)}
            onConfirm={() => confirmCancelUpgrade()}
          />
        </div>
      )}
    </>
  );
}
