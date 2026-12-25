import '@testing-library/jest-dom/vitest';

/* Node 26 自带实验性 globalThis.localStorage（未传 --localstorage-file 时访问返回 undefined），
   会遮蔽 jsdom 的 localStorage。这里统一安装确定性的内存 Storage 实现。 */
function createMemoryStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() { return map.size; },
    key: (i: number) => Array.from(map.keys())[i] ?? null,
    getItem: (k: string) => (map.has(String(k)) ? map.get(String(k))! : null),
    setItem: (k: string, v: string) => { map.set(String(k), String(v)); },
    removeItem: (k: string) => { map.delete(String(k)); },
    clear: () => { map.clear(); }
  };
}

Object.defineProperty(globalThis, 'localStorage', { value: createMemoryStorage(), configurable: true });
Object.defineProperty(globalThis, 'sessionStorage', { value: createMemoryStorage(), configurable: true });
if (typeof window !== 'undefined') {
  try {
    Object.defineProperty(window, 'localStorage', { value: globalThis.localStorage, configurable: true });
    Object.defineProperty(window, 'sessionStorage', { value: globalThis.sessionStorage, configurable: true });
  } catch { /* window 即 globalThis 时已完成 */ }
}

if (typeof window !== 'undefined' && !window.matchMedia) {
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false
    })
  });
}

if (typeof window !== 'undefined') {
  window.scrollTo = (() => {}) as typeof window.scrollTo;
}

if (typeof Element !== 'undefined') {
  if (!Element.prototype.scrollIntoView) Element.prototype.scrollIntoView = () => {};
  if (!('ResizeObserver' in globalThis)) {
    (globalThis as Record<string, unknown>).ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
  }
  if (!Element.prototype.hasPointerCapture) Element.prototype.hasPointerCapture = () => false;
  if (!Element.prototype.setPointerCapture) Element.prototype.setPointerCapture = () => {};
  if (!Element.prototype.releasePointerCapture) Element.prototype.releasePointerCapture = () => {};
}
