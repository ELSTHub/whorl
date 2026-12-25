import { AnimatePresence, motion } from 'motion/react';
import { EASE_OUT, SPRING_POP } from './motion';

/**
 * Hand-crafted Lucide-grid (24x24, 1.9 stroke) micro-animated icons
 * Inspired by pqoqubbw/icons & itshover. Zero external bloat, hover/action triggered only.
 */

export function AnimatedWhorlMark({ size = 28 }: { size?: number }) {
  return (
    <motion.div
      whileHover={{ rotate: 90, scale: 1.04 }}
      whileTap={{ scale: 0.94 }}
      transition={SPRING_POP}
      className="flex shrink-0 items-center justify-center rounded-[10px]"
      style={{
        width: size,
        height: size,
        background: 'var(--w-accent)',
        color: 'var(--w-accent-fg)'
      }}
      aria-hidden="true"
    >
      <svg
        width={Math.round(size * 0.62)}
        height={Math.round(size * 0.62)}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.3"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <path d="M12 12c0-1.66 1.34-3 3-3s3 1.34 3 3c0 3.31-2.69 6-6 6s-6-2.69-6-6c0-4.97 4.03-9 9-9" />
        <circle cx="12" cy="12" r="1.2" fill="currentColor" />
      </svg>
    </motion.div>
  );
}

export function AnimatedGearIcon({ active = false, className = 'size-4' }: { active?: boolean; className?: string }) {
  return (
    <motion.svg
      className={className}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.9"
      strokeLinecap="round"
      strokeLinejoin="round"
      animate={{ rotate: active ? 45 : 0 }}
      whileHover={{ rotate: 90 }}
      transition={{ duration: 0.35, ease: EASE_OUT }}
      aria-hidden="true"
    >
      <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
      <circle cx="12" cy="12" r="3" />
    </motion.svg>
  );
}

/** ⑦-8 Blurred icon swap + ⑦-16 SVG stroke-dashoffset Checkmark Draw */
export function AnimatedCopyCheckIcon({ copied, className = 'size-3.5' }: { copied: boolean; className?: string }) {
  return (
    <span className="relative inline-flex items-center justify-center">
      <AnimatePresence mode="wait" initial={false}>
        {copied ? (
          <motion.svg
            key="check"
            className={className}
            viewBox="0 0 24 24"
            fill="none"
            stroke="var(--w-running)"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
            initial={{ opacity: 0, scale: 0.75, filter: 'blur(3px)' }}
            animate={{ opacity: 1, scale: 1, filter: 'blur(0px)' }}
            exit={{ opacity: 0, scale: 0.75, filter: 'blur(3px)' }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            aria-hidden="true"
          >
            <motion.path
              d="M5 13l4 4L19 7"
              initial={{ pathLength: 0 }}
              animate={{ pathLength: 1 }}
              transition={{ duration: 0.28, ease: EASE_OUT }}
            />
          </motion.svg>
        ) : (
          <motion.svg
            key="copy"
            className={className}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.9"
            strokeLinecap="round"
            strokeLinejoin="round"
            initial={{ opacity: 0, scale: 0.85, filter: 'blur(2px)' }}
            animate={{ opacity: 1, scale: 1, filter: 'blur(0px)' }}
            exit={{ opacity: 0, scale: 0.85, filter: 'blur(2px)' }}
            transition={{ duration: 0.15, ease: EASE_OUT }}
            aria-hidden="true"
          >
            <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
            <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
          </motion.svg>
        )}
      </AnimatePresence>
    </span>
  );
}

/** ⑦-16 Standalone checkmark draw for verification rows */
export function AnimatedCheckDraw({ className = 'size-4', delay = 0 }: { className?: string; delay?: number }) {
  return (
    <svg
      className={className}
      viewBox="0 0 24 24"
      fill="none"
      stroke="var(--w-running)"
      strokeWidth="2.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <motion.circle
        cx="12"
        cy="12"
        r="9.5"
        strokeOpacity="0.25"
        initial={{ pathLength: 0 }}
        animate={{ pathLength: 1 }}
        transition={{ duration: 0.28, delay, ease: EASE_OUT }}
      />
      <motion.path
        d="M8 12.5l2.8 2.8L16.5 9.5"
        initial={{ pathLength: 0 }}
        animate={{ pathLength: 1 }}
        transition={{ duration: 0.3, delay: delay + 0.08, ease: EASE_OUT }}
      />
    </svg>
  );
}

export function AnimatedDicesIcon({ spinKey, className = 'size-4' }: { spinKey: number; className?: string }) {
  return (
    <motion.svg
      key={spinKey}
      className={className}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.9"
      strokeLinecap="round"
      strokeLinejoin="round"
      initial={spinKey > 0 ? { rotate: -180, scale: 0.8 } : false}
      animate={{ rotate: 0, scale: 1 }}
      transition={{ type: 'spring', visualDuration: 0.34, bounce: 0.22 }}
      aria-hidden="true"
    >
      <rect width="12" height="12" x="2" y="10" rx="2" ry="2" />
      <path d="m17.92 14 3.5-3.5a2.24 2.24 0 0 0 0-3l-5-4.92a2.24 2.24 0 0 0-3 0L10 6" />
      <path d="M6 18h.01" />
      <path d="M10 14h.01" />
      <path d="M15 6h.01" />
      <path d="M18 9h.01" />
    </motion.svg>
  );
}

/** ⑦-8 Blurred icon swap for Sun / Moon */
export function AnimatedThemeIcon({ isDark, className = 'size-4' }: { isDark: boolean; className?: string }) {
  return (
    <AnimatePresence mode="wait" initial={false}>
      {isDark ? (
        <motion.svg
          key="moon"
          className={className}
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.9"
          strokeLinecap="round"
          strokeLinejoin="round"
          initial={{ opacity: 0, rotate: -40, scale: 0.75, filter: 'blur(2px)' }}
          animate={{ opacity: 1, rotate: 0, scale: 1, filter: 'blur(0px)' }}
          exit={{ opacity: 0, rotate: 40, scale: 0.75, filter: 'blur(2px)' }}
          transition={{ duration: 0.18, ease: EASE_OUT }}
          aria-hidden="true"
        >
          <path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" />
        </motion.svg>
      ) : (
        <motion.svg
          key="sun"
          className={className}
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.9"
          strokeLinecap="round"
          strokeLinejoin="round"
          initial={{ opacity: 0, rotate: 40, scale: 0.75, filter: 'blur(2px)' }}
          animate={{ opacity: 1, rotate: 0, scale: 1, filter: 'blur(0px)' }}
          exit={{ opacity: 0, rotate: -40, scale: 0.75, filter: 'blur(2px)' }}
          transition={{ duration: 0.18, ease: EASE_OUT }}
          aria-hidden="true"
        >
          <circle cx="12" cy="12" r="4" />
          <path d="M12 2v2" />
          <path d="M12 20v2" />
          <path d="m4.93 4.93 1.41 1.41" />
          <path d="m17.66 17.66 1.41 1.41" />
          <path d="M2 12h2" />
          <path d="M20 12h2" />
          <path d="m6.34 17.66-1.41 1.41" />
          <path d="m19.07 4.93-1.41 1.41" />
        </motion.svg>
      )}
    </AnimatePresence>
  );
}
