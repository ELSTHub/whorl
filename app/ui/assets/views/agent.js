/* views/agent.js — 视图：「Agent 接口」（#36 的本地等价物）。
 *
 * 原版在客户端里接大模型。单机版把「模型能调的那批工具」直接暴露成结构化 HTTP：
 *   GET  /agent/schema    → 8 个动作的 JSON Schema
 *   POST /agent/execute   → {action, params} 统一入口
 *
 * 这个页面就两件事：
 *   1. 把 schema 原样列出来（外部 Agent 抄 description 就能接）；
 *   2. 给一个可点的「试跑」——真发请求、真显示返回，方便验证接口通不通。
 *
 * 不做的事：不假装本机有模型。页头第一句就写清楚。
 */

import { api, state } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, skeletonRows, createViewGuard, formatApiError } from '../ui.js';

export async function renderAgent(root) {
  const isCurrent = createViewGuard(root, '#ag-body');
  let schema = null;
  let last = null;
  let error = null;

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">Agent 接口</h1>
          <p class="view__sub">本机不内置模型。这里把 8 个操作以 JSON Schema 暴露出去，外部 Agent（LLM 或脚本）拿 schema 就能驱动这套环境。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="ag-refresh">${icon('refresh-cw', 16)}<span>重新读取 schema</span></button>
        </div>
      </div>
      <div id="ag-body"><div class="panel panel__body--flush" aria-busy="true">${skeletonRows(4, 4)}</div></div>
      <div id="ag-run" class="mt4"></div>
    </div>`;

  const body = root.querySelector('#ag-body');
  const runHost = root.querySelector('#ag-run');

  async function load() {
    try {
      schema = await api.agentSchema();
      error = null;
    } catch (e) {
      error = e;
      schema = null;
    }
    if (!isCurrent()) return;
    draw();
    drawRunner();
  }

  function draw() {
    if (error) {
      body.innerHTML = `<div class="errorbox" role="alert">
        ${icon('alert-triangle', 20)}
        <div class="grow"><div class="errorbox__title">schema 读取失败</div>
        <div class="errorbox__desc">${esc(String(error.message || error))}</div></div></div>`;
      return;
    }
    const actions = (schema && schema.actions) || [];
    body.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">能力清单</span>
          <span class="panel__note">${actions.length} 个动作 · POST ${esc((schema && schema.transport && schema.transport.endpoint) || '/agent/execute')}</span>
          <span class="grow"></span>
          <span class="tag tag--plain">model.builtin = false</span>
        </div>
        <div class="panel__body">
          <div class="code" style="white-space:pre-wrap">${esc(JSON.stringify((schema && schema.transport) || {}, null, 2))}</div>
        </div>
        <div class="table-wrap" style="max-height:none">
          <table class="table">
            <thead><tr><th>动作</th><th>说明</th><th class="c-hide-md">权限</th><th>副作用</th></tr></thead>
            <tbody>
              ${actions.map((a) => `
                <tr>
                  <td class="mono">${esc(a.name)}</td>
                  <td style="max-width:520px;white-space:normal;line-height:1.5">${esc(a.description)}</td>
                  <td class="mono muted c-hide-md">${esc(a.permission || '（只读）')}</td>
                  <td>${a.sideEffect ? '<span class="tag tag--plain">会改状态</span>' : '<span class="muted">只读</span>'}</td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </div>`;
  }

  function drawRunner() {
    const actions = (schema && schema.actions) || [];
    const sample = actions.find((a) => a.name === 'list_windows');
    runHost.innerHTML = `
      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">试跑</span>
          <span class="panel__note">真发 POST /agent/execute，返回原样显示</span>
        </div>
        <div class="panel__body">
          <div class="row" style="gap:var(--s3);align-items:flex-end;flex-wrap:wrap">
            <div class="field" style="min-width:200px">
              <label class="field__label" for="ag-act">动作</label>
              <select class="input" id="ag-act">
                ${actions.map((a) => `<option value="${esc(a.name)}">${esc(a.name)}</option>`).join('')}
              </select>
            </div>
            <div class="field" style="flex:1;min-width:260px">
              <label class="field__label" for="ag-params">params（JSON）</label>
              <input class="input input--mono" id="ag-params" value="{}" placeholder='{"windowId":"win_xxx"}'>
            </div>
            <button class="btn btn--primary" type="button" id="ag-go">执行</button>
          </div>
          <p class="help">示例：<code>{"status":"running"}</code> 过滤运行中环境；<code>{"windowId":"…"}</code> 读指纹。</p>
        </div>
        <div class="panel__body panel__body--flush">
          <pre class="code" id="ag-out" style="max-height:340px;overflow:auto;white-space:pre-wrap;margin:0">${esc(last ? JSON.stringify(last, null, 2) : '（还没有执行过）')}</pre>
        </div>
      </div>`;

    if (sample) {
      runHost.querySelector('#ag-act').value = sample.name;
    }

    runHost.querySelector('#ag-go').addEventListener('click', async () => {
      const action = runHost.querySelector('#ag-act').value;
      let params = {};
      const raw = runHost.querySelector('#ag-params').value.trim();
      if (raw) {
        try {
          params = JSON.parse(raw);
        } catch (e) {
          toast('params 不是合法 JSON', { desc: String(e.message || e), type: 'error' });
          return;
        }
      }
      const out = runHost.querySelector('#ag-out');
      out.textContent = '执行中…';
      try {
        last = await api.agentExecute(action, params);
        out.textContent = JSON.stringify(last, null, 2);
        toast(last.ok ? `${action} 成功` : `${action} 业务失败`,
          { desc: last.ok ? `${last.elapsedMs} ms` : String(last.error || ''), type: last.ok ? 'ok' : 'error' });
      } catch (e) {
        last = { error: String(e.message || e), status: e.status, code: e.code };
        out.textContent = JSON.stringify(last, null, 2);
        toast(`${action} 请求失败`, { desc: String(e.message || e), type: 'error' });
      }
    });
  }

  root.querySelector('#ag-refresh').addEventListener('click', load);
  await load();

  if (state.mockMode === 'on') {
    toast('离线演示', { desc: 'agent schema 是本地示例，动作执行走 mock', type: 'info', ms: 3000 });
  }
}
