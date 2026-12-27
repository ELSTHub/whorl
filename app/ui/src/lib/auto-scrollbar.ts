const HIDE_DELAY_MS = 600;

export function initAutoScrollbar(): () => void {
  const timers = new Map<Element, number>();
  let pointerDown = false;

  const scheduleHide = (el: Element) => {
    const prev = timers.get(el);
    if (prev !== undefined) window.clearTimeout(prev);
    timers.set(
      el,
      window.setTimeout(() => {
        if (pointerDown) {
          scheduleHide(el);
          return;
        }
        el.classList.remove('is-scrolling');
        timers.delete(el);
      }, HIDE_DELAY_MS)
    );
  };

  const onScroll = (e: Event) => {
    const t = e.target;
    const el = t instanceof Element ? t : document.scrollingElement;
    if (!el) return;
    el.classList.add('is-scrolling');
    scheduleHide(el);
  };

  const onPointerDown = () => {
    pointerDown = true;
  };

  const onPointerUp = () => {
    pointerDown = false;
  };

  document.addEventListener('scroll', onScroll, true);
  window.addEventListener('pointerdown', onPointerDown, true);
  window.addEventListener('pointerup', onPointerUp, true);
  window.addEventListener('pointercancel', onPointerUp, true);

  return () => {
    document.removeEventListener('scroll', onScroll, true);
    window.removeEventListener('pointerdown', onPointerDown, true);
    window.removeEventListener('pointerup', onPointerUp, true);
    window.removeEventListener('pointercancel', onPointerUp, true);
    for (const [el, t] of timers) {
      window.clearTimeout(t);
      el.classList.remove('is-scrolling');
    }
    timers.clear();
  };
}
