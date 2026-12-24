import { ArrowRight, Monitor, Plus, Upload } from 'lucide-react';
import { Button } from '../../components/ui';

export interface WindowsEmptyStateProps {
  onNew: () => void;
  onImport: () => void;
  onBatch: () => void;
}

export function WindowsEmptyState({ onNew, onImport, onBatch }: WindowsEmptyStateProps) {
  return (
    <section aria-label="空状态引导" className="w-full flex flex-col items-center py-gutter-xl">
      <div className="w-full max-w-xl rounded-lg bg-surface-container-lowest border border-outline-variant p-gutter-xl flex flex-col items-center text-center gap-gutter-lg">
        <div className="w-14 h-14 rounded-lg bg-surface-container-low border border-outline-variant flex items-center justify-center text-primary">
          <Monitor className="size-7" aria-hidden="true" strokeWidth={1.75} />
        </div>

        <div className="flex flex-col items-center gap-gutter-xs">
          <h1 className="font-headline text-headline-lg text-on-surface">还没有隔离窗口</h1>
          <p className="font-body text-body-md text-on-surface-variant max-w-md text-pretty">
            创建一个独立环境来隔离不同账号的登录态、代理出口与浏览器指纹。
          </p>
        </div>

        <div className="flex flex-wrap items-center justify-center gap-gutter-sm">
          <Button
            variant="primary"
            size="lg"
            icon={<Plus className="size-[18px]" aria-hidden="true" />}
            onClick={onNew}
          >
            新建第一个窗口
          </Button>
          <Button
            variant="secondary"
            size="lg"
            icon={<Upload className="size-[18px] text-on-surface-variant" aria-hidden="true" />}
            onClick={onImport}
          >
            导入已有配置
          </Button>
        </div>

        <div className="w-full pt-gutter-md border-t border-outline-variant grid grid-cols-1 sm:grid-cols-2 gap-gutter-sm text-left">
          <button
            type="button"
            onClick={onNew}
            className="rounded-md bg-surface-container-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-xs transition-colors duration-state-change ease-state hover:border-primary hover:bg-surface-container focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
          >
            <div className="flex items-center justify-between gap-gutter-sm w-full">
              <span className="font-title text-title-sm text-primary">快速新建隐私环境</span>
              <ArrowRight className="size-4 text-on-surface-variant" aria-hidden="true" />
            </div>
            <span className="font-body text-body-sm text-on-surface-variant">
              独立隐私内核 · 确定性指纹 · 零远程调试暴露
            </span>
          </button>

          <button
            type="button"
            onClick={onBatch}
            className="rounded-md bg-surface-container-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-xs transition-colors duration-state-change ease-state hover:border-primary hover:bg-surface-container focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
          >
            <div className="flex items-center justify-between gap-gutter-sm w-full">
              <span className="font-title text-title-sm text-on-surface">批量创建多个环境</span>
              <ArrowRight className="size-4 text-on-surface-variant" aria-hidden="true" />
            </div>
            <span className="font-body text-body-sm text-on-surface-variant">
              一键按模板与分组生成多窗口
            </span>
          </button>
        </div>
      </div>
    </section>
  );
}
