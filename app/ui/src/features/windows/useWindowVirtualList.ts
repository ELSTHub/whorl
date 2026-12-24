import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useWindowVirtualizer, type Virtualizer } from '@tanstack/react-virtual';

/** jsdom 中 clientHeight 为 0，会让 virtual-core 判定可视高度为 0；浏览器中优先真实高度，0 时回落 innerHeight。 */
function observeWindowRectSafe(
  instance: { scrollElement: Window | null },
  cb: (rect: { width: number; height: number }) => void
): (() => void) | undefined {
  const win = instance.scrollElement;
  if (!win) return undefined;
  const read = () => cb({ width: win.innerWidth || 1024, height: win.innerHeight || 800 });
  read();
  win.addEventListener('resize', read);
  return () => win.removeEventListener('resize', read);
}

export function useWindowVirtualList<T extends { id: string }>(
  rows: T[],
  resetDeps: unknown[],
  remeasureDeps: unknown[]
) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const [scrollMargin, setScrollMargin] = useState(0);

  useLayoutEffect(() => {
    const measure = () => {
      const el = listRef.current;
      if (!el) return;
      let top = 0;
      let node: HTMLElement | null = el;
      while (node) {
        top += node.offsetTop;
        node = node.offsetParent as HTMLElement | null;
      }
      const next = top || el.getBoundingClientRect().top + window.scrollY;
      setScrollMargin((prev) => (prev === next ? prev : next));
    };
    measure();
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, remeasureDeps);

  const virtualizer = useWindowVirtualizer<HTMLDivElement>({
    count: rows.length,
    observeElementRect: observeWindowRectSafe,
    estimateSize: () => 64,
    overscan: 6,
    scrollMargin,
    getItemKey: (i) => rows[i]?.id ?? i,
    measureElement: (el) => el.offsetHeight || 64
  });

  // 筛选条件变化后回到顶部，避免停留在空白区域
  useEffect(() => {
    if (typeof window !== 'undefined' && typeof window.scrollTo === 'function') {
      window.scrollTo({ top: 0 });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, resetDeps);

  return {
    listRef,
    virtualizer: virtualizer as unknown as Virtualizer<Window, HTMLDivElement>,
    items: virtualizer.getVirtualItems(),
    scrollMargin,
    totalSize: virtualizer.getTotalSize()
  };
}
