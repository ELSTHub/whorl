'use strict';
/**
 * Unit checks for the proxy 407 bridge and the log redaction layer.
 * No Electron needed - ProxyAuthBridge takes an injected fetchProxies().
 *
 * Run: node tools/test-proxy-auth.js
 */

const assert = require('node:assert');
const { ProxyAuthBridge, parseProxyUrl, normalizeHostPort, MAX_FAILURES } = require('../src/proxy-auth');
const { redact, mask } = require('../src/log-util');

let pass = 0;
let fail = 0;
const results = [];

function check(name, fn) {
  try {
    fn();
    pass += 1;
    results.push(`  ok   ${name}`);
  } catch (e) {
    fail += 1;
    results.push(`  FAIL ${name}\n       ${e.message}`);
  }
}

async function acheck(name, fn) {
  try {
    await fn();
    pass += 1;
    results.push(`  ok   ${name}`);
  } catch (e) {
    fail += 1;
    results.push(`  FAIL ${name}\n       ${e.message}`);
  }
}

(async () => {
  // ---------------------------------------------------------------- parsing --
  check('parseProxyUrl full http form', () => {
    const p = parseProxyUrl('http://user1:pass1@10.0.0.11:8080');
    assert.strictEqual(p.key, '10.0.0.11:8080');
    assert.strictEqual(p.username, 'user1');
    assert.strictEqual(p.password, 'pass1');
  });

  check('parseProxyUrl socks5 without creds', () => {
    const p = parseProxyUrl('socks5://10.0.0.12:1080');
    assert.strictEqual(p.key, '10.0.0.12:1080');
    assert.strictEqual(p.username, '');
  });

  check('parseProxyUrl percent-encoded password', () => {
    const p = parseProxyUrl('http://u%40x:p%3A%2Fss@192.0.2.4:3128');
    assert.strictEqual(p.username, 'u@x');
    assert.strictEqual(p.password, 'p:/ss');
  });

  check('normalizeHostPort strips scheme/path/userinfo', () => {
    assert.strictEqual(normalizeHostPort('http://a:b@1.2.3.4:8080/x?y=1'), '1.2.3.4:8080');
    assert.strictEqual(normalizeHostPort('1.2.3.4:8080'), '1.2.3.4:8080');
    assert.strictEqual(normalizeHostPort('[::1]:8080'), '::1:8080');
  });

  // -------------------------------------------------------------- redaction --
  check('redact masks url credentials', () => {
    assert.strictEqual(redact('http://alice:s3cret@10.0.0.11:8080'), 'http://alice:***@10.0.0.11:8080');
  });

  check('redact masks bearer tokens', () => {
    const out = redact('Authorization: Bearer abcdef123456789');
    assert.ok(!out.includes('abcdef123456789'), out);
    assert.ok(out.includes('Bearer ***'), out);
  });

  check('redact masks json password fields', () => {
    const out = redact('{"username":"bob","password":"hunter2","token":"xyz123456789"}');
    assert.ok(!out.includes('hunter2'), out);
    assert.ok(!out.includes('xyz123456789'), out);
  });

  check('redact masks query secrets', () => {
    const out = redact('GET /x?api_key=ZzZz9&token=q1w2e3');
    assert.ok(!out.includes('ZzZz9'), out);
    assert.ok(!out.includes('q1w2e3'), out);
  });

  check('mask keeps short strings obscure', () => {
    assert.strictEqual(mask('abcdefghij'), 'ab******ij');
    assert.strictEqual(mask('ab'), '**');
  });

  // ------------------------------------------------------------ bridge core --
  const proxies = [
    { url: 'http://user1:pass1@10.0.0.11:8080', country: 'US' },
    { url: 'socks5://10.0.0.12:1080', country: 'JP' },
    { host: '10.0.0.13', port: 3128, username: 'user3', password: 'pass3' },
  ];
  let calls = 0;
  const bridge = new ProxyAuthBridge({
    fetchProxies: async () => { calls += 1; return { proxies }; },
    log: () => {},
  });

  await acheck('refresh indexes only credentialed proxies', async () => {
    const cache = await bridge.refresh();
    assert.strictEqual(cache.size, 2, `expected 2 credentialed entries, got ${cache.size}`);
    assert.ok(cache.has('10.0.0.11:8080'));
    assert.ok(cache.has('10.0.0.13:3128'));
    assert.ok(!cache.has('10.0.0.12:1080'), 'unauthenticated socks entry should not be cached');
  });

  await acheck('handle answers a proxy 407 from authInfo host:port', async () => {
    const r = await bridge.handle({ authInfo: { isProxy: true, host: '10.0.0.11', port: 8080, scheme: 'basic' } });
    assert.strictEqual(r.handled, true);
    assert.strictEqual(r.username, 'user1');
    assert.strictEqual(r.password, 'pass1');
  });

  await acheck('handle ignores non-proxy challenges', async () => {
    const r = await bridge.handle({ authInfo: { isProxy: false, host: 'site.example', port: 443 } });
    assert.strictEqual(r.handled, false);
    assert.strictEqual(r.reason, 'not-proxy');
  });

  await acheck('handle returns no-credential for unknown host', async () => {
    const r = await bridge.handle({ authInfo: { isProxy: true, host: '9.9.9.9', port: 8080 } });
    assert.strictEqual(r.handled, false);
    assert.strictEqual(r.reason, 'no-credential');
  });

  await acheck('TTL: a second lookup inside 5min does not refetch', async () => {
    const before = calls;
    await bridge.lookup('10.0.0.11:8080');
    assert.strictEqual(calls, before, 'should reuse cache inside TTL');
  });

  await acheck(`retry cap: after ${MAX_FAILURES} answers the bridge stops answering that host`, async () => {
    const b = new ProxyAuthBridge({ fetchProxies: async () => ({ proxies }), log: () => {} });
    await b.refresh();
    const target = { authInfo: { isProxy: true, host: '10.0.0.13', port: 3128 } };
    for (let i = 0; i < MAX_FAILURES; i++) await b.handle(target);   // repeated 407 => creds wrong
    const blocked = await b.handle(target);
    assert.strictEqual(blocked.handled, false);
    assert.strictEqual(blocked.reason, 'retry-cap');
  });

  await acheck('refresh failure keeps the stale cache', async () => {
    let n = 0;
    const b = new ProxyAuthBridge({
      fetchProxies: async () => { n += 1; if (n === 1) return { proxies }; throw new Error('ECONNREFUSED'); },
      log: () => {},
    });
    await b.refresh();
    assert.strictEqual(b.cache.size, 2);
    await b.refresh();                        // fails
    assert.strictEqual(b.cache.size, 2, 'stale entries must survive a failed refresh');
  });

  await acheck('logging never contains a plaintext password', async () => {
    const lines = [];
    const b = new ProxyAuthBridge({
      fetchProxies: async () => ({ proxies: [{ url: 'http://leak:SuperSecret9@10.0.0.99:8080' }] }),
      log: (l) => lines.push(l),
    });
    await b.refresh();
    await b.handle({ authInfo: { isProxy: true, host: '10.0.0.99', port: 8080 } });
    const joined = lines.join('\n');
    assert.ok(!joined.includes('SuperSecret9'), `password leaked in logs:\n${joined}`);
    assert.ok(joined.includes('le***99') || joined.includes('***'), joined);
  });

  console.log(results.join('\n'));
  console.log(`\n${pass} passed, ${fail} failed`);
  process.exit(fail === 0 ? 0 : 1);
})();
