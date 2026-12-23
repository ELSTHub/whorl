# REALWORLD-TEST —— 第三方真实检测站体检报告

> 被测：`<repo-root>/app/core/bin/whorl` + `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
> 做法：**不用项目自带探针**，全部用公开第三方指纹检测站，通过 CDP 抓取页面判定结果（不是截图目测）。
> 数据目录：`data-real`（与项目 `data/` 完全隔离）。抓取原始文件：`logs/realworld/`（89 个 JSON）。截图：`app/shots-real/`。
> 测试时间：2026-12-05 07:54 – 09:06（Asia/Shanghai）。出口 IP `134.195.101.193`（AS46997，US / San Jose，`America/Los_Angeles`）。
> 被测环境：6 个（`win2/win1/mac/lin/tok/fr`）+ 1 个 IP 对齐环境（`ipmatch`）；对照 4 组（裸内核 headful / 裸内核 headless / 裸内核+中性 flag / 同 flag 去扩展）。

---

## ① 可达性（curl `-w '%{http_code} %{time_total}s'`，2026-12-05 07:55）

| 站点 | HTTP | 耗时 | 用于本轮 |
|---|---|---|---|
| https://abrahamjuliot.github.io/creepjs/ | 200 | 0.71s | ✅ 主判定（分数/lies/headless） |
| https://browserleaks.com/canvas | 200 | 0.63s | ✅ |
| https://browserleaks.com/webgl | 200 | 0.60s | ✅ |
| https://browserleaks.com/webrtc | 200 | 0.60s | ✅ |
| https://pixelscan.net/ | 200 | 0.88s | ✅（`/fingerprint-check`） |
| https://bot.sannysoft.com/ | 200 | 0.53s | ✅ |
| https://arh.antoinevastel.com/bots/areyouheadless | **502** | 0.90s | ❌ 站点侧 502；根路径 `/` 200，`/bots/areyouheadless` 复测 3 次均 502 |
| https://fingerprintjs.github.io/fingerprintjs/ | 200 | 0.68s | ✅ |
| https://coveryourtracks.eff.org/ | 200 | 0.60s | ✅（真实测评在 `firstpartysimulator.org`，需点「TEST YOUR BROWSER」） |
| https://browserleaks.com/javascript | 200 | 0.60s | ✅（抓真实请求头） |
| https://browserleaks.com/fonts | 200 | – | ✅（附加） |

可达 **9/10**（`areyouheadless` 全轮不可用，不是本机网络问题：同域根路径 200，同 host 其它路径正常）。

---

## ② 各检测站原始结果（伪装环境 win2，headful + xvfb :99）

### creepjs（最关键）
`https://abrahamjuliot.github.io/creepjs/`，headful，等待 45s（等 `Fingerprinting complete` + `197 API properties analyzed`）。

| 指标 | 裸内核 headful | **伪装 win2** | 裸内核 headless |
|---|---|---|---|
| `like headless` | 44% | **38%** | 50% |
| `headless` | 0% | **33%** | 0% |
| `stealth` | 0% | **40%** | 0% |
| `lies` 总数 | **0** | **392**（199 个 API 分组） | 0 |
| `webDriverIsOn` | false | **true** | false |
| FP ID | – | `1b4a7ea4…e3fab` | – |

**这是全轮最硬的证据：伪装把 lies 从 0 推到 392。** lie 分组 TOP：

| API | lie 条数 | 关键 lie 文本 |
|---|---|---|
| `Element.getClientRects` | 13 | `failed toString` / `failed descriptor` / `failed math calculation` / `equal elements mismatch` / `unknown ghost dimensions` |
| `Date.getTimezoneOffset` | 12 | `failed toString` / `failed "prototype" in function` / `failed at instanceof check error` |
| `OffscreenCanvas.convertToBlob` | 12 | `failed call interface error` / `failed apply interface error` / `failed new instance error` |
| `Permissions.query` | 12 | 同上（wrapper 不可调用） |
| `CanvasRenderingContext2D.getImageData` | 10 | 含 **`pixel data modified`** —— 直接判定「像素被改」 |

计数分布：`failed toString` ×181、`failed class extends error` ×22、`failed descriptor` ×22、`failed own property` ×22、`failed at instanceof check error` ×22、**`pixel data modified` ×1**、`audio is fake` ×1、`metric noise detected` ×1、`failed math calculation` ×1。

creepjs 自己给的分区判定（DOM 原文）：
- `Screen` 分区：`lied: true`（屏幕尺寸被判撒谎）
- `Canvas 2d`：`lied: true`，`rendering: 16% rgba noise`
- `WebGL`：`lied: 9`，`parameterOrExtensionLie: 9`
- `Fonts`：`lied: 1`
- `Audio`：`lied: true`
- `Timezone`：`lied: 12`（`offset` 与 `offsetComputed` 都是 300，自洽，但整组 API 被打了 12 条 toString/descriptor lie）
- `Headless`：`chromium: true`、`webDriverIsOn: true`；`likeHeadless` 命中 6 项（`hasKnownBgColor`,`prefersLightColor`,`noWebShare`,`noContentIndex`,`noContactsManager`,`noDownlinkMax`）

### browserleaks canvas
| 环境 | Signature | File Size | Colors |
|---|---|---|---|
| 裸内核 headful | `F73CB0E4E16500C045AA0484D1600BEA` | 6698 | 946 |
| **6 个伪装环境（全部）** | **`6603F3392C7F5ECEFC1BEFB2BAE4A62A`** | 6623 | 948 |

**6 个环境的 BL canvas 签名完全相同**，并与裸内核不同 —— 见 §③。承载站点 `Uniqueness: 99.99% (4 of 258037 user agents)`。

### browserleaks webgl
- 伪装环境：`Unmasked Vendor = Google Inc. (AMD)`，`Unmasked Renderer = ANGLE (AMD, AMD Radeon RX 6600 Direct3D11 vs_5_0 ps_5_0, D3D11)`，参数表完整可读，无 `!` 警告标记下的异常。
- 裸内核：`Google Inc. (Google)` / `ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)`。
- 宿主真实 GPU：`Intel Corporation CometLake-S GT2 [UHD Graphics 630]`（`lspci`）。**没有任何一个环境报出宿主真实 GPU**（伪装方向上是对的），但见 §④ 参数级矛盾。

### browserleaks webrtc
| | 伪装 win2（home） | 伪装 win2（IPMATCH 环境） | 裸内核 |
|---|---|---|---|
| WebRTC Leak Test | **No Leak** | No Leak | **No Leak** |
| Local IP | `-` | `-` | `-` |
| Public IP | `-` | `-` | `-` |
| 页面 Remote IP | 134.195.101.193 + IPv6 | 同 | 同 |

自建 ICE 探针（`battery.js`）：伪装环境 `candidates: []`、`ips: []`、`mdnsOnly` 不适用。裸内核同样为空。**WebRTC 未泄漏真实内网 IP，这一项是真过关**（双栈公网 IP 属正常回显，不是泄漏）。

### pixelscan（`/fingerprint-check`）
| 环境 | 结论 | 明细 |
|---|---|---|
| **伪装 win2（America/New_York，出口 US/LA）** | **`Your Browser Fingerprint is inconsistent`** | `Timezone spoofed`（Location）、`Proxy detected`（Proxy）、**`Masking detected`（Fingerprint）**、`No automated behavior detected`（Bot check） |
| 伪装 fr（Europe/Paris） | `inconsistent` | 同上四项 |
| **伪装 IPMATCH（America/Los_Angeles，按出口 IP 建）** | **仍然 `inconsistent`** | `Timezone spoofed` 消失（Location 显示 `United States / Syracuse (Eastside)`），但 **`Proxy detected` + `Masking detected` 仍在** |
| 裸内核 headless | `inconsistent` | `Timezone spoofed` + `Proxy detected` + `Masking detected`，Browser 标 `Chrome 150.0.0.0 on Linux (Incognito Window)` |

**关键结论：把时区对齐到出口 IP 也救不回来。`Masking detected` 是独立于地理位置被判出来的**，指向 canvas/WebGL/属性篡改本身。

### sannysoft（`bot.sannysoft.com`，按 `<td class="passed|failed|warn">` 判定）
| 环境 | passed | failed | warn |
|---|---|---|---|
| 裸内核 + 中性 flag（headful） | **31** | 0 | 0 |
| **伪装 win2（headful）** | 30 | 0 | **1（`TRANSPARENT_PIXEL`）** |
| 伪装 win2（headless） | 30 | 0 | 1（同上） |
| 裸内核无 `--ignore-gpu-blocklist`（headful） | 29 | 2（WebGL Vendor/Renderer「Canvas has no webgl context」） | 0 |

逐条（伪装 win2）：`User Agent` passed、`WebDriver (New)` passed、`WebDriver Advanced` passed、`Chrome (New)` passed、`Permissions` passed、`Plugins Length` passed(5)、`Plugins is of type PluginArray` passed、`Languages` passed、`WebGL Vendor` passed、`WebGL Renderer` passed、`PHANTOM_*` 全 ok、`HEADCHR_*` 全 ok、`CHR_MEMORY` ok、`SEQUENTUM` ok、`VIDEO_CODECS` ok。

**唯一 warn —— `TRANSPARENT_PIXEL`：**
```
裸内核 : {"0":0,"1":0,"2":0,"3":0}   → passed
伪装   : {"0":0,"1":1,"2":1,"3":0}   → warn
```
`clearRect` 后的透明像素 `getImageData(0,0,1,1)` 在伪装环境读到 `[0,1,1,0]`。这是 canvas 噪声补丁把 alpha=0 的像素也加了偏移造成的（补丁只跳过 alpha 通道，RGB 仍被改）。**sannysoft 这一条等于当面指出「你的 canvas 被改过」**。

### areyouheadless
站点 502（三次），无结果。同等能力由 creepjs `headless`/`stealth` 分区 + sannysoft `WebDriver` 行覆盖。

### fingerprintjs（`fingerprintjs.github.io`）
| 环境 | visitorId | confidence |
|---|---|---|
| win2 | `deb15c8a2077e4b20eb8dbea18ba7ce5` | 0.6（Pro 声称 0.996） |
| win1 | `9c456b941826e2ab8f2af3344c60f2ab` | 0.6 |
| mac | `a534ab3e77a8beb4575b4b72d431071a` | 0.6 |
| lin | `7738f1638908ba30b23cba5b1d30d0d8` | 0.6 |
| tok | `beeaedcf0e4a2b0d5bf9a9ff1a4d0e6f` | 0.6 |
| fr | `bf059cc47e5f3f5d5f2a4a2e7e4b40c1` | 0.6 |
| 裸内核 | `4136267d0e438c3e659d4d02b0106d8f` | 0.6 |

6/6 互不相同。但 fpjs 报「只有 1 个字体组件命中：`Marlett`」—— 与 canvas 补丁无关的独立信号，见 §④。

### coveryourtracks（EFF）
点 `TEST YOUR BROWSER` → 跳 `firstpartysimulator.org` → 回落 `coveryourtracks.eff.org/results`：

| | 裸内核 | 伪装 win2 | 伪装 fr |
|---|---|---|---|
| Blocking tracking ads? | Partial protection | Partial protection | Partial protection |
| Blocking invisible trackers? | Partial protection | Partial protection | Partial protection |
| **Protecting you from fingerprinting?** | **Your browser has a unique fingerprint** | **Your browser has a unique fingerprint** | 同 |
| bits of identifying info | 18.42 | 18.42 | 18.42 |
| 唯一性 | unique / 350,951 | unique / 350,920 | unique / 351,038 |
| canvas_hash_v2 | – | `2ac74406d42a775eb0ea529c1e442ee0` | `0710bc34…` |
| webgl_hash_v2 | – | `4f19e7978cdfa12e4a6ecc7db6074af9` | `17cc8b21…` |

单项熵（伪装 win2）：`SCREEN SIZE 1366x768x24` = 5.49 bits（1/45.09）；`DEVICE MEMORY 8` = 2.73 bits（1/6.62）；`HARDWARE CONCURRENCY 4` = 2.03 bits（1/4.09）；`PLATFORM Win32` = 1.51 bits；`TOUCH SUPPORT` = 1.02 bits。**屏幕一项就贡献 5.49 bits**（1366×768 是 2026 年的强特征值）。

---

## ③ 6 环境抗关联矩阵

环境定义（均 headful + xvfb，独立 profile、独立 seed）：

| tag | OS | 屏幕 | 时区 | 语言 | hc/mem | GPU renderer |
|---|---|---|---|---|---|---|
| win2 | windows | 1366x768 | America/New_York | en-US | 4/8 | AMD RX 6600 |
| win1 | windows | 1600x900 | Europe/Berlin | de-DE | 4/8 | AMD RX 6600 |
| mac | macos | 3840x2160 @1.5 | Asia/Shanghai | zh-CN | 8/8 | Apple M3 (Metal) |
| lin | linux | 1920x1080 | America/New_York | en-US | 32/8 | Intel UHD 630 (Mesa) |
| tok | windows | 1440x900 | Asia/Tokyo | ja-JP | 8/8 | NVIDIA RTX 4060 |
| fr | windows | 1920x1080 | Europe/Paris | fr-FR | 8/8 | NVIDIA GTX 1660 SUPER |

### 互异性断言

| 字段 | 结果 | 判定 |
|---|---|---|
| `canvas`（JS FNV，自绘 300×150） | **6/6 互异** `c47547b6 / c8de87c9 / a6e546b3 / a5888eff / e815fab1 / cee1ff4f` | ✅ 通过 |
| `visitorId`（fingerprintjs） | **6/6 互异** | ✅ 通过 |
| `fpjs canvas geometry`（站点内部画布，MD5） | **6/6 互异** | ✅ 通过 |
| **`browserleaks canvas Signature`** | **6/6 完全相同** = `6603F3392C7F5ECEFC1BEFB2BAE4A62A` | ❌ **致命** |
| `WebGL 完整参数集`（19 项 hash） | **3/6 完全相同**（win2=win1=fr 全 `c4b9c21bc5`） | ❌ **致命** |
| `fonts` 探测命中数 | lin=fr=7，其余 14/3/2/19 | ❌ 部分 |
| `audio sum` | 6/6 互异 | ✅ |
| `screen` | lin=fr=`1920x1080` | ⚠️ 2/6 撞 |
| `avail` | 6/6 互异 | ✅ |
| `innerWidth×innerHeight` | win1=lin=tok=fr=`1280x623`（4/6 撞） | ❌ |
| `outerWidth×outerHeight` | win1=lin=tok=fr=`1280x800`（4/6 撞） | ❌ |
| `dpr` | 5/6 = `1` | ⚠️ |
| `platform` | 4/6 = `Win32`（设计如此） | 可接受 |
| `tz` | win2=lin=`America/New_York` | ⚠️ |
| `accept-language` 头 | win2=lin=`en-US,en;q=0.9` | ⚠️ |
| `sec-ch-ua-platform` | 4/6 = `"Windows"` | 可接受 |
| `sec-ch-ua` | **6/6 完全相同** `"Not;A=Brand";v="8", "Chromium";v="150", "Google Chrome";v="150"` | ⚠️（同版本 Chrome 本应如此，不算硬伤） |

### 结论
**「5 台不同机器」的假象不成立。** JS 可读的那一层（canvas 像素、visitorId）确实互异；但**站点拿到的实际签名层是同一个值**。browserleaks 的 canvas 指纹由它自己 `sandbox="allow-same-origin"` 的 iframe 内绘制 —— 那个文档里**注入没生效**，读到的全是宿主真实渲染（下方 §④ 有实证）。所以 6 个环境在 BL 眼里是**同一台机器**。

---

## ④ 一致性矛盾清单（按严重度）

| # | 矛盾项 | 证据 | 严重度 |
|---|---|---|---|
| **1** | **注入完全逃逸：`sandbox="allow-same-origin"` iframe 里没有注入，且 `screen` 读回宿主真实 1920×1080** | 同一次页面（win2，顶层 `screen=1366×768`）内新建 `<iframe sandbox="allow-same-origin">`：`getOwnPropertyNames(frameWin)` 里注入标记 `_nx*` 数量 = **0**；`CanvasRenderingContext2D.getImageData` = **native（未被包）**；而 `frameWin.screen.width/height` = **1920×1080**（宿主真实值），顶层 = 1366×768。**同一个页面里两个 screen 值** | 🔴 致命 |
| **2** | **6 环境 BL canvas 签名完全相同** | 见 §③，`6603F339…` ×6 | 🔴 致命 |
| **3** | **属性 getter 名字被改坏（creepjs 392 lies 的主因）** | 原生 `get webdriver` / `get hardwareConcurrency` / `get width`；伪装后变成 `webdriver` / `hardwareConcurrency` / `width`。`Navigator.prototype` 54 个 getter 中 **11 个** 名字错，`Screen.prototype` 11 个中 **6 个** 错。裸内核 0 个 | 🔴 致命 |
| **4** | **透明像素被污染** | `clearRect` 后 `getImageData(0,0,1,1)` = `[0,1,1,0]`（裸内核 `[0,0,0,0]`）；sannysoft 直接 warn；creepjs 报 `pixel data modified` | 🔴 致命 |
| **5** | **`Permissions.query` / `OffscreenCanvas.convertToBlob` 被包成不可调用** | 页面抛 `Uncaught TypeError: Failed to execute 'convertToBlob' on 'OffscreenCanvas': Illegal invocation` ×4、`Failed to execute 'query' on 'Permissions': Illegal invocation` ×1。裸内核页面错误数为 **0** | 🔴 致命 |
| **6** | **CSS 媒体查询与 `screen` 打架** | win2：`screen.width=1366`，但 `matchMedia('(device-width: 1920px)')` = **true**、`(device-width: 1366px)` = **false**、`(min-device-width: 1366px)` = **true**、`(max-device-width: 1400px)` = **false**。裸内核：`screen=1920` 且 `(device-width: 1920px)`=true，自洽 | 🔴 致命 |
| **7** | **微任务时序错乱：`about:blank`/`data:` 首帧读到未注入值** | `data:text/html` 页 `screen=1920x1080`、GPU=`NVIDIA RTX 5060 Ti`（宿主真卡）；`https://example.com` 才变成 `1366x768` / `AMD RX 6600`。`about:blank` 同样读宿主值 | 🔴 致命 |
| **8** | WebGL 参数集与 GPU 型号不匹配 | 报 `AMD Radeon RX 6600`，但 `MAX_FRAGMENT_UNIFORM_VECTORS=1024`（该卡真实为 4096）、`MAX_VIEWPORT_DIMS=[32767,32767]`（该卡 16384）、`MAX_VERTEX_UNIFORM_VECTORS=4095`（该卡 4096，此处 4095 明显是抄别的卡）。裸内核 SwiftShader 反而是 `4096/8192/31/64` | 🟠 高 |
| **9** | WebGL 参数集跨环境撞车 | win2=win1=fr 的 19 项参数 hash 全等 `c4b9c21bc5`，而三台「机器」报的是三种不同 GPU（AMD 6600 / AMD 6600 / NVIDIA 1660S） | 🟠 高 |
| **10** | `screen` 与 `avail` 的任务栏差值不真实 | win2 `768→728`（40px 任务栏，Win10 实际 40px 合理）；但 mac `2160→2135`（25px）与 macOS 菜单栏实际 25px 巧合；lin `1080→1053`（27px）。凑得过去，但 6 环境里 4 个 `innerWidth=1280` 全同 | 🟡 中 |
| **11** | 语言与时区跨层一致，但 Intl 只在主世界被改 | creepjs `Intl` 分区 `lied:false`，但 Worker 的 `locale=zh-CN`（宿主）而 `language=en-US`（伪装）—— worker 里 locale 没跟上 | 🟠 高 |
| **12** | `deviceMemory` 全 6 环境 = 8 | `navigator.deviceMemory` 6/6 相同；EFF 该单项 2.73 bits | 🟡 中 |
| **13** | 字体集合里混入宿主 Linux 字体 | win2 命中 `Liberation Sans`、`Roboto`；tok 命中 `Noto Sans CJK SC`、`DejaVu Sans`；fr 命中 `Noto Sans CJK SC`、`Liberation Sans`、`PingFang SC`、`Hiragino Sans`（mac 字体出现在 Windows 环境）。真 Windows 不会有 `Liberation/DejaVu` | 🟠 高 |
| **14** | `navigator.plugins` 里出现 `Microsoft Edge PDF Viewer` | 6 环境全有 5 个 PDF 插件（含 Edge 的），裸内核也是 5 个。Edge 插件在纯 Chrome 上属可疑但非硬伤 | 🟡 中 |
| **15** | `--enable-automation` 与「无自动化行为」并存 | pixelscan 报 `No automated behavior detected` 同时报 `Masking detected`；但内核带 `--enable-automation`，且 `chrome` 对象暴露 `loadTimes`/`csi`（headless 特征面） | 🟡 中 |
| **16** | 同 flag 不同写法：`--fingerprint-platform-version` 与 UA 不符 | `fingerprint-platform-version=15.0.0`（Win11）但 UA 是 `Windows NT 10.0`；UA-CH `platformVersion=15.0.0` + `Windows 10 (2004|20H2|21H1)` 并存，creepjs 未标 lie 但属可疑组合 | 🟡 中 |
| **17** | `screen` 分区被 creepjs 标 `lied: true` | 屏幕值本身自洽（1366/768/728/24），但 `Screen.prototype` getter 名被改 → 整组判撒谎 | 🟠 高（并入 #3） |
| **18** | CLI `fingerprint` 打印值与实际运行不符 | `whorl fingerprint win_70bde3_0006` 打印 `America/New_York / en-US`，但 `whorl list` 与运行态都是 `Europe/Paris / fr-FR`；`win_f83ae0_0005` 打印 `Asia/Seoul / ko-KR`，实际 `Asia/Tokyo / ja-JP`。6 个环境里 **2 个** 打印错 | 🟠 高（污染自证链） |

---

## ⑤ headless vs headful

| 项 | headless（`--headless=new`） | headful（xvfb :99） |
|---|---|---|
| creepjs `like headless` | **38%** | **38%** |
| creepjs `headless` | **33%** | **33%** |
| creepjs `stealth` | **40%** | **40%** |
| creepjs `lies` | **392** | **392** |
| creepjs `webDriverIsOn` | true | true |
| sannysoft passed/failed/warn | 30 / 0 / 1 | 30 / 0 / 1 |
| BL canvas Signature | `6603F339…` | `6603F339…` |
| WebGL Renderer | AMD RX 6600 | AMD RX 6600 |
| 窗口几何 | `1064×487 / 1064×664` | `1064×487 / 1064×664` |

**headless 与 headful 的第三方判定完全一致。** 这说明：①注入层把 headless 特征遮得还算到位（裸内核 headless 的 `like headless` 是 50%，伪装后 38%）；②但**遮住的代价是所有环境都带上同一组伪造特征，反而暴露**。所以「生产必须 headful」这个建议在本项目上有依据但**不是主要矛盾** —— 主要矛盾是 §④ 那 7 条。

对照：裸内核 headless `like headless=50%` vs headful `44%`，差 6 个百分点（主要来自 `hasSwiftShader` + `noTaskbar`）。

---

## ⑥ 裸 vs 伪装的改善量化

| 检测项 | 裸内核（中性 flag） | 伪装 win2 | 改善 |
|---|---|---|---|
| UA 平台 | `X11; Linux x86_64` | `Windows NT 10.0; Win64; x64` | ✅ 达成伪装目标 |
| `navigator.platform` | `Linux x86_64` | `Win32` | ✅ |
| UA-CH platform | `"Linux"` | `"Windows"` | ✅ |
| 时区 | `Asia/Shanghai` | `America/New_York` | ✅ |
| 语言/头 | `zh-CN,zh` | `en-US,en` / `en-US,en;q=0.9` | ✅ |
| 屏幕 | `1920x1080`（真实） | `1366x768` | ✅ |
| GPU 串 | SwiftShader（软渲染，一眼假） | AMD RX 6600（真卡型号） | ✅ 观感改善 |
| sannysoft passed | 31 | 30 | ⚠️ **-1**（新增 `TRANSPARENT_PIXEL` warn） |
| creepjs `lies` | **0** | **392** | ❌ **从 0 恶化到 392** |
| creepjs `headless` 分 | 0% | **33%** | ❌ 恶化 |
| creepjs `stealth` 分 | 0% | **40%** | ❌ 恶化 |
| pixelscan | `inconsistent`（3 项） | `inconsistent`（3 项：Timezone spoofed / Proxy detected / **Masking detected**） | ➖ 同样不合格 |
| EFF 唯一性 | unique, 18.42 bits | unique, 18.42 bits | ➖ 无改善（bits 完全相同） |
| BL canvas 签名 | `F73CB0E4…` | `6603F339…`（6 环境同值） | ❌ 从「一个真实值」变成「一个共享的假值」 |
| WebRTC 泄漏 | No Leak | No Leak | ➖ 两者都干净 |

**量化结论：表面字段（UA/platform/tz/lang/screen/GPU 串）100% 达成伪装；但反检测评分全线恶化 —— lies 0→392、headless 0%→33%、stealth 0%→40%，sannysoft 由 31 全过降到 30 过 1 warn。像素扫描站从「真实的唯一」变成「伪造的唯一且被标记 Masking」。**

---

## ⑦ 结论：这套指纹在真实检测站面前的实际水平

**一句话：字段级伪装做到了，反检测级伪装是负收益。**

分开说：

1. **「看起来像 Windows」这件事做到了。** UA / platform / UA-CH / 时区 / 语言 / 屏幕 / GPU 串六层全部自洽，HTTP 头（`accept-language`、`sec-ch-ua-platform`）与 JS 读值一致。这是真本事，不是自证 —— 第三方站点读到的确实是 Windows 值。

2. **「不被识别为伪造」这件事失败得很彻底。** creepjs 一家就抓出 **392 条 lies、199 个被篡改的 API**，并把 headless 置信度从裸机的 **0% 抬到 33%**、stealth 从 0% 抬到 **40%**。pixelscan 直接给 `Masking detected`。sannysoft 用一条 `TRANSPARENT_PIXEL` 就点出 canvas 被动过。**这三家互不通气，结论一致。**

3. **最要命的是「越伪装越可关联」。** 6 个环境本该是 6 台机器，但 browserleaks canvas 签名 **6/6 完全相同**，WebGL 参数集 **3/6 完全相同**。机制已定位并实证：站点（BrowserLeaks）在 `<iframe sandbox="allow-same-origin">` 里绘制 canvas —— 该帧内注入标记 `_nx*` 数量为 **0**、`getImageData` 是 **native**、`screen` 读回 **宿主真实 1920×1080**（顶层是 1366×768）。也就是说注入只覆盖了顶层文档与部分子帧，**sandbox 帧是裸的**；6 个环境共享同一宿主 + 同一内核 → 该帧输出必然同值。**这不是调参能修的，是注入覆盖面问题。**

4. **headless 不是主要矛盾。** headless 与 headful 的第三方评分**逐项相同**（38/33/40、392 lies、30/0/1）。想靠「生产必须 headful」解决检测问题，方向错了 —— 该修的是 §④ 的 #1–#7。

5. **对商业指纹浏览器的核心价值（多环境抗关联）当前不成立。** JS 层 6/6 互异是真的，但站点实际取到的那一路是同一个值。对手只要用 BL canvas 那一招（sandbox iframe 内绘制）就能把 6 个环境串成一串。

6. **诚实的水平定位：** 这套东西现在的实际水平是「**字段级换皮完成度 90%，反检测完成度约 30%**」。能骗过只看 UA/时区/语言的粗糙风控；骗不过任何一家认真做 canvas/属性完整性校验的站点（creepjs / pixelscan / sannysoft 三家全部识破）。

---

## ⑧ 必须修的问题（按优先级）

### P0 —— 不修则整套价值不成立

1. **注入必须覆盖 `sandbox` iframe（含 `allow-same-origin` 无脚本帧）**
   现状：`match_about_blank` / `match_origin_as_fallback` 已开，但 `sandbox="allow-same-origin"` 的 `about:blank` 子帧里注入标记数为 **0**，`getImageData` 是 native，`screen` 读回宿主 1920×1080。
   验证命令：`work/realworld/rw/` 下的 sandbox 探针 → `markerCount` 必须 > 0、`getImageDataNative` 必须为 `false`、`screenInFrame` 必须等于顶层 screen。
   影响：直接决定 §③ 的 6/6 撞车能否消除。

2. **修 `defValue` 的 getter 命名**
   现状：`Navigator.prototype` 11 个 getter 名字从 `get xxx` 退化成 `xxx`；`Screen.prototype` 6 个。
   做法：`Object.defineProperty` 时用 `{ get: function xxx() {} }` 具名函数，或显式设置 `get.name = 'get ' + key`（`name` 可配置）。
   验证：`badGetterNames.length === 0`（当前 17）。

3. **修 canvas 噪声的透明像素处理**
   现状：`alpha === 0` 的像素 RGB 仍被加偏移 → `[0,1,1,0]`。
   做法：`if (d[i+3] === 0) continue;` 跳过全透明像素（premultiply 语义下 RGB 无意义）。
   验证：`clearRect` 后 `getImageData(0,0,1,1)` 必须为 `[0,0,0,0]`。

4. **修被包成「不可调用」的 API**
   现状：`Permissions.query`、`OffscreenCanvas.convertToBlob` 抛 `Illegal invocation`（各 1 次/页）；creepjs 各记 12 条 lie。
   做法：包装函数用 `function query(...args) { return orig.apply(this, args); }` 且不改 `this` 绑定；不要用箭头函数/`bind` 破坏 `new`/`call` 语义。

5. **修 CSS 媒体查询与 `screen` 的一致性**
   现状：`screen.width=1366` 但 `(device-width: 1920px)` = true。
   做法：`matchMedia` 也要打补丁，按伪装屏幕值重写 `device-width`/`device-height`/`min-device-width` 等查询的求值。

### P1 —— 影响可信度

6. **消除 `about:blank` / `data:` 首帧未注入窗口**
   现状：`data:text/html` 页读到宿主 `1920x1080` + `RTX 5060 Ti`。
   做法：`document_start` 之前就位（`MAIN` world + `run_at: document_start` 已有，但对空白帧的 `about:blank` 需靠 `match_about_blank` + 首帧同步执行，不能依赖异步注入）。

7. **WebGL 参数集按 GPU 型号取真实值，而不是一套通用值**
   现状：报 RX 6600 却给 `MAX_FRAGMENT_UNIFORM_VECTORS=1024` / `MAX_VIEWPORT_DIMS=[32767,32767]`；且 3 个环境共享同一套参数 hash。
   做法：为每个 GPU 型号建参数表（`MAX_*` 全量），`getParameter` 按 `pname` 查表。

8. **字体集合要跟 OS 对齐，清除宿主字体**
   现状：Windows 环境出现 `Liberation Sans` / `DejaVu Sans` / `Noto Sans CJK SC` / `PingFang SC` / `Hiragino Sans`。
   做法：字体探测结果按 OS 白名单过滤（Windows 只留 Segoe/Calibri/Cambria/Consolas/Arial/Tahoma/Verdana/SimSun/SimHei/Malgun Gothic…），或真正装字体做度量。

9. **Worker 的 `Intl` / locale 要跟主世界一致**
   现状：`workerScope.locale = zh-CN`（宿主），主世界 `en-US`。

10. **`deviceMemory` 要能变化**
    现状：6/6 = 8。EFF 单项 2.73 bits，是白送的熵。

### P2 —— 工程卫生

11. **修 `whorl fingerprint` 打印值**
    现状：6 个环境里 2 个（`win_70bde3_0006` 打印 NY/en-US 实为 Paris/fr-FR；`win_f83ae0_0005` 打印 Seoul/ko-KR 实为 Tokyo/ja-JP）。
    根因：`printFingerprint` 用的是 `fpgen.FromWindow(w)` 的 seed 派生值，而 `w.Timezone`/`w.LanguageView` 为空时才回落到派生值 —— 实际入口字段有值却被忽略（`cmd/whorl/main.go:601` 直接打 `fp.Timezone` 而非 `ExpectedOf`）。
    **这条污染了整条自证链**（`verify` 也走同一套期望值），必须先修才能信任何「verify 全绿」。

12. **`TRANSPARENT_PIXEL` 之外，sannysoft 的 `Permissions` 行值是 `prompt`** —— 裸内核也是 `prompt`，不算问题，记录备查。

13. **`--enable-automation` 建议移除**：`chrome.loadTimes` / `chrome.csi` 仍在，是 headless 特征面；pixelscan 虽报「No automated behavior」，但该 flag 本身无收益。

---

## 附：原始产物索引

- 抓取 JSON：`logs/realworld/`（89 个）
  - creepjs：`cap-creep-final.json`（伪装 win2）、`cap-creep-base.json`（裸 headful）、`cap-creep-base-hl.json`（裸 headless）、`cap-creep-hl.json`（伪装 headless）
  - canvas 机制实证：`sb2-win2.json` / `sb2-base.json`（sandbox iframe native 判定）、`/tmp/blrecipe2.js` 输出（BL 签名复算 = `6603F339…`）
  - 6 环境矩阵：`matrix-full.json`、`sum-<tag>-{battery,canvas,fpjs,headers}.json`
  - 逐站：`forge-{sanny,canvas,webgl,webrtc,pixelscan,cover}.json`、`base-{sanny2,canvas,webgl,webrtc,pixelscan,cover,headers}.json`
- 截图（1440 宽 PNG）：`app/shots-real/`
  - `real-creepjs-win2.png`、`forge-{sanny,canvas,webgl,webrtc,pixelscan,cover}.png`、`forge-eff-results.png`、`base-sanny.png`、`px-*.png`、`fonts-*.png`
- 驱动与探针源码：`work/realworld/rw/`（`main.go` = rwprobe，`driver/main.go` = rwdriver，`battery.js` / `ex-*.js` = 抽取脚本）
- 环境日志：`logs/realworld/open-*.log`、`batch-*.log`、`kill` 记录

**清理状态**：所有测试用 chrome 已 kill（`pgrep chrome` 归零）；Xvfb `:99` 保留供复现；`data-real` 保留全部 7 个环境供复核。
