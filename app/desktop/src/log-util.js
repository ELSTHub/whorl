'use strict';
/**
 * Log redaction helpers. Rule: no plaintext password / token ever reaches a
 * log line, a preload payload, or the renderer.
 */

const SECRET_KEY_RE = /(pass(word)?|pwd|secret|token|api[_-]?key|authorization|cookie|session|credential)/i;
const URL_CRED_RE = /\b([a-z][a-z0-9+.-]*:\/\/)([^/\s:@]+):([^/\s@]+)@/gi;
const BEARER_RE = /\b(Bearer|Basic|Token)\s+[A-Za-z0-9._~+/=-]{6,}/gi;
const USERPASS_RE = /(["']?(?:username|user|login)["']?\s*[:=]\s*["']?)([^"'\s,}]{1,64})(["']?\s*[,}]\s*["']?(?:pass(?:word)?|pwd)["']?\s*[:=]\s*["']?)([^"'\s,}]{1,128})/gi;

function mask(value) {
  if (value === null || value === undefined) return value;
  const s = String(value);
  if (s.length === 0) return s;
  if (s.length <= 2) return '*'.repeat(s.length);
  if (s.length <= 6) return `${s[0]}${'*'.repeat(s.length - 2)}${s[s.length - 1]}`;
  return `${s.slice(0, 2)}${'*'.repeat(Math.min(8, s.length - 4))}${s.slice(-2)}`;
}

function redact(line) {
  if (line === null || line === undefined) return line;
  let s = String(line);
  // scheme://user:pass@host -> scheme://user:***@host
  s = s.replace(URL_CRED_RE, (m, scheme, user) => `${scheme}${user}:***@`);
  // Bearer/Basic tokens
  s = s.replace(BEARER_RE, (m, kind) => `${kind} ***`);
  // user/pass pairs in JSON-ish and query-ish text
  s = s.replace(USERPASS_RE, (m, k1, u, k2) => `${k1}${u}${k2}***`);
  // key=value secrets
  s = s.replace(/([?&](?:password|passwd|pwd|token|apikey|api_key|access_token|secret)=)([^&\s]+)/gi, '$1***');
  s = s.replace(/("(?:password|passwd|pwd|token|apiKey|api_key|secret|authorization)"\s*:\s*")([^"]*)"/gi, '$1***"');
  // bare keys printed by the CLI: `api-key  whorl_<48 hex>` / `api-key: whorl_…`
  // 前缀同时认 whorl_（新）与 whorl_（改名前的旧 key，老机器还在用），
  // 只认新名会让旧 key 明文落进日志。
  // keep the scheme prefix + last 4 so log correlation still works, drop the rest
  s = s.replace(/\b(api[-_ ]?key)(\s*[:=]?\s+)((?:whorl|whorl|nb|sk)_[A-Za-z0-9_-]{8,})/gi,
    (m, label, sep, key) => `${label}${sep}${key.slice(0, 8)}***${key.slice(-4)}`);
  // any remaining bare key literal (e.g. `key=whorl_…`, or a stray echo)
  s = s.replace(/\b(?:e?whorl|whorl|nb|sk)_[A-Za-z0-9]{32,}/g, (k) => `${k.slice(0, 8)}***${k.slice(-4)}`);
  return s;
}

/** Recursively mask secret-looking keys, used before crossing into the renderer. */
function redactObject(obj, depth = 0) {
  if (depth > 6 || obj === null || typeof obj !== 'object') return obj;
  if (Array.isArray(obj)) return obj.map((v) => redactObject(v, depth + 1));
  const out = {};
  for (const [k, v] of Object.entries(obj)) {
    if (SECRET_KEY_RE.test(k)) out[k] = '***';
    else out[k] = redactObject(v, depth + 1);
  }
  return out;
}

module.exports = { redact, redactObject, mask };
