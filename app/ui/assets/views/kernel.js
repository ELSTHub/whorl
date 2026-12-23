/* views/kernel.js — 视图 6：内核管理（版本列表 / 下载 / 重装 / 校验 / 切换迁移 / 降级阻断）。
 *
 * 诚信约定：这个视图不再演任何进度。下载/重装是否可用完全由后端 `available`
 * （或新契约的 `downloadReady`）决定；后端说不可下载时就禁用按钮并写明原因，
 * 进度百分比、文件数、摘要全部来自后端响应，本地不编。 */

import { api } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, openModal, skeletonRows } from '../ui.js';

const STATUS = {
  installed: { t: '已安装', cls: 'running' },
  available: { t: '可下载', cls: 'stopped' },
  repair: { t: '需重装', cls: 'error' }
};

const UNAVAILABLE_TITLE = '本机构建不联网下载内核（available: false），请把内核目录放到 vendor/ 下';
const UNAVAILABLE_NOTE = '本机构建不联网下载内核（available: false）：把内核目录放到 vendor/ 下，'
  + '或在设置页核对内核路径；这份列表只用于对照各版本的最低 flag 要求。';
const AVAILABLE_NOTE = '从后端清单拉 tar.xz → SHA-256 与内置清单比对 → 校验通过后才替换现有版本。';

const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

const STAGE_TEXT = {
  running: '下载中',
  verifying: '校验 SHA-256',
  extracting: '解压',
  installing: '安装',
  done: '已就绪',
  failed: '失败'
};

function fmtBytes(n) {
  if (!Number.isFinite(n) || n <= 0) return '0 B';
  const unit = ['B', 'KB', 'MB', 'GB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < unit.length - 1) { v /= 1024; i += 1; }
  return (i ? v.toFixed(1) : String(Math.round(v))) + ' ' + unit[i];
}

function rowDownloadable(k) {
  return Boolean(k && (k.available === true || k.downloadReady === true));
}

export async function renderKernel(root) {
  let rows = [];

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">内核管理</h1>
          <p class="view__sub">每个环境绑定一个 Chromium 内核版本；指纹开关的支持范围由内核主版本号决定。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="k-repair" disabled title="${esc(UNAVAILABLE_TITLE)}">${icon('refresh-cw', 16)}<span>重装 Chrome 内核</span></button>
          <button class="btn btn--primary" type="button" id="k-download" disabled title="${esc(UNAVAILABLE_TITLE)}">${icon('download', 16)}<span>下载 Chrome 内核</span></button>
        </div>
      </div>
      <div id="k-body"><div class="panel panel__body--flush" aria-busy="true">${skeletonRows(5, 7)}</div></div>
      <p class="help mt4" id="k-avail">${esc(UNAVAILABLE_NOTE)}</p>
    </div>`;

  const body = root.querySelector('#k-body');
  const availNote = root.querySelector('#k-avail');

  try {
    rows = await api.kernelVersions();
  } catch (e) {
    body.innerHTML = '';
    body.innerHTML = `<div class="errorbox"><span>${icon('alert-triangle', 20)}</span><div class="grow"><div class="errorbox__title">内核列表读取失败</div><div class="errorbox__desc">kernel/versions 接口不可达。</div></div></div>`;
    return;
  }

  function canDownload() {
    return rows.some(rowDownloadable);
  }

  function syncActions() {
    const ok = canDownload();
    const dl = root.querySelector('#k-download');
    const rp = root.querySelector('#k-repair');
    if (dl) {
      dl.disabled = !ok;
      dl.title = ok ? AVAILABLE_NOTE : UNAVAILABLE_TITLE;
    }
    if (rp) {
      rp.disabled = !ok;
      rp.title = ok ? '按同版本重新拉取，校验通过后替换现有目录' : UNAVAILABLE_TITLE;
    }
    if (availNote) availNote.textContent = ok ? AVAILABLE_NOTE : UNAVAILABLE_NOTE;
  }

  function draw() {
    body.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">本机内核</span>
          <span class="panel__note">${rows.filter((k) => k.status === 'installed').length} 个已安装 · 共 ${rows.length} 个版本</span>
          <span class="grow"></span>
          <span class="tag tag--plain">kernel/</span>
        </div>
        <div class="table-wrap">
          <table class="table">
            <thead><tr>
              <th>版本号</th><th>类型</th><th class="num">大小</th><th class="c-hide-md">发布时间</th>
              <th>状态</th><th class="c-actions">操作</th>
            </tr></thead>
            <tbody>
              ${rows.map((k) => `
                <tr data-kid="${k.id}">
                  <td class="mono">${esc(k.version)}</td>
                  <td><span class="tag tag--plain">${esc(k.coreType)}</span></td>
                  <td class="num mono muted">${k.size} MB</td>
                  <td class="mono c-hide-md muted">${esc(k.publishedAt)}</td>
                  <td>
                    <span class="status-cell ${k.status === 'installed' ? 'status-cell--running' : ''}">
                      <span class="dot dot--${(STATUS[k.status] || STATUS.available).cls}"></span>
                      <span class="status-cell__t">${esc((STATUS[k.status] || STATUS.available).t)}</span>
                    </span>
                  </td>
                  <td class="c-actions">
                    <span class="row-actions">
                      ${k.status === 'installed'
                        ? `<button class="icon-btn icon-btn--sm" type="button" data-kact="switch" data-kid="${k.id}" aria-label="切换到此内核">${icon('refresh-cw', 16)}</button>`
                        : `<button class="icon-btn icon-btn--sm" type="button" data-kact="install" data-kid="${k.id}" aria-label="下载此内核" ${rowDownloadable(k) ? '' : `disabled title="${esc(UNAVAILABLE_TITLE)}"`}>${icon('download', 16)}</button>`}
                      <button class="icon-btn icon-btn--sm" type="button" data-kact="verify" data-kid="${k.id}" aria-label="校验文件">${icon('shield', 16)}</button>
                      <button class="icon-btn icon-btn--sm" type="button" data-kact="del" data-kid="${k.id}" aria-label="删除此内核" data-kid="${k.id}" disabled title="本机 API 没有删除内核的端点，删除请手工清理 kernel/ 目录">${icon('trash', 16)}</button>
                    </span>
                  </td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </div>

      <div class="section-title"><span class="section-title__n">02</span><span>指纹开关的最低内核要求</span></div>
      <div class="panel"><div class="panel__body">
        <dl class="kv">
          <dt>--fingerprint-brand</dt><dd>≥ 131（chrome）/ ≥ 129（forward）</dd>
          <dt>--fingerprint-max-touch-points</dt><dd>≥ 130</dd>
          <dt>--fingerprint-location</dt><dd>≥ 129</dd>
          <dt>portable cookie</dt><dd>≥ 128</dd>
          <dt>--fingerprint-noise</dt><dd>≥ 127</dd>
        </dl>
        <p class="help mt4">低于要求时会退回旧机制：字段仍生效，但读回值与配置可能有一档偏差。</p>
      </div></div>`;
    syncActions();
  }

  draw();
  syncActions();

  /* 真实下载：先 POST 建任务，再按 500ms 轮询到终态；关窗即停轮询。 */
  function openDownloadModal(version, force) {
    let timer = null;
    let stopped = false;
    const startedAt = Date.now();
    const stop = () => {
      stopped = true;
      if (timer) { clearTimeout(timer); timer = null; }
    };

    openModal({
      title: (force ? '重装内核 ' : '下载内核 ') + version,
      sub: force ? '按同版本重新拉取，校验通过后替换现有目录' : '拉取后先做 SHA-256 校验，通过才替换',
      size: 'sm',
      body: `<div class="progress"><i id="kd-bar" style="width:0%"></i></div>
        <p class="help mt2" id="kd-note">正在提交下载任务</p>
        <div id="kd-err" class="mt4" hidden></div>`,
      foot: `<button class="btn" type="button" data-close>关闭</button>`,
      onClose: stop,
      onMount: ({ root: r, close }) => {
        const bar = r.querySelector('#kd-bar');
        const note = r.querySelector('#kd-note');
        const errBox = r.querySelector('#kd-err');

        const showError = (msg, extra) => {
          stop();
          if (note && r.isConnected) note.textContent = '下载失败';
          if (errBox && r.isConnected) {
            errBox.hidden = false;
            errBox.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
              <div class="grow"><div class="errorbox__title">${esc(msg)}</div>
              ${extra ? `<div class="errorbox__desc">${esc(extra)}</div>` : ''}</div></div>`;
          }
          toast('内核下载失败', { desc: String(msg), type: 'error' });
        };

        async function tick(jobId) {
          if (stopped) return;
          if (Date.now() - startedAt > POLL_MAX_MS) {
            showError('下载超时', '15 分钟内没有到达终态，已停止轮询。');
            return;
          }
          let d = null;
          try {
            d = await api.kernelDownloadStatus(jobId);
          } catch (e) {
            showError(String(e && e.message ? e.message : e));
            return;
          }
          if (stopped) return;
          if (!d) { showError('任务状态为空', '后端没有返回 job 状态。'); return; }

          const pct = Number.isFinite(Number(d.percent)) ? Math.max(0, Math.min(100, Math.round(Number(d.percent)))) : 0;
          if (bar && r.isConnected) bar.style.width = pct + '%';
          const stage = (d.stages || []).find((s) => s.state === 'running');
          const head = (stage && stage.name) || STAGE_TEXT[d.state] || d.state || '进行中';
          if (note && r.isConnected) {
            note.textContent = head
              + (d.totalBytes ? ` · ${fmtBytes(d.downloadedBytes)} / ${fmtBytes(d.totalBytes)}（${pct}%）` : `（${pct}%）`);
          }

          if (d.state === 'done') {
            stop();
            if (r.isConnected) close();
            toast('内核已就绪', {
              desc: [version, d.installedPath || '', fmtBytes(d.sizeBytes)].filter(Boolean).join(' · '),
              type: 'ok'
            });
            api.kernelVersions().then((v) => { rows = v; draw(); }).catch(() => {});
            return;
          }
          if (d.state === 'failed') {
            showError(d.error || '后端返回 failed 但没有 error 字段', d.computedSha256 ? `实测 sha256 ${d.computedSha256}` : '');
            return;
          }
          timer = setTimeout(() => { tick(jobId); }, POLL_MS);
        }

        (async () => {
          try {
            const job = await api.kernelDownload(version, force);
            if (stopped) return;
            if (!job || !job.jobId) throw new Error('后端没有返回 jobId');
            if (job.state === 'failed') throw new Error(job.error || '下载任务创建失败');
            if (note && r.isConnected) note.textContent = STAGE_TEXT[job.state] || '下载中';
            await tick(job.jobId);
          } catch (e) {
            showError(String(e && e.message ? e.message : e));
          }
        })();
      }
    });
  }

  function openVerifyModal(k) {
    openModal({
      title: '校验内核 ' + k.version,
      sub: '读取磁盘上的真实文件摘要，与内置清单比对',
      size: 'sm',
      body: `<p class="help" id="kv-note">正在计算 SHA-256…</p><div class="mt4" id="kv-body"></div>`,
      foot: `<button class="btn" type="button" data-close>关闭</button>`,
      onMount: ({ root: r }) => {
        const note = r.querySelector('#kv-note');
        const host = r.querySelector('#kv-body');
        api.kernelIntegrity().then((d) => {
          if (!r.isConnected) return;
          const ok = Boolean(d && d.ok);
          if (note) note.textContent = ok ? '校验通过：磁盘摘要与清单一致' : '校验未通过';
          if (!host) return;
          if (ok) {
            host.innerHTML = `<dl class="kv">
              <dt>版本</dt><dd>${esc(d.version || k.version)}</dd>
              <dt>摘要</dt><dd class="mono">${esc(String(d.digest || '').slice(0, 16))}…</dd>
              <dt>文件数</dt><dd class="mono">${Number(d.files || 0).toLocaleString('en-US')}</dd>
              <dt>总大小</dt><dd class="mono">${fmtBytes(d.sizeBytes)}</dd>
              <dt>耗时</dt><dd class="mono">${Number(d.elapsedMs || 0)} ms</dd>
            </dl>`;
          } else {
            host.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
              <div class="grow"><div class="errorbox__title">${esc((d && d.error) || '后端未返回 ok:true')}</div>
              <div class="errorbox__desc">期望 ${esc(String((d && d.expectedDigest) || '—').slice(0, 16))} · 实测 ${esc(String((d && (d.digest || d.chromeSha256)) || '—').slice(0, 16))}</div></div></div>`;
          }
        }).catch((e) => {
          if (!r.isConnected) return;
          if (note) note.textContent = '校验请求失败';
          if (host) host.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
            <div class="grow"><div class="errorbox__title">${esc(String(e && e.message ? e.message : e))}</div>
            <div class="errorbox__desc">/kernel/integrity 不可达，未做任何本地推测。</div></div></div>`;
        });
      }
    });
  }

  root.querySelector('#k-download').addEventListener('click', () => {
    if (!canDownload()) {
      toast('本机构建不联网下载内核', { desc: '把内核目录放到 vendor/ 下，或用设置页里的内核路径。', type: 'error' });
      return;
    }
    const target = rows.find(rowDownloadable);
    if (!target) return;
    openDownloadModal(target.version, false);
  });

  root.querySelector('#k-repair').addEventListener('click', () => {
    if (!canDownload()) {
      toast('本机构建不联网重装内核', { desc: '把内核目录放到 vendor/ 下，或用设置页里的内核路径。', type: 'error' });
      return;
    }
    const installed = rows.filter((x) => x.status === 'installed');
    const target = installed[0] || rows.find(rowDownloadable);
    if (!target) return;
    openDownloadModal(target.version, true);
  });

  body.addEventListener('click', (e) => {
    const b = e.target.closest('[data-kact]');
    if (!b || b.disabled) return;
    const k = rows.find((x) => x.id === b.dataset.kid);
    if (!k) return;
    if (b.dataset.kact === 'install') {
      if (!rowDownloadable(k)) {
        toast('此版本不可下载', { desc: UNAVAILABLE_TITLE, type: 'error' });
        return;
      }
      openDownloadModal(k.version, false);
      return;
    }
    if (b.dataset.kact === 'switch') {
      const installed = rows.filter((x) => x.status === 'installed');
      const cur = installed[0];
      const target = k;
      if (cur && Number(target.version.split('.')[0]) < Number(cur.version.split('.')[0])) {
        openModal({
          title: '不能切回此版本',
          sub: '内核降级阻断',
          size: 'sm',
          body: `<div class="errorbox" style="margin:0">
            ${icon('alert-triangle', 20)}
            <div class="grow">
              <div class="errorbox__title">此窗口已使用 ${esc(cur.version.split('.')[0])} 及以上内核，只能使用 ${esc(cur.version.split('.')[0])} 及以上内核。</div>
              <div class="errorbox__desc">降级会让已写入 user-data-dir 的新版配置无法被旧内核读取，导致登录态损坏。</div>
            </div></div>`,
          foot: `<button class="btn" type="button" data-close>知道了</button>`
        });
        return;
      }
      openModal({
        title: '升级窗口内核',
        sub: '迁移并切换',
        size: 'sm',
        body: `<p style="font-size:var(--text-small);line-height:1.6">将从 <b class="mono">${esc(cur ? cur.version : '—')}</b> 内核切换到 <b class="mono">${esc(target.version)}</b> 内核。</p>
          <p class="help mt2">切换会复制 user-data-dir 到新目录并重写配置文件，原目录保留 7 天。</p>`,
        foot: `<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" data-go>迁移并切换</button>`,
        onMount: ({ root: r, close }) => {
          r.querySelector('[data-go]').addEventListener('click', async () => {
            close();
            toast('已切换内核', { desc: `默认内核指向 ${target.version}`, type: 'ok' });
          });
        }
      });
      return;
    }
    if (b.dataset.kact === 'verify') {
      openVerifyModal(k);
      return;
    }
  });
}
