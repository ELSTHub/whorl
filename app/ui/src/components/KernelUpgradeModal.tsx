import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { formatApiError } from '../lib/format';
import { upgradeKernelWithRestart } from '../lib/kernel-download';
import { queryKeys } from '../queries/keys';
import { ConfirmModal } from './ConfirmModal';
import { message } from './ui/message';

export interface KernelUpgradeModalProps {
  open: boolean;
  targetVersion: string;
  onClose: () => void;
}

export function KernelUpgradeModal({ open, targetVersion, onClose }: KernelUpgradeModalProps) {
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');

  const runUpgrade = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const res = await upgradeKernelWithRestart({
        onProgress: (_p, n) => setNote(n)
      });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all })
      ]);
      if (res.reopenFailed > 0) message.warning('内核已升级，部分窗口需要手动重新打开');
      else message.success('内核升级完成');
      setBusy(false);
      onClose();
    } catch (err) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      message.error(`内核升级失败：${formatApiError(err, '请稍后重试')}`);
      setBusy(false);
    }
  };

  return (
    <ConfirmModal
      open={open}
      ariaLabel="升级浏览器内核"
      title="升级浏览器内核"
      description={busy
        ? note
        : `浏览器内核有新版本（${targetVersion}）。升级时会先关闭正在运行的窗口，完成后自动重新打开。`}
      confirmText={busy ? '升级中…' : '立即升级'}
      cancelText="暂不升级"
      onClose={() => {
        if (!busy) onClose();
      }}
      onConfirm={runUpgrade}
    />
  );
}
