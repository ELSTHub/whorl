/* parse-proxy.ts — 代理批量导入解析器。 */

export type ProxyProtocol = 'http' | 'https' | 'socks5' | 'socks4';

export interface ParsedProxyValue {
  lineNo: number;
  protocol: ProxyProtocol;
  host: string;
  port: number;
  account: string;
  password: string;
  remark: string;
  raw: string;
}

export interface ParseProxyLineOk {
  ok: true;
  lineNo: number;
  value: ParsedProxyValue;
}

export interface ParseProxyLineFail {
  ok: false;
  lineNo: number;
  blank?: boolean;
  reason: string;
  raw?: string;
}

export type ParseProxyLineResult = ParseProxyLineOk | ParseProxyLineFail;

export interface ParseProxyTextResult {
  ok: ParsedProxyValue[];
  failed: Array<{ lineNo: number; reason: string; raw: string }>;
  total: number;
}

const PROTO_RE = /^(https?|socks5h?|socks4a?):\/\//i;
const ALLOWED = new Set<ProxyProtocol>(['http', 'https', 'socks5', 'socks4']);

function normalizeProto(p: string): ProxyProtocol {
  const v = p.toLowerCase();
  if (v.startsWith('socks5')) return 'socks5';
  if (v.startsWith('socks4')) return 'socks4';
  if (v === 'https') return 'https';
  return 'http';
}

export function parseProxyLine(raw: unknown, lineNo = 1): ParseProxyLineResult {
  const original = String(raw || '');
  const line = original.trim();
  if (!line) return { ok: false, lineNo, blank: true, reason: '空行' };
  if (line.startsWith('#') || line.startsWith('//')) return { ok: false, lineNo, blank: true, reason: '注释' };

  const m = PROTO_RE.exec(line);
  if (!m) return { ok: false, lineNo, reason: '缺少协议前缀（http / https / socks5）', raw: original };
  const protocol = normalizeProto(m[1]);
  if (!ALLOWED.has(protocol)) return { ok: false, lineNo, reason: `不支持的协议 ${m[1]}`, raw: original };

  const rest = line.slice(m[0].length);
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
    if (colon === -1) account = decodeURIComponent(cred);
    else {
      account = decodeURIComponent(cred.slice(0, colon));
      password = decodeURIComponent(cred.slice(colon + 1));
    }
    if (!account) return { ok: false, lineNo, reason: '账号为空', raw: original };
  }

  const hp = /^(\[[0-9a-fA-F:]+\]|[^:\s]+):(\d{1,5})$/.exec(hostPort);
  if (!hp) return { ok: false, lineNo, reason: '主机或端口格式不正确，应为 host:port', raw: original };
  const host = hp[1].replace(/^\[|\]$/g, '');
  const port = Number(hp[2]);
  if (!(port >= 1 && port <= 65535)) return { ok: false, lineNo, reason: `端口 ${hp[2]} 超出 1–65535`, raw: original };
  if (!/^[a-zA-Z0-9.-]+$/.test(host) && !/^[0-9a-fA-F:]+$/.test(host)) {
    return { ok: false, lineNo, reason: '主机含非法字符', raw: original };
  }

  const cred = account ? `${account}${password ? ':' + password : ''}@` : '';
  return {
    ok: true,
    lineNo,
    value: {
      lineNo, protocol, host, port, account, password,
      remark: remark || '',
      raw: `${protocol}://${cred}${host}:${port}${remark ? ' ' + remark : ''}`
    }
  };
}

export function parseProxyText(text: unknown): ParseProxyTextResult {
  const lines = String(text || '').split(/\r?\n/);
  const ok: ParsedProxyValue[] = [];
  const failed: Array<{ lineNo: number; reason: string; raw: string }> = [];
  lines.forEach((l, i) => {
    if (!l.trim()) return;
    const r = parseProxyLine(l, i + 1);
    if (r.ok) ok.push(r.value);
    else if (!r.blank) failed.push({ lineNo: r.lineNo, reason: r.reason, raw: r.raw || l });
  });
  return { ok, failed, total: lines.filter((l) => l.trim()).length };
}
