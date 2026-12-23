# WINDOWS-PORT · Windows 适配记录与已知缺口

> 本文记录 Whorl 从 Linux 环境扩展至完整支持 Windows 平台时的架构改造、当前已落地能力、已知平台差距以及复现验证命令。
> 当前后端已全面基于 Rust（[`app/core-rs`](app/core-rs/ARCHITECTURE.md)，19-crate Cargo workspace）；整体工程状态与演进计划见 [`STATUS.md`](STATUS.md) 与 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

---

## 一、Windows 适配核心模块

| 模块（Rust / Desktop / Scripts） | 改动与职责 |
|---|---|
| `app/core-rs/crates/whorl-proc` | Win32 Job Object 进程树管理、跨进程排它文件锁（`LockFileEx`）、安全主屏几何探测 `primary_display_geometry()`（`EnumDisplaySettingsW`）、`StdInheritGuard`（detach 子进程清 stdio 继承位） |
| `app/core-rs/crates/whorl-store` | AES-256-GCM 加密存储 + Windows DPAPI 密钥保护 + `main-store.json.lock` 跨进程排它锁 |
| `app/core-rs/crates/whorl-launcher` | `runtime.json` 跨进程文件锁、`openmode.rs`（Windows 有头不要求 DISPLAY）、`open.rs`（生产零 CDP 控制面 + 显式 `--debug-cdp`）、`verify.rs`（48 行读回与无拉丁字形图标字体分类） |
| `app/core-rs/crates/whorl-kernel` | Windows x64 内核清单与 zip 原生解压、`args.rs` 按宿主平台裁剪 X11/ozone/devshm 参数；生产基线不输出 `--enable-automation` / `--no-sandbox` |
| `app/core-rs/crates/whorl-server` | Windows 有头模式不再要求 DISPLAY；零 CDP 窗口上的 CDP 依赖动作返回 `409 cdp_unavailable`；`routes_windows_runtime.rs` 接入主屏物理像素 `cssLeak` 判定 |
| `app/core-rs/crates/whorl-inject` | Windows 字体目录探测 `%WINDIR%\Fonts`、56 项 Windows 候选字体表、生产零 CDP 控制模式（无页面可见标记 + MV3 SW provenance 握手） |
| `app/desktop` | `src/platform.js`（`IS_WIN`、`binName`、`isExecutableFile`、`killProcessTree`）、`src/win32-window.js`（Win32 P/Invoke 窗口枚举与排布）、`main.js` 跨平台端口探测与 `vendor/` 动态扫描 |
| 根目录与 `scripts/` | `start.ps1`、`stop.ps1`、`scripts/build-win.ps1`、`scripts/win-install.ps1`、`scripts/win-uninstall.ps1`、`scripts/detectprobe-baseline.ps1`、`scripts/build-whorl-kernel.ps1` |

---

## 二、已补齐的平台能力与剩余缺口

### 2.1 已补齐能力

| 项目 | 当前实现 | 验证方式 |
|---|---|---|
| Windows 有头主屏几何探测 | `whorl-proc::primary_display_geometry()` 读取主屏物理像素（`EnumDisplaySettingsW`），读不到才回落 `cssLeak: "unknown"`，不假装安全 | `cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-server --test routes_windows_runtime` |
| `runtime.json` 与 `main-store.json` 并发安全 | 双文件均持进程内互斥 + 跨进程文件锁（Windows `LockFileEx` / Unix `flock`），原子临时文件替换 | `cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-launcher --lib runtime`、`whorl-store` 并发测试 |
| 桌面壳窗口排列（脱离 X11 工具） | `app/desktop/src/win32-window.js` 实现 Win32 `EnumWindows`/`SetWindowPos`/`ShowWindow`；CDP 仍为第一优先，Windows 降级至 Win32（Linux 保留 xdotool） | `node app/desktop/tools/test-platform.js`、`node app/desktop/tools/test-cdp-defaults.js` |
| 目录分发与本机安装/卸载脚本 | `scripts/build-win.ps1 -Zip` 组装含内核分发包与 sha256；`win-install.ps1` 支持 HKCU 安装、快捷方式与卸载注册表；`win-uninstall.ps1` 带安全路径校验 | 见 §四 |
| 独立检测自评与第三方检测套件 | `app/core-rs/crates/whorl-detectprobe` 提供 8 项不共享注入代码的启发式探针与 `sites` 五站套件，配套 `scripts/detectprobe-baseline.ps1` | `cargo test --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe` |
| Detach stdio 继承阻塞 | `StdInheritGuard` 在 Windows spawn detached 进程前临时清除调用方 stdio 继承位并恢复 | `whorl-proc/tests/proc.rs` (`detached_child_does_not_hold_parent_stdout_pipe`) |
| 字体自检误报修正 | `whorl-launcher/src/verify.rs` 将已安装但无拉丁字形的图标字体（`MS Outlook`、`Segoe Fluent Icons`、`Segoe MDL2 Assets`）单列归类，避免拉丁测宽回落被误报为假字体 | `whorl-launcher` `fonts_check_native_icon_fonts_are_not_shells` 回归测试 |
| 前端代理视图过期回调保护 | `app/ui/assets/views/proxies.js` 及各视图接入 generation + `isConnected` 守卫，切换视图后迟到的异步回调不再污染已销毁 DOM | 无头浏览器回归 & `node scripts/check-repo-hygiene.mjs` |

### 2.2 当前已知缺口（如实记录）

- **默认生产口径：零 CDP + 全平台默认无头**：生产默认 `port=0`，不输出 `--remote-debugging-port`。`verify`、RPA、窗口排列、Agent 的 CDP 依赖动作在零 CDP 窗口上返回 `409 cdp_unavailable`（Agent 信封内 `ok:false`），需显式 `--debug-cdp`（桌面壳 `WHORL_DESKTOP_DEBUG_CDP=1`）开启。环境窗口默认无头，有头为会话级 opt-in（`whorl open --headful`、`WHORL_WINDOWS_HEADFUL=1` 或 `--headful-windows`）。
- **Windows 显式有头 CSS 泄漏（现有 `adryfish 150` 未解，替代内核已实测通过）**：当前 `vendor/` `adryfish 150` 上 `--ozone-override-screen-size` 仅在无头生效，显式有头时原生窗口几何可能泄漏宿主机分辨率（API 会如实返回 `cssLeak: true / "unknown"`），且 **2026-12-23 实测确认 `adryfish 150` 在无头与有头 Windows 下开启 `--fingerprint` 且不关 canvas 均 12 s 超时挂起**。同日实测替代方案 `aliasmode/aliasmode-chromium 159.0.8154.34` 在 Windows 有头下原生通过 `--fingerprint-screen-width=1366 --fingerprint-screen-height=768`（`screen`、`availHeight: 720`、`outerW/H` 与 `matchMedia` 全部一致）且 canvas/WebGL 无卡死，后续按 [`docs/ROADMAP.md`](docs/ROADMAP.md) 阶段 1 通过 `KernelFlavor` 切换（注意多屏宿主下 `screen.isExtended` 仍为 `true`、上游 issue `#12` 提示多屏 `--force-device-scale-factor` 菜单偏移）。
- **Windows 无 fontconfig 链路**：Chromium Windows 使用 DirectWrite，不读取 `FONTCONFIG_FILE`；启动器在 Windows 跳过 fontconfig 生成并记日志，当前 `adryfish 150` 路径由注入层 `document.fonts` 承担（切换 `aliasmode-chromium 159` 后由其内置字体包与噪声层接管）。
- **Native Chromium 补丁已冻结为按需备用**：[`native/patches/0001..0006`](native/README.md) 与 [`scripts/build-whorl-kernel.ps1`](scripts/build-whorl-kernel.ps1) 已就绪并通过文本级 `git apply --check` 验证（详见 [`native/VERIFY.md`](native/VERIFY.md)），但尚未编译为二进制；主线已改选免自编多平台预编译方案（详见 [`docs/ROADMAP.md`](docs/ROADMAP.md) §二）。
- **MV3 受限页与第三方检测边界**：
  - 生产零 CDP 由 `sw.js`（`chrome.scripting.executeScript` MAIN world 探针 + 8 访问器/7 intrinsic provenance 校验）+ `bridge.js` + `whorl-extctl` 组成 fail-closed 栅栏；Chrome 特权页（`chrome://`、`chrome-extension://`、Chrome Web Store、PDF viewer / 错误页）不在 MV3 扩展注入范围。
  - `whorl-detectprobe sites` 依赖显式 `--debug-cdp`（走旧带标记扩展路径，**不等价于生产零 CDP**）。历史上在本地 `app/evidence/detectprobe/`（被 Git 忽略）采集的 `150.0.7871.186` 对比显示：随机窗口固定为 Chrome 后 `pixelscan.fingerprint` 已由 `Masking detected` 转绿，但显式指定 Edge 品牌仍受 vendor PDF viewer OOPIF 差异影响，且 `location`/`proxy`/`verdict` 取决于出口 IP 与时区；修复后五站全量基线尚未重采，不宣称全绿。
- **代码签名与标准安装器**：目前打包为目录分发 + zip + PowerShell 安装/卸载脚本，尚未做代码签名、MSI/NSIS 安装包及远程自动更新源。

---

## 三、现有能力 vs 完整指纹浏览器的差距

| # | 差距 | 说明与演进落点 |
|---|---|---|
| 1 | **内核级 Native Patch 尚未编译替换 JS 注入** | JS 注入层仍面临原型链 / 描述符 / sandbox iframe / 受限页边界风险；已在 [`native/README.md`](native/README.md) 落地 `0001..0006` 待构建补丁源包，详细规划见 [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md) 与 [`docs/ROADMAP.md`](docs/ROADMAP.md) 阶段 3。 |
| 2 | **无跨环境指纹相似度控制** | 当前每个窗口按独立 seed 派生，尚未实现多环境防碰撞策略与模板继承（Roadmap 阶段 4）。 |
| 3 | **第三方检测持续闭环** | 需补齐修复后五站全量重采、自动写入 `.meta.json` 与 Worker / 跨进程 iframe / WebGL2 覆盖面评估（Roadmap 阶段 1）。 |
| 4 | **规模化运维与代理池调度** | 缺少代理池自动巡检/按地域匹配/风控轮换，以及高并发临时池与崩溃自愈（Roadmap 阶段 2）。 |
| 5 | **浏览器内核自动跟版** | 当前主要绑定 Chromium 150；待引入 `KernelFlavor` 能力声明与多内核动态切换（Roadmap 阶段 1）。 |

---

## 四、Windows 常用复现与验证命令（PowerShell 7）

```powershell
# 1. Rust 构建与关键模块单测
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl
cargo test  --manifest-path app\core-rs\Cargo.toml --workspace --no-fail-fast --locked

# 2. 内核获取（或手动放入 vendor\）
.\app\core-rs\target\release\whorl.exe kernel list
.\app\core-rs\target\release\whorl.exe kernel install 150.0.7871.186

# 3. 启动与停止（默认零 CDP + 默认无头）
.\start.ps1 -Mode web
.\start.ps1
.\stop.ps1

# 4. 显式 debug-CDP（排障 / verify / RPA / 第三方检测）
.\app\core-rs\target\release\whorl.exe open <窗口id> --debug-cdp --detach
# 或 .\app\core-rs\target\release\whorl.exe serve --debug-cdp

# 5. 独立探针与第三方检测基线采集（输出默认写入本地被忽略的 app\evidence\detectprobe\）
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -KernelVersion 150.0.7871.186 -Window <窗口id>

# 6. Windows 分发打包与本机安装 / 卸载
.\scripts\build-win.ps1 -Zip
.\scripts\win-install.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl" -Force -Run
.\scripts\win-uninstall.ps1 -InstallDir "$env:LOCALAPPDATA\Programs\whorl"
```

---

## 五、CI 门禁说明

工作流 [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 同时运行 `windows-latest`、`ubuntu-latest` 与 `macos-latest`：

- `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check`
- `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings`
- `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked`
- `node app/desktop/tools/test-cdp-defaults.js`
- `node native/verify-patches.mjs --selftest`
- `node scripts/check-repo-hygiene.mjs`
- PowerShell AST 语法检查全部 `*.ps1`（Windows job 专属）

CI 不拉取外部内核二进制，也不运行依赖真实内核或外网的 `#[ignore]` 活体用例。
