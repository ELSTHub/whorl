# Whorl Desktop

Electron 桌面壳：将零构建静态前端（`../ui`）和本机 Rust 服务（`../core-rs`，`whorl serve`）封装为桌面应用，并提供系统级能力——后端进程监管、代理 407 认证桥、窗口排列、单实例锁、系统托盘、内核自检与多窗口同步。

```text
app/desktop/
├── package.json
├── src/
│   ├── main.js          主进程：单实例 / 菜单 / 托盘 / IPC / 生命周期 / 退出清理
│   ├── preload.js       contextBridge -> window.whorl（白名单 IPC）
│   ├── backend.js       探测 / 启动 / 守护 / 关闭 Rust 服务
│   ├── platform.js      Windows / POSIX 平台差异收口（可执行判定、进程树清理、display）
│   ├── env-control.js   环境窗口控制、有头启动协调与接管控制面
│   ├── proxy-auth.js    代理 407 认证（app.on('login')）
│   ├── windows.js       窗口排列：CDP -> Win32 / xdotool -> Electron 多级降级
│   ├── win32-window.js  Windows 原生窗口枚举与位置控制（P/Invoke）
│   ├── cdp.js           最小 CDP 客户端（WebSocket，15s 超时 / 3 次重试）
│   ├── sync.js          多窗口同步（CDP 录制 + Input.dispatch* 广播）
│   ├── tray.js          托盘菜单
│   ├── updater.js       内核/版本本地自检（读本地目录，无网络）
│   ├── control.js       localhost 控制口（仅测试钩子，设 WHORL_CONTROL_PORT 才开）
│   └── log-util.js      日志脱敏（密码 / token 打码）
├── resources/
│   ├── icon.png         256x256 应用图标
│   ├── control/         接管控制面板静态页
│   └── fallback-ui/     ../ui 缺席时的兜底界面
├── tools/               回归与验收脚本（test-cdp-defaults.js / test-platform.js / test-proxy-auth.js / test-backend.js / smoke.js / e2e-*.js）
└── README.md
```

---

## 启动与开发

首次使用桌面壳前，请先按仓库根 [`SETUP.md`](../../SETUP.md) 安装 `probe/npm`（Electron 运行时）和 `app/desktop` 依赖，并编译 Rust 后端。

### Windows (PowerShell 7)

```powershell
cd app\desktop
npm install                      # 安装 ws 并链接 ../../probe/npm/node_modules/electron
npm run build:backend:win        # 编译 Rust release 二进制 (../core-rs/target/release/whorl.exe)
npm run start:win                # 启动 Electron 桌面壳（原生窗口）

# 回归测试
node tools\test-cdp-defaults.js  # 纯 Node 零 CDP / 默认无头回归（CI 必跑）
npm run test:win                 # platform + proxy-auth + backend 测试
```

### Linux / macOS

```bash
cd app/desktop
npm install
npm run build:backend            # cargo build --manifest-path ../core-rs/Cargo.toml --release --bin whorl

# 无头环境（无 DISPLAY 时使用 Xvfb）
npm start

# 有 X11 桌面环境时
npm run start:headful

# 回归测试
node tools/test-cdp-defaults.js
npm test
```

> 在 root 环境下运行 Electron 需带 `--no-sandbox`（`main.js` 检测到 `uid === 0` 或 `WHORL_NO_SANDBOX=1` 会自动追加）。

---

## 后端监管与默认安全口径

`src/backend.js` 按以下顺序查找 Rust 后端二进制（Windows 下自动匹配 `.exe`）：

1. `$WHORL_BACKEND_BIN`（显式路径覆盖）
2. 打包资源目录 `resources/app/core/bin/whorl`（分发包形态）
3. `../core-rs/target/release/whorl`
4. `../core-rs/target/debug/whorl`

运行行为与默认安全策略：

- **默认生产零 CDP**：所有平台启动 `whorl serve` 时默认**不追加 `--debug-cdp`**；仅在显式设置 `WHORL_DESKTOP_DEBUG_CDP=1` 时开启调试端口（供接管面板、RPA 或排列等 CDP 功能使用），`WHORL_DESKTOP_ZERO_CDP=1` 强制关闭且优先级最高。
- **默认无头环境窗口**：Windows 与 Linux 均默认无头启动环境窗口；需要原生可见窗口时显式设置 `WHORL_WINDOWS_HEADFUL=1` 或传 `--headful-windows`。
- **探活与单次自愈**：启动前先探 `GET http://127.0.0.1:52800/health`，已在跑则直接复用；子进程日志经 `redact()` 脱敏写入 `<userData>/logs/backend.log`；意外退出后通知前端并在 2s 后自动重启一次。
- **退出清理**：`before-quit` 串行停止多窗同步、关闭辅助窗口并终止后端子进程（POSIX 为 `SIGTERM` → 3s → `SIGKILL`；Windows 为 `taskkill /PID <pid> /T /F`）。

---

## 平台差异收口（`src/platform.js`）

| 能力 | POSIX | Windows |
|---|---|---|
| 可执行判定 | `st.mode & 0o111` | `st.isFile()`（NTFS 权限模型不以 POSIX execute 位判定） |
| 二进制名 | `whorl` | `whorl.exe`（`binName()`） |
| 进程树终止 | `SIGTERM` → 3s → `SIGKILL` | `taskkill /PID <pid> /T /F` |
| 虚拟显示 | 按需探测 X11 / 管理 Xvfb | 原生窗口，不启动 Xvfb，不调用 `xdpyinfo` / `xdotool` |

---

## `window.whorl` Preload 暴露面

`contextIsolation: true`、`nodeIntegration: false`，渲染进程仅通过白名单 IPC 访问 `window.whorl`：

```js
whorl.version                    // { app, electron, chrome, node, v8 }
whorl.versions()                 // 同上 + kernel + backend 状态
whorl.backend.health()           // -> { ok, url, version }
whorl.backend.restart()
whorl.openDataDir()
whorl.arrange({columns, gap, screenW, screenH, source, dryRun})
whorl.listWindows()
whorl.newAuxWindow({title, url, width, height})
whorl.closeAuxWindows()
whorl.sync.start(masterId, slaveIds, opts) / whorl.sync.stop() / whorl.sync.status()
whorl.env.*                      // 环境窗口控制与接管面板接口（见 ENV-WINDOW.md）
whorl.kernel.info() / whorl.kernel.selfCheck()
whorl.proxy.refresh() / whorl.proxy.stats()
whorl.ui.config()                // { apiBase, cdpPort, shell, versions, ... }
whorl.on(event, cb) -> dispose   // backend-down | backend-up | backend-starting | window-count | sync-state | app-message
```

---

## 核心系统能力

### 1. 代理 407 认证桥（`src/proxy-auth.js`）

监听 Electron `app.on('login')`，仅拦截 `authInfo.isProxy === true` 的代理认证挑战：

- 从本机后端 `GET /proxies` 拉取带凭据条目并按 `host:port` 建内存缓存（5 分钟 TTL，刷新失败保留旧缓存）；
- 同一 host 连续认证失败 3 次（`MAX_FAILURES = 3`）后放弃应答，防止错误密码死循环；
- 所有日志经过 `log-util.redact()` 对 URL 凭据、Bearer Token 与密码字段打码。

### 2. 窗口排列（`src/windows.js`）

按网格 `列 × 行` 与边距 `gap` 排列环境窗口，按能力自动降级：

1. **CDP `Browser.setWindowBounds`**：适用于开启 `--debug-cdp` 的环境内核窗口；
2. **Win32（Windows：`src/win32-window.js`）/ `xdotool`（Linux）**：操作系统级窗口移动与缩放；
3. **Electron `setBounds`**：壳自身辅助窗口兜底。

### 3. 多窗口同步（`src/sync.js`，1 主 N 从）

依赖显式 `--debug-cdp` 开启，在主窗口注入录制器并将 `mouseup` / `wheel` / `keydown` 按窗口尺寸比例广播到从窗口（`Input.dispatchMouseEvent` / `Input.dispatchKeyEvent`）。

**已知局限**：
- 属于像素坐标级近似同步，而非 DOM 选择器级镜像；从窗口布局、滚动位置不同时落点可能偏移；
- 不捕获跨域 iframe 内事件；丢弃长按 `repeat` 键盘事件。

---

## 相关文档

- [`ENV-WINDOW.md`](ENV-WINDOW.md) — 环境窗口分离模型与接管控制面板设计
- [`../../SETUP.md`](../../SETUP.md) — Electron 运行时与内核环境搭建
- [`../../WINDOWS-PORT.md`](../../WINDOWS-PORT.md) — Windows 平台适配与分发打包说明
