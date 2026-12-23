/**
 * 06-proxy.js — 每 profile 独立代理 + 运行时切换（可 node 运行）
 *
 * 三层方案，按「能不能中途换」区分：
 *
 *   L1 启动参数 --proxy-server  （最简单，**不能**中途换，换了要重启 browser）
 *      http://user:pass@host:port  —— Chromium **不支持** in-URL 认证！
 *      认证必须靠 CDP 的 Fetch 域拦截 407 再补 Authorization。
 *      socks5://host:port 同理。
 *
 *   L2 CDP: Network.setExtraHTTPHeaders（不解决代理认证，只加头）
 *   L3 Playwright: browser.newContext({ proxy }) / context.setProxy? ——
 *      Chromium 下 Playwright 的 proxy 也是走 --proxy-server，只支持启动时指定。
 *      真正「运行时切换」只有一条路：重启 browser 或用 PAC。
 *
 *   PAC: --proxy-pac-url=file:///path/proxy.pac  —— PAC 脚本可以动态读本地文件/HTTP，
 *        所以改 PAC 内容 = 换代理，**但 Chromium 会缓存 PAC 结果**，要配合
 *        --proxy-pac-url 指向一个 302 的短 TTL 地址或重启。
 *
 * 结论（写进文档的实话）：
 *   - 每个 profile 独立代理 => 一个 profile 一个 browser 进程，--proxy-server 就够
 *   - 运行中切换代理 => 必须销毁 context 重建，或整进程重启；没有零成本方案
 *
 * 认证方案（关键，很多项目在这里翻车）：
 *   app.on('login') 在 Electron 里可拦；纯 Chromium+CDP 用 Fetch.enable + 407 补头。
 */
'use strict';

const { execFileSync } = require('child_process');

/** 组装 --proxy-server 参数 */
function proxyArg(proxy) {
  if (!proxy) return null;
  const { type = 'http', host, port } = proxy;
  if (!host || !port) throw new Error('proxy.host / proxy.port required');
  if (type === 'socks5' || type === 'socks4') return `socks5://${host}:${port}`;
  return `http://${host}:${port}`;
}

/** 生成 PAC 脚本内容：按 host 规则分流，default 走 proxy */
function buildPac(proxy, directHosts = []) {
  const p = proxyArg(proxy);
  return `function FindProxyForURL(url, host) {
  var direct = ${JSON.stringify(directHosts)};
  for (var i = 0; i < direct.length; i++) {
    if (host === direct[i] || dnsDomainIs(host, '.' + direct[i])) return 'DIRECT';
  }
  if (isPlainHostName(host) || isInNet(host, '127.0.0.0', '255.0.0.0')) return 'DIRECT';
  return 'PROXY ${p.replace(/^https?:\/\//, '')}; DIRECT';
}`;
}

/**
 * CDP 层：代理认证 + 运行时 per-context 代理
 * 用 playwright-core 的 CDP session 演示 407 补 Authorization
 */
async function attachProxyAuth(cdpSession, username, password) {
  const token = Buffer.from(`${username}:${password}`).toString('base64');
  await cdpSession.send('Fetch.enable', {
    handleAuthRequests: true,
    patterns: [{ urlPattern: '*' }],
  });
  cdpSession.on('Fetch.authRequired', async (ev) => {
    await cdpSession.send('Fetch.continueWithAuth', {
      requestId: ev.requestId,
      authChallengeResponse: { response: 'ProvideCredentials', username, password },
    }).catch(() => {});
  });
  cdpSession.on('Fetch.requestPaused', async (ev) => {
    await cdpSession.send('Fetch.continueRequest', { requestId: ev.requestId }).catch(() => {});
  });
  return token;
}

module.exports = { proxyArg, buildPac, attachProxyAuth };

if (require.main === module) {
  console.log('--proxy-server=' + proxyArg({ type: 'socks5', host: '10.0.0.5', port: 1080 }));
  console.log('--proxy-server=' + proxyArg({ type: 'http', host: '10.0.0.6', port: 8080 }));
  console.log('\n--- PAC ---\n' + buildPac({ type: 'http', host: '10.0.0.6', port: 8080 }, ['localhost', 'internal.corp']));
}
