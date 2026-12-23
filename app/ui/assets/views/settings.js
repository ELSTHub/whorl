/* views/settings.js — 视图 8：设置（主题 / 服务地址 / 缓存 / 清理 / 上限 / 开机自启 / 快捷键）。
 *
 * 这一页的纪律（审计口径）：**能存不算生效**。
 *
 * 后端 PUT /settings 收下的 7 个偏好项（cacheDir / cleanCycle / diskLimit /
 * memoryLimit / autoStart / shortcut / ipCheckService）core 只落盘、不读取
 * （model.Settings 的注释就写着「UI 偏好，core 只存不用」，server.settingsView 原样回传）。
 * 所以每一个都必须当场标注「当前版本仅保存，不生效」，不许让用户以为它在起作用。
 *
 * 另外三处历史遗留的"假动作"已经拆掉：
 *   - 「立即清理」以前 sleep(700) 然后写死「删除 9.3 GB / 4,108 个文件」——
 *     后端根本没有清理端点（GET/PUT /settings 之外没有 /cache 或 /clean 路由），
 *     现在如实说明并禁用按钮；
 *   - 缓存目录选择器以前只弹「由 Electron 提供」——现在按钮禁用 + 显示真实目录；
 *   - 快捷键输入框以前 readonly 且无录制器——现在有最小录制器，并且明确写了不生效。
 */

import { api, state, setBaseUrl, setApiKey, setMockMode } from '../api.js';
import { getUiConfig, isDesktopShell, shellKind, setUiConfig } from '../host.js';
import { icon } from '../icons.js';
import { esc, toast } from '../ui.js';

/* 「关闭窗口时最小化到托盘」的本地持久化键。
 * 后端没有这个字段（model.Settings 里没有 minimizeToTray），桌面壳 src/main.js
 * 用的是它自己的 MINIMIZE_TO_TRAY_DEFAULT 常量，preload 只暴露了 ui:config 的读取、
 * 没有 setter。所以这里存 localStorage，并在文案里写清现状。 */
const LS_MINIMIZE = 'whorl.minimizeToTray';

function readMinimizePref() {
  try {
    const v = localStorage.getItem(LS_MINIMIZE);
    return v === null ? true : v === '1';
  } catch (e) {
    return true;
  }
}

function writeMinimizePref(on) {
  try { localStorage.setItem(LS_MINIMIZE, on ? '1' : '0'); } catch (e) { /* 存储不可用：仅本次会话 */ }
}

/* 桌面壳当前的真实取值（有壳才有）：经 host.js 的 getUiConfig() 读 { minimizeToTray }。
 * 纯 Web 模式没有桌面壳，返回 null，调用方据此决定文案，不去猜。 */
async function desktopConfig() {
  if (!isDesktopShell()) return null;
  try {
    const cfg = await getUiConfig();
    return cfg && cfg.shell !== 'web' ? cfg : null;
  } catch (e) {
    return null;
  }
}

/* 按键事件 → "Ctrl+Shift+O" 这种串。只认修饰键 + 一个主键，Esc 取消。 */
function comboOf(e) {
  const mods = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.metaKey) mods.push('Meta');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');
  const k = e.key;
  if (!k || ['Control', 'Meta', 'Alt', 'Shift'].includes(k)) return '';
  if (k.length === 1) return mods.concat(k.toUpperCase()).join('+');
  const named = { ' ': 'Space', ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right', Escape: 'Esc' };
  return mods.concat(named[k] || k).join('+');
}

export async function renderSettings(root) {
  let st = {};
  try { st = await api.getSettings(); } catch (e) { st = {}; }
  const desk = await desktopConfig();

  /* 本机 HOME（后端 settingsView 的 home 字段）。清理说明要指到真实路径上，
     不写 <home> 让用户自己猜。 */
  const home = st.home || '';
  const profileDir = home ? `${home}/profiles` : '<WHORL_HOME>/profiles';
  const cacheDirShown = st.cacheDir || '（未设置，内核用自身的 default 缓存目录）';

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">设置</h1>
          <p class="view__sub">本机客户端偏好。带「仅保存」标注的项当前只写进 main-store.json，不影响内核行为；与团队云端的配置不互通。</p>
        </div>
      </div>

      <div class="fieldset">
        <div class="fieldset__head"><span class="fieldset__title">外观</span><span class="fieldset__hint">用户配置</span></div>
        <div class="switch-grid">
          <div class="field">
            <span class="field__label">主题</span>
            <div class="segmented" id="s-theme" role="group" aria-label="主题">
              <button type="button" data-theme="dark" aria-pressed="true">深色</button>
              <button type="button" data-theme="light" aria-pressed="false" disabled title="亮色主题待内核 132 提供变量表">浅色</button>
              <button type="button" data-theme="auto" aria-pressed="false" disabled>跟随系统</button>
            </div>
            <div class="field__desc">当前构建只提供深色；浅色变量表随内核 132 一起发布。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-shortcut">全局快捷键</label>
            <div class="field__row">
              <input class="input input--mono" id="s-shortcut" value="${esc(st.shortcut || 'Ctrl+Shift+O')}" readonly
                aria-describedby="s-shortcut-help" placeholder="点这里再按组合键">
              <button class="btn" type="button" id="s-shortcut-record">${icon('key', 16)}<span>录制</span></button>
            </div>
            <div class="field__desc" id="s-shortcut-help">点「录制」后按组合键（Esc 取消）。当前版本仅保存，不生效：core 不读这个值，桌面壳也没有注册全局快捷键，保存后不会真的唤起切换面板。</div>
          </div>
        </div>
      </div>

      <div class="fieldset">
        <div class="fieldset__head"><span class="fieldset__title">连接</span></div>
        <div class="fieldset__grid">
          <div class="field">
            <label class="field__label" for="s-base">本机服务地址</label>
            <input class="input input--mono" id="s-base" value="${esc(state.baseUrl)}" placeholder="http://127.0.0.1:52800">
            <div class="field__desc">app/core 的监听地址。改动后立即用新地址重连。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-apikey">API Key</label>
            <input class="input input--mono" id="s-apikey" value="${esc(state.apiKey)}" autocomplete="off">
            <div class="field__desc">本机 API 请求使用的 Bearer 密钥；与桌面壳握手注入的值一致。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-ipcheck">IP 检测服务</label>
            <div class="select-wrap" style="width:100%">
              <select id="s-ipcheck" style="width:100%">
                <option value="https://ip-api.com/json">ip-api.com · 免费</option>
                <option value="https://ipinfo.io/json">ipinfo.io · 需 token</option>
                <option value="https://api.ip.sb/geoip">ip.sb · 国内可直连</option>
              </select>
            </div>
            <div class="field__desc">当前版本仅保存，不生效：core 的出口检测（internal/proxy）走的是写死的 ip-api 地址，不读这一项。</div>
          </div>
          <div class="field">
            <span class="field__label">数据模式</span>
            <div class="segmented" id="s-mode" role="group" aria-label="数据模式">
              <button type="button" data-m="auto" aria-pressed="${state.mockMode === 'auto'}">自动回落</button>
              <button type="button" data-m="off" aria-pressed="${state.mockMode === 'off'}">只连后端</button>
              <button type="button" data-m="on" aria-pressed="${state.mockMode === 'on'}">离线演示</button>
            </div>
            <div class="field__desc">自动回落：请求 8s 超时或失败时使用内置数据，重连成功后自动恢复。</div>
          </div>
        </div>
      </div>

      <div class="fieldset">
        <div class="fieldset__head">
          <span class="fieldset__title">存储</span>
          <span class="fieldset__hint">本机版只保存偏好，不做磁盘管理</span>
        </div>
        <div class="fieldset__grid">
          <div class="field field--full">
            <label class="field__label" for="s-cache">缓存目录</label>
            <div class="field__row">
              <input class="input input--mono" id="s-cache" value="${esc(st.cacheDir || '')}" placeholder="（未设置）">
              <button class="btn" type="button" id="s-pick" disabled title="目录选择器由桌面外壳提供，当前版本未接入">${icon('folder-open', 16)}<span>选择</span></button>
            </div>
            <div class="field__desc">按钮已禁用：目录选择器只有 Electron 外壳能提供，当前版本没有对应 IPC。可以直接编辑上面的输入框。</div>
            <div class="panel mt2"><div class="panel__body">
              <dl class="kv">
                <dt>当前实际缓存目录</dt><dd>${esc(cacheDirShown)}</dd>
                <dt>环境数据目录</dt><dd>${esc(profileDir)}</dd>
              </dl>
            </div></div>
            <div class="field__desc">上一行是 GET /settings 回传的 cacheDir 原值。当前版本仅保存，不生效：内核启动时用的是 <code class="mono">--user-data-dir=&lt;home&gt;/profiles/&lt;id&gt;</code>，不读这一项。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-cycle">清理周期</label>
            <div class="select-wrap" style="width:100%">
              <select id="s-cycle" style="width:100%">
                ${[1, 3, 7, 14, 30].map((d) => `<option value="${d}" ${Number(st.cleanCycle) === d ? 'selected' : ''}>每 ${d} 天清理一次</option>`).join('')}
                <option value="0" ${Number(st.cleanCycle) === 0 ? 'selected' : ''}>不自动清理</option>
              </select>
            </div>
            <div class="field__desc">当前版本仅保存，不生效：没有任何定时任务读这个值，本机也不会自动清理 browser-cache。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-disk">磁盘上限</label>
            <div class="field__row">
              <input class="input input--mono" id="s-disk" type="number" value="${st.diskLimit || 40}" min="5" max="500">
              <span class="help">GB</span>
            </div>
            <div class="field__desc">当前版本仅保存，不生效：core 不统计磁盘占用，也不会因为超限暂停新建环境。</div>
          </div>
          <div class="field">
            <label class="field__label" for="s-mem">单个环境内存上限</label>
            <div class="field__row">
              <input class="input input--mono" id="s-mem" type="number" value="${st.memoryLimit || 3072}" min="512" max="16384" step="256">
              <span class="help">MB</span>
            </div>
            <div class="field__desc">当前版本仅保存，不生效：内核不会被降优先级，也不会在超限时提示。</div>
          </div>
          <div class="field field--full">
            <div class="row" style="justify-content:space-between">
              <span class="mono muted">磁盘占用：本机版不统计</span>
              <button class="btn btn--sm" type="button" id="s-clean" disabled
                title="后端没有清理端点，本机版不支持一键清理">${icon('trash', 16)}<span>立即清理</span></button>
            </div>
            <div class="field__desc">本机版暂不支持一键清理：app/core 只有 <code class="mono">GET/PUT /settings</code>，没有 /cache 或 /clean 端点，点下去没有任何后端请求可发。</div>
            <div class="field__desc">要清缓存请先 <code class="mono">./stop.sh</code> 停掉内核，再手动删 <code class="mono">${esc(profileDir)}</code> 下对应环境的目录（Cache / Code Cache 在 <code class="mono">&lt;环境&gt;/Default/</code> 里，删目录会一起带走 Cookie，介意就只删这两个子目录）。</div>
          </div>
        </div>
      </div>

      <div class="fieldset">
        <div class="fieldset__head">
          <span class="fieldset__title">启动</span>
          <span class="fieldset__hint">桌面版行为，静态页面下只有「最小化到托盘」可本地保存</span>
        </div>
        <div class="switch-grid">
          <label class="switch-row">
            <input type="checkbox" id="s-boot" ${st.autoStart ? 'checked' : ''}>
            <span class="switch-row__text">
              <span class="switch__t">开机自启</span>
              <span class="switch-row__d">随系统登录启动 Whorl 托盘进程。当前版本仅保存，不生效：core 不读这个值，桌面壳也没有调用 Electron 的开机自启接口。</span>
            </span>
          </label>
          <label class="switch-row">
            <input type="checkbox" id="s-minimize" ${readMinimizePref() ? 'checked' : ''}>
            <span class="switch-row__text">
              <span class="switch__t">关闭窗口时最小化到托盘</span>
              <span class="switch-row__d" id="s-minimize-d">保持环境进程运行，同步不中断。仅桌面版生效。</span>
            </span>
          </label>
        </div>
      </div>

      <div class="row" style="justify-content:flex-end;gap:var(--s2)">
        <button class="btn" type="button" id="s-cancel">放弃改动</button>
        <button class="btn btn--primary" type="button" id="s-save">保存设置</button>
      </div>
    </div>`;

  root.querySelector('#s-ipcheck').value = st.ipCheckService || 'https://ip-api.com/json';

  /* 「最小化到托盘」的现状写实：Electron 壳读自己的常量，没有 IPC setter；
   Tauri 壳经 invoke('set_ui_config', { minimizeToTray }) 实时生效。 */
  const minNote = root.querySelector('#s-minimize-d');
  const baseNote = '保持环境进程运行，同步不中断。仅桌面版生效。';
  minNote.textContent = desk
    ? (shellKind() === 'tauri'
      ? `${baseNote}桌面壳当前实际值：${desk.minimizeToTray ? '开' : '关'}；保存设置时会同步到 Tauri 壳。`
      : `${baseNote}桌面壳当前实际值：${desk.minimizeToTray ? '开' : '关'}；本开关只保存本地偏好，壳尚未读取该键（无对应 IPC），切换要等桌面版接入。`)
    : `${baseNote}当前是静态页面，没有桌面壳，本开关只做本地保存。`;

  root.querySelector('#s-mode').addEventListener('click', (e) => {
    const b = e.target.closest('[data-m]');
    if (!b) return;
    root.querySelectorAll('#s-mode button').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
    setMockMode(b.dataset.m);
    toast('数据模式已切换', {
      desc: b.dataset.m === 'on' ? '正在使用内置演示数据' : b.dataset.m === 'off' ? '只连本机服务，失败时直接报错' : '优先连本机服务，失败回落演示数据',
      type: 'ok'
    });
    if (b.dataset.m === 'on') state.degraded = true;
  });

  /* ── 快捷键录制器 ──
   * 只是把组合键**记下来**（写回输入框，保存时随 PUT /settings 落库）。
   * 录完会明确提示"不生效"，免得用户以为按一下就能唤起面板。 */
  const scInput = root.querySelector('#s-shortcut');
  const scBtn = root.querySelector('#s-shortcut-record');
  let recording = false;

  const stopRecord = () => {
    recording = false;
    scBtn.setAttribute('aria-pressed', 'false');
    scBtn.innerHTML = `${icon('key', 16)}<span>录制</span>`;
  };

  scBtn.addEventListener('click', () => {
    recording = !recording;
    if (recording) {
      scBtn.setAttribute('aria-pressed', 'true');
      scBtn.innerHTML = `${icon('key', 16)}<span>按下组合键…</span>`;
      scInput.focus();
      toast('正在录制快捷键', { desc: '按下组合键即写入，Esc 取消', type: 'info', ms: 2500 });
    } else {
      stopRecord();
    }
  });

  scInput.addEventListener('keydown', (e) => {
    if (!recording) return;
    e.preventDefault();
    if (e.key === 'Escape') {
      stopRecord();
      toast('已取消录制', { type: 'info', ms: 1800 });
      return;
    }
    const combo = comboOf(e);
    if (!combo || !/[+]/.test(combo)) {
      // 只按了一个普通键：修饰键还没按下，继续等（不写入 "O" 这种无修饰的组合）
      return;
    }
    scInput.value = combo;
    stopRecord();
    toast('已记录组合键', { desc: `${combo} 会在点「保存设置」时写入偏好；当前版本不生效`, type: 'ok' });
  });

  /* 缓存目录选择器：按钮禁用，点了也没有任何事发生（disabled 不派发 click）。
     这里不再挂"由 Electron 提供"的假 toast —— 说明已经写在按钮的 title 和下方灰字里。 */

  root.querySelector('#s-cancel').addEventListener('click', () => {
    renderSettings(root);
    toast('已放弃改动', { type: 'info', ms: 2000 });
  });

  root.querySelector('#s-save').addEventListener('click', async (e) => {
    const btn = e.currentTarget;
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    btn.innerHTML = '<span class="btn__spinner"></span><span>保存中</span>';

    const base = root.querySelector('#s-base').value.trim();
    const key = root.querySelector('#s-apikey').value.trim();
    if (base) setBaseUrl(base);
    if (key) setApiKey(key);

    /* 「最小化到托盘」不进 PUT /settings：后端 model.Settings 没有这个字段，
       发过去会被 settingsPatch 忽略（它只解 9 个指针字段）。存本地。
       Tauri 壳额外调用 invoke('set_ui_config') 让配置实时生效。 */
    const minimize = root.querySelector('#s-minimize').checked;
    writeMinimizePref(minimize);
    if (shellKind() === 'tauri') {
      try { await setUiConfig({ minimizeToTray: minimize }); } catch (e) { /* 壳未就绪：本地偏好仍在 */ }
    }

    let saved = null;
    let failed = null;
    try {
      saved = await api.saveSettings({
        ipCheckService: root.querySelector('#s-ipcheck').value,
        cacheDir: root.querySelector('#s-cache').value.trim(),
        cleanCycle: Number(root.querySelector('#s-cycle').value),
        diskLimit: Number(root.querySelector('#s-disk').value),
        memoryLimit: Number(root.querySelector('#s-mem').value),
        autoStart: root.querySelector('#s-boot').checked,
        shortcut: scInput.value.trim(),
        theme: 'dark'
      });
    } catch (err) {
      failed = err;
    }

    btn.disabled = false;
    btn.removeAttribute('aria-busy');
    btn.innerHTML = '保存设置';

    if (failed) {
      // 失败必须显示失败：以前这里不管 API 结果都弹「设置已保存」。
      toast('设置保存失败', { desc: String(failed.message || failed), type: 'error' });
      return;
    }
    const note = saved && saved.shortcut ? `快捷键 ${saved.shortcut} 已记录（不生效）` : '本机配置写入 main-store.json';
    toast('设置已保存', {
      desc: `${note}；带「仅保存」标注的项不会影响内核行为`,
      type: 'ok'
    });
  });

  root.querySelector('#s-theme').addEventListener('click', (e) => {
    const b = e.target.closest('[data-theme]');
    if (!b || b.disabled) return;
    root.querySelectorAll('#s-theme button').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
  });
}
