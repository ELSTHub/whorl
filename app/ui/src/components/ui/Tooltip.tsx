import * as RadixTooltip from '@radix-ui/react-tooltip';
import type { ReactElement, ReactNode } from 'react';
import { cn } from './cn';

export const TooltipProvider = RadixTooltip.Provider;
export const Tooltip = RadixTooltip.Root;
export const TooltipTrigger = RadixTooltip.Trigger;

export function TooltipContent({ children, className, sideOffset = 6, ...props }: {
  children?: ReactNode;
  className?: string;
  sideOffset?: number;
  side?: 'top' | 'right' | 'bottom' | 'left';
}) {
  return (
    <RadixTooltip.Portal>
      <RadixTooltip.Content
        sideOffset={sideOffset}
        collisionPadding={8}
        className={cn(
          'z-[120] max-w-xs rounded-md bg-inverse-surface px-2.5 py-1.5 text-label-md text-inverse-on-surface shadow-pop',
          'data-[state=delayed-open]:animate-overlay-in select-none',
          className
        )}
        {...props}
      >
        {children}
      </RadixTooltip.Content>
    </RadixTooltip.Portal>
  );
}

/** 便捷单组件提示：无需每个调用点包 Provider（根壳已挂载全局 TooltipProvider）。 */
export function SimpleTooltip({ content, children, side = 'bottom' }: {
  content: ReactNode;
  children: ReactElement;
  side?: 'top' | 'right' | 'bottom' | 'left';
}) {
  if (!content) return children;
  return (
    <Tooltip>
      <TooltipTrigger asChild>{children}</TooltipTrigger>
      <TooltipContent side={side}>{content}</TooltipContent>
    </Tooltip>
  );
}
