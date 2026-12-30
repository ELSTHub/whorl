import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { CheckCircle2, ChevronDown, Eye, EyeOff, Loader2, X, XCircle } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { message } from './ui/message';
import { FormFieldGroup, LiveStatus, ScrollArea } from './ui';
import { api } from '../lib/api';
import { formatApiError } from '../lib/format';
import type { ProxyModel, WindowModel, WindowTemplate } from '../lib/types';
import {
  COMMON_TIMEZONES,
  WINDOW_SIZE_PRESETS,
  detectHostOsType,
  hostOsVersion,
  parseProxyPaste,
  randomSeed,
  type ProxyMode,
  type WebRtcPolicy,
  type WindowSizePresetId
} from '../lib/v01';
import { queryKeys } from '../queries/keys';
import { useSettings } from '../queries/hooks';
import { LockProxyFingerprintConfirmModal } from './SecondaryModals';
import { EASE_OUT, ERROR_SHAKE_X, SPRING_GLIDE } from './motion';
import { ConfirmModal } from './ConfirmModal';

const KERNEL_OPTION_CONFIRM = {
  hideMediaDevices: {
    title: '确认开启「本机硬件模式」？',
    description: '显卡、CPU、内存和分辨率将改用本机真实值，不再使用原随机指纹，同时关闭指纹噪声并清除屏幕预设，网页也无法看到摄像头和麦克风。取消勾选并重启窗口后恢复原指纹。'
  },
  hostGpu: {
    title: '确认开启「使用宿主 GPU」？',
    description: '网页可通过 WebGL 和 WebGPU 读取本机显卡信息。多个窗口使用此选项时，可能报告同一张显卡。'
  },
  enableFingerprintNoise: {
    title: '确认开启「指纹噪声」？',
    description: '开启后将为 Canvas、WebGL 与 Audio 注入按窗口固定的轻微噪声，防止多窗口关联。但会改变当前窗口的设备指纹哈希；已登录 Google、Claude 等重要账号的老窗口不建议中途开启，建议改用新建窗口重新登录。保存并重启窗口后生效。'
  },
  disableFingerprintNoise: {
    title: '确认关闭「指纹噪声」？',
    description: '关闭后 Canvas、WebGL 与 Audio 将回退为本机原始输出，容易与其他未开噪声的窗口产生关联，且会改变当前窗口的设备指纹哈希。保存并重启窗口后生效。'
  }
};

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
  hostGpu: boolean;
  hideMediaDevices: boolean;
  fingerprintNoise: boolean;
  startUrl: string;
}

export interface WindowFormModalProps {
  open: boolean;
  editing?: WindowModel | null;
  nextAutoNumber?: number;
  /** 外部（如「模板」弹窗「用此模板新建」）传入的预填模板；打开时自动填充。 */
  templatePreset?: WindowTemplate | null;
  onClose: () => void;
  onSubmit?: (draft: WindowFormDraft, editingId?: string) => void | Promise<void>;
}

const PROXY_MODES: Array<{ id: ProxyMode; label: string }> = [
  { id: 'direct', label: '跟随全局网络设置' },
  { id: 'socks5', label: 'SOCKS5' },
  { id: 'http', label: 'HTTP' },
  { id: 'https', label: 'HTTPS' }
];

function detectPreset(w: number, h: number): WindowSizePresetId {
  const hit = WINDOW_SIZE_PRESETS.find((p) => p.width === w && p.height === h);
  return hit ? hit.id : 'custom';
}

function proxyModeFromModel(p: ProxyModel | null | undefined): ProxyMode {
  if (!p || !p.host) return 'direct';
  const proto = String(p.protocol || '').toLowerCase();
  if (proto === 'socks5' || proto === 'socks5h') return 'socks5';
  if (proto === 'https') return 'https';
  if (proto === 'system') return 'direct';
  return 'http';
}

function proxyUserOf(p: ProxyModel | null | undefined): string {
  if (!p) return '';
  return String(p.username || p.account || '');
}

function initialFingerprintNoiseFromWin(win: WindowModel | null | undefined): boolean {
  if (win) {
    const hostDevice =
      win.hideMediaDevices === true ||
      (Array.isArray(win.allowedLocalFonts) && win.allowedLocalFonts.length > 0);
    return win.fingerprintNoise === undefined ? !hostDevice : win.fingerprintNoise === true;
  }
  return true;
}

function followsExit(win: WindowModel): boolean {
  return win.autoTimezoneFromProxy !== false && !win.timezoneManual && !win.languageManual;
}

function initialFormFromWin(win: WindowModel | null | undefined): Omit<WindowFormDraft, 'name' | 'nextAutoNumber'> & { name: string } {
  if (win) {
    const p = win.proxy || null;
    const mode = proxyModeFromModel(p);
    const w = win.windowWidth || 1280;
    const h = win.windowHeight || 800;
    void detectPreset(w, h);
    return {
      name: win.name || '',
      remark: win.remark || '',
      proxyMode: mode,
      proxyHost: p?.host || '',
      proxyPort: p?.port ? String(p.port) : '',
      proxyUser: proxyUserOf(p),
      proxyPass: '',
      windowWidth: w,
      windowHeight: h,
      autoFollowExit: followsExit(win),
      declaredTimezone: win.timezone || 'Asia/Shanghai',
      declaredLocale: win.languageView || 'zh-CN',
      webrtc: (win.webRtc as WebRtcPolicy) || 'webRtcProxy',
      hostGpu: win.hostGpu === true,
      hideMediaDevices: win.hideMediaDevices === true,
      fingerprintNoise: initialFingerprintNoiseFromWin(win),
      startUrl: win.startupUrl || ''
    };
  }
  return {
    name: '',
    remark: '',
    proxyMode: 'direct',
    proxyHost: '',
    proxyPort: '',
    proxyUser: '',
    proxyPass: '',
    windowWidth: 1280,
    windowHeight: 800,
    autoFollowExit: true,
    declaredTimezone: 'Asia/Shanghai',
    declaredLocale: 'zh-CN',
    webrtc: 'webRtcProxy',
    hostGpu: false,
    hideMediaDevices: false,
    fingerprintNoise: true,
    startUrl: ''
  };
}

export function WindowFormModal({
  open,
  editing = null,
  nextAutoNumber = 1,
  templatePreset = null,
  onClose,
  onSubmit
}: WindowFormModalProps) {
  const queryClient = useQueryClient();
  const settingsQuery = useSettings();
  // 全局「禁止切换代理与指纹」默认开启：窗口弹窗内只能临时解锁「当前窗口的代理」，不改全局开关，指纹仍锁定。
  const globalLock = settingsQuery.data === undefined || settingsQuery.data.lockProxyFingerprint !== false;
  const [proxyUnlocked, setProxyUnlocked] = useState(false);
  const [unlockConfirmOpen, setUnlockConfirmOpen] = useState(false);

  useEffect(() => {
    if (open) {
      setProxyUnlocked(false);
      setUnlockConfirmOpen(false);
    }
  }, [open, editing]);

  const lockProxyFingerprint = Boolean(editing) && globalLock;
  const proxyFieldsLocked = lockProxyFingerprint && !proxyUnlocked;

  const handleUnlockConfirm = () => {
    setProxyUnlocked(true);
    setUnlockConfirmOpen(false);
    message.success('已临时解锁当前窗口代理');
  };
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
  const [kernelOptionsOpen, setKernelOptionsOpen] = useState(false);
  const [pendingKernelOption, setPendingKernelOption] = useState<keyof typeof KERNEL_OPTION_CONFIRM | null>(null);
  const kernelConfirmation = pendingKernelOption ? KERNEL_OPTION_CONFIRM[pendingKernelOption] : null;
  const [followExitDraft, setAutoFollowExit] = useState(true);
  const followExitLocked = globalLock && !!editing && followsExit(editing);
  const autoFollowExit = followExitLocked || followExitDraft;
  const [declaredTimezone, setDeclaredTimezone] = useState('Asia/Shanghai');
  const [declaredLocale, setDeclaredLocale] = useState('zh-CN');
  const [webrtc, setWebrtc] = useState<WebRtcPolicy>('webRtcProxy');
  const [hostGpu, setHostGpu] = useState(false);
  const [hideMediaDevices, setHideMediaDevices] = useState(false);
  const [fingerprintNoise, setFingerprintNoise] = useState(true);
  const [initialFingerprintNoise, setInitialFingerprintNoise] = useState(true);
  const [noiseTouched, setNoiseTouched] = useState(false);
  const [startUrl, setStartUrl] = useState('');
  const [selectedTemplateId, setSelectedTemplateId] = useState('');
  const [templateExtra, setTemplateExtra] = useState<Record<string, unknown>>({});
  const [saveTplOpen, setSaveTplOpen] = useState(false);
  const [saveTplName, setSaveTplName] = useState('');
  const [saveTplDesc, setSaveTplDesc] = useState('');
  const [savingTpl, setSavingTpl] = useState(false);

  const templatesQuery = useQuery<WindowTemplate[]>({
    queryKey: queryKeys.templates.list,
    queryFn: async () => {
      try {
        if (typeof api.listTemplates !== 'function') return [];
        const res = await api.listTemplates();
        return Array.isArray(res) ? res : (res?.items || []);
      } catch {
        return [];
      }
    },
    enabled: Boolean(open && !editing),
    retry: false
  });
  const availableTemplates = (!editing && templatesQuery.data ? templatesQuery.data : []).filter(
    (t) => t && typeof t.id === 'string' && t.id.length > 0
  );

  const [testing, setTesting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);
  const testVersion = useRef(0);

  useEffect(() => {
    testVersion.current++;
    setTesting(false);
    setTestResult(null);
  }, [open, editing, proxyMode, proxyHost, proxyPort, proxyUser, proxyPass]);

  const [errorField, setErrorField] = useState<'proxy' | 'size' | null>(null);
  const [proxyErrorText, setProxyErrorText] = useState('');
  const [sizeErrorText, setSizeErrorText] = useState('');
  const [, setShakeTick] = useState(0);
  const proxyHostRef = useRef<HTMLInputElement>(null);
  const proxyPortRef = useRef<HTMLInputElement>(null);
  const customWRef = useRef<HTMLInputElement>(null);
  const customHRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) {
      setAdvOpen(false);
      setKernelOptionsOpen(false);
      setPendingKernelOption(null);
      return;
    }
    const init = initialFormFromWin(editing);
    setName(init.name);
    setRemark(init.remark);
    setProxyMode(init.proxyMode);
    setProxyHost(init.proxyHost);
    setProxyPort(init.proxyPort);
    setProxyUser(init.proxyUser);
    setProxyPass('');
    setSizePreset(detectPreset(init.windowWidth, init.windowHeight));
    setCustomW(String(init.windowWidth));
    setCustomH(String(init.windowHeight));
    setAutoFollowExit(init.autoFollowExit);
    setDeclaredTimezone(init.declaredTimezone || 'Asia/Shanghai');
    setDeclaredLocale(init.declaredLocale || 'zh-CN');
    setWebrtc(init.webrtc);
    setHostGpu(init.hostGpu);
    setHideMediaDevices(init.hideMediaDevices);
    setFingerprintNoise(init.fingerprintNoise);
    setInitialFingerprintNoise(initialFingerprintNoiseFromWin(editing));
    setNoiseTouched(false);
    setStartUrl(init.startUrl);
    setSelectedTemplateId('');
    setTemplateExtra({});
    setSaveTplOpen(false);
    setSavingTpl(false);
    setAdvOpen(false);
    setKernelOptionsOpen(false);
    setPendingKernelOption(null);
    setShowPass(false);
    setSaving(false);
    setErrorField(null);
    setProxyErrorText('');
    setSizeErrorText('');
  }, [open, editing]);

  const applyTemplateFields = (tpl: WindowTemplate) => {
    // 只覆盖环境参数：窗口名称、备注与已选代理保持不变；提交时 seed 始终重新随机生成。
    const w = tpl.windowWidth || 1280;
    const h = tpl.windowHeight || 800;
    setWindowDims(w, h);
    const hideMedia = Boolean(tpl.hideMediaDevices);
    const nextNoise = hideMedia ? false : tpl.fingerprintNoise !== false;
    setWebrtc((tpl.webRtc as WebRtcPolicy) || 'webRtcProxy');
    setHostGpu(Boolean(tpl.hostGpu));
    setHideMediaDevices(hideMedia);
    setFingerprintNoise(nextNoise);
    setInitialFingerprintNoise(nextNoise);
    setNoiseTouched(false);
    setStartUrl(tpl.startupUrl || '');
    // 模板给了显式时区时默认关闭跟随出口，防止保存时把模板时区清空为自动派生。
    const autoTz = tpl.autoTimezoneFromProxy !== undefined
      ? tpl.autoTimezoneFromProxy
      : !(tpl.timezone && tpl.timezone.trim());
    setAutoFollowExit(autoTz);
    if (tpl.timezone) setDeclaredTimezone(tpl.timezone);
    if (tpl.languageView) setDeclaredLocale(tpl.languageView);

    const extra: Record<string, unknown> = {};
    if (tpl.screenPreset && !hideMedia) extra.screenPreset = tpl.screenPreset;
    if (tpl.deviceCpu) extra.deviceCpu = tpl.deviceCpu;
    if (tpl.deviceMemory) extra.deviceMemory = tpl.deviceMemory;
    if (tpl.brand) extra.brand = tpl.brand;
    if (tpl.coreType) extra.coreType = tpl.coreType;
    if (tpl.groupId) extra.groupId = tpl.groupId;
    if (tpl.location) extra.location = tpl.location;
    if (tpl.linkEngine) extra.linkEngine = tpl.linkEngine;
    if (tpl.osType) extra.osType = tpl.osType;
    if (tpl.headless !== undefined && tpl.headless !== null) extra.headless = tpl.headless;
    setTemplateExtra(extra);
  };

  function setWindowDims(w: number, h: number) {
    const preset = detectPreset(w, h);
    setSizePreset(preset);
    setCustomW(String(w));
    setCustomH(String(h));
  }

  useEffect(() => {
    if (!open || editing || !templatePreset) return;
    applyTemplateFields(templatePreset);
    setSelectedTemplateId(templatePreset.id || '');
  }, [open, editing, templatePreset]);

  const handleApplyTemplate = (id: string) => {
    setSelectedTemplateId(id);
    const tpl = availableTemplates.find((t) => t.id === id);
    if (tpl) applyTemplateFields(tpl);
    else setTemplateExtra({});
  };

  const handleSaveAsTemplate = async () => {
    if (!editing || savingTpl) return;
    const name = saveTplName.trim();
    if (!name) {
      message.warning('请填写模板名称');
      return;
    }
    setSavingTpl(true);
    try {
      await api.createTemplate({
        fromWindowId: editing.id,
        name,
        description: saveTplDesc.trim()
      } as Partial<WindowTemplate>);
      await queryClient.invalidateQueries({ queryKey: queryKeys.templates.all });
      message.success('已保存模板');
      setSaveTplOpen(false);
    } catch (err) {
      message.error(`保存模板失败：${formatApiError(err)}`);
    } finally {
      setSavingTpl(false);
    }
  };

  const handleClose = () => {
    setAdvOpen(false);
    setKernelOptionsOpen(false);
    onClose();
  };

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !saving && !pendingKernelOption) handleClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const confirmKernelOption = () => {
    if (pendingKernelOption === 'hostGpu') setHostGpu(true);
    if (pendingKernelOption === 'hideMediaDevices') {
      setHideMediaDevices(true);
      setFingerprintNoise(false);
    }
    if (pendingKernelOption === 'enableFingerprintNoise') {
      setFingerprintNoise(true);
      setNoiseTouched(true);
    }
    if (pendingKernelOption === 'disableFingerprintNoise') {
      setFingerprintNoise(false);
      setNoiseTouched(true);
    }
    setPendingKernelOption(null);
  };

  const handleToggleFingerprintNoise = () => {
    if (noiseBlockedByHostMode) return;
    const next = !fingerprintNoise;
    if (editing) {
      setPendingKernelOption(next ? 'enableFingerprintNoise' : 'disableFingerprintNoise');
      return;
    }
    if (!next) {
      setPendingKernelOption('disableFingerprintNoise');
      return;
    }
    setFingerprintNoise(true);
    setNoiseTouched(true);
  };

  const hasAllowedLocalFonts = Boolean(
    editing && Array.isArray(editing.allowedLocalFonts) && editing.allowedLocalFonts.length > 0
  );
  const noiseBlockedByHostMode = hideMediaDevices || hasAllowedLocalFonts;

  const needsProxyFields = proxyMode === 'socks5' || proxyMode === 'http' || proxyMode === 'https';
  const editingProxy: ProxyModel | null = editing?.proxy || null;

  const sameEndpoint = Boolean(
    editing &&
    editingProxy &&
    proxyMode === proxyModeFromModel(editingProxy) &&
    proxyUnchangedFields(editingProxy, proxyHost, proxyPort, proxyUser)
  );

  const proxyUnchanged = sameEndpoint && !proxyPass;
  const handleHostChange = (val: string) => {
    if (proxyFieldsLocked) return;
    setErrorField(null);
    setProxyErrorText('');
    const parsed = parseProxyPaste(val);
    if (parsed && (val.includes('://') || val.includes(':'))) {
      if (parsed.mode) setProxyMode(parsed.mode);
      setProxyHost(parsed.host);
      setProxyPort(parsed.port);
      setProxyUser(parsed.user ?? '');
      setProxyPass(parsed.pass ?? '');
      return;
    }
    setProxyHost(val);
  };

  const buildProxyPayload = (windowName: string) => ({
    name: `${windowName.slice(0, 40)} · 代理`,
    protocol: proxyMode,
    host: proxyHost.trim(),
    port: Number(proxyPort),
    username: proxyUser.trim(),
    ...(proxyPass ? { password: proxyPass } : {})
  });

  const handleTestProxy = async () => {
    if (proxyFieldsLocked) return;
    const portNum = Number(proxyPort);
    if (!proxyHost.trim() || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      setErrorField('proxy');
      setShakeTick((t) => t + 1);
      setTestResult({ ok: false, text: '请先填写合法的主机与端口 (1–65535)' });
      return;
    }
    if (!needsProxyFields) {
      setTestResult({ ok: false, text: '请先选择 SOCKS5 / HTTP / HTTPS 代理模式' });
      return;
    }
    const version = ++testVersion.current;
    setTesting(true);
    setTestResult(null);
    try {
      let result: ProxyModel | null = null;
      if (proxyUnchanged && editing?.proxyId) {
        result = (await api.checkProxy(editing.proxyId)) as ProxyModel;
      } else {
        const tmp = (await api.createProxy(buildProxyPayload(name.trim() || '窗口'))) as ProxyModel | null;
        try {
          if (!tmp?.id) throw new Error('后端未返回临时代理 ID');
          result = (await api.checkProxy(tmp.id)) as ProxyModel;
        } finally {
          if (tmp?.id) {
            await api.deleteProxy(tmp.id).catch(() => {});
          }
        }
      }
      if (version !== testVersion.current) return;
      const failed = result?.status === 'error' || result?.lastCheckOk === false || Boolean(result?.lastError);
      if (failed) {
        setTestResult({ ok: false, text: String(result?.lastError || '连接失败，请核对代理地址或鉴权') });
      } else {
        const ms = Number(result?.latencyMs ?? result?.latency ?? 0);
        const loc = [result?.city || result?.country, result?.timezone].filter(Boolean).join(' · ');
        setTestResult({
          ok: true,
          text: `可达${ms > 0 ? ` · ${Math.round(ms)}ms` : ''}${loc ? ` · ${loc}` : ''}`
        });
      }
    } catch (err) {
      if (version === testVersion.current) setTestResult({ ok: false, text: formatApiError(err, '代理探测失败') });
    } finally {
      if (version === testVersion.current) setTesting(false);
    }
  };

  // 新代理由后端随窗口一起写入，避免窗口保存失败时留下孤立凭据。
  const proxyBinding = (windowName: string) => {
    if (!needsProxyFields) return { proxyId: '' };
    if (proxyUnchanged && editingProxy?.id) return { proxyId: editingProxy.id };
    return { newProxy: buildProxyPayload(windowName) };
  };

  const persistWindow = async (draft: WindowFormDraft, editingId?: string) => {
    const noiseChanged = noiseTouched && draft.fingerprintNoise !== initialFingerprintNoise;
    if (lockProxyFingerprint && editing) {
      const keepProxyBody: Record<string, unknown> = {
        name: draft.name,
        remark: draft.remark,
        windowWidth: draft.windowWidth,
        windowHeight: draft.windowHeight,
        startupUrl: draft.startUrl,
        hostGpu: draft.hostGpu,
        hideMediaDevices: draft.hideMediaDevices,
        ...(draft.hideMediaDevices && !editing.hideMediaDevices
          ? { fingerprintNoise: false, screenPreset: null }
          : noiseChanged
            ? { fingerprintNoise: draft.fingerprintNoise, allowFingerprintNoiseChange: true }
            : {})
      };
      // 时区/语言与指纹不受单次代理解锁影响：保持原值或跟随出口对齐
      if (draft.autoFollowExit) {
        keepProxyBody.autoTimezoneFromProxy = true;
        keepProxyBody.timezoneManual = false;
        keepProxyBody.languageManual = false;
        keepProxyBody.timezone = '';
        keepProxyBody.languageView = '';
      } else {
        keepProxyBody.autoTimezoneFromProxy = editing.autoTimezoneFromProxy ?? false;
        keepProxyBody.timezoneManual = Boolean(editing.timezoneManual);
        keepProxyBody.languageManual = Boolean(editing.languageManual);
        keepProxyBody.timezone = editing.timezone || draft.declaredTimezone;
        keepProxyBody.languageView = editing.languageView || draft.declaredLocale;
      }

      if (!proxyUnlocked) {
        await api.updateWindow(editing.id, keepProxyBody);
        message.success(`已保存「${draft.name}」`);
        return;
      }

      await api.updateWindow(editing.id, { ...keepProxyBody, ...proxyBinding(draft.name), allowProxyChange: true });
      message.success(`已保存「${draft.name}」的新代理`);
      return;
    }

    if (onSubmit) {
      await onSubmit(draft, editingId);
      return;
    }

    if (!editingId || !editing) {
      const hostOs = detectHostOsType();
      const appliedOs = (templateExtra.osType as string | undefined) || hostOs;
      const body: Record<string, unknown> = {
        name: draft.name,
        remark: draft.remark,
        seed: randomSeed(),
        osType: appliedOs,
        osVersion: appliedOs === hostOs ? hostOsVersion(hostOs) : undefined,
        coreType: 'chrome',
        coreVersion: '159.0.8154.113',
        profileMode: 'stealth',
        fingerprintNoise: draft.hideMediaDevices ? false : draft.fingerprintNoise,
        hostGpu: draft.hostGpu,
        hideMediaDevices: draft.hideMediaDevices,
        screenPreset: null,
        windowWidth: draft.windowWidth,
        windowHeight: draft.windowHeight,
        ...proxyBinding(draft.name),
        autoTimezoneFromProxy: draft.autoFollowExit,
        timezoneManual: !draft.autoFollowExit,
        timezone: draft.autoFollowExit ? '' : draft.declaredTimezone,
        languageManual: !draft.autoFollowExit,
        languageView: draft.autoFollowExit ? '' : draft.declaredLocale,
        webRtc: draft.webrtc,
        startupUrl: draft.startUrl,
        headless: null,
        ...(selectedTemplateId ? { templateId: selectedTemplateId } : {}),
        ...templateExtra,
        ...(selectedTemplateId && templateExtra.osType ? { osType: templateExtra.osType } : {})
      };
      if (body.osVersion === undefined) delete body.osVersion;
      await api.createWindow(body);
      message.success(`已创建「${draft.name}」`);
    } else {
      const body: Record<string, unknown> = { ...editing };
      [
        'status', 'running', 'port', 'cdpWindowId', 'risk', 'proxy', 'proxyId', 'newProxy', 'group', 'expectedScreen',
        'createdAt', 'updatedAt', 'lastOpenAt', 'injectionLost', 'injectionMode'
      ].forEach((k) => delete body[k]);
      Object.assign(body, {
        name: draft.name,
        remark: draft.remark,
        seed: editing.seed,
        ...proxyBinding(draft.name),
        windowWidth: draft.windowWidth,
        windowHeight: draft.windowHeight,
        autoTimezoneFromProxy: draft.autoFollowExit,
        timezoneManual: !draft.autoFollowExit,
        timezone: draft.autoFollowExit ? '' : draft.declaredTimezone,
        languageManual: !draft.autoFollowExit,
        languageView: draft.autoFollowExit ? '' : draft.declaredLocale,
        webRtc: draft.webrtc,
        hostGpu: draft.hostGpu,
        hideMediaDevices: draft.hideMediaDevices,
        ...(draft.hideMediaDevices && !editing.hideMediaDevices
          ? { fingerprintNoise: false, screenPreset: null }
          : noiseChanged
            ? { fingerprintNoise: draft.fingerprintNoise, allowFingerprintNoiseChange: true }
            : {}),
        startupUrl: draft.startUrl
      });
      await api.updateWindow(editing.id, body);
      message.success(`已保存「${draft.name}」`);
    }
  };

  const handleSave = async () => {
    if (saving) return;
    if (!proxyFieldsLocked && needsProxyFields) {
      const hostEmpty = !proxyHost.trim();
      const portNum = Number(proxyPort);
      const portInvalid = !proxyPort.trim() || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535;
      if (hostEmpty || portInvalid) {
        setErrorField('proxy');
        setProxyErrorText(
          hostEmpty
            ? '请填写代理主机地址'
            : '代理端口必须为 1–65535 之间的整数'
        );
        setShakeTick((t) => t + 1);
        (hostEmpty ? proxyHostRef : proxyPortRef).current?.focus();
        return;
      }
    }

    let width = 1280;
    let height = 800;
    if (sizePreset === 'custom') {
      const w = Number(customW);
      const h = Number(customH);
      const wInvalid = !Number.isInteger(w) || w < 800 || w > 3840;
      const hInvalid = !Number.isInteger(h) || h < 600 || h > 2160;
      if (wInvalid || hInvalid) {
        setErrorField('size');
        setSizeErrorText('窗口尺寸超出允许范围：宽 800–3840、高 600–2160，且必须为整数');
        setShakeTick((t) => t + 1);
        (wInvalid ? customWRef : customHRef).current?.focus();
        return;
      }
      width = w;
      height = h;
    } else {
      const found = WINDOW_SIZE_PRESETS.find((p) => p.id === sizePreset) ?? WINDOW_SIZE_PRESETS[0];
      width = found.width;
      height = found.height;
    }

    const draft: WindowFormDraft = {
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
      hostGpu,
      hideMediaDevices,
      fingerprintNoise,
      startUrl: startUrl.trim()
    };

    setSaving(true);
    try {
      await persistWindow(draft, editing?.id);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
        queryClient.invalidateQueries({ queryKey: queryKeys.proxies.all })
      ]);
      onClose();
    } catch (err) {
      message.error(`保存窗口失败：${formatApiError(err)}`);
      setSaving(false);
    }
  };

  return (
    <>
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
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
            <div className="flex items-center justify-between px-5 py-4" style={{ borderBottom: '1px solid var(--w-border)' }}>
              <div>
                <h2 className="text-[15.5px] font-semibold leading-tight">{editing ? '编辑窗口' : '新建窗口'}</h2>
                <p className="mt-0.5 text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
                  {lockProxyFingerprint ? (proxyUnlocked ? '本窗口代理已临时解锁（保存后恢复锁定，全局锁定与指纹仍受保护）' : '代理与指纹已锁定（可单独解锁本窗口代理），支持按出口对齐时区与语言') : editing ? '指纹标识已锁定保护，仅调整名称、网络与窗口尺寸' : '后台自动生成独立防关联指纹，无需手动调参'}
                </p>
              </div>
              <button
                type="button"
                aria-label="关闭弹窗"
                onClick={handleClose}
                className="inline-flex size-7 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <X className="size-4" />
              </button>
            </div>

            <ScrollArea className="flex flex-col gap-5 px-5 py-4">
              {!editing && availableTemplates.length > 0 && (
                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-template" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    套用模板
                  </label>
                  <select
                    id="v01-template"
                    aria-label="套用模板"
                    value={selectedTemplateId}
                    onChange={(e) => handleApplyTemplate(e.target.value)}
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none"
                    style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                  >
                    <option value="">不使用模板（纯随机指纹）</option>
                    {availableTemplates.map((t) => (
                      <option key={t.id} value={t.id}>{t.name}</option>
                    ))}
                  </select>
                  <p className="text-[11px]" style={{ color: 'var(--w-text-faint)' }}>
                    套用后自动生成全新随机指纹，不影响已选代理
                  </p>
                </div>
              )}
              {editing && (
                <div className="rounded-[10px] px-3 py-2.5" style={{ background: 'var(--w-surface-subtle)', border: '1px solid var(--w-border)' }}>
                  <div className="flex items-center justify-between">
                    <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>窗口环境模板</span>
                    <button
                      type="button"
                      onClick={() => {
                        setSaveTplName((prev) => prev || `${editing.name} 模板`.slice(0, 80));
                        setSaveTplOpen((v) => !v);
                      }}
                      className="rounded-[7px] px-2.5 py-1 text-[12px] font-medium hover:bg-[var(--w-surface)]"
                      style={{ color: 'var(--w-brand)', border: '1px solid var(--w-border)' }}
                    >
                      存为模板
                    </button>
                  </div>
                  {saveTplOpen && (
                    <div className="mt-2.5 flex flex-col gap-2">
                      <input
                        aria-label="新模板名称"
                        value={saveTplName}
                        onChange={(e) => setSaveTplName(e.target.value)}
                        placeholder="模板名称"
                        maxLength={80}
                        className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                        style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                      />
                      <input
                        aria-label="新模板描述"
                        value={saveTplDesc}
                        onChange={(e) => setSaveTplDesc(e.target.value)}
                        placeholder="描述（可选）"
                        className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                        style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                      />
                      <div className="flex justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setSaveTplOpen(false)}
                          className="rounded-[7px] px-3 py-1 text-[12px]"
                          style={{ color: 'var(--w-text-muted)' }}
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          disabled={savingTpl}
                          onClick={() => void handleSaveAsTemplate()}
                          className="rounded-[7px] px-3 py-1 text-[12px] font-medium disabled:opacity-60"
                          style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
                        >
                          保存模板
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}
              <div className="flex flex-col gap-3">
                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-name" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    窗口名称
                  </label>
                  <input
                    id="v01-name"
                    autoFocus
                    autoComplete="off"
                    spellCheck={false}
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder={`如：主号 / 跨境店铺 A（留空自动命名为「窗口 ${nextAutoNumber}」）`}
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                    style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <label htmlFor="v01-remark" className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                    备注（可选）
                  </label>
                  <input
                    id="v01-remark"
                    autoComplete="off"
                    value={remark}
                    onChange={(e) => setRemark(e.target.value)}
                    placeholder="用途、账号归属或节点备忘"
                    className="rounded-[9px] px-3 py-2 text-[13px] outline-none transition-colors focus:border-[var(--w-brand)]"
                    style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                  />
                </div>
              </div>

              <div className="flex flex-col gap-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>网络代理</span>
                  {proxyFieldsLocked && (
                    <span className="inline-flex items-center gap-2 text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>
                      <span>{proxyUnlocked ? '已临时解锁本窗口代理' : '已锁定 · 不可切换'}</span>
                      {!proxyUnlocked && (
                        <button
                          type="button"
                          onClick={() => setUnlockConfirmOpen(true)}
                          className="rounded-[6px] px-2 py-0.5 text-[11.5px] font-medium hover:bg-[var(--w-surface-subtle)]"
                          style={{ color: 'var(--w-brand)', border: '1px solid var(--w-border)' }}
                        >
                          解锁本窗口代理
                        </button>
                      )}
                    </span>
                  )}
                </div>

                <div
                  role="radiogroup"
                  aria-label="代理模式"
                  className="grid grid-cols-[2fr_1fr_1fr_1fr] gap-0.5 rounded-[10px] p-1"
                  style={{ background: 'var(--w-surface-subtle)', opacity: proxyFieldsLocked ? 0.55 : 1 }}
                >
                  {PROXY_MODES.map((m) => {
                    const active = proxyMode === m.id;
                    return (
                      <button
                        key={m.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        disabled={proxyFieldsLocked}
                        onClick={() => {
                          if (proxyFieldsLocked) return;
                          setProxyMode(m.id);
                          setErrorField(null);
                          setProxyErrorText('');
                        }}
                        className="relative rounded-[7px] py-1.5 text-[12px] font-medium transition-colors disabled:cursor-not-allowed"
                        style={{ color: active ? 'var(--w-text)' : 'var(--w-text-muted)' }}
                      >
                        {active && (
                          <motion.span
                            layoutId="v01-proxy-mode-pill"
                            transition={SPRING_GLIDE}
                            className="absolute inset-0 rounded-[7px]"
                            style={{ background: 'var(--w-surface)', boxShadow: '0 1px 2px rgba(0, 0, 0, 0.08)' }}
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
                        animate={errorField === 'proxy' ? { x: ERROR_SHAKE_X } : { x: 0 }}
                        transition={{ duration: 0.45 }}
                        className="flex flex-col gap-2.5 rounded-[12px] p-3"
                        style={{
                          background: 'var(--w-surface-subtle)',
                          opacity: proxyFieldsLocked ? 0.6 : 1,
                          border: errorField === 'proxy' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
                        }}
                      >
                        <FormFieldGroup
                          error={errorField === 'proxy' ? proxyErrorText : ''}
                          errorStyle={{ color: 'var(--w-danger)' }}
                        >
                          {({ getInputProps }) => (
                            <div className="grid grid-cols-12 gap-2">
                              <input
                                ref={proxyHostRef}
                                autoComplete="off"
                                spellCheck={false}
                                disabled={proxyFieldsLocked}
                                value={proxyHost}
                                onChange={(e) => handleHostChange(e.target.value)}
                                placeholder="主机地址（支持直接粘贴 socks5://user:pass@host:port）"
                                aria-label="代理主机"
                                {...getInputProps()}
                                className="t-mono col-span-8 rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none disabled:cursor-not-allowed"
                                style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                              />
                              <input
                                ref={proxyPortRef}
                                autoComplete="off"
                                spellCheck={false}
                                disabled={proxyFieldsLocked}
                                value={proxyPort}
                                onChange={(e) => { if (proxyFieldsLocked) return; setProxyPort(e.target.value); setErrorField(null); setProxyErrorText(''); }}
                                placeholder="端口"
                                aria-label="代理端口"
                                {...getInputProps()}
                                className="t-mono col-span-4 rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none disabled:cursor-not-allowed"
                                style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                              />
                            </div>
                          )}
                        </FormFieldGroup>

                        <div className="grid grid-cols-2 gap-2">
                          <input
                            autoComplete="off"
                            spellCheck={false}
                            disabled={proxyFieldsLocked}
                            value={proxyUser}
                            onChange={(e) => { if (proxyFieldsLocked) return; setProxyUser(e.target.value); }}
                            placeholder="用户名（可选）"
                            aria-label="代理用户名"
                            className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none disabled:cursor-not-allowed"
                            style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                          />
                          <div className="relative flex items-center">
                            <input
                              type={showPass ? 'text' : 'password'}
                              autoComplete="new-password"
                              spellCheck={false}
                              disabled={proxyFieldsLocked}
                              value={proxyPass}
                              onChange={(e) => { if (proxyFieldsLocked) return; setProxyPass(e.target.value); }}
                              placeholder={sameEndpoint && editingProxy?.hasPassword ? '留空保留原密码' : '密码（可选）'}
                              aria-label="代理密码"
                              className="w-full rounded-[8px] py-1.5 pl-2.5 pr-8 text-[12.5px] outline-none disabled:cursor-not-allowed"
                              style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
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

                        {editingProxy?.hasPassword && !sameEndpoint && !proxyPass && (
                          <p className="text-[12px]" style={{ color: 'var(--w-text-secondary)' }}>
                            已更换代理或用户名，原密码不会沿用。如需认证，请重新输入密码。
                          </p>
                        )}
                        <div className="flex items-center justify-between gap-2 pt-0.5">
                          <LiveStatus
                            politeness={testResult && !testResult.ok ? 'assertive' : 'polite'}
                            active={Boolean(testResult)}
                            className="min-w-0 flex-1 text-[12px]"
                          >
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
                                  {testResult.ok ? <CheckCircle2 className="size-3.5 shrink-0" /> : <XCircle className="size-3.5 shrink-0" />}
                                  <span className="truncate" title={testResult.text}>{testResult.text}</span>
                                </motion.span>
                              )}
                            </AnimatePresence>
                          </LiveStatus>

                          <motion.button
                            type="button"
                            whileTap={{ scale: 0.96 }}
                            disabled={testing || proxyFieldsLocked}
                            onClick={() => void handleTestProxy()}
                            className="inline-flex shrink-0 items-center gap-1.5 rounded-[8px] px-3 py-1 text-[12px] font-medium disabled:opacity-60"
                            style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border-strong)' }}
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

              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between">
                  <span className="text-[12px] font-medium" style={{ color: 'var(--w-text-secondary)' }}>启动窗口大小</span>
                  <span className="text-[11.5px]" style={{ color: 'var(--w-text-faint)' }}>自动约束在虚拟屏幕可用区内</span>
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
                          setSizeErrorText('');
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
                        <span className="mt-0.5 text-[10.5px]" style={{ color: 'var(--w-text-muted)' }}>{p.desc}</span>
                      </button>
                    );
                  })}

                  <button
                    type="button"
                    onClick={() => { setSizePreset('custom'); setErrorField(null); }}
                    className="flex flex-col items-center justify-center rounded-[10px] px-2 py-2 text-center transition-colors"
                    style={{
                      background: sizePreset === 'custom' ? 'var(--w-brand-soft)' : 'var(--w-surface-subtle)',
                      border: sizePreset === 'custom' ? '1px solid var(--w-brand)' : '1px solid transparent'
                    }}
                  >
                    <span className="text-[12px] font-semibold" style={{ color: sizePreset === 'custom' ? 'var(--w-brand)' : 'var(--w-text)' }}>
                      自定义宽高
                    </span>
                    <span className="mt-0.5 text-[10.5px]" style={{ color: 'var(--w-text-muted)' }}>手动输入</span>
                  </button>
                </div>

                <AnimatePresence initial={false}>
                  {sizePreset === 'custom' && (
                    <motion.div
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: 'auto', x: errorField === 'size' ? ERROR_SHAKE_X : 0 }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ duration: 0.2, ease: EASE_OUT }}
                      className="overflow-hidden"
                    >
                      <FormFieldGroup
                        error={sizeErrorText}
                        errorStyle={{ color: 'var(--w-danger)' }}
                      >
                        {({ getInputProps }) => (
                          <div className="grid grid-cols-2 gap-2 pt-1">
                            <div className="flex items-center gap-2 rounded-[9px] px-3 py-1.5" style={{ background: 'var(--w-surface-subtle)', border: errorField === 'size' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}>
                              <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>宽</span>
                              <input
                                ref={customWRef}
                                type="number"
                                min={800}
                                max={3840}
                                aria-label="自定义宽度"
                                value={customW}
                                onChange={(e) => { setCustomW(e.target.value); setErrorField(null); setSizeErrorText(''); }}
                                {...getInputProps()}
                                className="t-mono w-full bg-transparent text-[13px] outline-none"
                              />
                              <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>800–3840</span>
                            </div>
                            <div className="flex items-center gap-2 rounded-[9px] px-3 py-1.5" style={{ background: 'var(--w-surface-subtle)', border: errorField === 'size' ? '1px solid var(--w-danger)' : '1px solid var(--w-border)' }}>
                              <span className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>高</span>
                              <input
                                ref={customHRef}
                                type="number"
                                min={600}
                                max={2160}
                                aria-label="自定义高度"
                                value={customH}
                                onChange={(e) => { setCustomH(e.target.value); setErrorField(null); setSizeErrorText(''); }}
                                {...getInputProps()}
                                className="t-mono w-full bg-transparent text-[13px] outline-none"
                              />
                              <span className="t-mono text-[11px]" style={{ color: 'var(--w-text-faint)' }}>600–2160</span>
                            </div>
                          </div>
                        )}
                      </FormFieldGroup>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>

              <div className="rounded-[12px]" style={{ border: '1px solid var(--w-border)' }}>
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
                      <div className="flex flex-col gap-3.5 px-3.5 pb-3.5 pt-2.5" style={{ borderTop: '1px solid var(--w-border)' }}>
                        <div className="flex flex-col gap-2">
                          <div className="flex items-center justify-between">
                            <div>
                              <p className="text-[12.5px] font-medium">时区与语言自动跟随出口 IP</p>
                              <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                {followExitLocked ? '关闭自动跟随需先解除全局代理与指纹锁定' : '每次启动自动对齐 IANA 时区与语言真值表'}
                              </p>
                            </div>
                            <button
                              type="button"
                              role="switch"
                              aria-label="时区与语言自动跟随出口 IP"
                              disabled={followExitLocked}
                              aria-checked={autoFollowExit}
                              onClick={() => setAutoFollowExit((v) => !v)}
                              className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors disabled:cursor-not-allowed disabled:opacity-60"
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
                                disabled={lockProxyFingerprint}
                                value={declaredTimezone}
                                onChange={(e) => setDeclaredTimezone(e.target.value)}
                                className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12px] outline-none disabled:opacity-60"
                                style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                              >
                                {Array.from(new Set([declaredTimezone, ...COMMON_TIMEZONES])).map((tz) => (
                                  <option key={tz} value={tz}>{tz}</option>
                                ))}
                              </select>
                              <input
                                autoComplete="off"
                                spellCheck={false}
                                disabled={lockProxyFingerprint}
                                aria-label="手动语言"
                                value={declaredLocale}
                                onChange={(e) => setDeclaredLocale(e.target.value)}
                                placeholder="如 en-US / ja-JP"
                                className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12px] outline-none disabled:opacity-60"
                                style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                              />
                            </div>
                          )}
                        </div>

                        <div className="flex items-center justify-between gap-3">
                          <label htmlFor="v01-webrtc" className="text-[12.5px] font-medium">WebRTC 策略</label>
                          <select
                            id="v01-webrtc"
                            disabled={lockProxyFingerprint}
                            value={webrtc}
                            onChange={(e) => setWebrtc(e.target.value as WebRtcPolicy)}
                            className="rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none disabled:opacity-60"
                            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                          >
                            <option value="webRtcProxy">跟随代理（推荐）</option>
                            <option value="webRtcDisabled">完全禁用</option>
                            <option value="webRtcReal">真实网络</option>
                          </select>
                        </div>

                        <div className="flex flex-col gap-1.5">
                          <label htmlFor="v01-start-url" className="text-[12.5px] font-medium">启动网址（可选）</label>
                          <input
                            id="v01-start-url"
                            autoComplete="off"
                            spellCheck={false}
                            value={startUrl}
                            onChange={(e) => setStartUrl(e.target.value)}
                            placeholder="https://example.com（留空打开默认新标签页）"
                            className="t-mono rounded-[8px] px-2.5 py-1.5 text-[12.5px] outline-none"
                            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
                          />
                        </div>

                        {editing?.coreType !== 'miniblink' && (
                          <div className="flex flex-col gap-2">
                            <button
                              type="button"
                              aria-expanded={kernelOptionsOpen}
                              onClick={() => setKernelOptionsOpen((value) => !value)}
                              className="flex items-center justify-between rounded-[9px] px-3 py-2 text-[12.5px] font-medium hover:bg-[var(--w-surface-subtle)]"
                              style={{ border: '1px solid var(--w-border)' }}
                            >
                              内核能力
                              <ChevronDown className={kernelOptionsOpen ? 'size-4 rotate-180' : 'size-4'} />
                            </button>
                            {kernelOptionsOpen && (
                              <fieldset
                                className="flex flex-col gap-2.5 rounded-[12px] px-3.5 pb-3 pt-1.5"
                                style={{ border: '1px solid var(--w-border)' }}
                              >
                                <legend className="sr-only">内核能力</legend>
                                <label className="flex items-start justify-between gap-3 text-[12.5px]">
                                  <span>
                                    <span className="block font-medium">指纹噪声</span>
                                    <span className="block text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                      {noiseBlockedByHostMode
                                        ? '已启用本机硬件模式或本地字体白名单，无法同时开启指纹噪声。'
                                        : '为 Canvas、WebGL 与 Audio 注入固定轻微噪声以防多窗关联（已登录重要账号的老窗口不建议中途切换）。'}
                                    </span>
                                  </span>
                                  <input
                                    type="checkbox"
                                    aria-label="指纹噪声"
                                    checked={!noiseBlockedByHostMode && fingerprintNoise}
                                    disabled={noiseBlockedByHostMode}
                                    onChange={handleToggleFingerprintNoise}
                                    className="mt-0.5 size-4 shrink-0 accent-[var(--w-accent)] disabled:opacity-60"
                                  />
                                </label>
                                <label className="flex items-start justify-between gap-3 text-[12.5px]">
                                  <span>
                                    <span className="block font-medium">本机硬件模式</span>
                                    <span className="block text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                      隐藏摄像头和麦克风，同时改用本机显卡、CPU、内存和分辨率。
                                    </span>
                                  </span>
                                  <input
                                    type="checkbox"
                                    aria-label="本机硬件模式"
                                    checked={hideMediaDevices}
                                    onChange={(e) => {
                                      if (e.target.checked) setPendingKernelOption('hideMediaDevices');
                                      else {
                                        setHideMediaDevices(false);
                                        if (!noiseTouched) setFingerprintNoise(initialFingerprintNoise);
                                      }
                                    }}
                                    className="mt-0.5 size-4 shrink-0 accent-[var(--w-accent)] disabled:opacity-60"
                                  />
                                </label>
                                <label className="flex items-start justify-between gap-3 text-[12.5px]">
                                  <span>
                                    <span className="block font-medium">使用宿主 GPU</span>
                                    <span className="block text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                      让 WebGL 和 WebGPU 使用这台电脑的实际显卡能力。
                                    </span>
                                  </span>
                                  <input
                                    type="checkbox"
                                    aria-label="使用宿主 GPU"
                                    checked={hostGpu}
                                    onChange={(e) => {
                                      if (e.target.checked) setPendingKernelOption('hostGpu');
                                      else setHostGpu(false);
                                    }}
                                    className="mt-0.5 size-4 shrink-0 accent-[var(--w-accent)] disabled:opacity-60"
                                  />
                                </label>
                                {hideMediaDevices && (
                                  <p className="text-[11.5px]" style={{ color: 'var(--w-warning)' }}>
                                    开启期间不使用原随机指纹，频繁切换硬件可能触发网站风控。
                                  </p>
                                )}
                                {editing && (
                                  <p className="text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                                    保存后，重新打开窗口生效。
                                  </p>
                                )}
                              </fieldset>
                            )}
                          </div>
                        )}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            </ScrollArea>

            <div className="flex items-center justify-end gap-2 px-5 py-3.5" style={{ borderTop: '1px solid var(--w-border)' }}>
              <button
                type="button"
                onClick={handleClose}
                className="rounded-[9px] px-4 py-2 text-[13px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
                style={{ color: 'var(--w-text-secondary)' }}
              >
                取消
              </button>
              <motion.button
                type="button"
                whileTap={{ scale: 0.97 }}
                disabled={saving}
                onClick={() => void handleSave()}
                className="inline-flex items-center gap-1.5 rounded-[9px] px-5 py-2 text-[13px] font-medium disabled:opacity-60"
                style={{ background: 'var(--w-accent)', color: 'var(--w-accent-fg)' }}
              >
                {saving && <Loader2 className="size-3.5 animate-spin" />}
                <span>{saving ? '保存中…' : editing ? '保存修改' : '创建窗口'}</span>
              </motion.button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
    <LockProxyFingerprintConfirmModal
      open={unlockConfirmOpen}
      scope="windowProxy"
      onClose={() => setUnlockConfirmOpen(false)}
      onConfirm={handleUnlockConfirm}
    />
    <ConfirmModal
      open={open && kernelConfirmation !== null}
      title={kernelConfirmation?.title ?? ''}
      description={kernelConfirmation?.description}
      tone="warning"
      onConfirm={confirmKernelOption}
      onClose={() => setPendingKernelOption(null)}
    />
    </>
  );
}

function proxyUnchangedFields(p: ProxyModel | null | undefined, host: string, port: string, user: string): boolean {
  if (!p) return false;
  return (
    String(p.host || '') === host.trim() &&
    String(p.port || '') === String(port.trim()) &&
    proxyUserOf(p) === user.trim()
  );
}
