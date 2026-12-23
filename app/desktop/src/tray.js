'use strict';
/**
 * Tray menu: show main window / open data dir / quit.
 * Icon fallback chain: resources/icon.png -> electron's bundled default.
 */

const fs = require('node:fs');
const path = require('node:path');

let Tray = null;
let Menu = null;
let nativeImage = null;
function lazyElectron() {
  if (Tray) return;
  // require lazily so this module stays importable from plain node (tests)
  // eslint-disable-next-line global-require
  const electron = require('electron');
  Tray = electron.Tray;
  Menu = electron.Menu;
  nativeImage = electron.nativeImage;
}

function resolveIcon(resourcesDir) {
  const candidates = [
    path.join(resourcesDir, 'icon.png'),
    path.join(resourcesDir, 'iconTemplate.png'),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

class TrayController {
  constructor(opts = {}) {
    this.log = opts.log || (() => {});
    this.resourcesDir = opts.resourcesDir;
    this.onShow = opts.onShow || (() => {});
    this.onQuit = opts.onQuit || (() => {});
    this.onOpenDataDir = opts.onOpenDataDir || (() => {});
    this.onArrange = opts.onArrange || null;
    this.onNewWindow = opts.onNewWindow || null;
    this.tray = null;
  }

  create() {
    lazyElectron();
    const iconPath = resolveIcon(this.resourcesDir);
    let image;
    if (iconPath) {
      image = nativeImage.createFromPath(iconPath);
      if (image.isEmpty()) image = undefined;
    }
    if (!image) {
      // 16x16 transparent fallback so tray creation never throws on empty icom
      const empty = nativeImage.createEmpty();
      image = empty.isEmpty() ? undefined : empty;
    }
    try {
      this.tray = new Tray(image && !image.isEmpty() ? image : nativeImage.createEmpty());
    } catch (e) {
      this.log(`tray: create failed: ${e.message}`);
      return null;
    }
    this.tray.setToolTip('Whorl');
    this.refresh();
    this.tray.on('click', () => this.onShow());
    // double-click is the Windows convention; harmless elsewhere
    this.tray.on('double-click', () => this.onShow());
    return this.tray;
  }

  refresh(state = {}) {
    if (!this.tray) return;
    lazyElectron();
    const template = [
      { label: state.windowCount != null ? `显示主窗口 (${state.windowCount} 窗)` : '显示主窗口', click: () => this.onShow() },
      ...(this.onNewWindow ? [{ label: '新建辅助窗口', click: () => this.onNewWindow() }] : []),
      ...(this.onArrange ? [{ label: '一键排列', click: () => this.onArrange() }] : []),
      { type: 'separator' },
      { label: '打开数据目录', click: () => this.onOpenDataDir() },
      { type: 'separator' },
      { label: '退出', click: () => this.onQuit() },
    ];
    this.tray.setContextMenu(Menu.buildFromTemplate(template));
  }

  destroy() {
    if (this.tray) { try { this.tray.destroy(); } catch { /* noop */ } this.tray = null; }
  }
}

module.exports = { TrayController, resolveIcon };
