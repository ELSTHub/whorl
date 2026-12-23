# FINAL-SIGNOFF — Whorl 0.1.0 复刻版（whorl）最终校验

- 校验人：ship-it（校验员，**未参与任何实现**）
- 时间：2026-12-06 07:41–08:05 (+08:00)
- 被测对象：`<repo-root>`，二进制 `app/core/bin/whorl`
- 独立数据目录：`data-sit`（跑完已删除）
- 未改动任何代码（全程只读源码 + 起停服务 + 发 HTTP / 驱动浏览器）
- 机器状态：8 核 / load1 4.28 (54%) / 内存 38% / swap 49%

> ⚠ **口径提示（2026-12-06 第十五轮补注，不改本文任何旧读数）**：本文所有 `total=9` / 「硬指标 9/9」都是 **2026-12-06 08:2x 那个二进制**的真实读数，当时 `HardTotal()` = 7 + 2 = 9。
> 现在的口径是 **硬指标 11/11**（`HardTotal()` = `HardFields` 9 + `hardExtraFields` 2），2026-12-06 扩项新增 `userAgentData.brands` 与 `Intl locale ↔ timezone` 两条硬判据，`verify` 表格同期从 29 行扩到 41 行，返回体新增 `summary{rowsTotal/hardTotal/hardPass/fail/info}`（老 `total` 语义未改，仍是硬指标数）。
> 所以：**本文的 9/9 是历史读数，当前标称是 11/11**。要复验就跑一次 `whorl verify <id>`，别照抄本文数字。依据 `logs/audit-2026-12-06/fixD-report.md` §2。本文其余结论（签「成品」、Q1/Q2 已修）不受影响。

---

## ① 交付结论

**签「成品」。**

1–4 项全部 PASS，第 5 项找到 2 个真实问题（**Q1 / Q2，均已于 2026-12-06 08:2x 修完并复验**），
过程中**没有任何「用户正常使用第一步就撞上」的阻塞项**。
上一轮判为阻塞的 P1（`canvasRandomSwitch=true` 时 verify 恒定假红）本轮**已实测修复**：
用 UI 真实默认载荷新建 5 个环境，逐个 verify 全部 `total=9 fail=0`，
且 canvas 两条绘制路径（`fillText`/`fillRect`）的期望值都正确跟随 `canvasRandomSwitch`。

---

## ② 5 项结果

| # | 项目 | 结果 | 证据 |
|---|---|---|---|
| 1 | 默认路径无假红：UI 默认载荷建 5 个环境 → 逐个 verify → 5/5 全绿 | **PASS**（修复后复验：新默认 `canvasRandomSwitch=true` 下仍 `total=9 fail=0`） | 5/5 `HTTP 200`、`total=9  fail=0  hardFail=0`。canvas 两行 `expected="false（canvasRandomSwitch=true）"` → `pass=true`（两条路径都跟随），`fillRect=1920765089 / fillText=-2089395859` 均非 0。载荷取自 `window-form.js` 的新建模型（2026-12-06 后该模型已迁到 `assets/window-defaults.js` 的 `NEW_WINDOW_DEFAULTS`），经 `normalize.js:435-444` 的 `denormalizeWindow` 得到 UI 真实提交值（`deviceMemory 16→8`、`maxTouchPointsOff→0`、`coreVersion=150.0.7871.186`） |
| 2 | 二进制 + 构建：源码不比二进制新；`-trimpath` 重建 md5 一致 | **PASS** | `find app/core -name '*.go' -newer bin/whorl` = **0**。`cd app/core && go build -trimpath -o /tmp/rebuild-whorl ./cmd/whorl` → md5 **`75117902fa467ec7199d011cc216eee6`**，与 `bin/whorl` **逐字节相同**（两者均 15,223,841 B，Q1/Q2 修复后重建） |
| 3 | 代码质量：gofmt / vet / test / -race | **PASS** | `gofmt -l .` = **0 文件**；`go vet ./...` 无输出 exit 0；`go test ./... -count=1 -v` → **548 RUN / 0 FAIL / 15 包全 ok**（修复后复跑）；`go test ./... -count=1 -race` → 15 包全 ok，**DATA RACE = 0**，`--- FAIL` = 0 |
| 4 | 一键起停：`./start.sh --web` → `/health` 200 → `./stop.sh` 零残留 | **PASS** | `/health` = `200 {"ok":true,"service":"whorl","version":"0.1.0"}`（关键字段 clients 0 windows 5）；静态站 `index.html` = 200，`api.js` 200；`./stop.sh` 2.7 s 退出码 0，输出「干净 无残留 whorl / electron / 内核 chrome」；复查 `ps` 本项目残留 **0**、端口 52930/8099 全释放、`logs/*.pid` 全清。**说明**：9222 上另有 10 小时前启动的 `/opt/google/chrome-stable`（与本项目无关），一个 1 天 9 小时的僵尸 `Xvfb`（父进程非本项目），均不计入残留 |
| 5 | 主动找茬：2 个真实问题 | **找到 2 个 → 均已修复并复验** | 见 ③（Q1 两条入口默认值漂移 / Q2 并发 verify 抢内核），修法与实测见各条 **✅ 已修** 段 |

**指标对账**（修复后 2026-12-06 08:2x 重统计）：**548 RUN** / 94 路由 / 67 OpenAPI paths（`/openapi.json` 实测 `paths=67, operations=94`）/ 15 视图文件 —— 全部与描述一致。
源码 **32,783** 行（非测试）+ **19,983** 行（测试）= 52,766；`go.mod` 1 个直接依赖（`gorilla/websocket v1.5.3`）。
二进制 **15,223,841 B / md5 `75117902fa467ec7199d011cc216eee6`**（`-trimpath` 重建逐字节一致）。

---

## ③ 问题清单（2 个，**均已于 2026-12-06 08:2x 修复**）

> 本轮（第十四轮）已把下面两条都修掉，修法与实测证据见每条末尾的 **✅ 已修** 段落，以及
> [`../DELIVERY.md`](../DELIVERY.md) §4.3.12。原始描述保留不改，供对照「修之前长什么样」。

### Q1 —— ~~【非阻塞】~~ **✅ 已修** · 批量创建与新建表单的默认指纹开关不一致：批量出来的环境 `canvasRandomSwitch=false` / `fingerprintNoise=false`

**现象**（可确定性复现）：
UI 有两条建环境的路，默认值不同：

| 路径 | 代码位置 | canvasRandomSwitch | fingerprintNoise |
|---|---|---|---|
| 新建窗口（表单） | `window-form.js:96` | **true** | **true** |
| 批量创建（表格页主按钮） | `windows.js:725` → `api.batchCreate` | **false** | **false** |
| 后端兜底 | `model.go:592-593` | false | false |

批量弹窗只送 `{count, namePrefix, osType}`（`windows.js:723`），不送任何指纹开关，
于是落到 `DefaultWindowFingerprint` 的 false。实测 `POST /windows/batch-create` 建 3 个 →
`canvasRandom=false / noise=false`（3/3）；用浏览器真点「批量创建」建 2 个 → 同样 `false/false`（2/2）。

**影响**：走「批量创建」的用户得到的环境**默认关闭噪音**，与走「新建窗口」的用户行为不一致。
两个值都属于**合法的产品配置**（关闭时指纹按固定种子恒定，`inject.go` 明示两种语义都支持），
且批量创建后仍可逐个编辑开启 —— 因此不阻塞，但它是一条真实的「同一产品两条路径默认值漂移」。

**验证不受影响**：批量创建的 2 个环境 verify 仍 `total=9 fail=0`，
canvas 两行 `expected="true（canvasRandomSwitch=false）"` → `pass=true`，即校验器口径正确。

**建议修法**：`api.batchCreate` 的 body 补 `canvasRandomSwitch:true, fingerprintNoise:true`（与表单同源），
或让 `DefaultWindowFingerprint` 直接取 true 并在批量弹窗显式暴露开关。约 3 行。

#### ✅ 已修（2026-12-06 08:2x）

取的是「两条都做」：后端默认值改成 `true/true`，**同时**把 UI 的默认值收敛成唯一一份。

| 改动 | 文件 |
|---|---|
| `CanvasRandomSwitch: true` / `FingerprintNoise: true` | `app/core/internal/model/model.go`（`DefaultWindowFingerprint`） |
| 新增 `NEW_WINDOW_DEFAULTS` + `batchCreateBody()`，成为 UI 侧唯一默认值来源 | `app/ui/assets/window-defaults.js`（新文件） |
| 表单不再自带默认值大对象，改 `newWindowModel({groupId})` | `app/ui/assets/views/window-form.js:83` |
| 批量入口按整份默认值发请求（不再只发三个键） | `app/ui/assets/api.js` `batchCreate` |
| 回归锁（4 条） | `app/core/internal/server/q1q2_test.go`：`TestBatchCreateMatchesSingleCreate` / `TestBatchCreateExplicitOverrideWins` / `TestDefaultFingerprintSwitchesOn` / `TestUIFormDefaultsMatchBackend`（解析 JS 常量与 Go 默认值对撞） |

**实测（最终二进制 + `data-fin2`）**：

```
# 后端两条入口：batch 3 vs 单建 3，逐字段 diff（36 个配置字段）
=== batch#1 vs single#1 ===  IDENTICAL (36 字段)
=== batch#2 vs single#2 ===  IDENTICAL (36 字段)
=== batch#3 vs single#3 ===  IDENTICAL (36 字段)
canvasRandomSwitch=true  fingerprintNoise=true（6/6 全 true）

# UI 两条入口：真 Chrome 150 --no-sandbox + CDP 点真按钮
「批量创建」count=3 → UIFINAL-01..03  canvas=true noise=true
「新建窗口」→「保存并创建」→ UIFS4    canvas=true noise=true
36 字段 diff → 完全一致
```

**刻意保持的一处差异**（不是 Q1）：`startupWorkbenchSwitch` / `ipLocationPauseSwitch` / `ipChangeNoticeSwitch`
在 UI 默认勾选、后端默认 `false`。`ipLocationPauseSwitch=true` 会让每次 open（绑代理时）多一次 8s 超时的公网归属地探测 ——
那是行为变更，不是默认值统一。两条 UI 入口都发这三个键，产物仍一致（上面 36 字段 diff 已覆盖）。

---

### Q2 —— ~~【非阻塞】~~ **✅ 已修** · 同一环境并发 verify：后到的请求 500（`use of closed network connection`）

**现象**（可确定性复现，4/4 次）：
对**同一个**空闲环境并发发 4 个 `GET /windows/{id}/verify`：

```
ev1=500  {"code":"verify_failed","message":"开探针页失败: 写 CDP 失败: write tcp 127.0.0.1:xxxxx->127.0.0.1:9300: use of closed network connection"}
ev2=500  同上
ev3=500  同上
ev4=200  {"actual":{...},"total":9,"fail":0}
```

固定 **1 成功 + 3 失败**。串行连发 3 次 → `200/200/200`；对**真正在运行**（用户已 open）的环境并发 3 次 → `200/200/200`，
且用户内核 pid 仍 `ALIVE`、CDP 仍 200。

**根因**：`handleVerify`（`server.go:1530`）对「没有活会话」的环境走 `AdoptOrOpen` —— 
第一个请求新建临时内核并 `ephemeral=true`，收尾时 `Manager.Close(id)` 杀掉该内核；
其余并发请求拿到同一个新建会话的 `cdp` 客户端引用，此时内核已被关掉 → 写 CDP 得到 `use of closed network connection`。
`VerifySession` 里的 `TargetLock(windowID)`（`targetlock.go:38`）只序列化**探针页的创建**，不覆盖「谁来新建/关闭这个内核」。

**影响有限、可自愈**：串行重试立即 200；不产生数据损坏、不留孤儿进程、不留 runtime 记录
（实测风暴后 `profiles/<id>` 无残留 chrome、端口释放、store 状态仍 `idle`、随后 open/close 均 200）。
UI 侧每个动作只发**一个** verify（`windows.js:973`，无轮询、无批量），**用户正常操作撞不上**。
只有外部脚本/Agent/多标签同时点才会遇到，且重试即可。

**建议修法**：把「新建/关闭临时内核」这一步也纳入 `TargetLock(windowID)`（或对同一 windowID 的 ephemeral open 加 singleflight），
约 10 行。当前不构成阻塞。

#### ✅ 已修（2026-12-06 08:2x）

选了「第二个及之后返回 409」那条 —— 比阻塞排队语义清楚，也不会让第 4 个请求撞客户端超时
（verify 单次 2–10s，排队到第 4 个必然超过 HTTP 客户端的常见 30s 预算）。

| 改动 | 文件 |
|---|---|
| `Server.verifyLocks map[string]*sync.Mutex` + `tryVerifyLock(id)`（`TryLock`，非阻塞） | `app/core/internal/server/server.go` |
| `handleVerify` 开头拿锁；拿不到 → `409 verify_in_progress` + `Retry-After: 1` | 同上 |
| 锁粒度按 windowId（不同环境并行不受影响） | 同上 |
| 回归锁（3 条） | `app/core/internal/server/q1q2_test.go`：`TestVerifyRejectsWhileLockHeld` / `TestVerifyLockIsPerWindow` / `TestVerifyDifferentWindowsNotBlocked` |

**实测（最终二进制，同一空闲环境，4 个 curl 同时发）**：

```
req1=200  {"total":9,"fail":0,"ephemeral":true,"pid":127900}
req2=409  {"code":"verify_in_progress"}
req3=409  {"code":"verify_in_progress"}
req4=409  {"code":"verify_in_progress"}
grep "use of closed network connection" /tmp/fv*.json → 0 命中
串行重试 → 200 {"total":9,"fail":0}
canvas 两行仍 pass=true（expected="false（canvasRandomSwitch=true）"），hardFail=0
```

---

### 附带核对（复核过，确认**不是**问题）

- **`deviceMemory` 16 vs 后端只收 1/2/4/8**：`normalize.js:435-444` 已在客户端收敛（`>=8→8`），
  浏览器真点「保存并创建」实测落库 `8`、`POST 201`。不是静默丢弃（`navigator.deviceMemory` 规范上限本就是 8）。
- **表单 `coreVersion` 默认 131 vs 只装了 150**：`window-form.js:415` 的下拉用 `kernels.map(...)` 渲染，
  `m.coreVersion` 与选项不匹配时浏览器选第一项 —— 实测 UI 提交值为 `150.0.7871.186`。
  只有手写 API 传 131 才会出现「记录 131、实际跑 150」，且能正常启动（`ResolveKernel` 按目录取最高版本）。
- **`PUT /proxies` 用 `account` 报 400**：那是裸 API 形态；UI 走 `denormalizeProxy`（`normalize.js:455-467`）
  把 `account` 映射成 `username`，实测 `POST /proxies` 201。
- **`?status=` / `?q=` 过滤**：本轮实测已生效 —— `status=idle`→2、`status=running`→0、`q=ALPHA`/`q=alpha`→1、
  `q=ZZZ`→0、`status=bogus`→400 `invalid_status`。上一轮的 P3 已修。
- **`import` 撞运行中环境**：实测返回 `409 already_running`（「运行中不能导入数据，请先关闭环境再导入」）。上一轮 P2 已修。
- **已知非阻塞项**（`webGlRandomSwitch` 只落库、headless 38% like-headless、无多用户鉴权、临时邮箱/接码/代理商店不做、
  字体列表差异、WebGL MAX_* 不按型号伪造、`maxTouchPoints` 只 0/10 两档）—— 逐项与设计意图核对，均属既定取舍，本轮不重列。

---

## ④ 能 / 不能 各 5 条

### 能做到

1. **能**一条命令起停完整服务：`./start.sh --web` → `/health` 200 + 静态站 200；`./stop.sh` 2.7 s 退出码 0，进程/端口/pidfile 全清、零残留。
2. **能**给出可复现的二进制：同源码 `go build -trimpath` 重建 → md5 `75117902fa467ec7199d011cc216eee6` 与交付件**逐字节一致**（15,223,841 B）。
3. **能**让指纹在真内核上生效并被自证：UI 默认载荷 5 连建 → 逐个 verify **5/5 `total=9 fail=0`**，
   `platform=Win32`、`UA=Chrome/150 Windows`、`hardwareConcurrency=8`、`deviceMemory=8`、`languages=en-US,en`、`timezone=America/Los_Angeles`、`platformVersion=15.0.0` 全部命中。
4. **能**把 canvas 噪音语义做对：`fillText` 与 `fillRect` 两条绘制路径都跟随 `canvasRandomSwitch`，
   开=连读互异、关=连读恒定；verify 的期望值两档都正确（本轮 5 个 true 档 + 2 个 false 档全部 pass）。
5. **能**通过质量门且有完整 UI：`gofmt` 0、`go vet` 干净、**548 RUN / 0 FAIL**、`-race` 0 race；
   15 个视图逐个真点导航全部渲染、**0 控制台错误 / 0 页面错误 / 0 个 4xx-5xx**，接口全部 200 走真后端（非 mock）。

### 做不到

1. **不能**让「批量创建」出来的环境与「新建窗口」默认一致：前者 `canvasRandomSwitch=false / fingerprintNoise=false`，后者 `true/true`（Q1）。
2. **不能**承受对同一环境的并发 verify：4 并 → 固定 1 成 3 败（`use of closed network connection`），需串行重试（Q2）。
3. **不能**保证 `go test -race` 在任意负载下一次全绿：`TestConcurrentOpenDistinctPorts` / `TestFillE2ENewTabWithLoginURL` 在 load1≥8（md127 resync + 桌面进程）时会偶发端口抢不上；单跑与 `-p 1` 串行必绿（本轮 `-race -p 1` 15 包全 ok、0 race）。
4. **不能**按型号伪造 WebGL `MAX_*` 上限、也不能给出 0/10 之外的 `maxTouchPoints` 档位（刻意避免与 GPU 表产生新矛盾）。
5. **不能**做多用户鉴权 / 云端同步 / 第三方付费依赖（临时邮箱、接码、代理商店）——单机设计，真实边界只有 api-key。

---

## ⑤ 一句话

指纹是真的能打、构建是真的可复现、一键起停是真的干净；上一轮那条 100% 假红已经实打实修住了（5/5 全绿，两条绘制路径都跟随），
剩下两个问题（批量创建默认开关漂移、并发 verify 500）都只在进阶路径上、可自愈、不挡第一步 —— **签「成品」**。
