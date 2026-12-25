import { useState } from 'react';
import NumberFlow from '@number-flow/react';
import { Bot, Globe, RefreshCw, Terminal } from 'lucide-react';
import { motion } from 'motion/react';
import { toast } from 'sonner';
import { EASE_OUT } from './motion';

interface MockProxyNode {
  id: string;
  label: string;
  proto: string;
  endpoint: string;
  region: string;
  latencyMs: number;
  usedBy: number;
}

const INITIAL_PROXIES: MockProxyNode[] = [
  { id: 'px-1', label: '东京住宅 · 01', proto: 'SOCKS5', endpoint: '203.0.113.41:10808', region: 'JP · Tokyo', latencyMs: 42, usedBy: 1 },
  { id: 'px-2', label: '美西洛杉矶 · 主线', proto: 'SOCKS5', endpoint: '198.51.100.24:10809', region: 'US · Los Angeles', latencyMs: 68, usedBy: 1 },
  { id: 'px-3', label: '法兰克福中继', proto: 'HTTP', endpoint: '192.0.2.88:8080', region: 'DE · Frankfurt', latencyMs: 124, usedBy: 1 },
  { id: 'px-4', label: '新加坡低延迟', proto: 'HTTPS', endpoint: '198.51.100.109:8443', region: 'SG · Singapore', latencyMs: 56, usedBy: 1 }
];

export function ProxiesPreviewView() {
  const [nodes, setNodes] = useState(INITIAL_PROXIES);
  const [testing, setTesting] = useState(false);

  const handleTestAll = () => {
    setTesting(true);
    window.setTimeout(() => {
      setNodes((prev) =>
        prev.map((n) => ({ ...n, latencyMs: Math.floor(34 + Math.random() * 96) }))
      );
      setTesting(false);
      toast.success('4 个代理节点延迟已刷新');
    }, 450);
  };

  return (
    <div className="mx-auto flex w-full max-w-[1120px] flex-col gap-4 px-5 py-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[16px] font-semibold">代理节点池（未来扩展路由预览）</h1>
          <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
            用于测试多路由切换手感 · 严格使用 RFC 5737 示例地址
          </p>
        </div>
        <motion.button
          type="button"
          whileTap={{ scale: 0.96 }}
          disabled={testing}
          onClick={handleTestAll}
          className="inline-flex items-center gap-1.5 rounded-[9px] px-3.5 py-1.5 text-[12.5px] font-medium"
          style={{
            background: 'var(--w-surface)',
            border: '1px solid var(--w-border)',
            color: 'var(--w-text)'
          }}
        >
          <RefreshCw className={`size-3.5 ${testing ? 'animate-spin' : ''}`} />
          <span>全部测速</span>
        </motion.button>
      </div>

      <section className="v01-card divide-y" style={{ borderColor: 'var(--w-border)' }}>
        {nodes.map((n, i) => (
          <motion.div
            key={n.id}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.2, delay: i * 0.03, ease: EASE_OUT }}
            className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5"
            style={{ borderColor: 'var(--w-border)' }}
          >
            <div className="flex items-center gap-3">
              <div
                className="flex size-8 items-center justify-center rounded-[9px]"
                style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text-secondary)' }}
              >
                <Globe className="size-4" />
              </div>
              <div>
                <p className="text-[13.5px] font-medium">{n.label}</p>
                <p className="t-mono text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
                  {n.proto} · {n.endpoint}
                </p>
              </div>
            </div>

            <div className="flex items-center gap-4 text-[12.5px]">
              <span className="t-mono" style={{ color: 'var(--w-text-muted)' }}>{n.region}</span>
              <span
                className="t-mono rounded-full px-2.5 py-0.5 text-[11.5px] font-medium"
                style={{ background: 'var(--w-running-soft)', color: 'var(--w-running)' }}
              >
                <NumberFlow value={n.latencyMs} /> ms
              </span>
            </div>
          </motion.div>
        ))}
      </section>
    </div>
  );
}

export function AutomationPreviewView() {
  return (
    <div className="mx-auto flex w-full max-w-[1120px] flex-col gap-4 px-5 py-5">
      <div>
        <h1 className="text-[16px] font-semibold">MCP 与 Agent 自动化（未来扩展路由预览）</h1>
        <p className="text-[12px]" style={{ color: 'var(--w-text-muted)' }}>
          零 CDP 控制面 · 18 个 Agent 控制工具 + 14 个指纹定义工具就绪
        </p>
      </div>

      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        <motion.div
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.2, ease: EASE_OUT }}
          className="v01-card flex flex-col gap-3 p-5"
        >
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-[14px] font-semibold">
              <Bot className="size-4" style={{ color: 'var(--w-brand)' }} />
              whorl mcp 服务
            </span>
            <span
              className="rounded-full px-2 py-0.5 text-[11px] font-medium"
              style={{ background: 'var(--w-running-soft)', color: 'var(--w-running)' }}
            >
              stdio / HTTP 就绪
            </span>
          </div>
          <p className="text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
            支持无 CDP 扩展控制面（open / navigate / snapshot / click / type / handover_human），凭据统一脱敏。
          </p>
        </motion.div>

        <motion.div
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.2, delay: 0.05, ease: EASE_OUT }}
          className="v01-card flex flex-col gap-3 p-5"
        >
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-[14px] font-semibold">
              <Terminal className="size-4" style={{ color: 'var(--w-brand)' }} />
              whorl-pool 并发租约池
            </span>
            <span className="t-mono text-[11.5px]" style={{ color: 'var(--w-text-muted)' }}>
              0 / 8 活跃租约
            </span>
          </div>
          <p className="text-[12.5px]" style={{ color: 'var(--w-text-muted)' }}>
            自动代理健康调度与临时 Profile 清理，支持随时人工接管（handover_human）并无缝恢复。
          </p>
        </motion.div>
      </div>
    </div>
  );
}
