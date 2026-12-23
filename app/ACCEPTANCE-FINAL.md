# Whorl 第五轮终审验收报告（ACCEPTANCE-FINAL）

> 验收员：**校验员 final**（未参与本项目任何环节，独立复跑）
> 日期：2026-12-05 05:26 → 06:20（Asia/Shanghai）
> 对象：`<repo-root>`（Whorl 0.1.0 复刻，五轮修复后的第五轮）
> 原则：不信任任何修复报告、不信任项目自测；全部结论来自本轮亲手执行 + 自建探针。
> 数据隔离：`data-final/`（独立库）+ `data-final/verify/`（夹具与证据）。`data/` 只在一次误操作后按 `data/backup-20261205/` 原样恢复（见 §⑦ 事故记录）。
> 探针：`data-final/verify/acc4probe`（第三/四轮探针源码重编，不 import 被测包）+ `js/pw-newpage.mjs`、`js/pw-a3*.mjs`（playwright-core `connectOverCDP`）+ 自建夹具 `cdpstub`、`postecho`、`site/`（弹窗/iframe/worker）。
> 日志：`logs/final-{go,race,e2e,uireal,start,stop,serve*,srv8897,srv8899,beacons,postecho,acceptance}.log`

---

## ① 交付结论

### **有条件交付（CONDITIONAL PASS）**

第五轮声称的 6 项里，**2 项真修好、2 项部分成立、2 项不成立**；A–E 五节共 21 条，**14 条 PASS、5 条 FAIL、2 条部分**。主路径（扩展注入）这次是真正可靠的：三环境外部 `createTarget`、弹窗/iframe/worker、时区边界、WebRTC、并发 open、连续 open/close 全部亲手验过且全绿；回归四件套全绿（e2e 94/0、ui-real 33/0、go test 10 包、race 干净）。

但有 **2 条 P0 不能带着交付**：

> **P0-1 · 交付二进制与源码不一致（第五轮的全部修复都没进默认运行路径）**
> `app/core/bin/whorl` 在验收开始时是 **03:57 构建**（md5 `325c6912`，13,462,717 B），`strings` 里 **`markerKey` = 0 处、`注入不可用` = 0 处** —— 也就是随机标记名、拒绝裸启动、自检这些第五轮改动**一个都不在里面**。而 `start.sh:169` 的逻辑是「二进制存在就不编译」，用户开箱即用跑的会是第四轮的二进制。
> 对照：源码现编（`data-final/verify/whorl-final`，md5 `ae6e4f31`）与 `app/bin/whorl-r5` 逐字节相同，`markerKey`=3 处。
> 复核：`app/scripts/e2e.sh:78` 会 `go build`，本轮跑 e2e 时它把 `core/bin/whorl` 重建成了 `ae6e4f31`（05:50）。**也就是说这条现在已被本轮的 e2e 副作用修掉**，但 DELIVERY.md 仍写 13,462,717 B —— 交付方必须确认并改数字。

> **P0-2 · CDP 建连失败时，`open` 仍然交出一个裸指纹浏览器**
> 第五轮说「open 在无注入时拒绝启动」。实测：让扩展装不上（内核包装器剥掉 `--load-extension`）**且** CDP 的 WebSocket 握手必失败（`/json/version` 探活可通、`ws` 指向死端口）：
> - `POST /windows/{id}/open` → **HTTP 200**，返回 `{"pid":2239845,"port":9301,"warning":"已启动但注入失败: 连 CDP 失败…"}`
> - `GET /windows/{id}` → `"status":"running"`、`"injectionMode":"none"`
> - runtime.json 里**留着**这条记录；进程**还活着**
> - 真实页面读数（直连 11301 端口）：`markers: []`、`screen:[800,600]`、`canvas:-346433280` —— **完全裸奔**
>
> 根因在 `launcher.go` 的 `injErr != nil` 早退分支：`return s, fmt.Errorf("已启动但注入失败: %w", injErr)`。自检分支（`injectionDecision` 判 none）确实会杀进程删记录，但它**只在 `injErr == nil` 时才会被跑到**。CLI `open --detach` 同样走了这条路（`EXIT=0`、进程常驻）。
> 对照：`go test -run TestOpenFailsWhenScriptBroken`（真内核，17.6s）**PASS** —— 自检那条腿是好的，缺的是另一条腿。

**交付条件（按优先级）**
1. 修 P0-2：`injErr != nil` 时也必须硬失败（杀进程 + 删 runtime + 不注册 session）；`--detach` 分支同步。
2. 确认 P0-1 的二进制已重建（现为 `ae6e4f31`），并把 `DELIVERY.md`/`README` 里的字节数、源码统计更新。
3. P1 三条（Playwright `newPage` 即时注入 37.5%、`/args` 不含 `--load-extension`、硬指标 6/7/8 三套口径）至少在文档里改成实测口径；能修则修。

---

## ② A–E 逐项结果表

### A. 第五轮声称的 6 项

| # | 项 | 实测（本轮亲手） | 判定 |
|---|---|---|---|
| A1 | **兜底执行**（扩展目录换成普通文件 → 外部 createTarget） | 首读（createMs=21ms / evalMs=62ms）：`applied:false`、`marker:null`、`canvas:2004408064`、`screen:[800,600]`；+1.5s 再读：`applied:true`、`marker:_nxb8b9473153be`、`canvas:1878047666`、`screen:[1920,1080]`、`keysVisible:0/forInVisible:0`。serve 日志：`兜底注入：target=53303B93 type=page 首文档未带补丁，已 navigate 往返一次` | **PASS** |
| A2 | **open 拒绝裸启动** | 自检路径：`TestOpenFailsWhenScriptBroken` PASS（错误含「拒绝启动」、无 runtime、无 session）。**CDP 建连失败路径：HTTP 200 + running + injectionMode=none + 裸页面**（见 ①P0-2）。另试过「全禁脚本」「死代理」「剥扩展+死代理」三种夹具，都被兜底救回（说明兜底确实强），真正复现失败只能靠断 CDP 握手 | **FAIL** |
| A3 | **Playwright newPage 立即读** | 3 环境×5 轮：9300 立即命中 5/5；9301 立即命中 **1/5**；9302 立即命中 **2/5**。定量 8 轮：`immediate=3, at250ms=8, at800ms=8, bare=0`。裸读时 `screen=[800,600]`、`applied:false`；250ms 内全部收敛 | **FAIL**（声称「导航前立即读 whorl=true」不成立，实测 37.5%） |
| A4 | **pluginId 双目录** | `PUT {"pluginId":["/…/plugins/utext"]}` → 200 且回读保留；关→重开后 `/proc/<pid>/cmdline`：`--load-extension=<profile>/whorl-inject-ext,<home>/plugins/utext`、`--disable-extensions-except=同两项` | **PASS（进程侧）**，但 `GET /windows/{id}/args` 里 `load-extension` **0 处** → 验收口径 **FAIL**（见 ④P1-2） |
| A5 | **并发 5 次 open 同一 profile** | 5 个并发 POST 全 `200`，`elapsedMs` 3041/3201/3375/3507/3639；日志「已有存活实例」4 次；该 profile 的**主进程 = 1 个**（`ps` 过滤 `--type=` 后计数 1） | **PASS** |
| A6 | **标记不可猜** | `typeof window.__fpv1__ = undefined`；`Object.keys(window)` 命中 0；`for...in` 命中 0；`getOwnPropertyNames` 命中 **1**（`_nx<12hex>`）；`'_nx…' in window = true`（属性存在但名字随机）。README §22b 与 §7.2 表格**已写明**该残余 | **PASS**（残余已入文档） |

### B. 回归

| # | 项 | 结果 | 判定 |
|---|---|---|---|
| B7 | `gofmt -l .` / `go vet ./...` / `go test ./... -count=1` / `go test -race ./...` | gofmt 输出空；vet 无输出；test：**10 包全 ok**（launcher 31.3s）；race：**10 包全 ok**（launcher 最长，无 DATA RACE） | **PASS** |
| B8 | `bash app/scripts/e2e.sh` | **PASS 94 / FAIL 0**，末尾「全流程通过」，含残留复查（chromium 残留 0） | **PASS** |
| B9 | `node app/scripts/ui-real.mjs` | **PASS 33 / FAIL 0**（8 视图、真后端数据 REAL-…、无 mock 回落、`console error count = 0`、`window.__errs count = 0`） | **PASS** |
| B10 | `./start.sh --web` → curl → `./stop.sh` → pgrep | health `ok:true windows:3`；首页 `200 / 2114B`；`/windows` 带 key `200`；stop.sh 输出「**干净** 无残留 whorl / electron / 内核 chrome」；pgrep 空、52950/8099 不再监听 | **PASS** |

### C. 指纹真实性抽查

| # | 项 | 实测 | 判定 |
|---|---|---|---|
| C11 | 3 环境 verify + canvas 互异 | Win：`fail:0 total:8`、canvas `1878047666`、`Win32`、`America/Chicago`；Mac：`fail:0 total:8`、canvas `794750890`、`MacIntel`、`America/New_York`；Linux：`fail:0 total:8`、canvas `1130307634`、`Linux x86_64`、`Asia/Shanghai`。三值互异 | **PASS**（注：`total=8`，非验收单写的 6，见 ④P2-1） |
| C12 | 弹窗 + iframe + worker（3 环境） | 三环境 popup/iframe/worker **全部 `applied:true`**，marker 与主 tab **同名**，canvas 与主 tab **同值**（1878047666 / 794750890 / 1130307634），tz/off/hwc 一致。Linux 环境 popup 首次 `no popup`，重试第 3 次成功（iframe/worker 一直稳） | **PASS**（附 P2 观察：Linux 弹窗偶发） |
| C13 | 时区边界 2 个 | `Asia/Kathmandu`：`off:-345`、`Date.toString` 写 `GMT+0545 (Kathmandu)`、1 月/7 月均 -345；`America/St_Johns`：`off:210`、`GMT-0330 (St Johns)`、1 月 210 / **7 月 150**（DST 双季自洽） | **PASS** |
| C14 | WebRTC ICE candidate 数 | 9300（Win）`{"c":[],"e":null}`；9303（Kathmandu）`{"c":[],"e":null}` → **0 条** | **PASS** |

### D. 交付完整性

| # | 项 | 实测 | 判定 |
|---|---|---|---|
| D15 | README「已知限制」抽 8 条 | 见下表 | **6 属实 / 1 未复现 / 2 条文档里根本没有** |
| D16 | FEATURES.md 统计自数 | 数据行 **68**（§2=26 + §3=42 ✓）；§2 `15✅/6🟡/5⛔`；§3 `12✅/12🟡/18⛔`；合计 **27✅/18🟡/23⛔ = 68 ✓**，与文末「统计」行完全一致 | **PASS**（但「硬指标 7 条」与代码 8 条不符，见 ④P2-1） |
| D17 | DELIVERY.md 产物路径抽 10 | `start.sh`▸13656、`stop.sh`▸4676、`app/core/bin/whorl`▸存在（**大小已变**）、`app/bin/whorl`▸软链、`vendor/…/chrome`▸499,794,496、`probe4/tool/acc4probe`▸11,189,826、`probe3/tool/acc3probe`▸11,170,151、`probe/go/probe-bin`▸2,367,958、`app/ui/index.html`▸2114、`app/desktop/src`▸目录 —— **10/10 存在** | **PASS（存在性）**，统计数字过期见 ④P2-3 |
| D18 | 磁盘 / 残留 | `du -sh <repo-root>` = **1.7G**（验收开始 1.6G，增量几乎全是本轮 `data-final/` 126M）。本轮生成的 `data-e2e`、`data-ui-smoke` 已删。**但** `data-r5/`（89M）、`data-r5-final/`（7.2M）、`app/bin/whorl-r5`（13.5MB）是第五轮自己的残留，不在 DELIVERY 清理清单里 | **部分**（见 ④P3-1） |

**D15 逐条核对明细**

| README# | 声明 | 本轮验证 | 属实？ |
|---|---|---|---|
| 15 | `maxTouchPoints` 恒 0 | `PUT {"maxTouchPoints":5}` → 回读 5；页面 `navigator.maxTouchPoints = 0` | ✅ 属实 |
| 24 | 声明尺寸 ≠ 实际尺寸（92% 缩放） | `windowWidth 1280 / windowHeight 800`，`effectiveWindowWidth 1064 / effectiveWindowHeight 664` | ✅ 属实 |
| 13 | 非法时区被写入口拒绝 | `PUT timezone:"Mars/Olympus"` → **400** `"不是合法 IANA 时区"` | ✅ 属实 |
| 11 | 8 项同步开关 = 导出范围 | `cookieSyncSwitch:false` → 响应头 `X-Whorl-Skipped: cookies`、`X-Whorl-Types: bookmarks,history,tabs,passwords,indexeddb,storage,session` | ✅ 属实 |
| 9 | canvas 抖动时同页多次读必不同 | `canvasRandomSwitch:true` → 同页连读 4 次：`1033005889 / -1805309234 / 1228215819 / -813026712`（4 值互异） | ✅ 属实 |
| 19 | `PATCH /windows/{id}` 返 405 | 实测 **405** | ✅ 属实 |
| 22b | 标记仍有 own-property 残余 | `getOwnPropertyNames` 命中 1、`keys/for…in` 命中 0、旧名 undefined | ✅ 属实 |
| 23 | 扩展在 profile 留痕 | `profiles/<id>/Default/Preferences` 内有 `whorl-inject-ext` 与 32 位扩展 ID `ihnjekelakpnjfnjimhankfeglffinok` | ✅ 属实 |
| 21 | `startupUrl` 是裸位置参数 | `/args` 里出现裸 `https://example.com/acc`，`--https` 计数 **0** | ✅ 属实 |
| 10 | UA 品牌 vs `userAgentData.brands` | 本环境 `navigator.userAgentData` **undefined**（非安全上下文；裸内核同样 undefined）→ **本轮未能复现**该矛盾 | ⚠️ 未复现（不判假） |
| 22 | 兜底会丢「不可重放」的 POST 结果页 | 自建 POST 回显夹具（`/form.html` → `POST /r` 回显 `BODY:k=POSTPAYLOAD`）：兜底后页面正文 **`BODY:k=POSTPAYLOAD`、`hasPayload:true`、marker 已打上** —— **POST 内容没丢** | ❌ 与实测不符（偏保守） |
| — | 「扩展冷启动 3.4s」 | 全仓 `grep`：README/FEATURES/DELIVERY **0 处**，只在 `launcher/extinject.go:222` 的注释里 | ❌ **README 里没有这条** |
| — | 「`--disable-extensions-except` 不迁移旧扩展」 | 全仓 `grep`：README **0 处**（只有 §7.2 一句「把其余扩展全关掉」） | ❌ **README 里没有这条** |

### E. 主动找问题（重点查第五轮新增文件）

| # | 子项 | 实测 | 判定 |
|---|---|---|---|
| E19-1 | 随机标记名：verify 怎么知道读哪个？ | 两条路并用：①`inject.MarkerKeyOf(script)` 从**当次脚本文本**反解（权威）；②`markerDiscoveryJS` 按 `/^_nx[0-9a-f]{12}$/` 形状发现（verify 只拿到端口时的兜底）。5 次 open/close 每次 marker 都不同（`_nx84c99edbaf98`→`_nx0368499eed43`），verify 每次仍 `fail:0` —— 说明读的是当次脚本，不是写死的名字。reattach 后新 target 与旧 tab 统一为同一 marker（`_nx3d72f2d6e22a`），未出现同一 document 双 marker | **PASS**（设计自洽） |
| E19-2 | 启动自检的代价 | open 实测：扩展生效 **605ms / 618ms**；兜底 **434ms / 644ms**；冷启动 Mac **2531ms**、Linux **4341ms**。自检本身是一次 `createTarget`+`attach`+`eval`（几十 ms 级），扩展生效时是复核；不构成明显拖慢 | **PASS**（冷启 2.5–4.3s 记入遗留） |
| E19-3 | `extlock` 崩溃残留 | Go 夹具实测：holder 持 `LOCK_EX` 时第二者拿不到；**holder 被 `SIGKILL` 后锁自动释放**（`after holder SIGKILL, lock acquirable: true`）。flock 随 fd 关闭由内核回收，不落盘、不会残留成「永远打不开」 | **PASS** |
| E19-4 | 自检失败清理彻底性 | 自检判 none 的路径：进程被杀、runtime 无记录、session 未注册（`TestOpenFailsWhenScriptBroken` + `injectionDecision` 单测双证）。**但 `injErr != nil` 路径完全不清理**（进程活着、runtime 留着、status=running） | **部分**（= ①P0-2） |
| E20 | 测试是否被削弱 | 断言总数 **948**（`t.Fatal*/Error*` 计数），较上轮 883 **增加**。抽查 3 个关键测试内容：`TestFallbackOncePerTarget`（同 target 推 5 次 attach，断言导航**恰好 2 次**，真断言非空转）、`TestFallbackSkipsWhenAlreadyInjected`（已注入时导航 0 次 + 名额归还）、`TestInjectSessionCoversIframeAndWorker`（4 种 target 逐项断言 `Page.enable`/`Runtime.evaluate` + 是否放行）。均为有效断言 | **PASS**（未发现削弱） |
| E21 | 连续 open/close 5 次 | canvas **5/5 = `-85850232`**（完全稳定）；marker 5 次互异；每次关闭后该 profile 进程 **0**、9300 端口 **0**。另测「kill -9 serve → 重启 → reattach」：日志「已接管，注入链恢复（14ms）」，`verify` 仍 `fail:0`、`injectSeed` 两次一致（405516568），未漂 | **PASS** |

---

## ③ 五轮缺陷最终状态对照表

| 轮次 | 当时判 FAIL 的缺陷 | 第五轮终审状态 | 证据 |
|---|---|---|---|
| 1 | canvas 指纹空间 = 2 | **已修**（`hash3` 三元哈希） | C11 三环境 canvas 互异；`E21` 同环境 5 次稳定同值 |
| 1 | `verify` 自证循环（期望值用同一函数算） | **已修** | C13 两个边界时区 offset/`Date.toString`/DST 双季三项自洽；代码改为 `time.LoadLocation+Zone()` |
| 1 | 假内核下载 | **已修**（真 job：sha256 流式 + 原子替换） | 未在本轮重跑（依赖外网 139MB），沿用第三/四轮结论 + 代码在 |
| 2 | 弹窗不注入 | **已修** | C12 三环境 popup 全 `applied:true`（Linux 偶发 1 次，重试成功） |
| 2 | CLI `open` 失效 | **已修** | A5 / E21 均由 CLI+HTTP 双路径验证；`reorderFlags` 让 `open <id> --detach` 生效 |
| 3 | `startupUrl` 拼坏成 `--https://…` | **已修** | 本轮 `/args` 与 `cmdline` 均为裸 URL，`--https` 计数 0（D15#21） |
| 3 | 外部 `createTarget` 首文档全裸 | **已修** | C11 三环境 3/3 `applied:true`；A1 兜底 1.5s 内收敛 |
| 4 | P0 兜底不执行（`waiting==true` 直接 return） | **已修** | A1 首读裸、1.5s 后带补丁；日志出现「兜底注入：…navigate 往返一次」；`TestFallbackOncePerTarget` 钉住「恰好 2 次导航」 |
| 4 | 扩展缺失时 open 仍返回成功 | **部分修** | 自检路径已硬失败；**CDP 建连失败路径仍 200 → ①P0-2** |
| 5 | 声称「open 无注入时拒绝启动」 | **部分成立** | 同上，分支覆盖不全 |
| 5 | 声称「Playwright newPage 立即注入」 | **不成立** | A3：立即命中 3/8（37.5%），250ms 后 8/8 |
| 5 | 声称「pluginId 落库并进 `--load-extension`」 | **成立（进程侧）** | A4：cmdline 两项目录齐全；但 `/args` 不体现 → P1-2 |
| 5 | 声称「并发 open 5 次 0 失败、主进程 1 个」 | **成立** | A5：5×200、主进程 1 |
| 5 | 声称「`__fpv1__` 改随机不可枚举名」 | **成立** | A6 + E19-1 |
| 5 | 声称「兜底真执行」 | **成立** | A1 |
| — | 新增：交付二进制落后于源码 | **本轮由 e2e 副作用修掉** | ①P0-1（md5 `325c6912` → `ae6e4f31`） |

---

## ④ 新问题（本轮发现，按严重度）

| 编号 | 级别 | 问题 | 证据 |
|---|---|---|---|
| P0-1 | P0 | **交付二进制 03:57 构建，不含第五轮任何修复**；`start.sh` 存在即不编译，用户默认跑旧二进制 | `strings app/core/bin/whorl | grep -c markerKey` = **0**；源码构建版 = 3；md5 `325c6912` vs `ae6e4f31`。本轮 e2e 已重建为一致版本 |
| P0-2 | P0 | **CDP 建连失败（`injErr != nil`）时 open 返回 200 + running + injectionMode=none，页面裸奔**，进程与 runtime 记录都留着 | `A2D-http.json`（HTTP 200 + warning）；`GET /windows` status=running；11301 端口实测 `markers:[] screen:[800,600]` |
| P1-1 | P1 | **Playwright `ctx.newPage()` 立即读只有 37.5% 命中**（3/8），裸读时 `screen=800,600`；250ms 内收敛。README §7.2「导航前立即读 whorl=true」不成立 | `A3-pw.json`、`A3-repeat.txt`、`pw-a3b.mjs`（`immediate:3, at250:8, bare:0`） |
| P1-2 | P1 | **`GET /windows/{id}/args` 不含 `--load-extension` / `--disable-extensions-except`**（`handleArgs` 构造 `kernel.Opts` 时没传 `ExtensionDir`/`UserExtensionDirs`）。而 README #21 明确写「验收要用 `/windows/{id}/args` 核对」——该端点对扩展参数是瞎的 | `/args` 里 `load-extension` 计数 **0**，同环境 `/proc/<pid>/cmdline` 里 **2 处** |
| P2-1 | P2 | **硬指标口径三套并存**：README 写「6/6」、FEATURES 写「共 7 条」、代码 `HardTotal() = 6 + 2 = 8`，verify 实际报 `total:8` | `README.md:259/539`、`FEATURES.md:187`、`verify.go:367-379`、C11 响应 `total:8` |
| P2-2 | P2 | 验收清单要求核对的**两条「新增已知限制」在 README 里根本不存在**：「扩展冷启动 3.4s」（只在源码注释）、「`--disable-extensions-except` 不迁移旧扩展」（README 无） | `grep` 计数 0（见 D15 明细） |
| P2-3 | P2 | **DELIVERY.md 源码统计过期**：21,072 行 / 56 个 `.go` / 186 个 Test → 实测 **22,823 行 / 65 个 / 204 个**；二进制 13,462,717 B → **13,519,520 B**；UI 6,811 行 → 6,840 | `wc -l`、`find | wc -l`、`grep -c 'func Test'` |
| P2-4 | P2 | **Linux 环境 `window.open` 弹窗偶发失败**：3 次里 1–2 次 `popup: {err:"no popup"}`（iframe/worker/主 tab 均正常），重试后可成功 | `C12-frames.jsonl` 第 3 行 vs 重试成功记录 |
| P2-5 | P2 | README #22「兜底丢 POST 结果页」与实测不符：POST 回显夹具兜底后 **`BODY:k=POSTPAYLOAD` 完整保留** | `postecho` 夹具 + `8896/r` 页面读数 |
| P3-1 | P3 | 第五轮自己的残留未清理：`data-r5/` 89M、`data-r5-final/` 7.2M、`app/bin/whorl-r5` 13.5MB（均不在 DELIVERY 清理清单） | `du -sh`、`ls` |
| P3-2 | P3 | `verify` 单次报 8 个硬项但其中 `deviceMemory` 恒为 8、`maxTouchPoints` 恒 0（#15 已入文档），实际「能区分环境」的硬项少于 8 | C11 三环境 `deviceMemory:8` 全同 |

---

## ⑤ 交付时必须向用户说明的遗留事项（清单）

1. **默认二进制**：交付前请确认 `app/core/bin/whorl` 是 `ae6e4f31`（现编）；03:57 的 `325c6912` 不含第五轮修复。`start.sh` 不会自动重编已存在的二进制。
2. **无注入时会失败、但不是全部路径**：自检判定失败会拒绝启动；**CDP 连不上时仍会给你一个裸浏览器**（P0-2，待修）。用 `GET /windows/{id}` 看 `injectionMode` 是否为 `none`。
3. **Playwright `context.newPage()` 的 about:blank 首帧可能裸 200–300ms**：`screen` 会短暂读成 800×600。要立刻 `goto` 或等 250ms。
4. **`/windows/{id}/args` 看不到 `--load-extension`**：核对扩展是否生效请用 `/proc/<pid>/cmdline` 或日志「扩展注入生效」。
5. **兜底模式下每个新页多两次导航**：会闪一下；本轮实测一次性 POST 结果页**没有**丢（README 那条偏保守，可据此放宽文档）。
6. **标记仍有残余可探测性**：`Object.getOwnPropertyNames(window)` 与干净浏览器做差集会多一个 `_nx<12hex>`；`Object.keys`/`for…in`/旧名均已不可见。
7. **扩展会在 profile 留痕**：`Default/Preferences` 里有 unpacked 扩展记录与路径派生 ID；headful 下 `chrome://extensions` 能看到「WhorlInject」。
8. **headless 下 `screen.*` / GPU 字符串只能靠 JS 注入**：devtools 协议层仍可见真实窗口尺寸/真实 GPU（README #1/#2）。
9. **`maxTouchPoints` 恒 0、`deviceMemory` 恒 8**：设了也不生效，别当可配项。
10. **`canvasRandomSwitch` 开启后同页多次读必不同**（设计如此）：抗关联靠环境间不同，但同页内不稳定本身是可检测信号。
11. **冷启动 2.5–4.3s、扩展真正可用再晚 ~3.4s**（`probeExtensionActive` 给了 8s 预算）：首次 open 慢是正常的，别误判为挂死。
12. **`data-r5/`、`data-r5-final/`、`app/bin/whorl-r5`** 是第五轮残留（~110MB），交付前建议清掉或写进清理清单。
13. **`data/` 生产库**：本轮一次误操作（`whorl create` 未带 `--home`）把库写脏，已按 `data/backup-20261205/main-store.json`（md5 `a1a20b39…`）原样恢复，现为空库 1109 B，无窗口。事故与本轮验收结论无关，但如实记录。
14. **`PATCH` 仍 405、网络三模式「中转节点」无出口、8 项同步开关≠云同步**：README #17/#19/#11 已写明，属设计取舍。

---

## ⑥ 一句话总结

**主路径（扩展注入）这次是真的立住了 —— 三环境外部开页、弹窗/iframe/worker、时区边界、WebRTC、并发与连续开关全部亲手验穿、回归四件套全绿；但「交付的二进制不含这轮修复」和「CDP 连不上时仍会把裸浏览器交到用户手上」两条 P0 卡在门口，所以是「有条件交付」，不是「可交付」。**

---

## ⑦ 附：事故记录与本轮数据卫生

- **误操作**：A5 首次跑时 `whorl create` 未带 `--home data-final`，写进了 `data/`（`win_ce4239_0001`）。发现后按 `data/backup-20261205/{main-store.json,main-store.json.previous}` 原样覆盖恢复，并让程序重建空库；现 `data/main-store.json` = 1109 B、`whorl list` → 「没有任何环境」、`data/profiles/` 与 `data/logs/` 空。备份文件 md5 `a1a20b3916300e161533515faaa6c3e7` 未被改动。
- **未改代码**：本轮只读源码 + 在 `data-final/verify/` 下自建夹具（`cdpstub`、`postecho`、`wsproxy`、`site/`、`kernel-*.sh`）。唯一被写进仓库树的是 `app/scripts/e2e.sh` 自己触发的 `go build -o bin/whorl`（脚本固有行为）。
- **进程/端口收尾**：验收结束时 `pgrep chrome|whorl|acc4probe|postecho` = 0；5290x / 889x / 930x 端口无监听；`data-final/runtime.json` = `{"sessions":{}}`。
- **磁盘**：`du -sh <repo-root>` = **1.7G**（其中本轮 `data-final/` 126M，含 72M 自建探针与夹具二进制、54M 测试 profile）。
