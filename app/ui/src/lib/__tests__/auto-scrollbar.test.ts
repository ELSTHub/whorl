import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { initAutoScrollbar } from '../auto-scrollbar';

describe('initAutoScrollbar', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows scrollbar on scroll and hides it after 600ms idle', () => {
    const stop = initAutoScrollbar();
    const el = document.createElement('div');
    document.body.appendChild(el);

    el.dispatchEvent(new Event('scroll'));
    expect(el.classList.contains('is-scrolling')).toBe(true);

    vi.advanceTimersByTime(500);
    expect(el.classList.contains('is-scrolling')).toBe(true);

    vi.advanceTimersByTime(150);
    expect(el.classList.contains('is-scrolling')).toBe(false);

    stop();
    el.remove();
  });

  it('keeps scrollbar visible while pointer is held down past idle delay', () => {
    const stop = initAutoScrollbar();
    const el = document.createElement('div');
    document.body.appendChild(el);

    window.dispatchEvent(new Event('pointerdown'));
    el.dispatchEvent(new Event('scroll'));
    vi.advanceTimersByTime(700);
    expect(el.classList.contains('is-scrolling')).toBe(true);

    window.dispatchEvent(new Event('pointerup'));
    vi.advanceTimersByTime(700);
    expect(el.classList.contains('is-scrolling')).toBe(false);

    stop();
    el.remove();
  });
});
