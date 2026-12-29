# SETUP · Whorl 本地环境搭建

仓库里只放源码和文档。内核二进制、测试证据、运行数据都在 `.gitignore` 里，需要本地下载或让程序自动安装。

旧 Electron 壳、`native/` C++ 补丁和自编译流程已经移到归档分支 `origin/archive/full-v1`，主线不再使用。

## 一、依赖

| 组件 | 版本 / 路径 | 说明 |
|---|---|---|
| 指纹内核 | `aliasmode-chromium 159.0.8154.113` | 装在 `<home>/kernel/<版本>/` 或项目 `vendor/`，也可以执行 `whorl kernel install 159.0.8154.113` 自动下载 |
| Rust | stable，MSRV **1.88**，`edition = 2024` | `app/core-rs` 和桌面壳都是独立 Cargo 工程 |
| Node.js | **24+** | 前端构建与测试、卫生门禁、基准门禁脚本 |
| 前端依赖 | `app/ui` | `npm --prefix app/ui ci`，开发联调用 `npm run dev` |
| Tauri CLI | `@tauri-apps/cli@^2` | 只在本地跑 `tauri dev` HMR 或本地打桌面包时需要（`app/desktop-tauri/package.json`） |
| Linux 桌面编译库 | `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`、`libxdo-dev`、`libssl-dev`、`libsoup-3.0-dev`、`libgtk-3-dev` | 只在 Linux 编译/打包桌面壳时需要；只编无头 `whorl` 不用装 |

## 二、内核下载与校验

### 1. 内置清单（`v159.0.8154.113-aliasmode.1`）

下载地址和 SHA256 写死在 `app/core-rs/crates/whorl-kernel/src/manifest.rs`。当前默认版本是 `159.0.8154.113`，只提供 Windows 和 Linux 包。清单里还留着旧的 `159.0.8154.34` 条目，方便老窗口重装原版本（macOS 包不在下载清单中，代码只保留了 macOS 归档识别兼容）。

| 平台 | 默认版本 | 归档名 | 大小（字节） |
|---|---|---|---|
| `windows-x64` | `159.0.8154.113` | `aliasmode-chromium-159.0.8154.113-windows-x64.zip` | `215,743,913` |
| `linux-x64` | `159.0.8154.113` | `aliasmode-chromium-159.0.8154.113-linux-x64.tar.zst` | `175,288,528` |

- Linux 的 `.tar.zst` 用 `tar --zstd -xf` 解压，Windows 自带的 `bsdtar` 也能解。
- **不要跨 OS 伪装**：在 Windows 上传 `--fingerprint-platform=macos` 会让 GPU 进程崩溃（`error_code=63`）。
- **Windows 字体**：Chromium 在 Windows 用 DirectWrite 读 `%WINDIR%\Fonts`，不看 `FONTCONFIG_FILE`（那个只给 Linux 的 `fcshield` 用）。
- **多屏和 MV3 限制**：多屏 Windows 上有头模式的 `screen.isExtended` 会是 `true`，`--force-device-scale-factor` 有上游已知的菜单偏移（上游 issue `#12`）。`chrome://`、Chrome 商店、PDF 查看器这类特权页面不注入 MV3 扩展脚本。

### 2. 命令行安装与查找顺序

统一文件用 `Whorl CLI ...`，单独编译的后端二进制直接用 `whorl ...`，下面两者等价：

```bash
whorl kernel list                     # 查看内置清单里的版本
whorl kernel install 159.0.8154.113   # 下载、校验 SHA256、解压到 <home>/kernel/<DirName>/
whorl kernel path                     # 打印当前找到的内核路径
whorl check                           # 检查运行环境
```

`kernel install` 不带版本参数时会装默认版本。发布版和桌面端还支持先把内核下载解压到暂存目录，完成后再替换正式目录（对应 UI 的 `KernelUpgradeModal`），中途可以取消，取消或失败会清理临时文件，老目录不会被删一半。

内核路径解析优先级（`whorl-launcher/src/kernelpath.rs`）：

1. `WHORL_KERNEL`（可执行文件路径）
2. `WHORL_KERNEL_DIR`（指定目录）
3. `<home>/kernel/*/`（`kernel install` 的默认落点）
4. `vendor/*/`（从当前目录向上找）
5. Playwright 缓存里的 chromium（没有指纹补丁，只能用来测连通）

常用环境变量：

- `WHORL_KERNEL_NOISE`：覆盖单窗口的指纹噪声设置。`1`/`true`/`on`/`yes` 强制开，`0`/`false`/`off`/`no` 强制关；不设时看窗口自己的 `fingerprintNoise`（新建普通窗口默认 `true`）。最终下发给内核的是裸参数 `--fingerprint-noise`，永远不会写成 `--fingerprint-noise=false`（内核只认参数存不存在）。
- `WHORL_IPCHECK_URL`：出口 IP/时区探测地址，默认 `http://ip-api.com/json/?fields=status,country,query,timezone,city,isp`。
- `WHORL_HOME`：数据目录，优先级高于便携模式和系统默认目录。
- `WHORL_MINIBLINK_DLL`：MiniBlink DLL 路径（见下一节）。

## 三、MiniBlink 内核（Windows 可选回退）

MiniBlink 132 是嵌入式 Blink DLL（`mb132_x64.dll`），不是完整 Chromium。它没有 `--fingerprint-*` 参数、不支持 Chrome 扩展、没有 CDP，由 Whorl 自带的宿主进程加载并开窗口。只适合当兼容回退，指纹隔离能力不能和默认的 aliasmode-chromium 比。

### 1. 获取 SDK

从上游 [weolar/miniblink49 releases](https://github.com/weolar/miniblink49/releases) 下载 Windows x64 SDK（验证过的版本是 `20261127` 的 `miniblink132_261127.7z`，约 81 MB，SHA-256 为 `e2e680fe6e39ce114588dee436d50c35cfd3a17f40323bf74e04cd563d52b71d`）。仓库不自带这个 DLL。

放两个位置之一即可：

```powershell
# 方式 A：环境变量指定
$env:WHORL_MINIBLINK_DLL = "C:\path\to\mb132_x64.dll"

# 方式 B：放进内核搜索目录，自动发现
# <home>/kernel/<任意目录>/mb132_x64.dll
```

`whorl kernel install` 不会下载 MiniBlink，需要手动解压。

### 2. 创建与启动

```powershell
whorl create --name mb-test --os windows --core-type miniblink
whorl open <id> --detach
whorl fingerprint <id>      # 查看宿主实际 argv（__miniblink-host --config ...）
```

UI 里在窗口表单「内核类型」选 MiniBlink 也可以。`KernelFlavor` 目前有 `AliasModeChromium` 和 `MiniBlink` 两个变体；`WHORL_KERNEL` 指向 `.dll` 时会按 MiniBlink 识别，`WHORL_KERNEL_FLAVOR=miniblink` 可以强制指定。

### 3. 能力边界

- 支持原生 `navigator.userAgent`、代理和独立 profile 目录；在 `document-ready` 后由宿主脚本设置 `platform`、`language(s)`、`hardwareConcurrency`、`deviceMemory`、`webdriver=false`、屏幕宽高、DPR 和时区。
- 宿主通过控制台通道把实际读回的值写进 `miniblink-ready.json`，`ok=true` 才算生效。`mbRunJs` 回调在 mb132 上拿不到执行上下文，不能用来验证。
- 没有 CDP：`verify`、HTTP `GET /windows/{id}/verify`、MCP `verify_window` 以及截图/RPA 都会直接报不支持。Canvas、WebGL、Audio 和字体由 MiniBlink 自带引擎决定，没有原生 C++ 伪装。只支持 Windows x64。

### 4. 窗口运行参数说明（Chromium 内核）

- **有头 / 无头**：`Settings.headless` 默认 `false`，UI 打开默认有头。以下情况默认无头：CLI `whorl open`（加 `--headful` 才有头）、创建窗口时的 `autoOpen`、Linux 没有可连接的 `DISPLAY`。窗口表单「显示模式」（`Window.headless`）可以为单个窗口覆盖。`POST /windows/{id}/open` 的优先级：请求体 `display` > `WHORL_WINDOWS_HEADFUL`（`1` 有头、`0` 无头）> 窗口 `headless` > 全局 `Settings.headless`。
- **出口 IP 变化确认**：打开窗口时（未传 `ignoreRisk` 或 `confirmExitChange`），如果窗口有历史出口 IP 且本次探测到的出口 IP 变了，后端返回 `409`（错误码 `exit_change_confirm`，响应里带 `exitChange` 的 `fromIp` / `toIp`）。UI 弹确认框后带 `confirmExitChange: true` 重试，后端会先按新出口对齐时区语言再打开窗口。传 `ignoreRisk: true` 可跳过风险拦截。
- **时区 / 语言跟随出口**：窗口默认跟随出口 IP（`languageManual=false` / `timezoneManual=false`）。启动前探测出口时区（最长约 3.5 秒，有代理走代理），按真值表写入 `timezone` 和 `languageView`；探测失败保留原值继续启动。手动锁定后不覆盖。下发给内核的 `--fingerprint-locale` 是 `ja-JP,ja` 这种逗号列表，避免被裁成单标签。
- **屏幕档位和窗口几何**：`screenPreset` 支持 5 个值：`1920x1080`（DPR 1）、`2560x1440`（DPR 1）、`2048x1152`（DPR 1.25）、`3840x2160`（2560×1440，DPR 1.5）、`3840x2160@2`（1920×1080，DPR 2）。注意键名 `3840x2160` 对应的是逻辑分辨率 2560×1440，不是 CSS 宽 3840。不设预设时按 `seed` 从桌面档位池抽取，启动参数会同时下发同一对的 `--fingerprint-screen-width/height` 和 `--force-device-scale-factor`，避免窗口位置超出实际屏幕边界。使用宿主设备画像（开了隐藏媒体设备或设了本地字体白名单）时不强塞屏幕预设，改把宿主屏幕写进 `--apostate-profile`。
- **WebRTC 策略**：`webRtcProxy`（默认）由内核 `automatic` 决定候选（直连有候选，SOCKS5 走代理候选，HTTP 代理不能中继 UDP 时 0 候选）；`webRtcDisabled` 下发 `block` 加 UDP 阻断守卫（0 候选）；`webRtcReal` 只在直连时放开，走代理时回落阻断防泄漏。
- **内核能力开关与锁定**：窗口表单「高级选项 → 内核能力」里有「隐藏媒体设备」（`hideMediaDevices`）和「使用宿主 GPU」（`hostGpu`），每次开启都要二次确认。开启隐藏媒体设备会联动关闭 `fingerprintNoise` 并清空 `screenPreset`。这两项与本地字体白名单（`allowedLocalFonts`）都不能和噪声或屏幕预设同时存在。系统设置「常规偏好」里的「禁止切换代理与指纹」（`lockProxyFingerprint`）默认开启，锁定已有窗口的代理和指纹快照字段，但放行出口对齐和上述能力开关；窗口表单里可以临时解锁当前窗口的代理。
- **扩展安装**：只通过 `--load-extension` 加载握手扩展和用户绑定的扩展，不限制其它扩展，可以在窗口里打开 Chrome 商店直接安装，扩展会留在该窗口的 Profile 里。

## 四、构建、启动与桌面联调

发布形态是单个可执行文件 `Whorl`（Windows 为 `Whorl.exe`）。不带参数打开桌面端，首参数为 `CLI`（大小写不敏感）进入命令行。`__miniblink-host` 这个内部隐藏子命令不带 `CLI` 也会转给 CLI 处理。

```powershell
# Windows (PowerShell 7)
npm --prefix app/ui ci
npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol

$exe = ".\app\desktop-tauri\src-tauri\target\release\Whorl.exe"
& $exe                                          # 桌面模式
& $exe CLI --help                               # CLI 帮助
& $exe CLI serve --port 52800 --ui app/ui/dist  # 独立 HTTP 服务并托管前端

.\start.ps1 -Mode desktop                       # 桌面模式启动脚本
.\start.ps1 -Mode web                           # 启动后端 serve 托管 Web UI
.\stop.ps1
```

```bash
# Linux
npm --prefix app/ui ci && npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol
./app/desktop-tauri/src-tauri/target/release/Whorl
./app/desktop-tauri/src-tauri/target/release/Whorl CLI --help
./app/desktop-tauri/src-tauri/target/release/Whorl CLI serve --port 52800 --ui app/ui/dist
./start.sh --desktop
./start.sh --web
./stop.sh
```

不带 `tauri/custom-protocol` 特性编译出来的包是开发形态（读 `devUrl`）。桌面壳 `cargo test` / `clippy` 编译时需要 `app/ui/dist` 目录存在（空目录也能过编译），平时先跑 `npm --prefix app/ui run build` 就行。

只想要无头后端（CI、Linux 服务器、不想装 GTK/WebKit）时：

```bash
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
./app/core-rs/target/release/whorl --help
```

这个 `whorl` 也认 `whorl CLI ...`，桌面壳不会去调用它，它完全独立使用。

### 桌面端 HMR 联调（改前端热更新）

```bash
npm --prefix app/desktop-tauri install
npm --prefix app/ui ci
npm run dev --prefix app/desktop-tauri
```

这会跑 `tauri dev`，自动在 `app/ui` 起 Vite（`http://localhost:15173`，`strictPort: true`，端口被占会直接报错而不漂移）并用开发模式编译桌面壳。桌面壳不需要预先拷贝后端二进制，它会拉起自己镜像的 `CLI serve --ipc ...` 子进程。

开发模式（`tauri dev` / 不带 `tauri/custom-protocol` 的 `cargo run`）不注册 `tauri_plugin_single_instance`，因此不会抢占正式版的 `io.whorl.desktop-sim` 单实例互斥锁，可以与已安装的正式版（含旧版本）按任意顺序同时启动；托盘提示为 `Whorl (开发模式)`（主窗口原生标题仍为 `Whorl`）。数据目录（仓库 `data/` vs `%LOCALAPPDATA%\Whorl`）、WebView2 数据目录和后端 IPC 管道也相互隔离。

## 五、Tag 发包

只有明确要发版时才打 tag。tag 格式为 `vX.Y.Z-YYYYMMDD.<7位短sha>`，例如 `v0.1.7-20261228.abcdef0`。`release.yml` 会去掉开头的 `v` 后校验剩余部分是否符合 SemVer（如 `0.1.7-20261228.abcdef0`），并把它写进 `tauri.ci.conf.json` 的 `version` 和产物文件名前缀。

打 tag 前先在 `CHANGELOG.md` 顶部写好对应基础版本号的段落（比如 `## 0.1.7`）。用 `node scripts/changelog.mjs --version 0.1.7 --write` 生成后人工过一遍。Release 的 `publish` 阶段会跑 `node scripts/changelog.mjs --check --version "$VERSION"`（按基础版本号匹配），检查不到非空条目会直接失败。

```bash
node scripts/changelog.mjs --version 0.1.7 --write
git tag v0.1.7-20261228.<shortsha>
git push origin v0.1.7-20261228.<shortsha>
```

产出（命名规则 `Whorl_<版本>_<构建时间>_<类型>_<平台>`，构建时间取被构建提交的 UTC 时间）：

- Windows：`Whorl_<ver>_<build>_setup_windows-x64.exe`、`..._desktop_windows-x64.zip`、`..._cli_windows-x64.zip`
- Linux：`Whorl_<ver>_<build>_desktop_linux-x64.AppImage`、`..._desktop_linux-x64.deb`、`..._cli_linux-x64.tar.gz`
- 元数据：`latest.json`（带 minisign 签名时同时有更新包 `.sig`）、`SHA256SUMS.txt`

发布只构建 Windows 和 Linux。`workflow_dispatch` 可以选 `platforms`（`all` / `windows,linux` / `windows` / `linux`）补发单个平台到已有 tag（填同一个 `tag`，设 `dry_run=false`），流水线会合并已有的 `latest.json` 和 `SHA256SUMS.txt`，不会把另一个平台已有的包删掉。`offline_bundle=true` 额外打带预置内核的离线包，支持 `.zip` / `.tar.gz` / `.tar.xz` / `.tar.zst` 内核归档（需要仓库变量 `WHORL_KERNEL_URL_*` 和 `WHORL_KERNEL_SHA256_*`）。

未配置 Windows Authenticode 证书也能构建安装包。Tauri Updater 的 minisign 公钥在 `tauri.bundle.conf.json`，私钥在 GitHub Secrets `TAURI_SIGNING_PRIVATE_KEY`，配好后 tag 发版会自动给更新包签名并生成 `latest.json`。注意：**发版流水线不跑 L1/L2 指纹门禁**（Release 里只检查 Changelog 和构建产物），指纹门禁在 push/PR 的 `fingerprint-verify.yml` 和本地钩子里跑。

## 六、测试与本地门禁

日常提交前跑（`app/ui/dist` 先构建）：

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

指纹验证分两层：

1. **期望值自检**：`whorl verify <窗口id>` 临时起 debug-CDP，把 Canvas/WebGL/UA-CH/屏幕/时区等读回来和 `NativePersona` 比对。
2. **离线基准门禁与第三方站点**：离线基准 `node scripts/verify-benchmark-gate.mjs`（默认无头跑，不弹窗）；第三方 5 站用 `whorl-detectprobe`：

```powershell
cargo build --manifest-path app/core-rs/Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -DiffLatest
```

采集结果在 `app/evidence/` 下（已忽略，不进 Git）。`--debug-cdp` 会改变被测环境，最终仍以生产零 CDP 窗口人工访问为准，详见 [docs/VERIFICATION.md](docs/VERIFICATION.md)。

## 七、Git 忽略的目录

| 路径 | 原因 |
|---|---|
| `vendor/` | 第三方内核二进制 |
| `dist/`、`app/ui/dist/` | 构建和打包产物 |
| `app/core-rs/target/`、`app/desktop-tauri/src-tauri/target/` | Rust 编译产物 |
| `data/`、`profiles/` | 本地加密库、密钥和浏览器 Profile，严禁提交 |
| `logs/`、`app/evidence/`、`artifacts/`、`.tmp/` | 日志、测试证据和临时文件 |
| `/docs/*`（除白名单 `*.md` / `*.json`） | `docs/` 下默认只跟踪顶层 Markdown 和 JSON |

完整规则见 [`.gitignore`](.gitignore)。
