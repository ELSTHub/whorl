# Whorl 演进路线图与内核选型（ROADMAP）

> 本文档是 Whorl 开源后的统一演进路线图，汇总：**产品定位、内核选型、已完成的基线改造、未实现能力清单与分阶段里程碑**。
> 当前代码基线：Rust **20-crate** 工作区（`app/core-rs`，**62 路由**）+ React 19 + Vite 前端（`app/ui`）+ **Tauri v2** 桌面壳（`app/desktop-tauri`）+ 默认原生内核 **`aliasmode-chromium 159.0.8154.34`**，协议 `AGPL-3.0-only`。
> 精简前完整版（19 crates / 99 路由 / 15 视图 / 旧 Electron 壳 / `native/` C++ 补丁源包与自编译脚本）已归档至 **`origin/archive/full-v1`**。当前工程状态与未闭合项另见 [`STATUS.md`](../STATUS.md)。
> 同类开源架构调研与后续开发参考要点见 [`docs/fury-design-notes.md`](fury-design-notes.md)（基于 `furyteamtop/fury-antidetect-browser` 的安全边界、指纹克制原则、8 上下文验证门禁与 MCP 设计取舍）。

---

## 一、产品定位：本地优先的个人指纹浏览器工作台 + 可演进 Agent 扩展

Whorl 定位为**本地优先的个人指纹浏览器工作台**，通过**同一套单机 Rust 后端 + `aliasmode-chromium` 原生 C++ 指纹内核**同时覆盖个人隐私日常（支持在窗口内手动安装 Chrome Web Store 扩展）与多账号防关联隔离，并在此基础上按需扩展 Agent / Crawler 自动化能力：

| 方向 | 当前状态 | 默认形态 | 指纹与渲染策略 | 控制面策略 | 典型用途 |
|---|---|---|---|---|---|
| **个人隐私日常 + 多账号防关联（统一原生指纹内核）** | **已落地（唯一主力模式）** | Windows / macOS 桌面 UI 默认有头（`Settings.headless = false`），支持逐窗口 `headless` 覆盖跟随全局；CLI `whorl open`（需 `--headful`）、`autoOpen`、Linux 无 `DISPLAY` 环境默认无头 | `aliasmode-chromium 159.0.8154.34` 原生 C++ 指纹参数 + IP/时区/语言对齐 + 持久独立 Profile；仅 `--load-extension`，可在窗口内从 Chrome Web Store 手动安装扩展 | 默认**零 CDP**（`whorl-extctl` 握手控制面） | 个人隐私日常分身（独立代理与 Profile）、社媒养号、跨境运营、多账号防关联隔离 |
| **Agent 浏览器工具** | 已提供单内核会话池与 MCP 工具，双内核仍在规划 | 会话支持无头运行、临时 Profile 和有头人工接管 | 使用现有内核与代理配置 | **零 CDP `extctl` 控制面** + **MCP Server** | AI Agent 浏览器操作、页面快照与人机接管 |

---

## 二、内核选型策略

### 1. 主力策略：零自编多平台预编译内核 + `KernelFlavor` 能力声明层

- **策略调整（2026-12-23 实测确认）**：原计划“基于官方 Chromium 稳定 tag 自建 monolithic 内核并每季度 rebase”维护与编译成本过高（纯自用/开源协作场景回报低），且实测证实旧 `adryfish/fingerprint-chromium 150.0.7871.186` 存在严重已知缺陷（**无头与有头均复现 canvas 读回 12 s 超时挂起**，上游 issue `#104` / `#112` / `#114` / `#115` 均未关闭，**无 macOS 包**，150 补丁源码未公开）。主线已切换为**免自编、可审计的公开预编译多平台内核 + `KernelFlavor` 能力声明层**。
- **当前主力内核：`aliasmode/aliasmode-chromium`（`v159.0.8154.34-aliasmode.1`，GPL-3.0，基于 `heretic-tech/apostate` 157 补丁）**
  - **四平台预编译齐全**：`windows-x64`（`.zip`）、`macos-arm64`（`.zip`，ad-hoc 签名）、`macos-x64`（`.zip`，ad-hoc 签名）、`linux-x64`（`.tar.zst`），SHA256 与入口已内置在 `whorl-kernel/src/manifest.rs`。
  - **2026-12-23 Windows x64 实测对比（vs `adryfish 150`）**：
    - Canvas `getImageData` / `toDataURL` / `toBlob`：60–66 ms 无卡死/崩溃，子矩形读回差异 `subRectDiffs = 0`（`adryfish 150` 无头与有头均 12 s 超时）；
    - WebGL `readPixels`（32×32 RGBA）：6–11 ms 稳定无崩溃，Worker 与主线程 GPU / UA-CH / 语言 / 时区全部一致（`workerAgree = true`、`iframeAgree = true`）；
    - Windows **有头** `--fingerprint-screen-width=1366 --fingerprint-screen-height=768`：`screen`（`1366×768`、`availHeight: 720`）、`outerW/H` 与 `matchMedia(device-width/height)` 原生一致，消除单屏下 Windows 有头 `cssLeak`；
    - 开启 opt-in `--fingerprint-noise` 后，同种子跨启动哈希完全一致（Canvas `985ec3c6` / WebGL `9d61935c` / Audio44 `9f3d0814` / Audio48 `eb50a68e` / Arial `360.707`），不同种子显著区分且 `subRectDiffs = 0`；
    - UA-CH 默认输出真实 `Google Chrome 159` + `159.0.8154.34`；`--fingerprint-webrtc-udp` 支持 `block`（0 个 ICE candidate）与 `direct`（强制直连真实地址），**省略时即 `automatic`**（直连返回正常 mDNS/srflx 候选；SOCKS5 代理返回经代理候选；HTTP 代理不能中继 UDP 时返回 0 候选）。Windows 上 H.264 / AAC / HEVC / VP9 / AV1 的 `canPlayType` 与 `MSE` 均为 `probably` / `true`（Linux 编解码能力待单独实测）。
    - **WebRTC 三策略映射（2026-12-24 CDP 实测落地）**：`webRtcProxy` → 省略 flag（内核 `automatic` 按代理能力决定候选，避免旧实现恒下发 `block` 导致检测站报 `No WebRTC candidates reported`）；`webRtcDisabled` → `block` + UDP 守卫（0 候选）；`webRtcReal` → 直连省略、走代理时回落 `block`。
    - **语言参数契约**：`--fingerprint-locale` 必须传逗号分隔列表（如 `ja-JP,ja`、`en-US,en`），单传 `ja-JP` 会被内核裁成 `navigator.language="ja"`；传列表后 `navigator.language` 与 `navigator.languages` 精确对应 region tag。
    - **屏幕预设与出口跟随**：支持窗口级 `screenPreset`（`1920x1080` / `1536x864`@1.25 / `2560x1440` / `3840x2160`）经 `--fingerprint-screen-width/height` + `--force-device-scale-factor` 固定屏幕几何；窗口未手工锁定语言/时区时，启动前按真实出口 IP 探测自动对齐（直连与绑定代理均支持），逐窗口 `headless` 覆盖全局显示模式。
  - **已知约束与接入注意事项**：
    - **禁止跨 OS 伪装**：Windows 宿主机传 `--fingerprint-platform=macos` 触发 `GPU process launch failed: error_code=63`；Windows / Linux 宿主用 Windows persona，macOS 宿主用 macOS persona；
    - `--fingerprint-noise` 仅按参数**存在性**生效（传 `=false` 仍会开启），默认关闭，仅在 `WHORL_KERNEL_NOISE=1` 时输出；
    - Windows 多屏环境下有头 `screen.isExtended` 会反映宿主机多屏（实测为 `true`）；Windows 多屏 `--force-device-scale-factor` 存在已知菜单偏移（上游 issue `#12`）；
    - macOS 包为 ad-hoc 签名（安装后自动 best-effort `xattr -cr`），存在 Widevine EME 差异（上游 issue `#13`）及 `iphey` 字体过滤已知局限；
    - Linux 归档格式为 **`.tar.zst`**，解压依赖系统 `tar --zstd -xf`。
- **扩展安装体验**：启动只通过 `--load-extension` 加载握手扩展与用户绑定扩展，不再用白名单参数限制其它扩展，用户可直接在窗口内从 Chrome Web Store 手动安装扩展。
- **自研补丁源包（冻结归档，移出主线）**：原 `native/patches/0001..0006` 与自编译脚本仅作为历史档案保存在 `origin/archive/full-v1`，不再随 `main` 分发，也不作为任何阶段的前置依赖。

### 2. 已清理的旧兼容层

- 旧 `adryfish/fingerprint-chromium 150` 内核风味（`KernelFlavor::Adryfish`）、`core/compat` 参数双层、`whorl open --compat`、旧 monkey-patch JS 模板与 `whorl inject` 子命令、CDP 暂停点脚本注入器，以及后续移除的宿主机系统浏览器 `Stock` 内核分支均已删除；`KernelFlavor` 当前仅保留 `AliasModeChromium`（配极薄零 CDP native 握手扩展，预留未来 `Camoucat` 扩展）。Linux 字体侧保留 `whorl-inject` 的 fontconfig `fcshield`。

### 3. AI 与爬虫第二引擎（规划）：`daijro/camoucat`（原 Camoufox，MPL-2.0）
- 面向 **Linux（`x86_64` 与 `arm64`）/ macOS（`arm64` 与 `x86_64`）** 的 AI Agent 与硬反爬爬虫站点（截至 `2026-12-23` 最新 `v159.0-beta.52`，附全 6 平台预编译包、`manifest.json` 与 `fonts-bundle-v2.tar.xz`），未来通过统一的 `KernelFlavor` / Launcher adapter 按环境选型接入（同生态也可关注 `aliasmode/aliasmode-firefox`）。

---

## 三、已完成的基线清理与平台改造

以下能力已在当前 `main` 基线落地，并由 CI 硬门禁锁住回归：

1. **开源合规与仓库卫生**：统一 `AGPL-3.0-only` 协议声明；移除随库跟踪的发布二进制（改走 GitHub Releases）；示例代理统一使用 RFC 5737 / RFC 2606 保留地址；清理早期 Node PoC（`nodeenv/`）、手写探针（`app/probe3`、`app/probe4`）、Linux 容器调试脚本与过期规划文档。
2. **个人精简基线（19 → 17 crates，99 → 62 路由，15 → 8 视图）**：移除 `whorl-mail`、`whorl-rpa`、Electron 壳及非核心视图；桌面壳收敛为单一 Tauri v2 极薄壳 `app/desktop-tauri`，废弃过渡期手工打包脚本，统一由 `.github/workflows/release.yml` 按 `v*.*.*` tag 产出 Windows / Linux CLI 瘦包与 Tauri v2 安装包（macOS `.dmg` / `.app.tar.gz` 打包已移除）。
3. **存储与进程并发安全**：
   - `whorl-store` 具备 `<home>/main-store.json.lock` 跨进程排它文件锁（Windows `LockFileEx` / Unix `flock`）与 AES-256-GCM + DPAPI / `0600` 密钥保护；
   - `whorl-proc` 暴露 `primary_display_geometry()`（Windows `EnumDisplaySettingsW`）与 `StdInheritGuard`，`whorl-launcher` 具备 `runtime.json` 跨进程锁。
4. **前端一致性与零假成功**：
   - `app/ui` 已迁移至 React 19 + TypeScript + Vite + Tailwind + TanStack Query（原 8 视图原生 ESM 已收敛为 3 个开放页面：窗口管理、窗口配置工作台、系统设置，其余未开放 hash 路由静默回落窗口管理），通过 `src/lib/host.ts` 统一桥接 Tauri v2 IPC 与纯浏览器 HTTP 模式，首次启动内核引导为 `KernelOnboardingModal.tsx`；
   - 后端返回明确 HTTP 4xx/5xx（如零 CDP 下的 `409 cdp_unavailable`）时不误降级 mock；异步查询统一由 TanStack Query 管理缓存与失效；本地 API 文档可由后端 `/openapi.json` 生成。
5. **单一内核参数翻译与验证链路**：
   - `KernelFlavor` 当前仅保留 `AliasModeChromium`（旧 `Adryfish`、`Stock` 分支与 JS 注入兼容层均已移除，预留未来 `Camoucat` 扩展），支持 `.tar.zst` 解压与 macOS `.app` 发现及 `xattr -cr`；内置清单默认指向 `aliasmode-chromium 159.0.8154.34`；
   - 移除窗口环境档位字段与 UI 档位切换，统一走原生 C++ 指纹内核；扩展加载仅保留 `--load-extension`，支持窗口内从 Chrome Web Store 手动安装扩展；
   - `whorl verify` 基于内核 `--fingerprint-explain`（`NativePersona`）读回比对。加入本机上下文和行为门禁后，Windows 隔离环境实测 `12/12` 项硬指标通过。
6. **自动更新签名与 CI 门禁**：
   - Tauri Updater minisign 密钥对已配置：`tauri.bundle.conf.json` 写入公钥与官方 `latest.json` 端点，Repository Variable `WHORL_UPDATER_PUBKEY` 与 Secrets `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 已就位，tag 发版自动签名更新包并生成带签名的 `latest.json`；桌面壳已实现手动「检查更新 → 下载并更新」（`install_update` IPC + 进度事件）与「自动更新桌面客户端」开关（`shell-config.json` 的 `autoUpdate` 开启时，正式包启动 5 秒后自动检查、下载、验签、停后端并安装重启；Windows NSIS 安装前显式停止 sidecar 防文件占用）。开发模式（`tauri::is_dev()`）永不自动安装更新，且版本号位置只显示「开发模式」；正式包版本号取 `app.package_info().version`（对应 `tauri.ci.conf.json` 注入的 tag 版本）；
   - CI（`.github/workflows/ci.yml`）覆盖 Windows / Linux（必过）与 macOS（PR / tag / 手动，`continue-on-error: true`）上的 `cargo fmt --check`、`cargo clippy -D warnings`、全量单测、PowerShell AST 校验与开源卫生门禁；另有 `.github/workflows/fingerprint-verify.yml` 执行 L1/L2 指纹验证。

---

## 四、未实现功能与分阶段开发计划

### 阶段 1：统一内核体验收尾与跨平台验证闭环（进行中）
- [ ] **Profile 增强与 Agent 扩展前置准备**：补齐 Profile 定期自动快照备份、Chrome 书签导入（如产品确认需要），为后续 Agent 自动化控制面演进打基础。
- [ ] **跨平台与检测基线闭环**：
  - 在 Linux（含编解码/Canvas/无头 Xvfb）与 macOS（`arm64` 实机、WKWebView、ad-hoc 签名与 Widevine 边界）实机验收 `aliasmode-chromium 159`；
  - 完成生产零 CDP 有头 + 真代理出口对齐下的人工复核（L3）与五站基线持续 Diff（见 [`docs/VERIFICATION.md`](VERIFICATION.md)）；
  - **已实现** `whorl verify` / `detectprobe` 共用的 8 上下文门禁、缺失及不一致的反向对照，以及 Canvas PNG 往返和 Web Audio 静音检查；
  - **已实现** `whorl persona capture` 导出本机 Chrome 基线与 `whorl create --persona` 的同系统 CPU、内存上限校验。持续精简与内核原生能力重叠的 JS 包装；
  - 清理或接线 `webGlRandomSwitch` / `fingerprintNoise` 等未消费字段。

### 阶段 2：AI Agent 与爬虫能力增强（持续）
- [x] **原生 MCP Server（`whorl mcp`）**：支持 `stdio` 与 `Streamable HTTP`、工具与资源、输出及错误的凭据脱敏。`browser_open` 与 `browser_handover_human` 均支持 `noActivate`。工具覆盖范围见 [MCP 文档](MCP.md)。
- [x] **零 CDP 扩展控制面（`whorl-extctl`）**：原生 MCP 可以通过扩展控制通道调用导航、DOM / A11y 快照、点击、输入和截图。
- [ ] **双引擎爬虫池化与代理调度**：
  - 支持 `ephemeral` 临时会话、预热池、并发上限与 OOM/崩溃自愈；
  - 面向 Linux / macOS 的硬反爬任务评估接入 `daijro/camoucat`（Firefox）第二引擎；
  - 代理池定时健康巡检、按地域自动匹配、风控状态码自动轮换；
  - 落实 `ipLocationPauseSwitch` 的真实阻断/暂停语义。
- [x] **人机协同接管（Human-in-the-Loop）**：`browser_handover_human` 和 `browser_handover_resume` 使用同一 Profile 在有头和无头之间切换，并恢复标签页。接管默认将窗口置前，可通过 `noActivate` 请求最小化启动。

### 阶段 3：可选自编译 Native Chromium 补丁（已冻结 / 移出主线）
- 原 `native/` 补丁源包、自编译计划文档与构建脚本均已从 `main` 移除，完整保存在 `origin/archive/full-v1` 供离线考古。
- 当前继续采用官方预编译 AliasMode Chromium。部分媒体设备限制、动态自定义电池事件和 WebGPU 逐项限制记录在[内核实测边界](VERIFICATION.md#aliasmode-159-预编译内核的三项边界)。后续以官方预编译版本的实测结果决定是否接入。
- 仅当 `aliasmode-chromium` 停更或出现公开预编译无法绕开的定制需求时，才在独立 fork 中重新评估自编译；设计原则参考 [`docs/fury-design-notes.md`](fury-design-notes.md)（一补丁一向量、匿名 fd + 只读共享内存传参、`os_crypt` 密钥独立隔离、只缩不扩等），不作为当前仓库路线图承诺。

### 阶段 4：分发成熟化与代码健康（持续）
- [ ] 拆分 `whorl-launcher/src/{open.rs,verify.rs}` 与 `whorl-server/src/routes_misc.rs` 等超大单文件。
- [x] 补齐 `release.yml` 的 `offline_bundle: true` 对 `.tar.zst` Linux 内核归档的解压支持（覆盖 Windows / Linux）。
- [x] 桌面壳通过 **Unix Socket / Windows Named Pipe** 访问本地 Rust 后端。同一后端的回环 API 可显式开启。需要独立 HTTP API 或托管 Web UI 时使用 `whorl serve`。
- [x] 窗口配置与所选浏览数据可手动导出为口令加密的 `.whorl` 文件并在另一台机器上导入。桌面版在本机后端完成加密和解密。
- [ ] 跨环境指纹相似度/防碰撞策略与模板继承。
- [ ] 按需配置 OS 级 Windows Authenticode 与 Apple 代码签名 / 公证（Tauri Updater minisign 自动更新签名已配置），并完成三端安装包实机升级链路验收（`latest.json` → 下载 → 验签 → 安装）。
