import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, CheckCircle2, Globe, Info, RefreshCw } from 'lucide-react';
import { api } from '../../lib/api';
import { formatApiError, fmtRiskTime } from '../../lib/format';
import type { RiskCheckResult, RiskEventsResult } from '../../lib/types';
import {
  Badge, Button, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, ErrorBox, toast
} from '../../components/ui';

export interface RiskAlignModalProps {
  open: boolean;
  windowId: string | null;
  windowName?: string;
  onClose: () => void;
  onChanged?: () => void;
}

type RiskWarning = { from?: string; to?: string } | null;

export function RiskAlignModal({ open, windowId, windowName, onClose, onChanged }: RiskAlignModalProps) {
  const [probe, setProbe] = useState<RiskCheckResult | null>(null);
  const [probing, setProbing] = useState(false);
  const [events, setEvents] = useState<RiskEventsResult['events'] | null>(null);
  const [eventsError, setEventsError] = useState('');
  const seqRef = useRef(0);
  const aliveRef = useRef(true);

  const drawEvents = useCallback(async (id: string) => {
    try {
      const d = await api.riskEvents(id);
      if (!aliveRef.current) return;
      setEvents(Array.isArray(d?.events) ? d.events : []);
      setEventsError('');
    } catch (err) {
      if (!aliveRef.current) return;
      setEvents([]);
      setEventsError(formatApiError(err));
    }
  }, []);

  const runProbe = useCallback(async (id: string, opts: Record<string, unknown>, silentAuto = false) => {
    const notify = (title: string, opts?: Parameters<typeof toast>[1]) => { if (!silentAuto) toast(title, opts); };
    const seq = ++seqRef.current;
    setProbing(true);
    try {
      const r = await api.riskCheck(id, opts);
      if (!aliveRef.current || seq !== seqRef.current) return;
      setProbe(r || { checked: false });
      if (r && (r.aligned || r.localeRepaired || r.warning || r.baseline)) onChanged?.();
      await drawEvents(id);
      if (!aliveRef.current || seq !== seqRef.current || !r) return;
      if (r.error) {
        notify('出口探测失败', { desc: String(r.error), type: 'error', dedupeKey: `risk-probe-err-${id}` });
      } else if (r.restartRequired) {
        notify('已更新配置，重启后生效', {
          desc: ['窗口正在运行，重启后生效', r.alignNote || ''].filter(Boolean).join(' · '),
          type: 'info'
        });
      } else if (r.aligned || r.localeRepaired) {
        const parts: string[] = [];
        if (r.aligned) parts.push(`时区 ${r.declaredTimezone || r.exitTimezone || ''}`.trim());
        if (r.localeRepaired) parts.push(`语言已调整为 ${r.declaredLocale || ''}`.trim());
        notify(r.aligned ? '出口时区已对齐' : '窗口语言已对齐', {
          desc: [parts.join(' · '), r.alignNote || ''].filter(Boolean).join(' · ') || '时区与语言配置已更新',
          type: 'ok'
        });
      } else if (r.warning && !r.baseline) {
        const w = (r.warning || {}) as NonNullable<RiskWarning>;
        notify('出口国家变化', { desc: `${w.from || r.from || '?'} → ${w.to || r.to || '?'}`, type: 'error' });
      } else if (!r.checked) {
        notify('未执行出口探测', { desc: r.alignNote || '请确认窗口已绑定代理且未处于直连模式', type: 'info' });
      } else if (!r.timezoneMatch || !r.localeMatch) {
        const diff: string[] = [];
        if (!r.timezoneMatch) diff.push(`出口时区 ${r.exitTimezone || '?'} vs 窗口时区 ${r.declaredTimezone || '?'}`);
        if (!r.localeMatch) diff.push(`窗口语言 ${r.declaredLocale || '?'} 与出口不匹配`);
        notify('时区或语言不一致', { desc: diff.join('；'), type: 'info' });
      } else {
        notify('校验完成：时区与语言一致', {
          desc: [r.exitIp ? `出口 ${r.exitIp}` : '', r.exitTimezone || ''].filter(Boolean).join(' · ') || '无需改动',
          type: 'ok'
        });
      }
    } catch (err) {
      if (!aliveRef.current || seq !== seqRef.current) return;
      const msg = formatApiError(err);
      setProbe({ checked: false, error: msg });
      if (!silentAuto) toast('检测失败', { desc: msg, type: 'error', dedupeKey: `risk-probe-err-${id}` });
    } finally {
      if (aliveRef.current && seq === seqRef.current) setProbing(false);
    }
  }, [drawEvents, onChanged]);

  useEffect(() => {
    aliveRef.current = true;
    if (!open || !windowId) return undefined;
    setProbe(null);
    setEvents(null);
    setEventsError('');
    void drawEvents(windowId);
    void runProbe(windowId, { force: true, align: false }, true);
    return () => { seqRef.current += 1; };
  }, [open, windowId, drawEvents, runProbe]);

  useEffect(() => () => { aliveRef.current = false; }, []);

  const data: RiskCheckResult = probe || { checked: false };
  const probed = Boolean(data.checked && !data.error);
  const geo = [data.country, data.city, data.isp].filter((v) => v != null && String(v).trim() !== '').map(String);
  const warning = (data.warning || null) as NonNullable<RiskWarning>;
  const canForce = Boolean(
    !data.aligned && data.checked && !data.error
    && (
      (!data.timezoneMatch && (data.timezoneManual || data.autoTimezoneFromProxy === false))
      || (!data.localeMatch && data.languageManual)
    )
  );

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o) onClose(); }}>
      <DialogContent size="md">
        <DialogHeader>
          <DialogTitle>出口 IP 与时区对齐</DialogTitle>
          <DialogDescription>
            {windowName ? `${windowName} · ` : ''}经当前窗口绑定代理探测出口 IP 与时区，校验是否与窗口声明的时区/语言一致；不会在代理失败时直连泄漏真实 IP。
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-4" aria-live="polite">
          <div className="rounded-md border border-outline-variant bg-surface-lowest" aria-busy={probing}>
            <div className="flex items-center justify-between gap-2 border-b border-outline-variant px-4 py-2.5">
              <span className="text-title-sm text-on-surface">出口与时区对齐状态</span>
              <div className="flex items-center gap-2">
                {!probed ? (
                  <Badge variant="neutral-pill"><Info className="size-3" aria-hidden="true" />未校验</Badge>
                ) : data.timezoneMatch && data.localeMatch ? (
                  <Badge variant="primary-pill"><CheckCircle2 className="size-3" aria-hidden="true" />已对齐</Badge>
                ) : (
                  <Badge variant="warning"><AlertTriangle className="size-3" aria-hidden="true" />未完全对齐</Badge>
                )}
              </div>
            </div>

            <div className="px-4 py-3 flex flex-col gap-2.5 text-body-sm">
              {probing && !probe ? (
                <p className="text-on-surface-variant">正在经绑定代理探测出口 IP 与时区…</p>
              ) : (
                <dl className="grid grid-cols-[110px_minmax(0,1fr)] gap-x-3 gap-y-2 items-start">
                  <dt className="text-on-surface-variant">出口 IP</dt>
                  <dd className="font-mono text-mono-sm text-on-surface break-all">{data.exitIp || '—'}</dd>
                  {geo.length ? (
                    <>
                      <dt className="text-on-surface-variant">国家 / 城市 / ISP</dt>
                      <dd className="text-on-surface">{geo.join(' / ')}</dd>
                    </>
                  ) : null}
                  <dt className="text-on-surface-variant">出口时区 / 窗口时区</dt>
                  <dd className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-mono-sm text-on-surface">{data.exitTimezone || '—'}</span>
                    <span className="text-on-surface-variant">vs</span>
                    <span className="font-mono text-mono-sm text-on-surface">{data.declaredTimezone || '—'}</span>
                    {probed ? (
                      data.timezoneMatch ? (
                        <Badge variant="primary-pill"><CheckCircle2 className="size-3" aria-hidden="true" />时区一致</Badge>
                      ) : (
                        <Badge variant="warning"><AlertTriangle className="size-3" aria-hidden="true" />时区不一致</Badge>
                      )
                    ) : <Badge variant="neutral-pill">未校验</Badge>}
                  </dd>
                  <dt className="text-on-surface-variant">窗口语言</dt>
                  <dd className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-mono-sm text-on-surface">{data.declaredLocale || '—'}</span>
                    {probed ? (
                      data.localeMatch ? (
                        <Badge variant="primary-pill"><CheckCircle2 className="size-3" aria-hidden="true" />语言一致</Badge>
                      ) : (
                        <Badge variant="warning"><AlertTriangle className="size-3" aria-hidden="true" />语言不一致</Badge>
                      )
                    ) : <Badge variant="neutral-pill">未校验</Badge>}
                  </dd>
                  {data.timezoneManual || data.languageManual || data.autoTimezoneFromProxy === false ? (
                    <>
                      <dt className="text-on-surface-variant">手工锁定</dt>
                      <dd className="text-on-surface-variant">
                        {[
                          data.timezoneManual ? '手工设置时区' : '',
                          data.languageManual ? '手工锁定语言' : '',
                          data.autoTimezoneFromProxy === false ? '已关闭自动对齐' : ''
                        ].filter(Boolean).join(' · ')}
                      </dd>
                    </>
                  ) : null}
                </dl>
              )}

              {data.restartRequired ? (
                <Badge variant="warning" role="status"><AlertTriangle className="size-3" aria-hidden="true" />已更新配置，窗口正在运行，重启后生效</Badge>
              ) : null}
              {data.warning ? (
                <Badge variant="warning">
                  <AlertTriangle className="size-3" aria-hidden="true" />
                  {data.baseline
                    ? `首次记录出口归属地：${warning?.to || data.to || ''}`
                    : `出口国家变化：${warning?.from || data.from || '?'} → ${warning?.to || data.to || '?'}`}
                </Badge>
              ) : null}
              {data.alignNote ? <p className="text-body-sm text-on-surface-variant">{String(data.alignNote)}</p> : null}
              {!probed && !data.error && probe ? (
                <p className="text-body-sm text-on-surface-variant">本次未完成出口探测（请确认窗口已绑定代理且当前不是直连模式）。</p>
              ) : null}
              {data.error ? <ErrorBox title="出口探测失败" description={String(data.error)} compact /> : null}
              {canForce && windowId ? (
                <div className="flex flex-wrap items-center gap-3 pt-2">
                  <Button
                    variant="secondary"
                    size="sm"
                    loading={probing}
                    onClick={() => { void runProbe(windowId, { force: true, align: true, overrideManual: true }); }}
                  >
                    强制对齐（覆盖手工设置）
                  </Button>
                  <span className="text-body-sm text-on-surface-variant">将清除手工时区/语言标记并恢复按出口自动对齐</span>
                </div>
              ) : null}
            </div>
          </div>

          <div className="rounded-md border border-outline-variant bg-surface-lowest">
            <div className="border-b border-outline-variant px-4 py-2.5">
              <span className="text-title-sm text-on-surface">出口归属地变化历史</span>
            </div>
            <div className="px-4 py-3">
              {events === null ? (
                <p className="text-body-sm text-on-surface-variant">读取中…</p>
              ) : eventsError ? (
                <p className="text-body-sm text-error">读取失败：{eventsError}</p>
              ) : events.length === 0 ? (
                <p className="text-body-sm text-on-surface-variant">还没有记录到出口变化（首次检测只记基线，不算变化）。</p>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full text-left text-body-sm">
                    <thead>
                      <tr className="text-label-sm text-on-surface-variant border-b border-outline-variant">
                        <th className="py-1.5 pr-3 font-medium">时间</th>
                        <th className="py-1.5 pr-3 font-medium">从</th>
                        <th className="py-1.5 pr-3 font-medium">到</th>
                        <th className="py-1.5 font-medium">出口 IP</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-outline-variant">
                      {events.slice().reverse().map((e, idx) => (
                        <tr key={idx}>
                          <td className="py-1.5 pr-3 font-mono text-mono-sm text-on-surface-variant">{fmtRiskTime(e.at as string) || '—'}</td>
                          <td className="py-1.5 pr-3 font-mono text-mono-sm text-on-surface">{String(e.from || '—')}</td>
                          <td className="py-1.5 pr-3 font-mono text-mono-sm text-on-surface">{String(e.to || '—')}</td>
                          <td className="py-1.5 font-mono text-mono-sm text-on-surface-variant">{String(e.exitIp || '—')}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </div>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>关闭</Button>
          <Button
            variant="secondary"
            icon={<RefreshCw className="size-3.5" aria-hidden="true" />}
            loading={probing}
            onClick={() => { if (windowId) void runProbe(windowId, { force: true, align: false }); }}
          >
            仅校验
          </Button>
          <Button
            variant="primary"
            icon={<Globe className="size-3.5" aria-hidden="true" />}
            loading={probing}
            onClick={() => { if (windowId) void runProbe(windowId, { force: true, align: true }); }}
          >
            一键对齐时区
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export default RiskAlignModal;
