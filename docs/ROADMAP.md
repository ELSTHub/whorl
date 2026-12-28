# Whorl 路线图与内核选型（ROADMAP）

> 本文记录 Whorl 的产品定位、内核怎么选、已经完成了哪些改造，以及接下来打算做什么。
> 当前基线：Rust 20-crate 工作区（`app/core-rs`，73 条 HTTP 路由 / 56 个 OpenAPI path）+ React 19 + Vite 前端（`app/ui`）+ Tauri v2 桌面壳（`app/desktop-tauri`）+ 默认内核 `aliasmode-chromium 159.0.8154.113`（Windows / Linux），协议 `AGPL-3.0-only`。
> 精简前的完整版（19 crates / 99 路由 / 15 视图 / Electron 壳 / `native/` C++ 补丁）在 `origin/archive/full-v1` 分支。当前工程状态和未闭合项见 [STATUS.md](../STATUS.md)。

## 一、产品定位

Whorl 是**本地优先的个人指纹浏览器工作台**，没有自有云端。用同一套单机后端加 `aliasmode-chromium` 原生 C++ 指纹内核，覆盖两件事：

1. **个人隐私日常与多账号隔离（主力）**：每个环境独立 Profile、独立代理，默认零 CDP 运行。支持窗口内从 Chrome Web Store 手动安装扩展。UI 打开默认有头，也能逐窗口改成无头。
2. **AI Agent / 爬虫自动化（扩展方向）**：在现有内核和代理配置之上提供 MCP Server（37 个工具，含 `network_capture` / `network_requests` 网络抓包与 HAR 导出）和零 CDP 的 `extctl` 扩展控制面，支持页面快照、点击输入、网络请求抓包、人机接管（无头切有头处理验证码再切回）。第二内核（Camoufox 系）目前只停留在评估阶段，代码里没有接入。

## 二、内核选型记录

### 1. 为什么用预编译 `aliasmode-chromium`，不自编译 Chromium

- 原计划自己跟踪 Chromium tag 维护 C++ 补丁并重编译，后来放弃：编译和维护成本太高，且当时用的 `adryfish/fingerprint-chromium 150` 有严重的已知问题（Canvas `getImageData` 无头有头都偶发 12 秒超时，上游 `#104` / `#112` / `#114` / `#115` 未关闭，无 macOS 包，150 补丁源码未公开）。
- 2026-12-23 起主线切到公开预编译的 `aliasmode/aliasmode-chromium`（GPL-3.0，基于 `heretic-tech/apostate` 补丁），由 `KernelFlavor` 枚举声明各内核支持的参数和行为。
- 默认版本已从早期的 `159.0.8154.34` 升到 **`159.0.8154.113`**（修复了字宽偏差和已知答案绘图问题）。内置清单在 `whorl-kernel/src/manifest.rs`，含 `159.0.8154.113`（Windows x64 `.zip`、Linux x64 `.tar.zst`）和旧版 `159.0.8154.34`。老窗口继续用原内核版本，升级要在设置里手动确认。

### 2. 当前内核实测特性与使用约束

- **指纹表现**：Windows x64 上 Canvas / WebGL 读回正常不卡死，同种子跨启动哈希稳定（开启噪声后也一样）、不同种子互异，`subRectDiffs = 0`，Worker 和 iframe 读数与主线程一致。
- **UA 与语言**：UA-CH 输出真实 Chrome 版本；`--fingerprint-locale` 要传 `ja-JP,ja` 这种逗号分隔列表，单传 `ja-JP` 会被内核裁成 `ja`。
- **WebRTC 三策略**：`webRtcProxy`（默认，交内核 `automatic` 处理）/ `webRtcDisabled`（`block` + UDP 守卫，0 候选）/ `webRtcReal`（直连放开，走代理回落阻断）。
- **指纹噪声**：裸参数 `--fingerprint-noise` 按存在性生效，代码只输出裸参数或不输出。新建普通窗口默认开（`fingerprintNoise: true`），存量老窗口不静默变更，列表标「未开噪声」并在编辑弹窗「内核能力」提供二次确认开关（`WHORL_KERNEL_NOISE` 环境变量可覆盖）。**已知上游边界**：`159.0.8154.113` 开启 `--fingerprint-noise` 会顺带给 `measureText()` 施加非 `1/256 px` 对齐缩放（上游无独立子开关），会导致 AliasMode 在线检测站扣 `-30`（文字宽度增长不均匀）以及 FingerprintJS Pro `fp-tampering` 告警，详见 [VERIFICATION.md](VERIFICATION.md#4-上游内核的已知边界)。
- **屏幕与几何**：`screenPreset` 有 5 档（含 `2048x1152` 与两种 `3840x2160` 物理档位），未选预设时也显式下发配对的屏幕宽高和 DPR，避免窗口位置超出屏幕边界。
- **扩展**：只传 `--load-extension` 加载握手扩展和绑定扩展，不用参数禁掉其它扩展，可以直接在窗口里逛 Chrome 商店安装。
- **边界与注意**：
  - **严禁跨 OS 伪装**：Windows 宿主伪装 macOS 会让 GPU 进程崩溃（`error_code=63`）。
  - Windows 多屏下有头 `screen.isExtended` 为 `true`；`--force-device-scale-factor` 有上游菜单偏移问题（`#12`）。
  - Linux 包是 `.tar.zst` 格式，解压靠系统 `tar --zstd`。
  - MiniBlink 132（`mb132_x64.dll`）作为 `KernelFlavor::MiniBlink` 保留在代码里当 Windows 兼容回退，能力远低于默认内核（无 CDP、无扩展、无 C++ 原生 persona）。

### 3. 已删掉的旧兼容层与冻结项

- 已删除：`adryfish` 150 内核风味、宿主机 Chrome/Edge `Daily`/`Stock` 档位、旧 `whorl inject` 子命令、JS monkey-patch 模板和 CDP 暂停点注入器。
- 自编译补丁包（`native/patches/0001..0006` 和构建脚本）冻结在 `origin/archive/full-v1`，主线不分发也不依赖。
- 未来第二引擎曾评估过 `daijro/camoucat`（Camoufox 系，面向 Linux/macOS 反爬），目前未接入。真要做时会作为新的 `KernelFlavor` 加进 adapter，不影响现有默认内核。

## 三、已经落地的基线改造

1. **开源合规与卫生**：统一 `AGPL-3.0-only`；二进制产物只走 GitHub Releases 不进仓库；示例代理统一用 RFC 5737 / RFC 2606 保留段；有 `check-repo-hygiene.mjs` 扫描密钥、路径和二进制文件。
2. **精简与收口**：移除 Mail / RPA 模块和旧 Electron 壳，后端收敛到 20 个 crate、73 条路由；前端收敛到 3 个主视图（窗口管理、扩展管理、系统设置）加表单/导入导出/升级等弹窗；桌面壳收敛为单个 Tauri v2 壳，与后端、前端一起编译成单个 `Whorl` 可执行文件，无 sidecar。
3. **存储和进程安全**：`main-store.json` AES-256-GCM 加密 + DPAPI/`0600` 密钥保护 + 跨进程文件锁；`runtime.json` 文件锁；Windows Job Object 进程树管理；导出备份与启动窗口互斥；代理和指纹默认防误改锁定（可单窗口临时解锁代理）。
4. **内核升级与出口安全**：默认内核 `159.0.8154.113`；下载先写暂存目录、可取消、成功后替换；打开窗口检测到出口 IP 变化先弹二次确认再对齐时区语言；新建窗口默认开指纹噪声；屏幕几何一致性修正。
5. **验证与 CI 门禁**：Windows + Linux 跑 fmt/clippy/test/前端 typecheck+vitest/卫生门禁（macOS CI 已移除）；`fingerprint-verify.yml` 跑 L1 真内核 E2E + 离线基准门禁（`verify-benchmark-gate.mjs`）和 L2 五站硬门禁，并新增每周上游基准规则漂移检查（自动开 Issue）；本地 `pre-commit` 在改指纹相关文件时自动跑无头基准门禁，`pre-push` 跑 L1+L2；中文 Changelog 由 `commit-msg` 钩子和 CI 双重强制。
6. **自动更新**：Tauri Updater minisign 密钥与 `latest.json` 签名已配好。启动检查更新（可选开关，默认关）只在顶部提示新版本，用户在「软件更新」卡片手动确认下载安装（不会自动重启），支持独立更新代理。
7. **自动化与同步能力**：原生 MCP Server（stdio + HTTP，32 工具、脱敏、人机接管 `noActivate`）；`.whorl` Argon2id + AES-256-GCM 加密备份导入导出；`whorl sync` 密文多设备同步服务；本机 Chrome Persona 采集与约束创建。

## 四、接下来做什么

### 阶段 1：跨平台验证和日常体验收尾（进行中）

- [ ] **Linux 实机验收**：编解码（H.264/AAC）、Canvas、无头 Xvfb 和桌面壳在真实 Linux 桌面上的完整表现。
- [ ] **生产零 CDP + 真代理复核（L3）**：补齐长期养号和五站基线持续 Diff，配合每周上游规则漂移提醒及时跟进基准变化。
- [ ] **解决 `--fingerprint-noise` 字宽线性度与 `fp-tampering` 冲突**：跟踪上游 `aliasmode-chromium` / `apostate` 修复 `measureText` 线性度或提供分维度噪声子开关；若上游长期不解决且高风控业务强依赖双达标，再评估第二内核（Camoufox/Firefox 系）或最小定向补丁（详情与实测数据见 [VERIFICATION.md](VERIFICATION.md#4-上游内核的已知边界)）。
- [ ] **Profile 便利功能**：按需补 Profile 定期快照、Chrome 书签导入等个人日常功能（做之前先确认确实需要，不盲目加功能）。

### 阶段 2：AI Agent 与自动化能力（按需推进）

- [x] 原生 MCP Server（stdio / Streamable HTTP）、零 CDP `extctl` 页面控制、人机接管（`browser_handover_human` / `browser_handover_resume`，支持 `noActivate`）。
- [ ] 爬虫池完善：临时会话池、预热、崩溃自愈，以及代理健康巡检和风控状态码自动轮换。现在虽然已有 `whorl-pool`，但代理池定时巡检和完整的按地域调度还不全。
- [ ] 视实际需求再评估 Firefox/Camoufox 系第二内核（仅在硬反爬 Chromium 过不去时考虑）。

### 阶段 3：分发与代码健康（持续）

- [x] 桌面壳走命名管道 / Unix Socket 通信；统一可执行文件分发；`.tar.zst` 内核解压与离线包支持；`.whorl` 加密备份。
- [ ] 拆分偏大的源文件（`whorl-launcher/src/open.rs`、`verify.rs`，`whorl-server/src/routes_misc.rs` 等）。
- [ ] 跨窗口指纹相似度检查与模板继承（未开始）。
- [ ] 按需配置 Windows Authenticode 代码签名（减少 SmartScreen 拦截）；桌面更新全链路在更多真实环境做升级验收。
