<div align="center">
  <img src="app/desktop-tauri/src-tauri/icons/128x128.png" alt="Whorl logo" width="128" height="128" />
  <h1>Whorl</h1>
  <p>开源、本地优先的个人指纹浏览器工作台</p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0--only-blue.svg" alt="License: AGPL-3.0-only" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg" alt="Platforms" />
    <img src="https://img.shields.io/badge/kernel-AliasMode%20Chromium%20159-blue.svg" alt="Kernel: AliasMode Chromium 159" />
  </p>
</div>

Whorl 当前支持 Windows 和 Linux（暂不支持 macOS 打包与分发），无自有云端，零遥测。

Whorl 基于 [`aliasmode-chromium`](https://github.com/aliasmode/aliasmode-chromium) 原生 C++ 指纹内核运行，使用 Rust 单二进制后端、React 19 控制台和 Tauri v2 桌面壳。发布版把桌面壳、内嵌前端与后端/CLI 合并为**同一个可执行文件 `Whorl`（Windows 为 `Whorl.exe`）**：默认启动桌面模式，携带 `CLI` 参数（如 `Whorl CLI list`）进入命令行模式。环境配置与代理凭据保存在本机加密库中，各窗口拥有独立的浏览器 Profile 和代理出口。

## 功能特性

- **原生指纹隔离**：确定性种子派生指纹，设备、网络、时区和语言自动对齐出口 IP，支持本机 Persona 基线与宿主 GPU 选项。
- **独立环境与代理**：每窗口独立 Profile，支持直连、系统代理、中转模式和出口归属地防泄漏闸门。
- **防误改锁定**：默认开启「禁止切换代理与指纹」，防止运行环境被误换代理或重置指纹，出口对齐不受影响。
- **零 CDP 运行**：默认通过扩展原生握手控制浏览器，不开启调试端口；需要时可显式开启 `--debug-cdp` 用于验证。
- **WebRTC 与权限策略**：三种 WebRTC 策略、定位权限跟随代理坐标、隐藏媒体设备与字体允许列表。
- **备份与同步**：导出 Argon2id + AES-256-GCM 加密的 `.whorl` 归档，支持跨机器导入与自托管密文同步。
- **桌面与自动化**：单可执行文件整合 Tauri 桌面壳（托盘、自动更新、`.whorl` 导入导出）、完整 CLI 与 HTTP API，以及内置 32 个工具的 MCP Server（stdio / Streamable HTTP）。

## 安装

从 [GitHub Releases](https://github.com/ELSTHub/whorl/releases) 下载对应平台的安装包：

发布资产统一命名为 `Whorl_<版本>_<构建时间>_<类型>_<平台>.<扩展名>`：`<版本>` 是完整版本号（不含 `v`），`<构建时间>` 是被构建提交的 UTC 时间（分钟精度，如 `202612271354`），`<类型>` 为 `cli`（命令行版）/ `desktop`（桌面便携版）/ `setup`（安装程序），`<平台>` 为 `windows-x64` / `linux-x64`。发布流水线只构建 Windows 与 Linux 软件包，不再产出 macOS `.dmg` / `.app.tar.gz` 安装包。

- **Windows**：`Whorl_<ver>_<build>_setup_windows-x64.exe`（安装程序；未签名安装包需在 SmartScreen 点击「仍要运行」）、`Whorl_<ver>_<build>_desktop_windows-x64.zip`（便携版）、`Whorl_<ver>_<build>_cli_windows-x64.zip`（命令行版）。
- **Linux**：`Whorl_<ver>_<build>_desktop_linux-x64.AppImage` 或 `.deb`、`Whorl_<ver>_<build>_cli_linux-x64.tar.gz`。

## 快速开始

安装桌面版后打开应用，在首次启动引导中安装内置清单校验的 `aliasmode-chromium 159.0.8154.113` 内核，然后新建窗口即可启动。

默认桌面模式与 CLI 模式（同一个 `Whorl.exe`；Linux / macOS 为 `Whorl`）：

```bash
Whorl                                   # 默认：桌面模式（无参数）
Whorl CLI --help                        # CLI 模式：列出全部命令
Whorl CLI kernel install 159.0.8154.113   # macOS 使用 159.0.8154.34
Whorl CLI check
Whorl CLI create --name demo --os windows
Whorl CLI open 1 --detach
Whorl CLI verify 1
Whorl CLI close 1
Whorl CLI serve --port 52800            # 独立本机 HTTP 服务（无桌面窗口）
```

从源码运行（Rust 1.88+、Node.js 24+）：

```powershell
# 1) 前端产物（内嵌进 Whorl.exe）
npm --prefix app/ui ci && npm --prefix app/ui run build
# 2) 统一可执行文件：桌面壳 + 内嵌前端 + 后端/CLI
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --release --locked --features tauri/custom-protocol
# 3) 默认桌面模式 / CLI 模式
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI kernel install 159.0.8154.113
.\start.ps1 -Mode desktop
```

Linux / macOS 使用 `./app/desktop-tauri/src-tauri/target/release/Whorl`（桌面默认 / `Whorl CLI ...` 命令行）。仅需无头后端时也可单独构建 `cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl`（其 `whorl CLI ...` 同样有效）。桌面端 HMR 联调、环境变量与代理配置见 [SETUP.md](SETUP.md)。

## 安全与隐私

- 存储文件使用 AES-256-GCM 加密，密钥由 Windows DPAPI 或 Unix `0600` 权限保护，桌面壳优先通过命名管道或 Unix Socket 通信。
- HTTP API 除 `/health` 外均要求 Bearer Token 鉴权，日志和 MCP 输出自动脱敏凭据。
- 指纹 OS 强制跟随宿主 OS，跨 OS 伪装会触发 GPU 崩溃。详见 [SETUP.md](SETUP.md)。
- 仓库不包含任何预置代理节点或凭据。

## 已知限制

- 已在 Windows x64 真机验证；Linux 编解码尚未完整实测，macOS 暂不支持。
- 第三方检测站全量基线尚未闭合，`whorl verify` 验证的是内部自洽与参数落地，不等同于外部检测站全绿。
- 部分上游能力受预编译内核限制（媒体设备部分限制、动态电池事件、WebGPU 逐项限额），详见 [VERIFICATION.md](docs/VERIFICATION.md#aliasmode-159-预编译内核的三项边界)。

完整工程状态与未闭合项见 [STATUS.md](STATUS.md)，演进计划见 [docs/ROADMAP.md](docs/ROADMAP.md)。

## 文档

| 文档 | 内容 |
|---|---|
| [START-HERE.md](START-HERE.md) | 快速上手与必跑检查 |
| [SETUP.md](SETUP.md) | 环境搭建、内核获取、运行参数与桌面联调 |
| [STATUS.md](STATUS.md) | 当前工程状态、CI 与已知未闭合项 |
| [docs/MCP.md](docs/MCP.md) | MCP Server 接入与 32 个工具说明 |
| [docs/VERIFICATION.md](docs/VERIFICATION.md) | 指纹分层验证（L0–L3）与内核实测边界 |
| [docs/SYNC.md](docs/SYNC.md) | `.whorl` 加密备份、导入导出与多设备同步 |
| [app/core-rs/ARCHITECTURE.md](app/core-rs/ARCHITECTURE.md) | Rust 后端架构、API 契约与存储设计 |
| [app/desktop-tauri/README.md](app/desktop-tauri/README.md) | Tauri 桌面壳说明 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 路线图与历史归档说明 |

## 参与贡献

欢迎提交 Issue 和 Pull Request。开发规范与本地门禁命令见 [CONTRIBUTING.md](CONTRIBUTING.md)：

```bash
git config core.hooksPath .githooks
```

## License

[GNU Affero General Public License v3.0 only (AGPL-3.0-only)](LICENSE)
