/* onboarding.js — 首次启动内核缺失引导（零构建原生 ESM，WebKitGTK / WKWebView / WebView2 通用）。
 *
 * 行为：
 *   - 非演示模式且本会话没点过「暂不安装」时，读 GET /kernel/versions；
 *   - 本地已有可用内核 → 静默返回；
 *   - 缺失 → 弹「一键下载并安装内核」：POST /kernel/download 建 job，轮询
 *     GET /kernel/download/{jobId} 推进度；也提供「前往内核管理手动指定」与「暂不安装」。
 */

import { api, state } from './api.js';
import { icon } from './icons.js';
import { esc, openModal, toast } from './ui.js';

const SESSION_DISMISS = 'whorl.kernelOnboardingDismissed';
const POLL_MS = 500;
const POLL_MAX_MS = 15 * 60 * 1000;

const STAGE_LABEL = {
  download: '下载中',
  verify: 'SHA256 校验',
  extract: '解压安装',
  install: '解压安装'
};

function fmtBytes(n) {
  if (!Number.isFinite(n) || n <= 0) return '0 B';
  const unit = ['B', 'KB', 'MB', 'GB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < unit.length - 1) { v /= 1024; i += 1; }
  return (i ? v.toFixed(1) : String(Math.round(v))) + ' ' + unit[i];
}

function dismissedThisSession() {
  try { return sessionStorage.getItem(SESSION_DISMISS) === '1'; } catch (e) { return false; }
}

function rememberDismiss() {
  try { sessionStorage.setItem(SESSION_DISMISS, '1'); } catch (e) { /* 存储不可用：仅不记忆 */ }
}

/* 可用内核判定：后端首行永远是「当前内核」占位（installed:true），
   必须同时看 path 非空与 sizeBytes > 0 才算磁盘上真有文件。 */
function hasUsableKernel(rows) {
  return (rows || []).some((k) => k && k.installed && k.path && Number(k.sizeBytes) > 0);
}

function downloadable(rows) {
  return (rows || []).find((k) => k && (k.available === true || k.downloadReady === true)) || null;
}

function stageLabel(d) {
  const stages = Array.isArray(d.stages) ? d.stages : [];
  const running = stages.find((s) => s.state === 'running');
  if (running && STAGE_LABEL[running.name]) return STAGE_LABEL[running.name];
  const lastDone = [...stages].reverse().find((s) => s.state === 'done');
  if (lastDone && STAGE_LABEL[lastDone.name]) return STAGE_LABEL[lastDone.name];
  if (STAGE_LABEL[d.state]) return STAGE_LABEL[d.state];
  return '处理中';
}

function openGuide(rows, target) {
  const version = target ? target.version : '';
  const sizeText = target && Number(target.size) > 0 ? `${target.size} MB` : '';

  let timer = null;
  let stopped = false;
  const startedAt = Date.now();
  const stop = () => {
    stopped = true;
    if (timer) { clearTimeout(timer); timer = null; }
  };

  openModal({
    title: '首次启动 · 下载 Chromium 内核',
    sub: '未检测到本地可用的 Chromium 内核，需要先下载一份才能启动环境。',
    size: 'sm',
    body: `
      <div class="row" style="gap:var(--s2);align-items:flex-start;margin-bottom:var(--s4)">
        <span style="color:var(--accent)">${icon('cpu', 20)}</span>
        <div class="grow">
          <div style="font-size:var(--text-small);line-height:1.6">
            ${target
              ? `将按当前平台自动下载内核 <b class="mono">${esc(version)}</b>${sizeText ? `（约 ${esc(sizeText)}）` : ''}，下载完成后自动校验 SHA256 并解压安装。`
              : '本机构建未提供可下载的内核清单，无法自动下载；请前往内核管理手动指定内核目录。'}
          </div>
          <div class="help mt2">下载与校验由本机后端完成（POST /kernel/download），不经过第三方镜像。</div>
        </div>
      </div>
      <div id="ko-progress" hidden>
        <div class="progress"><i id="ko-bar" style="width:0%"></i></div>
        <p class="help mt2" id="ko-note">准备下载…</p>
      </div>
      <div id="ko-err" class="mt4" hidden></div>
      <div id="ko-done" class="mt4" hidden></div>`,
    foot: `
      <button class="btn" type="button" data-ko="later">暂不安装</button>
      <span class="spacer"></span>
      <button class="btn" type="button" data-ko="manual">前往内核管理手动指定</button>
      <button class="btn btn--primary" type="button" data-ko="download" ${target ? '' : 'disabled'}>${icon('download', 16)}<span>一键下载并安装内核</span></button>`,
    onClose: stop,
    onMount: ({ root: r, close }) => {
      const prog = r.querySelector('#ko-progress');
      const bar = r.querySelector('#ko-bar');
      const note = r.querySelector('#ko-note');
      const errBox = r.querySelector('#ko-err');
      const doneBox = r.querySelector('#ko-done');
      const dlBtn = r.querySelector('[data-ko="download"]');
      const manualBtn = r.querySelector('[data-ko="manual"]');
      const laterBtn = r.querySelector('[data-ko="later"]');

      const showError = (msg, extra) => {
        stop();
        if (dlBtn && r.isConnected) {
          dlBtn.disabled = !target;
          dlBtn.innerHTML = `${icon('refresh-cw', 16)}<span>重试下载</span>`;
        }
        if (note && r.isConnected) note.textContent = '安装失败';
        if (errBox && r.isConnected) {
          errBox.hidden = false;
          errBox.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
            <div class="grow"><div class="errorbox__title">${esc(msg)}</div>
            ${extra ? `<div class="errorbox__desc">${esc(extra)}</div>` : ''}</div></div>`;
        }
      };

      async function tick(jobId) {
        if (stopped) return;
        if (Date.now() - startedAt > POLL_MAX_MS) {
          showError('下载超时', '15 分钟内没有到达终态，已停止轮询；可稍后在内核管理页查看。');
          return;
        }
        let d = null;
        try {
          d = await api.getKernelDownload(jobId);
        } catch (e) {
          showError(String(e && e.message ? e.message : e));
          return;
        }
        if (stopped || !r.isConnected) return;
        if (!d) { showError('任务状态为空', '后端没有返回 job 状态。'); return; }

        const pct = Number.isFinite(Number(d.percent))
          ? Math.max(0, Math.min(100, Math.round(Number(d.percent))))
          : 0;
        if (bar) bar.style.width = pct + '%';
        if (note) {
          const bytes = Number(d.totalBytes) > 0
            ? ` · ${fmtBytes(Number(d.downloadedBytes))} / ${fmtBytes(Number(d.totalBytes))}`
            : '';
          note.textContent = `${stageLabel(d)}（${pct}%）${bytes}`;
        }

        if (d.state === 'done') {
          stop();
          if (prog) prog.hidden = true;
          if (doneBox) {
            doneBox.hidden = false;
            doneBox.innerHTML = `<div class="errorbox" style="margin:0">${icon('check-circle', 20)}
              <div class="grow"><div class="errorbox__title">内核已安装并校验通过</div>
              <div class="errorbox__desc">${esc([version, d.installedPath || '', fmtBytes(Number(d.totalBytes))].filter(Boolean).join(' · '))}</div></div></div>`;
          }
          if (dlBtn) dlBtn.hidden = true;
          if (manualBtn) manualBtn.textContent = '完成';
          if (laterBtn) laterBtn.hidden = true;
          toast('内核已就绪', { desc: [version, d.installedPath || ''].filter(Boolean).join(' · '), type: 'ok' });
          return;
        }
        if (d.state === 'failed') {
          showError(d.error || '后端返回 failed 但没有 error 字段', d.computedSha256 ? `实测 sha256 ${d.computedSha256}` : '');
          return;
        }
        timer = setTimeout(() => { tick(jobId); }, POLL_MS);
      }

      async function startDownload() {
        if (!target) return;
        stop();
        stopped = false;
        if (errBox) errBox.hidden = true;
        if (prog) prog.hidden = false;
        if (bar) bar.style.width = '0%';
        if (note) note.textContent = '正在提交下载任务…';
        if (dlBtn) {
          dlBtn.disabled = true;
          dlBtn.innerHTML = '<span class="btn__spinner"></span><span>下载中</span>';
        }
        try {
          const job = await api.startKernelDownload(version);
          if (stopped || !r.isConnected) return;
          if (!job || !job.jobId) throw new Error('后端没有返回 jobId');
          if (job.state === 'failed') throw new Error(job.error || '下载任务创建失败');
          if (note) note.textContent = '下载中（0%）';
          await tick(job.jobId);
        } catch (e) {
          if (!r.isConnected) return;
          showError(String(e && e.message ? e.message : e));
        }
      }

      r.addEventListener('click', (e) => {
        const b = e.target.closest('[data-ko]');
        if (!b || b.disabled) return;
        if (b.dataset.ko === 'later') {
          rememberDismiss();
          stop();
          close();
          return;
        }
        if (b.dataset.ko === 'manual') {
          stop();
          close();
          location.hash = '#/kernel';
          return;
        }
        if (b.dataset.ko === 'download') {
          startDownload();
        }
      });
    }
  });
}

let started = false;

/** 启动后非阻塞调用一次：检测内核缺失时提示下载。 */
export async function maybeShowKernelOnboarding() {
  if (started) return false;
  started = true;
  if (state.mockMode === 'on') return false;
  if (dismissedThisSession()) return false;
  let rows = [];
  try {
    rows = await api.kernelVersions();
  } catch (e) {
    return false;
  }
  /* 后端不可达时 call() 已回落 mock；演示数据不代表本机内核状态，不据此弹引导。 */
  if (state.degraded) return false;
  if (hasUsableKernel(rows)) return false;
  openGuide(rows, downloadable(rows));
  return true;
}
