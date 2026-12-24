import { useEffect, useState } from 'react';
import { Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import { formatApiError } from '../../lib/format';
import type { GroupModel } from '../../lib/types';
import {
  Button, ConfirmDialog, Dialog, DialogBody, DialogContent, DialogDescription,
  DialogFooter, DialogHeader, DialogTitle, FieldHint, FieldLabel, Input, toast
} from '../../components/ui';

export interface GroupsModalProps {
  open: boolean;
  groups: GroupModel[];
  onClose: () => void;
  onChanged?: () => void;
}

export function GroupsModal({ open, groups, onClose, onChanged }: GroupsModalProps) {
  const [newName, setNewName] = useState('');
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<GroupModel | null>(null);

  useEffect(() => {
    if (open) {
      setNewName('');
      setDrafts(Object.fromEntries(groups.map((g) => [g.id, g.name])));
    }
  }, [open, groups]);

  const create = async () => {
    const name = newName.trim();
    if (!name) { toast('分组名不能为空', { type: 'error' }); return; }
    setBusyId('__new__');
    try {
      await api.createGroup(name);
      setNewName('');
      toast('分组已创建', { desc: name, type: 'ok' });
      onChanged?.();
    } catch (err) {
      toast('创建失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      setBusyId(null);
    }
  };

  const rename = async (g: GroupModel) => {
    const name = (drafts[g.id] ?? g.name).trim();
    if (!name) { toast('分组名不能为空', { type: 'error' }); return; }
    setBusyId(g.id);
    try {
      await api.updateGroup(g.id, { name });
      toast('分组已改名', { desc: name, type: 'ok' });
      onChanged?.();
    } catch (err) {
      toast('改名失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      setBusyId(null);
    }
  };

  const remove = async () => {
    const target = deleteTarget;
    if (!target) return;
    setBusyId(target.id);
    try {
      await api.deleteGroup(target.id);
      setDeleteTarget(null);
      toast('分组已删除', { desc: '组内环境已回到未分组', type: 'ok' });
      onChanged?.();
    } catch (err) {
      toast('删除失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <>
      <Dialog open={open} onOpenChange={(o) => { if (!o) onClose(); }}>
        <DialogContent size="sm">
          <DialogHeader>
            <DialogTitle>管理分组</DialogTitle>
            <DialogDescription>分组只影响筛选与显示；删除分组不会删除环境，环境会回到「未分组」。</DialogDescription>
          </DialogHeader>
          <DialogBody className="flex flex-col gap-4">
            <div>
              <FieldLabel htmlFor="new-group-name">新建分组</FieldLabel>
              <div className="flex items-center gap-2">
                <Input
                  id="new-group-name"
                  value={newName}
                  maxLength={40}
                  autoComplete="off"
                  placeholder="例如：电商-美区"
                  onChange={(e) => setNewName(e.target.value)}
                  onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void create(); } }}
                />
                <Button variant="primary" loading={busyId === '__new__'} onClick={() => { void create(); }}>新建</Button>
              </div>
            </div>

            <div className="flex flex-col divide-y divide-outline-variant rounded-md border border-outline-variant bg-surface-lowest" aria-busy={busyId !== null}>
              {groups.length === 0 ? (
                <p className="px-3 py-4 text-body-sm text-on-surface-variant">还没有分组。</p>
              ) : groups.map((g) => {
                const value = drafts[g.id] ?? g.name;
                const dirty = value.trim() !== g.name && value.trim().length > 0;
                return (
                  <div key={g.id} className="flex items-center gap-2 px-3 py-2">
                    <Input
                      value={value}
                      maxLength={40}
                      aria-label={`分组名 ${g.name}`}
                      onChange={(e) => setDrafts((prev) => ({ ...prev, [g.id]: e.target.value }))}
                      onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void rename(g); } }}
                    />
                    <span className="shrink-0 font-mono text-mono-sm text-on-surface-variant tabular-nums">{g.count || 0} 个</span>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={!dirty}
                      loading={busyId === g.id}
                      onClick={() => { void rename(g); }}
                    >
                      保存
                    </Button>
                    <Button
                      variant="icon"
                      size="sm"
                      aria-label={`删除分组 ${g.name}`}
                      title="删除分组"
                      onClick={() => setDeleteTarget(g)}
                    >
                      <Trash2 className="size-4" aria-hidden="true" />
                    </Button>
                  </div>
                );
              })}
            </div>
          </DialogBody>
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>关闭</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="删除分组"
        description={`删除分组「${deleteTarget?.name || ''}」。组内环境不会被删除，会回到「未分组」。`}
        confirmText="删除"
        danger
        loading={Boolean(deleteTarget && busyId === deleteTarget.id)}
        onConfirm={() => { void remove(); }}
        onCancel={() => setDeleteTarget(null)}
      />
    </>
  );
}

export interface MoveToGroupModalProps {
  open: boolean;
  ids: string[];
  groups: GroupModel[];
  onClose: () => void;
  onMoved?: () => void;
}

export function MoveToGroupModal({ open, ids, groups, onClose, onMoved }: MoveToGroupModalProps) {
  const [targetGroup, setTargetGroup] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) setTargetGroup('');
  }, [open]);

  const submit = async () => {
    if (busy || !ids.length) return;
    setBusy(true);
    try {
      await Promise.all(ids.map((id) => api.updateWindow(id, { groupId: targetGroup })));
      onClose();
      toast('已移动分组', { desc: `${ids.length} 个环境已更新`, type: 'ok' });
      onMoved?.();
    } catch (err) {
      toast('移动失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => { if (!o && !busy) onClose(); }}>
      <DialogContent size="sm">
        <DialogHeader>
          <DialogTitle>移动到分组</DialogTitle>
          <DialogDescription>将 {ids.length} 个环境移动到目标分组</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <FieldLabel htmlFor="move-target-group">目标分组</FieldLabel>
          <select
            id="move-target-group"
            value={targetGroup}
            onChange={(e) => setTargetGroup(e.target.value)}
            className="w-full rounded-md bg-surface-lowest border border-outline-variant px-3 py-2 text-body-sm text-on-surface focus:outline-none focus:border-primary"
          >
            <option value="">未分组</option>
            {groups.map((g) => (
              <option key={g.id} value={g.id}>{g.name}</option>
            ))}
          </select>
          <FieldHint>只改这些窗口的 groupId；空分组不会自动删除，需要单独删除分组。</FieldHint>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" disabled={busy} onClick={onClose}>取消</Button>
          <Button variant="primary" loading={busy} onClick={() => { void submit(); }}>移动</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export default GroupsModal;
