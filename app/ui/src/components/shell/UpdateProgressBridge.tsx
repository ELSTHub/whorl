import { useEffect } from 'react';
import { onUpdateProgress } from '../../lib/host';
import { toast } from '../ui/Toast';

export function UpdateProgressBridge() {
  useEffect(() => onUpdateProgress((p) => {
    const key = 'whorl-app-update-progress';
    const verText = p.version ? `v${String(p.version).replace(/^v/, '')}` : '';
    if (p.phase === 'auto-started') {
      toast('发现新版本，正在后台下载', { desc: `${verText} · 下载完成后将自动安装并重启`, type: 'info', ms: 12000, dedupeKey: key });
      return;
    }
    if (p.phase === 'downloading') {
      const pct = p.total && p.total > 0 ? ` ${Math.min(100, Math.round(((p.downloaded || 0) / p.total) * 100))}%` : '';
      toast('正在下载桌面端更新', { desc: `${verText}${pct}`.trim(), type: 'info', ms: 15000, dedupeKey: key });
      return;
    }
    if (p.phase === 'installing') {
      toast('正在安装更新并重启', { desc: `${verText} · 正在停止后端服务并启动新版本`.trim(), type: 'ok', ms: 15000, dedupeKey: key });
      return;
    }
    if (p.phase === 'error') {
      toast('自动更新失败', { desc: p.message || '请前往设置手动检查更新', type: 'error', ms: 10000, dedupeKey: key });
    }
  }), []);

  return null;
}
