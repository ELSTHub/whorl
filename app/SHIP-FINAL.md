# 最终签收 · Whorl（Whorl 0.1.0 复刻）

> 校验员：`final-ship`（**未参与任何实现、修复或前几轮验收**）
> 时间：2026-12-06 02:40–03:10（Asia/Shanghai）
> 基线：`app/core/bin/whorl` md5 `f60432969ee48919f4e0936aac37e972` / 15,134,351 B
> 环境：`--no-sandbox` / `xvfb-run` 等价 / `nice -n 15` / 独立数据目录 `data-fs` / 并发 ≤2 chromium
> 机器：load1 3.8–5.2（8 核，`sysguard` 判「一般」），全程未过载

---

## ① 签收结论

**已修复（2026-12-06 04:00，修复工 `fix-port`）—— 原 P0 阻塞项与 4 条次要问题全部关闭；逐条实测见 ⑥。**

> 下面的 ②–⑤ 是**修复前**的原始签收记录（保留原文以便追溯）——其中 ④「不能做什么」第 1 条与 ⑤「一页速览」的"不合格"都指当时基线，现在已不成立；最新实测见 ⑥。

单条链路是干净的成品：二进制与源码同步、从零起得来、真 Chrome 主链路 8/8、creepjs `liedTrue: []` / `numeric: 0` / `extension: unknown`、canvas 6 环境互异、账号填表 422 语义正确、brand→UA 双向正确、代码质量四件套全绿、15 条前端路由 0 console error。

但**并发打开两个环境会把两个内核放到同一个 CDP 端口上**，实测已造成跨环境的指纹读回串台与账号填表写错页面。对一个「环境隔离」是全部价值主张的产品，这条是硬阻塞，不能带着签收。

---

## ② 10 项结果

| # | 项目 | 结果 | 实测证据 |
|---|---|---|---|
| 1 | 二进制同步 | **PASS** | `find app/core -name '*.go' -newer app/core/bin/whorl` → 0 行；`go build -trimpath -o /tmp/x ./cmd/whorl` 后两个 md5 均为 `f60432969ee48919f4e0936aac37e972`，字节数同为 15,134,351 |
| 2 | 从零跑起来 | **PASS** | `WHORL_HOME=data-fs ./start.sh --web` → API 52800 / Web 8099 均 200，`/health` 返回 `{"ok":true,...}`；`./stop.sh` 报 `stopped serve` / `stopped web` / 「干净 无残留 whorl / electron / 内核 chrome」；按 `/proc/*/exe` 复查 0 个残留，52800/8099 均不可连 |
| 3 | 主链路 create→open→verify→close | **PASS**（单环境） | 新建 `ship-chain`(windows) → open 200（真 chromium 150.0.7871.186，pid/port 齐）→ verify `total 8 / fail 0 / ephemeral false` → close 200，2 s 后该 profile 0 进程。参见 ③-P0：**两个环境同时 open 会失败或串台** |
| 4 | 指纹真实性 | **PASS** | creepjs（真站）：`liedTrue: []`、`numericLies: 0`、`Resistance … extension: unknown`，全页无 `puppeteer`/`puppeteer-extra` 字样；`@media` 与 `matchMedia` 哈希同值（`5489f12d`）；canvas 6 个环境 canvas/像素/measureText 三值**全互异（6/6 unique）**，同环境连读一致 |
| 5 | 账号填表 | **PASS** | new-tab `chrome://new-tab-page-third-party/` 无 loginUrl → **422** `code=form_not_found`，消息含逐字段选择器探测结果 + 「先在内核里打开登录页，或在请求里给 loginUrl」+ 当前 URL；给 `loginUrl=http://127.0.0.1:8971/login.html` → 200 `filled:["username","password"] navigated:true`，页面读回 `email=qa@example.com / pw=Pw-123456` |
| 6 | brand→UA | **PASS** | `PUT brand=Edge` → `userAgent` 尾 ` Edg/150.0.0.0`，且 `userAgentData.brands` = `[{Not;A=Brand,8},{Chromium,150},{Microsoft Edge,150}]`；`PUT brand=Chrome` → UA 尾无 `Edg/`，brands 回 `Google Chrome` |
| 7 | 代码质量 | **PASS** | `gofmt -l .` 空（0 文件）；`go vet ./...` 干净（exit 0）；`go test ./... -count=1` → **15 包 ok / 0 FAIL**、`=== RUN` **488**、PASS 439 / SKIP 4；`go test ./... -race -count=1` → 15 包 ok，`grep -c 'DATA RACE'` = **0** |
| 8 | 前端 15 路由 | **PASS** | playwright 真浏览器跑 15 条路由（windows / windows-new / proxies / network / extensions / accounts / sync / kernel / rpa / workspaces / mail / agent / updates / api / settings）× `?mock=1` 与 `?mock=0`，两轮 **console error 0 / pageerror 0 / requestfailed 0**，每条路由视图都渲染出真实内容（mock=1 显示 12 环境，mock=0 显示 13 环境，即真后端） |
| 9 | 文档数字 | **FAIL** | 顶层四项对得上：94 路由（GET 37/POST 36/PUT 12/DELETE 9）、67 openapi paths、488 RUN、15 包、148 个 .go、443 个 `func Test`、48,950 行、15 视图、二进制 md5/字节数全部为真；`FEATURES.md` 40/25/3 = §二 20✅6🟡 + §三 20✅19🟡3⛔（68 行）也复点正确。**但 10 处次级数字过期**，见 ③-P2-3 |
| 10 | 主动找茬 | **PASS**（找茬本身完成） | 找到 5 条真实问题，其中 1 条阻塞；见 ③ |

---

## ③ 找到的问题（按严重度）

### P0 · 阻塞签收 —— 并发 open 抢同一个 CDP 端口，导致跨环境指纹/操作串台

**现象（两条，同一根因）**

- 两个环境几乎同时 `POST /windows/{id}/open`：
  - 有时一个返回 **500 `injection_unavailable`**（「注入未真正生效：screen=1440x900，期望 1920x1080（宿主真值泄漏）」或「首文档始终没有补丁」），窗口留在 idle；
  - 有时**两个都返回 200，且报告同一个 `port`（9300）**，两个内核都活着（两个 pid）。
- 同端口时的实测后果：
  ```
  A = win_c03969_0010  期望 tz=America/Los_Angeles / 语言 en-US / Chrome
  B = win_b45026_0013  期望 tz=America/Sao_Paulo     / 语言 pt-BR / Edge
  ss -ltnp | grep 9300:
    LISTEN 127.0.0.1:9300  users:(("chrome",pid=3807679,...))   ← A
    LISTEN     [::1]:9300  users:(("chrome",pid=3807751,...))   ← B
  两个内核的启动参数都写着 --remote-debugging-port=9300

  GET /windows/A/verify → fail=4/8，读回的是 B 的 UA(Edg/)、B 的 cores
  GET /windows/B/verify → fail=1/8，读回的是 A 的 en-US / -480
  POST /accounts/{id}/fill {windowId:B} → 200，实际填进 **A 的页面**
  ```
- 同一对窗口并发 10 次：2 次「两个都 200 且同端口」、3 次「一个成功一个 500」、5 次「两个都 500」。串行（一个 close 完再 open 另一个）连跑 6 次全部 `9300 / 9301` 正常。

**根因（读码定位）**：`app/core/internal/launcher/launcher.go:253 pickPort()` 是「bind → 立刻 close → 返回端口」，随后才 spawn chrome，端口在两次调用之间没有任何保留；`profileMu` 是按 profile 分的锁，不同窗口之间不互斥。两个 open 同时探到 9300 是必然竞态。

**为什么算 P0**：产品全部价值是「环境之间互不可见」。这条同时打穿三层——指纹读回、verify 自检、账号填表（把 A 的账号密码打进 B 的登录页）。不是性能问题，是隔离失效。

**用户会怎么遇到**：网页端列表里连点两个「▶ 打开」（两个 click 是各自独立的 async，不排队）；桌面壳调 `/env/open`；外部 Agent 连续 `open_window`。UI 的「批量启动」是串行 `for await`，不受影响——这也是前几轮没撞上的原因。

**建议修法（供修复方参考，本次不改码）**：`pickPort` 改为「拿到端口后保持 listener 不关，把 fd 交给 chrome 之前才释放」不可行（chrome 自己 bind）；实际做法是给端口分配加一个进程级互斥 + 保留表（allocated set，close 时释放），或让 chrome 用 `--remote-debugging-port=0` 从 `DevToolsActivePort` 读回真实端口（最稳）。另把 `[::1]` 与 `127.0.0.1` 双栈绑定也纳入探测。

---

### P1 · 非阻塞但应修 —— 代理新建不校验 host/port，脏数据落库

`POST /proxies {"host":"not a host!!","port":99999}` → **201 Created**，`raw` 存成 `http://not a host!!:99999`。只有事后点「检测」才报错（`invalid character " " in host name`）。用户手抖输错会得到一条永远连不上的代理，且没有任何即时提示。
（校验只到 `host == "" || port <= 0`，见 `server.go:1491`。）

### P2 · 非阻塞 —— 文档次级数字过期（10 处）

顶层关键数字全对，但分包行数与几个文档行数没跟上最后一次改动：

| 位置 | 文档 | 实际 |
|---|---|---|
| `DELIVERY.md:70` README.md 行数 | 786 | **794** |
| `DELIVERY.md:69` START-HERE.md | 84 | **85** |
| `DELIVERY.md:73` app/FINAL-CHECK.md | 236 | **247** |
| `DELIVERY.md:36` server 实现行 | 8,834 | **9,475** |
| `DELIVERY.md:36` server 测试行 | 6,493 | **7,022** |
| `DELIVERY.md:43` rpa 实现行 | 815 | **1,028** |
| `DELIVERY.md:49` cmd/whorl | 1,517 | **1,394** |
| `DELIVERY.md:53` app/ui js 行 | 10,561 | **10,598** |
| `DELIVERY.md:53` api.js 行 | 1,914 | **1,928** |
| `FEATURES.md:118` #34 openapi paths | 29 | **67** |

### P2 · 非阻塞 —— 前端错误页给出不存在的命令

后端连不上时错误框写「在 app/core 目录运行 `go run ./cmd/server`」，但 `app/core/cmd/` 下只有 `whorl` / `mailmock` / `fpcanvas`，没有 `server`（`go run ./cmd/server` 会直接报 `stat cmd/server: no such file`）。位置：`app/ui/assets/views/windows.js:207`。用户照抄会失败。

### P3 · 非阻塞 —— 运行中改配置无 API 侧提示

对 running 窗口 `PUT {"timezone":"Europe/Paris"}` → 200，store 已改，但内核没重启，随后 `verify` 立刻 fail=2/8（timezone 仍 `Asia/Tokyo`），响应体里没有任何「需重启」标记。UI 表单副标题写了「正在运行的窗口需要重启内核才会应用指纹变更」，但走 API / 外部 Agent 的调用方拿不到这个信号。建议 PUT 响应加 `needsRestart: true`。

---

## ④ 能做什么 / 不能做什么

### 能做什么（5 条，均已亲手验证）

1. **一条命令起全套**：`./start.sh --web` 起 Go API（52800）+ 静态站（8099），打印带 key 的可点 URL；`./stop.sh` 收干净（pidfile 优先 + `/proc/*/exe` 精确兜底），不留 whorl / chrome / busybox 残留。
2. **建环境 → 起真内核 → 读回验证**：真 chromium 150.0.7871.186 起得来，`verify` 8 项硬指标（platform / UA / cores / memory / languages / timezone / UA-CH platform / Intl locale + 4 条时区偏移自洽）对得上。
3. **指纹经得起 creepjs**：`liedTrue: []`、`numericLies: 0`、`extension: unknown`，全站无 puppeteer 痕迹；canvas / WebGL / 字体 / 音频按 seed 派生，6 个环境两两互异。
4. **品牌与 UA 一致**：`PUT brand` 改 brand 后 UA 尾与 `userAgentData.brands` **同时**跟着变（Edge → `Edg/` + `Microsoft Edge`），不需要手工改 UA。
5. **账号填表有明确语义**：页面没表单时给 422 + 逐字段探测明细 + 当前 URL；给 loginUrl 就能导航并填进去，密码不回传明文。

### 不能做什么（5 条，均为实测边界）

1. **不能并发打开多个环境**（本条是当前阻塞项）：两个 open 撞同一 CDP 端口，轻则一个 500，重则串台——verify 读别人的指纹、填表写进别人的页面。串行打开正常。
2. **拿不到无头痕迹的完全清白**：creepjs 仍报 `chromium: true`、`38% like headless`（裸内核 44–50%）。这是 vendor 内核 headless 模式的固有信号，注入层改不掉；要更好成绩得走 `--headful-windows`（per-window Xvfb，内存开销更大）。
3. **不改运行中内核的指纹**：running 状态下 `PUT` 只写 store，必须 close 再 open 才生效，且 API 不返回「需重启」标记。
4. **不做多用户鉴权**：`X-Role` / `X-Workspace` 是请求头，本机单用户模型下谁都能自称 owner；没有登录、计费、云同步、代理商店、接码（原版靠 `api.whorl.invalid` 的部分）。
5. **不校验代理输入**：host 里带空格、端口 99999 都能 201 存进去，只在「检测」时暴露；也不会自动纠正。

---

## ⑤ 一页速览（给用户）

```
Whorl 最终签收                2026-12-06 03:10
────────────────────────────────────────────────
结论      不合格 · 仍需修补（1 条 P0 阻塞）
────────────────────────────────────────────────
过了      二进制同步 / 从零启动 / 主链路 / 指纹真实性
          账号填表 / brand→UA / 代码质量 / 15 路由
没过      文档次级数字（10 处，非阻塞）
────────────────────────────────────────────────
阻塞项    并发 open 抢同一 CDP 端口(9300)
          两个内核同端口 → verify 读别人指纹
                          → 填表写进别人页面
          串行打开 100% 正常；并发 10 次里 5 次至少一个失败
          根因 launcher.go:253 pickPort() TOCTOU，无进程级端口保留
────────────────────────────────────────────────
P1        代理新建不校验 host/port（脏数据 201 落库）
P2        文档 10 处行数过期；错误页给不存在的
          `go run ./cmd/server`（应为 ./cmd/whorl）
P3        running 窗口 PUT 无 needsRestart 标记
────────────────────────────────────────────────
回归      15 包 ok / 488 RUN / 0 FAIL / 0 DATA RACE
          gofmt 空 · go vet 干净
二进制    md5 f60432969ee48919f4e0936aac37e972
          15,134,351 B，与源码完全同步
────────────────────────────────────────────────
一句话    单个环境是成品；两个环境同时开就不是。
          修掉端口竞态即可签收，其余 4 条可随下一版带。
────────────────────────────────────────────────
```

---

## 附：本次未覆盖 / 未复现的部分

- 桌面壳（Electron）路径只读了代码与 `start.sh` 逻辑，未在真 X 下起窗口（本机 DISPLAY 环境与上一轮相同，壳本身未经我手）；网页端 `--web` 路径全绿。
- 内核「真下载 / 重装」（`POST /kernel/download`，需外网 + 733 MB）未跑，只验了 `GET /kernel/integrity`（cached，673 文件 / 766 MB，`digest` 与清单 `expectedDigest` 语义不同——前者是目录摘要、后者是归档 sha256，代码注释已说明，不是 bug）。
- 扩展 Web Store 安装、IMAP 真收信、RPA 脚本真跑：未在本轮重跑（前三项在 `ACCEPTANCE-ALL.md` 有实测记录，本轮只确认端点存在且 `agent/schema` 8 动作齐全）。
- 代理出口国家变化（`risk-events`）、relay 三模式：未重跑。

---

## ⑥ 修复记录（2026-12-06 03:05–04:00，修复工 `fix-port`）

> 基线：原二进制 md5 `f60432969ee48919f4e0936aac37e972` → 修后 `066e0ef7f44b456e3f668608646d0482`（15,177,996 B，`find -newer` = 0，与源码同步）。
> ⑤ 里的"不合格"结论是基于修复前基线；下面每条都附实测，据此可重新签收。

### P0 已修 · 并发 open 抢同一 CDP 端口（TOCTOU）

四层防线，逐层可单独失效而不串台：

| 层 | 落点 | 做什么 |
|---|---|---|
| 1 进程内 | `portalloc.go` `allocMu` + `portReserved map[int]string` | 扫描跳过已预留端口，分配即预留，close/失败/进程自退时释放 |
| 2 跨进程 | `<home>/ports/<port>.lock`（`O_CREATE\|O_EXCL`）+ 文件内 pid | 拿到才用；持有者 pid 已死则清残留锁重试；活锁挡住别人 |
| 3 绑定验证 | `verifyKernelPort()` | chrome 起来后三处对齐：`/proc/<pid>/cmdline` 的 `--remote-debugging-port` == 分配值、`/json/version` 的 ws URL 端口 == 分配值、`/proc/net/tcp*` 里该端口的 LISTEN 属于这个 pid。任一不符 → kill + 释放 + 报 `InjectionUnavailable` |
| 4 操作前闸 | `CheckPortOwner()` / `PortOwnerMismatch` | verify、填表（`/accounts/{id}/fill`、agent `fill_account`）、RPA（`run_script`）、截图（`screenshot`）拨号前先确认端口监听者 == 记录 pid；不符拒绝并报 `port_owner_mismatch` |

旧 `pickPort()` 已删除（不是留着不用 —— 留着就会有人再调一次）。

**① 并发 5 环境 × 10 轮实测（真内核，每轮全新 home）**：

```
WHORL_CONC_ROUNDS=10 WHORL_CONC_WINDOWS=5 go test ./internal/launcher -run TestConcurrentOpenDistinctPorts
exit=0，10/10 round PASS，每轮 5/5 open 成功、5 端口互异、5 pid 互异、各自 verify 8/8 硬指标
```

第 5 轮完整数据（`tz` 是该环境**自己的**期望值，串台时这里会变成别人的）：

```
r5_w0  pid=3873025  port=9302  tz=America/Los_Angeles  lang=en-US  hard=8/8
r5_w1  pid=3873024  port=9301  tz=America/Sao_Paulo    lang=pt-BR  hard=8/8
r5_w2  pid=3873027  port=9304  tz=Europe/Berlin        lang=de-DE  hard=8/8
r5_w3  pid=3873026  port=9303  tz=Asia/Tokyo           lang=ja-JP  hard=8/8
r5_w4  pid=3873023  port=9300  tz=Europe/Paris         lang=fr-FR  hard=8/8
```

经 **HTTP API** 的同一场景（`serve` + `data-port`，5 个 curl 并发 `POST /open`）：

```
5 × HTTP 200；pid 3867498/3867500/3867496/3867497/3867499；port 9304/9303/9300/9301/9302
verify 各自：tz=America/Los_Angeles | America/Sao_Paulo | Europe/Berlin | Asia/Tokyo | Europe/Paris，fail=0/8
```

**② 端口归属校验（手工伪造 runtime.json）**：

```
# 5 个内核在跑，把 win_1c805e_0001 的记录 port 从 9304 改成另一个窗口的 9300，重启 serve
[reattach] 拒绝接管 win_1c805e_0001：记录端口 9300 实际由 pid 3867496 监听（记录里的 pid 是 3867498，属另一个窗口）
GET /windows/win_1c805e_0001/verify → HTTP 409
{"error":{"code":"port_owner_mismatch","message":"port_owner_mismatch: 端口 9300 的监听者是 pid 3867496，不是本环境记录的 pid 3867498（拒绝读回/写页面，避免跨环境串台）"}}
```

对照（未被伪造的 `win_f83f55_0003`）：HTTP 200，`port=9300 pid=3867496 fail=0 tz=Europe/Berlin`。

### P1 已修 · 代理 host/port/protocol 不校验

`proxyvalidate.go`：host 非空/无空白与控制字符/≤253/形态合法（域名 label 规则、`[IPv6]`）、port 1–65535、protocol ∈ `http|https|socks5|socks4`（`socks5h` 归一成 `socks5`，空 → `http`）。POST 与 PUT 都过同一把尺。

```
POST /proxies {"host":"not a host!!","port":99999} → HTTP 400
{"error":{"code":"invalid_proxy","message":"host 不能包含空格或控制字符: \"not a host!!\""}}
GET /proxies → {"items":[],"total":0}
POST /proxies {"host":"1.2.3.4","port":8080,"protocol":"socks5h"} → 201，protocol 归一为 "socks5"
```

### P2 已修 · 文档 10 处数字（全部 `wc -l` 实测，不许估）

| 位置 | 旧 | 实测新值 |
|---|---|---|
| `DELIVERY.md:70` README.md | 786 | **794** |
| `DELIVERY.md:69` START-HERE.md | 84 | **85** |
| `DELIVERY.md:73` app/FINAL-CHECK.md | 236 | **247** |
| `DELIVERY.md:36` server 实现/测试 | 8,834 / 6,493 | **9,782 / 7,351** |
| `DELIVERY.md:44` rpa 实现 | 815 | **1,028** |
| `DELIVERY.md:50` cmd/whorl | 1,517 | **1,289** |
| `DELIVERY.md:53` ui js 行 / api.js | 10,561 / 1,914 | **10,606 / 1,928** |
| `FEATURES.md:118` #34 openapi paths | 29 | **67** |

连带实测更新（同一批失效数字）：core 总行 31,959+18,544=**50,503**、`.go` 154（85 实现 + 69 测试）、`func Test` **458**、`=== RUN` **515**、launcher 5,729+3,920、inject 3,471+1,207、fpgen 2,277+1,237、model 1,127+300、rpa 1,028+213、ACC-3.md 317→**318**、二进制 md5/字节数、`-count=3` 1527 RUN。

### P2 已修 · 错误页给不存在的 `go run ./cmd/server`

`app/ui/assets/views/windows.js:207` → 「在项目根目录运行 `./start.sh --web`（或 `./start.sh --serve`）」。

### P3 已修 · running 窗口 PUT 加 `needsRestart`

`PUT /windows/{id}` 的补丁若触碰启动参数相关字段（清单 `launchFieldNames`，来自 `kernel.ArgsCore/ArgsCompat/Env` 真正消费的 Window 字段 + proxyId）且该环境 running：

```
PUT /windows/win_d8a836_0004 {"timezone":"Europe/London"} → HTTP 200
{"needsRestart":true,"changedFields":["timezone"],
 "restartHint":"这些字段只在启动时下发给内核。当前环境正在运行，新值尚未生效；关闭后重新打开（POST /windows/{id}/close → /open）即可应用。",
 "timezone":"Europe/London","running":true,"port":9301}
```

同一环境随后 `verify`：`fail=2`，时区行 `expected=Europe/London actual=Asia/Tokyo pass=false hard=true` —— 证明确实"没重启就没生效"，而调用方现在能从响应里读到这个事实。只改 `remark` 时 `needsRestart` 不出现（信号不许天天喊狼来了）。UI `window-form.js` 同步弹「已保存修改 · 需重启生效」并列出字段名。

### 回归与不破坏项

```
gofmt -l .        → 0 文件
go vet ./...      → exit 0
go test ./... -count=1     → 15 包 ok / 0 FAIL / === RUN 515
go test ./... -race -count=1 → 15 包 ok / grep -c 'DATA RACE' = 0
go test ./... -count=3     → 1527 RUN 全绿
creepjs（新构建，真站） → liedTrue: []、hasPuppeteer: false、extension: unknown
canvas：5 个并发环境 fpcanvas 文字画布哈希 1470684354 / -995318833 / 950960604 / 1362641716 / 738856697（5/5 互异）
verify 探针 canvasHash 在 5 环境相同是设计如此（矩形画布 + 不逐像素噪声 = creepjs lies 0 的前提），文字画布才是互异判据
```

### ⑦ 改动文件

新增：`internal/launcher/portalloc.go`、`portconcurrent_test.go`、`portalloc_test.go`、`internal/server/portguard.go`、`proxyvalidate.go`、`shipfinal_test.go`
改：`internal/launcher/launcher.go`（allocPort 取代 pickPort、绑定验证、Session.claim、killSession/Wait 释放）、`verify.go`（VerifySession 前置 CheckPortOwner）、`adopt.go`（PortOwnerMismatch 类型）、`launcher_test.go`（pickPort 测试换成 allocPort 契约测试）、`internal/server/server.go`（proxy 校验、needsRestart、port_owner_mismatch 映射）、`wire.go`（三个响应字段）、`accounts.go`/`rpa.go`/`agent.go`（操作前端口闸）、`internal/server/shipfinal_test.go`、`ui/assets/views/windows.js`、`ui/assets/views/window-form.js`、`DELIVERY.md`、`app/FEATURES.md`、重建 `app/core/bin/whorl`

### ⑧ 剩余风险

1. **锁按数据目录分命名空间**：同一台机跑两个 `WHORL_HOME` 的两个 serve，锁文件各看各的。此时只剩第 3 层（绑定验证）与 bind 探测兜底 —— 串台仍不可能，但会出现"这两个部署抢同一段端口"的偶发 open 失败。要彻底统一，需要把锁目录挪到 `/run` 或 `/tmp` 下的机器级路径。
2. **`/proc` 不可读时放行**（非 Linux / 权限受限 / 无 `/proc/net/tcp6`）：第 4 层退化成"CDP 探活"，与旧行为等价。这是刻意的 —— 读不到信息就把活环境判死，会让容器里的合法部署全废。
3. **`verifyKernelPort` 的归属查询有毫秒级滞后**：已用 `waitPortOwner` 轮询 3 s 兜住；极慢磁盘上仍可能误杀一次刚起来的内核（表现为 open 失败，不是串台）。
4. **`needsRestart` 的字段清单是手工维护的**：`launchFieldNames` 与 `kernel.ArgsCore` 之间没有编译期耦合，将来新增启动参数若忘了登记，会退回"改了不说"（P3 复发的唯一路径）。清单上方有 grep 命令注释，但这是纪律不是机制。
5. **canvas 探针同值**：`verify` 的 `canvasHash` 在多环境间相同是既定设计（为 creepjs lies 0），跨环境互异性请用 `cmd/fpcanvas` 的文字画布哈希核对；已实测 5/5 互异。
6. 桌面壳（Electron）路径本轮仍未真起窗口；`needsRestart` 的 UI 提示只在 Web 端验过。
