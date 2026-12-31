import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
  type MouseEvent as ReactMouseEvent
} from 'react';
import { Monitor, Plus, Puzzle } from 'lucide-react';
import {
  AnimatePresence,
  motion,
  useMotionValue,
  useSpring,
  useTransform,
  type MotionValue
} from 'motion/react';
import { EASE_OUT } from './motion';
import { VIEW_LABELS } from '../lib/document-title';

export type RouteId = 'windows' | 'extensions' | 'settings';
export type DemoRouteId = RouteId;

export interface NavItemDef {
  id: RouteId;
  label: string;
  Icon: typeof Monitor;
}

export const MODERN_NAV_ITEMS: NavItemDef[] = [
  { id: 'windows', label: VIEW_LABELS.windows, Icon: Monitor },
  { id: 'extensions', label: VIEW_LABELS.extensions, Icon: Puzzle }
];

const ZONE_PADDING_PX = 6;

function isFocusVisible(el: HTMLElement): boolean {
  try {
    return el.matches(':focus-visible');
  } catch {
    return true;
  }
}

function MagnifyDockItem({
  mouseX,
  label,
  active,
  primary,
  Icon,
  onClick
}: {
  mouseX: MotionValue<number>;
  label: string;
  active?: boolean;
  primary?: boolean;
  Icon: typeof Monitor;
  onClick: () => void;
}) {
  const ref = useRef<HTMLButtonElement>(null);
  const [hovered, setHovered] = useState(false);
  const [focusVisible, setFocusVisible] = useState(false);

  const distance = useTransform(mouseX, (val) => {
    const bounds = ref.current?.getBoundingClientRect() ?? { x: 0, width: 0 };
    return val - bounds.x - bounds.width / 2;
  });

  const widthSync = useTransform(distance, [-105, 0, 105], [38, 52, 38]);
  const width = useSpring(widthSync, { mass: 0.1, stiffness: 280, damping: 18 });

  return (
    <div className="relative flex flex-col items-center">
      <AnimatePresence>
        {(hovered || focusVisible) && (
          <motion.span
            aria-hidden="true"
            initial={{ opacity: 0, y: 4, scale: 0.92 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 2, scale: 0.95 }}
            transition={{ duration: 0.1, ease: EASE_OUT }}
            className="pointer-events-none absolute -top-8 whitespace-nowrap rounded-full px-2.5 py-0.5 text-label-sm font-medium"
            style={{
              background: 'var(--w-accent)',
              color: 'var(--w-accent-fg)',
              boxShadow: 'var(--w-shadow-card)'
            }}
          >
            {label}
          </motion.span>
        )}
      </AnimatePresence>

      <motion.button
        ref={ref}
        type="button"
        style={{
          width,
          height: width,
          background: primary
            ? 'var(--w-accent)'
            : active
              ? 'var(--w-surface)'
              : 'var(--w-surface-subtle)',
          color: primary
            ? 'var(--w-accent-fg)'
            : active
              ? 'var(--w-text)'
              : 'var(--w-text-secondary)',
          border: primary ? 'none' : '1px solid var(--w-border)'
        }}
        whileTap={{ scale: 0.9 }}
        onMouseEnter={() => setHovered(true)}
        onMouseLeave={() => setHovered(false)}
        onFocus={(e) => setFocusVisible(isFocusVisible(e.currentTarget))}
        onBlur={() => setFocusVisible(false)}
        onClick={onClick}
        aria-label={label}
        aria-current={active ? 'page' : undefined}
        className="flex items-center justify-center rounded-full shadow-sm"
      >
        <Icon className="size-[17px]" />
      </motion.button>

      <span
        className="mt-1 size-1 rounded-full transition-opacity"
        style={{
          background: 'var(--w-brand)',
          opacity: active ? 1 : 0
        }}
      />
    </div>
  );
}

export interface AutoHideMagnifyDockProps {
  route: RouteId;
  onSelect: (r: RouteId) => void;
  onNewWindow: () => void;
}

export function AutoHideMagnifyDock({
  route,
  onSelect,
  onNewWindow
}: AutoHideMagnifyDockProps) {
  const [awake, setAwake] = useState(false);
  const [focusWithin, setFocusWithin] = useState(false);
  const focusWithinRef = useRef(false);
  const pendingFocusTargetRef = useRef<'first-nav' | 'resting-bar' | null>(null);
  const zoneRef = useRef<HTMLDivElement>(null);
  const lastPointer = useRef<{ x: number; y: number } | null>(null);
  const mouseX = useMotionValue(Infinity);

  const updateFocusWithin = useCallback((next: boolean) => {
    focusWithinRef.current = next;
    setFocusWithin(next);
  }, []);

  useEffect(() => {
    focusWithinRef.current = focusWithin;
  }, [focusWithin]);

  const isModalOpen = () => Boolean(document.querySelector('[role="dialog"]'));

  const isInsideZone = (x: number, y: number) => {
    const rect = zoneRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return false;
    return (
      x >= rect.left - ZONE_PADDING_PX &&
      x <= rect.right + ZONE_PADDING_PX &&
      y >= rect.top - ZONE_PADDING_PX &&
      y <= rect.bottom + ZONE_PADDING_PX
    );
  };

  const syncFromPointer = useCallback(() => {
    if (isModalOpen()) {
      pendingFocusTargetRef.current = null;
      updateFocusWithin(false);
      mouseX.set(Infinity);
      setAwake(false);
      return;
    }
    if (focusWithinRef.current) {
      return;
    }
    if (!lastPointer.current) {
      mouseX.set(Infinity);
      setAwake(false);
      return;
    }
    const { x, y } = lastPointer.current;
    setAwake(isInsideZone(x, y));
  }, [mouseX, updateFocusWithin]);

  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      lastPointer.current = { x: e.clientX, y: e.clientY };
      syncFromPointer();
    };
    const onLeaveWindow = () => {
      lastPointer.current = null;
      mouseX.set(Infinity);
      if (isModalOpen() || !focusWithinRef.current) {
        setAwake(false);
      }
    };

    const observer = new MutationObserver(syncFromPointer);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['data-state']
    });
    window.addEventListener('mousemove', onMove, true);
    document.documentElement.addEventListener('mouseleave', onLeaveWindow);
    window.addEventListener('blur', onLeaveWindow);
    return () => {
      observer.disconnect();
      window.removeEventListener('mousemove', onMove, true);
      document.documentElement.removeEventListener('mouseleave', onLeaveWindow);
      window.removeEventListener('blur', onLeaveWindow);
    };
  }, [mouseX, syncFromPointer]);

  const handleEnter = (e: ReactMouseEvent<HTMLButtonElement>) => {
    if (isModalOpen()) return;
    if (e.detail === 0) {
      pendingFocusTargetRef.current = 'first-nav';
      updateFocusWithin(true);
    }
    setAwake(true);
  };

  const handleZoneFocus = () => {
    if (!isModalOpen()) {
      updateFocusWithin(true);
    }
  };

  const handleZoneBlur = (e: FocusEvent<HTMLDivElement>) => {
    const nextTarget = e.relatedTarget;
    if (nextTarget instanceof Node && zoneRef.current?.contains(nextTarget)) {
      return;
    }
    if (pendingFocusTargetRef.current !== null) {
      return;
    }
    updateFocusWithin(false);
    syncFromPointer();
  };

  const handleZoneKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape' && awake) {
      e.preventDefault();
      e.stopPropagation();
      pendingFocusTargetRef.current = 'resting-bar';
      mouseX.set(Infinity);
      setAwake(false);
    }
  };

  const handleNavMount = useCallback((node: HTMLElement | null) => {
    if (!node || pendingFocusTargetRef.current !== 'first-nav') return;
    pendingFocusTargetRef.current = null;
    node.querySelector<HTMLButtonElement>('button')?.focus();
  }, []);

  const handleRestingBarMount = useCallback((node: HTMLButtonElement | null) => {
    if (!node || pendingFocusTargetRef.current !== 'resting-bar') return;
    pendingFocusTargetRef.current = null;
    node.focus();
  }, []);

  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-0 z-40 flex justify-center pb-7">
      <div
        ref={zoneRef}
        onMouseEnter={() => {
          if (!isModalOpen()) setAwake(true);
        }}
        onFocus={handleZoneFocus}
        onBlur={handleZoneBlur}
        onKeyDown={handleZoneKeyDown}
        className="pointer-events-auto flex min-h-[60px] min-w-[220px] items-end justify-center"
      >
        <AnimatePresence mode="wait" initial={false}>
          {awake ? (
            <motion.nav
              ref={handleNavMount}
              key="dock-awake"
              aria-label="底部磁吸放大导航栏"
              initial={{ opacity: 0, y: 10, scale: 0.94 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 6, scale: 0.96, transition: { duration: 0.08, ease: 'easeOut' } }}
              transition={{ type: 'spring', visualDuration: 0.14, bounce: 0.05 }}
              onMouseMove={(e) => mouseX.set(e.pageX)}
              onMouseLeave={() => mouseX.set(Infinity)}
              className="flex h-[56px] items-end gap-2 rounded-full px-3 pb-1.5 pt-2"
              style={{
                background: 'var(--w-surface-glass)',
                backdropFilter: 'blur(20px) saturate(150%)',
                WebkitBackdropFilter: 'blur(20px) saturate(150%)',
                border: '1px solid var(--w-border-strong)',
                boxShadow: 'var(--w-shadow-float), var(--w-inset-top)'
              }}
            >
              {MODERN_NAV_ITEMS.map((item) => (
                <MagnifyDockItem
                  key={item.id}
                  mouseX={mouseX}
                  label={item.label}
                  active={item.id === route}
                  Icon={item.Icon}
                  onClick={() => onSelect(item.id)}
                />
              ))}

              <span className="mb-3 mx-0.5 h-5 w-px" style={{ background: 'var(--w-border-strong)' }} />

              <MagnifyDockItem
                mouseX={mouseX}
                label="新建窗口"
                primary
                Icon={Plus}
                onClick={onNewWindow}
              />
            </motion.nav>
          ) : (
            <motion.button
              ref={handleRestingBarMount}
              key="dock-resting-bar"
              type="button"
              aria-label="移入展开导航栏"
              initial={{ opacity: 0, scaleX: 0.85 }}
              animate={{ opacity: 1, scaleX: 1 }}
              exit={{ opacity: 0, scaleX: 1.15 }}
              whileHover={{ opacity: 1, scaleX: 1.08 }}
              transition={{ duration: 0.12, ease: EASE_OUT }}
              onClick={handleEnter}
              className="mb-1.5 flex min-h-[24px] items-center justify-center rounded-full px-4 py-2.5"
            >
              <span
                className="block h-[5px] w-[58px] rounded-full"
                style={{
                  background: 'var(--w-text-muted)',
                  boxShadow: '0 1px 4px rgba(0, 0, 0, 0.12)'
                }}
              />
            </motion.button>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}
