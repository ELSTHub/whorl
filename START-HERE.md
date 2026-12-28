# Whorl · 快速上手入口

> **Whorl** 是一个开源（`AGPL-3.0-only`）、零云端依赖的本地优先个人指纹浏览器工作台：
> **Rust 单二进制后端（`app/core-rs`，20 个 crate） + React 19 / Vite 前端控制台（`app/ui`） + Tauri v2 极薄原生桌面壳（`app/desktop-tauri`）；发布时三者整合为单一可执行文件 `Whorl`（Windows 为 `Whorl.exe`）**：默认桌面模式，携带 `CLI` 参数（如 `Whorl CLI list`）进入命令行模式。
>
> - **统一内核与定位**：主力内核为 **`aliasmode-chromium 159.0.8154.113`**（原生 C++ 指纹，默认零 CDP + `native` 握手），同一内核覆盖个人隐私日常（支持窗口内手动安装 Chrome Web Store 扩展）与多账号防关联隔离；后续演进方向为 Agent / Crawler 自动化（零 CDP `extctl` 控制面 + MCP Server）。
> - **默认有头与逐窗口覆盖口径**：Windows / macOS 桌面端 UI 打开窗口默认有头（`Settings.headless = false`），可在窗口「显示模式」或 `Window.headless` 单独指定有头/无头（`null` 跟随全局）；CLI `whorl open`（需 `--headful`）、`autoOpen` 与 Linux 无 `DISPLAY` 环境默认无头。
> - **开发模式与自动更新**：`tauri dev` 标题栏与设置页显示「开发模式」（不显示版本号，HMR 实时热更新）；正式安装包版本号跟随 release tag（`v...`）。「设置 → 内核与更新」可开启「自动更新桌面客户端」（启动时自动检查/下载/验签/安装并重启）或手动「检查更新 → 下载并更新」。
> - **历史归档**：精简前完整版保留在分支 `origin/archive/full-v1`。

---

## 30 秒上手

### 方式一：安装包（推荐）

从 GitHub Releases 下载最新 `v0.0.0-YYYYMMDD.<hash>` tag 对应安装包：

资产命名规则：`Whorl_<版本>_<构建时间>_<类型>_<平台>.<扩展名>`（`<构建时间>` 为提交 UTC 时间，分钟精度；`<类型>` = `cli` / `desktop` / `setup`）。

- Windows：`Whorl_<ver>_<build>_setup_windows-x64.exe`（安装程序）/ `Whorl_<ver>_<build>_desktop_windows-x64.zip`（便携版）/ `Whorl_<ver>_<build>_cli_windows-x64.zip`（命令行版）
- Linux：`Whorl_<ver>_<build>_desktop_linux-x64.AppImage` / `.deb`、`Whorl_<ver>_<build>_cli_linux-x64.tar.gz`

> 发布流水线只构建 Windows 与 Linux 软件包；macOS 软件包（`.dmg` / `.app.tar.gz`）不再构建。

### 方式二：源码启动

```powershell
# Windows (PowerShell 7)
npm --prefix app\ui ci; npm --prefix app\ui run build
cargo build --manifest-path app\desktop-tauri\src-tauri\Cargo.toml --locked --release --features tauri/custom-protocol
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe                          # 默认：桌面模式
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI kernel install 159.0.8154.113
.\start.ps1 -Mode desktop
.\stop.ps1
```

```bash
# Linux / macOS
npm --prefix app/ui ci && npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol
./app/desktop-tauri/src-tauri/target/release/Whorl                               # 默认：桌面模式
./app/desktop-tauri/src-tauri/target/release/Whorl CLI kernel install 159.0.8154.113   # macOS 使用 159.0.8154.34
./start.sh --desktop
./stop.sh
```

---

## 入口文档导航

| 文档 | 内容 |
|---|---|
| [`README.md`](README.md) | 项目主文档：产品定位、架构、安装与安全模型 |
| [`SETUP.md`](SETUP.md) | 环境搭建、`aliasmode-chromium 159` 获取校验、指纹验证与探针 |
| [`STATUS.md`](STATUS.md) | 当前工程基线、Windows 平台说明、CI 策略与未闭合项 |
| [`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md) | Rust 工作区架构、62 路由与加密存储 |
| [`app/ui/README.md`](app/ui/README.md) | React 19 + Vite 控制台说明 |
| [`app/desktop-tauri/README.md`](app/desktop-tauri/README.md) | Tauri v2 极薄原生壳与打包说明 |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | 内核选型实测与演进路线图 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 贡献指南、本地必跑门禁与 PR 规范 |

---

## 架构一览

```text
Whorl(.exe) 单可执行文件（桌面壳 + 内嵌前端 + 后端/CLI）
  ├─ 无参数（默认桌面模式）─ Tauri v2 桌面壳 (app/desktop-tauri)
  │       │ 自举子进程：Whorl CLI serve --ipc <命名管道 / Unix Socket>
  │       ▼
  ├─ Whorl CLI <命令>（命令行模式）─ Rust 后端 (app/core-rs, 20 crates, 62 路由)
  │       │ 桌面版：命名管道 / Unix Socket；独立 CLI serve：回环 HTTP + Bearer API Key
  │       ▼
  └─ aliasmode-chromium 159.0.8154.34 (原生 C++ 指纹内核, 零 CDP native 握手)
```

桌面 WebView 加载 React 19 + Vite 构建产物（`app/ui/dist`，编译期内嵌进可执行文件；3 个页面：窗口管理 / 窗口配置 / 系统设置）。独立的 headless `whorl` 二进制仍可由 `app/core-rs` 工作区构建，供 CI / 自动化与 `whorl ...` 历史调用使用。

---

## 本地自检与门禁

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked
node scripts/check-repo-hygiene.mjs
```

验证真实内核落地与第三方站点判读：

```powershell
# 内部自洽读回（基于 --fingerprint-explain 的 NativePersona，自动起临时 debug-CDP 并关闭）
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI verify 1

# 第三方检测站五站实跑（需显式 debug-CDP，结果写入被 Git 忽略的 app/evidence/detectprobe/）
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```
