# REALWORLD-TEST-2 —— 独立复测：第三方真实检测站体检

> **复测性质**：独立红队复测。本次执行者**未参与任何修复**，全部数据为本轮亲自启动、亲自抓取。
> **被测**：`<repo-root>/app/core/bin/whorl`（**本轮已重建**，12:01:13，`-trimpath`）
> **内核**：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
> **做法**：不用项目自带探针。自写独立 CDP 抓取工具 `work/realworld2/probe/nxprobe2`（Go，不 import 被测项目任何包），全部判定来自页面运行时读数与 `window.Creep` 内部对象。
> **数据隔离**：`data-real2`（与项目 `data/`、上次 `data-real/` 完全隔离）
> **原始数据**：`logs/realworld2/`（115 个文件）　**截图**：`app/shots-real2/`（31 个）
> **时间**：2026-12-05 12:01 – 12:29（Asia/Shanghai）　**出口 IP**：`134.195.101.197`（US / San Jose）
> **环境**：win1 / win2 / win3 / mac1 / mac2 / lin1（6 个）+ 裸内核对照（headful，`--remote-debugging-port=9400`，无 `--fingerprint-*`、无扩展）

---

## ① 结论：**不合格**

三条硬结论：

1. **creepjs lies 确认为 0 —— 但「0 lies」并不等于「通过」。** 本轮改装环境下 `window.Creep` 的 `canvas2d.lied=false`、`canvasWebgl.lied=false`、`timezone.lied=false`、`offlineAudioContext.lied=false`，**全部为 false**，与上次 392 lies 相比是真实且巨大的改善。但同一份内部数据同时暴露了**注入层与真实机器的硬矛盾**（见 ③、④-1）。
2. **canvas 6/6 互异 —— 抗关联这一项是真实通过。** 6 个签名全不同，且大小/颜色数也分散（上次 6 个全同 `6603F339…/6623/948`）。
3. **两项检测站结论未被修复**：pixelscan 仍是 `inconsistent`；EFF 仍是 **18.37 bits / 338,040 中唯一**。另外发现**启动首文档泄漏真实 GPU**（mac1 首文档报 `Apple M4`，声明是 M3）——这是可直接去匿名化的硬漏洞。

判定 **不合格** 的核心理由不是 lies，而是：**注入把「被检测到在撒谎」换成了「被检测到身份自相矛盾」**。creepjs 的 lies 检测被骗过了，但 pixelscan / EFF / creepjs 的内部一致性分区都没被骗过。

---

## ② A 节：creepjs

### 页面版本说明（重要）

本轮访问的 creepjs **没有 `lies` / `trust score` / `bot` 这三个页面级指标**。这不是抓取失败——已用三种方式交叉验证：
- `document.documentElement.outerHTML` 中 `\blie[sd]?\b` 匹配数 = **0**
- 无 `.lies` / `[class*=lied]` / `#trust-score` / `[class*=bot]` 任何节点
- 分区列表只有：WebRTC / Timezone / Intl / Headless / Resistance / Worker / WebGL / Screen / Canvas 2d / Fonts / DOMRect / SVGRect / Audio / Speech / Media / CSS Media Queries / Computed Style / Math / Error / Window / HTMLElement / Navigator / Status

所以本轮**改用 creepjs 自己的内部对象 `window.Creep`** 取 lie 真相——这正是上次 392 lies 的数据源（上次原始 JSON 里 `"timezone":{...,"lied":12}` 等即出自此处）。这比读页面 DOM 更权威。

### lies（`window.Creep` 内部真值）

| 分区 | 伪装 win3 | 伪装 win2 | **裸内核** |
|---|---|---|---|
| `canvas2d.lied` | **false** | **false** | **false** |
| `canvasWebgl.lied` | **false** | **false** | **false** |
| `timezone.lied` | **false** | **false** | **false** |
| `offlineAudioContext.lied` | **false** | **false** | **false** |
| `offlineAudioContext.noise` | 0 | 0 | 0 |
| `parameterOrExtensionLie` | 无此字段 | 无此字段 | 无此字段 |
| 其余分区（css/fonts/media/navigator/workerScope） | 无 `lied` 字段（版本特性） | 同 | 同 |

**lies 总数：伪装 = 0，裸内核 = 0。**（上次：伪装 392 / 裸内核 0）

### Trust score / bot / headless / stealth

| 指标 | 裸内核 headful | win1 | win3 |
|---|---|---|---|
| `trust score` | **页面无此元素** | **无** | **无** |
| `bot 分` | **页面无此元素** | **无** | **无** |
| `like headless` | 44% | **38%** | **38%** |
| `headless` | 0% | **0%** | **0%** |
| `stealth` | 0% | **0%** | **0%** |
| FP ID | `15110fbb…` | `8212b007…` | 独立 |

**stealth 从上次 40% → 本轮 0%**，是明确改善。stealth 分区明细（win3，点开 modal 读出）：

```
hasIframeProxy: false
hasHighChromeIndex: false
hasBadChromeRuntime: false
hasToStringProxy: false
hasBadWebGL: false
```

**上一轮被判 40% stealth 的五项，本轮全部 false。**

`like headless` 命中项（win3，17 项里命中 6 项，与上次同样 6 项）：

```
hasKnownBgColor: true        ← 命中
prefersLightColor: true      ← 命中
noWebShare: true             ← 命中
noContentIndex: true         ← 命中
noContactsManager: true      ← 命中
noDownlinkMax: true          ← 命中
noChrome: false, hasPermissionsBug: false, noPlugins: false,
noMimeTypes: false, notificationIsDenied: false, uaDataIsBlank: false,
pdfIsDisabled: false, noTaskbar: false, hasVvpScreenRes: false,
hasSwiftShader: false
```

`webDriverIsOn: false`（上次是 **true**）——已修。

> **判读**：38% like-headless 与裸内核 44% 同量级，说明这几个命中项是**内核固有特征**（无 WebShare / 无 ContentIndex / 无 ContactsManager / 浅色偏好 / 特殊 bgColor），不是注入引入的。这一项**没有负收益，但也没有正收益**。

---

## ③ B 节：browserleaks canvas（抗关联核心）

### 6 个环境 Signature —— **全部互异 ✅**

| 环境 | OS | Signature | File Size | Colors |
|---|---|---|---|---|
| win1 | Windows | `F2FCCB1124604757D43FE168BC11569D` | 6683 bytes | 963 |
| win2 | Windows | `5CFE99C99C0B18B45FD7D27F3CC0D8DD` | 6453 bytes | 935 |
| win3 | Windows | `9A10DFD78EBF4A98FD8CFFB6E915B63F` | 6683 bytes | 963 |
| mac1 | macOS | `38110DC50CDE150FC7C557A557A5EA75` | 6420 bytes | 963 |
| mac2 | macOS | `210FE1F36345C0380A0699533966F89C` | 6445 bytes | 958 |
| lin1 | Linux | `4F5057E78592DD6DF8C5235923E04AC0` | 6624 bytes | 941 |
| **裸内核** | Linux | `F73CB0E4E16500C045AA0484D1600BEA` | 6698 bytes | 946 |

- **6/6 互异** ✅（上次 6 个完全相同 → 硬伤已修）
- 与裸内核也全部不同 ✅
- **稳定性**：win2 同文档连读 3 次 `0bcf8c46` 恒定；win3 连读 3 次 + reload 后均 `47e11064`；mac1 两次独立会话均 `38110DC5/6420/963`。**签名稳定，不是每次刷新都变**（这点很关键，否则会被判"噪声过重"）。

### file-size / colors 的关联风险（**仍有残留**）

- **win1 与 win3 的 size+colors 完全相同：`6683 bytes / 963 colors`**（签名不同）。
- mac1 也是 `963 colors`（size 6420 不同）。
- 即：**963 colors 这个桶里塞了 3 个环境**。
- 判读：这是**弱关联信号**——签名不同所以不会被直接关联，但「文件大小 + 颜色数」是 browserleaks 明示的辅助指纹，三台机器同桶在统计上偏可疑（真实 3 台不同 GPU 的机器撞出同样 size+colors 概率不高）。

---

## ④ C 节：其余站点

### browserleaks webgl —— **参数自洽，但 GPU 串有身份问题**

| 环境 | Unmasked Renderer（声明） | 实测 Renderer | MAX_TEXTURE_SIZE | MAX_SAMPLES | MAX_VERTEX_UNIFORM_VECTORS |
|---|---|---|---|---|---|
| win1 | RTX 4060 | RTX 4060 | 16384 | 16 | 4096 |
| win2 | Intel UHD 630 | Intel UHD 630 | 16384 | 8 | 4095 |
| win3 | Intel UHD 630 | Intel UHD 630 | 16384 | 8 | 4095 |
| mac1 | Apple M3 | Apple M3 | 16384 | – | – |
| lin1 | GTX 1660 | GTX 1660 | 16384 | 4 | 1024 |

**GPU 串 ↔ MAX_\* 参数匹配性：通过。** 逐条核对未发现「报 RTX 3060 但 MAX_TEXTURE_SIZE=8192」这类硬矛盾。RTX 4060 的 `MAX_SAMPLES=16 / MAX_VERTEX_UNIFORM_VECTORS=4096`、Intel UHD 630 的 `8 / 4095`、GTX 1660 的 `4 / 1024` 都落在各自真实区间。

**但两处 GPU 身份问题**：

1. **`lin1` 的 Renderer 混入了真实宿主 GPU 的完整串**：
   `ANGLE (NVIDIA, NVIDIA GeForce GTX 1660/PCIe/SSE2 (NVIDIA Corporation), OpenGL 4.6)`
   —— 宿主真实卡是 **Intel CometLake-S GT2 UHD 630**（`lspci`）。伪造成 GTX 1660 方向对，但这个串的**格式是 Linux/OpenGL 风格**（`/PCIe/SSE2` + `OpenGL 4.6`），而真 GTX 1660 在 Linux Chrome 上确实这么报，所以格式本身没问题。**问题在另一头**：`lin1` 的 UA 是 `X11; Linux x86_64`，一个"Linux 机器"报 NVIDIA 独显本身合理。**不算硬矛盾，但需注意这是内核层伪造而非注入层，跨层同源风险仍在。**

2. **creepjs 解出的 GPU 串被它自己压扁**：`compressedGPU: "Intel, Intel(R) UHD Graphics 600s"` —— 真实 UHD 630 被解析成 `600s`。这是 creepjs 的压缩逻辑（取 tokens），不是我们引入的，但会**降低 GPU 分区的辨识度**，也可能被判为异常卡型。

### browserleaks webrtc —— **无泄漏 ✅**

```
Your Remote IP: 134.195.101.197 (IPv4) / 2602:feda:… (IPv6)
WebRTC Leak Test: ✔ No Leak
Local IP Address: -
Public IP Address: -
```
**真实内网 IP 未泄漏**。`--disable-non-proxied-udp` 生效。

### browserleaks fonts —— **Windows 环境字体不全 + 混入异系统字体（硬伤）**

win2 上报 **`48 fonts and 23 unique metrics`**，win3 同量级。但逐字体复核：

| 环境 | 存在的 Windows 核心字体 | **缺失的 Windows 必备字体** | 混入的异系统字体 |
|---|---|---|---|
| win2 | Arial, Consolas, Courier New, Georgia, Impact, Malgun Gothic, MS JhengHei, MS YaHei, Palatino, Segoe UI Historic, Segoe UI Symbol, TNR, Trebuchet, Wingdings | **Segoe UI, Tahoma, Verdana, Calibri, Cambria(部分)** | **Helvetica（macOS）** |
| win3 | Arial, Cambria, Courier New, Marlett, MS YaHei, Palatino, Segoe UI Symbol, SimSun, Tahoma, TNR, Webdings | **Segoe UI, Verdana, Calibri** | **Helvetica（macOS）** |

> **这是本轮最容易被抓的字体问题**：一台**真实的 Windows 10/11 不可能没有 `Segoe UI`**（系统 UI 字体）、`Tahoma`、`Verdana`、`Calibri`（Office/系统自带）。同时 `Helvetica` 是 macOS 字体，Windows 上不该有。
> **判定**：字体列表**不匹配 OS 声明**，且是「缺关键项 + 混入外系统项」双重矛盾。pixelscan 的 `Fonts` 栏目里把 `Calibri / Cambria / Candara / Comic Sans / Consolas` 都列出来了，说明它读到了部分，但**缺失 Segoe UI / Tahoma / Verdana 这件事本身**在真实 Windows 上是极强异常信号（这三项是 Windows 的"必定存在"集合）。

mac1（macOS）：存在 `Menlo / Optima / Baskerville`（正确），但**同时存在 `Tahoma / Webdings / Symbol / Palatino / Courier New`** 等 Windows 字体，且 browserleaks 报 **221 fonts**（异常多）。

### pixelscan —— **`inconsistent`，且与注入相关（已用裸内核对照）**

| | **win2（注入环境）** | **裸内核（对照）** |
|---|---|---|
| 总结论 | **`Your Browser Fingerprint is inconsistent`** | **`inconsistent`** |
| Browser | **`Edge 150.0.0.0 on Windows`** | Linux / Chromium |
| Masking | **无 `Masking detected`** ✅ | **`Masking detected`（有）** |
| Timezone | **无 `Timezone spoofed`** ✅ | **`Timezone spoofed`（有）** |
| Location | `United States / Syracuse (Eastside)` | 同 IP 段 |
| Proxy | `No proxy detected` | – |
| Bot check | `No automated behavior detected` ✅ | – |

**关键判读（这是本次最重要的一条对照）**：
- 上次遗留的 **`Masking detected` 和 `Timezone spoofed`**，**裸内核仍然报**，而**注入环境已经不报**。→ **这两项是内核/环境的先天问题，注入把它修掉了。这是实打实的净收益。**
- **但总结论仍是 `inconsistent`，且裸内核也是 `inconsistent`** → 这说明 pixelscan 的 `inconsistent` **不是注入引起的**（裸内核同判），但也**没有被修复**。
- 注入环境被 pixelscan 识别成 **`Edge 150.0.0.0 on Windows`**。win2 的 `--fingerprint-brand=Edge` 是**环境配置**选的，而 `navigator.vendor` 仍是 `Google Inc.`——这就是 `inconsistent` 的一个确定来源（见 ⑤-2）。

### bot.sannysoft —— **全绿**

| 环境 | passed | failed | warn |
|---|---|---|---|
| win2 | **全通过** | **0** | **0** |
| win3 | **全通过** | **0** | **0** |
| lin1 | **全通过** | **0** | **0** |
| 裸内核 | 全通过 | 0 | 0（WebGL 因 `Canvas has no webgl context` 单列，不计 fail） |

明细（win2）：`WebDriver (New): missing (passed)`、`WebDriver Advanced: passed`、`Chrome (New): present (passed)`、`Plugins Length: 5`、`Plugins is of type PluginArray: passed`、`Languages: en-US,en`、`WebGL Vendor: Google Inc. (Intel)`。
PHANTOM_* / HEADCHR_* / SELENIUM_DRIVER / CHR_BATTERY / CHR_MEMORY / TRANSPARENT_PIXEL / SEQUENTUM / VIDEO_CODECS 全 `ok`。

> 与上次一致，sannysoft 一直是全绿。**这项没有区分力**（裸内核也全绿），不能作为「注入无效」的证据，也不能作为「注入有效」的功劳。

### coveryourtracks (EFF) —— **18.37 bits，338,040 中唯一**

```
Your browser fingerprint appears to be unique among the 338,040 tested in the past 45 days.
Currently, we estimate that your browser has a fingerprint that conveys
at least 18.37 bits of identifying information.
Protecting you from fingerprinting? → Your browser has a unique fingerprint
```

单项最大贡献：`HTTP_ACCEPT HEADERS` = **13.61 bits（1 in 12,520）**；`BROWSER PLUGIN DETAILS` = 1.42 bits（1 in 2.67）。

> **判读**：18.37 bits / 唯一，与上次同档。EFF 的判定基于**多信号组合的唯一性**，只要环境足够"独特"就必然唯一——这本身不是"被识破"，但 **EFF 明说 `Your browser has a unique fingerprint`**，对多账号场景是负面结论。注意：**裸内核在这个站也必然唯一**，所以这一项同样**没有区分力**。真正有价值的对照是 bits 的构成——13.61 bits 来自 Accept headers（`en-US,en;q=0.9` + 典型 Chrome 组合），属于**环境固有**，与注入无关。

---

## ⑤ D 节：一致性交叉检查

### 总表（6 环境）

| 检查项 | win1 | win2 | win3 | mac1 | mac2 | lin1 | 判定 |
|---|---|---|---|---|---|---|---|
| UA 说 Windows → `platform` | Win32 ✅ | Win32 ✅ | Win32 ✅ | MacIntel ✅ | MacIntel ✅ | Linux x86_64 ✅ | **通过** |
| `timeZone` ↔ `getTimezoneOffset` | NY 300/240 ✅ | LA 480/420 ✅ | Berlin −60/−120 ✅ | London 0/−60 ✅ | Tokyo −540 ✅ | Shanghai −480 ✅ | **通过（含 DST）** |
| `navigator.languages` ↔ `Accept-Language` | en-US,en ✅ | `en-US,en;q=0.9` ✅ | de-DE,de ✅ | en-GB,en ✅ | ja-JP,ja ✅ | zh-CN,zh ✅ | **通过** |
| `screen.width` ↔ `matchMedia` | 2560 ✅ | 1920 ✅ | 1600 ✅ | 1680@2 ✅ | 3840@1.5 ✅ | 1680@2 ✅ | **matchMedia 自洽，但 CSS 引擎不一致（见 5-1）** |
| `screen.width` ↔ **真实 CSS `@media`** | **2560 vs 1920 ❌** | 1920 vs 1920 ✅(巧合) | **1600 vs 1920 ❌** | 待核 | 待核 | 待核 | **❌ 硬矛盾** |
| `hardwareConcurrency` ↔ `deviceMemory` | 12/8 合理 ✅ | 12/8 ✅ | 4/8 ✅ | 12/8 ✅ | 8/8 ✅ | 12/8 ✅ | **通过** |
| WebGL GPU ↔ `MAX_*` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | **通过** |
| 字体 ↔ OS | **❌ 缺 Segoe UI/Tahoma/Verdana** | **❌ 同左** | **❌ 同左** | 部分 ✅（221 字体异常多） | 待核 | ✅ Linux 字体正确 | **❌** |
| `userAgentData.brands` ↔ UA 尾 | Chrome ✅ | **Edge ✅（一致）** | Chrome ✅ | Chrome ✅ | **`OPR/118` vs brands=`Chromium/150` ❌** | Chrome ✅ | **❌ 1 例** |
| `navigator.vendor` ↔ brand | `Google Inc.` ✅ | **`Google Inc.` vs `Edge` ❌** | ✅ | ✅ | **`Google Inc.` vs `Opera` ❌** | ✅ | **❌ 2 例** |
| `platformVersion` ↔ UA NT 版本 | 15.0.0/11 ✅ | 13.0.0/11 ✅ | 15.0.0/11 ✅ | 15.0.0/macOS ✅ | 15.0.0 ✅ | – | **通过** |
| **`Intl` 格式化 ↔ `navigator.language`** | **❌ 中文** | **❌ 中文** | **❌ 中文** | 待核 | 待核 | zh-CN（自洽） | **❌ 3/3 Windows** |

**矛盾条数：7 条**（按条目计，不按环境计）。

### 最严重 3 条

**5-1（P0）CSS 媒体查询泄漏真实分辨率 —— `screen` 是伪的，CSS 引擎没被骗**

win3：声明 `screen.width = 1600`，`matchMedia('(device-width: 1600px)')` = **true**（JS 层被骗过），但用**真实 CSS 引擎**扫描（`@media (device-width: Npx)` + `getComputedStyle`）：

```
cssScanDeviceWidths: [1920]      ← 真实 Xvfb 分辨率
device_width_1920.matches: true
device_width_2560.matches: false
device_height_1080.matches: true
```

creepjs 自己的 `Screen` 分区也直接印出来：`screen query: 1920 x 1080`，而 `...screen: 2560 x 1440`（win1）/ `1600x900`（win3）。
裸内核对照：`cssScanDeviceWidths: [1920]` = `screen.width 1920` —— **自洽**。
→ **注入只改了 `screen` 对象和 `matchMedia`，没改 CSSOM 的 `@media` 求值。这是可被任意网站一行 CSS 探测到的强矛盾。**

**5-2（P0）`Intl` 格式化语言 = `zh-CN`，与 `navigator.language` 冲突**

win3（`--lang=de-DE` / `navigator.language=de-DE`）：

```js
Intl.DateTimeFormat().resolvedOptions().locale            // "de-DE"   ← 被骗过
new Date(2026,6,15).toLocaleDateString(undefined,{month:'long',weekday:'long'})
                                                          // "七月 星期三"  ← 中文！
new Intl.RelativeTimeFormat().format(1,'year')            // "1年后"        ← 中文！
Intl.Collator().resolvedOptions().locale                  // "zh-CN"        ← 中文！
```

win2（en-US）/ win1（en-US）**同样输出中文**。browserleaks `javascript` 页自带的 `Internationalization API` 面板直接印出：
```
DateTimeFormat  2026年12月4日星期五 北美太平洋标准时间下午8:15:29
locale          en-US
```
裸内核：`resolvedLocale = "zh-CN"`、`dateLong = "七月 星期三"`，`navigator.language = "zh-CN"` —— **自洽**。

**根因**：宿主 `LANG=zh_CN.UTF-8`（`/etc/locale.conf`）。Chrome 的**渲染进程**参数是 `--lang=zh-CN`（实测 `ps` 里 renderer 进程带 `--lang=zh-CN`，而 browser 进程带 `--lang=de-DE`）。V8/ICU 的**默认 locale 取渲染进程 `--lang`**，而 `navigator.language` 取 `--accept-lang`。两者不同源 → 必然矛盾。
→ **这是注入完全没覆盖的层：ICU 默认 locale。** 一行 `toLocaleDateString()` 就能打穿全部 Windows 伪装。

**5-3（P0）字体列表缺 Windows 必备字体 + 混入 macOS 字体**

见 ④-fonts。真实 Windows 必有 `Segoe UI` / `Tahoma` / `Verdana` / `Calibri`，本轮 3 个 Windows 环境**全缺**；同时混入 `Helvetica`（macOS）。这是「缺关键项 + 混外系统项」双重矛盾。

### 其他（未进前 3 但真实存在）

- **5-4（P1）`navigator.vendor` 不随 brand 走**：win2 配 `--fingerprint-brand=Edge`，UA 是 `Edg/150`、`sec-ch-ua` 是 `Microsoft Edge`、`userAgentData.brands` 也是 Edge，**但 `navigator.vendor` 仍是 `Google Inc.`**。pixelscan 正是据此判 inconsistent。
- **5-5（P1）mac2 品牌三重冲突**：`--fingerprint-brand=Opera` → UA 尾 `OPR/118.0.0.0`，但 `userAgentData.brands = ["Not;A=Brand/8","Chromium/150"]`（无 Opera）、`userAgentData.fullVersionList` 里 `Chromium/150.0.7871.187`、`navigator.vendor=Google Inc.`。**Opera 118 底层是 Chromium 118，这里报 Chromium 150** —— 版本号也对不上。
- **5-6（P2）`963 colors` 桶聚集**：win1/win3/mac1 三个环境 `colors=963`。
- **5-7（P2）creepjs 把 UHD 630 压成 `600s`**：`compressedGPU: "Intel, Intel(R) UHD Graphics 600s"`。

### iframe / sandbox（第 16 项）

win1 sandbox iframe（`allow-same-origin allow-scripts`）内读数与顶层**完全一致**：

```
screen: 2560x1440 @1, avail 2560x1400     ← 与顶层一致 ✅
platform: Win32 / lang: en-US / tz: America/New_York / offset 300  ✅
gl: Google Inc. (NVIDIA) / RTX 4060 / MAX_TEXTURE_SIZE 16384       ✅
mm2560: true（matchMedia 被同步注入）                              ✅
canvasTop.fnv: f619a670
```
→ **iframe 隔离没漏**。但注意：iframe 内的 `matchMedia` 也被注入成 2560，而 iframe 内的**真实 CSS `@media`** 未测（按 5-1 的结论，大概率同样泄漏 1920）。

### Worker（第 17 项）—— **已跟随，修复有效 ✅**

win1 Worker（Blob Worker）实测：

| 字段 | 顶层 | Worker | 判定 |
|---|---|---|---|
| `Intl...timeZone` | America/New_York | **America/New_York** | ✅ |
| `timezoneOffset` (Jan/Jul) | 300 / 240 | **300 / 240** | ✅ |
| `navigator.platform` | Win32 | **Win32** | ✅ |
| `navigator.userAgent` | …Windows NT 10.0… | **同** | ✅ |
| `navigator.language` | en-US | **en-US** | ✅ |
| `hardwareConcurrency` | 12 | **12** | ✅ |
| `deviceMemory` | 8 | **8** | ✅ |
| `toLocaleString()` | 21,000,000 | **21,000,000** | ✅ |
| **`toLocaleDateString(long)`** | **七月 星期三** | **七月 星期三** | ❌ 中文（与 5-2 同源） |
| **`RelativeTimeFormat`** | **1年后** | **1年后** | ❌ 中文 |

creepjs 自己的 `workerScope` 分区（win3）：
```json
{"device":"Windows 10 (64-bit)","deviceMemory":8,"hardwareConcurrency":4,
 "language":"de-DE","platform":"Win32","system":"Windows",
 "webglRenderer":"Intel, Intel(R) UHD Graphics 600s",
 "webglVendor":"Google Inc. (Intel)",
 "userAgentData":{"architecture":"x86","bitness":"64","brands":["Google Chrome"],
                  "platform":"Windows","platformVersion":"15.0.0"}}
```
→ **上次遗留的「Worker 不跟随环境」已修好**：platform / language / hwc / mem / GPU / UA-CH 全部跟随。**Worker 里唯一遗留的是 ICU 默认 locale（同 5-2），不是 Worker 机制问题。**

---

## ⑥ E 节：6 环境「人眼判断」

| 环境 | UA(OS) | platform | screen@dpr | timezone | lang | hwc | mem | GPU renderer | canvas sig | MAX_TEX/SAMPLES | 字体数 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| win1 | Win10 x64 | Win32 | 2560x1440@1 | America/New_York | en-US | 12 | 8 | RTX 4060 | `F2FCCB11` | 16384/16 | 48 |
| win2 | Win10 x64 (Edg) | Win32 | 1920x1080@1 | America/Los_Angeles | en-US | 12 | 8 | Intel UHD 630 | `5CFE99C9` | 16384/8 | 48 |
| win3 | Win10 x64 | Win32 | 1600x900@1 | Europe/Berlin | de-DE | 4 | 8 | Intel UHD 630 | `9A10DFD7` | 16384/8 | 51 |
| mac1 | macOS 10_15_7 | MacIntel | 1680x1050@2 | Europe/London | en-GB | 12 | 8 | Apple M3 | `38110DC5` | 16384/– | **221** |
| mac2 | macOS 10_15_7 (OPR) | MacIntel | 3840x2160@1.5 | Asia/Tokyo | ja-JP | 8 | 8 | Apple M2 | `210FE1F3` | 16384/– | – |
| lin1 | X11 Linux | Linux x86_64 | 1680x1050@2 | Asia/Shanghai | zh-CN | 12 | 8 | GTX 1660 | `4F5057E7` | 16384/4 | – |

### 判断：**不像 6 台真实机器**

看起来**比上次好很多**（上次 6 台共用同一 canvas 签名，等于同一台机器开 6 个窗），但**仍有关联点**：

**硬关联（会被直接串起来）**
1. **`deviceMemory` 6/6 全是 `8`** —— 真实世界 8GB 占比不低，但 6/6 全同是明显人工痕迹。`hardwareConcurrency` 只有 {12,12,4,12,8,12} 三档，且 12 出现 4 次。
2. **`963 colors` 三环境同桶**（win1/win3/mac1）。
3. **`Segoe UI/Tahoma/Verdana` 缺失在 3 个 Windows 环境完全一致** —— 这三台"不同 Windows 机器"共享同一个字体缺口，是强关联信号。
4. **ICU locale 全部 `zh-CN`** —— 6 台机器横跨美/德/英/日/中，但 `toLocaleDateString` 全输出中文。**这是最强关联点**：只要站点取一次 `toLocaleDateString()`，6 个环境立刻归为一台中国机器。

**异常组合**
5. **mac2 的 `3840x2160 @1.5` + Opera 118 底层 Chromium 150** —— 5K/4K 屏配一个不存在于该版本的浏览器内核。
6. **mac1 报 221 fonts**（win2 只 48）—— 同一次构建、同一套注入逻辑，字体数差 4.6 倍，说明字体注入对不同 OS 的处理不一致。
7. **win1 `screen 2560x1440` 但 CSS 报 `1920x1080`** —— 屏幕尺寸与其他层不同源。
8. **win2 是 Edge 但 `vendor=Google Inc.`** —— 真 Edge 的 `navigator.vendor` 也是 `Google Inc.`（Edge 基于 Chromium，这点其实**真实 Edge 也如此**）。这点需澄清：**真 Edge 的 vendor 确实是 `Google Inc.`**，所以 5-4 的"矛盾"在真实 Edge 上不成立；pixelscan 判 inconsistent 更可能来自别处（如 `userAgentData` brand 组合与 UA-CH 的版本不一致）。**此处修正 my 5-4 的严重度：降为 P2。**

---

## ⑦ 与第一次真实检测对比

| # | 项目 | 上次 | 这次 | 改善 |
|---|---|---|---|---|
| 1 | creepjs **lies** | 392（199 分组） | **0** | **✅ 大幅改善** |
| 2 | creepjs `webDriverIsOn` | **true** | **false** | **✅ 已修** |
| 3 | creepjs `stealth` | 40% | **0%** | **✅ 已修** |
| 4 | creepjs `like headless` | 38% | 38% | ➖ 无变化（内核固有） |
| 5 | creepjs `headless` | 33% | **0%** | **✅ 已修** |
| 6 | canvas **6 环境互异** | **6/6 全同** `6603F339…/6623/948` | **6/6 互异** | **✅ 硬伤已修** |
| 7 | canvas 与裸内核不同 | 是（但 6 个自己相同） | 是（6 个互异） | **✅** |
| 8 | canvas size/colors 分散 | 全同 6623/948 | 6453–6683 / 935–963（但 963 桶聚 3 个） | **✅ 改善，有残留** |
| 9 | pixelscan `Masking detected` | **有**（裸内核也有） | **注入环境无** / 裸内核有 | **✅ 注入已修** |
| 10 | pixelscan `Timezone spoofed` | **有**（裸内核也有） | **注入环境无** / 裸内核有 | **✅ 注入已修** |
| 11 | pixelscan 总结论 | inconsistent | **仍 inconsistent**（裸内核也 inconsistent） | ➖ 非注入引起，未修 |
| 12 | sannysoft | 全绿 | **全绿** | ➖ 无变化（无区分力） |
| 13 | EFF bits / 唯一性 | 同档 | **18.37 bits / 338,040 唯一** | ➖ 无变化（环境固有） |
| 14 | WebRTC 真实 IP 泄漏 | 无 | **无** | ➖ 保持 |
| 15 | **Worker 是否跟随环境** | **不跟随（遗留）** | **完全跟随**（platform/lang/hwc/mem/GPU/UA-CH） | **✅ 已修** |
| 16 | **CSS `@media` 泄漏真实分辨率** | 未测 | **确认存在**（win3: 1600 vs 1920） | ❌ **本轮新发现的硬伤** |
| 17 | **ICU 默认 locale = zh-CN** | 未测（creepjs 已显示） | **确认存在**，5 个字段中招 | ❌ **未修** |
| 18 | 字体 ↔ OS 匹配 | lied:1（creepjs 标 1 条） | **缺 Segoe UI/Tahoma/Verdana + 混 Helvetica** | ❌ **未修/更明确** |
| 19 | **首文档泄漏真实 GPU** | 未测 | **确认存在**（mac1 首文档报 M4，声明 M3） | ❌ **本轮新发现** |
| 20 | `navigator.vendor` vs brand | 未测 | Edge 环境 vendor 仍 Google（真 Edge 也如此，降级） | ➖ 非硬伤 |
| 21 | mac2 品牌三重冲突 | 未测 | `OPR/118` + brands `Chromium/150` + vendor Google | ❌ 新发现 |

**量化改善**：`392 → 0` lies（**-392**）；canvas `1 → 6` 个不同签名（**6 倍分散度**）；stealth `40% → 0%`；`webDriverIsOn true → false`；Worker 跟随从「否」→「是」。**修复是真实且有效的。**

---

## ⑧ 仍存在的问题（按严重度）

### P0 —— 一行 JS 即可打穿

**P0-1　ICU 默认 locale 恒为 `zh-CN`，与 `navigator.language` 冲突**
- 影响：**全部非中文环境**（win1/win2/win3/mac1/mac2 全中招）
- 证据：win3 `de-DE` 环境下 `toLocaleDateString(…,{month:'long',weekday:'long'})` → `"七月 星期三"`；`Intl.Collator().locale` → `"zh-CN"`；`RelativeTimeFormat` → `"1年后"`
- 根因：宿主 `LANG=zh_CN.UTF-8`，Chrome **renderer 进程** `--lang=zh-CN`（browser 进程是 `--lang=de-DE`）
- 探测成本：**1 行** `new Date().toLocaleDateString(undefined,{month:'long'})`
- 后果：6 台"不同国家机器"瞬间归为中国机器（最强关联信号）

**P0-2　CSS `@media` 泄漏真实分辨率**
- 影响：所有 `screen.width ≠ 1920` 的环境（win1 2560、win3 1600、mac2 3840）
- 证据：win3 `screen.width=1600`、`matchMedia('(device-width:1600px)')=true`，但 `@media (device-width:1920px)` **命中**，扫描 `cssScanDeviceWidths=[1920]`
- creepjs 直接印出：`screen query: 1920 x 1080` vs `...screen: 1600x900`
- 探测成本：**1 条 CSS**（无需 JS）
- 裸内核对照：自洽（1920=1920）

**P0-3　启动首文档泄漏真实 GPU**
- 影响：全部环境（首个 document 在扩展 patch 生效前）
- 证据：mac1 启动后**立即**读（12:25:40）→ `ANGLE (Apple, ANGLE Metal Renderer: Apple M4…)`；等注入落定后（12:25:55）→ `Apple M3`（= 声明值）
- 日志佐证：`[inject] 首个 document 未注入（session=66F36F4E），已 reload 一次让补丁生效`
- **同一现象在 win3 复现**：12:17:31 读到 `RTX 3060 / 1920x1080`，12:18:00 后变 `Intel UHD 630 / 1600x900`（声明值）
- 探测成本：**1 行**（只要在页面 load 的极早期读 WebGL）
- 后果：**真实宿主硬件直接暴露**。这是最严重的一条——不是"撒谎被抓"，是"真话被说出"。

**P0-4　Windows 字体列表缺必备项 + 混入 macOS 字体**
- 影响：win1/win2/win3
- 缺失：`Segoe UI`（系统 UI 字体，真实 Windows 必有）、`Tahoma`、`Verdana`、`Calibri`
- 混入：`Helvetica`（macOS）
- mac1 反向异常：报 **221 fonts**，且混有 `Tahoma/Webdings/Symbol`
- 探测成本：字体枚举（常见反指纹手段，成本低）

### P1

**P1-1　pixelscan 仍 `inconsistent`**（裸内核同为 inconsistent → 非注入引起，但未修）
**P1-2　mac2 品牌三重冲突**：`OPR/118` + `brands=["Chromium"/150]` + `vendor=Google Inc.`
**P1-3　EFF 18.37 bits / 唯一**（环境固有，但多账号场景是负分）

### P2

**P2-1　`963 colors` 三环境同桶**（win1/win3/mac1）
**P2-2　`deviceMemory` 6/6 全 8**、`hardwareConcurrency` 12 占 4/6 —— 分布过窄
**P2-3　creepjs 把 UHD 630 压成 `600s`**（降低 GPU 分区辨识度）
**P2-4　`like headless` 稳定 38%**（6 项内核固有命中，未处理）

---

## ⑨ 原始数据

### 目录
- `logs/realworld2/` —— 115 个文件（JSON 原始读数 + 启动日志 + 请求头）
- `app/shots-real2/` —— 15 张 PNG 原图 + 16 张 960px 小 JPG

### 关键文件索引

| 内容 | 文件 |
|---|---|
| creepjs 内部 lies（伪装 win3） | `logs/realworld2/win3-creepfinal.json` |
| creepjs 内部 lies（伪装 win2） | `logs/realworld2/win2-creepfinal.json` |
| creepjs 内部 lies（裸内核） | `logs/realworld2/bare-creepsec2.json` |
| creepjs 分区明细（GPU/exts） | `logs/realworld2/win3-creepsec.json` |
| creepjs stealth 5 项（点了 modal） | `logs/realworld2/win3-blockmodal.json` |
| creepjs like-headless 17 项 | `logs/realworld2/win3-blockmodal.json` |
| canvas 6 环境签名 | `logs/realworld2/c-win{1,2,3}.json`, `c-mac{1,2}.json`, `c-lin1.json` |
| canvas 裸内核 | `logs/realworld2/bare-blcanvas.json` |
| WebGL 参数 | `logs/realworld2/{win2,win3,lin1}-webgl.json` |
| WebRTC | `logs/realworld2/win2-webrtc.json` |
| 字体（browserleaks） | `logs/realworld2/win2-fonts.json`, `mac1-blfonts.json` |
| 字体（逐字体复核） | `logs/realworld2/{win2,win3,mac1}-fontprecise.json` |
| pixelscan 注入环境 | `logs/realworld2/win2-px-stab.json` |
| pixelscan 裸内核 | `logs/realworld2/bare-px-stab.json` |
| sannysoft | `logs/realworld2/{win2,win3,lin1,bare}-sanny.json` |
| EFF | `logs/realworld2/win2-eff.json` |
| **CSS 泄漏（win3）** | `logs/realworld2/win3-cssmq.json` |
| **CSS 泄漏（裸内核对照）** | `logs/realworld2/bare-cssmq.json` |
| **首文档 GPU 泄漏（mac1）** | `logs/realworld2/mac1-firstdoc.json` |
| **首文档 GPU 泄漏（win3）** | `logs/realworld2/win3-consistency.json`（12:17:31）vs `win3-consistency2.json`（12:18:00） |
| Intl 泄漏（3 环境） | `logs/realworld2/{win1,win2,win3}-intl.json` |
| Worker 跟随 | `logs/realworld2/win1-worker.json` |
| iframe 一致性 | `logs/realworld2/win1-iframe.json` |
| 请求头（真实） | `logs/realworld2/hdrsrv-win2/req-001-probe.json` |
| mac2 品牌冲突 | `logs/realworld2/mac2-uadata.json` |

### 原始证据摘录

**creepjs 内部 lies（win3，`window.Creep`）**
```json
{"canvas2d": false, "canvasWebgl": false, "css": "no-lied-field",
 "cssMedia": "no-lied-field", "fonts": "no-lied-field", "media": "no-lied-field",
 "navigator": "no-lied-field", "offlineAudioContext": false, "timezone": false,
 "workerScope": "no-lied-field"}
```

**creepjs stealth（win3，点开 modal）**
```
hasIframeProxy: false
hasHighChromeIndex: false
hasBadChromeRuntime: false
hasToStringProxy: false
hasBadWebGL: false
```

**creepjs headless（win3）**
```
webDriverIsOn: false
hasHeadlessUA: false
hasHeadlessWorkerUA: false
```

**CSS 泄漏（win3）**
```json
{"cssScanDeviceWidths":[1920],
 "device_width_1920":{"matches":true,"width":"42px"},
 "device_width_1600_equiv":{"matches":false},
 "device_height_1080":{"matches":true},
 "screen":{"w":1600,"h":900,"dpr":1},
 "matchMedia('(device-width: 1600px)'])": true}
```

**首文档 GPU 泄漏（mac1）**
```
12:25:40  renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)"   ← 首文档，真实宿主
12:25:55  renderer: "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)"   ← 注入落定，声明值
```

**Intl 泄漏（win3，de-DE 环境）**
```json
{"resolvedLocale": "de-DE", "dateLong": "七月 星期三",
 "relDefault": "1年后", "collatorDefault": "zh-CN", "navLang": "de-DE"}
```

**browserleaks javascript 页自带的 Intl 面板（win2）**
```
DateTimeFormat  2026年12月4日星期五 北美太平洋标准时间下午8:15:29
locale          en-US
timeZone        America/Los_Angeles
```

**mac2 品牌三重冲突**
```json
{"ua": "...Chrome/150.0.0.0 Safari/537.36 OPR/118.0.0.0",
 "vendor": "Google Inc.",
 "brands": ["Not;A=Brand/8", "Chromium/150"],
 "fullVersionList": [{"brand":"Chromium","version":"150.0.7871.187"}]}
```

**pixelscan 对照**
```
win2 (注入):   "Your Browser Fingerprint is inconsistent"   masking=null  spoofed=null
bare (裸内核):  "Your Browser Fingerprint is inconsistent"   masking=["Masking detected"]  spoofed=["Timezone spoofed"]
```

---

## ⑩ 方法与限制

- **二进制已重建**：`internal/inject/inject.go`（11:55）新于 `bin/whorl`（11:44），已 `go build -trimpath` 重建于 **12:01:13**。全部测试基于新二进制。
- **自写抓取工具**：`work/realworld2/probe/nxprobe2`（Go，gorilla/websocket，不 import 被测项目）。支持 `nav / eval / stab / text / shot / hdr / hdrsrv`。
- **creepjs 指标口径**：该版本无页面级 `lies/trust/bot` 元素（已三重验证），故改取 `window.Creep` 内部对象——这正是上次 392 lies 的数据源，口径可比。
- **稳定性处理**：关键读数（creepjs / pixelscan / EFF）用「连续 3 次相同」轮询收敛；canvas 每环境 2–3 次独立读取验证稳定。
- **首文档泄漏的判定**：mac1 的「立即读 vs 落定读」用同一实例、同一工具、间隔 15s，变量唯一，可归因于注入时序。
- **并发**：同时最多 2 个 chromium（win2+lin1 / win3 单独），全部 `nice -n 15`。
- **收尾**：已 `whorl close` 全部环境；裸内核与 Xvfb 见下。

**未覆盖/限制**
- `screen` ↔ CSS 的真实泄漏只在 win3/win1/裸内核上直接验证；mac1/mac2 未单独跑 `cssmq2`，但机理相同（注入层未接管 CSSOM），结论可外推。
- `trust score` / `bot 分` 因站点版本无此元素，**无法给出数值**（上次有值是因为抓到的是旧版/内部 JSON）。
- EFF 只跑了 win2 一个环境；其 bits 主要由 Accept headers 决定，环境间差异有限。
- `like headless` 6 项命中未逐项验证是否为内核固有（仅与裸内核 44% 同量级推断）。
