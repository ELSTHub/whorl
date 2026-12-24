import { forwardRef, type ComponentPropsWithoutRef, type ReactNode } from 'react';
import * as RadixSwitch from '@radix-ui/react-switch';
import { cn } from './cn';

export interface SwitchProps extends ComponentPropsWithoutRef<typeof RadixSwitch.Root> {
  label?: ReactNode;
  description?: ReactNode;
}

export const Switch = forwardRef<HTMLButtonElement, SwitchProps>(function Switch(
  { className, label, description, id, ...props },
  ref
) {
  const autoId = id || undefined;
  const control = (
    <RadixSwitch.Root
      ref={ref}
      id={autoId}
      className={cn(
        'peer inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border border-transparent',
        'transition-colors duration-state-change ease-state',
        'data-[state=checked]:bg-primary data-[state=unchecked]:bg-surface-highest data-[state=unchecked]:border-outline-variant',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-surface',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      {...props}
    >
      <RadixSwitch.Thumb
        className={cn(
          'pointer-events-none block size-4 rounded-full bg-white shadow-sm ring-0',
          'transition-transform duration-state-change ease-state',
          'data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0.5'
        )}
      />
    </RadixSwitch.Root>
  );
  if (!label && !description) return control;
  return (
    <label htmlFor={autoId} className="inline-flex cursor-pointer items-start justify-between gap-3 select-none">
      <span className="flex flex-col gap-0.5">
        {label && <span className="text-body-md text-on-surface">{label}</span>}
        {description && <span className="text-body-sm text-on-surface-variant">{description}</span>}
      </span>
      {control}
    </label>
  );
});
