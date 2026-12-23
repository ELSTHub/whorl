
  // =========================================================
  // 9e) navigator.storage.estimate()（审计问题 2：storage-quota 零消费）
  // =========================================================
  function patchStorage() {
    if (!CFG.storageEstimateOn) return;
    if (!HAS_DOM) return;

    // 非安全上下文（http://）里 navigator.storage 不存在 —— 这时**不能**补，
    // "http 页面里凭空有 storage API"本身就是破绽。
    var nav = G.navigator;
    if (!nav || !nav.storage) return;
    var SM = (typeof StorageManager !== 'undefined') ? StorageManager : null;
    var proto = (SM && SM.prototype) ? SM.prototype : Object.getPrototypeOf(nav.storage);
    if (!proto) return;
    var origEstimate = proto.estimate;
    if (typeof origEstimate !== 'function') return;

    var QUOTA = Number(CFG.storageQuotaBytes) || 0;
    var USAGE = Number(CFG.storageUsageBytes) || 0;
    if (QUOTA <= 0) return;
    if (USAGE <= 0 || USAGE > QUOTA) {
      // 兜底：quota 的 5%（Go 侧正常不会走到这里，但绝不允许 usage > quota）
      USAGE = Math.floor(QUOTA / 20);
    }

    // 返回对象每次**新建**：原生也是每次给一个新对象（页面可能改它）。
    // 但数值恒定 —— 同环境连读多次必须逐字节相同。
    //
    // 只有 usage / quota 两个自有属性：Chrome 的 estimate() 返回的就是
    // {usage, quota}，多塞一个 details:undefined 会让 'details' in obj 变成
    // true —— 那是一眼可辨的形状差异（ownKeys 差一项）。
    function makeEstimate() {
      return { usage: USAGE, quota: QUOTA };
    }

    defMethod(proto, 'estimate', mkMethod('estimate', 0, function () {
      // 接收者校验：原生在错误接收者上抛 TypeError（Illegal invocation）。
      //
      // 判据用形状而不是 instanceof：跨 realm / sandbox iframe 里 StorageManager
      // 是另一个 realm 的构造器，instanceof 会把合法接收者误判成非法
      // （与 brandVia 注释里同一个理由）。真机的 StorageManager 一定有 persisted()。
      //
      // 这里**自己抛**而不是委托原生：委托会让"原生到底抛不抛"取决于宿主实现，
      // 而 creepjs 的 'failed illegal error' 判据是确定性的（必须抛 TypeError）。
      if (!this || typeof this !== 'object' ||
          typeof this.persisted !== 'function') {
        throw new TypeError('Illegal invocation');
      }
      return Promise.resolve(makeEstimate());
    }));
  }
