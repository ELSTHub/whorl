import type { Transition } from 'motion/react';

/** Polymet (⑨) & desktop workbench tuned curves */
export const EASE_OUT: [number, number, number, number] = [0.22, 1, 0.36, 1];
export const EASE_SLIDE: [number, number, number, number] = [0.33, 1, 0.68, 1];

export const SPRING_GLIDE: Transition = {
  type: 'spring',
  visualDuration: 0.22,
  bounce: 0
};

export const SPRING_POP: Transition = {
  type: 'spring',
  visualDuration: 0.24,
  bounce: 0.1
};

export const TRANSITION_FAST: Transition = {
  duration: 0.18,
  ease: EASE_OUT
};

export const TRANSITION_SURFACE: Transition = {
  duration: 0.24,
  ease: EASE_OUT
};

/** Polymet ⑨-9 attenuated error shake keyframes */
export const ERROR_SHAKE_X = [0, -14, 11, -7, 4, -2, 0];

/** Polymet ⑨-2 stagger capped for dense desktop lists */
export function staggerDelay(index: number, step = 0.02, cap = 0.16): number {
  return Math.min(index * step, cap);
}

/** ⑦-11 Dark mode circular wipe using View Transitions API with graceful fallback */
export function transitionPaletteChange(
  apply: () => void,
  origin?: { x: number; y: number }
): void {
  const prefersReduced =
    typeof window !== 'undefined' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  const doc = document as Document & {
    startViewTransition?: (cb: () => void) => { ready: Promise<void> };
  };

  if (prefersReduced || !doc.startViewTransition) {
    apply();
    return;
  }

  const x = origin?.x ?? window.innerWidth - 120;
  const y = origin?.y ?? 28;
  const maxRadius = Math.hypot(
    Math.max(x, window.innerWidth - x),
    Math.max(y, window.innerHeight - y)
  );

  const vt = doc.startViewTransition(() => {
    apply();
  });

  void vt.ready.then(() => {
    document.documentElement.animate(
      {
        clipPath: [
          `circle(0px at ${x}px ${y}px)`,
          `circle(${maxRadius}px at ${x}px ${y}px)`
        ]
      },
      {
        duration: 420,
        easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
        pseudoElement: '::view-transition-new(root)'
      }
    );
  });
}
