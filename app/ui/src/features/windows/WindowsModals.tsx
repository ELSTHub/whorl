import { useMemo } from 'react';
import type { GroupModel, WindowModel } from '../../lib/types';
import { BatchCreateModal } from './BatchCreateModal';
import { GroupsModal, MoveToGroupModal } from './GroupsModal';
import { RiskAlignModal } from './RiskAlignModal';
import { ArgsModal, DeleteWindowsDialog, ResetFingerprintModal, VerifyModal } from './VerifyAndArgsModals';
import { ExportModal, ImportModal } from './ImportExportModals';

export type ModalState =
  | { kind: 'none' }
  | { kind: 'batch' }
  | { kind: 'groups' }
  | { kind: 'import' }
  | { kind: 'export'; ids: string[] | null }
  | { kind: 'move'; ids: string[] }
  | { kind: 'reset'; ids: string[] }
  | { kind: 'delete'; ids: string[]; label: string }
  | { kind: 'args'; id: string }
  | { kind: 'verify'; id: string }
  | { kind: 'risk'; id: string };

export interface WindowsModalsProps {
  modal: ModalState;
  windows: WindowModel[];
  filteredRows: WindowModel[];
  selected: Set<string>;
  groups: GroupModel[];
  onClose: () => void;
  onChanged: () => void;
  onClearSelection: () => void;
}

export function WindowsModals({
  modal, windows, filteredRows, selected, groups,
  onClose, onChanged, onClearSelection
}: WindowsModalsProps) {
  const windowsById = useMemo(() => new Map(windows.map((w) => [w.id, w])), [windows]);

  const exportTargets = useMemo(() => {
    if (modal.kind !== 'export') return filteredRows;
    if (modal.ids) return modal.ids.map((id) => windowsById.get(id)).filter(Boolean) as WindowModel[];
    return selected.size ? windows.filter((w) => selected.has(w.id)) : filteredRows;
  }, [modal, windowsById, windows, selected, filteredRows]);

  const riskWindow = modal.kind === 'risk' ? windowsById.get(modal.id) : undefined;
  const clearAndReload = () => { onClearSelection(); onChanged(); };

  return (
    <>
      <BatchCreateModal
        open={modal.kind === 'batch'}
        groups={groups}
        onClose={onClose}
        onCreated={onChanged}
      />
      <GroupsModal
        open={modal.kind === 'groups'}
        groups={groups}
        onClose={onClose}
        onChanged={onChanged}
      />
      <MoveToGroupModal
        open={modal.kind === 'move'}
        ids={modal.kind === 'move' ? modal.ids : []}
        groups={groups}
        onClose={onClose}
        onMoved={clearAndReload}
      />
      <RiskAlignModal
        open={modal.kind === 'risk'}
        windowId={modal.kind === 'risk' ? modal.id : null}
        windowName={riskWindow?.name}
        onClose={onClose}
        onChanged={onChanged}
      />
      <ArgsModal
        open={modal.kind === 'args'}
        windowId={modal.kind === 'args' ? modal.id : null}
        onClose={onClose}
      />
      <VerifyModal
        open={modal.kind === 'verify'}
        windowId={modal.kind === 'verify' ? modal.id : null}
        onClose={onClose}
      />
      <ResetFingerprintModal
        open={modal.kind === 'reset'}
        ids={modal.kind === 'reset' ? modal.ids : []}
        onClose={onClose}
        onDone={clearAndReload}
      />
      <DeleteWindowsDialog
        open={modal.kind === 'delete'}
        ids={modal.kind === 'delete' ? modal.ids : []}
        label={modal.kind === 'delete' ? modal.label : ''}
        onClose={onClose}
        onDone={clearAndReload}
      />
      <ImportModal
        open={modal.kind === 'import'}
        windows={windows}
        preferredTargetId={selected.values().next().value || null}
        onClose={onClose}
        onDone={onChanged}
      />
      <ExportModal
        open={modal.kind === 'export'}
        windows={exportTargets}
        explicit={Boolean(modal.kind === 'export' && modal.ids)}
        selectedIds={selected}
        onClose={onClose}
      />
    </>
  );
}

export default WindowsModals;
