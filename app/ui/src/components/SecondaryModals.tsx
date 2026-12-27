import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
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
import { api } from '../lib/api';
import { formatApiError, fmtRiskTime } from '../lib/format';
import { DEFAULT_KERNEL_LABEL, downloadDefaultKernel } from '../lib/kernel-download';
import type { RiskCheckResult, WindowModel } from '../lib/types';
import { queryKeys } from '../queries/keys';
import { AnimatedCheckDraw } from './AnimatedIcons';
import { EASE_OUT, ERROR_SHAKE_X, SPRING_GLIDE } from './motion';
import { isWindowRunning } from './WindowsWorkbench';

/* ==========================================================================
   Modal 1: KernelOnboardingModal (§3.4 #1)
   ========================================================================== */
export interface KernelOnboardingModalProps {
  open: boolean;
  onComplete?: () => void;
  onClose: () => void;
}

export function KernelOnboardingModal({ open, onComplete, onClose }: KernelOnboardingModalProps) {
  const queryClient = useQueryClient();
  const [stage, setStage] = useState<'idle' | 'downloading' | 'verifying' | 'done' | 'error'>('idle');
  const [progress, setProgress] = useState(0);
  const [errText, setErrText] = useState('');
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    if (!open) {
      abortRef.current?.abort();
      abortRef.current = null;
      setStage('idle');
      setProgress(0);
      setErrText('');
    }
  }, [open]);

  useEffect(() => () => abortRef.current?.abort(), []);

  const handleStart = async () => {
    abortRef.current?.abort();
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    setErrText('');
    setProgress(0);
    setStage('downloading');
    try {
      await downloadDefaultKernel(false, {
        signal: ctrl.signal,
        onProgress: (pct, note) => {
          if (ctrl.signal.aborted) return;
          setProgress(pct);
          if (note.includes('校验')) setStage('verifying');
          else setStage('downloading');
        }
      });
      if (ctrl.signal.aborted) return;
      setProgress(100);
      setStage('done');
      void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
      window.setTimeout(() => {
        if (!ctrl.signal.aborted) onComplete?.();
      }, 600);
    } catch (err) {
      if (ctrl.signal.aborted) return;
      setStage('error');
      setErrText(formatApiError(err, '内核下载失败'));
    }
  };

  const busy = stage === 'downloading' || stage === 'verifying' || stage === 'done';

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="fixed inset-0 bg-black/40 backdrop-blur-[2px]" />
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
              aria-label="关闭内核引导"
              onClick={onClose}
              className="absolute right-3.5 top-3.5 inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
              style={{ color: 'var(--w-text-muted)' }}
            >
              <X className="size-4" />
            </button>

            <div className="mx-auto flex size-12 items-center justify-center rounded-[14px]" style={{ background: 'var(--w-brand-soft)', color: 'var(--w-brand)' }}>
              {stage === 'done' ? <AnimatedCheckDraw className="size-6" /> : <Download className="size-5" />}
            </div>

            <h2 className="mt-4 text-[16px] font-semibold">安装浏览器内核</h2>
            <p className="mt-1.5 text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
              首次启动需下载浏览器内核
            </p>
            <p className="t-mono mt-1.5 text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
              {DEFAULT_KERNEL_LABEL}
            </p>

            {stage !== 'idle' && (
              <div className="mt-5 text-left">
                <div className="flex items-center justify-between text-[12px]">
                  <span style={{ color: stage === 'error' ? 'var(--w-danger)' : 'var(--w-text-secondary)' }}>
                    {stage === 'downloading' && '正在下载…'}
                    {stage === 'verifying' && '校验中…'}
                    {stage === 'done' && '安装完成'}
                    {stage === 'error' && (errText || '下载连接中断，请检查网络后重试')}
                  </span>
                  <span className="t-mono font-semibold shrink-0 ml-2">
                    <NumberFlow value={progress} />%
                  </span>
                </div>
                <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full" style={{ background: 'var(--w-surface-subtle)' }}>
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
                disabled={busy}
                onClick={() => void handleStart()}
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
   Modal 2: RiskCheckModal (§3.4 #2)
   ========================================================================== */
export interface RiskCheckModalProps {
  target: WindowModel | null;
  onClose: () => void;
  onAlign?: (id: string) => void | Promise<void>;
}

export function RiskCheckModal({ target, onClose, onAlign }: RiskCheckModalProps) {
  const queryClient = useQueryClient();
  const [probe, setProbe] = useState<RiskCheckResult | null>(null);
  const [checking, setChecking] = useState(false);
  const [aligning, setAligning] = useState(false);
  const seqRef = useRef(0);

  const runProbe = useCallback(async (win: WindowModel, align = false) => {
    const seq = ++seqRef.current;
    if (align) setAligning(true);
    else setChecking(true);
    try {
      const r = await api.riskCheck(win.id, align ? { align: true, overrideManual: true } : { force: true });
      if (seq !== seqRef.current) return;
      setProbe(r || { checked: false });
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      if (align) {
        if (r?.error) toast.error('一键对齐失败', { description: String(r.error) });
        else if (r?.restartRequired) toast.info('已对齐配置，重启窗口后生效');
        else toast.success('已按出口 IP 对齐时区与语言');
      }
    } catch (err) {
      if (seq !== seqRef.current) return;
      const msg = formatApiError(err, '出口探测失败');
      setProbe({ checked: false, error: msg });
      toast.error(align ? '对齐失败' : '出口探测失败', { description: msg });
    } finally {
      if (seq === seqRef.current) {
        setChecking(false);
        setAligning(false);
      }
    }
  }, []);

  useEffect(() => {
    if (!target) {
      seqRef.current += 1;
      setProbe(null);
      setChecking(false);
      setAligning(false);
      return;
    }
    void runProbe(target, false);
  }, [target, runProbe]);

  const declaredTz = probe?.declaredTimezone ?? target?.timezone ?? '';
  const declaredLoc = probe?.declaredLocale ?? target?.languageView ?? '';
  const exitTz = probe?.exitTimezone || '';
  const tzMismatch = probe?.timezoneMatch === false || Boolean(exitTz && declaredTz && exitTz !== declaredTz);
  const locMismatch = probe?.localeMatch === false;
  const warnObj = (probe?.warning && typeof probe.warning === 'object' ? probe.warning : null) as { from?: string; to?: string; baseline?: boolean } | null;
  const nonBaselineWarn = Boolean(warnObj && !probe?.baseline && !warnObj.baseline);
  const riskChanged = !probe?.aligned && (nonBaselineWarn || (!probe?.checked && (target?.risk?.count ?? 0) > 0));
  const needsAlign = Boolean(probe && !probe.error && (tzMismatch || locMismatch || riskChanged));
  const prevText = warnObj?.from
    ? `${warnObj.from} → ${warnObj.to || '?'}`
    : target?.risk?.last?.from
      ? `${target.risk.last.from} → ${target.risk.last.to || '?'}`
      : '';

  return (
    <AnimatePresence>
      {target && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={onClose} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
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
                <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>{target.name}</p>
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

            <div className="mt-4 rounded-[12px] p-3.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  <Globe className="size-3.5" />
                  当前探测出口
                </span>
                <button
                  type="button"
                  disabled={checking || aligning}
                  onClick={() => void runProbe(target, false)}
                  className="inline-flex items-center gap-1 text-[11.5px] font-medium disabled:opacity-50"
                  style={{ color: 'var(--w-brand)' }}
                >
                  <RefreshCw className={`size-3 ${checking ? 'animate-spin' : ''}`} />
                  重新探测
                </button>
              </div>
              <p className="t-mono mt-1.5 text-[15px] font-semibold">
                {checking && !probe ? '正在探测…' : probe?.exitIp || target.proxy?.exitIp || '未探测到出口 IP'}
              </p>
              <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                {probe?.error
                  ? probe.error
                  : [probe?.country, probe?.city, probe?.isp].filter(Boolean).join(' · ') || '直连或尚未返回地理信息'}
              </p>
              {(probe?.baseline || prevText) && (
                <p className="mt-2 inline-flex items-center gap-1 text-[11.5px] font-medium" style={{ color: 'var(--w-warning)' }}>
                  <AlertTriangle className="size-3.5" />
                  {probe?.baseline ? '已记录当前出口为基线' : `上次记录变化：${prevText}`}
                  {target.risk?.last?.at ? ` · ${fmtRiskTime(target.risk.last.at)}` : ''}
                </p>
              )}
            </div>

            <div className="mt-3.5 flex flex-col gap-2">
              <div className="flex items-center justify-between rounded-[10px] px-3.5 py-2.5 text-[12.5px]" style={{ border: '1px solid var(--w-border)' }}>
                <span style={{ color: 'var(--w-text-muted)' }}>时区</span>
                <div className="t-mono flex items-center gap-2">
                  <span style={{ color: tzMismatch ? 'var(--w-warning)' : 'var(--w-text)' }}>{declaredTz || '跟随出口'}</span>
                  {tzMismatch && exitTz ? (
                    <>
                      <ArrowRight className="size-3.5" style={{ color: 'var(--w-text-faint)' }} />
                      <span style={{ color: 'var(--w-running)' }}>{exitTz}</span>
                    </>
                  ) : (
                    <AnimatedCheckDraw className="size-4" />
                  )}
                </div>
              </div>

              <div className="flex items-center justify-between rounded-[10px] px-3.5 py-2.5 text-[12.5px]" style={{ border: '1px solid var(--w-border)' }}>
                <span style={{ color: 'var(--w-text-muted)' }}>语言</span>
                <div className="t-mono flex items-center gap-2">
                  <span style={{ color: locMismatch ? 'var(--w-warning)' : 'var(--w-text)' }}>{declaredLoc || '跟随出口'}</span>
                  {locMismatch ? (
                    <span className="text-[11px]" style={{ color: 'var(--w-warning)' }}>与出口地区不匹配</span>
                  ) : (
                    <AnimatedCheckDraw className="size-4" />
                  )}
                </div>
              </div>
            </div>

            {probe?.alignNote && (
              <p className="mt-3 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>{probe.alignNote}</p>
            )}

            {isWindowRunning(target) && needsAlign && (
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
                  disabled={aligning}
                  onClick={async () => {
                    if (onAlign) {
                      setAligning(true);
                      try {
                        await onAlign(target.id);
                      } finally {
                        setAligning(false);
                      }
                    } else {
                      await runProbe(target, true);
                    }
                  }}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-2 text-[13px] font-medium disabled:opacity-60"
                  style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                >
                  {aligning ? <Loader2 className="size-3.5 animate-spin" /> : <ShieldCheck className="size-3.5" />}
                  <span>按出口一键对齐</span>
                </motion.button>
              ) : probe && !checking && !probe.error && probe.checked !== false ? (
                <span className="inline-flex items-center gap-1.5 px-2 text-[12.5px] font-medium" style={{ color: 'var(--w-running)' }}>
                  已完全自洽
                </span>
              ) : null}
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

/* ==========================================================================
   Modal 3: BundleModal (§3.4 #3 .whorl encrypted import/export)
   ========================================================================== */
export interface BundleModalProps {
  mode: 'import' | 'export' | null;
  targetWindow?: WindowModel | null;
  targetName?: string;
  onClose: () => void;
  onSuccess?: (mode: 'import' | 'export') => void;
}

function triggerBlobDownload(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function BundleModal({ mode, targetWindow = null, targetName, onClose, onSuccess }: BundleModalProps) {
  const queryClient = useQueryClient();
  const [passphrase, setPassphrase] = useState('');
  const [confirmPass, setConfirmPass] = useState('');
  const [includeProxy, setIncludeProxy] = useState(true);
  const [errorText, setErrorText] = useState('');
  const [, setShakeTick] = useState(0);
  const [busy, setBusy] = useState(false);
  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const passphraseError = [...passphrase].length < 8
    ? '加密口令至少需要 8 个字符'
    : new TextEncoder().encode(passphrase).length > 1024 ? '加密口令不能超过 1024 字节' : '';

  useEffect(() => {
    if (!mode) return;
    setPassphrase('');
    setConfirmPass('');
    setIncludeProxy(true);
    setErrorText('');
    setSelectedFile(null);
    setBusy(false);
  }, [mode, targetWindow?.id]);

  const doExport = async () => {
    if (!targetWindow) {
      setErrorText('缺少要导出的窗口目标');
      return;
    }
    setBusy(true);
    setErrorText('');
    try {
      const res = await api.exportWindowBundle(targetWindow.id, { passphrase, includeProxy });
      if (res.mock) {
        toast.info('演示模式没有生成真实加密归档');
      } else {
        triggerBlobDownload(res.blob, res.filename || `${targetWindow.name}.whorl`);
        toast.success(`已生成「${targetWindow.name}」加密归档`);
      }
      onSuccess?.('export');
      onClose();
    } catch (err) {
      setErrorText(formatApiError(err, '导出备份失败'));
    } finally {
      setBusy(false);
    }
  };

  const doImport = async (file: File) => {
    setBusy(true);
    setErrorText('');
    try {
      const res = await api.importWindowBundle({ file, passphrase, includeProxy });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.proxies.all })
      ]);
      if (res.mock) {
        toast.info('演示模式没有恢复实际浏览器数据');
      } else {
        toast.success(res.window?.name ? `已导入窗口「${res.window.name}」` : '已导入加密备份');
      }
      onSuccess?.('import');
      onClose();
    } catch (err) {
      setErrorText(formatApiError(err, '导入备份失败'));
      setShakeTick((t) => t + 1);
    } finally {
      setBusy(false);
    }
  };

  const handleSubmit = () => {
    if (!mode || busy) return;
    if (passphraseError) {
      setErrorText(passphraseError);
      setShakeTick((t) => t + 1);
      return;
    }
    if (mode === 'export' && passphrase !== confirmPass) {
      setErrorText('两次输入的加密口令不一致');
      setShakeTick((t) => t + 1);
      return;
    }
    if (mode === 'export') {
      void doExport();
    } else if (selectedFile) {
      void doImport(selectedFile);
    } else {
      fileInputRef.current?.click();
    }
  };

  return (
    <AnimatePresence>
      {mode && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={() => { if (!busy) onClose(); }} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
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
                <div className="flex size-8 items-center justify-center rounded-[9px]" style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)' }}>
                  {mode === 'import' ? <Upload className="size-4" /> : <FileArchive className="size-4" />}
                </div>
                <div>
                  <h2 className="text-[15px] font-semibold">{mode === 'import' ? '导入加密备份 (.whorl)' : '导出加密备份 (.whorl)'}</h2>
                  <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                    {mode === 'import' ? '从本地 .whorl 归档恢复独立窗口环境' : targetName || targetWindow?.name || '当前选中窗口'}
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

            <input
              ref={fileInputRef}
              type="file"
              accept=".whorl,application/octet-stream"
              className="hidden"
              aria-label="选择 .whorl 备份文件"
              onChange={(e) => {
                const f = e.target.files?.[0] || null;
                e.target.value = '';
                if (!f) return;
                setSelectedFile(f);
                if (!passphraseError) void doImport(f);
              }}
            />

            <motion.div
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
                  autoComplete="new-password"
                  autoFocus
                  value={passphrase}
                  onChange={(e) => { setPassphrase(e.target.value); setErrorText(''); }}
                  placeholder="输入至少 8 个字符"
                  className="rounded-[9px] px-3 py-2 text-[13px] outline-none"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: errorText ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}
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
                    autoComplete="new-password"
                    value={confirmPass}
                    onChange={(e) => { setConfirmPass(e.target.value); setErrorText(''); }}
                    placeholder="再次输入以确认"
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none"
                    style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: errorText ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}
                  />
                </div>
              )}

              {mode === 'import' && (
                <button
                  type="button"
                  onClick={() => fileInputRef.current?.click()}
                  className="flex items-center justify-between rounded-[10px] px-3 py-2 text-left text-[12px] transition-colors hover:bg-[var(--w-surface-hover)]"
                  style={{ border: '1px dashed var(--w-border-strong)', color: 'var(--w-text-secondary)' }}
                >
                  <span className="truncate">{selectedFile ? selectedFile.name : '点击选择 .whorl 文件（选完自动导入）'}</span>
                  <FileArchive className="size-3.5 shrink-0" />
                </button>
              )}

              <div className="flex items-center justify-between rounded-[10px] px-3 py-2.5" style={{ background: 'var(--w-surface-subtle)' }}>
                <span className="text-[12.5px]">包含代理节点与鉴权凭据</span>
                <button
                  type="button"
                  role="switch"
                  aria-label="包含代理节点与鉴权凭据"
                  aria-checked={includeProxy}
                  onClick={() => setIncludeProxy((v) => !v)}
                  className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors"
                  style={{ background: includeProxy ? 'var(--w-running)' : 'var(--w-border-strong)' }}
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
                <p role="alert" className="text-[12px] font-medium" style={{ color: 'var(--w-danger)' }}>{errorText}</p>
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
                disabled={busy}
                onClick={handleSubmit}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-2 text-[13px] font-medium disabled:opacity-60"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>{mode === 'import' ? '选择文件并导入' : '加密导出 .whorl'}</span>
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
  target: WindowModel | null;
  onClose: () => void;
  onConfirm?: (id: string) => void | Promise<void>;
}

export function DeleteConfirmModal({ target, onClose, onConfirm }: DeleteConfirmModalProps) {
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);

  useEffect(() => { setBusy(false); }, [target?.id]);

  const handleConfirm = async () => {
    if (!target || busy) return;
    if (onConfirm) {
      await onConfirm(target.id);
      onClose();
      return;
    }
    setBusy(true);
    try {
      if (isWindowRunning(target)) {
        await api.closeWindow(target.id).catch(() => {});
      }
      await api.deleteWindow(target.id);
      await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      toast.success(`已删除「${target.name}」`);
      onClose();
    } catch (err) {
      toast.error('删除窗口失败', { description: formatApiError(err) });
      setBusy(false);
    }
  };

  return (
    <AnimatePresence>
      {target && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={() => { if (!busy) onClose(); }} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="确认删除窗口"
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
                <h2 className="text-[15px] font-semibold">删除窗口「{target.name}」？</h2>
                <p className="mt-1 text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
                  {isWindowRunning(target)
                    ? '该窗口当前正在运行。继续操作将先强制关闭该浏览器进程，并永久清除其本地 Profile 数据。'
                    : '此操作会永久删除该环境的本地 Profile 与缓存数据，无法撤销。'}
                </p>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={busy}
                onClick={() => void handleConfirm()}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium text-white disabled:opacity-60"
                style={{ background: 'var(--w-danger)' }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>{isWindowRunning(target) ? '停止并删除' : '确认删除'}</span>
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
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={() => { if (!busy) onClose(); }} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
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
  onConfirm: () => void | Promise<void>;
}

export function UpdateGuardModal({ open, runningCount, targetVersion, onClose, onConfirm }: UpdateGuardModalProps) {
  const [busy, setBusy] = useState(false);

  useEffect(() => { if (!open) setBusy(false); }, [open]);

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={() => { if (!busy) onClose(); }} className="fixed inset-0 bg-black/35 backdrop-blur-[2px]" />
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
              <div className="flex size-9 shrink-0 items-center justify-center rounded-[10px]" style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }}>
                <AlertTriangle className="size-4" />
              </div>
              <div>
                <h2 className="text-[15px] font-semibold">有 {runningCount} 个浏览器窗口正在运行</h2>
                <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-muted)' }}>
                  安装更新会先关闭所有运行中的指纹窗口并重启 Whorl，确认继续？
                </p>
                <p
                  className="t-mono mt-2 inline-block break-all rounded-[6px] px-2 py-0.5 text-[11px]"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
                >
                  目标版本：{targetVersion}
                </p>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                稍后再说
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.96 }}
                disabled={busy}
                onClick={async () => {
                  if (busy) return;
                  setBusy(true);
                  try { await onConfirm(); } finally { setBusy(false); }
                }}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium disabled:opacity-60"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>关闭窗口并更新</span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
