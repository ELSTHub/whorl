import { useEffect, useState } from 'react';
import { Copy } from 'lucide-react';
import { api, state as apiState } from '../../lib/api';
import { copyText, formatApiError, fmtTime } from '../../lib/format';
import type { VerifyResult } from '../../lib/types';
import {
  Button, ConfirmDialog, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, ErrorBox, toast
} from '../../components/ui';

export interface ArgsModalProps {
  open: boolean;
  windowId: string | null;
  onClose: () => void;
}

export function ArgsModal({ open, windowId, onClose }: ArgsModalProps) {
  const [args, setArgs] = useState<string[] | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    let alive = true;
    if (!open || !windowId) return undefined;
    setArgs(null);
    setError('');
    setLoading(true);
    api.windowArgs(windowId)
      .then((a) => { if (alive) setArgs(Array.isArray(a) ? a : []); })
      .catch((e) => { if (alive) setError(formatApiError(e)); })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [open, windowId]);

  const list = args || [];
  const cmdLine = 'chrome ' + list.join(' ');

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o) onClose(); }}>
      <DialogContent size="md">
        <DialogHeader>
          <DialogTitle>启动参数</DialogTitle>
          <DialogDescription>内核实际收到的命令行，仅本机可见</DialogDescription>
        </DialogHeader>
        <DialogBody className="space-y-3">
          {loading ? (
            <p className="text-body-sm text-on-surface-variant" aria-busy="true">正在读取启动参数…</p>
          ) : error ? (
            <ErrorBox title="读取启动参数失败" description={error} compact />
          ) : (
            <div className="relative rounded-md border border-outline-variant bg-surface-low p-4 pr-24 overflow-x-auto">
              <Button
                variant="secondary"
                size="sm"
                className="absolute right-3 top-3"
                icon={<Copy className="size-3.5" aria-hidden="true" />}
                onClick={() => { void copyText(cmdLine); }}
              >
                复制
              </Button>
              <pre className="font-mono text-mono-sm text-on-surface whitespace-pre-wrap break-all">
                <span className="text-primary">$</span> chrome {list.map((a, i) => (
                  <span key={`${i}-${a}`}>{i > 0 ? ' \\\n    ' : ''}{a}</span>
                ))}
              </pre>
            </div>
          )}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>关闭</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export interface VerifyModalProps {
  open: boolean;
  windowId: string | null;
  onClose: () => void;
}

export function VerifyModal({ open, windowId, onClose }: VerifyModalProps) {
  const [result, setResult] = useState<VerifyResult | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    let alive = true;
    if (!open || !windowId) return undefined;
    setResult(null);
    setError('');
    setLoading(true);
    api.verify(windowId)
      .then((v) => { if (alive) setResult(v as VerifyResult); })
      .catch((e) => {
        if (!alive) return;
        const msg = formatApiError(e);
        setError(msg);
        toast('校验失败', { desc: msg, type: 'error', dedupeKey: `verify-err-${windowId}` });
      })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [open, windowId]);

  const nav = result?.navigator || {};
  const webgl = result?.webgl || {};
  const items: Array<[string, string]> = result ? [
    ['navigator.userAgent', String(nav.userAgent ?? '')],
    ['navigator.platform', String(nav.platform ?? '')],
    ['hardwareConcurrency', String(nav.hardwareConcurrency ?? 0)],
    ['deviceMemory', String(nav.deviceMemory ?? 0) + ' GB'],
    ['maxTouchPoints', String(nav.maxTouchPoints ?? 0)],
    ['languages', Array.isArray(nav.languages) ? nav.languages.join(', ') : String(nav.languages ?? '')],
    ['WebGL vendor', String(webgl.vendor ?? '')],
    ['WebGL renderer', String(webgl.renderer ?? '')],
    ['Intl timezone', String(result.timezone ?? '')],
    ['WebRTC', String(result.webrtc ?? '')]
  ] : [];

  const all = Array.isArray(result?.rows) ? result.rows : [];
  const failed = all.filter((r) => {
    if (!r) return false;
    if (typeof r.pass === 'boolean') return !r.pass;
    return String(r.expected) !== String(r.actual);
  });
  const offline = apiState.mockMode === 'on' || apiState.degraded;

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o) onClose(); }}>
      <DialogContent size="lg">
        <DialogHeader>
          <DialogTitle>指纹校验</DialogTitle>
          <DialogDescription>从运行中的内核读回实际值，与配置逐项比对</DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-4">
          {loading ? (
            <p className="text-body-sm text-on-surface-variant" aria-busy="true">正在从内核读回指纹…</p>
          ) : error ? (
            <ErrorBox title="指纹校验失败" description={error} compact />
          ) : result ? (
            <>
              <dl className="grid grid-cols-1 sm:grid-cols-[160px_minmax(0,1fr)] gap-x-4 gap-y-2 rounded-md border border-outline-variant bg-surface-low p-3.5 text-body-sm">
                {items.map(([k, val]) => (
                  <div key={k} className="contents">
                    <dt className="text-on-surface-variant">{k}</dt>
                    <dd className="font-mono text-mono-sm text-on-surface break-all">{val || '—'}</dd>
                  </div>
                ))}
              </dl>

              {failed.length ? (
                <div className="rounded-md border border-error/30 bg-error-container/40 p-3.5">
                  <div className="text-title-sm text-on-surface">不一致字段 {failed.length} / {all.length}</div>
                  <dl className="mt-2 grid grid-cols-1 gap-2 text-body-sm">
                    {failed.map((r, i) => (
                      <div key={`${r.field}-${i}`}>
                        <dt className="font-mono text-mono-sm font-medium text-on-surface">{r.field}</dt>
                        <dd className="text-on-surface-variant break-all">
                          期望 {r.expected} · 实测 {r.actual}{r.note ? ` · ${r.note}` : ''}
                        </dd>
                      </div>
                    ))}
                  </dl>
                </div>
              ) : all.length ? (
                <p className="text-body-sm text-tertiary">本次 {all.length} 项比对全部一致。</p>
              ) : (
                <p className="text-body-sm text-on-surface-variant">
                  本次没有逐项比对结果（{offline ? '离线演示数据不做比对' : '服务端未返回 rows'}），上面只有读回值，不构成"一致"的结论。
                </p>
              )}
              <p className="text-body-sm text-on-surface-variant">
                校验时间 {result.checkedAt ? fmtTime(result.checkedAt) : '—'}；校验发现问题时，本节会列出不一致的字段；窗口列表不额外做风险标记。
              </p>
            </>
          ) : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>关闭</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export interface ResetFingerprintModalProps {
  open: boolean;
  ids: string[];
  onClose: () => void;
  onDone?: () => void;
}

export function ResetFingerprintModal({ open, ids, onClose, onDone }: ResetFingerprintModalProps) {
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    if (busy || !ids.length) return;
    setBusy(true);
    let ok = 0;
    const failed: string[] = [];
    for (const id of ids) {
      try {
        await api.regenerate(id);
        ok += 1;
      } catch (err) {
        failed.push(`${id}: ${formatApiError(err)}`);
      }
    }
    setBusy(false);
    onClose();
    const summary = failed.length
      ? `${ok}/${ids.length} 成功；失败 ${failed.length} 个（${failed[0]}${failed.length > 1 ? ' 等' : ''}）`
      : `${ok}/${ids.length} 个环境生成完成`;
    toast(failed.length ? '部分指纹重置失败' : '指纹已重置', {
      desc: summary,
      type: failed.length ? 'error' : 'ok',
      dedupeKey: failed.length ? 'fp-reset-partial' : `fp-reset-${ids.join(',')}`
    });
    onDone?.();
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) onClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>重置指纹</DialogTitle>
          <DialogDescription>将为选中的 {ids.length} 个窗口重新生成指纹。</DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-3">
          <p className="text-body-sm text-on-surface-variant leading-relaxed">
            User Agent、WebGL、Canvas 等指纹字段将被随机值覆盖。已登录的站点可能因为指纹变化要求二次验证。
          </p>
          <dl className="grid grid-cols-[96px_minmax(0,1fr)] gap-x-3 gap-y-2 rounded-md border border-outline-variant bg-surface-low p-3 text-body-sm">
            <dt className="text-on-surface-variant">受影响窗口</dt>
            <dd className="text-on-surface tabular-nums">{ids.length} 个</dd>
            <dt className="text-on-surface-variant">覆盖字段</dt>
            <dd className="font-mono text-mono-sm text-on-surface break-all">userAgent / webGlFirm / webGlVersion / canvasSeed</dd>
            <dt className="text-on-surface-variant">保持不变</dt>
            <dd className="text-on-surface">代理绑定、分组、平台账号、Cookie</dd>
          </dl>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={onClose}>取消</Button>
          <Button variant="primary" loading={busy} onClick={() => { void submit(); }}>开始重置</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export interface DeleteWindowsDialogProps {
  open: boolean;
  ids: string[];
  label: string;
  onClose: () => void;
  onDone?: () => void;
}

function baseName(p: string): string {
  const i = p.lastIndexOf('/');
  const j = p.lastIndexOf('\\');
  const cut = Math.max(i, j);
  return cut >= 0 ? p.slice(cut + 1) : p;
}

export function DeleteWindowsDialog({ open, ids, label, onClose, onDone }: DeleteWindowsDialogProps) {
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    if (busy || !ids.length) return;
    setBusy(true);
    let n = 0;
    const archived: string[] = [];
    const problems: string[] = [];
    for (const id of ids) {
      try {
        const r = (await api.deleteWindow(id)) as Record<string, unknown> | null;
        n += 1;
        const p = r && typeof r.archived === 'string' ? r.archived : '';
        if (p) archived.push(p);
        if (r && r.archiveError) problems.push(String(r.archiveError));
        if (r && r.profileError) problems.push(String(r.profileError));
      } catch { /* 继续处理其余窗口 */ }
    }
    setBusy(false);
    onClose();
    const archTxt = archived.length ? (archived.length === 1 ? baseName(archived[0]) : `${archived.length} 个包`) : '无归档';
    toast('已删除环境', {
      desc: `${n} 个环境已删除 · 归档 ${archTxt}`
        + (problems.length ? ` · ${problems.length} 处未完成（归档或删目录），详见服务端日志` : ''),
      type: problems.length ? 'error' : 'ok',
      dedupeKey: 'windows-delete-result'
    });
    onDone?.();
  };

  return (
    <ConfirmDialog
      open={open}
      title="删除环境"
      description={`将删除 ${label}，其独立 user-data-dir 会先归档到 archives/ 再删除。Cookie、登录态与本地存储会一并丢失，操作不可撤销。（归档为 archives/<id>-<时间>.tar.gz，不含 Cache/Code Cache/GPUCache）`}
      confirmText="删除"
      danger
      loading={busy}
      onConfirm={() => { void submit(); }}
      onCancel={onClose}
    />
  );
}
