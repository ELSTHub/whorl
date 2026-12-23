/* parse-proxy.js — 代理批量导入解析器（纯函数，可单测）。
   模板：<协议>://[账号:密码@]主机:端口 备注
   备注允许含空格；端口后必须有空白或行尾；支持 # 注释行与空行跳过。 */

const PROTO_RE = /^(https?|socks5h?|socks4a?):\/\//i;
const ALLOWED = new Set(['http', 'https', 'socks5', 'socks4']);

function normalizeProto(p) {
  const v = p.toLowerCase();
  if (v.startsWith('socks5')) return 'socks5';
  if (v.startsWith('socks4')) return 'socks4';
  if (v === 'https') return 'https';
  return 'http';
}

export function parseProxyLine(raw, lineNo = 1) {
  const original = String(raw || '');
  const line = original.trim();
  if (!line) return { ok: false, lineNo, blank: true, reason: '空行' };
  if (line.startsWith('#') || line.startsWith('//')) return { ok: false, lineNo, blank: true, reason: '注释' };

  const m = PROTO_RE.exec(line);
  if (!m) {
    return { ok: false, lineNo, reason: '缺少协议前缀（http / https / socks5）', raw: original };
  }
  const protocol = normalizeProto(m[1]);
  if (!ALLOWED.has(protocol)) {
    return { ok: false, lineNo, reason: `不支持的协议 ${m[1]}`, raw: original };
  }

  const rest = line.slice(m[0].length);
  /* 先切出「地址段」与「备注」：地址段到第一个空白为止 */
  const spaceAt = rest.search(/\s/);
  const addr = spaceAt === -1 ? rest : rest.slice(0, spaceAt);
  const remark = spaceAt === -1 ? '' : rest.slice(spaceAt).trim();

  if (!addr) return { ok: false, lineNo, reason: '缺少主机与端口', raw: original };

  let account = '';
  let password = '';
  let hostPort = addr;
  const at = addr.lastIndexOf('@');
  if (at !== -1) {
    const cred = addr.slice(0, at);
    hostPort = addr.slice(at + 1);
    const colon = cred.indexOf(':');
    if (colon === -1) {
      account = decodeURIComponent(cred);
    } else {
      account = decodeURIComponent(cred.slice(0, colon));
      password = decodeURIComponent(cred.slice(colon + 1));
    }
    if (!account) return { ok: false, lineNo, reason: '账号为空', raw: original };
  }

  const hp = /^(\[[0-9a-fA-F:]+\]|[^:\s]+):(\d{1,5})$/.exec(hostPort);
  if (!hp) return { ok: false, lineNo, reason: '主机或端口格式不正确，应为 host:port', raw: original };

  const host = hp[1].replace(/^\[|\]$/g, '');
  const port = Number(hp[2]);
  if (!(port >= 1 && port <= 65535)) {
    return { ok: false, lineNo, reason: `端口 ${hp[2]} 超出 1–65535`, raw: original };
  }
  if (!/^[a-zA-Z0-9.-]+$/.test(host) && !/^[0-9a-fA-F:]+$/.test(host)) {
    return { ok: false, lineNo, reason: '主机含非法字符', raw: original };
  }

  const cred = account ? `${account}${password ? ':' + password : ''}@` : '';
  return {
    ok: true,
    lineNo,
    value: {
      lineNo,
      protocol,
      host,
      port,
      account,
      password,
      remark: remark || '',
      raw: `${protocol}://${cred}${host}:${port}${remark ? ' ' + remark : ''}`
    }
  };
}

export function parseProxyText(text) {
  const lines = String(text || '').split(/\r?\n/);
  const ok = [];
  const failed = [];
  lines.forEach((l, i) => {
    if (!l.trim()) return;
    const r = parseProxyLine(l, i + 1);
    if (r.ok) ok.push(r.value);
    else if (!r.blank) failed.push({ lineNo: r.lineNo, reason: r.reason, raw: r.raw || l });
  });
  return { ok, failed, total: lines.filter((l) => l.trim()).length };
}
