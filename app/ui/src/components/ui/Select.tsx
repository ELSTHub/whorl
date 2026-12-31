import * as RadixSelect from '@radix-ui/react-select';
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
        <RadixSelect.ItemIndicator><Check className="size-3.5" /></RadixSelect.ItemIndicator>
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
  const [query, setQuery] = useState('');
  const normalizedOptions = useMemo(() => options || [], [options]);
  const filtered = useMemo(() => {
    if (!searchable || !query.trim()) return normalizedOptions;
    const kw = query.trim().toLowerCase();
    return normalizedOptions.filter((o) => {
      const text = typeof o.label === 'string' ? o.label : o.value;
      return text.toLowerCase().includes(kw) || o.value.toLowerCase().includes(kw) || (o.keywords || '').toLowerCase().includes(kw);
    });
  }, [normalizedOptions, query, searchable]);

  const handleOpenChange = (open: boolean) => {
    if (!open) setQuery('');
  };

  // 搜索输入框：拦截字符键/方向键的冒泡并主动 stopImmediatePropagation，
  // 使 Radix Content 的 typeahead 与 roving-focus 不会在用户打字时抢走焦点。
  const onSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    e.stopPropagation();
    const nativeEvt = e.nativeEvent as KeyboardEvent & { stopImmediatePropagation?: () => void };
    if (nativeEvt.stopImmediatePropagation) nativeEvt.stopImmediatePropagation();
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const contentEl = e.currentTarget.closest('[role="listbox"]') || e.currentTarget.ownerDocument.querySelector('[role="listbox"]');
      const first = contentEl?.querySelector<HTMLElement>('[role="option"]:not([data-disabled])');
      first?.focus();
    }
  };

  const onContentKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const t = e.target as HTMLElement | null;
    if (t && t.tagName === 'INPUT') e.stopPropagation();
  };

  return (
    <RadixSelect.Root
      value={value}
      defaultValue={defaultValue}
      onValueChange={onValueChange}
      disabled={disabled}
      required={required}
      name={name}
      onOpenChange={handleOpenChange}
    >
      <RadixSelect.Trigger
        id={id}
        aria-label={aria['aria-label']}
        aria-invalid={invalid || undefined}
        className={cn(
          inputBaseCls,
          'inline-flex items-center justify-between gap-2 text-left',
          size === 'sm' && 'px-2.5 py-1 text-label-md',
          invalid && 'border-error focus:border-error focus:ring-error/15',
          'data-[placeholder]:text-on-surface-variant/75',
          className
        )}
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
          onKeyDown={onContentKeyDown}
          className={cn(
            'z-[110] max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)] max-w-[min(92vw,520px)] overflow-hidden rounded-md',
            'bg-surface-lowest text-on-surface shadow-pop border border-outline-variant animate-overlay-in',
            contentClassName
          )}
        >
          {searchable && options ? (
            <div className="focus-ring-within-inset flex items-center gap-2 border-b border-outline-variant px-3 py-2" onKeyDownCapture={(e) => { if (e.key !== 'Escape') e.stopPropagation(); }}>
              <Search className="size-3.5 text-on-surface-variant" aria-hidden="true" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={onSearchKeyDown}
                placeholder={typeof searchable === 'string' ? searchable : searchPlaceholder}
                className="w-full bg-transparent text-body-sm text-on-surface outline-none placeholder:text-on-surface-variant/70"
                aria-label="搜索选项"
                autoComplete="off"
              />
            </div>
          ) : null}
          <RadixSelect.ScrollUpButton className="flex h-6 items-center justify-center bg-surface-lowest text-on-surface-variant">
            <ChevronUp className="size-4" />
          </RadixSelect.ScrollUpButton>
          <RadixSelect.Viewport className="p-1">
            {options ? (
              filtered.length > 0 ? filtered.map((o) => (
                <SelectItem key={o.value} value={o.value} disabled={o.disabled} keywords={o.keywords}>
                  {o.label}
                </SelectItem>
              )) : (
                <div className="px-3 py-4 text-center text-body-sm text-on-surface-variant">无匹配选项</div>
              )
            ) : children}
          </RadixSelect.Viewport>
          <RadixSelect.ScrollDownButton className="flex h-6 items-center justify-center bg-surface-lowest text-on-surface-variant">
            <ChevronDown className="size-4" />
          </RadixSelect.ScrollDownButton>
        </RadixSelect.Content>
      </RadixSelect.Portal>
    </RadixSelect.Root>
  );
}
