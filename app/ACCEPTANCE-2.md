# Whorl 第二轮独立验收报告（修复核实）

> 验收员：校验员（**未参与本项目任何环节**，第二轮独立复跑）
> 日期：2026-12-05
> 对象：`<repo-root>`，第一轮判定 FAIL（`app/ACCEPTANCE.md`，3×P0 + 6×P1）
> 原则：**不信任任何修复报告**。全部结论来自本轮亲手执行的命令与自建独立探针输出，不复用项目自身 `verify` 作为唯一口径。
> 数据隔离：`data-acc2/`（另有 `data-acc2-start/`、`data-e2e/` 由脚本自建）。`data/` 未被触碰（mtime 仍为 `2026-12-04 22:58` / `main-store.json` `22:08`）。
> 日志：`logs/acc2-*.log`、`logs/acc2-p01/`、`logs/acc2-p02/`；截图：`app/shots-final/`
> 独立工具（不 import 被测项目任何包）：`<work-dir>/acc2/probe/acc2probe`（Go CDP 客户端）、`<work-dir>/acc2/proxygo/authproxy`（要求 Proxy-Authorization 的本地假代理）、`<work-dir>/acc2/collide/`（canvas 噪声算法独立复算）。

---

## ① 结论

**不通过（FAIL）—— 但性质与第一轮不同。**

三个 P0 在**默认 GUI/serve 路径上确实修好了**，而且不是靠改验收工具自证：canvas 8 环境 8 个互不相同的 hash、时区五个边界值全部正确且 `verify` 与独立 CDP 双口径一致、内核下载真下了 145,806,232 字节且 sha256 对上。这是实质进步，不是包装。

但修复引入了**一个新的 P0 级缺陷**，且它把第一轮的失败形态"所有环境共享同一个指纹"原样搬到了另一条更廉价、网站更容易触发的路径上：

> **任何 `target=_blank` / `window.open` 打开的新页面，第一个 document 完全没有注入** —— 读到的 `canvas=38861867`、`screen=[800,600]`、真实 GPU 字符串。这个 `38861867` 与**裸内核（零注入）基线逐字节相同**，且三个不同环境（Win/Mac、不同 seed、不同屏幕档）的弹窗全部返回**同一个值**。

一个页面里放一个 `target=_blank` 链接就能拿到宿主真机的完整指纹，并把全部环境聚成一簇。第一轮的 P0-1 是"伪装了但指纹空间只有 2"，这一轮是"主页面伪装好了，弹窗直接裸奔"——检测强度上等价，触发成本更低。

同时另一条打开路径 `whorl open <id>`（CLI，README 与 `whorl help` 都列出的正式入口）**注入同样完全失效**：实测 `whorl=false`、`canvas=38861867`、`screen=[800,600]`，连读三次导航均如此。

**判定：三个 P0 = 真修好（限 serve 路径）；七个 P1 = 6 真修好 + 1 部分修好；新增 7 个缺陷，其中 1 个 P0 级；回归不全绿（e2e 1 条 FAIL）。**

---

## ② 逐项结果表

| 编号 | 命令 / 方法 | 输出（真实） | 判定 |
|---|---|---|---|
| **1-a** | `serve` 常驻 + 8 个环境逐个 `POST /windows/{id}/open` → 自建 `acc2probe read -reads 3` | 8 个 hash：`cb185b88` / `ee4fa337` / `af409eaf` / `50482487` / `1b643d8d` / `d9b31041` / `ac6a9f0b` / `c3d323f4`；去重 = **8/8** | PASS |
| **1-b** | 同环境连读 3 次（`canvasRandomSwitch=false`） | 每个环境 3 次完全相同（如 `cb185b88×3`） | PASS |
| **1-c** | `PUT canvasRandomSwitch=true` 后连读 3 次 | `db849f78 / b7ac1efc / 6f2f72d9`（互异）；重开一次 `b2d026ab / 79c9ceac / ed257858`（跨会话也互异） | PASS |
| **1-d** | 逐像素 delta 直方图（`acc2probe` `canvasDeltaHist`） | `c0:-1=5552 c0:-2=137 c0:0=5928 c0:1=1947 c0:2=51 …` —— **-2..+2 五档分布**，不是"全图同一个 ±1" | PASS |
| **1-e** | 独立复算（`collide/`，复刻 mix32/hash3/delta8，不 import 项目） | 8 真实 seed → 8 个不同 hash；1000 连续 seed → **1000 个不同**（零碰撞，优于修复工自述的 999/1000） | PASS |
| **1-f** | `whorl open <id>`（CLI 路径）→ 连读 3 次导航 | `whorl=false`、`canvas=38861867`、`screen=[800,600]`、`mem` 未定义 —— **与裸内核基线完全一致** | **FAIL（新缺陷 N1）** |
| **2-a** | `Asia/Bangkok`：`verify` + 独立 CDP | verify `tzOffset -420 PASS`；CDP 独立读 `{"off":-420,"str":"Sat Dec 05 2026 00:10:22 GMT+0700 (Bangkok)"}`，三者自洽 | PASS |
| **2-b** | 五个边界 | Kiritimati `-840`；St_Johns `210`(1月)/`150`(7月 DST)；Kathmandu `-345`；Lord_Howe `-660`(1月)/`-630`(7月，30 分钟 DST) | PASS |
| **2-c** | `Mars/Olympus` | `verify` exit=**1**，`tzOffset(min)` 与 `时区合法性` **2 项硬 FAIL**；注入层 offset 回 0 但不冒充成功 | PASS |
| **2-d** | `grep -n "inject\." internal/launcher/verify.go` | 只有 2 行注释 + 1 行 `inject.ScriptForFor(w, fp, exitIP)`（第 43 行，仅取注入脚本）。期望值走 `independentTZOffset()` → `time.LoadLocation + Zone()`，**无 `OffsetForTimezone` 调用** | PASS（自证循环已断） |
| **2-e** | `unshare -m` 用 tmpfs 罩住 `/usr/share/zoneinfo` 后再 verify Kathmandu | 仍 `-345 PASS`，8/8 硬指标通过 —— 内嵌 `time/tzdata` 真生效 | PASS（附加证据） |
| **3-a** | `grep -rln sha256 internal/` | `manifest.go` / `download.go` / `kernelapi.go` / `wire.go` / `openapi.go` | PASS |
| **3-b** | `grep -n setInterval app/ui/assets/views/kernel.js` | **0 处 setInterval**；只剩 `setTimeout(()=>tick(jobId), POLL_MS=500)` 轮询真实 job；假阶段串（`正在建立连接`/`42.8 MB`/`131.0.6778.86`）已清除 | PASS |
| **3-c** | `POST /kernel/download {"version":"150.0.7871.186"}` 实测 | 3s 后 `downloadedBytes=23410833 / 145806232 (16.1%)`；终态 `done`、`downloadedBytes=145806232`、`computedSha256=48eff860…` == 清单值；解出 `data-acc2/kernel/…` **733M** | PASS（真下载） |
| **4** | `open` → `kill -9 <pid>` → 再 `open` | 死进程后 `runtime.json` 仍留 pid 2028909；重开 **HTTP 200**（新 pid 2029023，port 9300），`liveSession()` 回收并置 idle | PASS |
| **5** | Playwright 点 `#nav-toggle` 前后量 `.nav` 宽度 | `{"wide":216,"collapsed":56}`；grid `216px 1224px` → `56px 1384px`；`aria-pressed` false→true；再点恢复 216。截图 `app/shots-final/nav-{wide,collapsed}.png` | PASS |
| **6** | 手造 `Default/Cache/MARKER` + `GPUCache/M2` + `KEEP.txt` → open | MARKER/M2 **已删**；`KEEP.txt` 保留；日志 `启动清理 […] 开关=cache 删除了 3 项 / 557698 字节` | PASS |
| **6-b** | 另测 cookie+storage 两项 | `Default/Network/Cookies*`、`IndexedDB` 已删；`Default/Cache/KEEP_MARKER` 未动（开关隔离正确）；日志 `开关=cookie,storage 删除了 7 项` | PASS |
| **7-a** | 7 锚点 → `GET /windows/{id}/args`（screen 1920×1080，窗口 1280×800） | `0,0` / `640,0` / `0,240` / `640,240` / `0,140` / `640,140` / `111,222` —— **7 组互异** | PASS |
| **7-b** | 同环境（screen 1366×768，窗口 1280×800 高于屏幕） | `0,0` / `86,0` / `0,0` / `86,0` / `0,0` / `86,0` / `111,222` —— **只有 3 组**（`maxY` 夹到 0） | **部分（N6）** |
| **8-a** | 本地假代理（要求 Basic 代理认证）绑**正确**密码 | 页面 `PROXY_OK host=acc2target.local path=/page`，代理侧 `200` 计数 +1 | PASS |
| **8-b** | 绑**错误**密码 | 页面显示 `proxy auth required`；407 增量 `+3`（首 2s）后 **20s 内零增长**（`maxAuthAttempts=3` + `CancelAuth` 生效，无无限重试） | PASS |
| **9** | 自己数 FEATURES 状态列 | `✅27 / 🟡18 / ⛔23`，数据行 68 —— 与 `FEATURES.md:124` 声明**完全一致** | PASS |
| **10** | README §7/§7.1 抽查 7 条 | 见 ⑤ 表：7 条中 5 条与行为一致、1 条过宽（#12）、1 条清单不全（#16 漏 `startupUrl`） | 部分 |
| **11** | `gofmt -l . && go vet ./... && go test ./... -count=1` | gofmt 空；vet 空；**9 包全 ok**（1 包无测试），`Test*` 函数 **157**，`=== RUN` **162**，0 FAIL | PASS |
| **12** | `bash app/scripts/e2e.sh` | **PASS 92 / FAIL 1** → `FAIL available 标志不对` | **FAIL（N4）** |
| **13** | `node app/scripts/ui-real.mjs` | **PASS 33 / FAIL 0**；`console error 0 / pageerror 0 / window.__errs 0` | PASS |
| **14-a** | `./start.sh --web` → curl | API 52800 `health 200`、Web 8099 `200`、`/windows` 返回真数据 | PASS |
| **14-b** | `./stop.sh`（有窗口在跑） | `stopped serve`、`ports closed`、`chrome=0`、`serve=0` | PASS |
| **15** | 同时开 Win + Mac | 端口 9300 / 9301；`userDataDir` 不同；`Win32` + `hwc16` vs `MacIntel` + `hwc4`；UA 分别 `Windows NT 10.0` / `Macintosh; Intel Mac OS X 10_15_7` | PASS |
| **16** | `RTCPeerConnection` 收 ICE（Win + Mac 各一次） | 两次均 `{"cands":[],"err":null}` —— candidate 数 **0** | PASS |
| **17-a** | 同环境 open/close 3 轮，每轮读 canvas | `cb185b88` ×3 轮，首 16 字节像素也逐字节相同 → 幂等闸门有效 | PASS |
| **17-b** | 新 tab（`Target.createTarget` 直连带 URL）首个 document | `whorl=false`、`screen=[800,600]`；但在**同一 tab 内再导航一次**即 `whorl=true`、`screen=[1440,900]` → 说明是**首文档竞态/未注入**，非永久失效 | **FAIL（N2）** |
| **17-c** | 页面内 `target=_blank` 链接点击（真实攻击面） | 弹窗 `whorl=false`、`screen=[800,600]`、`canvas=38861867`（= 裸内核基线）。3 个不同环境弹窗**全部** `38861867` | **FAIL（N2，P0 级）** |
| **17-d** | `PUT {"timezone":"Mars/Olympus"}` | HTTP **400** + 正确报错文案；但 `GET` 回读已是 `Mars/Olympus`，**重启 serve 后仍是 `Mars/Olympus`** → 校验在落盘之后 | **FAIL（N3）** |
| **17-e** | `SIGKILL serve` 后同 tab 再导航 | chrome 存活，但新 document `whorl=false`、`screen=[800,600]` → 注入生命周期绑在 Go 进程上 | **FAIL（N5）** |
| **17-f** | 归档：真删一个跑过的环境 | 响应 `profileBytes=3349559`、`archived=…tar.gz`、`profileRemoved=true`；归档 **47875 B / 211 条目**，`tar -tzf` 结构可恢复（`<id>/Default/…`） | PASS（真实） |
| **17-g** | 代理 Fetch 拦截对正常页面的影响（5 张图资源页） | `nav 1531ms`，`ready=complete`，`imgs=[true×5]` → 未阻断、无显著劣化 | PASS（无回归） |

---

## ③ P0/P1 修复核实表

| 条目 | 原缺陷 | 声称修法 | 实测结果 | 判定 |
|---|---|---|---|---|
| **P0-1 canvas** | `jitter()` 丢 index，指纹空间 = 2 | fmix32 三元哈希，1000 seed 得 999 不同 | 8 环境 8 个不同 hash；同 seed 3 读恒定；抖动开则每次不同；delta 五档分布；独立复算 1000/1000 零碰撞。**但** CLI `open` 与弹窗首文档读到裸内核基线 `38861867` | **真修好（限 serve 主路径）**；旁路裸奔见 N1/N2 |
| **P0-2 时区** | 缺表返回 0 + verify 用同一函数算期望 | `LoadLocation` 注入、verify 独立重算、非法时区 FAIL | Bangkok `-420` 三口径自洽；Kiritimati/St_Johns/Kathmandu/Lord_Howe 含 30 分钟 DST 全对；`Mars/Olympus` exit=1 两项硬 FAIL；`grep` 证明 verify 不共用 `OffsetForTimezone`；罩住系统 zoneinfo 后仍正确 | **真修好** |
| **P0-3 内核下载** | 前端 `setInterval` 演 5 段 + 后端明示不下载 | 真下载 + sha256 校验 | 实下 145,806,232 B，sha256 与清单一致，解出 733M；`setInterval` 与假阶段串已清除，UI 每 500ms 轮询真 job；失败/超时/取消路径齐全 | **真修好** |
| **P1-1 进程死后 409** | `already_running` 只查内存 map | 加 PID 探活 | `kill -9` 后重开 200，死记录被回收置 idle | **真修好** |
| **P1-2 侧栏假折叠** | 写 `body[data-nav]`、CSS 读 `.app[data-nav]` | 统一宿主，216→56 | 216 → 56，grid 真变，aria 同步，可恢复 | **真修好** |
| **P1-3 11 个死开关** | 3 清理 + 8 同步只写不读 | 启动清理真删、8 同步=导出过滤 | cache/cookie/storage 三类目标真删且互不越界；导出响应头 `X-Whorl-Types: history,storage` / `X-Whorl-Skipped: bookmarks,tabs,cookies,passwords,indexeddb,session` 随开关变化，包内条目也随之一致 | **真修好** |
| **P1-4 七锚点** | 7 枚举零引用 | 7 组不同坐标 | 1920×1080 下 7 组互异；**1366×768 且窗口 1280×800 时塌缩为 3 组**，与 README #12"七值实测互不相同"的无条件表述矛盾 | **部分修好** |
| **P1-5 FEATURES 统计** | 41/18/9 vs 声明 27/11/8 | 改成 27/18/23 | 自数 `✅27 / 🟡18 / ⛔23`，68 行，与声明一致 | **真修好** |
| **P1-6 README 隐瞒** | §7 漏 5 项实质缺陷 | 补 20 条 | 已补到 20 条、§7.1 10 条；抽查 #10/#11/#14/#15/#18/#19/#20 全部与代码行为一致。**但**仍未覆盖本轮新发现的 3 项（弹窗泄漏、CLI 注入失效、400 脏写），#12 表述过宽，#16 死字段清单漏 `startupUrl` | **部分修好** |
| **P1-7 代理认证** | 无 Proxy-Authorization 处理 | CDP `Fetch.authRequired` | 正确密码 200 通、页面真渲染；错误密码 3 次后 CancelAuth 停止（20s 零增长） | **真修好** |

---

## ④ 新发现的缺陷

### N1（P0 级）· 弹窗/新标签首文档完全未注入，泄漏宿主真机指纹
网站只需一个 `target=_blank` 链接：
```
主 tab : {"whorl":true,  "screen":[1440,900], "canvas":"d8002921"}
弹窗   : {"whorl":false, "screen":[800,600],  "canvas":"38861867"}   ← 与裸内核基线逐字节相同
```
- 三个不同环境（不同 seed / 不同屏幕档 / Win+Mac）的弹窗**全部** `canvas=38861867`、`screen=[800,600]`、`dpr=1`、真实 GPU 串 → **环境间指纹空间重新塌成 1**，与第一轮 P0-1 的后果等价（"所有环境聚成一簇"），只是入口更便宜。
- 根因证据：`Target.setAutoAttach(autoAttach:true, waitForDebuggerOnStart:false, flatten:true)` 返回成功，但自建探针在 4s 窗口内收到的 `Target.attachedToTarget` 事件数 = **0**（plain 与带 `filter` 两种参数都试过）→ `injectInto` 的 auto-attach 钩子从未被触发，新 target 只剩"再导航一次"才被补上（`addScriptToEvaluateOnNewDocument` 只对该 session 后续 document 生效）。
- 同 tab 内第二次导航即恢复（`whorl=true`、`screen` 正确），说明是**首文档缺口**而非永久失效。

### N2（P0 级）· CLI `whorl open` 注入全失效
`README` 与 `whorl help` 都列的正式入口。实测：
```
whorl=false  canvas=38861867  screen=[800,600]  mem=(undefined)
连读 3 次导航：全部一致 → 不是竞态，是根本没注入
```
根因：`injectInto` 通过 CDP 会话下发 `addScriptToEvaluateOnNewDocument`；CLI 进程 `open` 成功后立即退出，CDP 连接断开 → 该 session 的 script 注册被撤销（自建 `sessiontest` 复现：连接 A `addScript` 后 `detachFromTarget` + close，连接 B 重新 attach 导航，标记为 `null`）。`serve` 常驻所以不受影响。验收/自检工具（`verify`）在进程内持有连接，因此**这条路径的问题永远不会被项目自己的 `verify` 发现**。

### N3（P1 级）· `PUT` 校验失败仍落盘（400 脏写）
```
PUT {"timezone":"Mars/Olympus"}  →  HTTP 400 {"code":"invalid", ...}
GET  /windows/{id}               →  timezone = "Mars/Olympus"
重启 serve 后                     →  仍是 "Mars/Olympus"
```
`handleUpdateWindow` 先 `PatchWindow`（已写盘），后 `updated.Validate()`；校验失败只影响响应码。随后该环境 `open` 时注入层走 `timezoneInvalid` 早退，`getTimezoneOffset()` 回落容器真值，制造"offset 与 Intl 不一致"这一强检测信号。

### N4（P1 级）· e2e 断言与"真下载"实现冲突，回归 1 红
`e2e.sh:244` 断言"首行之外所有行 `available:false`"，而 `wire.go:327` 对清单条目恒置 `Available: ready`（清单完整即 true）。在**全新未装内核的 home** 上同样 FAIL → 不是本机环境问题，是断言未随"假下载→真下载"的语义变更更新。

### N5（P2 级）· `serve` 异常终止后，存活窗口的后续 document 失去注入
`SIGKILL serve` 后 chrome 仍在，同 tab 再导航 → `whorl=false`、`screen=[800,600]`。窗口看起来"还在用"，但已经变成裸指纹浏览器，UI 无任何提示。

### N6（P2 级）· 七锚点在小屏/大窗口下塌缩，README 表述过宽
`window 1280×800 > screen 1366×768` 时 `maxY` 被夹到 0，7 组退化为 3 组（`0,0` / `86,0` / 自定义）。代码行为合理（负坐标内核会忽略），但 README #12 写"七值实测互不相同"未限定屏幕条件。

### N7（P3 级）· 文档残留
- `startupUrl` 全仓零消费者（`grep StartupUrl` = 0 处），但 README #16"只存不用"清单未收录。
- `FEATURES.md` 多处交叉引用 `README 限制 #8` 指代 IP 归属地/噪声开关，而 README 现在 20 条里 #8 是"数据目录并发"，编号已漂移。

---

## ⑤ 与 FEATURES / README 的偏差

**FEATURES 统计**：`✅27 / 🟡18 / ⛔23`（68 行）—— 与声明逐条一致，**此项诚实**。第一轮被判"空壳/伪造"的 6 条（canvas、时区、同步开关、启动清理、内核下载、七锚点）在 `FEATURES.md:128` 的升级说明与本轮实测基本吻合（七锚点需附条件）。

**README 抽查 7 条**：

| 限制 | 声明 | 实测 | 判定 |
|---|---|---|---|
| #10 UA 品牌 vs UA-CH `brands` | 尾串改为 `OPR/118.0.0.0` 而 `brands` 仍是 `Not;A=Brand 8 / Chromium 150` | 完全一致 | 属实 |
| #11 8 同步开关 = 导出范围 | 关掉后 `X-Whorl-Types` / `Skipped` 变化 | 头与包内条目均随开关变化 | 属实 |
| #14 装完不切 `KernelPath`，需重启 serve | 装完后同进程仍用 vendor chrome | 实测同进程 open 仍取 `vendor/…/chrome` | 属实 |
| #15 `maxTouchPoints` 恒 0 | 设 5 不生效 | `PUT maxTouchPoints:5` → CDP 读 `0` | 属实 |
| #18 代理 DNS 给 127.0.0.1 开豁免 | `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` | 参数原样出现 | 属实 |
| #19 只支持 PUT，PATCH 405 | — | `PATCH → 405` | 属实 |
| #20 `FingerprintNoise` 不控 core | 翻转前后 core 相同 | `identical_core=true` | 属实 |

**仍未写进 README 的实质缺陷**（本轮新发现）：N1 弹窗首文档泄漏（P0）、N2 CLI 注入失效（P0）、N3 400 脏写（P1）。README 自称"§7 如实 / 不写大概应该"，这三条缺席使其诚实性打折。

---

## ⑥ 最终结论

| 维度 | 结果 |
|---|---|
| 三个 P0（serve 主路径） | **全部真修好**，且经独立工具双口径验证，非自证 |
| 七个 P1 | **6 真修好 + 1 部分**（七锚点小屏塌缩，README 表述过宽） |
| 回归 | **不全绿**：`gofmt`/`vet`/`go test`（9 包 157 函数）全绿、`ui-real` 33/33、start-stop/多环境/WebRTC 全绿；**e2e 92/1 FAIL**（N4） |
| 新增缺陷 | **7 条**，其中 **2 条 P0 级**（弹窗裸奔、CLI 注入失效） |
| 数据隔离 | `data/` 未被触碰；全部实验在 `data-acc2*` |
| 进程清理 | 本轮全部 serve / chrome / 探针 / 假代理已终止，端口 7099/9871/52810/18080 全部关闭 |

**判定：FAIL。**

理由不是"没修"，而是修完之后**信任边界变了**：指纹伪装从"进程级"退化成了"`serve` 进程 + 已被导航过的 document"级。任何一处未被覆盖的 document——`target=_blank` 弹窗、CLI 打开、serve 崩溃后的存活窗口——都直接返回 `canvas=38861867 / screen=800x600 / 真实 GPU` 这一组**跨环境完全相同的宿主真值**。对反爬方而言，这是比第一轮"±1 两种取值"更省事的聚类特征：只要诱导一次弹窗，全部环境与宿主真机一次性对齐。

**修复建议优先级**
1. 把注入下沉到进程级，而不是 CDP 会话级：优先 `--user-data-dir` 内的 `Preferences`/`Local State` 不可行时，改用常驻 helper 或 `Target.setAutoAttach` 的正确参数组合（当前 `attachedToTarget` 事件数 0，需先定位为何不触发）；并给 CLI `open` 加"注入必须活着"的前置校验，失败即报错而不是静默降级。
2. 弹窗首文档做兜底：在 `Page.frameNavigated` 上同步补 `addScript` + reload，或注入一个 `window.open` 包装在子页首次 `DOMContentLoaded` 前自查 `__fpv1__` 缺失并 `location.reload()`。
3. `handleUpdateWindow` 改成"先 Validate 再 Patch"（或 Patch 到副本、校验通过再提交），消除 400 脏写。
4. `e2e.sh:244` 断言改为"首行 `available:false`，其余行 `available` 与 `Manifest` 条目完整性一致"。
5. README §7 补 N1/N2/N3；修正 #12 的适用条件；§7.1 与 FEATURES 的交叉引用编号重新对齐。

---

## 附：本轮验收环境

- 机器：8 核 / Linux x64 / root / 无 DISPLAY（headless=new）
- 内核：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`（499,794,496 B）
- 被测二进制：`logs/acc2-bin/whorl`（**本轮从源码现编**，`md5=9757b6f1…`，与 `app/bin/whorl` 一致；`app/core/bin/whorl` 为旧构建 `a4a0020e…`，差异只在构建时间，行为已抽查一致）
  > 交付清理：`logs/acc2-bin/` 已删（13MB，是可重新 `go build` 的中间产物）；`app/bin/whorl` 现为指向 `../core/bin/whorl` 的软链。复现本轮只需 `cd app/core && go build -o bin/whorl ./cmd/whorl`。
- 浏览器（UI 测试）：playwright `chromium-1255`，`--no-sandbox`
- 负载：全程 `nice -n 15`（e2e/UI 用 `-n 19`），同时最多 1–2 个内核
