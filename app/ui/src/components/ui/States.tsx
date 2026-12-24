import type { ReactNode } from 'react';
import { AlertTriangle, Inbox } from 'lucide-react';
import { Button } from './Button';
import { cn } from './cn';

export interface EmptyStateProps {
  icon?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  desc?: ReactNode;
  actionLabel?: ReactNode;
  onAction?: () => void;
  action?: ReactNode;
  compact?: boolean;
  className?: string;
}

export function EmptyState({
  icon, title, description, desc, actionLabel, onAction, action, compact = false, className
}: EmptyStateProps) {
  const text = description ?? desc;
  return (
    <div
      className={cn(
        'flex flex-col items-center justify-center text-center rounded-md border border-dashed border-outline-variant bg-surface-lowest',
        compact ? 'px-4 py-6 gap-2' : 'px-6 py-12 gap-3',
        className
      )}
    >
      <div className={cn('flex items-center justify-center rounded-md bg-surface-low text-primary', compact ? 'size-10' : 'size-14')}>
        {icon ?? <Inbox className={compact ? 'size-5' : 'size-7'} aria-hidden="true" />}
      </div>
      <h3 className={cn('font-semibold text-on-surface', compact ? 'text-title-sm' : 'text-title-md')}>{title}</h3>
      {text && <p className="max-w-md text-body-sm text-on-surface-variant text-pretty">{text}</p>}
      {action}
      {!action && actionLabel && onAction && (
        <Button variant="primary" onClick={onAction} className="mt-1">{actionLabel}</Button>
      )}
    </div>
  );
}

export interface ErrorBoxProps {
  title?: ReactNode;
  description?: ReactNode;
  desc?: ReactNode;
  error?: unknown;
  code?: string;
  onRetry?: () => void;
  actionLabel?: ReactNode;
  compact?: boolean;
  className?: string;
}

export function ErrorBox({
  title = '加载失败', description, desc, error, code, onRetry, actionLabel = '重试', compact = false, className
}: ErrorBoxProps) {
  const detail = description ?? desc ?? (error instanceof Error ? error.message : error ? String(error) : '');
  return (
    <div
      role="alert"
      className={cn(
        'flex items-start gap-3 rounded-md border border-error/30 bg-error-container/40 text-on-error-container',
        compact ? 'px-3 py-2.5' : 'px-4 py-3.5',
        className
      )}
    >
      <AlertTriangle className="mt-0.5 size-4 shrink-0 text-error" aria-hidden="true" />
      <div className="min-w-0 flex-1">
        <div className="text-title-sm font-semibold text-on-surface">{title}</div>
        {detail && <p className="mt-0.5 text-body-sm text-on-surface-variant break-words">{detail}</p>}
        {code && <code className="mt-1 block text-mono-sm text-on-surface-variant">{code}</code>}
      </div>
      {onRetry && (
        <Button variant="secondary" size="sm" onClick={onRetry}>{actionLabel}</Button>
      )}
    </div>
  );
}

export interface SkeletonListProps {
  rows?: number;
  cols?: number;
  className?: string;
}

export function SkeletonList({ rows = 6, cols = 4, className }: SkeletonListProps) {
  return (
    <div className={cn('divide-y divide-outline-variant overflow-hidden rounded-md border border-outline-variant bg-surface-lowest', className)} aria-busy="true" aria-label="正在加载">
      {Array.from({ length: rows }, (_, r) => (
        <div key={r} className="flex items-center gap-4 px-4 py-3" style={{ minHeight: 52 }}>
          <span className="size-8 shrink-0 rounded-full bg-surface-container sk-pulse" />
          <div className="flex flex-1 items-center gap-4">
            <span className="h-3 rounded bg-surface-container sk-pulse" style={{ width: `${28 + ((r * 7) % 16)}%` }} />
            {Array.from({ length: Math.max(0, cols - 1) }, (_, c) => (
              <span key={c} className="hidden h-3 rounded bg-surface-low sk-pulse md:block" style={{ width: `${48 + ((r + c) % 4) * 16}px` }} />
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
