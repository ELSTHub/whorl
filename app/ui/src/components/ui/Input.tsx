import { forwardRef, type InputHTMLAttributes, type TextareaHTMLAttributes } from 'react';
import { cn } from './cn';

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
  mono?: boolean;
}

export const inputBaseCls =
  'w-full rounded-md bg-surface-lowest border border-outline-variant px-3 py-2 text-body-sm text-on-surface ' +
  'placeholder:text-on-surface-variant/70 transition-colors duration-state-change ease-state ' +
  'hover:border-outline focus:outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 ' +
  'disabled:opacity-50 disabled:cursor-not-allowed';

export const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { className, invalid, mono, type = 'text', ...rest },
  ref
) {
  return (
    <input
      ref={ref}
      type={type}
      aria-invalid={invalid || undefined}
      className={cn(inputBaseCls, mono && 'font-mono tabular-nums', invalid && 'border-error focus:border-error focus:ring-error/15', className)}
      {...rest}
    />
  );
});

export { Textarea, type TextareaProps } from './Textarea';

export function FieldHint({
  id,
  children,
  error,
  className
}: {
  id?: string;
  children?: React.ReactNode;
  error?: string | null;
  className?: string;
}) {
  if (error) return <p id={id} role="alert" className={cn('mt-1 text-body-sm text-error', className)}>{error}</p>;
  if (!children) return null;
  return <p id={id} className={cn('mt-1 text-body-sm text-on-surface-variant', className)}>{children}</p>;
}

export function FieldLabel({ htmlFor, children, required, className }: { htmlFor?: string; children: React.ReactNode; required?: boolean; className?: string }) {
  return (
    <label htmlFor={htmlFor} className={cn('mb-1.5 block text-label-md text-on-surface', className)}>
      {children}
      {required && <span className="ml-1 text-error" aria-hidden="true">*</span>}
    </label>
  );
}
