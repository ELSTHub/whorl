import * as RadixPopover from '@radix-ui/react-popover';
import * as RadixSelect from '@radix-ui/react-select';
import { Command } from 'cmdk';
import { Check, ChevronDown, ChevronUp, Search } from 'lucide-react';
import { useMemo, useState, type ReactNode } from 'react';
import { cn } from './cn';
import { inputBaseCls } from './Input';

export interface SelectOption {
  value: string;
  label: ReactNode;
  disabled?: boolean;
  keywords?: string;
}

export interface SelectProps {
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  options?: SelectOption[];
  children?: ReactNode;
  placeholder?: string;
  disabled?: boolean;
  required?: boolean;
  name?: string;
  id?: string;
  className?: string;
  contentClassName?: string;
  searchable?: boolean | string;
  searchPlaceholder?: string;
  size?: 'sm' | 'md';
  invalid?: boolean;
  align?: 'start' | 'center' | 'end';
  'aria-label'?: string;
}

export function SelectItem({ value, children, disabled, keywords, className }: {
  value: string; children: ReactNode; disabled?: boolean; keywords?: string; className?: string;
}) {
  return (
    <RadixSelect.Item
      value={value}
      disabled={disabled}
      data-keywords={keywords}
      className={cn(
        'focus-ring-inset relative flex cursor-pointer select-none items-center rounded-md py-1.5 pl-8 pr-2.5 text-body-sm text-on-surface',
        'transition-colors duration-state-change data-[highlighted]:bg-surface-highest data-[highlighted]:text-on-surface',
        'data-[disabled]:pointer-events-none data-[disabled]:opacity-45',
        className
      )}
    >
      <span className="absolute left-2 flex size-4 items-center justify-center text-primary">
        <RadixSelect.ItemIndicator><Check className="size-3.5" aria-hidden="true" /></RadixSelect.ItemIndicator>
      </span>
      <RadixSelect.ItemText>{children}</RadixSelect.ItemText>
    </RadixSelect.Item>
  );
}

export function Select({
  value, defaultValue, onValueChange, options, children, placeholder = '请选择', disabled,
  required, name, id, className, contentClassName, searchable = false, searchPlaceholder = '搜索选项…',
  size = 'md', invalid, align = 'start', ...aria
}: SelectProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [uncontrolledValue, setUncontrolledValue] = useState(defaultValue);
  const isControlled = value !== undefined;
  const currentValue = isControlled ? value : uncontrolledValue;

  const normalizedOptions = useMemo(() => options || [], [options]);
  const filtered = useMemo(() => {
    if (!searchable || !query.trim()) return normalizedOptions;
    const kw = query.trim().toLowerCase();
    return normalizedOptions.filter((o) => {
      const text = typeof o.label === 'string' ? o.label : o.value;
      return text.toLowerCase().includes(kw) || o.value.toLowerCase().includes(kw) || (o.keywords || '').toLowerCase().includes(kw);
    });
  }, [normalizedOptions, query, searchable]);

  const triggerClassName = cn(
    inputBaseCls,
    'inline-flex items-center justify-between gap-2 text-left',
    size === 'sm' && 'px-2.5 py-1 text-label-md',
    invalid && 'border-error focus:border-error focus:ring-error/15',
    'data-[placeholder]:text-on-surface-variant/75',
    className
  );

  if (searchable && options) {
    const selectedOption = normalizedOptions.find((o) => o.value === currentValue);
    const handleOpenChange = (nextOpen: boolean) => {
      setOpen(nextOpen);
      if (!nextOpen) setQuery('');
    };
    const handleSelect = (nextValue: string) => {
      if (!isControlled) setUncontrolledValue(nextValue);
      onValueChange?.(nextValue);
      setOpen(false);
      setQuery('');
    };

    return (
      <RadixPopover.Root open={open} onOpenChange={handleOpenChange}>
        {name || required ? (
          <select
            className="sr-only"
            tabIndex={-1}
            aria-hidden="true"
            name={name}
            disabled={disabled}
            required={required}
            value={currentValue ?? ''}
            onChange={(event) => handleSelect(event.target.value)}
          >
            <option value="" />
            {normalizedOptions.filter(o => o.value).map(o => (
              <option key={o.value} value={o.value} disabled={o.disabled}>{o.value}</option>
            ))}
          </select>
        ) : null}
        <RadixPopover.Trigger asChild>
          <button
            type="button"
            id={id}
            disabled={disabled}
            aria-label={aria['aria-label']}
            aria-invalid={invalid || undefined}
            aria-haspopup="listbox"
            aria-expanded={open}
            data-placeholder={selectedOption ? undefined : ''}
            className={triggerClassName}
          >
            <span className="truncate">{selectedOption ? selectedOption.label : placeholder}</span>
            <ChevronDown className="size-4 shrink-0 text-on-surface-variant" aria-hidden="true" />
          </button>
        </RadixPopover.Trigger>
        <RadixPopover.Portal>
          <RadixPopover.Content
            sideOffset={6}
            collisionPadding={12}
            avoidCollisions
            align={align}
            className={cn(
              'z-[110] max-h-[var(--radix-popover-content-available-height)] min-w-[var(--radix-popover-trigger-width)] max-w-[min(92vw,520px)] overflow-hidden rounded-md',
              'bg-surface-lowest text-on-surface shadow-pop border border-outline-variant animate-overlay-in',
              contentClassName
            )}
          >
            <Command label="搜索选项" shouldFilter={false} className="flex flex-col">
              <div className="flex items-center gap-2 border-b border-outline-variant px-3 py-2">
                <Search className="size-3.5 shrink-0 text-on-surface-variant" aria-hidden="true" />
                <Command.Input
                  value={query}
                  onValueChange={setQuery}
                  placeholder={typeof searchable === 'string' ? searchable : searchPlaceholder}
                  className="w-full bg-transparent text-body-sm text-on-surface outline-none placeholder:text-on-surface-variant"
                  aria-label="搜索选项"
                  autoComplete="off"
                />
              </div>
              <Command.List className="max-h-60 overflow-y-auto p-1">
                {filtered.length > 0 ? (
                  filtered.map((o) => {
                    const isSelected = currentValue === o.value;
                    return (
                      <Command.Item
                        key={o.value}
                        value={o.value}
                        disabled={o.disabled}
                        onSelect={() => handleSelect(o.value)}
                        className={cn(
                          'relative flex cursor-pointer select-none items-center rounded-md py-1.5 pl-8 pr-2.5 text-body-sm text-on-surface outline-none',
                          'transition-colors duration-state-change data-[selected=true]:bg-surface-low data-[selected=true]:text-on-surface',
                          'data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-45'
                        )}
                      >
                        <span className="absolute left-2 flex size-4 items-center justify-center text-primary">
                          {isSelected ? <Check className="size-3.5" aria-hidden="true" /> : null}
                        </span>
                        <span>{o.label}</span>
                      </Command.Item>
                    );
                  })
                ) : (
                  <div className="px-3 py-4 text-center text-body-sm text-on-surface-variant">无匹配选项</div>
                )}
              </Command.List>
            </Command>
          </RadixPopover.Content>
        </RadixPopover.Portal>
      </RadixPopover.Root>
    );
  }

  return (
    <RadixSelect.Root
      value={value}
      defaultValue={defaultValue}
      onValueChange={onValueChange}
      disabled={disabled}
      required={required}
      name={name}
    >
      <RadixSelect.Trigger
        id={id}
        aria-label={aria['aria-label']}
        aria-invalid={invalid || undefined}
        className={triggerClassName}
      >
        <RadixSelect.Value placeholder={placeholder} />
        <RadixSelect.Icon className="shrink-0 text-on-surface-variant">
          <ChevronDown className="size-4" aria-hidden="true" />
        </RadixSelect.Icon>
      </RadixSelect.Trigger>
      <RadixSelect.Portal>
        <RadixSelect.Content
          position="popper"
          sideOffset={6}
          collisionPadding={12}
          avoidCollisions
          align={align}
          className={cn(
            'z-[110] max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)] max-w-[min(92vw,520px)] overflow-hidden rounded-md',
            'bg-surface-lowest text-on-surface shadow-pop border border-outline-variant animate-overlay-in',
            contentClassName
          )}
        >
          <RadixSelect.ScrollUpButton className="flex h-6 items-center justify-center bg-surface-lowest text-on-surface-variant">
            <ChevronUp className="size-4" aria-hidden="true" />
          </RadixSelect.ScrollUpButton>
          <RadixSelect.Viewport className="p-1">
            {options ? (
              normalizedOptions.length > 0 ? normalizedOptions.map((o) => (
                <SelectItem key={o.value} value={o.value} disabled={o.disabled} keywords={o.keywords}>
                  {o.label}
                </SelectItem>
              )) : (
                <div className="px-3 py-4 text-center text-body-sm text-on-surface-variant">无匹配选项</div>
              )
            ) : children}
          </RadixSelect.Viewport>
          <RadixSelect.ScrollDownButton className="flex h-6 items-center justify-center bg-surface-lowest text-on-surface-variant">
            <ChevronDown className="size-4" aria-hidden="true" />
          </RadixSelect.ScrollDownButton>
        </RadixSelect.Content>
      </RadixSelect.Portal>
    </RadixSelect.Root>
  );
}
