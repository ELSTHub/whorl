import { Monitor, Plus } from 'lucide-react';
import type { ComponentType } from 'react';
import { cn } from '../ui/cn';
import { navigateToHash } from '../../lib/router';

export interface DockItem {
  key: string;
  label: string;
  href: string;
  match: (path: string) => boolean;
  Icon: ComponentType<{ className?: string }>;
}

export const DOCK_ITEMS: DockItem[] = [
  { key: 'windows', label: '窗口管理', href: '#/windows', Icon: Monitor, match: (p) => p === '/' || p === '/windows' }
];

export interface FloatingDockProps {
  currentPath: string;
  onNewWindow?: () => void;
}

export function FloatingDock({ currentPath, onNewWindow }: FloatingDockProps) {
  const newActive = currentPath === '/windows/new' || (currentPath.startsWith('/windows/') && currentPath !== '/windows/');
  const handleNew = () => {
    if (onNewWindow) onNewWindow();
    else navigateToHash('/windows/new');
  };

  return (
    <nav
      aria-label="底部悬浮导航栏"
      className="fixed bottom-4 left-1/2 -translate-x-1/2 z-40 rounded-full bg-surface-lowest border border-outline-variant shadow-dock px-gutter-sm py-1.5 flex items-center gap-gutter-xs max-w-[calc(100vw-16px)] overflow-x-auto"
    >
      {DOCK_ITEMS.map((item) => {
        const active = item.match(currentPath);
        const Icon = item.Icon;
        return (
          <a
            key={item.key}
            href={item.href}
            aria-current={active ? 'page' : undefined}
            className={cn(
              'shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full px-gutter-md py-1.5 font-label text-label-md transition-colors duration-state-change ease-state focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary',
              active
                ? 'bg-surface-low border border-outline-variant text-primary'
                : 'text-on-surface-variant hover:text-on-surface hover:bg-surface-container-low border border-transparent'
            )}
          >
            <Icon className="size-[18px]" />
            <span>{item.label}</span>
          </a>
        );
      })}

      <span className="h-5 w-px shrink-0 bg-outline-variant mx-gutter-xs" aria-hidden="true" />

      <button
        type="button"
        onClick={handleNew}
        aria-current={newActive ? 'page' : undefined}
        className={cn(
          'shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-primary text-on-primary px-gutter-md py-1.5 font-label text-label-md transition-colors duration-state-change ease-state hover:bg-primary-container focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2',
          newActive && 'ring-2 ring-primary/25'
        )}
      >
        <Plus className="size-[18px]" aria-hidden="true" />
        <span>新建窗口</span>
      </button>
    </nav>
  );
}
