import * as RadixDialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import { motion } from 'motion/react';
import { forwardRef, useRef, type ComponentPropsWithoutRef, type HTMLAttributes, type ReactNode } from 'react';
import { EASE_OUT } from '../motion';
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
        'fixed inset-0 z-[90] bg-black/35 backdrop-blur-[2px] data-[state=open]:animate-overlay-in',
        className
      )}
      {...props}
    />
  );
});

export type DialogSize =
  | 'xs'
  | 'sm'
  | 'md'
  | 'lg'
  | 'xl'
  | '400'
  | '420'
  | '460'
  | '480'
  | '520'
  | '560'
  | '600'
  | '620';

const sizeCls: Record<DialogSize, string> = {
  xs: 'max-w-[400px]',
  sm: 'max-w-[440px]',
  md: 'max-w-[560px]',
  lg: 'max-w-[720px]',
  xl: 'max-w-[960px]',
  '400': 'max-w-[400px]',
  '420': 'max-w-[420px]',
  '460': 'max-w-[460px]',
  '480': 'max-w-[480px]',
  '520': 'max-w-[520px]',
  '560': 'max-w-[560px]',
  '600': 'max-w-[600px]',
  '620': 'max-w-[620px]'
};

export interface DialogContentProps extends ComponentPropsWithoutRef<typeof RadixDialog.Content> {
  size?: DialogSize;
  variant?: 'default' | 'v01';
  hideClose?: boolean;
  closeOnOverlayClick?: boolean;
  preventClose?: boolean;
  animated?: boolean;
  overlayClassName?: string;
}

export const DialogContent = forwardRef<HTMLDivElement, DialogContentProps>(function DialogContent(
  {
    className,
    children,
    size = 'md',
    variant = 'default',
    hideClose = false,
    closeOnOverlayClick = false,
    preventClose = false,
    animated,
    forceMount,
    overlayClassName,
    onOpenAutoFocus,
    onCloseAutoFocus,
    onEscapeKeyDown,
    onPointerDownOutside,
    onInteractOutside,
    ...props
  },
  ref
) {
  const restoreFocusRef = useRef<HTMLElement | null>(null);
  const useMotion = animated ?? Boolean(forceMount);
  const surfaceCls =
    variant === 'v01'
      ? 'v01-modal relative w-full focus:outline-none'
      : 'relative flex max-h-[85vh] w-[calc(100vw-32px)] flex-col rounded-lg border border-outline-variant bg-surface-lowest text-on-surface shadow-pop overflow-hidden focus:outline-none';

  const contentHandlers = {
    onOpenAutoFocus: (e: Event) => {
      const active = document.activeElement;
      if (active instanceof HTMLElement && active !== document.body) {
        restoreFocusRef.current = active;
      }
      onOpenAutoFocus?.(e);
    },
    onCloseAutoFocus: (e: Event) => {
      onCloseAutoFocus?.(e);
      if (!e.defaultPrevented && restoreFocusRef.current?.isConnected) {
        e.preventDefault();
        restoreFocusRef.current.focus();
      }
    },
    onEscapeKeyDown: (e: KeyboardEvent) => {
      if (preventClose) {
        e.preventDefault();
        return;
      }
      onEscapeKeyDown?.(e);
    },
    onPointerDownOutside: (e: CustomEvent) => {
      if (preventClose || !closeOnOverlayClick) {
        e.preventDefault();
        return;
      }
      onPointerDownOutside?.(e as Parameters<NonNullable<typeof onPointerDownOutside>>[0]);
    },
    onInteractOutside: (e: CustomEvent) => {
      if (preventClose || !closeOnOverlayClick) {
        e.preventDefault();
        return;
      }
      onInteractOutside?.(e as Parameters<NonNullable<typeof onInteractOutside>>[0]);
    }
  };

  const closeButton = !hideClose && (
    <RadixDialog.Close
      aria-label="关闭对话框"
      disabled={preventClose}
      className="absolute right-4 top-4 inline-flex size-7 items-center justify-center rounded-full text-on-surface-variant transition-colors duration-state-change hover:bg-surface-container hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary disabled:opacity-50"
    >
      <X className="size-4" aria-hidden="true" />
    </RadixDialog.Close>
  );

  if (useMotion) {
    return (
      <DialogPortal forceMount={forceMount}>
        <RadixDialog.Overlay asChild forceMount={forceMount}>
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            className={cn('fixed inset-0 z-[90] bg-black/35 backdrop-blur-[2px]', overlayClassName)}
          />
        </RadixDialog.Overlay>
        <div className="pointer-events-none fixed inset-0 z-[90] flex items-center justify-center p-4">
          <RadixDialog.Content
            ref={ref}
            asChild
            forceMount={forceMount}
            aria-modal="true"
            {...contentHandlers}
            {...props}
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.96, y: 8 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.97, y: 5 }}
              transition={{ duration: 0.18, ease: EASE_OUT }}
              className={cn('pointer-events-auto', surfaceCls, sizeCls[size], className)}
            >
              {children}
              {closeButton}
            </motion.div>
          </RadixDialog.Content>
        </div>
      </DialogPortal>
    );
  }

  return (
    <DialogPortal>
      <DialogOverlay className={overlayClassName} />
      <div className="pointer-events-none fixed inset-0 z-[90] flex items-center justify-center p-4">
        <RadixDialog.Content
          ref={ref}
          aria-modal="true"
          {...contentHandlers}
          className={cn(
            'pointer-events-auto data-[state=open]:animate-dialog-in',
            surfaceCls,
            sizeCls[size],
            className
          )}
          {...props}
        >
          {children}
          {closeButton}
        </RadixDialog.Content>
      </div>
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
