# Whorl

[![License: AGPL-3.0-only](https://img.shields.io/badge/License-AGPL--3.0--only-blue.svg)](LICENSE)

**开源、本地优先（Local-First）的多环境指纹浏览器工作台。**

Whorl 采用 **纯 Rust 单二进制后端（19-crate Cargo workspace） + 零构建原生 ESM 前端 + Tauri v2 极薄原生壳（过渡期与旧 Electron 壳并存） + Chromium 150 C++ Native 补丁源包** 架构，零云端依赖、零遥测上报，所有环境配置、账号凭据与浏览器 Profile 均保存在本地加密存储中。

围绕同一套 Rust 底座，Whorl 正向**三位一体**的使用形态演进（详见 [`docs/ROADMAP.md`](docs/ROADMAP.md)）：

- **Daily（日常主力，规划中）**：关闭指纹伪装与扩展注入、完整音视频编解码与硬件加速，强 Profile 隔离、按环境独立代理、零 Google 遥测。
- **Stealth（养号防关联，当前主力）**：确定性种子派生指纹、设备/网络/时区/语言四线自洽、生产默认**零 CDP** 与 fail-closed 注入校验。
- **Agent / Crawler（AI 与爬虫，演进中）**：高并发无头池化、本机 OpenAPI / Agent 8 动作接口，后续扩展原生 MCP Server（`whorl mcp`）与零 CDP 双向控制面。

---

## 核心架构与能力

```text
Tauri v2 极薄桌面壳 (app/desktop-tauri, Sidecar 模式)  /  旧 Electron 壳 (app/desktop, 过渡中)  /  任意现代浏览器
          │
          ▼
零构建原生 ESM 控制台 (app/ui, 15 视图路由 + host.js 统一桥接 + 首次启动内核引导, 无打包构建步骤)
          │ HTTP + Bearer API Key (127.0.0.1:52800)
          ▼
Rust 核心服务 (app/core-rs, 19 crates, 99 路由 / 72 OpenAPI paths)
  ├── whorl-store       AES-256-GCM 加密存储 + DPAPI/0600 + 跨进程文件锁 + 三端标准目录/便携模式
  ├── whorl-fpgen       splitmix64 确定性指纹派生 + 一致性校验 (whorl-consistency)
  ├── whorl-kernel      双层内核参数翻译 (ArgsCore / ArgsCompat) + 跨平台 kernel-manifest / SHA256
  ├── whorl-proc        跨平台进程/端口归属 (Win32/Linux/macOS libproc) + OS 原生窗口枚举/排布
  ├── whorl-launcher    进程监管 + 零 CDP 控制面 (whorl-extctl) + verify 读回比对
  ├── whorl-inject      MV3 扩展 document_start 注入 + SW provenance 握手
  ├── whorl-net/rpa/mail/extmgr/proxybridge/detectprobe  网络转发、RPA、IMAP、扩展、检测探针
          │
          ▼
本地 Chromium 150 内核进程 (默认零 CDP + 默认无头；按需显式 --debug-cdp / --headful)
  └── 可选：Chromium 150 C++ Native 补丁源包 (native/patches/0001..0006, opt-in --whorl-patch-*)
```

### 已落地核心能力

- **Rust 19-Crate 后端（`app/core-rs`）**：MSRV 1.88（edition 2024），单二进制 `whorl` 同时提供 CLI 与本机 HTTP 服务（**99 条路由**，`/openapi.json` 覆盖 **72 条路径**），涵盖 OS 原生窗口排布/定位、1 主 N 从同步控制器、批量停止、三端标准数据目录与 `whorl.portable` 便携模式、跨平台 `kernel-manifest.json` 校验，支持独立托管静态前端（`--ui app/ui`）与精确 CORS 白名单（`--allow-origin` / `WHORL_ALLOW_ORIGINS`）。
- **零构建 ESM 前端（`app/ui`）**：纯原生 HTML / CSS / ES Module，无 CDN、无构建链路，通过 `host.js` 统一适配 Tauri / Electron / 纯 Web 三种入口，内置首次启动内核缺失引导（`onboarding.js`），覆盖窗口管理、代理中心、网络设置、多窗口同步、扩展管理、账号池、RPA 脚本、工作空间、邮件收信、内核管理、Agent 接口、OpenAPI 文档、版本更新、设置等 15 个视图。
- **Tauri v2 极薄原生壳（`app/desktop-tauri`，与旧 `app/desktop` Electron 壳过渡并存）**：独立 Rust 工程（不让无头 CLI 依赖 WebView/GTK），壳内零业务逻辑，仅负责 Sidecar 守护、系统托盘、单实例锁、次级控制窗、Updater 预留与极薄 IPC 桥接（详见 [`docs/desktop-shell-and-release-plan.md`](docs/desktop-shell-and-release-plan.md) 与 [`app/desktop-tauri/README.md`](app/desktop-tauri/README.md)）。
- **双层指纹隔离与四线自洽**：
  - 同 `seed` 完全可复现（`splitmix64`），种子基值与会话抖动分离；
  - 设备（平台/UA/UA-CH/CPU/内存/GPU/触控）、网络（代理出口/WebRTC）、时区、语言四线联动自洽；
  - `ArgsCore` 仅向内核输出当前 Chromium 150 真实生效的 flag，屏蔽静默失效参数；内核未接线的属性（屏幕几何、GPU 串、WebRTC IP、音频、字体等）由 MV3 扩展在 `document_start` 补齐。
- **Chromium 150 Native C++ 补丁源包（`native/`）**：包含 `0001..0006` 六个 opt-in C++ 补丁（数据通道、OfflineAudio、AnalyserNode、MediaDevices、Canvas/WebGL 像素读回投影、Screen），已通过固定上游 tag `150.0.7871.186` 的 `git apply --check` 验证（当前为待构建源包，尚未编译为预置二进制）。
- **完整本地业务模块**：
  - **代理与网络三模式**：`direct`（直连）、`system`（绑定代理 + 代理主机 DNS 豁免）、`relay`（本机回环 SOCKS5 两跳转发器）；无任何预置节点或硬编码凭据。
  - **扩展系统**：本地 zip/crx 解包（含路径穿越与 zip-bomb 防护）与 Chrome Web Store 下载，按环境绑定并随 `--load-extension` 加载。
  - **账号池与 RPA**：加密存储账号与批量导入；支持 `navigate` / `eval` / `click` / `type` / `assert` / `screenshot` 多步骤脚本与 `stop` / `continue` 失败策略（CDP 模式）。
  - **本机协作与自动化接入**：工作空间隔离与额度控制、零依赖 IMAP 客户端与验证码提取、Agent 8 动作 JSON Schema / OpenAI `tools` 接口、本地版本与内核扫描。

---

## 快速开始

### 环境要求

- **Rust**：`stable` 工具链，MSRV **1.88+**（`edition = 2024`）
- **Node.js**：**24+**（运行 Electron 桌面壳与回归/卫生检查脚本）
- **PowerShell 7**（Windows 平台脚本与构建）
- **Chromium 150 内核**：仓库不含第三方 477 MB 内核二进制，克隆后请按 [`SETUP.md`](SETUP.md) 获取（`whorl kernel install` 或手动放入 `vendor/`）

### 编译与启动

#### Windows (PowerShell 7)

```powershell
# 1. 编译 Rust 单二进制（首次 release 构建约 2 分钟）
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl

# 2. 获取内核（或按 SETUP.md 手动放入 vendor/）
.\app\core-rs\target\release\whorl.exe kernel install

# 3. 启动 Web 控制台（后端自托管 app/ui，打印带 key 的本机 URL）
.\start.ps1 -Mode web

# 或启动 Electron 桌面壳（需先按 SETUP.md 安装 probe/npm 与 app/desktop 依赖）
.\start.ps1

# 停止本机全部 Whorl 进程
.\stop.ps1
```

#### Linux / macOS

```bash
# 1. 编译 Rust 单二进制
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl

# 2. 获取内核（或按 SETUP.md 手动放入 vendor/）
./app/core-rs/target/release/whorl kernel install

# 3. 启动 Web 控制台或 Electron 桌面壳（无 DISPLAY 时自动拉起 Xvfb）
./start.sh --web
# ./start.sh

# 停止本机全部 Whorl 进程
./stop.sh
```

### CLI 与 HTTP API 首次体验

以编译后的 `whorl`（Windows 为 `app\core-rs\target\release\whorl.exe`，Linux/macOS 为 `./app/core-rs/target/release/whorl`）为例：

```bash
# 自检内核与运行环境
whorl check

# 创建一个 Windows 指纹环境并列出
whorl create --name demo-win --os windows
whorl list

# 默认生产形态启动（零 CDP + 无头）
whorl open 1 --detach
whorl close 1

# 如需逐项读回验证指纹（CLI verify 自动起临时 --debug-cdp 内核并校验后关闭）
whorl verify 1
whorl verify 1 --json
```

启动本机 HTTP API 并使用 Bearer 鉴权调用：

```bash
# 前台启动 API 并同时托管静态前端
whorl serve --port 52800 --ui app/ui

# 在另一终端获取本机 API Key
API_KEY=$(whorl apikey)

# 健康检查（免鉴权）
curl http://127.0.0.1:52800/health

# 查询环境列表与 OpenAPI 规范
curl -H "Authorization: Bearer $API_KEY" http://127.0.0.1:52800/windows
curl -H "Authorization: Bearer $API_KEY" http://127.0.0.1:52800/openapi.json
```

---

## 安全与隐私模型

- **纯本地、零遥测**：服务默认仅绑定 `127.0.0.1:52800`，不连接任何自有云端，不上报使用数据。
- **接口鉴权与日志脱敏**：除 `/health` 外所有业务接口强制校验 `Authorization: Bearer <api-key>`；日志输出自动对 API Key、代理密码与凭据字段脱敏。
- **本地加密与并发安全**：主存储 `main-store.json` 采用 AES-256-GCM 加密，密钥在 Windows 使用 DPAPI 保护、Unix 下严格 `0600` 权限；`main-store.json` 与 `runtime.json` 均配备跨进程排它文件锁（Windows `LockFileEx` / Unix `flock`）。
- **生产默认零 CDP（Fail-Closed）**：
  - 生产窗口默认**不分配调试端口**（`port=0`），不传 `--remote-debugging-port`、`--enable-automation`、`--no-sandbox`；
  - 注入就绪通过 MV3 扩展后台 `sw.js`（`chrome.scripting.executeScript` MAIN world 探针）+ `bridge.js` provenance 校验 + `whorl-extctl` 一次性 token 握手确认，任何一步失败即销毁进程并返回 `injection_unavailable`，绝不交出未保护的裸窗口；
  - 依赖 CDP 的动作（HTTP `/verify`、RPA 脚本、窗口排列、Agent CDP 动作）在零 CDP 窗口上默认返回 `409 cdp_unavailable`（Agent 信封内返回 `ok:false`），仅在显式开启 `--debug-cdp`（桌面壳 `WHORL_DESKTOP_DEBUG_CDP=1`）时可用。
- **默认无头、有头按需开启**：Linux 与 Windows 环境窗口默认无头启动；需可见窗口时以会话级参数显式开启（`whorl open --headful`、`WHORL_WINDOWS_HEADFUL=1` 或桌面壳 `--headful-windows`）。
- **零预置代理节点**：二进制与前端不内置任何代理/中转服务器或凭据，文档与演示数据严格使用 RFC 5737 / RFC 2606 保留地址，所有代理均由用户自行配置。
- **本地角色头默认关闭**：工作空间 `X-Role` 仅用于本机权限矩阵演示，默认关闭（按 owner 处理），需显式 `WHORL_ALLOW_ROLE_HEADER=1` 才启用。

---

## 当前状态与诚实已知限制

更详细的工程状态与阶段里程碑见 [`STATUS.md`](STATUS.md) 与 [`docs/ROADMAP.md`](docs/ROADMAP.md)：

1. **内核二进制未随 Git 分发 & 正在切换多平台预编译方案**：当前代码内置清单（`whorl-kernel/src/manifest.rs`）仍指向 `adryfish/fingerprint-chromium 150`（Linux/Windows，无 macOS），需按 [`SETUP.md`](SETUP.md) 获取。2026-12-23 实测已确认 `adryfish 150` 在无头与有头 Windows 下均复现 canvas 读回 12 s 超时，并验证了可替代的免自编多平台方案 **`aliasmode/aliasmode-chromium 159`**（四平台齐全）+ **`daijro/camoucat 159`**（AI/爬虫 Firefox 第二引擎，含 `linux-arm64`）+ **宿主机官方 Chrome/Edge**（Daily 档）；待通过 `KernelFlavor` 与 `.tar.zst` 解压接入（详见 [`docs/ROADMAP.md`](docs/ROADMAP.md) §二）。
2. **Native C++ 补丁已冻结为按需备选**：[`native/patches/0001..0006`](native/README.md) 已完成针对 Chromium `150.0.7871.186` 的文本级 `git apply --check` 验证，但尚未编译为二进制；由于主线已决定采用现成预编译多平台内核，自编译路径暂缓推进，当前运行态仍基于 vendor Chromium 150 参数 + MV3 扩展 JS 注入。
3. **多平台分发与桌面壳过渡期**：Rust 后端与 CI 已在 **Windows / Linux / macOS 三端全绿**，`.github/workflows/release.yml` 已打通四目标独立 CLI 瘦包（`windows-x64` / `macos-arm64` / `macos-x64` / `linux-x64` + `SHA256SUMS.txt`）；新 Tauri v2 极薄壳（`app/desktop-tauri`）已完成骨架与单测，尚待三端实机 WebView 兼容验收、桌面安装器（NSIS/DMG/AppImage/DEB + `latest.json`）接入及旧 Electron 壳正式下线（见 [`docs/desktop-shell-and-release-plan.md`](docs/desktop-shell-and-release-plan.md) 阶段 4）。
4. **Windows 显式有头 `cssLeak` 与受限页面边界**：在当前 `vendor` `adryfish 150` 下，Windows 显式开启有头窗口时原生系统窗口几何可能与声明分辨率不一致（API 会如实返回 `cssLeak`）；2026-12-23 实测确认替代候选 `aliasmode-chromium 159` 可通过 `--fingerprint-screen-*` 在 Windows 有头单屏下原生消除该泄漏（待接入）。Chrome 特权页（`chrome://`、Web Store、PDF viewer、错误页）不在 MV3 扩展注入范围内。
5. **不宣称「可绕过全部第三方检测站」**：`whorl verify` 是自洽读回检查；第三方检测套件（`whorl-detectprobe sites`）依赖显式 `--debug-cdp`（不等价于生产零 CDP），修复后五站全量基线尚未重采；此外显式指定 Edge 品牌在当前 vendor 内核下仍受 PDF viewer OOPIF 行为影响（随机生成已固定为 Chrome）。
6. **规划中能力**：Daily 日常主力档、原生 MCP Server（`whorl mcp`）、零 CDP 双向 `extctl` 控制面、代理池自动轮换与健康巡检均在 [`docs/ROADMAP.md`](docs/ROADMAP.md) 路线图中。

---

## 文档索引

| 文档 | 说明 |
|---|---|
| [`START-HERE.md`](START-HERE.md) | 30 秒快速上手、架构速览与本地必跑门禁命令 |
| [`SETUP.md`](SETUP.md) | 本地环境搭建、Electron 运行时、Chromium 内核获取校验、Windows 打包与 CI 说明 |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | 三位一体产品定位、内核选型策略与四阶段演进路线图 |
| [`docs/desktop-shell-and-release-plan.md`](docs/desktop-shell-and-release-plan.md) | 桌面壳轻量化（Electron → Tauri v2）与三端自动化发包架构设计及阶段进度 |
| [`docs/kernel-manifest.example.json`](docs/kernel-manifest.example.json) | 跨平台内核分发清单模板（`windows-x64` / `macos-arm64` / `macos-x64` / `linux-x64`） |
| [`STATUS.md`](STATUS.md) | 当前 Rust 开源基线的工程状态、验证口径与待办摘要 |
| [`WINDOWS-PORT.md`](WINDOWS-PORT.md) | Windows 平台适配记录、已知平台差距与复现命令 |
| [`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md) | Rust 19-crate 工作区架构、依赖方向、加密存储与契约规范 |
| [`app/ui/README.md`](app/ui/README.md) | 零构建原生 ESM 前端控制台说明（15 路由、数据模式、批量代理导入） |
| [`app/ui/DESIGN.md`](app/ui/DESIGN.md) | 前端 `devtool` 视觉系统与数值契约（色板、字阶、间距、七态） |
| [`app/desktop-tauri/README.md`](app/desktop-tauri/README.md) | Tauri v2 极薄原生桌面壳说明（Sidecar 守护、托盘、IPC 契约与打包约定） |
| [`app/desktop/README.md`](app/desktop/README.md) | 旧 Electron 桌面壳说明（阶段 4 切换后计划下线） |
| [`app/desktop/ENV-WINDOW.md`](app/desktop/ENV-WINDOW.md) | 环境窗口分离模型与接管面板设计说明 |
| [`native/README.md`](native/README.md) | Chromium 150 C++ Native 补丁源包（`0001..0006`）开关契约与构建步骤 |
| [`native/VERIFY.md`](native/VERIFY.md) | Native 补丁系列离线应用校验与验证器自测实录 |
| [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md) | JS 注入迁移至内核 C++ 补丁的详细工程调研与工作量评估 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 开源贡献指南、`pre-commit` 钩子启用与 CI 硬门禁清单 |

---

## 参与贡献与开源协议

欢迎提交 Issue 与 Pull Request！提交前请阅读 [`CONTRIBUTING.md`](CONTRIBUTING.md)，启用本地 `pre-commit` 钩子并确保全部门禁通过：

```bash
git config core.hooksPath .githooks
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
node app/desktop/tools/test-cdp-defaults.js
node native/verify-patches.mjs --selftest
node scripts/check-repo-hygiene.mjs
```

本项目采用 **[GNU Affero General Public License v3.0 only (`AGPL-3.0-only`)](LICENSE)** 协议开源。
