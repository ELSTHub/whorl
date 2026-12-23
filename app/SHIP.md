# SHIP.md —— Whorl 0.1.0 复刻品 · 最终签收报告

> 注：本文档写于改名之前（旧名 whorl）；现行命令为 `whorl`，环境变量为 `WHORL_*`。

> 签收人：独立校验员 `ship`（**未参与任何实现或修复**，只跑、只读、只记）
> 时间：2026-12-06 00:00–00:50（Asia/Shanghai）
> 被测物：`<repo-root>`，二进制 `app/core/bin/whorl`（15,005,325 B / md5 `148c345471dac4af14cd6db1d9985760`），内核 `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`（499,794,496 B）
> 数据目录：`data-ship`（独立），另做了一次「删掉 `data/` 从零」的干净启动（跑完已还原）
> 证据落盘：`app/evidence/ship/logs/`、`app/evidence/ship/api/`（第十四轮清理时只保留了被引用的关键文件，full 集随 `work/ship` 删除）
> 环境：8 核 / 7.7 GiB / swap 44% / 全程 `nice -n 15~19`、并发 chromium ≤ 2
> **未改动任何代码**（`find app vendor -newermt "2026-12-05 23:58"` = 0 命中）

---

## ① 签收结论

**需修补（Deliverable with 2×P1）。**

不是「不可用」——主链路真的通：干净环境 12 秒起站、建环境→开真 chrome→CDP 读回 8/8 硬指标、creepjs lies 0、canvas 6 环境全互异、两个已修 P0 都真的修住了、`stop.sh` 零残留、`go build -trimpath` md5 逐字节可复现。

但也不是「成品」——按用户真实使用顺序走，有两条**一碰就中**的坑：

1. **账号填表在新开环境上 100% 失败**（默认路径，不是边角情况）；
2. **`go test -race` 有真实数据竞争**（`cdp.go` 的 `c.onEvent` 读写无锁），3 次里挂 1 次。

这两条都属于「用户按按钮就会遇到 / 代码质量清单里明确要求的那一项没过」，因此不能签「成品」。
两条都不需要改架构：一条是「探测函数被页面里的 SVG id 骗了」，一条是加把锁。修完复跑本报告 §② 的 4 与 9 两行即可转签。

---

## ② 12 项结果表

| # | 项 | 结果 | 实测证据 |
|---|---|---|---|
| 1 | 从零开始能否跑起来 | **PASS** | `rm -rf data` 后 `./start.sh --web` → 12s 内 `/health` 200、`index.html` 200、key 自动生成并打进 URL。首启日志只有一条良性警告「CDP 端口 9222 被占，顺延到 9223」（本机有别的 chrome 占着）。`app/evidence/ship/start-clean.log` |
| 2 | 创环境 → 真打开 → verify 8/8 | **PASS** | `POST /windows` → `POST /windows/{id}/open` 200，`elapsedMs=904~3078`，pid 3579302 的 `/proc/<pid>/exe` 真是 `vendor/…/chrome`；`GET /verify` → `fail 0 / total 8`、`hard 8/8`、`elapsed 1134ms`、`ephemeral:false`。`api/open1.json`、`api/verify1.json` |
| 3 | 指纹真实性 | **PASS** | creepjs：`hasCreep:true`、`liedTrue:[]`、`numericLies:0`（4 个分区全 false），`@media` 与 `matchMedia` 同哈希 `e879c8b5`。canvas 6 环境像素哈希 `257303184 / 2837487440 / 88193688 / 1363482144 / 3374450496 / 3378508720` 两两不同，同页连读 `same:true`（抖动关）。`logs/creep3.json`、`logs/cv-win_*.json` |
| 4 | 6 个新域各抽 1 条 | **FAIL（5/6）** | 扩展上传 ✅（`ext_3902d1a31ee2`，cmdline 与 `/args` 均带 `--load-extension=…,data-ship/extensions/<id>`，content script 真跑 → `data-ship-ext=1.2.4`）；RPA ✅（7 步全 ok，1.426s，页面读回 `email=rpa@ship.local / pwLen=11`）；网络三模式 ✅（direct→`--no-proxy-server`；system→`--proxy-server=socks5://127.0.0.1:11081` + 两条 DNS 锁；relay→本地转发器 `socks5://127.0.0.1:34577` + `relayHost=198.51.100.43:443`）；工作空间过滤 ✅（`X-Workspace` 下 6/0/1 三态隔离，viewer 403 / admin 201）；IMAP ✅（`/mail/test` 3 封、`/mail/inbox` 3 封、`extract-code`→`400002`）。**账号填表 ✗** —— 见 §③ P1-1 |
| 5 | 前端 15 路由 × mock=0/1 | **PASS** | 两轮各 15 条，`console error + pageerror = 0 / 0`。mock=1 时 15 条全有内容；mock=0 时 15 条全有真数据（首轮 1.8s 等待下有 5 条还在骨架态，等足 6s 后全部出数据，无报错）。`logs/ui/visit-mock0.json`（`visit-mock1.json` 已随目录删除） |
| 6 | 两个已修 P0 复查 | **PASS** | ①`open` 后连打两次 `verify`：`pid` 前后都是 3579302（不变），`runtime.json` 记录仍在，`status:running`，CLI 也打「复用会话，未关闭（runtime.json 记录未动）」；②非法 zip（`../evil/manifest.json`）→ 后端 400 `invalid_extension`，UI 只弹 **「上传失败 扩展包不合法: … 含路径穿越（..）」**，网络面板 `400 POST /extensions/upload`，页面全文无「已上传」。`api/verify1.json`、`logs/`（ui-upload 输出） |
| 7 | 一键停止 | **PASS** | 两轮 `./stop.sh`：第一轮带 1 个 `serve` + 1 个 `web` + 1 个运行中 chrome，输出「干净 / 无残留」，之后 `ps` 与 `ss` 计数均 0；`runtime.json` 落成 `{"sessions":{}}`。第二轮（仅 serve+web）同样 0 残留。`logs/*.pid` 已清空 |
| 8 | 文档一致性 | **FAIL** | 见 §③ P2-2/P2-3。核对通过的：`46870` 行（29,929 实现 + 16,941 测试）、`428` 个 `func Test`、`=== RUN` **473**（`go test -v | grep -c` 实测）、`94` 条路由（去重后 94）、`67` 个 openapi paths（94 operations）、`15` 个视图文件、`md5` 一致、FEATURES 抽 10 条命令全部真跑 PASS。不符的：FEATURES 自称 **39/25/3**，按表格行数实测 **40/25/3**（26+42=68 行，✅40 🟡25 ⛔3）；README #15 已过期 |
| 9 | 代码质量 | **FAIL** | `gofmt -l .` 空 ✅、`go vet ./...` 干净 ✅、`go test ./... -count=1` 第二次全绿（14 包 ok）✅、**`go test ./... -race` → `WARNING: DATA RACE` + `FAIL TestVerifyReusesRunningSession`** ✗。竞争点：`launcher/cdp.go:142` 读 `c.onEvent`（readLoop goroutine）vs `cdp.go:310 SetEventHook` 写（verify 路径），`onEvent` 字段无锁保护（`grep` 确认没有 `mu` 覆盖它）。单跑 `-run TestVerifyReusesRunningSession -count=3` 复现 1 次。`/tmp/ship-race.log:162-206` |
| 10 | 打包完整性 | **PASS** | 交付物齐：`app/core/bin/whorl`(15MB) / `fpcanvas` / `mailmock` / `vendor/…/chrome`(477MB) / `app/ui`(22 js) / `app/desktop`(36 js) / `start.sh` / `stop.sh` / `DELIVERY.md` / `README.md` / `app/FEATURES.md` / 15 个视图。`du -sh .` = **1.8G**（< 2G 红线）；`vendor` 733M、`artifacts` 348M、`app` 127M。`app/core/whorl` 是历史副本（10MB 同名文件），不影响运行但容易误拷 |
| 11 | 可复现性 | **PASS** | `cd app/core && go build -trimpath -o /tmp/ship-whorl ./cmd/whorl` → md5 `148c345471dac4af14cd6db1d9985760`，与交付二进制**逐字节相同**（含不带 `-trimpath` 的版本也一样，说明没有嵌入路径/时间变量）。DELIVERY §一 的「`find app/core -name '*.go' -newer bin/whorl` = 0」也复核为真 |
| 12 | 主动找茬 | **PASS（找到 6 个）** | P1-1 填表默认路径必失败、P1-2 data race、P2-1 PUT brand 不改 UA（**已修**）、P2-2 OpenAPI 无 requestBody、P2-3 README/FEATURES 数字过期、P3-1 测试偶发 TempDir 清理失败（另附 P3-2 creepjs 判 `puppeteer-extra`，**已诊断+已修**）。详见 §③ |

**合计：PASS 8 项 / FAIL 4 项（第 4、8、9 项 + 第 3 项的旁注）。**

---

## ③ 发现的真实问题（按严重度）

### P1-1 账号填表在「环境刚打开」的默认路径上 100% 失败 ⭐ 最严重

**现象**：新环境 `open` 后页面停在 `chrome://new-tab-page-third-party/`。此时调 `POST /accounts/{id}/fill`（带或不带 `loginUrl`）**必然**返回 502：

```
{"error":{"code":"page_error","message":"表单里一个字段都没找到
（username: selector not found: #email / password: Illegal invocation）；
页面里没有匹配的输入框；页面 URL=chrome://new-tab-page-third-party/"}}
```

三次独立复现：`win_b703fd_0013`、`win_73ae22_0041`、`win_6fa8b9_0042`（custom 平台，带 `loginUrl=http://127.0.0.1:18080/login.html`）全部一致。

**根因（已定位到行）**：`internal/rpa/fillform.go` 的 `hasFormField()` 用「用户名选择器 **或** 密码选择器任一命中」判断页面有没有表单：

```go
expr := `(function(u,p){return !!(document.querySelector(u)||document.querySelector(p))})(...)`
```

而 custom 档的密码候选里含裸 `#password`。Chrome 自带 New Tab 页（Material UI）里**恰好有一个 SVG 元素 `<g id="password">`**（实测 `document.querySelector('#password')` → `{tag:"g", ctor:"SVGGElement", isHTMLInput:false}`）。于是：

1. `hasFormField` 返回 **true** → 跳过「导航到 loginUrl」这一步；
2. 接着 `fillJS` 对这个 `<g>` 调 `HTMLInputElement.prototype` 的 `value` setter → `Illegal invocation`；
3. 用户名那边 `#email` 不存在 → 「一个字段都没找到」。

**为什么这条算 P1 而不是 P2**：这正是**用户最自然的用法**——在 UI 里建个环境、点「打开」、回头点账号行的「填入」。而 UI 的填表弹窗（`views/accounts.js` 的 `openFill`）**只让你填三个选择器，没有 loginUrl 输入框**，所以用户连绕都绕不过去，只能先手动在浏览器里敲地址。文档里「填表 → 页面读回 pwLen:12」的验收证据，全是**先把页面导航到登录页再填**的路径（README §3.2.2 的实测就是 `url:"http://127.0.0.1:18090/login.html"`），默认路径没被覆盖过。

**修复方向（不改架构）**：`hasFormField` 的判据从「选择器命中」改成「命中的元素是 `HTMLInputElement` 且 `offsetParent !== null`」；`fillJS` 里加一句 `if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) return {ok:false, err:'not an input'}`；UI 的填表弹窗补一个「登录页 URL（留空按平台默认）」输入框。

---

### P1-2 `go test -race` 有真实数据竞争（代码质量硬清单未过）

```
WARNING: DATA RACE
Read  at 0x… by goroutine 1287:  launcher.(*Client).readLoop()   cdp.go:142
Previous write at 0x… by goroutine 1281: launcher.(*Client).SetEventHook()  cdp.go:310
                                          launcher.waitLoad()  verify.go:310
                                          launcher.verifyWithClient()  verify.go:284
                                          server.(*Server).handleVerify()  server.go:1322
--- FAIL: TestVerifyReusesRunningSession (0.80s)
```

`Client.onEvent` 是裸字段（`cdp.go:76`），readLoop 每收到一条事件读一次（`:142`），`SetEventHook`（`:310`）在 verify 的 `waitLoad` 里链式替换它。**没有锁**。表现是「偶发」：`-count=3` 复现 1 次，单跑 3 次全过——这种竞争最容易在真实多窗口高负载下变成「verify 偶尔读不到 load 事件 / 挂到超时」，而 `verify` 正是这产品的核心验收动作（`docs` 里「唯一可信判据」）。

**修复方向**：`onEvent` 加 `atomic.Pointer[func(cdpMessage)]` 或复用 `c.mu`；`SetEventHook`/`eventHook` 走同一把锁。

> 注意：`app/FINAL-CHECK.md:25` 与 `:124` 写着「`go test -race ./...` EXIT=0」——本轮实测不成立，说明当时的 race 是在别的改动之前的快照，或者跑的是子集。这条**文档陈述已过期**，一并记在 P2-3。

---

### P2-1 `PUT /windows/{id}` 改 `brand` 不重算 `userAgent`，JS 与 HTTP 头出现品牌分叉

**复现（唯一一个窗口在跑，排除跨环境干扰）**：

```
初始:  brand=Chrome  UA=…Chrome/150.0.0.0 Safari/537.36
PUT {"brand":"Opera","brandVersion":"118.0.0.0"}
之后:  brand=Opera   UA=…Chrome/150.0.0.0 Safari/537.36     ← store 里 UA 没动
open 后:  JS  navigator.userAgent = …Chrome/150.0.0.0       ← 与 store 一致
          服务端收到 User-Agent  = …Chrome/150.0.0.0 OPR/118.0.0.0  ← 内核按新 flag 重算过
          Sec-Ch-Ua              = "Not;A=Brand";v="8", "Chromium";v="150"
```

三处（store / JS / 请求头）**三个值**。根因：`server.go:790` 的 `setStr("brand", &w.Brand)` 只写字段，而 `UserAgent` 是 `fpgen.Apply()` 里按 seed 算出来的（`fpgen.go:1072`），PUT 不走 `Apply`。点一次「随机指纹」（`POST /regenerate`）就自愈——因为 `Apply` 会重算。

**为什么还不到 P1**：`open` 之后服务端看到的头是对的（内核 flag 生效），CreepJS 读 JS 也自洽；矛盾暴露在「JS 说 Chrome、请求头说 OPR」这一对**互相比对**的检测点上。而 README #10 已经写了「UA 品牌与 UA-CH brands 不一致」，所以这条是它那条限制的**加强版**（现在是三处不一致，不是两处），文档口径需要跟着改。

**注意**：新建环境的 UA 与 brand 是**一致**的（`fpgen` 按权重 70/18/6/6 抽档，实测 40+ 个环境里 Chrome 30 / Edge 12 / Opera 5 / Vivaldi 5，UA 尾与 brand 逐一对应）。问题只出在「手动改 brand 不重算」。
**状态：已修（2026-12-06 02:25，见 §附三）。** 修法不是"PUT 时调一次 Apply"（那会换 seed、换整份指纹），而是给 UA 加**判别位**：`model.Window.UserAgentManual`（落盘，不是内存位 —— 参考 `MaxTouchPointsSet` 的教训）。`fpgen` 新增 `DeriveUserAgent(osType, brand, brandVersion)`：UA 文本 = 平台头 + `Chrome/150.0.0.0 Safari/537.36` + 品牌后缀，与 seed 无关。`applyPatch` 检测到 `brand`/`brandVersion`/`osType`/`platformVersion`/`osVersion` 任一出现在补丁里就重算 UA（手工值除外）。`ExpectedOf` 的优先级改为：手工值 > 品牌派生 > `fp.UserAgent` 兜底。
---

### P2-2 `openapi.json` 94 个 operation 全部没有 `requestBody`，`components.schemas` 只有 `Error`

```
operations 94   with requestBody 0
components.schemas = ['Error']
```

`GET /openapi.json` 是本机对外契约（UI 的「查看完整文档」按钮、外部 Agent 靠它接），但里面**没有一个请求体 schema**，只有 summary 一句话 + 401/404 响应。实测按 summary 猜字段会连吃 5 次 400：

| 我按直觉发的 | 后端实际要的 |
|---|---|
| `POST /accounts/{id}/fill {"selectorEmail","selectorPassword","url"}` | `{"windowId","selectors":{"username","password","submit"},"loginUrl","submit","timeout"}` |
| `POST /networks {"relayNode":"sg-relay-01"}` | `{"mode","relay":{"id","host","port","protocol"}}` |
| `POST /mail/config {"useTLS":false}` | `{"tls":false}` |
| `POST /workspaces {"name","type":"team"}` | `{"name"}`（无 type） |
| `POST /workspaces/{id}/members {"userId":"u1","role":"viewer"}` | `{"name":"viewer1","role":"viewer"}`（无 userId） |

**影响**：不致命（`/agent/schema` 那 8 个动作的 JSON Schema 是完整的、能直接用），但「本机 OpenAPI」这张名片名不副实——它是一份**端点清单**，不是可调用的契约。诚实做法要么补 requestBody，要么在页面/文档里写明「参数见源码 / Agent schema」。

---

### P2-3 文档数字与陈述过期（3 处）

| 位置 | 文档说 | 实测 |
|---|---|---|
| `app/FEATURES.md:11` / `DELIVERY.md:71` | **39 ✅ / 25 🟡 / 3 ⛔** | 按表格行数：**40 ✅ / 25 🟡 / 3 ⛔**（§二 26 行 20✅6🟡；§三 42 行 20✅19🟡3⛔） |
| `README.md:432`（限制 #15） | 「`navigator.maxTouchPoints` **恒 0**，设 5 也不生效」 | `PUT {"maxTouchPoints":5}` → 重开 → CDP 读回 **5**。§七 #16 里已经写了「触控点数已修」，**#15 是漏改的旧结论**，两条自相矛盾 |
| `app/FINAL-CHECK.md:25,124` | 「`go test -race ./...` EXIT=0」 | 本轮 `-race` 有 1 处 DATA RACE + 1 FAIL（P1-2） |

另外 `DELIVERY.md` 的「`473` 次 `=== RUN`」「`428` 个 Test」「`46870` 行」「`94/67`」「`15` 视图」「md5 `148c3454…`」**全部复核为真**，这块是可信的。

---

### P3-1 全量 `go test` 偶发 FAIL（清理竞态，不是逻辑错）

首次 `go test ./... -count=1` 挂了一次，唯一失败是：

```
testing.go:1619: TempDir RemoveAll cleanup: unlinkat /tmp/TestOpenFailsWhenCDPHandshakeFails…/profiles/cdp_dead/Default: directory not empty
```

即「测试结束删临时目录时，chrome 还在往里写」。第二次全量跑 14 包全绿，单跑该测试 3/3 过。属于**测试自身的收尾竞态**，不影响产品，但会在 CI 上随机红一次，让人误判。修法：`t.Cleanup` 里先 `Close`/等 `SingletonLock` 消失，或给 `t.TempDir` 换成自己 `MkdirTemp` + 忽略 `ENOTEMPTY`。

### P3-2 creepjs 把本产品的注入扩展认成 `puppeteer-extra`（检测面标记）

同一内核、同一台机、同一 creepjs，只换扩展做 A/B（各起一个独立 chrome）：

| 加载的扩展 | creepjs `Resistance` 段 |
|---|---|
| 本产品的 `whorl-inject-ext` | `extension: **puppeteer-extra**` |
| 同 manifest、`inject.js` 换成空文件 | `extension: unknown` |
| 不加载扩展（裸核） | `extension: unknown` |
**状态：已修（2026-12-06 02:25，见 §附三）。** §③ 当时的机制描述（"patch 组合撞上了 puppeteer-extra 的特征"）方向对，但**落点错了**：不是 patch 组合像 puppeteer-extra，而是栈清污把 V8 内建帧一起删了，导致每个替身 API 都只剩 `failed object toString error` 一条 lie，hash 恰好等于 `55e9b959`（= `hashMini(["failed object toString error"])`），而 `55e9b959` 正是 creepjs `puppeteerExtra` 模板里 19 个字段的值。根因在 `internal/inject/inject.go` 的 `isOwnFrame`（`getFileName() === ''` 判据），不在内核。修法与实测见 §附三。
机制在 creepjs 源码里：当 12 项 prototype 篡改哈希全部命中 `puppeteerExtra` 的已知集合时打这个 tag。所以这是**注入脚本的 patch 组合撞上了 puppeteer-extra 的特征**，不是内核问题。它不进 `lies`（所以 §② 第 3 项的「lies=0」成立），但会让中量级检测站看到一个「这机器上跑着自动化框架」的现成标签。建议把「creepjs 判 puppeteer-extra」补进 README §七（现在那里只写了 headless 38%、字体、UA-CH 三处）。

> 顺带记录一个**不是问题**的观察：同一页面在 `about:blank` 与 `http://` 下 `navigator.userAgentData` 有无不同（安全上下文），README #10 的注解已经正确解释过，本轮复现一致。

---

## ④ 这份成品「能做什么」与「不能做什么」

### 能做什么（5 条，都有本轮实测）

1. **建环境 → 设指纹 → 起真 Chromium → 读回验证**，一条龙。`verify` 8 项硬指标（platform / UA / 核数 / 内存 / 语言 / 时区 + 时区自洽 + 注入标记）全 PASS，耗时 1.1s；`open` 900ms~3s 起进程，`/proc/<pid>/exe` 确认是 vendor 内核而不是宿主 chrome。
2. **多环境指纹真正互异**：6 个环境 canvas 像素哈希两两不同、同页连读稳定；creepjs `lies=0`、`@media` 与 `matchMedia` 同哈希；12 个 locale、时区偏移（含 1 月/7 月夏令时）都自洽。
3. **6 个新域可用**：扩展上传/Web Store 装包并真加载（content script 在页面里留标记）、RPA 7 种动作真跑（含 assert/screenshot）、网络三模式切换真改启动参数（relay 走本机 SOCKS5 转发器）、工作空间隔离 + 角色 + 额度（viewer 403 / admin 201）、IMAP 真收信并提验证码（`400002`）。
4. **本机 HTTP API + 自动化接入**：94 条路由 / Bearer 鉴权 / `/health` 免鉴权；`/agent/schema` 给 8 个动作的完整 JSON Schema（OpenAI tools 视图），外部 LLM 可直接 function calling；`X-Workspace`/`X-Role` 能在一台机器上模拟多空间多角色。
5. **工程卫生到位**：`start.sh` 干净环境 12s 起站、`stop.sh` 零残留（含运行中的 chrome）、AES-256-GCM 存储 + `.previous` 备份、`go build -trimpath` md5 逐字节可复现、`gofmt`/`vet` 干净、46870 行代码 473 个 RUN 全绿。

### 不能做什么（5 条，都是本轮撞到的）

1. **不能过专业反欺诈**。creepjs 仍报 `38% like headless`（裸核 44~50%，属内核固有）且把我们判成 `puppeteer-extra`；UA-CH `brands` 与 `brand` 在 Opera/Vivaldi 档不同步（Chrome/Edge 档同步）；Windows 字体表与真机有差（`check("Helvetica")` 在 windows 档为 `false` 这点是对的，但 `document.fonts.size=51` 与真 Windows 不一致）。定位仍是「能过轻量到中量指纹脚本」。
2. **账号填表的默认路径走不通**（P1-1）。新开环境点「填入」必失败，必须先手动把页面导航到登录页；UI 也没给 loginUrl 入口。Facebook/TikTok 这类靠内置表自动导航的平台能过（实测 facebook `filled:["username","password"]`），**自定义站点不行**。
3. **没有云**：无登录、无计费、无接码、无代理商店；`X-Role` 是演示矩阵不是鉴权（任何客户端设 `X-Role: admin` 就是 admin）；8 个 `*SyncSwitch` 只决定导入导出包的内容，**不是跨设备同步**。
4. **relay 节点不可配置**：三个节点（`sg-relay-01/hk-relay-02/us-relay-03`）写死在 `model/relay_catalog.go`，换节点要改代码重编；同一 `home` 不支持多 `serve` 并发（`runtime.json` 无跨进程 flock）。
5. **OpenAPI 不是可调用契约**：94 个 operation 没有 requestBody，`schemas` 只有 `Error`；「查看完整文档」看到的东西不足以直接发请求。真参数只能读源码或 `/agent/schema`。

---

## ⑤ 给用户的一页速览

```
Whorl —— 值得拿，但先修两条再上线
════════════════════════════════════════════════════════

【一句话】主链路是真的：真内核、真注入、真读回、真隔离。
         两条坑要先填：账号填表的默认路径、cdp 的事件回调锁。

【现在就能干】
  · 批量建环境，设平台/UA/CPU/内存/语言/时区/屏幕/GPU，起真 Chromium
  · verify 8/8 读回自检（1 秒出结果，是唯一可信判据）
  · 多环境指纹互不撞（canvas 6/6 互异，creepjs 0 lies）
  · 扩展装包真加载、RPA 脚本真跑、三档网络真改参数、IMAP 真收信
  · 本机 API + Agent 8 动作，给外部脚本/LLM 直接调

【现在别指望】
  · 过 Akamai/DataDome 这类专业反欺诈（38% like headless，且被判 puppeteer-extra）
  · 自定义站点「点一下就填表」（必须先手动打开登录页）
  · 云团队/计费/接码/代理商店（压根没做，如实写在 README 里）
  · 跨设备同步（8 个开关只作用于导入导出包）

【上手三步】
  1. ./start.sh                      # 桌面壳；无 DISPLAY 自动 xvfb
  2. 浏览器里「新建窗口」→ 填名字 → 保存 → 行内「打开」（约 1~3 秒）
  3. 想要证据：GET /windows/{id}/verify（Bearer key 在启动横幅里）

【已知坑（按会踩到的顺序）】
  1. 新开环境直接点账号「填入」→ 502。先手动切到登录页再点，或走 curl 带 loginUrl
  2. 改完 brand 记得点一次「随机指纹」，否则 UA 与品牌不同步
  3. 想看接口参数：读源码或 GET /agent/schema，别信 /openapi.json 的 summary
  4. go test 偶发红：TempDir 清理撞上 chrome 收尾，重跑即过
  5. 别开两个 serve 指同一个 home

【签收】
  PASS 8 / FAIL 4（第 4、8、9 项 + 第 3 项旁注）
  结论：需修补 —— 修 P1-1（填表探测）与 P1-2（onEvent 加锁）后可转签成品。
```

---

## 附：本轮证据索引

| 类别 | 路径 |
|---|---|
| 干净启动 | `app/evidence/ship/start-clean.log` |
| 建/开/验 | `app/evidence/ship/api/create.json`、`open1.json`、`verify1.json`、`args.json` |
| creepjs（3 次 + 裸核 + 扩展 A/B） | `app/evidence/ship/logs/creep3.json`（`creep3-text.txt` 等全文随 `work/ship` 删除）t`、`iso-9422.txt` |
| canvas 6 环境 | `work/ship/logs/cv-win_*.json`（第十四轮清理已删；结论保留，见本条实测列） |
| UI 15 路由 ×2 | `app/evidence/ship/logs/ui/visit-mock0.json`（`visit-mock1.json` 已随目录删除） |
| P0-1 | `app/evidence/ship/api/verify1.json` + `data-ship/runtime.json`（pid 前后一致） |
| P0-2 | UI 上传输出（`toasts: ["上传失败 …路径穿越…"]`，无「已上传」） |
| P1-1 | `/tmp/ship` 三窗口的 502 响应 + `app/evidence/ship/logs/hff3.json`（`#password` → `SVGGElement`） |
| P1-2 P2-1 | `/tmp/ship-race.log:162-206`；`app/evidence/ship/logs/brand.json`（`brand3.json` / `hdr/` 已随目录删除）on` |
| 测试/构建 | `/tmp/ship-test.log`、`/tmp/ship-test2.log`、`/tmp/ship-race.log`、md5 `148c345471dac4af14cd6db1d9985760` |

> 全部进程已清理（`ps`/`ss` 计数为 0）；`data/` 已还原为原样（`backup-20261205` 等未动）；未改任何代码。

---

## 附二：修复回执（2026-12-06 01:00–01:40，修复工 `fix-ship`）

> 本节由修复方追加，**不改上面任何一条原始结论**（§① 的「需修补」是 00:50 的事实快照）。下面是逐条修完的实测。

| 原条目 | 状态 | 实测 |
|---|---|---|
| **P1-1** 填表默认路径必失败 | **已修** | 新环境停在 `chrome://newtab/`：无 `loginUrl` → **422 `form_not_found`**（不再是 502），message 带 `URL=chrome://new-tab-page-third-party/`；给 `loginUrl` → **200 `filled:["username","password"], navigated:true`**，CDP 读回 `user="ship-fix@example.com" pwLen=13 mirror="ship-fix@example.com"`。两条都在**自定义登录页**上完成（输入框只有 `name="login"` + `autocomplete="current-password"`）。根因已除：`hasFormField` 换成 `probeJS`，命中元素必须是可见 `INPUT`/`TEXTAREA`；流程改为「有 loginUrl 先导航」。UI 填表弹窗加了「登录页 URL（选填）」（截图 `app/evidence/shipfix/ui/fill-dialog.png`） |
| **P1-2** `go test -race` DATA RACE | **已修** | `onEvent` 加 `hookMu sync.RWMutex`；readLoop 用 `eventHook()` 快照读；`SetEventHook` 写锁；新增 `ChainEventHook`（proxyauth 用它做原子链式包装）；`verify.waitLoad` 改走 `waitLoadOnce` 的 waiter 表。`go test -race ./... -count=5` **连跑 3 轮全部 EXIT=0 / 0 处 DATA RACE**（原日志在 `work/shipfix/race/`，第十四轮清理已删；同一批结论另见 `app/evidence/val-deliver/gotest-race.log`）。真机 verify 两次 `fail=0 total=8`、pid 不变 |
| **P2-1** PUT brand 不改 UA | 未在本轮派工单内（本轮只做 SHIP.md 派工的 6 条 + 文档） | 仍存在 |
| **P2-2** OpenAPI 无 requestBody | **已修** | 48 个写操作全部有 `requestBody`，`components.schemas` 23 个 |
| **P2-3** 文档数字过期 | **已修** | FEATURES → 40/25/3；README #15 标为已修；FINAL-CHECK 的「-race EXIT=0」改成实测结果 + 修正说明 |
| **P3-1** TempDir 清理竞态 | **已修** | `tempHome(t)` 自建 + 重试，只忽略 ENOTEMPTY/EBUSY |
| 派工单另加 | **P2-4** `X-Role` 谁设谁是 admin | 加 `WHORL_ALLOW_ROLE_HEADER` 开关，**默认关闭**；关着时头被忽略、按 owner 处理 |
| 派工单另加 | **P2-1'** `POST /windows` 只回 items | 默认单对象 + items 并存，另给 `?shape=single|items` |
| 派工单另加 | **P2-2'** batch 不吃顶层 platform | 已支持（单条优先，非法值 400） |
| 派工单另加 | **P2-3'** mail/config 字段名 | 加 `folder`/`account` 别名 + mailbox 当 username 的消歧 |

**回归**：`gofmt -l .` 空、`go vet ./...` OK、`go test ./... -count=1` 全绿 **479 个 `=== RUN`**（原 474，+5）、`go test -race ./... -count=5` × 3 轮 0 race。creepjs `liedTrue:[] / numericLies:0`、canvas 跨环境互异（`1640973828` vs `-2001398250`）。

**仍未修（不在派工单内）**：P2-1（PUT brand 不重算 UA）、P3-2（creepjs 判 `puppeteer-extra`，仅文档记录）。

---

## 附三：最后两条修复回执（2026-12-06 01:40–02:25，修复工 `last-two`）

> 本节接在 §附二 之后，**不改任何一条原始结论**（§① 的「需修补」是 00:50 的事实快照）。
> 附二 结尾写着「仍未修：P2-1、P3-2」，下面是这两条的实际处置。

| 原条目 | 状态 | 实测 |
|---|---|---|
| **P2-1** `PUT brand` 不重算 UA | **已修** | `PUT {"brand":"Edge","brandVersion":"150.0.0.0"}` → store 的 `userAgent` 变成 `…Chrome/150.0.0.0 Safari/537.36 Edg/150.0.0.0`（含 `Edg/`）；再 `PUT {"brand":"Chrome"}` → 回到 `…Safari/537.36`（无 `Edg/`）。真机 CDP 读回三处同源：store UA == `navigator.userAgent` == 请求头；`navigator.userAgentData.brands` = `[{Not;A=Brand,8},{Chromium,150},{Microsoft Edge,150}]`，与 `Edg/` 自洽。**新增手工值保护**：`userAgentManual` 位（落盘，不是内存位）——手工 PUT 的 UA 在改 brand 时不动；给空串 = 取消手工值并按当前 brand 重算；`regenerate` 会清掉该位 |
| **P3-2** creepjs 判 `puppeteer-extra` | **已诊断 + 已修** | **根因是我们自己的 `isOwnFrame`**，不是内核：`getFileName() === ''` 被当成"注入帧"，而 V8 内建帧返回 `null`（`\|\| ''` 折成 `''`）、页面 CDP eval 帧也是 `''` → 三类帧一起被删 → 栈里一帧不剩（实测 `len: 1`）→ creepjs 的 `failed object toString error` 对每个替身命中 → 19 条 hash 全等 `55e9b959`（= `hashMini(["failed object toString error"])`）→ 命中它的 `puppeteer-extra` 模板。修法：① 脚本带 `//# sourceURL=<随机 sourceTag>` 精确识别注入帧；② 判据不再用空文件名；③ 非法接收者**委托原生 `toString` 抛错**，让 V8 自己给 `at Function.toString (<anonymous>)` / `at Object.toString (<anonymous>)`（与原生逐字节相同），scrub 只把位置换成 `(<anonymous>)`。修后实测：`extension: unknown`、`extensionHashPattern: {}`、`liedTrue: []`、`engine: Blink`。诊断报告 [`app/evidence/last-two/DIAG-P3-2.md`](app/evidence/last-two/DIAG-P3-2.md) |

**回归（本轮实测）**：

| 项 | 结果 |
|---|---|
| `gofmt -l .` | 空 |
| `go vet ./...` | 干净 |
| `go test ./... -count=1` | 14 包全绿，**488 个 `=== RUN`**（原 479，+9） |
| `go test ./... -count=3` | 1464 个 RUN = 488×3，全绿 |
| `go test ./... -race -count=1` | 14 包全绿，**0 处 DATA RACE** |
| creepjs | `lies` 为 0（`liedTrue: []`）、`extension: unknown`（不再是 `puppeteer-extra`） |
| canvas 跨环境 | 文本路径哈希 `2019805238` vs `1173971816` **互异**；同页连读 3 次一致（抖动关） |
| 二进制 | `go build -trimpath -o bin/whorl`，15,134,351 B / md5 `f60432969ee48919f4e0936aac37e972`；`find app/core -name '*.go' -newer bin/whorl` = **0** |

**仍未修（如实记录，已写进 README）**：
- headless 仍报 `38% like headless`（内核固有，README #31b）；
- `webGlRandomSwitch` 仍只存不用（README #16，本轮未动）。
