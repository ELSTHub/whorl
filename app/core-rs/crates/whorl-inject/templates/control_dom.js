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
    const all = document.querySelectorAll('[data-whorl-ref]');
    for (let i = 0; i < all.length; i++) {
      if (all[i].getAttribute('data-whorl-ref') === refId) return all[i];
    }
    return null;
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
    const stale = document.querySelectorAll('[data-whorl-ref]');
    for (let i = 0; i < stale.length; i++) stale[i].removeAttribute('data-whorl-ref');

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
          el.setAttribute('data-whorl-ref', refId);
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

  function clickRef(refId) {
    if (typeof refId !== 'string' || !refId) return fail('invalidParams', 'ref must be non-empty');
    const el = findByRef(refId);
    if (!el) return fail('execution', 'ref not found: ' + refId);
    if (isDisabled(el)) return fail('execution', 'element is disabled: ' + refId);
    try { el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); } catch (_) {}
    try { if (typeof el.focus === 'function') el.focus({ preventScroll: true }); } catch (_) {}
    const r = el.getBoundingClientRect();
    const opts = {
      bubbles: true, cancelable: true, composed: true, button: 0,
      clientX: r.left + r.width / 2, clientY: r.top + r.height / 2
    };
    try { el.dispatchEvent(new PointerEvent('pointerdown', opts)); } catch (_) {}
    el.dispatchEvent(new MouseEvent('mousedown', opts));
    try { el.dispatchEvent(new PointerEvent('pointerup', opts)); } catch (_) {}
    el.dispatchEvent(new MouseEvent('mouseup', opts));
    if (typeof el.click === 'function') el.click();
    else el.dispatchEvent(new MouseEvent('click', opts));
    return ok({ ref: refId, clicked: true });
  }

  function typeRef(refId, text) {
    if (typeof refId !== 'string' || !refId || typeof text !== 'string') {
      return fail('invalidParams', 'typeRef requires ref and text');
    }
    const el = findByRef(refId);
    if (!el) return fail('execution', 'ref not found: ' + refId);
    if (isDisabled(el)) return fail('execution', 'element is disabled: ' + refId);
    try { el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); } catch (_) {}
    try { if (typeof el.focus === 'function') el.focus({ preventScroll: true }); } catch (_) {}
    if (el.isContentEditable) {
      el.textContent = text;
    } else if (el.tagName === 'SELECT') {
      el.value = text;
    } else {
      const proto = el.tagName === 'TEXTAREA'
        ? (window.HTMLTextAreaElement && window.HTMLTextAreaElement.prototype)
        : (window.HTMLInputElement && window.HTMLInputElement.prototype);
      const desc = proto ? Object.getOwnPropertyDescriptor(proto, 'value') : null;
      if (desc && typeof desc.set === 'function') desc.set.call(el, text);
      else el.value = text;
    }
    try {
      el.dispatchEvent(new InputEvent('input', {
        bubbles: true, composed: true, inputType: 'insertText', data: text
      }));
    } catch (_) {
      el.dispatchEvent(new Event('input', { bubbles: true }));
    }
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return ok({ ref: refId, typed: true });
  }

  function pressKey(key) {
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

  globalThis.__whorlDomOps = { __v: 1, snapshot, clickRef, typeRef, pressKey, waitFor };
})();
