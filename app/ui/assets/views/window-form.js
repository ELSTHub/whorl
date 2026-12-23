/* views/window-form.js — 创建 / 编辑窗口抽屉：三段表单。字段名照 artifacts/REPORT.md §5.2。 */

import { api, seed } from '../api.js';
import { newWindowModel } from '../window-defaults.js';
import { icon } from '../icons.js';
import {
  $, $$, esc, toast, combo, openDrawer, sectionTitle, sleep
} from '../ui.js';

const TABS = [
  { id: 'base', label: '基础信息', n: '01' },
  { id: 'prefs', label: '偏好开关', n: '02' },
  { id: 'fp', label: '指纹信息', n: '03' }
];

/* 本机版没有云端：这 8 项的语义是「该类型数据是否进入导出/导入包」，
   对应 GET /windows/{id}/export?types=… 与 POST /windows/{id}/import。
   key 与 core 的 model.Window 字段一一对应，别改名。 */
const SWITCH_SYNC = [
  ['bookSyncSwitch', '书签', '导出/导入时包含收藏夹（本机版无云端同步）'],
  ['historySyncSwitch', '历史记录', '导出/导入时包含浏览历史（本机版无云端同步）'],
  ['labelSyncSwitch', '活动标签', '导出/导入时包含打开中的标签页（本机版无云端同步）'],
  ['cookieSyncSwitch', 'Cookie', '导出/导入时包含 Cookie（本机版无云端同步）'],
  ['passwordSyncSwitch', '密码/表单', '导出/导入时包含已保存账号与表单填充（本机版无云端同步）'],
  ['dbSyncSwitch', 'IndexedDB', '导出/导入时包含 IndexedDB 库（本机版无云端同步）'],
  ['storageSyncSwitch', 'Local Storage', '导出/导入时包含 localStorage 键值（本机版无云端同步）'],
  ['sessionSyncSwitch', 'Session', '导出/导入时包含 sessionStorage 与恢复态（本机版无云端同步）']
];

const CLEAN = [
  ['startupCacheCleanSwitch', '清理缓存'],
  ['startupCookieCleanSwitch', '清理 Cookie'],
  ['startupStorageCleanSwitch', '清理本地存储']
];

const ANCHORS = [
  ['TOP_LEFT', '左上'], ['TOP_RIGHT', '右上'], ['CUSTOM', '自定义'],
  ['LEFT', '左'], ['', ''], ['RIGHT', '右'],
  ['BOTTOM_LEFT', '左下'], ['BOTTOM_RIGHT', '右下']
];

const OS_OPTIONS = [
  { code: 'windows', label: 'Windows' },
  { code: 'macos', label: 'macOS' },
  { code: 'linux', label: 'Linux' }
];

/* 运行档位：stealth 走原生指纹内核（aliasmode-chromium），daily 走系统 Chrome/Edge 且零注入。 */
const PROFILE_MODES = [
  ['stealth', 'Stealth（养号防关联 · aliasmode-chromium）',
    '原生 C++ persona：独立指纹、代理、时区与语言对齐；默认零 CDP，数据目录独立。'],
  ['daily', 'Daily（日常主力 · 系统 Chrome/Edge）',
    '直接启动本机官方 Chrome / Edge：不加载注入扩展、不输出 --fingerprint*、不改写 Preferences；找不到系统浏览器时打开会给出处理提示。']
];

const OS_VERSION = {
  windows: ['Windows 11 23H2', 'Windows 11 24H2', 'Windows 10 22H2'],
  macos: ['macOS 15.1 Sequoia', 'macOS 14.5 Sonoma', 'macOS 13.6 Ventura'],
  linux: ['Ubuntu 24.04', 'Ubuntu 22.04', 'Debian 12']
};

/* 品牌：value 必须与 internal/fpgen 的 brandTiers 字面量一致（大小写不敏感，
   但保持一致最省事）。后端按它拼 UA 尾部后缀，并在 UA 不是手工值时整体重算。 */
const BRANDS = [
  { value: 'Chrome', label: 'Chrome（无 UA 后缀）', version: '150.0.0.0' },
  { value: 'Edge', label: 'Edge（ Edg/ 后缀）', version: '150.0.0.0' },
  { value: 'Opera', label: 'Opera（ OPR/ 后缀）', version: '118.0.0.0' },
  { value: 'Vivaldi', label: 'Vivaldi（ Vivaldi/ 后缀）', version: '6.9.3447.41' }
];

const brandMeta = (v) => BRANDS.find((b) => b.value === v) || null;

/* 触控形态三档（data-field="touchDeviceType"，后端 model.TouchDeviceType）。
 *
 * 为什么这个下拉必须存在，而不是让 maxTouchPoints 一个字段决定一切：
 * 「10 个触点」在 Windows 上同时对应触屏笔记本、纯触屏平板、接了鼠标的二合一。
 * Blink 的 (pointer: …) 只报**一个**主指针：
 *   触屏笔记本 / 二合一接鼠标 → (pointer: fine)=true, (pointer: coarse)=false
 *   纯触屏平板（无鼠标）      → (pointer: coarse)=true, (pointer: fine)=false
 * 两者互斥，且 Windows 的 UA-CH / navigator.platform 在这两种设备上完全相同 ——
 * 内核无从判断，只能由用户显式说明"。auto 给出常见形态（见 TouchDeviceOf），
 * 判错了就在这里改一档，不用去动 CLI 参数。 */
const TOUCH_DEVICE_MODES = [
  ['auto', '自动判断（默认）',
    '按屏幕档位 / 缩放 / 核数推形态：1920 起或高缩放判触屏笔记本，小低分屏 + 低核数判平板'],
  ['laptop', '触屏笔记本 / 二合一接鼠标',
    '主指针报 fine（鼠标），同时保留 coarse 能力：pointer:fine=true、pointer:coarse=false、any-pointer 两者皆 true、hover:hover'],
  ['tablet', '触屏平板（无鼠标）',
    '主指针报 coarse，无 fine 能力，无 hover：pointer:coarse=true、pointer:fine=false、any-pointer:fine=false、hover:none']
];

/* touchDeviceField 渲染「触控形态」下拉。
 *
 * 仅当 maxTouchPoints > 0 时显示 —— 0 触点的机器上这个字段没有任何作用
 * （后端只在 maxTouchPoints>0 时才读它），常显只会让人以为它管得着什么。
 * 显示状态由 bindTouchDevice 跟着「触控点数」下拉实时切换。 */
function touchDeviceField(m) {
  const on = Number(m.maxTouchPoints) > 0;
  const cur = m.touchDeviceType || 'auto';
  return `
        <div class="field" id="f-touchdev-wrap" ${on ? '' : 'hidden'}>
          <label class="field__label" for="f-touchdev">触控形态</label>
          <div class="select-wrap">
            <select id="f-touchdev" data-field="touchDeviceType" style="width:100%">
              ${TOUCH_DEVICE_MODES.map(([v, label]) => `<option value="${v}" ${cur === v ? 'selected' : ''}>${esc(label)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
          <div class="field__desc" id="f-touchdev-help">${
            esc((TOUCH_DEVICE_MODES.find(([v]) => v === cur) || TOUCH_DEVICE_MODES[0])[2])
          }</div>
        </div>`;
}

/* bindTouchDevice 让「触控形态」跟着「触控点数」联动：0 点隐藏、>0 显示，
   并在切换档位时把该档的读数说明换掉（三种形态的差异全在那一行字里，
   不写清用户只能靠试）。 */
function bindTouchDevice(root) {
  const touch = root.querySelector('[data-field="maxTouchPoints"]');
  const wrap = root.querySelector('#f-touchdev-wrap');
  const sel = root.querySelector('#f-touchdev');
  const help = root.querySelector('#f-touchdev-help');
  if (!touch || !wrap || !sel || !help) return;
  const syncVisible = () => {
    const v = touch.value;
    wrap.hidden = v === 'maxTouchPointsOff' || !(Number(v) > 0);
  };
  const syncHelp = () => {
    const hit = TOUCH_DEVICE_MODES.find(([v]) => v === sel.value) || TOUCH_DEVICE_MODES[0];
    help.textContent = hit[2];
  };
  touch.addEventListener('change', syncVisible);
  sel.addEventListener('change', syncHelp);
  syncVisible();
  syncHelp();
}

/* bindProfileMode 只更新档位说明文字；值本身由 data-field="profileMode" 走通用收集。 */
function bindProfileMode(root) {
  const sel = root.querySelector('#f-profilemode');
  const help = root.querySelector('#profilemode-help');
  if (!sel || !help) return;
  const sync = () => {
    const hit = PROFILE_MODES.find(([v]) => v === sel.value) || PROFILE_MODES[0];
    help.textContent = hit[2];
  };
  sel.addEventListener('change', sync);
  sync();
}

/* UA 后缀清洗：把已有 UA 尾部品牌标记摘掉。用于"改品牌后先看一眼会变成什么"，
   真正的落库值仍由服务端 fpgen.DeriveUserAgent 算（保存后回读以服务端为准）。 */
function stripBrandSuffix(ua) {
  return String(ua || '')
    .replace(/\s+Edg\/[0-9.]+$/, '')
    .replace(/\s+OPR\/[0-9.]+$/, '')
    .replace(/\s+Vivaldi\/[0-9.]+$/, '');
}

/* 定位四档 → 后端两个字段（location + locationAssable）的映射。
 *
 * 为什么是四档而不是三档：后端默认值是 ask/prompt（model.DefaultWindowFingerprint）。
 * 只给「跟随代理 / 手动 / 拒绝」三档时，编辑一个默认环境会因为"没有一档对得上"
 * 而落到第一项，一次保存就把 ask 静默改写成 allow。第四档就是给这个默认值留的位置。 */
const LOCATION_MODES = [
  ['autoIp', '跟随代理出口', 'allow', 'autoIpMatch',
    'permissions 报 granted，坐标用代理出口的城市级经纬度；代理没返回坐标时不编造（页面收到 POSITION_UNAVAILABLE）'],
  ['manual', '手动坐标', 'allow', 'manualLocation',
    'permissions 报 granted，坐标用下面手填的经纬度。代理换城市也不会跟着变'],
  ['ask', '原生询问（默认）', 'ask', 'autoIpMatch',
    'permissions 报 prompt，getCurrentPosition 完全走浏览器原生（会弹框）'],
  ['deny', '拒绝定位', 'deny', 'autoIpMatch',
    'permissions 报 denied，getCurrentPosition 走 error 回调 code=1（PERMISSION_DENIED）']
];

/* 从两个后端字段反推 UI 档位（顺序与 geoStateOf / inject 的判定一致）。 */
function locationModeOf(m) {
  if (m.locationAssable === 'deny') return 'deny';
  if (m.location === 'manualLocation') return 'manual';
  if (m.locationAssable === 'ask') return 'ask';
  return 'autoIp';
}

const TASKBAR_HINT = {
  windows: 'Windows 任务栏典型值 40px（Win11 默认 48px，任务栏隐藏时填 0）。',
  macos: '非 Windows 系统：macOS 顶部菜单栏约 25px。该值仍会下发给内核并参与窗口锚点计算，不确定就填 0（不生成本参数）。',
  linux: '非 Windows 系统：Linux 任务栏约 27px（取决于桌面环境）。该值仍会下发给内核并参与窗口锚点计算，不确定就填 0（不生成本参数）。'
};

function sw(key, label, desc, checked, disabled = false) {
  return `<label class="switch-row">
    <input class="chk" type="checkbox" data-key="${key}" ${checked ? 'checked' : ''} ${disabled ? 'disabled' : ''}>
    <span class="switch-row__text">
      <span class="switch__t">${esc(label)}</span>
      ${desc ? `<span class="switch-row__d">${esc(desc)}</span>` : ''}
    </span>
  </label>`;
}

export async function openWindowForm(id) {
  const isEdit = Boolean(id);
  let model = null;
  let groups = [];
  let proxies = [];
  let kernels = [];

  const [g, p, k] = await Promise.all([api.listGroups(), api.listProxies(), api.kernelVersions()]);
  groups = g; proxies = p; kernels = k;

  if (isEdit) {
    model = await api.getWindow(id);
    if (!model) {
      toast('环境不存在', { desc: '窗口 ' + id + ' 已被删除', type: 'error' });
      return null;
    }
  } else {
    // 默认值只有一处：assets/window-defaults.js 的 NEW_WINDOW_DEFAULTS。
    // 批量创建弹窗用的是**同一个**对象，两条入口因此不可能再漂移（FINAL-SIGNOFF Q1）。
    model = newWindowModel({ groupId: groups[0] ? groups[0].id : '' });
  }

  const body = `
    <div class="tabs" role="tablist" aria-label="窗口配置栏目">
      ${TABS.map((t) => `<button class="tab" role="tab" id="tab-${t.id}" aria-controls="pane-${t.id}"
        aria-selected="${t.id === 'base'}" data-tab="${t.id}">
        <span class="tab__n">${t.n}</span><span>${esc(t.label)}</span></button>`).join('')}
    </div>
    <div id="pane-base" role="tabpanel" aria-labelledby="tab-base" data-pane="base">
      ${basePane(model, groups, proxies)}
    </div>
    <div id="pane-prefs" role="tabpanel" aria-labelledby="tab-prefs" data-pane="prefs" hidden>
      ${prefsPane(model)}
    </div>
    <div id="pane-fp" role="tabpanel" aria-labelledby="tab-fp" data-pane="fp" hidden>
      ${fpPane(model, kernels)}
    </div>`;

  let resolveForm;
  let result = null;
  const done = new Promise((r) => { resolveForm = r; });

  openDrawer({
    title: isEdit ? `编辑窗口 - [${String(model.seq).padStart(2, '0')}]` : '创建窗口',
    sub: isEdit
      ? '修改后立即写入本地环境库；正在运行的窗口需要重启内核才会应用指纹变更。'
      : '提交后逐个创建并显示进度；未填字段按当前操作系统的默认指纹模板生成。',
    head: `<span class="tag tag--plain">${icon('monitor', 16)} ${esc(model.osType === 'macos' ? 'macOS' : model.osType === 'linux' ? 'Linux' : 'Windows')}</span>`,
    body,
    foot: `
      <button class="btn" type="button" data-cancel>取消</button>
      <div class="spacer"></div>
      <button class="btn" type="button" data-save>${isEdit ? '保存修改' : '保存并创建'}</button>
      ${isEdit ? '' : '<button class="btn btn--primary" type="button" data-save-open>保存并打开</button>'}`,
    onMount: ({ root, close }) => {
      bindTabs(root);
      bindCombos(root, model, groups, proxies);
      bindAnchors(root, model);
      bindFingerprint(root, model);
      bindTouchDevice(root);
      bindProfileMode(root);
      bindAutoSave(root, model);

      const collect = () => {
        const out = Object.assign({}, model);
        $$('[data-field]', root).forEach((el) => {
          const key = el.dataset.field;
          /* UA 输入框是 readonly 派生值展示位。**不能无条件回传**：
           *   - 后端 applyPatch 见到非空 userAgent 就把 UserAgentManual 置 true
           *     （server.go 的 userAgent 分支），之后改 brand 永远不再重算 UA；
           *   - 于是"打开编辑、只改了个备注、保存"这一步会把该环境的 UA 冻成快照，
           *     用户在品牌下拉里换品牌却看不到 UA 变化 —— 一次无关编辑制造出一个
           *     P2-1 式的静默数据变更。
           * 判据：值真的被改过（点过「随机指纹」或手工覆盖）才发；否则整键不发，
           * 让服务端继续按 brand/osType 派生。 */
          if (key === 'userAgent' && el.readOnly) {
            if (el.value !== (model.userAgent || '')) out.userAgent = el.value;
            else delete out.userAgent;
            return;
          }
          if (el.type === 'checkbox') out[key] = el.checked;
          else if (el.type === 'number') out[key] = Number(el.value) || 0;
          else out[key] = el.value;
        });
        $$('[data-key]', root).forEach((el) => { out[el.dataset.key] = el.checked; });
        return out;
      };

      const doSave = async (openAfter) => {
        const payload = collect();
        if (!payload.name.trim()) {
          const input = root.querySelector('[data-field="name"]');
          input.classList.add('input--err');
          input.setAttribute('aria-invalid', 'true');
          input.setAttribute('aria-describedby', 'err-name');
          const err = root.querySelector('#err-name');
          if (err) err.hidden = false;
          $$('[data-tab]', root)[0].click();
          input.focus();
          toast('窗口标题不能为空', { desc: '标题用于在环境列表与同步面板中标识该窗口', type: 'error' });
          return;
        }
        const btn = root.querySelector(openAfter ? '[data-save-open]' : '[data-save]');
        const label = btn.innerHTML;
        btn.disabled = true;
        btn.setAttribute('aria-busy', 'true');
        btn.innerHTML = '<span class="btn__spinner"></span><span>保存中</span>';
        await sleep(220);
        try {
          result = isEdit
            ? await api.updateWindow(id, payload)
            : await api.createWindow(payload);
          /* 品牌改动 → 服务端按品牌重算 UA（server.go 的 uaInputsIn 分支）。
           * 必须显式告诉用户，否则他只会看到"已保存"，不知道 UA 也一起变了；
           * 而 UA 变化会让已登录站点要求二次验证 —— 这是必须提前知道的事。
           * 判据取自**返回值**（不是表单）：userAgentManual=false 且 UA 与打开表单时
           * 不同，才说明真的重算了。 */
          const uaChanged = Boolean(result) && !result.userAgentManual
            && String(result.userAgent || '') !== String(model.userAgent || '');
          const brandTouched = 'brand' in payload || 'brandVersion' in payload;
          if (openAfter) {
            await api.openWindow(result.id);
            toast('已创建并启动', { desc: `${result.name} 内核进程已拉起`, type: 'ok' });
          } else if (result && result.needsRestart) {
            // 服务端明确说"这些字段只在启动时下发"（P3）。UI 上不能只报「已保存」——
            // 用户会以为新指纹已经生效，实际内核还在跑旧参数。
            toast('已保存修改 · 需重启生效', {
              desc: `${result.name}：${(result.changedFields || []).join('、')} 正在运行的窗口需要重启内核才会应用${uaChanged ? '；UA 已按品牌重算' : ''}`,
              type: 'info',
              ms: 7000
            });
          } else if (brandTouched && uaChanged) {
            toast(isEdit ? '已保存修改 · UA 已按品牌重算' : '已创建窗口 · UA 已按品牌重算', {
              desc: `${result.name}：${result.brand || ''} ${result.brandVersion || ''} → ${result.userAgent}`,
              type: 'ok',
              ms: 6000
            });
          } else {
            toast(isEdit ? '已保存修改' : '已创建窗口', { desc: result.name, type: 'ok' });
          }
          close();
          resolveForm(result);
        } catch (e) {
          toast("保存失败", { desc: String(e.message || e), type: "error" });
          btn.disabled = false;
          btn.removeAttribute('aria-busy');
          btn.innerHTML = label;
        }
      };

      root.querySelector('[data-cancel]').addEventListener('click', () => { close(); resolveForm(null); });
      root.querySelector('[data-save]').addEventListener('click', () => doSave(false));
      const so = root.querySelector('[data-save-open]');
      if (so) so.addEventListener('click', () => doSave(true));
    }
  });

  return done;
}

/* ── Tab 1 ── */
function basePane(m, groups, proxies) {
  return `
    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">归属</span>
        <span class="fieldset__hint">teamId / ownerUserId 由当前工作空间决定</span>
      </div>
      <div class="fieldset__grid">
        <div class="field">
          <label class="field__label" for="f-name">窗口标题 <span class="req">必填</span></label>
          <input class="input" id="f-name" data-field="name" value="${esc(m.name)}" placeholder="FB-美国-01" autocomplete="off" aria-describedby="err-name">
          <div class="field__err" id="err-name" hidden>窗口标题为空，环境列表里将无法区分</div>
        </div>
        <div class="field">
          <label class="field__label" for="f-group">窗口分组</label>
          <div class="select-wrap">
            <select id="f-group" data-field="groupId">
              ${groups.map((g) => `<option value="${g.id}" ${g.id === m.groupId ? 'selected' : ''}>${esc(g.name)}（${g.count}）</option>`).join('')}
              <option value="" ${!m.groupId ? 'selected' : ''}>未分组</option>
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        <div class="field field--full">
          <label class="field__label" for="f-remark">备注</label>
          <input class="input" id="f-remark" data-field="remark" value="${esc(m.remark)}" placeholder="投放组主号 · 每天 09:00 启动" autocomplete="off">
          <div class="field__desc">只在本机显示，不参与指纹计算。</div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">运行档位</span>
        <span class="fieldset__hint">整窗启动策略</span>
      </div>
      <div class="fieldset__grid">
        <div class="field">
          <span class="field__label">模式</span>
          <div class="select-wrap">
            <select id="f-profilemode" data-field="profileMode" style="width:100%">
              ${PROFILE_MODES.map(([v, label]) => `<option value="${v}" ${(m.profileMode || 'stealth') === v ? 'selected' : ''}>${esc(label)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
          <div class="field__desc" id="profilemode-help">${
            esc((PROFILE_MODES.find(([v]) => v === (m.profileMode || 'stealth')) || PROFILE_MODES[0])[2])
          }</div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">资源绑定</span></div>
      <div class="fieldset__grid">
        <div class="field">
          <span class="field__label">代理 IP</span>
          <div class="select-wrap">
            <select id="f-proxy" data-field="proxyId" style="width:100%">
              <option value="">不使用代理（直连）</option>
              ${proxies.map((p) => `<option value="${p.id}" ${p.id === m.proxyId ? 'selected' : ''}>${esc(p.flag + ' ' + p.country + ' · ' + p.host + ':' + p.port)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
          <div class="field__desc">
            没有可用代理？<a href="#/proxies" data-goto="proxies">去添加</a>，添加后可立即回到本页绑定。
          </div>
        </div>
        <div class="field">
          <label class="field__label" for="f-platform">平台账号</label>
          <input class="input input--mono" id="f-platform" data-field="platformId" value="${esc(m.platformId || '')}" placeholder="fb_8812" autocomplete="off">
          <div class="field__desc">仅作为备注标签随环境保存，不参与指纹计算。</div>
        </div>
        <div class="field field--full">
          <span class="field__label">拓展插件</span>
          <div id="f-plugins" class="row row--tight" data-plugins='${esc(JSON.stringify(m.pluginId || []))}'></div>
          <div class="field__desc">多选；只从本机插件库 <code class="mono">~/plugins/&lt;id&gt;/</code>（需含 manifest.json）加载，与注入扩展一起传给 --load-extension。缺失的插件会被跳过并记日志。<span class="field__desc field__desc--warn">本机版：插件仅支持解压目录，不支持商店包。</span></div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">环境</span></div>
      <div class="fieldset__grid">
        <div class="field">
          <span class="field__label">网页语言</span>
          <div id="combo-lang"></div>
          <div class="field__desc">同时作用于 navigator.language 与 Accept-Language。</div>
        </div>
        <div class="field">
          <span class="field__label">默认时区</span>
          <div id="combo-tz"></div>
          <div class="field__desc">与代理出口国家不一致时，会记为一致性风险。</div>
        </div>
      </div>
    </fieldset>`;
}

/* ── Tab 2 ── */
function prefsPane(m) {
  return `
    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">窗口布局</span>
        <span class="fieldset__hint">七个锚点自动定位；选「自定义」后可手填</span>
      </div>
      <div class="fieldset__grid">
        <div class="field">
          <span class="field__label">起始位置</span>
          <div class="anchors" id="f-anchors" role="group" aria-label="起始位置">
            ${ANCHORS.map(([v, t]) => (v === ''
              ? '<span></span>'
              : `<button class="anchor" type="button" data-anchor="${v}" aria-pressed="${m.screenLocation === v}" title="${esc(t)}">${esc(t)}</button>`)).join('')}
          </div>
        </div>
        <div class="field">
          <span class="field__label">窗口尺寸</span>
          <div class="field__row">
            <label class="sr-only" for="f-w">窗口宽</label>
            <input class="input" id="f-w" type="number" data-field="windowWidth" value="${m.windowWidth}" min="320" max="3840" style="max-width:120px">
            <span class="muted">×</span>
            <label class="sr-only" for="f-h">窗口高</label>
            <input class="input" id="f-h" type="number" data-field="windowHeight" value="${m.windowHeight}" min="240" max="2160" style="max-width:120px">
            <span class="help">px</span>
          </div>
          <div class="field__row" id="f-xy" ${m.screenLocation === 'CUSTOM' ? '' : 'hidden'}>
            <label class="sr-only" for="f-x">起始 X</label>
            <input class="input input--mono" id="f-x" type="number" data-field="windowX" value="${m.windowX}" style="max-width:120px">
            <label class="sr-only" for="f-y">起始 Y</label>
            <input class="input input--mono" id="f-y" type="number" data-field="windowY" value="${m.windowY}" style="max-width:120px">
            <span class="help">起始 X / Y</span>
          </div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">启动</span></div>
      <div class="fieldset__grid">
        <div class="field">
          <label class="field__label" for="f-start">启动页</label>
          <input class="input input--mono" id="f-start" data-field="startupUrl" value="${esc(m.startupUrl)}" placeholder="https://www.google.com" autocomplete="off">
        </div>
        <div class="field">
          <label class="field__label" for="f-engine">搜索引擎</label>
          <div class="select-wrap">
            <select id="f-engine" data-field="linkEngine">
              <option value="linkEngineBaidu" ${m.linkEngine === 'linkEngineBaidu' ? 'selected' : ''}>百度</option>
              <option value="linkEngineGoogle" ${m.linkEngine === 'linkEngineGoogle' ? 'selected' : ''}>Google</option>
              <option value="linkEngineBing" ${m.linkEngine === 'linkEngineBing' ? 'selected' : ''}>Bing</option>
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        <div class="field field--full">
          ${sw('startupWorkbenchSwitch', '启动工作台', '打开后先显示本机的环境工作台，而不是直接进目标站点', m.startupWorkbenchSwitch)}
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">数据同步（导出/导入范围）</span>
        <span class="fieldset__hint">8 项 · 本机版语义：勾选 = 导出/导入时包含该类型</span>
      </div>
      <div class="switch-grid">
        ${SWITCH_SYNC.map(([k, t, d]) => sw(k, t, d, m[k])).join('')}
      </div>
      <div class="field__desc mt4">本机版没有云端，这 8 项只决定 <code>GET /windows/{id}/export</code> 与 <code>POST /windows/{id}/import</code> 打包哪些数据；关掉的类型导出时会被跳过并在响应头 <code>X-Whorl-Skipped</code> 里列出。</div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">启动清理</span>
        <span class="fieldset__hint">每次启动前执行</span>
      </div>
      <div class="switch-grid">
        ${CLEAN.map(([k, t]) => sw(k, t, '', m[k])).join('')}
      </div>
      <div class="field__desc mt4">启动前删除对应目录（缓存 / Cookie / 本地存储），与上面 8 项互不影响。</div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">媒体与风控</span></div>
      <div class="switch-grid">
        ${sw('audioSwitch', '允许音频', '关闭后静音，但页面音频上下文仍可读', m.audioSwitch)}
        ${sw('pictureSwitch', '加载图片', '', m.pictureSwitch)}
        ${sw('videoSwitch', '允许视频', '', m.videoSwitch)}
        ${sw('ipLocationPauseSwitch', 'IP 归属地保护', 'IP 归属地变化仅提醒，不会关闭窗口；开启后检测到出口国家变化会显示风险提示。', m.ipLocationPauseSwitch)}
        ${sw('ipChangeNoticeSwitch', 'IP 变更通知', '出口 IP 变化时在通知中心留一条记录', m.ipChangeNoticeSwitch)}
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">数据迁移</span>
        <span class="fieldset__hint">下发给内核 --fingerprint-portable-cookies</span>
      </div>
      <div class="switch-grid">
        <label class="switch-row">
          <input class="chk" type="checkbox" data-key="portableCookies" ${m.portableCookies ? 'checked' : ''}>
          <span class="switch-row__text">
            <span class="switch__t">跨内核版本迁移 Cookie</span>
            <span class="switch-row__d">开启后内核带上 --fingerprint-portable-cookies，切换内核版本时尝试沿用同一份 Cookie 加密键。当前内核未实测生效：该参数自内核 144 起才有，本机现有内核是否真的迁移过 Cookie 没有验证数据，请勿依赖它保登录态。</span>
          </span>
        </label>
      </div>
    </fieldset>`;
}

/* ── Tab 3 ── */
function fpPane(m, kernels) {
  return `
    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">系统与内核</span>
        <span class="fieldset__hint">内核降级受已用版本限制</span>
      </div>
      <div class="fieldset__grid">
        <div class="field">
          <span class="field__label">系统类型</span>
          <div class="select-wrap">
            <select id="f-os" data-field="osType" style="width:100%">
              ${OS_OPTIONS.map((o) => `<option value="${o.code}" ${o.code === m.osType ? 'selected' : ''}>${esc(o.label)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        <div class="field">
          <span class="field__label">系统版本</span>
          <div class="select-wrap">
            <select id="f-osver" data-field="osVersion" style="width:100%">
              ${(OS_VERSION[m.osType] || OS_VERSION.windows).map((v) => `<option ${v === m.osVersion ? 'selected' : ''}>${esc(v)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        <div class="field">
          <span class="field__label">内核版本</span>
          <div class="select-wrap">
            <select id="f-core" data-field="coreVersion" style="width:100%">
              ${kernels.map((k) => `<option value="${k.version}" ${k.version === m.coreVersion ? 'selected' : ''}>${esc(k.version)}${k.coreType === 'forward' ? ' · forward' : ''}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
          <div class="field__desc" id="core-warn" hidden></div>
        </div>
        <div class="field">
          <span class="field__label">内核类型</span>
          <div class="select-wrap">
            <select id="f-coretype" data-field="coreType" style="width:100%">
              <option value="chrome" ${m.coreType === 'chrome' ? 'selected' : ''}>chrome</option>
              <option value="forward" ${m.coreType === 'forward' ? 'selected' : ''}>forward</option>
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">品牌与 User Agent</span>
        <span class="fieldset__hint">改品牌会让服务端按品牌重算 UA</span>
      </div>
      <div class="fieldset__grid">
        <div class="field">
          <label class="field__label" for="f-brand">浏览器品牌</label>
          <div class="select-wrap">
            <select id="f-brand" data-field="brand" style="width:100%">
              <option value="" ${!brandMeta(m.brand) ? 'selected' : ''}>不指定（按种子随机，默认）</option>
              ${BRANDS.map((b) => `<option value="${b.value}" ${m.brand === b.value ? 'selected' : ''}>${esc(b.label)}</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
          <div class="field__desc">选品牌后服务端会按「系统类型 + 品牌档位」重算 UA 后缀；不指定则保持当前 UA 不动。</div>
        </div>
        <div class="field">
          <label class="field__label" for="f-brandver">品牌版本</label>
          <input class="input input--mono" id="f-brandver" data-field="brandVersion" value="${esc(m.brandVersion || '')}" placeholder="150.0.0.0" autocomplete="off" ${brandMeta(m.brand) ? '' : 'disabled'}>
          <div class="field__desc" id="brandver-help">写进 UA 尾部后缀的版本号（如 Edg/150.0.0.0）。留空则用该品牌的档位默认值。</div>
        </div>
      </div>
      <div class="field mt4">
        <label class="field__label" for="f-ua">User Agent</label>
        <div class="field__row">
          <input class="input input--mono" id="f-ua" data-field="userAgent" value="${esc(m.userAgent || '')}" readonly aria-describedby="ua-help">
          <button class="btn" type="button" id="btn-random-fp">${icon('shuffle', 16)}<span>随机指纹</span></button>
          <button class="btn" type="button" id="btn-ua-auto" title="清空手工 UA，让服务端按品牌重新派生">${icon('rotate-ccw', 16)}<span>回到派生</span></button>
        </div>
        <div class="field__desc" id="ua-help">只读：由系统类型、内核版本与 GPU 型号推导，随机指纹会同时覆盖 UA / WebGL / Canvas 种子。保存后以服务端返回值为准。</div>
        <div class="field__desc" id="ua-note" hidden></div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">硬件与网络特征</span></div>
      <div class="fieldset__grid fieldset__grid--3">
        <div class="field">
          <label class="field__label" for="f-cpu">CPU 核心数</label>
          <input class="input input--mono" id="f-cpu" type="number" data-field="deviceCpu" value="${m.deviceCpu}" min="2" max="64">
        </div>
        <div class="field">
          <label class="field__label" for="f-mem">内存大小</label>
          <div class="select-wrap">
            <select id="f-mem" data-field="deviceMemory" style="width:100%">
              ${[2, 4, 8, 16, 32, 64].map((v) => `<option value="${v}" ${Number(m.deviceMemory) === v ? 'selected' : ''}>${v} GB</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        <div class="field">
          <label class="field__label" for="f-touch">触控点数</label>
          <div class="select-wrap">
            <select id="f-touch" data-field="maxTouchPoints" style="width:100%">
              <option value="maxTouchPointsOff" ${m.maxTouchPoints === 'maxTouchPointsOff' ? 'selected' : ''}>不支持触控</option>
              ${[1, 2, 5, 10].map((v) => `<option value="${v}" ${String(m.maxTouchPoints) === String(v) ? 'selected' : ''}>${v} 点</option>`).join('')}
            </select>
            ${icon('chevron-down', 16)}
          </div>
        </div>
        ${touchDeviceField(m)}
        <div class="field">
          <label class="field__label" for="f-quota">存储配额</label>
          <div class="field__row">
            <input class="input input--mono" id="f-quota" type="number" data-field="storageQuota" value="${Number(m.storageQuota) || 10240}" min="512" max="1048576" step="1024">
            <span class="help">MB</span>
            <span class="help" id="quota-gb">≈ ${(Math.round((Number(m.storageQuota) || 10240) / 102.4) / 10).toFixed(1)} GB</span>
          </div>
          <div class="field__desc">下发给内核 <code class="mono">--fingerprint-storage-quota</code>，即站点看到的 quota 上限。后端字段单位是 MB，默认 10240 MB（10 GB）。</div>
        </div>
        <div class="field">
          <label class="field__label" for="f-taskbar">任务栏高度</label>
          <div class="field__row">
            <input class="input input--mono" id="f-taskbar" type="number" data-field="taskbarHeight" value="${Number(m.taskbarHeight) || 0}" min="0" max="200" step="1">
            <span class="help">px</span>
          </div>
          <div class="field__desc" id="taskbar-help">${
            esc(TASKBAR_HINT[m.osType] || TASKBAR_HINT.windows)
          } 参与窗口锚点与可用区计算（<code class="mono">--fingerprint-taskbar-height</code>），填 0 表示不下发该参数。</div>
        </div>
      </div>
      <div class="mt4">
        <div class="switch-grid">
          <label class="switch-row">
            <span class="switch-row__text">
              <span class="switch__t">WebRTC</span>
              <span class="switch-row__d">按代理出口 / 禁用 / 真实网络 三档</span>
            </span>
            <span class="switch-row__meta">
              <select class="input" data-field="webRtc" style="width:140px;height:28px">
                <option value="webRtcProxy" ${m.webRtc === 'webRtcProxy' ? 'selected' : ''}>按代理出口</option>
                <option value="webRtcDisabled" ${m.webRtc === 'webRtcDisabled' ? 'selected' : ''}>禁用</option>
                <option value="webRtcReal" ${m.webRtc === 'webRtcReal' ? 'selected' : ''}>真实网络</option>
              </select>
            </span>
          </label>
          ${sw('deviceTlsErrorIgnoreSwitch', '忽略 TLS 错误', '仅用于自签证书的内部站点，会降低中间人检测强度', m.deviceTlsErrorIgnoreSwitch)}
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">WebGL 与 GPU</span></div>
      <div class="switch-grid">
        ${sw('webGlSwitch', '启用 WebGL', '', m.webGlSwitch)}
        ${sw('webGlRandomSwitch', '随机 WebGL 厂商', '关闭时使用下方固定的厂商与渲染器', m.webGlRandomSwitch)}
        ${sw('deviceGpuAccelerateSwitch', 'GPU 加速', '', m.deviceGpuAccelerateSwitch)}
      </div>
      <div class="fieldset__grid mt4">
        <div class="field">
          <label class="field__label" for="f-glfirm">WebGL 厂商</label>
          <input class="input input--mono" id="f-glfirm" data-field="webGlFirm" value="${esc(m.webGlFirm || '')}" ${m.webGlRandomSwitch ? 'disabled' : ''}>
        </div>
        <div class="field">
          <label class="field__label" for="f-glver">WebGL 渲染器</label>
          <input class="input input--mono" id="f-glver" data-field="webGlVersion" value="${esc(m.webGlVersion || '')}" ${m.webGlRandomSwitch ? 'disabled' : ''}>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head">
        <span class="fieldset__title">自定义定位</span>
        <span class="fieldset__hint">注入层真消费：location + locationAssable</span>
      </div>
      <div class="field">
        <span class="field__label">定位来源</span>
        <div class="segmented" id="f-locmode" role="group" aria-label="定位来源">
          ${LOCATION_MODES.map(([k, t]) => `<button type="button" data-locmode="${k}" aria-pressed="${locationModeOf(m) === k}">${esc(t)}</button>`).join('')}
        </div>
        <div class="field__desc" id="locmode-help">${
          esc((LOCATION_MODES.find(([k]) => k === locationModeOf(m)) || LOCATION_MODES[2])[4])
        }</div>
      </div>
      <div class="fieldset__grid mt4" id="f-geo" ${locationModeOf(m) === 'manual' ? '' : 'hidden'}>
        <div class="field">
          <label class="field__label" for="f-lat">纬度 latitude</label>
          <input class="input input--mono" id="f-lat" type="number" data-field="latitude" value="${Number(m.latitude) || 0}" min="-90" max="90" step="0.000001" placeholder="37.7749">
          <div class="field__desc">-90 ~ 90。填 0 且经度也是 0 时视为"没坐标"，页面收到 POSITION_UNAVAILABLE 而不是赤道零点。</div>
        </div>
        <div class="field">
          <label class="field__label" for="f-lon">经度 longitude</label>
          <input class="input input--mono" id="f-lon" type="number" data-field="longitude" value="${Number(m.longitude) || 0}" min="-180" max="180" step="0.000001" placeholder="-122.4194">
          <div class="field__desc">-180 ~ 180。城市级精度就够（真机定位精度按 30m 注入）。</div>
        </div>
      </div>
    </fieldset>

    <fieldset class="fieldset">
      <div class="fieldset__head"><span class="fieldset__title">噪音</span></div>
      <div class="switch-grid">
        ${sw('canvasRandomSwitch', '注入随机噪音',
          '为 Canvas、WebGL、音频、ClientRects 指纹叠加轻微随机噪音；关闭后噪音停用，上述指纹仍按固定种子生成、保持稳定。', m.canvasRandomSwitch)}
        ${sw('fingerprintNoise', '指纹噪音', '内核侧 --fingerprint-noise 总开关，关闭后所有噪音通道一并停用', m.fingerprintNoise)}
        ${sw('fontRandomSwitch', '字体随机',
          '开 = 字体列表按种子抽样（同种子同结果）；关 = 给该系统的完整字体表（"装了全套字体"的合法形状）。新建环境后端默认关。', m.fontRandomSwitch)}
      </div>
    </fieldset>`;
}

/* ── 绑定 ── */
function bindTabs(root) {
  const tabs = $$('[data-tab]', root);
  tabs.forEach((t) => {
    t.addEventListener('click', () => {
      tabs.forEach((x) => x.setAttribute('aria-selected', String(x === t)));
      $$('[data-pane]', root).forEach((p) => { p.hidden = p.dataset.pane !== t.dataset.tab; });
      const panel = root.querySelector(`[data-pane="${t.dataset.tab}"]`);
      if (panel) panel.scrollIntoView({ block: 'start' });
    });
    t.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
      const i = tabs.indexOf(t);
      const next = e.key === 'ArrowRight' ? tabs[(i + 1) % tabs.length] : tabs[(i - 1 + tabs.length) % tabs.length];
      next.focus(); next.click();
    });
  });
}

function bindCombos(root, model, groups, proxies) {
  const seedApi = seed;
  const lang = combo({
    items: seedApi.languages, value: model.languageView,
    getValue: (x) => x.code, getLabel: (x) => x.label,
    getMeta: (x) => x.code,
    searchPlaceholder: '搜索语言或代码',
    onChange: (v) => { model.languageView = v; }
  });
  const tz = combo({
    items: seedApi.timezones, value: model.timezone,
    getValue: (x) => x.code, getLabel: (x) => x.label, getMeta: (x) => x.offset,
    searchPlaceholder: '搜索时区、UTC 偏移或国家',
    onChange: (v) => { model.timezone = v; }
  });
  root.querySelector('#combo-lang').appendChild(lang.el);
  root.querySelector('#combo-tz').appendChild(tz.el);

  /* 插件多选 */
  const host = root.querySelector('#f-plugins');
  const selected = new Set(JSON.parse(host.dataset.plugins || '[]'));
  host.innerHTML = seedApi.extensions.map((e) => `
    <label class="switch-row" style="flex:1 1 220px">
      <input class="chk" type="checkbox" data-ext="${e.id}" ${selected.has(e.id) ? 'checked' : ''}>
      <span class="switch-row__text">
        <span class="switch__t">${esc(e.name)}</span>
        <span class="switch-row__d">${esc(e.source)} · ${esc(e.size)}</span>
      </span>
    </label>`).join('');
  host.addEventListener('change', (e) => {
    const id2 = e.target.dataset.ext;
    if (!id2) return;
    if (e.target.checked) selected.add(id2); else selected.delete(id2);
    model.pluginId = Array.from(selected);
  });
  model.pluginId = Array.from(selected);
}

function bindAnchors(root, model) {
  const box = root.querySelector('#f-anchors');
  const xy = root.querySelector('#f-xy');
  box.addEventListener('click', (e) => {
    const b = e.target.closest('[data-anchor]');
    if (!b) return;
    $$('[data-anchor]', box).forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
    model.screenLocation = b.dataset.anchor;
    xy.hidden = model.screenLocation !== 'CUSTOM';
    if (model.screenLocation !== 'CUSTOM') {
      /* 七个锚点预设的偏移量，自定义才手填 */
      const preset = {
        TOP_LEFT: [40, 40], TOP_RIGHT: [40, 40], BOTTOM_LEFT: [40, 40],
        BOTTOM_RIGHT: [40, 40], LEFT: [0, 120], RIGHT: [0, 120]
      }[model.screenLocation] || [40, 40];
      root.querySelector('[data-field="windowX"]').value = preset[0];
      root.querySelector('[data-field="windowY"]').value = preset[1];
    }
  });
}

function bindFingerprint(root, model) {
  const randomBtn = root.querySelector('#btn-random-fp');
  const glRand = root.querySelector('[data-key="webGlRandomSwitch"]');
  const glFirm = root.querySelector('#f-glfirm');
  const glVer = root.querySelector('#f-glver');

  if (glRand) {
    glRand.addEventListener('change', () => {
      glFirm.disabled = glRand.checked;
      glVer.disabled = glRand.checked;
    });
  }

  randomBtn.addEventListener('click', async () => {
    const label = randomBtn.innerHTML;
    randomBtn.disabled = true;
    randomBtn.setAttribute('aria-busy', 'true');
    randomBtn.innerHTML = '<span class="btn__spinner"></span><span>生成中</span>';
    await sleep(420);
    const isMac = root.querySelector('[data-field="osType"]').value === 'macos';
    const cpu = [4, 6, 8, 10, 12, 16][Math.floor(Math.random() * 6)];
    const mem = [8, 16, 32][Math.floor(Math.random() * 3)];
    const gpu = isMac
      ? ['Apple M2', 'Apple M3', 'Apple M2 Pro'][Math.floor(Math.random() * 3)]
      : ['NVIDIA GeForce RTX 3060', 'NVIDIA GeForce GTX 1660 SUPER', 'NVIDIA GeForce RTX 4060'][Math.floor(Math.random() * 3)];
    const ua = isMac
      ? 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36'
      : 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';
    root.querySelector('[data-field="userAgent"]').value = ua;
    root.querySelector('[data-field="deviceCpu"]').value = cpu;
    root.querySelector('[data-field="deviceMemory"]').value = String(mem);
    glFirm.value = isMac ? 'Apple Inc.' : 'Google Inc. (NVIDIA)';
    glVer.value = isMac ? gpu : `ANGLE (NVIDIA, ${gpu} Direct3D11 vs_5_0 ps_5_0, D3D11)`;
    randomBtn.disabled = false;
    randomBtn.removeAttribute('aria-busy');
    randomBtn.innerHTML = label;
    toast('已生成一整套指纹', { desc: `UA / WebGL / CPU ${cpu} 核 / 内存 ${mem}GB 已替换，保存后生效`, type: 'ok' });
  });

  const coreSel = root.querySelector('#f-core');
  const warn = root.querySelector('#core-warn');
  const lower = (v) => Number(String(v).split('.')[0]);

  /* 「回到派生」：把 UA 清空再保存。后端对空串的处理是 UserAgentManual=false +
     立刻按当前 brand 重算（server.go 的 userAgent 分支 "给空串 = 取消手工值"）。
     这是修改 brand 却看不到 UA 变化时唯一的正常出口，所以给一个显式按钮，
     而不是让用户去猜"清空文本框"这个隐藏操作。 */
  const uaAuto = root.querySelector('#btn-ua-auto');
  if (uaAuto) {
    uaAuto.addEventListener('click', () => {
      model.userAgent = '';
      model.userAgentManual = false;
      root.querySelector('[data-field="userAgent"]').value = '';
      const note = root.querySelector('#ua-note');
      note.hidden = false;
      note.className = 'field__desc';
      note.textContent = '已清空手工 UA：保存后服务端会按当前品牌重新派生（userAgentManual 会置回 false）。';
      toast('已切回派生 UA', { desc: '点「保存修改」后生效', type: 'info', ms: 3000 });
    });
  }

  coreSel.addEventListener('change', () => {
    const from = model.coreVersion;
    const to = coreSel.value;
    if (lower(to) < lower(from)) {
      warn.hidden = false;
      warn.innerHTML = `${icon('alert-triangle', 16)} 此窗口已使用 <code>${esc(String(lower(from)))}</code> 及以上内核，只能使用 ${esc(String(lower(from)))} 及以上内核。`;
      warn.className = 'field__err';
    } else if (lower(to) > lower(from)) {
      warn.hidden = false;
      warn.className = 'field__desc';
      warn.textContent = `将从 ${from} 内核切换到 ${to} 内核，首次启动会迁移该环境的数据目录。`;
    } else {
      warn.hidden = true;
    }
  });

  root.querySelector('#f-os').addEventListener('change', (e) => {
    const osv = root.querySelector('#f-osver');
    osv.innerHTML = (OS_VERSION[e.target.value] || OS_VERSION.windows)
      .map((v) => `<option>${esc(v)}</option>`).join('');
    // 任务栏提示跟着系统走（软提示，不拦保存：anchor.go 对三个系统都读这个字段）
    const tb = root.querySelector('#taskbar-help');
    if (tb) tb.innerHTML = `${esc(TASKBAR_HINT[e.target.value] || TASKBAR_HINT.windows)} 参与窗口锚点与可用区计算（<code class="mono">--fingerprint-taskbar-height</code>），填 0 表示不下发该参数。`;
    /* 换系统时把"明显的跨 OS 错值"归零：40 是 windows 档，带到 mac/linux 上
     * 会造出「menu bar 按 25 报、可用区按 40 算」的自相矛盾（审计问题 1）。
     * 只处理这一个哨兵值，用户自己填的 30/48 之类不碰 —— 那是他的选择。 */
    const tk = root.querySelector('[data-field="taskbarHeight"]');
    if (tk && e.target.value !== 'windows' && Number(tk.value) === 40) {
      tk.value = '0';
      model.taskbarHeight = 0;
      tb.classList.add('field__desc--warn');
    } else if (tb) {
      tb.classList.remove('field__desc--warn');
    }
  });

  bindBrand(root, model);
  bindLocation(root, model);
}

/* ── 品牌 / 品牌版本 ──
 *
 * 后端语义（server.go applyPatch 的 uaInputsIn 分支）：
 *   - 补丁里出现 brand / brandVersion / osType / platformVersion / osVersion
 *     且 userAgentManual=false 时，服务端用 fpgen.DeriveUserAgent 整体重算 UA；
 *   - userAgentManual=true（用户手工写过 UA）时一律不动。
 *
 * 所以这里做两件事：
 *   1. 选品牌后把 brandVersion 的输入框启用并填上该品牌档位默认版本；
 *   2. 在 UA 旁边给一条"会/不会重算"的预判提示 —— 真正的结果是保存后回读，
 *      提示只是提前告诉用户"这次保存会改 UA"，不是展示落库值。
 */
function bindBrand(root, model) {
  const sel = root.querySelector('#f-brand');
  const ver = root.querySelector('#f-brandver');
  const note = root.querySelector('#ua-note');

  const paint = (brand) => {
    const meta = brandMeta(brand);
    ver.disabled = !meta;
    if (meta && !ver.value.trim()) ver.value = meta.version;
    const uaEl = root.querySelector('[data-field="userAgent"]');
    /* 手工 UA 有两条来源：后端判别位（userAgentManual，编辑已存窗口时才有），
       以及本次会话里点过「随机指纹」/直接改过 UA 输入框。两者都意味着"保存后
       UA 不会随品牌重算"，提示必须说同一件事，不能让用户以为换品牌会改 UA。 */
    const manualNow = Boolean(model.userAgentManual) || (uaEl && uaEl.value !== (model.userAgent || ''));
    if (!meta) {
      note.hidden = false;
      note.className = 'field__desc';
      note.textContent = '未指定品牌：保存时不发 brand/brandVersion，UA 保持服务端当前值不动。';
      return;
    }
    // 手工 UA 判别位来自后端（userAgentManual）。它是只读字段，只在编辑时存在。
    if (manualNow) {
      note.hidden = false;
      note.className = 'field__desc field__desc--warn';
      note.textContent = model.userAgentManual
        ? '该环境的 UA 是手工指定的（userAgentManual=true），改品牌不会重算 UA。要回到派生值，请把 UA 清空后保存。'
        : '这次会话里 UA 已被改写（点过「随机指纹」或手工覆盖），保存时会被当成手工值，改品牌不会重算 UA。要回到派生值，请点「随机指纹」之外的方式清空 UA。';
      return;
    }
    const base = stripBrandSuffix(root.querySelector('[data-field="userAgent"]').value || '');
    const suffix = meta.value === 'Chrome' ? '' : meta.value === 'Edge'
      ? ` Edg/${ver.value.trim() || meta.version}`
      : meta.value === 'Opera'
        ? ` OPR/${ver.value.trim() || meta.version}`
        : ` Vivaldi/${ver.value.trim() || meta.version}`;
    note.hidden = false;
    note.className = 'field__desc';
    note.textContent = `保存后服务端会按品牌重算 UA（预计变成：${base}${suffix}）。以保存后回读值为准。`;
  };

  sel.addEventListener('change', () => {
    const meta = brandMeta(sel.value);
    // 换品牌时把版本填成新品牌档位的默认值，避免留着上一个品牌的 6.9.x
    if (meta) ver.value = meta.version;
    paint(sel.value);
  });
  ver.addEventListener('input', () => paint(sel.value));
  paint(model.brand || '');
}

/* ── 自定义定位（三态 + 手动经纬度） ──
 *
 * 后端是两个正交字段（model.go）：
 *   locationAssable: deny | ask | allow   → permissions.query 的 state / 是否给坐标
 *   location:        autoIpMatch | manualLocation → 坐标从代理出口取还是从字段取
 * UI 的四档是这两者的常用组合（见 LOCATION_MODES），写入时两个字段一起改，
 * 避免出现"allow + autoIpMatch 但代理没坐标"这种用户没得选的死角。
 */
function bindLocation(root, model) {
  const box = root.querySelector('#f-locmode');
  const geo = root.querySelector('#f-geo');
  const help = root.querySelector('#locmode-help');

  const paint = (key) => {
    const row = LOCATION_MODES.find(([k]) => k === key) || LOCATION_MODES[2];
    model.locationAssable = row[2];
    model.location = row[3];
    geo.hidden = key !== 'manual';
    help.textContent = row[4];
    box.querySelectorAll('[data-locmode]').forEach((b) => {
      b.setAttribute('aria-pressed', String(b.dataset.locmode === key));
    });
    // 手动档必须真有坐标：两个都是 0 时注入层会判定"没坐标"并报 POSITION_UNAVAILABLE，
    // 这里提前用 accent 提醒（不拦保存 —— 让用户自己决定要不要填）。
    if (key === 'manual') {
      const lat = Number(root.querySelector('#f-lat').value) || 0;
      const lon = Number(root.querySelector('#f-lon').value) || 0;
      help.className = lat === 0 && lon === 0 ? 'field__desc field__desc--warn' : 'field__desc';
      if (lat === 0 && lon === 0) {
        help.textContent = '手动档但经纬度都是 0：注入层会当成"没有坐标"，页面收到 POSITION_UNAVAILABLE。请填一个真实城市坐标。';
      }
    } else {
      help.className = 'field__desc';
    }
  };

  box.addEventListener('click', (e) => {
    const b = e.target.closest('[data-locmode]');
    if (b) paint(b.dataset.locmode);
  });
  ['#f-lat', '#f-lon'].forEach((s) => {
    const el = root.querySelector(s);
    if (el) el.addEventListener('input', () => paint(currentMode()));
  });
  const currentMode = () => (box.querySelector('[aria-pressed="true"]') || {}).dataset?.locmode || 'ask';
  paint(locationModeOf(model));
}

function bindAutoSave(root, model) {
  root.addEventListener('input', (e) => {
    const k = e.target.dataset.field;
    if (!k) return;
    if (e.target.type === 'number') model[k] = Number(e.target.value) || 0;
    else model[k] = e.target.value;
    // storageQuota 的 GB 换算跟着数字走（只是显示，不改字段）
    if (k === 'storageQuota') {
      const gb = root.querySelector('#quota-gb');
      if (gb) gb.textContent = `≈ ${(Math.round((Number(e.target.value) || 0) / 102.4) / 10).toFixed(1)} GB`;
    }
    if (k === 'name' && e.target.value.trim()) {
      e.target.classList.remove('input--err');
      e.target.removeAttribute('aria-invalid');
      const err = root.querySelector('#err-name');
      if (err) err.hidden = true;
    }
  });
}
