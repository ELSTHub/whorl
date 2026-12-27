# STATUS · 当前工程状态

> 本文档汇总 Whorl `main`（本地优先的个人指纹浏览器工作台精简基线）的现行状态、CI/Release 策略与已知未闭合项。
> 精简前完整版（19 crates / 99 路由 / 15 视图 / Electron 壳 / `native/` / `adryfish 150`）保留在 **`origin/archive/full-v1`**（`54065be`）。

---

## 1. 基线概览

| 维度 | 现行状态 |
|---|---|
| **开源协议** | `AGPL-3.0-only`（[`LICENSE`](LICENSE)，同步声明于 `app/core-rs/Cargo.toml` 与 `app/desktop-tauri/src-tauri/Cargo.toml`） |
| **后端实现** | 纯 Rust Cargo workspace（[`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md)，MSRV `1.88`，edition `2024`，**20 crates**，**62 条路由**，**47 条 OpenAPI paths**） |
| **前端控制台** | React 19 + TypeScript + Tailwind + Vite（[`app/ui/README.md`](app/ui/README.md)，特性模块位于 `src/features/`，支持逐窗口显示模式、屏幕档位、语言跟随出口与 WebRTC 策略配置） |
| **桌面壳 / 统一可执行文件** | 发布版为**单个 `Whorl`（Windows 为 `Whorl.exe`）可执行文件**：Tauri v2 原生壳、内嵌前端与后端/CLI 合并编译，不再有独立 `whorl` sidecar。不带参数启动进入**桌面模式**（默认），壳以自身镜像的 CLI 模式 `Whorl CLI serve --ipc <endpoint>` 拉起内嵌后端并通过 Windows 命名管道或 Unix Socket 通信；`Whorl CLI <命令>`（首参数 `CLI`，大小写不敏感）进入**命令行模式**，如 `Whorl CLI serve --port 52800` 启动独立 HTTP 服务。见 [桌面壳文档](app/desktop-tauri/README.md)。 |
| **默认内核** | **`aliasmode/aliasmode-chromium 159.0.8154.34`**（四平台预编译：Windows x64 / Linux x64 `.tar.zst` / macOS arm64 / macOS x64；`KernelFlavor` 仅保留 `AliasModeChromium`，预留未来 `Camoucat` 扩展） |
| **默认运行口径** | 默认**零 CDP**（`port=0`，`whorl-extctl` + 极薄 MV3 `native` 握手 fail-closed）；Windows / macOS 桌面端 UI 打开窗口默认**有头**（`Settings.headless = false`），支持逐窗口 `headless` 覆盖跟随全局；语言/时区未手工锁定时在启动前按真实出口 IP 探测对齐；CLI `whorl open`（需 `--headful` 显式有头）、`autoOpen` 与 Linux 无 `DISPLAY` 环境默认无头 |
| **持久化与并发** | AES-256-GCM 加密存储 + Windows DPAPI / Unix `0600` 密钥保护 + 跨进程排它文件锁 + 便携模式 |
| **真机 Persona 与离线验证** | `whorl persona capture` 导出本机 Chrome 报告，`whorl create --persona` 在相同系统下限制 CPU、内存。`verify` 和 `detectprobe` 共享 8 上下文、反向对照及 Canvas / Audio 行为检查。见 [验证指南](docs/VERIFICATION.md)。 |
| **自动化分发** | [`.github/workflows/release.yml`](.github/workflows/release.yml) 已接入 `v*.*.*` tag（当前约定 `v0.0.0-YYYYMMDD.<7位短hash>`）自动构建 Windows / Linux 瘦包与 Tauri v2 安装包（NSIS `.exe` / `portable.zip` / `AppImage` / `.deb` + `latest.json` + `SHA256SUMS.txt`）；**macOS 软件包构建（`build-macos`、`.dmg` / `.app.tar.gz`、`darwin-*` 更新条目）已移除**，发布流水线不再产出 macOS 安装包。流水线按 OS 拆为 2 个互相独立的端到端 job（`build-windows` / `build-linux`）；每个目标**只编译一次统一 `Whorl` 可执行文件**（`--features tauri/custom-protocol` 内嵌前端），CLI 瘦包与 Windows 便携版均只含该单个可执行文件 + `LICENSE` / `README.md`，桌面安装包由同一次编译产物打包。`workflow_dispatch` 支持 `platforms`（`all` / `windows,linux` / `windows` / `linux`）按需构建；`publish` 容忍单个平台失败/取消，仅发布实际产出的平台并写入 `latest.json` 与 `notes` 缺失说明；若同名 tag 的 GitHub Release 已存在，会自动合并旧 `latest.json` 的其它平台条目与旧 `SHA256SUMS.txt` 中未重传文件的哈希，支持用 `platforms=windows` 或 `linux` + 原 `tag` + `dry_run=false` 单独补发而不覆盖已有平台 |
| **版本号与自动更新行为** | `tauri dev` 开发模式下标题栏与设置页只显示「开发模式」不显示版本号，`check_update` / `install_update` 直接返回 `reason: "dev_mode"` 且不执行启动自动更新；正式安装包版本号取 Tauri `package_info.version`（release.yml 从 tag 注入 `tauri.ci.conf.json` `version`）。设置页「自动更新桌面客户端」开关持久化到桌面壳 `shell-config.json` 的 `autoUpdate`（点击即保存），开启后正式包启动自动检查 GitHub Release `latest.json` 并下载、验签、安装重启；手动「检查更新」发现新版后提供「下载并更新至 v...」按钮（`install_update` IPC，经 `whorl://update-progress` 事件推送下载进度） |
| **自动更新签名** | 已配置 Tauri Updater minisign 密钥对：公钥写入 [`tauri.bundle.conf.json`](app/desktop-tauri/src-tauri/tauri.bundle.conf.json)（`plugins.updater.pubkey` 与官方端点 `https://github.com/ELSTHub/whorl/releases/latest/download/latest.json`）与 GitHub Repository Variable `WHORL_UPDATER_PUBKEY`；私钥存入 GitHub Secrets `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。`tauri.conf.json` 保持开发/单测默认空配置；后续正式发版将自动签名更新包并生成带签名的 `latest.json` |

---

## 2. CI 与本地硬门禁

GitHub Actions 工作流（[`.github/workflows/ci.yml`](.github/workflows/ci.yml)）：

- **普通 `push` 强制阻塞门禁**：`windows-latest` + `ubuntu-latest`；
- **`macos-latest`**：因公共 Apple Silicon runner 队列偶发 15 分钟排队超时，改为仅在 `pull_request` / `refs/tags/` / 手动 `workflow_dispatch` 触发，并设置 `continue-on-error: true`。

| 门禁 | 命令 | 说明 |
|---|---|---|
| Rust 格式检查 | `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check` | 硬门禁，零格式差异 |
| Rust Clippy 检查 | `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings` | 硬门禁，零警告 |
| Rust 全量单测 | `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked` | 含 `golden.rs` 与本地 mock 代理测试，跳过外网/真实内核 `#[ignore]` 用例；`whorl-cli` 单测含 `CLI` 模式标记解析 |
| 统一可执行文件门禁 | `app/desktop-tauri/src-tauri` 下的 `fmt` / `clippy -D warnings --features tauri/custom-protocol` / `cargo test --features tauri/custom-protocol` | 壳 45 项单测 + 4 项 `unified_cli` 集成测试（CLI 标记分发、退出码、隔离 `WHORL_HOME` 的 `apikey`/`create`/`list`、`CLI serve` 回环 HTTP、MiniBlink 宿主路由） |
| 开源卫生门禁 | `node scripts/check-repo-hygiene.mjs` | 校验 AGPL-3.0、禁止二进制/密钥/敏感路径、JS/MJS 语法（22 文件） |
| PowerShell 语法检查 | PowerShell AST 解析 `start.ps1` / `stop.ps1` / `scripts/*.ps1` | Windows job 专属 |

> **边界说明**：CI 不下载外部 Chromium 内核、不连接真实代理或第三方检测站；CI 全绿代表代码契约、加密存储、安全默认值与脚本语法通过，**不代表第三方检测站全绿**。
>
> **指纹效果分层验证（L0–L3）**：离线真内核 E2E 回归（[`scripts/verify-fingerprint-e2e.ps1`](scripts/verify-fingerprint-e2e.ps1)）、第三方 5 站基线 Diff（[`scripts/detectprobe-baseline.ps1`](scripts/detectprobe-baseline.ps1)）与生产零 CDP 人工复核（[`scripts/open-manual-check.ps1`](scripts/open-manual-check.ps1)）详见 [`docs/VERIFICATION.md`](docs/VERIFICATION.md)；独立 CI 入口见 [`.github/workflows/fingerprint-verify.yml`](.github/workflows/fingerprint-verify.yml)（PR 仅在改动核心指纹/启动器 crate 时自动跑 L1，L2 仅定时/手动触发）。

---

## 3. 近期已完成能力

- **壳与后端整合为单可执行文件（`Whorl` / `Whorl.exe`）**：`whorl-desktop-tauri` 依赖 `whorl-cli` 并把桌面壳、内嵌前端、后端/CLI 编入同一镜像；桌面模式为默认入口，壳以自身镜像的 CLI 模式自举后端（`Whorl CLI serve --ipc <endpoint>`），CLI 模式以首参数 `CLI`（大小写不敏感）触发并透传退出码；`__miniblink-host` 内部隐藏子命令不携带 `CLI` 也路由到 CLI。Windows 统一镜像采用控制台子系统并仅在桌面模式调用 `FreeConsole`，兼顾 CLI 等待/管道/退出码与桌面无黑框。`app/desktop-tauri/README.md`、`start.ps1`、`release.yml`、`tauri.bundle.conf.json` 同步移除 sidecar/externalBin 逻辑。
- **精简 `Daily` / `Stock` 内核模式与扩展加载限制**：移除宿主机 Chrome/Edge `Daily`/`Stock` 模式、`KernelFlavor` 的 `Stock` 分支、对应浏览器路径覆盖环境变量与 `Window` 档位字段及 UI 切换/徽标，后端与前端统一收口到 `aliasmode-chromium` 原生指纹内核；启动仅保留 `--load-extension`、不再用扩展白名单参数禁用其它扩展，允许在窗口内从 Chrome Web Store 手动安装扩展。
- **移除旧版 JS 指纹注入与 `Adryfish` 内核兼容层**：删除 `whorl inject` 子命令、`whorl open --compat`、旧 monkey-patch 模板与 CDP 暂停点注入器（`whorl-cdp` `inject`/`probe`）；保留 Linux `fcshield` 字体屏蔽与主线极薄 native 零 CDP 握手扩展及退出痕迹清理。

- **精简个人基线（`561f4b0`）**：移除 `whorl-mail`、`whorl-rpa`、Electron `app/desktop/`、`probe/`、`native/` 及 7 个非核心视图，净减 34,920 行，完整版归档至 `origin/archive/full-v1`。
- **迁移 `aliasmode-chromium 159.0.8154.34`（`54065be`、`65f2125`）**：
  - 支持 `.tar.zst` 解压、macOS `.app` 自动发现与安装后 best-effort `xattr -cr`；
  - `whorl verify` 改为解析内核真实 `--fingerprint-explain` 输出（`NativePersona`，含 bytes→GiB 转换），Windows 实测 `10/10` 硬指标通过、零 CDP `open --detach` 419 ms。
- **出口 IP / 时区一键对齐校验（`58719c8`）**：
  - 扩展 `POST /windows/{id}/risk-check`（兼容空 body，保持 62 路由与 `golden.rs`），支持 `{ force, align, overrideManual }`，解析 `ip-api` 返回的 `city` / `timezone` / `isp`，严格走代理不泄漏直连 IP；
  - 窗口行操作、`更多` 菜单与风险标签统一接入「出口 IP 与时区对齐」弹窗（自动探测、对比时区与语言、一键对齐、尊重手工时区并提供显式强制覆盖、运行中提示重启生效）。
- **Tag 自动发包验证**：已按日期+短哈希格式推送首个 Release tag `v0.0.0-20261223.58719c8` 触发多平台安装包构建（运行 `51343513374`）。后续已移除 macOS 软件包构建，发布仅覆盖 Windows 与 Linux。
- **Release 流水线解耦与离线包 `.tar.zst` 支持**：
  - 移除旧 `build-cli` + `build-desktop` 四目标 matrix 与跨阶段 `needs` 依赖，改为 `build-windows`（`windows-latest`）与 `build-linux`（`ubuntu-22.04`）两个独立 job（`timeout-minutes: 90`），每台机器只编译一次 `whorl`；此后统一为单可执行文件 `Whorl`（不再用 sidecar），并移除 macOS 软件包构建任务（`build-macos`）。
  - `publish` 使用 `always() && !cancelled()` 与平台结果检查（任一平台真正 `failure` 时仍拦截），缺平台时仍发布已有平台并在 `latest.json` 的 `notes` 与 `$GITHUB_STEP_SUMMARY` 列出已发布/缺失平台及补发指引；已存在同名 Release 时合并旧 `latest.json` 的 `platforms` 与旧 `SHA256SUMS.txt` 哈希。
  - `offline_bundle: true` 各平台解压分支支持 `.tar.zst`（Linux 安装 `zstd` 优先 `zstd -dc | tar -xf`、Windows `zstd` 解压临时 `.tar` 或 `tar --zstd`/`bsdtar -xf` 回退）。
- **Windows 平台原生适配**（均已下沉至 `app/core-rs`，替代已移除的 Electron `app/desktop` 与 `scripts/build-win.ps1` / `win-install.ps1`）：
  - `whorl-proc` 提供 Win32 Job Object 进程树管理、跨进程排它锁（`LockFileEx`）、`EnumDisplaySettingsW` 主屏物理像素几何探测 `primary_display_geometry()`（读不到才回落 `cssLeak: "unknown"`）与 detach 子进程 `StdInheritGuard`；`whorl-server` 的 `routes_windows_runtime.rs` 接入 `cssLeak` 判定。
  - `whorl-store` 使用 AES-256-GCM + Windows DPAPI 密钥保护及 `main-store.json.lock` 跨进程排它锁；`whorl-launcher` 提供 `runtime.json` 跨进程文件锁、Windows 有头不要求 `DISPLAY`、`--debug-cdp` 显式开关（零 CDP 会话的 CDP 依赖动作返回 `409 cdp_unavailable`），以及无拉丁字形图标字体（`MS Outlook`、`Segoe Fluent Icons`、`Segoe MDL2 Assets`）单列归类避免误报。
  - Windows 字体走 DirectWrite（不读取 `FONTCONFIG_FILE`），`whorl-inject` 的 `fcshield` 面向 Linux fontconfig 藏字体并探测宿主字体文件；默认零 CDP + UI 默认有头（`Settings.headless = false`），手动启动无头通过窗口 `headless=true`（窗口 `headless` 非 null 时优先于全局 `Settings.headless`）、`Settings.headless = true`、`WHORL_WINDOWS_HEADFUL=0`、CLI `whorl open` 默认、`autoOpen` 或 Linux 无 `DISPLAY` 触发（`whorl open --headful` 与 `WHORL_WINDOWS_HEADFUL=1` 用于显式有头）。
  - Windows 常用验证：`.\start.ps1 -Mode web` / `.\stop.ps1`、`.\app\core-rs\target\release\whorl.exe open <窗口id> --debug-cdp --detach`、[`scripts/detectprobe-baseline.ps1`](scripts/detectprobe-baseline.ps1)；安装与打包统一走 GitHub Releases 的 NSIS `.exe` / `portable.zip`，不再使用 HKCU 安装脚本。

---

## 4. 已知未闭合项

1. **第三方检测站与零 CDP 复核**：`aliasmode-chromium 159.0.8154.34` 已完成 L1 离线 E2E（32/32 通过）、`verify-profile-cycles`（250/250 通过）及首轮 debug-CDP 五站基线采集（CreepJS `lies=0` / `headless=0%` / `stealth=0%`、PixelScan `Browser`/`Fingerprint`/`Bot` 全绿、Sannysoft `31/31`、BrowserLeaks Canvas 正常、WebRTC `No Leak`；仅无代理随机时区触发 PixelScan Location/Proxy 红项，以及 CreepJS `fonts 12/51` 较 13/51 基线少 1 个字体待复核）；**尚未完成**生产零 CDP 有头 + 真代理出口对齐下的人工复核。
2. **Linux 实机验证（以及 macOS 源码级支持）**：发布流水线已不再构建 macOS `.dmg` / `.app.tar.gz` 软件包；macOS 的 `xattr -cr`、Widevine EME、`aliasmode-chromium 159` 启动等仅保留源码级/内核级兼容支持，官方发布以 Windows 与 Linux 为准，Linux 无头编解码 / Canvas 与 macOS 实机行为均待实机验收。
3. **OS 级代码签名**：Tauri Updater minisign 密钥对已配置完成（见 §1），后续发版自动签名更新包与 `latest.json`；Windows / Apple OS 级代码签名与公证仍按需延后。
4. **`openapi.rs` golden 同步**：`POST /windows/{id}/risk-check` 新增的 `force` / `align` / `overrideManual` 目前登记在 `body_spec`，但为保持 `testdata/server/openapi.json` 不变，`enrich` 仍输出空对象 schema（实际运行时已生效）。
5. **跨平台多屏体验细节**：多屏 Windows 下 `screen.isExtended` 反映宿主机多屏且上游 `#12` 提示 `--force-device-scale-factor` 菜单偏移。
