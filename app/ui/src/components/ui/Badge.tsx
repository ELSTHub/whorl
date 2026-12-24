import { forwardRef, type HTMLAttributes } from 'react';
import { cn } from './cn';

export type BadgeVariant = 'primary-pill' | 'neutral-pill' | 'running' | 'stopped' | 'warning' | 'danger' | 'error';

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement> {
  variant?: BadgeVariant;
  dot?: boolean;
}

const variantCls: Record<BadgeVariant, string> = {
  'primary-pill': 'bg-surface-low border border-outline-variant text-primary font-mono',
  'neutral-pill': 'bg-surface-low border border-outline-variant text-on-surface-variant',
  running: 'bg-running text-on-running border border-transparent',
  stopped: 'bg-surface-low border border-outline-variant text-on-surface-variant',
  warning: 'bg-warning-container text-on-warning-container border border-transparent',
  danger: 'bg-error-container text-on-error-container border border-transparent',
  error: 'bg-error-container text-on-error-container border border-transparent'
};

export const Badge = forwardRef<HTMLSpanElement, BadgeProps>(function Badge(
  { variant = 'neutral-pill', dot = false, className, children, ...rest },
  ref
) {
  return (
    <span
      ref={ref}
      className={cn(
        'shrink-0 w-max inline-flex items-center gap-1 rounded-full px-2 py-0.5 font-label text-label-sm leading-4',
        variantCls[variant],
        className
      )}
      {...rest}
    >
      {dot && (
        <span
          aria-hidden="true"
          className={cn('size-1.5 rounded-full', variant === 'running' ? 'bg-current' : 'bg-current opacity-70')}
        />
      )}
      {children}
    </span>
  );
});
