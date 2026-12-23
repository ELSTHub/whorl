/* views/proxies.js — 视图 3：代理中心。统计卡 + 列表 + 添加 / 批量导入 / 批量检测 / 续费。 */

import { api } from '../api.js';
import { icon } from '../icons.js';
import {
  esc, toast, confirmDialog, openModal, fmtLatency, protoText, skeletonRows,
  emptyState, errorBox, sleep
} from '../ui.js';
import { parseProxyText, parseProxyLine } from '../parse-proxy.js';

const SAMPLE = [
  'http://user_01:pa55word@198.51.100.22:8000 示例-美国西岸',
  'socks5://de_user:pw88@198.51.100.117:1080 示例-德国法兰克福',
  'socks5://uk_user:uk_pass@203.0.113.9:1080 示例-英国伦敦',
  'https://sg_user:sgpw@203.0.113.43:3128 示例-新加坡',
  'http://jp_user:jppw@192.0.2.204:9000 示例-日本东京'
].join('\n');

let proxiesViewGeneration = 0;

export async function renderProxies(root) {
  const generation = ++proxiesViewGeneration;
  const isCurrent = () => generation === proxiesViewGeneration && root.querySelector('#p-body') !== null;
  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">代理中心</h1>
          <p class="view__sub">代理出口决定了环境的 IP 归属地与时区一致性；检测结果每 30 分钟自动刷新一次。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="p-import">${icon('upload', 16)}<span>导入代理</span></button>
          <button class="btn" type="button" id="p-renew">${icon('refresh-cw', 16)}<span>续费代理</span></button>
          <button class="btn btn--primary" type="button" id="p-add">${icon('plus', 16)}<span>添加代理</span></button>
        </div>
      </div>
      <div id="p-stats"></div>
      <div id="p-body"></div>
    </div>`;

  let rows = [];
  let checking = false;

  async function load() {
    const host = root.querySelector('#p-body');
    if (!host || !isCurrent()) return;
    host.innerHTML = `<div class="panel panel__body--flush" aria-busy="true">${skeletonRows(5, 8)}</div>`;
    try {
      rows = await api.listProxies();
      if (!host.isConnected || !isCurrent()) return;
      render();
    } catch (e) {
      if (!host.isConnected || !isCurrent()) return;
      host.innerHTML = '';
      host.appendChild(errorBox({
        title: '代理列表加载失败',
        desc: '本机 OpenAPI 服务无响应，且离线数据不可读。',
        code: String(e.message || e),
        actionLabel: '重试',
        onAction: load
      }));
    }
  }

  function render() {
    if (!isCurrent()) return;
    const stats = root.querySelector('#p-stats');
    const host = root.querySelector('#p-body');
    if (!stats || !host) return;
    const okList = rows.filter((p) => p.status === 'ok');
    const errList = rows.filter((p) => p.status === 'error');
    const unknown = rows.filter((p) => p.status !== 'ok' && p.status !== 'error');
    const avg = okList.length ? Math.round(okList.reduce((s, p) => s + p.latency, 0) / okList.length) : 0;

    stats.innerHTML = `
      <div class="stats">
        <div class="stat">
          <span class="stat__k">代理总数</span>
          <span class="stat__v">${rows.length}</span>
          <span class="stat__u">含 ${rows.filter((p) => p.renewable).length} 条长效渠道</span>
          <span class="stat__bar"><i style="width:100%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">可用</span>
          <span class="stat__v">${okList.length}</span>
          <span class="stat__u">占 ${rows.length ? Math.round((okList.length / rows.length) * 100) : 0}%</span>
          <span class="stat__bar"><i style="width:${rows.length ? (okList.length / rows.length) * 100 : 0}%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">异常</span>
          <span class="stat__v ${errList.length ? 'stat__v--accent' : ''}">${errList.length}</span>
          <span class="stat__u">${unknown.length ? `${unknown.length} 条未检测` : '全部已检测'}</span>
          <span class="stat__bar"><i style="width:${rows.length ? (errList.length / rows.length) * 100 : 0}%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">平均延迟</span>
          <span class="stat__v">${avg || '—'}${avg ? '<span class="stat__u">ms</span>' : ''}</span>
          <span class="stat__u">${okList.length ? '按可用代理计算' : '暂无可用样本'}</span>
          <span class="stat__bar"><i style="width:${Math.min(100, avg / 6)}%"></i></span>
        </div>
      </div>`;

    host.innerHTML = '';
    if (!rows.length) {
      host.appendChild(emptyState({
        iconName: 'network', num: '00', title: '还没有代理',
        desc: '添加单条代理，或把服务商给的代理列表整段粘进来批量导入。',
        actionLabel: '导入代理',
        onAction: () => openImport(load)
      }));
      return;
    }

    const panel = document.createElement('div');
    panel.className = 'panel panel__body--flush';
    panel.innerHTML = `
      <div class="panel__head">
        <span class="panel__title">代理列表</span>
        <span class="panel__note">${rows.length} 条 · 出口信息来自上一次检测</span>
        <span class="grow"></span>
        <button class="btn btn--sm" type="button" id="p-check-all">${icon('activity', 16)}<span>批量检测</span></button>
      </div>
      <div class="progress progress--idle" id="p-prog" hidden><i style="width:0%"></i></div>
      <div class="table-wrap">
        <table class="table">
          <thead><tr>
            <th>协议</th><th>地址</th><th class="c-hide-sm">账号</th><th class="c-hide-sm">备注</th>
            <th class="c-hide-sm">出口 IP</th><th class="c-hide-sm">归属地</th><th class="c-hide-md">时区</th>
            <th class="num c-hide-sm">延迟</th><th class="c-status">状态</th><th class="c-actions c-hide-sm">操作</th>
          </tr></thead>
          <tbody>
            ${rows.map((p) => `
              <tr data-pid="${p.id}">
                <td><span class="tag tag--plain">${esc(protoText[p.protocol] || p.protocol)}</span></td>
                <td class="mono">${esc(p.host)}:${p.port}<span class="c-show-sm cell-sub" style="display:block">${esc((p.exitIp || "") + (p.country ? " · " + p.country : ""))}</span></td>
                <td class="mono muted c-hide-sm">${esc(p.account || "—")}</td>
                <td class="trunc c-hide-sm" style="max-width:180px">${esc(p.remark || "—")}</td>
                <td class="mono c-hide-sm" data-cell="exit">${p.exitIp ? `${esc(p.exitIp)}` : '—'}</td>
                <td data-cell="geo" class="c-hide-sm">${p.country ? `<span class="row row--tight" style="gap:var(--s1)"><span class="flag">${esc(p.flag)}</span><span>${esc(p.country)} · ${esc(p.city || p.region)}</span></span>` : '<span class="muted">未检测</span>'}</td>
                <td class="mono c-hide-md muted" data-cell="tz" style="font-size:var(--text-micro)">${esc(p.timezone || '—')}</td>
                <td class="num mono c-hide-sm" data-cell="lat">${esc(fmtLatency(p.latency))}</td>
                <td class="c-status" data-cell="st">
                  <span class="status-cell ${p.status === 'ok' ? 'status-cell--running' : ''}">
                    <span class="dot dot--${p.status === 'ok' ? 'running' : p.status === 'error' ? 'error' : 'unknown'}"></span>
                    <span class="status-cell__t">${p.status === 'ok' ? '可用' : p.status === 'error' ? '异常' : '未检测'}</span>
                  </span>
                </td>
                <td class="c-actions c-hide-sm">
                  <span class="row-actions">
                    <button class="icon-btn icon-btn--sm" type="button" data-pact="check" data-pid="${p.id}" aria-label="检测 ${esc(p.host)}">${icon('activity', 16)}</button>
                    <button class="icon-btn icon-btn--sm" type="button" data-pact="edit" data-pid="${p.id}" aria-label="编辑 ${esc(p.host)}">${icon('pencil', 16)}</button>
                    <button class="icon-btn icon-btn--sm" type="button" data-pact="del" data-pid="${p.id}" aria-label="删除 ${esc(p.host)}">${icon('trash', 16)}</button>
                  </span>
                </td>
              </tr>`).join('')}
          </tbody>
        </table>
      </div>`;
    host.appendChild(panel);

    panel.addEventListener('click', async (e) => {
      const b = e.target.closest('[data-pact]');
      if (b) {
        const id = b.dataset.pid;
        const p = rows.find((x) => x.id === id);
        if (b.dataset.pact === 'check') { await checkOne(id); return; }
        if (b.dataset.pact === 'edit') { openAdd(p, load); return; }
        if (b.dataset.pact === 'del') {
          confirmDialog({
            title: '删除代理',
            desc: `将删除 ${p.host}:${p.port}。绑定该代理的 ${rows.filter((x) => x.id === id).length} 个环境会退化为直连。`,
            okLabel: '删除', danger: true
          }).then(async (ok) => {
            if (!ok) return;
            await api.deleteProxy(id);
            if (!isCurrent()) return;
            toast('代理已删除', { desc: p.host, type: 'ok' });
            load();
          });
        }
        return;
      }
      if (e.target.closest('#p-check-all')) checkAll();
    });

    root.querySelector('#p-add').onclick = () => openAdd(null, load);
    root.querySelector('#p-import').onclick = () => openImport(load);
    root.querySelector('#p-renew').onclick = () => openRenew(rows, load);
  }

  async function checkOne(id) {
    const tr = root.querySelector(`tr[data-pid="${id}"]`);
    const cell = tr && tr.querySelector('[data-cell="st"]');
    if (cell) cell.innerHTML = '<span class="btn__spinner" style="color:var(--muted)"></span>';
    try {
      const p = await api.checkProxy(id);
      if (!tr || !tr.isConnected || !isCurrent()) return;
      const i = rows.findIndex((x) => x.id === id);
      if (i >= 0) rows[i] = p;
      tr.querySelector('[data-cell="exit"]').textContent = p.exitIp || '—';
      tr.querySelector('[data-cell="geo"]').innerHTML = p.country
        ? `<span class="row row--tight" style="gap:var(--s1)"><span class="flag">${esc(p.flag)}</span><span>${esc(p.country)} · ${esc(p.city || p.region)}</span></span>`
        : '<span class="muted">未检测</span>';
      tr.querySelector('[data-cell="tz"]').textContent = p.timezone || '—';
      tr.querySelector('[data-cell="lat"]').textContent = fmtLatency(p.latency);
      tr.querySelector('[data-cell="lat"]').style.color = p.status === 'error' ? 'var(--accent)' : '';
      tr.querySelector('[data-cell="st"]').innerHTML = `
        <span class="status-cell ${p.status === 'ok' ? 'status-cell--running' : ''}">
          <span class="dot dot--${p.status === 'ok' ? 'running' : 'error'}"></span>
          <span class="status-cell__t">${p.status === 'ok' ? '可用' : '异常'}</span></span>`;
      if (p.status === 'ok') toast('代理可用', { desc: `${p.exitIp} · ${p.country} · ${p.timezone} · ${p.latency}ms`, type: 'ok', ms: 3000 });
      else toast('代理不可用', { desc: `${p.host}:${p.port} 连接超时`, type: 'error' });
    } catch (err) {
      if (!isCurrent()) return;
      toast('检测失败', { desc: String(err.message || err), type: 'error' });
    }
  }

  async function checkAll() {
    if (checking) return;
    checking = true;
    const bar = root.querySelector('#p-prog');
    const btn = root.querySelector('#p-check-all');
    bar.hidden = false;
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    let done = 0;
    try {
      for (const p of rows.slice()) {
        await checkOne(p.id);
        if (!isCurrent()) return;
        done += 1;
        bar.querySelector('i').style.width = Math.round((done / rows.length) * 100) + '%';
        await sleep(90);
      }
    } finally {
      if (isCurrent()) {
        bar.hidden = true;
        checking = false;
        btn.disabled = false;
        btn.removeAttribute('aria-busy');
      }
    }
    if (!isCurrent()) return;
    bar.querySelector('i').style.width = '100%';
    await sleep(400);
    if (!isCurrent()) return;
    bar.hidden = true;
    checking = false;
    btn.disabled = false;
    btn.removeAttribute('aria-busy');
    render();
    toast('批量检测完成', { desc: `${rows.filter((p) => p.status === 'ok').length}/${rows.length} 条可用`, type: 'ok' });
  }

  await load();
}

/* ── 添加 / 编辑 ── */
function openAdd(p, reload) {
  const isEdit = Boolean(p);
  openModal({
    title: isEdit ? '编辑代理' : '添加代理',
    sub: '协议、主机、端口为必填；账号密码会写入 credential-vault 加密存储',
    body: `
      <div class="fieldset__grid">
        <div class="field">
          <label class="field__label" for="a-proto">协议</label>
          <div class="select-wrap" style="width:100%">
            <select id="a-proto" style="width:100%">
              ${['http', 'https', 'socks5'].map((v) => `<option value="${v}" ${isEdit && p.protocol === v ? 'selected' : ''}>${protoText[v]}</option>`).join('')}
            </select>
          </div>
        </div>
        <div class="field">
          <label class="field__label" for="a-remark">备注</label>
          <input class="input" id="a-remark" value="${esc(isEdit ? p.remark : '')}" placeholder="美国西岸住宅 · 包月">
        </div>
        <div class="field">
          <label class="field__label" for="a-host">主机</label>
          <input class="input input--mono" id="a-host" value="${esc(isEdit ? p.host : '')}" placeholder="gate.smartproxy.com">
        </div>
        <div class="field">
          <label class="field__label" for="a-port">端口</label>
          <input class="input input--mono" id="a-port" type="number" value="${isEdit ? p.port : ''}" placeholder="7000" min="1" max="65535">
        </div>
        <div class="field">
          <label class="field__label" for="a-account">账号</label>
          <input class="input input--mono" id="a-account" value="${esc(isEdit ? p.account : '')}" autocomplete="off">
        </div>
        <div class="field">
          <label class="field__label" for="a-pass">密码</label>
          <input class="input input--mono" id="a-pass" type="password" value="${esc(isEdit ? p.password : '')}" autocomplete="new-password">
        </div>
      </div>
      <p class="help mt4">保存后自动触发一次检测，回填出口 IP、归属地与时区。</p>`,
    foot: `<button class="btn" type="button" data-close>取消</button>
           <button class="btn btn--primary" type="button" data-go>${isEdit ? '保存修改' : '保存并检测'}</button>`,
    onMount: ({ root, close }) => {
      root.querySelector('[data-go]').addEventListener('click', async (e) => {
        const btn = e.currentTarget;
        const payload = {
          protocol: root.querySelector('#a-proto').value,
          host: root.querySelector('#a-host').value.trim(),
          port: Number(root.querySelector('#a-port').value) || 0,
          account: root.querySelector('#a-account').value.trim(),
          password: root.querySelector('#a-pass').value,
          remark: root.querySelector('#a-remark').value.trim()
        };
        if (!payload.host || !payload.port) {
          root.querySelector('#a-host').classList.add('input--err');
          root.querySelector('#a-host').setAttribute('aria-invalid', 'true');
          toast('主机与端口不能为空', { type: 'error' });
          return;
        }
        btn.disabled = true;
        btn.setAttribute('aria-busy', 'true');
        btn.innerHTML = '<span class="btn__spinner"></span><span>保存中</span>';
        if (isEdit) await api.updateProxy(p.id, payload);
        else await api.createProxy(payload);
        close();
        toast(isEdit ? '代理已更新' : '代理已添加', { desc: `${payload.host}:${payload.port}`, type: 'ok' });
        reload();
      });
    }
  });
}

/* ── 批量导入（真解析） ── */
function openImport(reload) {
  openModal({
    title: '导入代理',
    sub: '每行一个，备注跟在代理后面用空格分隔',
    body: `
      <div class="field">
        <label class="field__label" for="i-text">代理列表</label>
        <textarea class="input input--code" id="i-text" spellcheck="false" placeholder="http://user:pass@ip:port {备注}">${esc(SAMPLE)}</textarea>
        <div class="field__desc">
          模板：<code>http://user:pass@ip:port 备注</code>；支持 <code>https</code> / <code>socks5</code>；
          以 <code>#</code> 开头的行按注释跳过。
        </div>
      </div>
      <div class="row mt4" style="justify-content:space-between">
        <span class="mono" id="i-count" aria-live="polite">解析到 0 条 / 失败 0 条</span>
        <button class="btn btn--sm" type="button" id="i-test">${icon('terminal', 16)}<span>填入 5 行测试文本</span></button>
      </div>
      <div id="i-preview" class="mt2"></div>`,
    foot: `<button class="btn" type="button" data-close>取消</button>
           <button class="btn btn--primary" type="button" data-go disabled>导入全部</button>`,
    onMount: ({ root, close }) => {
      const ta = root.querySelector('#i-text');
      const out = root.querySelector('#i-count');
      const prev = root.querySelector('#i-preview');
      const go = root.querySelector('[data-go]');
      let parsed = { ok: [], failed: [], total: 0 };

      const update = () => {
        parsed = parseProxyText(ta.value);
        out.textContent = `解析到 ${parsed.ok.length} 条 / 失败 ${parsed.failed.length} 条`;
        out.style.color = parsed.failed.length ? 'var(--accent)' : 'var(--ink)';
        go.disabled = parsed.ok.length === 0;
        if (!parsed.total) { prev.innerHTML = ''; return; }
        prev.innerHTML = `
          <div class="panel"><div class="panel__body panel__body--flush">
            <table class="table">
              <thead><tr><th>行</th><th>协议</th><th>地址</th><th>账号</th><th>备注</th><th>结果</th></tr></thead>
              <tbody>
                ${parsed.ok.map((v) => `<tr>
                  <td class="mono muted">${v.lineNo}</td>
                  <td><span class="tag tag--plain">${esc(protoText[v.protocol])}</span></td>
                  <td class="mono">${esc(v.host)}:${v.port}</td>
                  <td class="mono muted">${esc(v.account || '—')}</td>
                  <td class="trunc" style="max-width:160px">${esc(v.remark || '—')}</td>
                  <td><span class="status-cell status-cell--running"><span class="dot dot--running"></span><span class="status-cell__t">就绪</span></span></td>
                </tr>`).join('')}
                ${parsed.failed.map((f) => `<tr>
                  <td class="mono muted">${f.lineNo}</td>
                  <td colspan="4" class="mono muted trunc">${esc(f.raw || '')}</td>
                  <td><span class="status-cell"><span class="dot dot--error"></span><span class="status-cell__t" style="color:var(--accent)">${esc(f.reason)}</span></span></td>
                </tr>`).join('')}
              </tbody>
            </table>
          </div></div>`;
      };
      ta.addEventListener('input', update);
      update();

      root.querySelector('#i-test').addEventListener('click', () => { ta.value = SAMPLE; update(); });

      go.addEventListener('click', async () => {
        go.disabled = true;
        go.setAttribute('aria-busy', 'true');
        go.innerHTML = '<span class="btn__spinner"></span><span>导入中</span>';
        const added = await api.importProxies(parsed.ok);
        close();
        toast('导入完成', { desc: `${added.length} 条代理已写入，正在检测出口`, type: 'ok' });
        reload();
      });
    }
  });
}

/* ── 续费 ── */
function openRenew(rows, reload) {
  const kept = rows.filter((p) => !p.renewable).length;
  const del = rows.filter((p) => p.renewable).length;
  openModal({
    title: '续费代理',
    sub: '渠道购买的代理到期后需重新下单，可删除的短期代理会被清理',
    size: 'sm',
    body: `
      <p class="muted" style="font-size:var(--text-small);line-height:1.6">
        将删除 <b style="color:var(--ink)">${del}</b> 个可删除代理，保留 <b style="color:var(--ink)">${kept}</b> 个长效渠道购买代理。
      </p>
      <div class="panel mt4"><div class="panel__body">
        <dl class="kv">
          <dt>可删除</dt><dd>${del} 条 · 到期或共享池</dd>
          <dt>保留</dt><dd>${kept} 条 · 长效渠道</dd>
          <dt>影响环境</dt><dd>${del} 个环境会退化为直连，需重新绑定</dd>
        </dl>
      </div></div>`,
    foot: `<button class="btn" type="button" data-close>取消</button>
           <button class="btn btn--primary" type="button" data-go>确认续费</button>`,
    onMount: ({ root, close }) => {
      root.querySelector('[data-go]').addEventListener('click', async () => {
        close();
        toast('续费单已创建', { desc: `订单号 WH-20261204-0412 · 保留 ${kept} 条长效代理`, type: 'ok' });
        if (reload) reload();
      });
    }
  });
}
