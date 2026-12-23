'use strict';
// Node-VM regression for the MV3 provenance handshake (sw.js + bridge.js templates).
// Usage: node bridge_vm.cjs <rendered bridge.js> <rendered sw.js> <inject.js | config.json>
// The MAIN world is simulated by replicating the getter shapes produced by inject.js
// (mkGetter/markNative/installToString). The SW uses a fake chrome.scripting that
// evaluates the shipped whorlReadMain source inside the simulated MAIN context.
// Exit code 0 = all checks passed; any assertion failure exits non-zero.
const fs = require('fs');
const vm = require('vm');
const assert = require('assert');

const bridgeSrc = fs.readFileSync(process.argv[2], 'utf8');
const swSrc = fs.readFileSync(process.argv[3], 'utf8');
const cfgRaw = fs.readFileSync(process.argv[4], 'utf8').replace(/^\uFEFF/, '');
let CFG;
if (cfgRaw.trimStart().startsWith('{')) {
  CFG = JSON.parse(cfgRaw);
} else {
  const m = cfgRaw.match(/var CFG = (\{.*?\});\r?\n/s);
  assert(m, 'CFG JSON literal not found in inject.js');
  CFG = JSON.parse(m[1]);
}
function bridgeVar(name) {
  // Values are JSON literals assigned on one line; the UA string contains ';', so anchor on EOL.
  const m = bridgeSrc.match(new RegExp('var ' + name + ' = (.*);\\r?\\n'));
  assert(m, 'bridge var ' + name + ' not found');
  return JSON.parse(m[1]);
}
const NS = bridgeVar('NS');
const CTRL = bridgeVar('CTRL_URL');
const TOKEN = bridgeVar('TOKEN');
const EXPECT = bridgeVar('EXPECT');
const HREF = CTRL + '/probe';

function extractMainSrc() {
  const marker = 'func: function whorlReadMain';
  const i = swSrc.indexOf(marker);
  assert(i >= 0, 'whorlReadMain not found in sw.js');
  const s = swSrc.indexOf('function whorlReadMain', i);
  const e = swSrc.indexOf('\n    }).then(function (results)', i);
  assert(s >= 0 && e > s, 'whorlReadMain boundaries not found');
  const src = swSrc.slice(s, e).replace(/\s+$/, '');
  assert(src.endsWith('}'), 'whorlReadMain source did not close with }');
  return src;
}
const mainSrc = extractMainSrc();
assert(mainSrc.includes('out.provenance = {'), 'whorlReadMain must return provenance');

// ---- MAIN-world simulator (runs inside a fresh vm context) -------------------
function setupMain(CFG) {
  var nativeToString = Function.prototype.toString;
  var fakeNatives = new WeakMap();
  function markNative(fn, name, arity) {
    fakeNatives.set(fn, 'function ' + name + '() { [native code] }');
    if (fn.name !== name) Object.defineProperty(fn, 'name', { value: name, configurable: true });
    if (typeof arity === 'number' && fn.length !== arity) {
      Object.defineProperty(fn, 'length', { value: arity, configurable: true });
    }
    return fn;
  }
  // Same accessor-shorthand construction as templates/script.js mkGetter.
  function mkGetter(prop, impl) {
    var getter = Object.getOwnPropertyDescriptor({
      get v() { try { return impl.call(this); } catch (e) { throw e; } }
    }, 'v').get;
    return markNative(getter, 'get ' + prop, 0);
  }
  // Same method-shorthand toString override as templates/script.js installToString.
  function installToString() {
    var holder = {
      toString() {
        if (typeof this !== 'function') return nativeToString.call(this);
        if (fakeNatives.has(this)) return fakeNatives.get(this);
        return nativeToString.call(this);
      }
    };
    var patched = markNative(holder.toString, 'toString', 0);
    Object.defineProperty(Function.prototype, 'toString', {
      value: patched, writable: true, enumerable: false, configurable: true
    });
  }
  function rawGetter(prop, impl) {
    // Brand-checking native-like original getter, built with accessor shorthand and
    // marked so the patched toString still prints native text for it.
    var holder = {};
    Object.defineProperty(holder, prop, {
      get: mkGetter(prop, impl), enumerable: true, configurable: true
    });
    return Object.getOwnPropertyDescriptor(holder, prop).get;
  }
  function defineGetter(obj, prop, getter) {
    Object.defineProperty(obj, prop, {
      get: getter, set: undefined, enumerable: true, configurable: true
    });
  }
  function NativeNavigator() {}
  function NativeScreen() {}
  var navNative = {
    webdriver: function () { return true; },
    platform: function () { return 'Linux x86_64'; },
    hardwareConcurrency: function () { return 4; },
    deviceMemory: function () { return 4; },
    userAgent: function () { return 'native-ua'; }
  };
  Object.keys(navNative).forEach(function (prop) {
    var fn = navNative[prop];
    defineGetter(NativeNavigator.prototype, prop, rawGetter(prop, function () {
      if (!(this instanceof NativeNavigator)) throw new TypeError('Illegal invocation');
      return fn.call(this);
    }));
  });
  var scrNative = {
    width: function () { return 800; }, height: function () { return 600; },
    availWidth: function () { return 800; }, availHeight: function () { return 600; }
  };
  Object.keys(scrNative).forEach(function (prop) {
    var fn = scrNative[prop];
    defineGetter(NativeScreen.prototype, prop, rawGetter(prop, function () {
      if (!(this instanceof NativeScreen)) throw new TypeError('Illegal invocation');
      return fn.call(this);
    }));
  });
  // patchGetters + patchNavigator + patchScreen shapes from templates/script.js.
  function patchGetters(obj, values) {
    Object.keys(values).forEach(function (prop) {
      var orig = Object.getOwnPropertyDescriptor(obj, prop);
      var og = orig && typeof orig.get === 'function' ? orig.get : null;
      var impl = (function (og, fn) {
        return function () {
          if (og) {
            try { og.call(this); } catch (e) { throw new TypeError('Illegal invocation'); }
          }
          return fn();
        };
      })(og, values[prop]);
      defineGetter(obj, prop, mkGetter(prop, impl));
    });
  }
  patchGetters(NativeNavigator.prototype, {
    webdriver: function () { return false; },
    platform: function () { return CFG.platform; },
    hardwareConcurrency: function () { return CFG.hardwareConcurrency; },
    deviceMemory: function () { return CFG.deviceMemory; },
    userAgent: function () { return CFG.userAgent; }
  });
  patchGetters(NativeScreen.prototype, {
    width: function () { return CFG.screenWidth; },
    height: function () { return CFG.screenHeight; },
    availWidth: function () { return CFG.availWidth; },
    availHeight: function () { return CFG.availHeight; }
  });
  installToString();
  globalThis.Navigator = NativeNavigator;
  globalThis.Screen = NativeScreen;
  globalThis.navigator = new NativeNavigator();
  globalThis.screen = new NativeScreen();
}

function makeMain() {
  const ctx = vm.createContext({});
  vm.runInContext('(' + setupMain.toString() + ')(' + JSON.stringify(CFG) + ')', ctx);
  return ctx;
}
function readMain(ctx) {
  const r = vm.runInContext('(' + mainSrc + ')()', ctx);
  // executeScript serializes the result as JSON; mimic that here.
  return JSON.parse(JSON.stringify(r));
}
function clone(o) { return JSON.parse(JSON.stringify(o)); }

function mainCtxWith(snippet) {
  const ctx = makeMain();
  vm.runInContext(snippet, ctx);
  return ctx;
}

// ---- ISOLATED bridge simulator ------------------------------------------------
function runBridge(responder, opts) {
  opts = opts || {};
  let now = 0;
  let seq = 0;
  const timers = new Map();
  const reports = [];
  const verifyCalls = [];
  const rt = {
    lastError: undefined,
    sendMessage(msg, cb) {
      if (msg && msg.type === 'whorl-verify') {
        verifyCalls.push(clone(msg));
        let r;
        try { r = responder(verifyCalls.length, msg); } catch (e) { r = { error: String(e) }; }
        if (r && r.error) rt.lastError = { message: String(r.error) }; else rt.lastError = undefined;
        if (typeof cb === 'function') cb(r ? r.resp : undefined);
      } else if (msg && msg.type === 'whorl-report') {
        reports.push(clone(msg));
        rt.lastError = undefined;
        if (typeof cb === 'function') cb();
      } else if (typeof cb === 'function') { cb(); }
    }
  };
  const sandbox = {
    chrome: { runtime: rt },
    location: { href: opts.href || HREF },
    navigator: opts.pre === undefined ? { webdriver: false } : opts.pre,
    setTimeout(fn, ms) { const id = ++seq; timers.set(id, { at: now + (ms || 0), fn }); return id; },
    clearTimeout(id) { timers.delete(id); },
    Date: { now: () => now },
    isFinite: Number.isFinite,
    document: new Proxy({}, { get() { throw new Error('bridge touched DOM'); } })
  };
  vm.createContext(sandbox);
  vm.runInContext(bridgeSrc, sandbox);
  function advance(ms) {
    const target = now + ms;
    let guard = 0;
    for (;;) {
      let nextId = null, next = null;
      for (const [id, t] of timers) {
        if (t.at <= target && (next === null || t.at < next.at)) { next = t; nextId = id; }
      }
      if (next === null) break;
      timers.delete(nextId);
      now = Math.max(now, next.at);
      next.fn();
      if (++guard > 100000) throw new Error('timer loop');
    }
    now = target;
  }
  return { reports, verifyCalls, timers, advance, rt, now: () => now };
}

const base = readMain(makeMain());
let passed = 0;
function ok(name) { passed++; }

// 1) Our own injection output is accepted end to end with exact report shape.
{
  const r = runBridge(() => ({ resp: { ok: true, value: base } }));
  assert.strictEqual(r.reports.length, 1, 'valid proof must settle exactly once');
  assert.deepStrictEqual(r.reports[0], {
    type: 'whorl-report', ctrl: CTRL, token: TOKEN,
    report: { mainApplied: true, preWebdriver: false, href: HREF, source: 'sw' }
  });
  assert.strictEqual(r.verifyCalls.length, 1);
  assert.strictEqual(r.verifyCalls[0].ns, NS);
  assert.strictEqual(r.timers.size, 0, 'timers must be cleared after settle');
  r.advance(5000);
  assert.strictEqual(r.reports.length, 1, 'settled bridge must not report again');
  assert.strictEqual(r.verifyCalls.length, 1, 'settled bridge must not verify again');
  ok('valid');
}

// 2) Baseline payload sanity: all provenance flags are true / native-shaped.
assert.strictEqual(base.ok, true);
assert.strictEqual(base.webdriver, false);
assert.strictEqual(base.platform, CFG.platform);
assert.strictEqual(base.width, CFG.screenWidth);
assert.strictEqual(base.height, CFG.screenHeight);
assert.strictEqual(base.availWidth, CFG.availWidth);
assert.strictEqual(base.availHeight, CFG.availHeight);
assert.strictEqual(base.hardwareConcurrency, CFG.hardwareConcurrency);
assert.strictEqual(base.deviceMemory, CFG.deviceMemory);
assert.strictEqual(base.userAgent, CFG.userAgent);
assert.strictEqual(base.provenance.navProtoIsCtor, true);
assert.strictEqual(base.provenance.scrProtoIsCtor, true);
assert.deepStrictEqual(Object.keys(base.provenance.builtins),
  ['toString', 'getOwnPropertyDescriptor', 'getPrototypeOf', 'getOwnPropertyNames',
   'hasOwnProperty', 'lookupGetter', 'reflectApply']);
assert.deepStrictEqual(base.provenance.props.map((p) => p.key),
  ['Navigator.webdriver', 'Navigator.platform', 'Navigator.hardwareConcurrency',
   'Navigator.deviceMemory', 'Screen.width', 'Screen.height', 'Screen.availWidth', 'Screen.availHeight']);
for (const p of base.provenance.props) {
  assert.strictEqual(p.desc, true, p.key);
  assert.strictEqual(p.ownValue, false, p.key);
  assert.strictEqual(p.hasGet, true, p.key);
  assert.strictEqual(p.hasSet, false, p.key);
  assert.strictEqual(p.enumerable, true, p.key);
  assert.strictEqual(p.configurable, true, p.key);
  assert.strictEqual(p.length, 0, p.key);
  assert.strictEqual(p.getter.name, 'get ' + p.key.split('.')[1]);
  assert.strictEqual(p.getter.text, 'function ' + p.getter.name + '() { [native code] }');
  assert.deepStrictEqual(p.getter.ownNames, ['length', 'name']);
  assert.strictEqual(p.getter.hasPrototype, false);
  assert.strictEqual(p.getter.protoIsFunctionProto, true);
  assert.strictEqual(p.getter.length, 0);
  assert.strictEqual(p.callMatches, true, p.key);
  assert.strictEqual(p.applyMatches, true, p.key);
  assert.strictEqual(p.lookupGetter, true, p.key);
  assert.strictEqual(p.rejectsWrongReceiver, true, p.key);
  assert.strictEqual(p.noOwnOnInstance, true, p.key);
}
ok('base-shape');

function expectRejected(name, value, opts) {
  const r = runBridge(() => ({ resp: { ok: true, value } }), opts);
  assert.strictEqual(r.reports.length, 0, name + ': must not settle synchronously');
  r.advance(2500);
  assert.strictEqual(r.reports.length, 1, name + ': must eventually report exactly once');
  assert.strictEqual(r.reports[0].report.mainApplied, false, name + ': must report mainApplied=false');
  assert.strictEqual(r.reports[0].report.source, 'sw', name);
  assert(r.verifyCalls.length >= 2, name + ': bridge must retry before giving up');
  assert(r.timers.size === 0, name + ': timers must be cleared');
  ok('rejected:' + name);
}

// 3) Value / EXPECT mismatches (top-level fields).
{
  const cases = [
    ['old-payload-without-provenance', (p) => { delete p.provenance; }],
    ['old-payload-without-avail', (p) => { delete p.availWidth; delete p.availHeight; delete p.provenance; }],
    ['webdriver-true', (p) => { p.webdriver = true; }],
    ['webdriver-string-false', (p) => { p.webdriver = 'false'; }],
    ['platform-mismatch', (p) => { p.platform = 'MacIntel'; }],
    ['width-mismatch', (p) => { p.width = CFG.screenWidth === 1280 ? 1920 : 1280; }],
    ['height-mismatch', (p) => { p.height = CFG.screenHeight === 720 ? 1080 : 720; }],
    ['availWidth-mismatch', (p) => { p.availWidth = CFG.availWidth - 1; }],
    ['availHeight-mismatch', (p) => { p.availHeight = CFG.availHeight + 1; }],
    ['hardwareConcurrency-mismatch', (p) => { p.hardwareConcurrency = CFG.hardwareConcurrency + 4; }],
    ['deviceMemory-mismatch', (p) => { p.deviceMemory = CFG.deviceMemory === 8 ? 4 : 8; }],
    ['userAgent-mismatch', (p) => { p.userAgent = 'curl/8.0'; }],
    ['ok-false', (p) => { p.ok = false; }],
    ['null-payload', (p) => { p.provenance = null; }],
    ['provenance-empty-object', (p) => { p.provenance = {}; }],
    ['provenance-array', (p) => { p.provenance = []; }],
    ['navProtoIsCtor-false', (p) => { p.provenance.navProtoIsCtor = false; }],
    ['scrProtoIsCtor-false', (p) => { p.provenance.scrProtoIsCtor = false; }],
    ['builtin-missing-lookupGetter', (p) => { delete p.provenance.builtins.lookupGetter; }],
    ['builtin-extra-key', (p) => { p.provenance.builtins.apply = p.provenance.builtins.reflectApply; }],
    ['builtin-tostring-name-spoof', (p) => { p.provenance.builtins.toString.name = 'fakeToString'; }],
    ['builtin-tostring-text-spoof', (p) => { p.provenance.builtins.toString.text = 'function toString() { return x; }'; }],
    ['builtin-arity-spoof', (p) => { p.provenance.builtins.getOwnPropertyDescriptor.length = 1; }],
    ['builtin-hasPrototype-spoof', (p) => { p.provenance.builtins.reflectApply.hasPrototype = true; }],
    ['builtin-proto-spoof', (p) => { p.provenance.builtins.getPrototypeOf.protoIsFunctionProto = false; }],
    ['builtin-ownNames-spoof', (p) => { p.provenance.builtins.getOwnPropertyNames.ownNames = ['name', 'length']; }],
    ['builtin-ownNames-extra', (p) => { p.provenance.builtins.hasOwnProperty.ownNames.push('prototype'); }],
    ['props-missing-one', (p) => { p.provenance.props.pop(); }],
    ['props-extra-one', (p) => { p.provenance.props.push(clone(p.provenance.props[0])); }],
    ['props-reordered', (p) => { const t = p.provenance.props[0]; p.provenance.props[0] = p.provenance.props[1]; p.provenance.props[1] = t; }],
    ['props-key-mismatch', (p) => { p.provenance.props[0].key = 'Navigator.platform'; }],
    ['props-null-entry', (p) => { p.provenance.props[3] = null; }]
  ];
  for (const [name, mut] of cases) {
    const p = clone(base);
    mut(p);
    expectRejected(name, p);
  }
}

// 4) Per-property provenance field mutations: every check must be load-bearing.
{
  const mutations = [
    ['desc-false', (r) => { r.desc = false; }],
    ['ownValue-true', (r) => { r.ownValue = true; }],
    ['hasGet-false', (r) => { r.hasGet = false; }],
    ['hasSet-true', (r) => { r.hasSet = true; }],
    ['enumerable-false', (r) => { r.enumerable = false; }],
    ['configurable-false', (r) => { r.configurable = false; }],
    ['getter-null', (r) => { r.getter = null; }],
    ['getter-name-wrong', (r) => { r.getter.name = 'webdriver'; }],
    ['getter-name-empty', (r) => { r.getter.name = ''; }],
    ['getter-text-source', (r) => { r.getter.text = 'function get webdriver() { return false; }'; }],
    ['getter-text-empty', (r) => { r.getter.text = ''; }],
    ['getter-text-native-generic', (r) => { r.getter.text = 'function () { [native code] }'; }],
    ['getter-ownNames-swapped', (r) => { r.getter.ownNames = ['name', 'length']; }],
    ['getter-ownNames-extra', (r) => { r.getter.ownNames.push('prototype'); }],
    ['getter-hasPrototype-true', (r) => { r.getter.hasPrototype = true; }],
    ['getter-proto-false', (r) => { r.getter.protoIsFunctionProto = false; }],
    ['getter-length-nonzero', (r) => { r.getter.length = 1; }],
    ['length-nonzero', (r) => { r.length = 1; }],
    ['callMatches-false', (r) => { r.callMatches = false; }],
    ['applyMatches-false', (r) => { r.applyMatches = false; }],
    ['lookupGetter-false', (r) => { r.lookupGetter = false; }],
    ['rejectsWrongReceiver-false', (r) => { r.rejectsWrongReceiver = false; }],
    ['noOwnOnInstance-false', (r) => { r.noOwnOnInstance = false; }]
  ];
  for (let idx = 0; idx < base.provenance.props.length; idx++) {
    for (const [mname, mut] of mutations) {
      const p = clone(base);
      mut(p.provenance.props[idx]);
      expectRejected('prop' + idx + ':' + mname, p);
    }
  }
}

// 5) Real page-style overrides in the simulated MAIN world, read by whorlReadMain.
{
  const spoofs = [
    ['plain-function-getter', 'Object.defineProperty(Navigator.prototype, "webdriver", { get: function () { return false; }, enumerable: true, configurable: true });'],
    ['arrow-getter', 'Object.defineProperty(Navigator.prototype, "webdriver", { get: () => false, enumerable: true, configurable: true });'],
    ['data-property', 'Object.defineProperty(Navigator.prototype, "webdriver", { value: false, writable: true, enumerable: true, configurable: true });'],
    ['instance-own-property', 'Object.defineProperty(navigator, "webdriver", { value: false, enumerable: true, configurable: true });'],
    ['delete-descriptor', 'delete Navigator.prototype.webdriver;'],
    ['non-enumerable', 'Object.defineProperty(Navigator.prototype, "webdriver", { get: Object.getOwnPropertyDescriptor(Navigator.prototype, "webdriver").get, enumerable: false, configurable: true });'],
    ['setter-present', 'Object.defineProperty(Navigator.prototype, "webdriver", { get: Object.getOwnPropertyDescriptor(Navigator.prototype, "webdriver").get, set: function () {}, enumerable: true, configurable: true });'],
    ['getter-proto-changed', 'Object.setPrototypeOf(Object.getOwnPropertyDescriptor(Navigator.prototype, "webdriver").get, Object.create(Function.prototype));'],
    ['helper-object-gopd-overridden', 'Object.getOwnPropertyDescriptor = function () { return undefined; };'],
    ['helper-prototype-getter-overridden', 'Object.defineProperty(Object.prototype, "__lookupGetter__", { value: function () { return null; }, writable: true, configurable: true });'],
    ['helper-tostring-naive-lie', 'Function.prototype.toString = function () { return "function " + (this && this.name || "") + "() { [native code] }"; };'],
    ['platform-plain-getter', 'Object.defineProperty(Navigator.prototype, "platform", { get: function () { return "Win32"; }, enumerable: true, configurable: true });'],
    ['screen-width-plain-getter', 'Object.defineProperty(Screen.prototype, "width", { get: function () { return ' + CFG.screenWidth + '; }, enumerable: true, configurable: true });']
  ];
  for (const [name, snippet] of spoofs) {
    const ctx = mainCtxWith(snippet);
    let payload;
    try { payload = readMain(ctx); } catch (e) { payload = { ok: false, error: String(e) }; }
    expectRejected('main:' + name, payload);
  }
}

// 6) Retry / timeout / error paths.
{
  // No response ever: retries every 50ms, reports false at 2000ms, never earlier.
  const r = runBridge(() => ({}));
  assert.strictEqual(r.reports.length, 0);
  r.advance(1999);
  assert.strictEqual(r.reports.length, 0, 'must not give up before 2000ms');
  r.advance(10);
  assert.strictEqual(r.reports.length, 1);
  assert.deepStrictEqual(r.reports[0].report, { mainApplied: false, preWebdriver: false, href: HREF, source: 'sw' });
  assert(r.verifyCalls.length >= 30 && r.verifyCalls.length <= 45, 'retry cadence unexpected: ' + r.verifyCalls.length);
  const callsAtTimeout = r.verifyCalls.length;
  r.advance(5000);
  assert.strictEqual(r.reports.length, 1);
  assert.strictEqual(r.verifyCalls.length, callsAtTimeout, 'no verification after timeout');
  ok('timeout-false');
}
{
  // First response loses the receiver (runtime.lastError), second succeeds.
  const r = runBridge((n) => n === 1 ? { error: 'Could not establish connection. Receiving end does not exist.' }
    : { resp: { ok: true, value: base } });
  assert.strictEqual(r.reports.length, 0);
  r.advance(60);
  assert.strictEqual(r.reports.length, 1);
  assert.strictEqual(r.reports[0].report.mainApplied, true);
  assert.strictEqual(r.verifyCalls.length, 2);
  ok('retry-after-lastError');
}
{
  // First response is a rejected spoof, second is valid: no false positive, then true.
  const stale = clone(base);
  stale.provenance.props[0].rejectsWrongReceiver = false;
  const r = runBridge((n) => ({ resp: { ok: true, value: n === 1 ? stale : base } }));
  assert.strictEqual(r.reports.length, 0);
  r.advance(55);
  assert.strictEqual(r.reports.length, 1);
  assert.strictEqual(r.reports[0].report.mainApplied, true);
  assert.strictEqual(r.verifyCalls.length, 2);
  ok('retry-after-invalid-proof');
}
{
  // SW replies ok:false / malformed envelopes: bridge must not report true.
  for (const resp of [{ ok: false, error: 'no-main-result' }, { ok: true }, { ok: true, value: null }, null]) {
    const r = runBridge(() => ({ resp }));
    r.advance(2500);
    assert.strictEqual(r.reports.length, 1);
    assert.strictEqual(r.reports[0].report.mainApplied, false);
  }
  ok('malformed-envelopes');
}
{
  // Original native ISOLATED webdriver value is forwarded verbatim as preWebdriver.
  const r = runBridge(() => ({ resp: { ok: true, value: base } }), { pre: { webdriver: true } });
  assert.strictEqual(r.reports.length, 1);
  assert.strictEqual(r.reports[0].report.mainApplied, true);
  assert.strictEqual(r.reports[0].report.preWebdriver, true);
  ok('pre-webdriver-forwarded');
}

// ---- SW service-worker protocol ----------------------------------------------
function runSw(execImpl) {
  const listeners = [];
  const scripts = [];
  const fetches = [];
  const sandbox = {
    chrome: {
      runtime: { id: 'whorl-ext-id', onMessage: { addListener(fn) { listeners.push(fn); } } },
      scripting: {
        executeScript(opts) {
          scripts.push(opts);
          return execImpl ? execImpl(opts) : Promise.resolve([{ result: null }]);
        }
      }
    },
    fetch(url, init) { fetches.push({ url, init }); return Promise.resolve({ ok: true }); }
  };
  vm.createContext(sandbox);
  vm.runInContext(swSrc, sandbox);
  assert.strictEqual(listeners.length, 1, 'SW must register exactly one onMessage listener');
  return { listener: listeners[0], scripts, fetches };
}
const tick = () => new Promise((resolve) => setImmediate(resolve));

(async () => {
  // Valid sender -> executeScript targets exactly that tab+frame in MAIN world.
  {
    const captured = [];
    const sw = runSw((opts) => {
      // Simulate Chrome: serialize func source and run it in the tab's MAIN world.
      const value = readMain(makeMain());
      captured.push({ opts, value });
      return Promise.resolve([{ result: value }]);
    });
    let resp;
    const ret = sw.listener({ type: 'whorl-verify', ns: NS },
      { id: 'whorl-ext-id', tab: { id: 7 }, frameId: 3 }, (r) => { resp = r; });
    assert.strictEqual(ret, true, 'SW must keep the channel open for async response');
    await tick();
    assert.strictEqual(sw.scripts.length, 1);
    assert.strictEqual(sw.scripts[0].world, 'MAIN');
    assert.strictEqual(sw.scripts[0].target.tabId, 7);
    assert.deepStrictEqual(Array.from(sw.scripts[0].target.frameIds), [3]);
    assert.strictEqual(typeof sw.scripts[0].func, 'function');
    assert.strictEqual(sw.scripts[0].func.name, 'whorlReadMain');
    assert(String(sw.scripts[0].func).includes('out.provenance = {'));
    assert.deepStrictEqual(JSON.parse(JSON.stringify(resp)), { ok: true, value: captured[0].value });
    ok('sw-verify-target');
  }
  // Missing frameId defaults to 0; missing sender tab is rejected synchronously.
  {
    const sw = runSw(() => Promise.resolve([{ result: { ok: true } }]));
    let resp;
    sw.listener({ type: 'whorl-verify' }, { id: 'whorl-ext-id', tab: { id: 9 } }, (r) => { resp = r; });
    await tick();
    assert.deepStrictEqual({ tabId: sw.scripts[0].target.tabId, frameIds: Array.from(sw.scripts[0].target.frameIds) }, { tabId: 9, frameIds: [0] });
    assert.deepStrictEqual(JSON.parse(JSON.stringify(resp)), { ok: true, value: { ok: true } });
    let bad;
    const ret = sw.listener({ type: 'whorl-verify' }, { id: 'whorl-ext-id' }, (r) => { bad = r; });
    assert.strictEqual(ret, undefined);
    assert.deepStrictEqual(JSON.parse(JSON.stringify(bad)), { ok: false, error: 'no-sender-frame' });
    // Foreign extension sender is ignored entirely.
    let foreignCalled = false;
    const ret2 = sw.listener({ type: 'whorl-report', ctrl: CTRL, token: TOKEN, report: { mainApplied: true } },
      { id: 'someone-else' }, () => { foreignCalled = true; });
    assert.strictEqual(ret2, undefined);
    assert.strictEqual(foreignCalled, false);
    assert.strictEqual(sw.fetches.length, 0);
    ok('sw-sender-filters');
  }
  // executeScript failure shapes -> ok:false envelopes.
  {
    for (const [impl, expectError] of [
      [() => Promise.resolve([]), 'no-main-result'],
      [() => Promise.resolve([{}]), 'no-main-result'],
      [() => Promise.reject(new Error('Cannot access a chrome:// URL')), 'Cannot access a chrome:// URL']
    ]) {
      const sw = runSw(impl);
      let resp;
      sw.listener({ type: 'whorl-verify' }, { id: 'whorl-ext-id', tab: { id: 1 }, frameId: 0 }, (r) => { resp = r; });
      await tick();
      assert.strictEqual(resp.ok, false);
      assert.strictEqual(resp.error, expectError);
    }
    ok('sw-exec-errors');
  }
  // whorl-report posts sanitized body to loopback extctl with the session token.
  {
    const sw = runSw();
    let resp;
    const ret = sw.listener({
      type: 'whorl-report', ctrl: CTRL, token: TOKEN,
      report: { mainApplied: true, preWebdriver: false, href: HREF, source: 'bridge', extra: 'drop' }
    }, { id: 'whorl-ext-id' }, (r) => { resp = r; });
    assert.strictEqual(ret, true);
    await tick();
    assert.strictEqual(sw.fetches.length, 1);
    const f = sw.fetches[0];
    assert.strictEqual(f.url, CTRL + '/v1/injection/ready');
    assert.strictEqual(f.init.method, 'POST');
    assert.strictEqual(f.init.headers['Content-Type'], 'application/json');
    assert.strictEqual(f.init.headers['X-Whorl-Session'], TOKEN);
    assert.deepStrictEqual(JSON.parse(f.init.body), {
      mainApplied: true, preWebdriver: false, href: HREF, source: 'sw'
    });
    assert.strictEqual(resp.ok, true);
    ok('sw-report-post');
  }
  // Report sanitization: non-boolean mainApplied -> false, bad preWebdriver -> null.
  {
    const sw = runSw();
    sw.listener({ type: 'whorl-report', ctrl: CTRL, token: TOKEN,
      report: { mainApplied: 'true', preWebdriver: 'false', href: 123 } }, { id: 'whorl-ext-id' }, () => {});
    await tick();
    assert.deepStrictEqual(JSON.parse(sw.fetches[0].init.body), {
      mainApplied: false, preWebdriver: null, href: '', source: 'sw'
    });
    ok('sw-report-sanitize');
  }
  // Bad ctrl endpoints are rejected before any fetch.
  for (const badCtrl of ['https://127.0.0.1:45678', 'http://127.0.0.1:45678/', 'http://127.0.0.1:45678.evil.test',
    'http://localhost:45678', 'http://127.0.0.1:abc', 'http://127.0.0.1:45678\nX-Evil: 1', 42]) {
    const sw = runSw();
    let resp;
    sw.listener({ type: 'whorl-report', ctrl: badCtrl, token: TOKEN, report: { mainApplied: true } },
      { id: 'whorl-ext-id' }, (r) => { resp = r; });
    assert.deepStrictEqual(JSON.parse(JSON.stringify(resp)), { ok: false, error: 'bad-ctrl' }, String(badCtrl));
    assert.strictEqual(sw.fetches.length, 0);
  }
  ok('sw-bad-ctrl');

  console.log('bridge_vm.cjs: PASS (' + passed + ' groups; ' + base.provenance.props.length + ' getters checked)');
})().catch((e) => {
  console.error('bridge_vm.cjs: FAIL', e && e.stack || e);
  process.exit(1);
});
