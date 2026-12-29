# Whorl · 快速上手

Whorl 是本地优先的个人指纹浏览器工作台（`AGPL-3.0-only`），代码分三块：

- `app/core-rs`：Rust 后端，20 个 crate、82 条 HTTP 路由。
- `app/ui`：React 19 + Vite 前端。
- `app/desktop-tauri`：Tauri v2 桌面壳。

发布时这三块编译进同一个可执行文件 `Whorl`（Windows 为 `Whorl.exe`）。直接运行打开桌面端，第一个参数是 `CLI`（如 `Whorl CLI list`）时进入命令行模式。

几个常用默认行为：

- **内核**：默认 `aliasmode-chromium 159.0.8154.113`，零 CDP 运行，窗口内可以从 Chrome 商店手动装扩展。
- **有头还是无头**：桌面端 UI 打开窗口默认有头（`Settings.headless = false`）。窗口表单里的「显示模式」可以对单个窗口覆盖（`null` 跟随全局）。CLI `whorl open`（要加 `--headful` 才有头）、创建时的 `autoOpen` 和 Linux 没有 `DISPLAY` 的环境默认无头。
- **指纹噪声**：新建普通窗口默认开启 `fingerprintNoise`，下发裸参数 `--fingerprint-noise`。开启「隐藏媒体设备」会自动关掉它并清空屏幕预设。
- **锁定与出口变化**：「禁止切换代理与指纹」默认开启。打开窗口时如果检测到出口 IP 变了，会返回确认提示，确认后先对齐时区语言再启动。
- **开发与更新**：`tauri dev` 标题栏和「关于」里显示「开发模式」，不检查更新。正式版在「设置 → 软件更新」检查更新；「启动时自动检查更新」打开后，启动时只检查并在顶部显示新版本提示，点击跳到软件更新卡片手动下载安装，不会自动重启。
- **历史版本**：精简前的完整版（旧 Electron 壳、自编译补丁等）在分支 `origin/archive/full-v1`。

## 跑起来

### 用安装包（推荐）

从 GitHub Releases 下载最新 `vX.Y.Z-YYYYMMDD.<hash>` tag 对应的包：

- Windows：`..._setup_windows-x64.exe`（安装）、`..._desktop_windows-x64.zip`（便携）、`..._cli_windows-x64.zip`（命令行）。
- Linux：`..._desktop_linux-x64.AppImage`、`.deb`、`..._cli_linux-x64.tar.gz`。

### 从源码运行

先装 Rust 1.88+、Node.js 24+，Windows 建议用 PowerShell 7。

```powershell
# Windows
npm --prefix app/ui ci
npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe                          # 桌面端
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI kernel install 159.0.8154.113
.\start.ps1 -Mode desktop
.\stop.ps1
```

```bash
# Linux
npm --prefix app/ui ci && npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol
./app/desktop-tauri/src-tauri/target/release/Whorl
./app/desktop-tauri/src-tauri/target/release/Whorl CLI kernel install 159.0.8154.113
./start.sh --desktop
./stop.sh
```

想边改前端边看效果，用 HMR 模式：`npm --prefix app/desktop-tauri install` 后执行 `npm run dev --prefix app/desktop-tauri`。

## 界面结构

前端有 3 个主视图，通过底部 Dock 或顶部导航切换（对应 hash 为 `#/windows`、`#/extensions`、`#/settings`）：

- **窗口管理**（`WindowsWorkbench`）：窗口列表、分组搜索、批量启停、导入导出 `.whorl` 备份、出口对齐检查、模板与相似度检查，工具栏「回收站 N」按钮可切到独立回收站视图（`TrashView`，支持恢复、彻底删除和清空）。新建和编辑窗口打开的是 `WindowFormModal` 弹窗（`#/windows/new` 也会弹出新建窗口），不是独立路由页。
- **扩展管理**（`ExtensionsView`）：全局扩展库、Chrome 商店安装、绑定到窗口。
- **系统设置**（`SettingsView`）：5 张卡片，从上到下依次是「浏览器内核」「常规偏好」「Local API 与 MCP」「软件更新」「关于 Whorl」。顶部出现新版本提示胶囊时，点它会跳到设置页并定位到「软件更新」。

## 文档导航

| 文档 | 内容 |
|---|---|
| [README.md](README.md) | 产品简介、安装包和快速开始 |
| [SETUP.md](SETUP.md) | 依赖、内核校验、参数与桌面联调 |
| [STATUS.md](STATUS.md) | 当前工程状态、CI 和未完成项 |
| [app/core-rs/ARCHITECTURE.md](app/core-rs/ARCHITECTURE.md) | 后端架构、82 条路由和存储格式 |
| [app/ui/README.md](app/ui/README.md) | 前端目录、视图和开发命令 |
| [app/desktop-tauri/README.md](app/desktop-tauri/README.md) | 桌面壳模块、更新和打包 |
| [docs/VERIFICATION.md](docs/VERIFICATION.md) | L0–L3 指纹验证和基准门禁 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 路线图和内核选型记录 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 提交规范、钩子和 PR 要求 |

## 架构简图

```text
Whorl(.exe)（桌面壳 + 前端 + 后端/CLI 同一个文件）
  ├─ 无参数（桌面模式）→ Tauri v2 桌面壳 (app/desktop-tauri)
  │       │ 拉起自身子进程：Whorl CLI serve --ipc <命名管道 / Unix Socket>
  │       ▼
  ├─ Whorl CLI <命令>（命令行模式）→ Rust 后端 (app/core-rs，20 crates，82 条路由)
  │       │ 桌面模式走命名管道 / Unix Socket；单独 serve 走 127.0.0.1 回环 HTTP + Bearer Key
  │       ▼
  └─ aliasmode-chromium 159.0.8154.113（原生 C++ 指纹内核，默认零 CDP 握手）
```

`app/core-rs` 也能单独编出无头用的 `whorl` 二进制，CI 和指纹测试脚本主要用它。

## 本地自检

提交前常用的检查命令（前端 `app/ui/dist` 要先构建）：

```powershell
npm --prefix app/ui run typecheck
npm --prefix app/ui run test
npm --prefix app/ui run build

cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked

cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked --features tauri/custom-protocol -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --features tauri/custom-protocol

node scripts/check-repo-hygiene.mjs
```

真内核验证和第三方检测站测试：

```powershell
# 读回内核 --fingerprint-explain 比对（自动开临时 debug-CDP 后关闭）
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI verify 1

# 离线基准门禁（14 分防关联、已知答案绘图、字宽等）
node scripts/verify-benchmark-gate.mjs

# 第三方检测站基线（结果写到被 Git 忽略的 app/evidence/detectprobe/）
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```
