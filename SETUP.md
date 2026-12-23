# SETUP · Whorl 本地环境搭建

本仓库**只放源码与文档**。指纹内核（477MB）、Electron 运行时、逆向证据、运行时数据全部排除在外，需要你自己放进来或让程序自己下。

---

## 〇、先记住几条（踩坑最多的）

1. **后端是 Rust（`app/core-rs`，Go 参照实现已移除）。** 工作区在 `app/core-rs/`（`Cargo.toml`）。所有 `cargo build / test` 都在 `app/core-rs` 里跑（或带 `--manifest-path app/core-rs/Cargo.toml`）；Go 参照实现与 Go 工具已从仓库移除。
2. **内核位置由 `whorl kernel path` 决定。** `start.sh` 也问它，不自己猜。找不到内核时服务仍能起（指纹能力退化），但 `verify` 会大面积 FAIL。
3. **Electron 要装两次。** 先 `probe/npm`（Electron 运行时），再 `app/desktop`（壳依赖，指向前者）。
4. **默认是生产零 CDP + 默认无头。** `whorl open` / `serve` 不分配调试端口；`verify`、RPA、窗口排列、Agent 的 CDP 依赖动作在零 CDP 窗口上会被拒绝（HTTP verify / RPA / arrange 为 `409 cdp_unavailable`；Agent `execute` 以 `ok:false` 返回同类错误）。需要调试端口时显式 `--debug-cdp`（桌面壳为 `WHORL_DESKTOP_DEBUG_CDP=1`）。Windows 与 Linux 的环境窗口都默认无头；有头是 opt-in：`WHORL_WINDOWS_HEADFUL=1` 或 `--headful-windows`（`whorl open --headful` 亦可）；Windows 有头 open 会带 `cssLeak`（几何未知为 `"unknown"`）。

---

## 一、缺什么、从哪来

| 缺件 | 本地预期路径 | 大小 | 怎么拿 |
|---|---|---|---|
| **指纹内核** `chrome` | `<项目根>/vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/` | `476.6 MiB` / **`499,794,496 B`** | 见 §二（放文件 / `kernel install` / 环境变量） |
| Electron 运行时 | `probe/npm/node_modules/electron`（壳通过软链引用） | 约 235 MB | 见 §一.1 |
| 壳依赖 `ws` | `app/desktop/node_modules` | 约 60 KB | 见 §一.1 |
| 前端无依赖 | — | — | `app/ui` 是零构建原生 ESM，不需要 `npm install` |
| Rust 工具链 | `rustup` stable（MSRV 1.88，edition 2024） | — | `rustup default stable`；依赖见 `app/core-rs/Cargo.lock` |

> 内核原始信息记在 [`DELIVERY.md`](DELIVERY.md) §一「可执行产物」表：`499,794,496 B`（476.6 MiB）。

### 1. Electron 运行时（三步，顺序不能反）

`app/desktop/package.json` 把 electron 声明成 `file:../../probe/npm/node_modules/electron`
—— 壳用的是 `probe/npm` 里那份已验证过 45.6.1 的运行时。仓库里入库的只有
`probe/npm/package.json` + `probe/npm/package-lock.json`（合计 5.5 KB，`node_modules` 不入库）。

```bash
# 1) 先装 probe/npm（lock 已入库，npm ci 可复现）
cd probe/npm && npm ci

# 2) 再装壳的依赖（ws + 指向上一步的 electron 链接）
cd ../../app/desktop && npm install

# 3) 验证
ls -l node_modules/electron/dist/electron          # 必须存在且可执行
./node_modules/electron/dist/electron --version    # 期望 v45.x
```

`npm ci` 只装 npm 包，Electron 的 **235MB 二进制**由 electron 包的 `install.js` 另行下载，
所以第 3 步可能要等一会儿（国内网络建议走镜像）：

```bash
cd probe/npm/node_modules/electron
node install.js                                                  # 官方源
ELECTRON_MIRROR=https://npmmirror.com/mirrors/electron/ node install.js   # 或镜像
```

下载物缓存在 `~/.cache/electron/`，重装不会重复下。

---

## 二、内核获取与校验

### 1. 放哪里

目录名必须是 `vendor/ungoogled-chromium-<版本>-x86_64_linux`，解析器按这个 glob 取**最高版本**：

```
vendor/
└── ungoogled-chromium-150.0.7871.186-1-x86_64_linux/
    ├── chrome                         ← 主程序，必须是可执行
    ├── chrome-wrapper
    ├── chrome_crashpad_handler
    ├── chrome_100_percent.pak
    ├── chrome_200_percent.pak
    ├── resources.pak
    ├── icudtl.dat
    ├── v8_context_snapshot.bin
    ├── vk_swiftshader_icd.json
    ├── libEGL.so / libGLESv2.so / libvulkan.so.1 / libvk_swiftshader.so
    ├── libqt5_shim.so / libqt6_shim.so
    ├── locales/
    ├── extensions/
    ├── product_logo_48.png
    └── chromedriver
```

整个目录 **673 个文件 / 733 MB**（`du -sh` 实测，含目录开销）。缺任何一个 `.so` 或 `.pak` 都会起不来，所以**整包放，不要只拷 `chrome`**。

**`vendor/` 放在哪都行，只要在项目根下**：解析器从「二进制所在目录」和「工作目录」分别向上查找，
命中含 `start.sh` + `app/core-rs/Cargo.toml` 的那一层就停 —— 也就是说仓库 clone 到 `/opt/x/whorl` 还是
`~/src/whorl`，结论都一样，不需要改任何配置。

### 2. 怎么查现在用的是哪个

```bash
./app/core-rs/target/release/whorl kernel path        # 打印解析结果（找不到则 exit 1 + 三步提示）
./app/core-rs/target/release/whorl check | head -8    # 自检里的「内核:」一段
./start.sh --serve                         # banner 里同时打印 start.sh 与 Rust 侧（whorl）的结论（同源）
```

解析优先级（写死在 `app/core-rs/crates/whorl-launcher/src/kernelpath.rs` 的文件头，改之前先读那段注释）：

| 顺序 | 来源 | 说明 |
|---|---|---|
| 1 | `WHORL_KERNEL` | 显式**文件**路径，最高优先 |
| 2 | `WHORL_KERNEL_DIR` | 显式**目录**：`<dir>/chrome` 或 `<dir>/*/chrome` |
| 3 | `<home>/kernel/*/chrome` | `whorl kernel install` 的落点（`<home>` 默认 `<项目根>/data`） |
| 4 | `vendor/*/chrome` | 随仓库自带；从二进制/工作目录**向上查找**，取最高版本 |
| 5 | Playwright 的 chromium | 兜底，**无指纹 patch**，只能跑通流程 |

都没有 → 返回空串（不是伪造路径），并打印可照做的三步提示。

### 3. 怎么装

三条路，任选：

```bash
# A. 从上游 release 手动下载（挑 150.0.7871.186 的 x86_64_linux 包，解压到 vendor/）
#    https://github.com/adryfish/fingerprint-chromium/releases

# B. 用内核管理器（URL/sha256/字节数都钉在 app/core-rs/crates/whorl-kernel/src/manifest.rs 的清单里）
./app/core-rs/target/release/whorl kernel list        # 看可装版本
./app/core-rs/target/release/whorl kernel install     # 装到 <home>/kernel/<版本>/
#    源码态等价：cargo run --manifest-path app/core-rs/Cargo.toml -- kernel install

# C. 内核已经在别处（不想复制 733MB）
export WHORL_KERNEL=/绝对路径/chrome
```

### 4. 怎么验

本机原件的 sha256（2026-12-08 实测，`sha256sum`）：

```
ada6fa284fa1e4cbc6279c63fcf8fa1068d7df0e337ef4889314da1f0fbfc9ae  chrome
```

校验步骤：

```bash
cd vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux
stat -c%s chrome          # 期望 499794496
sha256sum chrome          # 期望 ada6fa28...bfc9ae
./chrome --version        # 期望 Chromium 150.0.7871.186
```

三个都过才算内核就位。**大小对不上就别往下走** —— 半截下载的内核会让 `verify` 静默降级成 fallback 注入，读数全不可信。

---

## 三、跑起来

```bash
# 1. 编译 Rust 后端（工作区 app/core-rs；首次 release 构建约 2 分钟）
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl

# 2. 起全套（Rust API + 静态站 + Electron 壳）
cd ../.. && ./start.sh              # 桌面档
./start.sh --web                    # 只开浏览器
./start.sh --serve                  # 只起 API
./start.sh --port 8080 --home /tmp/whorlhome

# 3. 收工
./stop.sh
```

`start.sh` 会按 pidfile 收拾所有子进程；`stop.sh` 按 pidfile 优先、exe 名兜底，只动本项目进程
（覆盖 `app/core-rs/target/release/whorl`、`vendor/*/chrome`、`<home>/kernel/*/chrome` 与 `app/desktop` 下起的 Electron）。

### Windows：构建 → 安装 → 直接可用（分发版自带指纹内核）

在仓库根用 PowerShell 7。`scripts/build-win.ps1` 默认构建 Rust 后端（`cargo build --manifest-path app\core-rs\Cargo.toml --release --bin whorl`），并把仓库的 `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\`（`chrome.exe`、`chrome.dll`、全部 `*.dll` / `*.pak` / `*.dat` / `*.bin` / `*.json`、`locales\`、`resources\`、`Dictionaries\` 等；本机源目录实测 77 个文件 / 453,943,071 字节）整目录原样复制（含 `debug.log` 与 `Dictionaries\` 空目录）到 `dist\whorl-win32-x64\resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\`。`-Zip` 产出的 zip 同样包含这份内核；`-SkipKernel` 只供开发态跳过复制，不能与 `-Zip` 同用，源内核目录或关键文件缺失会直接报错退出。

```powershell
# 1) Rust release 构建 + 组装目录分发版 + zip（含内核与 sha256）
.\scripts\build-win.ps1 -Zip

# 2) 安装到 %LOCALAPPDATA%\Programs\whorl；覆盖旧版要 -Force（先退出正在运行的 Whorl），-Run 安装后直接启动
.\scripts\win-install.ps1 -Force -Run

# 3) 卸载：默认删除整棵安装目录（含 resources\vendor 内核与 resources\data 后端数据）及 %APPDATA%\whorl
#    -KeepData 只保留 %APPDATA%\whorl，安装目录里的 vendor/data 仍会删除
.\scripts\win-uninstall.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl"
```

`win-install.ps1` 在复制前校验源目录自带 `resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\chrome.exe` 与 `chrome.dll`，缺失则报错并以退出码 1 结束，不写安装目录/快捷方式/注册表。安装后用 `/MIR` 同步文件，因此覆盖安装会更新 `resources\vendor`，同时排除并保留旧的 `resources\data`。装好后不需要联网下载内核或手工拷贝；桌面壳从 `<安装目录>\resources\vendor\<内核>\chrome.exe` 取内核，Rust 后端也会从自身 exe（`resources\app\core\bin\whorl.exe`）向上找到同一位置。核验安装结果：

```powershell
$whorlHome = Join-Path $env:LOCALAPPDATA 'Programs\whorl'
Test-Path -LiteralPath "$whorlHome\resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\chrome.exe"  # 期望 True
Test-Path -LiteralPath "$whorlHome\resources\app\core\bin\whorl.exe"                                             # 期望 True
```

`build-win.ps1 -SkipBackendBuild` 只跳过 cargo（适合已单独编译过 release）；完整干净构建不要带它。zip 大小以脚本末行 `zip:` 与 `sha256:` 输出为准。

### 第三方检测基线（Rust `whorl-detectprobe`）

第三方检测站套件在 `app/core-rs/crates/whorl-detectprobe`：`sites` 子命令通过 CDP 打开 creepjs / pixelscan / sannysoft / browserleaks-canvas / browserleaks-webrtc，输出站点自身判读的 JSON。只需单独构建该 crate：

```powershell
cargo build --manifest-path app\core-rs\Cargo.toml --offline -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```

**采集前提（显式 opt-in）**：生产默认零 CDP，`runtime.json` 的 `sessions[id].port` 为 `0`，没有 `/json/version` 可拨，脚本会退出 `1` 且不写证据。先显式 `whorl open <窗口id> --debug-cdp --detach`，或 `whorl serve --debug-cdp` 再经其 API/UI 打开窗口。脚本用法：`-KernelVersion`（默认 `150.0.7871.186`）、`-Port <CDP端口>` 或 `-Window <窗口id>`（从 `runtime.json` 解析端口）、`-Out <文件.json>`（默认 `app\evidence\detectprobe\<KernelVersion>\<UTC时间戳>.json`）；脚本先检查 `http://127.0.0.1:<port>/json/version`，再执行真实 `whorl-detectprobe.exe sites --port <端口> --json`（未构建时回退 `cargo run -p whorl-detectprobe`），原样保存 JSON，打印红绿摘要和原始证据绝对路径。debug-CDP 本身增加调试端口/旧注入路径信号，**不能表述为生产零 CDP 等价**。

基线协议（`bare` 裸 vendor 内核 vs `debug-cdp-extension`；记录实际内核 exe 的 sha256、`arm`/`flags`/元数据；不预置分数）见 [`app/evidence/detectprobe/README.md`](app/evidence/detectprobe/README.md)。2026-12-22 在 `150.0.7871.186` 下已有真实归档：**首轮/修复前** whorl `debug-cdp-extension` 全量 [`sites-full-2026-12-22.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/sites-full-2026-12-22.json) **10 绿 / 5 红**，`bare` 裸 vendor [`sites-bare.json`](app/evidence/detectprobe/150.0.7871.186/bare/sites-bare.json) **11 绿 / 4 红**；当时两臂 `creepjs.fonts` 同为 `load 13/51` 按旧规则判红，creepjs 的 `lies` / `lied` 在该轮音频修复后的 whorl 报告均转绿；当时 whorl 相对裸核唯一状态差异为 `pixelscan.fingerprint`（whorl 报 `RED: Masking detected Fingerprint`，随机 Edge 窗口；bare 为绿）。**第二轮仅单站前后快照**：pixelscan 随机 Edge → 随机 Chrome，[`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-before.json) `summary total=6 green=2 red=4`、`fingerprint` 红、站点 `durationMs=34728`（顶层 34732）；[`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-after.json) `total=6 green=3 red=3`、`fingerprint` 绿 `No masking detected`、站点 `durationMs=8783`（顶层 8787）；`location`/`proxy`/`verdict` 仍红且与 bare 一致（主机出口 IP/时区相关）。creepjs [`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-before.json) 单站 `green=5 red=1`、`fonts` 红 `load 13/51`；[`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-after.json) `green=6 red=0`、`fonts` 绿且详情为“达到本机裸核 Windows 基线 13/51”，站点原始加载数仍 `13/51`。**修复后尚未重跑五站全量**，不得把两张单站 after 拼入全量。逐项读数、九个原始 JSON 清单、根因摘要与复现命令见 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)。归档 JSON 未自带 `.meta.json`，不补造元数据；debug-CDP 臂结果不等价于生产零 CDP，且 debug 路径走旧版带标记扩展（无 `sw.js`/`bridge.js`、无 `scripting`/`<all_urls>` 控制权限）加 CDP 兜底，**不是新 SW 握手的实测**。`tests/sites.rs` 的活体测试 `real_sites_run` 仍为 `#[ignore]`，需要 `WHORL_CDP_PORT`（未设时回退 `9300`）指向真实 debug-CDP 窗口，不随普通 `cargo test` 自动执行。

---

## 四、验证这套源码是真的

```bash
cd app/core-rs
cargo test --workspace --offline    # 期望全部 ok / 0 FAILED
cargo test --workspace --offline --quiet
cargo check --workspace --offline   # 编译检查
```

可移植性本身也有测试（不依赖本机有没有内核）：

```bash
cd app/core-rs
cargo test -p whorl-launcher --lib kernelpath -- --nocapture
```

当前 HEAD `0f537de` 的修复（以源码与测试为准）：detach 子进程在 Windows 上 spawn 前临时清除调用方 stdin/stdout/stderr 句柄的继承位、spawn 后恢复（`StdInheritGuard`），避免 `whorl open --detach` 在管道/进程捕获下挂住；`OfflineAudioContext.startRendering` 的音频扰动跳过全静音缓冲；`whorl-fpgen` 随机生成永远只发 Chrome（显式品牌覆盖仍保留，见限制 #34）；注入就绪由扩展 `sw.js` 的 `chrome.scripting.executeScript` 在请求帧 MAIN world 读回 + ISOLATED `bridge.js` 校验 + `preWebdriver === false` 硬门，旧 DOM `CustomEvent` 握手已移除；`patch_fonts.js` 与 detectprobe 字体基线规则更新（见限制 #33）；第三轮把 `FONTS_WIN` 由 51 扩到 56（新增 Bahnschrift、Cambria Math、MS Outlook、Segoe Fluent Icons、Segoe UI Emoji，覆盖 creepjs 实测的 13/13 已安装族），真机 creepjs 6/6 绿、`check`/`load` 55/56 一致（见 `creepjs-fonts-coverage-after*.json`）；SW 握手增加 `provenance` 形状校验与受限启动页文案（见限制「注入握手与受限页边界」）。另有偏好回归脚本 `scripts/verify-profile-cycles.ps1`：隔离 `WHORL_HOME` 实跑 250 项 PASS（zero-CDP/debug-CDP 各轮、关闭清理、强杀后首开自动恢复、第三方扩展 mac 与无关偏好保留、`super_mac` 清理），证据 [`app/evidence/prefs/README.md`](app/evidence/prefs/README.md)。见 `whorl-inject`、`whorl-launcher/src/open.rs`、`whorl-extctl/src/lib.rs` 与对应测试。历史数字口径与实测时间点见 [`STATUS.md`](STATUS.md) 与 [`DELIVERY.md`](DELIVERY.md) §二。

### CI / 回归（GitHub Actions）

工作流见 [`.github/workflows/ci.yml`](.github/workflows/ci.yml)：`push` / `pull_request` 触发单个 `windows-latest` job，`timeout-minutes: 45`、`permissions: contents: read`，不需要任何 secrets。工作流按 `app/core-rs/rust-toolchain.toml` 安装 `stable` / `minimal`（工作区 MSRV **1.88**，`app/core-rs/Cargo.toml` 的 `rust-version`），用 `Swatinem/rust-cache@v2` 缓存注册表与 `app/core-rs/target`，Node 24 由 `actions/setup-node@v4` 提供。白名单式 `.gitignore` 已显式放行 `.github/workflows/*.yml`。

```powershell
# 在仓库根；本地与 CI 的核心检查（无需 vendor/）
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
node app/desktop/tools/test-cdp-defaults.js
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help   # 采集前置说明；也可用 Parser::ParseFile 做 AST 检查
```

- Rust 命令在本地 `919da01` 实测 **972 passed / 0 failed / 12 ignored**（85 个测试二进制）；CI 真实执行普通单测，不运行 `--ignored`，不设 `--no-run`。12 条 live 用例的 `#[ignore]` 原因包括缺少真实 `vendor/` 内核、外网下载/Chrome Web Store、以及需要已启动的 debug-CDP 端点；CI runner 不提供这些条件。Clippy 步骤 `continue-on-error: true`（`clippy --workspace --all-targets --locked`），不阻塞 job。
- `test-cdp-defaults.js` 是纯 Node 零依赖回归（本地 **16 passed / 0 failed**），验证生产零 CDP 默认、`WHORL_DESKTOP_DEBUG_CDP=1` opt-in、`WHORL_DESKTOP_ZERO_CDP=1` 强制关闭、环境默认 headless 与 `WHORL_WINDOWS_HEADFUL=1` 仅 opt-in；不运行 `test-backend.js`，不启动 Electron 或真实后端。CI 的 PowerShell 步骤用 `System.Management.Automation.Language.Parser` 解析 `scripts/detectprobe-baseline.ps1`，任何错误即失败；不连接 CDP、不启动内核。CI 不覆盖真实内核/第三方站/外部网络实跑，第三方检测另按上一节采集。

### 已知修复与剩余限制（Rust 快照）

- **native kernel patch 仍未落地**：目前仍是扩展 `document_start` 的 JS wrapper + vendor 内核参数；只有设计与工作量评估 [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md)（估算约 **31–52 工程师日**，含 vendor 150 能力盘点与逐能力 hook 点）。第三轮已落地待构建源包 `native/patches/0001..0006`、[`native/README.md`](native/README.md)、`native/verify-patches.mjs`、`native/VERIFY.md` 与 [`scripts/build-whorl-kernel.ps1`](scripts/build-whorl-kernel.ps1)（`-Help`/`-CheckOnly`/`-FetchOnly` 实跑通过）；`node native/verify-patches.mjs --tree .tmp/whorl-native-tree` 实测 6/6 apply-check 通过。**只做了文本级 apply 校验，未编译、未编入 vendor 内核**（本机 C: 约 97 GB 空闲，不足 150 GB 构建门槛）。详情见 `README.md` §七 #32 与 `WINDOWS-PORT.md` §3.2 #1。
- **creepjs 字体项 `13/51`（按裸核基线已绿，不等于加载完整）**：首轮两臂同报 `load 13/51` 红（与裸 vendor 一致）；creepjs 的 51 个名字是跨平台表，本机只安装其中 13 个，其余 38 个原生 `local()` 拒绝。第二轮 [`creepjs-fonts-before.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-before.json) 单站 5/6、`fonts` 红 → [`creepjs-fonts-after.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-after.json) 单站 6/6、`fonts` 绿，原始加载数仍是 `13/51`，不是 `51/51`。`0f537de` 把 detectprobe 改为按本机裸 Windows 基线 13/51 判绿（分母须为 51、加载数组长度等于自报数、不低于 13）并补齐注入层 `check`/`FontFace.load` 对齐；剩余候选覆盖以当前 `whorl-fpgen/src/tables.rs` 与测试为准。修复后五站全量尚未重采，见 `README.md` §七 #33。
- **pixelscan 指纹遮罩（随机窗口已修；显式 Edge 与主机 IP 相关项仍红）**：第二轮随机 Edge [`pixelscan-before.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-before.json) 单站 2/6、`fingerprint` 红 `Masking detected`、站点 `durationMs=34728` → 随机 Chrome [`pixelscan-after.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-after.json) 单站 3/6、`fingerprint` 绿 `No masking detected`、站点 `durationMs=8783`。`0f537de` 把随机生成固定为 Chrome，已修随机窗口；显式品牌覆盖（`PUT brand`/`--fingerprint-brand=Edge`）仍受 vendor Chromium PDF viewer OOPIF / pixelscan `PDF_PLUGIN` 测试影响，known limitation。`location`/`proxy`/`verdict` 在 before/after/bare 同为红，受主机出口 IP 与时区影响。未重跑修复后五站全量，见 `README.md` §七 #34 与 `baseline-summary.md`。
- **注入握手与受限页边界**：生产零 CDP 由 `sw.js`（`chrome.scripting.executeScript` MAIN world 探针）+ `bridge.js` 校验 + `extctl` 启动栅栏 + `preWebdriver === false` 硬门判就绪；控制 manifest 显式声明 `scripting` 与 `<all_urls>` 权限。任何一步失败（未建立、超时、`mainApplied=false`、`preWebdriver` 缺失/非 false、`provenance` 形状不符）都 fail-closed 为 `injection_unavailable`，不交出裸窗口。第三轮起 SW 读取 8 个访问器的 getter 来源形状（`name`/`toString` 文本/自有属性/原型/错误接收者抛错）与 7 个 intrinsic 形状，`bridge.js` 的 `validProvenance` 严格校验；受限启动页（`about:`/`chrome://`/扩展页/Web Store 等）的失败文案会点名原因与两条出路（换普通 http/https 启动页或 `--debug-cdp`）。实机证据：[`app/evidence/prefs/handshake-v4/README.md`](app/evidence/prefs/handshake-v4/README.md)（debug-CDP 8 个访问器原生形状、zero-CDP `port=0 injectionMode=extension`、`about:srcdoc` 启动页 HTTP 500 `injection_unavailable` 文案）。MV3 扩展在 `chrome://`、Chrome Web Store、PDF viewer / 错误页等受限特权页面不能注入，不承诺页面级伪装。debug-CDP 路径仍用旧版带标记扩展（无 `sw.js`/`bridge.js`、无 `scripting`/`<all_urls>` 权限）与 CDP 兜底；`README.md` §七 与 `WINDOWS-PORT.md` §2.2 有完整说明。
- **RPA / arrange / Agent 的 CDP 依赖动作**：生产零 CDP 默认下 HTTP verify、RPA 运行（所选存活窗口全为零 CDP）、arrange（涉及存活窗口全为零 CDP）返回 `409 cdp_unavailable`，混合窗口跳过零 CDP 窗口；Agent `execute` 的 CDP 依赖动作在 HTTP 200 信封内 `ok:false`。需要时显式 `--debug-cdp`（桌面壳 `WHORL_DESKTOP_DEBUG_CDP=1`），见 `README.md` 默认口径与 §七 #35。默认无头，有头仅 `WHORL_WINDOWS_HEADFUL=1` / `--headful-windows` opt-in。

---

## 五、仓库里没有什么（以及为什么）

| 排除项 | 体积 | 理由 |
|---|---|---|
| `vendor/` | 733 MB（`chrome` 单文件 477 MB） | 第三方二进制，超 GitHub 单文件硬限；内核是外部依赖（CI 不提供，live 用例保持 `#[ignore]`） |
| `probe/npm/node_modules/` | 290 MB | Electron 二进制，`npm ci` 可重建（`package.json` + `package-lock.json` **已入库**） |
| `artifacts/` 整个 | 348 MB | 逆向证据（asar 解包、安装包、抓包），只读材料，不属于源码仓库 |
| `artifacts/unpacked/` | 194 MB | 含 `app-64.7z` 90 MB |
| `artifacts/work/` | 124 MB | 含 `Whorl-Setup-0.1.0.exe` 91 MB |
| `app/core-rs/target/`（debug/release） | 体积随构建变化 | 编译产物，`cargo build` 可重建；git 忽略 |
| `logs/**/raw/`、`logs/**/*.json` | 约 27 MB | 原始 JSON 证据，报告（`.md`）与文本证据（`.txt`）已保留 |
| `data/`、`profiles/` | 2.5 MB | 运行时数据与加密 store（含 key，不该进仓库） |
| Go 参照实现 `app/core/`、`app/desktop/stub/`、Go 辅助工具 | 已删除 | 项目已全迁 Rust（`app/core-rs/`），Go 源码与 Go 工具链不再是运行/构建依赖 |

完整规则见 [`.gitignore`](.gitignore)。

---

## 六、已知限制

- 字体层残留 1–3 个声称族与「不存在族」同宽（P1，修法已定位），见 `STATUS.md` §4 F1。
- 不宣称「能过检测站」，真实水平见 [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md)。
- 第三方检测套件依赖显式 debug-CDP；生产零 CDP 窗口没有调试端口。已归档的真实基线见 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)：首轮/修复前全量 whorl **10/15**、bare **11/15**（whorl 随机 Edge 的 `pixelscan.fingerprint` 红 / bare 绿；两臂 `creepjs.fonts` 旧规则红 `13/51`）；第二轮仅单站前后快照——pixelscan `2/6 → 3/6`（随机 Edge → 随机 Chrome，`fingerprint` 红 → 绿，站点 34728 → 8783 ms），creepjs `5/6 → 6/6`（`fonts` 按本机裸 Windows 基线 13/51 转绿，原始加载数仍 `13/51`）。**修复后五站全量尚未重跑**，不能拼接单站与全量；显式 Edge 和 host IP 相关红项仍未消，须以原始 JSON 为准，不预置或手改分数；新采集记录元数据。`tests/sites.rs` 的活体测试仍 `#[ignore]`；CI 只做普通单测/纯 Node 回归/脚本语法解析。
- 180 个历史文件里含 `<repo-root>` 绝对路径（`logs/**` 的证据快照、一次性脚本），
  不参与主构建链，属历史现场，**不修**。
