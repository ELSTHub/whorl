# 环境窗口 + 接管面板（桌面壳结构性缺口补齐）

> 变更范围：仅 `app/desktop/`。`app/core`（Go）一行未改。
> 复现：`cd app/desktop && npm run accept:env`（约 90s，产物落 `screenshots/env-window/`）

## 问题

改之前，桌面壳只是个**管理界面壳**：点「打开环境」走 `POST /windows/{id}/open`，
Go 默认以 `--headless=new` 起 vendor chromium —— 进程起来了，CDP 通了，指纹也注入了，
但**用户桌面上一扇窗都没有**。原版 Whorl 是内嵌/独立浏览器窗口，这是整个项目
最大的一处结构缺口。

## 选型：方案 C（明确分离 + CDP 接管）

评估过四条路：

| 方案 | 结论 |
|---|---|
| A. `WebContentsView` 内嵌 | 做不到。指纹内核是**外部** vendor chromium，不是 Electron 自己的渲染进程，`contentView.addChildView` 收不了别人的 XID。 |
| A′. `xdotool windowreparent` 把外部窗口塞进 Electron 窗口 | 能跑但脆：WM 重排、全屏、DPI 变化都会散架，Electron 合成层不认识这个子窗口。放弃。 |
| B. 占位子窗口 + `windowmove/windowsize` 跟随 | 同 A′ 的问题，边框永远对不齐；多显示器更糟。 |
| **C. 壳启动、窗口归系统、控制走 CDP** | **采用**。环境窗口是真实顶层 X 窗口（能拖、能全屏、能切工作区），壳只负责：切有头模式、验证窗口真的出现、用 CDP 接管内容。AdsPower 桌面版就是这个结构。 |

**方案 C 不是"少做"，是"做对"**：把"窗口在哪里"交给窗口管理器（它天生擅长），
把"窗口里是什么"交给 CDP（它天生擅长），壳不试图当窗口管理器。

## 实现

### 1. 有头启动（不改 Go）

Go 的 `handleOpen` 读的就是 `settings.headless` / `settings.display`：

```go
st := s.cfg.Store.Settings()
if st.Headless == false && st.Display != "" { headless = false; display = st.Display }
```

所以壳只需 `PUT /settings {headless:false, display:":104"}` 再 `POST /windows/{id}/open`。
这条路失败时退回 CLI：`whorl open <id> --headful --display :104 --detach`
（`cmd/whorl/main.go` 两个 flag 都支持）。

启动时就把 headful 设为默认，所以 **UI 里那个原来的「打开环境」按钮也会起有头窗口** ——
不需要用户学新操作。

### 2. Xvfb 自管理

`bootstrapDisplaySync()` 在 **app ready 之前同步**完成（Chromium 的 X11/Ozone 初始化
读的是进程环境里当时的 `DISPLAY`，晚了就只能 EGL 全挂）：

- 有 `DISPLAY` 且 `xdpyinfo` 探得通 → 借用，不接管
- 否则从 `:101` 往上找空闲编号，spawn `Xvfb :N -screen 0 1920x1080x24 -nolisten tcp`
- 退出时 `stopDisplay()` 连同 chromium 一起清

用 spawn 而不是 `xvfb-run`：`xvfb-run` 会 exec 成子进程，壳就失去对 Xvfb 生命周期的控制。

### 3. 窗口存在性验证（"进程起来了"不算证据）

`findWindow(pid)`：`xdotool search --onlyvisible --pid` → `getwindowgeometry` →
挑面积最大的那个（过滤掉 1×1 的 clipboard 窗口）。返回值里带窗口 id / hex / 几何 / 标题。
拿不到窗口就判定启动失败，抛错。

### 4. 接管面板（`resources/control/`）

独立 `BrowserWindow`（720×620），与真实 chromium 窗口并排。四件事：

- **实时截图**：`Page.captureScreenshot`，2 fps 主图 + 1 fps 缩略图
- **地址栏**：`Page.navigate` + 等 `readyState` 落地
- **运行 JS**：`Runtime.evaluate`（`returnByValue` + `awaitPromise`）
- **查看指纹**：复用 `GET /windows/{id}/verify` —— 跑在同一个 live session 上（`ephemeral:false`），不重开浏览器

关键坑：verify 会开一个临时探针页再关掉，可能顺手带走我们 attach 的 target
（`Session with given id not found`）。修法是 verify 之后作废 session 缓存 +
`_send()` 遇 `-32001` 自动重挂一次。

### 5. 三个坑（实测踩的）

| 现象 | 根因 | 修法 |
|---|---|---|
| `import -window <id>` 卡死 30s | 本机没有 `xwd`，`import` 在 Electron/Chromium 窗口上等不到完整重绘 | 截图改 `ffmpeg -f x11grab -video_size WxH -i :N+x,y` 按几何裁剪 |
| 「要恢复页面吗？」顶在浏览器顶部 | 被 SIGKILL 的 profile 在 `Default/Preferences` 写下 `exit_type=Crashed` | `_resetCrashMarker()` 在启动前改回 `Normal`（原子写：临时文件 + rename） |
| 错误信息变成 `[object Object]` | Go 错误体是 `{"error":{"code","message"}}` | 解析 `json.error.message` |

## 实测证据（`screenshots/env-window/report.json`）

1. **有头窗口真的出现** —— `xwininfo -root -tree`：
   ```
   0xc00003 "新标签页 - Chromium": ("whorl-desktop (<repo-root>/data-desk/profiles/win_2a8ef9_0001)" ...)  1280x800+0+0
   ```
   `xdotool getwindowgeometry --shell 12582915` → `WIDTH=1280 HEIGHT=800`。
   命令行检查 `headlessInCmdline: false`（进程 argv 里没有 `--headless=new`）。
   窗口 id、几何、窗口名、`ps` 原文都在 `xdotool-win_2a8ef9_0001.txt`。

2. **管理窗口 + 独立 chromium 窗口并排** —— `thumbs-3.jpg` / `xvfb-root-3.jpg`：
   左边管理界面（0x200002，1180×980）+ 右边三个 chromium（各 724×349）。

3. **接管面板显示真实网页** —— `panel.jpg`：面板里的实时画面就是 example.com 的正文，
   与左边那个真实 chromium 窗口内容一致，HUD 显示 `2.0 fps · 1280×800 · 时间戳`。

4. **运行 JS** —— `document.title` → `"Example Domain"`；
   复合探针 → `{"title":"Example Domain","url":"https://example.com/","ua":"Mozilla/5.0 (Windows NT 10.0; Win64; x64) ... Chrome/150.0.0.0","lang":["ja-JP","ja"],"tz":"Asia/Tokyo","hc":16,"win":"900x583"}`
   —— UA/语言/时区/核数全是该环境的注入值。

5. **3 环境缩略图** —— 三张 CDP 帧字节数 10161 / 5769 / 5871，
   分别导航到 example.com / w3.org / iana.org，标题 `Example Domain` / `W3C` / `Example Domains`，
   md5 各不相同（不是同一张复读）。

6. **关闭清理** —— 三个环境 `windowGone:true processGone:true pidAliveAfter:false`，
   `xdotool search` 输出为空；`xwin-tree-after-close.txt` 只剩壳自己的窗口。

7. **Xvfb 自管理** —— `env -u DISPLAY` 起壳：`main.log` 记
   `display: :104 owned=true xvfbPid=2319974`，环境以 headful 打开并在 `:104` 上有 1280×800 窗口；
   shutdown 后 `env: stopped Xvfb :104`，`pgrep -af 'Xvfb :104'` 为空。

8. **UI 按钮路径** —— 在 UI 上真实点 `[data-act="open"]`：`headless:false`、
   命令行无 `--headless`、窗口 12582915 1280×800（`ui-button-open.txt/jpg`）。

9. **收尾** —— 本次运行残留（按自己的 profile 路径判）：
   `{"chrome":[],"electron":[],"whorl":[]}`。

## 改动文件

| 文件 | 性质 |
|---|---|
| `src/env-control.js` | **新增**（约 700 行）：Xvfb 引导、有头启动、窗口验证、CDP 接管、关闭清理 |
| `src/main.js` | 接 EnvControl；`env:*` IPC + control 钩子；接管面板窗口；菜单「打开环境…/接管控制面板」；shutdown 顺序；启动时 arm headful |
| `src/preload.js` | 暴露 `window.whorl.env.*`（open/close/list/screenshot/navigate/eval/verify/display/openPanel/position/tile） |
| `src/backend.js` | 新增 `getJsonSafe()`（带 api-key 的 GET） |
| `resources/control/index.html` | **新增**：接管面板结构 |
| `resources/control/control.css` | **新增**：devtool 族（与 `app/ui/DESIGN.md` 同一套 6 色/5 字阶/间距 4 倍数/3 圆角/2 阴影/2 动效） |
| `resources/control/control.js` | **新增**：面板 renderer（2fps 主图 / 1fps 缩略图 / 导航 / JS / 指纹） |
| `tools/env-window-accept.js` | **新增**：端到端验收脚本 |
| `package.json` | 新增 `accept:env` |
| `screenshots/env-window/*` | 证据（小 JPG，≤960 宽 / q80；交付时已删原尺寸 PNG） |

## 已知缺口

1. **面板里的 2fps 是"够用"不是"流畅"**。真要做成远程桌面体验需要 `Page.startScreencast`
   推流 + `<video>`，而不是轮询 `captureScreenshot`。
2. **窗口平铺只是摆位置**（`xdotool windowmove/windowsize`），不跟踪用户后续拖动。
   要做"窗口永远贴在壳旁边"得监听 X ConfigureNotify，属于窗口管理器该干的事，没做。
3. **接管面板一次只显示一个环境的主图**（三个缩略图可切换）。多画面同屏需要 grid 布局 +
   三路 2fps，CDP 压力翻三倍，当前按需取舍。
4. **verify 与截图会抢 target**：已用"作废缓存 + 自动重挂"兜住，但极端情况下（用户同时
   开 verify 并疯狂点截图）仍可能丢一帧。
