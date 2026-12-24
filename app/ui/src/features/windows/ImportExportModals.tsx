import { useEffect, useMemo, useState } from 'react';
import { api } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import type { WindowModel } from '../../lib/types';
import {
  Button, Checkbox, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, ErrorBox, FieldHint, FieldLabel, Input, toast
} from '../../components/ui';

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

function saveBlob(blob: Blob, filename: string): void {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') return;
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
}

function typeNames(text?: string): string[] {
  return String(text || '').split(',').map((s) => s.trim()).filter(Boolean);
}

export interface ImportModalProps {
  open: boolean;
  windows: WindowModel[];
  preferredTargetId?: string | null;
  onClose: () => void;
  onDone?: () => void;
}

export function ImportModal({ open, windows, preferredTargetId, onClose, onDone }: ImportModalProps) {
  const defaultTargetId = useMemo(() => {
    const preferred = windows.find((w) => w.id === preferredTargetId);
    if (preferred) return preferred.id;
    const stopped = windows.find((w) => w.status !== 'running');
    return (stopped || windows[0])?.id || '';
  }, [windows, preferredTargetId]);

  const [file, setFile] = useState<File | null>(null);
  const [mode, setMode] = useState<'existing' | 'create'>('create');
  const [targetId, setTargetId] = useState('');
  const [newName, setNewName] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!open) return;
    setFile(null);
    setTargetId(defaultTargetId);
    setMode(windows.length > 0 ? 'existing' : 'create');
    setNewName('');
    setError('');
  }, [open, defaultTargetId, windows.length]);

  const startImport = async () => {
    if (busy) return;
    if (!file) { toast('没有选择文件', { desc: '先选一个 .tar.gz 再导入。', type: 'error' }); return; }
    setBusy(true);
    setError('');
    let createdNew = false;
    let target: WindowModel | undefined;
    try {
      if (mode === 'create' || windows.length === 0) {
        const cleanBase = (file.name || '导入环境').replace(/\.(tar\.gz|tgz|gz)$/i, '') || '导入环境';
        const name = (newName.trim() || cleanBase).slice(0, 80);
        target = await api.createWindow({ name, profileMode: 'stealth' }) as WindowModel | null || undefined;
        if (!target || !target.id) throw new Error('新建目标环境失败');
        createdNew = true;
      } else {
        target = windows.find((w) => w.id === targetId);
        if (!target) throw new Error('请先选择要导入到的目标环境');
      }

      const buf = await file.arrayBuffer();
      const r = await api.importWindow(target.id, buf);
      const imported = Object.keys(r.types || {});
      onClose();
      toast('导入完成', {
        desc: `${target.name} · ${r.files || 0} 个文件 · 类型 ${imported.length} 类`
          + (r.skipped ? ` · 跳过 ${r.skipped} 类` : ''),
        type: 'ok',
        dedupeKey: `import-ok-${target.id}`
      });
      onDone?.();
    } catch (err) {
      if (createdNew && target) {
        try { await api.deleteWindow(target.id); } catch { /* 清理失败不阻塞报错 */ }
      }
      const msg = formatApiError(err);
      setError(msg);
      toast('导入失败', { desc: msg, type: 'error', dedupeKey: 'import-err' });
      onDone?.();
    } finally {
      setBusy(false);
    }
  };

  const selectedExisting = windows.find((w) => w.id === targetId);

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) onClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>导入环境数据</DialogTitle>
          <DialogDescription>读取 tar.gz 后按包内类型写回目标环境目录</DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-3.5">
          <div>
            <FieldLabel htmlFor="imp-file">选择本机导出的 tar.gz</FieldLabel>
            <Input
              id="imp-file"
              type="file"
              accept=".gz,.tgz,application/gzip"
              className="pt-2"
              onChange={(e) => {
                const f = e.target.files?.[0] || null;
                setFile(f);
                if (f && !newName) setNewName(f.name.replace(/\.(tar\.gz|tgz|gz)$/i, ''));
              }}
            />
          </div>

          {windows.length > 0 ? (
            <fieldset className="flex flex-col gap-2">
              <legend className="mb-1 text-label-md text-on-surface">导入方式</legend>
              <label className="flex items-center gap-2 text-body-sm text-on-surface cursor-pointer">
                <input
                  type="radio"
                  name="imp-mode"
                  checked={mode === 'existing'}
                  onChange={() => setMode('existing')}
                  className="accent-primary"
                />
                <span>导入到已有环境</span>
              </label>
              {mode === 'existing' ? (
                <select
                  aria-label="目标环境"
                  value={targetId}
                  onChange={(e) => setTargetId(e.target.value)}
                  className="w-full rounded-md bg-surface-lowest border border-outline-variant px-3 py-2 text-body-sm text-on-surface focus:outline-none focus:border-primary"
                >
                  {windows.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.name}{w.status === 'running' ? '（运行中，需先关闭）' : ''}
                    </option>
                  ))}
                </select>
              ) : null}
              <label className="flex items-center gap-2 text-body-sm text-on-surface cursor-pointer">
                <input
                  type="radio"
                  name="imp-mode"
                  checked={mode === 'create'}
                  onChange={() => setMode('create')}
                  className="accent-primary"
                />
                <span>新建环境并导入</span>
              </label>
            </fieldset>
          ) : null}

          {mode === 'create' || windows.length === 0 ? (
            <div>
              <FieldLabel htmlFor="imp-new-name">新环境名称</FieldLabel>
              <Input
                id="imp-new-name"
                value={newName}
                placeholder="默认使用归档文件名"
                onChange={(e) => setNewName(e.target.value)}
              />
            </div>
          ) : null}

          <p className="text-body-sm text-on-surface-variant">
            包内只包含导出时开关为开的类型；未包含的类型保持目标环境现状不变。
          </p>
          <p className="text-body-sm text-on-surface-variant">
            目标环境必须处于关闭状态：运行中的内核正持着 Cookies / Login Data / Local Storage 的锁，导入会被拒绝（409 already_running）。请先关闭该环境再导入。
          </p>
          {mode === 'existing' && selectedExisting?.status === 'running' ? (
            <p role="status" className="text-body-sm text-warning">目标环境「{selectedExisting.name}」正在运行，请先关闭再导入。</p>
          ) : null}
          {error ? <ErrorBox title="导入失败" description={error} compact /> : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={onClose}>取消</Button>
          <Button variant="primary" loading={busy} onClick={() => { void startImport(); }}>开始导入</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export interface ExportModalProps {
  open: boolean;
  windows: WindowModel[];
  /** 显式来自行菜单或批量浮条的目标；为空时导出传入 windows（已勾优先，否则列表全部） */
  explicit?: boolean;
  selectedIds?: Set<string>;
  onClose: () => void;
}

export function ExportModal({ open, windows, explicit = false, selectedIds, onClose }: ExportModalProps) {
  const TYPES = api.EXPORT_TYPES;
  const picked = useMemo(() => {
    if (explicit) return windows;
    const sel = (selectedIds && selectedIds.size) ? windows.filter((w) => selectedIds.has(w.id)) : [];
    return sel.length ? sel : windows;
  }, [windows, explicit, selectedIds]);

  const first = picked[0];
  const [types, setTypes] = useState<string[]>(() => api.defaultExportTypes(first as unknown as Record<string, unknown>));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!open) return;
    setTypes(api.defaultExportTypes(first as unknown as Record<string, unknown>));
    setError('');
  }, [open, first]);

  const toggleType = (name: string, checked: boolean) => {
    setTypes((prev) => (checked ? (prev.includes(name) ? prev : [...prev, name]) : prev.filter((t) => t !== name)));
  };

  const typeLabel = (name: string) => TYPES.find((t) => t.name === name)?.label || name;

  const startExport = async () => {
    if (busy) return;
    if (!types.length) { toast('没有选择类型', { desc: '至少勾一类，否则导出包是空的。', type: 'error' }); return; }
    setBusy(true);
    setError('');
    const skipped = new Set<string>();
    const notes = new Set<string>();
    let done = 0;
    const failed: string[] = [];

    for (const w of picked) {
      try {
        const r = await api.exportWindow(w.id, types);
        saveBlob(r.blob, r.filename);
        if (picked.length > 1) await sleep(250);
        typeNames(r.headers?.skipped).forEach((n) => skipped.add(n));
        if (r.headers?.note) notes.add(r.headers.note);
        done += 1;
      } catch (err) {
        failed.push(`${w.name}: ${formatApiError(err)}`);
      }
    }

    setBusy(false);
    if (!done) {
      const msg = failed[0] || '全部导出失败';
      setError(msg);
      toast('导出失败', { desc: msg, type: 'error', dedupeKey: 'export-err' });
      return;
    }
    onClose();
    const skipTxt = skipped.size
      ? ` · 跳过 ${skipped.size} 类（因开关关闭：${Array.from(skipped).map(typeLabel).join('、')}）`
      : '';
    toast(`导出 ${done} 个环境${skipTxt}`, {
      desc: [
        notes.size ? Array.from(notes).join('；') : '',
        failed.length ? `${failed.length} 个失败：${failed[0]}` : ''
      ].filter(Boolean).join(' · '),
      type: failed.length ? 'error' : 'ok',
      dedupeKey: `export-done-${done}`
    });
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) onClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>{picked.length > 1 ? `导出 ${picked.length} 个环境` : first ? `导出 ${first.name}` : '导出环境'}</DialogTitle>
          <DialogDescription>
            {!first
              ? '没有可导出的环境，列表为空。'
              : explicit || (selectedIds && selectedIds.size > 0)
                ? '每个环境打一个 tar.gz；只包含下面勾选的类型'
                : `未勾选环境，将导出列表全部 ${picked.length} 个；只包含下面勾选的类型`}
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-3">
          <div className="flex items-center justify-between">
            <span className="text-label-md text-on-surface">包含类型</span>
            <div className="flex items-center gap-2">
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => setTypes(TYPES.map((t) => t.name))}>全选</Button>
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => setTypes([])}>全不选</Button>
            </div>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {TYPES.map((t) => (
              <div key={t.name} className="flex items-center gap-2.5 rounded-md border border-outline-variant bg-surface-lowest px-3 py-2">
                <Checkbox
                  id={`exp-type-${t.name}`}
                  checked={types.includes(t.name)}
                  onCheckedChange={(c) => toggleType(t.name, c === true)}
                />
                <label htmlFor={`exp-type-${t.name}`} className="flex flex-col cursor-pointer select-none">
                  <span className="text-body-sm text-on-surface">{t.label}</span>
                  <span className="font-mono text-mono-sm text-on-surface-variant">{t.name}</span>
                </label>
              </div>
            ))}
          </div>

          <p className="text-body-sm text-on-surface-variant">
            默认按{picked.length > 1 ? '第一个选中环境' : '该环境'}的 8 项开关预勾；关掉的类型在服务端会被跳过，并在 <code className="font-mono">X-Whorl-Skipped</code> 里列出。
          </p>
          <FieldHint>{types.length} / {TYPES.length} 类已选</FieldHint>
          {error ? <ErrorBox title="导出失败" description={error} compact /> : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={onClose}>取消</Button>
          <Button variant="primary" disabled={!picked.length} loading={busy} onClick={() => { void startExport(); }}>打包导出</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export default ImportModal;
