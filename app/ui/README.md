# Whorl 环境管理器 · 前端（`app/ui`）

Whorl 的单机多环境管理控制台，基于 **React 19 + TypeScript + Tailwind CSS + Radix UI + Vite + TanStack Query** 构建。构建产物 `dist/` 为纯静态文件，无外链 CDN，可离网由 Rust 后端或 Tauri v2 桌面壳托管加载。

## 常用命令

在 `app/ui` 目录下执行（或加 `--prefix app/ui`）：

```bash
npm run dev        # 启动 Vite 开发服务器（默认 5173 端口）
npm run build      # 类型无关的生产构建，输出到 dist/（vite.config.ts base: './'）
npm run typecheck  # tsc --noEmit 严格类型检查
npm run test       # vitest run 单元测试
npm run preview    # 本地预览 dist/ 构建产物
```

## 离网静态产物与部署

`npm run build` 生成的 `dist/` 使用相对资源路径（`base: './'`），不依赖任何外部字体、脚本或 CDN，可离线部署：

- Rust 后端托管：`whorl serve --port 52800 --ui app/ui/dist`
- Tauri v2 桌面壳直接加载 `dist/index.html`

## 当前开放的 3 个页面

| 路由（Hash） | 页面组件 | 说明 |
|---|---|---|
| `#/windows` | `WindowsPage` | 窗口管理：环境列表、分组/搜索/状态筛选、批量操作、启停与指纹验证 |
| `#/windows/new`、`#/windows/:id` | `WindowConfigPage` | 新建 / 编辑与指纹参数配置全页工作台（支持按 id、序号或名称定位编辑目标） |
| `#/settings` | `SettingsPage` | 系统设置：常规与窗口、数据与存储、本地接口与端口、内核与更新 |

其余未开放路径（如 `#/proxies`、`#/network`、`#/extensions`、`#/kernel`、`#/updates` 或未知地址）会静默重定向回 `#/windows`，界面不提供任何入口。全局命令面板通过 `⌘K` / `Ctrl+K` 或 `/` 唤起。
