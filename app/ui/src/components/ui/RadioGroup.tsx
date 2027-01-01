import {
  createContext,
  forwardRef,
  useCallback,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type HTMLAttributes,
  type KeyboardEvent,
  type MouseEvent,
  type MutableRefObject,
  type Ref
} from 'react';
import { cn } from './cn';

interface RadioGroupContextValue {
  value: string | undefined;
  disabled: boolean;
  fallbackFocusableValue: string | undefined;
  selectValue: (nextValue: string) => void;
  navigateFrom: (currentEl: HTMLButtonElement, key: string) => boolean;
  registerItem: (el: HTMLButtonElement, itemValue: string) => () => void;
}

const RadioGroupContext = createContext<RadioGroupContextValue | null>(null);

function assignRef<T>(ref: Ref<T> | undefined, node: T | null) {
  if (typeof ref === 'function') {
    ref(node);
  } else if (ref) {
    (ref as MutableRefObject<T | null>).current = node;
  }
}

export interface RadioGroupProps extends HTMLAttributes<HTMLDivElement> {
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  disabled?: boolean;
}

export const RadioGroup = forwardRef<HTMLDivElement, RadioGroupProps>(function RadioGroup(
  { value, defaultValue, onValueChange, disabled = false, className, children, ...props },
  ref
) {
  const isControlled = value !== undefined;
  const [uncontrolledValue, setUncontrolledValue] = useState<string | undefined>(defaultValue);
  const currentValue = isControlled ? value : uncontrolledValue;

  const groupRef = useRef<HTMLDivElement | null>(null);
  const itemValueMapRef = useRef<Map<HTMLButtonElement, string>>(new Map());
  const [registrationTick, setRegistrationTick] = useState(0);
  const [fallbackFocusableValue, setFallbackFocusableValue] = useState<string | undefined>(undefined);

  const getEnabledItems = useCallback((): HTMLButtonElement[] => {
    const root = groupRef.current;
    if (!root || disabled) return [];
    return Array.from(root.querySelectorAll<HTMLButtonElement>('[role="radio"]')).filter(
      (el) => !el.disabled && el.getAttribute('aria-disabled') !== 'true' && itemValueMapRef.current.has(el)
    );
  }, [disabled]);

  const registerItem = useCallback((el: HTMLButtonElement, itemValue: string) => {
    itemValueMapRef.current.set(el, itemValue);
    setRegistrationTick((tick) => tick + 1);
    return () => {
      itemValueMapRef.current.delete(el);
      setRegistrationTick((tick) => tick + 1);
    };
  }, []);

  useLayoutEffect(() => {
    const enabledItems = getEnabledItems();
    if (enabledItems.length === 0) {
      setFallbackFocusableValue(undefined);
      return;
    }
    const hasCheckedEnabled = enabledItems.some((el) => itemValueMapRef.current.get(el) === currentValue);
    if (hasCheckedEnabled) {
      setFallbackFocusableValue(undefined);
    } else {
      setFallbackFocusableValue(itemValueMapRef.current.get(enabledItems[0]));
    }
  }, [currentValue, disabled, registrationTick, getEnabledItems]);

  const selectValue = useCallback(
    (nextValue: string) => {
      if (disabled) return;
      if (!isControlled) {
        setUncontrolledValue(nextValue);
      }
      if (nextValue !== currentValue) {
        onValueChange?.(nextValue);
      }
    },
    [disabled, isControlled, currentValue, onValueChange]
  );

  const navigateFrom = useCallback(
    (currentEl: HTMLButtonElement, key: string): boolean => {
      if (disabled) return false;
      const enabledItems = getEnabledItems();
      if (enabledItems.length === 0) return false;

      const currentIdx = enabledItems.indexOf(currentEl);
      let targetEl: HTMLButtonElement | undefined;

      if (key === 'ArrowRight' || key === 'ArrowDown') {
        const nextIdx = currentIdx >= 0 ? (currentIdx + 1) % enabledItems.length : 0;
        targetEl = enabledItems[nextIdx];
      } else if (key === 'ArrowLeft' || key === 'ArrowUp') {
        const prevIdx = currentIdx >= 0
          ? (currentIdx - 1 + enabledItems.length) % enabledItems.length
          : enabledItems.length - 1;
        targetEl = enabledItems[prevIdx];
      } else if (key === 'Home') {
        targetEl = enabledItems[0];
      } else if (key === 'End') {
        targetEl = enabledItems[enabledItems.length - 1];
      } else {
        return false;
      }

      if (!targetEl) return false;
      const targetValue = itemValueMapRef.current.get(targetEl);
      if (targetValue === undefined) return false;

      targetEl.focus();
      selectValue(targetValue);
      return true;
    },
    [disabled, getEnabledItems, selectValue]
  );

  return (
    <RadioGroupContext.Provider
      value={{
        value: currentValue,
        disabled,
        fallbackFocusableValue,
        selectValue,
        navigateFrom,
        registerItem
      }}
    >
      <div
        ref={(node) => {
          groupRef.current = node;
          assignRef(ref, node);
        }}
        role="radiogroup"
        aria-disabled={disabled || undefined}
        className={cn(className)}
        {...props}
      >
        {children}
      </div>
    </RadioGroupContext.Provider>
  );
});

export interface RadioGroupItemProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'value'> {
  value: string;
}

export const RadioGroupItem = forwardRef<HTMLButtonElement, RadioGroupItemProps>(function RadioGroupItem(
  { value, disabled = false, className, onClick, onKeyDown, children, ...props },
  ref
) {
  const ctx = useContext(RadioGroupContext);
  const itemRef = useRef<HTMLButtonElement | null>(null);

  const isDisabled = Boolean(ctx?.disabled || disabled);
  const checked = ctx?.value === value;
  const isFocusable = !isDisabled && (checked || ctx?.fallbackFocusableValue === value);

  const registerItem = ctx?.registerItem;
  useLayoutEffect(() => {
    const el = itemRef.current;
    if (!el || !registerItem) return;
    return registerItem(el, value);
  }, [registerItem, value, isDisabled]);

  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    onClick?.(event);
    if (event.defaultPrevented || isDisabled) return;
    ctx?.selectValue(value);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented || isDisabled) return;
    const el = itemRef.current;
    if (!el || !ctx) return;
    if (ctx.navigateFrom(el, event.key)) {
      event.preventDefault();
    }
  };

  return (
    <button
      ref={(node) => {
        itemRef.current = node;
        assignRef(ref, node);
      }}
      type="button"
      role="radio"
      aria-checked={checked}
      data-state={checked ? 'checked' : 'unchecked'}
      disabled={isDisabled}
      tabIndex={isFocusable ? 0 : -1}
      onClick={handleClick}
      onKeyDown={handleKeyDown}
      className={cn(
        'focus-ring focus-visible:ring-2 focus-visible:ring-[var(--w-brand)] disabled:cursor-not-allowed disabled:opacity-50',
        className
      )}
      {...props}
    >
      {children}
    </button>
  );
});
