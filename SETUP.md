# SETUP · Whorl 本地环境搭建

本仓库**只放源码与文档**。预编译内核二进制、本地研究证据、运行时数据与发布产物全部排除在 Git 之外，需在本地按本文配置或由程序按需下载。

> 旧 Electron 运行时（`probe/npm`、`app/desktop`）与 `native/` C++ 补丁自编译流程已从 `main` 移除，归档在 `origin/archive/full-v1`。

---

## 一、依赖清单

| 组件 | 本地预期路径 | 获取方式 |
|---|---|---|
| **指纹内核** `aliasmode-chromium 159.0.8154.34` | `<home>/kernel/159.0.8154.34/` 或 `vendor/` | `whorl kernel install 159.0.8154.34`（内置四平台清单与 SHA256） |
| **前端控制台** | `app/ui` | React 19 + TypeScript + Vite：`npm install` 后 `npm run build` 产出 `dist/`（或由 `tauri dev` 自动拉起 `npm run dev`） |
| **Rust 工具链** | `rustup` stable（MSRV **1.88**，`edition = 2024`） | `rustup default stable` |
| **Node.js** | 24+ | 前端 `npm install` / Vite 构建与测试、`scripts/check-repo-hygiene.mjs` 卫生门禁、`tauri dev` 开发联调 |
| **Tauri v2 CLI**（仅本地打桌面包） | `@tauri-apps/cli@^2` | 平时直接用 GitHub Release tag 构建即可 |

---

## 二、内核获取与校验

### 1. 内置清单（`aliasmode/aliasmode-chromium v159.0.8154.34-aliasmode.1`）

校验值钉死在 `app/core-rs/crates/whorl-kernel/src/manifest.rs`：

| 目标 | 归档名 | 入口相对路径 | 大小（字节） |
|---|---|---|---|
| `windows-x64` | `aliasmode-chromium-159.0.8154.34-windows-x64.zip` | `chrome.exe` | `214,909,917` |
| `linux-x64` | `aliasmode-chromium-159.0.8154.34-linux-x64.tar.zst` | `chrome` | `175,301,010` |
| `macos-arm64` | `aliasmode-chromium-159.0.8154.34-macos-arm64.zip` | `Chromium.app/Contents/MacOS/Chromium` | `167,691,557` |
| `macos-x64` | `aliasmode-chromium-159.0.8154.34-macos-x64.zip` | `Chromium.app/Contents/MacOS/Chromium` | `177,481,569` |

- Linux `.tar.zst` 解压依赖系统 `tar --zstd -xf`（Windows 自带 `bsdtar`/libzstd 亦支持）。
- macOS 包为 ad-hoc 签名，`whorl kernel install` 会自动尝试执行 `xattr -cr <app_path>`；若手动放入 `vendor/`，请自行执行一次 `xattr -cr /path/to/Chromium.app`。
- **严禁跨 OS 伪装**：Windows 宿主机不要传 `--fingerprint-platform=macos`（会触发 GPU 崩溃 `error_code=63`）。
- **Windows 字体链路**：Chromium 在 Windows 使用 DirectWrite 并读取 `%WINDIR%\Fonts`，不读取 `FONTCONFIG_FILE`；启动器在 Windows 自动跳过 fontconfig 生成，字体噪声由 `aliasmode-chromium 159` 内置层与注入层接管。
- **Windows 多屏与 MV3 边界**：多屏宿主下有头 `screen.isExtended` 会反映宿主机多屏（上游 issue `#12` 另提示 `--force-device-scale-factor` 菜单偏移）；`chrome://`、Chrome Web Store、PDF viewer 等 Chrome 特权页不在 MV3 扩展注入范围内。

### 2. 下载与查看路径

```bash
whorl kernel list                     # 查看可安装版本
whorl kernel install 159.0.8154.34    # 下载、SHA256 校验并安装到 <home>/kernel/159.0.8154.34/
whorl kernel path                     # 打印当前解析到的内核路径
whorl check                           # 运行环境与内核自检
```

解析优先级（`whorl-launcher/src/kernelpath.rs`）：

1. `WHORL_KERNEL`（显式文件路径）
2. `WHORL_KERNEL_DIR`（显式目录）
3. `<home>/kernel/*/`（`whorl kernel install` 落点）
4. `vendor/*/`（项目根向上查找）
5. Playwright chromium 兜底（无指纹补丁，仅作连通测试）

可选环境变量：
- `WHORL_KERNEL_NOISE=1`：为 `aliasmode-chromium` 开启 opt-in 裸参数 `--fingerprint-noise`（默认关闭；不要传 `=false`）。
- `WHORL_IPCHECK_URL=...`：覆盖出口 IP/时区探测 URL（默认 `http://ip-api.com/json/?fields=status,country,query,timezone,city,isp`）。

---

## 三、MiniBlink 内核（Windows 兼容模式，可选）

MiniBlink 132 是 Windows 嵌入式 Blink DLL（`mb132_x64.dll`），不是 Chromium 命令行浏览器：它没有 `--fingerprint-*` 参数、Chrome 扩展与 CDP 调试端口，由 `whorl` 自身的内置宿主进程加载并创建真实窗口。适合作为**兼容/回退内核**，不是默认 aliasmode-chromium 原生 persona 的替代品。

### 1. 获取 SDK

从上游 [weolar/miniblink49 releases](https://github.com/weolar/miniblink49/releases) 下载 Windows x64 SDK（当前验证版本 `20261127` 的 `miniblink132_261127.7z`，约 81 MB；归档 SHA-256 `e2e680fe6e39ce114588dee436d50c35cfd3a17f40323bf74e04cd563d52b71d`）。仓库**不**内置该 DLL。

放置方式二选一：

```powershell
# 方式 A：显式指定 DLL
$env:WHORL_MINIBLINK_DLL = "C:\path\to\mb132_x64.dll"

# 方式 B：放到内核搜索路径，让 whorl 自动发现（优先级与 Chromium 内核一致）
#   <home>/kernel/<任意目录>/mb132_x64.dll
```

`whorl kernel list` / 内置 kernel 下载清单目前仍只发布 aliasmode-chromium；MiniBlink 的 `.7z` 归档尚不在自动安装清单内，需手动解压。

### 2. 创建与启动

```powershell
whorl create --name mb-test --os windows --core-type miniblink
whorl open <id> --detach    # 拉起宿主窗口；关闭: whorl close <id>
whorl fingerprint <id>      # 列出宿主实际 argv（__miniblink-host --config ...）
```

也可在 UI 窗口表单的「内核类型」选择 `MiniBlink 132（Windows 嵌入式 DLL · 兼容模式）`。`WHORL_KERNEL` 指向 `.dll` 时会按 MiniBlink flavor 识别；`WHORL_KERNEL_FLAVOR=miniblink` 可强制覆盖。

### 3. 实际行为与边界（请勿按原生 persona 宣传）

- **能做的**：原生写入 `navigator.userAgent`；在 `document-ready` 后由宿主注入引导脚本，设置 `navigator.platform` / `language(s)` / `hardwareConcurrency` / `deviceMemory` / `webdriver=false` / `screen.width/height` / `devicePixelRatio` / `Intl` 时区与 `getTimezoneOffset`；独立 profile 的 cookie / localStorage / cache 目录；`mbSetProxy` 代理；窗口几何与关闭。
- **读回校验**：宿主用控制台通道回传注入后实际读到的值（`miniblink-ready.json` 的 `ok=true` 才视为注入落地）；上游 `mbRunJs` 回调在 mb132 上拿不到执行上下文，不能用于判定。
- **做不到 / 不等价**：无 CDP（`whorl verify`、HTTP `GET /windows/{id}/verify` 与任何依赖 CDP 的检测/截图/RPA 入口都会明确返回不可用）；无 Chrome 扩展；首段同步内联脚本仍可能读到原生值；Canvas / WebGL / Audio / 字体等渲染层指纹由 MiniBlink 自带 Blink/V8 决定，未伪装也不等于 aliasmode-chromium 的 C++ 原生 persona；仅 Windows x64。需要强防关联与 `verify` 读回时请使用默认 aliasmode-chromium 内核。

---

### 3. 有头/无头默认行为与扩展安装

- **有头 / 无头默认口径**：`Settings.headless` 默认 `false`。Windows / macOS 桌面端 UI 打开窗口默认即为**有头**；仅以下场景默认或回落**无头**：
  1. CLI `whorl open`（默认无头，需显式传 `--headful` 才有头）；
  2. 创建窗口时开启 `autoOpen` 的后台自动打开（固定 `headless: true`）；
  3. Linux 无 `DISPLAY` 或 `DISPLAY` 不可达环境（自动回落无头，返回 `fallbackReason`）。
- **逐窗口显示模式覆盖**：窗口表单「基础与代理」提供「显示模式」（`Window.headless`：`null` 跟随全局 / `false` 有头 / `true` 无头）。手动启动 `POST /windows/{id}/open` 的优先级：请求体 `display` 非空 > `WHORL_WINDOWS_HEADFUL=1`（有头）或 `0`（无头）> 窗口自身 `headless` > 全局 `Settings.headless`。
- **语言 / 时区跟随网络出口**：窗口表单「语言设置」默认「自动跟随网络出口」、时区默认自动跟随出口。`POST /windows/{id}/open` 启动前若未手工锁定（`languageManual=false` / `timezoneManual=false`），后端会先探测出口 IP 时区（≤3.5s 超时，绑代理走代理、直连走直连），按真值表写入 `timezone` 与 `languageView`（如日本出口 → `Asia/Tokyo` + `ja-JP`），探测失败保留原值不阻断启动。手工锁定后不被覆盖。注意：窗口若绑了 Clash 等本地代理，出口国家以**该代理实际落地节点**为准，而非本机直连出口。
- **WebRTC 策略**：`webRtcProxy` 交给内核原生 `automatic`（省略 `--fingerprint-webrtc-udp` 与 UDP 阻断守卫，直连有候选、SOCKS5 走代理候选、HTTP 代理不能中继 UDP 时 0 候选）；`webRtcDisabled` 恒下发 `block` + UDP 守卫（0 候选）；`webRtcReal` 仅直连不加限制，走代理时回落阻断防泄漏。
- **屏幕分辨率档位**：窗口表单可选 `1920x1080`（DPR 1）、`1536x864`（1080p 物理屏 125% 缩放，DPR 1.25）、`2560x1440`（DPR 1）、`3840x2160`（DPR 1），以 `screenPreset` 落盘并显式下发 `--fingerprint-screen-width/height` 与 `--force-device-scale-factor`；未设置 `screenPreset` 的存量窗口仍由内核按 `seed` 抽取。
- **内核能力开关与默认锁定**：非 MiniBlink 窗口的「高级选项 → 内核能力」提供「隐藏媒体设备」（`hideMediaDevices`）与「使用宿主 GPU」（`hostGpu`），每次开启需二次确认；`hideMediaDevices` 与 `fingerprintNoise`（开启）和 `screenPreset` 互斥，开启时会联动关闭噪声并清空屏幕预设，仅支持 Chromium 内核。系统设置「常规偏好」的「禁止切换代理与指纹」（`lockProxyFingerprint`）默认开启，锁定已有窗口代理与指纹切换，但放行上述两项内核能力开关、网络出口时区/语言对齐，并支持对单窗口临时解锁代理（详见 `README.md` 与 `app/core-rs/ARCHITECTURE.md`）。
- **扩展安装**：启动通过 `--load-extension` 加载原生握手扩展与用户绑定扩展，不再用扩展白名单参数禁用 Profile 内其它扩展；可在已打开的窗口内从 Chrome Web Store 手动安装扩展并持久保存在该 Profile 中。

---

## 三、构建、启动与 tag 发版

### 1. 本地源码运行

发布形态为**单个可执行文件 `Whorl`（Windows 为 `Whorl.exe`）**：Tauri v2 桌面壳 + 内嵌前端（`app/ui/dist`）+ Rust 后端/CLI 全部编译在同一镜像内，不再需要 sidecar。**默认桌面模式**（无参数），携带首参数 `CLI`（大小写不敏感）进入**命令行模式**：

```powershell
# Windows (PowerShell 7)
npm --prefix app\ui ci; npm --prefix app\ui run build
cargo build --manifest-path app\desktop-tauri\src-tauri\Cargo.toml --locked --release --features tauri/custom-protocol
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe                 # 默认：桌面模式（内嵌后端经命名管道通信）
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI --help      # 命令行模式
.\app\desktop-tauri\src-tauri\target\release\Whorl.exe CLI serve --port 52800 --home data --ui app/ui/dist
.\start.ps1 -Mode desktop   # 桌面模式（优先使用统一 Whorl.exe）
.\start.ps1 -Mode web       # 唤起 Whorl CLI serve 托管静态前端
.\stop.ps1
```

```bash
# Linux / macOS
npm --prefix app/ui ci && npm --prefix app/ui run build
cargo build --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol
./app/desktop-tauri/src-tauri/target/release/Whorl                      # 默认：桌面模式
./app/desktop-tauri/src-tauri/target/release/Whorl CLI --help           # 命令行模式
./app/desktop-tauri/src-tauri/target/release/Whorl CLI serve --port 52800 --home data
./start.sh --desktop
./start.sh --web
./start.sh --serve
./stop.sh
```

> 仅需无头后端（CI、自动化、不装 WebKit/GTK 的环境）时仍可单独构建 `cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl`，独立 `whorl` 二进制保留全部历史子命令并同样接受 `whorl CLI ...` 形式；但它不是发布桌面包的一部分，桌面壳也不再查找或启动它。

### 2. 通过 Git tag 自动构建安装包

[`.github/workflows/release.yml`](.github/workflows/release.yml) 监听 `v*.*.*` tag（约定格式 **`v0.0.0-YYYYMMDD.<7位短hash>`**，符合 SemVer 2.0 且会自动覆写构建期 `tauri.ci.conf.json` 的 `version`）：

```bash
git tag v0.0.0-20261223.<short-hash>
git push origin v0.0.0-20261223.<short-hash>
```

产出：

命名规则 `Whorl_<版本>_<构建时间>_<类型>_<平台>.<扩展名>`：`<版本>` 为完整版本号（不含 `v`），`<构建时间>` 为被构建提交的 UTC 时间（分钟精度，取自提交时间戳而非 runner 时钟，因此同一次发布各平台同名、重跑与补发平台时文件名不变），`<类型>` 为 `cli` / `desktop` / `setup`，`<平台>` 为 `windows-x64` / `linux-x64`。发布流水线只构建 Windows 与 Linux 软件包，不再产出 macOS `.dmg` / `.app.tar.gz` 安装包。Tauri Updater 的签名包仍为 `<资产名>.sig`。

每个平台只编译一次统一 `Whorl` 可执行文件（`--features tauri/custom-protocol` 内嵌前端）：`cli` 瘦包与 Windows 便携版只包含单个可执行文件（`Whorl.exe` / `Whorl`）+ `LICENSE` + `README.md`，不再附带 `whorl-<target-triple>` sidecar 或外部 `app/ui/dist`；桌面安装包（NSIS `.exe` / AppImage / deb）由同一次编译结果经 `tauri build` 打包。

- Windows：`Whorl_<ver>_<build>_setup_windows-x64.exe`、`Whorl_<ver>_<build>_desktop_windows-x64.zip`、`Whorl_<ver>_<build>_cli_windows-x64.zip`
- Linux：`Whorl_<ver>_<build>_desktop_linux-x64.AppImage`、`Whorl_<ver>_<build>_desktop_linux-x64.deb`、`Whorl_<ver>_<build>_cli_linux-x64.tar.gz`
- 清单：`latest.json`、`SHA256SUMS.txt`

> 未配置 OS 级签名 secrets（`WINDOWS_CERTIFICATE`）也能正常构建未签名的 OS 安装包。Tauri Updater minisign 密钥对已配置（`tauri.bundle.conf.json` 公钥 + Repository Variable `WHORL_UPDATER_PUBKEY` + Secrets `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`），正式 tag 发版会自动生成并签名 `latest.json`。

> **平台筛选与补发**：`release.yml` 拆为独立的 `build-windows` / `build-linux` 两个 job（macOS 打包任务已移除，不再生成 `.dmg` / `.app.tar.gz`）。任一平台的构建失败不会阻塞另一平台已成功产物的发布（`latest.json` 的 `notes` 与 Step Summary 会列出已发布/缺失平台及补发指引）。手动触发（`workflow_dispatch`）选择 `platforms=windows` 或 `linux`（或 `windows,linux` / `all`）、填写同一个 `tag`、设 `dry_run=false` 即可只补跑并合并进已有 Release 的 `latest.json` 与 `SHA256SUMS.txt`。`offline_bundle=true` 支持 `.zip` / `.tar.gz` / `.tar.xz` / `.tar.zst` 内核包。

---

## 四、测试、第三方检测探针与 CI 门禁

### 1. 本地全量门禁

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked
node scripts/check-repo-hygiene.mjs
```

### 2. 指纹效果验证（两层互补）

- **第一层（期望值落地自检）**：`whorl verify <窗口id>`（临时起 `--debug-cdp`，读回 Canvas/WebGL/UA-CH/屏幕/时区/语言等并与 `NativePersona` 比对）。
- **第二层（第三方检测站实跑）**：`whorl-detectprobe` 提供 8 项独立启发式探针与 `sites` 五站套件（`creepjs` / `pixelscan` / `sannysoft` / `browserleaks-canvas` / `browserleaks-webrtc`）：

```powershell
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
.\app\core-rs\target\release\whorl.exe open <窗口id> --debug-cdp --detach
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```

> 采集结果默认写入被 Git 忽略的 `app/evidence/detectprobe/`。由于 `--debug-cdp` 会暴露调试端口，**debug 臂结果不等价于生产零 CDP**；建议同时在生产零 CDP 窗口上手动访问检测站做对照。

---

## 五、仓库排除项说明

| 排除路径 | 理由 |
|---|---|
| `vendor/` | 第三方内核二进制，超出 GitHub 单文件限制 |
| `dist/` | 构建与发布产物，改由 GitHub Releases 分发 |
| `app/core-rs/target/`、`app/desktop-tauri/src-tauri/target/` | Rust 编译产物 |
| `data/`、`profiles/` | 运行时本地加密存储与浏览器 Profile（含本机密钥，严禁入库） |
| `logs/`、`app/evidence/`、`artifacts/`、`.tmp/` | 运行日志、本机采集证据与临时缓存 |

完整规则见 [`.gitignore`](.gitignore)。
