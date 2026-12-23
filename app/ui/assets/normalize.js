/* normalize.js — 后端契约 ↔ 前端视图模型 的适配层。
 *
 * 为什么需要这一层：core 的 model 是跟磁盘格式对齐的（status: idle/running/error、
 * proxyId 只是个字符串、代理字段叫 username），而 7 个视图是按 Whorl 原产品的
 * mock 形态写的（status: running/stopped、直接读 w.proxy.host、代理字段叫 account）。
 * 与其把 7 个视图各改一遍（改漏一处就是一个白屏），不如在请求边界做一次双向翻译。
 *
 * 两个方向：
 *   读：`normalize(path, data)` —— 列表解包、status 映射、proxy/group 展开、代理字段补全
 *   写：`denormalize(path, body)` —— status 回映射、砍掉只读字段（id/seq/createdAt…）
 *
 * 关键约束：**mock 模式完全不受影响**。normalize 只对真实后端回来的数据跑，
 * mockFn 的返回值直接穿过 —— 否则 mock 数据会被"翻译"两次（stopped→idle→stopped 还行，
 * 但 proxy.account 这类字段会被误删）。 */

/* ── status 双向映射 ──
 * core: idle | running | starting | error
 * ui  : stopped | running | error
 * starting 对一个"点开就等"的列表没有意义，折进 running（按钮显示为"关闭"更合理，
 * 用户点了 close 也能收掉正在启动的实例）。 */
const STATUS_FROM_CORE = {
  idle: 'stopped',
  stopped: 'stopped',
  running: 'running',
  starting: 'running',
  error: 'error'
};

const STATUS_TO_CORE = {
  stopped: 'idle',
  idle: 'idle',
  running: 'running',
  error: 'error'
};

export function statusFromCore(s) {
  if (!s) return 'stopped';
  return STATUS_FROM_CORE[String(s)] || 'stopped';
}

export function statusToCore(s) {
  if (!s) return undefined;
  return STATUS_TO_CORE[String(s)];
}

/* ── 时间字段 ──
 * core 用毫秒整数（createdAt/updatedAt/lastOpenAt/lastCheckAt），
 * UI 的 fmtTime 吃 ISO 字符串。统一在边界转，视图里不再各写一份。 */
function toIso(v) {
  if (v === null || v === undefined || v === '') return null;
  if (typeof v === 'string') return v;
  if (typeof v === 'number') {
    if (v <= 0) return null;
    // 秒级时间戳（< 1e11）补成毫秒
    return new Date(v < 1e11 ? v * 1000 : v).toISOString();
  }
  return null;
}

const WINDOW_TIME_KEYS = ['createdAt', 'updatedAt', 'lastOpenAt'];
const PROXY_TIME_KEYS = ['createdAt', 'updatedAt', 'lastCheckAt'];

function fixTimes(obj, keys) {
  keys.forEach((k) => {
    if (k in obj) obj[k] = toIso(obj[k]);
  });
  return obj;
}

/* ── 列表解包 ──
 * core 的列表是 {items:[], total:N}；视图要的是裸数组。
 * 顺带兼容 {versions:[]}（/kernel/versions 同时给 items 与 versions）。 */
export function unwrapList(data, altKey) {
  if (Array.isArray(data)) return data;
  if (!data || typeof data !== 'object') return [];
  if (Array.isArray(data.items)) return data.items;
  if (altKey && Array.isArray(data[altKey])) return data[altKey];
  return [];
}

/* ── 代理 ──
 * core: {id, protocol, host, port, username, password(不返回), account, maskedPassword,
 *        remark, exitIp, country, region, city, timezone, latency, latencyMs, status,
 *        lastCheckAt, lastCheckOk, lastError, flag, raw, renewable}
 * ui  : 同上但用 account / latency / status(ok|error|unknown) */
function normProxy(p) {
  if (!p || typeof p !== 'object') return p;
  const out = Object.assign({}, p);
  if (!out.account && out.username) out.account = out.username;
  if (!out.username && out.account) out.username = out.account;
  // 密码永不回显（core 侧已置空），这里只兜底 maskedPassword 的展示
  out.password = '';
  if (!out.maskedPassword) {
    out.maskedPassword = p.hasPassword || out.account ? '••••••' : '';
  }
  // latency 有两个来源：latencyMs（core 原始）/ latency（UI 展示）
  if (out.latency === undefined || out.latency === null) {
    out.latency = Number(out.latencyMs || 0);
  }
  if (!out.status) {
    out.status = out.lastCheckOk ? 'ok' : (out.lastCheckAt ? 'error' : 'unknown');
  }
  if (!out.renewable) out.renewable = false;
  fixTimes(out, PROXY_TIME_KEYS);
  return out;
}

/* ── 分组 ── */
function normGroup(g) {
  if (!g || typeof g !== 'object') return g;
  const out = Object.assign({}, g);
  if (typeof out.count !== 'number') out.count = 0;
  return out;
}

/* ── 窗口 ──
 * proxy / group 展开：core 的 /windows 已经带 proxy+group 对象，但 getWindow 的
 * 早期版本只给 proxyId。这里用调用方传进来的索引兜底（见 withIndex）。 */
function normWindow(w, idx) {
  if (!w || typeof w !== 'object') return w;
  const out = Object.assign({}, w);
  out.status = statusFromCore(out.status);

  // proxyId 有、proxy 没有 → 从代理索引里捞
  if (!out.proxy && out.proxyId && idx && idx.proxies) {
    out.proxy = idx.proxies.get(out.proxyId) || null;
  }
  if (out.proxy) out.proxy = normProxy(out.proxy);
  if (out.proxy === undefined) out.proxy = null;

  if (!out.group && out.groupId && idx && idx.groups) {
    out.group = idx.groups.get(out.groupId) || null;
  }
  if (out.group) out.group = normGroup(out.group);
  if (out.group === undefined) out.group = null;

  // running 是 core 的运行态字段；status 已在上面归一，两者取并集
  if (out.running === true) out.status = 'running';

  if (!Array.isArray(out.pluginId)) out.pluginId = [];
  fixTimes(out, WINDOW_TIME_KEYS);
  /* risk 是后端的可选风险摘要（无风险时字段缺省）：
     {count, last:{type,from,to,at,message,exitIp}}。整个对象原样保留，
     只把 last.at 统一成 ISO（core 的时间有两种：ISO 字符串或毫秒整数）。 */
  if (out.risk && typeof out.risk === 'object') {
    const r = Object.assign({}, out.risk);
    r.count = Number(r.count) || 0;
    if (r.last && typeof r.last === 'object') {
      const l = Object.assign({}, r.last);
      if ('at' in l) l.at = toIso(l.at);
      r.last = l;
    }
    out.risk = r;
  }
  return out;
}

/* ── 内核 ──
 * ui  : {id, version, coreType, size(MB), status, publishedAt, minMajor}
 * core: {id, version, type, coreType, size, sizeBytes, installed, available, status,
 *        publishedAt, minMajor, minKernelMajor, path, downloadUrl} */
function normKernel(k) {
  if (!k || typeof k !== 'object') return k;
  const out = Object.assign({}, k);
  if (!out.coreType) out.coreType = out.type || 'chrome';
  if (out.size === undefined || out.size === null) {
    out.size = out.sizeBytes ? Math.round((out.sizeBytes / 1048576) * 10) / 10 : 0;
  } else {
    out.size = Math.round(Number(out.size) * 10) / 10;
  }
  if (!out.status) out.status = out.installed ? 'installed' : 'available';
  // UI 只认 installed / available / repair 三态。core 的 "installed+available:false"
  // 组合在 UI 里就是"已安装"，不用额外状态。
  if (!['installed', 'available', 'repair'].includes(out.status)) out.status = 'available';
  if (out.minMajor === undefined) out.minMajor = out.minKernelMajor || 0;
  if (!out.publishedAt) out.publishedAt = '';
  return out;
}

/* ── 设置 ──
 * core 回的是 core 字段 + UI 偏好平铺；缺失项补默认值，避免设置页显示 undefined。 */
const SETTINGS_DEFAULTS = {
  theme: 'dark',
  ipCheckService: 'https://ip-api.com/json',
  cacheDir: '',
  cleanCycle: 7,
  diskLimit: 40,
  memoryLimit: 3072,
  autoStart: false,
  language: 'zh-CN',
  shortcut: 'Ctrl+Shift+O',
  headless: true,
  startPort: 9300,
  defaultOsType: 'windows',
  defaultCore: 'chrome'
};

function normSettings(d) {
  const out = Object.assign({}, d || {});
  Object.entries(SETTINGS_DEFAULTS).forEach(([k, v]) => {
    if (out[k] === undefined || out[k] === null || out[k] === '') {
      // 布尔 false 是合法值，只有 undefined/null/'' 才补
      if (k === 'autoStart' || k === 'headless') {
        if (out[k] === undefined || out[k] === null) out[k] = v;
      } else {
        out[k] = v;
      }
    }
  });
  return out;
}

/* ── sync / network ── */
function normSync(d) {
  const out = Object.assign({ masterId: '', slaveIds: [], running: false, columns: 3, gap: 8 }, d || {});
  if (!Array.isArray(out.slaveIds)) out.slaveIds = [];
  if (typeof out.columns !== 'number') out.columns = 3;
  if (typeof out.gap !== 'number') out.gap = 8;
  if (typeof out.running !== 'boolean') out.running = false;
  return out;
}

function normNetwork(d) {
  const out = Object.assign({ mode: 'system' }, d || {});
  if (!['direct', 'system', 'relay'].includes(out.mode)) out.mode = 'system';
  // core 的 relay 是对象；network 视图把它当"节点 id"用（老版本是字符串）
  if (out.relay && typeof out.relay === 'object') {
    out.relayHost = out.relay.host || '';
    out.relayPort = out.relay.port || 0;
    out.relayProtocol = out.relay.protocol || 'socks5';
    out.relay = out.relay.id || '';
  } else if (typeof out.relay !== 'string') {
    out.relay = '';
  }
  /* effective 是后端算出来的"内核实际生效参数"。整个对象靠上面的 Object.assign
     原样留着（别写成白名单，否则后端加字段前端就得跟着改）。这里只做两件保守的
     整形：relay 若被序列化成对象则压回 id，warnings/args 保证是数组。 */
  if (out.effective && typeof out.effective === 'object') {
    const e = Object.assign({}, out.effective);
    if (e.relay && typeof e.relay === 'object') {
      e.relayHost = e.relay.host || '';
      e.relayPort = e.relay.port || 0;
      e.relayProtocol = e.relayProtocol || e.relay.protocol || 'socks5';
      e.relay = e.relay.id || '';
    }
    if (!Array.isArray(e.warnings)) e.warnings = e.warnings ? [String(e.warnings)] : [];
    if (!Array.isArray(e.args)) e.args = e.args ? [String(e.args)] : [];
    out.effective = e;
  }
  return out;
}

/* ── verify ──
 * core 回 {rows:[{field,expected,actual,pass,hard}], actual:{values}, fail, total, ...}
 * ui 的弹窗要 {navigator:{...}, webgl:{...}, timezone, webrtc, checkedAt}。
 * 两种形态都保留：rows 给详细表，navigator/webgl 给现有弹窗。 */
function normVerify(d, windowModel) {
  if (!d || typeof d !== 'object') return d;
  const out = Object.assign({}, d);
  const v = (d.actual && d.actual.values) || d.values || {};
  const num = (x) => (x === null || x === undefined ? 0 : Number(x));
  const rows = Array.isArray(d.rows) ? d.rows : [];

  // languages 在 actual 里可能是 JSON 字符串
  let langs = v.languages;
  if (typeof langs === 'string') {
    try { langs = JSON.parse(langs); } catch (e) { langs = langs ? [langs] : []; }
  }
  if (!Array.isArray(langs)) langs = [];

  out.navigator = {
    userAgent: v.userAgent || '',
    platform: v.platform || '',
    hardwareConcurrency: num(v.hardwareConcurrency),
    deviceMemory: num(v.deviceMemory),
    maxTouchPoints: num(v.maxTouchPoints),
    languages: langs,
    webdriver: v.webdriver
  };
  out.webgl = {
    vendor: v.gpuVendor || '',
    renderer: v.gpuRenderer || ''
  };
  out.timezone = v.timezone || '';
  out.locale = v.locale || '';
  out.webrtc = v.webrtc || v.webRtc || (windowModel ? windowModel.webRtc : '') || '';
  out.screen = {
    width: num(v.screenWidth),
    height: num(v.screenHeight),
    availHeight: num(v.availHeight),
    devicePixelRatio: num(v.devicePixelRatio)
  };
  out.checkedAt = new Date().toISOString();
  out.rows = rows.map((r) => ({
    field: r.field,
    expected: String(r.expected === undefined ? '' : r.expected),
    actual: String(r.actual === undefined ? '' : r.actual),
    pass: Boolean(r.pass),
    hard: Boolean(r.hard),
    note: r.note || ''
  }));
  out.fail = typeof d.fail === 'number' ? d.fail : out.rows.filter((r) => !r.pass).length;
  out.total = typeof d.total === 'number' ? d.total : out.rows.length;
  return out;
}

/* ── 导出 / 导入 ── */
function normExport(d) {
  if (!d || typeof d !== 'object') return d;
  const out = Object.assign({}, d);
  const data = d.data || {};
  if (typeof out.windows !== 'number') out.windows = Array.isArray(data.windows) ? data.windows.length : 0;
  if (typeof out.proxies !== 'number') out.proxies = Array.isArray(data.proxies) ? data.proxies.length : 0;
  if (!out.archive) {
    const dt = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    out.archive = `whorl-${dt.getFullYear()}-${pad(dt.getMonth() + 1)}-${pad(dt.getDate())}.tar.br`;
  }
  out.ok = true;
  return out;
}

function normImport(d) {
  if (!d || typeof d !== 'object') return d;
  const out = Object.assign({}, d);
  // core 的 imported 是 {windows:N, proxies:N, groups:N} 对象；UI 当数字用
  if (out.imported && typeof out.imported === 'object') {
    out.counts = Object.assign({}, out.imported);
    out.imported = Number(out.imported.windows || 0);
  }
  if (typeof out.imported !== 'number') out.imported = 0;
  if (typeof out.conflicts !== 'number') out.conflicts = 0;
  out.ok = true;
  return out;
}

/* ── 索引：把 listProxies / listGroups 的结果缓存成 map，给 window 展开兜底 ── */
export const index = {
  proxies: new Map(),
  groups: new Map(),
  reset() {
    this.proxies.clear();
    this.groups.clear();
  },
  putProxies(list) {
    (list || []).forEach((p) => { if (p && p.id) this.proxies.set(p.id, p); });
  },
  putGroups(list) {
    (list || []).forEach((g) => { if (g && g.id) this.groups.set(g.id, g); });
  }
};

/* ── 主入口 ──
 * which 是请求的语义类型（由 api.js 的调用点传），不是 URL pattern 匹配 ——
 * URL 里有 /windows/{id}/args 这种前缀相同的路径，按字符串前缀猜太脆。 */
export function normalize(which, data) {
  if (data === null || data === undefined) return data;
  switch (which) {
    case 'windowList': {
      const list = unwrapList(data).map((w) => normWindow(w, index));
      return list;
    }
    case 'window': {
      const w = data.item || data.window || data;
      return normWindow(w, index);
    }
    case 'proxyList': {
      const list = unwrapList(data).map(normProxy);
      index.putProxies(list);
      return list;
    }
    case 'proxy':
      return normProxy(data.proxy || data.item || data);
    case 'groupList': {
      const list = unwrapList(data).map(normGroup);
      index.putGroups(list);
      return list;
    }
    case 'group':
      return normGroup(data.group || data.item || data);
    case 'kernelList': {
      const list = unwrapList(data, 'versions').map(normKernel);
      return list;
    }
    case 'settings':
      return normSettings(data.settings || data);
    case 'sync':
      return normSync(data.sync || data);
    case 'network':
      return normNetwork(data.network || data);
    case 'verify':
      return normVerify(data);
    case 'apiKey': {
      const k = Object.assign({ value: '', createdAt: '', lastUsedAt: null }, data || {});
      if (!k.value && data && data.key) k.value = data.key;
      return k;
    }
    case 'export':
      return normExport(data);
    case 'import':
      return normImport(data);
    case 'health':
      return data;
    default:
      return data;
  }
}

/* ── 反向：发请求前把视图模型洗成后端能吃的形状 ──
 *
 * 白名单的来源是 server 侧 applyPatch 接受的键。这里**不**做"砍字段"的强校验
 * （core 已经忽略未知键），只做三件必须做的事：
 *   1. status: 'stopped' 不能直接发（core 的 idle 才是已停止），整键去掉；
 *   2. 展开出来的 proxy/group/running/port 是只读派生值，发回去会让 core 困惑；
 *   3. 时间字段回退成毫秒（UI 里是 ISO 字符串）。 */
/* risk 是后端算出来的只读摘要（写回会被 core 当成未知字段），不要随更新请求发出去。
 * userAgentManual 同理：它是服务端从"补丁里有没有非空 userAgent"推出来的判别位，
 * 由前端回传没有意义（applyPatch 里也没有对应 setter），但发出去会让读代码的人
 * 以为"改它就能改判别位"。整键剥掉，语义只留 userAgent 一条通道。 */
const WINDOW_READONLY = ['proxy', 'group', 'running', 'port', 'risk', 'cdpWindowId', 'userAgentManual'];

export function denormalizeWindow(body) {
  if (!body || typeof body !== 'object') return body;
  const out = {};
  Object.entries(body).forEach(([k, v]) => {
    if (WINDOW_READONLY.includes(k)) return;
    if (k === 'status') {
      const mapped = statusToCore(v);
      // 'stopped' 对应 core 的 idle，但"把窗口状态改成 idle"没有业务含义（关窗口才是），
      // 所以只在显式 running/error 时透传。
      if (mapped && mapped !== 'idle') out.status = mapped;
      return;
    }
    if (WINDOW_TIME_KEYS.includes(k)) {
      // 只读时间戳，创建/更新由 core 自己打
      return;
    }
    if (k === 'deviceMemory') {
      // UI 的下拉里有 16/32/64 GB，但 navigator.deviceMemory 的规范上限就是 8，
      // core 的 Validate 也只收 1/2/4/8。这里收敛，否则"从下拉里选 16G"直接 400。
      const n = Number(v) || 8;
      out.deviceMemory = n >= 8 ? 8 : (n >= 4 ? 4 : (n >= 2 ? 2 : 1));
      return;
    }
    /* brand / brandVersion 的空串是**没有语义**的：
     *   - 后端 applyPatch 会把 "" 原样写进 Brand，随后 fpgen.DeriveUserAgent("") 落到
     *     未知品牌 → Chrome 档，而 store 里的 Brand 是空 —— 派生值与落库值分叉，
     *     这正是 P2-1 那一类问题（verify 自证链断裂）；
     *   - 用户在表单里选「不指定」的语义是"别动品牌"，那就应该整键不发，
     *     而不是发一个空串让后端清空。
     * 所以这里把空串整键去掉；有值时原样发（值必须是 Chrome/Edge/Opera/Vivaldi
     * 之一，由 fpgen.BrandTierFor 匹配，大小写不敏感）。
     * brandVersion 跟 brand 成对：brand 没发时单独发一个版本号也会命中 uaInputsIn
     * 触发 UA 重算（用户没改品牌却被改了 UA），所以一起剥掉。 */
    if (k === 'brand' || k === 'brandVersion') {
      if (!String(body.brand || '').trim()) return;
      if (!String(v || '').trim()) return;
      out[k] = String(v).trim();
      return;
    }
    /* 数值字段：UI 的 <input type="number"> 在清空时给空串，直接发会让 json.Unmarshal
     * 报错（期望 number 收到 string）→ 整个 PUT 400。统一在这里收敛成整数/浮点。 */
    if (k === 'storageQuota' || k === 'taskbarHeight') {
      const n = Math.round(Number(v));
      if (!Number.isFinite(n)) return;
      out[k] = k === 'storageQuota' ? Math.max(0, n) : Math.max(0, n);
      return;
    }
    /* latitude / longitude 是 float64（model.Window 的 setFloat 白名单）。
     * 后端把 (0,0) 当"没有坐标"（inject.BuildConfigWithGeo），所以 0 必须原样发出去：
     * 用户从手动档切回别的档时，残留的旧坐标要能被清零，不能被"空值跳过"吃掉。 */
    if (k === 'latitude' || k === 'longitude') {
      const n = Number(v);
      if (!Number.isFinite(n)) return;
      out[k] = k === 'latitude' ? Math.max(-90, Math.min(90, n)) : Math.max(-180, Math.min(180, n));
      return;
    }
    if (k === 'maxTouchPoints' && typeof v === 'string') {
      // UI 的 "maxTouchPointsOff" 是"不支持触控"的哨兵值
      out.maxTouchPoints = v === 'maxTouchPointsOff' ? 0 : (Number(v) || 0);
      return;
    }
    out[k] = v;
  });
  return out;
}

/* 代理：UI 用 account，core 用 username；password 空串表示"不改"（编辑时留空即保留原值）。 */
export function denormalizeProxy(body) {
  if (!body || typeof body !== 'object') return body;
  const out = {};
  Object.entries(body).forEach(([k, v]) => {
    if (['account', 'raw', 'maskedPassword', 'status', 'latency', 'latencyMs', 'flag',
      'renewable', 'exitIp', 'country', 'region', 'city', 'timezone', 'lastCheckAt',
      'lastCheckOk', 'lastError', 'isp', 'hasPassword'].includes(k)) return;
    if (k === 'password' && !v) return; // 空密码 = 不改
    out[k] = v;
  });
  if (body.account !== undefined && out.username === undefined) out.username = body.account;
  return out;
}

/* ── 网络配置的反向：UI 形态 → core 形态 ──
 *
 * normNetwork 为了渲染把 relay 压成了 id，并额外塞了 relayHost / relayPort /
 * relayProtocol / effective 三个派生字段。而 core 的 PUT /network 用
 * DisallowUnknownFields 解码（故意的：写路径不许夹带垃圾），于是把归一后的对象
 * 原样回传就会 400 `unknown field "relayHost"` —— UI 切一次模式就整页报错，
 * 而 mode 其实根本没存进去。
 *
 * 这里只挑 core 认识的两个键：mode 与 relay（对象形态，字段名与 model.Relay 对齐）。
 * relay 的 host/port/protocol 只在"当前选中的就是那个节点"时才回填 ——
 * 切换节点时不能把上一个节点的地址贴到新 id 上。
 */
export function denormalizeNetwork(body, prev) {
  const b = body || {};
  const out = { mode: ['direct', 'system', 'relay'].includes(b.mode) ? b.mode : 'system' };
  const id = typeof b.relay === 'string' ? b.relay : (b.relay && b.relay.id) || '';
  if (id) {
    const relay = { id };
    const same = !prev || !prev.relay || prev.relay === id;
    if (same && typeof b.relay === 'object' && b.relay) {
      if (b.relay.host) relay.host = b.relay.host;
      if (b.relay.port) relay.port = Number(b.relay.port) || 0;
      if (b.relay.protocol) relay.protocol = b.relay.protocol;
    } else if (same && b.relayHost) {
      relay.host = b.relayHost;
      if (b.relayPort) relay.port = Number(b.relayPort) || 0;
      if (b.relayProtocol) relay.protocol = b.relayProtocol;
    }
    out.relay = relay;
  }
  return out;
}
