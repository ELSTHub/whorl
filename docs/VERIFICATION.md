# Whorl 指纹验证指南（L0–L3）

指纹有没有效，不能只靠 `cargo test`（不启动真内核），也不适合每次改代码都去跑外网站点（慢，且网站改版会导致误报）。所以分成 4 层，改动哪块就跑对应的层。

## 1. 四层分别管什么

| 层级 | 跑什么 | 外部依赖 | 大概耗时 | 回答什么问题 |
|---|---|---|---|---|
| **L0 代码契约** | `cargo test`、前端 `typecheck`/`test`、Golden、卫生门禁、`changelog` 检查（`ci.yml`） | 不需要内核和外网 | 秒级到几分钟 | 参数拼装、存储加密、接口契约、提交格式有没有改坏 |
| **L1 离线真内核** | `scripts/verify-fingerprint-e2e.ps1` + 基准门禁 `scripts/verify-benchmark-gate.mjs`（`fingerprint-verify.yml`） | 真实内核，**零外网**（全走 `127.0.0.1`） | 20–90 秒 | 指纹参数有没有真的进内核，多上下文是否一致，同种子重开稳不稳，Canvas 等渲染有没有退化 |
| **L2 第三方 5 站** | `scripts/detectprobe-baseline.ps1` 或 `scripts/verify-fingerprint-gate.ps1 -Mode l2` | 真实内核 + 外网 5 个检测站 | 3–10 分钟 | CreepJS / PixelScan / Sannysoft / BrowserLeaks 有没有报出新的红项 |
| **L3 生产零 CDP 人工复核** | `scripts/open-manual-check.ps1` + 人工核对 + 真实账号养号观察 | 真实内核 + 真代理 + 目标业务站 | 2–5 分钟（外加数天观察） | 不开 `--debug-cdp` 的真实窗口下 IP/DNS/WebRTC/TLS/时区语言是否一致 |

核心思路：L0/L1 追求离线可重复，放进 CI 硬门禁；L2 只拿它和自身历史基线比「新增红项」；L3 补 CDP 模式覆盖不到的生产环境差异。

## 2. L0：纯代码检查

```powershell
npm --prefix app/ui run typecheck
npm --prefix app/ui run test
npm --prefix app/ui run build
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
node scripts/check-repo-hygiene.mjs
node --test scripts/changelog.test.mjs
```

## 3. L1：离线真内核验证

全部在临时 `WHORL_HOME` 和 `127.0.0.1` 本地探针页里跑，不会动你正在用的 `data/`。

### 3.1 常规 L1 E2E（`verify-fingerprint-e2e.ps1`）

1. **落参自洽**：`whorl verify <id> --json` 硬指标失败数为 0（`hardFail == 0`），确认 UA、CPU、内存、WebGL、屏幕、时区、语言落进了内核。
2. **独立探针与多上下文**：`whorl-detectprobe --port <p> --json` 要求 `red == 0`。覆盖主页面、Dedicated / Shared / Service Worker、AudioWorklet、`about:blank` / `srcdoc` / 同源 HTTP iframe 共 8 类上下文，并做反向对照（故意删掉一个上下文或改一个字段，确认判定器能报错）。行为检查包括 Canvas 纯色/灰阶 PNG 往返、WebGL 纯色读回和 Web Audio 静音输出。
3. **HTTP 头与 JS 一致**：本地 `/echo-headers` 对比 `User-Agent`、`Accept-Language` 首项、`Sec-CH-UA` 和 `navigator` 对应字段。
4. **Worker 一致**：Blob Worker 里的 `userAgent` / `platform` / `language` / `languages` / `hardwareConcurrency` 与主线程一致。
5. **纯 CSS `@media`**：用 `<style>` + `getComputedStyle` 测 `device-width`，防止只骗了 JS `matchMedia`。
6. **性能红线**：Canvas 2D 与 WebGL `readPixels` 耗时必须 `< 1500 ms`。
7. **WebRTC**：按策略检查 ICE 候选（`webRtcProxy` 直连应有候选，HTTP 代理不能中继 UDP 时 0 候选也算正常；`webRtcDisabled` 必须 0 候选；`webRtcReal` 走代理时必须回落阻断）。
8. **时区/语言/屏幕预设**：设了 `screenPreset` 的窗口，`screen.width/height` 和 `devicePixelRatio` 要等于预设的逻辑值（例如 `2048x1152` 对应 `2048`、`1152`、`1.25`；注意 `3840x2160` 预设的逻辑宽是 2560）。手动锁定语言后不能被出口探测覆盖。
9. **`full` 模式跨重启与隔离**：同窗口关闭重开指纹哈希不变、`localStorage` 还在；不同 seed 窗口互读不到对方的存储且指纹不同。
10. **零 CDP 与崩溃恢复**：`verify-profile-cycles.ps1` 检查 `runtime.json` 的 `port == 0`、命令行没有调试/自动化 flag、保留 `--load-extension`（不限制商店装扩展），强杀后能自愈，关闭后不留锁文件。

### 3.2 离线基准门禁（`verify-benchmark-gate.mjs`）

这是对照 AliasMode 2026-12 公开指纹基准核心项写的本地测试（零 npm 第三方依赖，Node 24 直接跑）：

- **14 分防关联**：按官方信用公式 `14 × min(canvas, webgl) × min(其余 5 项)`，比较 A、B 两个默认种子窗口和本机原版 Chrome（C 辅助区分「大家都和原版一样」的情况）。命中已知答案测试（KAT）时该项信用压到 0.25。
- **15e 已知答案绘图**：纯色块精确、文字无彩色噪点、WebGL clear 与整数色精确、6 顶点一次画和两次 3 顶点画像素一致。
- **15b 字宽**：Arial / Times New Roman / Courier New 相对原版 Chrome 偏差 ≤ 2%（容忍上游 1~4‰ 的字体微缩放）。
- **15a / 15d 重复读取与重启稳定**：同页两次读 Canvas/WebGL/Audio 一致，关窗重开哈希不变。
- **native-code 与 webdriver**：关键 API 字符串含 `[native code]`，`navigator.webdriver` 为 `false`。

```powershell
# 默认无头运行（WHORL_WINDOWS_HEADFUL=0），不弹窗；加 --headful 可切有头
node scripts/verify-benchmark-gate.mjs
# 自定义路径：
node scripts/verify-benchmark-gate.mjs --whorl <whorl.exe> --kernel <chrome.exe> --json <报告.json>
```

退出码 `0` 全过，`1` 有失败项。注意脚本默认查找内核的位置是 `data/kernel/aliasmode-chromium-159.0.8154.113-<platform>/`、`vendor/aliasmode-chromium-159.0.8154.113-<platform>/`、`kernel/...` 以及 Windows 已安装 Whorl 的 `kernel/` 目录（也认 `--kernel` 或 `WHORL_KERNEL`），**不会**自动去 `kernel install` 默认落盘的那一层版本号目录找，必要时显式传 `--kernel`。

### 3.3 CI 里的 L1 与本地钩子

- `.github/workflows/fingerprint-verify.yml` 的 `l1-kernel-e2e`（Windows）会先跑 `verify-fingerprint-e2e.ps1 -Mode full`，再跑 `verify-benchmark-gate.mjs`。只要 `push` 到 `main` 或开 PR 就会触发（没有文件路径过滤）。
- 本地 `.githooks/pre-commit` 在你暂存的文件碰到 `whorl-kernel` / `whorl-launcher` / `whorl-fpgen` / `whorl-model` / `whorl-proc` / `Cargo.toml` / `Cargo.lock` / `WindowFormModal.tsx` / `verify-benchmark-gate.mjs` 时自动跑这个基准门禁（Rust 改动会先用 debug `whorl` 重编后跑），同样无头运行。
- `pre-push` 跑的是 `verify-fingerprint-gate.ps1 -Mode all`（L1 `verify-fingerprint-e2e.ps1 -Mode full` + L2 五站门禁）。

### 3.4 对照工具

- **原版 Chrome 对照**：`whorl verify <id> --control-chrome "C:\Program Files\Google\Chrome\Application\chrome.exe" --json` 额外起一个干净的原版 Chrome 比 CPU 核数。窗口本身核数和宿主一样时会判失败，所以只在测试窗口明确改了核数时使用。
- **本机 Persona 采集**：

  ```powershell
  whorl persona capture --chrome 'C:\Program Files\Google\Chrome\Application\chrome.exe' --output persona.json
  whorl create --name '本机配置' --persona persona.json
  ```

  采集在独立临时 Chrome profile 里完成，不申请权限、不读精确位置、不存设备 ID 或标签。`--persona` 创建时要求采集系统、窗口 `--os` 和当前宿主机三者一致，CPU/内存取 Chrome 观测值和宿主实际值的较小上限，屏幕预设不能超过采集的物理/逻辑尺寸。新窗口也可以用 `whorl create --host-gpu --geolocation <lat>,<lng>` 指定宿主 GPU 和坐标（Local API 字段 `hostGpu`、`geolocationOverride`），以及 `whorl create --allow-font ... --hide-media-devices` 配字体白名单或隐藏媒体设备（两者与噪声或屏幕预设互斥，`create` 会自动关噪声，同时显式传屏幕预设会被校验拒绝）。

## 4. 上游内核的已知边界

以下前 3 项来自 `v159.0.8154.34-aliasmode.1` 实测（`159.0.8154.113` 重点修了字宽相对原版偏差与已知答案绘图，这三项边界未逐一推翻），第 4 项为 `159.0.8154.113`（Windows x64）实测确认的新边界：

| 项目 | 上游现状 | 当前用法 |
|---|---|---|
| 部分媒体设备限制 | 上游设备列表可以映射到宿主设备，部分场景会用合成设备。常规全隐藏验证过，部分设备配额和真实摄像头没验完 | 需要音视频就走 Chromium 站点权限；完全不需要网页看到摄像头麦克风时开 `--hide-media-devices` |
| 动态电池事件 | 配了自定义电池后只给一次静态快照，不监听系统电池变化（上游补丁设计如此） | 需要真实电量变化时保持默认宿主电池路径 |
| WebGPU 逐项限制 | 实测配了移除 `timestamp-query` 和限制纹理上限后，页面仍能拿到该特性和更高限额，疑似上游缺陷 | 需要真实 GPU 能力时用 `hostGpu`，不开逐项限制 |
| `--fingerprint-noise` 字宽线性度与 `fp-tampering` | 开启裸开关 `--fingerprint-noise` 后，Canvas 已知图（`PNG/blob/read/fill/put = 0`）与 Audio 已知音调（`1000.000 Hz, 0`）均通过，但上游内核同时给 `CanvasRenderingContext2D.measureText()` 施加了非 `1/256 px` 对齐的微缩放；且 `chrome.dll` 无拆分子开关（只有单一 `--fingerprint-noise`）。实测 `Arial` 文本 `"mmMwWLliI0fiflO&1"` 在 `16px×4.5`、`72px`、`720px÷10` 处：关噪声三者均为 `648.03515625`（`spread=0, frac256=0`）；开噪声变为 `646.825836 / 646.826416 / 646.8265625`（`spread≈7.26e-4 > 1e-6, frac256=0.4375 > 0.001`），触发 AliasMode 在线检测站 `forensics`「文字宽度增长不均匀」（`-30`），且 2026-12 基准中同款内核 `fp-tampering=0`、`overpoweredjs=0.5`（Cloudflare/Turnstile/HUMAN/AWS WAF/CreepJS/BrowserScan/Iphey/PixelScan Bot/FPScan 全通过） | **按窗口用途分流（严禁 JS hook `measureText`，会触发原生函数篡改检测）**：① 新建窗口默认开噪声保证同机多号防关联；② 高价值单号主力窗（如已登录 Google/Claude）或强校验 FingerprintJS Pro `tampering` 的站点，可在「编辑窗口 → 高级选项 → 内核能力 → 指纹噪声」经二次确认关闭；③ 存量老窗口不静默开启噪声，避免登录态内指纹突变 |

### `--fingerprint-noise` 后续跟踪方向

1. **跟踪上游修复**：持续关注 `aliasmode-chromium` / `apostate` 新版本是否将 `measureText` 缩放改为保持 `1/256 px` 线性对齐，或提供独立拆分 Canvas / Audio / TextMetrics 噪声的子开关（配合每周 `upstream-drift` 任务跟踪基准变化）。
2. **门禁观测补齐**：`verify-benchmark-gate.mjs` 已接入只读诊断输出 `diag.measureText-linearity`（`DIAG` 级别，不拦截 CI，附 `16px×4.5 / 72px / 720px÷10` 的 `spread` 与 `frac256` 数值，并对 3 个窗口及原版 Chrome 输出 `ALIGNED` / `DRIFT` / `SKIP`，同步写入 `--json` 的 `diagnostics` 与各窗口 `textLinearity`；`15b` 仍只硬校验相对原版字宽偏差 `<= 2%`），上游修复后升格为硬门禁。
3. **备选兜底**：若上游长期不拆分且高风控业务强要求同时满足「同机多号防关联 + 通过 `fp-tampering`」，再评估接入 Camoufox/Firefox 第二内核（2026-12 基准 `fp-tampering=1`）或最小化定向补丁。

## 5. L2：第三方 5 站 Diff

覆盖 `creepjs`、`pixelscan`、`sannysoft`、`browserleaks-canvas`、`browserleaks-webrtc`。

本地手动跑：

```powershell
cargo build --manifest-path app/core-rs/Cargo.toml --release --locked -p whorl-cli -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -KernelVersion 159.0.8154.113 -DiffLatest
# 只跑部分站点或指定对比基线：
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -Sites creepjs,sannysoft -Baseline <old.json>
```

- 原始输出原样存到 `app/evidence/detectprobe/<KernelVersion>/<UTC>.json`（目录已 Git 忽略）。
- 判定规则：`NEW RED`（原来绿或新增的项变红）判失败；`KNOWN RED` 只打印不拦截；`errors > 0`（站点超时/解析失败）判失败（`verify-fingerprint-gate.ps1` 会把连续两次确认主框架导航失败的 `unreachable:` 错误单独降级豁免，见下）。
- 可传 `-HostBaseline <裸Chrome报告.json>` 区分宿主机本身的红项（仅供参考，历史回归规则仍生效）。裸 Chrome 报告不要放进历史基线目录。
- CI 里的 `l2-sites-baseline` 和本地 `pre-push` 走 `verify-fingerprint-gate.ps1` 判定：恒豁免 `pixelscan.proxy`（出口 IP 信誉，代理 IP 恒报 Proxy）。若 `creepjs.fonts`（静态下限 9/51）或 `pixelscan.fingerprint` 变红，脚本会现场起一个无指纹裸核测同一台机器的对照：`creepjs.fonts` 加载数不低于裸核时豁免（裸核自身因 Windows DirectWrite 冷僻字体偶发 `NetworkError` 在 11~13/51 波动），`pixelscan.fingerprint` 在裸核自身也报 Masking 时豁免（说明是宿主 GPU/环境问题）；`pixelscan.verdict` 只看其余非豁免红项。单站默认共用 120 秒，首次尝试最多 80 秒，超时后换新页用剩余时间重试一次。默认五站探针进程上限 630 秒（通过 Cargo 运行另留 300 秒编译），裸核对照每站 50 秒、进程上限 120 秒；仅在两次超时均由 Chromium 主框架的 `unreachableUrl` 确认导航失败时，`detectprobe` 在 `errors` 里以 `unreachable: navigation_failed: ` 前缀上报，门禁脚本把这类错误降为 `WARN site-unreachable` 不判失败。没有任何站点返回有效检测项、站点检测项为空、普通超时、脚本或解析异常、未豁免红项均判失败。CI runner 无物理 GPU，设了 `WHORL_SWIFTSHADER=1` 保持 WebGL 后端一致；可选 secret `WHORL_TEST_PROXY` 用于走代理采集。

### 上游规则漂移检查（每周一次）

`fingerprint-verify.yml` 里的 `upstream-drift` job 在每周一 03:00 UTC（或手动 `workflow_dispatch`）运行 `scripts/verify-benchmark-upstream-drift.mjs`：

- 只通过 HTTPS GET 拉取上游公开的基准结果 JSON 和方法页，提取事实字段（期次、锁定时间、测试项 ID/分值/移除状态、不可能值条目编号与文本哈希、评分权重参数、上游自测分数与踩坑编号）与仓库里的 `scripts/benchmark-upstream-baseline.json` 比对，不复制原文段落。
- 有差异（退出码 2）会自动开或更新一个带 `upstream-benchmark-drift` 标签的 Issue；网络或解析出错（退出码 1）直接失败，不会当成规则漂移误报。
- 人工确认上游改规则后：先改 `scripts/verify-benchmark-gate.mjs` 的评分/探针实现并跑通，再执行 `node scripts/verify-benchmark-upstream-drift.mjs --update-baseline` 更新基线文件，一起提交。

## 6. L3：生产零 CDP + 真代理人工复核

`--debug-cdp` 本身会改变被测环境，不能替代真实零 CDP 表现：

```powershell
pwsh -NoProfile -File .\scripts\open-manual-check.ps1 -Count 2
```

1. **双窗隔离**：同时开两个不同 seed 的零 CDP 有头窗口，手动访问指纹站看 Canvas/WebGL/Audio 哈希互不相同，Cookie/localStorage/IndexedDB 独立。
2. **重开稳定**：关掉其中一个再开，指纹和时区/语言不变。
3. **网络层一致**：看 `browserleaks.com/ip`、`browserleaks.com/dns`、`browserleaks.com/webrtc`、`tls.browserleaks.com/json`，确认没有直连 IP 泄漏，时区语言与出口一致（绑代理时按代理落地节点算）。
4. **代理 fail-closed**：断开或填错代理时网页请求应当失败，不能静默回落到直连 IP。出口 IP 和上次不同时，现在后端也会先弹确认要求你确认再开。
5. **业务站长期使用**：用 1–2 个测试账号按日常习惯用几天，这是最终标准。

## 7. 改动范围与必跑层级

| 改动内容 | 本地必跑 | CI 自动跑 |
|---|---|---|
| 纯文档 | 无需跑代码门禁（提交信息按 Conventional Commits） | `ci.yml`（含 changelog job）；`fingerprint-verify.yml` 在 push/PR 上也会跑 L1+L2 |
| 普通 UI / CRUD 接口 | L0 | `ci.yml` + `fingerprint-verify.yml`（L1、L2） |
| 内核 / 启动器 / 指纹派生 / 代理链路 / 改 `WindowFormModal.tsx` | L0 + L1（本地 `pre-commit` 也会自动跑基准门禁） | `ci.yml` + `fingerprint-verify.yml` |
| 升 `aliasmode-chromium` 默认版本、改 Canvas/WebRTC 策略、发正式版前 | L0 + L1 + L2 + L3 | 手动 `workflow_dispatch`（`mode=all`）或推 tag 前的检查（Release 本身不跑指纹门禁） |

## 8. 升级内核 SOP

1. 本地装上新版本内核（可放到临时 `WHORL_HOME`）：`whorl kernel install <新版本>`。
2. 跑 L1：
   ```powershell
   pwsh -NoProfile -File .\scripts\verify-fingerprint-e2e.ps1 -Kernel <新chrome.exe> -Mode full
   pwsh -NoProfile -File .\scripts\verify-profile-cycles.ps1 -Kernel <新chrome.exe>
   node scripts/verify-benchmark-gate.mjs --kernel <新chrome.exe>
   ```
3. 跑 L2 建新基线并与旧基线 Diff：
   ```powershell
   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -Kernel <新chrome.exe> -KernelVersion <新版本> -Baseline app\evidence\detectprobe\<旧版本>\<旧基线>.json
   ```
4. 跑 L3：`pwsh -NoProfile -File .\scripts\open-manual-check.ps1 -Kernel <新chrome.exe>`。
5. 全部通过后，同步修改：
   - `app/core-rs/crates/whorl-kernel/src/manifest.rs`（`DEFAULT_KERNEL_VERSION` 与清单条目，按需保留旧版本条目）
   - `scripts/verify-benchmark-gate.mjs` 中的默认内核目录名
   - `.github/workflows/fingerprint-verify.yml` 的 `WHORL_KERNEL_VERSION` 和 `WHORL_KERNEL_DIRNAME`
   - 相关单测与文档里的默认版本号
