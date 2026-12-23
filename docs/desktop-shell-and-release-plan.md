# Whorl 桌面壳轻量化与多平台发包架构设计

> 本文档定义 Whorl 从「Electron 重壳 + 单平台手工打包」演进为「**Tauri v2 极薄原生壳 + 一次开发、三端（Windows / macOS / Linux）自动化发包**」的目标架构、模块迁移映射、发布流水线与分阶段实施顺序。
>
> 当前基线：`app/core-rs`（19-crate Rust 工作区，MSRV 1.88 / edition 2024）+ `app/ui`（零构建原生 ESM 前端）+ `app/desktop`（Electron 壳，约 5,500 行 JS）+ `vendor/`（Chromium 150 内核，~477 MB）。

> **当前实施进度基线（已合入 `main`）**：
> - **阶段 1（5/5 已完成）**：`46432ea` + `937eb62` — OS 窗口排布/定位、`1 主 N 从` 同步控制器、批量停止、`userdata` 迁移与三端标准目录/便携模式已全部下沉至 `app/core-rs`（路由 94 → 99），`proxy-auth.js` 解耦，`app/ui/assets/host.js` 统一宿主桥接契约。
> - **阶段 2（4/4 已完成）**：`937eb62` + `0d10002` — 补齐 `whorl-proc` macOS 原生 `sysctl`/`libproc`、`whorl-kernel` 跨平台 `kernel-manifest.json`（含路径穿越校验与示例模板 [docs/kernel-manifest.example.json](kernel-manifest.example.json)）、三端 CI（Windows / Linux / `macos-latest`，run `51262367705` 全绿）与四目标 CLI 瘦包发包流水线（run `51262378765` 5/5 全绿）。
> - **阶段 3（3/4 已完成）**：`98d7d07` — 独立 Tauri v2 极薄原生壳 `app/desktop-tauri` 落地（Sidecar 进程组解耦守护、原生托盘、单实例锁、次级控制窗、Updater 预留、Whorl 图标集、27 项单测全过），`whorl serve` 支持精确 `--allow-origin` / `WHORL_ALLOW_ORIGINS`，前端 `app/ui/assets/onboarding.js` 首次启动内核引导与自动握手打通；CI/Release 官方 Actions 已升至 `v7`/`v8` 消警。
> - **待推进**：阶段 3 第 4 项（三端实机 WebView / WebKitGTK 15 视图与体积/内存验收）→ 阶段 4（`ci.yml` 与 `release.yml` 接入 `app/desktop-tauri` 与 `tauri-apps/tauri-action` 产出全平台安装器 + `latest.json`、归档旧 Windows 手工脚本、正式下线 `app/desktop` Electron 壳）。

---

## 一、现状诊断与设计目标

### 1.1 当前痛点

1. **双份 Chromium 冗余**：Whorl 业务本身已携带一份 ~477 MB 的 Chromium 150 内核；Electron 桌面壳又额外打包一套独立 Chromium + Node.js 运行时（体积 +200~300 MB，常驻内存 +150~300 MB）。在多开指纹环境窗口时，管理台自身占用过多宝贵内存。
2. **技术栈与平台适配分裂**：`app/core-rs` 已经用 Rust 实现了 Win32 Job Object、文件锁、主屏几何探测、加密存储与网络转发；但 `app/desktop/src/` 又用 Node/JS 维护了约 5,500 行逻辑（包含 Win32 P/Invoke 窗口排布、多窗口同步、代理 407 桥、环境控制、进程监管），同时强依赖 Node 24。
3. **发包链路割裂**：目前仅有 Windows 手工组装脚本（`scripts/build-win.ps1` + `win-install.ps1`），CI（`.github/workflows/ci.yml`）覆盖 Windows 与 Linux 但缺少 macOS，且未形成统一 tag 触发的多平台自动化发包与增量更新体系。

### 1.2 量化目标

| 指标 | 当前基线（Electron） | 目标状态（Tauri v2 + 瘦包） |
|---|---|---|
| 主安装包体积（不含内核） | ~250–300 MB | **~10–15 MB** |
| 管理台常驻内存 | ~150–300 MB | **~40–80 MB** |
| 运行时外部依赖 | Node 24 + Electron | **零 Node 依赖**（系统 WebView） |
| 支持发布平台 | Windows 目录包 | **Windows (`x64`) / macOS (`arm64`, `x64`) / Linux (`x64`)** |
| 产物形态 | 单一手工 zip | 桌面安装器 + 便携包 + 独立 Headless CLI + 在线更新清单 |
| Chromium 150 内核分发 | 与分发包强绑定 | 独立 `kernel-manifest.json` + SHA256 按需下载（另供离线合集包） |

---

## 二、目标架构：四层解耦与 Sidecar 模型

```text
┌─────────────────────────────────────────────────────────────┐
│  1. Shell 层 (app/desktop-tauri, Tauri v2, 极薄 Rust 壳)     │
│     仅负责：窗口容器、系统托盘、单实例锁、自动更新、Sidecar 守护 │
├─────────────────────────────────────────────────────────────┤
│  2. UI 层 (app/ui, 零构建原生 ESM)                           │
│     100% 平台无关，仅调用 127.0.0.1 HTTP API + 极少量壳原语   │
├─────────────────────────────────────────────────────────────┤
│  3. Core 层 (app/core-rs, 唯一业务真源)                      │
│     全部业务逻辑与 OS 差异收敛于 #[cfg(target_os)] 底层模块   │
├─────────────────────────────────────────────────────────────┤
│  4. Kernel 层 (Chromium 150, 与主包解耦)                     │
│     按 OS + Arch 走 manifest + SHA256 安装、校验与独立升级    │
└─────────────────────────────────────────────────────────────┘
```

### 2.1 核心设计决策

1. **Shell 里零业务逻辑**
   桌面壳不直接操作环境配置、不直连 CDP、不做窗口排列算法、不承载代理认证逻辑。所有业务能力下沉至 `app/core-rs` 并通过 `127.0.0.1:52800` HTTP API（Bearer 鉴权）暴露，确保 **桌面壳 / 浏览器 Web 模式 / CLI / Agent** 四种入口行为 100% 一致。
2. **Core 采用 Sidecar 模式而非 In-Process**
   虽然 Tauri 允许将 `whorl-server` 直接编译进桌面进程，但 Whorl 明确选择 **Sidecar（壳拉起独立 `whorl` 二进制）**：
   - **故障隔离**：桌面壳重启、关闭或热更新时，已启动的指纹环境窗口与后台无头 Agent/爬虫任务不受影响；
   - **产物复用**：同一份 `whorl` 二进制直接作为独立 Headless CLI / 服务器端发行包，无需维护两套入口。
3. **主安装包与 477 MB 内核彻底解耦**
   - **标准在线瘦包（~10–15 MB）**：仅包含桌面壳、`whorl` Sidecar 与 `app/ui`。首次启动时若本地未检测到内核，由 UI 引导调用 `whorl kernel install` 按当前 `os/arch` 拉取并做 SHA256 校验；
   - **应用版本与内核版本独立升级**：发小版本补丁无需让用户重下 500 MB；
   - **离线/企业合集包（可选）**：CI 额外打包 `whorl-offline-<os>-<arch>.zip`（瘦包 + 预置 `vendor/` 内核），满足内网/离线场景。

---

## 三、`app/desktop/src/` 盘点与迁移映射

当前 `app/desktop/src/` 共 15 个 JS 模块（约 5,500 行），按职责拆分为「下沉到 `app/core-rs`」「由 Tauri 原生能力接管」「直接废弃」三类：

| 现有文件 | 行数 | 归宿 | 落点与迁移说明 |
|---|---:|---|---|
| `win32-window.js` | 443 | **下沉 `core-rs`** | 迁入 `whorl-proc`（Windows 侧基于已有 `windows` crate 的 `Win32_UI_WindowsAndMessaging`，与 Linux X11 / macOS 实现统一 trait） |
| `windows.js` | 402 | **下沉 `core-rs`** | 窗口排布算法（网格/平铺/主从尺寸计算）迁入 `whorl-server`（新增 `/windows/arrange` 等路由） |
| `cdp.js` | 287 | **下沉 `core-rs`** | 复用现有 `whorl-cdp` crate，不再在桌面壳维护第二套 CDP WebSocket 客户端 |
| `sync.js` | 282 | **下沉 `core-rs`** | 1 主 N 从同步控制器迁入 `whorl-server`（`/sync/start`, `/sync/stop`, `/sync/status`），前端 `views/sync.js` 改调 HTTP API；短期复用显式 `--debug-cdp` 窗口（零 CDP 返回 409 `cdp_unavailable`），长期随 `docs/ROADMAP.md` 演进到双向 `whorl-extctl` |
| `proxy-auth.js` | 242 | **废弃** | 仅服务于 Electron 自身的 `app.on('login')`；外部环境浏览器的带密代理已由 `whorl-proxybridge` 完整实现，Tauri 壳仅连本地 `127.0.0.1`，无需保留或重写 |
| `env-control.js` | 1,316 | **拆分下沉** | 状态汇总、批量启停、环境控制逻辑迁入 `whorl-server`；仅保留的纯窗口交互交给 `app/ui` |
| `backend.js` | 518 | **Tauri 接管** | 改写为 Tauri Sidecar 生命周期管理（拉起 `whorl serve`、健康探活、崩溃拉起、退出清理） |
| `main.js` | 1,246 | **Tauri 接管（极简重写）** | 仅保留应用启动、主窗口创建、单实例锁（`tauri-plugin-single-instance`）、优雅退出 |
| `tray.js` | 93 | **Tauri 接管** | 使用 Tauri v2 原生 `TrayIconBuilder` 实现托盘图标与菜单 |
| `updater.js` | 205 | **Tauri 接管** | 改用 `tauri-plugin-updater` 对接 `latest.json`（含签名校验） |
| `userdata-migrate.js` | 89 | **下沉 `core-rs`** | 启动时由 `whorl` 核心按统一目录规范执行一次性旧数据目录探测与迁移 |
| `platform.js` | 122 | **废弃** | Rust 原生 `#[cfg(target_os)]` 与 `std::env::consts` 替代 |
| `preload.js` | 189 | **废弃 / 极简替换** | 业务全部走 HTTP API；若需少量宿主能力（选目录、读版本号、重启更新），通过 Tauri `invoke` 暴露极小桥接层 |
| `control.js` | 58 | **合并入 `app/ui`** | 独立控制悬浮窗按需复用 Tauri 次级 WebviewWindow 加载 `app/ui` 子路由 |
| `log-util.js` | 56 | **废弃** | 统一走 Rust `tracing` + 脱敏日志落盘 |

---

## 四、跨平台 OS 差异收口设计

### 4.1 后端平台抽象（`whorl-proc` / `whorl-store`）

所有平台相关代码严格隔离在底层 crate 的 `os/windows.rs`、`os/macos.rs`、`os/linux.rs` 中，上层业务 crate 不出现 `#[cfg(target_os)]` 分支：

| 能力维度 | Windows | macOS | Linux |
|---|---|---|---|
| **窗口枚举与排布** | Win32 `EnumWindows` / `SetWindowPos` / `ShowWindow` | Accessibility API / CoreGraphics（无权限时降级 CDP） | X11（`x11rb`）或 Wayland 降级 CDP |
| **主屏几何探测** | `EnumDisplaySettingsW`（已实现） | `CGDisplayBounds` | XRandR / 无头默认 `unknown` |
| **加密主密钥保护** | DPAPI（已实现） | Keychain（`keyring` / Security.framework） | `0600` 权限文件（可选 Secret Service） |
| **进程树与文件锁** | Job Object + `LockFileEx`（已实现） | 进程组 `setsid`/`killpg` + `flock` | 进程组 + `prctl(PR_SET_PDEATHSIG)` + `flock` |
| **标准数据目录** | `%LOCALAPPDATA%\Whorl` | `~/Library/Application Support/Whorl` | `${XDG_DATA_HOME:-~/.local/share}/whorl` |
| **便携模式** | 全平台统一：检测可执行文件同级存在 `whorl.portable` 标记或 `WHORL_HOME` 环境变量时，所有数据落盘到指定目录 | | |

### 4.2 前端三端 WebView 兼容约束（`app/ui`）

Tauri v2 在三端分别使用 **WebView2 (Windows)**、**WKWebView (macOS)**、**WebKitGTK (Linux)**。为保证零构建 `app/ui` 一次开发三端一致：

- 禁止在 `app/ui` 中依赖 Chrome 独占 Web API（如 `File System Access API`、`window.showOpenFilePicker`）；本地文件/目录选择统一通过桥接命令或后端接口实现。
- 避免依赖尚未在 Safari/WebKit 稳定的实验性 CSS 特性；复杂布局以标准 Flexbox / Grid 为准。
- 保留纯浏览器降级能力：当 `window.__TAURI__` 不存在时（即 `whorl serve --ui app/ui` Web 模式），前端自动隐藏仅桌面壳可用的按钮（如“最小化到托盘”），其余功能完全一致。

---

## 五、多平台自动化发包流水线（`release.yml`）

在现有 [.github/workflows/ci.yml](../.github/workflows/ci.yml)（PR/Push 门禁）之外，新增 `.github/workflows/release.yml`，由语义化版本 tag（`v*.*.*`）触发，**一次打标产出全平台发行物**。

### 5.1 构建矩阵与产物清单

| Runner | 目标架构 | 桌面壳产物（Tauri v2） | 独立 CLI 产物（无头 / Agent） |
|---|---|---|---|
| `windows-latest` | `x86_64-pc-windows-msvc` | `Whorl_<ver>_x64-setup.exe` (NSIS)<br>`Whorl_<ver>_x64-portable.zip` | `whorl-<ver>-windows-x64.zip` |
| `macos-latest` | `aarch64-apple-darwin` | `Whorl_<ver>_aarch64.dmg`<br>`Whorl_<ver>_aarch64.app.tar.gz` | `whorl-<ver>-macos-arm64.tar.gz` |
| `macos-latest`（交叉编译） | `x86_64-apple-darwin` | `Whorl_<ver>_x64.dmg`<br>`Whorl_<ver>_x64.app.tar.gz` | `whorl-<ver>-macos-x64.tar.gz` |
| `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | `Whorl_<ver>_amd64.AppImage`<br>`Whorl_<ver>_amd64.deb` | `whorl-<ver>-linux-x64.tar.gz` |

> **Linux 兼容性要点**：固定使用 `ubuntu-22.04`（较低 glibc 基线）构建，避免使用过新 runner 导致在 Debian 12 / Ubuntu 22.04 等主流发行版上出现 `GLIBC_2.38 not found`。

### 5.2 统一发布元数据与签名开关

1. **自动更新清单**：由 `tauri-apps/tauri-action` 自动汇总三端产物并生成 `latest.json`（含各平台下载地址与 Ed25519 签名）与 `SHA256SUMS.txt`，附着在同一个 GitHub Release 下。
2. **条件化代码签名（渐进接入）**：
   - 未配置签名 Secrets 时，CI 正常产出未签名测试包（供开源社区与内部验证）；
   - 配置好 Secrets 后自动开启：
     - Windows：Azure Trusted Signing / OV/EV 证书签名；
     - macOS：Apple Developer ID Application 证书签名 + `notarytool` 公证 + `stapler` 装订（避免 Gatekeeper 拦截）。
3. **内核独立发布通道**：
   - 维护独立 `kernel-manifest.json`（托管于独立 Release 或对象存储 R2/S3），记录各版本 Chromium 内核在 `windows-x64`、`macos-arm64`、`macos-x64`、`linux-x64` 的下载 URL、体积与 SHA256；
   - `whorl kernel list / install` 与桌面端首次启动引导共用同一份 manifest 解析逻辑。

---

## 六、四阶段实施顺序与验收门禁

为避免「先做 Electron 多平台发包导致报废」或「直接重写壳导致 5,500 行 JS 业务卡死」，严格按以下四阶段串行推进，**每阶段均可独立合入主干且不破坏现有可用性**：

### 阶段 1：桌面壳抽脂——业务逻辑下沉 `app/core-rs`

- [x] 核查并准备下线 `proxy-auth.js`（外部环境代理认证已由 `whorl-proxybridge` 承担，仅确认 Electron 壳无其余强依赖）。
- [x] 将 `win32-window.js` + `windows.js` OS 原生窗口枚举/排布能力下沉至 `whorl-proc`，并在 `whorl-server` 的 `POST /windows/arrange` 中补齐零 CDP 时的 OS 原生排布回退。
- [x] 将 `sync.js` 下沉至 `whorl-server`，提供 `/sync/start`、`/sync/stop`、`/sync/status` API，`app/ui/assets/views/sync.js` 改为直调 HTTP API（零 CDP 窗口返回 409 `cdp_unavailable`）。
- [x] 拆分 `env-control.js` 中的状态与批量控制逻辑回 `whorl-server`，梳理极简宿主桥接契约以替代零散的 `window.whorl.*` 调用。
- [x] 将 `userdata-migrate.js` 与三端标准数据目录 / `whorl.portable` 便携模式探测下沉为 `whorl-store` / `whorl` 启动逻辑。
- **验收门禁**：现有 Electron 壳与 Web 模式全量功能通过回归；`app/desktop/src/` 不再包含业务路由与 CDP 协议逻辑。

### 阶段 2：三端核心 CI + 内核解耦 + CLI 瘦包先发

- [x] 在 `.github/workflows/ci.yml` 增加 `macos-latest` job，补齐 `whorl-proc` / `whorl-store` / `whorl-kernel` 的 macOS 编译与单测。
- [x] 统一三端默认数据目录与便携模式探测规则。
- [x] 完善 `kernel-manifest.json` 跨平台条目与 SHA256 校验，验证三端 `whorl kernel install` 端到端可用。
- [x] 新增 `.github/workflows/release.yml`（先产出三端独立 `whorl` CLI + `app/ui` 瘦包）。
- **验收门禁**：打测试 tag 能自动产出 Windows / macOS / Linux 三端 CLI 瘦包；在三端无 Node 环境下可独立拉起内核并运行 Web 控制台。

### 阶段 3：并行落地 Tauri v2 轻壳（`app/desktop-tauri`）

- [x] 在 `app/desktop-tauri` 初始化 Tauri v2 工程，配置 `externalBin`（Sidecar 指向 `whorl`）与前端静态资源（指向 `app/ui`）；同步更新白名单式 `.gitignore` 与 `scripts/check-repo-hygiene.mjs`（放行 Tauri 源码、配置与图标资源）。
- [x] 实现 5 项极薄宿主能力：Sidecar 拉起/健康检查/退出清理、主窗口与次级控制窗、系统托盘菜单、单实例锁、Updater 接入。
- [x] 实现首次启动内核缺失引导（复用 `whorl kernel install` 进度接口）。
- [ ] 与旧 `app/desktop`（Electron）并存，在 Windows / macOS / Linux 三端完成核心视图与 WebKitGTK 兼容性验收。
- **验收门禁**：主包体积 ≤ 15 MB（不含内核）；常驻内存较 Electron 下降 ≥ 50%；15 个 UI 视图、托盘、多窗口排布、1 主 N 从同步在三端正常。

### 阶段 4：切换全平台桌面发包 & 正式下线 Electron

- [ ] 在 `release.yml` 中接入 `tauri-apps/tauri-action`，打通 NSIS / DMG / AppImage / DEB + `latest.json` + `SHA256SUMS.txt` 全量产出。
- [ ] 按需补充 Windows / macOS 签名与公证 Secrets；提供可选的离线合集包（瘦包 + 内核）构建开关。
- [ ] 归档并替换 `scripts/build-win.ps1` / `win-install.ps1` 手工打包链路。
- [ ] 删除 `app/desktop`（Electron）及相关 `probe/npm` 桌面壳依赖，更新 `README.md`、`SETUP.md`、`WINDOWS-PORT.md`。
- **验收门禁**：全新三端机器仅下载对应平台安装器即可完成安装、自动拉取内核、启动环境、接收模拟小版本增量更新。

---

## 七、主要风险与缓解措施

| 风险项 | 影响 | 缓解措施 |
|---|---|---|
| **Linux WebKitGTK 渲染或接口差异** | `app/ui` 局部样式错位或特定 API 报错 | 阶段 3 在 Ubuntu 实机/容器重点回归 15 个视图；前端严禁使用 Chrome 独占 API；保留 `--web` 浏览器兜底入口。 |
| **macOS 未公证被 Gatekeeper 拦截** | 首次打开提示“已损坏/无法验证开发者” | 正式面向公众发版前接入 Apple Developer ID + `notarytool` 公证；内测期在 Release Notes 注明 `xattr -cr` 说明。 |
| **Sidecar 孤儿进程或端口冲突** | 壳异常退出后残留 `whorl` 占住 52800 端口，或关壳误杀运行中的环境窗口 | 进程生命周期分层：`whorl-launcher` 拉起的 Chromium 环境窗口独立于壳的 Job Object（Windows 使用 `CREATE_BREAKAWAY_FROM_JOB` / Unix 独立进程组），避免关壳连坐误杀；壳仅通过健康检查与单实例锁管理 `whorl serve`，退出时由用户策略决定“隐藏托盘 / 停止后端”。 |
| **旧版 Electron 用户升级丢数据** | 路径变更导致既有 Profile/账号不可见 | 阶段 1 下沉 `userdata-migrate`，新壳首次启动自动检测旧版目录并提示无损迁移或原地接管。 |
