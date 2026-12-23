# Whorl Desktop

Electron 桌面壳：把静态前端（`../ui`）和本机 Rust 服务（`../core-rs`，`whorl serve`）装进一个可双击启动的窗口，并补齐 Electron 侧独有的系统能力——代理 407 认证桥、窗口排列、单实例、托盘、内核自检。

```
app/desktop/
├── package.json
├── src/
│   ├── main.js        主进程：单实例 / 菜单 / 托盘 / IPC / 生命周期 / 退出清理
│   ├── preload.js     contextBridge -> window.whorl（白名单 IPC）
│   ├── backend.js     探测 / 启动 / 守护 / 关闭 Rust 服务
│   ├── proxy-auth.js  代理 407 认证（app.on('login')）
│   ├── windows.js     窗口排列：CDP -> xdotool -> Electron 三级降级
│   ├── cdp.js         最小 CDP 客户端（WebSocket，15s 超时 / 3 次重试）
│   ├── sync.js        多窗口同步（CDP 录制 + Input.dispatch* 广播）
│   ├── tray.js        托盘菜单
│   ├── updater.js     内核/版本自检（读本地版本表，无网络）
│   ├── control.js     localhost 控制口（**仅测试钩子**，WHORL_CONTROL_PORT 才开）
│   └── log-util.js    日志脱敏（密码/token 打码）
├── resources/
│   ├── icon.png       256x256 应用图标
│   └── fallback-ui/   ../ui 缺席时的兜底界面（也用 window.whorl）
├── stub/               `whorl serve` 的 Go 替身，仅用于壳的启动自测
├── tools/
│   ├── smoke.js       启动 + 截图 + 日志证据 + 残留检查
│   ├── e2e-cdp.js     arrange / sync 的端到端实测
│   ├── ports.js       挑空闲端口
│   └── procs.js       进程基线对比（同机有别人的 Chromium）
├── screenshots/       验收产物：截图、e2e 报告、日志
└── README.md
```

## 启动

```bash
cd <repo>/app/desktop
npm install                # 只装 ws；electron 用 file: 指向 ../../probe/npm/node_modules/electron

# 无头（本机没有 DISPLAY：用 xvfb）
npm start                  # = xvfb-run -a --server-args="-screen 0 1600x1000x24" electron . --no-sandbox

# 有 Xorg :0 时
npm run start:headful

# 自测
npm run smoke              # 启动 + 截图 screenshots/desktop-1600.png
npm run e2e:cdp            # arrange + sync 实测，产出 screenshots/e2e-report.json
```

**root 必须带 `--no-sandbox`**，否则 Chromium 直接 `FATAL ... Running as root without --no-sandbox` + SIGTRAP。`main.js` 里检测到 uid=0 或 `WHORL_NO_SANDBOX=1` 会自动补这个 switch，命令行参数只是双保险。

### Windows

Windows 没有 X11，`xvfb-run` 不存在，所以上面那四个 `xvfb-run` 前缀的脚本跑不了。对应的 Windows 版本（Linux 脚本保持原样不动）：

```powershell
cd <repo>\app\desktop

npm install                    # 只装 ws（若缺）

# 构建后端二进制。注意 -o 必须写全 whorl.exe：
# `go build -o bin/whorl` 在 Windows 上产出的是**裸名 whorl**，
# 而裸名 PE 文件 spawn 会直接 ENOENT（实测），壳就永远认不到它。
npm run build:backend:win      # = cd ../core && go build -o bin/whorl.exe ./cmd/whorl
npm run build:stub:win         # = cd stub && go build -o bin/whorl.exe .

npm run start:win              # = electron . --no-sandbox（原生窗口，不需要虚拟 display）
npm run smoke:win              # = node tools/smoke.js
```

`smoke:win` 能启动并读到主窗口，但**截图那一步在 Windows 上会失败**：`tools/smoke.js` 用 ImageMagick 的 `import -display :N -window root` 抓 X root 窗口，Windows 上没有这套东西。要拿到截图需要改成 Electron 自己的 `capturePage()`（尚未实现，见「已知缺口」）。

`npm run test:win` = `test-platform.js` + `test-proxy-auth.js` + `test-backend.js`。

#### 平台差异集中在 `src/platform.js`

四处历史问题都在这里收口，别在调用点各写一份：

| 问题 | POSIX | Windows |
|---|---|---|
| 可执行判定 | `st.mode & 0o111` | `st.isFile()` —— NTFS 是 ACL 模型，`fs.statSync().mode` 恒为 `0o100666`，`mode & 0o111 === 0`。旧代码因此把真 `whorl.exe` 判成不可执行，**静默降级到 `go run`，每次启动现场编译** |
| 二进制名 | `whorl` | `whorl.exe`（`binName()`）；裸名 PE 文件无法 spawn |
| 进程终止 | `SIGTERM` → 3s → `SIGKILL` | 没有信号语义：`kill()` 两种信号都退化成 `TerminateProcess`，**不存在优雅退出**。改用 `taskkill /PID <pid> /T /F`（`/T` 带走子进程） |
| 虚拟 display | Xvfb + `xdpyinfo` | 无 X11，Chromium 直接开窗。`ensureDisplay()` 返回 `{display:null, native:true}`，全程不 spawn Xvfb、不调 `xdpyinfo`/`xdotool` |

## 后端

`backend.js` 的查找顺序：

1. `$WHORL_BACKEND_BIN`（显式覆盖，自测用）
2. `../core/bin/whorl`（`npm run build:backend` 的产物）
3. `../core/whorl`
4. `stub/bin/whorl`（本仓库自带的 boot-test 替身）
5. `go run ./cmd/whorl serve`（cwd 优先 `../core`，不存在时退到 `stub/`、桌面目录、cwd）

> Windows 上第 2–4 项的 `whorl` 都是 `whorl.exe`（见 `src/platform.js` 的 `binName()`）。

行为：

- 启动前先探 `GET http://127.0.0.1:52800/health`（1.2s），通了就不再起进程
- 子进程 stdout/stderr 逐行转发到 `<userData>/logs/backend.log`，每行过 `redact()`
- 子进程意外退出 → 广播 `backend-down`、主窗口切到「后端已断开」错误页、**2s 后自动重启一次**（`restarted` 标志保证只一次）
- 退出时 `SIGTERM` → 3s 未退则 `SIGKILL`；**Windows 上直接 `taskkill /T /F`**（无优雅退出，见上表）

`npm run build:backend` = `cd ../core && go build -o bin/whorl ./cmd/whorl`（Windows 用 `build:backend:win`，必须带 `.exe`）。

## window.whorl（preload 暴露面）

```js
whorl.version                    // { app, electron, chrome, node, v8 }（main 通过 additionalArguments 注入）
whorl.versions()                 // 同上 + kernel + backend 状态（需要主进程读盘）
whorl.backend.health()           // -> { ok, url, version }
whorl.backend.restart()
whorl.openDataDir()
whorl.arrange({columns, gap, screenW, screenH, source, dryRun})
whorl.listWindows()
whorl.newAuxWindow({title, url, width, height})
whorl.closeAuxWindows()
whorl.sync.start(masterId, slaveIds, opts) / whorl.sync.stop() / whorl.sync.status()
whorl.kernel.info() / whorl.kernel.selfCheck()
whorl.proxy.refresh() / whorl.proxy.stats()
whorl.ui.config()                // { apiBase, cdpPort, shell, versions, ... }
whorl.on(event, cb) -> dispose   // backend-down | backend-up | backend-starting |
                               // window-count | sync-state | app-message
whorl.once / whorl.off
whorl.platform / whorl.arch
```

`contextIsolation: true`、`nodeIntegration: false`、`sandbox: false`（preload 要读本地版本信息）。渲染进程拿不到 `ipcRenderer`、`require`；IPC 通道按白名单校验，未知通道直接 reject。

## 代理 407 认证桥

Chromium 的 `--proxy-server` 不接受 `user:pass@host`（README 明写 password authentication not supported），认证只能走挑战拦截。Electron 里的入口是 `app.on('login')`，`authInfo.isProxy === true` 时就是我们的事：

```js
app.on('login', async (event, wc, request, authInfo, callback) => {
  if (!authInfo?.isProxy) return;          // 站点 HTTP Basic 不动
  event.preventDefault();
  const cred = await bridge.lookupForAuthInfo(authInfo, request?.url);
  cred ? callback(cred.username, cred.password) : callback();   // 空回调 = 本次失败
});
```

实现要点（`proxy-auth.js`）：

- 启动时 `GET /proxies` 拉一份凭证，按 `host:port` 建索引，**内存缓存 5 分钟 TTL**，过期惰性刷新；刷新失败保留旧缓存（不能因为一次失败就把在跑的业务认证掉线）
- 索引时剥掉 scheme / path / userinfo；`host:port` 精确匹配失败后按 host 松匹配
- `socks5://10.0.0.12:1080` 这类无凭证条目不入缓存——它不会产生 407
- **重试上限**：同一 host 连续应答 3 次后不再应答（`MAX_FAILURES=3`），把错误交回 Chromium 显式报出来，避免密码错时无限循环
- **密码打码**：所有日志过 `log-util.redact()`——`scheme://user:pass@` → `user:***@`、`Bearer xxx` → `Bearer ***`、`"password":"..."` → `"***"`，另有 `mask()` 给单值打码（`us***01`）
- 最近 50 条挑战记录留在 `bridge.recent()`，可以经 `whorl.proxy.stats()` 取出来对账

## 窗口排列

`arrange({columns, gap, screenW, screenH})`，网格 `列 × 行`，`gap` 同时用于外边距：

| 顺序 | 引擎 | 说明 |
|---|---|---|
| 1 | **CDP** `Browser.setWindowBounds` | 设计上的主路径：`/json/version` 拿 ws → `Target.getTargets` → 每个 page target 的 `windowId` → `Browser.setWindowBounds`。**实测在 Electron 自己的 CDP 端点上不可用**：Electron 的 Browser domain 是裁剪版，`Browser.getWindowForTarget` / `Browser.getWindowBounds` 都返回 `-32601 wasn't found`。对真正带 `--remote-debugging-port` 的 Chromium（vendor 内核）这条路仍然成立，所以保留并做能力探测——探不到就带明确原因降级。 |
| 2 | **xdotool** | X11 下移动 + 改尺寸，改完再 move 一次（某些 WM 会因 resize 把位置弹回去）。窗口类名先试 `whorl-desktop`（Electron 用 app name 作 `WM_CLASS`），再试 `chrome\|chromium`（vendor 内核）。实测：5 个窗口按 2×3 排布，回读坐标全部命中。 |
| 3 | **Electron `setBounds`** | 只对壳自己的辅助窗口生效，一定可用，作为最后兜底。 |

返回值带 `attempts[]`，每条引擎的 `ok / count / reason` 都在里面；全挂时 `reason` 拼出人话，不会静默失败。`source: 'auto' | 'cdp' | 'xdotool' | 'electron'` 可强制指定。

## 多窗口同步（1 主 N 从）

用 CDP 做近似镜像：

1. 主窗口 page 上 `Runtime.addBinding('__whorlSyncEmit')` + `Runtime.enable`，再 `Runtime.evaluate` 注入录制器
2. 录制器只监听三类：`mouseup`(左/右)、`wheel`、`keydown`（`isComposing` 跳过）
3. `Runtime.bindingCalled` 事件 → 按宿主尺寸比例换算坐标（`x / masterW * slaveW`）→ 对每个从窗口 `Input.dispatchMouseEvent` / `dispatchKeyEvent`
4. 停止：解绑 binding 的监听、清 `__whorlSyncEmit`、`Target.detachFromTarget` 全部会话、关 ws

**局限（如实写明，不是「待办」）**：

- 这是**像素级近似**，不是 DOM 级复刻。从窗口若有不同的元素布局、滚动位置、CSS transform、`<iframe>`，点击会打在别的元素上。要精确必须变成 DOM 选择器级同步，两端的页面结构也得一致。
- 跨域 iframe 内的事件录不到（录制器只挂主 frame 的 window）。
- 键盘事件在从窗口不做焦点校验，直接投到主 frame。
- `repeat` 的 keydown 丢弃（否则按住一个键会把从窗口刷屏）。
- 从窗口的滚动位置不会对齐——滚轮只是把 delta 传过去。

## 内核自检（占位）

`updater.js` 读本地版本表（`<userData>/kernels.json`，缺省用内置），静态检查 vendor 内核：路径存在 / 可执行 / 大小 / 版本是否低于 `minimum`（低于则拒绝降级，对应 UI 的「不能切回此版本」）。`downloadUrl` / `verified` 字段留空——内核下载与 sha256 校验还没接。

## 退出清理

`before-quit` 里串行做：停 sync（解绑 + detach + 关 ws）→ 关全部辅助窗口 → `SIGTERM` Go 子进程（3s 后 `SIGKILL`）→ 关日志流 → 销毁托盘。`process.on('SIGINT'/'SIGTERM')` 走同一条路径。辅助窗口都是 Electron 自己的 `BrowserWindow`，跟着主进程一起退；壳不 fork 任何 chromium 进程（`spawnChrome` 集合留给以后接 vendor 内核时登记 pid）。

## 验收结果

| # | 项 | 结果 |
|---|---|---|
| 1 | `npm install` | `up to date in 502ms`（`ws` + `electron` file: 链接，无重型依赖） |
| 2 | Electron 启动 | 主窗口 **1004ms** up，5s 内不崩；`xvfb-run` 下正常 |
| 3 | 主窗口加载 `../ui/index.html` | ✅ `screenshots/desktop-1600.png`（真实 UI 空状态，非兜底页） |
| 4 | 后端健康检查 | ✅ `backend up after spawn (stub-binary)` → `health ok`；`backend.log` 有 `spawning backend` / `listening` |
| 5 | 退出后无残留 | ✅ **归本次运行的**残留 0（`whorl/chromium/electron` 全 0），进程树 10 个 pid 全消失 |
| 6 | arrange / sync | ✅ arrange 走 xdotool，5 窗 2×3，**回读坐标 5/5 命中**；sync 主→3 从，click/wheel/key 三类都在从窗口 DOM 里录到（计数 3/3/3），stop 后从窗口不再收事件 |

单元/集成测试（`npm test`）：

- `test-proxy-auth.js` —— **17/17**：URL 解析（含 percent-encoding）、`host:port` 归一化、脱敏四类（URL 凭证 / Bearer / JSON 字段 / query 参数）、仅缓存带凭证条目、`isProxy` 过滤、未知 host 拒绝、TTL 内不重取、**5s 窗口内 3 次后放弃应答**、刷新失败保留旧缓存、**日志无明文密码**
- `test-backend.js` —— **5/5**：二进制解析顺序、探测+spawn+`backend up`、**崩溃后 down→单次自动重启→恢复健康**、`stop()` 不留孤儿、已在跑时不重复启动

细节见 `screenshots/smoke-report.json`、`screenshots/e2e-report.json`、`screenshots/e2e-run.log`、`screenshots/smoke.log`。

> 说明：本机同时有别的 agent 在跑 vendor Chromium 做指纹探测。`tools/procs.js` 因此不裸用 `pgrep`——它先取基线快照，再按「是否为本进程树的子孙」把新增进程归属成 `ours` / `other-agent`，避免把别人的进程算成泄漏。

## 已知缺口

- **CDP 排列路径在 Electron 端点上不可用**（Electron Browser domain 裁剪），实际生效的是 xdotool。接 vendor 内核（真有 `--remote-debugging-port`）时 CDP 路径才有意义，代码按能力探测自动选。
- 壳目前不拉起任何 vendor chromium 进程；「窗口」= Electron `BrowserWindow`。真正接内核时 `openAuxWindow` 要改成 spawn chrome + 登记 pid 到 `state.spawnChrome`。
- `app/core` 由别人写，本地用 `stub/` 顶替。stub 只覆盖壳实际会碰的端点（`/health`、`/proxies`、`/windows`、`/groups`）；业务端点不实现。
- `../ui` 的 `/windows`、`/groups` 吃**裸数组**，不是 `{items:[...]}`。写 core 的人按 UI 实际消费的形状来。
- 内核下载、sha256 校验、electron-builder 打包都没做（按硬约束先保证 `npm start` 能跑）。
- 打包后的 `../core` / `../ui` 相对路径会变，届时需要 `process.resourcesPath` 分支。
- 同步只做像素近似，见上文局限。
- `control.js` 是测试钩子，正常启动（不设 `WHORL_CONTROL_PORT`）不会监听任何端口。

### Windows 侧仍待定（交 lead 决策）

这些是**已知未解决**，不是"已经做完了没提"：

1. **进程优雅退出不存在。** Windows 没有信号语义，`TerminateProcess`（以及 `taskkill /F`）是硬杀：Go 服务拿不到落盘窗口，`runtime.json` 与端口锁可能残留。当前靠下一次启动的 `healStaleHeadful()` + Go 侧存活探测收敛，属于"事后自愈"而非"优雅退出"。若要真正优雅退出，得让 Go 侧监听一个控制通道（命名管道 / 本地 HTTP `/shutdown`）而不是信号——**那是 core 侧的改动**。
2. **有头模式的屏幕几何伪装机制待定。** Linux 的正解是"每个环境一块几何 == 期望 screen × DPR 的 Xvfb"。Windows 没有可指定像素尺寸的虚拟输出，`ensureDisplayForScreen()` 因此返回 `geometryPending:true` 而不假装安全。候选方向：`--force-device-scale-factor` 配 `SetWindowPos` 固定客户区，或走无头 + `--ozone-override-screen-size`（该 flag 不依赖 X11）。**均未验证，不做结论。**
3. **Windows 上有头目前会被 Go 侧挡回无头。** `open()` 有头时会带 `{display}`，而 Go 的 `resolveOpenMode` 用 `xdpyinfo` 探 display——Windows 上没这个命令，必然判 `display_unavailable` 并回落 headless。壳这边已如实记 `windows-headful-gate` step 并给 warning，没有假装成功。要真有头，需要 core 侧提供不依赖 `xdpyinfo` 的 Windows 分支。
4. **不是所有 X11 依赖都只在 `env-control.js`。** `src/windows.js`（窗口排列）和 `tools/procs.js` / `smoke.js` / `e2e-*.js` / `env-window-accept.js` 仍然依赖 `xdotool` / `pgrep` / `ps` / `import` / `convert`。这些是**验收工具与排列功能**，不在本轮 5 项范围内，改了会超出 `app/desktop` 的既定边界；`ensureDisplay()` 与 `windowForPid()` 的 Windows 防护已保证它们不会因缺工具而崩，但功能是降级的（排列在 Windows 上不可用，`position()` 会抛明确错误）。
