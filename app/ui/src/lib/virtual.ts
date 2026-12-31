import type { Rect, Virtualizer } from '@tanstack/react-virtual';

export const INITIAL_VIRTUAL_RECT: Rect = { width: 1000, height: 600 };

/**
 * Observes scroll container dimensions via ResizeObserver in real browsers,
 * falling back to `initialRect` when the container reports 0 height (e.g. JSDOM).
 */
export function observeVirtualContainerRect<TScrollElement extends Element, TItemElement extends Element>(
  instance: Virtualizer<TScrollElement, TItemElement>,
  cb: (rect: Rect) => void
): (() => void) | undefined {
  const el = instance.scrollElement;
  if (!el) return;

  const emit = () => {
    const rect = el.getBoundingClientRect();
    const width = Math.round(rect.width);
    const height = Math.round(rect.height);
    if (height > 0) {
      cb({ width, height });
    } else if (instance.options.initialRect) {
      cb(instance.options.initialRect);
    }
  };

  emit();

  if (typeof ResizeObserver === 'undefined') return;
  const ro = new ResizeObserver(emit);
  ro.observe(el);
  return () => ro.disconnect();
}

/**
 * Measures a virtualized row element dynamically so rows that grow (e.g. inline
 * remark editor or per-row error messages) never overlap neighbors. Falls back
 * to `estimateSize` when the layout engine reports 0 height (e.g. JSDOM).
 */
export function measureVirtualRowElement<TScrollElement extends Element, TItemElement extends Element>(
  element: TItemElement,
  entry: ResizeObserverEntry | undefined,
  instance: Virtualizer<TScrollElement, TItemElement>
): number {
  const boxSize = entry?.borderBoxSize?.[0]?.blockSize;
  const measured =
    boxSize != null
      ? Math.round(boxSize)
      : Math.round(element.getBoundingClientRect().height || (element as unknown as HTMLElement).offsetHeight || 0);
  if (measured > 0) return measured;
  const idx = Number(element.getAttribute('data-index'));
  return instance.options.estimateSize(Number.isFinite(idx) ? idx : 0);
}
