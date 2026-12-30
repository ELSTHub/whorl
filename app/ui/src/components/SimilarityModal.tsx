import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, Loader2, RefreshCw, ShieldCheck, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { message } from './ui/message';
import { LiveStatus } from './ui';
import { api } from '../lib/api';
import { formatApiError } from '../lib/format';
import type { SimilarityPair, SimilarityReport } from '../lib/types';
import { useQueryClient } from '@tanstack/react-query';
import { queryKeys } from '../queries/keys';
import { EASE_OUT } from './motion';

export const SIMILARITY_THRESHOLDS = [0.7, 0.85, 0.95] as const;

export const SIMILARITY_THRESHOLD_HINTS: Record<string, string> = {
  '0.70': '相似度 ≥ 70% 即报高风险（严格，硬件特征接近也会提示） · 同 Seed 始终报高风险',
  '0.85': '相似度 ≥ 85% 即报高风险（默认，均衡） · 同 Seed 始终报高风险',
  '0.95': '相似度 ≥ 95% 即报高风险（宽松，几乎全维度雷同时提示） · 同 Seed 始终报高风险'
};

const AXIS_LABELS: Record<string, string> = {
  seed: '相同 Seed',
  platform: '操作系统/平台',
  gpu: '显卡 GPU',
  screen: '屏幕分辨率',
  cpuMemory: 'CPU 与内存',
  timezoneLocale: '时区与语言',
  windowSize: '窗口尺寸',
  webRtc: 'WebRTC 策略'
};

export function axisLabel(axis: string): string {
  return AXIS_LABELS[axis] || axis;
}

export function pairNameA(pair: SimilarityPair): string {
  return pair.windowAName || pair.windowA;
}

export function pairNameB(pair: SimilarityPair): string {
  return pair.windowBName || pair.windowB;
}

export interface SimilarityModalProps {
  open: boolean;
  onClose: () => void;
  groupId?: string;
}

export function SimilarityModal({ open, onClose, groupId }: SimilarityModalProps) {
  const queryClient = useQueryClient();
  const [threshold, setThreshold] = useState<number>(0.85);
  const [report, setReport] = useState<SimilarityReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [errorText, setErrorText] = useState('');
  const [regenIds, setRegenIds] = useState<Set<string>>(() => new Set());
  const seqRef = useRef(0);

  const runCheck = useCallback(async (nextThreshold: number) => {
    const seq = ++seqRef.current;
    setLoading(true);
    setErrorText('');
    try {
      const data = await api.getWindowSimilarity({ threshold: nextThreshold, groupId });
      if (seq !== seqRef.current) return;
      setReport(data);
    } catch (err) {
      if (seq !== seqRef.current) return;
      setReport(null);
      setErrorText(formatApiError(err, '相似度检查失败'));
    } finally {
      if (seq === seqRef.current) setLoading(false);
    }
  }, [groupId]);

  useEffect(() => {
    if (!open) {
      seqRef.current += 1;
      return;
    }
    void runCheck(threshold);
  }, [open, threshold, runCheck]);

  const handleRegen = async (windowId: string, windowName: string) => {
    if (regenIds.has(windowId)) return;
    setRegenIds((prev) => new Set(prev).add(windowId));
    try {
      const fn = api.regenerateWindow || api.regenerate;
      await fn.call(api, windowId);
      message.success(`已重随「${windowName}」指纹`);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.similarity.all })
      ]);
      await runCheck(threshold);
    } catch (err) {
      const status = (err as { status?: number; code?: string; body?: { error?: { code?: string } } })?.status;
      const code =
        (err as { code?: string })?.code ||
        (err as { body?: { error?: { code?: string } } })?.body?.error?.code ||
        '';
      if (status === 409 || code === 'proxy_fingerprint_locked') {
        const tip = '已开启「禁止切换代理与指纹」锁定，请先在系统设置中关闭锁定后再重随指纹';
        setErrorText(tip);
        message.warning('指纹已锁定，请先在设置中解锁');
      } else {
        message.error(`重随失败：${formatApiError(err)}`);
      }
    } finally {
      setRegenIds((prev) => {
        const next = new Set(prev);
        next.delete(windowId);
        return next;
      });
    }
  };

  const pairs = report?.highRiskPairs ?? [];
  const hasRisk = pairs.length > 0;
  const maxPct = Math.round(((report?.maxSimilarity ?? 0) || 0) * 100);

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
            onClick={onClose}
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="跨窗口相似度检查"
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="v01-modal relative z-10 flex max-h-[88vh] w-full max-w-[600px] flex-col overflow-hidden"
          >
            <div className="flex items-start justify-between px-5 py-4" style={{ borderBottom: '1px solid var(--w-border)' }}>
              <div>
                <h2 className="text-[15.5px] font-semibold">相似度检查</h2>
                <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                  检查多窗口是否共享相同 Seed 或过多指纹维度，降低账号关联风险
                </p>
              </div>
              <button
                type="button"
                aria-label="关闭相似度检查"
                onClick={onClose}
                className="inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            <div className="flex flex-col gap-4 overflow-y-auto px-5 py-4">
              <div className="flex flex-col gap-1.5">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="flex items-center gap-2">
                    <span id="v01-similarity-threshold-label" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                      告警阈值
                    </span>
                    <div className="flex items-center gap-1 rounded-[10px] p-1" style={{ background: 'var(--w-surface-subtle)' }} role="group" aria-labelledby="v01-similarity-threshold-label">
                      {SIMILARITY_THRESHOLDS.map((t) => {
                        const active = Math.abs(threshold - t) < 1e-9;
                        return (
                          <button
                            key={t}
                            type="button"
                            aria-pressed={active}
                            disabled={loading}
                            onClick={() => setThreshold(t)}
                            className="rounded-[7px] px-3 py-1 text-[12px] font-medium transition-colors disabled:opacity-60"
                            style={{
                              background: active ? 'var(--w-surface)' : 'transparent',
                              color: active ? 'var(--w-text)' : 'var(--w-text-muted)',
                              boxShadow: active ? '0 1px 2px rgba(0,0,0,0.06)' : 'none'
                            }}
                          >
                            {t.toFixed(2)}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={loading}
                    onClick={() => void runCheck(threshold)}
                    className="inline-flex items-center gap-1.5 rounded-[8px] px-3 py-1.5 text-[12px] font-medium hover:bg-[var(--w-surface-subtle)] disabled:opacity-60"
                    style={{ color: 'var(--w-brand)', border: '1px solid var(--w-border)' }}
                  >
                    <RefreshCw className={`size-3.5 ${loading ? 'animate-spin' : ''}`} />
                    <span>重新检查</span>
                  </button>
                </div>
                <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                  {SIMILARITY_THRESHOLD_HINTS[threshold.toFixed(2)]}
                </p>
              </div>

              <LiveStatus politeness="assertive" active={Boolean(errorText)}>
                {errorText && (
                  <div
                    className="flex items-start gap-2 rounded-[10px] px-3 py-2.5 text-[12.5px]"
                    style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }}
                  >
                    <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                    <span>{errorText}</span>
                  </div>
                )}
              </LiveStatus>

              {report && (
                <div className="grid grid-cols-3 gap-2.5">
                  <div className="rounded-[10px] px-3 py-2.5" style={{ background: 'var(--w-surface-subtle)' }}>
                    <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>检查窗口数</p>
                    <p className="t-nums mt-0.5 text-[18px] font-semibold">{report.totalWindows}</p>
                  </div>
                  <div className="rounded-[10px] px-3 py-2.5" style={{ background: 'var(--w-surface-subtle)' }}>
                    <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>检查对数</p>
                    <p className="t-nums mt-0.5 text-[18px] font-semibold">{report.checkedPairs}</p>
                  </div>
                  <div className="rounded-[10px] px-3 py-2.5" style={{ background: 'var(--w-surface-subtle)' }}>
                    <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>最高相似度</p>
                    <p className="t-nums mt-0.5 text-[18px] font-semibold">{maxPct}%</p>
                  </div>
                </div>
              )}

              <LiveStatus politeness="polite">
                {loading && !report ? (
                  <div className="flex items-center justify-center gap-2 py-10 text-[13px]" style={{ color: 'var(--w-text-muted)' }}>
                    <Loader2 className="size-4 animate-spin" />
                    <span>正在检查窗口指纹相似度…</span>
                  </div>
                ) : !report && !errorText ? null : hasRisk ? (
                  <div className="flex items-center gap-2 text-[12.5px] font-medium" style={{ color: 'var(--w-danger)' }}>
                    <AlertTriangle className="size-3.5" />
                    <span>发现 {pairs.length} 对高关联风险窗口</span>
                  </div>
                ) : report ? (
                  <div
                    className="flex items-center gap-2.5 rounded-[12px] px-4 py-5 text-[13px] font-medium"
                    style={{ background: 'var(--w-running-soft)', color: 'var(--w-running)' }}
                  >
                    <ShieldCheck className="size-5 shrink-0" />
                    <div>
                      <p>通过：未发现高关联风险窗口对</p>
                      <p className="mt-0.5 text-[11.5px] font-normal opacity-80">
                        当前阈值 {report.threshold.toFixed(2)} 下，各窗口指纹保持独立
                      </p>
                    </div>
                  </div>
                ) : null}
              </LiveStatus>

              {hasRisk && (
                <div className="flex flex-col gap-2.5">
                  {pairs.map((pair) => {
                    const bName = pairNameB(pair);
                    const busy = regenIds.has(pair.windowB);
                    return (
                      <div
                        key={`${pair.windowA}-${pair.windowB}`}
                        className="rounded-[12px] p-3.5"
                        style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}
                      >
                        <div className="flex items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-[13px] font-semibold">
                              {pairNameA(pair)} ↔ {bName}
                            </p>
                            <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px]">
                              <span
                                className="t-mono rounded-full px-2 py-0.5 font-semibold"
                                style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}
                              >
                                {Math.round(pair.score * 100)}%
                              </span>
                              {pair.sameSeed && (
                                <span
                                  className="rounded-full px-2 py-0.5 font-medium"
                                  style={{ background: 'var(--w-danger)', color: '#fff' }}
                                >
                                  同 Seed
                                </span>
                              )}
                              {(pair.sharedAxes || []).map((ax) => (
                                <span
                                  key={ax}
                                  className="rounded-full px-2 py-0.5"
                                  style={{ background: 'var(--w-surface)', color: 'var(--w-text-secondary)' }}
                                >
                                  {axisLabel(ax)}
                                </span>
                              ))}
                            </div>
                          </div>
                          <button
                            type="button"
                            disabled={busy}
                            title={`为「${bName}」重新生成随机 Seed`}
                            onClick={() => void handleRegen(pair.windowB, bName)}
                            className="inline-flex shrink-0 items-center gap-1.5 rounded-[8px] px-3 py-1.5 text-[12px] font-medium disabled:opacity-60"
                            style={{
                              background: 'var(--w-surface)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          >
                            {busy ? <Loader2 className="size-3 animate-spin" /> : <RefreshCw className="size-3" />}
                            <span>重随 Seed</span>
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
