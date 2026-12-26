import { useEffect, useState, type MouseEvent } from 'react';
import NumberFlow from '@number-flow/react';
import {
  AlertCircle,
  ArrowDownToLine,
  ArrowLeft,
  Check,
  ExternalLink,
  FolderOpen,
  Loader2,
  RefreshCw,
  ShieldCheck,
  Trash2
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { toast } from 'sonner';
import { AnimatedCheckDraw, AnimatedCopyCheckIcon } from './AnimatedIcons';
import { splitVersionTag, V01_THEMES, type ThemeId } from './mockData';
import { EASE_OUT, SPRING_GLIDE } from './motion';
import { RemoveKernelModal } from './SecondaryModals';

export interface SettingsViewProps {
  themeId: ThemeId;
  runningCount: number;
  currentVersion: string;
  updateVersion: string | null;
  onBack: () => void;
  onSelectTheme: (id: ThemeId, origin?: { x: number; y: number }) => void;
  onRequestInstallUpdate: () => void;
  updateInstalling: boolean;
  updateProgress: number;
  // Subtle preview triggers so the user can test every edge case from the spec
  onPreviewOnboarding: () => void;
  onToggleBackendDown: () => void;
  backendDown: boolean;
  onToggleEmptyDemo: () => void;
  isEmptyDemo: boolean;
  onRequestRemoveKernel?: () => void;
}

/**
 * §3.3 Main View B: System Settings (/settings)
 * Single-column centered max-w-[720px], strictly 3 cards:
 * 1. 浏览器内核
 * 2. 在线更新（GitHub Releases）
 * 3. 常规偏好
 */
export function SettingsView({
  themeId,
  runningCount,
  currentVersion,
  updateVersion,
  onBack,
  onSelectTheme,
  onRequestInstallUpdate,
  updateInstalling,
  updateProgress,
  onPreviewOnboarding,
  onToggleBackendDown,
  backendDown,
  onToggleEmptyDemo,
  isEmptyDemo,
  onRequestRemoveKernel
}: SettingsViewProps) {
  // Card 1: Kernel state
  const [kernelBusy, setKernelBusy] = useState<'download' | 'verify' | 'remove' | null>(null);
  const [kernelProgress, setKernelProgress] = useState(100);
  const [kernelVerified, setKernelVerified] = useState(true);
  const [removeKernelOpen, setRemoveKernelOpen] = useState(false);

  const handleConfirmRemoveKernel = async () => {
    setKernelBusy('remove');
    try {
      if (onRequestRemoveKernel) await onRequestRemoveKernel();
      setKernelVerified(false);
      setRemoveKernelOpen(false);
      toast.success('已移除浏览器内核', { description: '已释放 171.7 MB' });
    } finally {
      setKernelBusy(null);
    }
  };

  // Card 2: Updater state
  const [autoCheckUpdate, setAutoCheckUpdate] = useState(true);
  const [updaterProxy, setUpdaterProxy] = useState('');
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [showUpdateCard, setShowUpdateCard] = useState(Boolean(updateVersion));
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [copiedVer, setCopiedVer] = useState(false);

  const curVer = splitVersionTag(currentVersion);
  const nextVer = updateVersion ? splitVersionTag(updateVersion) : null;

  const handleCopyVersion = () => {
    void navigator.clipboard?.writeText(curVer.full).catch(() => {});
    setCopiedVer(true);
    toast.success('已复制完整版本号');
    setTimeout(() => setCopiedVer(false), 1500);
  };

  // Card 3: General preferences
  const [closeAction, setCloseAction] = useState<'tray' | 'exit'>('tray');
  const [displayMode, setDisplayMode] = useState<'headful' | 'headless'>('headful');

  useEffect(() => {
    if (kernelBusy !== 'download') return;
    const t = window.setInterval(() => {
      setKernelProgress((p) => {
        const next = Math.min(100, p + Math.floor(11 + Math.random() * 14));
        if (next >= 100) {
          setKernelBusy(null);
          setKernelVerified(true);
          toast.success('内核已就绪');
        }
        return next;
      });
    }, 200);
    return () => window.clearInterval(t);
  }, [kernelBusy]);

  const handleCheckUpdate = (simulateFail = false) => {
    setCheckingUpdate(true);
    setUpdateError(null);
    window.setTimeout(() => {
      setCheckingUpdate(false);
      if (simulateFail) {
        setShowUpdateCard(false);
        setUpdateError('连接 GitHub Releases 超时（可填写本地代理地址后重试，或手动前往下载）。');
      } else {
        setShowUpdateCard(true);
        toast.info(nextVer ? `发现新版本 ${nextVer.short}` : '发现新版本');
      }
    }, 480);
  };

  const handleThemePick = (id: ThemeId, e: MouseEvent<HTMLButtonElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    onSelectTheme(id, { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
  };

  return (
    <div className="mx-auto flex w-full max-w-[720px] flex-col gap-4 px-5 py-6">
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
            <p className="t-mono mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
              aliasmode-chromium 159.0.8154.34
            </p>
          </div>
          <span
            className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11.5px] font-medium"
            style={
              kernelVerified
                ? { background: 'var(--w-running-soft)', color: 'var(--w-running)' }
                : { background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }
            }
          >
            {kernelVerified && <AnimatedCheckDraw className="size-3.5" />}
            <span>{kernelVerified ? '已就绪' : '未安装'}</span>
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
                <span style={{ color: 'var(--w-text-secondary)' }}>正在下载…</span>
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

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            disabled={kernelBusy !== null}
            onClick={() => { setKernelProgress(0); setKernelBusy('download'); }}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
            style={{
              background: 'var(--w-surface-subtle)',
              color: 'var(--w-text)',
              border: '1px solid var(--w-border)'
            }}
          >
            <ArrowDownToLine className="size-3.5" />
            <span>下载 / 修复内核</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            disabled={kernelBusy !== null}
            onClick={() => {
              setKernelBusy('verify');
              window.setTimeout(() => {
                setKernelBusy(null);
                setKernelVerified(true);
                toast.success('内核完整性校验通过');
              }, 480);
            }}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            {kernelBusy === 'verify' ? <Loader2 className="size-3.5 animate-spin" /> : <ShieldCheck className="size-3.5" />}
            <span>校验完整性</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            onClick={() => toast.info('已打开本地数据目录')}
            className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium"
            style={{
              background: 'var(--w-surface)',
              color: 'var(--w-text-secondary)',
              border: '1px solid var(--w-border)'
            }}
          >
            <FolderOpen className="size-3.5" />
            <span>打开数据目录</span>
          </motion.button>

          {kernelVerified && (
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

        <RemoveKernelModal
          open={removeKernelOpen}
          runningCount={runningCount}
          onClose={() => setRemoveKernelOpen(false)}
          onConfirm={handleConfirmRemoveKernel}
        />
      </motion.section>

      {/* Card 2: GitHub Online Updates */}
      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, delay: 0.04, ease: EASE_OUT }}
        className="v01-card flex flex-col gap-4 p-5"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-[15px] font-semibold">在线更新（GitHub Releases）</h2>
            {/* Structured two-part version strip for long SemVer+Date+Hash tags */}
            <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
              <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>当前版本</span>
              <span className="t-mono text-[12.5px] font-semibold" style={{ color: 'var(--w-text)' }}>
                {curVer.short}
              </span>
              {curVer.build && (
                <button
                  type="button"
                  onClick={handleCopyVersion}
                  title={`点击复制完整版本号：${curVer.full}`}
                  className="t-mono inline-flex items-center gap-1.5 rounded-[6px] px-2 py-0.5 text-[11px] transition-colors hover:brightness-95"
                  style={{
                    background: 'var(--w-surface-subtle)',
                    color: 'var(--w-text-secondary)',
                    border: '1px solid var(--w-border)'
                  }}
                >
                  <span>{curVer.build}</span>
                  <AnimatedCopyCheckIcon copied={copiedVer} className="size-3 opacity-75" />
                </button>
              )}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <motion.button
              type="button"
              whileTap={{ scale: 0.97 }}
              disabled={checkingUpdate || updateInstalling}
              onClick={() => handleCheckUpdate(false)}
              className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium disabled:opacity-50"
              style={{
                background: 'var(--w-surface-subtle)',
                color: 'var(--w-text)',
                border: '1px solid var(--w-border)'
              }}
            >
              <RefreshCw className={`size-3.5 ${checkingUpdate ? 'animate-spin' : ''}`} />
              <span>{checkingUpdate ? '检查中…' : '检查更新'}</span>
            </motion.button>
            <button
              type="button"
              onClick={() => handleCheckUpdate(true)}
              title="模拟拉取失败查看兜底提示"
              className="rounded-[8px] px-2.5 py-1.5 text-[11.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
              style={{ color: 'var(--w-text-faint)' }}
            >
              模拟失败
            </button>
          </div>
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
            aria-checked={autoCheckUpdate}
            onClick={() => setAutoCheckUpdate((v) => !v)}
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
        <div className="flex flex-col gap-1.5">
          <label htmlFor="v01-updater-proxy" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
            更新代理地址（可选）
          </label>
          <input
            id="v01-updater-proxy"
            value={updaterProxy}
            onChange={(e) => setUpdaterProxy(e.target.value)}
            placeholder="例如 http://127.0.0.1:7890（留空跟随系统代理）"
            className="t-mono rounded-[9px] px-3 py-1.5 text-[12.5px] outline-none focus:border-[var(--w-brand)]"
            style={{
              background: 'var(--w-surface-subtle)',
              color: 'var(--w-text)',
              border: '1px solid var(--w-border)'
            }}
          />
        </div>

        {/* Available Release Card */}
        <AnimatePresence>
          {showUpdateCard && nextVer && (
            <motion.div
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: 'auto' }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ duration: 0.2, ease: EASE_OUT }}
              className="overflow-hidden"
            >
              <div
                className="rounded-[12px] p-4"
                style={{
                  background: 'var(--w-surface-subtle)',
                  border: '1px solid var(--w-border)'
                }}
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="t-mono text-[13.5px] font-semibold">
                        Whorl {nextVer.short}
                      </span>
                      {nextVer.build && (
                        <span
                          className="t-mono rounded-[6px] px-1.5 py-0.5 text-[11px]"
                          style={{
                            background: 'var(--w-surface)',
                            color: 'var(--w-text-muted)',
                            border: '1px solid var(--w-border)'
                          }}
                        >
                          {nextVer.build}
                        </span>
                      )}
                    </div>
                    <p className="mt-1 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                      优化 2K/4K HiDPI 派生真值表、新增更新代理与运行中窗口保护。
                    </p>
                  </div>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.97 }}
                    disabled={updateInstalling}
                    onClick={onRequestInstallUpdate}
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
              style={{
                background: 'var(--w-danger-soft)',
                color: 'var(--w-danger)'
              }}
            >
              <span className="inline-flex items-center gap-1.5">
                <AlertCircle className="size-4 shrink-0" />
                <span>{updateError}</span>
              </span>
              <a
                href="https://github.com/ELSTHub/whorl/releases/latest"
                target="_blank"
                rel="noreferrer"
                className="inline-flex shrink-0 items-center gap-1 font-medium underline underline-offset-2"
              >
                <span>前往 GitHub Releases 手动下载</span>
                <ExternalLink className="size-3.5" />
              </a>
            </motion.div>
          )}
        </AnimatePresence>
      </motion.section>

      {/* Card 3: General Preferences */}
      <motion.section
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, delay: 0.08, ease: EASE_OUT }}
        className="v01-card flex flex-col gap-4 p-5"
      >
        <h2 className="text-[15px] font-semibold">常规偏好</h2>

        {/* Theme Grid (7 curated AAA Light & Dark palettes) */}
        <div className="flex flex-col gap-2.5">
          <div className="flex items-center justify-between">
            <span className="text-[13px] font-medium">界面主题</span>
            <span className="text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>
              全套 AAA 对比度 · 点击实时切换
            </span>
          </div>
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-4">
            {V01_THEMES.map((t) => {
              const active = themeId === t.id;
              return (
                <motion.button
                  key={t.id}
                  type="button"
                  whileTap={{ scale: 0.97 }}
                  onClick={(e) => handleThemePick(t.id, e)}
                  className="flex flex-col gap-2 rounded-[11px] p-2.5 text-left transition-colors"
                  style={{
                    background: active ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                    border: active ? '1.5px solid var(--w-brand)' : '1px solid var(--w-border)'
                  }}
                >
                  <div className="flex items-center justify-between">
                    <div className="flex items-center gap-1">
                      {t.swatches.map((hex, i) => (
                        <span
                          key={i}
                          className="size-3.5 rounded-full border border-black/15"
                          style={{ background: hex }}
                        />
                      ))}
                    </div>
                    {active ? (
                      <Check className="size-3.5" style={{ color: 'var(--w-brand)' }} />
                    ) : (
                      <span className="t-mono text-[10px]" style={{ color: 'var(--w-text-faint)' }}>
                        {t.mode === 'light' ? '浅' : '深'}
                      </span>
                    )}
                  </div>
                  <div>
                    <p className="text-[12.5px] font-semibold leading-tight">{t.label}</p>
                    <p className="t-mono mt-0.5 text-[10px]" style={{ color: 'var(--w-text-muted)' }}>
                      {t.contrast}
                    </p>
                  </div>
                </motion.button>
              );
            })}
          </div>
        </div>

        {/* Close Action */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-[13px]">关闭主窗口时</span>
          <div
            className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5"
            style={{ background: 'var(--w-surface-subtle)' }}
          >
            {(
              [
                { id: 'tray', label: '最小化到系统托盘' },
                { id: 'exit', label: '直接退出应用' }
              ] as const
            ).map((opt) => {
              const active = closeAction === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setCloseAction(opt.id)}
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
          <div
            className="inline-flex items-center gap-0.5 rounded-[9px] p-0.5"
            style={{ background: 'var(--w-surface-subtle)' }}
          >
            {(
              [
                { id: 'headful', label: '有头窗口（推荐）' },
                { id: 'headless', label: '无头模式' }
              ] as const
            ).map((opt) => {
              const active = displayMode === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setDisplayMode(opt.id)}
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
      </motion.section>

      {/* Discreet Demo State Triggers (only for previewing edge states from the spec) */}
      <div
        className="flex flex-wrap items-center justify-between gap-2 rounded-[12px] px-4 py-2.5 text-[12px]"
        style={{
          background: 'var(--w-surface-subtle)',
          color: 'var(--w-text-muted)'
        }}
      >
        <span>Demo 边界场景预览：</span>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={onPreviewOnboarding}
            className="rounded-[7px] px-2.5 py-1 font-medium transition-colors hover:bg-[var(--w-surface)]"
            style={{ color: 'var(--w-text-secondary)' }}
          >
            首次内核引导弹窗
          </button>
          <button
            type="button"
            onClick={onToggleBackendDown}
            className="rounded-[7px] px-2.5 py-1 font-medium transition-colors hover:bg-[var(--w-surface)]"
            style={{ color: backendDown ? 'var(--w-danger)' : 'var(--w-text-secondary)' }}
          >
            {backendDown ? '恢复本地服务状态' : '模拟后端未响应横幅'}
          </button>
          <button
            type="button"
            onClick={onToggleEmptyDemo}
            className="rounded-[7px] px-2.5 py-1 font-medium transition-colors hover:bg-[var(--w-surface)]"
            style={{ color: isEmptyDemo ? 'var(--w-brand)' : 'var(--w-text-secondary)' }}
          >
            {isEmptyDemo ? '恢复示例窗口数据' : '查看工作台空态'}
          </button>
        </div>
      </div>
    </div>
  );
}
