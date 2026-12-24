import { forwardRef, type TextareaHTMLAttributes } from 'react';
import { cn } from './cn';
import { inputBaseCls } from './Input';

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
  mono?: boolean;
}

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaProps>(function Textarea(
  { className, invalid, mono, rows = 4, ...rest },
  ref
) {
  return (
    <textarea
      ref={ref}
      rows={rows}
      aria-invalid={invalid || undefined}
      className={cn(
        inputBaseCls, 'leading-relaxed resize-y',
        mono && 'font-mono tabular-nums',
        invalid && 'border-error focus:border-error focus:ring-error/15',
        className
      )}
      {...rest}
    />
  );
});
