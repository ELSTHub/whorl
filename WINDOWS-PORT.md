# WINDOWS-PORT · Windows 移植记录与已知缺口

> 状态截至 **2026-12-22**。当前后端是 Rust（`app/core-rs`，Cargo workspace）；Go 参照实现已移除。本文记录 whorl 从「Linux 独占」改造为「支持 Windows」时做了什么、怎么验证、还有哪些缺口。§一/§二的历史 Go 测试结果是移植当时快照，当前复现命令见 §四。
> 平台相关的通用已知限制（39 条，Rust 现状补注新增 #32–#35）仍以 [`README.md`](README.md) §七 为准，本文不重复。

---

## 一、这次移植改了什么

移植提交：`8de4e7d feat(windows): port whorl from Linux-only to Windows`（当时为 Go 参照实现）。当前 Rust 对位：

| 模块（Rust 当前路径） | 改动 / 职责 |
|---|---|
| `app/core-rs/crates/whorl-launcher` | 平台化启动器：进程/Job Object、`runtime.json` 跨进程文件锁、`openmode.rs`（Windows 有头不要求 DISPLAY）、`open.rs`（零 CDP 控制面 + 显式 debug-CDP） |
| `app/core-rs/crates/whorl-kernel` | Windows x64 内核清单/目录、zip 解压与分发、`args.rs` 按宿主平台裁掉 X11/ozone/devshm 参数；生产基线不输出 `--enable-automation` / `--no-sandbox` |
| `app/core-rs/crates/whorl-cli` | CLI `serve/open/close/verify/detectprobe/...` 平台化；`open` / `serve` 的 `--debug-cdp` 是显式 opt-in |
| `app/core-rs/crates/whorl-server` | HTTP API；Windows 有头模式不再要求 DISPLAY；零 CDP 动作返回 `cdp_unavailable`；`routes_windows_runtime.rs` 的 `cssLeak` 判定 |
| `app/core-rs/crates/whorl-inject` | 注入脚本生成；Windows 字体目录探测 `%WINDIR%\Fonts`；生产控制模式的去标记脚本 |
| `app/core-rs/crates/whorl-store` / `whorl-consistency` / `whorl-server` 测试 | 权限断言、/proc 依赖、fixture 等按平台分支或显式 skip |
| `app/desktop` | `src/platform.js`（IS_WIN、binName、isExecutableFile、killProcessTree）、`backend.js` / `env-control.js` / `main.js` / `updater.js` 平台分支；`package.json` 的 `:win` 脚本 |
| 根目录及脚本 | `start.ps1`、`stop.ps1`、`scripts/build-win.ps1`、`scripts/win-install.ps1`、`scripts/win-uninstall.ps1` |

### 验证结果（历史快照：Windows 11 / Go 1.24，Go 已移除）

下列 Go 命令与结果只保留作移植记录，不代表当前构建入口：

```
go build ./...            windows  EXIT=0
go vet ./...              windows  EXIT=0
GOOS=linux go build ./... linux    EXIT=0
GOOS=linux go vet ./...   linux    EXIT=0
go test ./... -short      16 包全 ok EXIT=0
```

当时真实 Windows 内核（fingerprint-chromium 150.0.7871.186 windows_x64）端到端：

- `whorl kernel install 150.0.7871.186` → 原生 zip 解压 + sha256 校验通过
- `POST /windows/{id}/open` → `pid=42484 port=9300 version=Chrome/150.0.7871.186`
- `GET /windows/{id}/verify` → **hardPass=14/14，fail=0，48 行**
- `POST /windows/{id}/close` → 1261 ms（CDP 优雅关闭），窗口内核 0 残留

桌面壳与打包版（`dist\whorl-win32-x64\whorl.exe`）实测启动后端并 `health=200`。当前 Rust 版默认值见 §2.2，复现命令见 §四。

---

## 二、缺口与后续补做

### 2.1 已补做（第二批）

| 缺口 | 补做内容 | 验证（历史 Go 结果或当前 Rust 对位） |
|---|---|---|
| Windows 有头屏幕几何读不到（`displayGeometry` 恒 `known=false`） | `whorl-proc` 已暴露安全的 `primary_display_geometry()`（`EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS)`），`whorl-server/src/routes_windows_runtime.rs` 已接入读取主屏**物理像素**（读不到才退回 `cssLeak: "unknown"`，绝不当作安全）。 | `cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-server --test routes_windows_runtime --offline` |
| Windows 有头实际开窗未实测（历史） | 历史 CLI `open --headful` 与 HTTP API open 跑通（`headless:false`、CDP 可用、扩展注入生效、`close` 后 0 残留） | 历史实测通过；当前**默认无头**，有头为显式 opt-in，见 §2.2 |
| `runtime.json` 并发更新丢记录 | Rust `whorl-launcher/src/runtime.rs` 的读-改-写持进程内互斥 + 跨进程文件锁 `runtime.json.lock`（Windows `LockFileEx` / Unix `flock`）；临时文件使用随机后缀，原子替换 | `whorl-launcher` 的 runtime 并发/原子写单测（`cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-launcher --lib runtime`） |
| 桌面壳排列/验收工具依赖 X11 工具 | `app/desktop/src/win32-window.js`（Win32 P/Invoke：EnumWindows / SetWindowPos / ShowWindow / GetSystemMetrics / Win32_Process）；`windows.js` Windows 备份引擎改 `win32`（CDP 仍是第一选择，xdotool 保留 Linux 分支）；`env-control.js` 的几何读取/按 pid 找窗口/`position()` 走 Win32；`tools/{procs,smoke,e2e-cdp,e2e-real,env-window-accept}.js` 换掉 pgrep/ps/import/convert | 历史：`node tools/test-platform.js` 16 项、`test-backend.js` 5 项、`test-proxy-auth.js` 17 项全过；`smoke.js` 实跑通过 |
| 打包只到目录分发 | `scripts/win-install.ps1`（HKCU 安装、开始菜单/桌面快捷方式、`Uninstall` 注册项、`-Force`/`-Run`）与 `scripts/win-uninstall.ps1`（拒绝盘符根/受保护目录，只删目标目录内快捷方式）；`build-win.ps1` 加 `-Zip`（产出 `dist\whorl-win32-x64-<version>.zip` + sha256，默认行为不变） | 历史实测：安装到临时目录 → 注册表/快捷方式/后端 `health=200`/Electron 启动 → 卸载清理干净；安全拒绝用例退出码 1 |
| 缺对手侧独立检测自评 | 当前 Rust 对位 `app/core-rs/crates/whorl-detectprobe`（移植前的 Go 实现已随迁移移除）：独立探针不共享注入层代码（native.toString 痕迹、跨 realm toString、getter receiver、描述符形状、iframe 一致性、matchMedia 一致性、WebGL 平台自洽），8 项打分 + JSON 报告；并新增 `sites` 子命令：通过 CDP 打开 5 个第三方检测站（creepjs / pixelscan / sannysoft / browserleaks-canvas / browserleaks-webrtc），读回站点自身判读并输出红绿项与 `errors`。 | `cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe --lib sites_cli::tests --offline`（本次新增 3 个纯裁决单测）；`tests/sites.rs` 的活体测试 `real_sites_run` 仍 `#[ignore]`，需显式 debug-CDP 与 `WHORL_CDP_PORT` |

**顺带修掉一个真破绽（历史）**：独立探针在真机窗口里抓到 `window.matchMedia` 的描述符是 `enumerable:false`，而原生 Chrome 150 实测是 `enumerable:true`（`RTCPeerConnection` / `AudioContext` 才是 false）。注入层原来用 `defValue` 定义 matchMedia，已改为 `defMethod`，并在 `inject` 加静态断言 `TestMatchMediaIsEnumerableMethod` 钉住（当前对位 `whorl-inject` 测试）。

### 2.2 仍未做（以及为什么）

- **代码签名 / 自动更新源**：无证书；`/updates` 需要外部更新源提供版本与产物，本轮未做。installer 是脚本形态（`win-install.ps1` / `win-uninstall.ps1`），没有 NSIS/MSI 的 exe 安装器。
- **默认值：生产零 CDP + 全平台默认无头**：当前 Rust 生产默认不分配环境调试端口（`runtime.json` 中 `sessions[id].port=0`），不输出 `--remote-debugging-port`；`--debug-cdp` 是显式 opt-in（`whorl open <id> --debug-cdp` 或 `whorl serve --debug-cdp`），用于 `verify`、RPA、窗口排列、Agent 的脚本/填表/截图等 CDP 依赖动作。零 CDP 窗口上这些动作被 `cdp_unavailable` 拒绝（HTTP verify / RPA 运行 / 窗口排列为 `409 cdp_unavailable`；Agent `execute` 的 CDP 依赖动作以 `ok:false` 返回同类拒绝，不拨端口 0）。桌面壳默认同样不追加 `--debug-cdp`，只有显式 `WHORL_DESKTOP_DEBUG_CDP=1` 才开启（`WHORL_DESKTOP_ZERO_CDP=1` 强制关闭）。
- **环境窗口默认无头（Linux 与 Windows 一致）**：Windows 桌面壳不再默认强制 `WHORL_WINDOWS_HEADFUL=1`，也不把无头写进 store；需要窗口时显式设置 `WHORL_WINDOWS_HEADFUL=1` 或传 `--headful-windows`（只走会话级，不污染下次启动）。`whorl open` 默认无头；`--headful` / `WHORL_WINDOWS_HEADFUL=1` 才是 opt-in。这样避免有头路径的 CSS `@media` 泄漏原始分辨率。
- **Windows 有头 CSS 泄漏本身没有被消除**：显式有头时 Windows 原生窗口没有可指定像素尺寸的虚拟显示输出，`--ozone-override-screen-size` 在 Windows 无读取点（`use_ozone` 不含 win，唯一读取在 `headless_screen.cc`）。有头 `POST /windows/{id}/open` 仍携带 `cssLeak`（几何可比时为 `true`，几何未知时为 `"unknown"`）与 `screenConsistency`——**opt-in 有头不是安全档位**，未知也不算安全；默认无头下 `--ozone-override-screen-size` 才生效。
- **Windows 字体 fontconfig 链路无消费者**：Chromium Windows 用 DirectWrite，不读 `FONTCONFIG_FILE`；Rust 启动器在 Windows 跳过并记日志（不谎称成功）；字体伪装由注入层 `document.fonts` patch 承担。跨平台字体列表与真实宿主的差异仍是 `README.md` §七 #29。
- **第三方检测已有修复前后单站快照，但五站全量仍只有修复前读数，且套件依赖 debug-CDP**：2026-12-22 在 `150.0.7871.186` 下归档的两臂全量 JSON 是**修复前**采集 —— whorl `debug-cdp-extension`（无头 + 显式 `--debug-cdp` + 旧注入扩展）[`sites-full-2026-12-22.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/sites-full-2026-12-22.json) 为 **10 绿 / 5 红**；`bare` 裸 vendor 对照 [`sites-bare.json`](app/evidence/detectprobe/150.0.7871.186/bare/sites-bare.json) 为 **11 绿 / 4 红**。首轮全量时两臂 `creepjs.fonts` 都是 `load 13/51` 按旧规则判红；creepjs 的 `lies` / `lied` 在该轮音频修复后的 whorl 报告均转绿（`totalLies=0`、page-level lied flags all false），此前 [`sites-first-full.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/sites-first-full.json) 的 `offlineAudioContext` lied 标记不再出现。首轮时 whorl 相对裸核唯一的状态差异是 `pixelscan.fingerprint`：whorl 为 `RED: Masking detected Fingerprint`（随机 Edge 窗口），bare 为绿；`location` / `proxy` 两臂同红（受出口 IP 与时区影响），`verdict` 为 5 张卡逻辑与。**第二轮（同日，仅单站前后）**：`pixelscan` 随机 Edge 的 [`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-before.json) `total=6 green=2 red=4`、`fingerprint` 红、站点 `durationMs=34728`，随机 Chrome 的 [`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-after.json) `total=6 green=3 red=3`、`fingerprint` 绿 `No masking detected`、站点 `durationMs=8783`；`location`/`proxy`/`verdict` 仍红且与 bare 一致。`creepjs` 字体的 [`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-before.json) `total=6 green=5 red=1`、`fonts` 红 `load 13/51`，[`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-after.json) `total=6 green=6 red=0`、`fonts` 绿且详情为“达到本机裸核 Windows 基线 13/51”（站点原始加载数仍是 `13/51`）。**修复后五站全量尚未重采**，两个全量合计仍是 10/15 与 11/15，不得拼接单站 after。逐项、九个原始 JSON 和根因摘要见 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)；基线只从真实采集读数，不预置分数或补造元数据。生产零 CDP 窗口没有调试端口，不能用作本套件采集对象；`--debug-cdp` 会改变被测面（额外调试端口与旧标记注入路径），所以 **debug 臂结果不能宣称与生产零 CDP 等价**。采集协议与后续应随采的元数据见 [`app/evidence/detectprobe/README.md`](app/evidence/detectprobe/README.md)。`tests/sites.rs` 活体测试仍是 `#[ignore]`，需 `WHORL_CDP_PORT` 指向真实 debug-CDP 窗口。
- **已知修复与残余缺口（HEAD `0f537de` 快照）**：
  - **detach stdio**：`whorl-proc/src/child.rs` 的 `StdInheritGuard` 在 Windows 上 spawn detached 子进程前清调用方 stdin/stdout/stderr 的继承位、spawn 后恢复（不关闭句柄；日志文件自身句柄不受影响），避免 `whorl open --detach` 在管道/子进程捕获下一直不放 EOF；回归见 `whorl-proc/tests/proc.rs` 的 `detached_child_does_not_hold_parent_stdout_pipe`。
  - **OfflineAudioContext 静音缓冲**：`whorl-inject/templates/script.js` 对 `startRendering` 返回的 AudioBuffer 先检测是否有信号，全静音缓冲保持全零；有信号的离线渲染仅微扰非零样本。creepjs 首次全量报告的 `offlineAudioContext` lied 在后续 whorl 报告里消失，见 §四证据与基线总结。
  - **注入就绪握手（SW 为主，要求 `preWebdriver === false`）**：控制模式由扩展后台 `sw.js` 用 `chrome.scripting.executeScript` 在请求帧 MAIN world 读回 `webdriver`/`platform`/`screen` 等值，ISOLATED `bridge.js` 校验 proof（`webdriver === false`、非空 `platform`、正数宽高且与期望值一致），SW 通过本机 `extctl` 带一次性 token 上报；launcher 的 `zero_cdp_ready_decision` 要求 `mainApplied=true` 且 `preWebdriver === false`，loading 超时/缺失同样失败。旧 DOM `CustomEvent` challenge/ack 握手已移除（`HANDSHAKE_JS` 已删）；`script_without_marker` 保留的 `CustomEvent` 仅是幂等闸门。控制 manifest 声明 `permissions: ["scripting"]`、`host_permissions: ["<all_urls>", "http://127.0.0.1/*"]` 和 `background.service_worker: "sw.js"`，仅用于 SW 探针；以 `whorl-inject/src/extinject.rs`、`whorl-launcher/src/open.rs`、`whorl-extctl/src/lib.rs` 及测试为准。
  - **失败关闭与受限页边界**：生产零 CDP 启动由 `extctl` 就绪栅栏 fail-closed；注入控制通道未建立、等待就绪超时、`mainApplied=false`、`preWebdriver` 缺失或非严格 `false` 都返回 `injection_unavailable`，不交出未打补丁的窗口。Chrome 自身的特权/受限页面（`chrome://`、`devtools://`、`chrome-extension://`、Chrome Web Store，以及 PDF viewer/错误页）不在 MV3 content script 的注入范围；whorl 在这些内部表面不承诺页面级伪装，上面的第三方站结果不能外推到受限页。debug-CDP 路径仍用旧 manifest（`write_inject_extension`：无 `sw.js`/`bridge.js`、无 `scripting`/`<all_urls>` 控制权限、带页面可见标记）并保留 CDP 兜底，**不是新 SW 握手路径的验证**。
  - **native kernel patch 尚未落地，只有源计划**：仍是 JS wrapper + vendor 内核参数（见 §3.2 #1 与 `README.md` §七 #32）；设计与工作量评估见 [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md)（约 **31–52 工程师日**，含 vendor 150 实际能力盘点与逐能力 hook 点）。第三轮源包已落地：`native/patches/0001..0006` + [`native/README.md`](native/README.md) + `native/verify-patches.mjs` + `native/VERIFY.md` + [`scripts/build-whorl-kernel.ps1`](scripts/build-whorl-kernel.ps1)。`verify-patches.mjs --tree` 实测 6/6 apply-check 通过（固定上游 150.0.7871.186 文件树）；**只做了文本级 apply 校验，未编译、未编入 vendor 内核、未合入随包浏览器**，随包 `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64` 仍是未打补丁的 monolith。`build-whorl-kernel.ps1 -CheckOnly` 在本机报 `6 PASS, 2 WARN (depot_tools、python3 未装), 0 FAIL`，构建盘需 ≥150 GB 才会真跑。
  - **pixelscan 遮罩（随机窗口已修）与 creepjs 字体（按裸核基线判绿）**：`pixelscan-before.json` 随机 Edge：`fingerprint` 红、单站 2/6、站点 `durationMs=34728`；`pixelscan-after.json` 随机 Chrome：`fingerprint` 绿 `No masking detected`、单站 3/6、站点 `durationMs=8783`。根因：随机 Edge UA 触发 pixelscan 的 `isEdge` + `PDF_PLUGIN` 测试，vendor Chromium PDF viewer OOPIF 嵌入缺口/`<embed>` 挂载不一致使回调卡住，20s watchdog 最终记为 `Masking detected`；bare vendor chrome + CDP UA override 成 Edge 可复现。`0f537de` 的 `whorl-fpgen/src/generate.rs` 把随机生成固定为 Chrome（保留 RNG 消耗），**显式 Edge 覆盖仍走全档位，仍受该已知限制影响**。`location`/`proxy`/`verdict` 是主机出口 IP/时区相关项，before/after 与 bare 同为红。`creepjs-fonts-before.json` 单站 5/6、`fonts` 红 `load 13/51`；`creepjs-fonts-after.json` 单站 6/6、`fonts` 绿，详情“达到本机裸核 Windows 基线 13/51”，站点原始加载数仍 `13/51`（裸 vendor 同样只有本机已安装的 13/51）。`0f537de` 把 `whorl-detectprobe/src/sites.rs` 改为按基线 13/51 判绿（分母 51、加载数组长度等于自报数、不低于 13 才绿）并让 `patch_fonts.js` 对齐候选字体 `check`/`FontFace.load/status/loaded`；这不等于加载成 51/51。字体候选表覆盖见 `README.md` §七 #33（以当前 `whorl-fpgen/src/tables.rs` 与测试为准）。
  - **字体自检误报（2026-12-22 晚已修）**：`0f537de` 为图标字体补充原生 `local()` load 态后，`document.fonts.check()` 对本机已装的 `MS Outlook`、`Segoe Fluent Icons`、`Segoe MDL2 Assets` 答 true（裸 vendor Chromium 同样答 true、`local()` load 成功），但三者没有拉丁字形、拉丁样本测宽保持后备宽度。旧的 `verify` 只把拉丁样本变宽视为可渲染，于是误报 `true但不可渲染 3`，真实环境只有 13/14 硬指标。`whorl-launcher/src/verify.rs` 现把该情形单列为「已安装但无拉丁字形」（不改 `renderable` 的 Latin 定义，仍需 check/load 证据），空壳、名称/计数不一致继续判硬失败；真实内核复验恢复 **14/14 硬指标、fail 0、48 行**，全量 Rust 测试 **981 passed / 0 failed / 12 ignored**。这是自检准确性的修复，不是新字体安装或第三方全绿声明。
  - **代理中心视图过期回调（2026-12-22 晚已修）**：在交付版 `dist/whorl.exe` 启动实测中，管理界面切走代理中心后，旧 `load()` 的错误分支仍向已移除的 `#p-body` 写 `innerHTML`，抛出未捕获 TypeError；单条/批量检测的迟到回填也可能命中已销毁节点。`app/ui/assets/views/proxies.js` 现以视图 generation + `isConnected` 检查保护渲染与检测回调，批量检测忙状态用 `finally` 复位；页面内真实失败仍显示错误并可点重试。无头 Chrome 回归正常列表、离开后的迟到成功/失败、页面内失败与重试均通过。该修复只在静态前端 JS，不改变 `dist/whorl.exe` 的哈希与后端 API。
  - **复测状态**：上述是第二轮**单站** before/after；五站全量在修复后尚未重跑，首轮全量计数不改。归档的 9 份 JSON 无 `.meta.json`，不补造字段。

---

## 三、现有功能 vs 完整指纹浏览器的差距

> 结论：**指纹伪装这一层已相当完整；主要差距在「隔离、信任、规模化」，以及真实第三方基线的持续采集。**

### 3.1 已做（伪装面）

平台/UA/UA-CH/CPU/内存/语言/时区/屏幕/DPR/触控/最大触控点、Canvas（fillText/fillRect/toDataURL/toBlob/getImageData）、WebGL（vendor/renderer/parameters）、Audio、ClientRects、WebRTC IP、WebGPU（adapter info/format）、SpeechSynthesis getVoices、document.fonts.check。每环境独立 profile/seed/代理；**默认 headless + 零 CDP**，显式 `--debug-cdp` 才分配 CDP 端口；注入主机制是扩展（`document_start`，生产零 CDP 为无标记控制模式，含本机 `extctl` 与 SW `chrome.scripting.executeScript` 探针握手；`CustomEvent` 只剩幂等闸门），debug-CDP 路径保留旧版带标记扩展（无 SW/bridge）与 CDP 兜底；`verify` 读回（当前 CLI 为 41 行表，口径见 `README.md` §六）。另有账号池、RPA、代理三模式、工作空间/角色、IMAP 收码、本机 OpenAPI、Agent 8 动作。

### 3.2 真正的差距（按影响从大到小）

| # | 差距 | 说明 |
|---|---|---|
| 1 | **内核层造假仍是 JS 注入，不是 native patch** | 核心手段是扩展 `document_start` 的 JS 注入改 API + vendor 内核 `--fingerprint-*` 参数；debug-CDP 路径另有 `addScriptToEvaluateOnNewDocument` / CDP 兜底。当前注入就绪由扩展背景 `sw.js` 的 `chrome.scripting.executeScript` MAIN-world 探针 + ISOLATED `bridge.js` 校验 + launcher 的 `preWebdriver === false` 硬门组成（源码与测试见 `app/core-rs/crates/whorl-inject/src/extinject.rs`、`whorl-launcher/src/open.rs`、`whorl-extctl/src/lib.rs`）；JS 层仍可能被 toString、`Object.getOwnPropertyDescriptor`、原型链、异常栈、DOM 事件监听列表比对识破（`README.md` §七 #22b/#22c、#32），且受限内部页不承诺伪装。native kernel patch 尚未落地，只有 [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md) 设计计划（估算 31–52 工程师日；截至本次写入未见 `native/README.md` 源包，本机无 Chromium 构建环境）；项目当前仍调用 fingerprint-chromium，未在本仓库内核中合入自己的补丁（§七 #5）。 |
| 2 | **无跨环境指纹相似度控制** | 每个窗口一个随机 seed，**没有**「两环境是否被判成同一人」「指纹碰撞（同 canvas 哈希/同 GPU 组合）」「一批环境共享部分指纹」等策略。商业指纹浏览器（AdsPower/Multilogin/GoLogin）有 fingerprint grouping / profile 继承。 |
| 3 | **第三方检测有修复前后单站证据，但五站全量仍旧、仍有已知红项与覆盖缺口** | `verify` 是自洽比对（期望由 `fpgen` 算、实际由页面读，同源）。独立 Rust `whorl-detectprobe`：自写探针（8 项，不共享注入层代码）+ `sites` 第三方站实跑（creepjs / pixelscan / sannysoft / browserleaks-canvas / browserleaks-webrtc）；`scripts/detectprobe-baseline.ps1` + `app/evidence/detectprobe/README.md` 采集协议。**已归档 2026-12-22 的 `150.0.7871.186` 首轮/修复前两臂全量 JSON**：whorl debug-CDP 臂 **10 绿 / 5 红**、bare **11 绿 / 4 红**；当时 `creepjs.fonts` 两臂均 `load 13/51` 按旧规则红，`pixelscan.fingerprint` whorl 红（随机 Edge）/ bare 绿；creepjs 的 `lies` / `lied` 在首轮音频修复后的 whorl 报告转绿。**第二轮单站**：pixelscan 随机 Edge → 随机 Chrome，`fingerprint` 红转绿，单站 2/6 → 3/6（站点 34728 → 8783 ms）；creepjs 字体单站 5/6 → 6/6，原始加载数仍 `13/51`、按本机裸 Windows 基线判绿。详见 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)。**缺口**：修复后五站全量尚未重采；显式 Edge 仍受 PDF viewer OOPIF 限制；pixelscan `location`/`proxy`/`verdict` 为宿主 IP/时区相关红项；本机字体安装面仍是 13/51（不等于真实 Windows 全量字体一致），候选覆盖以当前 `whorl-fpgen/src/tables.rs` 与测试为准；归档 JSON 无 `.meta.json`；套件依赖显式 debug-CDP（零 CDP 生产窗口无法运行，debug 臂不能声称等价，也不验证新 SW 握手）；站点 `limits` 与超时记入 `errors` 而非通过；纯 CSS 样式表求值、Worker、跨进程 iframe、WebGL2 仍未覆盖。 |
| 4 | **规模化与稳定运维** | Rust `runtime.json` 已有跨进程文件锁，并发多实例的丢更新问题解决。仍缺：任务调度、健康监控、批量环境托管、崩溃自愈；代理池只能手工绑定，无轮换/健康检查/地域自动匹配。 |
| 5 | **账号/业务层配套** | 有账号池、RPA、工作空间角色矩阵，但多用户登录、计费、接码、代理商店、云端同步都不做（§七 #6）；`X-Role` 只是演示头不是真鉴权。 |
| 6 | **浏览器版本维护** | 内核是外部固定版本（150.0.7871.186）。Chromium 每 4 周一个 major，要对齐检测方最新的 UA-CH / 新头 / 新 API 就得跟版本。已新增 Rust 单测/Node 默认值回归 CI（见 §五），但没有自动跟踪内核版本与切换内核的回归链（`whorl kernel list` 只有 1 个版本；§七 #14）。 |
| 7 | **Windows 增量缺口** | 默认已恢复无头（与 Linux 一致）；显式有头仍有 CSS `cssLeak`（`true` / `"unknown"`，未消除）；排列/验收工具已改 Win32；已加安装/卸载脚本与 zip；仍无代码签名/自动更新，字体宿主差异（§七 #29、#33）仍在；Windows CI 只跑静态/纯单测与默认值回归，不启动真实内核，需显式 `--debug-cdp` 的基线采集不进入 CI。 |

### 3.3 建议优先级

1. 内核层 native patch 能力（JS 注入可被 toString/描述符/事件监听识破，是根因；第三轮已有待构建补丁源包 `native/patches/0001..0006`（见 [`native/README.md`](native/README.md)），但**未编译、未构建入 vendor**；随包内核仍是未打补丁的 vendor monolith，见 `README.md` §七 #32）
2. 修复后重新采集两臂五站全量，为后续正式采集补齐 `.meta.json`（内核 exe sha256、flags、网络、revision 等）；pixelscan 随机窗口与 creepjs 字体基线已由单站前后快照佐证，不等于修复后全量通过。保持原始 JSON 按时间归档，不预置或手改分数
3. 浏览器版本自动跟版与回归链（已有基础 CI，但尚未自动跟内核版本）
4. 规模化运维：调度 / 健康监控 / 代理池轮换

---

## 四、复现/验证命令（Windows，Rust 当前入口）

```powershell
# Rust 构建 / 单测（在仓库根；无需整 workspace 才能验证本探针）
cargo build --manifest-path app\core-rs\Cargo.toml --release --bin whorl
cargo build --manifest-path app\core-rs\Cargo.toml --offline -p whorl-detectprobe
cargo test  --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe --lib sites_cli::tests --offline
cargo test  --manifest-path app\core-rs\Cargo.toml -p whorl-launcher --lib runtime --offline

# 内核（当前二进制路径）
.\app\core-rs\target\release\whorl.exe kernel list
.\app\core-rs\target\release\whorl.exe kernel install 150.0.7871.186

# 启动（默认零 CDP、默认无头；需要调试端口/有头时显式 opt-in）
.\start.ps1            # 桌面壳
.\start.ps1 -Mode web  # 服务 + 静态前端
.\start.ps1 -Mode serve
.\stop.ps1

# 显式 debug-CDP：排障/验收/RPA/第三方检测才开，会改变被测面
.\app\core-rs\target\debug\whorl.exe open <窗口id> --debug-cdp --detach
# 或 .\app\core-rs\target\debug\whorl.exe serve --debug-cdp

# 第三方检测站基线采集（脚本先探 http://127.0.0.1:<port>/json/version）
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -KernelVersion 150.0.7871.186 -Window <窗口id>
# 协议与裸核对照见 app\evidence\detectprobe\README.md；不预置分数

# 自写 detectprobe（8 项启发式自评；同样针对显式 CDP 端点）
.\app\core-rs\target\debug\whorl-detectprobe.exe --port <CDP端口> --json
.\app\core-rs\target\debug\whorl-detectprobe.exe sites --port <CDP端口> --json

# Windows 打包 + 安装 / 卸载
.\scripts\build-win.ps1 -Zip                    # cargo release + 组装目录分发版 + 自带指纹内核 + zip
.\scripts\win-install.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl" -Force   # 覆盖旧版先退出 Whorl（可加 -Run）
.\scripts\win-uninstall.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl"
# 产物：dist\whorl-win32-x64\whorl.exe + resources\app\core\bin\whorl.exe（Rust 后端）
#       + resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\（指纹内核，整目录随包）
# -Zip 另出 dist\whorl-win32-x64-0.1.0.zip（含内核，脚本回读校验后打印 sha256）
# 安装后 <安装目录>\resources\vendor\<内核>\chrome.exe 已就位：无需联网下载或手工拷贝内核
# 覆盖安装（-Force）：/MIR 更新 resources\vendor 等全部文件，唯独排除并保留旧 resources\data
# 卸载：win-uninstall.ps1 删除整个安装目录（含 resources\vendor 与 resources\data）及 %APPDATA%\whorl；
#       -KeepData 只保留 %APPDATA%\whorl
# 开发态可用 -SkipKernel 跳过内核复制（不可与 -Zip 同用，win-install.ps1 会拒绝安装）
```

## 五、CI / 回归（GitHub Actions）

工作流为 [`.github/workflows/ci.yml`](.github/workflows/ci.yml)：`push` / `pull_request` 触发，`windows-latest` + `ubuntu-latest` 双平台 job，`timeout-minutes: 45`，`permissions: contents: read`，不使用 secrets。`app/core-rs/rust-toolchain.toml` 声明 `channel = "stable"`、`profile = "minimal"`，工作区 MSRV 为 **1.88**（`Cargo.toml`）；安装稳定工具链后以 `Swatinem/rust-cache@v2` 缓存 cargo 注册表/`app/core-rs/target`，Node 使用 `actions/setup-node@v4` 的 `24`。

| 步骤 | 命令 / 动作 | 性质与边界 |
|---|---|---|
| Checkout | `actions/checkout@v4`，`persist-credentials: false` | 只读仓库内容 |
| Rust 工具链 | `rustup toolchain install stable --profile minimal --no-self-update` + `rustfmt`/`clippy` | 与 `rust-toolchain.toml` 一致；MSRV 1.88 |
| 格式门禁 | `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check` | **硬门禁**，零格式差异 |
| Clippy 门禁 | `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings` | **硬门禁**，零警告 |
| 单测 | `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked` | **真实执行**（Windows + Linux）；不运行 `--ignored` 活体/外网用例 |
| Node 回归 | `node app/desktop/tools/test-cdp-defaults.js` | 纯 Node 零依赖，锁住生产零 CDP 与默认无头 |
| 补丁验证自测 | `node native/verify-patches.mjs --selftest` | 校验 Native 补丁工具链完整性 |
| 开源卫生门禁 | `node scripts/check-repo-hygiene.mjs` | 检查 AGPL-3.0 声明、无跟踪二进制、无泄露演示 IP/本机路径及全量 JS 语法 |
| PowerShell 解析 | PowerShell AST 解析全部 `*.ps1`（`start.ps1`/`stop.ps1`/`scripts/*.ps1`） | Windows job 专属，任何语法错误即失败 |

本地复跑（仓库根，PowerShell 7）：

```powershell
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
node app/desktop/tools/test-cdp-defaults.js
$tokens = $null; $parseErrors = $null
[void][System.Management.Automation.Language.Parser]::ParseFile((Resolve-Path -LiteralPath '.\scripts\detectprobe-baseline.ps1').Path, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count -gt 0) { $parseErrors | ForEach-Object { $_.Message }; throw 'PowerShell parse failed' }
```

CI 的边界：不运行 `test-backend.js`、Electron 端到端、真实内核启动、第三方站活体测试、下载/商店等外网 live 用例或 `--ignored`；这些需要已构建二进制、桌面显示、外网或显式 `--debug-cdp`，且会暴露真实内核调试面或消耗外部配额。CI 绿灯只证明单测、默认值回归与脚本语法通过，**不是第三方检测基线**。
