# REALWORLD-TEST-3 —— 第三次独立终验（真实检测站）

- 验收人：红队终验（**未参与任何修复**，独立数据目录 `data-real3`）
- 时间：2026-12-05 13:42 → 14:47（Asia/Shanghai）
- 二进制：`app/core/bin/whorl`（13:33 构建；`find app/core -name '*.go' -newer app/core/bin/whorl` = **0 个**，未过期，未重建）
- 内核：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
- 抓取工具：`work/realworld2/probe/nxprobe2`（收尾轮归档至 `logs/evidence/probes/`）（独立 Go + gorilla/websocket，不 import 被测项目；本轮新增 `tap` / `netcap` 子命令抓控制台与网络）
- 本地探针页：`work/real3/www/{intl,cssmq,firstdoc}.html`（自建静态站 `work/real3/real3srv`，127.0.0.1:18081）；收尾轮归档至 `logs/evidence/probes/real3-www/`
- 并发：同时最多 2 个 chromium，全部 `nice -n 15`
- 证据目录：`logs/real3/`（274 个文件，8.2 MB）

---

## ① 交付结论：**有条件交付**

三条 P0 全部通过，creepjs 0 lies 保持，canvas 6/6 互异保持，sannysoft 全绿。**但有两条没写在任何文档里的硬缺陷，其中一条是 P0 级、一行 JS 就能打穿**，且 headful（桌面壳的默认路径）仍然漏真分辨率。

**判定为「有条件交付」而不是「可以交付」的三条硬条件：**

| # | 条件 | 理由 |
|---|---|---|
| C1 | 必须修 **`Error.stack` 泄漏 `chrome-extension://<id>/inject.js`**，或至少写进 README 限制清单 | 见 ④-N1。所有被 patch 的 API 都能被 `catch(e){e.stack}` 读到扩展 URL。这是**比 `_nx…` 标记更强的判定**（标记要对比属性全集，这里一行必中），且**内核侧无法靠 `--disable-extensions-except` 规避**——注入主机制就是扩展 |
| C2 | 桌面壳必须提供「headless 优先」或明确警告 | 见 ④-N2。`app/desktop/src/env-control.js:246` 每次 open 都 `PUT /settings {headless:false, display}`，于是**桌面壳打开的每个窗口都是 headful**，而 headful 下 `--ozone-override-screen-size` 不生效 → CSS `@media` 报真实 Xvfb 分辨率。README #26 写了「headful 漏真值」，但**没写「桌面壳默认就是 headful」**，用户会以为自己是 headless |
| C3 | 对外口径只能是「技术预览 / 内部环境隔离」，不能宣称「过检测站」 | pixelscan 仍判 `inconsistent`，EFF 仍 18.37 bits 唯一，字体/品牌/UA-CH 三处硬矛盾仍在 |

---

## ② 三次检测对比表

| 指标 | 第一次（REALWORLD-TEST） | 第二次（REALWORLD-TEST-2） | **第三次（本轮）** | 趋势 |
|---|---|---|---|---|
| creepjs lies | **392** | 0 | **0**（4 个环境：de-DE / en-US / headful / 裸核） | ✅ 保持 |
| canvas 6 环境 | **6/6 相同** | 6/6 互异 | **6/6 互异**（含 size / colors） | ✅ 保持 |
| sannysoft | 30/0/1 | 31/0/0 | **31 pass / 0 fail / 0 warn** | ✅ 保持 |
| pixelscan 总结论 | inconsistent | inconsistent（裸核同样） | **inconsistent**（裸核同样） | ➖ 无变化 |
| pixelscan `Masking detected` | — | 无（裸核有） | **无（裸核有）** | ✅ 保持净收益 |
| pixelscan `Timezone spoofed` | — | 无 | **有（4/4 masked 全有）** | ❌ 回退 |
| ICU locale | 恒 zh-CN | 恒 zh-CN | **de/ja/ru/en 四语全对** | ✅ 已修 |
| CSS `@media` device-width | 报真实值 | 报真实值 | **headless 全对；headful 仍报真实值** | ⚠ 半修 |
| 首文档 GPU | 读真值 | 部分环境读真值 | **10/10 命中伪造值** | ✅ 已修 |
| 一致性矛盾条数 | — | 7 | **5 条仍在（+ 2 条已消）+ 新增 2 条** | ⚠ 见 ④ |
| WebRTC | 无泄漏 | 无泄漏 | **No Leak（Local/Public IP 皆 `-`）** | ✅ 保持 |
| EFF bits | — | 18.37 / 338,040 唯一 | **18.37 / 338,333 唯一** | ➖ 无变化 |
| 单测 | — | — | **10/10 包 ok；`-race` 0 race** | ✅ |

---

## ③ A—F 各节结果

### A1 · ICU locale（P0-1 复验）——**通过**

建 3 个环境（`de-DE`/Europe/Berlin、`ja-JP`/Asia/Tokyo、`ru-RU`/Europe/Moscow），另加 `en-US` 与裸内核对照。

| 探针 | A（de-DE） | B（ja-JP） | C（ru-RU） | 裸内核（同 de-DE 参数） | 裸内核（**带宿主 `LANGUAGE=zh_CN`**） |
|---|---|---|---|---|---|
| `navigator.language` | `de-DE` | `ja-JP` | `ru-RU` | `de-DE` | `de-DE` |
| `Intl.DateTimeFormat().resolvedOptions().locale` | **`de`** | **`ja`** | **`ru`** | **`de`** | **`zh-CN`** ← 旧 bug 复现 |
| `new Date(2026,6,15).toLocaleDateString()` | `15.7.2026` | `2026/7/15` | `15.07.2026` | `15.7.2026` | `2026/7/15` |
| `…{month:'long',weekday:'long'}` | `Juli Mittwoch` | `7月 水曜日` | `июль среда` | `Juli Mittwoch` | **`七月 星期三`** |
| `Intl.Collator().resolvedOptions().locale` | `de` | `ja` | `ru` | `de` | **`zh-CN`** |
| `Intl.NumberFormat().resolvedOptions().locale`→格式化 | `1.234.567,89` | `1,234,567.89` | `1 234 567,89` | `1.234.567,89` | `1,234,567.89` |
| `RelativeTimeFormat().format(1,'year')` | `in 1 Jahr` | `1 年後` | `через 1 год` | `in 1 Jahr` | **`1年后`** |
| `Intl.PluralRules().select(1)` | `one` | `other` | `one` | — | — |
| `new Intl.DateTimeFormat('ja-JP').resolvedOptions().locale` | `ja-JP` | `ja-JP` | `ja-JP` | — | — |

**判定通过，四条依据：**
1. 与**裸内核逐项一致**（`dtfLocale` 都返回裁剪过的 `de`，不是 `de-DE`）——按任务书口径，这是真 Chrome 的正确行为，不是 bug；
2. 输出是**德语/日语/俄语格式**（`15.7.2026` / `2026/7/15` / `15.07.2026`），不是只改了 `navigator.language`；
3. **不是只对德语特判**：ja / ru / en-US 各自正确，`en-US` 下 `dtfLocale="en-US"`（英语不裁剪，与真 Chrome 一致）；
4. **根因已用反证钉死**：同一条裸内核命令，把 `LANGUAGE` 改回宿主的 `zh_CN` 后立刻复现旧 bug（`dtfLocale=zh-CN`、`dateLong=七月 星期三`、`Collator=zh-CN`）。这证明修复点确实是「进程环境三写 + `OverrideEnv` 剔除继承键」，不是碰巧。

> headful 下同项也通过（`en-US` → `dtfLocale=en-US`、`July Wednesday`）。

---

### A2 · CSS `@media`（P0-2 复验）——**headless 通过 / headful 失败**

探针方式：动态插 `<style>#id{width:10px} @media (device-width:Npx){#id{width:42px}}</style>` + `getComputedStyle`，扫 17 档宽度（800…3840）+ 13 档高度 + 6 档 DPR。

| 环境 | `screen` | **CSS 引擎实际命中** | JS `matchMedia` 命中 | 判定 |
|---|---|---|---|---|
| A（1600×900） | 1600×900 | **`[1600]`** | `{1600:true}` | ✅ 只有伪造值 |
| B（1440×900） | 1440×900 | **`[1440]`** | `{1440:true}` | ✅ |
| C（1920×1080） | 1920×1080 | **`[1920]`** | `{1920:true}` | ✅（与 Xvfb 巧合，见下） |
| 裸内核（ozone=1600,900） | 1600×900 | `[1600]` | `{1600:true}` | 对照：自洽 |
| **headful（声明 1440×900）** | 1440×900 | **`[1920]`** ← 真实 Xvfb | `{1440:true}` | ❌ **硬矛盾** |

- `device-height` 同步正确（`[900]` / `[1080]`），`min-resolution` 只命中 `1dppx`，`orientation` = landscape —— 全部与伪造值自洽。
- 关键点：探针**同时**记录 `matchMedia`（JS 层）与 computedStyle（渲染引擎）两条路，headless 下两者**完全一致**；headful 下 `matchMedia` 骗过、CSS 引擎没骗过。
- 1920 那一档是「声明值与 Xvfb 真实值巧合相同」，不算验证——A/B 两档（1600/1440）才是有效证据。

---

### A3 · 首文档 GPU（P0-3 复验）——**通过，10/10**

探针：`<head>` 第一行 inline `<script>` 里 `document.createElement('canvas').getContext('webgl2'/'webgl')` + `getParameter(37446)` / `getParameter(37445)`，连测 10 次（每次独立导航、带 cache-buster）。

```
run1..run10  renderer_37446 = ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)
             vendor_37445   = Google Inc. (NVIDIA)
             webgl1_同值     = 同上（WebGL1 与 WebGL2 一致）
             maxTex         = 16384
             screen         = [1600,900,1600,860,1]
distinct(renderer)=1  distinct(vendor)=1  distinct(screen)=1
```

- **10/10 命中伪造值**，不是「注入后」的读法，是文档创建前的第一帧。
- 内核与 fpgen 同表已生效：`whorl fingerprint` 里 `GPU renderer` 与首文档读到的是**同一字符串**（逐字节相同）。
- headful 下同样命中（`ANGLE (AMD, AMD Radeon 780M Graphics …, D3D11)` 与 fpgen 声明一致）。
- `MAX_TEXTURE_SIZE=16384` 与 RTX 3060 真值吻合，未出现「型号串与参数表不是同一张卡」。**`MAX_*` 其余参数仍不按型号伪造（README #28，刻意不做），本项只证明"型号串三处同源"这个 P0-3 命题成立。**

---

### B · creepjs —— **lies 保持 0**

用 `window.Creep` 内部对象（与第一次 392 lies 同一口径）+ 连续 3 次读数收敛（3×2.5s）。

| 环境 | `totalNumericLies` | `sectionsWithLiedTrue` | canvas2d | canvasWebgl | timezone | offlineAudio | `parameterOrExtensionLie` |
|---|---|---|---|---|---|---|---|
| A（win / de-DE / headless） | **0** | `[]` | false | false | false | false | `none` |
| c1（win / en-US / headless / Vivaldi UA） | **0** | `[]` | false | false | false | false | — |
| headful（win / en-US） | **0** | `[]` | false | `missing`（该项未采集） | false | false | `none` |
| 裸内核（对照） | 0 | `[]` | false | `missing` | false | false | — |

**没有任何一条 lie**（lie 不存在，谈不上"贴出所有 lie"）。

creepjs 页面同时印出的自检值（A 环境）：
```
FP ID  cf485d1a…59d4      Fuzzy 138d7098…0000
Timezone  Berlin / Europe, Berlin / -60        ← 与 tz 自洽
Intl      de / Juli um Mitteleuropäische Sommerzeit / 21 Millionen / nächstes Jahr   ← 德语，与 nav 自洽
Headless  chromium: true
          38% like headless / 0% headless / 0% stealth
WebGL     Google Inc. (NVIDIA) / ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 …)
Screen    ...screen: 1600 x 900 / ....avail: 1600 x 860
CSS Media @media: c2772f82 / matchMedia: c2772f82 / screen query: 1600 x 900   ← 两条哈希相同
Navigator lang: de-DE, de (de-DE) / vendor: Google Inc. / plugins (5)
Fonts     load (4/51)
```
- `@media` 与 `matchMedia` 两条**哈希相同** —— 这是 CSS 修好之后才可能出现的形状（第二次检测时两者不一致）。
- `38% like headless` 与裸内核（`50%`）**不是同一档**，比裸核更好，但也不是 0 —— 内核固有，见 ④-P3。

---

### C · canvas 抗关联 —— **6/6 互异**

6 个环境：A(win/de)、c1(win/en-US)、c2(macOS/en-GB)、c3(win/ja-JP)、c4(linux/zh-CN)、c5(macOS/fr-FR)。读 browserleaks `/canvas`。

| 环境 | OS / 屏幕@DPR | Signature | file-size | colors |
|---|---|---|---|---|
| A | win / 1600×900 | `FFFB232FEDC42243F363ABE396901D61` | 6778 bytes | 965 |
| c1 | win / 1600×900 | `A836E906B2C9CF1B7CF06B1CC91567F2` | 6522 bytes | 939 |
| c2 | mac / 1920×1080 | `D2D8F2A45AF6C5DB6389C28DB9D97B9D` | 6410 bytes | 934 |
| c3 | win / 1366×768 | `E86DAB70509581A315840456982EEAF5` | 6634 bytes | 958 |
| c4 | linux / 1440×900 | `01DF67AE95740B898C5033E38F1ABF2B` | 6594 bytes | 947 |
| c5 | mac / 1440×900 | `3466090DA994ADCB4896A8FDAF12E513` | 6363 bytes | 900 |

- **Signature 去重后 = 6（互异）✅**
- **file-size 6/6 全不同**（6363…6778，跨度 415 字节）✅ —— 第二次检测的「size 全同」关联信号已消失
- **colors 6/6 全不同**（900…965）✅ —— 第二次的「963 colors 三环境同桶」**已消失**
- **注意**：c4 与 c5 屏幕尺寸完全相同（1440×900，不同 OS），签名仍不同 → 说明抗关联不是靠"分辨率不同"凑出来的。A 与 c1 屏幕也相同（1600×900，同 OS），签名/尺寸/颜色三项全不同 → **同 OS 同分辨率下依然可区分**，这是本轮最硬的一条。

---

### D · 其余站点

#### D1 · sannysoft —— **31 passed / 0 failed / 0 warn**

| 环境 | passed | failed | warn | 备注 |
|---|---|---|---|---|
| A（win / de-DE） | **31** | **0** | **0** | 27 行是纯信息行（无 pass/fail class，如 `screen.width 1600`） |
| c3（win / ja-JP / Edge UA） | **31** | **0** | **0** | 同左 |

明细抽查：`WebDriver (New): missing (passed)`、`WebDriver Advanced: passed`、`Chrome (New): present (passed)`、`navigator.language: de-DE`、`navigator.platform: Win32`、`Plugins Length: 5`、`Canvas1..5` 哈希一致（同文档内稳定）。
> 与第二次检测一致。**该项没有区分力**（裸内核也全绿），既不能当"注入有效"的功劳，也不能当"注入失效"的证据。

#### D2 · pixelscan —— **`inconsistent`；`Masking detected` 已消；`Timezone spoofed` 回退**

**做了 3 组对照**（这是本节的核心）：

| | masked（注入环境，4 次） | **裸内核**（同机，2 次） | **同 profile、同参数、只去掉扩展**（1 次，whole-profile copy） |
|---|---|---|---|
| 总结论 | `inconsistent` | `inconsistent` | `inconsistent` |
| Browser 卡片 | `Chrome 150 on Windows` / `Edge 150 on Windows` / `a Сhromium-based browser on Windows` | `Chrome 150 on Linux (Incognito)` | `Chrome 150 on Windows (Incognito)` |
| **Masking detected** | **无** ✅ | **有** | **有** |
| **Timezone spoofed** | **有（4/4）** ❌ | 有 | 有 |
| Proxy | `Proxy detected`（机房 IP） | `Proxy detected` | 同 |
| Bot check | `No automated behavior detected`（3/4；c1 有 2 次报 `Automated behavior detected`） | 同 | 同 |
| Fingerprint 卡片 | **`Collecting Data…` 卡死 ≥120s** | 完成（`Masking detected`） | **同样卡死** |

**判读：**
1. **`Masking detected` 是真实的净收益**：注入环境 4/4 不报，裸核与"去扩展"对照都报。这条第二次检测的结论在本轮**独立复现**了。
2. **`inconsistent` 不是注入造成的**：裸核与"去扩展"对照同样 `inconsistent`。但**也没有被修好**。
3. **`Timezone spoofed` 是回退**（第二次检测时 masked 环境不报）。c1 的 tz 是 `America/New_York`，两个 IP 地理库对这同一个 IP 给出不同时区（`ip-api` → `America/New_York`，`api.ip.sb` → `America/Chicago`），所以**这一条不能完全归因于注入**；但 4/4 masked 全报、而第二次 0/1 报，说明口径变严了，至少不能算"已修"。
4. **`Fingerprint` 卡片 `Collecting Data…` 卡死不是我们的缺陷**：直接原因在站点侧 —— 它的 `Fptc` 引擎调 `top.MD5(...)`，而该页 `typeof window.MD5 === "undefined"`（masked / 无扩展 / 裸核**三种情况都一样**），于是 `canvasHash` / `webglHash` 同步抛 `top.MD5 is not a function`（实测 `ms=3`/`ms=1` 即抛），整条链不 resolve。**去扩展对照同样卡死**，所以不是注入引起。这条要说清楚，免得下一轮又去"修"一个站点的 bug。
5. `Bot check` 在 c1 上有 2/3 次报 `Automated behavior detected`（`--enable-automation` 在内核命令行里，`navigator.webdriver` 为 `false`，但它可能从别处看出来）。**不稳定，不列为确定缺陷，列为观察项。**

#### D3 · browserleaks WebRTC —— **无泄漏 ✅**

```
Your WebRTC IP / WebRTC Leak Test: ✔ No Leak
Local IP Address   -        （空）
Public IP Address  -        （空）
RTCPeerConnection: True   RTCDataChannel: True
```
页面顶部 `Your Remote IP` 显示的是**出口 IP**（`134.195.101.180`，v4 + v6），这是页面自己看到的远端地址，不是 ICE candidate。**0 条 candidate 泄漏。**

#### D4 · browserleaks fonts —— **Windows 环境仍有硬矛盾（已写进 README 限制清单，确认）**

`/fonts` 页读数 + 自写 canvas 三基线探针（`monospace`/`sans-serif`/`serif` 三路比对）：

| 环境 | browserleaks 报告 | 关键字体实测（canvas 探针） |
|---|---|---|
| A（win） | **42 fonts** / 20 unique metrics / hash `4AE259313180A05A3C85175C68B16A3B` | 有：Arial, Cambria, Consolas, Courier New, Tahoma, Times New Roman, Webdings；**缺：Segoe UI, Calibri, Verdana**（第二次检测的结论本轮**独立复现**） |
| c1（win，另一 profile） | **48 fonts** / 22 metrics / hash `4FF37920A27F25AFD1FA34098D791B2C` | 有：Arial, Cambria, Comic Sans MS, Consolas, Franklin Gothic Medium, Georgia, Impact, MS Gothic, Malgun Gothic, Segoe UI Historic/Symbol, Verdana, Wingdings；**缺：Segoe UI, Calibri, Tahoma** |
| c2（macOS） | **195 fonts** | 混入 **Windows** 字体：`Verdana`、`Tahoma`、`Arial`、`Courier New`、`Wingdings`；mac 字体 `PingFang SC`/`Menlo`/`Avenir`/`Futura`/`Helvetica` 也在 |
| 裸内核 | — | 同一套 fontconfig 结果（`Segoe UI`/`Calibri`/`Tahoma` 同样缺） |

- **判定：未修，且确实是宿主 fontconfig 的真实结果**（`fc-match 'Segoe UI'` → `Noto Sans CJK SC`；`fc-match 'Verdana'` → 同）。缺 `Segoe UI`/`Calibri` 在真 Windows 上是**极强异常信号**。
- **两个 Windows 环境缺的字体不一样**（A 缺 Segoe UI/Calibri/Verdana，c1 缺 Segoe UI/Calibri/Tahoma）—— 这反而是"不同机器"的方向，但离真 Windows 都很远。
- macOS 环境混入 Windows 字体（`Verdana`/`Tahoma`/`Wingdings`）是**跨系统矛盾**，比第二次检测记的更明确。
- **`document.fonts.check()` 对不存在的字体名也返回 `true`**（`NoSuchFontXYZ` / `TotallyFake Font` 都 `true`），masked 与裸核**完全一样** → 内核/fontconfig 行为，不是注入引入的。
- **README 是否覆盖**：#29「Windows 字体列表与真实 Windows 仍有差异」+「未修。如实记录，不假装修好」——**已写进限制清单 ✅**（这是任务书 D10 要求确认的那条）。

#### D5 · coveryourtracks (EFF) —— **18.37 bits，338,333 中唯一**

```
18.37 bits of identifying information
Your browser fingerprint appears to be unique among the 338,333 tested in the past 45 days.
```
（第二次：18.37 / 338,040 唯一 → **数值未变**，bits 主要由 Accept headers / 入口 UA 决定，不随注入变化。）

---

### E · 剩余一致性问题复核

#### E1 · 第二次检测的 7 条，逐条对账

| # | 第二次的问题 | 本轮实测 | 状态 |
|---|---|---|---|
| 5-1 | **CSS `@media` 泄漏真实分辨率** | headless：只命中伪造值（A=1600/B=1440），`@media` 与 `matchMedia` 哈希相同；**headful：`@media` 命中 1920（真实 Xvfb），`matchMedia` 命中 1440** | **半修**（headless 修好，headful 仍在） |
| 5-2 | **ICU locale 恒 zh-CN** | de/ja/ru/en 四语全对，与裸核逐项一致，反证根因成立 | **已修 ✅** |
| 5-3 | **字体缺 Windows 必备 + 混外系统** | 仍缺 Segoe UI/Calibri；macOS 混入 Verdana/Tahoma/Wingdings；两 Windows 环境缺口还不同 | **未修**（README #29 已记录） |
| 5-4 | **`navigator.vendor` 不随 brand 走** | Vivaldi UA 环境下 `navigator.vendor` 仍 `Google Inc.`；Edge UA 环境下同样 `Google Inc.` | **未修**（README #10 已记录） |
| 5-5 | **mac2 品牌三重冲突（Opera 118 vs brands Chromium 150）** | 本轮 Opera 档（seed 930006）：UA 尾 `OPR/118.0.0.0`，`userAgentData.brands = [Not;A=Brand/8, Chromium/150]`（**无 Opera**），`vendor=Google Inc.`；Vivaldi 档同样 UA 尾有 `Vivaldi/6.9.3447.41` 而 brands 只有 Chromium+Google Chrome | **未修** |
| 5-6 | **963 colors 桶聚集** | 6 环境 colors = 900/934/939/947/958/965，**全不同** | **已消 ✅** |
| 5-7 | **creepjs 把 UHD 630 压成 `600s`** | 本轮 creepjs 页面**不再出现** `compressedGPU`/`600s` 字样；WebGL 分区直接印 `ANGLE (NVIDIA, … RTX 3060 …)` | **已消 ✅**（内核/fpgen 同表修法连带解决） |

**汇总：3 条已修/已消（5-2 / 5-6 / 5-7），1 条半修（5-1），3 条仍在（5-3 / 5-4 / 5-5）。**

#### E2 · 新查：`--ozone-override-screen-size` 在 headful 下不生效 —— **实测确认，且影响面比文档说的大**

**实测（headful，`--headful --display :91`，Xvfb 1920×1080）：**
```
/proc/<pid>/cmdline:  --window-size=1280,800        （无 --ozone-override-screen-size、无 --force-device-scale-factor）
screen.[w,h,availW,availH,dpr] = 1440, 900, 1440, 873, 1     ← JS 注入伪造成功
CSS 引擎命中                    = [1920]  ×  [1080]           ← 真实 Xvfb
JS matchMedia 命中              = {1440: true}
creepjs: "@media: 03b7a17d / matchMedia: 592f3f11 / screen query: 1920 x 1080"
```
→ **两条哈希不同**，creepjs 自己把 `screen query: 1920 x 1080` 印在 `screen: 1440x900` 旁边。**一行 CSS 即可打穿**，无需 JS。

**影响面（关键，超出 README #26 的表述）：**

| 打开方式 | headless? | ozone 生效 | CSS 泄漏 |
|---|---|---|---|
| `whorl open <id>`（CLI 默认） | ✅ headless | ✅ | ❌ 无 |
| `POST /windows/{id}/open` + 默认 settings | ✅（`Headless=false` 但 `Display=""` → 回落 headless） | ✅ | ❌ 无 |
| `POST /open` + `PUT /settings {headless:false, display}` | ❌ headful | ❌ | **✅ 泄漏** |
| **桌面壳（Electron）每次 open** | ❌ headful（`env-control.js:246` 强制 PUT） | ❌ | **✅ 泄漏** |
| `start.sh` 默认模式 | `MODE="desktop"` → 走桌面壳 → headful | ❌ | **✅ 泄漏** |

- **产品默认（`./start.sh` 不带参数）= 桌面壳 = 每个窗口都 headful = 每个窗口都漏真分辨率。** 只有 `--web` / `--serve` / CLI 才是 headless。
- README #26 写的是「headful（Xvfb）下该 flag 不覆盖 screen……CSS 媒体查询仍会漏真值」—— **技术表述准确**，但**没写"桌面壳默认就是 headful"**，读者会默认以为产品默认安全。这是 C2 条件的来源。
- `TestScreenArgsHeadfulSkipsOzone`（`kernel/p0_fixes_test.go:174`）把这个行为**钉成了测试**（headful 故意不加 ozone），说明"headful 不加"是设计决定，不是漏写。设计决定本身没问题，问题是**没把这个决定和"默认走 headful"绑在一起告诉用户**。

#### E3 · 其他一致性抽查（本轮新做的）

| 检查 | 结果 | 判定 |
|---|---|---|
| UA ↔ `platform` | Win32 / MacIntel / X11 Linux 全对 | ✅ |
| `timeZone` ↔ `getTimezoneOffset` | de-DE 柏林 `-60`、ja 东京 `-540`、ru 莫斯科 `-180`、en-US 纽约 `+300`、zh-CN 上海 `-480` | ✅ |
| `navigator.languages` ↔ `Accept-Language`（本地回显服务器实测） | `de-DE,de` ↔ `de-DE,de;q=0.9` | ✅ |
| `screen.width` ↔ `matchMedia` | 全对（headless） | ✅ |
| `hardwareConcurrency` / `deviceMemory` | 6 环境：`32/8`、`8/8`、`4/8`、`32/8`、`8/8`、`8/8` → **`deviceMemory` 6/6 全是 8**（第二次检测的同一条仍在） | ⚠ 关联信号 |
| `maxTouchPoints` | 恒 0（README #15 已记） | 已知 |
| iframe 内注入 | masked：顶层与 2 个 iframe **标记名完全一致**（`_nx1517a030a4d3`）；裸核：三个 frame 全无标记 | ✅ |
| Worker 内 `Intl` | 无独立读数（本轮未单独探；creepjs `Worker` 分区的 `lang/timezone` 与顶层一致：`de-DE / Europe/Berlin / -60`） | ✅（间接） |
| `navigator.plugins` 形状 | `[object PluginArray]`、`length=5`、`p0.length=2`、`mimeTypes=2`，与裸核**逐字段相同** | ✅ |
| `document.fonts.size` | masked `2`（页面自己的 `Inter`），裸核 `0` | 页面差异，非缺陷 |

---

### F · 交付判定

#### F1 · 单测

```
$ cd app/core && GOFLAGS=-p=4 go test ./... -count=1
ok whorl/cmd/whorl      0.006s
ok whorl/internal/fpgen    0.251s
ok whorl/internal/inject   0.274s
ok whorl/internal/kernel   0.133s
ok whorl/internal/launcher 33.731s
ok whorl/internal/model    0.004s
ok whorl/internal/proxy    0.004s
ok whorl/internal/server   1.173s
ok whorl/internal/store    0.007s
ok whorl/internal/tzdata   0.007s
EXIT=0

$ GOFLAGS=-p=4 go test -race ./...
（同上 10 包全 ok）EXIT=0    DATA RACE 命中数 = 0
```

#### F2 · `start.sh --web` → curl → `stop.sh`

```
$ ./start.sh --web --home data-real3 --port 52811
  API       http://127.0.0.1:52811
  Web 界面  http://127.0.0.1:8099/index.html?mock=0&base=…&key=whorl_****
$ curl /health      → {"ok":true,"windows":18,"running":1,"version":"0.1.0"}
$ curl /windows     → total=18, items=18
$ curl :8099/index.html → 200
$ ./stop.sh
  stopped serve pid 2660666 / kernel chrome ×3
  干净 无残留 whorl / electron / 内核 chrome
```

- 另测了 `stop.sh` 的**归属判定**（`/proc/<pid>/exe` 精确比对）：它**没有**误杀同机另一个 teammate 的 `whorl serve --port 8771`（该进程 exe 指向一个已被删除的 inode，`collect_ours` 因路径不匹配而跳过）。**结论：按 exe 判定的写法是对的，但也意味着「二进制被重建后仍在跑的 serve」不会被 stop.sh 收到**（本轮实际观察到：`/proc/2610921/exe → …/whorl (deleted)`）——这是一个值得写进文档的运维细节，不是缺陷。

#### F3 · README「已知限制」覆盖检查

| 任务书要求覆盖的 4 条 | README 位置 | 覆盖？ | 措辞是否如实 |
|---|---|---|---|
| 字体不伪造 | **#29** | ✅ | 「未修。这是宿主 fontconfig 的真实结果……**如实记录，不假装修好**」——如实 |
| WebGL `MAX_*` 不伪造 | **#28** | ✅ | 「刻意不做：按型号编一张表会在内核实际参数与注入伪造参数之间再造一处矛盾」——理由成立 |
| headful 下 CSS 泄漏 | **#26** | ✅（技术层面） | 「headful（Xvfb）下该 flag 不覆盖 screen……CSS 媒体查询仍会漏真值」——**准确**，但**缺"桌面壳默认 headful"这半句**（见 C2） |
| Linux GPU 只能 JS 改 | **#27** | ✅ | 「Linux 档内核对 GPU 不做替换（seed 0..19 全返回宿主 SwiftShader），只能靠注入层改」——准确 |

**未覆盖的新缺陷（必须补进清单）：**
- **`Error.stack` 泄漏 `chrome-extension://<id>/inject.js:NNN`**（N1）——README 里 `chrome-extension` 出现 **0 次**，`调用栈`/`stack` 出现 **0 次**。

---

## ④ 仍存在的问题

按严重度排序，共 **9 条**（1 条新 P0 + 1 条 P0 影响面 + 3 条 P1 + 4 条 P2）。

### N1（**新 P0，一行 JS 打穿**）被 patch 的 API 在 `Error.stack` 里泄漏扩展 URL

**复现（三行，任何页面可做）：**
```js
try { CanvasRenderingContext2D.prototype.getImageData.call(null,0,0,1,1) }
catch (e) { e.stack }   // ← 直接看到 chrome-extension://<id>/inject.js:731:35
```

**实测（同一 profile、两次启动，唯一变量是启动入口）：**

| 启动入口 | `getImageData` | `gl.getParameter` | `getBoundingClientRect` | `Date.prototype.toString` | `Intl.DateTimeFormat.resolvedOptions` | `screen.width` getter | `AnalyserNode.getFloatFrequencyData` |
|---|---|---|---|---|---|---|---|
| **CLI**（`whorl open --detach`，headless） | **EXT** `…/inject.js:731` | **EXT** `…:904` | **EXT** `…:1050` | **EXT** `…:681` | **EXT** `…:601` | **EXT** `…:227` | **EXT** `…:981` |
| **CLI**（`--headful`） | **EXT**（3/3 稳定） | **EXT** | **EXT** | — | — | — | — |
| **API**（`POST /windows/{id}/open`，headful） | `<anonymous>` | `<anonymous>` | `<anonymous>` | — | — | — | — |
| **裸内核** | clean | clean | clean | clean | clean | clean | clean |

- **CLI 路径 3/3 稳定复现**（同一 profile 重启后仍是同一扩展 ID `gidojhafcbgmgoeeenlopomkngaoikgl`）。
- **API 路径是 `<anonymous>`**，栈帧形状完全相同（`patchedGetImageData (<anonymous>:731:35)` / `getImageData (<anonymous>:103:34)`），只是 URL 被抹成 `<anonymous>`：
  ```
  CLI : at patchedGetImageData (chrome-extension://gidojhafcbgmgoeeenlopomkngaoikgl/inject.js:731:35)
  API : at patchedGetImageData (<anonymous>:731:35)      ← 同一份 inject.js，同一行号
  ```
  → **两条路跑的是同一份脚本**；差别只在注入载体（CLI detach 没有 CDP 连接，只有扩展；API 有 CDP，首文档由 `addScriptToEvaluateOnNewDocument` 先落地，脚本自身的 `applied` 幂等闸门让扩展那份不再重复打补丁）。**这解释了第二次检测为什么没抓到它**（那次走 API/`verify` 路径，拿到的正是 `<anonymous>` 这一版）。
  → **实测边界（不夸大）**：CLI detach（headless / headful 两种）**3/3 稳定泄漏**，同一 profile 重启后扩展 ID 不变；API 打开的实例在**首文档与其后的两次导航**上都是 `<anonymous>`。所以「扩展是唯一注入源」的路径（`--detach` 全系列、`serve` 被杀后接管回来的实例）**确定泄漏**；API 常驻打开的实例是否会在扩展接管后续文档时泄漏，本轮**未复现**（记为未验证）。
- **扩展 ID 随 profile 路径派生**（另一个 profile 是 `bcognjmkdcacbofankfcchlkbaigjpfb`）→ 同 profile 跨会话可关联，跨 profile 不可关联。
- **为什么是 P0**：`_nx…` 标记需要「对比属性全集」才能发现（README #22b 的取舍），而这里**一次 `catch` 就拿到 `chrome-extension://` 前缀 + 文件名 `inject.js`**。任何反检测脚本只需：
  ```js
  try{ /* 任一被 patch 的 API 传错参数 */ }catch(e){ if(/chrome-extension:/.test(e.stack)) return 'ANTIDETECT'; }
  ```
- **旁证**：pixelscan 加载时控制台里出现 **256 条** `WebGL: INVALID_ENUM: getParameter: invalid parameter name`，栈顶是 `chrome-extension://…/inject.js:903`（masked），裸核是 `chunk-*.js`（站点自己的探测）。**这条控制台记录本身就带扩展 URL**，站点侧无需任何技巧即可读到。
- **附带**：`WebGL: too many errors, no more errors will be reported` —— 注入层的 `getParameter` 会对非法 enum 反复触发 warning（原生只 warning 不抛，注入层把它变成了每帧 N 条），既是噪声也是信号。

### N2（**P0 影响面**）headful 下 CSS 引擎漏真分辨率，而桌面壳默认 headful

见 E2。`start.sh`（默认 `MODE=desktop`）→ Electron → `env-control.js:246` `PUT {headless:false, display}` → 每个窗口都 headful → `--ozone-override-screen-size` 不加 → CSS `@media` 报 Xvfb 的 1920×1080。
**除 CSS 外，headful 下 `screen.*` 仍是伪造值**（JS 注入成功），所以症状是"JS 与 CSS 两个不同答案"，creepjs 直接印出两个不同哈希。

### P1-1 · 字体：Windows 缺 Segoe UI / Calibri，macOS 混入 Windows 字体（未修，已记录）

见 D4。README #29 已如实记录，本轮确认仍在，且**两个 Windows 环境的缺口不一致**、**macOS 混入 Verdana/Tahoma/Wingdings**（跨系统矛盾比第二次记的更明确）。

### P1-2 · `navigator.vendor` 恒 `Google Inc.`，与 UA 尾品牌冲突（未修，已记录）

Vivaldi UA（`… Safari/537.36 Vivaldi/6.9.3447.41`）+ `navigator.vendor = Google Inc.` + `userAgentData.brands = [Not;A=Brand/8, Chromium/150, Google Chrome/150]`（**无 Vivaldi**）→ 三重不一致。README #10 已记。

### P1-3 · `deviceMemory` 6/6 恒 8；`hardwareConcurrency` 出现 32 核 ×2

6 环境 `deviceMemory` 全 8。真实世界 8GB 常见，但 6/6 全同是人工痕迹；`32 核 / 32 GB` 档出现在两个 Windows 环境（`win_fb6ed7`、`win_ede2f8`），配 `deviceMemory=8`（被 clamp 到 8）→ **32 核机器只报 8GB 内存**是弱矛盾。第二次检测记过同一条，未变。

### P2-1 · pixelscan `Timezone spoofed` 回退

4/4 masked 环境全报（第二次 0/1）。c1 的 tz 与 `ip-api` 的地理时区一致仍被报，但两个 IP 库对该 IP 给出不同时区（NY vs Chicago），**不能完全归因于注入**。列为观察项。

### P2-2 · pixelscan `Bot check` 不稳定

c1 上 2/3 次报 `Automated behavior detected`，同环境另 1 次报 `No automated behavior`。`navigator.webdriver=false`，`--enable-automation` 在内核命令行里。**不稳定，不列为确定缺陷。**

### P2-3 · `_nx…` 标记仍可用属性全集差集发现（已知取舍）

`Object.getOwnPropertyNames(window)` 差集仍多出一个 `_nx<12hex>`。README #22b 已如实记录（"可探测性从一行 if 降到需对比属性全集"）。**但 N1 把这条取舍的意义削掉了**：不需要比属性全集，`catch(e){e.stack}` 就够。

### P2-4 · CLI detach 后同一 profile 再走 API open 会撞 `SingletonLock`

实测：CLI `open --detach` → kill 内核 → `POST /open` 同一 profile → `Failed to create …/SingletonLock: File exists (17)` → CDP 30s 超时 → `open_failed`。这是**运维细节**（进程被 kill -9 时 Singleton 残留），不是指纹缺陷，但会让"CLI 起过、再点桌面壳打开"这条常见路径直接失败。

---

## ⑤ 一句话总结

**这套指纹在真实检测站面前的水平：已经把「被抓到在撒谎」（392 lies / canvas 全同 / ICU 恒中文 / CSS 报真值）全部清掉了，creepjs 0 lies、canvas 6 环境同 OS 同分辨率仍互异、首文档 GPU 10/10 命中、WebRTC 零泄漏 —— 但还没到「像一台真机器」：pixelscan 依然判 `inconsistent`，字体/品牌/UA-CH 三处矛盾仍是真机绝不会有的形状，而且注入层的 `Error.stack` 直接把 `chrome-extension://…/inject.js` 交到任何页面手里，桌面壳默认的 headful 路径还在一行 CSS 之外裸奔 —— 所以现在的定位是「能过大多数轻量指纹脚本的隔离环境」，不是「能过专业反欺诈的伪装机器」。**

---

## 附：证据索引（`logs/real3/`）

| 内容 | 文件 |
|---|---|
| ICU 三语 + en-US + 裸核两版 | `intl-A.json` `intl-B.json` `intl-C.json` `intl-c1.json` `intl-hf.json` `bare-intl.json` `bare2-intl.json` |
| CSS 扫描（headless A/B/C、headful、裸核） | `css-A.json` `css-B.json` `css-C.json` `css-hf.json` `css-hf2.json` `bare-css.json` |
| 首文档 GPU 10 次 | `fd-A-1.json` … `fd-A-10.json` `fd-hf.json` `fd-api-hf.json` |
| creepjs（4 环境 + 裸核） | `creep-A-stab.json` `creep-c1-stab.json` `creep-hf-stab.json` `creep-bare-stab.json` `creep-*-full.json` |
| canvas 6 环境 | `cv-{A,c1,c2,c3,c4,c5}.json`（+ `-meta.json`） |
| sannysoft | `sanny-A.json` `sanny-A2.json` `sanny-c3.json` |
| pixelscan（含 3 组对照） | `px-A5.json` `px-c1r3.json` `px-c3c.json` `px-bare2c.json` `px-noext3.json` `px-api-hf3.json` `abA3.json` `abB3.json` `abC3.json` |
| pixelscan 控制台/网络抓取 | `tap-px-A.json` `tap-px-bare.json` `tap-px-c3.json` `tap-fpc-masked.json` `tap-fpc-noext.json` `net-px-c3.json` |
| WebRTC / fonts / EFF | `rtc-A.json` `fonts-A*.json` `fonts-c2*.json` `fd2-masked.json` `fd2-bare.json` `eff-A4.json` |
| **N1 栈泄漏**（核心证据） | `stackleak.json` `stackleak-bare.json` `ptest2.js` 输出：`pt5-cli-headful.json` `pt5-api-headful.json` `pt2-cli-{1,2,3}.json` `pt2-api-{1,2,3}.json` `pt3-{1,2,3}.json` |
| 单测 / 启动链 | `gotest.log` `gorace.log` `startweb.log` |
| 探针源码 | 原在 `work/realworld2/probe/` 与 `work/real3/`；**收尾轮已归档到 `logs/evidence/probes/`**（`main.go` `tap.go` `net.go` `hdr.go` `real3-js/` `real3-www/` `real3srv/`） |
