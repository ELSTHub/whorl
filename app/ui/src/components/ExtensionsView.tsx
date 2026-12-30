import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Code2,
  PackagePlus,
  FolderOpen,
  Globe,
  Loader2,
  Puzzle,
  RefreshCw,
  Search,
  Store,
  Trash2,
  Upload,
  X
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { message } from './ui/message';
import { LiveStatus, ScrollArea } from './ui';
import { api } from '../lib/api';
import { pickFolder } from '../lib/host';
import { formatApiError, fmtBytes } from '../lib/format';
import { useExtensionLibrary } from '../lib/extension-store';
import { filesToZipBlob } from '../lib/zip-store';
import type { ExtensionModel } from '../lib/types';
import { useWindows } from '../queries/hooks';
import { EASE_OUT } from './motion';
import { ConfirmModal } from './ConfirmModal';

function ImportExtensionModal({
  open,
  developerMode,
  onClose,
  onImported
}: {
  open: boolean;
  developerMode: boolean;
  onClose: () => void;
  onImported: () => void | Promise<void>;
}) {
  const [tab, setTab] = useState<'package' | 'dir'>('package');
  const [pkgFile, setPkgFile] = useState<File | null>(null);
  const [path, setPath] = useState('');
  const [picked, setPicked] = useState<{
    rootName: string;
    files: Array<{ name: string; relPath: string; text?: string; size: number }>;
    iconUrl?: string;
    manifestName?: string;
    version?: string;
    error?: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const dirInputRef = useRef<HTMLInputElement>(null);
  const pkgInputRef = useRef<HTMLInputElement>(null);
  const pickedFilesRef = useRef<Array<{ relPath: string; file: File }>>([]);

  useEffect(() => {
    if (!developerMode && tab === 'dir') setTab('package');
  }, [developerMode, tab]);

  const resetAndClose = () => {
    if (busy) return;
    setTab('package');
    setPkgFile(null);
    setPath('');
    setPicked(null);
    onClose();
  };

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') resetAndClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, busy]);

  const handlePickLocalFolder = async () => {
    if (busy) return;
    try {
      const dir = await pickFolder();
      if (typeof dir === 'string') {
        setPicked(null);
        pickedFilesRef.current = [];
        setPath(dir);
        return;
      }
      if (dir === null) return;
    } catch (err) {
      message.error(`选择目录失败：${err instanceof Error ? err.message : String(err)}`);
      return;
    }
    dirInputRef.current?.click();
  };

  const handlePickDirectory = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const list = Array.from(e.target.files || []);
    e.target.value = '';
    if (!list.length) return;
    const firstRel = (list[0] as File & { webkitRelativePath?: string }).webkitRelativePath || list[0].name;
    const rootName = firstRel.includes('/') ? firstRel.split('/')[0] : '';
    const entries: Array<{ name: string; relPath: string; text?: string; size: number; file: File }> = [];
    let hasManifest = false;
    for (const f of list.slice(0, 3000)) {
      const rel = ((f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name).slice(rootName ? rootName.length + 1 : 0);
      if (!rel) continue;
      const isManifest = rel === 'manifest.json';
      if (isManifest) hasManifest = true;
      const text = isManifest ? await f.text().catch(() => undefined) : undefined;
      entries.push({ name: f.name, relPath: rel, text, size: f.size, file: f });
    }
    let manifestName: string | undefined;
    let version: string | undefined;
    let error: string | undefined;
    let iconUrl: string | undefined;
    if (!hasManifest) {
      error = '所选文件夹根目录没有 manifest.json';
    } else {
      const mf = entries.find((x) => x.relPath === 'manifest.json');
      try {
        const parsed = JSON.parse(mf?.text || '{}') as { name?: string; version?: string; icons?: Record<string, string> };
        manifestName = parsed.name;
        version = parsed.version;
        const iconRel = parsed.icons ? Object.keys(parsed.icons).sort((a, b) => Number(b) - Number(a))[0] : '';
        const iconPath = iconRel ? parsed.icons?.[iconRel] : '';
        const iconFile = iconPath ? entries.find((x) => x.relPath === iconPath)?.file : undefined;
        if (iconFile && iconFile.size < 512 * 1024) {
          iconUrl = await new Promise<string | undefined>((resolve) => {
            const r = new FileReader();
            r.onload = () => resolve(typeof r.result === 'string' ? r.result : undefined);
            r.onerror = () => resolve(undefined);
            r.readAsDataURL(iconFile);
          });
        }
      } catch {
        error = 'manifest.json 不是合法 JSON';
      }
    }
    setPath('');
    pickedFilesRef.current = entries.map((x) => ({ relPath: x.relPath, file: x.file }));
    setPicked({
      rootName,
      files: entries.map(({ name, relPath, text, size }) => ({ name, relPath, text, size })),
      iconUrl,
      manifestName,
      version,
      error
    });
  };

  const submit = async () => {
    if (busy) return;
    setBusy(true);
    try {
      if (tab === 'package') {
        if (!pkgFile) return;
        const res = await api.uploadExtension(pkgFile);
        message.success(`已安装 ${res.name}`);
      } else {
        const manualPath = path.trim();
        if (manualPath) {
          const res = (await api.extensions.importLocal(manualPath)) as { extension?: { name?: string } };
          message.success(`已导入 ${res.extension?.name || '本地扩展'}`);
        } else if (pickedFilesRef.current.length) {
          const zipBlob = await filesToZipBlob(pickedFilesRef.current);
          const zipFile = new File([zipBlob], `${picked?.rootName || 'extension'}.zip`, { type: 'application/zip' });
          const res = await api.uploadExtension(zipFile);
          message.success(`已导入 ${res.name}`);
        } else {
          throw new Error('请先选择本地文件夹或填写目录路径');
        }
      }
      await onImported();
      resetAndClose();
    } catch (err) {
      message.error(`导入失败：${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const canSubmit = !busy && !picked?.error && (tab === 'package' ? Boolean(pkgFile) : Boolean(path.trim() || picked));

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-[85] flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={resetAndClose}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="导入扩展"
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 w-full max-w-[480px] p-5"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2.5">
                <span
                  className="flex size-9 items-center justify-center rounded-[10px]"
                  style={{ background: 'var(--w-brand-soft)', color: 'var(--w-brand)' }}
                >
                  <PackagePlus className="size-4" />
                </span>
                <h2 className="text-[15px] font-semibold">导入扩展</h2>
              </div>
              <button
                type="button"
                aria-label="关闭"
                disabled={busy}
                onClick={resetAndClose}
                className="rounded-[8px] p-1.5 transition-colors hover:bg-[var(--w-surface-subtle)] disabled:opacity-50"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            {developerMode && (
              <div className="mt-4 inline-flex rounded-[9px] p-0.5" style={{ background: 'var(--w-surface-subtle)' }}>
                {([
                  { id: 'package', label: 'ZIP / CRX' },
                  { id: 'dir', label: '本地目录' }
                ] as const).map((t) => {
                  const active = tab === t.id;
                  return (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => setTab(t.id)}
                      className="rounded-[7px] px-3 py-1 text-[12.5px] font-medium transition-colors"
                      style={{
                        background: active ? 'var(--w-surface)' : 'transparent',
                        color: active ? 'var(--w-text)' : 'var(--w-text-muted)',
                        boxShadow: active ? '0 1px 2px rgba(0,0,0,0.06)' : 'none'
                      }}
                    >
                      {t.label}
                    </button>
                  );
                })}
              </div>
            )}

            <input
              ref={pkgInputRef}
              type="file"
              accept=".zip,.crx"
              className="hidden"
              onChange={(e) => {
                setPkgFile(e.target.files?.[0] || null);
                e.target.value = '';
              }}
            />
            <input
              ref={dirInputRef}
              type="file"
              multiple
              className="hidden"
              {...({ webkitdirectory: '', directory: '' } as Record<string, string>)}
              onChange={(e) => void handlePickDirectory(e)}
            />

            <div className="mt-4 space-y-3">
              {tab === 'package' ? (
                <>
                  <button
                    type="button"
                    onClick={() => pkgInputRef.current?.click()}
                    className="flex w-full flex-col items-center justify-center gap-1.5 rounded-[12px] border border-dashed px-4 py-5 transition-colors hover:bg-[var(--w-surface-subtle)]"
                    style={{ borderColor: 'var(--w-border-strong)', background: 'var(--w-surface-subtle)' }}
                  >
                    <Upload className="size-5" style={{ color: 'var(--w-brand)' }} />
                    <span className="text-[13px] font-medium">{pkgFile ? pkgFile.name : '选择 ZIP 或 CRX 文件'}</span>
                    <span className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                      {pkgFile ? fmtBytes(pkgFile.size) : '支持 Chrome 扩展压缩包与安装包'}
                    </span>
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    onClick={() => void handlePickLocalFolder()}
                    className="flex w-full flex-col items-center justify-center gap-1.5 rounded-[12px] border border-dashed px-4 py-5 transition-colors hover:bg-[var(--w-surface-subtle)]"
                    style={{ borderColor: 'var(--w-border-strong)', background: 'var(--w-surface-subtle)' }}
                  >
                    <FolderOpen className="size-5" style={{ color: 'var(--w-brand)' }} />
                    <span className="text-[13px] font-medium">选择本地文件夹</span>
                    <span className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>读取目录内的 manifest.json</span>
                  </button>

                  <LiveStatus
                    politeness={picked?.error ? 'assertive' : 'polite'}
                    active={Boolean(picked)}
                  >
                    {picked && (
                      <div
                        className="rounded-[10px] border px-3 py-2.5 text-[12px]"
                        style={{
                          borderColor: picked.error ? 'var(--w-danger)' : 'var(--w-border)',
                          background: 'var(--w-surface)'
                        }}
                      >
                        {picked.error ? (
                          <p style={{ color: 'var(--w-danger)' }}>{picked.error}</p>
                        ) : (
                          <>
                            <p className="font-medium" style={{ color: 'var(--w-text)' }}>
                              {picked.manifestName || picked.rootName} {picked.version ? `· v${picked.version}` : ''}
                            </p>
                            <p className="mt-0.5 text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                              共 {picked.files.length} 个文件 · {fmtBytes(picked.files.reduce((a, f) => a + f.size, 0))}
                            </p>
                          </>
                        )}
                      </div>
                    )}
                  </LiveStatus>

                  <div>
                    <label className="mb-1.5 block text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                      目录路径
                    </label>
                    <input
                      value={path}
                      onChange={(e) => setPath(e.target.value)}
                      placeholder="输入绝对路径，如 F:\Extensions\my-extension"
                      className="t-mono w-full rounded-[8px] border bg-transparent px-3 py-2 text-[12px] outline-none focus:border-[var(--w-brand)]"
                      style={{ borderColor: 'var(--w-border)', color: 'var(--w-text)' }}
                    />
                  </div>
                </>
              )}
            </div>

            <div className="mt-5 flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={resetAndClose}
                className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)] disabled:opacity-50"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <button
                type="button"
                disabled={!canSubmit}
                onClick={() => void submit()}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium disabled:opacity-50"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                <span>确定</span>
              </button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}

function ExtensionCard({
  ext,
  developerModeCardEnabled,
  onReload,
  onDelete
}: {
  ext: ExtensionModel;
  developerModeCardEnabled: boolean;
  onReload: (ext: ExtensionModel) => Promise<void>;
  onDelete: (ext: ExtensionModel) => void;
}) {
  const [reloading, setReloading] = useState(false);
  const originPath = typeof ext.originPath === 'string' ? ext.originPath : '';


  return (
    <motion.div
      layout
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: EASE_OUT }}
      className="v01-card relative flex flex-col p-4"
    >
      <div className="flex items-start gap-3">
        {ext.iconUrl ? (
          <img src={ext.iconUrl} alt="" className="size-10 shrink-0 rounded-[10px]" />
        ) : (
          <span
            className="flex size-10 shrink-0 items-center justify-center rounded-[10px]"
            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)' }}
          >
            <Puzzle className="size-5" />
          </span>
        )}
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <h3 className="truncate text-[14px] font-semibold" style={{ color: 'var(--w-text)' }} title={ext.name}>
              {ext.name}
            </h3>
          </div>
          <p className="t-mono mt-0.5 text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>
            v{ext.version} · MV{ext.manifestVersion || 3} · {fmtBytes(ext.sizeBytes || 0)}
          </p>
        </div>

      </div>

      <p
        className="mt-2.5 line-clamp-2 min-h-[34px] text-[12px] leading-[17px]"
        style={{ color: 'var(--w-text-muted)' }}
        title={ext.description}
      >
        {ext.description || '暂无描述'}
      </p>


      <div className="mt-3.5 flex items-center justify-between gap-2 border-t pt-3" style={{ borderColor: 'var(--w-border)' }}>
        <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>{ext.id}</span>

        <div className="flex items-center gap-1">
          {originPath && developerModeCardEnabled && (
            <button
              type="button"
              disabled={reloading}
              onClick={async () => {
                setReloading(true);
                try {
                  await onReload(ext);
                } finally {
                  setReloading(false);
                }
              }}
              title="从源目录重新读取"
              aria-label={`重载 ${ext.name}`}
              className="inline-flex size-7 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
              style={{ color: 'var(--w-text-muted)' }}
            >
              <RefreshCw className={`size-3.5 ${reloading ? 'animate-spin' : ''}`} />
            </button>
          )}
          <button
            type="button"
            onClick={() => onDelete(ext)}
            title="删除扩展"
            aria-label={`删除 ${ext.name}`}
            className="inline-flex size-7 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-danger-soft)]"
            style={{ color: 'var(--w-danger)' }}
          >
            <Trash2 className="size-3.5" />
          </button>
        </div>
      </div>
    </motion.div>
  );
}

export function ExtensionsView() {
  const { extensions, developerMode, setDeveloperMode, removeExtension, refetch: refetchLibrary } = useExtensionLibrary();
  const windowsQuery = useWindows();
  const windows = useMemo(() => windowsQuery.data || [], [windowsQuery.data]);

  const [q, setQ] = useState('');
  const [importOpen, setImportOpen] = useState(false);
  const [storeSessionId, setStoreSessionId] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ExtensionModel | null>(null);

  const filtered = useMemo(() => {
    const kw = q.trim().toLowerCase();
    return extensions.filter((e) => {
      if (!kw) return true;
      return `${e.name} ${e.description || ''} ${e.id}`.toLowerCase().includes(kw);
    });
  }, [extensions, q]);


  useEffect(() => {
    if (!storeSessionId) return;
    let stopped = false;
    const timer = window.setInterval(async () => {
      try {
        const res = await api.extensions.pollStoreBrowser(storeSessionId);
        if (stopped) return;
        if (res.status === 'installed') {
          window.clearInterval(timer);
          setStoreSessionId(null);
          await refetchLibrary();
          message.success(`已安装 ${res.extension?.name || res.storeId || '扩展'}`);
        } else if (res.status === 'closed') {
          window.clearInterval(timer);
          setStoreSessionId(null);
          await refetchLibrary();
          message.info(res.error || '商店窗口已关闭');
        }
      } catch (err) {
        window.clearInterval(timer);
        if (!stopped) {
          setStoreSessionId(null);
          message.error(`安装失败：${formatApiError(err)}`);
        }
      }
    }, 1000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [storeSessionId, refetchLibrary]);

  const handleOpenStoreBrowser = async () => {
    try {
      const res = await api.extensions.openStoreBrowser();
      if (res.sessionId) setStoreSessionId(res.sessionId);
      message.success('商店已打开');
    } catch (err) {
      message.error(`打开商店失败：${formatApiError(err)}`);
    }
  };

  const handleCancelStoreSession = async () => {
    const sid = storeSessionId;
    setStoreSessionId(null);
    if (sid) {
      try {
        await api.extensions.cancelStoreBrowser(sid);
      } catch { /* 忽略关闭失败 */ }
    }
  };

  const handleDelete = async (ext: ExtensionModel) => {
    try {
      await removeExtension(ext.id);
      message.success(`已删除 ${ext.name}`);
    } catch (err) {
      message.error(`删除失败：${formatApiError(err)}`);
    }
  };

  const handleReload = async (ext: ExtensionModel) => {
    const origin = typeof ext.originPath === 'string' ? ext.originPath : '';
    if (!origin) return;
    try {
      await api.extensions.importLocal(origin);
      await refetchLibrary();
      message.success(`已重载 ${ext.name}`);
    } catch (err) {
      message.error(`重载失败：${formatApiError(err)}`);
    }
  };

  return (
    <div className="mx-auto flex min-h-0 w-full max-w-[1080px] flex-1 flex-col gap-4 px-5 pt-6 pb-4">
      {/* 顶部标题与主操作（固定吸附顶部） */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-[18px] font-semibold tracking-tight">扩展管理</h1>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => setImportOpen(true)}
            className="inline-flex items-center gap-1.5 rounded-[9px] border px-3 py-1.5 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={{ borderColor: 'var(--w-border)', background: 'var(--w-surface)', color: 'var(--w-text-secondary)' }}
          >
            <PackagePlus className="size-3.5" />
            <span>导入扩展</span>
          </button>

          <button
            type="button"
            disabled={Boolean(storeSessionId)}
            onClick={() => void handleOpenStoreBrowser()}
            className="inline-flex items-center gap-1.5 rounded-[9px] border px-3 py-1.5 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={{ borderColor: 'var(--w-border)', background: 'var(--w-surface)', color: 'var(--w-text-secondary)' }}
          >
            <Store className="size-3.5" />
            <span>{storeSessionId ? '等待安装…' : '商店安装'}</span>
          </button>

          <motion.button
            type="button"
            role="switch"
            aria-checked={developerMode}
            aria-label="开发者模式"
            whileTap={{ scale: 0.97 }}
            onClick={async () => {
              try {
                await setDeveloperMode(!developerMode);
              } catch (err) {
                message.error(`设置失败：${formatApiError(err)}`);
              }
            }}
            className="inline-flex items-center gap-2 rounded-[9px] border px-3 py-1.5 text-[12.5px] font-medium transition-colors"
            style={{
              borderColor: developerMode ? 'var(--w-brand)' : 'var(--w-border)',
              background: developerMode ? 'var(--w-brand-soft)' : 'var(--w-surface)',
              color: developerMode ? 'var(--w-brand)' : 'var(--w-text-secondary)'
            }}
          >
            <Code2 className="size-3.5" />
            <span>开发者模式</span>
            <span
              className="relative inline-flex h-3.5 w-6 items-center rounded-full transition-colors"
              style={{ background: developerMode ? 'var(--w-brand)' : 'var(--w-border-strong)' }}
            >
              <motion.span
                initial={false}
                animate={{ x: developerMode ? 10 : 2 }}
                transition={{ type: 'spring', stiffness: 500, damping: 34 }}
                className="size-2.5 rounded-full bg-white shadow-sm"
              />
            </span>
          </motion.button>
        </div>
      </div>

      {/* 工具栏（固定吸附顶部） */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
        <LiveStatus politeness="polite" className="text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
          {q.trim()
            ? `已安装 ${extensions.length} 个扩展 · 匹配 ${filtered.length} 个`
            : `已安装 ${extensions.length} 个扩展`}
        </LiveStatus>

        <div className="flex items-center gap-2">
          <div
            className="flex w-[240px] items-center gap-2 rounded-[9px] border px-3 py-1.5"
            style={{ borderColor: 'var(--w-border)', background: 'var(--w-surface)' }}
          >
            <Search className="size-3.5 shrink-0" style={{ color: 'var(--w-text-faint)' }} />
            <input
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="搜索名称或描述"
              className="w-full bg-transparent text-[12.5px] outline-none"
              style={{ color: 'var(--w-text)' }}
            />
          </div>
        </div>
      </div>

      {/* 卡片网格（仅卡片区域滚动） */}
      <ScrollArea>
        <LiveStatus politeness="polite">
          {filtered.length === 0 && (
            <div className="v01-card flex flex-col items-center justify-center gap-2 py-16 text-center">
              <Puzzle className="size-7" style={{ color: 'var(--w-text-faint)' }} />
              <p className="text-[13px]" style={{ color: 'var(--w-text-muted)' }}>没有匹配的扩展</p>
            </div>
          )}
        </LiveStatus>
        {filtered.length > 0 && (
          <div className="grid grid-cols-1 gap-3.5 pb-2 md:grid-cols-2 xl:grid-cols-3">
            {filtered.map((ext) => (
              <ExtensionCard
                key={ext.id}
                ext={ext}
                developerModeCardEnabled={developerMode}
                onReload={handleReload}
                onDelete={(e) => setDeleteTarget(e)}
              />
            ))}
          </div>
        )}
      </ScrollArea>

      <LiveStatus politeness="polite" active={Boolean(storeSessionId)}>
        {storeSessionId && (
          <div
            className="fixed bottom-24 right-5 z-[70] flex items-center gap-3 rounded-[12px] border px-4 py-2.5 shadow-lg"
            style={{ background: 'var(--w-surface)', borderColor: 'var(--w-border)', boxShadow: 'var(--w-shadow-float)' }}
          >
            <Loader2 className="size-4 animate-spin" style={{ color: 'var(--w-brand)' }} />
            <span className="text-[12.5px]" style={{ color: 'var(--w-text)' }}>在商店窗口点「添加至 Chrome」，装好后自动关闭</span>
            <button
              type="button"
              onClick={() => void handleCancelStoreSession()}
              className="text-[12px]"
              style={{ color: 'var(--w-text-muted)' }}
            >
              关闭
            </button>
          </div>
        )}
      </LiveStatus>
      <ImportExtensionModal
        open={importOpen}
        developerMode={developerMode}
        onClose={() => setImportOpen(false)}
        onImported={refetchLibrary}
      />

      <ConfirmModal
        open={Boolean(deleteTarget)}
        tone="danger"
        ariaLabel="确认删除扩展"
        title="确认删除扩展"
        description={`将从扩展库和所有窗口删除「${deleteTarget?.name || ''}」，不可恢复。`}
        onClose={() => setDeleteTarget(null)}
        onConfirm={async () => {
          const target = deleteTarget;
          setDeleteTarget(null);
          if (target) await handleDelete(target);
        }}
      />
    </div>
  );
}