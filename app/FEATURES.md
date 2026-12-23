# 功能对照表 · Whorl 0.1.0 → Whorl

> 所有命令以 `whorl` 为准（2026-12-08 改名）。
> 依据：`artifacts/REPORT.md`（逆向 42 条 UI / 26 条指纹机制 / 18 个内核开关）、`artifacts/ENV.md`、`artifacts/OPENSOURCE.md`（开源底座实测）
> 判定口径：**只有亲手跑过、能复现的才算 ✅**。UI 上有按钮不算实现；字段能存不算生效。

**本表于 2026-12-05 经两轮独立校对，标 ✅ 的条目均有可复现验证命令（本轮删掉了 1 条全仓 0 命中的假命令，见 §7.4）。**

校对方法：对抗式复核（默认假设实现是坏的），68 条逐条跑命令或 CDP 读数。判定基线是**校对当刻的工作树**（仓库无 `.git`，用 sha256 定版）。

- **第八轮**（`logs/fixui-features-audit.md`）：修正到 27 / 18 / 23，并删掉一批「字段只存不用」的假 ✅。
- **第九轮**（2026-12-05 22:30 之后）：`ACCEPTANCE-ALL.md` 全功能验收给了逐条实测读数，本表据此把状态改到 **40 / 25 / 3**，每行验证命令都重新核对过存在性；升降明细见 §七。
- **第十轮（2026-12-06，独立审计后统一口径）**：本表现行状态为 **41 ✅ / 24 🟡 / 3 ⛔**（68 条不变；§二 26 行 **21✅5🟡**、§三 42 行 **20✅19🟡3⛔**）。与 40/25/3 的唯一差异是 §2#7 ClientRects 由 🟡 升 ✅。依据：`logs/audit-2026-12-06/features-recheck.md`（§结论 + 表 1 第 2 行）。
  - **2026-12-06 第三轮对码复核：§2#7 ClientRects 由 🟡 升 ✅**（实现一直是纯透传，原描述「亚像素扰动」与代码相反）。
能力边界以 [`REALWORLD-SUMMARY.md`](REALWORLD-SUMMARY.md) 为准——本表回答「功能做没做」，
不回答「真机看不看得出来」。

状态图例：
- `✅ 完整` —— 亲手验证过能用，同一行给出验证命令
- `🟡 部分` —— 能用的部分写清，缺什么写到「缺什么」列
- `⛔ 不实现` —— 写明因为缺什么依赖/能力

---

## 一、架构对照

| 层 | Whorl 0.1.0 | Whorl |
|---|---|---|
| 桌面壳 | Electron 40.8.3（`Whorl.exe` 改名） | Electron 45.6.1 |
| 前端 | React + Vite，按模块分包，`out/renderer/assets/*.js` | 原生 ES module，零构建，`app/ui` |
| 主进程 | bytenode 字节码（`.cjsc`）保护，明文旁路在 `ebrowserCommandRoutes.cjs` | Go 单二进制 `whorl`，源码全开放 |
| 指纹执行 | **特制 Chromium 内核**（运行时从后端下载，不随包分发） | fingerprint-chromium 150.0.7871.186（开源，包内自带） |
| 参数契约 | `buildOptions()` 翻译 Profile → `--fingerprint-*` | `internal/kernel.ArgsCore/ArgsCompat` 双层翻译 |
| 存储 | AES-256-GCM `main-store.json` + `main-store.key` | 同方案（AES-256-GCM + 独立 key 文件 + `.tmp`/`.previous`） |
| 服务端 | `api.whorl.invalid`（登录/团队/计费/代理商店/接码） | 本机 HTTP API `127.0.0.1:52800`（Bearer），无云依赖 |

**核心判断**：原版最值钱的部分不是前端，而是「**把 Profile 字段翻译成内核 flag**」这一层契约 + 「**设备/网络/时区/语言四线自洽**」。契约照抄了；四线自洽只做到「时区一条真自洽」，其余见 §2.1。

---

## 二、指纹机制逐条对照（26 条）

| # | 原版机制 | Whorl 实现 | 状态 | 验证命令 / 实测输出 | 缺什么 |
|---|---|---|---|---|---|
| 1 | 总种子 `--fingerprint=<int>` 驱动全部派生 | `fpgen.Generate(os, seed)`，同 seed 可复现 | ✅ | `whorl fingerprint <id> \| grep -- '--fingerprint='` → `--fingerprint=1796401176304`；`go test ./internal/fpgen -run TestDeterministic` PASS | — |
| 2 | Canvas 种子与抖动**分离** | `hash3/delta8` 逐像素三元哈希（旧 `jitter()` 已删），`EFF=seed^sessionSalt` | ✅ | CDP 连读两次（抖动关）→ `1658543168 / 1658543168` 相同；抖动开连读 4 次 → `[190015,150019,190019,190015]` 各有差异；跨会话 `-1590864896` vs `2101068160` | 抖动开时同页多次读必变，这本身是「不稳定」信号（见 README 限制 #9） |
| 3 | WebGL 厂商串（vendor + renderer 成对） | 内核 144 后删该 flag → JS 注入 `patchWebGL` 成对改 37445/37446 | ✅ | CDP：`extVendor/dirVendor` 均 `Google Inc. (NVIDIA)`、`extRenderer/dirRenderer` 均 `ANGLE (NVIDIA, …)`，`same:true` | — |
| 4 | WebGL 镜像值（二次校验） | `fpgen` 产出 `WebGLMirror` 字段 | 🟡 | `grep -rn WebGLMirrorValue app/core` → 只有 `fpgen.go` 赋值 + `model.go` 定义两处，**无读取方** | 镜像值没有消费点：verify 与注入层都不引用它，二次校验实际由 #3 的成对 patch 保证 |
| 5 | WebGPU 值 | `inject.patchWebGPU`：`navigator.gpu` 存在性 + `requestAdapter().info`（vendor/architecture/device/vendorID…） | ✅ | `go test ./internal/inject -run TestConfigWebGPU` PASS；CDP 实测 `requestAdapter().info={vendor:"nvidia",architecture:"ampere"}`，与同页 WebGL 的 `ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU…)` 同源（ACCEPTANCE-ALL §B3） | Linux 档 `requestAdapter()` 仍恒 null（宿主 SwiftShader），`webGpuOn` 只对 windows/macos 档有意义（README 限制 #26 同类） | 缺 `navigator.gpu` 存在性与 adapter info 注入；headless 内核本就不暴露 gpu 对象 |
| 6 | AudioContext 指纹 | hook `AnalyserNode.getFloatFrequencyData` + `AudioBuffer.getChannelData` | ✅ | CDP 音频 hash：注入环境 `113.8091855675084` vs 裸内核 `113.80545781169224` | — |
| 7 | ClientRects 指纹 | `patchClientRects`：**只做形态包装、值一律透传**（早先的 ±0.02px 亚像素扰动已删） | ✅ | `go test ./internal/launcher -run TestCompareRectsArePassthrough` PASS（透传的 17 必 PASS、17.005 必 FAIL）；`whorl verify` 输出 `getBoundingClientRect().top  17（透传，不加抖动）  17  PASS` | —（原描述「亚像素扰动」作废：`patchClientRects` 一直是纯透传，扰动会被 creepjs 的 rect 恒等式抓住） |
| 8 | 字体随机 | `fontRandomSwitch` → **fontconfig 屏蔽 + scan 三处改名**（`FONTCONFIG_FILE` → 每环境 `whorl-fonts.conf`，family/fullname/postscriptname 同改成 Windows 族名，`<rejectfont>` 按精确文件路径清 Linux 族名）；注入层再按四道判据收敛（形状向量 / 名字-形状 / 形状类 / 12px 整数宽） | ✅ | **最终读数（2026-12-07 第二十六轮 `wrapup`，A2 单档复验新二进制 `6932efee…`）**：声称 **36 族**、**creepjs `load 12/51`**、**列出 12 个族名全 Windows 族、零 DejaVu/Noto/Liberation**（页面全文 + 同 conf `fc-list` 50 族双查 0 命中）、`lies` **0**、空白页 `document.fonts.size` **0/0/0**、`add`→1→`delete`→0、`clear`→0、`verify` 硬指标 **14/14**（`fonts.check↔可渲染` 双向 0/0、四元签名 `18/18`）。**上一轮四档（`fc-shield`，`30b75803…`）**：`load` 12/12/2/12、12px 整数宽 `20/36`(A2)/`18/36`(B2、D2)/`18/25`(C2)、**四元签名** `36/36`/`34/36`/`25/25`/`34/36`、`check↔可渲染` 危险方向 0/0 四档、同 conf 下 `fc-list` 39/40/30/40 个族里 Linux 名 0 个 | ① 宿主「拉丁可冒充面」天花板 48–49，已用 36；② **1–3 个声称族与「不存在族名」逐位同宽**（A2 本轮 1 个 = `Times New Roman`；B2 上轮 3 个 = `Lucida Console`/`Consolas`/`Segoe UI Emoji`），**可判伪、P1、修法已定位未闭合**（按 `FcEnvSig` 聚类整簇排除，见 `logs/audit-2026-12-06/lastpatch-report.md` §未闭合）；③ 判据口径**已统一到四元签名**（第二十六轮），不再有整数宽/四元双口径；④ 分配后二次剔除 `FcPruneByEnvAbsent` 代码在但**默认关**（真机收益 0、每窗口多 2 个 chrome，`WHORL_FCSHIELD_ENVPRUNE=1` 才开） |
| 9 | Windows 字体度量 + MediaRouter 耦合 | `--fingerprint-windows-font-metrics` 时向 disable-features 补 `MediaRouter`（`ensureFontMetricsCoupling`） | ✅ | `whorl fingerprint <id> | grep -- --fingerprint-windows-font-metrics` → 该 flag 存在；`whorl fingerprint <id> | grep -o "disable-features=[^ ]*"` → 列表含 `MediaRouter`（`internal/kernel/args.go:559` 的耦合函数；原 `TestAuditFontMetricsHack` 全仓 0 命中，本轮已删） |  |
| 10 | SpeechSynthesis 语音列表 | `SpeechVoices` / `SpeechVoiceList` → 注入 `speechSynthesis.getVoices()` 假列表 + `voiceschanged` 重放 | ✅ | `go test ./internal/inject -run TestConfigSpeechMatchesLocale` PASS；CDP 实测 `getVoices().length=8` 全为 `Microsoft *`，de-DE 环境首条自动变 `Microsoft Hedda - German (Germany)`，`onvoiceschanged` 与 `addEventListener("voiceschanged")` 各触发 7 次（§B2） |  |
| 11 | CPU 核心数 | `--fingerprint-hardware-concurrency` | ✅ | 参数 `--fingerprint-hardware-concurrency=16`；CDP `navigator.hardwareConcurrency` = 16 | — |
| 12 | 内存 | core 用真名 `--fingerprint-memory`，compat 用原版名 `--fingerprint-device-memory` | ✅ | 两套参数各自存在；CDP `deviceMemory` = 8 | — |
| 13 | 平台 windows/macos | `--fingerprint-platform` + linux 分支 | ✅ | CDP `navigator.platform` = `Win32`（windows）/ `MacIntel`（macos 分支 `args.go:184`） | — |
| 14 | 平台版本 | `--fingerprint-platform-version` | ✅ | CDP `getHighEntropyValues(["platformVersion"])` → `"15.0.0"` | — |
| 15 | 品牌 + 版本 | 品牌 + 版本：`--fingerprint-brand` / `-brand-version`（UA 尾）+ `userAgentData.brands`（内核派生） | ✅ | `whorl fingerprint <id> \| grep -E "fingerprint-brand"` → 两个 flag 都在；CDP 实测 UA 尾 `Vivaldi/6.9.3447.41`，且 `brands` 随品牌变（Edge 档 = `[{Not;A=Brand,8},{Chromium,150},{Microsoft Edge,150}]`，与 `Edg/` 自洽；Opera/Vivaldi 档内核只报 Chromium，见 `app/evidence/last-two/run/probe2-fix4.json*.json`） | 改 brand 过去不重算 store 里的 UA（P2-1，**已修**：`userAgentManual` 判别位 + `fpgen.DeriveUserAgent`）；`userAgentData` 只在安全上下文（https / 127.0.0.1）存在 |
| 16 | 时区 | 真 tzdata：`internal/tzdata` 内嵌库算偏移，注入 `Date`/`Intl` 同源 | ✅ | `whorl verify`（Asia/Bangkok）：`timezone PASS`、`tzOffset -420 PASS`、`tzOffset(2026-01/-07) -420 PASS`；CDP `off:-420` 与 `Date.toString` 尾 `GMT+0700` 自洽 | — |
| 17 | 语言双写 | `--lang=` + `--accept-lang=` | ✅ | `--lang=ja-JP` + `--accept-lang=ja-JP,ja`；CDP `navigator.languages` = `["ja-JP","ja"]`；`verify languages PASS` | — |
| 18 | WebRTC IP 对齐 | WebRTC IP 对齐：内核 `disable-non-proxied-udp` + JS `patchWebRTC` 三档（strip / rewrite / off） | 🟡 | `go test ./internal/inject -run TestScriptForProxyRewrite` PASS（有代理出口 IP 时走 rewrite 分支）；`go test ./internal/inject -run TestConfigRoundTrip` PASS（`webRtcDisabled` → `cfg.WebRTCMode="block"`）；CDP 实测 `RTCPeerConnection` 收 ICE → `{"candidates":[],"err":null}`（0 candidate） | rewrite 分支要真实代理出口 IP，未单测覆盖；无代理时只退化成 strip |
| 19 | 存储配额 | 存储配额：compat 输出 `--fingerprint-storage-quota`；注入层**已**覆盖 `navigator.storage.estimate()`（`patchStorage`，quota = `storageQuota` MB） | 🟡 | `go test ./internal/inject -run 'TestStorageQuotaComesFromWindow\|TestStorageUsageStableAndProportional\|TestScriptHasStorageEstimatePatch'` PASS；node vm harness 读数 `quota=10737418240 / usage=322122547 / stable=true / ownKeys=quota,usage`（`fixA-report.md` §问题 2）；**真内核读数未验** | core 仍不输出该 flag（compat 层才有）；`storageQuota` 与站点侧真实差异未在真内核上复核 → 读数仍是脚本级证据 |
| 20 | 任务栏高度 | `fpgen/taskbar.go` 的 `TaskbarFor`：窗口声明值优先，0 时按 OS 兜底（win 40 / mac 25 / linux 27）；`ExpectedOf` 是唯一出口，注入与 verify 同源 | ✅ | `go test ./internal/fpgen -run 'TestAvailHeightFollowsTaskbarHeight\|TestAvailHeightFallbackPerOS\|TestTaskbarOutOfRangeIsClampedNotRejected'` PASS；同 seed 只改 `TaskbarHeight`：`60→avail 1380` / `0→win 1400` / `0→mac 1415` / `0→linux 1413`（`fixA-report.md` §问题 1） | — |
| 21 | 触控点数 | `MaxTouchPoints` → `navigator.maxTouchPoints` getter（`fpgen` 生成 + `ExpectedOf` 覆盖） | ✅ | `go test ./internal/inject -run TestConfigMaxTouchPoints` PASS；`PUT {"maxTouchPoints":10}` 后 CDP 读回 **10**（§B1） |  |
| 22 | 搜索引擎 | `searchEngine` 字段可写 → `--fingerprint-search-engine=<引擎>` + 末位启动 URL | ✅ | `PUT {linkEngine:"linkEngineBing"}` → 回包 `startupUrl:"https://www.bing.com"`、`searchEngine:"bing"`；`/args` 含该 flag；真开内核后 `/json/list` 的 url 为 `https://www.bing.com/`（§B6） |  |
| 23 | Portable Cookies | Portable Cookies：compat 输出 `--fingerprint-portable-cookies` | 🟡 | `whorl fingerprint <id> --compat | grep portable-cookies` → flag 存在；core 层不输出（探针 `core portable=false`） | 该 flag 当前内核未实测生效；跨版本 Cookie 迁移无实现、无验证 |
| 24 | 第三方 Cookie | disable-features 剔除 `ThirdPartyStoragePartitioning` | ✅ | 启动参数含该剔除项；跨站 iframe 实测 `{"threePCookie":true,"cookie":"audit3p=yes"}` | — |
| 25 | 关闭 WebGL 路径 | 不写 gpu-renderer，只加 `--disable-webgl` | ✅ | `webGlSwitch:false` → 参数含 `--disable-webgl`、不含 `--fingerprint-gpu-renderer`；CDP `getContext("webgl")\|\|"webgl2"` → `webgl:false` | — |
| 26 | 噪声总开关 | 噪声总开关：compat 输出 `--fingerprint-noise`；core 不消费（canvas 抖动由 `canvasRandomSwitch` 控制） | 🟡 | 探针实测 `FingerprintNoise` 翻转前后 `ArgsCore` **完全相同**（`identical_core=true`）；core 恒定 `--disable-spoofing=canvas` | total 开关不控制 core 行为（README 限制 #20） |

### 2.1 一致性工程（原版最硬的部分）

**这一节此前全部为虚。** 校对结论：`internal/consistency` 包**不存在**（`ls app/core/internal/` → fpgen/inject/kernel/launcher/model/proxy/server/store/tzdata），原表三行都是照抄原产品描述、不反映本实现。

| 原版 | Whorl 实际 | 状态 |
|---|---|---|
| geoip 三校验（出口 IP + 时区 + 语言），不一致直接抛错 | **无**。代理检测结果只是 `model.Proxy` 上的展示字段（`ExitIP/Country/Timezone/ISP`），没有与 profile 的 tz/locale 做任何比对，也没有「一键对齐」 | ⛔ 缺 consistency 包本身 |
| 有代理 → `--dns-over-https-mode=off` + `--test-type` + `--host-resolver-rules=MAP * ~NOTFOUND` | 原样照抄（`args.go:264-270`） | ✅ `whorl fingerprint <id> --proxy …` 可见三条 |
| disable-features 剔除 `AsyncDns,DnsOverHttps,DnsOverHttpsUpgrade` | 原样照抄（`kernel.DefaultDisableFeatures`） | ✅ 启动参数可见 |

---

## 三、UI 功能对照（42 条）

| # | 原版功能 | Whorl 实现 | 状态 | 验证命令 / 实测输出 | 缺什么 |
|---|---|---|---|---|---|
| 1 | 窗口管理主页 | 表格/卡片双视图 + 搜索 + 分组过滤 + 状态筛选 | ✅ | CDP（1440，`?mock=1`）：点 `[data-mode=cards]` → `.card` 12 个；点 `[data-mode=table]` → `table` 1 个 | — |
| 2 | 批量创建窗口（单次上限 + 进度） | 弹窗填数量/前缀/OS | 🟡 | `POST /windows/batch-create {"count":3}` → 实建 `BT-01..03`（真）；**默认值已与「新建窗口」同源**（2026-12-06：两条入口 36 字段逐字段一致，`canvasRandomSwitch/fingerprintNoise=true/true`，见 `TestBatchCreateMatchesSingleCreate`）；但 `windows.js` 仍是 `await` 完一次性 `width=100%`，**没有逐条进度** | 进度条是 0→100 的假过程，「逐条创建显示进度」不成立 |
| 3 | 创建/编辑窗口（三栏表单） | 基础/偏好/指纹 三 Tab，覆盖 §5.2 可见字段 | ✅ | `window-form.js:9-13` 三 Tab、`data-field=` 29 个；`PUT /windows/{id}` 改 timezone/canvasRandomSwitch 均生效并回读一致 | — |
| 4 | 随机指纹 | `POST /windows/{id}/regenerate` | ✅ | 关闭后 regenerate：`seed 1796400226720 → 1796400307456`，重开仍一致 | 运行中调用 409（合理），但 UI 未提示「先关闭」 |
| 5 | 重置指纹（批量 + 确认弹窗） | 批量操作条 + 确认弹窗 | 🟡 | `windows.js:565-595` 有确认弹窗与批量循环；但 `:590` `catch (err) { /* 继续下一个 */ }` 静默吞错，运行中环境必 409，用户只看到「成功 N 个」 | 无「先 close 再 reset」路径，失败不汇总展示 |
| 6 | 环境分组 CRUD + 排序 | 分组 CRUD + 侧栏/工具栏过滤（本轮补了改名与删除入口） | 🟡 | `go test ./internal/server -run TestGroupsAndSettings` PASS；UI 窗口页「分组」按钮 → 管理弹窗（改名/删除，删除只清 groupId）；`PUT/DELETE /groups/{id}` 已接（本轮新增） | 仍缺 order 字段与拖拽排序（后端 `PUT /groups/{id}` 不认 `order`），只有下拉过滤 | 缺 order 字段与拖拽排序（只有下拉过滤） |
| 7 | 代理中心 | 统计卡 + 列表 + 添加 | ✅ | `GET /proxies` → `total 2`，含 `account/maskedPassword/status` 派生字段；`POST /proxies` → `hasPassword:true`、`maskedPassword:"***"` | — |
| 8 | 代理批量导入（粘贴解析） | 三协议解析器 + 实时「解析 N 条 / 失败 M 条」 | ✅ | `POST /proxies/import` 三行（含一坏行）→ `count:2`、`failedN:1`，坏行带 `error:"格式不匹配…"` | — |
| 9 | 代理批量检测（出口/归属地/时区/延迟） | `POST /proxies/{id}/check`，走真实代理栈 | ✅ | → `{"ok":false,"latencyMs":5001,"error":"…socks connect … EOF"}`（真代理栈，非 mock）；`proxies.js:219` 有批量进度 | — |
| 10 | 代理续费/长效 | 弹窗静态文案 | 🟡 | `wire.go:newProxyView` 里 `Renewable: false` 恒假；无下单接口 | 无商店/续费后端（原版走云） |
| 11 | 网络接入三模式 | `internal/netroute` 三模式在**启动期**真消费：direct→`--no-proxy-server`、system→绑定代理、relay→本机 SOCKS5 转发器串「节点→目标」 | ✅ | `go test ./internal/server -run TestNetworkPerWindowEffective` PASS；实测三模式参数：direct 窗口绑了 socks5 也拿 `--no-proxy-server`；system 拿 `--proxy-server=socks5://…`+两条 DNS 锁；relay 拿本地转发器地址（§E1） |  |
| 12 | 访问链路可视化 | 前端四段链路图 | 🟡 | `network.js:104-120` 有图，但「客户端 本机 · macos 15.1」「系统代理 Clash Verge」是写死字符串，`RELAYS` 是常量（`:22-29`）；后端无链路接口 | 缺后端链路/中转探测数据 |
| 13 | 窗口同步（1 主 N 从） | 桌面壳 `desktop/src/sync.js` 真实现（CDP 录制 click/wheel/key + Input.dispatch* 广播） | 🟡 | `grep -rn "Input.dispatch" app/desktop/src` 有实现；网页端 `views/sync.js` 只 `PUT /sync` 存状态 | Web UI 不接桌面 IPC：`grep -rn "window\.whorl" app/ui` = 0，网页里点「开始同步」不会真录制/广播 |
| 14 | 一键排列（列数/间距/预览） | `POST /windows/arrange`：CDP `Browser.getWindowForTarget` + `setWindowBounds`，网格计算 + 下发 + 回读 | ✅ | `go test ./internal/server -run TestArrangeRealHeadlessWindows` PASS；实测 4 窗口 2×2：`{ok:true,columns:2,rows:2,count:4}`，grid 四格坐标全对，`readBack` 全部等于目标 bounds（§E4） | headless 下没有真实 OS 窗口可挪；Electron 壳自带的缩减版 CDP 无 `Browser.getWindow*`，会回 `browser_window_api_missing` |
| 15 | 拓展市场 | 扩展市场：`GET /extensions` + `POST /extensions/upload` + `POST /extensions/webstore`，`--load-extension` 真接线 | ✅ | `go test ./internal/server -run TestExtensionUploadAndCRUD` PASS；`/args` 与 `/proc/<pid>/cmdline` 都出现 `--load-extension=<注入扩展>,<用户扩展>`；页面 content script 读回 `data-accdemo-ext="1.2.4"`（§C1–C2） |  |
| 16 | Chrome Web Store 安装 | CRX 安装：`POST /extensions/webstore {id}` 走 `clients2.googleusercontent.com/update2`，剥 Crx3 头后解包 | ✅ | `go test ./internal/server -run TestExtensionUploadAndCRUD` PASS；实测 `fmkadmapgofadopljbjfkapdkoienihi` → 200 `React Developer Tools 8.0.0 / 2.3 MB / files:61`，`httpStatus:200`（§C3） | 204/404（下架/区域限制）如实回报，不重试 |
| 17 | 团队自定义插件上传 | 插件上传：multipart 或裸 body，`extmgr.Unpack` 解包到 `<home>/extensions/<id>/`，白名单 + 穿越/炸弹校验 | ✅ | `go test ./internal/extmgr -run "TestUnpackAllowsDataAssets|TestUnpackAllowsRealWebstoreAssets|TestUnpackRejectsExecutables"` PASS；实测 `../evil-outside.txt` → 400「含路径穿越（..）」、`/tmp/abs-owned.txt` → 400「是绝对路径」（§C1/C4） |  |
| 18 | 平台账号池 | 账号池：`accounts` 加密存 store + 按环境绑定 + CDP 真填表（不提交） | ✅ | `go test ./internal/server -run "TestAccountCRUD|TestAccountBatchSkipsInvalid|TestAccountBindToWindow|TestFillRootEndpoint"` PASS；实测建号 `hasPassword:true` 且**不回传明文**、批量 `imported:3, skipped:1`、填表后页面读回 `{"email":"…","pwLen":12}`（§D1–D2） | 批量端点只吃 `{accounts:[…]}`，顶层带 `platform` 会 400（README §7.4 P2） |
| 19 | 8 项数据同步开关 | 8 个 `*SyncSwitch` 决定 export/import 是否包含该类型 | ✅ | `cookieSyncSwitch:false, storageSyncSwitch:true` → `GET /windows/{id}/export` 响应头 `X-Whorl-Types: storage`、`X-Whorl-Skipped: bookmarks,history,tabs,cookies,passwords,indexeddb,session`；`go test ./internal/server -run 'TestExportSwitchFiltersTypes\|TestImportSwitchBlocksType'` PASS | **语义是「导出/导入范围」，不是跨设备云同步**（本机版无云端；UI 与 README 已写明） |
| 20 | 启动清理（缓存/Cookie/本地存储） | `StartupClean` 在 `cmd.Start()` 之前删目录 | ✅ | 置 cache/storage 开关为 true，手写 `Default/Cache/audit_marker` 与 `Default/Local Storage/leveldb/audit_marker`，`POST /open` 后两个 marker 均 **gone**；`launcher.go:291` 在起进程前调用 | — |
| 21 | IP 归属地保护 | `ipLocationPauseSwitch` / `ipChangeNoticeSwitch` + 出口国家变化检测（open 与 risk-check 两路，事件落盘） | 🟡 | `go test ./internal/server -run "TestRiskCountryChanged|TestRiskStorePersists"` PASS；实测假 ip-api 轮换 CN→US → `warning:{type:"ip_country_changed",notice:true}`、`GET /windows/{id}/risk-events` → `count:1`，**open 路径也带**（§E3） | 只做"变化检测 + 提示"：不做"暂停/冻结环境"；基线只存最近一次，历史事件上限由 risk store 决定 |
| 22 | 内核版本切换 + 迁移 | 内核版本切换：`coreVersion` 存储 + 列表展示；启动路径由 `ResolveKernel()` 决定 | 🟡 | `coreVersion` 经 `setStr` 落盘并可回读；`ResolveKernel()` 按环境变量 → `<home>/kernel/*` → `vendor/*` 取最高版本 | CoreVersion 不参与选内核（切换只改显示值）；无迁移代码 |
| 23 | 内核降级阻断 | 内核降级阻断：`KernelSupports` 门控 | 🟡 | `grep -rn "KernelMajorCurrent" app/core/internal/kernel/args.go` → 门控输入是常量 150 | 门控输入是常量而非实测版本 → 对任何实际内核都判「支持」；降级到 139 仍会输出 144+ 才支持的 flag |
| 24 | 内核下载/重装 | **真下载**：`POST /kernel/download` job + sha256 + 原子替换 | ✅ | → 202 `{jobId, sha256:48eff860…, sizeBytes:145806232}`；轮询 `running→extracting→done`、`percent 0→100`、`downloadedBytes 145806232`；落盘 733M；`go test ./internal/kernel -run 'TestFetchKernelOK\|TestFetchKernelTampered\|TestInstallKernel\|TestIntegrityOfKernel'` PASS | 装完不自动切换 `KernelPath`（要重启 serve 让 ResolveKernel 取到）；清单只有 1 个可下载版本；需外网 |
| 25 | 客户端/forward/插件更新 | `GET /updates` 真扫本机（`<home>/kernel/*` + `client-versions.json` + 编译期版本），`POST /updates/check` 同源 | 🟡 | `go test ./internal/server -run "TestUpdatesKernelScansDisk|TestUpdatesClientManifest"` PASS；植入清单 + 内核目录后 `updatable:2`、`0.1.0→0.2.0`、`150.0.7871.186→152.0.8100.20`（§F3） | **只检测不替换**：不替换运行中的二进制（无安全做法），切换内核仍需重启 serve |
| 26 | 启动参数/窗口尺寸七锚点 | `WindowPosition` 纯函数按 7 枚举算坐标 | ✅ | 七值实测 `TOP_LEFT 0,0` / `TOP_RIGHT 640,0` / `BOTTOM_LEFT 0,240` / `BOTTOM_RIGHT 640,240` / `LEFT 0,140` / `RIGHT 640,140` / `CUSTOM 300,200`；`go test ./internal/kernel -run TestAnchorSevenPositions` PASS | headless 下 `--window-position` 没有真实窗口可挪；锚点用指纹屏幕尺寸而非物理屏（README 限制 #6） |
| 27 | WebGL/GPU 精细控制 | WebGL/GPU 精细控制：启用/关闭 WebGL、厂商、渲染器、`--ignore-gpu-blocklist` | 🟡 | 开关与厂商/渲染器读回一致（§2 #3、§2 #25）；`deviceGpuAccelerateSwitch` → `--ignore-gpu-blocklist` 在参数里 | 「随机厂商」开关零消费者；随机只在 regenerate 重新生成指纹时发生 |
| 28 | 指纹噪音总控 | UI 开关 + 说明文案 | 🟡 | 同 §2#26：探针 `identical_core=true`，core 参数与开关无关；字段能存能回读 | 总控开关不控制 core 行为（canvas 抖动由 canvasRandomSwitch 决定） |
| 29 | 自定义定位 | 自定义定位：`geolocation` 三态（allow/deny/prompt）+ 手动经纬度 + `autoIpMatch` 用代理出口坐标 | ✅ | `go test ./internal/inject -run TestConfigGeoStates` PASS；实测 allow+manual → `perm=granted`、`{lat:37.7749,lon:-122.4194,acc:30}`；切 deny → `{code:1,message:"User denied Geolocation"}`（§B5） |  |
| 30 | 时区/语言搜索选择器 | 时区/语言搜索选择器：`ui.js` combo 支持子串匹配 + 空态；数据源可扩 | 🟡 | `grep -rn "combo" app/ui/assets/ui.js` 有实现，`window-form.js:541` 已接；实测 `Asia/Bangkok` 可搜到 | 数据源仍是 `mock.js` 的 20 条时区 / 20 条语言，非 IANA 全表（缺 Asia/Jakarta、Asia/Riyadh） |
| 31 | 团队协作 | 本地多工作空间：`/workspaces` CRUD + 按 `X-Workspace` 头隔离 | 🟡 | `go test ./internal/server -run "TestWorkspaceIsolation|TestWorkspaceCrossAccess404"` PASS；实测 default 见 `A-win`、B 见 `B-only`、跨空间按 id → **404**（§F1） | 本地等价物，不是云团队：单机无登录，`X-Workspace` 谁都能设 |
| 32 | 成员与角色 | 角色矩阵：`X-Role` → owner/admin/operator/viewer，按权限码 gate | 🟡 | `go test ./internal/server -run 'TestWorkspaceDefaults|TestWorkspaceIsolation|TestWorkspaceCrossAccess404'` PASS；实测 viewer `POST /windows`→403、`GET /windows`→200；operator `PUT /settings`→403、`POST /windows`→201；admin `DELETE /workspaces/{id}`→403（§F2） | ⛔ 不是鉴权：`X-Role` 是请求头，谁都能自称 owner —— 这是演示矩阵，不是多用户鉴权 |
| 33 | 套餐与额度 | 额度：`/workspaces/{id}/quota` + 超限 403 `quota_exceeded`，批量创建整批回滚 | 🟡 | 实测 B 空间 `maxWindows:1` 再建 → 403 `{"code":"quota_exceeded","quota":{…}}`，批量建 2 条**一条都没写**（count 仍 1）（§F1） | 删工作空间把窗口迁回 default 后 `usedWindows` 可能 > `maxWindows`（迁移不兜底，README §7.4 P2） |
| 34 | 本机 OpenAPI | Bearer + `/openapi.json` + 设置页展示 key | ✅ | `GET /openapi.json` → `paths` **67** 条；无 key 401、错 key 401、真 key 200；`GET /apiKey` 回 `{"value":"whorl_…"}`（改名后新签发的 key 走 `whorl_` 前缀；改名前后既有 store 里的 key 可能仍是旧 `whorl_` 前缀，服务端 `apiKeyMatches` 两种前缀都认） | — |
| 35 | RPA 引擎 | RPA 引擎：`internal/rpa` 用 CDP 执行 navigate/click/type/wait/eval/assert/screenshot，日志增量 + 可取消 | ✅ | `go test ./internal/server -run "TestRPAScriptE2E|TestRPAOnErrorStop|TestRPAOnErrorContinue|TestRPACancelRunning"` PASS；实测 3 步 `status:"success"` 5 条日志、`logsTotal:5`（§D3） |  |
| 36 | 内置 AI Agent | `GET /agent/schema`（8 动作 + OpenAI 风格 tools）+ `POST /agent/execute`（真执行） | 🟡 | `go test ./internal/server -run "TestAgentSchemaHasEightActions|TestAgentExecuteListWindows|TestAgentCreateAndFingerprint"` PASS；实测 `actions=8 tools=8`、`open_window`→`pid/port/injectionMode:"extension"`、`screenshot`→`bytes:8667` 真落盘、`fill_account{submit:true}` 后页面 `__submitted=true`（§F4） | **接口有、模型无**：`model.builtin=false`，要外部 LLM/脚本自己做 function calling |
| 37 | MCP 一键接入 | `/openapi.json` 67 条 paths 可作为 MCP 工具底料 | 🟡 | `curl -H "Authorization: Bearer <key>" http://127.0.0.1:52800/openapi.json | jq ".paths|length"` → **67**；`go test ./internal/server -run TestOpenAPISpec` 钉住路径齐全 | 无 MCP server 实现、无端到端验证（可被外部包装，本仓不带） |
| 38 | 临时邮箱 | 无 | ⛔ | `internal/mail` 是完整 IMAP 客户端（LOGIN/SELECT/FETCH + 字面量），但全仓无一次性地址的下发/回收代码 | 缺的是「临时邮箱服务商」（一次性地址的下发与生命周期）；`internal/mail` 已有完整 IMAP 客户端可作替代 |
| 39 | 云手机号接码 | 无 | ⛔ | `grep -rni "sms" app/` → 0 处 | 依赖第三方接码平台 |
| 40 | 代理商店 | 无 | ⛔ | 无商店/商品/下单接口 | 依赖云商店 |
| 41 | 邮件服务（IMAP） | IMAP 客户端（LOGIN/SELECT/FETCH RFC822 + 字面量解析）+ 同进程 mock + 验证码提取 | 🟡 | `go test ./internal/server -run "TestMailInbox|TestMailExtractCode|TestMailConfigNeverEchoesPassword"` PASS；mock 3 封 → `extract-code` 得 `400002`；`/mail/config` 不回显密码（§F5） | 只在 mock 上实测：本机无公网邮箱账号，真实 Gmail/QQ 未验 |TestMailConfigNeverEchoesPassword|TestMailTestEndpoint"` PASS；实测 mock 3 封 → `extract-code` 得 `400002`（`pattern:"builtin:验证码附近数字"`）、`{subject:"第 1 封"}`→`400000`、自定义正则→`pattern:"custom"`；`/mail/config` 不回显密码（§F5） | **只在 mock 上实测**：协议实现完整，但本机无公网邮箱账号，真实 Gmail/QQ 未验 |
| 42 | 打开/关闭/删除 | 全有（无权限矩阵，单用户） | ✅ | `POST …/open` → `pid/port/userDataDir`；`/close` → `closed`；`DELETE` → `{"deleted":…}` 且随后 `GET` 404 | 无权限矩阵（单用户，设计如此） |

**统计**：✅ **41** 条 / 🟡 **24** 条 / ⛔ **3** 条（数据行合计 **68**；§二 26 条 = **21/5/0**，§三 42 条 = **20/19/3**）。

> 与验收报告 §④ 的差异说明：`ACCEPTANCE-ALL.md` §④ 预估为 **≈41 / 15 / 12**，那是「保守口径 + 只跑过一遍」的估计值；本轮逐条核对时又落了两件事 —— ①几条原判 🟡 的（#18 WebRTC、#19 存储配额、#23 Portable Cookies、#26 噪声总控、§3 #22/#23/#27/#30）经复核**证据仍然不足**，保持 🟡（**#7 ClientRects 例外：2026-12-06 第三轮对码复核判 ✅**，理由见下）；②⛔ 收敛到只剩 3 条（#38 临时邮箱 / #39 接码 / #40 代理商店），因为其余原本列在 ⛔ 的全部实测已实现（#41 IMAP 也升了 🟡）。**数字以本表逐行状态为准**，每行都带可复现命令。

**本轮（第九轮）状态变化：31 条升降。** 逐条见文末 §七。

> **第十轮（2026-12-06 独立审计）唯一变化**：§2#7 ClientRects 由 🟡 升 ✅ —— 升的不是实现，是判据：`patchClientRects` 一直是纯透传（`inject/inject.go:1979-2015`），第九轮把它降级是因为表里写着「亚像素扰动」这句与代码相反的描述。描述改正后，功能面没有缺口。依据：`logs/audit-2026-12-06/features-recheck.md` 表 1 第 2 行。

上一版自述为 ✅27 / 🟡11 / ⛔8 —— 总数 46 对不上 68。第八轮逐条复核后修正过一次（27/18/23）；本轮（第九轮）按全功能验收的实测再修正一次。

⛔ 只剩 **3 条**，全部是「依赖商业云服务」：临时邮箱（#38）、云手机号接码（#39）、代理商店（#40）。**不再有「本实现没做」的 ⛔ 分类** —— 那一组的每一项现在都有实现与可复现证据，只是有的仍不完整（🟡）。

---

## 四、内核 flag 生效性实测表（最关键的一张）

原始报告认为 18 个 `--fingerprint-*` 全生效。**对 fingerprint-chromium 150 实测后修正**：

| Flag | 原版用法 | 150 实测 | Whorl 策略 |
|---|---|---|---|
| `--fingerprint=<int>` | ✅ | ✅ 生效（必须给，否则大部分伪装不启用） | core |
| `--fingerprint-platform` | ✅ | ✅ | core |
| `--fingerprint-platform-version` | ✅ | ✅（只进 UA-CH，不进 UA 串） | core |
| `--fingerprint-brand` | ✅ | ✅ 改 UA 尾，**同时**改 `userAgentData.brands`（内核实测：Edge → 多一条 `Microsoft Edge`；Opera/Vivaldi 只报 Chromium） | core |
| `--fingerprint-brand-version` | ✅ | ✅ | core |
| `--fingerprint-hardware-concurrency` | ✅ | ✅ | core |
| `--fingerprint-memory` | ✗（原版名不同） | ✅ 真名 | core |
| `--fingerprint-device-memory` | ✅ | ❌ 真名是 `--fingerprint-memory` | compat 用原名 |
| `--fingerprint-timezone` | ✅ | ❌ 不存在 | core 用 `--timezone` / compat 用原名 |
| `--fingerprint-locale` | ✅ | ❌ 不存在 | core 用 `--lang`+`--accept-lang` / compat 用原名 |
| `--fingerprint-gpu-vendor` | ✅ | ❌ 144 已删 | compat + JS 注入 |
| `--fingerprint-gpu-renderer` | ✅ | ❌ 144 已删 | compat + JS 注入 |
| `--fingerprint-webrtc-ip` | ✅ | ❌ 从未存在 | compat + RTCPeerConnection 包装 |
| `--fingerprint-screen-width/height` | ✗ | ❌ 未接线 | JS 注入 |
| `--fingerprint-device-scale-factor` | ✗ | ❌ 未接线 | JS 注入 |
| `--fingerprint-noise` | ✅ | 未测到 | compat（core 不消费，见 §2#26） |
| `--fingerprint-storage-quota` | ✅ | 未测到 | compat |
| `--fingerprint-taskbar-height` | ✅ | 未测到 | compat + JS 注入 |
| `--fingerprint-max-touch-points` | ✅ | 未测到 | compat（注入值恒 0，见 §2#21） |
| `--fingerprint-search-engine` | ✅ | 未测到 | compat（字段不可写，见 §2#22） |
| `--fingerprint-portable-cookies` | ✅ | 未测到 | compat |
| `--fingerprint-allow-3p-cookies` | ✅ | 未测到 | compat |
| `--fingerprint-windows-font-metrics` | ✅ | 未测到 | compat + MediaRouter hack |
| `--disable-spoofing=` | ✗ | ✅（Chrome 144+） | 用于反向关闭某类伪装 |
| `--disable-non-proxied-udp` | ✗ | ✅ 默认行为 | 保留 |

> **结论**：内核级只能覆盖「平台/品牌/UA/CPU/内存/语言/时区/Canvas/WebGL 图像/Audio/字体/ClientRects」。
> **屏幕分辨率、DPR、GPU 字符串、WebRTC IP 这四类必须靠 JS 注入**——这是 `internal/inject` 存在的理由，也是同类产品的共同做法。

---

## 五、不实现项的分类说明

⛔ 只剩 **3 条**，全部同类：

**依赖商业云服务（3 条）**：临时邮箱（#38）、云手机号接码（#39）、代理商店（#40）。原版由 `api.whorl.invalid` / `whorlsms.invalid` 提供，需要账号、下单、计费链路，单机复刻没有对等物。技术替代方案：

| 原版 | 本项目替代 | 位置 |
|---|---|---|
| 临时邮箱（#38） | 自己的 IMAP 收信 + 内置验证码提取 | `internal/mail`（§三 #41） |
| 云手机号接码（#39） | 验证码从邮件里提（同上）；短信类流程需另接 SMS 网关 | `POST /mail/extract-code` |
| 代理商店（#40） | 手填 / 粘贴批量导入 / 单条检测 | `POST /proxies/import`、`POST /proxies/{id}/check` |

**原先列在「B. 本实现没做」的 14 项，现在全部有实现**：WebGPU（#5 ✅）、字体随机（#8 ✅）、SpeechSynthesis（#10 ✅）、触控点数（#21 ✅）、搜索引擎（#22 ✅）、网络三模式（#11 ✅）、一键排列（#14 ✅）、扩展市场（#15 ✅）、CRX 安装（#16 ✅）、插件上传（#17 ✅）、账号池（#18 ✅）、IP 归属地保护（#21 🟡，只做检测+提示不做暂停）、自定义定位（#29 ✅）、RPA（#35 ✅）。本条不再有「技术依赖不缺但没写完」这一类 —— 剩下的不完整项都在 🟡 里写明了缺什么。

---

## 六、验收口径

- 指纹有效性以**读回值**为准，不以「进程起来了」为准（未知 flag 会被静默忽略，见 OPENSOURCE.md §9.4）
- `whorl verify <id>` 打印「期望 vs 实际」表；**硬指标 = 14 条**（`verify.HardTotal()` = `HardFields` 12 + `hardExtraFields` 2），必须全绿（`launcher_test.go` 用 `HardTotal()` 对账，加严断言时不靠手改数字）。14 条逐项：
  - `HardFields`（12）：`navigator.platform` / `navigator.userAgent` / `hardwareConcurrency` / `deviceMemory` / `languages` / `timezone` / `userAgentData.platformVersion` / **`userAgentData.brands`（2026-12-06 新增）** / **`Intl locale ↔ timezone`（2026-12-06 新增）** / **`字体度量签名互异(四元)`（2026-12-07 第二十六轮 `wrapup` 取代原「字体名字-形状零矛盾」的硬位；名字-形状折进本行 `violations==0`）** / **`空白页 FontFaceSet 为空`（第二十轮新增）** / **`fonts.check↔可渲染零矛盾(全候选)`（第二十二轮 `fix-check` 新增，两个方向都必须 0）**
  - `hardExtraFields`（2）：`tzOffset(min)` / 时区自洽（offset vs `Date.toString`）
  - 表格行数同期从 **29 行 → 42 行 → 46 行 → 47 行 → 48 行**（29→42 是第十六/十八轮；42→46 是第二十轮 `fix-shape`；46→47 是第二十二轮 `fix-check`；**47→48 是第二十六轮 `wrapup`：核心硬行换成「字体度量签名互异(四元)」，12px 整数宽降为信息行 `字体整数宽互异(信息)`，名字-形状降为软行**）。A2 实测 `rowsTotal 48 / info 8`；**CLI 的 `verify --json` 与 HTTP `GET /windows/{id}/verify`** 都返回 `summary{rowsTotal/hardTotal/hardPass/fail/info}` 与 `warnings[]`（`warnings` 是 `fpgen.ScreenWarnings` 的生产消费者，空时给 `[]` 不给 `null`），老 `total`/`fail`/`rows` 语义**原样保留**（`total` 仍是硬指标数、`fail` 仍是硬失败数 —— 既有契约，桌面壳 `env-control.js` 优先读 `summary.hardPass/hardTotal`、缺失才回落老算法）。依据：`logs/audit-2026-12-06/fixD-report.md` §2 / §3 / §4.1、`fixshape-report.md` §4、`fixcheck-report.md` §3.2 / §4、**`wrapup-report.md` §2–§3**；`cmd/whorl/main.go:988-999`、`internal/server/server.go:1667-1682`、`internal/launcher/verify.go`（`HardFields` 现在 12 条）。**口径注意**：旧的「三重相等(存活/形状类/12px整数宽)」在真机上必然红（A2 实测 18/18/18 而整数宽 18/36 是正常形状），本轮已废弃。
- 注入脚本幂等：同一 seed 跨会话读回必须一致（`window[<_nx 会话随机名>]` 闸门（退化名 `__fpv1__`））
- 全部产物落 `<repo-root>/`，不依赖网络运行（内核下载除外，它是可选动作）

---

## 七、2026-12-05 全功能验收后的状态变更（第九轮）

依据：[`ACCEPTANCE-ALL.md`](ACCEPTANCE-ALL.md)（独立验收员 `full-accept`，21:14–22:30 实跑）+ 本轮逐条复核。左列是本轮前的状态，右列是现在的状态。

### 7.1 升到 ✅（§二 5 条 + §三 8 条）

| 条 | 项 | 变化 | 依据 |
|---|---|---|---|
| §2 #5 | WebGPU | ⛔ → ✅ | §B3：`requestAdapter().info={vendor:"nvidia",architecture:"ampere"}`，与同页 WebGL 同源；`TestConfigWebGPU` |
| §2 #8 | 字体随机 | ⛔ → ✅ | §B4 / 第二十六轮 `wrapup` 复验：**`creepjs load 12/51`（旧版 7/51 与裸核逐字相同）**、列出族名 12/12 全 Windows 族、零 DejaVu/Noto/Liberation、`lies` 0、声称 36 族、空白页 `document.fonts.size=0`、`add`→1→`delete`→0、四元签名 `18/18`（A2 存活 18）；**残留见 `STATUS.md` §4 F1 与 `lastpatch-report.md` §未闭合**（1–3 族同宽，P1，修法已定位） |
| §2 #10 | SpeechSynthesis | ⛔ → ✅ | §B2：8 条 `Microsoft *`、de-DE 环境首条变 Hedda、`voiceschanged` 触发 7 次；`TestConfigSpeechMatchesLocale` |
| §2 #21 | 触控点数 | ⛔ → ✅ | §B1：`PUT {maxTouchPoints:10}` → CDP 读回 **10**；`TestConfigMaxTouchPoints` |
| §2 #22 | 搜索引擎 | ⛔ → ✅ | §B6：`searchEngine:"bing"`、`/args` 有 flag、真开内核后 URL 是 bing；`TestArgsStartupURLIsBare` + `TestArgsMatchesActualLaunch` |
| §3 #11 | 网络三模式 | ⛔ → ✅ | §E1：direct/system/relay 三种参数都真生效，relay 还能两跳连通（§E2）；`TestNetworkPerWindowEffective` |
| §3 #14 | 一键排列 | ⛔ → ✅ | §E4：4 窗口 2×2，grid 与 readBack 全对；`TestArrangeRealHeadlessWindows` |
| §3 #15 | 扩展市场 | ⛔ → ✅ | §C1–C2：上传 + `--load-extension` 真接线 + content script 真跑 |
| §3 #16 | CRX 安装 | ⛔ → ✅ | §C3：React DevTools 8.0.0 真下载（`httpStatus:200`） |
| §3 #17 | 插件上传 | ⛔ → ✅ | §C4：穿越包/绝对路径包均 400；`TestUnpackAllowsRealWebstoreAssets` + `TestUnpackRejectsExecutables` |
| §3 #18 | 账号池 | ⛔ → ✅ | §D1–D2：建号/批量/绑定/填表全通，页面读回 `pwLen:12` |
| §3 #29 | 自定义定位 | ⛔ → ✅ | §B5：allow+manual 与 deny 两态都读回正确；`TestConfigGeoStates` |
| §3 #35 | RPA 引擎 | ⛔ → ✅ | §D3：3 步脚本真跑、5 条日志、`logsTotal:5` |

### 7.2 升到 🟡（§三 7 条）

| 条 | 项 | 变化 | 缺什么 |
|---|---|---|---|
| §3 #21 | IP 归属地保护 | ⛔ → 🟡 | 已做检测 + 提示 + 事件落盘（§E3），**不做**「暂停/冻结环境」 |
| §3 #25 | 客户端更新 | ⛔ → 🟡 | 真扫本机（§F3），**只检测不替换**运行中的二进制 |
| §3 #31 | 团队协作 | ⛔ → 🟡 | 本地多工作空间（§F1），不是云团队、无登录 |
| §3 #32 | 成员与角色 | ⛔ → 🟡 | 角色矩阵是 `X-Role` 头演示（§F2），**不是鉴权** |
| §3 #33 | 套餐与额度 | ⛔ → 🟡 | 本地额度 + 403（§F1），无计费 |
| §3 #36 | 内置 Agent | ⛔ → 🟡 | 8 动作真执行（§F4），`model.builtin=false` |
| §3 #41 | IMAP | ⛔ → 🟡 | 协议完整 + mock 实测（§F5），真实公网邮箱未验 |

### 7.3 降级 / 语义纠正（4 条）

| 条 | 项 | 变化 | 为什么 |
|---|---|---|---|
| §2 #7 | ClientRects | ✅ → 🟡（**第十轮已回滚为 ✅**，见 §7.7） | 表里原写"亚像素扰动"，**与实现相反**：`patchClientRects` 早已改成只透传（扰动会被 creepjs 的 rect 恒等式抓住）。第九轮因此降级；但功能面从来没有缺口，第十轮把描述改正后判 ✅ |
| §2 #15 | 品牌 + 版本 | ✅ → ✅（描述纠正） | UA 尾生效；`userAgentData.brands` 也随品牌变（Edge 档实测含 `Microsoft Edge`，Opera/Vivaldi 只报 Chromium —— 内核行为，不是缺陷）。原先"brands 仍只报 Chromium 150"的描述已作废；PUT 改 brand 不重算 store UA（P2-1）已修 |
| §3 #22 | 内核版本切换 | 🟡（描述纠正） | `CoreVersion` 不参与选内核，切换只改显示值 |
| §3 #23 | 内核降级阻断 | 🟡（描述纠正） | 门控输入是常量 150，不是实测版本 |

### 7.4 删掉的假验证命令

| 原命令 | 问题 | 换成 |
|---|---|---|
| `go test -run TestAuditFontMetricsHack` | **全仓 0 命中**（`grep -rn TestAuditFontMetricsHack app/` 无结果），连 `logs/fixui-features-audit.md:34` 也抄了同一个不存在的名字 | `whorl fingerprint <id> \| grep -- --fingerprint-windows-font-metrics`（真 flag，`internal/kernel/args.go:559` 的耦合函数保证 `disable-features` 含 `MediaRouter`） |

### 7.5 本轮新增/修改的验证命令（都可复现）

```bash
cd app/core
go test ./internal/inject -run 'TestConfigWebGPU|TestConfigFonts|TestConfigSpeechMatchesLocale|TestConfigMaxTouchPoints|TestConfigGeoStates' -v
go test ./internal/extmgr -run 'TestUnpackAllowsRealWebstoreAssets|TestUnpackRejectsExecutables' -v
go test ./internal/server -run 'TestNetworkPerWindowEffective|TestArrangeRealHeadlessWindows|TestRPAScriptE2E|TestRPAOnErrorContinue' -v
go test ./internal/launcher -run 'TestIntlLocaleMatchesICU|TestCompareRectsArePassthrough|TestVerifyReusesRunningSession' -v
whorl fingerprint <id> | grep -E 'fingerprint-brand|fingerprint-windows-font-metrics'
whorl verify <id>        # 硬指标 14/14（2026-12-07 第二十二轮起：12+2；第二十轮为 11+2=13；12-06 扩项时为 9+2=11）
```

### 7.6 2026-12-06 第十四轮：两条建环境入口的默认值统一（Q1）与并发 verify（Q2）

```bash
cd app/core
# Q1：批量创建 vs 单建逐字段一致 + UI 默认值与后端同源
go test ./internal/server -run 'TestBatchCreateMatchesSingleCreate|TestBatchCreateExplicitOverrideWins|TestDefaultFingerprintSwitchesOn|TestUIFormDefaultsMatchBackend' -v
# Q2：同一环境并发 verify 的互斥（409 verify_in_progress，锁粒度按 windowId）
go test ./internal/server -run 'TestVerifyRejectsWhileLockHeld|TestVerifyLockIsPerWindow|TestVerifyDifferentWindowsNotBlocked' -v
```

真机验收（`data-fin2`，最终二进制）：`POST /windows/batch-create {count:3}` vs 三次 `POST /windows` → **36 字段 × 3 对全部 IDENTICAL**，
`canvasRandomSwitch=true / fingerprintNoise=true`；同一环境 4 个并发 `verify` → **1×200 + 3×409 `verify_in_progress`**，
4 个响应体里 `use of closed network connection` 命中 **0**。完整读数见 [`../DELIVERY.md`](../DELIVERY.md) §4.3.12。

### 7.7 2026-12-06 第十五轮：独立审计后的口径统一（6 组修复）

依据 [`logs/audit-2026-12-06/features-recheck.md`](../logs/audit-2026-12-06/features-recheck.md)（逐条对码）、[`known-gaps.md`](../logs/audit-2026-12-06/known-gaps.md)（口径裁决）、[`fixA`](../logs/audit-2026-12-06/fixA-report.md)–[`fixD`](../logs/audit-2026-12-06/fixD-report.md) 四份本轮修复记录。

**本表数字口径**（一表一套，不再并存三代）：**41 ✅ / 24 🟡 / 3 ⛔**，68 条不变。§二 26 行 = 21/5/0，§三 42 行 = 20/19/3。

| 项 | 旧 | 新 | 依据 |
|---|---|---|---|
| §2#7 ClientRects | 🟡 | ✅ | 实现一直是纯透传（`inject.go:1979-2015`）；「缺什么」列原写「亚像素扰动」，与代码相反 → 见 `features-recheck.md` 表 1 第 2 行 |
| §3#38 临时邮箱「缺什么」 | 「无邮件客户端代码」 | 「缺的是临时邮箱服务商；`internal/mail` 已有完整 IMAP 客户端可替代」 | 状态 ⛔ 保持对，理由句错 —— `internal/mail/mail.go` 是完整 IMAP 客户端，`mock.go:13` 明确写死不支持 SEARCH/STORE/IDLE |
| §六 硬指标 | 8 条（6+2） | **14 条（12+2）**（第十五轮 9+2=11；第二十轮 `fix-shape` 11+2=13；第二十二轮 `fix-check` 12+2=**14**，见 §六） | `fixD-report.md` §2；`fixcheck-report.md` §3.2；`internal/launcher/verify.go:713-757` |
| §7.5 复现命令注释 | `硬指标 8/8` | `硬指标 14/14`（原 `11/11` → `13/13` → `14/14`） | 同上 |

**本轮代码侧修完、但本表判定未变的 5 组**（功能面的状态不因"接上消费者"从 🟡 升 ✅，因为它们的缺口是能力层的，不是接线层的）：

- **taskbarHeight 跨 OS 同源**（`fixA` ①）：§2#20 仍是 ✅，但证据句换成 `TaskbarFor` 单一出口 —— 修前 mac/linux 上「窗口定位按 40 算、`screen.availHeight` 报 25/27」自相矛盾，属静默失效。
- **`navigator.storage.estimate()` 注入**（`fixA` ②）：§2#19 仍是 🟡 —— 注入层现在真覆盖 `estimate()`，但 `--fingerprint-storage-quota` 仍只在 `ArgsCompat`（core 路径不带 flag），且 `quota` 与宿主磁盘的真实差异仍需站点侧验证。
- **4 个死字段删除**（`fixA` ③）：`CanvasValue` / `AudioContextValue` / `WebGLMirrorValue` / `SpeechVoicesValue` 已删；`ClientRectsValue` 保留并标注「预留、当前无消费者」。§2#4 WebGLMirror 因此从「字段有、无人读」变成「字段已删、真实路径是 `WebGLVersion` 全串」—— 状态仍 🟡（镜像二次校验这件事本身没做）。
- **`/proc/<pid>/cmdline` 两级解析**（`fixB`）：非 root/PAM 会话 100% 起不来 → 已修，不影响本表任何一行（属启动可靠性，不是指纹能力）。
- **UI 补 7 个字段入口 + 设置页假动作整改**（`fixC`）：§3#29 自定义定位、§2#15 品牌、§2#19/#2#20/#2#23 的 UI 入口从「只能走 API」变成「表单可编辑」；但 §3#29 那一行的 ✅ 依据（后端链路）不变，UI 侧新增入口见 §7.7 引用报告。

