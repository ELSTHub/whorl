import { useEffect, useRef, useState, type Ref } from 'react';
import { Keyboard } from 'lucide-react';
import { setTheme } from '../../lib/theme';
import type { ShellKind, ThemeMode } from '../../lib/types';
import { toast } from '../../components/ui';
import { SectionCard, selectCls, SwitchRow, type SettingsDraft } from './settings-shared';

const THEME_OPTIONS: Array<{ value: ThemeMode; label: string }> = [
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' },
  { value: 'system', label: '跟随系统' }
];

function comboOf(e: React.KeyboardEvent<HTMLInputElement>): string {
  const mods: string[] = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.metaKey) mods.push('Meta');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');
  const k = e.key;
  if (!k || ['Control', 'Meta', 'Alt', 'Shift'].includes(k)) return '';
  if (k.length === 1) return mods.concat(k.toUpperCase()).join('+');
  const named: Record<string, string> = {
    ' ': 'Space', ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right'
  };
  const main = named[k] || k;
  return mods.length ? mods.concat(main).join('+') : main;
}

export function GeneralSection({
  draft, patch, shell, sectionRef
}: {
  draft: SettingsDraft;
  patch: (p: Partial<SettingsDraft>) => void;
  shell: ShellKind;
  sectionRef?: Ref<HTMLElement>;
}) {
  const [recording, setRecording] = useState(false);
  const [showShortcut, setShowShortcut] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (recording) inputRef.current?.focus();
  }, [recording]);

  useEffect(() => {
    if (!recording) return;
    const onBlur = () => setRecording(false);
    const el = inputRef.current;
    el?.addEventListener('blur', onBlur);
    return () => el?.removeEventListener('blur', onBlur);
  }, [recording]);

  const onThemeChange = (value: string) => {
    const mode = (THEME_OPTIONS.some((o) => o.value === value) ? value : 'light') as ThemeMode;
    patch({ theme: mode });
    setTheme(mode);
  };

  return (
    <SectionCard
      id="sec-general"
      title="常规与窗口行为"
      sectionRef={sectionRef}
      right={
        <span className="font-mono text-mono-sm text-on-surface-variant">
          {shell === 'web' ? 'Web 模式' : '桌面客户端'}
        </span>
      }
    >
      <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="settings-theme" className="font-label text-label-md text-on-surface">主题外观</label>
          <select
            id="settings-theme"
            aria-label="主题外观"
            value={draft.theme}
            onChange={(e) => onThemeChange(e.target.value)}
            className={selectCls}
          >
            {THEME_OPTIONS.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
          </select>
        </div>

        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="settings-close-action" className="font-label text-label-md text-on-surface">关闭主窗口时</label>
          <select
            id="settings-close-action"
            aria-label="关闭主窗口时"
            value={draft.minimizeToTray ? 'tray' : 'quit'}
            onChange={(e) => patch({ minimizeToTray: e.target.value === 'tray' })}
            className={selectCls}
          >
            <option value="tray">最小化到系统托盘（保持后台窗口运行）</option>
            <option value="quit">停止所有窗口并退出程序</option>
          </select>
          <span className="font-body text-[12px] text-on-surface-variant">
            {shell === 'web'
              ? '当前是 Web 模式，保存后仅写入本地偏好，桌面壳行为不受影响。'
              : shell === 'tauri'
                ? '保存设置时同步到 Tauri 桌面壳并即时生效。'
                : '保存设置时同步本地偏好；当前桌面壳需接入对应 IPC 后实时生效。'}
          </span>
        </div>
      </div>

      <SwitchRow
        title="新窗口默认无头模式"
        desc="作为「跟随全局默认」窗口的显示模式默认值。开启 = 不单独指定时后台运行；关闭（推荐）= 不单独指定时弹出可见窗口。单独设过显示模式的窗口不受此项影响。"
        checked={draft.headless}
        onChange={(next) => patch({ headless: next })}
        label="默认无头模式"
      />

      <SwitchRow
        title="开机自启"
        desc="仅保存偏好：当前版本后端与桌面壳只记录该值，不会自动注册系统启动项。"
        checked={draft.autoStart}
        onChange={(next) => patch({ autoStart: next })}
        label="开机自启"
      />

      <div className="flex flex-col gap-gutter-xs rounded bg-surface-low border border-outline-variant px-gutter-md py-gutter-sm">
        <div className="flex flex-wrap items-center justify-between gap-gutter-sm">
          <div className="flex flex-col gap-0.5 min-w-0">
            <span className="font-title text-title-sm text-on-surface">全局快捷键</span>
            <span className="font-body text-body-sm text-on-surface-variant">
              {recording
                ? '请直接按下组合键（需含 Ctrl / Alt / Shift / Meta），Esc 取消录制。'
                : `当前记录：${draft.shortcut || '未设置'} · 仅保存偏好，不注册系统级热键`}
            </span>
          </div>
          <div className="flex items-center gap-gutter-xs">
            {recording && (
              <input
                ref={inputRef}
                aria-label="快捷键录制输入"
                readOnly
                value="按下组合键…"
                onKeyDown={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  if (e.key === 'Escape') {
                    setRecording(false);
                    return;
                  }
                  const combo = comboOf(e);
                  if (!combo || !combo.includes('+')) return;
                  patch({ shortcut: combo });
                  setRecording(false);
                  toast('已记录组合键', { desc: `${combo} 将在保存设置时写入偏好（当前仅保存）`, type: 'ok' });
                }}
                className="w-36 rounded border border-primary bg-surface-lowest px-2 py-1 text-center font-mono text-mono-sm text-on-surface focus:outline-none"
              />
            )}
            <button
              type="button"
              aria-pressed={recording}
              onClick={() => {
                if (!showShortcut) setShowShortcut(true);
                setRecording((r) => !r);
              }}
              className="shrink-0 inline-flex items-center gap-1 rounded-full bg-surface-lowest border border-outline-variant px-3 py-1 font-label text-label-md text-on-surface hover:bg-surface-container"
            >
              <Keyboard className="size-3.5" aria-hidden="true" />
              <span>{recording ? '停止录制' : '录制快捷键'}</span>
            </button>
          </div>
        </div>
        {showShortcut && !recording && (
          <p className="font-body text-[12px] text-on-surface-variant">
            桌面壳与内核当前均未读取 shortcut 字段，录制的组合键只写入偏好文件，不会唤起切换面板。
          </p>
        )}
      </div>
    </SectionCard>
  );
}

export default GeneralSection;
