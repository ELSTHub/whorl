function whorlStartExtensionSync(credentials) {
  if (!chrome.management) return;

  const alarmName = 'whorl-ext-sync';
  const disabling = new Map();
  const requests = new Map();
  const installedAt = new Map();
  const removed = new Set();
  const pendingRemovals = new Map();
  let watching = false;
  let lastEventAt = 0;

  function eventTime() {
    lastEventAt = Math.max(Date.now(), lastEventAt + 1);
    return lastEventAt;
  }

  async function post(path, payload) {
    const { url, token } = credentials();
    const response = await fetch(url + '/v1/extensions/' + path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Whorl-Session': token },
      body: JSON.stringify(payload),
    });
    if (!response.ok) throw new Error(path + ': HTTP ' + response.status);
    return response.json();
  }

  function warn(error) {
    console.warn('[Whorl] 扩展同步失败', error.message);
  }

  function disable(id) {
    if (id === chrome.runtime.id) return Promise.resolve(false);
    if (disabling.has(id)) return disabling.get(id);
    const task = (async () => {
      try {
        // Chromium requires an interactive confirmation to uninstall another extension.
        // The backend removes its files and this disables the running instance.
        await chrome.management.setEnabled(id, false);
        return true;
      } catch (error) {
        const list = await chrome.management.getAll();
        if (!list.some((item) => item.id === id)) return true;
        warn(error);
        return false;
      }
    })().finally(() => disabling.delete(id));
    disabling.set(id, task);
    return task;
  }

  async function applyUninstall({ uninstall: ids = [] }) {
    const results = await Promise.all(ids.map(disable));
    return ids.filter((_, index) => results[index]);
  }

  function enqueue(id, send) {
    const request = (requests.get(id) || Promise.resolve()).then(send).catch(warn);
    requests.set(id, request);
    return request.finally(() => {
      if (requests.get(id) === request) requests.delete(id);
    });
  }

  async function reportRemoval(id) {
    const removal = pendingRemovals.get(id);
    if (!removal) return;
    await applyUninstall(await post('removed', { id, at: removal }));
    if (pendingRemovals.get(id) === removal) pendingRemovals.delete(id);
  }

  function report(info) {
    if (info.type !== 'extension' || info.id === chrome.runtime.id || disabling.has(info.id)) return;
    return enqueue(info.id, async () => {
      await reportRemoval(info.id);
      if (removed.has(info.id)) return;
      const at = installedAt.get(info.id);
      await applyUninstall(await post('installed', { id: info.id, type: info.type, at }));
    });
  }

  async function watch() {
    if (watching) return;
    watching = true;
    try {
      let acknowledged = [];
      for (;;) {
        const update = await post('sync', { acknowledged, wait: true });
        acknowledged = await applyUninstall(update);
        if (update.uninstall?.length && !acknowledged.length) break;
      }
    } catch (error) {
      warn(error);
    } finally {
      watching = false;
    }
  }

  async function reconcile() {
    try {
      const acknowledged = await applyUninstall(await post('sync', {}));
      if (acknowledged.length) await post('sync', { acknowledged });
      for (const id of pendingRemovals.keys()) await enqueue(id, () => reportRemoval(id));
      for (const item of await chrome.management.getAll()) await report(item);
    } catch (error) {
      warn(error);
    }
    void watch();
  }

  chrome.management.onInstalled.addListener((info) => {
    if (info.type !== 'extension' || info.id === chrome.runtime.id) return;
    removed.delete(info.id);
    installedAt.set(info.id, eventTime());
    void report(info);
  });
  chrome.management.onUninstalled.addListener((id) => {
    if (id === chrome.runtime.id) return;
    removed.add(id);
    installedAt.delete(id);
    pendingRemovals.set(id, eventTime());
    void enqueue(id, () => reportRemoval(id));
  });
  if (chrome.alarms) {
    chrome.alarms.onAlarm.addListener((alarm) => {
      if (alarm.name === alarmName) void reconcile();
    });
    chrome.alarms.get(alarmName).then((alarm) => {
      if (!alarm) return chrome.alarms.create(alarmName, { periodInMinutes: 0.5 });
    }).catch(warn);
  }
  void reconcile();
}
