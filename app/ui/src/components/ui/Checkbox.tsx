import { forwardRef, type ComponentPropsWithoutRef, type ReactNode } from 'react';
import * as RadixCheckbox from '@radix-ui/react-checkbox';
import { Check, Minus } from 'lucide-react';
import { cn } from './cn';

export interface CheckboxProps extends ComponentPropsWithoutRef<typeof RadixCheckbox.Root> {
  label?: ReactNode;
  description?: ReactNode;
}

export const Checkbox = forwardRef<HTMLButtonElement, CheckboxProps>(function Checkbox(
  { className, label, description, id, ...props },
  ref
) {
  const box = (
    <RadixCheckbox.Root
      ref={ref}
      id={id}
      className={cn(
        'peer group inline-flex size-[24px] -m-1 shrink-0 cursor-pointer items-center justify-center rounded-[6px]',
        'focus-ring disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      {...props}
    >
      <span
        className={cn(
          'flex size-4 items-center justify-center rounded-sm border border-outline bg-surface-lowest',
          'transition-colors duration-state-change ease-state',
          'group-data-[state=checked]:border-primary group-data-[state=checked]:bg-primary group-data-[state=checked]:text-on-primary',
          'group-data-[state=indeterminate]:border-primary group-data-[state=indeterminate]:bg-primary group-data-[state=indeterminate]:text-on-primary'
        )}
      >
        <RadixCheckbox.Indicator className="flex items-center justify-center text-current">
          {props.checked === 'indeterminate' ? <Minus className="size-3" strokeWidth={2.5} /> : <Check className="size-3" strokeWidth={2.5} />}
        </RadixCheckbox.Indicator>
      </span>
    </RadixCheckbox.Root>
  );
  if (!label && !description) return box;
  return (
    <label htmlFor={id} className="inline-flex cursor-pointer items-start gap-2.5 select-none">
      <span className="mt-0.5">{box}</span>
      <span className="flex flex-col gap-0.5">
        {label && <span className="text-body-sm text-on-surface">{label}</span>}
        {description && <span className="text-body-sm text-on-surface-variant">{description}</span>}
      </span>
    </label>
  );
});
