import {
  cloneElement,
  isValidElement,
  useId,
  type CSSProperties,
  type ReactElement,
  type ReactNode
} from 'react';
import { cn } from './cn';
import { LiveStatus } from './LiveStatus';

export function mergeDescribedBy(...ids: Array<string | undefined | null | false>): string | undefined {
  const unique = new Set<string>();
  for (const entry of ids) {
    if (!entry) continue;
    for (const token of entry.split(/\s+/)) {
      if (token) unique.add(token);
    }
  }
  return unique.size > 0 ? Array.from(unique).join(' ') : undefined;
}

export interface FormFieldInputProps {
  id?: string;
  'aria-invalid'?: boolean;
  'aria-describedby'?: string;
}

export interface FormFieldContext {
  inputId: string;
  hintId: string;
  errorId: string;
  invalid: boolean;
  ariaDescribedBy?: string;
  inputProps: FormFieldInputProps;
}

export interface FormFieldProps {
  id?: string;
  label?: ReactNode;
  labelClassName?: string;
  labelStyle?: CSSProperties;
  required?: boolean;
  hint?: ReactNode;
  hintClassName?: string;
  hintStyle?: CSSProperties;
  error?: string | null;
  errorClassName?: string;
  errorStyle?: CSSProperties;
  className?: string;
  children: ReactElement<FormFieldInputProps> | ((ctx: FormFieldContext) => ReactNode);
}

export function FormField({
  id,
  label,
  labelClassName,
  labelStyle,
  required,
  hint,
  hintClassName,
  hintStyle,
  error,
  errorClassName,
  errorStyle,
  className,
  children
}: FormFieldProps) {
  const generatedId = useId();
  const childId = isValidElement<FormFieldInputProps>(children) ? children.props.id : undefined;
  const inputId = childId ?? id ?? `${generatedId}-input`;
  const hintId = `${generatedId}-hint`;
  const errorId = `${generatedId}-error`;
  const invalid = Boolean(error);
  const ariaDescribedBy = mergeDescribedBy(hint ? hintId : undefined, invalid ? errorId : undefined);

  const ctx: FormFieldContext = {
    inputId,
    hintId,
    errorId,
    invalid,
    ariaDescribedBy,
    inputProps: {
      id: inputId,
      'aria-invalid': invalid || undefined,
      'aria-describedby': ariaDescribedBy
    }
  };

  let control: ReactNode;
  if (typeof children === 'function') {
    control = children(ctx);
  } else if (isValidElement<FormFieldInputProps>(children)) {
    const childDescribedBy = mergeDescribedBy(children.props['aria-describedby'], ariaDescribedBy);
    control = cloneElement(children, {
      id: inputId,
      'aria-invalid': children.props['aria-invalid'] ?? (invalid || undefined),
      'aria-describedby': childDescribedBy
    });
  } else {
    control = children;
  }

  return (
    <div className={className}>
      {label && (
        <label
          htmlFor={inputId}
          className={cn('mb-1.5 block text-label-md text-on-surface', labelClassName)}
          style={labelStyle}
        >
          {label}
          {required && (
            <span className="ml-1 text-error" aria-hidden="true">
              *
            </span>
          )}
        </label>
      )}
      {control}
      {hint && (
        <p id={hintId} className={cn('mt-1 text-body-sm text-on-surface-variant', hintClassName)} style={hintStyle}>
          {hint}
        </p>
      )}
      <LiveStatus id={errorId} politeness="assertive" active={invalid}>
        {invalid && (
          <p
            className={cn('mt-1 text-body-sm font-medium', !errorStyle?.color && 'text-error', errorClassName)}
            style={errorStyle}
          >
            {error}
          </p>
        )}
      </LiveStatus>
    </div>
  );
}

export interface FormFieldGroupInputOptions {
  invalid?: boolean;
  describedBy?: string;
}

export interface FormFieldGroupContext {
  hintId: string;
  errorId: string;
  invalid: boolean;
  ariaDescribedBy?: string;
  getInputProps: (options?: FormFieldGroupInputOptions) => Pick<FormFieldInputProps, 'aria-invalid' | 'aria-describedby'>;
}

export interface FormFieldGroupProps {
  hint?: ReactNode;
  hintClassName?: string;
  hintStyle?: CSSProperties;
  error?: string | null;
  errorClassName?: string;
  errorStyle?: CSSProperties;
  className?: string;
  children: (ctx: FormFieldGroupContext) => ReactNode;
}

export function FormFieldGroup({
  hint,
  hintClassName,
  hintStyle,
  error,
  errorClassName,
  errorStyle,
  className,
  children
}: FormFieldGroupProps) {
  const generatedId = useId();
  const hintId = `${generatedId}-hint`;
  const errorId = `${generatedId}-error`;
  const invalid = Boolean(error);
  const ariaDescribedBy = mergeDescribedBy(hint ? hintId : undefined, invalid ? errorId : undefined);

  const getInputProps = (options?: FormFieldGroupInputOptions) => {
    const fieldInvalid = options?.invalid ?? invalid;
    return {
      'aria-invalid': fieldInvalid || undefined,
      'aria-describedby': mergeDescribedBy(
        options?.describedBy,
        hint ? hintId : undefined,
        fieldInvalid ? errorId : undefined
      )
    };
  };

  const ctx: FormFieldGroupContext = {
    hintId,
    errorId,
    invalid,
    ariaDescribedBy,
    getInputProps
  };

  return (
    <div className={className}>
      {children(ctx)}
      {hint && (
        <p id={hintId} className={cn('mt-1 text-body-sm text-on-surface-variant', hintClassName)} style={hintStyle}>
          {hint}
        </p>
      )}
      <LiveStatus id={errorId} politeness="assertive" active={invalid}>
        {invalid && (
          <p
            className={cn('mt-1.5 text-[11.5px] font-medium', !errorStyle?.color && 'text-error', errorClassName)}
            style={errorStyle}
          >
            {error}
          </p>
        )}
      </LiveStatus>
    </div>
  );
}
