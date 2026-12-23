# 全功能验收报告 · ACCEPTANCE-ALL

> 验收员：`full-accept`（独立校验员，**未参与任何实现**）
> 时间：2026-12-05 21:14 – 22:30（Asia/Shanghai）
> 对象：`app/core/bin/whorl`（14,971,797 B，21:14 重建）+ `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
> 数据目录：`data-all`（独立，不碰 `data/`）、`data-all-cli`、`data-risk`、`data-bug`（定向复现用）
> 环境：8 核 / load1 2.8–3.3 / mem 36–37% / 每站间隔 ≥3s / 同时最多 2 个 chromium
> 原则：**如实报，不美化**。下面每一条都贴了真实输出片段，证据文件在 `logs/acc-all/` 与 `app/evidence/acc-all/`。

---

## ① 结论

**可以交付，但文档必须先回写。**

- 6 个新增功能域**全部真跑通**：指纹补全 6/6、扩展系统 4/4、账号池+RPA 4/4、网络层 4/4、工作空间/邮件/Agent 4/4。**零空壳**（UI 没有一处调不存在的端点）。
- **已有能力没被破坏**：`gofmt` 0 差异、`go vet` 0 告警、`go test ./...` 15 包全绿（459 个测试用例跑完）、creepjs **lies 0**、canvas **6/6 互异**、`verify` 硬指标 **8/8**、`start.sh --web → curl → stop.sh` 干净。
- **但**：本轮代码（19:12–20:58）全部晚于文档定稿（18:32–18:42），`FEATURES.md` 有 **20 条状态过时**、1 条 ✅ 的验证命令**根本不存在**；`README.md` 有 **3 条反向否定**（说"工作空间未做""accounts 只存不用""relay 无出口"）；`DELIVERY.md` 对 6 个新域 **0 覆盖**。
- 另外查出 **2 个 P0 产品缺陷**（不在文档层）：`verify` 撞上运行中的环境会把 runtime 记录删掉并留下**孤儿 chromium 占死 profile**；扩展上传/商店安装/账号/脚本四类写操作在**后端 400 时 UI 照样弹"成功"**（已用真后端复现）。

---

## ② A–H 各节结果表

### A. 回归（确认没破坏）

| # | 项 | 期望 | 实测 | 判 |
|---|---|---|---|---|
| A1 | gofmt / vet / test | 全绿 | `gofmt -l .` → **0 个文件**；`go vet ./...` → **exit 0**；`go test ./... -count=1` → **exit 0，15 包 ok / 2 包 no test files，`=== RUN` 459 次，414 个 Test 函数 / 61 个 _test.go** | ✅ |
| A2 | creepjs lies | 0 | 2 次独立跑（Windows en-US / Windows de-DE）：`numericLies:0`、`liedTrue:[]`、`canvas2d/canvasWebgl/timezone/offlineAudioContext` 四节 lied 全 false | ✅ |
| A3 | canvas 6 环境互异 | 6/6 | browserleaks `/canvas` 逐个读 Signature：`A141FFD5…` `E18CD265…` `17E059B4…` `44270EFE…` `567ECE53…` `8530530F…` → **6 个全不同**，6 个页面都报 `uniqueness 100%` | ✅ |
| A4 | verify 硬指标 | 8/8 | `硬指标（platform/UA/核数/内存/语言/时区）：8/8 通过` | ✅ |
| A5 | start.sh --web → curl → stop.sh | 干净 | `/health` 200 → `{"ok":true,...}`；`index.html` 200 / `assets/app.js` 200；`./stop.sh` → `stopped serve`, `stopped whorl serve`×2, `干净 无残留`，`ss` 端口无监听 | ✅ |

**A 的两个"软失败"（都不是产品缺陷，是 verify 的口径错，见 ③ P1-4/P1-5）**：

```
Intl locale                fi-FI        fi        fail
getBoundingClientRect().top ≈17 且带小数  17      fail
```

---

### B. 指纹补全 6 项

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| B1 | maxTouchPoints 10 | `PUT {"maxTouchPoints":10}` → 回读 `10`；CDP `navigator.maxTouchPoints` → **10** | ✅ |
| B2 | speechSynthesis | Windows/en-US：`getVoices().length=8`，**8 条全是 `Microsoft *`**（David/Hazel/Huihui/Haruka/Hedda/Hortense/Helena/Irina），`first.lang=en-US localService=true default=true`；de-DE 环境首条自动变 `Microsoft Hedda - German (Germany)`、`lang=de-DE` → **与 OS/locale 匹配**。`onvoiceschanged` 与 `addEventListener('voiceschanged')` **各触发 7 次**（FIRE_AT 重放语义生效），`earlyLen=8 earlySameAsNow=true` | ✅ |
| B3 | navigator.gpu | 存在；`requestAdapter().info = {vendor:"nvidia", architecture:"ampere"}`；同一页 WebGL `extVendor=Google Inc. (NVIDIA)`、`extRenderer=ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU …, D3D11)` → **同源** | ✅ |
| B4 | 字体 | `check('Segoe UI')=true`、`check('Helvetica')=false`、`document.fonts.size=51`；`measureText` 8 个族 **8 个互异宽度**（Arial 254.974 / Tahoma 307.462 / Consolas 208.291 / …） | ✅ |
| B5 | geolocation | allow+manual(37.7749,-122.4194) → `perm=granted`、`{lat:37.7749, lon:-122.4194, acc:30}`；切 deny 重开 → `perm=denied`、`{code:1, message:"User denied Geolocation"}` | ✅ |
| B6 | 搜索引擎 | `PUT {linkEngine:"linkEngineBing", startupUrl:""}` → 回包 `startupUrl:"https://www.bing.com"`、`searchEngine:"bing"`；`/args` 含 `--fingerprint-search-engine=bing` + 末位 `https://www.bing.com`；真开内核后 CDP `/json/list` → `{"url":"https://www.bing.com/","title":"搜索 - Microsoft 必应"}` | ✅ |

---

### C. 扩展系统

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| C1 | 上传 zip | `POST /extensions/upload`（multipart）→ `{ok:true, filename:"accdemo.zip", files:2, sizeBytes:463, ext:{id:"ext_915c2dbbced8", name:"AccDemo Ext", version:"1.2.3", source:"upload"}}`；`GET /extensions` → `total:2` 含它 | ✅ |
| C2 | 绑到环境 → 进 `--load-extension` → 页面真加载 | bind 后 `/args` 与 `/proc/<pid>/cmdline` 都出现 `--load-extension=…/whorl-inject-ext,/…/extensions/ext_9a4d87250312`；页面读回 `document.documentElement.getAttribute('data-accdemo-ext') = "1.2.4"`（content script 真跑）；同时注入链没坏：`platform=Win32 / langs=["de-DE","de"] / screen=[1920,1080] / tz=Europe/Berlin` | ✅ |
| C3 | Web Store 真下载 | `POST /extensions/webstore {"id":"fmkadmapgofadopljbjfkapdkoienihi"}` → HTTP 200，`name:"React Developer Tools" version:"8.0.0" size:"2.3 MB" files:61`，`httpStatus:200`，`url: https://clients2.googleusercontent.com/crx/blobs/…FMKADMAPGOFADOPLJBJFKAPDKOIENIHI_8_0_0_0.crx`，耗时 1.8s | ✅ |
| C4 | 路径穿越 zip | `../evil-outside.txt` → **400** `{"code":"invalid_extension","message":"扩展包不合法: 条目名 \"../evil-outside.txt\" 含路径穿越（..）"}`；`/tmp/abs-owned.txt` → **400** `"是绝对路径"` | ✅ |

---

### D. 账号池 + RPA

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| D1 | 建账号 / 批量导入 / 绑定 | 建 → `acc_c0e751`（`hasPassword:true`，**响应不回传明文密码**）；批量 4 条 → `imported:3, skipped:1, skippedDetail:[{index:2, reason:"username 为空"}]`；绑定 → `boundWindowIds:["win_5c4b66_0001"]`，`GET /windows/{id}/accounts` → `total:1` | ✅ |
| D2 | 填表到本地登录页 | `POST /accounts/acc_c0e751/fill` → `{ok:true, filled:["username","password"], url:"http://127.0.0.1:18090/login.html"}`；**页面读回** `{"email":"acc-demo@example.com","password":"Sup3rSecret!","pwLen":12}` | ✅ |
| D3 | RPA 3 步 | `run_310829` → `status:"success"`，5 条日志齐全：`run 开始执行（3 步，stop）` / `navigate ok http://127.0.0.1:18090/login.html` / `assert ok true` / `eval ok "AccTest Login"` / `run 执行完成，共 3 步，耗时 474ms`；`/runs/{id}/logs?after=0` → `next:5, logsTotal:5` | ✅ |
| D4 | 失败：stop vs continue | stop → `status:"failed"`、`error:"断言不成立（… 求值得到 false）"`、末条 `第 1 步失败，按 stop 策略中止`（第 2 步**没跑**）；continue → 第 1 步 `ok:false`，第 2 步照跑 `value:"after-fail"`，末条 `执行完成，共 2 步` | ✅（语义见 ③ P2-4） |

---

### E. 网络层

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| E1 | 三模式参数 | **direct** → `--no-proxy-server`（窗口绑了 socks5 也**不认**）；**system** → `--proxy-server=socks5://127.0.0.1:11081` + `--dns-over-https-mode=off` + `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1`（source=`bound-proxy`）；**relay** → `--proxy-server=socks5://127.0.0.1:38211`（本地转发器，`source=relay-local, relayHost=127.0.0.1:11080, target=socks5://127.0.0.1:11081`）+ 同上两条 DNS 锁 | ✅ |
| E2 | relay 真连通 | 自建 SOCKS5 两跳 + 回显 HTTP 服务：`curl --socks5-hostname 127.0.0.1:38211 http://127.0.0.1:18080/relay-path` → **200** `{"ok":true,"path":"/relay-path",…}`；relay 端日志 `[socks5 #3] CONNECT 127.0.0.1:11081`，target 端日志 `[socks5 #1] CONNECT 127.0.0.1:18080` → **两跳都真过** | ✅ |
| E3 | 归属地变化 | 假 ip-api 按请求轮换 CN→US：`risk-check` #1 → `baseline:true, to:"CN"`；#2 → `{from:"CN", to:"US", warning:{type:"ip_country_changed", message:"出口国家变化：CN → US", notice:true}}`；`GET /windows/{id}/risk-events` → `count:1`；**open 路径也带**：reset 结构后 open 回包 `warning:{type:"ip_country_changed", from:"CN", to:"US", exitIp:"203.0.113.4"}` | ✅ |
| E4 | arrange 4 窗口 2×2 | `{ok:true, reason:"已排列 4 个窗口", columns:2, rows:2, count:4}`，grid = `(0,0,960,540) (960,0,960,540) (0,540,960,540) (960,540,960,540)`；4 个窗口 `cdpWindowId` 各不相同，`readBack` 全部等于目标 bounds（`windowState:"normal"`） | ✅ |

---

### F. 工作空间 + 邮件 + Agent

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| F1 | 2 workspace 过滤 / 额度 403 | default 见 `A-win`；B 见 `B-only`；跨空间按 id → **404**（不是 403）；B 额度 max=1 再建 → **403** `{"code":"quota_exceeded","message":"该团队窗口额度已满，请切换团队或变更套餐","quota":{…}}`；批量建 2 条**一条都没写**（count 仍 1） | ✅ |
| F2 | 角色矩阵 | viewer：`POST /windows`→403「viewer 角色是只读的」，`GET /windows`→200；operator：`PUT /settings`→403「没有 settings.write 权限」，`POST /windows`→**201**；admin：`DELETE /workspaces/{id}`→403「没有 workspace.delete 权限」，`POST /workspaces`→**201** | ✅ |
| F3 | GET /updates 真扫描 | 空库：3 项 `available:""` + notes 写明"清单不存在"；植入 `client-versions.json{versions:[{version:"0.2.0",downloaded:true}]}` + `kernel/<152…>/chrome` 后 → `updatable:2`，client `0.1.0→0.2.0`、kernel `150.0.7871.186→152.0.8100.20`、`source:local-manifest/kernel-dir` | ✅ |
| F4 | /agent/schema 8 动作 + execute | `actions=8`（list_windows/create_window/open_window/close_window/get_fingerprint/run_script/fill_account/screenshot），`tools=8`（OpenAI 风格），`model.builtin=false`；`list_windows`→`ok:true data.total:12`；`open_window`→`pid:3422548 port:9301 injectionMode:"extension"`；`screenshot`→`bytes:8667` 真落盘 `<home>/agent-shots/…png`；`fill_account{submit:true}`→`filled:["username","password","submit"]`，页面 `__submitted=true` 且读出 `passwordLen:12` | ✅ |
| F5 | IMAP mock → 拉信 → 提码 | `POST /mail/test`→`{ok:true, messages:3}`；`GET /mail/inbox?limit=3`→3 封，主题 MIME 解码正常 `【Demo】第 1/2/3 封验证码`，每封自带 `code`；`extract-code {}`→`400002`（最新一封，`pattern:"builtin:验证码附近数字"`）；`{subject:"第 1 封"}`→`400000`；`{regex:"码是 (\\d{6})"}`→`400002 pattern:"custom"`；`GET /mail/config` **不回显密码**（只 `hasPassword:true`） | ✅ |

---

### G. 前端全视图

| # | 项 | 实测输出 | 判 |
|---|---|---|---|
| G1 | 15 条路由 × mock=1 / mock=0 | `windows, windows/new, proxies, network, extensions, accounts, sync, kernel, rpa, workspaces, mail, agent, updates, api, settings` 逐条访问 + 再触发一次 hashchange：**mock=1 `totalErrors:0`，mock=0 `totalErrors:0`**。无 `.errorbox`、无空白页（mock=1 的 `mail` 是正常空态 `empty:Y`）。每页都渲染出真实按钮数与行数（mock=0：proxies 1 行 / extensions 3 行 / accounts 4 行 / rpa 3 行 / workspaces 8 行 / mail 3 行 / agent 8 行） | ✅ |
| G2 | 6 个新视图截图 + 真数据 | 截图 `logs/acc-all/ui/view-{extensions,accounts,rpa,workspaces,updates,mail}-mock0.png`（+ small.jpg，拼图 `new-views-grid.jpg`）；每页 innerText 抓到后端真值：扩展页 3 个真扩展（React DevTools 8.0.0 / AccDemo 1.2.3 / 1.2.4，含 path/size/时间）；账号页 4 条；RPA 页 3 脚本 + `run_5fd766 success`；工作空间页 3 空间 + 四角角色矩阵；更新页 `2 项可更新 · 检查于 21:50:20` + notes 里真有 `<repo-root>/data-all/client-versions.json：acc planted`；邮件页 3 封含 `400000/400001/400002` | ✅ |

---

### H. 文档一致性

| # | 项 | 实测 | 判 |
|---|---|---|---|
| H1 | FEATURES 重统计 | 68 条 = **✅27 / 🟡18 / ⛔23**（`awk` 逐行数：§二 15/6/5，§三 12/12/18）——**算术与 :129 自述一致**，但 **20 条语义过时**（14 条 ⛔ 已实现、2 条可升、2 处数字错、§五分类计数自相矛盾） | ⚠️ 数对、结论旧 |
| H2 | README / DELIVERY 覆盖 6 域 | README：**0 域全覆盖 / 3 部分 / 3 未覆盖**，且其中 **3 条是反向否定**（`:320` 说"本地多工作空间（未做）"、`:330` 说 `accounts`/`extensions`"只存不用"、`:331` 说"relay 无出口"）；DELIVERY：**6 域全 0 覆盖**（`账号池/RPA/IMAP/邮件/工作空间/relay` 关键字全 0 命中） | ❌ |
| H3 | 空壳抽查 | **UI 调了后端没有 = 0 条**（84 个 method+path 组合与 94 条路由求差为空）；**后端有但 UI 没入口 = 9 条**（`PUT/DELETE /groups/{id}`、`extensions/{id}/bind|unbind`、`risk-events`、`risk-check`、`runs/{id}/cancel`、`updates/check`、`accounts/fill` 无 id 版）；**假成功 4 处 + 只改本地 2 处 + 域外 4 处** | ⚠️ 有 4 处假成功 |

---

## ③ 本轮新发现的缺陷

### P0（2 条，均已用真后端复现）

| # | 缺陷 | 复现 | 证据 |
|---|---|---|---|
| **P0-1** | **`whorl verify` 撞上"已开着的环境"会把环境搞成僵尸**：第二实例因 profile `SingletonLock` 起不来 → `killSession` 删掉 `runtime.json` 记录 → 但**第一个 chrome 还活着**，此后 `close` 报"未在运行"、`verify` 也永远起不来，用户只能手工 kill。 | `create BUG1` → `open --detach`（runtime 有记录）→ `verify`（超时失败）→ runtime 变 `[]`，`pgrep` 仍见该 profile 的 chrome → `close` 报"窗口未在运行" | `logs/acc-all/cli-open*.log`；`data-bug/runtime.json`；`launcher.go:1162 killSession` 无条件 `removeRuntime`，`cmdVerify`（`main.go:921`）**没有"已在运行就复用"的分支**（HTTP 侧 `handleVerify` 有） |
| **P0-2** | **四类写操作"假成功"**：后端 4xx/5xx 时 `api.js` 在 `catch` 里**无条件回落 mock 并返回 ok:true**，视图直接 toast 成功。 | 前端上传一个**路径穿越 zip**（后端确定 400）→ 网络面板 `400 POST /extensions/upload`，界面 toast：**「扩展已上传 trav-evil · 343 B」**。同一模式另三处：Web Store 安装（`api.js:1468`）、账号建/改（`:1542/:1583`）、RPA 脚本存（`:1691/:1726`） | `app/evidence/acc-all/ui/fakesuccess.mjs` + 上述行号（同文件里 `accountOps.fill` / `extOps.remove` 却**有** `mockMode==='off'` 保护 → 是漏改，不是设计） |

### P1（5 条）

| # | 缺陷 | 证据 |
|---|---|---|
| **P1-1** | **`<home>/kernel/*/chrome` 里的"任意文件"会被当成内核**：`ResolveKernel()` 只按文件名排序取最高版本，不校验可执行/能不能报版本。我放了一个 4096 字节的 `/bin/true` 副本进去，之后**所有 open 都失败**（`fork/exec …: no such file or directory`），而 `/updates` 还在报"可切换到 152.0.8100.20 / downloaded:true"。一个坏目录能让整个服务不可用，且错误信息指向别处。 | `launcher.go:223-233`；`logs/acc-all/serve.log`；实测 open → `open_failed: 内核不可用` |
| **P1-2** | `/updates` 的 kernel 判定「文件非空即已装」（`st.Size()==0` 才跳过），配合 P1-1 会把假内核报成可切换版本。 | `updates.go:175-190` |
| **P1-3** | `verify` 的 **`getBoundingClientRect().top ≈17 且带小数`** 这条**与实现相反**：ClientRects 早已改成"只透传、不抖动"（`inject.go:1771` 注释写明为什么必须透传），于是这条**永远 fail**。 | A4 输出 `17  fail`；`verify.go:539-544` |
| **P1-4** | `verify` 的 **`Intl locale`** 期望 `fi-FI` 实得 `fi` 也判 fail，而 README 限制 #25 自己写着"`de` 而不是 `de-DE` 是真实 Chrome 的行为"。**期望值口径错**，与事实相反。 | A4 输出 `fi-FI / fi / fail`；`README.md:341` |
| **P1-5** | `FEATURES.md:51` 那条 ✅ 的验证命令 **`TestAuditFontMetricsHack` 全仓 0 命中**（`grep -rn` 0），连 `logs/fixui-features-audit.md:34` 也抄了同一个不存在的名字 → ":6 标 ✅ 的条目均有可复现验证命令"这条承诺被这一行打穿。 | 已复核 |

### P2（7 条）

| # | 缺陷 | 证据 |
|---|---|---|
| P2-1 | `POST /windows` 单建返回 `{items:[…],total}` 而非窗口对象（`/windows/{id}` 却是单对象）。第三方按直觉写 `resp.id` 会拿到 `null`。 | 实测三次 `.id` 均 null |
| P2-2 | `POST /accounts/batch` 只吃 `{accounts:[…]}`，顶层带 `platform` → **400 unknown field "platform"`**（批量导入的直觉写法）。 | 实测 |
| P2-3 | 契约字段名与直觉不一致且文档没写全：`/mail/config` 是 `mailbox`（不是 `folder`）、`/mail/extract-code` 是 `subject`/`regex`（不是 `subjectContains`/`pattern`）。第一次按名字写就是 400。 | 实测两次 400 |
| P2-4 | RPA `onError:continue` 时，**有步骤失败但最终 `status:"success"`、`error:""`** —— 失败只留一条 `ok:false` 日志，调用方（尤其 Agent）会当成功。建议 `partial` 状态或 error 摘要。 | D4 输出 |
| P2-5 | 删工作空间把窗口迁回 `default` 后，**default 的 `usedWindows` 可以是 13 > `maxWindows` 12**，迁移不做额度兜底 → 此后建窗口一律 403，直到手改额度。 | 实测 `usedWindows:13, maxWindows:12` |
| P2-6 | Linux 环境 `navigator.gpu` **存在但 `requestAdapter()` 恒 null**（`webGpuOn:false`），Windows 环境才有 adapter.info —— 两个 OS 形状不同，且"gpu 在、adapter 永远 null"是一行可探测的形状。 | `B-gpu-linux2.json` vs `B-basic.json` |
| P2-7 | `views/api.js:54` 的端点表用 mock 种子（21 条），真后端 67 条；`ui/README.md:40` 又写 19 —— 三个数并存。 | 已复核 |

---

## ④ FEATURES 重新统计

**现状（文档里的）**：68 条 = ✅27 / 🟡18 / ⛔23（逐行数：§二 15/6/5、§三 12/12/18）。算术自洽，**语义已不作数**。

**本轮实测覆盖后应改为（保守口径：我亲手跑过才升）**：

| 分节 | 现状 ✅/🟡/⛔ | 应改为 ✅/🟡/⛔ | 依据 |
|---|---|---|---|
| §二 指纹机制（26） | 15 / 6 / 5 | **20 / 5 / 1** | ⛔→✅：#5 WebGPU、#8 字体随机、#10 speech、#21 maxTouchPoints、#22 搜索引擎；#7 从 ✅ 降为 🟡（rects 已改透传，表里还写"亚像素扰动"，与实现相反） |
| §三 UI 功能（42） | 12 / 12 / 18 | **21 / 10 / 11** | ⛔→✅：#11 网络三模式、#14 一键排列、#15 扩展市场、#16 CRX、#17 插件上传、#18 账号池、#29 自定义定位、#35 RPA；⛔→🟡：#21 IP 归属地、#25 更新（只检测不替换）、#31/32/33（本地等价物）、#36 Agent（无模型）、#41 IMAP（仅 mock 实测） |
| **合计（68）** | **27 / 18 / 23** | **≈ 41 / 15 / 12** | 上表逐条可追溯；⛔ 剩下的 12 条主要是 #38 临时邮箱 / #39 接码 / #40 代理商店 / #37 MCP / #30 全表数据源等 |

**另外两处数字**：`FEATURES:119/122` 写「paths 29 条」→ 实际 **67**（`openapi.go` 与 `server_test.go:357` 双向印证）；`DELIVERY:36` 写「39 条路由」→ 实际 **94**（GET37/POST36/PUT12/DELETE9，去重后仍 94）。

---

## ⑤ 仍属「依赖云端 / 第三方，不做」的清单

| 原版能力 | 状态 | 说明 |
|---|---|---|
| #38 临时邮箱 | **不做** | 第三方付费；已用 #41 的 IMAP 收自己邮箱替代 |
| #39 云手机号接码 | **不做** | 第三方付费；验证码走 IMAP 提取替代 |
| #40 代理商店 | **不做** | 云端商品/下单；`POST /proxies/import` 手填替代 |
| #25 客户端自动更新 | **只检测不替换** | `/updates` 真扫本机，但不替换运行中的二进制（无安全做法）；内核可检测"已装更高版本"但切换仍需重启 |
| #31/#32/#33 团队/角色/额度 | **本地等价物，非多用户** | 单机无登录，`X-Role` 头谁都能设 —— 这是演示矩阵，不是鉴权 |
| #41 IMAP | **只在 mock 上实测** | 协议实现完整（LOGIN/SELECT/FETCH/LOGOUT + 字面量），但本机无公网邮箱账号，真实 Gmail/QQ 未验 |
| #36 内置 Agent | **接口有，模型无** | 8 动作真执行，但 `model.builtin=false`，要外部 LLM/脚本自己 function calling |

---

## ⑥ 一句话总结

**六个新域是真能用的（指纹补全 6/6、扩展 4/4、账号+RPA 4/4、网络 4/4、工作空间/邮件/Agent 4/4，creepjs lies 仍 0、canvas 仍 6/6 互异、verify 硬指标仍 8/8），但文档停在上一轮、`FEATURES` 有 20 条过时且含一条假验证命令，另有 2 个 P0 要修：`verify` 会把已开的环境做成僵尸，以及四类写操作在后端失败时 UI 仍报成功。**

---

## 附 · 复现材料

```bash
# 证据（JSON 原始读数）
logs/acc-all/{A-creep,A-creep2,B-basic,B-speech,B-speech-de,B-geo-allow,B-geo-deny,
              B-gpu-linux2,B-intl,C-ext-loaded,C-ext-inj,D-fill-readback,D-agent-fill}.json
logs/acc-all/cv-win_*.json              # 6 环境 browserleaks canvas Signature
logs/acc-all/ui/{visit-mock0,visit-mock1,texts-mock0}.json
logs/acc-all/ui/view-*-mock0.png|jpg    # 6 个新视图截图（含 new-views-grid.jpg 拼图）

# 自建工具（一次性，未改仓库代码）
#   nxprobe2 / mocknet / zipmake 三个一次性工具目录已在第十四轮清理中删除
#   （随 work/ 一并移除；二进制 11 MB 不随交付带走）
#   现存可复现的探针源码：logs/evidence/probes/（main.go/tap.go/hdr.go + fc/ real3-www/）
app/evidence/acc-all/www/login.html             # 本地登录表单页
app/evidence/acc-all/ui/{visit,shots,fakesuccess}.mjs
app/evidence/acc-all/H-docs.md                  # 文档/空壳审计（独立审查员，316 行）
```

**清理**：所有 chromium / `whorl serve`（52810、52811）/ mocknet / mailmock / busybox 已按 pid 杀净；`ss` 复查 8 个测试端口全无监听；`pgrep ungoogled-chromium` → 0；`sysguard check` → load1 2.84（一般）。
