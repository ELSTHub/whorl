import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const worker = readFileSync(new URL('../app/core-rs/crates/whorl-inject/templates/control_sw.js', import.meta.url), 'utf8');

function fixture(tab, frame) {
  const listeners = new Set();
  const event = {
    addListener: fn => listeners.add(fn),
    removeListener: fn => listeners.delete(fn),
  };
  const chrome = {
    runtime: { onMessage: { addListener() {} } },
    tabs: { onUpdated: event, onRemoved: event, get: async () => tab, create: async () => ({ id: 4 }) },
    webNavigation: { getFrame: async ({ tabId, frameId }) => {
      assert.equal(tabId, 4);
      assert.equal(frameId, 0);
      return frame;
    } },
  };
  const context = vm.createContext({ chrome, setTimeout, clearTimeout });
  vm.runInContext(worker, context);
  return { context, listeners };
}

test('navigate rejects Chromium error pages even when tab status is complete', async () => {
  for (const frame of [null, { errorOccurred: true }, { errorOccurred: false }]) {
    const { context, listeners } = fixture({ status: 'complete' }, frame);
    const result = context.dispatchCommand({ type: 'navigate', new_tab: true, url: 'https://example.test/' });
    if (!frame || frame.errorOccurred) await assert.rejects(result, /navigation failed/);
    else assert.equal((await result).tabId, 4);
    assert.equal(listeners.size, 0);
  }
});

test('a pending URL cannot complete the previous page and timeout removes listeners', async () => {
  const { context, listeners } = fixture({ status: 'complete', pendingUrl: 'https://example.test/' }, {});
  await assert.rejects(context.waitTabComplete(4, 10), /timeout/);
  assert.equal(listeners.size, 0);
});
