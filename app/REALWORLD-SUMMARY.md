# 真实检测站结果总览

> 一页纸回答一个问题：**这套东西到底行不行。**
> 数据来源：三次独立对抗式体检（执行者均**未参与修复**，各自独立数据目录、独立 CDP 抓取工具、均带裸核对照组）。
> 详细报告：[`REALWORLD-TEST.md`](REALWORLD-TEST.md)（第 1 次）· [`REALWORLD-TEST-2.md`](REALWORLD-TEST-2.md)（第 2 次）· [`REALWORLD-TEST-3.md`](REALWORLD-TEST-3.md)（第 3 次）· [`FINAL-CHECK.md`](FINAL-CHECK.md)（定稿终验）

---

## 一句话

**「不再被抓到在撒谎」这件事做到了，「看起来像一台真机器」这件事没做到。**
creepjs 0 lies、canvas 6 环境互异、headful 的 CSS 裸奔已堵、`Error.stack` 也干净了——但 pixelscan 仍判 `inconsistent`、EFF 仍唯一、字体与 UA-CH 两处仍是真机绝不会有的形状。**定位是「能过轻量到中量指纹脚本的隔离环境」，不是「能过专业反欺诈的伪装机器」。**

---

## 三次检测对比表

| 指标 | 第 1 次<br>12-05 上午 | 第 2 次<br>12-05 中午 | 第 3 次<br>12-05 下午 | 定稿终验<br>12-05 16:37 | 趋势 |
|---|---|---|---|---|---|
| **creepjs lies** | **392**（199 个 API 被篡改） | 0 | **0**（4 环境） | **0** | ✅ 从「当面撒谎」到「不撒谎」 |
| **canvas 互异数**<br>（browserleaks Signature） | **0/6**（6 环境同一个 `6603F339…`） | 6/6 | **6/6**（size/colors 也全不同） | **6/6**（含 3 个同分辨率环境） | ✅ 抗关联真实成立 |
| **sannysoft** | 30 pass / 0 fail / **1 warn**（`TRANSPARENT_PIXEL`） | 31 / 0 / 0 | **31 / 0 / 0** | **58 行全绿 0 fail 0 warn** | ✅ 全绿（但裸核也全绿，无区分力） |
| **pixelscan 总结论** | `Masking detected` + `inconsistent` | `inconsistent`（裸核同判） | **`inconsistent`** | — | ➖ 无改善，且不是注入引起的 |
| pixelscan `Masking detected` | **有**（裸核也有） | 无（裸核**有**） | **无**（裸核有） | — | ✅ 净收益 |
| pixelscan `Timezone spoofed` | — | 无 | **有**（4/4 全有） | — | ❌ 回退 |
| **headless 分**（creepjs） | 38% like / **33% headless** / **40% stealth** | 38% / **0%** / **0%** | 38% / **0%** / **0%** | 38%（裸核 44~50%） | ✅ 从「33% 像无头」到「0%」 |
| 注入痕迹 `Error.stack` | — | 未测 | **泄漏** `chrome-extension://…/inject.js`（一行 JS 判定） | **8/8 API × 4 轮 = 0 泄漏**，15 次异步面 0 命中 | ✅ 已堵 |
| headful CSS `@media` | — | 报真实分辨率 | headless 对 / **headful 仍报真实值** | **六档全对**（`xdpyinfo` 逐像素一致） | ✅ 已堵 |
| EFF 唯一性 | 18.42 bits | 18.37 bits | 18.37 bits | — | ➖ 恒唯一（裸核同样唯一） |
| ICU locale | 恒 `zh-CN`（宿主 `LANGUAGE` 压掉 `--lang`） | 恒 `zh-CN` | **de/ja/ru/en 四语全对** | — | ✅ 已修 |
| 首文档 GPU | 读宿主真值 | 部分环境读真值 | **10/10 命中伪造值** | — | ✅ 已修 |
| WebRTC | 无泄漏 | 无泄漏 | **No Leak** | — | ✅ 保持 |
| 单测 | — | — | 10/10 包 ok | **10/10 ok + `-race` 0 race** | ✅ |

**读这张表的正确方式**：前三列是「修之前 → 修之后」的演进，第五列是**当前二进制**复验。
带 ✅ 的是真修好了（有对照组排除「本来就这样」）；带 ➖ 的是**没变**（好坏都说清）；带 ❌ 的是**还欠着**。

---

## 现在能过什么

有实证的（都是真跑真抓，不是推断）：

1. **creepjs 的 lies 检测** —— 0 条。`failed toString` / `failed descriptor` / `pixel data modified` / `audio is fake` / `metric noise detected` 全部消失。这是最直接的「你被逮到在改东西」判定。
2. **creepjs 的 headless 判定** —— `headless 0%`、`stealth 0%`（第 1 次是 33% / 40%）。剩下的 `38% like headless` 是内核固有（裸核 44~50%），不是注入造成的。
3. **canvas 跨环境抗关联** —— 6/6 Signature 互异，且 file-size（6363–6778 B）、colors（900–965）三项全不同；**含 3 个同 OS 同分辨率的对照组**，说明不是靠「分辨率不同」凑出来的。
4. **sannysoft 的常规机器人检测** —— 31 行全绿，`WebDriver missing`、`WebDriver Advanced passed`、`PluginArray passed`、`PHANTOM_*` / `HEADCHR_*` 全 ok。**注意：裸核也全绿，所以这项不能当「我们做得好」的证据**，只能说「没被扣分」。
5. **pixelscan 的 `Masking detected`** —— 已消除（裸核反而还有）。这是唯一一项「比裸核更好」的像素扫描结论。
6. **headful 模式的 CSS 一致性** —— display 几何 == 期望 screen × DPR 时，`@media (device-width)` 与 `matchMedia` 两条路都只命中伪造值（六档 1024/1280/1366/1440/1600/1920 全对）。桌面壳为每个环境起一块几何正确的 Xvfb。
7. **对「一行 JS 就判定被注入」的路径** —— `catch(e){e.stack}`、`window.onerror`、`ErrorEvent.filename`、`console.trace`、Promise rejection 五条路全干净（0/160 命中）；页面自己的异常栈**逐字节保留**，`Error.prepareStackTrace` 不常驻。
8. **时区 / 语言的真实性** —— 真 tzdata 算偏移，`Date` 与 `Intl` 同源；四语（de/ja/ru/en）输出的是**该语言的真实格式**（`15.7.2026` / `2026/7/15` / `15.07.2026`），与裸核逐项一致。
9. **WebRTC 零泄漏** —— `candidates:[]`，Local/Public IP 皆空。

---

## 现在还过不了什么（诚实清单）

按「影响多大」排，不是按「好不好修」排：

| # | 过不了什么 | 证据 | 实际后果 |
|---|---|---|---|
| 1 | **字体列表不像 Windows** | windows 档 `present=["Tahoma","Consolas","Courier New","Symbol"]`，缺 `Segoe UI` / `Verdana` / `Calibri`（真机「必定存在」的三项）；`document.fonts.check('12px Helvetica')` 为 `true`（macOS 字体混入） | 一条字体探测就能确认「这台 Win 机器上没有 Segoe UI」→ 真机不会这样。**未修**，代价是接管 `FontFaceSet` 全链路 |
| 2 | **UA 品牌与 UA-CH `brands` 不一致** | `--fingerprint-brand=Vivaldi` 只改 UA 尾，`navigator.userAgentData.brands` 仍是 `Not;A=Brand 8` / `Chromium 150` | 一行 `userAgentData.brands` 交叉识破品牌伪装。**未修** |
| 3 | **pixelscan 仍判 `inconsistent`** | 三个环境 + 裸核全判 `inconsistent` | 它不给修法、也不说是哪一项；已知来源是字体/品牌/UA-CH 三类矛盾 |
| 4 | **pixelscan `Timezone spoofed` 回退** | 第 3 次 4/4 masked 全有（第 2 次没有） | 时区被标记「改过」。第 3 次的 CSS 修法带来的连带影响，未定位到根因 |
| 5 | **EFF 恒唯一（18.37 bits）** | `Your browser has a unique fingerprint`，`HTTP_ACCEPT HEADERS` 一项就贡献 13.61 bits | 多账号场景的负面结论。注意**裸核也必然唯一**，所以这不是「被识破」，是「够独特」 |
| 6 | **注入标记残余可探测** | `Object.getOwnPropertyNames(window)` 与干净浏览器差集多一个 `_nx<12hex>` | 名字随机 + 不可枚举，`Object.keys` / `for...in` / `in` 都看不见；但枚举全集仍能差出。彻底消除要把状态移进 WeakMap，代价是自检读不到 |
| 7 | **扩展在 profile 里留痕** | `<profile>/Preferences` 有 unpacked 扩展记录；headful 下 `chrome://extensions` 能看到「WhorlInject」 | 页面侧无差异（`Object.keys(window.chrome)` / plugins / mimeTypes 与无扩展完全一致）。要消痕需关窗前删目录 |
| 8 | **`--enable-logging` 的 stderr 会带扩展帧** | 内核侧 `chrome_debug.log`，页面不可见 | 需要本机取日志的检测场景才有效；页面里读不到 |
| 9 | **v8 inspector 的 `Debugger.paused` 栈** | 需先有调试器附着才能看到 | 普通站点碰不到；自己开 devtools 的审计场景会看到扩展帧 |
| 10 | **headful 几何依赖 display** | display 几何 ≠ screen × DPR 时 `@media` 泄漏真实分辨率（读不到几何算 `unknown`，不算安全） | 已在 `open` 响应里给 `screenConsistency` / `cssLeak`；**依赖调用方真的去读** |
| 11 | **WebGL `MAX_*` 参数表不随 GPU 型号变** | windows 档恒 `MAX_VIEWPORT_DIMS=[32767,32767]` | 「RTX 3060 却有 32767 的视口上限」是真机不会有的组合。**刻意不做**：按型号编表会再造一处「内核值 vs 注入值」矛盾 |
| 12 | **Linux 档 GPU 型号不替换** | 内核 seed 0..19 全返回宿主 SwiftShader，只能靠注入改 | 首帧与注入后可能不同源（首文档已 10/10 命中，但内核层未改） |
| 13 | **`navigator.maxTouchPoints` 恒 0** | 窗口里设 5 不生效（`fpgen` 写死 0） | 触屏/移动仿真不可用 |
| 14 | **一批字段只存不用** | `searchEngine`、`location*`、`ipLocationPauseSwitch`、`webGlRandomSwitch` 等 | UI 上有开关不代表生效，逐条见 [`FEATURES.md`](FEATURES.md) |
| 15 | **单机、无云、无团队** | 原版靠 `api.whorl.invalid` | 团队协作 / 计费 / 接码 / 代理商店全不实现 |

外加两条**已经修掉、但曾经是真缺陷**的（列出来防止有人照着旧报告回退）：

- **`Error.stack` 泄漏扩展 URL**（第 3 次体检抓到的 P0）—— 任何被 patch 的 API 抛异常，`catch(e){e.stack}` 都能读到 `chrome-extension://<id>/inject.js:731`。已用 `scrubThrow` + `ErrorEvent.filename` 改写 + `onerror` 包装三层修掉，定稿终验 0/160 命中。
- **桌面壳默认每窗口 headful → CSS 报真实分辨率** —— `--ozone-override-screen-size` 在 X11 后端被 RandR 覆盖。已改为默认无头 + 需要窗口时 per-window Xvfb（几何正确），并顺手修掉 `--headful-windows` 把 `headless=false` 持久化进 store 的残留问题（现在自动回落 + `fallbackReason`）。

---

## 怎么复现

**前提**：`vendor/` 下有内核对吧？`app/core/bin/whorl` 是重建过的版本吧？（`find app/core -name '*.go' -newer app/core/bin/whorl` 应为空）

```bash
cd <repo-root>
export DISPLAY=          # 全程无头，避免把 X 因素混进结论

# 1) 自检（能跑就行，别当"过检测站"的证据）
./app/core/bin/whorl verify 1

# 2) 外部检测站：需要一台能上外网的机器 + 一个 chrome 目录
#    用独立数据目录，别污染 data/
WHORL_HOME=/tmp/rw ./app/core/bin/whorl serve --port 8899 &
KEY=$(./app/core/bin/whorl apikey --home /tmp/rw | tail -1)

curl -s -X POST -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json' \
  -d '{"name":"rw","osType":"windows","count":1}' http://127.0.0.1:8899/windows
# 拿到 id 后
curl -s -X POST -H "Authorization: Bearer $KEY" http://127.0.0.1:8899/windows/<id>/open
# → 响应里的 port 就是 CDP 端口，用任意 CDP 客户端开检测站页面读数
```

三次体检用的检测站（都还在线，2026-12-05 实测可达 9/10）：

| 站点 | 看什么 | 怎么判 |
|---|---|---|
| `abrahamjuliot.github.io/creepjs/` | lies / headless% / stealth% / `@media` vs `matchMedia` 哈希 | 等 `Fingerprinting complete`，读 `window.Creep` 内部对象（比读 DOM 权威） |
| `browserleaks.com/canvas` | canvas Signature / file-size / colors | 多环境对比，**看是否互异** |
| `bot.sannysoft.com` | WebDriver / plugins / PHANTOM_* | 逐行判 `class="passed\|failed\|warn"`，不要数 `passed` 字样 |
| `pixelscan.net/fingerprint-check` | 总结论 / Masking / Timezone spoofed | 结论只有 `consistent` / `inconsistent` 两种，别自己加解读 |
| `coveryourtracks.eff.org` | bits of identifying information | 裸核也唯一，重点看 bits 的**构成** |
| `browserleaks.com/webrtc` | candidate / Local IP / Public IP | 应为空 |

**必须做对照组**：同一个 `chrome` 二进制，不加载扩展、不带 `--fingerprint-*`，跑一遍。否则分不清「我们做得好」和「本来就这样」——sannysoft 和 EFF 都是典型：裸核也全绿、也唯一。

**证据落在哪**：`logs/real3/`（第 3 次，274 个 JSON），`logs/realworld2/`（第 2 次，115 个），`logs/realworld/`（第 1 次，89 个），`logs/evidence/`（定稿终验 + 关键探针源码）。

---

*最后更新：2026-12-05。数字全部来自实跑；「未修」就写未修，不写「基本可用」。*
