# STATUS · 当前工程状态

本文记录 `main` 分支当前的工程基线、CI/Release 策略和还没做完的事。精简前的完整版（19 crates / 99 路由 / 15 视图 / Electron 壳 / 自编译 `native/` 补丁 / `adryfish 150`）保留在 `origin/archive/full-v1`。

## 1. 基线一览

| 项目 | 现状 |
|---|---|
| 协议 | `AGPL-3.0-only`（`LICENSE`，后端与桌面壳 Cargo.toml 同步声明） |
| 后端 | Rust workspace（`app/core-rs`），MSRV `1.88`，edition `2024`，**20 个 crate**，**82 条路由**（`router.rs` 中 `ROUTES`，含内嵌 MCP `POST /mcp` / `DELETE /mcp`），OpenAPI **56 个 path**（`openapi_spec.json`，`spec()` 再经 `enrich` 补充 schema） |
| 前端 | React 19 + TypeScript + Tailwind + Vite。3 个主视图（窗口管理、扩展管理、系统设置），新建/编辑窗口是 `WindowFormModal` 弹窗；窗口管理工具栏可切到独立回收站视图（`TrashView`）。设置页分「浏览器内核」「常规偏好」「Local API 与 MCP」「软件更新」「关于 Whorl」5 张卡片 |
| 桌面壳 | 单个 `Whorl`（Windows 为 `Whorl.exe`）包含 Tauri v2 壳、前端和后端，没有独立 sidecar。无参数启动桌面模式，壳拉起自身的 `Whorl CLI serve --ipc <endpoint>` 走命名管道或 Unix Socket；首参数 `CLI`（大小写不敏感）进入命令行模式 |
| 默认内核 | `aliasmode-chromium 159.0.8154.113`（`manifest.rs` 中 `DEFAULT_KERNEL_VERSION`），清单内提供 Windows x64 `.zip` 和 Linux x64 `.tar.zst`；保留 `159.0.8154.34` 供老窗口重装。`KernelFlavor` 有 `AliasModeChromium`（默认）和 `MiniBlink`（Windows 嵌入式 DLL 回退）两种 |
| 默认运行方式 | 默认零 CDP（`port=0`，`whorl-extctl` 扩展握手 fail-closed）。`Settings.headless` 默认 `false`，UI 打开窗口默认有头，窗口 `headless` 可单独覆盖。CLI `whorl open`（需 `--headful`）、`autoOpen` 和 Linux 无 `DISPLAY` 默认无头 |
| 指纹噪声与几何 | 新建普通窗口 `fingerprintNoise` 默认 `true`（`defaults.rs`），下发裸 `--fingerprint-noise`，`WHORL_KERNEL_NOISE` 可覆盖。未指定屏幕预设时也显式下发同一对的屏幕宽高和 DPR，窗口位置不会超出实际屏幕；宿主设备画像（字体白名单/隐藏媒体设备）走 `--apostate-profile` 里的宿主屏幕参数 |
| 代理与指纹锁 | `lockProxyFingerprint` 默认开启，拦截改绑代理、改指纹快照、重置指纹等操作（`409 proxy_fingerprint_locked`）。窗口表单可临时解锁当前窗口代理。「常规偏好」里的「默认代理」供扩展商店临时窗口使用，和全局锁无关 |
| 出口 IP 变化确认 | 打开窗口时若检测到当前出口 IP 与上次记录不同且未跳过风险检查，返回 `409 exit_change_confirm`（附 `fromIp`/`toIp`），前端弹确认后带 `confirmExitChange: true` 重试，先对齐时区语言再启动 |
| 内核下载与升级 | 下载先落到暂存目录，校验和解压完成后原子替换正式目录。支持任务取消（`/kernel/download/{jobId}/cancel`）和失败原因展示，取消或失败清理 `.part` 和临时解压目录。老窗口保留原内核版本，可在设置中确认升级并重开 |
| 存储 | AES-256-GCM 加密存储（`<home>/main-store.json`），Windows DPAPI / Unix `0600` 保护密钥，跨进程排它文件锁 |
| 持久化与版本号 | `tauri dev` 下 `host_versions.dev` 为 `true`，界面显示「开发模式」，`check_update` / `install_update` 返回 `dev_mode`。正式包版本号取 tag 去掉 `v` 后的完整字符串（如 `0.1.7-20261228.d90c39c`） |
| 桌面客户端更新 | 走 Tauri Updater + GitHub Release `latest.json`（minisign 验签）。「软件更新」卡片里「启动时自动检查更新」（`shell-config.json` 的 `autoUpdate`，默认 `false`）开启后，正式包启动 5 秒后检查更新，**只在顶部提示新版本**（事件 `whorl://update-available`），不自动下载或重启。点提示胶囊跳到「软件更新」卡片，手动点「检查更新」→ 下载安装，下载前若有运行中的浏览器窗口会先弹保护提示。支持配置 `updaterProxy`（http/https/socks5/socks5h，锁开启时输入框禁用） |

## 2. GitHub Actions 工作流

仓库 `.github/workflows/` 下有 3 个 workflow：

### `ci.yml`（CI）

- 触发条件：所有 `push`（忽略 `v*.*.*` tag）、所有 `pull_request`、手动 `workflow_dispatch`。**没有单独的 macOS job**（`dcd6d40` 已移除 macOS CI）。
- `changelog` job（`ubuntu-latest`）：跑 `node --test scripts/changelog.test.mjs` 单测，再用 `scripts/check-changelog.mjs` 校验提交区间的格式（PR 取 `base..head` 并考虑 PR 标题/正文）。
- `windows` 和 `linux` 两个 job（`windows-latest` / `ubuntu-latest`，各 45 分钟超时）都跑同一套步骤：
  - 前端 `npm ci`、`typecheck`、`test`、`build`（产出 `app/ui/dist`）
  - `app/core-rs`：`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace`
  - 桌面壳（Linux 先装 WebKitGTK 等系统依赖）：`cargo fmt --check`、`cargo clippy --features tauri/custom-protocol -D warnings`、`cargo test --features tauri/custom-protocol`
  - `node scripts/check-repo-hygiene.mjs`（许可证、敏感路径/密钥、二进制和 JS/MJS 语法检查）
  - 仅 Windows job 额外跑全部 PowerShell 脚本的 AST 语法解析

### `fingerprint-verify.yml`（指纹硬门禁）

- 触发条件：`push` 到 `main`、所有 `pull_request`（`l1-kernel-e2e` 和 `l2-sites-baseline` 无条件跑，没有路径过滤）、`release.yml` 通过 `workflow_call` 调用（如调用方启用）、每周一 03:00 UTC 定时、手动触发。
- 内核固定 `159.0.8154.113`，缓存在 runner 的 `vendor/` 下。
- `l1-kernel-e2e`（`windows-latest`）：构建 `whorl` 和 `whorl-detectprobe`，跑 `verify-fingerprint-e2e.ps1 -Mode full`，再跑离线基准门禁 `node scripts/verify-benchmark-gate.mjs`（`WHORL_WINDOWS_HEADFUL=0` 无头运行）。
- `l2-sites-baseline`（`windows-latest`）：设置 `WHORL_SWIFTSHADER=1`（GitHub runner 无物理 GPU），调 `verify-fingerprint-gate.ps1 -Mode l2` 跑 5 站门禁。豁免规则：`pixelscan.proxy`（出口 IP 信誉）恒豁免；`creepjs.fonts` 或 `pixelscan.fingerprint` 红时会现场拉起无指纹裸核对照，若加载字体数不低于裸核、或裸核自身也报 Masking，则对应项豁免（`pixelscan.verdict` 仅由非豁免红项决定）。其余红项或任何 `errors` 都会判失败。`WHORL_TEST_PROXY` secret 可选。
- `upstream-drift`（`ubuntu-latest`，只在定时或手动触发时跑）：执行 `scripts/verify-benchmark-upstream-drift.mjs` 对比上游公开基准 JSON 和方法页的事实字段（期次、条目 ID、权重、哈希等）。发现规则差异（退出码 2）时自动新建或更新带 `upstream-benchmark-drift` 标签的 Issue，网络失败（退出码 1）直接报错而不误报漂移。

### `release.yml`（打包发布）

- tag `v*.*.*` push 或 `workflow_dispatch` 触发。拆为 `build-windows` 和 `build-linux` 两个互相独立的 job，每个平台只编译一次统一 `Whorl`，同一份产物分别打 CLI 瘦包、便携 zip 和 NSIS/AppImage/deb。
- 不构建 macOS 包。`publish` 允许在部分平台缺失时发布已有产物并在 Release notes 说明，重跑单平台时会合并旧的 `latest.json` 和 `SHA256SUMS.txt`。
- 发布前检查 `CHANGELOG.md` 有对应基础版本号的非空段落。Tauri Updater minisign 签名密钥已配置，Windows OS 级代码签名（Authenticode）未配置时不影响出包。

## 3. 本地 Git 钩子（`.githooks/`）

`npm install`（根目录或 `app/ui`）或 `node scripts/setup-git-hooks.mjs` 会把 `core.hooksPath` 设为 `.githooks`，提交模板设为 `.gitmessage.txt`。

| 钩子 | 做什么 |
|---|---|
| `pre-commit` | 跑 `check-repo-hygiene.mjs --staged`；暂存了 `.rs` 文件时跑 `cargo fmt --check`；暂存了 `.ps1` 时做 PowerShell AST 解析；**暂存改动碰到指纹相关文件**（`whorl-kernel` / `whorl-launcher` / `whorl-fpgen` / `whorl-model` / `whorl-proc`、`app/core-rs/Cargo.toml` / `Cargo.lock`、`WindowFormModal.tsx` 或 `scripts/verify-benchmark-gate.mjs`）时，自动重编 debug `whorl` 并运行 `node scripts/verify-benchmark-gate.mjs`（无头运行） |
| `commit-msg` | 校验 Conventional Commits 标题和中文 `Changelog:` 行（`feat`/`fix`/`perf`/`security` 必填） |
| `pre-push` | 推送非删除引用前运行 `scripts/verify-fingerprint-gate.ps1 -Mode all`（L1 离线 E2E + L2 五站门禁，脚本内部强制 `WHORL_WINDOWS_HEADFUL=0` 全程无头）。需要本机装好内核 `159.0.8154.113`、PowerShell 7，以及 release 版的 `whorl(.exe)` 和 `whorl-detectprobe(.exe)` |

本地钩子可以用 `--no-verify` 跳过，但 CI 上的 changelog、L1/L2 检查绕不过（L2 外站结果受网络与站点改版影响）。提交信息里不要写 `Claude` 或 `Co-Authored-By: Claude` 尾注。

## 4. 近期落地的改动（按时间倒序）

- **2026-12-28**：
  - 内嵌 MCP HTTP 端点 `/mcp`：`whorl-server` 路由表新增 `POST /mcp` 与 `DELETE /mcp`（Streamable HTTP，复用主 API 的 Host → CORS → Bearer api-key 鉴权），本地 AI Agent 直接连接 `http://127.0.0.1:52800/mcp` 即可用 MCP 协议操作浏览器，无需额外启动 `whorl mcp`；为消除循环依赖，将 `whorl-mcp` 原先对 `whorl-server` 的依赖下沉为共享模块（`whorl-model::lock` / `country` / `proxyvalidate`、`whorl-launcher::risk` / `window_patch`、`whorl-net::worker`），`whorl-mcp` 不再依赖 `whorl-server`。
  - 默认内核定为 `159.0.8154.113`，老窗口保持原版本、手动确认升级（`dcd6d40`）。同一提交移除了 macOS CI job 和发布 tag 在 `fingerprint-verify.yml` 上的重复触发。
  - 原子绑定窗口代理、加固导入导出/内核/发布流程（`d90c39c`）。
  - 内核下载改为暂存后替换、支持取消与失败常驻提示；出口 IP 变化二次确认并对齐时区语言；「打开数据目录」失败时回退服务端打开（`3ca40b2`）。
  - 新建窗口默认开指纹噪声，新增离线基准门禁 `verify-benchmark-gate.mjs` 并接进 `pre-commit` 和 L1 CI（`dc8d369`）。
  - 软件更新拆成独立卡片，「启动时自动检查更新」只提示不自动重启，顶部新版本提示胶囊可跳转定位（`6d4bab4`）。
  - 修正屏幕宽高、DPR 与窗口位置一致性，pre-commit 基准门禁和 L1 门禁改为无头运行不再弹窗（`08d0536`）。
  - 新增每周上游基准规则漂移检查 `upstream-drift`（`cfd0512`）。
- **2026-12-27**：桌面壳、前端和后端合并成单个 `Whorl` 可执行文件（`f0567b6`）；发布产物命名改为 `Whorl_<ver>_<build>_<kind>_<platform>`；移除 macOS 打包。
- **2026-12-25 至 26**：默认锁定代理与指纹；接入本地 IPC、`extctl` 零 CDP 握手、Persona 采集/本机基线、`.whorl` 加密备份与密文同步、MCP 32 工具、窗口拖拽排序/置顶与全局扩展库。

## 5. 还没闭合的事

1. **生产零 CDP 真代理人工复核（L3）**：L1 离线 E2E、基准门禁和历史五站数据都有过通过记录，但长期稳定结论仍依赖真代理出口下的生产零 CDP 人工对照和持续 Diff（站点规则随时会变，`upstream-drift` 只盯基准规则变动）。
2. **Linux 实机表现**：流水线能编出 Linux 包，但编解码（H.264/AAC 等）、无头 Canvas 和多屏行为还没在真 Linux 桌面做完整验收。macOS 只保留部分源码兼容，不提供安装包和 CI 保证。
3. **OS 级代码签名**：桌面自动更新包已有 minisign 签名，但 Windows Authenticode 证书没配，用户首次运行安装包仍会遇到 SmartScreen 提示。
4. **部分内核能力边界**：上游预编译内核 `159.0.8154.113` 在部分媒体设备配额、动态电池事件、WebGPU 逐项限额上有限制；另外开启 `--fingerprint-noise` 会同时给 `measureText()` 加非 `1/256 px` 对齐的微缩放（上游无独立子开关），触发 AliasMode 检测站「文字宽度增长不均匀」（`-30`）及 FingerprintJS Pro `fp-tampering` 告警——当前通过 UI「内核能力 → 指纹噪声」受控开关按窗口用途分流，并持续跟踪上游修复或后续第二内核方案（详见 [VERIFICATION.md](docs/VERIFICATION.md#4-上游内核的已知边界)）；Windows 多屏下 `screen.isExtended` 和 DPI 缩放菜单偏移属于上游已知项。
5. **超大源文件拆分**：`whorl-launcher/src/{open,verify}.rs`、`whorl-server/src/routes_misc.rs` 仍然偏大，维护性重构排在后面。
