import { useEffect, useState } from 'react';
import {
  CheckCircle2,
  ChevronDown,
  Eye,
  EyeOff,
  Loader2,
  X,
  XCircle
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import {
  COMMON_TIMEZONES,
  WINDOW_SIZE_PRESETS,
  parseProxyString,
  type ProxyMode,
  type V01WindowProfile,
  type WebRtcPolicy,
  type WindowSizePresetId
} from './mockData';
import { EASE_OUT, ERROR_SHAKE_X, SPRING_GLIDE } from './motion';

export interface WindowFormDraft {
  name: string;
  remark: string;
  proxyMode: ProxyMode;
  proxyHost: string;
  proxyPort: string;
  proxyUser: string;
  proxyPass: string;
  windowWidth: number;
  windowHeight: number;
  autoFollowExit: boolean;
  declaredTimezone: string;
  declaredLocale: string;
  webrtc: WebRtcPolicy;
  startUrl: string;
}

export interface WindowFormModalProps {
  open: boolean;
  editing: V01WindowProfile | null;
  nextAutoNumber: number;
  onClose: () => void;
  onSubmit: (draft: WindowFormDraft, editingId?: string) => void;
}

const PROXY_MODES: Array<{ id: ProxyMode; label: string }> = [
  { id: 'direct', label: '直连' },
  { id: 'socks5', label: 'SOCKS5' },
  { id: 'http', label: 'HTTP' },
  { id: 'https', label: 'HTTPS' },
  { id: 'system', label: '系统代理' }
];

function detectPreset(w: number, h: number): WindowSizePresetId {
  const hit = WINDOW_SIZE_PRESETS.find((p) => p.width === w && p.height === h);
  return hit ? hit.id : 'custom';
}

/**
 * §3.2 One-Screen Minimalist New / Edit Window Modal (520px, ZERO Tabs, ZERO Seed):
 * - Block 1: Name + Remark
 * - Block 2: Proxy segmented switch + paste auto-parse + Host/Port + User/Pass + Test connectivity
 * - Block 3: Window size preset (1280x800 / 1440x900 / 1600x960 / Custom 800-3840 x 600-2160)
 * - Block 4: Collapsible Advanced (default collapsed, strictly 3 items: TZ/Locale, WebRTC, Start URL)
 */
export function WindowFormModal({
  open,
  editing,
  nextAutoNumber,
  onClose,
  onSubmit
}: WindowFormModalProps) {
  const [name, setName] = useState('');
  const [remark, setRemark] = useState('');
  const [proxyMode, setProxyMode] = useState<ProxyMode>('direct');
  const [proxyHost, setProxyHost] = useState('');
  const [proxyPort, setProxyPort] = useState('');
  const [proxyUser, setProxyUser] = useState('');
  const [proxyPass, setProxyPass] = useState('');
  const [showPass, setShowPass] = useState(false);

  const [sizePreset, setSizePreset] = useState<WindowSizePresetId>('compact');
  const [customW, setCustomW] = useState('1280');
  const [customH, setCustomH] = useState('800');

  const [advOpen, setAdvOpen] = useState(false);
  const [autoFollowExit, setAutoFollowExit] = useState(true);
  const [declaredTimezone, setDeclaredTimezone] = useState('Asia/Shanghai');
  const [declaredLocale, setDeclaredLocale] = useState('zh-CN');
  const [webrtc, setWebrtc] = useState<WebRtcPolicy>('webRtcProxy');
  const [startUrl, setStartUrl] = useState('');

  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<
    { ok: true; text: string } | { ok: false; text: string } | null
  >(null);

  const [errorField, setErrorField] = useState<'proxy' | 'size' | null>(null);
  const [shakeTick, setShakeTick] = useState(0);

  useEffect(() => {
    if (!open) return;
    if (editing) {
      setName(editing.name);
      setRemark(editing.remark);
      setProxyMode(editing.proxyMode);
      setProxyHost(editing.proxyHost);
      setProxyPort(editing.proxyPort);
      setProxyUser(editing.proxyUser);
      setProxyPass(editing.proxyPass);
      setSizePreset(detectPreset(editing.windowWidth, editing.windowHeight));
      setCustomW(String(editing.windowWidth));
      setCustomH(String(editing.windowHeight));
      setAutoFollowExit(editing.autoFollowExit);
      setDeclaredTimezone(editing.declaredTimezone);
      setDeclaredLocale(editing.declaredLocale);
      setWebrtc(editing.webrtc);
      setStartUrl(editing.startUrl);
    } else {
      setName('');
      setRemark('');
      setProxyMode('direct');
      setProxyHost('');
      setProxyPort('');
      setProxyUser('');
      setProxyPass('');
      setSizePreset('compact');
      setCustomW('1280');
      setCustomH('800');
      setAutoFollowExit(true);
      setDeclaredTimezone('Asia/Shanghai');
      setDeclaredLocale('zh-CN');
      setWebrtc('webRtcProxy');
      setStartUrl('');
    }
    setAdvOpen(false);
    setShowPass(false);
    setTesting(false);
    setTestResult(null);
    setErrorField(null);
  }, [open, editing]);

  const needsProxyFields = proxyMode === 'socks5' || proxyMode === 'http' || proxyMode === 'https';

  const handleHostChange = (val: string) => {
    setTestResult(null);
    setErrorField(null);
    const parsed = parseProxyString(val);
    if (parsed && (val.includes('://') || val.includes(':'))) {
      if (parsed.mode) setProxyMode(parsed.mode);
      setProxyHost(parsed.host);
      setProxyPort(parsed.port);
      if (parsed.user !== undefined && parsed.user !== '') setProxyUser(parsed.user);
      if (parsed.pass !== undefined && parsed.pass !== '') setProxyPass(parsed.pass);
      return;
    }
    setProxyHost(val);
  };

  const handleTestProxy = () => {
    const portNum = Number(proxyPort);
    if (!proxyHost.trim() || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      setErrorField('proxy');
      setShakeTick((t) => t + 1);
      setTestResult({ ok: false, text: '请先填写合法的主机与端口 (1–65535)' });
      return;
    }
    setTesting(true);
    setTestResult(null);
    window.setTimeout(() => {
      setTesting(false);
      if (proxyHost.includes('fail') || proxyPort === '9999') {
        setTestResult({ ok: false, text: '连接超时 · 请核对代理端口或鉴权' });
      } else {
        const ms = Math.floor(48 + Math.random() * 92);
        setTestResult({ ok: true, text: `可达 · ${ms}ms · Tokyo` });
      }
    }, 520);
  };

  const handleSave = () => {
    if (needsProxyFields) {
      const portNum = Number(proxyPort);
      if (!proxyHost.trim() || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
        setErrorField('proxy');
        setShakeTick((t) => t + 1);
        return;
      }
    }

    let width = 1280;
    let height = 800;
    if (sizePreset === 'custom') {
      const w = Number(customW);
      const h = Number(customH);
      if (!Number.isInteger(w) || !Number.isInteger(h) || w < 800 || w > 3840 || h < 600 || h > 2160) {
        setErrorField('size');
        setShakeTick((t) => t + 1);
        return;
      }
      width = w;
      height = h;
    } else {
      const found = WINDOW_SIZE_PRESETS.find((p) => p.id === sizePreset) ?? WINDOW_SIZE_PRESETS[0];
      width = found.width;
      height = found.height;
    }

    onSubmit(
      {
        name: name.trim() || `窗口 ${nextAutoNumber}`,
        remark: remark.trim(),
        proxyMode,
        proxyHost: needsProxyFields ? proxyHost.trim() : '',
        proxyPort: needsProxyFields ? proxyPort.trim() : '',
        proxyUser: needsProxyFields ? proxyUser.trim() : '',
        proxyPass: needsProxyFields ? proxyPass : '',
        windowWidth: width,
        windowHeight: height,
        autoFollowExit,
        declaredTimezone,
        declaredLocale: declaredLocale.trim() || 'zh-CN',
        webrtc,
        startUrl: startUrl.trim()
      },
      editing?.id
    );
  };

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            onClick={onClose}
            className="fixed inset-0 bg-black/35 backdrop-blur-[2px]"
          />

          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={editing ? '编辑窗口' : '新建窗口'}
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="v01-modal relative z-10 flex max-h-[88vh] w-full max-w-[520px] flex-col overflow-hidden"
          >
            {/* Modal Header */}
            <div
              className="flex items-center justify-between px-5 py-4"
              style={{ borderBottom: '1px solid var(--w-border)' }}
            >
              <div>
                <h2 className="text-[15.5px] font-semibold leading-tight">
                  {editing ? '编辑窗口' : '新建窗口'}
                </h2>
                <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                  {editing
                    ? '指纹标识已锁定保护，仅调整名称、网络与窗口尺寸'
                    : '后台自动生成独立防关联指纹，无需手动调参'}
                </p>
              </div>
              <button
                type="button"
                aria-label="关闭弹窗"
                onClick={onClose}
                className="inline-flex size-7 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            {/* Single-Screen Body — 3.4 inner-tight (6px) / outer-loose (20px) */}
            <div className="whorl-scroll flex flex-1 flex-col gap-5 overflow-y-auto px-5 py-4">
              {/* Block 1: Basic Info */}
              <div className="flex flex-col gap-3">
                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-name" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    窗口名称
                  </label>
                  <input
                    id="v01-name"
                    autoFocus
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder={`如：主号 / 跨境店铺 A（留空自动命名为「窗口 ${nextAutoNumber}」）`}
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                    style={{
                      background: 'var(--w-surface-subtle)',
                      color: 'var(--w-text)',
                      border: '1px solid var(--w-border)'
                    }}
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-remark" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    备注（可选）
                  </label>
                  <input
                    id="v01-remark"
                    value={remark}
                    onChange={(e) => setRemark(e.target.value)}
                    placeholder="用途、账号归属或节点备忘"
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                    style={{
                      background: 'var(--w-surface-subtle)',
                      color: 'var(--w-text)',
                      border: '1px solid var(--w-border)'
                    }}
                  />
                </div>
              </div>

              {/* Block 2: Network Proxy */}
              <div className="flex flex-col gap-2.5">
                <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  网络代理
                </span>

                <div
                  role="radiogroup"
                  aria-label="代理模式"
                  className="grid grid-cols-5 gap-0.5 rounded-[10px] p-1"
                  style={{ background: 'var(--w-surface-subtle)' }}
                >
                  {PROXY_MODES.map((m) => {
                    const active = proxyMode === m.id;
                    return (
                      <button
                        key={m.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        onClick={() => {
                          setProxyMode(m.id);
                          setTestResult(null);
                          setErrorField(null);
                        }}
                        className="relative rounded-[7px] py-1.5 text-[12px] font-medium transition-colors"
                        style={{ color: active ? 'var(--w-text)' : 'var(--w-text-muted)' }}
                      >
                        {active && (
                          <motion.span
                            layoutId="v01-proxy-mode-pill"
                            transition={SPRING_GLIDE}
                            className="absolute inset-0 rounded-[7px]"
                            style={{
                              background: 'var(--w-surface)',
                              boxShadow: '0 1px 2px rgba(0, 0, 0, 0.08)'
                            }}
                          />
                        )}
                        <span className="relative z-10">{m.label}</span>
                      </button>
                    );
                  })}
                </div>

                <AnimatePresence initial={false}>
                  {needsProxyFields && (
                    <motion.div
                      key="proxy-fields"
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: 'auto' }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ duration: 0.2, ease: EASE_OUT }}
                      className="overflow-hidden"
                    >
                      <motion.div
                        key={`proxy-shake-${shakeTick}`}
                        animate={errorField === 'proxy' ? { x: ERROR_SHAKE_X } : { x: 0 }}
                        transition={{ duration: 0.45 }}
                        className="flex flex-col gap-2.5 rounded-[12px] p-3"
                        style={{
                          background: 'var(--w-surface-subtle)',
                          border: errorField === 'proxy' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
                        }}
                      >
                        <div className="grid grid-cols-12 gap-2">
                          <input
                            value={proxyHost}
                            onChange={(e) => handleHostChange(e.target.value)}
                            placeholder="主机地址（支持直接粘贴 socks5://user:pass@host:port）"
                            aria-label="代理主机"
                            className="t-mono col-span-8 rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{
                              background: 'var(--w-surface)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          />
                          <input
                            value={proxyPort}
                            onChange={(e) => { setProxyPort(e.target.value); setErrorField(null); }}
                            placeholder="端口"
                            aria-label="代理端口"
                            className="t-mono col-span-4 rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{
                              background: 'var(--w-surface)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          />
                        </div>

                        <div className="grid grid-cols-2 gap-2">
                          <input
                            value={proxyUser}
                            onChange={(e) => setProxyUser(e.target.value)}
                            placeholder="用户名（可选）"
                            aria-label="代理用户名"
                            className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{
                              background: 'var(--w-surface)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          />
                          <div className="relative flex items-center">
                            <input
                              type={showPass ? 'text' : 'password'}
                              value={proxyPass}
                              onChange={(e) => setProxyPass(e.target.value)}
                              placeholder="密码（可选）"
                              aria-label="代理密码"
                              className="w-full rounded-[8px] py-1.5 pl-2.5 pr-8 text-[12.5px] outline-none"
                              style={{
                                background: 'var(--w-surface)',
                                color: 'var(--w-text)',
                                border: '1px solid var(--w-border)'
                              }}
                            />
                            <button
                              type="button"
                              aria-label={showPass ? '隐藏密码' : '显示密码'}
                              onClick={() => setShowPass((v) => !v)}
                              className="absolute right-2"
                              style={{ color: 'var(--w-text-muted)' }}
                            >
                              {showPass ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                            </button>
                          </div>
                        </div>

                        <div className="flex items-center justify-between gap-2 pt-0.5">
                          <div className="min-w-0 flex-1 text-[12px]">
                            <AnimatePresence mode="wait">
                              {testResult && (
                                <motion.span
                                  key={testResult.text}
                                  initial={{ opacity: 0, y: 3 }}
                                  animate={{ opacity: 1, y: 0 }}
                                  exit={{ opacity: 0 }}
                                  transition={{ duration: 0.16 }}
                                  className="t-mono inline-flex items-center gap-1.5 truncate font-medium"
                                  style={{ color: testResult.ok ? 'var(--w-running)' : 'var(--w-danger)' }}
                                >
                                  {testResult.ok ? (
                                    <CheckCircle2 className="size-3.5 shrink-0" />
                                  ) : (
                                    <XCircle className="size-3.5 shrink-0" />
                                  )}
                                  <span className="truncate">{testResult.text}</span>
                                </motion.span>
                              )}
                            </AnimatePresence>
                          </div>

                          <motion.button
                            type="button"
                            whileTap={{ scale: 0.96 }}
                            disabled={testing}
                            onClick={handleTestProxy}
                            className="inline-flex shrink-0 items-center gap-1.5 rounded-[8px] px-3 py-1 text-[12px] font-medium disabled:opacity-60"
                            style={{
                              background: 'var(--w-surface)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border-strong)'
                            }}
                          >
                            {testing && <Loader2 className="size-3 animate-spin" />}
                            <span>{testing ? '测试中…' : '测试连通'}</span>
                          </motion.button>
                        </div>
                      </motion.div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>

              {/* Block 3: Window Size */}
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between">
                  <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    启动窗口大小
                  </span>
                  <span className="text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>
                    自动约束在虚拟屏幕可用区内
                  </span>
                </div>

                <div className="grid grid-cols-4 gap-1.5">
                  {WINDOW_SIZE_PRESETS.map((p) => {
                    const active = sizePreset === p.id;
                    return (
                      <button
                        key={p.id}
                        type="button"
                        onClick={() => {
                          setSizePreset(p.id);
                          setCustomW(String(p.width));
                          setCustomH(String(p.height));
                          setErrorField(null);
                        }}
                        className="flex flex-col items-center rounded-[10px] px-2 py-2 text-center transition-colors"
                        style={{
                          background: active ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                          border: active ? '1px solid var(--w-brand)' : '1px solid transparent'
                        }}
                      >
                        <span className="t-mono text-[12px] font-semibold" style={{ color: active ? 'var(--w-brand)' : 'var(--w-text)' }}>
                          {p.label}
                        </span>
                        <span className="mt-0.5 text-[10.5px]" style={{ color: 'var(--w-text-muted)' }}>
                          {p.desc}
                        </span>
                      </button>
                    );
                  })}

                  <button
                    type="button"
                    onClick={() => setSizePreset('custom')}
                    className="flex flex-col items-center justify-center rounded-[10px] px-2 py-2 text-center transition-colors"
                    style={{
                      background: sizePreset === 'custom' ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                      border: sizePreset === 'custom' ? '1px solid var(--w-brand)' : '1px solid transparent'
                    }}
                  >
                    <span
                      className="text-[12px] font-semibold"
                      style={{ color: sizePreset === 'custom' ? 'var(--w-brand)' : 'var(--w-text)' }}
                    >
                      自定义宽高
                    </span>
                    <span className="mt-0.5 text-[10.5px]" style={{ color: 'var(--w-text-muted)' }}>
                      手动输入
                    </span>
                  </button>
                </div>

                <AnimatePresence initial={false}>
                  {sizePreset === 'custom' && (
                    <motion.div
                      key={`size-shake-${shakeTick}`}
                      initial={{ opacity: 0, height: 0 }}
                      animate={{
                        opacity: 1,
                        height: 'auto',
                        x: errorField === 'size' ? ERROR_SHAKE_X : 0
                      }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ duration: 0.2, ease: EASE_OUT }}
                      className="overflow-hidden"
                    >
                      <div className="grid grid-cols-2 gap-2 pt-1">
                        <div className="flex items-center gap-2 rounded-[9px] px-3 py-1.5" style={{ background: 'var(--w-surface-subtle)', border: errorField === 'size' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}>
                          <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>宽</span>
                          <input
                            type="number"
                            min={800}
                            max={3840}
                            value={customW}
                            onChange={(e) => { setCustomW(e.target.value); setErrorField(null); }}
                            className="t-mono w-full bg-transparent text-[13px] outline-none"
                          />
                          <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>800–3840</span>
                        </div>
                        <div className="flex items-center gap-2 rounded-[9px] px-3 py-1.5" style={{ background: 'var(--w-surface-subtle)', border: errorField === 'size' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}>
                          <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>高</span>
                          <input
                            type="number"
                            min={600}
                            max={2160}
                            value={customH}
                            onChange={(e) => { setCustomH(e.target.value); setErrorField(null); }}
                            className="t-mono w-full bg-transparent text-[13px] outline-none"
                          />
                          <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>600–2160</span>
                        </div>
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>

              {/* Block 4: Collapsible Advanced (default collapsed, strictly 3 items) */}
              <div
                className="rounded-[12px]"
                style={{ border: '1px solid var(--w-border)' }}
              >
                <button
                  type="button"
                  onClick={() => setAdvOpen((v) => !v)}
                  aria-expanded={advOpen}
                  className="flex w-full items-center justify-between px-3.5 py-2.5 text-left text-[12.5px] font-medium"
                  style={{ color: 'var(--w-text-secondary)' }}
                >
                  <span>高级选项（时区语言 / WebRTC / 启动网址）</span>
                  <motion.span animate={{ rotate: advOpen ? 180 : 0 }} transition={{ duration: 0.18 }}>
                    <ChevronDown className="size-4" />
                  </motion.span>
                </button>

                <AnimatePresence initial={false}>
                  {advOpen && (
                    <motion.div
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: 'auto' }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ duration: 0.2, ease: EASE_OUT }}
                      className="overflow-hidden"
                    >
                      <div
                        className="flex flex-col gap-3.5 px-3.5 pb-3.5 pt-2.5"
                        style={{ borderTop: '1px solid var(--w-border)' }}
                      >
                        {/* 1. Timezone & Locale */}
                        <div className="flex flex-col gap-2">
                          <div className="flex items-center justify-between">
                            <div>
                              <p className="text-[12.5px] font-medium">时区与语言自动跟随出口 IP</p>
                              <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                每次启动自动对齐 IANA 时区与语言真值表
                              </p>
                            </div>
                            <button
                              type="button"
                              role="switch"
                              aria-checked={autoFollowExit}
                              onClick={() => setAutoFollowExit((v) => !v)}
                              className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors"
                              style={{ background: autoFollowExit ? 'var(--w-running)' : 'var(--w-border-strong)' }}
                            >
                              <motion.span
                                layout
                                transition={SPRING_GLIDE}
                                className="block size-4 rounded-full bg-white shadow-sm"
                                style={{ marginLeft: autoFollowExit ? 'auto' : 0 }}
                              />
                            </button>
                          </div>

                          {!autoFollowExit && (
                            <div className="grid grid-cols-2 gap-2 pt-1">
                              <select
                                aria-label="手动时区"
                                value={declaredTimezone}
                                onChange={(e) => setDeclaredTimezone(e.target.value)}
                                className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12px] outline-none"
                                style={{
                                  background: 'var(--w-surface-subtle)',
                                  color: 'var(--w-text)',
                                  border: '1px solid var(--w-border)'
                                }}
                              >
                                {COMMON_TIMEZONES.map((tz) => (
                                  <option key={tz} value={tz}>{tz}</option>
                                ))}
                              </select>
                              <input
                                aria-label="手动语言"
                                value={declaredLocale}
                                onChange={(e) => setDeclaredLocale(e.target.value)}
                                placeholder="如 en-US / ja-JP"
                                className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12px] outline-none"
                                style={{
                                  background: 'var(--w-surface-subtle)',
                                  color: 'var(--w-text)',
                                  border: '1px solid var(--w-border)'
                                }}
                              />
                            </div>
                          )}
                        </div>

                        {/* 2. WebRTC Policy */}
                        <div className="flex items-center justify-between gap-3">
                          <label htmlFor="v01-webrtc" className="text-[12.5px] font-medium">
                            WebRTC 策略
                          </label>
                          <select
                            id="v01-webrtc"
                            value={webrtc}
                            onChange={(e) => setWebrtc(e.target.value as WebRtcPolicy)}
                            className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{
                              background: 'var(--w-surface-subtle)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          >
                            <option value="webRtcProxy">跟随代理（推荐）</option>
                            <option value="webRtcDisabled">完全禁用</option>
                            <option value="webRtcReal">真实网络</option>
                          </select>
                        </div>

                        {/* 3. Startup URL */}
                        <div className="flex flex-col gap-1.5">
                          <label htmlFor="v01-start-url" className="text-[12.5px] font-medium">
                            启动网址（可选）
                          </label>
                          <input
                            id="v01-start-url"
                            value={startUrl}
                            onChange={(e) => setStartUrl(e.target.value)}
                            placeholder="https://example.com（留空打开默认新标签页）"
                            className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{
                              background: 'var(--w-surface-subtle)',
                              color: 'var(--w-text)',
                              border: '1px solid var(--w-border)'
                            }}
                          />
                        </div>
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            </div>

            {/* Footer (2:1 button padding ratio) */}
            <div
              className="flex items-center justify-end gap-2 px-5 py-3.5"
              style={{ borderTop: '1px solid var(--w-border)' }}
            >
              <button
                type="button"
                onClick={onClose}
                className="rounded-[9px] px-4 py-2 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.97 }}
                onClick={handleSave}
                className="rounded-[9px] px-5 py-2 text-[13px] font-medium"
                style={{
                  background: 'var(--w-accent)',
                  color: 'var(--w-accent-fg)'
                }}
              >
                {editing ? '保存修改' : '创建窗口'}
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
