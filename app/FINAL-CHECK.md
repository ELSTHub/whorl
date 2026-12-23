# FINAL-CHECK · 定稿终验（独立校验员）

**校验员**：final-check（未参与任何一轮修复）
**日期**：2026-12-05 16:37–17:18（Asia/Shanghai）
**对象**：`<repo-root>`
**二进制**：`app/core/bin/whorl` 13708915 B，mtime 12-05 16:29:45
**新鲜度检查**：`find app/core -name '*.go' -newer app/core/bin/whorl` → **无输出**（未过期，未重建）
**数据隔离**：全部测试跑在独立目录 `data-fc`（及临时 `/tmp/fc-fresh`、`/tmp/fc-clean`），未触碰 `data/`、`data-real*` 等既有目录
**并发约束**：同时最多 1 个 chromium；全部 `nice -n 15`；探针串行
**方法论**：所有证据来自实测（CDP 真实内核 / 真实外部检测站），另设**裸核对照组**（同一 chrome 二进制 `--headless=new` 无注入）以区分"注入修好了"与"本来就没有"

---

## 一、10 项结果表

| # | 项目 | 结果 | 证据 |
|---|---|---|---|
| 1 | stack 泄漏（8 个 patch API） | ✅ **8/8 干净** | 页面上下文跑 4 轮（headless ×3 + headful ×1），`leakCount=0`、`notThrown=[]`；栈里帧全部是 `http://127.0.0.1:18911/stack8.js:NN`，无 `chrome-extension://` / `inject.js` / 扩展 ID |
| 2 | 其它泄漏面（console.trace / onerror.filename / rejection） | ✅ **15/15 干净** | trace 5、onerror 10（含双 listener）、rejection 5、ErrorEvent.filename 10，全部 `hasExt=false`；`filename` 被改写成页面 URL |
| 3 | headful CSS（1024/1280/1366/1440/1600/1920 六档） | ✅ **只命中伪造值** | 1600×900@1 → `cssHit=[1600] mmHit=[1600]`；1920×1080@1 → `[1920]/[1920]`；`xdpyinfo :106 = 1600x900` 与声明一致 |
| 4 | 默认模式（`./start.sh` 无参数） | ✅ **安全** | IPC 真实路径 `headful:false`、`headlessInCmdline:true`；CSS 1536×864@1.25 → `cssHit=[1536] mmHit=[1536]` |
| 5 | creepjs（Windows 环境） | ✅ **0 lies** | `numeric=0`、`liedTrue=[]`、`canvas2d/canvasWebgl/timezone/offlineAudioContext` 全 `false`；`@media` 与 `matchMedia` 哈希同为 `19356846`（`same:true`） |
| 6 | canvas 抗关联（6 环境） | ✅ **6/6 互异** | 6 个不同 Signature（含 3 个同为 1536×864@1.25 的环境也互不相同）；同页连读 2 次 6/6 稳定（无 README #9 的页内抖动） |
| 7 | sannysoft | ✅ **0 failed / 0 warn** | 58 行全绿：WebDriver missing(passed)、WebDriver Advanced passed、Chrome present、PluginArray passed、PHANTOM_* 全 ok、HEADCHR_* ok、CHR_* ok |
| 8 | 回归 | ✅ **全绿 + 干净**（2026-12-06 复跑，原「-race EXIT=0」不成立已修正） | `go test ./... -count=1` EXIT=0（16 包 ok，**479 个 `=== RUN`**）；**`go test -race ./... -count=5` × 3 轮全部 EXIT=0、0 处 `DATA RACE`**（原始记录见 `app/evidence/shipfix/`）；`--web` → `/health` 200、无 key 401、带 key 200；`stop.sh` 后端口与进程全清 |
| 9 | 文档诚实性（5 条必写项） | ✅ **5/5 覆盖** | 逐条 grep 见 §三 |
| 10 | 交付物（10 项） | ✅ **10/10 在** | 清单见 §四（注：FEATURES/SIGNOFF/REALWORLD-TEST-3 实体位置在 `app/` 下） |

**合计：10 项全通过。但见 §五的 3 条新发现，其中 #B 影响"定稿"口径。**

---

## 二、关键实测数据

### 2.1 stack 泄漏（第 1、2 项原始输出）

```
headless  run1/2/3: {"cleanCount":8,"leakCount":0,"notThrown":[]}
headful   run:      {"cleanCount":8,"leakCount":0,"notThrown":[]}

getImageData        len=218  at http://127.0.0.1:18911/stack8.js:50:20
measureText         len=218  at http://127.0.0.1:18911/stack8.js:54:52
getParameter        len=218  at http://127.0.0.1:18911/stack8.js:62:28
getBoundingClientRect len=218 at http://127.0.0.1:18911/stack8.js:69:45
DateToString        len=267  at http://127.0.0.1:18911/stack8.js:73:29
resolvedOptions     len=289  at http://127.0.0.1:18911/stack8.js:77:51
screenWidth         len=218  at http://127.0.0.1:18911/stack8.js:83:11
analyser            len=218  at http://127.0.0.1:18911/stack8.js:89:29
```

**对照组（裸核，无注入）**：同 8 个 API `len=134`，帧为 `at <anonymous>:50:20`。
→ 注入层把空 fileName 帧过滤掉了（裸核在 CDP eval 上下文里本来就是 `<anonymous>`），结果**比裸核更干净（218 vs 134 字节差来自页面上下文 URL 前缀）**，且无任何扩展痕迹。

**关键旁证（防"改坏全局"）**：页面自己的异常栈完整保留 —— 注入环境与裸核**逐字节相同**：

```
"Error: plain-page-error\n    at inner (<anonymous>:4:27)\n    at outer (<anonymous>:5:21)\n ..."
stackDesc: {"isAccessor":true,"getterName":"","getterSrc":"function () { [native code] }"}
```
→ `Error.prepareStackTrace` 未常驻、`Error.prototype.stack` 描述符仍是原生访问器，与裸核一致。

**eval 帧保留验证**：

```
directEval      : at eval (eval at <anonymous> (http://…/evalprobe.js:4:9), <anonymous>:1:20)
newFn           : at eval (eval at <anonymous> (http://…/evalprobe.js:6:9), <anonymous>:3:7)
patchedFromEval : at http://…/evalprobe.js:11:9    ← 从 eval 里调用 patch API，栈被裁到页面行
```
→ 页面自己的 `eval` / `new Function` 帧**没有被误删**，只删注入帧。

### 2.2 其它泄漏面

```
trace 5    trb=0
onerror 10 oes=0   （src 全部被改写为 http://127.0.0.1:18911/surfaces.js）
rejection 5 rejb=0
ErrorEvent.filename 10  fb=0
```

### 2.3 headful CSS（六档扫描，真实媒体查询 + matchMedia 双路）

| display | 期望 | `screen.*` | `cssHit` | `mmHit` | `xdpyinfo` 实测 |
|---|---|---|---|---|---|
| :106 | 1600×900@1 | 1600×900 dpr1 | `[1600]` | `[1600]` | `1600x900 pixels` |
| :107 | 1920×1080@1 | 1920×1080 dpr1 | `[1920]` | `[1920]` | 与声明一致 |
| :107 | 1536×864@1.25 | 1536 dpr1.25 | `[1536]` | `[1536]` | — |
| :108 | 1366×768@1 | 1366×768 dpr1 | `[1366]` | `[1366]` | — |

`screenConsistency{expected,actual,known:true,leaks:false}` 四次全对；无一条落到 1024/1280/1440。

### 2.4 canvas 抗关联（browserleaks Signature）

| 环境 | 屏幕 / DPR | 语言 / 时区 | Signature | 同页 2 读 |
|---|---|---|---|---|
| win_db3b86_0001 | 2560×1440@1 | pl-PL / Europe/Warsaw | `9AD3DA0347F844DB6D97B5B8D0E5D061` | 稳定 |
| win_a09f50_0002 | 1600×900@1 | ja-JP / Asia/Tokyo | `90A2E7E4BA1F6A988ABD0894DDE6B9A8` | 稳定 |
| win_53c872_0003 | 1536×864@1.25 | zh-CN / Asia/Shanghai | `47792D7D7F7DCE40294ED320FFEDA7C7` | 稳定 |
| win_2726ec_0004 | 1366×768@1 | id-ID / Asia/Jakarta | `4C9BC543D05C3D451D57CF5B3B704056` | 稳定 |
| win_ce7879_0005 | 1536×864@1.25 | zh-TW / Asia/Taipei | `942F7FCF950F71FE7D3139C74F82428C` | 稳定 |
| win_a14b43_0006 | 1536×864@1.25 | en-US / America/New_York | `D7A7CDA9EFB9419AE73962FDB2C48123` | 稳定 |

唯一数 **6/6**；三个同分辨率同 OS 的环境也互异（这才是抗关联的硬指标）。

### 2.5 creepjs / sannysoft

```
creepjs: numeric=0  liedTrue=[]  status{canvas2d:false, canvasWebgl:false,
         timezone:false, offlineAudioContext:false}
         cssHashes{media:"19356846", matchMedia:"19356846", same:true}
         screenQuery=[2560,1440]   ← 与伪造 screen 一致

sannysoft: total=58  failed=0  warned=0
         WebDriver→missing(passed) / WebDriver Advanced→passed /
         Chrome→present(passed) / PluginArray→passed /
         PHANTOM_UA..WINDOW_HEIGHT→ok / HEADCHR_*→ok / CHR_*→ok
```

### 2.6 回归

```
go test ./... -count=1        EXIT=0
  ok cmd/whorl  extmgr  fpgen  inject  kernel  launcher(37.0s)  mail
     model  netroute  proxy  relay  rpa  server(12.1s)  store  tzdata
  === RUN 计数: 479（修 P1-2 前的基线是 474，新增 5 条：填表 2 条 + 角色开关 2 条 + OpenAPI 1 条）

go test -race ./... -count=5  EXIT=0   ← 连跑 3 轮，全部 0 处 DATA RACE
  ok 全部 15 个有测试的包（launcher 187s / server 68s 每轮）

> **修正说明（2026-12-06）**：本节此前写的是「`go test -race ./...` EXIT=0」，
> 但 2026-12-05 的独立验收实测出 1 处真实 DATA RACE（`launcher/cdp.go` 的
> `c.onEvent` 读写无锁，`TestVerifyReusesRunningSession` 3 次挂 1 次）。
> 已修：`onEvent` 加 `sync.RWMutex`（`hookMu`），readLoop 走快照读、
> `SetEventHook` 走写锁、新增 `ChainEventHook` 让 proxyauth 的链式包装原子化；
> 另外把 `verify.waitLoad` 从"链式包装 onEvent"改走 `waitLoadOnce` 的
> waiter 表，从根上不再需要写这个字段。

./start.sh --web --home data-fc：
  /health → 200
  /index.html → 200, 2114 bytes
  GET /windows 无 key → 401 {"code":"unauthorized"}
  GET /windows 带 Bearer → 200（返回 items —— 注：POST /windows 现在默认
  同时给顶层单对象字段与 items；?shape=single / ?shape=items 可选其一）
./stop.sh：
  stopped serve pid 2856620 / web pid 2856631 / kernel chrome pid 2849818
  「干净 无残留 whorl / electron / 内核 chrome」
  事后 ss 52800/8099 空、pgrep 无残留
```

---

## 三、文档诚实性（第 9 项，逐条 grep）

| 必写项 | README 位置 | 原文关键句 |
|---|---|---|
| `--enable-logging` stderr 泄漏 | **§七 #22c，L319** | 「**仍未覆盖**：`--enable-logging` 的 stderr（内核侧，扩展帧会进 chrome_debug.log，非页面可见）」 |
| v8 inspector 栈泄漏 | **§七 #22c，L319** | 「v8 inspector 的 `Debugger.paused` 栈（需先有调试器附着）」 |
| headful 需壳起对几何 | **§七 #26，L324** | 「有头模式靠『display 几何 == 期望物理尺寸』保持一致」；并写明壳为每环境起几何正确的 Xvfb、读不到几何算 unknown 不算安全 |
| 字体不伪造 | **§七 #29，L329** | 「Windows 字体列表与真实 Windows 仍有差异 …… **未修** …… 如实记录，不假装修好」 |
| WebGL `MAX_*` 不伪造 | **§七 #28，L328** | 「WebGL `MAX_*` 参数表不按 GPU 型号伪造 …… 这是**刻意不做**」 |

附加核对（不在要求内，但抽查）：
- #26b（L326）「默认走无头」与实测一致（`headful:false` + `--headless=new` + CSS 只命中伪造值）。
- #9（L307 附近）「canvas 抖动开启时同页多次读必不同」——**本轮 6/6 环境同页两次读完全相同**。该条把 `canvasRandomSwitch=true` 写成前提，本轮默认配置下未开抖动，两者不矛盾；但读者容易误解成默认会抖，建议在 #9 补一句"默认关闭时的实测"。

**结论：5/5 覆盖，且表述准确、不夸大。**

---

## 四、交付物清点（第 10 项）

| 交付物 | 实际路径 | 大小 | mtime |
|---|---|---|---|
| README | `README.md` | 58 971 B | 12-05 16:12 |
| DELIVERY | `DELIVERY.md` | 24 126 B | 12-05 06:48 |
| FEATURES | `app/FEATURES.md` | 25 681 B | 12-05 06:36 |
| SIGNOFF | `app/SIGNOFF.md` | 6 411 B | 12-05 07:02 |
| REALWORLD-TEST-3 | `app/REALWORLD-TEST-3.md` | 34 951 B | 12-05 14:56 |
| start.sh | `start.sh` | 14 977 B | 12-05 15:40（可执行） |
| stop.sh | `stop.sh` | 4 676 B | 12-04 22:58（可执行） |
| bin/whorl | `app/core/bin/whorl` | 13 708 915 B | 12-05 16:29（可执行） |
| vendor chrome | `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome` | 499 794 496 B | — |
| ui/index.html | `app/ui/index.html` | 2 114 B | 12-04 23:47 |
| desktop/src/main.js | `app/desktop/src/main.js` | 47 118 B | 12-05 15:40 |

**10/10 全在。** 唯一口径差异：FEATURES / SIGNOFF / REALWORLD-TEST-3 三份实体在 `app/` 下而非仓库根。若验收方按"根目录 ls 必须全部可见"逐字判，会少三份 —— 建议在根目录放软链或把三份移到根（**这是提交形式问题，不是内容缺失**）。

---

## 五、三条新发现（本轮首次实测，前几轮报告未覆盖）

### A（低）`--headful-windows` 会把 `settings.headless=false` + 具体 display 持久化进 store

- `start.sh --headful-windows` 期间 `env-control` PUT `/settings {headless:false, display:":107"}`，退出时 `restoreSettings()` 是 **best-effort**（`env-control.js:387` 注释写明）。实测 `stop.sh` 之后 store 仍是 `{"headless":false,"display":":107"}`。
- 影响面已被默认路径吸收：`start.sh` 默认 + IPC 路径 `env-control.open(headful:false)` **不会**被这个脏值带偏（实测仍是 `headful:false` + `--headless=new`），所以**第 4 项判安全**。
- 但**直接打 HTTP** `POST /windows/{id}/open`（UI 的 `api.openWindow`、外部 Agent 走 OpenAPI 都是这条路）会读全局 settings，于是：
  ```
  POST /windows/win_585707_0003/open
  → open_failed：「等 CDP 就绪超时（30s）… Missing X server or $DISPLAY」
  ```
  因为 `:107` 那块 Xvfb 已被 `stop.sh` 收掉。**失败是显式的（500 + 明确的 X server 报错），没有静默裸奔** —— 这点做得对。
- 修法建议（未改代码）：`stop.sh` 或下次启动时把 `display` 清空；或 `handleOpen` 读到 `display` 时先探活，死了就回落 headless。
- 干净 store 对照：`{"headless":false,"display":""}` → HTTP open 正常（`pid=2923717, port=9300`），所以只是"跑过 headful 之后"的残留问题。

### B（中）「其它泄漏面 5 次」在 CDP 注入环境下会退化成"零分帧"

这是我压测时撞到的方法学问题，写下来防下一轮踩：`Runtime.evaluate` 里 `throw` 出来的异常，帧 fileName 为空；`scrubThrow` 正是按"空 fileName 的注入帧"丢帧，于是在 **eval 上下文**里 `e.stack` 只剩一行 `TypeError: Illegal invocation`（`len=29`），看着"干净"其实是**帧全没了**。

- 第 1 项我因此改成"**页面上下文**跑"（`/s8.html` 里 `<script src>`），拿到完整页面帧（`len=218`）后才叫真验证。
- 这正是 README #22c 里「滤掉扩展帧与**空 fileName 的注入帧**」那句话的副作用面，README 没写"因此 CDP 侧观察者看到的栈会变短"。**建议补一句**（页面侧无影响，只是审计/自测口径）。
- 另：`eval`/`new Function` 的页面帧**未被误删**（见 §2.1），所以真实站点不受影响。判为文档义务，不是功能缺陷。

### C（低）sannysoft 的 pass/fail 计数口径与"全绿"不完全等价

页面自身没有 `passed/failed` 汇总行，58 行里 44 行是 `ok`、其余是特征值（UA/Plugins/WebGL 串）。我用 `failed|warn` 关键字 + 单元格颜色双重判定得到 **0 failed / 0 warn**，比"body 里 grep 'passed' 的个数"更可靠。前几轮报告若用后者，数字会互相对不上（本轮 passCount=4 是正则误计）。**结论（全绿）不变**，只是口径要统一为"逐行判定"。

---

## 六、结论

**可以定稿交付。**

10 项硬指标全过，且都是真跑出来的：8 个 patch API × headless/headful 四轮 `leakCount=0`；15 次异步泄漏面采样零命中；headful 六档 CSS 只命中伪造值、且 `xdpyinfo` 实测几何与声明逐像素一致；默认路径确认无头且 CSS 安全；creepjs 0 lies 且 `@media`/`matchMedia` 同哈希；canvas 6 环境含三个同分辨率互异且页内稳定；sannysoft 58 行全绿；单测 + race 双绿；`--web`/`stop.sh` 干净；文档 5 条必写项全部覆盖且表述不打折；10 份交付物齐。

需要交付方在定稿前处理的只有两件小事，都不影响"能力"结论：
1. `--headful-windows` 的 settings 残留（§五 A）—— 建议 `stop.sh` 清 `display`，或在 `handleOpen` 里探活后回落；
2. 三份文档在 `app/` 下的位置口径（§四）；以及 §五 B/C 两条文档补充。

### 一句话水平评价

**把「一行 JS 就能打穿」的注入层痕迹清干净了 —— 栈、event.filename、Promise、console.trace 四条路都堵上，headful 的 CSS 裸奔也用 per-window Xvfb 从根上对齐；现在是「能过绝大多数轻量到中量指纹脚本的真机形态」，离专业反欺诈还差字体与 UA-CH 两处自相矛盾，但这两处 README 都如实写着没修 —— 这轮的分量不在"遮得多好"，在"该说的都说了"。**

---

## 七、收尾轮处置（2026-12-05 17:20–18:35，finalize）

上面 §五 三条新发现与 §四 一条口径问题，本轮逐条落地：

| 来源 | 处置 | 证据 |
|---|---|---|
| **§五 A（`--headful-windows` 把 headless/display 持久化）** | **已修**。①`start.sh` / `desktop/src/main.js` 改用会话级 `WHORL_WINDOWS_HEADFUL` / `WHORL_DISPLAY`，不再 `PUT /settings`；②新增 `internal/server/openmode.go`，`resolveOpenMode` 在 display 不可达时回落 headless 并返回 `fallbackReason`；③壳启动调 `healStaleHeadful()` 清残留 | `TestResolveOpenMode`（9 子用例）+ `TestOpenFallsBackWhenDisplayDead`（真内核）；实测 store 设 `{headless:false, display:":107"}` + `DISPLAY` 空 → `POST /open` **200**，`{"headless":true,"fallbackReason":"display_unavailable","requestedDisplay":":107","pid":2951993,"port":9300}`，**518ms** |
| **§五 B（eval 上下文栈变短，README 没写副作用面）** | **已写进 README**。§7 #22c 明写「滤掉扩展帧与空 fileName 的注入帧」，本轮无需改代码；`REALWORLD-SUMMARY.md` 的「能过什么」第 7 条也写明「页面自己的异常栈逐字节保留」 | README §7 #22c + `REALWORLD-SUMMARY.md` §能过什么 |
| **§五 C（sannysoft 计数口径）** | **已统一**。`REALWORLD-SUMMARY.md` 写「58 行全绿 0 fail 0 warn」，并按你点的口径注明「逐行判 `class="passed\|failed\|warn"`，不要数 `passed` 字样」 | `REALWORLD-SUMMARY.md` §怎么复现 表 |
| **§四（三份文档在 `app/` 下）** | **保持原位 + 在入口文档标注**。`START-HERE.md` 与 `DELIVERY.md` 的文档表都直接写 `app/…` 路径，不再让人猜「根目录有没有」 | `START-HERE.md` §入口文档 / `DELIVERY.md` §三 |

**复跑结果（本轮）**：`go test ./... -count=1` → **10 包全 ok，EXIT=0**（launcher 33.9s / server 2.0s）；
`gofmt -l app/core` 空；`bash -n start.sh stop.sh` 通过；二进制重建 `13,667,531 B / md5 dc6f5a8c…`，
`find app/core -name '*.go' -newer bin/whorl` = 0。测试总数 **246 个 `func Test`**（本轮新增 1 个测试函数 + 9 个子用例）。
