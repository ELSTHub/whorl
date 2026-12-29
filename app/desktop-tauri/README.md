# Whorl 桌面壳（Tauri v2 + 内嵌后端/CLI）

`app/desktop-tauri` 负责把桌面壳、React 前端和后端/CLI 编译成**同一个可执行文件** `Whorl`（Windows 为 `Whorl.exe`）。里面没有独立的 `whorl` sidecar 二进制。

它是一个独立于 `app/core-rs` workspace 的 Cargo 工程，通过 Cargo 依赖直接链接 `whorl-cli`。（`app/core-rs` 单独构建出的 `whorl` 二进制只给无头/CI 场景用，桌面壳不会去启动它。）

## 运行模式

| 启动方式 | 模式 | 行为 |
|---|---|---|
| `Whorl`（无参数，或首参数不是 `CLI`） | **桌面模式（默认）** | 打开主窗口、托盘，按需启动更新检查。壳会把自己的镜像再拉一个子进程：`Whorl.exe CLI serve --ipc \\.\pipe\whorl-<hash>`（Unix 上是 `Whorl CLI serve --ipc /tmp/whorl-<uid>/<hash>.sock`）。 |
| `Whorl CLI <command> [args...]`（`CLI` 大小写不敏感） | **命令行模式** | 在本进程直接跑 `whorl_cli::run_main_blocking` 并以它的退出码退出。例如 `Whorl CLI --help`、`Whorl CLI version`、`Whorl CLI list`、`Whorl CLI kernel install 159.0.8154.113`、`Whorl CLI serve --port 52800`。 |
| `Whorl __miniblink-host --config <json>` | 内部子命令 | MiniBlink 宿主入口，不带 `CLI` 也会路由到 CLI。 |

Windows 上 `Whorl.exe` 用控制台子系统编译，所以在 cmd/PowerShell 里跑 CLI 命令能正常等待、走管道、拿退出码；桌面模式启动后会立刻调 `FreeConsole` 关掉黑框。

## 代码模块

都在 `src-tauri/src/` 下：

| 文件 | 职责 |
|---|---|
| `main.rs` | 瘦入口，收集 argv 后调 `whorl_desktop_lib::run_unified` |
| `lib.rs` | 模式分发（`wants_cli` → CLI，否则桌面 `run()`）、启动流程、单实例锁、关窗最小化到托盘策略、退出策略、Updater 插件注册（启动时调用 `commands::spawn_auto_update_if_enabled`） |
| `sidecar.rs` | 内嵌后端子进程管理（名字是历史遗留）：拉自身 `CLI serve` 子进程、通过 IPC 轮询 `/health`、执行 `Whorl CLI apikey --json` 拿 API Key、日志脱敏、重启和退出清理 |
| `backend_proxy.rs` | 把 WebView 的 HTTP 请求转发到命名管道或 Unix Socket |
| `tray.rs` | 托盘图标与菜单（显示主窗口、新建控制窗口、最小化到托盘、重启核心服务、退出） |
| `config.rs` | 读写 `<app_config_dir>/shell-config.json`：`minimizeToTray`、`stopBackendOnExit`（默认 `true`）、`autoUpdate`（默认 `false`，现在含义是「启动时自动检查更新并提示」，不再自动安装）、`updaterProxy`（可选更新代理） |
| `commands.rs` | IPC 命令与更新逻辑：`ui_config`、`set_ui_config`、`backend_info`、`backend_restart`、`open_data_dir`（失败时前端回退到服务端打开并提示原因）、`host_versions`、`open_aux_window`、`check_update`、`install_update`，以及无边框标题栏的 `window_minimize` / `window_toggle_maximize` / `window_is_maximized` / `window_close` / `window_start_dragging` |
| `tests/unified_cli.rs` | 针对编译出的 `Whorl` 二进制的端到端测试：CLI 分发与退出码、`apikey`/`create`/`list`（隔离 `WHORL_HOME`）、`CLI serve` 回环 HTTP、MiniBlink 路由 |

## 编译与本地联调

前端必须先构建，因为 `tauri::generate_context!()` 在编译期把 `app/ui/dist` 嵌进二进制：

```sh
npm --prefix app/ui ci && npm --prefix app/ui run build

# 正式形态：嵌入前端，启用自定义协议
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --release --locked --features tauri/custom-protocol
# 输出：app/desktop-tauri/src-tauri/target/release/Whorl.exe（Linux 为 Whorl）
```

不加 `--features tauri/custom-protocol` 时是开发形态（使用 Tauri 默认 dev 行为和 `devUrl`）。`tauri dev` 和 `tauri build` 会自动带上 `custom-protocol`。`tauri build` 会把二进制改名为 `mainBinaryName`（`Whorl`）。

### Vite HMR 联调

```bash
npm --prefix app/desktop-tauri install
npm --prefix app/ui ci
npm run dev --prefix app/desktop-tauri
```

`tauri.conf.json` 把 `devUrl` 指向 `http://localhost:15173`，`beforeDevCommand` 在 `app/ui` 跑 `npm run dev`（`vite.config.ts` 固定 `port: 15173`、`strictPort: true`，端口冲突时直接报错而非静默漂移）。改 `app/ui/src` 下的代码会热更新。开发构建会把 `localhost:15173` 和 `127.0.0.1:15173` 加进后端的 `WHORL_ALLOW_ORIGINS`。不需要提前编译或复制后端二进制，桌面壳直接拉起自身镜像。

开发模式可与已安装的正式版并行运行：开发构建（`tauri dev` 或不带 `tauri/custom-protocol` 的 `cargo run`）跳过 `tauri_plugin_single_instance` 注册，不创建也不争抢正式版的 `io.whorl.desktop-sim` 互斥锁，无论谁先启动都不会把对方窗口置前后退出。两者数据目录（开发版默认仓库 `data/`，正式版 `%LOCALAPPDATA%\Whorl`）、WebView2 用户数据目录（`<data_dir>/webview`）与后端 IPC 端点（按 `data_dir` 哈希派生）均已隔离。开发模式托盘 tooltip 显示 `Whorl (开发模式)`，主窗口原生标题保持 `Whorl` 不变；正式构建仍照常启用单实例锁。

## 通信与数据目录

- 后端子进程的环境变量 `WHORL_ALLOW_ORIGINS` 设为 `tauri://localhost,http://tauri.localhost,https://tauri.localhost`（开发构建再加 Vite 地址）。
- 桌面 API 默认走私有命名管道（Windows）或 Unix Socket（Linux），WebView 用 `http://whorl-api.localhost`（Windows）或 `whorl-api://localhost`（其它平台）发起请求，由 Tauri 拦截后经本地流转发。
- 外部 Local API / MCP 客户端想直接连桌面版后端时，可在「系统设置 → Local API 与 MCP」卡片图形化开启回环监听（默认 `127.0.0.1:52800`）、查看或重置 API Key 并一键复制 MCP 接入配置；也可在启动壳之前设 `WHORL_DESKTOP_HTTP_ADDR=127.0.0.1:52800`（环境变量覆盖优先级最高），壳会把子进程启动参数变成 `Whorl CLI serve --ipc <endpoint> --ipc-http-addr 127.0.0.1:52800`。这个监听只接受回环地址，鉴权方式同样是 Bearer API Key。不需要桌面窗口时直接跑 `Whorl CLI serve --port 52800`。
- 数据目录优先级：`WHORL_HOME` > `<exe_dir>/whorl.portable` 便携标记 > `<exe_dir>/data` > 开发仓库 `data/` > 系统默认目录（Windows `%LOCALAPPDATA%\Whorl`，Linux `$XDG_DATA_HOME/whorl`）。`WHORL_BIN` 只是遗留变量，不会用来找外部后端。
- Profile 备份包单次导入上限 512 MiB（外加 multipart 开销），桌面边界一次缓冲一个包。需要流式大文件时用独立 HTTP API。
- 后端子进程不挂在关闭即杀的 Job Object 下，壳退出时只处理自己拉起的那个 PID。浏览器窗口在壳退出后可以继续存活；`shell-config.json` 的 `stopBackendOnExit` 决定真正退出时是否停掉内嵌后端。

## 测试门禁

跑壳的 `clippy` / `test` 前确保 `app/ui/dist` 存在（没有就先 `npm --prefix app/ui run build`，或者临时建一个空目录也行，编译期宏只检查目录存在）：

```sh
npm --prefix app/ui run build
cd app/desktop-tauri/src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets --locked --features tauri/custom-protocol -- -D warnings
cargo test --locked --features tauri/custom-protocol
```

`cargo test` 会连同 `tests/unified_cli.rs` 集成测试一起跑（会实际执行编译出的 `Whorl` 二进制）。Linux 下跑这些命令前需要安装 `ci.yml` 里列出的 WebKitGTK 等系统依赖。

## 无边框窗口关闭策略

所有窗口 `.decorations(false)`，背景色 `#F8F9FF`。自定义标题栏可以调 `core:window:*` 权限或上面的 `window_*` 命令。`window_close` 调 `WebviewWindow::close()`，仍然触发 `CloseRequested`，因此 `handle_close_request`（比如 `minimizeToTray` 开启时隐藏主窗口而不是退出）照常生效。

## 打包

`tauri.conf.json` 和 `tauri.bundle.conf.json` 都不声明 `externalBin`。CI 的 `.github/workflows/release.yml` 每个平台只编译一次统一 `Whorl`（`--features tauri/custom-protocol`），然后用同一份产物生成：

- CLI 瘦包（`Whorl_<ver>_<time>_cli_<platform>`）：只有 `Whorl(.exe)` + `LICENSE` + `README.md`；
- Windows 便携版（`..._desktop_windows-x64.zip`）：同样只有这三个文件；
- 桌面安装包：Windows NSIS `.exe` 和 Linux AppImage / `.deb`（由 `tauri build` 加 `tauri.bundle.conf.json` 与 `tauri.ci.conf.json` 打包）。macOS 打包任务已移除。

## 软件更新（Tauri Updater）

Updater 用 minisign 验签更新包，与 Windows Authenticode 代码签名是两回事：

- `tauri.bundle.conf.json` 配了 `plugins.updater.pubkey` 和端点 `https://github.com/ELSTHub/whorl/releases/latest/download/latest.json`。CI 打包时还会合并 `tauri.ci.conf.json`（写入 tag 版本号并按 Secrets 情况设置 `pubkey` / `endpoints`）。
- 签名私钥在 GitHub Secrets `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`，`tauri build` 时生成 `.sig` 文件，Release 的 `publish` 阶段汇总生成签名的 `latest.json`。仓库变量 `WHORL_UPDATER_PUBKEY` 提供公钥。
- `tauri.conf.json` 本身保持空 `pubkey` 和 `endpoints`，这样直接 `cargo run` / `cargo test` 不会去查更新。如果运行时配置的 `pubkey` 或 `endpoints` 为空（或 Updater 插件初始化失败），`check_update` 返回 `{ "available": false, "reason": "updater_not_configured" }`。

### 版本号与开发模式

- 版本号来自 release tag：CI 去掉开头的 `v` 后把完整字符串（如 `0.1.7-20261228.d90c39c`）写进 `tauri.ci.conf.json` 的 `version`。`host_versions` 读 `app.package_info().version`，所以标题栏/关于卡片显示的版本和 Updater 的 `current_version` 一致。
- 开发构建（`tauri::is_dev()`，即 `tauri dev` / 不带 `custom-protocol` 的 `cargo run`）下 `host_versions.dev` 为 `true`，界面显示「开发模式」，`check_update` 和 `install_update` 返回 `reason: "dev_mode"`，启动时也不会检查更新。

### 更新行为（注意：不会自动下载安装）

- **启动时自动检查更新**（「软件更新」卡片里的开关，对应 `shell-config.json` 的 `autoUpdate`，**默认关闭**）：打开后，正式版启动 5 秒后在后台查一次 `latest.json`。发现新版本只发 `whorl://update-available` 事件（含 `version`、`body`、`currentVersion`），前端在标题栏显示新版本提示胶囊，**不会自动下载、安装或重启**。查询失败会发 `whorl://update-progress`（`phase: "error"`）。
- **手动检查与安装**：设置页「软件更新」卡片的「检查更新」调 `check_update`，发现新版本后提示胶囊出现。点击胶囊（或直接进设置）会切到设置页并定位到「软件更新」卡片，确认后触发下载安装（若当前还有运行中的浏览器窗口，会先弹 `UpdateGuardModal` 二次确认）。`install_update` 在事件 `whorl://update-progress` 上推送进度（`downloading` 带 `downloaded`/`total`、`installing`、`error` 带 `message`）。
- **更新代理**：`shell-config.json` 的 `updaterProxy`（界面「更新代理地址（可选）」）支持 `http://`、`https://`、`socks5://`、`socks5h://`，单独用于 Updater 的检查与下载，不影响窗口代理。注意软件更新卡里的这个输入框在全局「禁止切换代理与指纹」开启时处于禁用状态，需要先关掉全局锁才能改它。
- **重启与安装安全**：Windows NSIS `Update::install` 启动安装器后会直接 `std::process::exit(0)`，绕过 Tauri 的 `RunEvent::Exit`，所以 `download_and_install_inner` 在调 `install` 之前会先显式停掉内嵌后端子进程（`Whorl CLI serve`）。非 Windows 平台装完后调 `app.restart()` 重启应用。
