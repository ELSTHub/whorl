# Whorl 指纹效果分层验证指南

> 本文档定义 Whorl 在日常开发、PR 合并、内核升级与版本发布时的 **4 层验证体系（L0–L3）**，解决「只跑单测抓不到指纹失效」与「每次都跑外网检测站又慢又容易误报」之间的矛盾。

---

## 1. 为什么必须分层

| 层级 | 承载形式 | 外部依赖 | 典型耗时 | 确定性 | 回答的问题 |
|---|---|---|---|---|---|
| **L0 契约单测** | `cargo test` / Golden / 卫生门禁（[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)） | 无内核、无外网 | 秒级–分钟级 | 100% | 参数拼装、一致性规则、加密存储、接口契约有无破坏 |
| **L1 离线真内核 E2E** | [`scripts/verify-fingerprint-e2e.ps1`](../scripts/verify-fingerprint-e2e.ps1) + [`scripts/verify-profile-cycles.ps1`](../scripts/verify-profile-cycles.ps1)（[`.github/workflows/fingerprint-verify.yml`](../.github/workflows/fingerprint-verify.yml)） | 真实内核、**零外网**（全部 `127.0.0.1`） | 20–90 秒 | 高（离线可控） | 指纹是否真落地、跨上下文/HTTP头/CSS是否一致、同种子跨重启稳定、不同种子隔离、零 CDP 无痕迹、性能无卡死 |
| **L2 第三方 5 站基线 Diff** | [`scripts/detectprobe-baseline.ps1`](../scripts/detectprobe-baseline.ps1)（`-Auto -DiffLatest`） | 真实内核 + 外网 5 站 | 3–10 分钟 | 中（受站方改版/网络抖动影响） | CreepJS / PixelScan / Sannysoft / BrowserLeaks 眼中是否有**新增红项（NEW RED）** |
| **L3 生产零 CDP + 真代理复核** | [`scripts/open-manual-check.ps1`](../scripts/open-manual-check.ps1) + 人工 Checklist + 长期养号 | 真实内核 + 真实代理 + 目标业务站 | 2–5 分钟（+ 数天业务观察） | 贴近真实风控 | 无 `--debug-cdp` 下的真实暴露面、出口 IP/DNS/WebRTC/TLS(JA3/JA4)/时区语言一致性与目标站风控表现 |

> **核心原则**：L0/L1 追求 100% 离线确定性，作为代码改动硬门禁；L2 采用「与宿主机裸 Chrome 基线 + 历史基线 Diff」只拦 `NEW RED`；L3 覆盖 CDP 自动化无法等价的生产零 CDP 与真代理链路。

---

## 2. 完整检查清单（含补充维度）

### L0：纯代码契约与卫生门禁
- `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check`
- `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings`
- `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked`
- `node scripts/check-repo-hygiene.mjs`

### L1：离线真内核指纹回归（`verify-fingerprint-e2e.ps1` + `verify-profile-cycles.ps1`）
全部在隔离临时 `WHORL_HOME` + 本地 `127.0.0.1` 探针页完成，绝不污染 `data/`：
1. **落参自洽（L1.1）**：`whorl verify <id> --json` 硬指标全绿（`hardFail == 0`），确认 UA / CPU / 内存 / WebGL / 屏幕 / 时区 / 语言真正落进内核。
2. **独立探针（L1.2）**：`whorl-detectprobe --port <p> --json` 全绿（`red == 0`）。它和 `whorl verify` 共享 `crossContext` 和 `behaviorContracts` 两项本机检查。8 个上下文包括主页面、Dedicated / Shared / Service Worker、AudioWorklet、`about:blank` / `srcdoc` / 同源 HTTP iframe。AudioWorklet 只比较实际可读取的语言环境和时区。反向对照在观测副本中移除一个上下文或改变一个字段，并用同一判定器确认会失败。行为检查覆盖 Canvas 纯色、灰阶渐变与 PNG 像素往返、WebGL 纯色读回和 Web Audio 静音输出。WebGL 不可用时明确标记跳过。
3. **HTTP 请求头 vs JS 交叉一致（L1.3）**：本地 `/echo-headers` 验证请求头 `User-Agent` 与 `navigator.userAgent` 一致、`Accept-Language` 首语种与 `navigator.language` 一致、采集 `Sec-CH-UA` 与 `navigator.userAgentData.getHighEntropyValues(...)`。
4. **Dedicated Worker 一致性（L1.3）**：Blob Worker 内的 `userAgent` / `platform` / `language` / `languages` / `hardwareConcurrency` 与主线程 100% 一致。
5. **纯 CSS `@media` vs JS `matchMedia`（L1.3）**：通过真实 `<style>@media (device-width: ...px)</style>` + `getComputedStyle` 验证，防止只骗过 JS `matchMedia`。
6. **Canvas / WebGL / Audio 性能红线（L1.3）**：记录 Canvas 2D 与 WebGL `readPixels` 耗时，硬阈值 `< 1500 ms`（防回退旧内核 12 秒卡死或高开销 hook 暴露）。
7. **WebRTC 候选检查（L1.3）**：按窗口 `webRtc` 策略检查 `RTCPeerConnection` 收集到的 ICE 候选：
   - `webRtcProxy`（默认）：直连应能收到正常候选（mDNS `.local` / srflx），SOCKS5 代理下收到经代理候选且不出现宿主机直连公网 IP；HTTP 代理若不能中继 UDP，内核原生返回 0 候选属预期行为（防泄漏），不是参数拼错。
   - `webRtcDisabled`：必须为 **0 候选**（`--fingerprint-webrtc-udp=block` + 非代理 UDP 守卫）。
   - `webRtcReal`：仅直连不加限制（会看到真实公网 srflx，预期如此）；若窗口走了代理则必须回落阻断、不暴露直连 IP。
8. **语言 / 时区 / 屏幕预设检查**：未手工锁定语言/时区时，`POST /windows/{id}/open` 前已按出口 IP 对齐——直连日本出口应为 `Asia/Tokyo` + `navigator.language === "ja-JP"`；手工设置 `languageManual=true` 时保持指定语言不变。设了 `screenPreset`（如 `1536x864`）的窗口读 `screen.width/height` 与 `devicePixelRatio` 应精确等于预设档位（`1536`、`864`、`1.25`）。
8. **同种子跨重启稳定（L1.4，`full` 模式）**：窗口 A 关闭重开后，Canvas / WebGL / Audio 哈希、UA / Screen / Timezone / Languages 100% 不变，且同源 `localStorage` 持久化保留。
9. **不同种子跨窗口隔离（L1.5，`full` 模式）**：窗口 B 读不到窗口 A 的 `localStorage` 标记（profile 目录物理隔离），且 A/B 指纹签名可区分。
10. **生产零 CDP 命令行红线与崩溃恢复（L1.6 + `verify-profile-cycles.ps1`）**：生产 `whorl open --detach` 的 `runtime.json` 中 `port == 0`、命令行无 `--remote-debugging-port` / `--enable-automation`、保留 `--load-extension` 且不携带扩展白名单禁用参数（允许窗口内手动安装 Chrome 商店扩展），强杀进程树后重开可自愈，关闭后无残留进程与锁文件。

### 独立 Chrome 反向对照

`whorl verify <id> --control-chrome "C:\Program Files\Google\Chrome\Application\chrome.exe" --json` 额外启动临时、无头、未配置的 Chrome，将其实际 CPU 核数交给原窗口的同一判定器。请使用显式配置了不同核数的测试窗口。若核数相同、缺少明确期望值或判定器接受了不同核数，硬指标 `unconfiguredChromeCpu` 失败。对照只验证 CPU，默认不启动第二个浏览器。

### 采集本机 Chrome Persona

```powershell
whorl persona capture --chrome 'C:\Program Files\Google\Chrome\Application\chrome.exe' --output persona.json
whorl create --name '本机配置' --persona persona.json
```

采集命令使用独立临时 Chrome 用户目录和本机回环探针页。JSON 记录浏览器版本、CPU、内存、屏幕、WebGL、WebGPU、字体样本、音频延迟、可用语音语言、媒体设备计数和定位权限状态。媒体计数以当前权限下的浏览器枚举结果为准。采集不申请权限、不读取位置，也不保存设备标签或 ID。省略 `--output` 时输出到 stdout，指定文件时要求文件尚不存在。`--headless` 适用于无桌面会话，屏幕、GPU 和音频以该会话的观测结果为准。浏览器未提供的可选能力在报告中标记为空。旧版 Persona 文件缺少新增观测字段时仍可导入。

`whorl create --persona` 默认选择当前宿主机的系统。采集系统、目标 `--os` 与当前宿主机必须一致。它取 Chrome 观测和当前宿主机的共同 CPU、内存上限。`--cpu` 和 `--memory` 可以显式降低，超限会在创建环境前报错。显式指定 `--screen-preset` 时，逻辑宽高和按 DPR 换算的物理宽高均不得超过采集值。未指定预设时沿用原行为。未重新探测目标显示器，GPU、字体、音频和语音数据仅供核对。

在 AliasMode Chromium 159 上，可用 `whorl create --host-gpu --geolocation 12.25,-34.5` 为新环境显式配置宿主 GPU 和固定定位。两个选项可独立使用。定位仍沿用站点权限，坐标会出现在内核命令行中。Local API 对应字段为 `hostGpu` 和 `geolocationOverride`（`[纬度, 经度]`，传 `null` 清除）。宿主 GPU 模式下，`--fingerprint-explain` 仍可能显示目录 GPU，实际渲染以页面读回为准。

Windows 上已用核对过发布哈希的构建测试。宿主 GPU 模式的 WebGL 型号、WebGPU 特性和纹理限额与同机 Chrome 匹配，`requestDevice()` 成功。有头定位从 `prompt` 开始，拒绝时读不到坐标，授权时返回配置值。

桌面端在新建或编辑窗口的「高级选项 → 内核能力」下提供「隐藏媒体设备」和「使用宿主 GPU」（仅非 MiniBlink 窗口显示）。外层「高级选项」与该分组默认折叠，新窗口的两项开关默认关闭，每次开启需单独确认。两项开关在全局「禁止切换代理与指纹」开启时也可修改，保存后重新打开浏览器窗口生效。开启「隐藏媒体设备」会在保存时联动关闭 `fingerprintNoise` 并清空 `screenPreset`。

`whorl create --allow-font "Times New Roman" --allow-font Consolas --hide-media-devices` 可选择本地字体允许列表及隐藏网页媒体设备。两项可独立使用，对应 Local API 字段为 `allowedLocalFonts` 和 `hideMediaDevices`。启用其中任一项会用宿主设备作为基线，并保留 Whorl 的语言、时区和网络配置。浏览器不会安装缺失的字体。两项均要求 Chromium 内核（MiniBlink 不支持），且不能与 `fingerprintNoise`（噪声开启）或 `screenPreset`（屏幕预设）同时使用；`whorl create` 在启用其中任一项时会自动关闭 `fingerprint_noise`；若同时显式传入屏幕预设，仍需避免让 `screenPreset` 落库，否则会被互斥校验拒绝。

Windows 真机对照中，未列入允许列表的 Arial 在 DOM、Canvas 和 Worker 中回退，CSS `local()` 无法加载它；允许的 Times New Roman 保持可用。全隐藏模式下设备枚举为零，获准的本机麦克风打开也返回 `NotFoundError`。对照组能打开麦克风。本机没有可供对照的物理摄像头，浏览器测试设备可绕过数量配置。媒体访问权限仍由浏览器管理。组合配置通过 13 项硬指标。

### AliasMode 159 预编译内核的三项边界

以下结果基于校验过官方发布哈希的 Windows x64 构建 `v159.0.8154.34-aliasmode.1`。这些结论适用于该构建及已验证的测试路径。

| 项目 | 实测与上游状态 | Whorl 当前方案 |
|---|---|---|
| 部分媒体设备限制 | 上游设备目录允许把配置项映射到宿主设备，部分场景会使用合成设备。测试设备仍能打开，无法据此认定真实设备路径有缺陷。常规设备全隐藏已验证，部分设备配额及真实摄像头未验收。[上游媒体补丁](https://github.com/aliasmode/aliasmode-chromium/blob/v159.0.8154.34-aliasmode.1/patches/0177-media-the-persona-device-list-replaces-the-host-list.patch) | 需要音视频时沿用 Chromium 站点权限。无需网页媒体设备时用 `--hide-media-devices`。不提供逐设备筛选。 |
| 动态电池事件 | 配置自定义电池后，上游只交付一次静态快照，并跳过系统电池监听。静态状态已实测，该行为符合补丁设计。[上游电池补丁](https://github.com/aliasmode/aliasmode-chromium/blob/v159.0.8154.34-aliasmode.1/patches/0089-battery-status-from-profile.patch) | 需要真实状态变化时沿用内核的宿主电池路径，不下发自定义电池配置。 |
| WebGPU 逐项限制 | 文档描述了特性和限额约束。实测配置移除 `timestamp-query` 并将 `maxTextureDimension2D` 降至 8192 后，有头及无头仍能在不同 adapter 上分别请求该特性和 16384 的限额。记录为该构建上的疑似缺陷，尚未找到上游确认。[上游 Profile 格式](https://github.com/aliasmode/aliasmode-chromium/blob/v159.0.8154.34-aliasmode.1/docs/reference/profile-schema.mdx#webgpu) | 需要宿主真实 GPU 能力时用已验证的 `--host-gpu`。在新预编译版本通过验收前不开放逐项限制。 |

未来升级内核时，分别检查三组正反对照。用真实麦克风和摄像头比较枚举、允许设备打开和被限制设备拒绝。电池测试同时检查状态变化和事件派发。WebGPU 在有头和无头分别检查 adapter 特性、公开限额和 `requestDevice()` 的接受与拒绝。

### L2：第三方 5 站基线 Diff（`detectprobe-baseline.ps1`）

可在 `-Baseline` 或 `-DiffLatest` 之外传入 `-HostBaseline <裸Chrome报告.json>`，分别显示宿主机也出现的红项及与宿主机的差异。宿主机对照仅作解释，历史回归仍会失败。与历史基线相比缺失检查项也会失败，显式选站时仅比较返回站点。裸 Chrome 报告请保存在历史基线目录外。

本地历史记录（159.0.8154.34，2026-12-24 UTC，原始文件位于本机 app/evidence/detectprobe 下，未纳入 Git）：

| 文件 | 站点 | 通过 / 总项 | 红项 | 采集错误 |
|---|---:|---:|---:|---:|
| 20261224T014543Z.json | 5 | 11 / 15 | 4 | 0 |
| 20261224T022404Z.json | 5 | 12 / 15 | 3 | 0 |
| 20261224T040039Z.json | 5 | 13 / 15 | 2 | 0 |

相邻报告各少一个红项，无新增或缺项。最后一份的两项红项均来自 PixelScan。此次仅离线回放，未重新采集外站，也未确定这三份中存在同条件裸 Chrome 对照。
覆盖 `creepjs`、`pixelscan`、`sannysoft`、`browserleaks-canvas`、`browserleaks-webrtc`：
- 始终保存原始 `whorl-detectprobe sites --json` 到 `app/evidence/detectprobe/<KernelVersion>/<UTC>.json`（原样落盘，不篡改）。
- **必须对比宿主机裸 Chrome 基线 + 上一版历史基线**：例如 Windows 上 CreepJS `fonts 13/51` 在裸 Chrome 亦为 `13/51`，不是注入退化。
- 使用 `-DiffLatest` 或 `-Baseline <json>` 时：
  - `NEW RED`（原本 green 或新增项变 red）→ **判定回归失败（exit 1）**；
  - `KNOWN RED`（基线本就为 red）→ 如实打印，不误杀；
  - `FIXED`（红转绿）→ 标注修复；
  - `errors > 0`（站点超时/解析失败）→ 判定失败（exit 1）。

### L3：生产零 CDP + 真代理人工复核（`open-manual-check.ps1`）
`--debug-cdp` 会改变被测面，无法 100% 等价于生产态，因此发版或代理改动后需人工 2–5 分钟核对：
1. **双窗隔离**：同时打开 2 个不同 seed 的零 CDP 有头窗口，肉眼对照 Canvas / WebGL / Audio 哈希互异，Cookie / localStorage / IndexedDB 独立。
2. **重开稳定**：关闭其中一个窗口再重开，指纹哈希与时区/语言保持一致。
3. **出口与网络层一致**：访问 `browserleaks.com/ip`、`browserleaks.com/dns`、`browserleaks.com/webrtc` 与 `tls.browserleaks.com/json`，确认出口 IP、DNS、WebRTC 无真实 IP 泄漏、TLS(JA3/JA4)/HTTP2 呈正常 Chrome 特征、时区语言与出口地理一致（注意绑代理时跟随的是代理出口国家/时区，例如本地 Clash 节点在土耳其则应显示 `tr-TR` + `Europe/Istanbul`，而不是宿主机直连国家的语言）。
4. **代理 fail-closed**：断开或填错代理时请求应失败，绝不静默回退到宿主机直连 IP。
5. **目标业务站 + 长期观察**：用 1–2 个测试账号按真实习惯在目标站点使用数天，这是最终金标准。

---

> **有头 / 无头默认口径说明**：Windows / macOS 桌面端 UI 打开窗口默认有头（`Settings.headless = false`），窗口级 `headless`（非 `null`）会覆盖全局默认（优先级低于请求体 `display` 与 `WHORL_WINDOWS_HEADFUL`）；上述 L1 脚本通过 CLI `whorl open`（默认无头，需 `--headful` 才有头）运行，L3 `open-manual-check.ps1` 则显式拉起有头窗口做人工复核。

## 3. 改动范围 → 必跑层级速查表

| 改动范围 | 本地必跑 | CI 自动触发 |
|---|---|---|
| 文档、UI 样式/文案、普通 CRUD 接口 | **L0** | `ci.yml` |
| `whorl-launcher` / `whorl-fpgen` / `whorl-kernel` / `whorl-inject` / `whorl-consistency` / `whorl-detectprobe` / `whorl-proxybridge` | **L0 + L1** | `ci.yml` + `fingerprint-verify.yml`（PR 自动跑 `l1-kernel-e2e`） |
| 升级 `aliasmode-chromium` 版本、改 Canvas/WebGL/WebRTC 策略、改代理链路、打正式 Release tag | **L0 + L1 + L2 + L3** | 手动触发 `fingerprint-verify.yml`（`mode=all`）+ 周定时 `l2-sites-baseline` |

---

## 4. 内核升级回归 SOP（如 `aliasmode-chromium` 升版本）

1. 在本地临时目录安装新内核：`whorl kernel install <新版本>`；
2. 跑 **L1**：
   ```powershell
   pwsh -NoProfile -File .\scripts\verify-fingerprint-e2e.ps1 -Kernel <新chrome.exe> -Mode full
   pwsh -NoProfile -File .\scripts\verify-profile-cycles.ps1 -Kernel <新chrome.exe>
   ```
3. 跑 **L2** 建新版本基线（并可与上一版本基线做 `-Baseline` Diff）：
   ```powershell
   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -Kernel <新chrome.exe> -KernelVersion <新版本> -Baseline app\evidence\detectprobe\<旧版本>\<旧基线>.json
   ```
4. 跑 **L3** 生产零 CDP 有头复核：
   ```powershell
   pwsh -NoProfile -File .\scripts\open-manual-check.ps1 -Kernel <新chrome.exe>
   ```
5. 确认无新增红项、无性能回退后，更新 `.github/workflows/fingerprint-verify.yml` 中的 `WHORL_KERNEL_VERSION` 与 `WHORL_KERNEL_DIRNAME`。

---

## 5. CLI 命令速查

```powershell
# L1：离线真内核指纹回归（默认 full；加 -Mode quick 约 20 秒）
pwsh -NoProfile -File .\scripts\verify-fingerprint-e2e.ps1 -Mode full
pwsh -NoProfile -File .\scripts\verify-fingerprint-e2e.ps1 -Mode quick -Kernel <chrome.exe>

# L1 补充：零 CDP / debug-CDP / 崩溃恢复 / 偏好清理生命周期回归
pwsh -NoProfile -File .\scripts\verify-profile-cycles.ps1

# L2：第三方 5 站自动隔离采集 + 与最新历史基线 Diff
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -KernelVersion 159.0.8154.34 -DiffLatest
# L2（仅跑指定站点或显式指定旧基线）
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -Sites creepjs,sannysoft -Baseline <old.json>

# L3：生产零 CDP 有头双窗一键拉起（人工复核）
pwsh -NoProfile -File .\scripts\open-manual-check.ps1 -Count 2
```
