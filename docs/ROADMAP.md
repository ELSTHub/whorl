# Whorl 演进路线图与内核选型（ROADMAP）

> 本文档是 Whorl 开源后的统一演进路线图，汇总：**产品定位、内核选型、已修复的基线缺陷、未实现能力清单与分阶段里程碑**。
> 当前代码基线：Rust 19-crate 工作区（`app/core-rs`，99 路由）+ 原生 ESM 前端（`app/ui`）+ Tauri v2 极薄原生壳（`app/desktop-tauri`，与旧 Electron 壳 `app/desktop` 过渡并存）+ Native 补丁源包（`native/patches/0001..0006`），协议 `AGPL-3.0-only`。
> 桌面壳轻量化（Electron → Tauri v2）与 Windows / macOS / Linux 三端自动化发包的专项设计与实时进度见 [`docs/desktop-shell-and-release-plan.md`](desktop-shell-and-release-plan.md)（阶段 1、阶段 2 与阶段 3 主体已落地，待阶段 3 三端实机验收与阶段 4 全平台桌面安装器切流及下线 Electron）。
> 同类开源架构调研与后续开发参考要点见 [`docs/fury-design-notes.md`](fury-design-notes.md)（基于 `furyteamtop/fury-antidetect-browser` 的安全边界、指纹克制原则、8 上下文验证门禁与 MCP 设计取舍）。

---

## 一、产品定位：三位一体的开源浏览器底座

Whorl 的目标不是单一场景的脚本工具，而是通过**同一套单机 Rust 后端 + 模块化内核能力**统一支撑三类核心使用形态：

| 预设档位（规划） | 默认形态 | 指纹与渲染策略 | 控制面策略 | 典型用途 |
|---|---|---|---|---|
| **Daily（日常主力档）** | 默认有头、原生屏幕与硬件加速、完整音视频编解码 | **关闭全部伪装**、不注入扩展、不改 `Preferences` | 无 CDP | 脱离 Chrome 的日常工作/生活分身：强 Profile 隔离、按环境独立代理、零 Google 遥测、本地加密备份 |
| **Stealth（养号防关联档）** | 有头（需原生 `ScreenInfo`）或无头 | **全套 C++ Native 指纹** + IP/时区/语言/地理强自洽 + 持久 Profile | 默认**零 CDP**（自动化走 `extctl` 控制面） | 社媒养号、跨境运营、高隐私多账号隔离 |
| **Agent / Crawler（AI 与爬虫档）** | 默认无头高并发（可切有头人工接管）+ 临时池 | 按站点风控强度选轻/重指纹 + 代理池健康检查与轮换 | **零 CDP `extctl` 控制面** 或 **隐蔽 CDP** + **MCP Server** | AI Agent 浏览器工具、结构化提取、抗反爬采集 |

---

## 二、内核选型策略

### 1. 主力策略：零自编多平台预编译内核 + `KernelFlavor` 三引擎路由

- **策略调整（2026-12-23 实测确认）**：原计划“基于官方 Chromium 稳定 tag 自建 monolithic 内核并每季度 rebase”维护与编译成本过高（纯自用/开源协作场景回报低），且实测证实当前 `vendor/` 使用的 `adryfish/fingerprint-chromium 150.0.7871.186` 存在严重已知缺陷（**无头与有头均复现 canvas 读回 12 s 超时挂起**，上游 issue `#104` / `#112` / `#114` / `#115` 均未关闭，**无 macOS 包**，150 补丁源码至今未公开）。主线切换为**免自编、可审计的公开预编译多平台内核 + `KernelFlavor` 能力声明层**。
- **Stealth / Agent 主力引擎：`aliasmode/aliasmode-chromium`（`v159.0.8154.34-aliasmode.1`，GPL-3.0，基于 `heretic-tech/apostate` 157 补丁）**
  - **四平台预编译齐全**：`windows-x64`（`.zip`）、`macos-arm64`（`.zip`，ad-hoc 签名）、`macos-x64`（`.zip`，ad-hoc 签名）、`linux-x64`（`.tar.zst`），自带 `manifest.json`（含 `Chromium.app/Contents/MacOS/Chromium` 入口与 SHA256），与 `whorl-kernel/src/manifest.rs` 天然对齐。
  - **2026-12-23 Windows x64 实测对比（vs `adryfish 150`）**：
    - Canvas `getImageData` / `toDataURL` / `toBlob`：60–66 ms 无卡死/崩溃，子矩形读回差异 `subRectDiffs = 0`（`adryfish 150` 无头与有头均 12 s 超时）；
    - WebGL `readPixels`（32×32 RGBA）：6–11 ms 稳定无崩溃，Worker 与主线程 GPU / UA-CH / 语言 / 时区全部一致（`workerAgree = true`、`iframeAgree = true`）；
    - Windows **有头** `--fingerprint-screen-width=1366 --fingerprint-screen-height=768`：`screen`（`1366×768`、`availHeight: 720`）、`outerW/H` 与 `matchMedia(device-width/height)` 原生一致，消除单屏下 Windows 有头 `cssLeak`；
    - 开启 opt-in `--fingerprint-noise` 后，同种子跨启动哈希完全一致（Canvas `985ec3c6` / WebGL `9d61935c` / Audio44 `9f3d0814` / Audio48 `eb50a68e` / Arial `360.707`），不同种子显著区分且 `subRectDiffs = 0`；
    - UA-CH 默认输出真实 `Google Chrome 159` + `159.0.8154.34`；`--fingerprint-webrtc-udp=block` 返回 0 个 ICE candidate；Windows 上 H.264 / AAC / HEVC / VP9 / AV1 的 `canPlayType` 与 `MSE` 均为 `probably` / `true`（Linux 编解码能力待单独实测）。
  - **已知约束与接入注意事项**：
    - **禁止跨 OS 伪装**：Windows 宿主机传 `--fingerprint-platform=macos` 触发 `GPU process launch failed: error_code=63`；遵循上游建议——Windows / Linux 宿主用 Windows persona，macOS 宿主用 macOS persona；
    - `--fingerprint-noise` 仅按参数**存在性**生效（传 `=false` 仍会开启），关闭时严禁输出；且上游提示跨缩放对比可检测噪声，默认按需开启；
    - Windows 多屏环境下有头 `screen.isExtended` 会反映宿主机多屏（实测为 `true`）；Windows 多屏 `--force-device-scale-factor` 存在已知菜单偏移（上游 issue `#12`）；
    - macOS 包为 ad-hoc 签名（首次需 `xattr -cr`），存在 Widevine EME 差异（上游 issue `#13`）及 `iphey` 字体过滤已知局限；
    - Linux 归档格式为 **`.tar.zst`**，`whorl-kernel` 解压链路须补齐 zstd 支持。
- **Daily 日常主力引擎：宿主机官方 Chrome / Edge（`stock` 档）**
  - 零编译、零下载、完整专利编解码 / Widevine DRM / 硬件加速与官方签名；Whorl 仅负责强 Profile 隔离、独立代理、零扩展注入、不改写 `Preferences` 与快照备份。
- **自研补丁源包（降级为按需/冻结）**：[native/patches/0001..0006](../native/README.md) 与 `scripts/build-whorl-kernel.ps1` 保留为长期可选档案（不再作为主线阻塞项），仅当公开预编译方案全部停更或出现无法绕开的定制需求时再启用自编译。

### 2. AI 与爬虫第二引擎：`daijro/camoucat`（原 Camoufox，MPL-2.0）
- 面向 **Linux（`x86_64` 与 `arm64`）/ macOS（`arm64` 与 `x86_64`）** 的 AI Agent 与硬反爬爬虫站点（截至 `2026-12-23` 最新 `v159.0-beta.52`，附全 6 平台预编译包、`manifest.json` 与 `fonts-bundle-v2.tar.xz`），通过统一的 `KernelFlavor` / Launcher adapter 按环境选型接入（同生态也可关注 `aliasmode/aliasmode-firefox`）。

---

## 三、开源前夕已完成清理与修复的问题

以下缺陷已在开源准备轮次关闭，并由 CI 硬门禁锁住回归：

1. **开源合规与仓库卫生**：新增 `AGPL-3.0-only` 协议声明并统一 `Cargo.toml` / `package.json`；移除随库跟踪的 `dist/whorl.exe`（改走 GitHub Releases）；清理根目录杂物文件 `x[1])`；将 UI 示例代理 IP 全面替换为 RFC 5737 文档保留网段与 RFC 2606 示例域名。
2. **Rust 后端稳定性与安全**：
   - `whorl-store` 新增 `<home>/main-store.json.lock` 跨进程排它文件锁（Windows `LockFileEx` / Unix `flock`），消除跨句柄/跨进程并发写覆盖，并消除 `load_checked()` 对 `.previous` 的重复读盘；
   - `whorl-proc` 暴露 `primary_display_geometry()`（Windows `EnumDisplaySettingsW`），恢复 `whorl-server` Windows 有头模式主屏几何实测；
   - 修复删除工作空间迁回 `default` 时可能导致的 `usedWindows > maxWindows` 额度锁死问题；
   - 清零全工作区 `cargo fmt` 差异与 `cargo clippy --workspace --all-targets` 全部警告，移除 `whorl-mail` 未使用依赖。
3. **前端 UI 与桌面壳一致性**：
   - 重写 `app/ui/assets/views/network.js`：清除旧预设中转节点硬编码 IP 与写死的 `macos 15.1` 文案，补齐自定义中转配置表单，真实刷新后端网络状态；
   - 修复 `app/ui/assets/api.js`：后端返回明确 HTTP 4xx/5xx（如零 CDP 下的 `409 cdp_unavailable`）时，GET 请求也不再误降级到 mock；各视图统一补充零 CDP 操作提示与过期异步回调守卫（`createViewGuard`）；
   - `views/api.js` 改为实时渲染 `/openapi.json` 全部端点；`views/sync.js` 已切换为直调后端 `/sync/start|stop|status` HTTP API（不再依赖 `window.whorl.sync`）；前端新增 `host.js` 统一封装宿主桥接与 `onboarding.js` 首次启动内核引导；
   - 修复桌面壳 `main.js` Windows 端端口占用探测并改为动态扫描 `vendor/` 内核目录，且已在阶段 1~3 中将核心逻辑下沉回 `app/core-rs` 并新建 Tauri v2 极薄原生壳 `app/desktop-tauri`。
4. **CI 与多平台发包门禁**：启用 Windows + Linux + macOS 三端 CI（`cargo fmt --check`、`cargo clippy -- -D warnings`、全量单测、PowerShell AST 校验、`native/verify-patches.mjs --selftest`、开源卫生门禁）以及四目标独立 CLI 瘦包发包流水线 `.github/workflows/release.yml`。

---

## 四、未实现功能与分阶段开发计划

### 阶段 1：统一内核抽象、切换预编译内核与「日常主力」可用化（1~2 周）
- [ ] **`KernelFlavor` 能力声明与动态多内核管理**：在 `whorl-kernel` 定义内核能力清单（`aliasmode-chromium` / `camoucat` / `stock` / 兼容旧 `adryfish`），补齐 `.tar.zst` 解压支持（Linux 包必需）与 macOS ad-hoc 包首次 `xattr -cr` 引导；将默认内置四平台清单由 `adryfish 150` 迁至 `aliasmode-chromium 159`（`windows-x64` / `macos-arm64` / `macos-x64` / `linux-x64`），支持安装新内核后免重启切换，并约束“宿主 OS 对齐 persona”。
- [ ] **三档 Profile 模型（`daily` / `stealth` / `agent`）**：
  - `daily` 档默认指向本机官方 Chrome / Edge（`stock`），默认有头、不加载注入扩展、不改写 `Preferences`/`Secure Preferences`，避免完整性校验误清个人配置；
  - `stealth` 档对接 `aliasmode-chromium 159`（`--fingerprint-noise` 按需 opt-in，仅存在性开关；`--fingerprint-webrtc-udp` / `--fingerprint-locale` / `--fingerprint-timezone` / `--fingerprint-screen-*` 原生直传），退场与原生重叠的 JS 包装；
  - Profile 定期自动快照备份、Chrome 书签/扩展导入、设为系统默认浏览器（桌面壳）。
- [ ] **跨平台与检测基线闭环**：
  - 在 Linux（含编解码/Canvas/无头 Xvfb）与 macOS（`arm64`、WKWebView、ad-hoc 签名与 Widevine 边界）验证 `aliasmode-chromium 159` 与 `camoucat 159`；
  - 升级 `whorl verify` / `detectprobe` 门禁：覆盖 **8 执行上下文零分歧校验**（主页面、Dedicated/Shared/Service Worker、AudioWorklet 及 3 类 iframe）并补充“未配置/关闭态”反向对照，避免验证脚本假绿（参考 [`docs/fury-design-notes.md`](fury-design-notes.md)）；
  - 规划真机 Chrome Persona 采集导出工具与“只缩不扩”一致性约束（减少纯随机拼接的非常见硬件组合），继续退场与 `aliasmode-chromium 159` 原生能力重叠或会引入二阶特征的 JS 包装；
  - 按 `app/evidence/detectprobe/README.md` 采集新内核五站基线并让 `detectprobe-baseline.ps1` 自动生成 `.meta.json`；
  - 清理或接线 `webGlRandomSwitch` / `fingerprintNoise` 等未消费字段。

### 阶段 2：AI Agent 与爬虫能力增强（2~3 周）
- [ ] **原生 MCP Server（`whorl mcp`）**：支持 `stdio` 与 `Streamable HTTP`，补齐 AI 高频原语（A11y Tree / 精简 Markdown 快照、元素 ref 点击/输入、标签页管理、等待条件、Cookie/下载管理）；遵循**凭据隔离**（代理密码、API Key 不暴露给 MCP 客户端）、随包提供内置 Skill，并支持后台无焦点启动窗口避免自动化抢占桌面焦点。
- [ ] **零 CDP 扩展控制面（升级 `whorl-extctl`）**：将 `extctl` + `sw.js` 从启动握手升级为双向轻量控制通道，让填表、导航、DOM 提取、截图在**零 CDP 模式**下直接可执行。
- [ ] **双引擎爬虫池化与代理调度**：
  - 支持 `ephemeral` 临时会话、预热池、并发上限与 OOM/崩溃自愈；
  - 面向 Linux（`x86_64` / `arm64`）与 macOS 的硬反爬任务接入 `daijro/camoucat`（Firefox）第二引擎；
  - 代理池定时健康巡检、按地域自动匹配、风控状态码自动轮换；
  - 落实 `ipLocationPauseSwitch` 的真实阻断/暂停语义。
- [ ] **人机协同接管（Human-in-the-Loop）**：无头 Agent/爬虫遇复杂登录或验证时支持一键拉起有头窗口人工接管，完成后无损交回会话。

### 阶段 3：可选自编译 Native Chromium 补丁（已冻结 / 按需启用）
- [ ] *（非当前主线阻塞项）* 仅在 `aliasmode-chromium` / `camoucat` 停更或出现无法绕开的定制需求时重启：跑通 [scripts/build-whorl-kernel.ps1](../scripts/build-whorl-kernel.ps1) 验证 `native/patches/0001..0006`，并按 [`docs/fury-design-notes.md`](fury-design-notes.md) 遵循“一补丁一向量、匿名 fd + 只读共享内存传参（不污染 `argv`）、`os_crypt` 密钥独立 fd 隔离、只缩不扩、物理边缘抗锯齿加噪”等原则补齐所需补丁。

### 阶段 4：代码模块化与分发成熟化（持续）
- [ ] 拆分 `whorl-launcher/src/{open.rs,verify.rs}` 与 `whorl-server/src/routes_misc.rs` 等超大单文件。
- [ ] 评估桌面壳 ↔ 本地 Rust 后端改用 **Unix Socket / Windows Named Pipe**（减少默认本地 TCP 端口暴露面；Web/Local API 显式开启），以及纯客户端加密的可迁移 Profile Bundle 备份方案。
- [ ] 真实公网 IMAP（Gmail/QQ 及 GBK/Shift_JIS 字符集）验证。
- [ ] 跨环境指纹相似度/防碰撞策略与模板继承。
- [ ] 完成 Tauri v2 桌面壳三端验收、自动化安装器与可选代码签名/公证（并正式下线旧 Electron 壳）。
