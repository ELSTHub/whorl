# 交付签收 · DELIVERY-SIGNOFF

> 角色：校验员（独立复现，**未参与任何实现**，只读源码 + 只跑不改）
> 时间：2026-12-06 04:13 – 05:12（Asia/Shanghai）
> 对象：`<repo-root>`（Whorl 0.1.0 复刻）
> 数据目录：`data-ds` / `data-ds2` … `data-ds8`（共 8 个，**全部为本轮新建，跑完已删除**）
> 被测二进制：`app/core/bin/whorl` 15,177,996 B / md5 `066e0ef7f44b456e3f668608646d0482`
> 边界遵守：**未改一行代码**（`find app/core app/ui -newermt "2026-12-06 04:10"` → 0 个 `.go`/`.js` 被触碰）；未用 `data/`；未碰 `app/desktop` 的 Electron 壳（web 档验收）

---

## ① 交付结论

# **仍需修补（NOT READY）**

1–7 项全部 PASS，但第 8 项（主动找茬）在**用户正常使用顺序的第一步**上命中了 2 个 100% 可复现的问题：

| # | 阻塞项 | 命中位置 | 复现率 |
|---|---|---|---|
| B1 | **UI「导出」默认全选时，从未打开过的环境一律 404 `no_profile`**，整次导出部分或全部失败 | 新建环境 → 点「导出」（弹窗默认选中全部） | 100%（`data-ds4` / `data-ds5` / `data-ds7` 三个独立数据目录上分别复现；开过一次再导出→200 对照通过） |
| B2 | **「系统版本」下拉对 `platformVersion` 完全无效（控制项是空转的）**：选 `Windows 10 22H2` 有 5/8 让站点读到 Win11（13/15），选 `Windows 11 *` 有 2/8 读到 Win10（10.0.0）；表单默认值 23H2 也一样漂 | 新建窗口表单的「系统版本」下拉 → 保存 → 打开 → `getHighEntropyValues(['platformVersion'])` | 下拉 **100% 无效果**（源码 `buildPlatform` 不看 `OSVersion`）；症状命中率 62.5%（Win10）/ 25%（Win11），默认表单 25% |

按判定规则「1–7 全 PASS，且第 8 项没有『正常使用顺序一碰就中』的问题」→ **不满足「成品」条件**，签「仍需修补」。修掉 B1、B2（都是小改动，见 §③）后可再签。

---

## ② 8 项结果

| # | 项目 | 结果 | 实测证据 |
|---|---|---|---|
| 1 | 二进制同步 | **PASS** | `find app/core -name '*.go' -newer app/core/bin/whorl` → **0 行**（最新 `.go` 早于 03:58:13 的 bin）；按交付文档写明的口径 `cd app/core && go build -trimpath -o /tmp/rebuild/whorl-tp ./cmd/whorl` → md5 **`066e0ef7f44b456e3f668608646d0482`**、字节数 **15,177,996**，与交付二进制**逐字节相同**。<br>⚠ 口径提醒：**不带** `-trimpath` 时 md5 为 `e27150b2…`、15,225,086 B（构建里嵌了绝对路径）。交付文档 `DELIVERY.md §一` 与 `start.sh:182` 的 `go build -o bin/whorl` 两处口径不一致 —— 复现时必须带 `-trimpath`，建议文档统一。 |
| 2 | `./start.sh --web` → `/health` → `./stop.sh` | **PASS** | 8 个独立数据目录（`data-ds`…`data-ds8`）各起一次，均在 12–16s 内打印 banner；`GET /health` → **200** `{"ok":true,"windows":0,"running":0,"version":"0.1.0"}`；静态站 `:8099/index.html` → **200**（`/openapi.json` 需 key，无 key → 401，符合预期）。`./stop.sh` → `干净 无残留 whorl / electron / 内核 chrome`；复检：`whorl serve` 进程 0 个、`:8099 :5280x :930x` 端口 0 个监听、`logs/*.pid` 已清空。 |
| 3 | create → open（真 chrome）→ verify 8/8 → close | **PASS** | `POST /windows` → 201（`win_001c90_0001`）；`POST /windows/{id}/open` → 200，**4.995s**，`pid=3962777 port=9300 version=Chrome/150.0.7871.186`，CDP `:9300/json/version` 可达；`GET /verify` → `total=8 fail=0`，8 条 `hard:true` 全 `pass:true`，26 行逐项 expected/actual 全部一致（`navigator.platform` / `userAgent` / `hardwareConcurrency` / `deviceMemory` / `languages` / `timezone` / `userAgentData.platform` / `Intl locale` / `tzOffset(min)` / 时区自洽 / `tzOffset(2026-01)`=480 / `tzOffset(2026-07)`=420（DST）/ `screen.width|height|availHeight` / `devicePixelRatio` / `maxTouchPoints` / `webdriver` / `vendor` / WebGL vendor+renderer / `canvas hash` / canvas 三次连读一致 / `measureText.width` / `getBoundingClientRect().top` / 注入 marker）；`POST /close` → 200，**377ms**，`running:true`（本次确实在跑），进程与 `profiles/` 均回收。<br>附：对**已关闭**环境调 verify → `ephemeral:true`，4.5s 读回 8/8，临时内核自动关闭（无进程残留）。 |
| 4 | creepjs：lies=0 / extension 非 puppeteer-extra / canvas 6 环境互异 | **PASS** | 6 个同时运行的环境（`:9300`–`:9305`）逐个跑 `https://abrahamjuliot.github.io/creepjs/`：`window.Fingerprint.lies = {hash:"f4c4e037…", proto:null}`，深扫 `liedTrue: []`、`numericLies: {}`（6/6 环境一致）；`canvas2d.lied=false`、`canvasWebgl.lied=false`、`timezone.lied=false`、`screen.lied=false`；页面 `Resistance` 段 = **`extension: unknown`**（非 `puppeteer-extra`）。<br>canvas：同一 240×60 带文字画布，6 环境 `toDataURL` 哈希 **6/6 互异**、像素哈希 **6/6 互异**，每环境连读两次完全一致（`r2=true`）。<br>对照：`likeHeadlessRating = 38`（已登记的非阻塞项，内核固有）。 |
| 5 | gofmt / vet / test / -race | **PASS** | `gofmt -l .` → **空**；`go vet ./...` → **无输出**（exit 0）。`go test ./... -count=1 -v` → **515 个 `=== RUN`**、**511 PASS**（453 顶层 + 58 子测试，含 1 个二级子测试）、**0 FAIL**、**5 SKIP**；**15 个包 ok**（`launcher` 41.45s、`server` 13.5s 最慢）、2 个 `no test files`（`cmd/fpcanvas`、`cmd/mailmock`）；exit 0。`go test ./... -race -count=1` → **0 处 `DATA RACE`**、0 FAIL、exit 0。 |
| 6 | 前端 15 路由 × `mock=0/1`，console error 0 | **PASS** | 15 条路由（`windows / windows/new / proxies / network / extensions / accounts / sync / kernel / rpa / workspaces / mail / agent / updates / api / settings`）× 2 档 = **30 次加载**：console error **0**、`window.__errs` **0**、每次 `#view` 文本长度 ≥ 121 字符（无空白页）、左侧导航恒 15 项。<br>`mock=1` → 顶栏「离线演示」，**0 次**后端请求，12 行演示数据；`mock=0` → 顶栏「本机服务」，7 次真请求（`GET /windows`×3、`/groups` 等），渲染真库 2 行。<br>另测降级：把 base 指到死端口 → 明确报「本机服务 http://… 没有响应，已尝试回落离线数据但同样失败」+「本机 OpenAPI 服务未启动」，不假装成功。 |
| 7 | 并发 3 环境同时 open → 端口/pid 互异、各自 verify 正确 | **PASS** | 3 个 `POST /open` 同时发出：`pid 4014243/4014244/4014245`、`port 9300/9301/9302`，三者互异；各自 `verify` → `total=8 fail=0`、`hard 8/8`。扩到 **6 个环境同时运行**（`:9300`–`:9305`，pid 全互异）仍全部 `fail=0`，且 6 环境 canvas 互异。close 后再 open 同一环境 → 端口回收复用正常（9304 关→开复用），`ports/*.lock` 随之清理。 |
| 8 | 主动找茬 | **见 §③** | 共找到 **7** 个真实问题，其中 **2 个阻塞**（B1/B2），5 个非阻塞。 |

> 补充核对的交付面数字：Go **50,503 行**（31,959 实现 + 18,544 测试，154 个文件 / 69 个测试文件）✅；`=== RUN` **515** ✅；路由 **94** 条（`m.HandleFunc`）✅；OpenAPI **67** paths ✅；前端 **15** 视图 ✅；二进制 **15,177,996 B** / md5 `066e0ef7f44b456e3f668608646d0482` ✅。

---

## ③ 找到的问题（标注是否阻塞）

### B1 ·【阻塞】UI「导出」对从未打开过的环境 404 `no_profile`，正常第一步就失败

**用户路径（全新安装的最常见起点）**：`./start.sh --web` → 新建窗口（表单默认值直接保存）→ 点列表右上「导出」→ 弹窗默认「未勾选环境，将导出列表全部 N 个」→ 点「打包导出」。

**实测**：
```
POST /windows {"name":"SIGNOFF-NOOPEN","osType":"windows","count":1}   → 201
GET  /windows/{id}/export?types=bookmarks,history,tabs,cookies,passwords,indexeddb,storage,session
  → 404 {"error":{"code":"no_profile","message":"该窗口还没有 profile 目录: …/profiles/win_6520c4_0001"}}
对照：先 open 再 close，同一个 id 的导出 → 200（29 B 空包，X-Whorl-Files: 0）
```
**UI 层表现**（`#w-export` → 「打包导出」，1440×900 真浏览器）：`download` 事件 **0 次**、toast 红字
`1 个失败：EXP2: HTTP 404 GET /windows/.../export · {"error":{"code":"no_profile",…}}`；
若列表里多个未打开的环境，则「导出 K 个环境 · N 个失败」，且**一个文件都下不到**。
在 `data-ds4`（2 个新建环境，1 个开过）、`data-ds5`（干净库里新开一个从未打开的环境）、`data-ds7`（全新 1 个环境）三处分别复现，**100%**；UI 上「打包导出」后 `download` 事件 0 次、toast 计红。

**为什么算阻塞**：`window-archive` 导出是交付文档点名的核心能力（`README` §同步开关、`DELIVERY` §4.3 八项导出类型），而「新建完还没打开，先把环境备份走」是本产品最自然的动作（尤其"批量建完一次导出"）；`start.sh --web` 起来后默认列表为空，第一条路径必然撞上。

**修法方向**（未改代码，仅给建议）：`handleWindowExport` 在 profile 目录不存在时**生成一个只含清单的空 tar.gz（200 + `X-Whorl-Files: 0` + `X-Whorl-Note: 该环境尚未启动，导出为空包`）**，与「开关全关」的既有空包路径共用；或前端在导出前对 `status=idle && !lastOpenAt` 的环境跳过并显式说明「未启动，无数据可导出」，而不是抛 404 让整批失败。

---

### B2 ·【阻塞】「系统版本」下拉与 UA-CH `platformVersion` 脱钩，选 Win10 却对站点报 Win11

**用户路径**：新建窗口 → 「系统版本」下拉（选项 `Windows 11 23H2 / Windows 11 24H2 / Windows 10 22H2`，**默认 23H2**）→ 保存 → 打开 → 打开任意 https 站点读 `navigator.userAgentData.getHighEntropyValues(['platformVersion'])`。

**实测（各 8 次新建，看返回的 `platformVersion`）**：
```
osVersion = "Windows 10 22H2"  →  10.0.0 ×3, 13.0.0 ×3, 15.0.0 ×2   ← 5/8 报成 Win11
osVersion = "Windows 11 24H2"  →  10.0.0 ×2, 13.0.0 ×5, 15.0.0 ×1   ← 2/8 报成 Win10
osVersion = "Windows 11 23H2"（表单默认）→ 10.0.0 ×2, 13.0.0 ×3, 15.0.0 ×3
```
**从 UI 默认表单走（不切 tab、不动下拉，只填名字）连建 8 个**：`osVersion` 恒 `Windows 11 23H2`，`platformVersion` 分布 **`10.0.0`×2 / `13.0.0`×3 / `15.0.0`×3** —— 也就是说默认路径里 2/8 的新环境明明选了 Win11 却对站点自报 Win10。

在真实 chrome 里读回坐实（`https://example.com/`，安全上下文）：
```
store/UI: osVersion = "Windows 11 23H2"
browser : brands=[{Not;A=Brand,8},{Chromium,150},{Google Chrome,150}]
          platformVersion = "10.0.0"      ← 客户端提示说这是 Win10
          ua = …Chrome/150.0.0.0 Safari/537.36
```
代码侧根因：`fpgen.buildPlatform()` 对 windows 恒 `rg.pick([]string{"10.0.0","13.0.0","15.0.0"})`，**完全不看 `Window.OSVersion`**；而 `fpgen.go:329` 的注释自己写明「Win10 是 10.0.0，Win11 是 13/15」，`touchPointsFor()` 也按 `platformVersion` 反推「Win11 触屏概率 33%」。也就是说 `osVersion` 是纯展示字段，`platformVersion` 是纯随机字段，两者语义上应当绑定却没有绑定。

**为什么算阻塞**：`platformVersion` 是 UA-CH 高熵项，任何站点一读就有；用户在**默认表单**上选「Windows 10 22H2」（下拉前三个选项之一）后，环境对站点自报 Windows 11 —— 这正是本产品最要避免的「自相矛盾指纹」（README 已把「platformVersion 与 UA NT 版本不符」列为 🟡 中风险，见 `REALWORLD-TEST.md #16`）。`verify` 也没兜住：26 行里没有一行比对 `platformVersion`（`verify.go` 探针里无该字段），所以自动化验收看不出来。

**修法方向**：`buildPlatform` 接受「期望 OS 大版本」入参（由 `osVersion` 前缀解析 `Windows 10`→`10.0.0`、`Windows 11`→`13.0.0/15.0.0`），未填 `osVersion` 时才随机；同时在 `verify` 增一行 `userAgentData.platformVersion` 的硬比对，把这类漂移挡在交付前。

---

### P3 ·【非阻塞】导出成功提示里的 note 恒为乱码（HTTP 头直接塞 UTF-8）

每次**成功**导出都会在 toast 里看到：
`导出 6 个环境 | è¿è¡ä¸å¯¼åºï¼æ°æ®å¯è½ä¸ºå¿«ç§æ¶å» · …`
服务端字节是对的 UTF-8（`X-Whorl-Note: e7 aa 97 e5 8f a3 …` = 「窗口未运行，导出为磁盘当前内容」），但 HTTP 头按 RFC 7230 是 ISO-8859-1/latin-1 语义，浏览器（Chrome 150 实测）逐字节 latin-1 解码 → 双编码乱码，`res.headers.get('X-Whorl-Note')` 直接返回 `è¿è¡ä¸å¯¼åº…`（`charCodeAt` = 232/191/144…）。
影响：纯显示瑕疵，不影响导出内容（hash/字节数都正常）。修法：头里用 ASCII，或改放进响应体/`Content-Disposition` 的 `filename*=UTF-8''`。

### P4 ·【非阻塞】同一数据目录跑两个 `start.sh --web` 会撞写库（跨进程无文件锁）

`start.sh` 端口被占会**自动顺延**（第二次起在 52801/8100），两套栈共用同一个 `--home`，都打印「可用」。
实测：两个 serve 同时并发建窗口，16 次请求里 **1 次 500**：
`{"error":{"code":"store_error","message":"rename …/main-store.json.tmp …/main-store.json: …"}}`
（`Store.Update` 只有进程内 `sync.Mutex`，`persist()` 的 tmp 文件名固定，两个进程互相 rename 踩掉。）
单实例正常使用不受影响；但「手滑起两次」在单文件启动器上很常见，且失败是随机 500。建议：`--home` 加 `flock`（或 tmp 名带 pid）后拒绝/串行化。

### P5 ·【非阻塞】`verify` 的 `total` 与 `rows` 口径不一致

`GET /windows/{id}/verify` 返回 `total: 8`、`rows: [26 项]`；UI 用 `rows` 渲染，于是弹窗写「本次 **26** 项比对全部一致」，而后端契约里 `total=8`。两者都"对"，但同名不同义，外部 Agent 按 `total` 判断会误读。建议 `total` = `len(rows)`，硬指标数另开 `hardTotal`。

### P6 ·【非阻塞】全局 `/import` 是覆盖式 `Replace`，不清理在跑的内核

`POST /import {data:{windows:[…1 个]}}` → 200，窗口数变 1，但 `runtime.json` 里 5 条会话仍在、5 个 chrome 仍活着（`health.running=5 / windows=1`），这些内核从此在 UI 里没有对应行可关。当前 UI 未调用 `api.importAll`（全库导入仅 API 可达），所以按正常界面路径撞不到。建议 `Replace` 前对将被移除的 id 逐个 `Manager.Close`。

### P7 ·【非阻塞】创建参数宽松：`count=0/-1` 静默变 1；`name` 无长度上限

`{"count":0}` / `{"count":-1}` → **201 且各创建 1 个**（`count<1 → 1`），调用方以为"建了 0 个"。`name` 传 100,000 字符 → 201 并入库（UI 也**无 `maxlength`**），列表/导出会被这条超长串拖累。建议 `count<1` 返 400，`name` 限 200。

---

## ④ 「能做什么」（6 条，全部本轮实跑）

1. **一键起站、一键收工**：`./start.sh --web` 12–16s 内起 Go API(:52800)+静态站(:8099)，`/health` 200；`./stop.sh` 后进程/端口/pidfile 三清，连"起了两套栈"也能一次收干净（实测 52800+52801 两套同时被收掉）。
2. **环境全生命周期**：`create`（单个/批量）→ `open`（真 ungoogled-chromium 150，5–9s）→ `verify` → `close`（<1s，零残留）；对已关闭环境 verify 走 `ephemeral` 临时内核（4.5s，自带清理）。
3. **指纹读回可信**：`verify` 26 项逐项 expected/actual（含 UA、platform、核数、内存、languages、tz、UA-CH platform、tzOffset 双季节 480/420、screen、DPR、maxTouchPoints、webdriver、vendor、WebGL vendor/renderer、canvas 三读一致性、measureText、DOMRect、注入 marker），8 项 `hard` 硬判据全 pass。
4. **多环境互异且稳定**：6 环境同时开 → canvas 文本哈希 6/6 互异、像素哈希 6/6 互异、同环境重复读恒定；WebGL renderer 按配置真换（NVIDIA RTX 5060 Ti / 3060 / Intel Iris Xe / AMD 780M 都出现过）；屏幕 1440×900、1920×1080、2560×1440、1366×768、1536×864@1.25 都按配置真生效。
5. **检测站不露怯**：creepjs 6 环境 `liedTrue: []`、`numericLies: {}`、`extension: unknown`、canvas/timezone/screen 均 `lied:false`；`@media` 与 `matchMedia` 哈希相同（`e879c8b5`）。
6. **工程与运维可复现**：`gofmt` 空、`go vet` 干净、515 RUN 全绿、`-race` 0 race、`-trimpath` 重建 md5 逐字节一致；AES-256-GCM 存储带 `.previous` 回退；`/export`→`/import` 全量往返 200 且窗口数守恒；前端 15 视图 × 两档 mock 零 console error，后端不可达时给出明确诊断而不是假装成功。

---

## ⑤ 「不能做什么 / 已知限制」（6 条）

1. **不保证过检测站**：headless 仍有 `38% like headless`（内核固有，`hasKnownBgColor/prefersLightColor/noWebShare/noContentIndex/noContactsManager/noDownlinkMax` 等信号来自内核自身）；`WebGL MAX_*`（MAX_TEXTURE_SIZE / MAX_VIEWPORT_DIMS / MAX_VERTEX_UNIFORM_VECTORS）不按显卡型号伪造，与宿主渲染后端一致。
2. **字体与真 Windows 有差距**：宿主 fontconfig 只能造"有/无 + 度量"，本次实测 15 个常见字体探针在各环境全为同一集合（`fontCount=15`），字体集合本身不随环境互异（依赖宿主，非本次可修项）。
3. **只有单机单用户**：无登录/多用户鉴权，`X-Role` / `X-Workspace` 是**声明式**角色而非认证；api-key 明文交给前端（`localStorage` + URL query），`/health` 匿名可读。设计如此，不要暴露到公网。
4. **依赖第三方付费的能力不做**：临时邮箱/接码/代理商店均无内置实现；代理检测只做连通性与出口国别，不代购。
5. **部分开关只存不用**：`webGlRandomSwitch` 只落库不参与注入；`maxTouchPoints` 只有 0/10 两档；`osVersion` 目前**未联动** `platformVersion`（= 本次 B2）；`canvasRandomSwitch` 只在"每次读都抖"档生效。
6. **生命周期有硬边界**：`stop.sh` / 服务退出会带走**全部**在跑内核且不恢复 `running` 状态（进程组设计）；`kill -9` 服务端等于强停，正在跑的环境会全部消失；全局 `/import` 是覆盖式替换不同步清理内核（= P6）；未启动过的环境没有 profile，导出 404（= B1）。

---

## ⑥ 一句话总结

**工程质量与指纹质量都到了可交付水准（构建可复现、测试 515 全绿 0 race、creepjs 6 环境 0 lies、canvas 6/6 互异、并发 3/6 环境端口 pid 全互异、15 路由零报错），但默认路径上有两个必须修的问题：「新建完就导出」100% 失败、「系统版本」下拉 100% 空转（选 Win10 有 62.5% 让站点读到 Windows 11），所以本轮签「仍需修补」而不是「成品」——修掉 B1（空 profile 导出返空包）与 B2（osVersion 派生 platformVersion）即可转签。**

---

## 附：本轮复现命令（可逐条重跑）

```bash
cd <repo-root>
# 1 二进制
find app/core -name '*.go' -newer app/core/bin/whorl | wc -l          # → 0
(cd app/core && go build -trimpath -o /tmp/x ./cmd/whorl) && md5sum /tmp/x app/core/bin/whorl
# 2 起停
WHORL_HOME=$PWD/data-ds setsid ./start.sh --web >/tmp/s.log 2>&1 & sleep 14
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:52800/health   # → 200
./stop.sh
# 3/7 生命周期 + 并发
KEY=$(whorl apikey --home $PWD/data-ds); B=http://127.0.0.1:52800
curl -s -X POST $B/windows -H "Authorization: Bearer $KEY" -d '{"name":"S","osType":"windows","count":3,"languageView":"en-US","timezone":"America/Los_Angeles"}'
for id in win_…; do curl -s -X POST $B/windows/$id/open -H "Authorization: Bearer $KEY" -d '{}' & done; wait
for id in win_…; do curl -s $B/windows/$id/verify -H "Authorization: Bearer $KEY" | jq '{total,fail,hard:[.rows[]|select(.hard)].|length}'; done
# 5 测试
(cd app/core && gofmt -l . ; go vet ./... ; go test ./... -count=1 -v | grep -cE '^=== RUN' ; go test ./... -race -count=1)
# B1
curl -s -X POST $B/windows -H "Authorization: Bearer $KEY" -d '{"name":"NOOPEN","osType":"windows","count":1}' >/tmp/w.json
curl -s "$B/windows/$(jq -r .items[0].id /tmp/w.json)/export?types=bookmarks" -H "Authorization: Bearer $KEY" -w ' %{http_code}\n'   # → 404 no_profile
# B2
curl -s -X POST $B/windows -H "Authorization: Bearer $KEY" -d '{"name":"W10","osType":"windows","count":1,"osVersion":"Windows 10 22H2"}' | jq '.items[0].platformVersion'
```

## 附：本轮证据文件

`app/evidence/val-deliver/`：`gotest-v.log`（515 RUN 全量 -v）、`gotest-race.log`（-race 0 race）、
`fv-win_*.json`（3 环境并发 verify 原文）、`c6b.txt`（6 环境 canvas 哈希）、`l2.json`（列表快照）、
`verify.json` / `zhv.json`（en-US / zh-CN 双 locale verify 原文）、`open.json`（open 返回 pid/port）。
临时目录 `data-ds` ~ `data-ds7`、`/tmp/ds*`、`/tmp/rebuild` 已全部删除（`ls -d data-ds*` → 无）。
