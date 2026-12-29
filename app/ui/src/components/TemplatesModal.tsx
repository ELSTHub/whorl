import { useEffect, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Loader2, Plus, Trash2, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { message } from './ui/message';
import { api } from '../lib/api';
import { formatApiError } from '../lib/format';
import { osLabelOf } from '../lib/v01';
import type { WindowModel, WindowTemplate } from '../lib/types';
import { queryKeys } from '../queries/keys';
import { useTemplates, useWindows } from '../queries/hooks';
import { ConfirmModal } from './ConfirmModal';
import { EASE_OUT } from './motion';

export function templateSummaryText(t: WindowTemplate): string {
  const screen = t.hideMediaDevices
    ? '本机屏幕'
    : t.screenPreset && t.screenPreset.trim()
      ? t.screenPreset
      : t.windowWidth && t.windowHeight
        ? `${t.windowWidth}×${t.windowHeight}`
        : '屏幕随机';
  const cpuMem = `${t.deviceCpu || '-'}核 · ${t.deviceMemory || '-'}GB`;
  const webrtc =
    t.webRtc === 'webRtcDisabled' ? 'WebRTC 禁用' :
    t.webRtc === 'webRtcReal' ? 'WebRTC 真实' :
    t.webRtc === 'webRtcProxy' ? 'WebRTC 代理' : 'WebRTC 默认';
  const noise = t.hideMediaDevices || t.fingerprintNoise === false ? '噪声关' : '噪声开';
  return `${osLabelOf(t.osType)} · ${screen} · ${cpuMem} · ${webrtc} · ${noise}`;
}

export interface TemplatesModalProps {
  open: boolean;
  onClose: () => void;
  onUseTemplate: (tpl: WindowTemplate) => void;
}

export function TemplatesModal({ open, onClose, onUseTemplate }: TemplatesModalProps) {
  const queryClient = useQueryClient();
  const templatesQuery = useTemplates(open);
  const windowsQuery = useWindows(undefined);
  const templates = templatesQuery.data ?? [];
  const windows: WindowModel[] = windowsQuery.data ?? [];

  const [sourceWindowId, setSourceWindowId] = useState('');
  const [tplName, setTplName] = useState('');
  const [tplDesc, setTplDesc] = useState('');
  const [creating, setCreating] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<WindowTemplate | null>(null);

  useEffect(() => {
    if (open) {
      setSourceWindowId('');
      setTplName('');
      setTplDesc('');
      setCreating(false);
      setDeleteTarget(null);
      void queryClient.invalidateQueries({ queryKey: queryKeys.templates.all });
    }
  }, [open, queryClient]);

  const handleCreate = async () => {
    if (creating) return;
    if (!sourceWindowId) {
      message.warning('请选择来源窗口');
      return;
    }
    const trimmedName = tplName.trim();
    setCreating(true);
    try {
      await api.createTemplate({
        fromWindowId: sourceWindowId,
        name: trimmedName || undefined,
        description: tplDesc.trim()
      } as Partial<WindowTemplate>);
      message.success('已保存模板');
      setTplName('');
      setTplDesc('');
      setSourceWindowId('');
      await queryClient.invalidateQueries({ queryKey: queryKeys.templates.all });
    } catch (err) {
      message.error(`保存模板失败：${formatApiError(err)}`);
    } finally {
      setCreating(false);
    }
  };

  const handleDelete = async () => {
    if (!deleteTarget) return;
    try {
      await api.deleteTemplate(deleteTarget.id);
      message.success('已删除模板');
      await queryClient.invalidateQueries({ queryKey: queryKeys.templates.all });
    } catch (err) {
      message.error(`删除失败：${formatApiError(err)}`);
      throw err;
    } finally {
      setDeleteTarget(null);
    }
  };

  return (
    <>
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
              aria-label="窗口模板"
              initial={{ opacity: 0, scale: 0.96, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.97, y: 6 }}
              transition={{ duration: 0.2, ease: EASE_OUT }}
              className="v01-modal relative z-10 flex max-h-[88vh] w-full max-w-[620px] flex-col overflow-hidden"
            >
              <div className="flex items-start justify-between px-5 py-4" style={{ borderBottom: '1px solid var(--w-border)' }}>
                <div>
                  <h2 className="text-[15.5px] font-semibold">窗口模板</h2>
                  <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                    保存调好的环境参数，新建窗口时自动套用并生成全新独立指纹
                  </p>
                </div>
                <button
                  type="button"
                  aria-label="关闭模板弹窗"
                  onClick={onClose}
                  className="inline-flex size-7 items-center justify-center rounded-[8px] hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  <X className="size-4" />
                </button>
              </div>

              <div className="flex flex-col gap-5 overflow-y-auto px-5 py-4">
                <section className="rounded-[12px] p-3.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
                  <h3 className="text-[12.5px] font-semibold" style={{ color: 'var(--w-text-secondary)' }}>从已有窗口创建</h3>
                  <div className="mt-2.5 flex flex-col gap-2">
                    <select
                      aria-label="来源窗口"
                      value={sourceWindowId}
                      onChange={(e) => {
                        const id = e.target.value;
                        setSourceWindowId(id);
                        if (!tplName.trim() && id) {
                          const w = windows.find((item) => item.id === id);
                          if (w) setTplName(`${w.name} 模板`.slice(0, 80));
                        }
                      }}
                      className="w-full rounded-[9px] px-3 py-2 text-[13px] outline-none"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    >
                      <option value="">选择来源窗口…</option>
                      {windows.map((w) => (
                        <option key={w.id} value={w.id}>{w.name || w.id}</option>
                      ))}
                    </select>
                    <input
                      aria-label="模板名称"
                      value={tplName}
                      onChange={(e) => setTplName(e.target.value)}
                      placeholder="模板名称（留空则按来源窗口命名）"
                      maxLength={80}
                      className="w-full rounded-[9px] px-3 py-2 text-[13px] outline-none"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    />
                    <div className="flex items-center gap-2">
                      <input
                        aria-label="模板描述"
                        value={tplDesc}
                        onChange={(e) => setTplDesc(e.target.value)}
                        placeholder="描述（可选，如适用场景说明）"
                        className="min-w-0 flex-1 rounded-[9px] px-3 py-2 text-[13px] outline-none"
                        style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                      />
                      <button
                        type="button"
                        disabled={creating}
                        onClick={() => void handleCreate()}
                        className="inline-flex shrink-0 items-center gap-1 rounded-[9px] px-3.5 py-2 text-[12.5px] font-medium disabled:opacity-60"
                        style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                      >
                        {creating ? <Loader2 className="size-3.5 animate-spin" /> : <Plus className="size-3.5" />}
                        <span>创建模板</span>
                      </button>
                    </div>
                  </div>
                </section>

                <section className="flex flex-col gap-2.5">
                  <div className="flex items-center justify-between">
                    <h3 className="text-[12.5px] font-semibold" style={{ color: 'var(--w-text-secondary)' }}>
                      已存模板（{templates.length}）
                    </h3>
                  </div>
                  {templatesQuery.isLoading ? (
                    <div className="flex items-center justify-center gap-2 py-8 text-[13px]" style={{ color: 'var(--w-text-muted)' }}>
                      <Loader2 className="size-4 animate-spin" />
                      <span>正在加载模板…</span>
                    </div>
                  ) : templatesQuery.isError ? (
                    <p className="py-4 text-center text-[12.5px]" style={{ color: 'var(--w-danger)' }}>模板加载失败</p>
                  ) : templates.length === 0 ? (
                    <p className="py-6 text-center text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
                      还没有模板。可从上方选择已有窗口提取配置，或在编辑窗口时点「存为模板」。
                    </p>
                  ) : (
                    templates.map((tpl) => (
                      <div
                        key={tpl.id}
                        className="rounded-[12px] px-3.5 py-3"
                        style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}
                      >
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-[13px] font-semibold">{tpl.name}</p>
                            {tpl.description && (
                              <p className="mt-0.5 truncate text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>{tpl.description}</p>
                            )}
                            <p className="mt-1 text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>{templateSummaryText(tpl)}</p>
                          </div>
                          <div className="flex shrink-0 items-center gap-1.5">
                            <button
                              type="button"
                              aria-label={`删除模板 ${tpl.name}`}
                              onClick={() => setDeleteTarget(tpl)}
                              className="inline-flex size-8 items-center justify-center rounded-[8px] hover:bg-[var(--w-danger-soft)]"
                              style={{ color: 'var(--w-danger)' }}
                            >
                              <Trash2 className="size-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                onUseTemplate(tpl);
                                onClose();
                              }}
                              className="rounded-[8px] px-3 py-1.5 text-[12px] font-medium"
                              style={{
                                background: 'var(--w-surface)',
                                color: 'var(--w-brand)',
                                border: '1px solid var(--w-border)'
                              }}
                            >
                              用此模板新建
                            </button>
                          </div>
                        </div>
                      </div>
                    ))
                  )}
                </section>
              </div>
            </motion.div>
          </div>
        )}
      </AnimatePresence>
      <ConfirmModal
        open={Boolean(deleteTarget)}
        title="删除模板"
        tone="danger"
        description={deleteTarget ? `确定删除模板「${deleteTarget.name}」？已创建的窗口不受影响。` : ''}
        confirmText="删除"
        cancelText="取消"
        onClose={() => setDeleteTarget(null)}
        onConfirm={handleDelete}
      />
    </>
  );
}
