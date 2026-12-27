import { forwardRef, type HTMLAttributes } from 'react';
import { cn } from './cn';

export interface ScrollAreaProps extends HTMLAttributes<HTMLDivElement> {
  axis?: 'vertical' | 'both';
}

/**
 * 通用滚动容器：统一使用 .whorl-scroll 圆角细滚动条（globals.css），
 * 自带 min-h-0 flex-1 与滚动槽位稳定，避免在弹窗 flex 布局里撑破底部按钮。
 */
export const ScrollArea = forwardRef<HTMLDivElement, ScrollAreaProps>(function ScrollArea(
  { axis = 'vertical', className, children, ...props },
  ref
) {
  return (
    <div
      ref={ref}
      className={cn(
        'whorl-scroll min-h-0 flex-1',
        axis === 'vertical' ? 'overflow-y-auto overflow-x-hidden' : 'overflow-auto',
        className
      )}
      {...props}
    >
      {children}
    </div>
  );
});
