/* ApiVerifyTab.tsx — Tab 3：本地 Rust Core API 命令块、复制与真实读取参数/指纹校验。 */

import { useEffect, useState } from 'react';
import { Check, Copy, Play, Terminal } from 'lucide-react';
import { api, state, subscribeApiState } from '../../lib/api';
import type { VerifyResult } from '../../lib/types';
import { toast } from '../../components/ui';
import { cn } from '../../components/ui/cn';
import { cardCls, cardTitleCls } from './BasicProxyTab';

export interface ApiVerifyTabProps {
  editId: string | null;
}

interface CommandItem { key: string; label: string; command: string }

function CommandBlock({ item }: { item: CommandItem }) {
  const [copied, setCopied] = useState(false);
  const onCopy = async () => {
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(item.command);
      } else {
        const ta = document.createElement('textarea');
        ta.value = item.command;
        document.body.appendChild(ta);
        ta.select();
        document.execCommand?.('copy');
        document.body.removeChild(ta);
      }
      setCopied(true);
      toast('命令已复制', { desc: item.label, type: 'ok', ms: 2000 });
      setTimeout(() => setCopied(false), 1600);
    } catch {
      toast('复制失败，请手动选中复制', { type: 'error' });
    }
  };
  return (
    <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-sm">
      <div className="flex items-center justify-between gap-gutter-sm">
        <span className="font-label text-label-md text-on-surface">{item.label}</span>
        <button
          type="button"
          onClick={() => void onCopy()}
          className="inline-flex items-center gap-1 rounded-full bg-surface-container-lowest border border-outline-variant px-2.5 py-0.5 font-label text-label-sm text-on-surface-variant hover:text-primary hover:border-primary transition-colors duration-state-change"
        >
          {copied ? <Check className="size-3 text-tertiary" /> : <Copy className="size-3" />}
          <span>{copied ? '已复制' : '复制'}</span>
        </button>
      </div>
      <pre className="font-mono text-mono-sm text-on-surface overflow-x-auto whitespace-pre-wrap break-all m-0 leading-5">{item.command}</pre>
    </div>
  );
}

export function ApiVerifyTab({ editId }: ApiVerifyTabProps) {
  const [, setTick] = useState(0);
  useEffect(() => subscribeApiState(() => setTick((n) => n + 1)), []);
  const base = (state.baseUrl || 'http://127.0.0.1:52800').replace(/\/+$/, '');
  const targetId = editId ? encodeURIComponent(editId) : '<window-id>';
  const authLine = 'Authorization: Bearer <local-api-key>';

  const commands: CommandItem[] = [
    {
      key: 'risk',
      label: '出口风险与四线对齐校验',
      command: `curl -X POST "${base}/windows/${targetId}/risk-check" \\\n  -H "${authLine}" \\\n  -H "Content-Type: application/json" \\\n  -d '{"align":true}'`
    },
    {
      key: 'args',
      label: '读取内核启动参数（零 CDP 预览）',
      command: `curl -s "${base}/windows/${targetId}/args" \\\n  -H "${authLine}"`
    },
    {
      key: 'verify',
      label: '读取实际运行指纹并比对期望值',
      command: `curl -s "${base}/windows/${targetId}/verify" \\\n  -H "${authLine}"`
    }
  ];

  const [argsBusy, setArgsBusy] = useState(false);
  const [verifyBusy, setVerifyBusy] = useState(false);
  const [argsText, setArgsText] = useState('');
  const [argsErr, setArgsErr] = useState('');
  const [verifyRes, setVerifyRes] = useState<VerifyResult | null>(null);
  const [verifyErr, setVerifyErr] = useState('');

  const onLoadArgs = async () => {
    if (!editId || argsBusy) return;
    setArgsBusy(true);
    setArgsErr('');
    try {
      const list = await api.windowArgs(editId);
      setArgsText(Array.isArray(list) ? list.join('\n') : JSON.stringify(list, null, 2));
      toast('启动参数读取成功', { desc: `共 ${Array.isArray(list) ? list.length : 0} 项参数`, type: 'ok' });
    } catch (err) {
      setArgsErr(String(err instanceof Error ? err.message : err));
      setArgsText('');
    } finally {
      setArgsBusy(false);
    }
  };

  const onVerify = async () => {
    if (!editId || verifyBusy) return;
    setVerifyBusy(true);
    setVerifyErr('');
    try {
      const res = await api.verify(editId) as VerifyResult;
      setVerifyRes(res);
      toast('指纹实测完成', { desc: `异常项 ${res.fail ?? 0} / 共 ${res.total ?? '-'} 项`, type: (res.fail || 0) === 0 ? 'ok' : 'warning' });
    } catch (err) {
      setVerifyErr(String(err instanceof Error ? err.message : err));
      setVerifyRes(null);
    } finally {
      setVerifyBusy(false);
    }
  };

  return (
    <div className={cardCls}>
      <h2 className={cardTitleCls}>本地 Rust Core API 与验证门禁</h2>
      <p className="font-body text-body-sm text-on-surface-variant">
        生产启动默认零 CDP，通过本地 <code className="font-mono">{base}</code>（Bearer API Key）管理生命周期、启动参数读取与出口风险校验。
        {!editId && <span className="block mt-1 text-primary">新建环境保存后，下方命令中的 &lt;window-id&gt; 将替换为真实环境 ID；编辑态可直接执行实测。</span>}
      </p>

      <div className="flex flex-col gap-gutter-sm">
        {commands.map((c) => <CommandBlock key={c.key} item={c} />)}
      </div>

      <div className="flex flex-wrap items-center gap-gutter-sm font-mono text-mono-sm text-on-surface-variant">
        <span className="rounded-full bg-surface-container-low border border-outline-variant px-gutter-sm py-0.5">L0: whorl verify --fingerprint-explain</span>
        <span className="rounded-full bg-surface-container-low border border-outline-variant px-gutter-sm py-0.5">L1: whorl-detectprobe</span>
      </div>

      <div className="border-t border-outline-variant pt-gutter-md flex flex-col gap-gutter-md">
        <div className="flex flex-wrap items-center gap-gutter-sm">
          <button
            type="button"
            disabled={!editId || argsBusy}
            onClick={() => void onLoadArgs()}
            className="inline-flex items-center gap-gutter-xs rounded-full bg-surface-container-low border border-outline-variant text-on-surface px-gutter-md py-1.5 font-label text-label-md hover:bg-surface-container disabled:opacity-50"
          >
            <Terminal className="size-4 text-primary" aria-hidden="true" />
            <span>{argsBusy ? '读取中…' : '读取启动参数'}</span>
          </button>
          <button
            type="button"
            disabled={!editId || verifyBusy}
            onClick={() => void onVerify()}
            className="inline-flex items-center gap-gutter-xs rounded-full bg-surface-container-lowest border border-primary text-primary px-gutter-md py-1.5 font-label text-label-md hover:bg-surface-low disabled:opacity-50"
          >
            <Play className="size-4" aria-hidden="true" />
            <span>{verifyBusy ? '实测校验中…' : '立即校验实际指纹'}</span>
          </button>
          {!editId && <span className="font-body text-body-sm text-on-surface-variant">保存环境后可执行真实 API 实测。</span>}
        </div>

        {argsErr && <div role="alert" className="rounded bg-error-container/40 border border-error/30 px-gutter-md py-gutter-sm font-mono text-mono-sm text-error">{argsErr}</div>}
        {argsText && (
          <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md">
            <div className="mb-2 font-label text-label-md text-on-surface">实际下发启动参数（<code>GET /windows/{editId}/args</code>）</div>
            <pre data-testid="window-args-output" className="font-mono text-mono-sm text-on-surface overflow-x-auto max-h-72 m-0 whitespace-pre-wrap">{argsText}</pre>
          </div>
        )}

        {verifyErr && <div role="alert" className="rounded bg-error-container/40 border border-error/30 px-gutter-md py-gutter-sm font-mono text-mono-sm text-error">{verifyErr}</div>}
        {verifyRes && (
          <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-sm" data-testid="verify-result-box">
            <div className="flex items-center justify-between">
              <span className="font-label text-label-md text-on-surface">实测指纹摘要</span>
              <span className={cn('rounded-full px-gutter-sm py-0.5 font-label text-label-sm', (verifyRes.fail || 0) === 0 ? 'bg-tertiary-container text-on-tertiary-container' : 'bg-warning-container text-on-warning-container')}>
                {(verifyRes.fail || 0) === 0 ? '通过' : `${verifyRes.fail} 项偏差`} · 共 {verifyRes.total ?? verifyRes.rows?.length ?? '-'} 项
              </span>
            </div>
            <dl className="grid grid-cols-1 sm:grid-cols-2 gap-2 font-mono text-mono-sm">
              <div><dt className="text-on-surface-variant inline">平台: </dt><dd className="inline text-on-surface">{verifyRes.navigator?.platform || '-'}</dd></div>
              <div><dt className="text-on-surface-variant inline">时区: </dt><dd className="inline text-on-surface">{verifyRes.timezone || '-'}</dd></div>
              <div><dt className="text-on-surface-variant inline">CPU/内存: </dt><dd className="inline text-on-surface">{verifyRes.navigator?.hardwareConcurrency ?? '-'} 核 / {verifyRes.navigator?.deviceMemory ?? '-'} GB</dd></div>
              <div><dt className="text-on-surface-variant inline">触控点: </dt><dd className="inline text-on-surface">{verifyRes.navigator?.maxTouchPoints ?? 0}</dd></div>
              <div className="sm:col-span-2 break-all"><dt className="text-on-surface-variant inline">UA: </dt><dd className="inline text-on-surface">{verifyRes.navigator?.userAgent || '-'}</dd></div>
            </dl>
            {verifyRes.rows && verifyRes.rows.length > 0 && (
              <div className="max-h-56 overflow-auto border border-outline-variant rounded">
                <table className="w-full text-left font-mono text-mono-sm">
                  <thead className="bg-surface-container text-on-surface-variant sticky top-0">
                    <tr><th className="px-2 py-1">字段</th><th className="px-2 py-1">期望</th><th className="px-2 py-1">实测</th><th className="px-2 py-1">状态</th></tr>
                  </thead>
                  <tbody>
                    {verifyRes.rows.slice(0, 40).map((r, i) => (
                      <tr key={`${r.field}-${i}`} className="border-t border-outline-variant">
                        <td className="px-2 py-1 text-on-surface">{r.field}</td>
                        <td className="px-2 py-1 text-on-surface-variant break-all">{r.expected}</td>
                        <td className="px-2 py-1 text-on-surface break-all">{r.actual}</td>
                        <td className={cn('px-2 py-1', r.pass ? 'text-tertiary' : 'text-error')}>{r.pass ? 'PASS' : 'FAIL'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
