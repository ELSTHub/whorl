import { useEffect, useMemo, useState } from 'react';
import { api } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import type { WindowModel } from '../../lib/types';
import {
  Button, Checkbox, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, ErrorBox, FieldHint, FieldLabel, Input, toast
} from '../../components/ui';

const MIN_PASSPHRASE_LEN = 8;
const EXPORT_CRYPTO_NOTE =
  '生成 .whorl 加密包（Argon2id + AES-256-GCM）；导出时若环境未运行，将临时静默启动无头内核读取明文 Cookie 后自动关闭';
const IMPORT_RESTORE_NOTE =
  '导入 .whorl 跨机加密包将恢复指纹配置与明文 Cookie，恢复 Cookie 时通过临时静默启动无头浏览器会话写入并自动关闭。目标已有环境若正在运行会被拒绝（409 already_running），请先关闭后再导入。';
const PASSWORD_NON_PORTABLE_HINT = '受系统加密保护，不可跨机导出';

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

function csvList(text?: string): string[] {
  return String(text || '').split(',').map((s) => s.trim()).filter(Boolean);
}

function passErrorOf(pass: string, confirm?: string): string {
  if (!pass) return '请输入加密口令';
  if (pass.length < MIN_PASSPHRASE_LEN) return `加密口令至少 ${MIN_PASSPHRASE_LEN} 个字符`;
  if (confirm !== undefined && pass !== confirm) return '两次输入的加密口令不一致';
  return '';
}

const selectCls =
  'w-full rounded-md bg-surface-lowest border border-outline-variant px-3 py-2 text-body-sm text-on-surface focus:outline-none focus:border-primary';
const toggleLabelCls = 'flex items-center gap-2 text-body-sm text-on-surface cursor-pointer select-none';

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
  const [passphrase, setPassphrase] = useState('');
  const [mode, setMode] = useState<'create' | 'existing'>('create');
  const [targetId, setTargetId] = useState('');
  const [newName, setNewName] = useState('');
  const [includeProxy, setIncludeProxy] = useState(true);
  const [restoreConfig, setRestoreConfig] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [touched, setTouched] = useState(false);

  const clearSecrets = () => {
    setPassphrase('');
    setTouched(false);
  };
  const handleClose = () => {
    clearSecrets();
    setError('');
    onClose();
  };

  useEffect(() => {
    setPassphrase('');
    setTouched(false);
    setError('');
    setBusy(false);
    if (!open) return;
    setFile(null);
    setTargetId(defaultTargetId);
    setMode('create');
    setNewName('');
    setIncludeProxy(true);
    setRestoreConfig(false);
  }, [open, defaultTargetId]);

  const passError = passErrorOf(passphrase);
  const inlinePassError = touched || passphrase ? passError : '';
  const selectedExisting = windows.find((w) => w.id === targetId);
  const effectiveMode = windows.length === 0 ? 'create' : mode;

  const startImport = async () => {
    if (busy) return;
    setTouched(true);
    if (!file) {
      setError('请先选择 .whorl 加密包文件');
      toast('没有选择文件', { desc: '先选一个 .whorl 加密包再导入。', type: 'error' });
      return;
    }
    if (passError) {
      toast('口令不符合要求', { desc: passError, type: 'error' });
      return;
    }
    const targetWindowId = effectiveMode === 'existing' ? targetId : undefined;
    if (effectiveMode === 'existing' && !targetWindowId) {
      setError('请先选择要导入到的目标环境');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const r = await api.importWindowBundle({
        file,
        passphrase,
        targetWindowId,
        newName: effectiveMode === 'create' && newName.trim() ? newName.trim() : undefined,
        includeProxy,
        restoreConfig: effectiveMode === 'existing' ? restoreConfig : undefined
      });
      const name = r.window?.name || selectedExisting?.name || newName.trim() || '环境';
      const c = r.cookies;
      const cookieTxt = c
        ? `Cookie 导入 ${c.imported} · 过期 ${c.expired} · 失败 ${c.failed}`
        : 'Cookie 无恢复统计';
      const proxyTxt = r.proxyBound
        ? (r.proxyCreated ? '代理已新建并绑定' : '代理已复用绑定')
        : (includeProxy ? '代理未绑定' : '未恢复代理');
      const firstWarning = r.warnings && r.warnings.length ? r.warnings[0] : '';
      clearSecrets();
      onClose();
      toast('导入完成', {
        desc: [
          name,
          cookieTxt,
          `离线文件 ${r.files ?? 0}`,
          proxyTxt,
          firstWarning
        ].filter(Boolean).join(' · '),
        type: 'ok',
        dedupeKey: `import-ok-${r.windowId || targetWindowId || 'new'}`
      });
      onDone?.();
    } catch (err) {
      const msg = formatApiError(err);
      setError(msg);
      toast('导入失败', { desc: msg, type: 'error', dedupeKey: 'import-err' });
      onDone?.();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) handleClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>导入环境数据</DialogTitle>
          <DialogDescription>使用口令解密 .whorl 加密包并恢复环境</DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-3.5">
          <div>
            <FieldLabel htmlFor="imp-file" required>选择 .whorl 加密包</FieldLabel>
            <Input
              id="imp-file"
              type="file"
              accept=".whorl"
              className="pt-2"
              onChange={(e) => setFile(e.target.files?.[0] || null)}
            />
          </div>
          <div>
            <FieldLabel htmlFor="imp-passphrase" required>加密口令</FieldLabel>
            <Input
              id="imp-passphrase"
              type="password"
              autoComplete="current-password"
              placeholder="至少 8 个字符"
              value={passphrase}
              invalid={Boolean(inlinePassError)}
              onChange={(e) => setPassphrase(e.target.value)}
            />
            <FieldHint error={inlinePassError}>{inlinePassError ? undefined : '口令需与导出时设置的一致，至少 8 个字符。'}</FieldHint>
          </div>
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-label-md text-on-surface">导入方式</legend>
            <label className={toggleLabelCls}>
              <input
                type="radio"
                name="imp-mode"
                value="create"
                checked={effectiveMode === 'create'}
                onChange={() => setMode('create')}
                className="accent-primary"
              />
              <span>新建环境并恢复指纹配置与代理</span>
            </label>
            {effectiveMode === 'create' ? (
              <div className="pl-6">
                <FieldLabel htmlFor="imp-new-name">新环境名称</FieldLabel>
                <Input
                  id="imp-new-name"
                  value={newName}
                  placeholder="默认使用加密包内原环境名称"
                  onChange={(e) => setNewName(e.target.value)}
                />
              </div>
            ) : null}
            <label className={`${toggleLabelCls} ${windows.length === 0 ? 'opacity-50 cursor-not-allowed' : ''}`}>
              <input
                type="radio"
                name="imp-mode"
                value="existing"
                checked={effectiveMode === 'existing'}
                disabled={windows.length === 0}
                onChange={() => setMode('existing')}
                className="accent-primary"
              />
              <span>导入到已有环境</span>
            </label>
            {effectiveMode === 'existing' ? (
              <div className="pl-6 flex flex-col gap-2.5">
                <select
                  aria-label="目标环境"
                  value={targetId}
                  onChange={(e) => setTargetId(e.target.value)}
                  className={selectCls}
                >
                  {windows.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.name}{w.status === 'running' ? '（运行中，需先关闭）' : ''}
                    </option>
                  ))}
                </select>
                <label className={toggleLabelCls}>
                  <input
                    type="checkbox"
                    checked={restoreConfig}
                    onChange={(e) => setRestoreConfig(e.target.checked)}
                    className="accent-primary"
                  />
                  <span>覆盖原环境指纹配置</span>
                </label>
              </div>
            ) : null}
          </fieldset>
          <label className={toggleLabelCls}>
            <input
              type="checkbox"
              checked={includeProxy}
              onChange={(e) => setIncludeProxy(e.target.checked)}
              className="accent-primary"
            />
            <span>恢复代理配置</span>
          </label>
          <p className="text-body-sm text-on-surface-variant">{IMPORT_RESTORE_NOTE}</p>
          {effectiveMode === 'existing' && selectedExisting?.status === 'running' ? (
            <p role="status" className="text-body-sm text-warning">目标环境「{selectedExisting.name}」正在运行，导入会被拒绝，请先关闭该环境。</p>
          ) : null}
          {error ? <ErrorBox title="导入失败" description={error} compact /> : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={handleClose}>取消</Button>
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
  const portableTypes = useMemo(() => TYPES.filter((t) => t.portable !== false), [TYPES]);
  const picked = useMemo(() => {
    if (explicit) return windows;
    const sel = (selectedIds && selectedIds.size) ? windows.filter((w) => selectedIds.has(w.id)) : [];
    return sel.length ? sel : windows;
  }, [windows, explicit, selectedIds]);

  const first = picked[0];
  const [types, setTypes] = useState<string[]>(() => api.defaultExportTypes(first as unknown as Record<string, unknown>));
  const [passphrase, setPassphrase] = useState('');
  const [confirmPass, setConfirmPass] = useState('');
  const [includeProxy, setIncludeProxy] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [touched, setTouched] = useState(false);

  const clearSecrets = () => {
    setPassphrase('');
    setConfirmPass('');
    setTouched(false);
  };
  const handleClose = () => {
    clearSecrets();
    setError('');
    onClose();
  };

  useEffect(() => {
    setPassphrase('');
    setConfirmPass('');
    setTouched(false);
    setError('');
    setBusy(false);
    if (!open) return;
    setIncludeProxy(true);
    setTypes(api.defaultExportTypes(first as unknown as Record<string, unknown>).filter((n) => portableTypes.some((t) => t.name === n)));
  }, [open, first, portableTypes]);

  const toggleType = (name: string, checked: boolean) => {
    if (!portableTypes.some((t) => t.name === name)) return;
    setTypes((prev) => (checked ? (prev.includes(name) ? prev : [...prev, name]) : prev.filter((t) => t !== name)));
  };

  const typeLabel = (name: string) => TYPES.find((t) => t.name === name)?.label || name;
  const passErr = passErrorOf(passphrase, confirmPass);
  const inlinePassError = touched || passphrase || confirmPass ? passErr : '';

  const startExport = async () => {
    if (busy) return;
    setTouched(true);
    if (passErr) {
      toast('口令不符合要求', { desc: passErr, type: 'error' });
      return;
    }
    if (!types.length) {
      toast('没有选择类型', { desc: '至少勾选一个可迁移类型。', type: 'error' });
      return;
    }
    setBusy(true);
    setError('');
    const skipped = new Set<string>();
    let cookieCount = 0;
    let hasProxyCount = 0;
    let done = 0;
    const failed: string[] = [];

    for (const w of picked) {
      try {
        const r = await api.exportWindowBundle(w.id, { passphrase, types, includeProxy });
        saveBlob(r.blob, r.filename);
        if (picked.length > 1) await sleep(250);
        const c = Number(r.headers?.cookies);
        if (Number.isFinite(c) && c > 0) cookieCount += c;
        if (r.headers?.hasProxy === 'true') hasProxyCount += 1;
        csvList(r.headers?.skipped).forEach((n) => skipped.add(n));
        done += 1;
      } catch (err) {
        failed.push(`${w.name}: ${formatApiError(err)}`);
      }
    }

    clearSecrets();
    setBusy(false);
    if (!done) {
      const msg = failed[0] || '全部导出失败';
      setError(msg);
      toast('导出失败', { desc: msg, type: 'error', dedupeKey: 'export-err' });
      return;
    }
    onClose();
    const cookieTxt = types.includes('cookies') ? `Cookie ${cookieCount} 条` : '';
    const skipTxt = skipped.size ? `跳过 ${skipped.size} 类（${Array.from(skipped).map(typeLabel).join('、')}）` : '';
    const proxyTxt = includeProxy ? `包含代理 ${hasProxyCount}/${done}` : '未包含代理配置';
    toast(`已导出 ${done} 个 .whorl 加密包`, {
      desc: [
        cookieTxt,
        proxyTxt,
        skipTxt,
        failed.length ? `${failed.length} 个失败：${failed[0]}` : ''
      ].filter(Boolean).join(' · '),
      type: failed.length ? 'warning' : 'ok',
      dedupeKey: `export-done-${done}`
    });
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) handleClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>{picked.length > 1 ? `导出 ${picked.length} 个环境` : first ? `导出 ${first.name}` : '导出环境'}</DialogTitle>
          <DialogDescription>
            {!first
              ? '没有可导出的环境，列表为空。'
              : picked.length > 1
                ? `共 ${picked.length} 个环境，每个环境单独生成一个 .whorl 文件并复用同一口令`
                : '将当前环境打包为加密 .whorl 文件，可在其他机器导入恢复'}
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-3">
          <div>
            <FieldLabel htmlFor="exp-passphrase" required>加密口令</FieldLabel>
            <Input
              id="exp-passphrase"
              type="password"
              autoComplete="new-password"
              placeholder="至少 8 个字符"
              value={passphrase}
              invalid={Boolean(inlinePassError)}
              onChange={(e) => setPassphrase(e.target.value)}
            />
          </div>
          <div>
            <FieldLabel htmlFor="exp-passphrase-confirm" required>确认加密口令</FieldLabel>
            <Input
              id="exp-passphrase-confirm"
              type="password"
              autoComplete="new-password"
              placeholder="再次输入加密口令"
              value={confirmPass}
              invalid={Boolean(inlinePassError)}
              onChange={(e) => setConfirmPass(e.target.value)}
            />
            <FieldHint error={inlinePassError}>{inlinePassError ? undefined : '跨机导入时需输入同一口令，口令不会保存在本机。'}</FieldHint>
          </div>
          <label className={toggleLabelCls}>
            <input
              type="checkbox"
              checked={includeProxy}
              onChange={(e) => setIncludeProxy(e.target.checked)}
              className="accent-primary"
            />
            <span>包含代理配置与凭据</span>
          </label>
          <div className="flex items-center justify-between">
            <span className="text-label-md text-on-surface">包含类型</span>
            <div className="flex items-center gap-2">
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => setTypes(portableTypes.map((t) => t.name))}>全选</Button>
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => setTypes([])}>全不选</Button>
            </div>
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {TYPES.map((t) => {
              const portable = t.portable !== false;
              return (
                <div key={t.name} className={`flex items-start gap-2.5 rounded-md border border-outline-variant bg-surface-lowest px-3 py-2 ${portable ? '' : 'opacity-70'}`}>
                  <Checkbox
                    id={`exp-type-${t.name}`}
                    className="mt-0.5"
                    checked={portable && types.includes(t.name)}
                    disabled={!portable || busy}
                    onCheckedChange={(c) => toggleType(t.name, c === true)}
                  />
                  <div className="flex flex-col">
                    <label htmlFor={`exp-type-${t.name}`} className={`text-body-sm text-on-surface ${portable ? 'cursor-pointer' : 'cursor-not-allowed'}`}>
                      {t.label}
                    </label>
                    {portable ? (
                      <span className="font-mono text-mono-sm text-on-surface-variant">{t.name}</span>
                    ) : (
                      <span className="text-body-sm text-on-surface-variant">{PASSWORD_NON_PORTABLE_HINT}</span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <FieldHint>{types.length} / {portableTypes.length} 个可迁移类型已选（按环境开关预勾）</FieldHint>
          <p className="text-body-sm text-on-surface-variant">{EXPORT_CRYPTO_NOTE}</p>
          {error ? <ErrorBox title="导出失败" description={error} compact /> : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={handleClose}>取消</Button>
          <Button variant="primary" disabled={!picked.length} loading={busy} onClick={() => { void startExport(); }}>加密导出</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export default ImportModal;
