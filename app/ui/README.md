# Whorl 前端（`app/ui`）

Whorl 的控制台前端，用 React 19、TypeScript、Tailwind CSS、Radix UI、Vite、TanStack Query 和 Motion 编写。`npm run build` 产出的 `dist/` 是纯静态文件，不引用外部字体或 CDN，可以离线由 Rust 后端或桌面壳加载，发布版直接内嵌在 `Whorl` 可执行文件里。

## 常用命令

在 `app/ui` 目录下执行（或在仓库根目录加 `--prefix app/ui`）：

```bash
npm run dev        # 启动 Vite 开发服务器（15173 端口，strictPort 固定不漂移）
npm run build      # 构建生产包到 dist/（vite.config.ts 里 base: './'）
npm run typecheck  # tsc --noEmit 类型检查，CI 会跑
npm run test       # vitest run 单元测试，CI 会跑
npm run preview    # 本地预览 dist/ 产物
```

在仓库根目录或 `app/ui` 执行 `npm install` 会自动跑 `prepare`，调用根目录的 `scripts/setup-git-hooks.mjs` 配好 Git 钩子。

## 部署方式

- **桌面端**：`tauri build` 或带 `--features tauri/custom-protocol` 的 `cargo build` 把 `dist/` 嵌进可执行文件，通过 Tauri 自定义协议加载。
- **Web 模式**：`Whorl CLI serve --port 52800 --ui app/ui/dist`，后端同时托管静态文件和 API。

## 界面结构

代码按视图组件组织在 `src/components/`，页面跳转逻辑在 `src/App.tsx`。当前是 3 个主视图加弹窗，而不是多个独立路由页：

| Hash | 组件 | 内容 |
|---|---|---|
| `#/windows` | `WindowsWorkbench` | 窗口列表、分组/搜索/筛选、批量操作、启停、导入导出 `.whorl`、风险检查、相似度检查、模板管理、行内扩展管理；工具栏「回收站 N」按钮切换到 `TrashView`（恢复 / 彻底删除 / 清空 / 搜索回收站） |
| `#/windows/new` | `WindowsWorkbench` + `WindowFormModal` | 打开窗口列表并自动弹出新建窗口表单；点击列表的编辑也会打开同一个 `WindowFormModal` |
| `#/extensions` | `ExtensionsView` | 全局扩展库、上传/本地导入、商店安装、绑定到窗口 |
| `#/settings` | `SettingsView` | 5 张卡片：浏览器内核、常规偏好、Local API 与 MCP、软件更新、关于 Whorl |

其它 hash 会回到 `#/windows`。底部自动隐藏的 Dock（`ModernNavs.tsx`）切换这三个主视图；标题栏有新版本提示胶囊，点击后切到设置页并高亮「软件更新」卡片。

常用弹窗：

- `WindowFormModal.tsx`：新建/编辑窗口。新窗口默认 `fingerprintNoise: true`；开启「隐藏媒体设备」会关掉噪声并清空屏幕预设；「禁止切换代理与指纹」开启时可以在表单里临时解锁当前窗口的代理。
- `KernelUpgradeModal.tsx`：内核下载/升级。下载和暂存先完成再替换正式目录，支持取消任务，失败原因会留在弹窗里。
- `SecondaryModals.tsx`：首次启动内核引导（`KernelOnboardingModal`）、备份导入导出（`BundleModal`）、风险/出口对齐（`RiskCheckModal`）、删除确认（默认移入回收站，勾选「跳过回收站」后彻底删除）等。
- `TrashView.tsx` / `TemplatesModal.tsx` / `SimilarityModal.tsx`：独立回收站视图、窗口模板弹窗、跨窗口相似度检查弹窗。

## 与宿主和后端通信

- 所有请求走 `src/lib/api.ts` 和 `src/lib/host.ts`：桌面模式下通过 Tauri 自定义协议把请求转给本机管道里的后端，纯浏览器模式下直连 HTTP API。
- 服务端状态用 TanStack Query 管理（`src/queries/`）。桌面事件如 `whorl://update-available`、`whorl://update-progress` 在 `host.ts` 里订阅。
- 主题和偏好持久化在 `src/lib/v01.ts`；通用二次确认弹框统一用 `ConfirmModal`。
