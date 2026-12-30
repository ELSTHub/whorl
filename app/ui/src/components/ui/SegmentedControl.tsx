import { useRef, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import { motion } from 'motion/react';
import { SPRING_GLIDE } from '../motion';
import { cn } from './cn';

export interface SegmentedControlOption<T extends string = string> {
  value: T;
  label: ReactNode;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string = string> {
  value: T;
  onChange: (value: T) => void;
  options: ReadonlyArray<SegmentedControlOption<T>>;
  'aria-label'?: string;
  'aria-labelledby'?: string;
  layoutId?: string;
  disabled?: boolean;
  className?: string;
  style?: CSSProperties;
  optionClassName?: string;
  activeOptionStyle?: CSSProperties;
  inactiveOptionStyle?: CSSProperties;
  pillClassName?: string;
  pillStyle?: CSSProperties;
}

export function SegmentedControl<T extends string = string>({
  value,
  onChange,
  options,
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
  layoutId,
  disabled = false,
  className,
  style,
  optionClassName,
  activeOptionStyle,
  inactiveOptionStyle,
  pillClassName,
  pillStyle
}: SegmentedControlProps<T>) {
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const enabledIndices = options.reduce<number[]>((acc, opt, idx) => {
    if (!disabled && !opt.disabled) acc.push(idx);
    return acc;
  }, []);

  const activeIndex = options.findIndex((opt) => opt.value === value && !disabled && !opt.disabled);
  const focusableIndex = activeIndex >= 0 ? activeIndex : (enabledIndices[0] ?? -1);

  const handleKeyDown = (e: KeyboardEvent<HTMLButtonElement>, currentIndex: number) => {
    if (enabledIndices.length === 0) return;

    let targetIndex: number | undefined;
    const posInEnabled = enabledIndices.indexOf(currentIndex);

    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
      const nextPos = posInEnabled >= 0 ? (posInEnabled + 1) % enabledIndices.length : 0;
      targetIndex = enabledIndices[nextPos];
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
      const prevPos = posInEnabled >= 0
        ? (posInEnabled - 1 + enabledIndices.length) % enabledIndices.length
        : enabledIndices.length - 1;
      targetIndex = enabledIndices[prevPos];
    } else if (e.key === 'Home') {
      targetIndex = enabledIndices[0];
    } else if (e.key === 'End') {
      targetIndex = enabledIndices[enabledIndices.length - 1];
    } else {
      return;
    }

    e.preventDefault();
    if (targetIndex === undefined) return;
    const targetOpt = options[targetIndex];
    if (!targetOpt) return;
    itemRefs.current[targetIndex]?.focus();
    if (targetOpt.value !== value) {
      onChange(targetOpt.value);
    }
  };

  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledBy}
      className={cn('inline-flex items-center gap-0.5 rounded-[9px] p-0.5', className)}
      style={{ background: 'var(--w-surface-subtle)', ...style }}
    >
      {options.map((opt, idx) => {
        const active = opt.value === value;
        const isDisabled = disabled || Boolean(opt.disabled);
        const defaultOptionStyle: CSSProperties = {
          color: active ? 'var(--w-text)' : 'var(--w-text-muted)'
        };
        const mergedStyle = active
          ? { ...defaultOptionStyle, ...activeOptionStyle }
          : { ...defaultOptionStyle, ...inactiveOptionStyle };

        return (
          <button
            key={opt.value}
            ref={(el) => { itemRefs.current[idx] = el; }}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={isDisabled}
            tabIndex={idx === focusableIndex ? 0 : -1}
            onClick={() => {
              if (!isDisabled && opt.value !== value) {
                onChange(opt.value);
              }
            }}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={cn(
              'relative rounded-[7px] px-3 py-1 text-[12.5px] font-medium transition-colors',
              'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--w-brand)]',
              'disabled:cursor-not-allowed disabled:opacity-50',
              optionClassName
            )}
            style={mergedStyle}
          >
            {layoutId && active && (
              <motion.span
                layoutId={layoutId}
                transition={SPRING_GLIDE}
                aria-hidden="true"
                className={cn('absolute inset-0 rounded-[7px]', pillClassName)}
                style={{
                  background: 'var(--w-surface)',
                  boxShadow: '0 1px 2px rgba(0,0,0,0.06)',
                  ...pillStyle
                }}
              />
            )}
            <span className="relative z-10">{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}
