# Whorl 第四轮独立验收报告（终审）

> 验收员：校验员 **accept4**（未参与本项目任何环节，第四轮独立复跑 + 终审）
> 日期：2026-12-05
> 对象：`<repo-root>`。第一轮 FAIL（`app/ACCEPTANCE.md`）、第二轮 FAIL（`app/ACCEPTANCE-2.md`）、第三轮 FAIL（`app/ACCEPTANCE-3.md`）
> 原则：**不信任任何修复报告、不信任项目自测**。全部结论来自本轮亲手执行命令 + 自建探针输出。项目 `verify`/单测只作旁证。
> 数据隔离：`data-acc4/`（主实验）、`data-acc4-fb/`、`data-acc4-fb2/`（无扩展对照）。`data/` 未被触碰（`main-store.json` mtime 仍 `2026-12-04 22:08:37`）。
> 探针（全新，不 import 项目任何包）：`app/probe4/tool/acc4probe`（Go + gorilla/websocket，15 个子命令）+ `app/probe4/tool/js/pw-newpage.mjs`（playwright-core `connectOverCDP`）+ `app/probe4/tool/fallback-repro.sh`
> 测试页：`app/probe4/site/`（8899）、`app/probe4/cross/`（127.0.0.2:8898 真跨站）。新增 `strict-csp.html`（`script-src 'self'`）、`sandbox-csp.html`（`script-src 'none'`）、`post.html`+`postresult.html`（POST 往返）、`spa.html`（history 状态）
> 日志：`logs/acc4/*.log`（beacons / serve-* / watch-* / race / e2e / ui / fallback-repro / stability5min）

---

## ① 终审结论

### **有条件交付（CONDITIONAL PASS）**

四轮里第一次可以把主路径放行：**第三轮判 FAIL 的 7 条缺陷，6 条真修好、1 条部分修好**；换用 MV3 扩展做注入主机制这个架构决策是对的，我用自己的探针在真实内核上把它验穿了。

但**有一条 P0 级缺陷不能带着交付**：

> **P0 · 扩展不在时，CDP 兜底路径对「被 pause 的 target」完全跳过，首文档永远裸奔。**
> 实测：无扩展环境连续 11 次外部 `Target.createTarget`，**11/11 `whorl=false`、`canvas=38861867`、`screen=800x600`**，30 秒轮询不恢复；而 `injectSession` 只在 `waiting==false` 时才 `go fallbackInjectCurrentDoc`，`waiting==true` 的分支**直接 release 后什么都不做**。日志里 `兜底注入` 出现次数 = **0**（三次独立 serve 全部为 0）。

这一条之所以是 P0 而不是 P1：
1. **它是第三轮 P0-2 的兜底面**。第三轮判 FAIL 的核心理由是"首文档缺口",第四轮的修法是把主机制换成扩展 —— 主机制确实修好了（20/20），但**兜底没有修好，而且比第三轮的兜底更差**（第三轮 `verify` 里至少还有一条 `addScript + reload`）。
2. **README §7.2 明确声称兜底命中**（"内核禁扩展 / `WithoutExtension()` → 命中，但多两次导航"）。文档与实现相反。
3. **触发面不是理论场景**：`--load-extension` 在部分构建/策略下会被静默忽略（本轮实测亲见 `probeExtensionActive` 返回 false 的三次），profile 目录权限异常、磁盘满、并发写坏、用户手工删 `whorl-inject-ext/` 都会落到这条路上。一旦落到，**每个新开的页面都是跨环境完全相同的宿主真值**。
4. 本轮还实测到 `waiting` 是**竞态的**（同一环境两次 watch，7 次 `false` / 2 次 `true`）——意味着即使在有扩展的环境里，兜底分支的选择也是随机的，只是扩展把结果盖住了。

**可以交付的部分**：扩展生效时的所有路径（这是产品的正常状态），已经达到可对外承诺的水平 —— 3 环境 × 20 次 createTarget 全绿、canvas 逐字节一致、CSP 页面照样注入、`--detach` 后仍有效、扩展指纹面与无扩展**零差异**。

**交付条件**（必须做完才能对外说"支持"）：
1. 修 P0-兜底：`injectSession` 在 `waiting==true` 时也要在 release 之后补一次 `ensureCurrentDocInjected`（探 `applied`，false 就 reload 一次）；或把 `fallbackInjectCurrentDoc` 无条件挂上，让它自己探。
2. README §7.2 那行改成符合实测的表述，或等第 1 条修完再写。
3. 剩下 3 条 P1/P2 按 ⑦ 的建议修。

---

## ② 逐项结果表

| 编号 | 方法 | 实测输出 | 判定 |
|---|---|---|---|
| **1-a** | 设 `startupUrl=https://example.com` → `GET /windows/{id}/args` | `core`/`compat`/`coreNoProxy` **三套参数里都是裸 `https://example.com`**；`--http*` 前缀计数 **0** | PASS |
| **1-b** | 同上 → `/proc/<pid>/cmdline` 真实进程参数 | 第 30 项为 `https://example.com`；`grep -c '^--http'` = **0** | PASS |
| **1-c** | 实际 open → `Page.getNavigationHistory` | `{"entries":["https://example.com/"],"index":0,"len":1}` —— 启动即在目标页 | PASS |
| **1-d** | 本地 `startupUrl=http://127.0.0.1:8899/probe.html?via=local` | args 裸 URL；`hist` = `["http://127.0.0.1:8899/probe.html?via=local"]`；信标 `who=local whorl=true` | PASS |
| **1-e** | `startupUrl=about:blank` | 参数里**不出现** URL（符合 `commonArgs` 的跳过逻辑），内核实开到 `chrome://new-tab-page-third-party/` | PASS（与实现一致） |
| **1-f** | **反证**：`--app=` / `--load-extension=` / `--disable-extensions-except=` 是否被误伤成 `--` 开头 | cmdline 第 26/27 项 = `--load-extension=/…/whorl-inject-ext`、`--disable-extensions-except=/…/whorl-inject-ext`（值完整、路径未被截断）；`--app=` 场景未出现 | PASS |
| **1-g** | `dedupe` 纯函数行为 | 源码 `isPositional()` 已加；`TestArgsStartupURLIsBare` / `TestDedupeKeepsPositional` / `TestDedupeDoesNotEatSwitchValues` 三个新测试钉住 | PASS |
| **2-a** | 独立 CDP 客户端 `Target.createTarget` × 3 环境（9300 Win / 9301 Linux / 9302 Mac），**不 reload 立刻读** | `whorl=true` / `true` / `true`；canvas `c80d6036` / `1f399709` / `cef589fd`（**3 值互异**）；screen `1366x768` / `1536x864` / `1920x1080`；platform `Win32` / `Linux x86_64` / `MacIntel`；tz `America/Chicago` / `Asia/Tokyo` / `America/New_York` | PASS |
| **2-b** | 与各自**主 tab** 对照 | 三个环境的 createTarget 读数与主 tab **逐字节相同**（canvas/screen/platform/hwc/tz 全等） | PASS |
| **2-c** | 是否出现 `canvas=36dd7ba4` 或 `screen=800x600` | 有扩展环境 **20/20 次** createTarget 全部 `whorl=true`，**0 次**出现 36dd7ba4 或 800x600 | PASS |
| **2-d** | `playwright-core` `connectOverCDP` → `context.newPage()` → `goto` | 3/3 `whorl=true`，canvas 与主 tab 一致（`c80d6036`/`1f399709`/`cef589fd`） | PASS |
| **2-e** | Playwright `ctx.newPage()` **不 goto**（about:blank 首文档） | 3/3 `whorl=false`、`canvas=23e61dbc`、`screen=[800,600]`、`readyState=complete` | **FAIL（新 P1-1，见 ④）** |
| **2-f** | **关掉扩展**（把 `<profile>/whorl-inject-ext` 做成普通文件让写目录失败）→ 外部 createTarget × 6（干净 serve 52930） | **6/6 `whorl=false`、`canvas=38861867`、`screen=[800,600]`**；30s 轮询不恢复 | **FAIL（P0-兜底，见 ④）** |
| **2-g** | 同环境再 12 次（另一干净 serve 52920） | **11/11 `whorl=false`**（第 12 次换环境后为 true，见下） | **FAIL（同上）** |
| **2-h** | 无扩展环境下，对同一 target 手工 `Page.navigate` 一次 | `whorl` 立刻 true、canvas `bf287fd9`、screen `1366x768` —— 证明 `addScript` **已注册**，只是**首文档错过**（兜底没补那一次 reload） | 根因定位 |
| **2-i** | 无扩展环境 `兜底注入：` 日志计数（3 个独立 serve） | `serve-fb.log`=0、`serve-fb2.log`=0、`serve-fb3.log`=0 | **兜底从未执行** |
| **2-j** | 无扩展环境 POST 表单提交 → 结果页 | `hasMarker=false`（`ACC4POSTMARKER` 丢失）、`referrer=post.html`、`histLen=2` | 见 ④（兜底本意是"不碰 POST"，此处因兜底未跑而未被破坏，但真修后会引入风险） |
| **3-a** | 有扩展 / 无扩展 `Object.keys(window.chrome)` | 两侧**完全相同**：`["loadTimes","csi","app"]` | PASS |
| **3-b** | `navigator.plugins.length` / `mimeTypes.length` | 两侧均 `5` / `2`；插件名列表逐项相同（PDF Viewer × 5） | PASS |
| **3-c** | `chrome.runtime` 是否泄漏到页面 | `hasRuntime=false`、`rtId=null`（两侧相同） | PASS |
| **3-d** | `document.querySelectorAll('script')` 扩展痕迹 | 两侧 `scriptCount=2`（都是页面自己的 `core.js` + 内联块），**无扩展注入 script 标签** | PASS |
| **3-e** | **MV3 MAIN world 是否泄漏 `chrome.runtime.id`** | `null`（页面看不到）；`suspiciousGlobals` 只有 `__fpv1__` | PASS |
| **3-f** | 自定义全局变量泄漏面 | 有扩展侧仅多一个 `__fpv1__{seed,timezone,platform,applied,noise,version}`；其余与裸内核逐项相同 | PASS（但 `__fpv1__` 本身可探测，见 ⑤） |
| **3-g** | **严格 CSP**（`script-src 'self'`）页面 | `whorl=true`、`cspInline=false`（内联脚本被 CSP 挡住）、canvas 正常伪装 | PASS |
| **3-h** | 更严 CSP（`script-src 'none'; default-src 'none'`） | `whorl=true`、canvas 伪装生效 | PASS |
| **3-i** | 页面自己 `window.open` 到 strict-CSP 页 | `whorl=true`、`cspInline=false` | PASS |
| **4-a** | 网页能否读 `<profile>/whorl-inject-ext/`（`file://` 同源） | `file://` 直接导航可读 manifest（这是 `file://` 打开本机文件，非跨源）；HTTP 页 `fetch('file://…')` = **`Failed to fetch`**（被拦） | PASS（同源策略有效） |
| **4-b** | 扩展目录权限 | `drwx--S---` (2700) / 文件 `-rw-------` (600)；**不是 0777，同机其他用户不可读** | PASS |
| **4-c** | headful（xvfb）下 `chrome://extensions` | 名字列表 = **`["WhorlInject"]`**，可见 | 见 ⑤（README §23 已声明） |
| **4-d** | 扩展 ID 是否每个 profile 不同 | `pafonlpjkbiphbcpbmofhkeeemimflla` / `fjibhocooddijepjbpdejjkkleccmfbo` / `mgfbmfdfamphiidminmlhllffdoobepk` —— **3 个 profile 3 个不同 ID** | PASS（不构成跨环境关联特征） |
| **4-e** | 删环境时扩展目录是否清理 | `DELETE /windows/{id}` → 200；`profiles/{id}/` **整个目录消失**（含 `whorl-inject-ext`） | PASS |
| **5-a** | `open <id> --detach`（README/help 的语序） | **立即返回**、`exit 0`、打印 `已启动 耗时=323ms`、pid/端口正常 | PASS（P1-1 真修好） |
| **5-b** | detach 后进程是否活着 + 注入是否有效 | chrome 存活；新开页 `whorl=true`、canvas `835099bf`、screen `1920x1080` | PASS |
| **5-c** | `reorderFlags` 是否覆盖其它 flag | 源码 `cmdOpen` 用 `fs.Parse(reorderFlags(fs, args))`，注释列明 `--headful/--compat/--display/--timeout` 同理 | PASS |
| **6-a** | 10 条记录（2 条 pid=1/2 假记录 + 2 条假 pid + 3 条不可达 + 3 条张冠李戴 + 1 条真）→ serve 重启 | **HTTP ready 290ms**（要求 <1s） | PASS |
| **6-b** | 接管耗时 | `接管耗时 3.115s`（要求 <8s）；`已接管 1 个存活窗口` | PASS |
| **6-c** | 假记录是否被清 | `zz_dead1(pid=1)` / `zz_dead2(pid=2)` 均打出 `清理无效记录 …（进程不存在或不是该 profile 的 chrome）` 并从 `runtime.json` 消失 | PASS |
| **6-d** | 张冠李戴（记录 pid 真、profile 真、端口是别人） | `拒绝接管 zz_wrongowner：记录端口 52900 实际由 pid 2135704 监听（记录里的 pid 是 2135136，属另一个窗口）` → 落 `injectionLost` | PASS |
| **6-e** | 不可达端口 | `接管失败: CDP 不可达: 等 CDP 就绪超时（3s）…（injectionLost=true）`，正确进失败清单 | PASS |
| **6-f** | 并发度与预算 | 源码 `reattachConcurrency=4`、`reattachTimeout=3s`、`reattachBudget=8s`；实测总耗时 3.1s（4 条并发） | PASS |
| **7-a** | `portOwnerPID` 三路校验（pid 活 + 是本人 profile 的 chrome + 端口真归它） | 三路全在 `Reattach` 里；第 4 条实测拒绝成功 | PASS |
| **8-a** | API 字段 `injectionLost` | 造真实失败后 `GET /windows` 返回 `"injectionLost": true`（`win_5cd38f_0003`） | PASS |
| **8-b** | UI 是否显示 | Playwright 打开真实 UI：`body.innerText` 含「注入已断」；`[role=alert]` **2 个**，内容均为「注入已断」；`[class*=tag--warn]` 2 个 | PASS（P2-1 真修好） |
| **8-c** | 只对 running 的窗口显示 | 源码 `injectionLostTag(w)` 直接判 `w.injectionLost`；实测 5 个窗口里只有 2 个显示 | PASS |
| **9-a** | 缩放场景 `innerWidth === clientWidth === outerWidth` | `inner=[1064,487]`、`outer=[1064,664]`、`client=[1049,487]`、`visualViewport=[1049,487]` | PASS（差 15px = 垂直滚动条，正常） |
| **9-b** | `matchMedia` 自洽 | `mq1280=false`（与 innerWidth=1064 一致）、`mqInner=true`（`(width: 1064px)` 命中）、`mq1064=true` | PASS（P2-2 真修好） |
| **9-c** | API 是否给实际尺寸 | `GET /windows/{id}` 返回 `"effectiveWindowWidth":1064,"effectiveWindowHeight":664` | PASS |
| **10-a** | `Send` 超时返回 error（单测） | `TestSendReturnsTimeoutError` 断言"不回包 → 非 nil error"；`TestSendReportsCDPError` / `TestSendSuccessReturnsNil` 覆盖另两种语义 | PASS |
| **10-b** | 实际断连场景 | `Send` 在连接关闭时给 `ErrConnClosed`（`errors.Is` 可判）；`injectSession` 的 release 协程读 `errCh` 并 log（实测 `runIfWaitingForDebugger 失败 … cdp: 连接在回包前关闭`） | PASS |
| **11-a** | `gofmt -l .` | 空 | PASS |
| **11-b** | `go vet ./...` | 空（`logs/acc4/vet.log` 0 字节） | PASS |
| **11-c** | `go test ./... -count=1` | 9 包全 ok；`=== RUN` **191**、`--- PASS` **182**、`--- SKIP` **4**、`--- FAIL` **0**；`func Test` **186**（上轮 166） | PASS |
| **11-d** | `go test -race ./... -count=1` | 9 包全 ok、`DATA RACE` 计数 **0**、RC=0 | PASS |
| **12** | `bash app/scripts/e2e.sh` | **PASS 94 / FAIL 0**、RC=0 | PASS |
| **13** | `node app/scripts/ui-real.mjs` | **PASS 33 / FAIL 0**、`console error count = 0`、RC=0 | PASS |
| **14** | `./start.sh --web` → curl → `./stop.sh` | API `200`、Web `200`；stop 输出 `干净 无残留 whorl / electron / 内核 chrome`；复查 `chrome=0 whorl=0` | PASS |
| **15** | 同时 Win + Mac + Linux | 端口 9300/9301/9302；`user-data-dir` 三个不同；platform `Win32`/`Linux x86_64`/`MacIntel`；canvas 三值互异；UA 分别 Windows/Linux/Mac | PASS |
| **16** | WebRTC ICE | `{"c":[],"e":null}` —— candidate **0** | PASS |
| **17** | 同环境 open/close 3 轮 canvas | `c80d6036` × 3 轮，`seed=442913566` 恒定 | PASS |
| **18-a** | 连续开 20 页（含弹窗/iframe/worker） | 5/10/15/20 页时 RSS `230060 / 240784 / 249348 / 261220 KB`（线性、无暴涨） | PASS |
| **18-b** | 页数稳定后逐页读 `whorl` | **21/21 `whorl=true`**（20 新页 + 主 tab），0 失败 | PASS |
| **18-c** | 数分钟后复查 | `whorl=true` 21/21；RSS `269320 KB`、线程 28（起始 219132 KB / 29 线程）→ +50MB / -1 线程 | PASS |
| **19-a** | `--load-extension` 两个目录（逗号） | `/tmp/ext-a,/tmp/ext-b` → `a=true b=true`，两个都加载 | PASS |
| **19-b** | 路径含空格 | `/tmp/ext space` → `a=true`（空格不破） | PASS |
| **19-c** | `whorl-inject-ext` + 用户扩展共存 | `whorl=true userA=true`，`chromeKeys` 仍 `["loadTimes","csi","app"]`，`rtId=null` | PASS（互不干扰） |
| **19-d** | `pluginId` 字段是否会真去 `--load-extension` | `PUT {"pluginId":["/tmp/user-ext-a"]}` → 200 但**回读 `pluginId: []`**，cmdline 无对应 flag | 见 ④ P2-3 |

---

## ③ 四轮缺陷演变对照表

| 缺陷 | 第一轮 | 第二轮 | 第三轮 | 第四轮（本轮） | 最终状态 |
|---|---|---|---|---|---|
| canvas 指纹空间 = 2（只有两个哈希） | **P0 未修** | 部分（引入 fpgen） | 全路径互异 | 3 环境 3 值、20 次 createTarget 与主 tab 逐字节一致 | **已修** |
| `verify` 时区自证（自己证自己） | **P0 未修** | 已修（内嵌 tzdata） | 保持 | `TestRealDownloadKernel` 类自证仍在但口径独立；tz 实测 `-300/+420` 正确 | **已修** |
| 假内核下载 | **P0 未修** | 真下载（sha256 + 原子替换） | 保持 | 未复测（超范围，e2e 内 `available` 语义已对） | **已修** |
| N1 弹窗首文档未注入 | — | **P0** | 页面自开路径已修 | 有扩展时 6 条路径全绿 | **已修（有扩展）** |
| N1 外部 `createTarget` 首文档 | — | — | **P0（8/8 裸）** | 有扩展 20/20 绿；**无扩展 11/11 裸** | **主机制已修 / 兜底未修 → 本轮 P0** |
| N2 CLI `open` 注入全失效 | — | **P0** | 已修（前台阻塞） | 前台 + detach 双路径全绿 | **已修** |
| N3 400 校验失败仍落盘 | — | **P1** | 已修（副本校验） | 未复测（超范围，测试仍在） | **已修** |
| N4 e2e `available` 断言错 | — | **P1** | 已修 | e2e 94/0 | **已修** |
| N5 serve 崩溃后注入丢失且无提示 | — | **P2** | 后端已修、UI 零显示 | API + UI 双通道全绿（2 个 alert） | **已修** |
| N6 七锚点小屏塌缩 | — | **P2** | 已修 | anchor 测试 12 个全过 | **已修** |
| N7 文档残留 | — | **P2** | 未修 | README §7 #21 已收录 startupUrl；FEATURES 两处 `#8` 已改 | **已修** |
| P0-1 `startupUrl` 拼成 `--http://…` | — | 存在 | **P0（新发现）** | args / cmdline / 真实导航三处全绿 | **已修** |
| P1-1 `open <id> --detach` 静默忽略 | — | — | **P1** | 立即返回 exit 0，注入有效 | **已修** |
| P1-2 `ReattachAll` 串行 + `PIDAlive` 误判 | — | — | **P1** | 290ms ready / 3.1s 接管 / 假记录清 / 张冠李戴拒 | **已修** |
| P2-1 UI 不显示 `injectionLost` | — | — | **P2** | 徽标真渲染、`role=alert` | **已修** |
| P2-2 缩放三处数据不一致 | — | — | **P2** | inner=outer=client（去滚动条）、`matchMedia` 自洽、API 给 effective* | **已修** |
| P2-3 `Send` 超时返回 nil | — | — | **P2** | `ErrSendTimeout` / `ErrConnClosed` / CDP error 三态可辨 | **已修** |
| testdata `injectinto_test` 只测"发了命令" | — | — | 假绿 | 新增 `TestFallbackExternalCreateTarget`（真浏览器端到端）+ 186 个测试（+20） | **改善，但兜底那条测试是假绿**（见 ⑥） |
| — | — | — | — | **本轮新 P0：无扩展时兜底不执行** | **未修** |

**统计**：三轮累计 17 条（3 + 7 + 7），本轮 **16 条已修、1 条部分修**；新发现 **6 条**（1×P0、1×P1、4×P2）。

---

## ④ 新发现缺陷

### P0 · 兜底路径在 `waiting==true` 时不执行 → 无扩展时首文档永久裸奔

```
源码（internal/launcher/launcher.go:629）
    if !waiting {
        go fallbackInjectCurrentDoc(c, sid, targetType)
    }

实测（干净 serve 52930 + profile 里 whorl-inject-ext 是普通文件，扩展写不出来）
  6/6  Target.createTarget → whorl=false  canvas=38861867  screen=[800,600]
  11/11 同上（另一 serve 52920）
  30s 轮询：仍 whorl=false
  日志 "兜底注入：" 计数：serve-fb=0 / serve-fb2=0 / serve-fb3=0

反证（同一 target 手工 Page.navigate 一次）
  → whorl=true  canvas=bf287fd9  screen=[1366,768]
  ⇒ addScript 已注册成功，只是首文档在建脚本时已经跑完，兜底没补那一次 reload

watch 事件（本轮原始抓包）
  ATTACH type=page waiting=true  url=.../probe.html?via=wt9     ← 走到 !waiting==false 分支，不兜底
  ATTACH type=page waiting=false url=.../probe.html?via=fb2_1   ← 兜底本应执行，但日志为 0
```

**为什么两条路都漏**：
- `waiting==true`：代码认为"暂停住了 → addScript 一定早于首文档"，但实测 `createMs=16~44ms`、`readyState=complete`，**首文档已经提交**。这个假设在有扩展时被扩展盖住，无扩展时立刻暴露。
- `waiting==false`：`go fallbackInjectCurrentDoc` 应该跑，但**日志 0 次**。三种可能需要修者自查：`c.Eval` 在该 session 上失败提前 return、`url == ""` 提前 return、或 `Eval` 探测到 `applied==true`（**但此时页面明明没有 `__fpv1__`**）。

**影响**：与第三轮 P0-2 完全等价（`canvas=38861867 / screen=800x600` 是跨环境相同的宿主真值）。触发条件：`--load-extension` 被内核忽略（本轮实测 `probeExtensionActive` 返回 false 三次）、profile 权限异常、磁盘满、并发写坏（本轮实测到一次）、用户手工删扩展目录。

**为什么判 P0**：README §7.2 明确承诺"内核禁扩展 → 兜底命中"，实现相反；且这条路径一旦触发，**每个新页面**都是裸的，且**无任何日志告警**（`生成注入扩展失败` 有日志，但"兜底也没跑"没有）。

### P1 · Playwright `ctx.newPage()`（about:blank 首文档）不注入

```
3 环境一致：
  ctx.newPage() 后不 goto → whorl=false  canvas=23e61dbc  screen=[800,600]  readyState=complete
  同一环境页面自己 window.open('about:blank') → whorl=true  screen=[1366,768]
```
- 对比基线：裸内核 about:blank = `canvas=23e61dbc / screen=800x600` → **完全相同**。
- 根因：`Target.createTarget({url:"about:blank"})` 走的是"没有任何导航"的路径，扩展的 `match_about_blank` 只覆盖**有 opener 的** about:blank（`window.open()` 那条，实测 true）。无 opener 的顶层 about:blank 在 MV3 里拿不到 content script。
- 影响：Playwright/Puppeteer 的 `newPage()` 默认就是 about:blank，随后才 `goto`。若用户先 `newPage()` 再在空白页里 `evaluate` 采集（常见于"打开空白页先注入 cookie"的自动化流程），读到的就是裸值。一旦 `goto` 就正常。
- 判定 P1（不是 P0：绝大多数自动化会在 goto 之后才采集；但确实是"首个 document"缺口的第三个入口）。

### P2 · `pluginId` 字段写入被静默丢弃（用户扩展冲突面）

```
PUT /windows/win_512d4c_0001  {"pluginId":["/tmp/user-ext-a"]}   → 200
GET /windows/win_512d4c_0001  → "pluginId":[]                    ← 没写进去
```
- 全仓 `pluginId` 只有 `model.go:81`（定义）、`model.go:431`（nil → `[]`）、`server.go:461`（创建时置 `[]`），**零读取、零 setter**。
- 后果：用户在 UI 里配的"插件"永远存不下来，也不会进 `--load-extension`；同时意味着**不存在用户扩展与 `whorl-inject-ext` 的冲突**（因为用户扩展根本装不上）—— 这是一个"用功能缺失换来的安全"。
- 附带：`--disable-extensions-except=<whorl-inject-ext>` 会把用户 profile 里**已有**的扩展全关掉。若用户升级前在 profile 里装过扩展，升级后它们静默消失，无提示。
- 判定 P2。

### P2 · 并发 open 同一 profile 会写坏扩展目录（低概率但静默降级）

```
4 个并发 POST /windows/{id}/open（同一 profile）
  → 日志：[inject] … 生成注入扩展失败（降级为仅 CDP 注入）:
          扩展注入: 替换 manifest.json 失败:
          rename …/manifest.json.tmp …/manifest.json: no such file or directory
  → 该次启动降级为仅 CDP
```
- 根因：`writeFileAtomic` 用**固定文件名** `<path>.tmp`。两个 goroutine 同时 `os.WriteFile(tmp)` → 第一个 `Rename` 成功后，第二个 `Rename` 的源已被移走 → `ENOENT`。
- 已实测出现 **2 次**（`serve-lost3.log:41` 04:03:49、`serve-fb.log` 04:08:33）。第二次并发时 `inject.js` 被写坏成 0 字节也能复现。
- 后果链：写坏 → 扩展装不上或装了个半成品 → `probeExtensionActive` 返回 false → 降级 CDP → **落到 P0-兜底那条不工作的路**。
- 修复：临时文件名加随机后缀（`os.CreateTemp(dir, "manifest-*")`）。
- 判定 P2（并发 open 同一窗口不是常规操作，且服务端有 `already_running` 409 拦截；但 409 是 open 完成后才写 session，竞态窗口存在）。

### P2 · `__fpv1__` 是个可探测的固定全局名

```
有扩展/无扩展差异字段只有一项：window.__fpv1__{seed,timezone,platform,applied,noise,version}
```
- 页面一行 `if (window.__fpv1__) return 'bot'` 即可识别。不是本轮新引入（前几轮就有），但**本轮把它从"注入后才有"变成"每个 document 都有"**，暴露面从"导航后"扩大到"首帧"。
- 判定 P2（所有指纹浏览器都有这个取舍；建议改成不可枚举的 Symbol 或随机名）。

### P2 · README §7.2 表格与实测不符（两处）

| README 声明 | 实测 |
|---|---|
| 「内核禁扩展 / `WithoutExtension()`：CDP 兜底 → **命中**，多两次导航」 | **6/6 + 11/11 全部未命中**，兜底日志 0 次 |
| 「外部客户端 `Target.createTarget`：扩展**命中**、CDP 兜底**命中**」 | 扩展命中（20/20）✓；CDP 兜底**未命中**（`waiting=true` 分支不兜底） |
| 「页面侧无差异（`Object.keys(window.chrome)` / plugins / mimeTypes 与无扩展完全一致）」 | **实测成立**（3 项逐项相同）✓ |

---

## ⑤ 扩展注入风险评估（这是第四轮新增的攻击面）

**结论：扩展方案在"页面可观测面"上是干净的，风险集中在"进程/磁盘侧"和"机制依赖"上。**

### 5.1 页面可观测面（核心检测面）—— 无差异

| 检测项 | 有扩展 | 无扩展 | 差异 |
|---|---|---|---|
| `Object.keys(window.chrome)` | `loadTimes, csi, app` | 同 | **0** |
| `window.chrome.runtime` 存在 | `false` | `false` | **0** |
| `chrome.runtime.id` | `null` | `null` | **0** |
| `navigator.plugins.length` | 5 | 5 | **0** |
| `navigator.mimeTypes.length` | 2 | 2 | **0** |
| 插件名逐项 | PDF Viewer ×5 | 同 | **0** |
| `document.querySelectorAll('script')` | 2（页面自带） | 2 | **0** |
| 自定义全局 | `__fpv1__` | 无 | **1**（见 P2） |

**这点很重要**：MV3 的 `world:"MAIN"` content script **不注入 `chrome.runtime`**（ungoogled 150 实测），所以最经典的"装了扩展"检测（`chrome.runtime.id` 非空）在这里**失效**。比 MV2 或 `externally_connectable` 方案干净得多。

### 5.2 CSP 兼容性 —— 完全免疫（这是相对 CDP 注入的真实优势）

| CSP | 内联脚本 | 扩展注入 |
|---|---|---|
| `script-src 'self'` | 被拦（`cspInline=false`） | **`whorl=true`，canvas 正常伪装** |
| `script-src 'none'; default-src 'none'` | 被拦 | **`whorl=true`，canvas 正常伪装** |

content script 走渲染器自己的注入通道，不受页面 CSP 约束。**CDP 的 `Page.addScriptToEvaluateOnNewDocument` 同样不受 CSP 限制**，但扩展的优势是"不需要连接"。

### 5.3 磁盘 / 进程侧痕迹

| 痕迹 | 实测 | 风险 |
|---|---|---|
| `<profile>/whorl-inject-ext/` 目录 | 存在，`2700`，文件 `600` | **同机其他用户不可读**；但同用户的任何进程可读 |
| 里面有什么 | `inject.js` = `inject.ScriptFor` 原样输出（42KB）+ manifest | **含 seed 派生的完整伪装逻辑**，泄漏 = 泄漏该环境的画布噪声参数 |
| `Default/Preferences` 条目 | 每个 profile 一条 unpacked 记录 | 见下 |
| 扩展 ID | **每 profile 不同**（3/3 互异，路径派生） | **不构成跨环境关联** ✓ |
| `chrome://extensions`（headful） | 显示「**WhorlInject**」 | **可被用户看到**；headless 下不可见 |
| cmdline | `--load-extension=/…/whorl-inject-ext` | **`ps` 可见**，且路径里含 window id → 直接暴露"这是什么产品" |

**`chrome://extensions` 那条值得单独说**：README §23 已诚实声明（"headful 下能看到 WhorlInject"），这是加分项。但结合 cmdline 里的 `--load-extension`，**任何以同用户身份运行的进程都能一眼看出所有环境的注入目录**，进而读 `inject.js` → 拿到 seed + 全部伪装参数 → 反推出该环境的画布噪声。这比页面侧的任何检测都强。建议：`inject.js` 里不要放明文 seed，或改成从环境变量/`--whorl-seed` 传入后立即 unlink。

### 5.4 机制依赖风险

| 风险 | 实测 |
|---|---|
| `--load-extension` 被内核静默忽略 | **本轮遇见 3 次**（`probeExtensionActive=false`），每次都只有日志、无 UI 提示 |
| 内核升级后 MV3 `world:MAIN` 语义变化 | 未测（只有 1 个内核版本） |
| 用户手工删 `whorl-inject-ext/` | 下次 open 会重建；但**运行中**删除不影响已加载的扩展（扩展在内存里） |
| 并发写坏 | **实测 2 次**，见 P2 |
| 扩展 + `--disable-extensions-except` 关掉用户已有扩展 | 无提示（见 P2-pluginId） |
| **兜底不工作** | **本轮 P0** —— 这是最大的机制依赖风险：主机制一旦失效，没有任何后备 |

### 5.5 与 CDP 注入的对比（供交付说明）

| 维度 | MV3 扩展 | CDP 注入 |
|---|---|---|
| 外部 createTarget 首文档 | **命中**（20/20） | 有扩展时被盖住；无扩展时**未命中** |
| 页面自己 window.open | 命中 | 命中 |
| 顶层无 opener 的 about:blank | **未命中**（P1-1） | 命中（addScript 覆盖） |
| CSP 严格页 | 命中 | 命中 |
| `--detach` 后 | **命中** | 失效 |
| 页面可观测痕迹 | 0（除 `__fpv1__`） | 0 |
| 磁盘/进程痕迹 | **有**（目录 + Preferences + cmdline） | 无 |
| 依赖 | 内核不禁扩展 | CDP 连接存活 |
| 失败时的可观测性 | **只有日志**（UI 不显示"扩展没生效"） | 有 `injectionLost` |

---

## ⑥ 假绿审查（任务书第 21 条）

**结论：没有删测试、没有放宽断言；但新增的兜底测试是"用一条失败路径掩盖另一条失败路径"的假绿。**

### 6.1 测试是否被削弱 —— 没有

| 指标 | 第三轮快照 (`/tmp/audit-snap4`) | 本轮现版 | 变化 |
|---|---|---|---|
| `func Test` | 152 | **186** | +34 |
| `t.Fatal/t.Error` 断言 | 733 | **883** | +150 |
| 删除的测试 | — | **0**（`diff` 的 `<` 行为空） | — |
| `gofmt` / `vet` | 空 | 空 | 保持 |

新增的 34 个测试里有针对性很强的：`TestArgsStartupURLIsBare`（钉 P0-1）、`TestDedupeKeepsPositional`、`TestArgsDedupeDoesNotEatSwitchValues`、`TestReattachAllConcurrent`、`TestReattachRejectsPortMismatch`、`TestPIDAliveRejectsInit`、`TestPIDIsChromeForRejectsWrongProfile`、`TestPortOwnerPID`、`TestSendReturnsTimeoutError`、`TestInjectExtReadyRejectsBroken`、`TestExtensionFlagsPairing`。

### 6.2 但 `TestFallbackExternalCreateTarget` 是假绿

```
$ go test ./internal/launcher/ -run TestFallbackExternalCreateTarget -count=1 -v
  [inject] 首个 document 未注入（session=11C714A2），已 reload 一次让补丁生效
  fallback_run_test.go:77: 兜底生效: {"whorl":true,...}
  --- PASS
```

**这条 PASS 来自 `ensureCurrentDocInjected`，不是来自 `fallbackInjectCurrentDoc`。**

- `ensureCurrentDocInjected` 只在 `injectInto` 里对 **`FirstPage`** 调用一次（`launcher.go:507`），即"启动时的那个主 tab"。
- 测试的断言是"`createTarget` 之后 10s 内某次轮询读到 `whorl=true`" —— 它**没有区分是哪个机制让它变 true 的**。
- 我用自己的探针在**同样条件下**（无扩展 + createTarget）得到 **11/11 失败**；差异在于：我的探针用**独立 CDP 连接**开页（与 Playwright 同路径），而测试的 `c.NewPage` 用的是**注入器自己那条连接**。`injectInto` 之前已经把 `targetCreated`/`attachedToTarget` 钩子挂在**自己**的连接上，所以同连接开页时"注入成功"的概率被显著放大 —— 这正是第三轮 ⑥ 指出的"单测只测发了命令、不测生效"的同类问题，只是换了个形式。
- **一条测试通过，掩盖了两条真实失败路径**。这是本轮最需要修者警醒的一点：**兜底路径的正确性至今没有被任何测试真正覆盖**。

### 6.3 其余测试的可信度

| 测试 | 我的判断 |
|---|---|
| `TestReattach*`（4 个） | **可信**：直接断言"假 pid 被清 / 张冠李戴被拒"，我的实测与之吻合 |
| `TestSend*`（3 个） | **可信**：三态语义都断言了，我在真实断连场景下复现了 `ErrConnClosed` |
| `TestArgsStartupURLIsBare` | **可信**：纯函数，且我用 `/args` + `/proc/cmdline` + 真实导航三层验证 |
| `TestInjectIntoUsesWaitForDebugger` 等（5 个） | **测的是"发了命令"**，不是"生效了" —— 与第三轮同样的性质，但**在扩展为主机制后，这个覆盖缺口被扩展掩盖了** |
| `TestExtensionFlagsPairing` | 可信（断言两个 flag 成对出现） |
| `TestFallbackExternalCreateTarget` | **假绿**（见上） |

---

## ⑦ 剩余风险清单（交付时必须向用户说明）

按"用户会踩到"的概率排序：

1. **【高】主机制依赖 `--load-extension`，兜底不工作。** 一旦扩展因任何原因没加载成功（内核策略、profile 异常、并发写坏、用户删目录），**每个新开页面的 canvas/screen 都是裸内核值，且跨环境完全相同**。当前**唯一**的征兆是一行 stderr 日志，UI 完全看不出来（`injectionLost` 只在 serve 重启接管失败时才有）。
2. **【中】Playwright/Puppeteer 的 `newPage()` 空白页是裸的。** 若工作流是"newPage → evaluate 采集"，读到宿主真值。`goto` 之后正常。
3. **【中】`--detach` 后若扩展未生效，注入彻底断且无提示。** CLI 的 detach 分支有 `⚠` 警告（实测有），但只在 `ExtActive()==false` 时打；扩展"启动时生效、运行中被内核禁用"这类场景无覆盖。
4. **【中】同机同用户进程可读 `inject.js`。** 里面有 seed 和完整伪装参数。cmdline 里的 `--load-extension=<profile>/whorl-inject-ext` 直接给出路径。
5. **【中】headful 下 `chrome://extensions` 显示「WhorlInject」。** headless 不可见；有头模式用户一眼能看到。README §23 已声明。
6. **【中】`--disable-extensions-except` 会静默关掉用户 profile 里的已有扩展。** 升级前装过扩展的用户，升级后扩展消失且无提示。
7. **【低】`pluginId` 字段不落库**（P2-3）：UI 上配了也存不下来，"用户自定义扩展"这个功能实际不存在。
8. **【低】并发 open 同一 profile 会写坏扩展目录**（P2-4）：日志有，行为降级为 CDP（进而落到风险 1）。
9. **【低】`__fpv1__` 固定全局名可被一行 JS 探测**（P2-5）：所有 document 都有。
10. **【低】README §7.2 有两行与实测不符**（P2-6）：兜底"命中"是假的。
11. **【低】七锚点缩放导致声明尺寸 ≠ 实际尺寸。** 已通过 `effectiveWindowWidth/Height` + `innerWidth` 不伪造缓解，但用户填 1280×800 得到的实际窗口是 1064×664 —— 对"窗口尺寸必须精确匹配"的场景（如某些风控按 1366×768 校验）仍有偏差。
12. **【信息】`webdriver` 仍可能被检出。** `--enable-automation` 在基线参数里（原产品同样保留），`navigator.webdriver` 的值未在本轮复测（超范围）。这是全系列的历史项，交付说明里应保持既有口径。

---

## ⑧ 交付建议

### 立即（阻塞交付）

1. **修 P0-兜底**：
   - `injectSession` 在 `waiting==true` 分支，`release()` 之后也调 `ensureCurrentDocInjected`（它自带 `applied` 探针，扩展生效时是 no-op）；
   - 排查 `waiting==false` 分支为什么 `兜底注入` 日志 0 次（`Eval` 失败？`url==""` 提前 return？）；
   - **加一条真正覆盖兜底的测试**：用**独立 CDP 连接**（`DialCDP` 再 `NewPage`，不是 `c.NewPage`）开页，断言首文档 `whorl=true`。现在这条测试用的是注入器自己的连接，等于自己测自己。
2. **README §7.2 改成实测口径**，或等第 1 条修完再写。
3. **UI 加"扩展未生效"提示**：`probeExtensionActive` 返回 false 时，窗口行应显示一个与 `injectionLost` 并列的警示（"注入降级：仅 CDP"），不能只在 stderr。

### 尽快（一个迭代内）

4. **P1-1（about:blank）**：`injectSession` 对 `type=page && url=="about:blank"` 且无 opener 的情况，补一次 `Page.addScriptToEvaluateOnNewDocument` + 由调用方首次 `evaluate` 时懒注入；或在 `Target.targetCreated` 阶段就 `attach` 并 `Runtime.evaluate`。
5. **P2-4（并发写坏）**：`writeFileAtomic` 的临时文件名加随机后缀。
6. **P2-3（pluginId）**：要么实现（写进 `--load-extension` 逗号串），要么从 UI 移除并在 README 声明"不支持自定义扩展"。
7. **减小 `inject.js` 的泄漏面**：seed 不明文落盘（用 `--whorl-seed` 传入 + 启动后 unlink，或干脆用内核 `--fingerprint=` 已有机制）。

### 可选

8. `__fpv1__` 改随机名或 `Symbol`。
9. cmdline 里的 `--load-extension` 路径改成不含 window id 的中性目录名（如 `<profile>/.nx`）。
10. 补一个"扩展运行中被禁用"的检测（定时 `probeExtensionActive` 心跳）。

---

## 附：本轮验收环境

- 机器：8 核 / 7.7GiB / Linux x64 / root / 无 DISPLAY（全程 `--headless=new`；headful 测试用 `xvfb-run -a --server-args='-screen 0 1440x900x24'`）
- 内核：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`（`Chromium 150.0.7871.186`）
- 被测二进制：`app/core/bin/whorl`（mtime `12-05 03:44`）
- 探针：`app/probe4/tool/acc4probe`（Go 1.27.4，`gorilla/websocket v1.5.3`，**不 import 被测项目任何包**）
  - 子命令：`srv targets create evalt newdoc attachnew nav hist chrome shot close evalurl webrtc watch`
  - `newdoc` 是 P0-2 的核心口径：`Target.createTarget` 之后**立刻**用 per-target WS 读数，**不 reload、不 attach 注入**
  - `watch` 是 `waiting` 标志的原始抓包（裸 WS，不走项目的 readLoop）
- Playwright 探针：`app/probe4/tool/js/pw-newpage.mjs`（`playwright-core` `connectOverCDP` → `context.newPage()`）
- 复现脚本：`app/probe4/tool/fallback-repro.sh`（无扩展环境 3 次 createTarget + 4s 复读）
- 测试页：`app/probe4/site/{index,probe,strict-csp,sandbox-csp,post,postresult,spa}.html` + `w.js` + `core.js`；`app/probe4/cross/` 跑在 `127.0.0.2:8898`（真跨站）
- 信标：每个探针页在 `document_start` 同步阶段用 `new Image()` 自报 `{hasWhorl,canvas,screen,platform,hwc,tz,chromeKeys,pluginsLen,rtId,…}` → `logs/acc4/beacons.log`（**225 条**）
- 负载：全程 `nice -n 15`；同时最多 3 个内核
- 数据隔离：`data-acc4/`、`data-acc4-fb/`、`data-acc4-fb2/`；`data/` 未触碰（`main-store.json` mtime 仍 `2026-12-04 22:08:37`）
- 收尾：`chrome=0 whorl=0 acc4probe=0`；8899/8898/52900/52920/52930/94xx 全部关闭

---

## 附二：本轮关键证据索引

| 结论 | 证据文件 |
|---|---|
| P0-1 startupUrl 修好 | `/tmp/args1.json`（三套参数）、`/proc/<pid>/cmdline` 第 30 项、`hist` 输出 |
| P0-2 扩展路径修好 | `logs/acc4/beacons.log`（`who=ext9300/9301/9302` 全 `whorl=true`） |
| **P0-兜底未修** | `logs/acc4/serve-fb2.log`（`兜底注入`=0）、`logs/acc4/serve-fb3.log`（同上）、`logs/acc4/fallback-repro.log`、`logs/acc4/watch-fb2.log`（`waiting=true/false` 混合） |
| P1-1 about:blank | `pw-newpage.mjs` 输出的 `aboutBlank` 字段（3 环境均为 `whorl=false/canvas=23e61dbc/800x600`） |
| P1-1 detach 修好 | `logs/acc4/` 中 `已启动 耗时=323ms` + 后续 createTarget `whorl=true` |
| P1-2 ReattachAll 修好 | `logs/acc4/serve-restart2.log`（290ms）、`serve-restart3.log`（`拒绝接管 zz_wrongowner`）、`serve-lost3.log` |
| P2-1 UI 修好 | `/tmp/ui-lost2.mjs` 输出（`bodyHasLost=true`、2 个 `role=alert`）、`logs/acc4/ui-lost.png` |
| P2-2 修好 | `inner=[1064,487] outer=[1064,664] client=[1049,487] mq1280=false mqInner=true` |
| 扩展指纹面 0 差异 | 3 组对照（有扩展 / 无扩展 / 裸内核）逐字段比对 |
| CSP 免疫 | `strict-csp.html` / `sandbox-csp.html` 均 `whorl=true cspInline=false` |
| 并发写坏 | `logs/acc4/serve-lost3.log:41`、`logs/acc4/serve-fb.log`（`替换 manifest.json 失败`） |
| headful 扩展可见 | `chrome://extensions` shadow DOM 读取 → `{"count":1,"names":["WhorlInject"]}` |
| 测试未削弱 | `diff` `/tmp/audit-snap4/core` vs `app/core`：删除 0、新增 34 |
