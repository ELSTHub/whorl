/* api-mock-ext.ts — 扩展市场与更新检查的 mock 分支（共享 api-mock 的内存 db）。 */

import type { ExtensionFilter, ExtensionModel, ProxyModel, UpdatesState } from './types';
import { db } from './api-mock';

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export function toProxyText(list: Array<Partial<ProxyModel>>): string {
  return (list || []).map((p) => {
    const scheme = p.protocol || 'http';
    const auth = p.account || p.username ? `${p.account || p.username}:${p.password || ''}@` : '';
    const line = `${scheme}://${auth}${p.host}:${p.port}`;
    return p.remark ? `${line} ${p.remark}` : line;
  }).join('\n');
}

export const mockExt = {
  async listExtensions(filter?: ExtensionFilter): Promise<ExtensionModel[]> {
    await wait(90);
    const f = filter || {};
    const kw = String(f.q || '').trim().toLowerCase();
    return db.extensions.filter((x) => {
      if (f.source && f.source !== 'all' && x.source !== f.source) return false;
      if (!kw) return true;
      return (x.name + ' ' + (x.description || '') + ' ' + x.id).toLowerCase().includes(kw);
    }).map((x) => Object.assign({}, x));
  },
  async uploadExtension(file?: File): Promise<ExtensionModel> {
    await wait(320);
    const fname = file && file.name ? file.name : 'extension.zip';
    const name = fname.replace(/\.(zip|crx)$/i, '');
    const id = 'mock_' + Math.random().toString(16).slice(2, 10);
    const item: ExtensionModel = {
      id, name, version: '0.0.0-mock',
      description: `mock 模式：未解析包内 manifest，按文件名 <${fname}> 生成占位记录。`,
      manifestVersion: 3, path: '/data/extensions/' + id + '/0.0.0-mock',
      source: /\.crx$/i.test(fname) ? 'crx' : 'upload', sourceUrl: '',
      enabled: true, sizeBytes: (file && file.size) || 0, iconUrl: '', createdAt: Date.now()
    };
    db.extensions.unshift(item);
    return { ...item };
  },
  async installExtension(storeId: string) {
    await wait(700);
    const hit = db.extensions.find((x) => x.id === storeId);
    if (hit) return { extension: Object.assign({}, hit), url: hit.sourceUrl || '', httpStatus: 200 };
    const item: ExtensionModel = {
      id: storeId, name: 'Web Store 扩展 ' + storeId.slice(0, 6), version: '1.0.0',
      description: 'mock 模式：按扩展 ID 造的占位记录，真实下载由后端完成。',
      manifestVersion: 3, path: '/data/extensions/' + storeId + '/1.0.0',
      source: 'webstore', sourceUrl: 'https://chromewebstore.google.com/detail/' + storeId,
      enabled: true, sizeBytes: 524288, iconUrl: '', createdAt: Date.now()
    };
    db.extensions.unshift(item);
    return { extension: { ...item }, url: item.sourceUrl || '', httpStatus: 200 };
  },
  async getExtension(id: string) {
    await wait(50);
    const x = db.extensions.find((e) => e.id === id);
    if (!x) throw new Error('extension not found: ' + id);
    return Object.assign({}, x);
  },
  async updateExtension(id: string, patch: Partial<ExtensionModel>) {
    await wait(110);
    const i = db.extensions.findIndex((e) => e.id === id);
    if (i < 0) throw new Error('extension not found: ' + id);
    db.extensions[i] = Object.assign({}, db.extensions[i], patch);
    return Object.assign({}, db.extensions[i]);
  },
  async deleteExtension(id: string) {
    await wait(90);
    const i = db.extensions.findIndex((e) => e.id === id);
    if (i < 0) throw new Error('extension not found: ' + id);
    db.extensions.splice(i, 1);
    return { deleted: id };
  },
  async updates(): Promise<UpdatesState> {
    await wait(90);
    const now = Date.now();
    return {
      items: [
        { component: 'client', current: '0.1.0', available: '', channel: 'local', downloaded: false, updateReady: false, source: 'mock', checkedAt: now, notes: '离线演示：本地清单里没有更高版本' },
        { component: 'kernel', current: db.kernels[0] ? db.kernels[0].version : '150.0.7871.186', available: '', channel: 'local', downloaded: false, updateReady: false, source: 'mock', checkedAt: now, notes: '离线演示：kernel/ 下没有更高版本' },
        { component: 'extension', current: '1.0', available: '', channel: 'local', downloaded: false, updateReady: false, source: 'mock', checkedAt: now, notes: '离线演示：内置注入扩展已是最新' }
      ],
      total: 3, updatable: 0, channel: 'local', source: 'mock', checkedAt: now,
      note: '离线演示数据：真后端会扫 <home>/kernel/ 与本地清单文件'
    };
  }
};
