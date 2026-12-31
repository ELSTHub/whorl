import * as RadixDropdown from '@radix-ui/react-dropdown-menu';
import { Check, ChevronRight } from 'lucide-react';
import { forwardRef, type ComponentPropsWithoutRef, type ReactNode } from 'react';
import { cn } from './cn';

export const DropdownMenu = RadixDropdown.Root;
export const DropdownMenuTrigger = RadixDropdown.Trigger;
export const DropdownMenuGroup = RadixDropdown.Group;
export const DropdownMenuPortal = RadixDropdown.Portal;
export const DropdownMenuSub = RadixDropdown.Sub;
export const DropdownMenuRadioGroup = RadixDropdown.RadioGroup;

const contentCls =
  'z-[100] min-w-[180px] max-w-[min(92vw,360px)] overflow-y-auto overflow-x-hidden rounded-md border border-outline-variant ' +
  'bg-surface-lowest p-1 text-on-surface shadow-pop animate-overlay-in';

export const DropdownMenuContent = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.Content>
>(function DropdownMenuContent({ className, sideOffset = 6, collisionPadding = 10, ...props }, ref) {
  return (
    <RadixDropdown.Portal>
      <RadixDropdown.Content
        ref={ref}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        avoidCollisions
        sticky="partial"
        className={cn(contentCls, 'max-h-[var(--radix-dropdown-menu-content-available-height)]', className)}
        {...props}
      />
    </RadixDropdown.Portal>
  );
});

export const DropdownMenuItem = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.Item> & { inset?: boolean; danger?: boolean; icon?: ReactNode }
>(function DropdownMenuItem({ className, inset, danger, icon, children, ...props }, ref) {
  return (
    <RadixDropdown.Item
      ref={ref}
      className={cn(
        'focus-ring-inset relative flex cursor-pointer select-none items-center gap-2 rounded-md px-2.5 py-1.5 text-body-sm',
        'transition-colors duration-state-change focus:bg-surface-container focus:text-on-surface data-[highlighted]:bg-surface-container data-[highlighted]:text-on-surface',
        'data-[disabled]:pointer-events-none data-[disabled]:opacity-45',
        inset && 'pl-8',
        danger && 'text-error focus:bg-error-container focus:text-on-error-container data-[highlighted]:bg-error-container data-[highlighted]:text-on-error-container',
        className
      )}
      {...props}
    >
      {icon && <span className="shrink-0 text-on-surface-variant [&>svg]:size-3.5">{icon}</span>}
      {children}
    </RadixDropdown.Item>
  );
});

export const DropdownMenuCheckboxItem = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.CheckboxItem>
>(function DropdownMenuCheckboxItem({ className, children, checked, ...props }, ref) {
  return (
    <RadixDropdown.CheckboxItem
      ref={ref}
      checked={checked}
      className={cn(
        'focus-ring-inset relative flex cursor-pointer select-none items-center rounded-md py-1.5 pl-8 pr-2.5 text-body-sm',
        'focus:bg-surface-container data-[highlighted]:bg-surface-container data-[disabled]:pointer-events-none data-[disabled]:opacity-45',
        className
      )}
      {...props}
    >
      <span className="absolute left-2 flex size-3.5 items-center justify-center">
        <RadixDropdown.ItemIndicator><Check className="size-3.5 text-primary" /></RadixDropdown.ItemIndicator>
      </span>
      {children}
    </RadixDropdown.CheckboxItem>
  );
});

export const DropdownMenuRadioItem = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.RadioItem>
>(function DropdownMenuRadioItem({ className, children, ...props }, ref) {
  return (
    <RadixDropdown.RadioItem
      ref={ref}
      className={cn(
        'focus-ring-inset relative flex cursor-pointer select-none items-center rounded-md py-1.5 pl-8 pr-2.5 text-body-sm',
        'focus:bg-surface-container data-[highlighted]:bg-surface-container data-[disabled]:pointer-events-none data-[disabled]:opacity-45',
        className
      )}
      {...props}
    >
      <span className="absolute left-2 flex size-3.5 items-center justify-center">
        <RadixDropdown.ItemIndicator><span className="size-2 rounded-full bg-primary" /></RadixDropdown.ItemIndicator>
      </span>
      {children}
    </RadixDropdown.RadioItem>
  );
});

export const DropdownMenuLabel = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.Label> & { inset?: boolean }
>(function DropdownMenuLabel({ className, inset, ...props }, ref) {
  return (
    <RadixDropdown.Label
      ref={ref}
      className={cn('px-2.5 py-1.5 text-label-sm text-on-surface-variant', inset && 'pl-8', className)}
      {...props}
    />
  );
});

export const DropdownMenuSeparator = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.Separator>
>(function DropdownMenuSeparator({ className, ...props }, ref) {
  return <RadixDropdown.Separator ref={ref} className={cn('-mx-1 my-1 h-px bg-outline-variant', className)} {...props} />;
});

export const DropdownMenuShortcut = ({ className, ...props }: React.HTMLAttributes<HTMLSpanElement>) => (
  <span className={cn('ml-auto text-mono-sm tracking-widest text-on-surface-variant/80', className)} {...props} />
);

export const DropdownMenuSubTrigger = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.SubTrigger>
>(function DropdownMenuSubTrigger({ className, children, ...props }, ref) {
  return (
    <RadixDropdown.SubTrigger
      ref={ref}
      className={cn('focus-ring-inset flex cursor-pointer items-center rounded-md px-2.5 py-1.5 text-body-sm focus:bg-surface-container data-[highlighted]:bg-surface-container data-[state=open]:bg-surface-container', className)}
      {...props}
    >
      {children}
      <ChevronRight className="ml-auto size-4" />
    </RadixDropdown.SubTrigger>
  );
});

export const DropdownMenuSubContent = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDropdown.SubContent>
>(function DropdownMenuSubContent({ className, ...props }, ref) {
  return (
    <RadixDropdown.Portal>
      <RadixDropdown.SubContent ref={ref} className={cn(contentCls, className)} {...props} />
    </RadixDropdown.Portal>
  );
});
