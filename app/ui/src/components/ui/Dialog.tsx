import * as RadixDialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import { forwardRef, type ComponentPropsWithoutRef, type HTMLAttributes, type ReactNode } from 'react';
import { cn } from './cn';
import { ScrollArea } from './ScrollArea';

export const Dialog = RadixDialog.Root;
export const DialogTrigger = RadixDialog.Trigger;
export const DialogClose = RadixDialog.Close;
export const DialogPortal = RadixDialog.Portal;

export const DialogOverlay = forwardRef<
  HTMLDivElement,
  ComponentPropsWithoutRef<typeof RadixDialog.Overlay>
>(function DialogOverlay({ className, ...props }, ref) {
  return (
    <RadixDialog.Overlay
      ref={ref}
      className={cn(
        'fixed inset-0 z-[90] bg-black/40 backdrop-blur-[1px] data-[state=open]:animate-overlay-in',
        className
      )}
      {...props}
    />
  );
});

type DialogSize = 'sm' | 'md' | 'lg' | 'xl';

const sizeCls: Record<DialogSize, string> = {
  sm: 'max-w-[440px]',
  md: 'max-w-[560px]',
  lg: 'max-w-[720px]',
  xl: 'max-w-[960px]'
};

export interface DialogContentProps extends ComponentPropsWithoutRef<typeof RadixDialog.Content> {
  size?: DialogSize;
  hideClose?: boolean;
}

export const DialogContent = forwardRef<HTMLDivElement, DialogContentProps>(function DialogContent(
  { className, children, size = 'md', hideClose = false, onOpenAutoFocus, ...props },
  ref
) {
  return (
    <DialogPortal>
      <DialogOverlay />
      <RadixDialog.Content
        ref={ref}
        onOpenAutoFocus={(e) => {
          onOpenAutoFocus?.(e);
        }}
        onPointerDownOutside={(e) => {
          e.preventDefault();
        }}
        onInteractOutside={(e) => {
          e.preventDefault();
        }}
        className={cn(
          'fixed left-1/2 top-1/2 z-[95] flex max-h-[85vh] w-[calc(100vw-32px)] -translate-x-1/2 -translate-y-1/2 flex-col',
          'rounded-lg border border-outline-variant bg-surface-lowest text-on-surface shadow-pop',
          'data-[state=open]:animate-dialog-in focus:outline-none overflow-hidden',
          sizeCls[size],
          className
        )}
        {...props}
      >
        {children}
        {!hideClose && (
          <RadixDialog.Close
            aria-label="关闭对话框"
            className="absolute right-4 top-4 inline-flex size-7 items-center justify-center rounded-full text-on-surface-variant transition-colors duration-state-change hover:bg-surface-container hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
          >
            <X className="size-4" aria-hidden="true" />
          </RadixDialog.Close>
        )}
      </RadixDialog.Content>
    </DialogPortal>
  );
});

export function DialogHeader({ className, children, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn('flex flex-col gap-1 border-b border-outline-variant px-6 py-4 pr-12', className)} {...props}>{children}</div>;
}

export function DialogTitle({ className, ...props }: ComponentPropsWithoutRef<typeof RadixDialog.Title>) {
  return <RadixDialog.Title className={cn('text-title-md text-on-surface font-semibold', className)} {...props} />;
}

export function DialogDescription({ className, ...props }: ComponentPropsWithoutRef<typeof RadixDialog.Description>) {
  return <RadixDialog.Description className={cn('text-body-sm text-on-surface-variant', className)} {...props} />;
}

export function DialogBody({ className, children }: { className?: string; children?: ReactNode }) {
  return <ScrollArea className={cn('px-6 py-4 text-body-sm text-on-surface', className)}>{children}</ScrollArea>;
}

export function DialogFooter({ className, children, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div className={cn('flex flex-wrap items-center justify-end gap-2 border-t border-outline-variant bg-surface-lowest px-6 py-3.5', className)} {...props}>
      {children}
    </div>
  );
}
