import { useEffect, useState } from 'react';
import NumberFlow from '@number-flow/react';
import {
  AlertTriangle,
  ArrowRight,
  Download,
  FileArchive,
  Globe,
  Loader2,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Upload,
  X
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { toast } from 'sonner';
import { AnimatedCheckDraw } from './AnimatedIcons';
import { fmtDemoBytes, type V01WindowProfile } from './mockData';
import { EASE_OUT, ERROR_SHAKE_X, SPRING_GLIDE } from './motion';

/* ==========================================================================
   Modal 1: KernelOnboardingModal (§3.4 #1)
   ========================================================================== */
export interface KernelOnboardingModalProps {
  open: boolean;
  onComplete: () => void;
  onClose: () => void;
}

export function KernelOnboardingModal({ open, onComplete, onClose }: KernelOnboardingModalProps) {
  const [stage, setStage] = useState<'idle' | 'downloading' | 'verifying' | 'done' | 'error'>('idle');
  const [progress, setProgress] = useState(0);

  useEffect(() => {
    if (!open) {
      setStage('idle');
      setProgress(0);
    }
  }, [open]);

  useEffect(() => {
    if (stage !== 'downloading') return;
    const t = window.setInterval(() => {
      setProgress((p) => {
        const next = Math.min(100, p + Math.floor(10 + Math.random() * 14));
        if (next >= 100) {
          setStage('verifying');
          window.setTimeout(() => {
            setStage('done');
            window.setTimeout(() => {
              onComplete();
            }, 650);
          }, 420);
        }
        return next;
      });
    }, 200);
    return () => window.clearInterval(t);
  }, [stage, onComplete]);

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 bg-black/40 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="安装浏览器内核"
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.22, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[420px] p-6 text-center"
          >
            <button
              type="button"
              aria-label="跳过引导（演示用）"
              onClick={onClose}
              className="absolute right-3.5 top-3.5 inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
              style={{ color: 'var(--w-text-muted)' }}
            >
              <X className="size-4" />
            </button>

            <div
              className="mx-auto flex size-12 items-center justify-center rounded-[14px]"
              style={{ background: 'var(--w-brand-soft)', color: 'var(--w-brand)' }}
            >
              {stage === 'done' ? <AnimatedCheckDraw className="size-6" /> : <Download className="size-5" />}
            </div>

            <h2 className="mt-4 text-[16px] font-semibold">安装浏览器内核</h2>
            <p className="mt-1.5 text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
              首次启动需下载浏览器内核
            </p>
            <p className="t-mono mt-1.5 text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
              aliasmode-chromium 159.0.8154.34
            </p>

            {stage !== 'idle' && (
              <div className="mt-5 text-left">
                <div className="flex items-center justify-between text-[12px]">
                  <span style={{ color: 'var(--w-text-secondary)' }}>
                    {stage === 'downloading' && '正在下载…'}
                    {stage === 'verifying' && '校验中…'}
                    {stage === 'done' && '安装完成'}
                    {stage === 'error' && '下载连接中断，请检查网络后重试'}
                  </span>
                  <span className="t-mono font-semibold">
                    <NumberFlow value={progress} />%
                  </span>
                </div>
                <div
                  className="mt-2 h-1.5 w-full overflow-hidden rounded-full"
                  style={{ background: 'var(--w-surface-subtle)' }}
                >
                  <motion.div
                    className="h-full rounded-full"
                    style={{ background: stage === 'done' ? 'var(--w-running)' : 'var(--w-brand)' }}
                    animate={{ width: `${progress}%` }}
                    transition={SPRING_GLIDE}
                  />
                </div>
              </div>
            )}

            <div className="mt-6 flex flex-col gap-2">
              <motion.button
                type="button"
                whileTap={{ scale: 0.98 }}
                disabled={stage === 'downloading' || stage === 'verifying' || stage === 'done'}
                onClick={() => { setProgress(0); setStage('downloading'); }}
                className="inline-flex w-full items-center justify-center gap-2 rounded-[10px] px-4 py-2.5 text-[13px] font-medium disabled:opacity-60"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {(stage === 'downloading' || stage === 'verifying') && <Loader2 className="size-3.5 animate-spin" />}
                <span>
                  {stage === 'idle' && '立即下载'}
                  {stage === 'downloading' && '下载中…'}
                  {stage === 'verifying' && '校验中…'}
                  {stage === 'done' && '已就绪'}
                  {stage === 'error' && '重试'}
                </span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Modal 3: RiskCheckModal (§3.4 #2)
   ========================================================================== */
export interface RiskCheckModalProps {
  target: V01WindowProfile | null;
  onClose: () => void;
  onAlign: (id: string) => void;
}

export function RiskCheckModal({ target, onClose, onAlign }: RiskCheckModalProps) {
  const [checking, setChecking] = useState(false);

  const handleRecheck = () => {
    setChecking(true);
    window.setTimeout(() => {
      setChecking(false);
      toast.info(target ? `出口已刷新 · ${target.exitIp}` : '已重新探测出口节点');
    }, 450);
  };

  const tzMismatch = Boolean(target && target.declaredTimezone !== target.exitTimezone);
  const locMismatch = Boolean(target && target.declaredLocale !== target.exitLocale);
  const needsAlign = Boolean(target && (tzMismatch || locMismatch || target.riskChanged));

  return (
    <AnimatePresence>
      {target && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={`出口 IP 与时区核验：${target.name}`}
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[460px] p-5"
          >
            <div className="flex items-start justify-between gap-3">
              <div>
                <h2 className="text-[15.5px] font-semibold">出口 IP 与时区核验</h2>
                <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                  {target.name}
                </p>
              </div>
              <button
                type="button"
                aria-label="关闭核验弹窗"
                onClick={onClose}
                className="inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            {/* Exit IP Summary */}
            <div
              className="mt-4 rounded-[12px] p-3.5"
              style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  <Globe className="size-3.5" />
                  当前探测出口
                </span>
                <button
                  type="button"
                  disabled={checking}
                  onClick={handleRecheck}
                  className="inline-flex items-center gap-1 text-[11.5px] font-medium"
                  style={{ color: 'var(--w-brand)' }}
                >
                  <RefreshCw className={`size-3 ${checking ? 'animate-spin' : ''}`} />
                  重新探测
                </button>
              </div>
              <p className="t-mono mt-1.5 text-[15px] font-semibold">{target.exitIp}</p>
              <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                {target.exitCity} · {target.exitIsp}
              </p>
              {target.riskPrevious && (
                <p className="mt-2 inline-flex items-center gap-1 text-[11.5px] font-medium" style={{ color: 'var(--w-warning)' }}>
                  <AlertTriangle className="size-3.5" />
                  上次记录：{target.riskPrevious}
                </p>
              )}
            </div>

            {/* Declared vs Exit comparison */}
            <div className="mt-3.5 flex flex-col gap-2">
              <div
                className="flex items-center justify-between rounded-[10px] px-3.5 py-2.5 text-[12.5px]"
                style={{ border: '1px solid var(--w-border)' }}
              >
                <span style={{ color: 'var(--w-text-muted)' }}>时区</span>
                <div className="t-mono flex items-center gap-2">
                  <span style={{ color: tzMismatch ? 'var(--w-warning)' : 'var(--w-text)' }}>
                    {target.declaredTimezone}
                  </span>
                  {tzMismatch ? (
                    <>
                      <ArrowRight className="size-3.5" style={{ color: 'var(--w-text-faint)' }} />
                      <span style={{ color: 'var(--w-running)' }}>{target.exitTimezone}</span>
                    </>
                  ) : (
                    <AnimatedCheckDraw className="size-4" />
                  )}
                </div>
              </div>

              <div
                className="flex items-center justify-between rounded-[10px] px-3.5 py-2.5 text-[12.5px]"
                style={{ border: '1px solid var(--w-border)' }}
              >
                <span style={{ color: 'var(--w-text-muted)' }}>语言</span>
                <div className="t-mono flex items-center gap-2">
                  <span style={{ color: locMismatch ? 'var(--w-warning)' : 'var(--w-text)' }}>
                    {target.declaredLocale}
                  </span>
                  {locMismatch ? (
                    <>
                      <ArrowRight className="size-3.5" style={{ color: 'var(--w-text-faint)' }} />
                      <span style={{ color: 'var(--w-running)' }}>{target.exitLocale}</span>
                    </>
                  ) : (
                    <AnimatedCheckDraw className="size-4" />
                  )}
                </div>
              </div>
            </div>

            {target.status === 'running' && needsAlign && (
              <p className="mt-3 text-[12px]" style={{ color: 'var(--w-warning)' }}>
                该窗口当前正在运行，对齐后的时区与语言将在下次重启窗口后生效。
              </p>
            )}

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-2 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                关闭
              </button>
              {needsAlign ? (
                <motion.button
                  type="button"
                  whileTap={{ scale: 0.97 }}
                  onClick={() => onAlign(target.id)}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-2 text-[13px] font-medium"
                  style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                >
                  <ShieldCheck className="size-3.5" />
                  <span>按出口一键对齐</span>
                </motion.button>
              ) : (
                <span className="inline-flex items-center gap-1.5 px-2 text-[12.5px] font-medium" style={{ color: 'var(--w-running)' }}>
                  已完全自洽
                </span>
              )}
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Modal 4: BundleModal (§3.4 #3 .whorl encrypted import/export)
   ========================================================================== */
export interface BundleModalProps {
  mode: 'import' | 'export' | null;
  targetName?: string;
  onClose: () => void;
  onSuccess: (mode: 'import' | 'export') => void;
}

export function BundleModal({ mode, targetName, onClose, onSuccess }: BundleModalProps) {
  const [passphrase, setPassphrase] = useState('');
  const [confirmPass, setConfirmPass] = useState('');
  const [includeProxy, setIncludeProxy] = useState(true);
  const [errorText, setErrorText] = useState('');
  const [shakeTick, setShakeTick] = useState(0);

  useEffect(() => {
    if (!mode) return;
    setPassphrase('');
    setConfirmPass('');
    setIncludeProxy(true);
    setErrorText('');
  }, [mode]);

  const handleSubmit = () => {
    if (!mode) return;
    if (passphrase.trim().length < 4) {
      setErrorText('加密口令至少需要 4 位字符');
      setShakeTick((t) => t + 1);
      return;
    }
    if (mode === 'export' && passphrase !== confirmPass) {
      setErrorText('两次输入的加密口令不一致');
      setShakeTick((t) => t + 1);
      return;
    }
    onSuccess(mode);
  };

  return (
    <AnimatePresence>
      {mode && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={mode === 'import' ? '导入 .whorl 加密备份' : '导出 .whorl 加密备份'}
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[420px] p-5"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2.5">
                <div
                  className="flex size-8 items-center justify-center rounded-[9px]"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)' }}
                >
                  {mode === 'import' ? <Upload className="size-4" /> : <FileArchive className="size-4" />}
                </div>
                <div>
                  <h2 className="text-[15px] font-semibold">
                    {mode === 'import' ? '导入加密备份 (.whorl)' : '导出加密备份 (.whorl)'}
                  </h2>
                  <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                    {mode === 'import' ? '从本地 .whorl 归档恢复独立窗口环境' : targetName || '当前选中窗口'}
                  </p>
                </div>
              </div>
              <button
                type="button"
                aria-label="关闭导入导出弹窗"
                onClick={onClose}
                className="inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            <motion.div
              key={`bundle-shake-${shakeTick}`}
              animate={errorText ? { x: ERROR_SHAKE_X } : { x: 0 }}
              transition={{ duration: 0.45 }}
              className="mt-4 flex flex-col gap-3"
            >
              <div className="flex flex-col gap-1.5">
                <label htmlFor="v01-bundle-pass" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  {mode === 'import' ? '解密口令' : '设置归档加密口令'}
                </label>
                <input
                  id="v01-bundle-pass"
                  type="password"
                  autoFocus
                  value={passphrase}
                  onChange={(e) => { setPassphrase(e.target.value); setErrorText(''); }}
                  placeholder="输入至少 4 位口令"
                  className="rounded-[9px] px-3 py-2 text-[13px] outline-none"
                  style={{
                    background: 'var(--w-surface-subtle)',
                    color: 'var(--w-text)',
                    border: errorText ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
                  }}
                />
              </div>

              {mode === 'export' && (
                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-bundle-confirm" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    确认口令
                  </label>
                  <input
                    id="v01-bundle-confirm"
                    type="password"
                    value={confirmPass}
                    onChange={(e) => { setConfirmPass(e.target.value); setErrorText(''); }}
                    placeholder="再次输入以确认"
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none"
                    style={{
                      background: 'var(--w-surface-subtle)',
                      color: 'var(--w-text)',
                      border: errorText ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
                    }}
                  />
                </div>
              )}

              <div
                className="flex items-center justify-between rounded-[10px] px-3 py-2.5"
                style={{ background: 'var(--w-surface-subtle)' }}
              >
                <span className="text-[12.5px]">包含代理节点与鉴权凭据</span>
                <button
                  type="button"
                  role="switch"
                  aria-checked={includeProxy}
                  onClick={() => setIncludeProxy((v) => !v)}
                  className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors"
                  style={{ background: includeProxy ? 'var(--w-running)' : 'var(--w-border-control)' }}
                >
                  <motion.span
                    layout
                    transition={SPRING_GLIDE}
                    className="block size-4 rounded-full bg-white shadow-sm"
                    style={{ marginLeft: includeProxy ? 'auto' : 0 }}
                  />
                </button>
              </div>

              {errorText && (
                <p className="text-[12px] font-medium" style={{ color: 'var(--w-danger)' }}>
                  {errorText}
                </p>
              )}
            </motion.div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-2 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.97 }}
                onClick={handleSubmit}
                className="rounded-[9px] px-4 py-2 text-[13px] font-medium"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {mode === 'import' ? '选择文件并导入' : '加密导出 .whorl'}
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Delete Confirmation Modal (§3.1 Col 5 running-window guard)
   ========================================================================== */
export interface DeleteConfirmModalProps {
  target: V01WindowProfile | null;
  onClose: () => void;
  onConfirm: (id: string, opts?: { skipTrash?: boolean }) => void;
}

export function DeleteConfirmModal({ target, onClose, onConfirm }: DeleteConfirmModalProps) {
  const [skipTrash, setSkipTrash] = useState(false);

  useEffect(() => {
    setSkipTrash(false);
  }, [target?.id]);

  useEffect(() => {
    if (!target) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [target, onClose]);

  const isRunning = target?.status === 'running';
  const sizeBytes = target?.profileSizeBytes ?? 0;

  return (
    <AnimatePresence>
      {target && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4" data-modal-layer="true">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={onClose}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={skipTrash ? '彻底删除窗口' : '移入回收站'}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[400px] p-5"
          >
            <div className="flex items-start gap-3">
              <div
                className="flex size-9 shrink-0 items-center justify-center rounded-[10px]"
                style={
                  skipTrash
                    ? { background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }
                    : { background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)' }
                }
              >
                <Trash2 className="size-4" />
              </div>
              <div className="min-w-0 flex-1">
                <h2 className="text-[15px] font-semibold">
                  {skipTrash ? `彻底删除「${target.name}」？` : `移入回收站「${target.name}」？`}
                </h2>
                {skipTrash ? (
                  <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                    将永久清除本地 Profile 目录（Cookie、登录态与指纹），操作不可恢复。
                  </p>
                ) : (
                  <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                    窗口配置与本地 Profile 目录（Cookie、登录态与指纹）都会保留
                    {sizeBytes > 0 ? `（约 ${fmtDemoBytes(sizeBytes)}）` : ''}
                    ，可随时从回收站恢复。
                  </p>
                )}
              </div>
            </div>

            {isRunning && (
              <div
                className="mt-3.5 flex items-start gap-2 rounded-[10px] px-3 py-2.5 text-[12.5px] font-medium"
                style={{
                  background: 'var(--w-warning-soft)',
                  color: 'var(--w-warning)',
                  border: '1px solid color-mix(in srgb, var(--w-warning) 28%, transparent)'
                }}
              >
                <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                <span>该窗口当前正在运行，执行后将先停止浏览器进程{skipTrash ? '并永久删除数据' : '再移入回收站'}。</span>
              </div>
            )}

            <label
              className="mt-4 flex cursor-pointer items-start gap-2.5 rounded-[10px] px-3 py-2.5 transition-colors hover:bg-[var(--w-surface-subtle)]"
              style={{ border: '1px solid var(--w-border)' }}
            >
              <input
                type="checkbox"
                checked={skipTrash}
                onChange={(e) => setSkipTrash(e.target.checked)}
                className="mt-0.5 size-3.5 shrink-0 accent-[var(--w-danger)]"
              />
              <span className="text-[12.5px] font-medium" style={{ color: skipTrash ? 'var(--w-danger)' : 'var(--w-text-secondary)' }}>
                跳过回收站，立即彻底删除（不可恢复）
              </span>
            </label>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                onClick={() => onConfirm(target.id, { skipTrash })}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium"
                style={
                  skipTrash
                    ? { background: 'var(--w-danger)', color: '#FFFFFF' }
                    : { background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }
                }
              >
                {skipTrash
                  ? isRunning
                    ? '停止并彻底删除'
                    : '彻底删除'
                  : isRunning
                    ? '停止并移入'
                    : '移入回收站'}
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Remove Kernel Confirmation Modal
   ========================================================================== */
export interface RemoveKernelModalProps {
  open: boolean;
  runningCount: number;
  onClose: () => void;
  onConfirm: () => void | Promise<void>;
}

export function RemoveKernelModal({ open, runningCount, onClose, onConfirm }: RemoveKernelModalProps) {
  const [busy, setBusy] = useState(false);

  useEffect(() => { if (!open) setBusy(false); }, [open]);

  const hasRunning = runningCount > 0;

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="移除浏览器内核"
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[390px] p-5"
          >
            <div className="flex items-start gap-3">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-[10px]" style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}>
                <Trash2 className="size-4" />
              </div>
              <div>
                <h2 className="text-[15px] font-semibold">移除浏览器内核？</h2>
                <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  {hasRunning
                    ? `当前有 ${runningCount} 个窗口正在运行，移除内核将先关闭这些窗口并删除本地内核文件，之后需重新下载才能打开窗口。`
                    : '将删除本地已下载的浏览器内核文件，之后需重新下载才能打开窗口。'}
                </p>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)] disabled:opacity-60"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={busy}
                onClick={async () => {
                  if (busy) return;
                  setBusy(true);
                  try {
                    await onConfirm();
                  } finally {
                    setBusy(false);
                  }
                }}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium text-white disabled:opacity-60"
                style={{ background: 'var(--w-danger)' }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>{hasRunning ? '关闭窗口并移除' : '确认移除'}</span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Update Running-Windows Guard Modal (§3.3 #2)
   ========================================================================== */
export interface UpdateGuardModalProps {
  open: boolean;
  runningCount: number;
  targetVersion: string;
  onClose: () => void;
  onConfirm: () => void;
}

export function UpdateGuardModal({
  open,
  runningCount,
  targetVersion,
  onClose,
  onConfirm
}: UpdateGuardModalProps) {
  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="安装更新前确认"
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[410px] p-5"
          >
            <div className="flex items-start gap-3">
              <div
                className="flex size-9 shrink-0 items-center justify-center rounded-[10px]"
                style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }}
              >
                <AlertTriangle className="size-4" />
              </div>
              <div>
                <h2 className="text-[15px] font-semibold">有 {runningCount} 个浏览器窗口正在运行</h2>
                <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  安装更新会先关闭所有运行中的指纹窗口并重启 Whorl，确认继续？
                </p>
                <p
                  className="t-mono mt-2 inline-block break-all rounded-[6px] px-2 py-0.5 text-[11px]"
                  style={{
                    background: 'var(--w-surface-subtle)',
                    color: 'var(--w-text-secondary)',
                    border: '1px solid var(--w-border)'
                  }}
                >
                  目标版本：{targetVersion}
                </p>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                稍后再说
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                onClick={onConfirm}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                关闭窗口并更新
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}