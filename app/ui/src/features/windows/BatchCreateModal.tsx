import { useEffect, useState } from 'react';
import { api } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import type { GroupModel, WindowModel } from '../../lib/types';
import {
  Button, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, FieldHint, FieldLabel, Input, toast
} from '../../components/ui';

type OsChoice = 'windows' | 'macos' | 'linux';

const OS_OPTIONS: Array<{ value: OsChoice; title: string; desc: string }> = [
  { value: 'windows', title: 'Windows', desc: 'Win32 UA · NVIDIA GPU' },
  { value: 'macos', title: 'macOS', desc: 'MacIntel UA · Apple GPU' },
  { value: 'linux', title: 'Linux', desc: 'X11 UA · Mesa GPU' }
];

export interface BatchCreateModalProps {
  open: boolean;
  groups: GroupModel[];
  onClose: () => void;
  onCreated?: () => void;
}

export function BatchCreateModal({ open, groups, onClose, onCreated }: BatchCreateModalProps) {
  const [count, setCount] = useState('5');
  const [namePrefix, setNamePrefix] = useState('FB-美国');
  const [osType, setOsType] = useState<OsChoice>('windows');
  const [groupId, setGroupId] = useState('');
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState(0);
  const [createdCount, setCreatedCount] = useState(0);

  useEffect(() => {
    if (open) {
      setCount('5');
      setNamePrefix('FB-美国');
      setOsType('windows');
      setGroupId('');
      setProgress(0);
      setCreatedCount(0);
    }
  }, [open]);

  const submit = async () => {
    if (busy) return;
    const n = Math.max(1, Math.min(20, Number(count) || 1));
    const prefix = namePrefix.trim() || 'WIN';
    setBusy(true);
    setProgress(5);
    setCreatedCount(0);
    try {
      const created: WindowModel[] = await api.batchCreate({ count: n, namePrefix: prefix, osType });
      setProgress(75);
      setCreatedCount(created.length);
      if (groupId) {
        await Promise.all(created.map((w) => api.updateWindow(w.id, { groupId })));
      }
      setProgress(100);
      onCreated?.();
      onClose();
      toast('批量创建完成', {
        desc: `已生成 ${created.length} 个环境，名称 ${prefix}-xx`,
        type: 'ok',
        dedupeKey: 'batch-create-ok'
      });
    } catch (err) {
      toast('批量创建失败', { desc: formatApiError(err), type: 'error', dedupeKey: 'batch-create-err' });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) onClose(); }}>
      <DialogContent size="md">
        <DialogHeader>
          <DialogTitle>批量创建窗口</DialogTitle>
          <DialogDescription>单次最多 20 个，一次提交后由服务端逐个创建（本页面不逐条刷新进度）</DialogDescription>
        </DialogHeader>
        <DialogBody className="flex flex-col gap-4">
          <div className="grid grid-cols-2 gap-4">
            <div>
              <FieldLabel htmlFor="batch-count" required>数量</FieldLabel>
              <Input
                id="batch-count"
                type="number"
                mono
                min={1}
                max={20}
                value={count}
                onChange={(e) => setCount(e.target.value)}
              />
              <FieldHint>单机版没有团队配额，本页单次上限 20 个</FieldHint>
            </div>
            <div>
              <FieldLabel htmlFor="batch-prefix" required>名称前缀</FieldLabel>
              <Input
                id="batch-prefix"
                mono
                autoComplete="off"
                value={namePrefix}
                onChange={(e) => setNamePrefix(e.target.value)}
              />
              <FieldHint>生成规则：前缀-两位序号，如 {namePrefix.trim() || 'WIN'}-01</FieldHint>
            </div>
          </div>

          <fieldset>
            <legend className="mb-1.5 text-label-md text-on-surface">系统模板</legend>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
              {OS_OPTIONS.map((opt) => {
                const active = osType === opt.value;
                return (
                  <label
                    key={opt.value}
                    className={`cursor-pointer rounded-md border p-3 flex flex-col gap-1 transition-colors duration-state-change ${
                      active
                        ? 'border-primary bg-surface-low text-on-surface'
                        : 'border-outline-variant bg-surface-lowest text-on-surface hover:bg-surface-container-low'
                    }`}
                  >
                    <input
                      type="radio"
                      name="batch-os"
                      value={opt.value}
                      checked={active}
                      onChange={() => setOsType(opt.value)}
                      className="sr-only"
                    />
                    <span className="text-title-sm">{opt.title}</span>
                    <span className="text-body-sm text-on-surface-variant">{opt.desc}</span>
                  </label>
                );
              })}
            </div>
          </fieldset>

          <div>
            <FieldLabel htmlFor="batch-group">目标分组（可选）</FieldLabel>
            <select
              id="batch-group"
              value={groupId}
              onChange={(e) => setGroupId(e.target.value)}
              className="w-full rounded-md bg-surface-lowest border border-outline-variant px-3 py-2 text-body-sm text-on-surface focus:outline-none focus:border-primary"
            >
              <option value="">未分组（默认）</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>{g.name}</option>
              ))}
            </select>
          </div>

          {busy || progress > 0 ? (
            <div className="flex flex-col gap-2" aria-live="polite">
              <div className="flex items-center justify-between text-body-sm text-on-surface-variant">
                <span>{busy ? '正在创建' : '已处理'}</span>
                <span className="font-mono tabular-nums">{busy ? Math.round(progress) : createdCount} / {Math.max(1, Math.min(20, Number(count) || 1))}</span>
              </div>
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-surface-container-high">
                <div className="h-full rounded-full bg-primary transition-all duration-state-change" style={{ width: `${progress}%` }} />
              </div>
            </div>
          ) : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={onClose}>取消</Button>
          <Button variant="primary" loading={busy} onClick={() => { void submit(); }}>开始创建</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export default BatchCreateModal;
