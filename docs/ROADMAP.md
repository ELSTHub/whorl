# Whorl 演进路线图与内核选型（ROADMAP）

> 本文档是 Whorl 开源后的统一演进路线图，汇总：**产品定位、内核选型、已修复的基线缺陷、未实现能力清单与分阶段里程碑**。
> 当前代码基线：Rust 19-crate 工作区（`app/core-rs`，99 路由）+ 原生 ESM 前端（`app/ui`）+ Tauri v2 极薄原生壳（`app/desktop-tauri`，与旧 Electron 壳 `app/desktop` 过渡并存）+ Native 补丁源包（`native/patches/0001..0006`），协议 `AGPL-3.0-only`。
> 桌面壳轻量化（Electron → Tauri v2）与 Windows / macOS / Linux 三端自动化发包的专项设计与实时进度见 [`docs/desktop-shell-and-release-plan.md`](desktop-shell-and-release-plan.md)（阶段 1、阶段 2 与阶段 3 主体已落地，待阶段 3 三端实机验收与阶段 4 全平台桌面安装器切流及下线 Electron）。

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

### 1. 主力核心：官方 Chromium 稳定 tag + 专利编解码 + Whorl 模块化 Native Patch

- **现阶段（过渡期）**：沿用 `adryfish/fingerprint-chromium 150` 预编译二进制，优先在 `whorl-kernel` 引入 `KernelFlavor` 能力声明层，解耦 `--fingerprint-*` 与 `--whorl-patch-*` 两套参数契约。
- **长期目标（核心护城河）**：直接基于 **官方 Chromium 稳定 tag**（而非全盘继承 `ungoogled-chromium` 的所有隐私改动）自行构建 monolithic 内核，开启 `proprietary_codecs=true` + `ffmpeg_branding="Chrome"`（保证日常主力浏览器的 H.264/AAC 音视频播放与真 Chrome 编解码指纹一致），按需开关 Whorl 的 10~12 个独立 C++ 补丁：
  - 现有源包 [native/patches/0001..0006](../native/README.md)（数据通道、OfflineAudio、AnalyserNode、MediaDevices、Canvas/WebGL 读回投影、Renderer 侧 Screen）；
  - 待补核心补丁：Browser 侧 `RenderWidgetHostImpl::GetScreenInfos()`（彻底消除 Windows 有头 `cssLeak`）、反 `Runtime.enable` 侧信道泄漏（隐蔽 CDP）、UA-CH / GPU / Timezone / DirectWrite `FontCache` 白名单。
- **跟版节奏**：每 2~3 个 Chromium major（约每季度）rebase 并构建一次稳定版；构建使用按需云主机，产物经 GitHub Releases 分发（不随 Git 仓库提交二进制）。

### 2. 可选扩展引擎：Camoufox（Firefox / Gecko）
- 仅作为爬虫池面对极少数死盯 Chromium 特征站点的第二引擎，通过统一的 `KernelFlavor` / Launcher adapter 接入，不替代 Chromium 主线。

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

### 阶段 1：统一内核抽象与「日常主力」可用化（1~2 周）
- [ ] **`KernelFlavor` 能力声明与动态多内核管理**：在 `whorl-kernel` 定义内核能力清单（`adryfish` / `whorl-native` / `stock`），让 `coreVersion` 真实参与选核、`KernelSupports` 读取真实内核主版本，支持安装新内核后免重启切换。
- [ ] **三档 Profile 模型（`daily` / `stealth` / `agent`）**：
  - `daily` 档默认有头、不加载注入扩展、不改写 `Preferences`/`Secure Preferences`，避免 Chrome 完整性校验误清个人配置；
  - Profile 定期自动快照备份、Chrome 书签/扩展导入、设为系统默认浏览器（桌面壳）。
- [ ] **检测基线闭环 & JS 暴露面瘦身**：
  - 按 `app/evidence/detectprobe/README.md` 重采修复后两臂五站全量并让 `detectprobe-baseline.ps1` 自动生成 `.meta.json`；
  - 按 `docs/native-kernel-patch-plan.md` §4.3 评估并移除与 vendor 原生能力重叠的纯透传 JS 包装（实测 A/B 对比）；
  - 清理或接线 `webGlRandomSwitch` / `fingerprintNoise` 等未消费字段。

### 阶段 2：AI Agent 与爬虫能力增强（2~3 周）
- [ ] **原生 MCP Server（`whorl mcp`）**：支持 `stdio` 与 `Streamable HTTP`，补齐 AI 高频原语（A11y Tree / 精简 Markdown 快照、元素 ref 点击/输入、标签页管理、等待条件、Cookie/下载管理）。
- [ ] **零 CDP 扩展控制面（升级 `whorl-extctl`）**：将 `extctl` + `sw.js` 从启动握手升级为双向轻量控制通道，让填表、导航、DOM 提取、截图在**零 CDP 模式**下直接可执行。
- [ ] **爬虫池化与代理调度**：
  - 支持 `ephemeral` 临时会话、预热池、并发上限与 OOM/崩溃自愈；
  - 代理池定时健康巡检、按地域自动匹配、风控状态码自动轮换；
  - 落实 `ipLocationPauseSwitch` 的真实阻断/暂停语义。
- [ ] **人机协同接管（Human-in-the-Loop）**：无头 Agent/爬虫遇复杂登录或验证时支持一键拉起有头窗口人工接管，完成后无损交回会话。

### 阶段 3：Native Chromium 内核编译落地（3~6 周）
- [ ] 在独立构建机跑通 [scripts/build-whorl-kernel.ps1](../scripts/build-whorl-kernel.ps1)（Chromium 稳定 tag + `proprietary_codecs=true` + `ffmpeg_branding="Chrome"`），首次实编并验证 `native/patches/0001..0006`。
- [ ] 新增核心 C++ 补丁：
  - Browser 侧 `RenderWidgetHostImpl::GetScreenInfos()`（彻底解决 Windows 有头 `cssLeak`）；
  - 隐蔽 CDP / 反 `Runtime.enable` 侧信道补丁（服务外部 Playwright / Browser-Use 生态）；
  - UA-CH / GPU 参数表 / ICU 时区 / DirectWrite `FontCache` 白名单。
- [ ] `whorl-kernel/src/args.rs` 按 `KernelFlavor` 下发 `--whorl-patch-*`，对应 JS 包装自动退场；重跑五站全量 + 日常多媒体/扩展 + AI 任务三线验收。

### 阶段 4：代码模块化与分发成熟化（持续）
- [ ] 拆分 `whorl-launcher/src/{open.rs,verify.rs}` 与 `whorl-server/src/routes_misc.rs` 等超大单文件。
- [ ] 真实公网 IMAP（Gmail/QQ 及 GBK/Shift_JIS 字符集）验证。
- [ ] 跨环境指纹相似度/防碰撞策略与模板继承。
- [ ] Windows 代码签名、远程更新源与标准安装包（WiX / NSIS）；按需通过 `KernelFlavor` 扩展 Camoufox 备选引擎。
