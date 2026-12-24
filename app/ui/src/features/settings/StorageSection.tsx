import type { Ref } from 'react';
import { FolderOpen } from 'lucide-react';
import { copyText } from '../../lib/format';
import * as host from '../../lib/host';
import type { ShellKind } from '../../lib/types';
import { toast } from '../../components/ui';
import { SectionCard, SwitchRow, monoInputCls, pillSecondaryCls, type SettingsDraft } from './settings-shared';

export function StorageSection({
  draft, patch, home, shell, sectionRef
}: {
  draft: SettingsDraft;
  patch: (p: Partial<SettingsDraft>) => void;
  home: string;
  shell: ShellKind;
  sectionRef?: Ref<HTMLElement>;
}) {
  const profileDir = home ? `${home}/profiles` : '<WHORL_HOME>/profiles';
  const isDesktop = shell !== 'web';

  const handleOpenOrCopy = async () => {
    if (isDesktop) {
      const ok = await host.openDataDir();
      if (!ok) toast('打开数据目录失败', { desc: '桌面壳未响应 openDataDir，请手动打开上方目录', type: 'error' });
      return;
    }
    const ok = await copyText(profileDir);
    if (ok) toast('路径已复制', { desc: profileDir, type: 'ok' });
  };

  return (
    <SectionCard
      id="sec-storage"
      title="数据与存储路径"
      sectionRef={sectionRef}
      right={
        <span className="shrink-0 w-max rounded-full bg-surface-low border border-outline-variant px-gutter-sm py-0.5 font-mono text-mono-sm text-on-surface-variant tabular-nums">
          本机加密存储
        </span>
      }
    >
      <div className="flex flex-col gap-gutter-xs">
        <label htmlFor="settings-profile-dir" className="font-label text-label-md text-on-surface">环境配置与缓存根目录</label>
        <div className="flex flex-wrap sm:flex-nowrap items-center gap-gutter-sm">
          <input
            id="settings-profile-dir"
            type="text"
            readOnly
            value={profileDir}
            aria-label="环境配置与缓存根目录"
            className={`${monoInputCls} flex-1 min-w-0 !bg-surface-low !text-mono-sm !text-on-surface-variant`}
          />
          <button type="button" className={pillSecondaryCls} onClick={handleOpenOrCopy}>
            {isDesktop ? <FolderOpen className="size-3.5" aria-hidden="true" /> : null}
            <span>{isDesktop ? '打开目录' : '复制路径'}</span>
          </button>
        </div>
        <span className="font-body text-[12px] text-on-surface-variant">
          内核实际以 {`${profileDir}/<id>`} 作为各环境的用户数据目录（--user-data-dir）。
        </span>
      </div>

      <div className="flex flex-col gap-gutter-xs">
        <label htmlFor="settings-cache-dir" className="font-label text-label-md text-on-surface">自定义缓存目录（cacheDir）</label>
        <input
          id="settings-cache-dir"
          type="text"
          value={draft.cacheDir}
          placeholder="未设置（使用默认缓存位置）"
          onChange={(e) => patch({ cacheDir: e.target.value })}
          className={`${monoInputCls} !text-mono-sm`}
        />
        <span className="font-body text-[12px] text-on-surface-variant">
          仅写入偏好配置：当前版本后端只保存 cacheDir 字段，内核仍按上方 profiles 目录读写。
        </span>
      </div>

      <SwitchRow
        title="自动清理临时缓存"
        desc={`仅写入偏好配置（当前 ${draft.cleanEnabled ? `每 ${draft.cleanCycle || 7} 天` : '不自动清理'}），不删除 Cookie 与本地登录态；后端暂无定时清理任务。`}
        checked={draft.cleanEnabled}
        onChange={(next) =>
          patch({ cleanEnabled: next, cleanCycle: next ? (draft.cleanCycle > 0 ? draft.cleanCycle : 7) : 0 })
        }
        label="自动清理临时缓存"
      />
    </SectionCard>
  );
}

export default StorageSection;
