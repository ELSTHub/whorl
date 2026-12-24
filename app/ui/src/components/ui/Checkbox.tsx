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
        'peer size-4 shrink-0 rounded-sm border border-outline bg-surface-lowest',
        'transition-colors duration-state-change ease-state',
        'data-[state=checked]:border-primary data-[state=checked]:bg-primary data-[state=checked]:text-on-primary',
        'data-[state=indeterminate]:border-primary data-[state=indeterminate]:bg-primary data-[state=indeterminate]:text-on-primary',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      {...props}
    >
      <RadixCheckbox.Indicator className="flex items-center justify-center text-current">
        {props.checked === 'indeterminate' ? <Minus className="size-3" strokeWidth={2.5} /> : <Check className="size-3" strokeWidth={2.5} />}
      </RadixCheckbox.Indicator>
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
