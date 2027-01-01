/**
 * 全局唯一消息提示（message / toast）出口。
 *
 * 【写死规定，所有人必须遵守】
 * 1. 任何页面、弹窗、工具函数禁止直接 `import { toast } from 'sonner'`，一律从这里引入 `message`。
 * 2. message 只显示单行短文案，严禁使用 `description` / `desc` 拼第二行副标题，禁止括号补充说明。
 *    本模块已在运行时强制丢弃 `description` / `desc` 字段。
 * 3. 文案格式固定为「动作结果」或「动作 + 对象」：例如「已保存」「已安装 uBlock」「已删除「窗口01」」。
 * 4. 错误信息如需带原因，用全角冒号「：」拼在同一行末尾，例如「安装失败：网络超时」，总长不超过 80 字（超长自动截断）。
 * 5. 解释性、指导性长文本放到弹窗正文或按钮 title 悬浮提示，绝不塞进 message。
 */

import { toast as sonnerToast, type ExternalToast } from 'sonner';

const MAX_MESSAGE_LEN = 80;

type MessageOptions = Omit<ExternalToast, 'description'> & {
  /** @deprecated 已废弃：message 只准单行，传了也会被忽略。请把关键原因拼进 title。 */
  description?: string;
};

function cleanTitle(title: unknown): string {
  const raw = String(title ?? '').replace(/\s+/g, ' ').trim();
  return raw.length > MAX_MESSAGE_LEN ? `${raw.slice(0, MAX_MESSAGE_LEN - 1)}…` : raw;
}

/** 显式剥离 description / desc，保证传给底层渲染器的只有一行文本；含交互动作的提示保持常驻并显示关闭按钮。 */
function singleLineOpts(opts?: MessageOptions): ExternalToast | undefined {
  if (!opts) return undefined;
  const { description: _desc, ...rest } = opts as Record<string, unknown>;
  void _desc;
  if (rest.action) {
    return {
      ...(rest as ExternalToast),
      duration: Infinity,
      closeButton: true
    };
  }
  return rest as ExternalToast;
}

export const message = {
  success: (title: unknown, opts?: MessageOptions) => sonnerToast.success(cleanTitle(title), singleLineOpts(opts)),
  error: (title: unknown, opts?: MessageOptions) => sonnerToast.error(cleanTitle(title), singleLineOpts(opts)),
  info: (title: unknown, opts?: MessageOptions) => sonnerToast.info(cleanTitle(title), singleLineOpts(opts)),
  warning: (title: unknown, opts?: MessageOptions) => sonnerToast.warning(cleanTitle(title), singleLineOpts(opts)),
  loading: (title: unknown, opts?: MessageOptions) => sonnerToast.loading(cleanTitle(title), singleLineOpts(opts)),
  dismiss: (id?: string | number) => sonnerToast.dismiss(id)
};

/** 拼接单行「动作：原因」文案，避免换行。 */
export function messageError(action: string, reason: unknown): string {
  const detail = reason instanceof Error ? reason.message : String(reason ?? '');
  return detail.trim() ? `${action}：${detail.trim()}` : action;
}
