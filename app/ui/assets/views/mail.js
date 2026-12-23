/* views/mail.js — 视图：「邮件收信」（#41 的本地等价物）。
 *
 * 原版用 IMAP 收信读注册验证码。单机版做同一件事，但完全在本机完成：
 *   配置 IMAP（密码进加密 store，页面永不回显）→ 拉最新 N 封 → 一键抽验证码。
 *
 * 页面上必须写清两件事（不然就是又一处"看起来有、其实是空壳"）：
 *   1. 协议是真实现（能连 Gmail / QQ / 自建 Dovecot）；
 *   2. 本机没有 IMAP 服务器时，用 `whorl mail-mock` 或测试里的 mock 起一个来验，
 *      这不是"假装成功"，走的是同一条 TCP 与同一套命令。
 */

import { api, state } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, skeletonRows, openModal, createViewGuard } from '../ui.js';

function fmtDate(v) {
  if (!v) return '—';
  const d = new Date(v);
  if (Number.isNaN(d.getTime())) return String(v);
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getMonth() + 1}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export async function renderMail(root) {
  const isCurrent = createViewGuard(root, '#m-body');
  let cfg = null;
  let inbox = null;
  let busy = false;

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">邮件收信</h1>
          <p class="view__sub">真 IMAP 客户端（LOGIN / SELECT / FETCH / LOGOUT 手写协议），用于自动提取注册验证码。密码随主存储一起加密，页面不回显。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="m-config">${icon('sliders', 16)}<span>账号配置</span></button>
          <button class="btn btn--primary" type="button" id="m-fetch">${icon('refresh-cw', 16)}<span>拉取最新邮件</span></button>
        </div>
      </div>
      <div id="m-status" class="mt4"></div>
      <div id="m-body"><div class="panel panel__body--flush" aria-busy="true">${skeletonRows(4, 5)}</div></div>
      <p class="help mt4">本机没有 IMAP 服务器时，可以用内置的 <code>whorl mailmock</code>（<code>whorl-mail</code> crate 的 <code>MockServer</code>）或任何本地 Dovecot 验证这条链路；协议实现与真实服务器完全一致。</p>
    </div>`;

  const statusHost = root.querySelector('#m-status');
  const body = root.querySelector('#m-body');

  function drawStatus() {
    if (!isCurrent()) return;
    if (!cfg) {
      statusHost.innerHTML = '';
      return;
    }
    const ok = cfg.configured;
    statusHost.innerHTML = `
      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">账号</span>
          <span class="panel__note">${ok ? esc(cfg.username + ' @ ' + cfg.host + ':' + cfg.port) : '还没有配置 IMAP 账号'}</span>
          <span class="grow"></span>
          <span class="tag tag--plain">${cfg.tls ? 'TLS' : '明文'} · ${esc(cfg.mailbox || 'INBOX')}</span>
        </div>
        <div class="panel__body row" style="gap:var(--s2);flex-wrap:wrap">
          <button class="btn btn--sm" type="button" id="m-test" ${ok ? '' : 'disabled title="先配置账号"'}>连通性自检</button>
          <button class="btn btn--sm" type="button" id="m-extract" ${ok ? '' : 'disabled title="先配置账号"'}>从最新邮件提验证码</button>
          <button class="btn btn--sm btn--danger" type="button" id="m-clear" ${ok ? '' : 'disabled'}>清除配置</button>
          <span class="grow"></span>
          <span class="muted" style="font-size:var(--text-micro)">${ok ? '密码已保存（不回显）' : ''}</span>
        </div>
      </div>`;
    const t = statusHost.querySelector('#m-test');
    if (t) t.addEventListener('click', doTest);
    const e = statusHost.querySelector('#m-extract');
    if (e) e.addEventListener('click', doExtract);
    const c = statusHost.querySelector('#m-clear');
    if (c) c.addEventListener('click', doClear);
  }

  function drawInbox() {
    if (!inbox) {
      body.innerHTML = `<div class="panel panel__body--flush">
        <div class="empty"><div class="empty__title">还没有拉取邮件</div>
        <div class="empty__desc">点右上角「拉取最新邮件」走一次真 IMAP FETCH。</div></div></div>`;
      return;
    }
    const items = inbox.items || [];
    if (!items.length) {
      body.innerHTML = `<div class="panel panel__body--flush">
        <div class="empty"><div class="empty__title">收件箱是空的</div>
        <div class="empty__desc">服务器上 SELECT 成功，但没有邮件。</div></div></div>`;
      return;
    }
    body.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">收件箱</span>
          <span class="panel__note">${items.length} 封（最新在下）</span>
          <span class="grow"></span>
          <span class="tag tag--plain">limit=${inbox.limit || 20}</span>
        </div>
        <div class="table-wrap" style="max-height:none">
          <table class="table">
            <thead><tr><th class="c-seq">#</th><th>主题</th><th>发件人</th><th class="c-hide-md">时间</th><th>验证码</th></tr></thead>
            <tbody>
              ${items.map((m) => `
                <tr>
                  <td class="c-seq">${m.seq}</td>
                  <td class="cell-name"><span class="cell-name__t">${esc(m.subject || '(无主题)')}</span>
                    <span class="cell-sub">${esc(m.snippet || '')}</span></td>
                  <td class="mono muted">${esc(m.from || '—')}</td>
                  <td class="mono muted c-hide-md">${fmtDate(m.date)}</td>
                  <td class="mono">${m.code ? `<span class="tag tag--plain">${esc(m.code)}</span>` : '<span class="muted">—</span>'}</td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </div>`;
  }

  async function loadConfig() {
    try {
      cfg = await api.mailConfig();
    } catch (e) {
      cfg = { configured: false, port: 993, tls: true, mailbox: 'INBOX' };
      toast('读取邮件配置失败', { desc: String(e.message || e), type: 'error' });
    }
    drawStatus();
  }

  async function fetchInbox() {
    if (busy) return;
    busy = true;
    const btn = root.querySelector('#m-fetch');
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    try {
      inbox = await api.mailInbox(20);
      drawInbox();
      toast(`拉到 ${inbox.total || 0} 封`, { type: 'ok' });
    } catch (e) {
      inbox = null;
      body.innerHTML = `<div class="errorbox" role="alert">
        ${icon('alert-triangle', 20)}
        <div class="grow"><div class="errorbox__title">拉取失败</div>
        <div class="errorbox__desc">${esc(String(e.message || e))}</div></div></div>`;
      toast('拉取失败', { desc: String(e.message || e), type: 'error' });
    }
    busy = false;
    btn.disabled = false;
    btn.removeAttribute('aria-busy');
  }

  async function doTest() {
    try {
      const r = await api.mailTest();
      toast(r.ok ? `连通正常 · ${r.messages} 封` : '连通失败',
        { desc: r.ok ? `${r.elapsedMs} ms` : String(r.error || ''), type: r.ok ? 'ok' : 'error' });
    } catch (e) {
      toast('自检失败', { desc: String(e.message || e), type: 'error' });
    }
  }

  async function doExtract() {
    try {
      const r = await api.mailExtractCode({});
      if (r.found) {
        toast(`验证码 ${r.code}`, { desc: `来自「${r.subject}」· 命中规则 ${r.pattern}`, type: 'ok' });
      } else {
        toast('没找到验证码', { desc: String(r.error || ''), type: 'info' });
      }
    } catch (e) {
      toast('提取失败', { desc: String(e.message || e), type: 'error' });
    }
  }

  async function doClear() {
    try {
      await api.deleteMailConfig();
      await loadConfig();
      toast('配置已清除', { type: 'ok' });
    } catch (e) {
      toast('清除失败', { desc: String(e.message || e), type: 'error' });
    }
  }

  function openConfig() {
    openModal({
      title: 'IMAP 账号',
      sub: '密码写进加密主存储；再次保存时留空表示沿用旧密码',
      body: `
        <div class="switch-grid">
          <div class="field"><label class="field__label" for="m-host">服务器</label>
            <input class="input input--mono" id="m-host" value="${esc(cfg && cfg.host ? cfg.host : '')}" placeholder="imap.example.com"></div>
          <div class="field"><label class="field__label" for="m-port">端口</label>
            <input class="input input--mono" id="m-port" type="number" value="${cfg && cfg.port ? cfg.port : 993}"></div>
          <div class="field"><label class="field__label" for="m-user">用户名</label>
            <input class="input input--mono" id="m-user" value="${esc(cfg && cfg.username ? cfg.username : '')}" placeholder="you@example.com"></div>
          <div class="field"><label class="field__label" for="m-pass">密码 / 授权码</label>
            <input class="input input--mono" id="m-pass" type="password" placeholder="${cfg && cfg.hasPassword ? '已保存，留空沿用' : '输入密码'}"></div>
        </div>
        <label class="switch-row" style="margin-top:var(--s3)">
          <input type="checkbox" id="m-tls" ${!cfg || cfg.tls ? 'checked' : ''}>
          <span class="switch-row__text"><span class="switch__t">使用 TLS（993）</span>
          <span class="switch-row__d">本地 mock 或无 TLS 的服务器请取消勾选</span></span>
        </label>
        <label class="switch-row">
          <input type="checkbox" id="m-insecure" ${cfg && cfg.insecure ? 'checked' : ''}>
          <span class="switch-row__text"><span class="switch__t">跳过证书校验</span>
          <span class="switch-row__d">仅用于自签证书的本机服务器</span></span>
        </label>`,
      foot: '<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" id="m-save">保存</button>',
      onMount(dlg) {
        dlg.querySelector('#m-save').addEventListener('click', async () => {
          const payload = {
            host: dlg.querySelector('#m-host').value.trim(),
            port: Number(dlg.querySelector('#m-port').value) || 993,
            username: dlg.querySelector('#m-user').value.trim(),
            password: dlg.querySelector('#m-pass').value,
            tls: dlg.querySelector('#m-tls').checked,
            insecure: dlg.querySelector('#m-insecure').checked,
            mailbox: 'INBOX'
          };
          try {
            cfg = await api.saveMailConfig(payload);
            dlg.querySelector('[data-close]').click();
            drawStatus();
            toast('IMAP 配置已保存', { desc: `${payload.username} @ ${payload.host}:${payload.port}`, type: 'ok' });
          } catch (e) {
            toast('保存失败', { desc: String(e.message || e), type: 'error' });
          }
        });
      }
    });
  }

  root.querySelector('#m-config').addEventListener('click', openConfig);
  root.querySelector('#m-fetch').addEventListener('click', fetchInbox);

  drawInbox();
  await loadConfig();
  if (cfg && cfg.configured) {
    await fetchInbox();
  }
  if (state.mockMode === 'on') {
    toast('离线演示', { desc: '不会真的连 IMAP；配置与收件箱都是本地占位', type: 'info', ms: 3000 });
  }
}
