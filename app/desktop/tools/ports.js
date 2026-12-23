'use strict';
/**
 * Pick free TCP ports for the harness (CDP + control). Ports are checked by
 * binding, so a port already taken by another process -- e.g. the vendor
 * Chromium another agent left on 9333 -- is skipped instead of silently
 * connecting us to the wrong browser.
 */

const net = require('node:net');

function isFree(port, host = '127.0.0.1') {
  return new Promise((resolve) => {
    const srv = net.createServer();
    srv.once('error', () => resolve(false));
    srv.once('listening', () => srv.close(() => resolve(true)));
    srv.listen(port, host);
  });
}

async function findFreePort(start, tries = 40) {
  for (let p = start; p < start + tries; p++) {
    // eslint-disable-next-line no-await-in-loop
    if (await isFree(p)) return p;
  }
  throw new Error(`no free port in ${start}..${start + tries}`);
}

async function findFreePair(start, gap = 1) {
  const a = await findFreePort(start);
  const b = await findFreePort(a + gap);
  return [a, b];
}

module.exports = { isFree, findFreePort, findFreePair };
