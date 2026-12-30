import { type ButtonHTMLAttributes, type ReactNode } from 'react';
import { cn } from './cn';

export interface SwitchProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'onChange'> {
  checked: boolean;
  onChange?: (checked: boolean) => void;
  label?: ReactNode;
  description?: ReactNode;
}

export function Switch({ checked, onChange, label, description, className, disabled, id, onClick, ...props }: SwitchProps) {
  const control = (
    <button
      type="button"
      role="switch"
      id={id}
      aria-checked={checked}
      disabled={disabled}
      onClick={(e) => {
        onClick?.(e);
        if (!e.defaultPrevented && !disabled) onChange?.(!checked);
      }}
      className={cn(
        'relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--w-brand)] focus-visible:ring-offset-2',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      style={{
        background: checked ? 'var(--w-brand)' : 'var(--w-border-control)',
        border: 'none',
        padding: 0
      }}
      {...props}
    >
      <span
        className="pointer-events-none absolute left-0.5 block size-4 rounded-full bg-white shadow transition-transform"
        style={{ transform: checked ? 'translateX(16px)' : 'translateX(0px)' }}
      />
    </button>
  );

  if (!label && !description) return control;
  return (
    <div className="flex items-center justify-between gap-3 select-none">
      <span className="flex min-w-0 flex-col gap-0.5">
        {label && <span className="text-[13px] font-medium" style={{ color: 'var(--w-text)' }}>{label}</span>}
        {description && <span className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>{description}</span>}
      </span>
      {control}
    </div>
  );
}
