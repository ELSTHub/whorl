import type { CSSProperties } from 'react';
import { motion } from 'motion/react';
import { SPRING_GLIDE } from '../motion';
import { cn } from './cn';
import { LiveStatus } from './LiveStatus';

export interface ProgressBarProps {
  /** Current progress value (clamped to [min, max]). */
  value: number;
  min?: number;
  max?: number;
  /** Accessible name when no external heading/label element is referenced. */
  label?: string;
  /** ID of an element labelling the progress bar. */
  labelledBy?: string;
  /** Optional custom aria-valuetext override. */
  valueText?: string;
  /** Optional stage/status text used for milestone-throttled polite live announcements. */
  statusText?: string;
  /**
   * Percentage step for polite live announcements (default 25 -> 0%, 25%, 50%, 75%, 100%).
   * Set to 0 to disable internal polite live announcements.
   */
  announceStep?: number;
  className?: string;
  trackStyle?: CSSProperties;
  fillClassName?: string;
  fillStyle?: CSSProperties;
}

export function ProgressBar({
  value,
  min = 0,
  max = 100,
  label,
  labelledBy,
  valueText,
  statusText,
  announceStep = 25,
  className,
  trackStyle,
  fillClassName,
  fillStyle
}: ProgressBarProps) {
  const safeMax = max > min ? max : min + 100;
  const clamped = Math.min(safeMax, Math.max(min, Number.isFinite(value) ? value : min));
  const pct = Math.round(((clamped - min) / (safeMax - min)) * 100);

  const shouldAnnounce = announceStep > 0 && Boolean(statusText || label);
  const milestone =
    pct >= 100
      ? 100
      : announceStep > 0
        ? Math.floor(pct / announceStep) * announceStep
        : pct;
  const announcement = shouldAnnounce
    ? `${statusText || label} ${milestone}%`
    : '';

  return (
    <>
      <div
        role="progressbar"
        aria-valuemin={min}
        aria-valuemax={safeMax}
        aria-valuenow={clamped}
        aria-label={label}
        aria-labelledby={labelledBy}
        aria-valuetext={valueText}
        className={cn('h-1.5 w-full overflow-hidden rounded-full', className)}
        style={trackStyle}
      >
        <motion.div
          className={cn('h-full rounded-full', fillClassName)}
          style={fillStyle}
          animate={{ width: `${pct}%` }}
          transition={SPRING_GLIDE}
        />
      </div>
      {announceStep > 0 && (
        <LiveStatus politeness="polite" visuallyHidden>
          {announcement}
        </LiveStatus>
      )}
    </>
  );
}
