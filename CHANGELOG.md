# 更新日志

## 0.1.6

### 新功能与改进

- **单可执行文件**：桌面壳、内嵌前端与后端/CLI 合并为同一个 `Whorl`（Windows 为 `Whorl.exe`）可执行文件，不再需要独立的 `whorl` sidecar 二进制。
- **默认桌面模式**：不带参数运行 `Whorl` 即进入桌面模式；桌面壳以自身镜像的 CLI 模式（`Whorl CLI serve --ipc <endpoint>`）启动内嵌后端，命名管道 / Unix Socket 通信、托盘、单实例锁、Updater 与 `WHORL_DESKTOP_HTTP_ADDR` 可选回环监听均保持不变。
- **CLI 模式**：携带首参数 `CLI`（大小写不敏感）进入命令行模式，例如 `Whorl CLI --help`、`Whorl CLI version`、`Whorl CLI list`、`Whorl CLI serve --port 52800`；独立构建的 `whorl` 也接受 `whorl CLI ...` 形式。
- **Windows 控制台体验**：`Whorl.exe` 采用控制台子系统，CLI 模式下在 PowerShell / cmd 中可直接等待、捕获输出管道并透传退出码；桌面模式启动后立即释放自身控制台（`FreeConsole`），不残留黑框。
- **发布产物精简**：发布流水线每目标只构建一次统一可执行文件（`--features tauri/custom-protocol` 内嵌前端）；CLI 瘦包与 Windows 便携版只含单个 `Whorl(.exe)`，不再打包 `whorl-<target-triple>` sidecar；`tauri-build` 升级到 2.8.1，使测试二进制同样链接 Common Controls v6 应用清单，修复测试进程 `STATUS_ENTRYPOINT_NOT_FOUND`。
- **移除 macOS 软件包构建**：发布流水线删除 `build-macos` job（`aarch64-apple-darwin` / `x86_64-apple-darwin` 的 `.dmg`、`.app.tar.gz` 与 CLI 包）及其 Apple 签名/公证与 `MACOS_*` 内核离线变量；`workflow_dispatch` 的 `platforms` 选项收敛为 `all` / `windows,linux` / `windows` / `linux`；`latest.json` 与发布说明只保留 Windows / Linux 平台条目。macOS 的源码级构建与内核兼容能力保留，但官方发布不再产出 macOS 安装包。

## 0.1.5

### 新功能与改进

- 窗口页支持按住手柄拖拽调整顺序，置顶按钮与右键菜单支持置顶/取消置顶，重启后保留顺序。
- 商店安装的扩展统一收入全局扩展库：已存在则直接挂载不重复下载，并自动绑定到当前窗口。
- 扩展管理弹框新增「商店安装」入口，支持在已打开的窗口内直接打开商店安装。
- 商店临时窗口按光标所在显示器工作区自动居中并自适应尺寸，支持设置独立代理。
- 扩展管理临时窗口界面语言跟随桌面端 UI 语言。

### 问题修复

- 所有弹框点击遮罩层不再误关闭。
- 修复底部 Dock 在打开/关闭弹框及鼠标移出时的展开收起状态异常。
- 修复「全部扩展」开关手动关闭后被轮询自动重新打开的问题。
- 修复商店「全部扩展」开启时按钮贴底、间距缺失的问题。
- 修复非 Windows 平台 `--remote-debugging-pipe` 日志重定向导致的编译失败，以及分离模式下管道关闭导致浏览器退出的问题。
- 修复 Windows 下桌面壳误把自身当作后端拉起（候选 `whorl.exe` 命中 `Whorl.exe`），导致本地服务未响应、内核下载报 `backend exited with exit code: 0` 的问题。
