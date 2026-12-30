import { useEffect, useMemo, useRef, useState } from 'react';
import { Check, Loader2, Puzzle, Search, Store, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { ScrollArea, Switch } from './ui';
import { message } from './ui/message';
import { api } from '../lib/api';
import { formatApiError } from '../lib/format';
import { useExtensionLibrary } from '../lib/extension-store';
import { queryKeys } from '../queries/keys';
import type { WindowModel } from '../lib/types';
import { EASE_OUT } from './motion';

export interface WindowExtensionsModalProps {
  window: WindowModel | null;
  onClose: () => void;
  onSaved?: () => void | Promise<void>;
}

const LEGACY_PLUGIN_ALIAS: Record<string, string> = {
  ext_ua: 'nb_ua_override',
  ext_rpa: 'cjpalhdlnbpafiamejdnhcphjbkeiagm'
};

export function normalizeDemoPluginIds(ids: string[] | undefined): string[] {
  return Array.from(new Set((ids || []).map((id) => LEGACY_PLUGIN_ALIAS[id] || id)));
}

export function resolveWindowExtensions(
  w: Pick<WindowModel, 'pluginId' | 'pluginAll'>,
  extensions: Array<{ id: string }>
): string[] {
  const allIds = extensions.map((e) => e.id);
  if (w.pluginAll === true) return allIds;
  const bound = new Set(normalizeDemoPluginIds(w.pluginId));
  return allIds.filter((id) => bound.has(id));
}

export function WindowExtensionsModal({ window: target, onClose, onSaved }: WindowExtensionsModalProps) {
  const { extensions, refetch: refetchLibrary } = useExtensionLibrary(Boolean(target));
  const [pluginAllOverride, setPluginAll] = useState<boolean | null>(null);
  const [selectionOverrides, setSelectionOverrides] = useState<Map<string, boolean>>(new Map());
  const [q, setQ] = useState('');
  const [saving, setSaving] = useState(false);
  const [storeBusy, setStoreBusy] = useState(false);
  const seenStoreExtRef = useRef<Set<string>>(new Set());
  const knownPluginIdsRef = useRef<Set<string>>(new Set());
  const lastPolledPluginAllRef = useRef<boolean>(target?.pluginAll === true);
  const pluginAll = pluginAllOverride ?? (target?.pluginAll === true);
  const bound = new Set(normalizeDemoPluginIds(target?.pluginId));
  const selected = extensions
    .map((e) => e.id)
    .filter((id) => selectionOverrides.get(id) ?? bound.has(id));

  useEffect(() => {
    setPluginAll(null);
    setSelectionOverrides(new Map());
    setQ('');
    setSaving(false);
    setStoreBusy(false);
    seenStoreExtRef.current = new Set(extensions.map((e) => e.id));
    knownPluginIdsRef.current = new Set(normalizeDemoPluginIds(target?.pluginId));
    lastPolledPluginAllRef.current = target?.pluginAll === true;
  }, [target?.id]);

  useEffect(() => {
    if (!target || !storeBusy) return;
    for (const e of extensions) {
      if (seenStoreExtRef.current.has(e.id)) continue;
      seenStoreExtRef.current.add(e.id);
      knownPluginIdsRef.current.add(e.id);
      setSelectionOverrides((prev) => {
        const next = new Map(prev);
        if (target.pluginAll !== true) next.set(e.id, true);
        return next;
      });
      setPluginAll(null);
    }
  }, [target, storeBusy, extensions]);

  useEffect(() => {
    if (!target) return;
    let stopped = false;
    const timer = window.setInterval(async () => {
      try {
        const w = await api.getWindow(target.id);
        if (stopped || !w) return;
        const nextPluginAll = w.pluginAll === true;
        if (nextPluginAll !== lastPolledPluginAllRef.current) {
          lastPolledPluginAllRef.current = nextPluginAll;
          setPluginAll(nextPluginAll);
        }
        if (Array.isArray(w.pluginId)) {
          const added: string[] = [];
          for (const eid of normalizeDemoPluginIds(w.pluginId)) {
            if (!knownPluginIdsRef.current.has(eid)) {
              knownPluginIdsRef.current.add(eid);
              added.push(eid);
            }
          }
          if (added.length > 0) {
            setSelectionOverrides((prev) => {
              const next = new Map(prev);
              for (const eid of added) next.set(eid, true);
              return next;
            });
          }
        }
      } catch { /* 忽略轮询失败 */ }
    }, 2000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [target]);

  useEffect(() => {
    if (!target) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !saving) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [target, saving, onClose]);

  const enabledExts = useMemo(() => extensions, [extensions]);
  const visible = useMemo(() => {
    const kw = q.trim().toLowerCase();
    if (!kw) return enabledExts;
    return enabledExts.filter((e) => `${e.name} ${e.description || ''} ${e.id}`.toLowerCase().includes(kw));
  }, [enabledExts, q]);

  const toggleOne = (id: string) => {
    setSelectionOverrides((prev) => new Map(prev).set(id, !(prev.get(id) ?? bound.has(id))));
  };

  const handleSave = async () => {
    if (!target || saving) return;
    setSaving(true);
    try {
      const pluginId = selected;
      await api.updateWindow(target.id, { pluginId, pluginAll });
      message.success('已保存扩展');
      await onSaved?.();
      onClose();
    } catch (err) {
      message.error(`保存失败：${formatApiError(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleOpenStore = async () => {
    if (!target || storeBusy) return;
    seenStoreExtRef.current = new Set(extensions.map((e) => e.id));
    try {
      const res = await api.extensions.openStoreBrowser('', target.id);
      setStoreBusy(true);
      if (res.mode === 'window') {
        message.success('已在窗口打开商店');
      } else {
        message.success('商店已打开');
      }
    } catch (err) {
      message.error(formatApiError(err));
    }
  };

  const allSelected = !pluginAll && enabledExts.length > 0 && selected.length === enabledExts.length;
  const toggleSelectAll = () => {
    setSelectionOverrides(new Map(enabledExts.map((e) => [e.id, !allSelected])));
  };

  const effectiveCount = pluginAll ? enabledExts.length : selected.length;

  return (
    <AnimatePresence>
      {target && (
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
            aria-label={`窗口扩展 ${target.name}`}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 5 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="v01-modal relative z-10 flex max-h-[84vh] w-full max-w-[560px] flex-col overflow-hidden"
          >
            <div
              className="flex items-start justify-between gap-3 border-b px-5 py-4"
              style={{ borderColor: 'var(--w-border)' }}
            >
              <div className="flex items-center gap-2.5">
                <span
                  className="flex size-9 items-center justify-center rounded-[10px]"
                  style={{
                    background: 'var(--w-brand-soft)',
                    color: 'var(--w-brand)'
                  }}
                >
                  <Puzzle className="size-4" />
                </span>
                <div>
                  <h2 className="text-[15px] font-semibold leading-snug">扩展管理</h2>
                  <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                    {target.name}
                  </p>
                </div>
              </div>
              <button
                type="button"
                aria-label="关闭"
                onClick={onClose}
                className="rounded-[8px] p-1.5 transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            <div className="px-5 pt-4">
              <div
                className="flex items-center justify-between gap-3 rounded-[10px] px-3.5 py-2.5 transition-colors"
                style={{
                  background: pluginAll ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                  border: `1px solid ${pluginAll ? 'var(--w-brand)' : 'var(--w-border)'}`
                }}
              >
                <span
                  className="text-[13px] font-medium"
                  style={{
                    color: pluginAll ? 'var(--w-brand)' : 'var(--w-text)'
                  }}
                >
                  全部扩展
                </span>
                <Switch checked={pluginAll} onChange={setPluginAll} aria-label="全部扩展" />
              </div>
            </div>

            {!pluginAll && (
              <div className="flex items-center gap-2 px-5 pt-3">
                <div
                  className="flex flex-1 items-center gap-2 rounded-[8px] border px-3 py-1.5"
                  style={{
                    borderColor: 'var(--w-border)',
                    background: 'var(--w-surface)'
                  }}
                >
                  <Search className="size-3.5 shrink-0" style={{ color: 'var(--w-text-faint)' }} aria-hidden="true" />
                  <input
                    value={q}
                    onChange={(e) => setQ(e.target.value)}
                    placeholder="搜索扩展"
                    aria-label="搜索扩展"
                    className="w-full bg-transparent text-[12.5px] outline-none"
                    style={{ color: 'var(--w-text)' }}
                  />
                </div>
                <button
                  type="button"
                  onClick={toggleSelectAll}
                  className="shrink-0 rounded-[8px] border px-2.5 py-1.5 text-[12px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{
                    borderColor: 'var(--w-border)',
                    color: 'var(--w-text-secondary)'
                  }}
                >
                  {allSelected ? '清空' : '全选'}
                </button>
              </div>
            )}

            <div className={`flex items-center justify-between gap-2 px-5 pt-3 text-[12px] ${pluginAll ? "pb-4" : ""}`}>
              <button
                type="button"
                onClick={() => void handleOpenStore()}
                className="inline-flex items-center gap-1.5 rounded-[8px] border px-2.5 py-1.5 font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ borderColor: 'var(--w-border)', color: 'var(--w-text-secondary)' }}
              >
                <Store className="size-3.5" />
                <span>商店安装</span>
              </button>
              <span style={{ color: 'var(--w-text-faint)' }}>库内已有直接挂载</span>
            </div>

            {!pluginAll && (
              <div className="v01-card mx-5 mt-3 mb-4 flex min-h-0 flex-1 flex-col overflow-hidden">
                <div
                  className="flex shrink-0 items-center justify-between px-3 py-2 text-[11.5px] font-medium"
                  style={{ borderBottom: '1px solid var(--w-border)', color: 'var(--w-text-faint)' }}
                >
                  <span>扩展列表</span>
                  <span>{visible.length}</span>
                </div>
                <ScrollArea className="divide-y" style={{ borderColor: 'var(--w-border)' }}>
                  {visible.length === 0 && (
                    <p className="py-10 text-center text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
                      {enabledExts.length === 0 ? '扩展库为空' : '没有匹配的扩展'}
                    </p>
                  )}
                  {visible.map((ext) => {
                    const checked = selected.includes(ext.id);
                    return (
                      <button
                        key={ext.id}
                        type="button"
                        role="checkbox"
                        aria-checked={checked}
                        onClick={() => toggleOne(ext.id)}
                        className="flex w-full items-center gap-3 px-3 py-2.5 text-left transition-colors hover:bg-[var(--w-surface-hover)]"
                        style={{
                          background: checked ? 'var(--w-surface-subtle)' : 'transparent',
                          borderColor: 'var(--w-border)'
                        }}
                      >
                        <span
                          aria-hidden="true"
                          className="flex size-[18px] shrink-0 items-center justify-center rounded-[5px] border"
                          style={{
                            background: checked ? 'var(--w-brand)' : 'transparent',
                            borderColor: checked ? 'var(--w-brand)' : 'var(--w-border-strong)',
                            color: '#fff'
                          }}
                        >
                          {checked && <Check className="size-3" strokeWidth={3} aria-hidden="true" />}
                        </span>
                        {ext.iconUrl ? (
                          <img src={ext.iconUrl} alt="" className="size-8 shrink-0 rounded-[8px]" />
                        ) : (
                          <span
                            className="flex size-8 shrink-0 items-center justify-center rounded-[8px] text-[12px] font-semibold"
                            style={{
                              background: 'var(--w-surface-subtle)',
                              color: 'var(--w-text-secondary)'
                            }}
                          >
                            {ext.name.slice(0, 1)}
                          </span>
                        )}
                        <span className="min-w-0 flex-1">
                          <span className="flex items-center gap-2">
                            <span className="truncate text-[13px] font-medium" style={{ color: 'var(--w-text)' }}>
                              {ext.name}
                            </span>
                            <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>
                              v{ext.version}
                            </span>
                          </span>
                          <span className="mt-0.5 block truncate text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                            {ext.description}
                          </span>
                        </span>
                      </button>
                    );
                  })}
                </ScrollArea>
              </div>
            )}

            <div
              className="flex items-center justify-between gap-3 border-t px-5 py-3.5"
              style={{ borderColor: 'var(--w-border)' }}
            >
              <div className="flex items-center gap-3">
                <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                  已选 {effectiveCount} 个
                </span>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={saving}
                  onClick={onClose}
                  className="rounded-[9px] px-4 py-1.5 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-secondary)' }}
                >
                  取消
                </button>
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void handleSave()}
                  className="inline-flex items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[13px] font-medium disabled:opacity-60"
                  style={{
                    background: 'var(--w-accent)',
                    color: 'var(--w-accent-fg)'
                  }}
                >
                  {saving && <Loader2 className="size-3.5 animate-spin" />}
                  <span>确定</span>
                </button>
              </div>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}