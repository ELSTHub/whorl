import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import NumberFlow from '@number-flow/react';
import {
  AlertCircle,
  ArrowDownToLine,
  ArrowLeft,
  ExternalLink,
  FolderOpen,
  Loader2,
  RefreshCw,
  ShieldCheck,
  Trash2
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { message } from './ui/message';
import { api } from '../lib/api';
import { formatTagVersion, isDevMode } from '../lib/appVersion';
import { formatApiError, formatUpdateError, fmtBytes, isKernelMissingError } from '../lib/format';
import {
  checkUpdate,
  getHostVersions,
  getUiConfig,
  installUpdate,
  onUpdateAvailable,
  onUpdateProgress,
  openDataDir,
  openExternalUrl,
  setUiConfig
} from '../lib/host';
import { DEFAULT_KERNEL_LABEL, DEFAULT_KERNEL_VERSION, downloadDefaultKernel, getKernelUpdateInfo, isDefaultKernelReady } from '../lib/kernel-download';
import { splitVersionTag } from '../lib/v01';
import { queryKeys } from '../queries/keys';
import { useKernels, useSettings, useWindows } from '../queries/hooks';
import { AnimatedCheckDraw, AnimatedCopyCheckIcon } from './AnimatedIcons';
import { EASE_OUT, SPRING_GLIDE } from './motion';
import { RemoveKernelModal, LockProxyFingerprintConfirmModal, UpdateGuardModal } from './SecondaryModals';
import { KernelUpgradeModal } from './KernelUpgradeModal';

export const GITHUB_RELEASES_URL = 'https://github.com/ELSTHub/whorl/releases/latest';

export interface SettingsViewProps {
  runningCount?: number;
  updateVersion?: string | null;
  onUpdateVersionChange?: (version: string | null) => void;
  onBack?: () => void;
}

export function SettingsView({
  runningCount: controlledRunningCount,
  updateVersion: controlledUpdateVersion,
  onUpdateVersionChange,
  onBack
}: SettingsViewProps = {}) {
  const queryClient = useQueryClient();

  const kernelsQuery = useKernels();
  const settingsQuery = useSettings();
  const windowsQuery = useWindows();

  const derivedRunningCount = (windowsQuery.data || []).filter((w) => w.status === 'running' || w.running === true).length;
  const runningCount = controlledRunningCount ?? derivedRunningCount;

  // Card 1: Kernel state
  const [kernelBusy, setKernelBusy] = useState<'download' | 'verify' | 'remove' | null>(null);
  const [kernelProgress, setKernelProgress] = useState(100);
  const [kernelNote, setKernelNote] = useState('');
  const [kernelError, setKernelError] = useState<string | null>(null);
  const [verifyState, setVerifyState] = useState<'idle' | 'ok' | 'fail'>('idle');
  const [removeKernelOpen, setRemoveKernelOpen] = useState(false);
  const [kernelUpgradeOpen, setKernelUpgradeOpen] = useState(false);

  const kernelReady = isDefaultKernelReady(kernelsQuery.data, settingsQuery.data);
  const kernelUpdateInfo = getKernelUpdateInfo(kernelsQuery.data, settingsQuery.data);

  const handleKernelDownload = async () => {
    if (kernelBusy) return;
    setKernelBusy('download');
    setKernelError(null);
    setKernelProgress(0);
    setKernelNote('下载中 · 0%');
    try {
      await downloadDefaultKernel(true, {
        onProgress: (pct, note) => {
          setKernelProgress(pct);
          setKernelNote(note);
        }
      });
      setKernelError(null);
      setVerifyState('idle');
      message.success('内核已就绪');
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all })
      ]);
    } catch (err) {
      const msg = formatApiError(err, '内核下载失败');
      setKernelError(msg);
      message.error(`内核下载失败：${msg}`);
    } finally {
      setKernelBusy(null);
    }
  };

  const handleKernelIntegrity = async () => {
    if (kernelBusy) return;
    setKernelBusy('verify');
    setKernelError(null);
    try {
      const res = await api.kernelIntegrity();
      if (res && (res as { ok?: boolean }).ok === false) {
        setVerifyState('fail');
        const rawErr = (res as { error?: unknown }).error;
        const detail = typeof rawErr === 'string'
          ? rawErr
          : (rawErr && typeof rawErr === 'object' && typeof (rawErr as { message?: unknown }).message === 'string')
            ? String((rawErr as { message?: string }).message)
            : '';
        if (isKernelMissingError(res) || (detail && isKernelMissingError(new Error(detail)))) {
          setKernelError('尚未安装浏览器内核，请先点击「下载内核」');
        } else {
          setKernelError(detail || '内核完整性校验未通过，请点击「下载 / 修复内核」修复');
        }
      } else {
        setVerifyState('ok');
        message.success('内核完整性校验通过');
      }
    } catch (err) {
      setVerifyState('fail');
      setKernelError(
        isKernelMissingError(err)
          ? '尚未安装浏览器内核，请先点击「下载内核」'
          : formatApiError(err, '完整性校验失败')
      );
    } finally {
      setKernelBusy(null);
    }
  };

  const handleRemoveKernel = async () => {
    if (kernelBusy) return;
    setKernelBusy('remove');
    setKernelError(null);
    try {
      if (runningCount > 0) {
        await api.stopAllWindows();
      }
      const res = await api.removeKernel();
      setRemoveKernelOpen(false);
      setKernelError(null);
      setVerifyState('idle');
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all })
      ]);
      const freed = Number(res?.freedBytes || 0);
      if (freed > 0) {
        message.success(`已释放内核空间 ${fmtBytes(freed)}`);
      } else {
        message.success('已移除浏览器内核');
      }
    } catch (err) {
      const msg = formatApiError(err, '移除内核失败');
      setRemoveKernelOpen(false);
      setKernelError(msg);
      message.error(`移除内核失败：${msg}`);
    } finally {
      setKernelBusy(null);
    }
  };
  const [versionInfo, setVersionInfo] = useState<{ text: string; full: string; build: string | null; dev: boolean }>({
    text: '',
    full: '',
    build: null,
    dev: false
  });
  const [autoCheckUpdate, setAutoCheckUpdate] = useState(true);
  const [updaterProxy, setUpdaterProxy] = useState('');
  const [proxySaving, setProxySaving] = useState(false);
  const [proxyError, setProxyError] = useState<string | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [localUpdateVersion, setLocalUpdateVersion] = useState<string | null>(null);
  const [updateBody, setUpdateBody] = useState('');
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [updateGuardOpen, setUpdateGuardOpen] = useState(false);
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgress, setUpdateProgress] = useState(0);
  const [copiedVer, setCopiedVer] = useState(false);

  const updateVersion = controlledUpdateVersion !== undefined ? controlledUpdateVersion : localUpdateVersion;
  const setUpdateVersion = useCallback((v: string | null) => {
    setLocalUpdateVersion(v);
    onUpdateVersionChange?.(v);
  }, [onUpdateVersionChange]);

  useEffect(() => {
    let alive = true;
    void getHostVersions().then((v) => {
      if (!alive) return;
      const dev = isDevMode(v);
      if (dev) {
        setVersionInfo({ text: '开发模式', full: '开发模式', build: null, dev: true });
        return;
      }
      const rawTag = v.shell === 'web' && !v.app ? 'Web' : formatTagVersion(v.app) || String(v.app || 'unknown');
      const sp = splitVersionTag(rawTag);
      setVersionInfo({ text: sp.short, full: sp.full, build: sp.build, dev: false });
    }).catch(() => {});

    void getUiConfig().then((cfg) => {
      if (!alive) return;
      if (typeof cfg.autoUpdate === 'boolean') setAutoCheckUpdate(cfg.autoUpdate);
      if (typeof cfg.minimizeToTray === 'boolean') setMinimizeToTray(cfg.minimizeToTray);
      if (typeof cfg.updaterProxy === 'string') setUpdaterProxy(cfg.updaterProxy);
    });

    const unsubAvail = onUpdateAvailable((payload) => {
      if (!alive) return;
      setUpdateVersion(payload.version);
      setUpdateBody(payload.body || '');
      setUpdateError(null);
    });

    const unsubProg = onUpdateProgress((p) => {
      if (!alive) return;
      if (p.phase === 'downloading') {
        setUpdateInstalling(true);
        if (p.total && p.total > 0) {
          setUpdateProgress(Math.max(0, Math.min(100, Math.round(((p.downloaded || 0) / p.total) * 100))));
        }
        if (p.version) setUpdateVersion(p.version);
      } else if (p.phase === 'installing') {
        setUpdateInstalling(true);
        setUpdateProgress(100);
      } else if (p.phase === 'error') {
        setUpdateInstalling(false);
        setUpdateError(p.message || '更新下载或安装失败');
      }
    });

    return () => {
      alive = false;
      unsubAvail();
      unsubProg();
    };
  }, [setUpdateVersion]);

  const curVer = { short: versionInfo.text, full: versionInfo.full, build: versionInfo.build };
  const nextVer = updateVersion ? splitVersionTag(updateVersion) : null;

  const handleCopyVersion = () => {
    void navigator.clipboard?.writeText(curVer.full).catch(() => {});
    setCopiedVer(true);
    message.success('已复制完整版本号');
    setTimeout(() => setCopiedVer(false), 1500);
  };

  const handleAutoUpdateToggle = async () => {
    const next = !autoCheckUpdate;
    setAutoCheckUpdate(next);
    const res = await setUiConfig({ autoUpdate: next });
    if (res && (res.ok === false || res.error)) {
      setAutoCheckUpdate(!next);
      message.error(`更新偏好保存失败：${String(res.error || '桌面配置写入失败')}`);
    }
  };

  const handleSaveUpdaterProxy = async () => {
    if (proxySaving) return;
    setProxySaving(true);
    setProxyError(null);
    try {
      const val = updaterProxy.trim();
      const res = await setUiConfig({ updaterProxy: val || null });
      if (res && (res.ok === false || res.error)) {
        setProxyError(String(res.error || '更新代理地址校验未通过'));
        return;
      }
      if (res && 'updaterProxy' in res) {
        setUpdaterProxy(String(res.updaterProxy || ''));
      }
      message.success(val ? '已保存更新代理地址' : '已清空更新代理，恢复直连');
    } catch (err) {
      setProxyError(formatApiError(err, '保存更新代理失败'));
    } finally {
      setProxySaving(false);
    }
  };

  const handleCheckUpdate = async () => {
    if (checkingUpdate || updateInstalling) return;
    setCheckingUpdate(true);
    setUpdateError(null);
    try {
      const res = await checkUpdate();
      const reason = String(res?.reason || '').trim();
      if (res?.error) {
        setUpdateError(formatUpdateError(String(res.error)));
        return;
      }
      if (reason.startsWith('check_failed')) {
        setUpdateError(formatUpdateError(reason));
        return;
      }
      if (reason === 'updater_not_configured') {
        setUpdateError('桌面更新器未配置（updater_not_configured），可前往 GitHub Releases 手动下载安装包。');
        return;
      }
      if (reason === 'dev_mode' || res?.dev) {
        message.info('开发模式下已跳过版本对比');
        return;
      }
      if (res?.available && res.version) {
        setUpdateVersion(res.version);
        setUpdateBody(res.body || '');
        message.info(`发现新版本 ${splitVersionTag(res.version).short}`);
        return;
      }
      if (reason === 'up_to_date' || !reason) {
        message.info('当前已是最新版本');
      } else {
        setUpdateError(`检查更新未完成（${reason}），可前往 GitHub Releases 手动下载`);
      }
    } catch (err) {
      setUpdateError(formatApiError(err, '检查更新失败'));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const runInstallUpdate = useCallback(async () => {
    setUpdateGuardOpen(false);
    setUpdateInstalling(true);
    setUpdateError(null);
    setUpdateProgress(0);
    try {
      if (runningCount > 0) {
        await api.stopAllWindows().catch(() => {});
        await queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
      }
      const res = await installUpdate();
      const reason = String(res?.reason || '').trim();
      if (res?.error) {
        setUpdateError(String(res.error));
      } else if (reason && !['restarting', 'up_to_date'].includes(reason)) {
        if (reason === 'not_desktop') {
          setUpdateError('当前为 Web 模式，桌面在线更新需在桌面客户端内执行');
        } else if (reason === 'updater_not_configured') {
          setUpdateError('桌面更新器未配置（updater_not_configured），请前往 GitHub Releases 手动下载');
        } else if (reason === 'dev_mode') {
          setUpdateError('开发模式不支持在线安装更新（dev_mode），请前往 GitHub Releases 手动下载');
        } else if (reason.startsWith('check_failed')) {
          setUpdateError(formatUpdateError(reason));
        } else {
          setUpdateError(reason);
        }
      } else if (reason === 'up_to_date') {
        message.info('当前已是最新版本');
      } else {
        message.success('正在下载并安装更新');
      }
    } catch (err) {
      setUpdateError(formatApiError(err, '下载并安装更新失败'));
    } finally {
      setUpdateInstalling(false);
    }
  }, [runningCount, queryClient]);

  const handleRequestInstallUpdate = () => {
    if (updateInstalling) return;
    if (runningCount > 0) setUpdateGuardOpen(true);
    else void runInstallUpdate();
  };

  // Card 3: General preferences
  const [minimizeToTray, setMinimizeToTray] = useState(true);
  const displayHeadless = settingsQuery.data?.headless === true;

  const handleCloseActionChange = async (val: boolean) => {
    const prev = minimizeToTray;
    setMinimizeToTray(val);
    const res = await setUiConfig({ minimizeToTray: val });
    if (res && (res.ok === false || res.error)) {
      setMinimizeToTray(prev);
      message.error(`关闭行为保存失败：${String(res.error || '写入失败')}`);
    }
  };

  const handleDisplayModeChange = async (headless: boolean) => {
    try {
      await api.saveSettings({ headless });
      await queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      message.success(headless ? '已切换默认无头模式' : '已切换默认有头窗口模式');
    } catch (err) {
      message.error(`显示模式保存失败：${formatApiError(err)}`);
    }
  };

  // Lock proxy & fingerprint switching (default ON)
  const lockProxyFingerprint = settingsQuery.data?.lockProxyFingerprint !== false;
  const [lockConfirmOpen, setLockConfirmOpen] = useState(false);
  const [lockSaving, setLockSaving] = useState(false);

  // Default proxy for the standalone webstore browser (independent from window proxies)
  const [defaultProxyEnabled, setDefaultProxyEnabled] = useState(false);
  const [defaultProxyProtocol, setDefaultProxyProtocol] = useState<'http' | 'https' | 'socks5' | 'system'>('http');
  const [defaultProxyHost, setDefaultProxyHost] = useState('');
  const [defaultProxyPort, setDefaultProxyPort] = useState('');
  const [defaultProxyUser, setDefaultProxyUser] = useState('');
  const [defaultProxyPass, setDefaultProxyPass] = useState('');
  const [defaultProxyHasPassword, setDefaultProxyHasPassword] = useState(false);
  const [defaultProxySaving, setDefaultProxySaving] = useState(false);
  const [defaultProxyError, setDefaultProxyError] = useState<string | null>(null);

  useEffect(() => {
    const st = settingsQuery.data;
    if (!st) return;
    setDefaultProxyEnabled(st.defaultProxyEnabled === true);
    const proto = String(st.defaultProxyProtocol || 'http').toLowerCase();
    setDefaultProxyProtocol(
      proto === 'socks5' || proto === 'https' || proto === 'system' ? proto : 'http'
    );
    setDefaultProxyHost(st.defaultProxyHost || '');
    setDefaultProxyPort(st.defaultProxyPort ? String(st.defaultProxyPort) : '');
    setDefaultProxyUser(st.defaultProxyUsername || '');
    setDefaultProxyPass('');
    setDefaultProxyHasPassword(st.defaultProxyHasPassword === true);
  }, [
    settingsQuery.data?.defaultProxyEnabled,
    settingsQuery.data?.defaultProxyProtocol,
    settingsQuery.data?.defaultProxyHost,
    settingsQuery.data?.defaultProxyPort,
    settingsQuery.data?.defaultProxyUsername,
    settingsQuery.data?.defaultProxyHasPassword
  ]);

  const needsDefaultProxyFields = defaultProxyProtocol !== 'system';

  const defaultProxyQueueRef = useRef<Promise<void>>(Promise.resolve());

  const persistDefaultProxy = (patch: Record<string, unknown>): Promise<boolean> => {
    const run = defaultProxyQueueRef.current.then(async () => {
      setDefaultProxySaving(true);
      setDefaultProxyError(null);
      try {
        const res = await api.saveSettings(patch);
        const returned = (res as { settings?: Record<string, unknown> } | null)?.settings || (res as Record<string, unknown> | null) || {};
        queryClient.setQueryData(queryKeys.settings.detail, (prev: Record<string, unknown> | undefined) => ({
          ...(prev || {}),
          ...returned,
          ...patch
        }));
        await queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
        return true;
      } catch (err) {
        setDefaultProxyError(formatApiError(err, '保存默认代理失败'));
        message.error('默认代理保存失败');
        return false;
      } finally {
        setDefaultProxySaving(false);
      }
    });
    defaultProxyQueueRef.current = run.then(() => undefined);
    return run;
  };

  const handleDefaultProxyToggle = async () => {
    const next = !defaultProxyEnabled;
    if (!next) {
      const okSaved = await persistDefaultProxy({ defaultProxyEnabled: false });
      if (okSaved) {
        setDefaultProxyEnabled(false);
        message.success('已关闭默认代理');
      }
      return;
    }
    setDefaultProxyEnabled(true);
    setDefaultProxyError(null);
    if (!needsDefaultProxyFields) {
      await persistDefaultProxy({ defaultProxyEnabled: true, defaultProxyProtocol: defaultProxyProtocol });
      return;
    }
    const port = Number(defaultProxyPort);
    if (defaultProxyHost.trim() && port >= 1 && port <= 65535) {
      const payload: Record<string, unknown> = {
        defaultProxyEnabled: true,
        defaultProxyProtocol,
        defaultProxyHost: defaultProxyHost.trim(),
        defaultProxyPort: port
      };
      if (defaultProxyUser.trim()) payload.defaultProxyUsername = defaultProxyUser.trim();
      if (defaultProxyPass) payload.defaultProxyPassword = defaultProxyPass;
      await persistDefaultProxy(payload);
    }
  };

  const handleDefaultProxyProtocolChange = async (proto: 'http' | 'https' | 'socks5' | 'system') => {
    const prev = defaultProxyProtocol;
    setDefaultProxyProtocol(proto);
    setDefaultProxyError(null);
    if (!defaultProxyEnabled) return;
    if (proto === 'system') {
      const okSaved = await persistDefaultProxy({ defaultProxyEnabled: true, defaultProxyProtocol: 'system' });
      if (!okSaved) setDefaultProxyProtocol(prev);
      return;
    }
    const host = defaultProxyHost.trim();
    const port = Number(defaultProxyPort);
    if (!host || !(port >= 1 && port <= 65535)) return;
    const payload: Record<string, unknown> = {
      defaultProxyEnabled: true,
      defaultProxyProtocol: proto,
      defaultProxyHost: host,
      defaultProxyPort: port
    };
    if (defaultProxyUser.trim()) payload.defaultProxyUsername = defaultProxyUser.trim();
    if (defaultProxyPass) payload.defaultProxyPassword = defaultProxyPass;
    const okSaved = await persistDefaultProxy(payload);
    if (!okSaved) setDefaultProxyProtocol(prev);
  };

  const handleSaveDefaultProxy = async () => {
    if (needsDefaultProxyFields) {
      const port = Number(defaultProxyPort);
      if (!defaultProxyHost.trim() || !(port >= 1 && port <= 65535)) {
        setDefaultProxyError('请填写有效的代理地址（host）与端口（1-65535）');
        return;
      }
    }
    const payload: Record<string, unknown> = {
      defaultProxyEnabled,
      defaultProxyProtocol
    };
    if (needsDefaultProxyFields) {
      payload.defaultProxyHost = defaultProxyHost.trim();
      payload.defaultProxyPort = Number(defaultProxyPort);
      payload.defaultProxyUsername = defaultProxyUser.trim();
      if (defaultProxyPass) payload.defaultProxyPassword = defaultProxyPass;
    }
    const okSaved = await persistDefaultProxy(payload);
    if (okSaved) {
      setDefaultProxyPass('');
      message.success('默认代理已保存');
    }
  };

  const persistLockProxyFingerprint = async (next: boolean) => {
    if (lockSaving) return;
    setLockSaving(true);
    try {
      await api.saveSettings({ lockProxyFingerprint: next });
      await queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      message.success(next ? '已开启禁止切换代理与指纹' : '已关闭禁止切换代理与指纹');
    } catch (err) {
      message.error(`保护设置保存失败：${formatApiError(err)}`);
    } finally {
      setLockSaving(false);
    }
  };

  const handleLockToggle = () => {
    if (lockSaving) return;
    if (lockProxyFingerprint) {
      setLockConfirmOpen(true);
    } else {
      void persistLockProxyFingerprint(true);
    }
  };

  const closeAction = minimizeToTray ? 'tray' : 'exit';
  const displayMode = displayHeadless ? 'headless' : 'headful';

  return (
    <div className="mx-auto flex w-full max-w-[720px] flex-col gap-4 px-5 py-6">
      {onBack && (
        <div className="flex items-center gap-2.5">
          <motion.button
            type="button"
            whileTap={{ scale: 0.94 }}
            onClick={onBack}
            className="inline-flex items-center gap-1.5 rounded-[8px] px-2.5 py-1 text-[12.5px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={{ color: 'var(--w-text-secondary)' }}
          >
            <ArrowLeft className="size-3.5" />
            <span>返回窗口</span>
          </motion.button>
        </div>
      )}

      {/* Card 1: Browser Kernel */}
      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, ease: EASE_OUT }}
        className="v01-card p-5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-[15px] font-semibold">浏览器内核</h2>
            <p className="t-mono mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>{kernelUpdateInfo.currentVersion ? `当前 ${kernelUpdateInfo.currentVersion} · 最新 ${kernelUpdateInfo.targetVersion}` : kernelUpdateInfo.targetVersion}</p>
          </div>
          <span
            className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11.5px] font-medium"
            style={
              kernelBusy === 'download' || kernelBusy === 'remove'
                ? { background: 'var(--w-brand-soft)', color: 'var(--w-brand)' }
                : kernelReady
                  ? { background: 'var(--w-running-soft)', color: 'var(--w-running)' }
                  : { background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }
            }
          >
            {kernelReady && kernelBusy !== 'download' && kernelBusy !== 'remove' && <AnimatedCheckDraw className="size-3.5" />}
            <span>{kernelBusy === 'download' ? '安装中' : kernelBusy === 'remove' ? '移除中' : kernelReady ? '已就绪' : '未安装'}</span>
          </span>
        </div>

        <AnimatePresence>
          {kernelBusy === 'download' && (
            <motion.div
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: 'auto' }}
              exit={{ opacity: 0, height: 0 }}
              className="mt-4 overflow-hidden"
            >
              <div className="flex items-center justify-between text-[12px]">
                <span style={{ color: 'var(--w-text-secondary)' }}>{kernelNote || '正在下载…'}</span>
                <span className="t-mono font-semibold">
                  <NumberFlow value={kernelProgress} />%
                </span>
              </div>
              <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full" style={{ background: 'var(--w-surface-subtle)' }}>
                <motion.div
                  className="h-full rounded-full"
                  style={{ background: 'var(--w-brand)' }}
                  animate={{ width: `${kernelProgress}%` }}
                  transition={SPRING_GLIDE}
                />
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        {kernelError && (
          <p role="alert" className="mt-3 text-[12px]" style={{ color: 'var(--w-danger)' }}>{kernelError}</p>
        )}

        {kernelUpdateInfo.available && (
          <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-[10px] px-3 py-2" style={{ background: 'var(--w-brand-soft)', color: 'var(--w-text)' }}>
            <span className="text-[12.5px]">发现新版本内核 {kernelUpdateInfo.targetVersion}</span>
            <motion.button
              type="button"
              whileTap={{ scale: 0.97 }}
              disabled={kernelBusy !== null}
              onClick={() => setKernelUpgradeOpen(true)}
              className="rounded-[8px] px-3 py-1 text-[12px] font-medium"
              style={{ background: 'var(--w-brand)', color: 'var(--w-on-brand, #fff)' }}
            >
              升级
            </motion.button>
          </div>
        )}

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            disabled={kernelBusy !== null}
            onClick={() => void handleKernelDownload()}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
          >
            {kernelBusy === 'download' ? <Loader2 className="size-3.5 animate-spin" /> : <ArrowDownToLine className="size-3.5" />}
            <span>{kernelReady ? '下载 / 修复内核' : '下载内核'}</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            disabled={kernelBusy !== null}
            onClick={() => void handleKernelIntegrity()}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
            style={{ background: 'var(--w-surface)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
          >
            {kernelBusy === 'verify' ? <Loader2 className="size-3.5 animate-spin" /> : <ShieldCheck className="size-3.5" />}
            <span>{verifyState === 'ok' ? '校验通过' : verifyState === 'fail' ? '重新校验完整性' : '校验完整性'}</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={() => {
              void openDataDir().then((ok) => {
                if (ok) message.success('已打开本地数据目录');
                else message.info('当前环境不支持直接打开系统目录');
              });
            }}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium"
            style={{ background: 'var(--w-surface)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
          >
            <FolderOpen className="size-3.5" />
            <span>打开数据目录</span>
          </motion.button>

          {kernelReady && (
            <motion.button
              type="button"
              whileTap={{ scale: 0.97 }}
              disabled={kernelBusy !== null}
              onClick={() => setRemoveKernelOpen(true)}
              className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
              style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)', border: '1px solid transparent' }}
            >
              <Trash2 className="size-3.5" />
              <span>移除内核</span>
            </motion.button>
          )}
        </div>
      </motion.section>

      {/* Card 2: General Preferences */}
      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, delay: 0.04, ease: EASE_OUT }}
        className="v01-card flex flex-col gap-4 p-5"
      >
        <h2 className="text-[15px] font-semibold">常规偏好</h2>

        {/* Close Action */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-[13px]">关闭主窗口时</span>
          <div className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5" style={{ background: 'var(--w-surface-subtle)' }}>
            {(
              [
                { id: 'tray', label: '最小化到系统托盘', val: true },
                { id: 'exit', label: '直接退出应用', val: false }
              ] as const
            ).map((opt) => {
              const active = closeAction === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => void handleCloseActionChange(opt.val)}
                  className="relative rounded-[7px] px-3 py-1 text-[12.5px] font-medium transition-colors"
                  style={{ color: active ? 'var(--w-text)' : 'var(--w-text-muted)' }}
                >
                  {active && (
                    <motion.span
                      layoutId="v01-close-action-pill"
                      transition={SPRING_GLIDE}
                      className="absolute inset-0 rounded-[7px]"
                      style={{ background: 'var(--w-surface)', boxShadow: '0 1px 2px rgba(0,0,0,0.06)' }}
                    />
                  )}
                  <span className="relative z-10">{opt.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Default Display Mode */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-[13px]">默认显示模式</span>
          <div className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5" style={{ background: 'var(--w-surface-subtle)' }}>
            {(
              [
                { id: 'headful', label: '有头窗口（推荐）', val: false },
                { id: 'headless', label: '无头模式', val: true }
              ] as const
            ).map((opt) => {
              const active = displayMode === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => void handleDisplayModeChange(opt.val)}
                  className="relative rounded-[7px] px-3 py-1 text-[12.5px] font-medium transition-colors"
                  style={{ color: active ? 'var(--w-text)' : 'var(--w-text-muted)' }}
                >
                  {active && (
                    <motion.span
                      layoutId="v01-display-mode-pill"
                      transition={SPRING_GLIDE}
                      className="absolute inset-0 rounded-[7px]"
                      style={{ background: 'var(--w-surface)', boxShadow: '0 1px 2px rgba(0,0,0,0.06)' }}
                    />
                  )}
                  <span className="relative z-10">{opt.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Lock Proxy & Fingerprint Switching */}
        <div className="flex items-center justify-between gap-4">
          <div>
            <p className="text-[13px] font-medium">禁止切换代理与指纹</p>
            <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
              默认开启：锁定窗口代理与指纹参数，网络出口对齐不受影响；关闭需二次确认
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-label="禁止切换代理与指纹"
            aria-checked={lockProxyFingerprint}
            disabled={lockSaving}
            onClick={handleLockToggle}
            className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors disabled:opacity-60"
            style={{ background: lockProxyFingerprint ? 'var(--w-running)' : 'var(--w-border-strong)' }}
          >
            <motion.span
              layout
              transition={SPRING_GLIDE}
              className="block size-4 rounded-full bg-white shadow-sm"
              style={{ marginLeft: lockProxyFingerprint ? 'auto' : 0 }}
            />
          </button>
        </div>

        {/* Default Proxy (independent from window proxy; used by store browser) */}
        <div className="flex flex-col gap-3 rounded-[12px] p-3.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
          <div className="flex items-center justify-between gap-4">
            <div>
              <p className="text-[13px] font-medium">默认代理</p>
              <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                用于扩展管理页打开应用商店的独立浏览器，不影响窗口代理；默认不开启
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="默认代理"
              aria-checked={defaultProxyEnabled}
              disabled={defaultProxySaving}
              onClick={() => void handleDefaultProxyToggle()}
              className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors disabled:opacity-60"
              style={{ background: defaultProxyEnabled ? 'var(--w-running)' : 'var(--w-border-strong)' }}
            >
              <motion.span
                layout
                transition={SPRING_GLIDE}
                className="block size-4 rounded-full bg-white shadow-sm"
                style={{ marginLeft: defaultProxyEnabled ? 'auto' : 0 }}
              />
            </button>
          </div>

          {defaultProxyEnabled && (
            <div className="flex flex-col gap-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>代理方式</span>
                <div className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5" style={{ background: 'var(--w-surface)', border: '1px solid var(--w-border)' }}>
                  {(
                    [
                      { id: 'http', label: 'HTTP' },
                      { id: 'https', label: 'HTTPS' },
                      { id: 'socks5', label: 'SOCKS5' },
                      { id: 'system', label: '系统代理' }
                    ] as const
                  ).map((opt) => {
                    const active = defaultProxyProtocol === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => void handleDefaultProxyProtocolChange(opt.id)}
                        className="rounded-[7px] px-2.5 py-1 text-[12px] font-medium transition-colors"
                        style={{
                          background: active ? 'var(--w-brand-soft)' : 'transparent',
                          color: active ? 'var(--w-brand)' : 'var(--w-text-muted)'
                        }}
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              {needsDefaultProxyFields && (
                <>
                  <div className="flex items-center gap-2">
                    <input
                      aria-label="默认代理地址"
                      autoComplete="off"
                      spellCheck={false}
                      value={defaultProxyHost}
                      onChange={(e) => { setDefaultProxyHost(e.target.value); setDefaultProxyError(null); }}
                      placeholder="代理地址，如 127.0.0.1"
                      className="t-mono min-w-0 flex-1 rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)]"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    />
                    <input
                      aria-label="默认代理端口"
                      type="number"
                      min={1}
                      max={65535}
                      value={defaultProxyPort}
                      onChange={(e) => { setDefaultProxyPort(e.target.value); setDefaultProxyError(null); }}
                      placeholder="端口"
                      className="t-mono w-24 rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)]"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    />
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      aria-label="默认代理用户名"
                      autoComplete="off"
                      spellCheck={false}
                      value={defaultProxyUser}
                      onChange={(e) => setDefaultProxyUser(e.target.value)}
                      placeholder="用户名（可选）"
                      className="min-w-0 flex-1 rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)]"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    />
                    <input
                      aria-label="默认代理密码"
                      type="password"
                      autoComplete="new-password"
                      value={defaultProxyPass}
                      onChange={(e) => setDefaultProxyPass(e.target.value)}
                      placeholder={defaultProxyHasPassword ? '密码（留空保持不变）' : '密码（可选）'}
                      className="min-w-0 flex-1 rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)]"
                      style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                    />
                  </div>
                </>
              )}

              <div className="flex justify-end">
                <button
                  type="button"
                  aria-label="保存默认代理"
                  disabled={defaultProxySaving}
                  onClick={() => void handleSaveDefaultProxy()}
                  className="rounded-[8px] px-3 py-1 text-[12px] font-medium disabled:opacity-50"
                  style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                >
                  {defaultProxySaving ? '保存中…' : '保存'}
                </button>
              </div>
            </div>
          )}

          {defaultProxyError && (
            <p role="alert" className="text-[11.5px]" style={{ color: 'var(--w-danger)' }}>{defaultProxyError}</p>
          )}
        </div>
      </motion.section>

      {/* Card 3: About Whorl (software intro + online updates) */}
      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, delay: 0.08, ease: EASE_OUT }}
        className="v01-card flex flex-col gap-5 p-5"
      >
        <div className="flex items-start gap-3.5">
          <img
            src="/logo.png"
            alt="Whorl"
            width={52}
            height={52}
            draggable={false}
            className="size-[52px] shrink-0 object-contain"
          />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-baseline gap-2">
              <h2 className="text-[16px] font-semibold">关于 Whorl</h2>
              <span className="t-mono text-[12.5px] font-semibold" style={{ color: 'var(--w-text-secondary)' }}>
                {curVer.short || '…'}
              </span>
              {curVer.build && (
                <button
                  type="button"
                  onClick={handleCopyVersion}
                  title={`点击复制完整版本号：${curVer.full}`}
                  className="t-mono inline-flex items-center gap-1.5 rounded-[6px] px-2 py-0.5 text-[11px] transition-colors hover:brightness-95"
                  style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
                >
                  <span>{curVer.build}</span>
                  <AnimatedCopyCheckIcon copied={copiedVer} className="size-3 opacity-75" />
                </button>
              )}
            </div>
            <p className="mt-1 text-[12.5px] leading-relaxed" style={{ color: 'var(--w-text-secondary)' }}>
              本地优先的个人指纹浏览器工作台：为每个窗口提供独立的浏览器 Profile、代理网络与软硬件指纹隔离，支持代理出口 IP / 时区 / 语言自动对齐与数据本地加密存储，保护个人隐私与多账号环境互不串号。
            </p>
            <div className="mt-2 flex flex-wrap items-center gap-3 text-[12px]">
              <button
                type="button"
                onClick={() => void openExternalUrl(GITHUB_RELEASES_URL)}
                className="inline-flex items-center gap-1 font-medium hover:underline underline-offset-2"
                style={{ color: 'var(--w-brand)' }}
              >
                <span>GitHub Releases</span>
                <ExternalLink className="size-3" />
              </button>
              <span style={{ color: 'var(--w-text-faint)' }}>AGPL-3.0 开源许可</span>
            </div>
          </div>
        </div>

        <div className="h-px w-full" style={{ background: 'var(--w-border)' }} />

        <div className="flex flex-col gap-4">
          <div className="flex items-center justify-between gap-3">
            <div>
              <h3 className="text-[13.5px] font-semibold">软件更新</h3>
              <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>通过 GitHub Releases 检查与安装新版本</p>
            </div>
            <motion.button
              type="button"
              whileTap={{ scale: 0.97 }}
              disabled={checkingUpdate || updateInstalling}
              onClick={() => void handleCheckUpdate()}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
            >
              <RefreshCw className={`size-3.5 ${checkingUpdate ? 'animate-spin' : ''}`} />
              <span>{checkingUpdate ? '检查中…' : '检查更新'}</span>
            </motion.button>
          </div>

        {/* Auto-check toggle */}
        <div className="flex items-center justify-between gap-4">
          <div>
            <p className="text-[13px] font-medium">启动时自动检查更新</p>
            <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
              发现新版本时在顶部提示，不自动重启
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-label="启动时自动检查更新"
            aria-checked={autoCheckUpdate}
            onClick={() => void handleAutoUpdateToggle()}
            className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors"
            style={{ background: autoCheckUpdate ? 'var(--w-running)' : 'var(--w-border-strong)' }}
          >
            <motion.span
              layout
              transition={SPRING_GLIDE}
              className="block size-4 rounded-full bg-white shadow-sm"
              style={{ marginLeft: autoCheckUpdate ? 'auto' : 0 }}
            />
          </button>
        </div>

        {/* Optional Update Proxy */}
        <div className="flex flex-col gap-1.5" style={lockProxyFingerprint ? { opacity: 0.55 } : undefined}>
          <label htmlFor="v01-updater-proxy" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
            更新代理地址（可选）{lockProxyFingerprint ? ' · 已锁定' : ''}
          </label>
          <div className="flex items-center gap-2">
            <input
              id="v01-updater-proxy"
              autoComplete="off"
              spellCheck={false}
              disabled={lockProxyFingerprint}
              value={updaterProxy}
              onChange={(e) => { setUpdaterProxy(e.target.value); setProxyError(null); }}
              placeholder="例如 http://127.0.0.1:7890（留空跟随系统代理）"
              className="t-mono min-w-0 flex-1 rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)] disabled:cursor-not-allowed"
              style={{
                background: 'var(--w-surface-subtle)',
                color: 'var(--w-text)',
                border: proxyError ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
              }}
            />
            <button
              type="button"
              disabled={proxySaving || lockProxyFingerprint}
              onClick={() => void handleSaveUpdaterProxy()}
              className="inline-flex shrink-0 items-center rounded-[9px] px-3 py-1.5 text-[12px] font-medium disabled:opacity-50"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
            >
              {proxySaving ? '保存中…' : '保存'}
            </button>
          </div>
          {proxyError && (
            <p role="alert" className="text-[11.5px]" style={{ color: 'var(--w-danger)' }}>{proxyError}</p>
          )}
        </div>

        {/* Available Release Card */}
        <AnimatePresence>
          {nextVer && (
            <motion.div
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: 'auto' }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ duration: 0.2, ease: EASE_OUT }}
              className="overflow-hidden"
            >
              <div className="rounded-[12px] p-4" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="t-mono text-[13.5px] font-semibold">Whorl {nextVer.short}</span>
                      {nextVer.build && (
                        <span
                          className="t-mono rounded-[6px] px-1.5 py-0.5 text-[11px]"
                          style={{ background: 'var(--w-surface)', color: 'var(--w-text-muted)', border: '1px solid var(--w-border)' }}
                        >
                          {nextVer.build}
                        </span>
                      )}
                    </div>
                    {updateBody && (
                      <p className="mt-1 line-clamp-3 whitespace-pre-wrap text-[12px]" style={{ color: 'var(--w-text-muted)' }}>{updateBody}</p>
                    )}
                  </div>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.97 }}
                    disabled={updateInstalling}
                    onClick={handleRequestInstallUpdate}
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-[9px] px-4 py-1.5 text-[12.5px] font-medium disabled:opacity-60"
                    style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                  >
                    {updateInstalling && <Loader2 className="size-3.5 animate-spin" />}
                    <span>{updateInstalling ? '下载更新中…' : '下载并更新'}</span>
                  </motion.button>
                </div>

                {runningCount > 0 && !updateInstalling && (
                  <p className="mt-2 text-[11.5px]" style={{ color: 'var(--w-warning)' }}>
                    当前有 {runningCount} 个窗口正在运行，点击更新前会弹出二次确认保护。
                  </p>
                )}

                {updateInstalling && (
                  <div className="mt-3">
                    <div className="flex items-center justify-between text-[12px]">
                      <span style={{ color: 'var(--w-text-secondary)' }}>正在下载并验证 minisign 签名…</span>
                      <span className="t-mono font-semibold">
                        <NumberFlow value={updateProgress} />%
                      </span>
                    </div>
                    <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full" style={{ background: 'var(--w-border-strong)' }}>
                      <motion.div
                        className="h-full rounded-full"
                        style={{ background: 'var(--w-running)' }}
                        animate={{ width: `${updateProgress}%` }}
                        transition={SPRING_GLIDE}
                      />
                    </div>
                  </div>
                )}
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        {/* Network Error Fallback */}
        <AnimatePresence>
          {updateError && (
            <motion.div
              initial={{ opacity: 0, y: -4 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0 }}
              className="flex flex-wrap items-center justify-between gap-3 rounded-[10px] px-3.5 py-2.5 text-[12.5px]"
              style={{ background: 'var(--w-danger-soft)', color: 'var(--w-danger)' }}
            >
              <span className="inline-flex items-center gap-1.5">
                <AlertCircle className="size-4 shrink-0" />
                <span>{updateError}</span>
              </span>
              <button
                type="button"
                onClick={() => void openExternalUrl(GITHUB_RELEASES_URL)}
                className="inline-flex shrink-0 items-center gap-1 font-medium underline underline-offset-2"
              >
                <span>前往 GitHub Releases 手动下载</span>
                <ExternalLink className="size-3.5" />
              </button>
            </motion.div>
          )}
        </AnimatePresence>
        </div>
      </motion.section>

      <UpdateGuardModal
        open={updateGuardOpen}
        runningCount={runningCount}
        targetVersion={updateVersion || DEFAULT_KERNEL_VERSION}
        onClose={() => setUpdateGuardOpen(false)}
        onConfirm={runInstallUpdate}
      />

      <LockProxyFingerprintConfirmModal
        open={lockConfirmOpen}
        onClose={() => setLockConfirmOpen(false)}
        onConfirm={async () => {
          await persistLockProxyFingerprint(false);
          setLockConfirmOpen(false);
        }}
      />

      <KernelUpgradeModal
        open={kernelUpgradeOpen}
        targetVersion={kernelUpdateInfo.targetVersion}
        onClose={() => setKernelUpgradeOpen(false)}
      />

      <RemoveKernelModal
        open={removeKernelOpen}
        runningCount={runningCount}
        onClose={() => { if (!kernelBusy) setRemoveKernelOpen(false); }}
        onConfirm={handleRemoveKernel}
      />
    </div>
  );
}
