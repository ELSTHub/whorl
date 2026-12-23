/* views/api.js — 视图 7：本机 OpenAPI（API Key / 鉴权 / 端点表 / curl）。 */

import { api, state, seed } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, copyText, confirmDialog, fmtTime, createViewGuard } from '../ui.js';

function endpointsFromOpenApi(spec) {
  if (!spec || typeof spec !== 'object' || !spec.paths || typeof spec.paths !== 'object') return null;
  const rows = [];
  const methods = ['get', 'post', 'put', 'delete', 'patch'];
  for (const [path, ops] of Object.entries(spec.paths)) {
    if (!ops || typeof ops !== 'object') continue;
    for (const m of methods) {
      const op = ops[m];
      if (!op || typeof op !== 'object') continue;
      rows.push({
        method: m.toUpperCase(),
        path,
        desc: op.summary || op.description || op.operationId || ''
      });
    }
  }
  return rows.length ? rows : null;
}

export async function renderApi(root) {
  const isCurrent = createViewGuard(root);
  let key = { value: seed.apiKey.value, createdAt: '', lastUsedAt: null };
  let liveEndpoints = null;
  try { key = await api.getApiKey(); } catch (e) { /* 用种子 */ }
  try { liveEndpoints = endpointsFromOpenApi(await api.openApiSpec()); } catch (e) { /* 回落种子 */ }
  if (!isCurrent()) return;
  const endpoints = liveEndpoints || seed.openApiEndpoints;
  const endpointSource = liveEndpoints ? '实时 /openapi.json' : '离线示例';
  const masked = (v) => v.slice(0, 12) + '••••••••••••' + v.slice(-4);

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">本机 OpenAPI</h1>
          <p class="view__sub">本机 HTTP 服务，内置 Agent 与外部工具据此操作浏览器环境。默认监听 ${esc(state.baseUrl.replace('http://', '').replace('https://', ''))}，仅接受回环地址来源。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="a-doc">${icon('external-link', 16)}<span>查看完整文档</span></button>
        </div>
      </div>

      <div class="panel mb4">
        <div class="panel__head">
          <span class="panel__title">API Key</span>
          <span class="panel__note">泄露后请立即重置，旧 Key 在 5 分钟内失效</span>
          <span class="grow"></span>
          <span class="tag tag--plain">${esc(state.mockMode === 'on' ? '离线演示' : state.degraded ? '回落离线' : '已连接')}</span>
        </div>
        <div class="panel__body">
          <div class="field">
            <label class="field__label" for="a-key">当前密钥</label>
            <div class="field__row">
              <input class="input input--mono" id="a-key" value="${esc(masked(key.value))}" readonly aria-describedby="a-key-help">
              <button class="icon-btn" type="button" id="a-eye" aria-label="显示密钥" aria-pressed="false">${icon('eye', 16)}</button>
              <button class="btn" type="button" id="a-copy">${icon('copy', 16)}<span>复制</span></button>
              <button class="btn" type="button" id="a-reset">${icon('refresh-cw', 16)}<span>重置</span></button>
            </div>
            <div class="field__desc" id="a-key-help">创建于 ${esc(key.createdAt ? fmtTime(key.createdAt) : '—')} · 最近使用 ${esc(key.lastUsedAt ? fmtTime(key.lastUsedAt) : '从未')}</div>
          </div>
          <div class="section-title" style="margin-top:var(--s6)"><span class="section-title__n">02</span><span>鉴权</span></div>
          <div class="code">
            <button class="btn btn--sm copy-btn" type="button" data-copy="auth" aria-label="复制鉴权头">${icon('copy', 16)}<span>复制</span></button>
            <pre><span class="code__prompt">$</span> curl -H <span class="mono">"Authorization: Bearer &lt;api-key&gt;"</span> \\
    ${esc(state.baseUrl)}/windows</pre>
          </div>
        </div>
      </div>

      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">端点</span>
          <span class="panel__note">${endpoints.length} 个（${esc(endpointSource)}）· 除 /health 与 /openapi.json 外全部要求 Bearer 鉴权</span>
        </div>
        <div class="panel__body panel__body--flush">
          <div class="table-wrap" style="max-height:none">
            <table class="table">
              <thead><tr><th style="width:80px">方法</th><th>路径</th><th class="c-hide-sm">说明</th></tr></thead>
              <tbody>
                ${endpoints.map((e) => `
                  <tr>
                    <td><span class="method method--${e.method.toLowerCase()}">${esc(e.method)}</span></td>
                    <td class="endpoint-path">${esc(e.path)}</td>
                    <td class="muted trunc c-hide-sm" style="max-width:520px">${esc(e.desc)}</td>
                  </tr>`).join('')}
              </tbody>
            </table>
          </div>
        </div>
      </div>

      <div class="section-title"><span class="section-title__n">04</span><span>调用示例</span></div>
      <div class="panel"><div class="panel__body">
        <div class="code">
          <button class="btn btn--sm copy-btn" type="button" data-copy="create" aria-label="复制示例">${icon('copy', 16)}<span>复制</span></button>
          <pre><span class="code__cmt"># 创建一个 macOS 环境并立刻启动</span>
<span class="code__prompt">$</span> curl -X POST ${esc(state.baseUrl)}/windows \\
    -H <span class="mono">"Authorization: Bearer &lt;api-key&gt;"</span> \\
    -H <span class="mono">"Content-Type: application/json"</span> \\
    -d <span class="mono">'{"name":"FB-美国-13","osType":"macos","proxyId":"p1"}'</span>

<span class="code__cmt"># 生产默认零 CDP（port=0）；需要调试端口时显式以 --debug-cdp 启动 serve</span>
<span class="code__prompt">$</span> curl -X POST ${esc(state.baseUrl)}/windows/w13/open
<span class="code__cmt">{"pid":20488,"port":0,"headless":true,"injectionMode":"extension"}</span></pre>
        </div>
        <p class="help mt4">所有非 2xx 响应体固定为 <code>{"error":{"code","message"}}</code>，code 与错误作文档一一对应。</p>
      </div></div>
    </div>`;

  const input = root.querySelector('#a-key');
  const eye = root.querySelector('#a-eye');
  let shown = false;
  eye.addEventListener('click', () => {
    shown = !shown;
    input.value = shown ? key.value : masked(key.value);
    eye.setAttribute('aria-pressed', String(shown));
    eye.innerHTML = icon(shown ? 'eye-off' : 'eye', 16);
    eye.setAttribute('aria-label', shown ? '隐藏密钥' : '显示密钥');
  });

  root.querySelector('#a-copy').addEventListener('click', () => copyText(key.value));
  root.querySelector('#a-reset').addEventListener('click', () => {
    confirmDialog({
      title: '重置 API Key',
      desc: '旧 Key 会在 5 分钟内失效，正在使用旧 Key 的脚本需要同步更新。',
      okLabel: '重置', danger: true
    }).then(async (ok) => {
      if (!ok) return;
      key = await api.resetApiKey();
      shown = false;
      input.value = masked(key.value);
      eye.innerHTML = icon('eye', 16);
      toast('API Key 已重置', { desc: '新 Key 已写入本机 credential-vault', type: 'ok' });
    });
  });

  root.querySelector('.panel').addEventListener('click', (e) => {
    const b = e.target.closest('[data-copy]');
    if (!b) return;
    const which = b.dataset.copy;
    const text = which === 'auth'
      ? `curl -H "Authorization: Bearer ${key.value}" ${state.baseUrl}/windows`
      : `curl -X POST ${state.baseUrl}/windows -H "Authorization: Bearer ${key.value}" -H "Content-Type: application/json" -d '{"name":"FB-美国-13","osType":"macos","proxyId":"p1"}'`;
    copyText(text);
  });
}
