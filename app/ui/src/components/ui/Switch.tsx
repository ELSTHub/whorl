import { useId, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { cn } from './cn';

export interface SwitchProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'onChange'> {
  checked: boolean;
  onChange?: (checked: boolean) => void;
  label?: ReactNode;
  description?: ReactNode;
}

export function Switch({
  checked,
  onChange,
  label,
  description,
  className,
  disabled,
  id,
  onClick,
  style,
  'aria-labelledby': ariaLabelledByProp,
  'aria-describedby': ariaDescribedByProp,
  ...props
}: SwitchProps) {
  const generatedId = useId();
  const labelId = label ? `${generatedId}-label` : undefined;
  const descriptionId = description ? `${generatedId}-desc` : undefined;
  const ariaLabelledBy = ariaLabelledByProp ?? labelId;
  const ariaDescribedBy = [ariaDescribedByProp, descriptionId].filter(Boolean).join(' ') || undefined;

  const control = (
    <button
      type="button"
      role="switch"
      id={id}
      aria-checked={checked}
      aria-labelledby={ariaLabelledBy}
      aria-describedby={ariaDescribedBy}
      disabled={disabled}
      onClick={(e) => {
        onClick?.(e);
        if (!e.defaultPrevented && !disabled) onChange?.(!checked);
      }}
      className={cn(
        'hit-target-24 focus-ring relative inline-flex min-h-[24px] w-9 -my-0.5 shrink-0 items-center justify-center rounded-full',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      style={{
        background: 'transparent',
        border: 'none',
        padding: 0,
        ...style
      }}
      {...props}
    >
      <span
        aria-hidden="true"
        className="relative inline-flex h-5 w-9 items-center rounded-full transition-colors"
        style={{ background: checked ? 'var(--w-brand)' : 'var(--w-border-control)' }}
      >
        <span
          className="pointer-events-none absolute left-0.5 block size-4 rounded-full bg-white shadow transition-transform"
          style={{ transform: checked ? 'translateX(16px)' : 'translateX(0px)' }}
        />
      </span>
    </button>
  );

  if (!label && !description) return control;
  return (
    <div className="flex items-center justify-between gap-3 select-none">
      <span className="flex min-w-0 flex-col gap-0.5">
        {label && (
          <span id={labelId} className="text-body-sm font-medium" style={{ color: 'var(--w-text)' }}>
            {label}
          </span>
        )}
        {description && (
          <span id={descriptionId} className="text-label-sm" style={{ color: 'var(--w-text-muted)' }}>
            {description}
          </span>
        )}
      </span>
      {control}
    </div>
  );
}
