# SETUP · Whorl 本地环境搭建

本仓库**只放源码与文档**。指纹内核（约 477 MB）、Electron 运行时、本地研究证据、运行时数据与发布产物全部排除在 Git 之外，需在本地按本文配置或由程序按需下载。

---

## 〇、先记住几条

1. **后端是纯 Rust（`app/core-rs`）。** Cargo workspace 在 `app/core-rs/Cargo.toml`（MSRV 1.88，edition 2024），所有 `cargo build / test` 均在 `app/core-rs` 下执行或传 `--manifest-path app/core-rs/Cargo.toml`。
2. **内核位置由 `whorl kernel path` 决定。** 启动脚本与后端共享同一套路径解析逻辑；找不到内核时服务仍能起（指纹能力退化），但 `verify` 会失败。
3. **Electron 运行时需分两步安装。** 先装 `probe/npm`（Electron 运行时），再装 `app/desktop`（壳依赖，指向前者）。如只需 Web 控制台（`--web`），可跳过 Electron 安装。
4. **默认是生产零 CDP + 默认无头。** `whorl open` / `serve` 默认不分配调试端口；`verify`、RPA、窗口排列、Agent 的 CDP 依赖动作在零 CDP 窗口上会被拒绝（HTTP verify / RPA / arrange 为 `409 cdp_unavailable`；Agent `execute` 以 `ok:false` 返回同类错误）。需要调试端口时显式 `--debug-cdp`（桌面壳为 `WHORL_DESKTOP_DEBUG_CDP=1`）。Windows 与 Linux 环境窗口均默认无头；有头为会话级 opt-in：`WHORL_WINDOWS_HEADFUL=1`、`--headful-windows` 或 `whorl open --headful`（Windows 有头 open 会带 `cssLeak`，几何未知时为 `"unknown"`）。

---

## 一、依赖清单与安装

| 组件 | 本地预期路径 | 大小 | 获取方式 |
|---|---|---|---|
| **指纹内核** `chrome` / `chrome.exe` | `<项目根>/vendor/ungoogled-chromium-150.0.7871.186-…/` | 约 450–733 MB（整目录） | 见 §二（手动放入 / `whorl kernel install` / 环境变量） |
| Electron 运行时（桌面壳可选） | `probe/npm/node_modules/electron` | 约 235 MB | 见 §一.1 |
| 桌面壳依赖 `ws`（桌面壳可选） | `app/desktop/node_modules` | 约 60 KB | 见 §一.1 |
| 前端无依赖 | `app/ui` | — | 零构建原生 ESM，不需要 `npm install` |
| Rust 工具链 | `rustup` stable（MSRV 1.88，edition 2024） | — | `rustup default stable`；依赖锁见 `app/core-rs/Cargo.lock` |

### 1. Electron 运行时（仅使用桌面壳时需要，顺序不能反）

`app/desktop/package.json` 将 `electron` 声明为 `file:../../probe/npm/node_modules/electron`。仓库内已入库 `probe/npm/package.json` 与 `probe/npm/package-lock.json`（`node_modules` 不入库）：

```bash
# 1) 先装 probe/npm（lock 已入库，npm ci 可复现）
cd probe/npm && npm ci

# 2) 再装桌面壳依赖（ws + 指向 probe/npm 的 electron 链接）
cd ../../app/desktop && npm install

# 3) 验证（Linux/macOS 为 dist/electron，Windows 为 dist/electron.exe）
./node_modules/electron/dist/electron --version
```

`npm ci` 若未自动拉取 Electron 二进制（约 235 MB），可手动触发 `install.js`（国内网络可配置镜像）：

```bash
cd probe/npm/node_modules/electron
node install.js                                                            # 官方源
ELECTRON_MIRROR=https://npmmirror.com/mirrors/electron/ node install.js    # 或镜像
```

下载物缓存在 `~/.cache/electron/`，重装不会重复下载。

---

## 二、内核获取与校验

### 1. 目录结构

将上游预编译内核整包解压至项目根目录下的 `vendor/`，解析器按版本排序取最高版本：

- **Linux x64**：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`（整目录含 `.so` / `.pak` / `icudtl.dat` / `locales/` 等，约 733 MB；主程序 `chrome` 约 476.6 MiB / `499,794,496 B`）
- **Windows x64**：`vendor/ungoogled-chromium_150.0.7871.186-1.1_windows_x64/chrome.exe`（整目录含 `chrome.dll` / 全部 `*.dll` / `*.pak` / `locales/` 等，约 454 MB）

缺任何配套 `.dll` / `.so` / `.pak` 都会导致内核无法启动，**务必整包解压，不要只复制单个可执行文件**。

解析器会从「二进制所在目录」和「工作目录」分别向上查找包含 `app/core-rs/Cargo.toml`（或打包态 `resources/vendor`）的项目根，因此仓库克隆到任意路径均可自动识别。

### 2. 查询当前解析结果与优先级

```bash
./app/core-rs/target/release/whorl kernel path        # 打印当前解析到的内核路径
./app/core-rs/target/release/whorl check              # 运行环境与内核自检
```

解析优先级定义在 `app/core-rs/crates/whorl-launcher/src/kernelpath.rs`：

| 顺序 | 来源 | 说明 |
|---|---|---|
| 1 | `WHORL_KERNEL` | 显式**文件**路径，最高优先 |
| 2 | `WHORL_KERNEL_DIR` | 显式**目录**：`<dir>/chrome(.exe)` 或 `<dir>/*/chrome(.exe)` |
| 3 | `<home>/kernel/*/chrome(.exe)` | `whorl kernel install` 的落点（`<home>` 默认 `<项目根>/data`） |
| 4 | `vendor/*/chrome(.exe)` | 随项目根目录放置；向上查找并取最高版本 |
| 5 | Playwright 的 chromium | 兜底，**无指纹 patch**，仅可用于流程连通测试 |

### 3. 获取方式（三选一）

```bash
# A. 从上游 release 手动下载（挑选 150.0.7871.186 对应平台包，整包解压到 vendor/）
#    https://github.com/adryfish/fingerprint-chromium/releases

# B. 使用内置内核管理器（URL / sha256 / 字节数钉死在 app/core-rs/crates/whorl-kernel/src/manifest.rs）
whorl kernel list         # 查看可安装版本
whorl kernel install      # 下载校验并安装到 <home>/kernel/<版本>/

# C. 内核已存放在磁盘其他位置（不重复复制）
export WHORL_KERNEL=/abs/path/to/chrome
```

如需从 Chromium 官方源码自行应用 Whorl Native C++ 补丁构建内核，见 [`native/README.md`](native/README.md) 与 `scripts/build-whorl-kernel.ps1`。

### 4. Linux 内核原件校验参考

```bash
cd vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux
stat -c%s chrome          # 期望 499794496
sha256sum chrome          # 期望 ada6fa284fa1e4cbc6279c63fcf8fa1068d7df0e337ef4889314da1f0fbfc9ae
./chrome --version        # 期望 Chromium 150.0.7871.186
```

Windows 归档校验值钉死在 `app/core-rs/crates/whorl-kernel/src/manifest.rs`（`whorl kernel install` 会自动流式校验 SHA-256）。

---

## 三、构建与运行

### Linux / macOS

```bash
# 1. 编译 Rust 后端（首次 release 构建约 2 分钟）
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl

# 2. 启动
./start.sh              # 桌面壳（无 DISPLAY 自动拉起 Xvfb）
./start.sh --web        # Rust API + 静态前端
./start.sh --serve      # 仅前台运行 API
./start.sh --port 8080 --home /tmp/whorl-home

# 3. 停止全部本机进程
./stop.sh
```

### Windows (PowerShell 7)

```powershell
# 1. 编译 Rust 后端
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl

# 2. 启动
.\start.ps1 -Mode web    # Rust API 自托管 app/ui 静态前端
.\start.ps1              # Electron 桌面壳
.\start.ps1 -Mode serve  # 仅前台运行 API

# 3. 停止
.\stop.ps1
```

#### Windows 目录分发与本地安装 / 卸载

`scripts/build-win.ps1` 会构建 Rust release 二进制并将 `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\` 整目录复制到分发包 `dist\whorl-win32-x64\resources\vendor\`（`-SkipKernel` 仅用于开发态跳过复制，不可与 `-Zip` 同用）：

```powershell
# 1) 构建目录分发版 + zip（含内核与 sha256）
.\scripts\build-win.ps1 -Zip

# 2) 安装到 %LOCALAPPDATA%\Programs\whorl（覆盖旧版加 -Force，安装后启动加 -Run）
.\scripts\win-install.ps1 -Force -Run

# 3) 卸载（默认清理安装目录与 %APPDATA%\whorl；加 -KeepData 可保留 %APPDATA%\whorl）
.\scripts\win-uninstall.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl"
```

核验安装结果：

```powershell
$whorlHome = Join-Path $env:LOCALAPPDATA 'Programs\whorl'
Test-Path -LiteralPath "$whorlHome\resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\chrome.exe"  # True
Test-Path -LiteralPath "$whorlHome\resources\app\core\bin\whorl.exe"                                             # True
```

---

## 四、测试、第三方检测探针与 CI 门禁

### 1. 本地全量门禁（无需内核与外网）

与 [`.github/workflows/ci.yml`](.github/workflows/ci.yml)（Windows + Linux 双平台）保持一致：

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
node app/desktop/tools/test-cdp-defaults.js
node native/verify-patches.mjs --selftest
node scripts/check-repo-hygiene.mjs
```

> 说明：普通 `cargo test` 会自动跳过依赖真实 `vendor/` 内核、外网或已开启 `--debug-cdp` 端口的 `#[ignore]` 活体用例。启用本地提交前检查请运行 `git config core.hooksPath .githooks`（详见 [`CONTRIBUTING.md`](CONTRIBUTING.md)）。

### 2. 第三方检测探针（`whorl-detectprobe`）

`app/core-rs/crates/whorl-detectprobe` 提供 8 项独立启发式自检与 `sites` 子命令（通过 CDP 访问 creepjs / pixelscan / sannysoft / browserleaks-canvas / browserleaks-webrtc 并保存站点原始判读 JSON）：

```powershell
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```

**采集前提（显式 opt-in）**：生产默认零 CDP（`port=0`）无法被 CDP 探测，需先显式 `whorl open <窗口id> --debug-cdp --detach`（或 `whorl serve --debug-cdp`）。采集脚本默认将原始 JSON 写入被 Git 忽略的 `app/evidence/detectprobe/<KernelVersion>/<UTC时间戳>.json`。由于 `--debug-cdp` 会改变被测面（暴露调试端口并走旧带标记扩展路径），**debug 臂结果不等价于生产零 CDP**。

### 3. Native 补丁验证与构建前提

[`native/README.md`](native/README.md) 包含面向 Chromium `150.0.7871.186` 的 6 个待构建补丁（`native/patches/0001..0006`）。离线验证与构建前提检查：

```powershell
node native/verify-patches.mjs --selftest
pwsh -NoProfile -File .\scripts\build-whorl-kernel.ps1 -CheckOnly
```

完整自编 Chromium 内核需要 Visual Studio 2022 Build Tools、`depot_tools` 与 **≥ 150 GB** 可用磁盘空间；未编译前运行态仍使用 `vendor/` 内核 + 扩展注入。

---

## 五、仓库排除项说明

| 排除路径 | 理由 |
|---|---|
| `vendor/` | 第三方 Chromium 二进制（450–733 MB），超出 GitHub 单文件限制 |
| `dist/` | 构建与发布产物，改由 GitHub Releases 分发，不随源码提交 |
| `app/core-rs/target/` | Rust 编译产物，`cargo build` 可重建 |
| `probe/npm/node_modules/`、`app/desktop/node_modules/` | Node / Electron 依赖，`npm ci` / `npm install` 可重建 |
| `data/`、`profiles/` | 运行时本地加密存储与浏览器 Profile（含本机密钥，严禁入库） |
| `logs/`、`app/evidence/`、`artifacts/`、`.tmp/` | 运行日志、本机采集原始证据与临时构建缓存 |

完整规则见 [`.gitignore`](.gitignore)。
