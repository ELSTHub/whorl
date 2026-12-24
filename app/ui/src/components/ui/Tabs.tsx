import { createContext, useContext, forwardRef, type ComponentPropsWithoutRef } from 'react';
import * as RadixTabs from '@radix-ui/react-tabs';
import { cn } from './cn';

type TabsVariant = 'pill' | 'segmented' | 'underline';
const TabsVariantContext = createContext<TabsVariant>('pill');

export interface TabsProps extends ComponentPropsWithoutRef<typeof RadixTabs.Root> {
  variant?: TabsVariant;
}

export function Tabs({ variant = 'pill', ...props }: TabsProps) {
  return (
    <TabsVariantContext.Provider value={variant}>
      <RadixTabs.Root data-variant={variant} {...props} />
    </TabsVariantContext.Provider>
  );
}

export interface TabsListProps extends ComponentPropsWithoutRef<typeof RadixTabs.List> {
  variant?: TabsVariant;
}

export const TabsList = forwardRef<HTMLDivElement, TabsListProps>(function TabsList(
  { className, variant, ...props },
  ref
) {
  const ctx = useContext(TabsVariantContext);
  const v = variant || ctx;
  return (
    <RadixTabs.List
      ref={ref}
      className={cn(
        v === 'pill' && 'flex flex-wrap items-center gap-gutter-xs',
        v === 'segmented' && 'inline-flex items-center rounded-full bg-surface-container-low p-0.5 border border-outline-variant gap-0.5',
        v === 'underline' && 'flex items-center gap-4 border-b border-outline-variant',
        className
      )}
      {...props}
    />
  );
});

export interface TabsTriggerProps extends ComponentPropsWithoutRef<typeof RadixTabs.Trigger> {
  variant?: TabsVariant;
}

export const TabsTrigger = forwardRef<HTMLButtonElement, TabsTriggerProps>(function TabsTrigger(
  { className, variant, ...props },
  ref
) {
  const ctx = useContext(TabsVariantContext);
  const v = variant || ctx;
  return (
    <RadixTabs.Trigger
      ref={ref}
      className={cn(
        'shrink-0 w-max inline-flex items-center gap-1.5 font-label text-label-md transition-colors duration-state-change ease-state',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary disabled:opacity-50 disabled:pointer-events-none',
        v === 'pill' && 'rounded-full px-gutter-md py-1 text-on-surface-variant hover:text-on-surface data-[state=active]:bg-surface-lowest data-[state=active]:border data-[state=active]:border-outline-variant data-[state=active]:text-on-surface',
        v === 'segmented' && 'rounded-full px-3.5 py-1 text-on-surface-variant hover:text-on-surface data-[state=active]:bg-surface-lowest data-[state=active]:text-primary data-[state=active]:shadow-sm',
        v === 'underline' && 'px-1 pb-2.5 -mb-px border-b-2 border-transparent text-on-surface-variant hover:text-on-surface data-[state=active]:border-primary data-[state=active]:text-primary',
        className
      )}
      {...props}
    />
  );
});

export const TabsContent = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixTabs.Content>
>(function TabsContent({ className, ...props }, ref) {
  return <RadixTabs.Content ref={ref} className={cn('outline-none mt-4', className)} {...props} />;
});

export { RadixTabs };
