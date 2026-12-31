import { Children, type HTMLAttributes, type ReactNode } from 'react';
import { cn } from './cn';

export type LiveStatusPoliteness = 'polite' | 'assertive';

export interface LiveStatusProps extends HTMLAttributes<HTMLDivElement> {
  /** 'polite' announces non-blocking updates (role="status"); 'assertive' announces errors (role="alert" when active). */
  politeness?: LiveStatusPoliteness;
  /** Optional explicit role override. */
  role?: 'status' | 'alert';
  /** Explicitly indicate whether content is currently active (useful when wrapping AnimatePresence). */
  active?: boolean;
  /** Suspend live-region attributes (e.g. while a nested modal dialog is stacked above this region). */
  paused?: boolean;
  /** Visually hide the live region while keeping it accessible to screen readers. */
  visuallyHidden?: boolean;
  /** Defaults to true so the full status message is announced as a unit. */
  atomic?: boolean;
  children?: ReactNode;
}

function hasLiveContent(children: ReactNode): boolean {
  return Children.toArray(children).some((child) => {
    if (child === null || child === undefined || typeof child === 'boolean') return false;
    if (typeof child === 'string') return child.trim().length > 0;
    return true;
  });
}

/**
 * Persistent ARIA live region container that stays mounted in the DOM across
 * empty and active states so WKWebView (VoiceOver), WebView2 (NVDA/JAWS), and
 * WebKitGTK (Orca) reliably announce dynamic status and error updates.
 */
export function LiveStatus({
  politeness = 'polite',
  role,
  active,
  paused = false,
  visuallyHidden = false,
  atomic = true,
  className,
  children,
  ...rest
}: LiveStatusProps) {
  const isActive = active ?? hasLiveContent(children);
  const resolvedRole = paused
    ? undefined
    : (role ?? (politeness === 'assertive' ? (isActive ? 'alert' : undefined) : 'status'));

  return (
    <div
      role={resolvedRole}
      aria-live={paused ? undefined : politeness}
      aria-atomic={paused ? undefined : atomic}
      className={cn(visuallyHidden && 'sr-only', className)}
      {...rest}
    >
      {children}
    </div>
  );
}
