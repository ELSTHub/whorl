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

Whorl 基于 [`aliasmode-chromium`](https://github.com/aliasmode/aliasmode-chromium) 原生指纹内核，为每个窗口提供独立的浏览器配置、指纹和代理出口。数据保存在本机加密存储中，无云端服务，无遥测。

## Features

- 原生 C++ 指纹隔离：Canvas / WebGL / Audio 按种子生成，时区与语言跟随出口 IP
- 每个窗口独立 Profile 和代理，默认锁定代理与指纹防止误改
- 默认零 CDP 运行，通过浏览器扩展握手控制
- 桌面端内置完整 CLI、HTTP API 和 43 个工具的 MCP Server（含网络抓包、回收站与模板/相似度检查）；HTTP 服务自带 `/mcp` Streamable HTTP 路由，本地 AI Agent 直连即可操作浏览器，无需单独启动 MCP 服务
- 加密的 `.whorl` 备份导入导出与多设备同步

## Download

从 [GitHub Releases](https://github.com/ELSTHub/whorl/releases) 下载，支持 Windows x64 和 Linux x64（不提供 macOS 安装包）：

- Windows：`setup` 安装包（`.exe`）、`desktop` 便携包（`.zip`）、`cli` 命令行包（`.zip`）
- Linux：`desktop`（`.AppImage` / `.deb`）和 `cli`（`.tar.gz`）

Windows 安装包未做系统代码签名，SmartScreen 提示时点击「仍要运行」。

## Quick Start

安装后打开应用，按首次启动引导安装默认内核 `aliasmode-chromium 159.0.8154.113`，然后新建窗口即可。

桌面端和命令行共用同一个可执行文件 `Whorl`（Windows 为 `Whorl.exe`）：

```bash
Whorl                                      # 启动桌面端
Whorl CLI --help                           # 查看命令行帮助
Whorl CLI kernel install 159.0.8154.113    # 安装内核
Whorl CLI create --name demo --os windows
Whorl CLI open 1 --detach
```

## Build from source

需要 Rust 1.88+ 和 Node.js 24+。

```powershell
npm --prefix app/ui ci
npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --release --locked --features tauri/custom-protocol

.\app\desktop-tauri\src-tauri\target\release\Whorl.exe
```

Linux 下可执行文件为 `./app/desktop-tauri/src-tauri/target/release/Whorl`。只需要无头后端时运行 `cargo build --manifest-path app/core-rs/Cargo.toml --release --bin whorl`。开发联调、环境变量和已知限制见 [SETUP.md](SETUP.md) 与 [STATUS.md](STATUS.md)。

## Documentation

- [START-HERE.md](START-HERE.md)：快速上手与本地自检
- [SETUP.md](SETUP.md)：环境搭建、内核与运行参数
- [STATUS.md](STATUS.md)：工程状态与已知限制
- [CONTRIBUTING.md](CONTRIBUTING.md)：提交规范与测试门禁
- [CHANGELOG.md](CHANGELOG.md)：更新日志
- [docs/MCP.md](docs/MCP.md)：MCP Server 接入说明
- [docs/VERIFICATION.md](docs/VERIFICATION.md)：指纹验证指南
- [docs/SYNC.md](docs/SYNC.md)：备份与多设备同步
- [app/core-rs/ARCHITECTURE.md](app/core-rs/ARCHITECTURE.md)：后端架构
- [app/desktop-tauri/README.md](app/desktop-tauri/README.md)：桌面壳说明
- [app/ui/README.md](app/ui/README.md)：前端说明
- [docs/ROADMAP.md](docs/ROADMAP.md)：路线图

## License

[AGPL-3.0-only](LICENSE)
