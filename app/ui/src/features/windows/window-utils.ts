import type { GroupModel, WindowModel } from '../../lib/types';

export type TabKey = 'all' | 'running' | 'stopped' | 'risk';

export function isWindowRunning(w: WindowModel): boolean {
  return w.status === 'running' || w.running === true;
}

export function isWindowRisk(w: WindowModel): boolean {
  return Boolean(w.injectionLost || (w.risk && Number(w.risk.count) > 0) || w.proxy?.status === 'error');
}

export interface WindowIndexEntry {
  win: WindowModel;
  hay: string;
  running: boolean;
  risk: boolean;
  groupId: string;
  seq: number;
}

/** 预计算每行的小写搜索索引，零防抖筛选只需一次 includes。 */
export function buildWindowIndex(
  windows: WindowModel[],
  proxies: Array<{ id: string }> = [],
  groups: GroupModel[] = []
): WindowIndexEntry[] {
  const groupMap = new Map(groups.map((g) => [g.id, g]));
  const proxyMap = new Map(proxies.map((p) => [p.id, p]));
  const entries = windows.map((raw, idx) => {
    const proxy = raw.proxy || (raw.proxyId ? (proxyMap.get(raw.proxyId) as WindowModel['proxy']) : null) || null;
    const group = raw.group || (raw.groupId ? groupMap.get(raw.groupId) || null : null);
    const w: WindowModel = proxy !== raw.proxy || group !== raw.group ? { ...raw, proxy, group } : raw;
    const running = isWindowRunning(w);
    const risk = isWindowRisk(w);
    const p = w.proxy;
    const hay = [
      w.name, w.remark, w.osVersion, w.coreVersion, w.platformId, w.timezone, w.languageView,
      group?.name || '', String(w.seq ?? ''),
      p ? `${p.host} ${p.exitIp || ''} ${p.country || ''} ${p.port || ''} ${p.remark || ''}` : '直连',
      w.userAgent
    ].join(' ').toLowerCase();
    const groupId = w.groupId || '';
    return { win: w, hay, running, risk, groupId, seq: typeof w.seq === 'number' ? w.seq : idx };
  });
  entries.sort((a, b) => Number(b.running) - Number(a.running) || a.seq - b.seq);
  return entries;
}

const NOTICE_KEY = 'whorl.ipNoticeSeen';
const memorySeen = new Map<string, string>();

export function noticeSeen(id: string, at: string | number | null | undefined): boolean {
  const key = String(at ?? '');
  if (memorySeen.get(id) === key) return true;
  try {
    const raw = sessionStorage.getItem(NOTICE_KEY);
    const map = raw ? (JSON.parse(raw) as Record<string, string>) : {};
    if (map[id] === key) {
      memorySeen.set(id, key);
      return true;
    }
  } catch { /* sessionStorage 不可用时退化为内存记账 */ }
  return false;
}

export function markNoticeSeen(id: string, at: string | number | null | undefined): void {
  const key = String(at ?? '');
  memorySeen.set(id, key);
  try {
    const raw = sessionStorage.getItem(NOTICE_KEY);
    const map = raw ? (JSON.parse(raw) as Record<string, string>) : {};
    map[id] = key;
    sessionStorage.setItem(NOTICE_KEY, JSON.stringify(map));
  } catch { /* 忽略写入失败 */ }
}

export function readInitialQuery(prop?: string): string {
  if (prop !== undefined) return prop;
  if (typeof window === 'undefined') return '';
  const hash = window.location.hash || '';
  const qIdx = hash.indexOf('?');
  if (qIdx === -1) return '';
  return new URLSearchParams(hash.slice(qIdx + 1)).get('q') || '';
}
