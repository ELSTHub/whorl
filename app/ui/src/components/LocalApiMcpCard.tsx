import { useCallback, useEffect, useId, useState } from 'react';
import { Copy, Eye, EyeOff, Loader2, RotateCcw, Terminal } from 'lucide-react';
import { motion } from 'motion/react';
import { useQueryClient } from '@tanstack/react-query';
import { message } from './ui/message';
import { ConfirmModal } from './ConfirmModal';
import { EASE_OUT, SPRING_GLIDE } from './motion';
import { api, state, subscribeApiState } from '../lib/api';
import { formatApiError } from '../lib/format';
import {
  getBackendInfo,
  getUiConfig,
  restartBackend,
  setUiConfig,
  shellKind
} from '../lib/host';
import type { ApiKeyInfo, BackendInfo } from '../lib/types';

const DEFAULT_LOCAL_API_PORT = 52_800;
const KEY_MASK = '••••••••••••••••';
const CLI_SNIPPET = 'Whorl CLI mcp';
const PORT_ERROR = '监听端口须在 1024–65535 之间';

function parseLocalApiPort(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isInteger(value) && value >= 1024 && value <= 65535 ? value : null;
}

function buildMcpConfig(url: string, authValue: string): string {
  return JSON.stringify(
    {
      mcpServers: {
        whorl: {
          type: 'http',
          url,
          headers: { Authorization: `Bearer ${authValue}` }
        }
      }
    },
    null,
    2
  );
}

function normalizeHttpBase(addr: string): string {
  const trimmed = addr.trim().replace(/\/+$/, '');
  if (!trimmed) return '';
  return /^https?:\/\//i.test(trimmed) ? trimmed : `http://${trimmed}`;
}

async function writeClipboard(text: string, okMessage: string): Promise<boolean> {
  try {
    if (!navigator.clipboard || typeof navigator.clipboard.writeText !== 'function') {
      message.error('当前环境不支持剪贴板复制');
      return false;
    }
    await navigator.clipboard.writeText(text).catch(() => {
      throw new Error('clipboard rejected');
    });
    message.success(okMessage);
    return true;
  } catch {
    message.error('复制失败，请手动复制');
    return false;
  }
}

export function LocalApiMcpCard() {
  const headingId = useId();
  const queryClient = useQueryClient();
  const isTauri = shellKind() === 'tauri';

  const [enabled, setEnabled] = useState(false);
  const [savedEnabled, setSavedEnabled] = useState(false);
  const [portText, setPortText] = useState(String(DEFAULT_LOCAL_API_PORT));
  const [savedPort, setSavedPort] = useState(DEFAULT_LOCAL_API_PORT);
  const [backendInfo, setBackendInfo] = useState<BackendInfo | null>(null);
  const [saving, setSaving] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [listenError, setListenError] = useState<string | null>(null);

  const [keyInfo, setKeyInfo] = useState<ApiKeyInfo | null>(null);
  const [, setKeyTick] = useState(0);
  const [showKey, setShowKey] = useState(false);
  const [resetOpen, setResetOpen] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [keyError, setKeyError] = useState<string | null>(null);

  useEffect(() => {
    if (typeof subscribeApiState !== 'function') return;
    return subscribeApiState(() => setKeyTick((n) => n + 1));
  }, []);

  const refreshBackend = useCallback(async () => {
    if (!isTauri) return;
    try {
      const info = await getBackendInfo();
      setBackendInfo(info);
    } catch {
      // getBackendInfo 自身已容错，这里兜底忽略
    }
  }, [isTauri]);

  useEffect(() => {
    let alive = true;
    if (isTauri) {
      void getUiConfig().then((cfg) => {
        if (!alive || !cfg) return;
        const nextEnabled = Boolean(cfg.localApiEnabled);
        const nextPort = typeof cfg.localApiPort === 'number' && cfg.localApiPort > 0
          ? cfg.localApiPort
          : DEFAULT_LOCAL_API_PORT;
        setEnabled(nextEnabled);
        setSavedEnabled(nextEnabled);
        setPortText(String(nextPort));
        setSavedPort(nextPort);
      }).catch(() => {});
      void refreshBackend();
    }
    void api.getApiKey().then((info) => {
      if (alive && info && typeof info.value === 'string' && info.value) {
        setKeyInfo(info);
      }
    }).catch(() => {
      // 拉取失败时回退到运行时内存中的 apiKey
    });
    return () => { alive = false; };
  }, [isTauri, refreshBackend]);

  const realKey = (keyInfo?.value || state.apiKey || backendInfo?.apiKey || '').trim();
  const fromEnv = isTauri && Boolean(backendInfo?.localApiFromEnv);
  const active = isTauri && Boolean(backendInfo?.localApiActive);
  const activeAddr = backendInfo?.localApiAddr || '';

  const pendingRestart = isTauri && !fromEnv && (
    savedEnabled !== active || (savedEnabled && active && Boolean(activeAddr) && activeAddr !== `127.0.0.1:${savedPort}`)
  );

  const statusPill = (() => {
    if (pendingRestart) return { text: '待重启生效', tone: 'warning' as const };
    if (isTauri) {
      if (active && activeAddr) return { text: `已监听 ${activeAddr}`, tone: 'running' as const };
      return { text: '未开启', tone: 'muted' as const };
    }
    return null;
  })();

  const handleSave = async (): Promise<boolean> => {
    const port = parseLocalApiPort(portText);
    if (port === null) {
      setListenError(PORT_ERROR);
      return false;
    }
    setListenError(null);
    setSaving(true);
    try {
      const res = await setUiConfig({ localApiEnabled: enabled, localApiPort: port });
      if (!res || res.ok === false || res.error) {
        const reason = typeof res?.error === 'string' && res.error.trim() ? res.error : '桌面配置写入失败';
        setListenError(reason);
        message.error('保存失败');
        return false;
      }
      setSavedEnabled(enabled);
      setSavedPort(port);
      setPortText(String(port));
      message.success('已保存 Local API 配置');
      return true;
    } catch (err) {
      setListenError(formatApiError(err, '保存失败'));
      return false;
    } finally {
      setSaving(false);
    }
  };

  const handleApplyAndRestart = async () => {
    if (saving || restarting) return;
    let nextPort: number | null = null;
    if (!fromEnv) {
      nextPort = parseLocalApiPort(portText);
      if (nextPort === null) {
        setListenError(PORT_ERROR);
        return;
      }
    }
    setListenError(null);
    setRestarting(true);
    try {
      if (!fromEnv && nextPort !== null) {
        const saveRes = await setUiConfig({ localApiEnabled: enabled, localApiPort: nextPort });
        if (!saveRes || saveRes.ok === false || saveRes.error) {
          const reason = typeof saveRes?.error === 'string' && saveRes.error.trim() ? saveRes.error : '桌面配置写入失败';
          setListenError(reason);
          return;
        }
        setSavedEnabled(enabled);
        setSavedPort(nextPort);
      }
      const res = await restartBackend();
      const restartErr = res && typeof res.error === 'string' && res.error.trim() ? res.error.trim() : '';
      if (!res || res.ok === false || restartErr) {
        setListenError(restartErr || '重启本机服务失败');
        await refreshBackend();
        return;
      }
      await refreshBackend();
      await queryClient.invalidateQueries();
      message.success('本机服务已重启');
    } catch (err) {
      setListenError(formatApiError(err, '重启本机服务失败'));
    } finally {
      setRestarting(false);
    }
  };

  const handleResetKey = async () => {
    if (resetting) return;
    setResetting(true);
    setKeyError(null);
    try {
      const next = await api.resetApiKey();
      if (next && next.value) setKeyInfo(next);
      setResetOpen(false);
      await queryClient.invalidateQueries();
      message.success('API Key 已重置');
    } catch (err) {
      const msg = formatApiError(err, '重置 API Key 失败');
      setKeyError(msg);
      setResetOpen(false);
      message.error(msg);
    } finally {
      setResetting(false);
    }
  };

  const handleCopyKey = () => {
    if (!realKey) {
      message.warning('API Key 暂不可用');
      return;
    }
    void writeClipboard(realKey, '已复制 API Key');
  };

  const handleCopyMcpJson = () => {
    if (!realKey) {
      message.warning('API Key 暂不可用，未复制配置');
      return;
    }
    void writeClipboard(buildMcpConfig(mcpUrl, realKey), '已复制 MCP 配置');
  };

  const handleCopyCli = () => {
    void writeClipboard(CLI_SNIPPET, '已复制 MCP 命令');
  };

  let mcpUrl = '';
  if (isTauri) {
    const addrForUrl = activeAddr || `127.0.0.1:${parseLocalApiPort(portText) ?? savedPort}`;
    mcpUrl = `${normalizeHttpBase(addrForUrl)}/mcp`;
  } else {
    const base = (state.baseUrl || '').trim() || 'http://127.0.0.1:52800';
    mcpUrl = `${base.replace(/\/+$/, '')}/mcp`;
  }

  const mcpNotReady = isTauri && !active;
  const mcpPreview = buildMcpConfig(mcpUrl, showKey && realKey ? realKey : KEY_MASK);

  const pillStyle = statusPill?.tone === 'running'
    ? { background: 'var(--w-running-soft)', color: 'var(--w-running)' }
    : statusPill?.tone === 'warning'
      ? { background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }
      : { background: 'var(--w-surface-subtle)', color: 'var(--w-text-muted)' };

  return (
    <motion.section
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.22, delay: 0.05, ease: EASE_OUT }}
      className="v01-card flex flex-col gap-4 p-5"
      aria-labelledby={headingId}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 id={headingId} className="text-title-md font-semibold">Local API 与 MCP</h2>
          <p className="mt-0.5 text-label-md" style={{ color: 'var(--w-text-muted)' }}>
            供本地 AI Agent 直连 /mcp 或调用 HTTP API（37 个工具含网络抓包）
          </p>
        </div>
        {statusPill && (
          <span
            className="t-mono inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-mono-sm font-medium"
            style={pillStyle}
          >
            {statusPill.text}
          </span>
        )}
      </div>

      {isTauri ? (
        <div className="flex flex-col gap-3">
          {fromEnv && (
            <div
              className="rounded-[10px] px-3 py-2 text-label-md leading-relaxed"
              style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }}
            >
              <span>当前由环境变量 </span>
              <code className="t-mono">WHORL_DESKTOP_HTTP_ADDR</code>
              <span> 覆盖</span>
              {activeAddr && (
                <div className="t-mono mt-1 text-mono-sm" style={{ color: 'var(--w-text)' }}>
                  实际地址：http://{activeAddr}
                </div>
              )}
            </div>
          )}

          <div className="flex items-center justify-between gap-4">
            <div className="min-w-0">
              <p className="text-body-sm font-medium">启用本机回环监听</p>
              <p className="mt-0.5 text-label-md" style={{ color: 'var(--w-text-muted)' }}>
                仅绑定 127.0.0.1，供本机 MCP 客户端与脚本访问
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="启用本机回环监听"
              aria-checked={enabled}
              disabled={fromEnv || saving || restarting}
              onClick={() => { setEnabled((v) => !v); setListenError(null); }}
              className="relative h-5 w-9 shrink-0 rounded-full p-0.5 transition-colors disabled:opacity-60"
              style={{ background: enabled ? 'var(--w-running)' : 'var(--w-border-control)' }}
            >
              <motion.span
                layout
                transition={SPRING_GLIDE}
                className="block size-4 rounded-full bg-white shadow-sm"
                style={{ marginLeft: enabled ? 'auto' : 0 }}
              />
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <label htmlFor="v01-local-api-port" className="text-label-md font-medium" style={{ color: 'var(--w-text-secondary)' }}>
              监听端口
            </label>
            <input
              id="v01-local-api-port"
              aria-label="本地监听端口"
              type="number"
              min={1024}
              max={65535}
              autoComplete="off"
              value={portText}
              disabled={fromEnv}
              onChange={(e) => { setPortText(e.target.value); setListenError(null); }}
              className="t-mono w-28 rounded-[9px] px-3 py-1.5 text-mono-md outline-none focus:border-[var(--w-brand)] disabled:cursor-not-allowed"
              style={{
                background: 'var(--w-surface-subtle)',
                color: 'var(--w-text)',
                border: listenError ? '1px solid var(--w-danger)' : '1px solid var(--w-border)'
              }}
            />
            <button
              type="button"
              disabled={fromEnv || saving || restarting}
              onClick={() => void handleSave()}
              className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-label-md font-medium disabled:opacity-50"
              style={{ background: 'var(--w-surface)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
            >
              {saving && <Loader2 className="size-3.5 animate-spin" />}
              <span>保存</span>
            </button>
            <button
              type="button"
              disabled={saving || restarting}
              onClick={() => void handleApplyAndRestart()}
              className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-label-md font-medium disabled:opacity-50"
              style={{ background: 'var(--w-brand)', color: 'var(--w-on-brand, #fff)', border: '1px solid transparent' }}
            >
              {restarting ? <Loader2 className="size-3.5 animate-spin" /> : <RotateCcw className="size-3.5" />}
              <span>{restarting ? '重启中…' : '应用并重启服务'}</span>
            </button>
          </div>

          {listenError && (
            <p role="alert" className="text-label-md" style={{ color: 'var(--w-danger)' }}>{listenError}</p>
          )}

          <p className="text-label-sm" style={{ color: 'var(--w-text-muted)' }}>
            改动将在重启本机服务后生效；已打开的浏览器窗口会保留并自动接管。
          </p>
        </div>
      ) : (
        <div className="flex flex-col gap-1.5 rounded-[10px] p-3" style={{ background: 'var(--w-surface-subtle)' }}>
          <div className="flex flex-wrap items-center justify-between gap-2 text-body-sm">
            <span style={{ color: 'var(--w-text-secondary)' }}>当前监听地址</span>
            <span className="t-mono font-medium">{state.baseUrl || 'http://127.0.0.1:52800'}</span>
          </div>
          <p className="text-label-md" style={{ color: 'var(--w-text-muted)' }}>
            监听地址由 whorl serve 启动参数控制，修改请重启 whorl serve 时指定 --addr / --port。
          </p>
        </div>
      )}

      {/* API Key */}
      <div className="flex flex-col gap-2 border-t pt-3.5" style={{ borderColor: 'var(--w-border)' }}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-body-sm font-medium">API Key</span>
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() => setShowKey((v) => !v)}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-label-md font-medium"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
            >
              {showKey ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
              <span>{showKey ? '隐藏' : '显示'}</span>
            </button>
            <button
              type="button"
              onClick={handleCopyKey}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-label-md font-medium"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
            >
              <Copy className="size-3.5" />
              <span>复制</span>
            </button>
            <button
              type="button"
              onClick={() => setResetOpen(true)}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-label-md font-medium"
              style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)', border: '1px solid transparent' }}
            >
              <RotateCcw className="size-3.5" />
              <span>重置</span>
            </button>
          </div>
        </div>
        <div
          className="t-mono select-all break-all rounded-[9px] px-3 py-2 text-mono-md"
          style={{ background: 'var(--w-surface-subtle)', color: realKey ? 'var(--w-text)' : 'var(--w-text-muted)', border: '1px solid var(--w-border)' }}
          data-testid="local-api-key-value"
        >
          {showKey && realKey ? realKey : KEY_MASK}
        </div>
        {keyError && (
          <p role="alert" className="text-label-md" style={{ color: 'var(--w-danger)' }}>{keyError}</p>
        )}
      </div>

      {/* Client configs */}
      <div className="flex flex-col gap-3 border-t pt-3.5" style={{ borderColor: 'var(--w-border)' }}>
        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-body-sm font-medium">客户端接入配置（Streamable HTTP）</span>
              {mcpNotReady && (
                <span
                  className="rounded-full px-2 py-0.5 text-label-sm font-medium"
                  style={{ background: 'var(--w-warning-soft)', color: 'var(--w-warning)' }}
                >
                  启用并重启服务后可用
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={handleCopyMcpJson}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-label-md font-medium"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
            >
              <Copy className="size-3.5" />
              <span>复制 MCP 配置</span>
            </button>
          </div>
          <pre
            className="t-mono m-0 overflow-x-auto rounded-[10px] p-3 text-mono-sm leading-relaxed"
            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
            data-testid="local-api-mcp-preview"
          >{mcpPreview}</pre>
        </div>

        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-body-sm font-medium">
              <Terminal className="size-3.5" style={{ color: 'var(--w-text-muted)' }} />
              <span>CLI stdio 备用命令</span>
            </span>
            <button
              type="button"
              onClick={handleCopyCli}
              className="inline-flex items-center gap-1 rounded-[8px] px-2.5 py-1 text-label-md font-medium"
              style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)', border: '1px solid var(--w-border)' }}
            >
              <Copy className="size-3.5" />
              <span>复制命令</span>
            </button>
          </div>
          <pre
            className="t-mono m-0 overflow-x-auto rounded-[10px] px-3 py-2 text-mono-sm"
            style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)', border: '1px solid var(--w-border)' }}
          >{CLI_SNIPPET}</pre>
          <p className="text-label-sm" style={{ color: 'var(--w-text-muted)' }}>
            仅支持 stdio 的客户端可改用独立 stdio 模式；统一可执行文件可将首项写为 Whorl.exe 并附加参数 CLI mcp。
          </p>
        </div>
      </div>

      <ConfirmModal
        open={resetOpen}
        tone="warning"
        title="重置 API Key？"
        description="重置后旧 Key 将立即失效，所有使用它的 MCP 客户端和脚本需更新配置为新 Key。"
        confirmText="重置"
        cancelText="取消"
        onClose={() => { if (!resetting) setResetOpen(false); }}
        onConfirm={handleResetKey}
      />
    </motion.section>
  );
}
