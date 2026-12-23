# 环境窗口与接管控制面板设计（`app/desktop`）

> 本文档说明 Electron 桌面壳如何协调外部 Chromium 环境窗口与可选接管控制面板（`src/env-control.js`、`resources/control/`）。
>
> **默认安全口径说明**：当前生产基线默认**零 CDP + 无头启动**；只有显式启用 `WHORL_WINDOWS_HEADFUL=1`（或 `--headful-windows`）才会弹出可见环境窗口，只有显式启用 `WHORL_DESKTOP_DEBUG_CDP=1` 才会开启接管面板所需的 CDP 控制通道。

---

## 选型：方案 C（独立系统窗口 + 按需 CDP 接管）

设计桌面壳如何承载外部 Chromium 指纹内核时，对比了四条路径：

| 方案 | 结论 |
|---|---|
| A. `WebContentsView` 内嵌 | 不可行。环境内核是独立的外部 Chromium 进程，无法直接挂进 Electron 渲染视图树。 |
| A′. `xdotool windowreparent` 强行嵌窗口 | 脆弱：窗口管理器重排、全屏与 DPI 缩放变化均容易导致渲染错位，Electron 合成层不感知外部子窗口。 |
| B. 占位子窗口 + 坐标跟随 | 边框与层级难以对齐，多显示器下体验差。 |
| **C. 壳负责启动与协调、窗口归操作系统、控制按需走 CDP** | **采用**。每个有头环境窗口都是独立原生顶层窗口（支持拖动、全屏、切换工作区），桌面壳只负责协调显示环境、确认窗口存活并按需提供接管控制面板。 |

---

## 核心实现

### 1. 有头启动协调

当用户以会话级选项开启有头模式（`WHORL_WINDOWS_HEADFUL=1` 或 `--headful-windows`）时，桌面壳经由 Rust 后端 `app/core-rs` 的 `POST /windows/{id}/open`（或 CLI `whorl open <id> --headful --detach`）传入目标 display / 有头参数，不污染持久化存储中的全局默认配置。

### 2. 显示环境管理

- **Linux**：`bootstrapDisplaySync()` 在 Electron `app ready` 前同步完成。若宿主已有可用 `DISPLAY` 且 `xdpyinfo` 可达则直接复用；否则自动寻找空闲显示编号启动托管 `Xvfb`，并在退出时清理。
- **Windows**：无需 Xvfb，Chromium 直接创建原生 Win32 顶层窗口；窗口查找与位置控制走 `src/win32-window.js`（Win32 P/Invoke）。

### 3. 窗口存在性验证

仅检查进程 PID 存活不足以证明可见窗口已经呈现：

- Linux 通过 `xdotool search --onlyvisible --pid` + 几何信息筛选主窗口（过滤 1×1 辅助窗口）；
- Windows 通过 `win32-window.js` 枚举可见顶层窗口并校验非零几何尺寸。

### 4. 接管控制面板（`resources/control/`，需显式 `--debug-cdp`）

独立 `BrowserWindow`（720×620），视觉沿用 `app/ui/DESIGN.md` 的 `devtool` 规范，提供四项调试/接管能力：

- **实时画面**：`Page.captureScreenshot`（2 fps 主画面 + 1 fps 缩略图）；
- **地址栏导航**：`Page.navigate` 并等待页面就绪；
- **执行 JS**：`Runtime.evaluate`（`returnByValue` + `awaitPromise`）；
- **指纹核验**：复用后端 `GET /windows/{id}/verify`（在已有 debug-CDP 会话上执行，并在执行后作废旧 target session 缓存，遇 `-32001` 自动重挂）。

### 5. 工程踩坑记录

| 现象 | 根因 | 处理方式 |
|---|---|---|
| Linux `import -window <id>` 偶发卡死 | 部分环境缺 `xwd` 或合成帧重绘阻塞 | 验收截图改用 `ffmpeg -f x11grab` 按几何区域抓取 |
| 异常退出后重启顶部弹出「恢复页面」提示 | 非优雅终止导致 profile `Default/Preferences` 遗留 `exit_type=Crashed` | 启动前原子写回 `Normal`（临时文件 + rename） |
| 错误弹窗显示 `[object Object]` | 后端错误体为结构化 `{"error":{"code","message"}}` | 前端统一解析 `error.message` 展示 |

---

## 相关文件

| 文件 | 职责 |
|---|---|
| `src/env-control.js` | 显示环境引导、有头启动、窗口校验、CDP 接管与关闭清理 |
| `src/win32-window.js` | Windows 顶层窗口枚举、几何读取与位置排布 |
| `src/main.js` | 注册 `env:*` IPC、菜单入口与退出清理顺序 |
| `src/preload.js` | 暴露 `window.whorl.env.*` 白名单 API |
| `resources/control/{index.html,control.css,control.js}` | 接管控制面板界面与渲染逻辑 |

---

## 已知局限

1. **控制面板 2 fps 定位为轻量化观测/接管**：如需高帧率远程桌面体验，需要改用 `Page.startScreencast` 推流。
2. **窗口平铺为一次性排布**：不持续监听用户拖动后的窗口位置变化。
3. **控制面板主画面单选显示**：同时最多渲染一个环境的主画面（其余环境以 1 fps 缩略图切换），以控制 CDP 开销。
4. **生产零 CDP 下接管面板不可用**：零 CDP 窗口默认不暴露调试端口，须显式开启 `WHORL_DESKTOP_DEBUG_CDP=1` 后方可使用接管面板。
