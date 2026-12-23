'use strict';
/**
 * Localhost control channel - TEST/TOOLING HOOK ONLY.
 *
 * Enabled when WHORL_CONTROL_PORT is set (the e2e harness sets it). Binds to
 * 127.0.0.1 only, speaks a handful of JSON POST commands, and is never enabled
 * in a normal `npm start` run.
 *
 * Why it exists: Electron's browser-level CDP endpoint rejects
 * `Target.createTarget` ("Not supported"), so an out-of-process harness cannot
 * open new windows by itself. Everything that does not need a new window is
 * driven over CDP directly; this server covers window creation/closing.
 */

const http = require('node:http');

const MAX_BODY = 64 * 1024;

function createControlServer({ port, host = '127.0.0.1', log = () => {}, handlers = {} }) {
  const readBody = (req) => new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on('data', (c) => {
      size += c.length;
      if (size > MAX_BODY) { reject(new Error('body too large')); req.destroy(); return; }
      chunks.push(c);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, `http://${host}:${port}`);
    const json = (code, obj) => {
      res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' });
      res.end(JSON.stringify(obj));
    };
    if (req.method === 'GET' && url.pathname === '/ping') return json(200, { ok: true, pid: process.pid });
    const handler = handlers[url.pathname];
    if (!handler) return json(404, { ok: false, error: `no handler for ${url.pathname}` });
    try {
      const raw = req.method === 'POST' ? await readBody(req) : '{}';
      let body;
      try { body = JSON.parse(raw || '{}'); } catch { return json(400, { ok: false, error: 'bad json' }); }
      const out = await handler(body, url);
      return json(200, { ok: true, data: out });
    } catch (e) {
      log(`control: ${url.pathname} failed: ${e.message}`);
      return json(500, { ok: false, error: e.message });
    }
  });

  server.listen(port, host, () => log(`control server on http://${host}:${port} (test hook; WHORL_CONTROL_PORT)`));
  server.on('error', (e) => log(`control server failed to bind :${port}: ${e.message}`));
  return server;
}

module.exports = { createControlServer };
