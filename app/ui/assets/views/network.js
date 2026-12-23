/* views/network.js — 视图 4：网络设置（三模式 + 自定义中转配置 + 访问链路）。 */

import { api } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, createViewGuard, formatApiError } from '../ui.js';

const MODES = [
  {
    id: 'direct', title: '直接连接', ico: 'globe',
    desc: '所有环境直接走本机物理网卡出口，不叠加代理。仅适合本地调试或日常直连。'
  },
  {
    id: 'system', title: '系统代理', ico: 'settings',
    desc: '优先使用环境绑定的代理；未绑定时跟随本机环境变量 / 系统代理规则。'
  },
  {
    id: 'relay', title: '自定义中转节点', ico: 'server',
    desc: '先连你自建的 SOCKS5/HTTP 中转节点，再经本地转发器转发到各环境绑定的目标代理。'
  }
];

/* source（后端 effective.source 的机器值）→ 中文。 */
export function sourceText(src) {
  const s = String(src || '');
  if (!s) return '未标注';
  if (s === 'direct') return '直连';
  if (s === 'relay-local') return '本地转发器';
  if (s === 'bound-proxy') return '环境绑定代理';
  if (s === 'env:none') return '无';
  if (s.startsWith('env:')) {
    const k = s.slice(4);
    return k && k !== 'none' ? `系统环境变量（${k}）` : '系统环境变量';
  }
  return s;
}

/* 把 relay 字段统一成结构化对象，兼容旧字符串或空值。 */
function normRelay(raw) {
  if (raw && typeof raw === 'object') {
    return {
      id: String(raw.id || ''),
      protocol: String(raw.protocol || 'socks5').toLowerCase(),
      host: String(raw.host || ''),
      port: Number(raw.port) > 0 ? Number(raw.port) : 0,
      username: String(raw.username || ''),
      password: String(raw.password || '')
    };
  }
  return {
    id: typeof raw === 'string' ? raw : '',
    protocol: 'socks5',
    host: '',
    port: 0,
    username: '',
    password: ''
  };
}

export function effOf(st) {
  const e = (st && st.effective) || null;
  if (!e || typeof e !== 'object') return null;
  const rObj = e.relay && typeof e.relay === 'object' ? e.relay : null;
  return {
    mode: e.mode || st.mode || 'system',
    proxyServer: e.proxyServer || '',
    noProxyServer: e.noProxyServer || (e.noProxy === true ? 'true' : ''),
    source: e.source || '',
    relay: rObj ? (rObj.id || '') : (e.relay || ''),
    relayHost: e.relayHost || (rObj ? [rObj.host, rObj.port].filter(Boolean).join(':') : '') || '',
    relayProtocol: e.relayProtocol || (rObj ? rObj.protocol : '') || 'socks5',
    target: e.target || '',
    envKey: e.envKey || '',
    warnings: Array.isArray(e.warnings) ? e.warnings : (e.warnings ? [String(e.warnings)] : []),
    args: Array.isArray(e.args) ? e.args : (e.args ? [String(e.args)] : [])
  };
}

export function proxyArgText(e) {
  if (!e) return '—';
  if (e.args.length) return e.args.join(' ');
  if (e.noProxyServer) return '--no-proxy-server';
  if (e.proxyServer) return '--proxy-server=' + e.proxyServer;
  return '—（不带代理参数）';
}

function hostClientLabel() {
  if (typeof navigator === 'undefined') return '本机';
  const plat = String(navigator.platform || '').trim();
  return plat ? `本机 · ${plat}` : '本机';
}

export async function renderNetwork(root) {
  const isCurrent = createViewGuard(root);
  let st = { mode: 'system', relay: normRelay(null) };
  let windows = [];
  let proxies = [];
  try {
    st = await api.networkState();
    if (!MODES.some((m) => m.id === st.mode)) st.mode = 'system';
    const [w, p] = await Promise.all([api.listWindows(), api.listProxies()]);
    windows = w; proxies = p;
  } catch (e) { /* 回落默认 */ }
  if (!isCurrent()) return;

  let relay = normRelay(st.relay);
  let brokenProxy = proxies.find((p) => p.status === 'error');
  let sample = windows.find((w) => w.proxyId) || windows[0] || null;
  let eff = effOf(st);

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">网络设置</h1>
          <p class="view__sub">本机流量接入方式。模式切换立即生效，已启动的环境需重启内核才会走新链路。</p>
        </div>
      </div>

      <div class="radiocards" role="radiogroup" aria-label="网络接入模式" id="n-modes">
        ${MODES.map((m) => `
          <label class="radiocard" data-mode="${m.id}" data-checked="${st.mode === m.id}">
            <input type="radio" name="nmode" value="${m.id}" ${st.mode === m.id ? 'checked' : ''}>
            <span class="radiocard__t">${icon(m.ico, 16)} ${esc(m.title)}</span>
            <span class="radiocard__d">${esc(m.desc)}</span>
          </label>`).join('')}
      </div>

      <div id="n-relay" class="mt4" ${st.mode === 'relay' ? '' : 'hidden'}>
        <div class="panel">
          <div class="panel__head">
            <span class="panel__title">自定义中转节点</span>
            <span class="panel__note">独立分发版不预置任何节点或代理地址，请填写你自己的中转服务器</span>
          </div>
          <div class="panel__body">
            <div class="fieldset__grid">
              <div class="field">
                <label class="field__label" for="n-relay-proto">协议</label>
                <div class="select-wrap" style="width:100%">
                  <select id="n-relay-proto" style="width:100%">
                    <option value="socks5" ${relay.protocol === 'socks5' ? 'selected' : ''}>SOCKS5</option>
                    <option value="http" ${relay.protocol === 'http' ? 'selected' : ''}>HTTP</option>
                    <option value="https" ${relay.protocol === 'https' ? 'selected' : ''}>HTTPS</option>
                  </select>
                </div>
              </div>
              <div class="field">
                <label class="field__label" for="n-relay-host">主机 / IP</label>
                <input class="input input--mono" id="n-relay-host" value="${esc(relay.host)}" placeholder="relay.example.com 或 198.51.100.10" autocomplete="off">
              </div>
              <div class="field">
                <label class="field__label" for="n-relay-port">端口</label>
                <input class="input input--mono" id="n-relay-port" type="number" min="1" max="65535" value="${relay.port || ''}" placeholder="1080">
              </div>
              <div class="field">
                <label class="field__label" for="n-relay-user">用户名（选填）</label>
                <input class="input input--mono" id="n-relay-user" value="${esc(relay.username)}" autocomplete="off">
              </div>
              <div class="field">
                <label class="field__label" for="n-relay-pass">密码（选填）</label>
                <input class="input input--mono" id="n-relay-pass" type="password" value="${esc(relay.password)}" placeholder="留空不改或无认证" autocomplete="new-password">
              </div>
            </div>
            <div class="row mt4" style="justify-content:flex-end;gap:var(--s2)">
              <button class="btn btn--primary" type="button" id="n-relay-save">保存中转配置</button>
            </div>
          </div>
        </div>
      </div>

      <div class="panel mt4" id="n-eff">
        <div class="panel__head">
          <span class="panel__title">当前生效</span>
          <span class="panel__note">内核实际拿到的参数，不是这张表单里存的值</span>
          <span class="grow"></span>
          <span class="tag tag--plain" id="n-eff-mode">${esc(eff ? eff.mode : st.mode)}</span>
        </div>
        <div class="panel__body" id="n-eff-body"></div>
      </div>

      <div class="section-title"><span class="section-title__n">02</span><span>访问链路</span></div>
      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">示例环境链路</span>
          <span class="panel__note">${sample ? esc(sample.name) + ' · 逐段标注出口' : '暂无环境可展示'}</span>
          <span class="grow"></span>
          <button class="btn btn--sm" type="button" id="n-trace">${icon('activity', 16)}<span>刷新链路状态</span></button>
        </div>
        <div class="panel__body panel__body--flush">
          <div class="chain" id="n-chain"></div>
        </div>
      </div>

      <div class="section-title"><span class="section-title__n">03</span><span>连通的代价</span></div>
      <div class="panel">
        <div class="panel__body">
          <dl class="kv">
            <dt>当前模式</dt><dd id="n-cur">${esc(st.mode)}</dd>
            <dt>DNS 解析</dt><dd>${st.mode === 'direct' ? '由物理网卡 DNS 解析' : '由代理侧远端解析，避免本地 DNS 泄漏'}</dd>
            <dt>UDP / QUIC</dt><dd>${st.mode === 'direct' ? '放行' : '强制回落 TCP，QUIC 由内核流量标记丢弃'}</dd>
            <dt>WebRTC 出口</dt><dd>${st.mode === 'direct' ? '真实公网 IP' : '按代理出口重写，见环境指纹页 WebRTC 三档'}</dd>
          </dl>
        </div>
      </div>
    </div>`;

  const chainHost = root.querySelector('#n-chain');
  const effHost = root.querySelector('#n-eff-body');
  const effTag = root.querySelector('#n-eff-mode');

  function readRelayForm() {
    const protoEl = root.querySelector('#n-relay-proto');
    const hostEl = root.querySelector('#n-relay-host');
    const portEl = root.querySelector('#n-relay-port');
    const userEl = root.querySelector('#n-relay-user');
    const passEl = root.querySelector('#n-relay-pass');
    const port = Math.max(0, Math.min(65535, Math.round(Number(portEl && portEl.value) || 0)));
    return {
      id: relay.id || '',
      protocol: (protoEl && protoEl.value) || 'socks5',
      host: String((hostEl && hostEl.value) || '').trim(),
      port,
      username: String((userEl && userEl.value) || '').trim(),
      password: String((passEl && passEl.value) || '')
    };
  }

  function relayNode() {
    const local = (eff && eff.proxyServer) || '';
    const proto = (eff && eff.relayProtocol) || relay.protocol || 'socks5';
    const configured = (eff && eff.relayHost) || (relay.host && relay.port ? `${relay.host}:${relay.port}` : '');
    if (local) {
      return {
        k: '中转节点',
        v: `${proto}://${local.replace(/^[a-z0-9]+:\/\//i, '')}`,
        m: configured ? `上游 ${configured}` : '本地转发器已就绪',
        ok: true
      };
    }
    if (configured) {
      return { k: '中转节点', v: `${proto}://${configured}`, m: '已配置自定义节点（启动环境时建立本地转发器）', ok: true };
    }
    return { k: '中转节点', v: '未配置', m: '请先填写中转主机与端口并保存', ok: false };
  }

  function systemNode() {
    const ps = eff && eff.proxyServer ? eff.proxyServer : '';
    if (ps) {
      return { k: '系统代理', v: ps, m: `source: ${sourceText(eff.source)}`, ok: true };
    }
    if (eff && eff.noProxyServer) {
      return { k: '系统代理', v: '--no-proxy-server', m: '系统环境里没有可用代理，直接出网', ok: true };
    }
    return { k: '系统代理', v: '未解析到代理', m: '按环境绑定代理或环境变量决定', ok: true };
  }

  function drawChain() {
    if (!isCurrent() || !chainHost) return;
    const p = sample && sample.proxy ? sample.proxy : brokenProxy || null;
    const mode = eff ? eff.mode : st.mode;
    let host = 'example.com';
    try { host = sample && sample.startupUrl ? new URL(sample.startupUrl).hostname : 'example.com'; } catch (err) { host = 'example.com'; }
    const nodes = [
      { k: '客户端', v: hostClientLabel(), m: 'whorl/client', ok: true },
      {
        k: '代理 IP',
        v: p ? (p.exitIp || p.host) : '未绑定',
        m: p ? `${p.country || '未知'} · ${p.timezone || '—'}` : '环境未配置代理',
        ok: p ? p.status === 'ok' : true
      },
      mode === 'relay'
        ? relayNode()
        : mode === 'system'
          ? systemNode()
          : { k: '系统代理', v: '绕过', m: '直接连接，不经系统代理', ok: true },
      { k: '目标网站', v: host, m: '由浏览器内核发起连接', ok: true }
    ];
    chainHost.innerHTML = nodes.map((n, i) => `
      <div class="chain__node ${n.ok ? '' : 'chain__node--bad'}">
        <span class="chain__k">${esc(n.k)}</span>
        <span class="chain__v">${esc(n.v)}</span>
        <span class="chain__m">${esc(n.m)}</span>
      </div>
      ${i < nodes.length - 1 ? `<span class="chain__arrow">${icon('arrow-right', 16)}</span>` : ''}`).join('');
  }
  drawChain();

  function drawEffective() {
    if (!isCurrent() || !effHost) return;
    if (!eff) {
      effHost.innerHTML = `<p class="muted" style="font-size:var(--text-small)">后端未返回 effective，无法确认内核实际生效的参数（需 /network 返回 effective 字段）。</p>`;
      if (effTag) effTag.textContent = st.mode;
      return;
    }
    const rows = [
      ['生效模式', esc(eff.mode)],
      ['实际 proxy 参数', esc(proxyArgText(eff))],
      ['来源', esc(sourceText(eff.source))],
      ['中转节点', esc(eff.mode === 'relay' ? `${eff.relayProtocol}://${eff.relayHost || '未配置'}` : '—')],
      ['访问目标', esc(eff.target || '未限定 · 走全局')]
    ];
    const warn = eff.warnings.length
      ? `<dt>warnings</dt><dd>${eff.warnings.map((w) => `<span class="tag tag--warn">${icon('alert-triangle', 16)}${esc(String(w))}</span>`).join(' ')}</dd>`
      : '';
    effHost.innerHTML = `<dl class="kv">${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join('')}${warn}</dl>`;
    if (effTag) effTag.textContent = eff.mode;
  }
  drawEffective();

  async function persistAndRefresh(nextMode, nextRelay) {
    const payload = { mode: nextMode, relay: nextRelay };
    await api.saveNetworkState(payload);
    if (!isCurrent()) return;
    try {
      st = await api.networkState();
      relay = normRelay(st.relay);
      eff = effOf(st);
    } catch (err) { /* 保留旧读数 */ }
    if (!isCurrent()) return;
    drawEffective();
    drawChain();
  }

  root.querySelector('#n-modes').addEventListener('click', async (e) => {
    const c = e.target.closest('.radiocard');
    if (!c) return;
    const nextMode = c.dataset.mode;
    root.querySelectorAll('.radiocard').forEach((x) => x.dataset.checked = String(x === c));
    root.querySelector(`input[value="${nextMode}"]`).checked = true;
    st.mode = nextMode;
    root.querySelector('#n-relay').hidden = st.mode !== 'relay';
    root.querySelector('#n-cur').textContent = st.mode;
    drawChain();
    try {
      relay = readRelayForm();
      await persistAndRefresh(st.mode, relay);
      toast('接入方式已切换', {
        desc: st.mode === 'direct' ? '所有环境直连物理网卡' : st.mode === 'system' ? '环境流量跟随绑定代理 / 系统代理' : '流量经自定义中转节点转发',
        type: 'ok'
      });
    } catch (err) {
      toast('切换失败', { desc: formatApiError(err), type: 'error' });
    }
  });

  const saveBtn = root.querySelector('#n-relay-save');
  if (saveBtn) {
    saveBtn.addEventListener('click', async () => {
      const nextRelay = readRelayForm();
      if (!nextRelay.host || !nextRelay.port) {
        toast('请填写完整的中转地址', { desc: '主机和端口（1–65535）不能为空', type: 'error' });
        return;
      }
      saveBtn.disabled = true;
      try {
        relay = nextRelay;
        await persistAndRefresh('relay', relay);
        toast('中转节点已保存', { desc: `${relay.protocol}://${relay.host}:${relay.port}`, type: 'ok' });
      } catch (err) {
        toast('保存失败', { desc: formatApiError(err), type: 'error' });
      } finally {
        if (saveBtn.isConnected) saveBtn.disabled = false;
      }
    });
  }

  root.querySelector('#n-trace').addEventListener('click', async (e) => {
    const btn = e.currentTarget;
    const label = btn.innerHTML;
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    btn.innerHTML = '<span class="btn__spinner"></span><span>刷新中</span>';
    try {
      const [freshNet, freshWins, freshProxies] = await Promise.all([
        api.networkState(), api.listWindows(), api.listProxies()
      ]);
      if (!isCurrent()) return;
      st = freshNet;
      relay = normRelay(st.relay);
      eff = effOf(st);
      windows = freshWins;
      proxies = freshProxies;
      brokenProxy = proxies.find((p) => p.status === 'error');
      sample = windows.find((w) => w.proxyId) || windows[0] || null;
      drawEffective();
      drawChain();
      toast('链路状态已刷新', {
        desc: eff && eff.warnings && eff.warnings.length
          ? eff.warnings.join('；')
          : `当前生效模式：${eff ? eff.mode : st.mode}`,
        type: eff && eff.warnings && eff.warnings.length ? 'error' : 'ok'
      });
    } catch (err) {
      if (isCurrent()) toast('刷新失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      if (btn.isConnected) {
        btn.disabled = false;
        btn.removeAttribute('aria-busy');
        btn.innerHTML = label;
      }
    }
  });
}
