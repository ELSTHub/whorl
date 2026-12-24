import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { Loader2 } from 'lucide-react';
import { cn } from './cn';

export type ButtonVariant = 'primary' | 'secondary' | 'danger-soft' | 'danger' | 'ghost' | 'icon';
export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  loading?: boolean;
  icon?: ReactNode;
}

const variantCls: Record<ButtonVariant, string> = {
  primary: 'bg-primary text-on-primary hover:bg-primary-container focus-visible:ring-primary',
  secondary: 'bg-surface-low border border-outline-variant text-on-surface hover:bg-surface-container focus-visible:ring-primary',
  'danger-soft': 'bg-error-container text-on-error-container hover:brightness-95 focus-visible:ring-error',
  danger: 'bg-error text-on-error hover:opacity-90 focus-visible:ring-error',
  ghost: 'bg-transparent text-on-surface-variant hover:bg-surface-container-low hover:text-on-surface focus-visible:ring-primary',
  icon: 'bg-transparent text-on-surface-variant hover:bg-surface-container hover:text-on-surface focus-visible:ring-primary rounded-full'
};

const sizeCls: Record<ButtonSize, string> = {
  sm: 'px-2.5 py-1 text-label-sm gap-1',
  md: 'px-4 py-1.5 text-label-md gap-1.5',
  lg: 'px-6 py-2 text-label-lg gap-1.5'
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = 'secondary', size = 'md', loading = false, icon, className, children, disabled, onClick, type = 'button', ...rest },
  ref
) {
  const isIcon = variant === 'icon';
  const iconSizeCls = size === 'sm' ? 'w-7 h-7' : size === 'lg' ? 'w-10 h-10' : 'w-8 h-8';
  const handleClick: ButtonHTMLAttributes<HTMLButtonElement>['onClick'] = (e) => {
    if (loading || disabled) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    onClick?.(e);
  };
  return (
    <button
      ref={ref}
      type={type}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      onClick={handleClick}
      className={cn(
        'shrink-0 w-max inline-flex items-center justify-center rounded-full font-label font-medium select-none',
        'transition-colors duration-state-change ease-state focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-offset-1',
        'disabled:opacity-50 disabled:pointer-events-none active:translate-y-px motion-safe:active:translate-y-0',
        variantCls[variant],
        isIcon ? iconSizeCls : sizeCls[size],
        className
      )}
      {...rest}
    >
      {loading ? <Loader2 className="size-3.5 animate-spin" aria-hidden="true" /> : icon}
      {!isIcon && children ? <span>{children}</span> : isIcon ? children : null}
    </button>
  );
});
