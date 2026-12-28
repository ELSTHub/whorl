(function () {
  'use strict';

  if (globalThis.__whorlDomOps && globalThis.__whorlDomOps.__v === 1) return;

  const SKIP_TAGS = new Set([
    'SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'META', 'LINK', 'HEAD', 'BR', 'HR', 'TITLE'
  ]);
  const INTERACTIVE_ROLES = new Set([
    'button', 'link', 'textbox', 'searchbox', 'combobox', 'listbox', 'option',
    'checkbox', 'radio', 'switch', 'tab', 'menuitem', 'menuitemcheckbox',
    'menuitemradio', 'slider', 'spinbutton'
  ]);
  const SEMANTIC_ROLES = new Set([
    'heading', 'navigation', 'main', 'banner', 'contentinfo', 'form', 'list',
    'listitem', 'table', 'row', 'columnheader', 'cell', 'article', 'region',
    'dialog', 'img', 'label'
  ]);
  const TAG_ROLES = {
    img: 'img', nav: 'navigation', main: 'main', header: 'banner', footer: 'contentinfo',
    form: 'form', ul: 'list', ol: 'list', li: 'listitem', table: 'table', tr: 'row',
    th: 'columnheader', td: 'cell', article: 'article', section: 'region', dialog: 'dialog',
    label: 'label', textarea: 'textbox', select: 'combobox', button: 'button', summary: 'button'
  };
  const KEY_CODES = {
    Enter: { code: 'Enter', keyCode: 13 }, Tab: { code: 'Tab', keyCode: 9 },
    Escape: { code: 'Escape', keyCode: 27 }, Backspace: { code: 'Backspace', keyCode: 8 },
    Delete: { code: 'Delete', keyCode: 46 }, ArrowUp: { code: 'ArrowUp', keyCode: 38 },
    ArrowDown: { code: 'ArrowDown', keyCode: 40 }, ArrowLeft: { code: 'ArrowLeft', keyCode: 37 },
    ArrowRight: { code: 'ArrowRight', keyCode: 39 }, ' ': { code: 'Space', keyCode: 32 },
    Space: { code: 'Space', keyCode: 32 }
  };

  const ok = (result) => ({ ok: true, result });
  const fail = (code, message) => ({ ok: false, error: { code, message: String(message || 'error') } });
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const randRange = (min, max) => min + Math.random() * (max - min);
  const randInt = (min, max) => Math.floor(randRange(min, max + 1));
  const supportsWeakRef = typeof WeakRef === 'function';
  const refStore = new Map();
  const cleanText = (s, limit) => {
    const t = String(s || '').replace(/\s+/g, ' ').trim();
    return limit && t.length > limit ? t.slice(0, limit) : t;
  };
  const isDisabled = (el) => Boolean(el.disabled) || el.getAttribute('aria-disabled') === 'true';

  function isVisible(el) {
    if (!el || el.nodeType !== 1) return false;
    if (el.hasAttribute('hidden') || el.getAttribute('aria-hidden') === 'true') return false;
    const cs = window.getComputedStyle(el);
    if (!cs || cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') {
      return false;
    }
    if (cs.display === 'contents') return true;
    const rect = el.getBoundingClientRect();
    return rect.width > 0 || rect.height > 0;
  }

  function inferRole(el, tag) {
    const explicit = cleanText(el.getAttribute('role'), 40).toLowerCase();
    if (explicit) return explicit;
    if (tag === 'a' && el.hasAttribute('href')) return 'link';
    if (tag === 'input') {
      const t = String(el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'checkbox' || t === 'radio') return t;
      if (t === 'submit' || t === 'button' || t === 'reset') return 'button';
      return t === 'search' ? 'searchbox' : 'textbox';
    }
    if (/^h[1-6]$/.test(tag)) return 'heading';
    return TAG_ROLES[tag] || tag;
  }

  function isInteractive(el, tag, role) {
    if (tag === 'input' && String(el.getAttribute('type') || '').toLowerCase() === 'hidden') return false;
    if ((tag === 'a' && el.hasAttribute('href')) || tag === 'button' || tag === 'input' ||
        tag === 'textarea' || tag === 'select' || tag === 'summary' || tag === 'option') return true;
    if (INTERACTIVE_ROLES.has(role) || el.hasAttribute('onclick') || el.isContentEditable) return true;
    return el.hasAttribute('tabindex') && el.getAttribute('tabindex') !== '-1';
  }

  function directText(el) {
    let buf = '';
    for (let c = el.firstChild; c; c = c.nextSibling) {
      if (c.nodeType === 3) buf += ' ' + c.nodeValue;
    }
    return cleanText(buf, 200);
  }

  function inferName(el, tag) {
    const aria = cleanText(el.getAttribute('aria-label'), 160);
    if (aria) return aria;
    const labelledBy = cleanText(el.getAttribute('aria-labelledby'), 160);
    if (labelledBy) {
      const parts = labelledBy.split(/\s+/).map((id) => {
        const target = document.getElementById(id);
        return target ? cleanText(target.textContent, 80) : '';
      }).filter(Boolean);
      if (parts.length > 0) return cleanText(parts.join(' '), 160);
    }
    if (tag === 'input' || tag === 'textarea' || tag === 'select') {
      if (el.id) {
        const labels = document.querySelectorAll('label');
        for (let i = 0; i < labels.length; i++) {
          if (labels[i].getAttribute('for') === el.id) {
            const lt = cleanText(labels[i].textContent, 120);
            if (lt) return lt;
          }
        }
      }
      const parentLabel = el.closest ? el.closest('label') : null;
      if (parentLabel) {
        const lt = cleanText(parentLabel.textContent, 120);
        if (lt) return lt;
      }
      return cleanText(el.getAttribute('placeholder') || el.getAttribute('name') || el.getAttribute('title'), 120);
    }
    if (tag === 'img') return cleanText(el.getAttribute('alt') || el.getAttribute('title'), 160);
    if (tag === 'button' || tag === 'a' || /^h[1-6]$/.test(tag) || tag === 'summary') {
      const txt = cleanText(el.textContent, 160);
      if (txt) return txt;
    }
    return cleanText(el.getAttribute('title'), 120);
  }

  function extractValue(el, tag) {
    if (tag === 'input') {
      const t = String(el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'password') return el.value ? '********' : '';
      if (t === 'checkbox' || t === 'radio') return el.checked ? 'true' : 'false';
      return cleanText(el.value, 200);
    }
    return (tag === 'textarea' || tag === 'select') ? cleanText(el.value, 200) : '';
  }

  function findByRef(refId) {
    if (typeof refId !== 'string' || !refId) return null;
    const entry = refStore.get(refId);
    if (!entry) return null;
    const el = supportsWeakRef ? entry.deref() : entry;
    if (!el || !el.isConnected) {
      refStore.delete(refId);
      return null;
    }
    return el;
  }

  function renderMarkdown(url, title, tree, nodeCount, truncated) {
    const lines = ['# ' + (title || '(untitled)'), 'URL: ' + (url || '')];
    const emit = (nodes) => {
      for (let i = 0; i < nodes.length; i++) {
        const n = nodes[i];
        let line = '  '.repeat(Math.min(n.depth || 0, 12)) + '- [' + n.role + ']';
        if (n.ref) line += ' (' + n.ref + ')';
        const label = n.name || n.text;
        if (label) line += ' ' + label;
        if (n.value) line += ' =' + JSON.stringify(n.value);
        if (n.disabled) line += ' [disabled]';
        lines.push(line);
        if (n.children && n.children.length > 0) emit(n.children);
      }
    };
    emit(tree);
    if (truncated) lines.push('... (truncated at ' + nodeCount + ' nodes)');
    return lines.join('\n');
  }

  function snapshot(maxNodes) {
    const limit = (typeof maxNodes === 'number' && maxNodes > 0)
      ? Math.min(Math.floor(maxNodes), 5000) : 400;
    refStore.clear();

    let nodeCount = 0;
    let refSeq = 0;
    let truncated = false;

    function visit(el, depth) {
      if (!el || el.nodeType !== 1 || SKIP_TAGS.has(el.tagName) || truncated || !isVisible(el)) {
        return [];
      }
      const tag = el.tagName.toLowerCase();
      const role = inferRole(el, tag);
      const interactive = isInteractive(el, tag, role);
      const name = inferName(el, tag);
      const text = directText(el);
      const value = extractValue(el, tag);
      const keep = interactive || SEMANTIC_ROLES.has(role) || Boolean(name || text || value);

      let node = null;
      if (keep) {
        if (nodeCount >= limit) { truncated = true; return []; }
        nodeCount++;
        node = {
          role, name, tag, text, value, depth,
          disabled: isDisabled(el), children: []
        };
        if (interactive) {
          const refId = 'e' + (++refSeq);
          refStore.set(refId, supportsWeakRef ? new WeakRef(el) : el);
          node.ref = refId;
        }
      }

      const childList = node ? node.children : [];
      const nextDepth = keep ? depth + 1 : depth;
      for (let c = el.firstElementChild; c; c = c.nextElementSibling) {
        if (nodeCount >= limit) { truncated = true; break; }
        const sub = visit(c, nextDepth);
        for (let j = 0; j < sub.length; j++) childList.push(sub[j]);
      }
      return node ? [node] : childList;
    }

    const root = document.body || document.documentElement;
    const tree = root ? visit(root, 0) : [];
    const url = String(location.href || '');
    const title = cleanText(document.title, 200);
    return ok({
      url, title, tree,
      markdown: renderMarkdown(url, title, tree, nodeCount, truncated),
      nodeCount, truncated
    });
  }

  function viewportSize() {
    const docEl = document.documentElement || {};
    return {
      width: window.innerWidth || docEl.clientWidth || 0,
      height: window.innerHeight || docEl.clientHeight || 0
    };
  }

  function isFullyInViewport(rect, vp) {
    return rect.top >= 0 && rect.left >= 0 &&
      rect.bottom <= vp.height && rect.right <= vp.width;
  }

  async function scrollIntoViewSmooth(el) {
    for (let attempt = 0; attempt < 3; attempt++) {
      const vp = viewportSize();
      let rect = el.getBoundingClientRect();
      if (isFullyInViewport(rect, vp)) return;
      let dy = 0;
      let dx = 0;
      if (rect.height >= vp.height || rect.top < 0) dy = rect.top;
      else if (rect.bottom > vp.height) dy = rect.bottom - vp.height;
      if (rect.width >= vp.width || rect.left < 0) dx = rect.left;
      else if (rect.right > vp.width) dx = rect.right - vp.width;
      if (rect.height < vp.height * 0.6 && rect.width < vp.width * 0.6) {
        dy = (rect.top + rect.height / 2) - vp.height / 2;
        dx = (rect.left + rect.width / 2) - vp.width / 2;
      }
      const steps = Math.max(4, Math.min(10, Math.ceil(Math.hypot(dx, dy) / 120)));
      let prevX = 0;
      let prevY = 0;
      for (let i = 1; i <= steps; i++) {
        const t = i / steps;
        const ease = 1 - Math.pow(1 - t, 2);
        const curX = i === steps ? dx : dx * ease;
        const curY = i === steps ? dy : dy * ease;
        try { window.scrollBy(curX - prevX, curY - prevY); } catch (_) {}
        prevX = curX;
        prevY = curY;
        await sleep(randRange(12, 28));
      }
      await waitLayoutStable(el);
    }
  }

  async function waitLayoutStable(el) {
    let last = el.getBoundingClientRect();
    for (let i = 0; i < 4; i++) {
      await sleep(randRange(16, 32));
      const cur = el.getBoundingClientRect();
      const moved = Math.abs(cur.left - last.left) + Math.abs(cur.top - last.top);
      last = cur;
      if (moved < 0.5 && i >= 1) return;
    }
  }

  async function locateElement(refId) {
    const el = findByRef(refId);
    if (!el) throw { code: 'execution', message: 'ref not found: ' + refId };
    if (isDisabled(el)) throw { code: 'execution', message: 'element is disabled: ' + refId };
    await scrollIntoViewSmooth(el);
    if (!isVisible(el)) throw { code: 'execution', message: 'element is not visible: ' + refId };
    if (isDisabled(el)) throw { code: 'execution', message: 'element is disabled: ' + refId };
    return el;
  }

  function samplePoint(rect) {
    const width = Math.max(rect.width, 1);
    const height = Math.max(rect.height, 1);
    const u = (Math.random() + Math.random()) / 2 - 0.5;
    const v = (Math.random() + Math.random()) / 2 - 0.5;
    const ox = Math.max(-0.25, Math.min(0.25, u)) * width;
    const oy = Math.max(-0.25, Math.min(0.25, v)) * height;
    return {
      x: rect.left + rect.width / 2 + ox,
      y: rect.top + rect.height / 2 + oy
    };
  }

  function pointerInit(x, y, extra) {
    return Object.assign({
      bubbles: true, cancelable: true, composed: true,
      clientX: x, clientY: y, button: 0, buttons: 0, view: window
    }, extra || {});
  }

  function firePointer(target, type, x, y, extra) {
    const init = pointerInit(x, y, extra);
    try {
      if (typeof PointerEvent === 'function') {
        target.dispatchEvent(new PointerEvent(type, Object.assign({ pointerId: 1, pointerType: 'mouse', isPrimary: true }, init)));
        return;
      }
    } catch (_) {}
    if (type.indexOf('pointer') === 0) {
      try { target.dispatchEvent(new MouseEvent(type, init)); } catch (_) {}
    }
  }

  function fireMouse(target, type, x, y, extra) {
    try { target.dispatchEvent(new MouseEvent(type, pointerInit(x, y, extra))); } catch (_) {}
  }

  async function movePointerTo(target, x, y, steps) {
    const n = Math.max(1, steps);
    const fromX = x - randRange(-18, 18);
    const fromY = y - randRange(-18, 18);
    for (let i = 1; i <= n; i++) {
      const t = i / n;
      const ease = t * t * (3 - 2 * t);
      const jitter = i === n ? 0 : 1.2;
      const px = fromX + (x - fromX) * ease + randRange(-jitter, jitter);
      const py = fromY + (y - fromY) * ease + randRange(-jitter, jitter);
      firePointer(target, 'pointermove', px, py);
      fireMouse(target, 'mousemove', px, py);
      await sleep(randRange(8, 20));
    }
    firePointer(target, 'pointerover', x, y);
    firePointer(target, 'pointerenter', x, y, { bubbles: false });
    fireMouse(target, 'mouseover', x, y);
    fireMouse(target, 'mouseenter', x, y, { bubbles: false });
  }

  async function locateRef(refId) {
    if (typeof refId !== 'string' || !refId) return fail('invalidParams', 'ref must be non-empty');
    try {
      const el = await locateElement(refId);
      const r = el.getBoundingClientRect();
      const vp = viewportSize();
      const tag = String(el.tagName || '').toLowerCase();
      return ok({
        ref: refId,
        rect: { left: r.left, top: r.top, width: r.width, height: r.height },
        viewport: { width: vp.width, height: vp.height },
        tag,
        isInput: tag === 'input' || tag === 'textarea' || tag === 'select',
        isContentEditable: Boolean(el.isContentEditable)
      });
    } catch (e) {
      return fail((e && e.code) || 'execution', (e && e.message) || String(e));
    }
  }

  async function hoverRef(refId) {
    if (typeof refId !== 'string' || !refId) return fail('invalidParams', 'ref must be non-empty');
    try {
      const el = await locateElement(refId);
      const r = el.getBoundingClientRect();
      const p = samplePoint(r);
      const steps = randInt(5, 10);
      await movePointerTo(el, p.x, p.y, steps);
      return ok({ ref: refId, x: p.x, y: p.y, hovered: true });
    } catch (e) {
      return fail((e && e.code) || 'execution', (e && e.message) || String(e));
    }
  }

  async function scrollPage(deltaX, deltaY) {
    const dx = (typeof deltaX === 'number' && Number.isFinite(deltaX)) ? deltaX : 0;
    const dy = (typeof deltaY === 'number' && Number.isFinite(deltaY)) ? deltaY : 0;
    const steps = randInt(4, 10);
    let prevX = 0;
    let prevY = 0;
    for (let i = 1; i <= steps; i++) {
      const t = i / steps;
      const ease = 1 - Math.pow(1 - t, 2);
      const curX = i === steps ? dx : dx * ease;
      const curY = i === steps ? dy : dy * ease;
      try { window.scrollBy(curX - prevX, curY - prevY); } catch (_) {}
      prevX = curX;
      prevY = curY;
      if (i < steps) await sleep(randRange(12, 28));
    }
    return ok({
      scrolled: true, deltaX: dx, deltaY: dy,
      scrollX: window.scrollX, scrollY: window.scrollY
    });
  }

  async function clickRef(refId) {
    if (typeof refId !== 'string' || !refId) return fail('invalidParams', 'ref must be non-empty');
    try {
      const el = await locateElement(refId);
      try { if (typeof el.focus === 'function') el.focus({ preventScroll: true }); } catch (_) {}
      const r = el.getBoundingClientRect();
      const p = samplePoint(r);
      await movePointerTo(el, p.x, p.y, randInt(5, 9));
      firePointer(el, 'pointerdown', p.x, p.y, { buttons: 1 });
      fireMouse(el, 'mousedown', p.x, p.y, { buttons: 1 });
      await sleep(randRange(45, 110));
      firePointer(el, 'pointerup', p.x, p.y, { buttons: 0 });
      fireMouse(el, 'mouseup', p.x, p.y, { buttons: 0 });
      if (!isDisabled(el)) fireMouse(el, 'click', p.x, p.y, { detail: 1 });
      return ok({ ref: refId, clicked: true });
    } catch (e) {
      return fail((e && e.code) || 'execution', (e && e.message) || String(e));
    }
  }

  function keyMeta(key) {
    const found = KEY_CODES[key];
    if (found) return found;
    if (key.length === 1) {
      const up = key.toUpperCase();
      const code = /^[a-z]$/i.test(key) ? 'Key' + up : (/^[0-9]$/.test(key) ? 'Digit' + key : '');
      return { code, keyCode: key.toUpperCase().charCodeAt(0) };
    }
    return { code: key, keyCode: 0 };
  }

  function setNativeValue(el, value) {
    const tag = el.tagName;
    if (tag === 'SELECT') {
      el.value = value;
      return;
    }
    const proto = tag === 'TEXTAREA'
      ? (window.HTMLTextAreaElement && window.HTMLTextAreaElement.prototype)
      : (window.HTMLInputElement && window.HTMLInputElement.prototype);
    const desc = proto ? Object.getOwnPropertyDescriptor(proto, 'value') : null;
    if (desc && typeof desc.set === 'function') desc.set.call(el, value);
    else el.value = value;
  }

  async function typeRef(refId, text) {
    if (typeof refId !== 'string' || !refId || typeof text !== 'string') {
      return fail('invalidParams', 'typeRef requires ref and text');
    }
    try {
      const el = await locateElement(refId);
      try { el.scrollIntoView({ block: 'nearest', inline: 'nearest' }); } catch (_) {}
      try { if (typeof el.focus === 'function') el.focus({ preventScroll: true }); } catch (_) {}
      const isEditable = Boolean(el.isContentEditable);
      let cur = el.tagName === 'SELECT' ? el.value : (isEditable ? String(el.textContent || '') : String(el.value || ''));
      for (const ch of text) {
        const meta = keyMeta(ch);
        const kInit = {
          key: ch, code: meta.code, keyCode: meta.keyCode, which: meta.keyCode,
          bubbles: true, cancelable: true, composed: true
        };
        const notPrevented = el.dispatchEvent(new KeyboardEvent('keydown', kInit));
        if (notPrevented) {
          if (ch.length === 1) el.dispatchEvent(new KeyboardEvent('keypress', kInit));
          if (el.tagName === 'SELECT') {
            cur = text;
            setNativeValue(el, cur);
          } else if (isEditable) {
            cur += ch;
            el.textContent = cur;
          } else {
            cur += ch;
            setNativeValue(el, cur);
          }
          try {
            el.dispatchEvent(new InputEvent('input', {
              bubbles: true, composed: true, inputType: 'insertText', data: ch
            }));
          } catch (_) {
            el.dispatchEvent(new Event('input', { bubbles: true }));
          }
        }
        el.dispatchEvent(new KeyboardEvent('keyup', kInit));
        await sleep(randRange(35, 115));
      }
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return ok({ ref: refId, typed: true });
    } catch (e) {
      return fail((e && e.code) || 'execution', (e && e.message) || String(e));
    }
  }

  async function pressKey(key) {
    if (typeof key !== 'string' || !key) return fail('invalidParams', 'key must be non-empty');
    const target = (document.activeElement && document.activeElement !== document.body)
      ? document.activeElement : (document.body || document.documentElement);
    if (!target) return fail('execution', 'no active target for pressKey');
    const meta = KEY_CODES[key] || {
      code: key.length === 1 ? 'Key' + key.toUpperCase() : key,
      keyCode: key.length === 1 ? key.charCodeAt(0) : 0
    };
    const init = {
      key, code: meta.code, keyCode: meta.keyCode, which: meta.keyCode,
      bubbles: true, cancelable: true, composed: true
    };
    const notPrevented = target.dispatchEvent(new KeyboardEvent('keydown', init));
    if (notPrevented && (key === 'Enter' || key.length === 1)) {
      target.dispatchEvent(new KeyboardEvent('keypress', init));
    }
    await sleep(randRange(30, 75));
    target.dispatchEvent(new KeyboardEvent('keyup', init));
    if (key === 'Enter' && notPrevented) {
      const form = target.form || (target.closest ? target.closest('form') : null);
      if (form) {
        if (typeof form.requestSubmit === 'function') form.requestSubmit();
        else form.submit();
      } else if ((target.tagName === 'BUTTON' || target.tagName === 'A') && typeof target.click === 'function') {
        target.click();
      }
    }
    return ok({ key, pressed: true });
  }

  function checkWaitCondition(cond) {
    switch (cond.type) {
      case 'load':
        return document.readyState === 'complete';
      case 'selector':
        if (typeof cond.selector !== 'string' || !cond.selector) {
          throw { code: 'invalidParams', message: 'selector condition requires selector' };
        }
        try { return document.querySelector(cond.selector) !== null; }
        catch (e) { throw { code: 'invalidParams', message: 'invalid selector: ' + String((e && e.message) || e) }; }
      case 'text': {
        if (typeof cond.text !== 'string') throw { code: 'invalidParams', message: 'text condition requires text' };
        const hay = (document.body && (document.body.innerText || document.body.textContent)) || '';
        return hay.indexOf(cond.text) >= 0;
      }
      case 'urlContains':
        if (typeof cond.pattern !== 'string') throw { code: 'invalidParams', message: 'urlContains requires pattern' };
        return String(location.href || '').indexOf(cond.pattern) >= 0;
      case 'ref': {
        if (typeof cond.ref !== 'string' || !cond.ref) throw { code: 'invalidParams', message: 'ref condition requires ref' };
        const el = findByRef(cond.ref);
        return el !== null && isVisible(el);
      }
      default:
        throw { code: 'invalidParams', message: 'unsupported wait condition: ' + String(cond.type) };
    }
  }

  async function waitFor(condition, timeoutMs) {
    if (!condition || typeof condition !== 'object' || typeof condition.type !== 'string') {
      return fail('invalidParams', 'waitFor requires condition object');
    }
    const timeout = (typeof timeoutMs === 'number' && timeoutMs > 0) ? timeoutMs : 10000;
    const deadline = Date.now() + timeout;
    while (true) {
      try {
        if (checkWaitCondition(condition)) return ok({ matched: true, type: condition.type });
      } catch (e) {
        return fail((e && e.code) || 'invalidParams', (e && e.message) || String(e));
      }
      if (Date.now() >= deadline) {
        return fail('execution', 'waitFor timeout after ' + timeout + 'ms (' + condition.type + ')');
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  globalThis.__whorlDomOps = {
    __v: 1, snapshot, clickRef, typeRef, pressKey, waitFor, locateRef, hoverRef, scrollPage
  };
})();
