# Whorl

[![License: AGPL-3.0-only](https://img.shields.io/badge/License-AGPL--3.0--only-blue.svg)](LICENSE)

**开源、本地优先（Local-First）的个人指纹浏览器工作台（Windows + macOS，兼顾 Linux）。**

Whorl 采用 **纯 Rust 单二进制后端（20-crate Cargo workspace） + React 19 / TypeScript / Vite 前端控制台 + Tauri v2 极薄原生桌面壳** 架构。环境配置和代理凭据存入本地加密库，浏览器 Profile 由本机内核保存。Whorl 无自有云端和遥测上报。

> 精简前完整版（19 crates / 15 视图 / Electron 壳 / `native/` C++ 补丁源包）已归档保留在 Git 分支 **`origin/archive/full-v1`**。

当前统一基于 **`aliasmode/aliasmode-chromium 159.0.8154.34`** 原生 C++ 指纹内核运行，以同一内核覆盖**个人隐私日常**（独立 Profile 与代理隔离，支持在窗口内手动安装 Chrome Web Store 扩展）与**多账号防关联隔离**，具备确定性种子派生指纹、设备/网络/时区/语言四线自洽、生产默认**零 CDP** 与 fail-closed `native` 握手校验。后续演进方向为 **Agent / Crawler 自动化**（零 CDP `extctl` 控制面 + MCP Server）。

---

## 核心架构与能力

```text
Tauri v2 极薄桌面壳 (app/desktop-tauri, Sidecar 模式)  /  任意现代浏览器
          │
          ▼
React 19 + Vite 控制台 (app/ui, src/ 下特性模块 + Tauri sidecar / HTTP 统一接口)
          │ 桌面版：用户专属命名管道 / Unix Socket；独立模式：回环 HTTP
          ▼
Rust 核心服务 (app/core-rs, 20 crates, 62 路由 / 47 OpenAPI paths)
  ├── whorl-store        AES-256-GCM 加密存储 + DPAPI/0600 + 跨进程文件锁 + 便携模式
  ├── whorl-fpgen        splitmix64 确定性指纹派生 + 一致性校验 (whorl-consistency)
  ├── whorl-kernel       KernelFlavor（AliasModeChromium 主线 + MiniBlink 兼容）+ 参数翻译 + 4 平台清单 (.zip / .tar.zst / .app)
  ├── whorl-miniblink    MiniBlink 132 宿主（仅 Windows：加载 mb132_x64.dll、驱动原生窗口与文档就绪后引导脚本）
  ├── whorl-pool         零 CDP 爬虫会话池：并发租约、代理健康调度、临时 profile 清理
  ├── whorl-mcp          原生 MCP Server（stdio / Streamable HTTP）：Agent 控制面 18 工具 + AI 指纹参数定义 14 工具
  ├── whorl-proc         跨平台进程/端口归属 (Win32/Linux/macOS libproc) + OS 原生窗口枚举/排布
  ├── whorl-launcher     进程监管 + 零 CDP 控制面 (whorl-extctl) + explain 驱动 verify
  ├── whorl-inject       极薄 native 零 CDP 握手扩展 + Linux fontconfig 字体屏蔽 (fcshield)
  └── whorl-net / extmgr / proxybridge / detectprobe  代理三模式、扩展管理、转发、检测探针
          │
          ▼
aliasmode-chromium 159.0.8154.34 (原生 C++ 指纹内核, 默认零 CDP, Windows/macOS 桌面 UI 默认有头)
```

### 已落地核心能力

- **Rust 20-Crate 后端（`app/core-rs`）**：MSRV 1.88（edition 2024），单二进制 `whorl` 同时提供 CLI 与本机 HTTP 服务（**62 条路由**，`/openapi.json` 覆盖 **47 条路径**），支持独立托管静态前端（`--ui app/ui/dist`）与精确 CORS 白名单（`--allow-origin` / `WHORL_ALLOW_ORIGINS`）。
- **原生 MCP Server（`whorl mcp`）**：同一服务同时提供 **18 个 Agent 控制面工具**（零 CDP 控制扩展：`browser_open/navigate/snapshot/click/type/screenshot/cookies`、`proxy_rotate`、`browser_handover_human/resume` 等）与 **14 个指纹参数定义工具**（`get_capabilities`、`preview_fingerprint`、`create_window`、`update_window`、`open_window`、`verify_window` 等），支持 stdio 与独立 Streamable HTTP 双传输，凭据统一脱敏，无需先起 `whorl serve`。详见 [`docs/MCP.md`](docs/MCP.md)。
- **React 19 前端控制台（`app/ui`）**：React 19 + TypeScript + Tailwind CSS + Radix UI + Vite + TanStack Query（构建产物为 `app/ui/dist` 纯静态文件，无外链 CDN），当前开放 3 个页面：窗口管理（列表/启停/验证/一键对齐出口）、窗口配置工作台（新建与编辑，含显示模式、WebRTC 策略、屏幕档位、语言跟随出口与指纹参数）和系统设置（含内核下载校验与客户端更新）；未开放的代理中心、网络设置等页面入口暂不显示（访问对应 hash 会重定向回窗口管理），代理绑定、扩展绑定与窗口内安装 Chrome Web Store 扩展均在窗口表单内完成。所有窗口统一运行原生 C++ 指纹内核。窗口表单支持精简屏幕档位（`1920×1080`、`1536×864`、`2560×1440`、`3840×2160`）逐窗口选择并落盘 `screenPreset`。
- **出口 IP / 时区 / 语言对齐与启动前自动跟随**：窗口表单「语言设置」默认**自动跟随网络出口**，时区默认「自动跟随代理出口」。每次启动窗口（`POST /windows/{id}/open`）前，若时区或语言未手工锁定（`timezoneManual` / `languageManual` 为 false），后端会先做一次短超时出口 IP 探测（绑代理走绑定代理，直连/未绑代理走直连），按探测到的 IANA 时区与语言真值表写入窗口并下发 `--fingerprint-timezone` 与 `--fingerprint-locale`（例如日本出口 `Asia/Tokyo` + `ja-JP`、土耳其出口 `Europe/Istanbul` + `tr-TR`）；探测失败保留窗口原声明值，不阻断启动。手工锁定的时区或语言不会被覆盖。保存时对齐与列表「校验/对齐出口」（`POST /windows/{id}/risk-check`，支持 `force` / `align` / `overrideManual`）继续可用。归属地防泄漏闸门 `ipLocationPauseSwitch` 保持独立 fail-closed 语义。
- **定位自动跟随代理出口**：默认 `location=autoIpMatch` 时，仅在绑定代理且出口 IP 探测返回有效经纬度时，当次启动下发 `--fingerprint-geolocation` 为出口坐标；直连、探测失败或响应无坐标时不注入定位参数，避免暴露本机真实坐标或出现坐标与代理地区冲突。手工 `location=manualLocation` 使用 `latitude/longitude`；显式 `geolocationOverride`（CLI `--geolocation`）优先级最高。自动坐标只用于当次启动参数，不写回窗口存储；网站仍需用户授予定位权限才能读取；权限策略由 `locationAssable` 决定（`ask` 默认询问、`allow` 直接授予、`deny` 直接拒绝），启动前写入 `Default/Preferences` 的 `profile.default_content_setting_values.geolocation`；`ask` 模式保留用户已有的按站点定位例外，`allow` / `deny` 模式清空例外以遵循窗口全局规则。
- **禁止切换代理与指纹（默认开启）**：系统设置「常规偏好」提供「禁止切换代理与指纹」开关（`settings.lockProxyFingerprint`，缺省视为 `true`），开启时窗口表单、HTTP API 与 MCP 工具均禁止切换已有窗口的代理（`PUT /windows/{id}` 除非前端临时解锁携带 `allowProxyChange: true`；MCP `browser_open` 覆盖 `proxyId`）、改指纹参数（含 MCP `update_window` 改指纹）或重置指纹（`POST /windows/{id}/regenerate`），也禁止 `proxy_rotate` 轮换代理、修改或删除被窗口引用的代理节点（`PUT/DELETE /proxies/{id}`）、修改全局网络出口模式/中转（`PUT /network`）及设置页更新代理；违规请求返回 `409`（错误码 `proxy_fingerprint_locked`）。按出口对齐时区与语言（`risk-check` 对齐、一键对齐与启动自动跟随，窗口内手工时区/语言输入框在锁定时禁用）不受影响；窗口表单可单独「解锁本窗口代理」（二次确认，仅放行本次保存的 `proxyId`，不改全局开关），也可直接切换 `hostGpu` / `hideMediaDevices`（前端二次确认，后端单独放行这两项及开启隐藏媒体设备联动的关闭 `fingerprintNoise`、清空 `screenPreset`，保存后重开窗口生效）。关闭全局开关需二次确认；新建窗口仍可配置初始代理与指纹，创建后自动纳入保护。
- **窗口表单内核能力开关**：窗口表单「高级选项 → 内核能力」（仅非 MiniBlink 窗口显示，默认折叠）提供「隐藏媒体设备」（`hideMediaDevices`）与「使用宿主 GPU」（`hostGpu`），新建窗口默认关闭，每次开启均需单独确认风险；开启「隐藏媒体设备」会提示使用本机显卡，并在保存时联动关闭 `fingerprintNoise`、清空 `screenPreset`。
- **Tauri v2 极薄原生桌面壳（`app/desktop-tauri`）**：独立 Rust 工程，负责 Sidecar 守护、系统托盘、单实例锁、次级控制窗与 Updater 自动更新；[`.github/workflows/release.yml`](.github/workflows/release.yml) 支持按 **`v*.*.*` tag**（当前约定 `v0.0.0-YYYYMMDD.<7位短hash>`）自动构建 Windows NSIS `.exe` / `portable.zip`、macOS `aarch64.dmg` / `x64.dmg`、Linux `AppImage` / `.deb` 与 `latest.json` / `SHA256SUMS.txt`。构建拆为 `build-windows` / `build-linux` / `build-macos` 独立 job，其中 `build-macos` 用矩阵拆成 arm64（`macos-15` 原生 ARM）与 x64（`macos-15-intel` 原生 Intel）两个并行 job（各自一次编译 CLI 复用为 sidecar），各平台互不阻塞；`workflow_dispatch` 支持 `platforms`（`all` / `windows,linux` / `windows` / `linux` / `macos`）按平台筛选与补发，`publish` 在缺少部分平台时仍发布已产出平台（`notes` 与 Step Summary 标注缺失与补发方式），并在同名 Release 已存在时合并旧 `latest.json` 平台条目与 `SHA256SUMS.txt`（补发示例：`platforms=macos`、原 `tag`、`dry_run=false`）。
- **预编译多平台内核（`aliasmode-chromium 159.0.8154.34`）**：四平台清单（`windows-x64` / `linux-x64` `.tar.zst` / `macos-arm64` / `macos-x64`）与 SHA256 已内置，安装 macOS `.app` 后自动执行 best-effort `xattr -cr`；`whorl verify` 基于内核真实 `--fingerprint-explain` 输出解析 `NativePersona` 并比对硬指标；`--fingerprint-noise` 默认关闭，仅在 `WHORL_KERNEL_NOISE=1` 时以裸参数输出。
- **本机 Persona 与离线验证**：`whorl persona capture` 导出本机 Chrome 基线，`whorl create --persona` 用它约束 CPU 和内存。`whorl verify` 和 `whorl detectprobe` 都检查 8 种执行上下文、反向对照、Canvas PNG 往返和 Web Audio 静音。命令见 [验证指南](docs/VERIFICATION.md)。
- **MiniBlink 132 兼容内核（仅 Windows x64，可选第二内核）**：`KernelFlavor::MiniBlink` + `whorl-miniblink` 宿主（`whorl` 内置隐藏子命令 `__miniblink-host`）加载 `mb132_x64.dll`，原生设置 UA、注入文档就绪后的确定性引导脚本并通过控制台通道回读确认；窗口表单「内核类型」、`whorl create --core-type miniblink` 与 `WHORL_MINIBLINK_DLL` 均可用。**边界**：无 CDP（`verify`/截图/RPA 明确不可用）、无 Chrome 扩展、非原生 persona；仅适合兼容/回退，详见 [`SETUP.md`](SETUP.md) 第三节。
- **代理与扩展管理**：支持 `direct` / `system` / `relay` 三模式（无预置节点或硬编码凭据）、本地 zip/crx 扩展绑定，以及窗口内从 Chrome Web Store 手动安装扩展（启动仅传 `--load-extension`）。
- **WebRTC 三策略（内核原生参数，无 JS monkey-patch）**：`webRtcProxy`（按代理出口，默认）省略 `--fingerprint-webrtc-udp` 与 UDP 阻断守卫，交由 `aliasmode-chromium` 原生 `automatic` 决策：直连时产出正常 mDNS/srflx 候选，SOCKS5 代理时产出经代理的候选，HTTP 代理无法中继 UDP 时返回 0 候选；`webRtcDisabled`（禁用候选）恒下发 `--fingerprint-webrtc-udp=block` 并禁非代理 UDP，页面可正常打开但收集不到任何 ICE 候选；`webRtcReal`（真实网络）在直连时不加任何限制，若走了代理则自动回落 `block` 防止真实 IP 泄漏。
- **有头 / 无头口径与逐窗口覆盖**：全局默认 `Settings.headless = false`（有头）。手动启动窗口 `POST /windows/{id}/open` 的优先级为：请求体 `display` 非空 → 环境变量 `WHORL_WINDOWS_HEADFUL`（`1` 有头 / `0` 无头）→ 窗口级 `headless`（`true` 无头 / `false` 有头，`null` 或缺省为跟随全局，对应窗口表单「显示模式」下拉框）→ 全局 `Settings.headless`。CLI `whorl open`（需 `--headful`）、`autoOpen` 后台自动打开及 Linux 无 `DISPLAY` 环境仍默认或回落无头。

---

## 快速开始

### 方式一：直接下载桌面安装包（推荐）

在 GitHub Releases 选择最新 tag（如 `v0.0.0-20261223.58719c8`）下载对应平台安装包：

- Windows：`Whorl_<ver>_x64-setup.exe`（未签名包 SmartScreen 点「仍要运行」）
- macOS：`Whorl_<ver>_aarch64.dmg` 或 `x64.dmg`（未签名包首次打开执行 `xattr -cr /Applications/Whorl.app`）
- Linux：`Whorl_<ver>_amd64.AppImage` 或 `.deb`

### 方式二：源码编译启动

环境要求：Rust `stable`（MSRV **1.88+**，`edition = 2024`）、Node.js **24+**（卫生门禁脚本）、PowerShell 7（Windows 脚本）。

#### Windows (PowerShell 7)

```powershell
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl
.\app\core-rs\target\release\whorl.exe kernel install 159.0.8154.34
.\start.ps1 -Mode web
.\stop.ps1
```

#### Linux / macOS

```bash
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
./app/core-rs/target/release/whorl kernel install 159.0.8154.34
./start.sh --web
./stop.sh
```

### 桌面端源码联调（标准 `tauri dev`，支持 HMR）

```powershell
cargo build --manifest-path app/core-rs/Cargo.toml --release --bin whorl
npm install --prefix app/desktop-tauri
npm install --prefix app/ui
npm run dev --prefix app/desktop-tauri
```

`tauri dev` 自动拉起 Vite（`localhost:5173`）与 Tauri 桌面壳，修改 `app/ui/src` 实时热更新到桌面窗口，修改 `src-tauri` Rust 代码自动重编重启。开发模式下标题栏与「设置 → 内核与更新」只显示「开发模式」（不显示版本号），后端 `/health` 的版本号不参与展示。正式安装包版本号由 release tag 注入（如 `v0.0.1-20261224.631476d`），并可在「设置 → 内核与更新」开启「自动更新桌面客户端」（启动自动下载安装 GitHub Release 新版本）或手动「下载并更新」。注意：修改了后端 `whorl` 后需重编 `release/whorl.exe`（壳优先加载 `app/core-rs/target/release/whorl.exe`）才会对桌面窗口生效。

### CLI 与 HTTP API 首次体验

```bash
whorl check
whorl create --name demo-win --os windows
whorl fingerprint 1
whorl open 1 --detach
whorl close 1
whorl verify 1
```

启动本机 HTTP API：

```bash
npm --prefix app/ui run build
whorl serve --port 52800 --ui app/ui/dist
API_KEY=$(whorl apikey)
curl http://127.0.0.1:52800/health
curl -H "Authorization: Bearer $API_KEY" http://127.0.0.1:52800/windows
```

---

## 安全与隐私模型

- **纯本地、零遥测**：桌面壳通过当前用户的 Windows 命名管道或 Unix Socket 访问本机后端。需要外部客户端连接桌面会话时，可在启动桌面前设置 `WHORL_DESKTOP_HTTP_ADDR=127.0.0.1:52800`，在同一个后端启用回环 API。独立运行 `whorl serve` 也默认监听该地址。Whorl 无自有云端，不上报数据。
- **接口鉴权与脱敏**：除 `/health` 外强制校验 `Authorization: Bearer <api-key>`；日志自动脱敏 API Key 与代理密码。
- **本地加密与并发锁**：`main-store.json` 采用 AES-256-GCM 加密，密钥在 Windows 用 DPAPI、Unix 用 `0600` 保护；`main-store.json` 与 `runtime.json` 均有跨进程排它文件锁。
- **生产默认零 CDP（Fail-Closed）**：默认 `port=0`、无 `--remote-debugging-port` / `--enable-automation` / `--no-sandbox`，握手失败即销毁进程并返回 `injection_unavailable`。依赖 CDP 的动作（HTTP `/verify`、窗口排列）在零 CDP 会话上返回 `409 cdp_unavailable`。
- **禁止跨 OS 伪装**：在 `aliasmode-chromium 159` 下 Windows 宿主机传 `--fingerprint-platform=macos` 会触发 GPU 崩溃（`error_code=63`）；Win + Mac 双端使用同账号时，建议两端各自使用宿主 OS persona 并配合同地区代理。
- **零预置代理节点**：仓库与产物不含任何真实代理或凭据，测试与示例统一使用 RFC 5737 / RFC 2606 保留地址。

---

## 当前状态与诚实已知限制

1. **已实测通过范围（Windows x64，`aliasmode-chromium 159.0.8154.34`）**：内核安装校验、`whorl check`、`whorl fingerprint` 和 `whorl open --detach` 的零 CDP 握手已验证。新增离线门禁后，隔离环境中的 `whorl verify` 通过 `12/12` 项硬指标，`whorl detectprobe` 覆盖 8 种上下文且零分歧。
2. **尚未完成实测的部分**：Linux 编解码/无头运行与 macOS 实机（ad-hoc 签名、Widevine EME、`iphey` 字体差异）尚未实机跑通；**`aliasmode-chromium 159` 的第三方五站（creepjs / pixelscan / sannysoft / browserleaks）全量基线尚未采集**（`whorl verify` 仅校验内部自洽与期望值落地，不等价于外部检测站全绿）。
3. **上游已知限制**：`aliasmode-chromium 159` 存在 `#12`（Windows 多屏 `--force-device-scale-factor` 菜单偏移）、`#13`（macOS Widevine EME 请求差异）及多屏宿主 `screen.isExtended: true`；`--fingerprint-noise` 仅按参数存在性生效，默认关闭。
4. **Updater 签名与 OS 代码签名**：已配置 Tauri Updater minisign 密钥对（公钥写入 `tauri.bundle.conf.json` 与 GitHub Repository Variable `WHORL_UPDATER_PUBKEY`，私钥存入 GitHub Secrets `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`），后续发版将自动签名更新包并生成带有效签名的 `latest.json`；Windows / Apple OS 级代码签名仍按需延后（未签名安装包首次运行需 SmartScreen「仍要运行」或 `xattr -cr`）。`release.yml` 的 `offline_bundle: true` 解压分支已支持 `.zip` / `.tar.gz` / `.tar.xz` / `.tar.zst`（`all` / `windows,linux` / `windows` / `linux` / `macos` 按需构建与合并发布见 `release.yml` 的 `platforms` 输入）。
5. **历史参考**：旧 Electron 壳、`native/` C++ 补丁源包、RPA/Mail/Sync/Workspace/Agent 等已精简模块均归档在 `origin/archive/full-v1`；演进方向见 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

---

## 加密 Profile 备份

在「窗口管理」导出 `.whorl` 文件时，选定窗口并设置至少 8 个字符的口令。同一口令可在另一台运行 Whorl 的机器上导入文件。窗口配置会随包保存，浏览数据按所选类型和窗口设置导出，代理及鉴权凭据可选择包含。

桌面版由本机 Rust 后端完成加密和解密。备份包使用 Argon2id 派生密钥和 AES-256-GCM 保护内容。若主动把 Web 控制台接到远程 Whorl 后端，提供的口令会交给该后端处理。

Cookie 通过受控浏览器会话读取和写入。过期项会跳过，失败项会计入导入报告。登录状态能否继续使用取决于站点是否接受恢复后的 Cookie。浏览器保存的密码由系统密钥保护，备份不会导出这些密码。

可用 `whorl sync` 在设备之间传输已加密的 `.whorl` 文件，保留并发修改和历史版本。部署及使用方式见[加密归档同步](docs/SYNC.md)。

桌面界面导入时创建独立窗口。通过 API 的 `targetWindowId` 恢复已有窗口时，需先关闭窗口。导入会在暂存副本上解包，Cookie 恢复完成后再保存窗口配置。无法自动恢复原目录时，错误会给出保留的恢复目录。

## 文档索引

| 文档 | 说明 |
|---|---|
| [`START-HERE.md`](START-HERE.md) | 30 秒快速上手、架构速览与本地必跑门禁 |
| [`SETUP.md`](SETUP.md) | 环境搭建、`aliasmode-chromium 159` 获取校验、有头/无头运行与检测探针用法 |
| [`STATUS.md`](STATUS.md) | 当前开源基线工程状态（含 Windows 平台说明）、CI 策略与已知未闭合项 |
| [`docs/MCP.md`](docs/MCP.md) | MCP Server 接入（stdio / HTTP）、32 个工具说明、指纹参数清单与生效边界 |
| [`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md) | Rust 20-crate 架构、62 路由与加密存储契约 |
| [`app/ui/README.md`](app/ui/README.md) | React 19 + Vite 前端（特性模块、出口对齐、开发与构建命令） |
| [`app/ui/tailwind.config.ts`](app/ui/tailwind.config.ts) | 前端 `devtool` 视觉设计令牌（颜色 / 字号 / 间距 / 圆角）与 Tailwind 映射 |
| [`app/desktop-tauri/README.md`](app/desktop-tauri/README.md) | Tauri v2 极薄桌面壳说明 |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | 演进路线图与预编译内核选型分析 |
| [`docs/fury-design-notes.md`](docs/fury-design-notes.md) | 同类开源架构调研笔记与后续演进取舍 |
| [`docs/VERIFICATION.md`](docs/VERIFICATION.md) | 指纹效果 L0–L3 分层验证指南 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 贡献指南、`pre-commit` 钩子与 CI 门禁 |

---

## 参与贡献与开源协议

提交前请阅读 [`CONTRIBUTING.md`](CONTRIBUTING.md)，启用本地 `pre-commit` 钩子并跑通门禁：

```bash
git config core.hooksPath .githooks
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked
node scripts/check-repo-hygiene.mjs
```

本项目采用 **[GNU Affero General Public License v3.0 only (`AGPL-3.0-only`)](LICENSE)** 协议开源。
