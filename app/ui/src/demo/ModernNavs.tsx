import { useEffect, useRef, useState } from 'react';
import { Bot, Globe, Monitor, Plus, Settings } from 'lucide-react';
import {
  AnimatePresence,
  motion,
  useMotionValue,
  useSpring,
  useTransform,
  type MotionValue
} from 'motion/react';
import { EASE_OUT } from './motion';

export type DemoRouteId = 'windows' | 'proxies' | 'automation' | 'settings';

export interface NavItemDef {
  id: DemoRouteId;
  label: string;
  Icon: typeof Monitor;
}

export const MODERN_NAV_ITEMS: NavItemDef[] = [
  { id: 'windows', label: '窗口', Icon: Monitor },
  { id: 'proxies', label: '代理', Icon: Globe },
  { id: 'automation', label: '自动化', Icon: Bot },
  { id: 'settings', label: '设置', Icon: Settings }
];

const LEAVE_CLOSE_DELAY_MS = 380;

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

  const distance = useTransform(mouseX, (val) => {
    const bounds = ref.current?.getBoundingClientRect() ?? { x: 0, width: 0 };
    return val - bounds.x - bounds.width / 2;
  });

  const widthSync = useTransform(distance, [-105, 0, 105], [38, 52, 38]);
  const width = useSpring(widthSync, { mass: 0.1, stiffness: 280, damping: 18 });

  return (
    <div className="relative flex flex-col items-center">
      <AnimatePresence>
        {hovered && (
          <motion.span
            initial={{ opacity: 0, y: 4, scale: 0.92 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 2, scale: 0.95 }}
            transition={{ duration: 0.1, ease: EASE_OUT }}
            className="pointer-events-none absolute -top-8 whitespace-nowrap rounded-full px-2.5 py-0.5 text-[11px] font-medium"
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
        onClick={onClick}
        aria-label={label}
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
  route: DemoRouteId;
  onSelect: (r: DemoRouteId) => void;
  onNewWindow: () => void;
}

/**
 * Raised Instant Auto-Hide Magnify Dock:
 * - Dormant state: pure minimal pill indicator bar (no text, like macOS/visionOS handle)
 * - Floats comfortably above bottom edge (pb-7 / 28px)
 * - Opens immediately (0ms delay) on mouse enter with crisp 140ms spring
 */
export function AutoHideMagnifyDock({
  route,
  onSelect,
  onNewWindow
}: AutoHideMagnifyDockProps) {
  const [awake, setAwake] = useState(false);
  const closeTimer = useRef<number | null>(null);
  const mouseX = useMotionValue(Infinity);

  useEffect(() => () => {
    if (closeTimer.current) window.clearTimeout(closeTimer.current);
  }, []);

  const handleEnterZone = () => {
    if (closeTimer.current) {
      window.clearTimeout(closeTimer.current);
      closeTimer.current = null;
    }
    setAwake(true);
  };

  const handleLeaveZone = () => {
    mouseX.set(Infinity);
    if (closeTimer.current) window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(() => {
      closeTimer.current = null;
      setAwake(false);
    }, LEAVE_CLOSE_DELAY_MS);
  };

  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-0 z-40 flex justify-center pb-7">
      <div
        onMouseEnter={handleEnterZone}
        onMouseLeave={handleLeaveZone}
        className="pointer-events-auto flex min-h-[68px] min-w-[220px] items-end justify-center pt-3"
      >
        <AnimatePresence mode="wait" initial={false}>
          {awake ? (
            <motion.nav
              key="dock-awake"
              aria-label="底部磁吸放大导航栏"
              initial={{ opacity: 0, y: 10, scale: 0.94 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 8, scale: 0.95 }}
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
              key="dock-resting-bar"
              type="button"
              aria-label="移入展开导航栏"
              initial={{ opacity: 0, scaleX: 0.85 }}
              animate={{ opacity: 0.72, scaleX: 1 }}
              exit={{ opacity: 0, scaleX: 1.15 }}
              whileHover={{ opacity: 1, scaleX: 1.08 }}
              transition={{ duration: 0.12, ease: EASE_OUT }}
              onClick={handleEnterZone}
              className="mb-1.5 flex items-center justify-center rounded-full px-4 py-2"
            >
              <span
                className="block h-[5px] w-[58px] rounded-full"
                style={{
                  background: 'var(--w-text-faint)',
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
