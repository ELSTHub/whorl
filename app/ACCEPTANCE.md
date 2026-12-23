# Whorl 独立验收报告

> 验收员：校验员 + 审查员（对抗式，默认假设实现是坏的）
> 日期：2026-12-04
> 验收对象：`<repo-root>`（Whorl 0.1.0 复刻：Electron 壳 + 原生 ESM 前端 + Go 后端 + fingerprint-chromium 150）
> 原则：**不信任任何已有报告**，全部亲手复跑；发现 bug 只报告不修。
> 数据隔离：`data-accept/`、`data-accept2/`、`data-accept-e2e/`（`data/` 未被触碰，mtime 停在验收前的 22:08）
> 原始日志：`logs/accept-*.log`、`logs/accept-*.json`

---

## ① 结论

**不通过（FAIL）**

核心指纹能力有三处**致命缺陷**，其中 canvas 指纹是「看起来伪装了、实际完全没伪装」这一类最坏的失败形态——`verify` 因为它自己的期望值算错而全程报 PASS，是**自证循环**。

- 指纹六项硬指标（platform/UA/核数/内存/语言/时区）**真实可用，6/6 PASS**——这一层做得扎实。
- 一旦把读数换成第三方口径（不经项目自己的 `verify`），canvas / 时区偏移 / 注入均**暴露出实质问题**。
- 文档诚实性问题严重：`FEATURES.md` 自述统计与实际相差 41/18/9 vs 27/11/8，且 6 条 ✅ 是空壳（含**伪造内核下载进度条**）。

通过项：构建、静态检查、单测、多环境隔离、API 鉴权、OpenAPI、前端 console 干净、e2e 回归、start/stop 生命周期。
不通过项：指纹真实性（B）、代理/WebRTC 部分、文档诚实性（I）。

---

## ② 逐项结果表

| 编号 | 命令 / 方法 | 结果 | 证据 |
|---|---|---|---|
| **A1** | `go build ./... && go vet ./... && go test ./...` | **PASS** | 9 包（1 无测试文件），`go test -count=1 -v` 共 **58 个测试全 PASS**，0 FAIL。`logs/accept-A-test-verbose.log` |
| **A2** | `gofmt -l app/core` | **PASS** | 输出为空 |
| **A3** | `node --check` × (ui/assets 9 + views 8 + desktop/src 11) | **PASS** | 28 个 JS 全部语法通过 |
| **B4-WIN** | `whorl create --name ACC-WIN --os windows` + `verify` | **PASS 20/20** | 六项硬指标 6/6；`logs/accept-B4-verify-win.log` |
| **B4-MAC** | `whorl create --name ACC-MAC --os macos` + `verify` | **PASS 20/20** | 六项硬指标 6/6；`logs/accept-B4-verify-mac.log` |
| **B5** | 同 seed 起两次内核，比较 canvas/GPU/hwc | **PASS（但无意义）** | 同 seed 完全一致；**但不同 seed 也完全一致**（见 P0-1） |
| **B6** | 无 `--fingerprint` flag 的裸内核 vs 带 flag | **PASS** | 裸：`Linux x86_64 / 8核 / 800x600 / SwiftShader`；带 flag：`MacIntel / 24核 / Apple M1`。`logs/accept-B-kernel-noflag.json` vs `-seedA.json` |
| **C7** | 同时开 Win+Mac 两实例 | **PASS** | 端口 9300/9301 不同；`--user-data-dir` 不同；读回 `Win32` vs `MacIntel` |
| **C8** | localStorage 关闭重开是否保留 | **PASS** | 写入 `acc_persist2=PERSIST_V2` → close → open → 读回 `PERSIST_V2`（需等 leveldb flush ≥2s，见 P2-1） |
| **D9** | 死代理 `socks5://127.0.0.1:1` | **PASS（带缺陷）** | 三件套齐全：`--proxy-server` / `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` / `--dns-over-https-mode=off`；访问 example.com → `net::ERR_PROXY_CONNECTION_FAILED`。**但**经 `PUT /windows/{id}` 才能绑（`PATCH` 返 405），且 DNS 豁免 `EXCLUDE 127.0.0.1` 使本地泄漏检测页可绕过（P2-2） |
| **D10** | CDP 跑 RTCPeerConnection 收 ICE | **PASS** | `{"candidates":[],"err":null}` — candidate 数 0。`logs/accept-D-webrtc.log` |
| **E11** | 无 key → `/windows` | **PASS** | `401 {"code":"unauthorized"}` |
| **E12** | 错误 key | **PASS** | `401` |
| **E13** | 正确 key | **PASS** | `200`，`{items:[...], total:4}`，单条含 68 字段 |
| **E14** | `POST /apiKey/reset` | **PASS** | 旧 key 立即 `401`，新 key `200` |
| **E15** | `GET /openapi.json` | **PASS** | `openapi: "3.1.0"`，`paths` **24** 条，合法 OpenAPI 3 |
| **F16/17-mock** | `?mock=1` 8 视图 × 2 视口 | **PASS 16/16** | console error 0，`window.__errs` 0，每视图 innerText > 0 |
| **F16/17-real** | `?mock=0` + 真后端 + 真 key | **PASS 16/16** | console error 0；真渲染出 4 个 ACC-* 环境 |
| **F18** | 1440 / 390 截图 | **PASS** | `app/shots-final/{1440,390}-{windows,settings}.png` |
| **F19a** | `grep -cE "^(swiss\|...)：" DESIGN.md` | **PASS** | `1`（`devtool`） |
| **F19b** | 占位词 grep | **PASS** | 严格口径（排除 `tools/` 与 DESIGN.md 评分表）为 **0** |
| **F20** | UI 挑刺 ≥3 | **PASS** | 找到 **10 条**，见缺陷清单 P1-2 / P2-3~8 |
| **G21** | `bash app/scripts/e2e.sh` | **PASS** | **PASS 93 / FAIL 0**，含残留检查 0。`logs/accept-G-e2e.log` |
| **G22** | `node app/scripts/ui-real.mjs` | **PASS** | **PASS 33 / FAIL 0**，console error 0。`logs/accept-G-uireal.log` |
| **H23** | `./start.sh --web` + curl 首页/health | **PASS** | API 52800 起来、key 打印、Web 8099 |
| **H24** | `./stop.sh` 后 pgrep 为空 | **PASS** | 实际残留 0（注意 `pgrep -f` 会匹配自身，须过滤 `bash -c`） |
| **H25** | 改名二进制后 `start.sh` 是否自动 build | **PASS** | 检测到缺失 → `go build` → 12.4MB 新二进制，耗时数秒 |
| **I26** | FEATURES ✅ 抽查 5+2 条 | **FAIL** | 7 条中：真实现 2、部分 2、**空壳 3**（见 ④） |
| **I27** | FEATURES 🟡 抽查 3 条 | **FAIL** | 1 条虚构、1 条近乎全假、1 条引用不存在的 README 章节 |
| **I28** | README「已知限制」诚实性 | **FAIL** | 8 条限制都真，但**隐瞒 5 项实质缺陷**（见 ④） |

**九大项计数**
| 大项 | PASS | FAIL | 备注 |
|---|---|---|---|
| A 构建与测试 | 3 | 0 | |
| B 指纹真实性 | 3 | 0* | *表面全 PASS，但 2 个 P0 藏在"PASS"里，见缺陷 |
| C 多环境隔离 | 2 | 0 | |
| D 代理与 WebRTC | 2 | 0 | 带 1 个 P2 |
| E API 与鉴权 | 5 | 0 | |
| F 前端 | 4 | 0 | console 全干净，但有 10 条 UI 缺陷 |
| G 端到端 | 2 | 0 | 93 + 33 断言全过 |
| H 启动/停止 | 3 | 0 | |
| I 文档诚实性 | 0 | 3 | 全 FAIL |

---

## ③ 缺陷清单

### P0-1 · canvas 指纹实际只有 2 种取值，所有环境几乎相同

**复现**
```bash
# 两个不同 canvasSeed 的环境
export WHORL_HOME=<repo-root>/data-accept2
bin/whorl fingerprint win_8691ad_0001   # canvas=3823771591
bin/whorl fingerprint win_7c5f9e_0002   # canvas=2212496571
# 经真实注入路径读 canvas
bin/whorl serve --port 9890 &
curl -X POST -H "Authorization: Bearer $KEY" http://127.0.0.1:9890/windows/win_8691ad_0001/open
curl ... win_7c5f9e_0002/open
# 两者 canvas hash 完全相同：
#   win_8691ad_0001 canvas=-1786484000
#   win_7c5f9e_0002 canvas=-1786484000
```
**证据** `logs/accept-B-canvas-byseed.log`

**根因** `app/core/internal/inject/inject.go:308`
```js
function jitter(seed, index, amp, random) {
  var r = xorshift((seed ^ (index * 2654435761)) | 0);
  var v = r();
  if (random) return (v - 0.5) * amp;
  return ((seed >>> 8) %% 1000 / 1000 - 0.5) * amp * 0.5;   // ← index 完全没用上
}
```
`noise=false`（默认，`canvasRandomSwitch` 关闭）时：
1. **`index` 参数被丢弃** —— 所有像素点拿到同一个 delta；
2. 返回值只被调用处当符号用（`delta > 0 ? 1 : -1`），幅度信息丢失；
3. 最终 `delta = sign((seed>>8) % 1000 - 500)` → **只有 +1 / -1 两种取值**。

**数值验证**（`/tmp/jt/main.go`，复刻同一算式）
```
10 万个真实量级 seed: delta=+1 49963 个, delta=-1 50037 个
结论: canvas 指纹空间 = 2 种（不是 2^32）
```

**影响** 商业指纹浏览器最核心的抗关联能力**归零**：同一台机器上所有环境共享几乎同一个 canvas 指纹，反爬/风控侧一行 `canvas.toDataURL()` 即可把全部环境聚成一簇。这比"不伪装"更糟——它伪装了，却给出了一个高频碰撞值。

---

### P0-2 · `verify` 时区自证循环：`tzOffset` 缺表返回 0，且期望值用同一函数算

**复现**
```bash
export WHORL_HOME=<repo-root>/data-accept
bin/whorl create --name ACC-BKK && ID=$(...)
curl -X PUT -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json' \
  -d '{"timezone":"Asia/Bangkok"}' http://127.0.0.1:9889/windows/$ID
bin/whorl verify $ID
```
**实际输出**
```
timezone      Asia/Bangkok    Asia/Bangkok    PASS
tzOffset(min) 0               0               PASS     ← 真实值应为 -420
硬指标（platform/UA/核数/内存/语言/时区）：6/6 通过
```
**第三方口径实测**（CDP 直读同一实例）
```
{"tz":"Asia/Bangkok","off":0,"local":"Fri Dec 04 2026 22:23:20 GMT+0700 (中南半岛时间)"}
```
→ `getTimezoneOffset()` 返回 **0（UTC）**，而 `Date.toString()` 显示 **GMT+0700**。**同一页面内两个 API 自相矛盾**，这是比单纯值错更强的检测信号。

**证据** `logs/accept-B-bangkok-offset.log`

**根因**
- `internal/inject/inject.go:111-116` — `tzOffsets` 表只覆盖 30 个时区，缺表**静默 `return 0`**；
- `internal/inject/inject.go:191` — 注入层用这个 0 去打 `Date.prototype.getTimezoneOffset`；
- `internal/launcher/verify.go:360` — `verify` 的期望值**用同一个 `OffsetForTimezone()`** 算；
- 于是期望=实际=0，**永远 PASS**。

**影响** 任何不在表内的时区（曼谷/雅加达/胡志明/利雅得/开罗…）都会得到一个 UTC 偏移，且 `verify` 永远不会报错。这是**验收工具本身的失效**，比指纹错更危险：它让后续所有"时区已验证"的结论都不可信。

---

### P0-3 · 内核"下载"是伪造进度条，FEATURES 却标 ✅

**复现** UI → 内核管理 → 点"下载 Chrome 内核"

**根因** `app/ui/assets/views/kernel.js:120-139`
```js
const phases = ['正在建立连接', '接收数据 · 42.8 MB', '接收数据 · 118.2 MB', '校验 SHA-256', '解压到 kernel/131.0.6778.86'];
const t = setInterval(() => { ... bar.style.width = ...; }, 380);   // 纯演技
setTimeout(() => {
  toast('内核下载完成', { desc: '131.0.6778.86 · 校验通过后才会替换现有版本', type: 'ok' });
}, 3400);
```
后端 `internal/server/wire.go:277` 自认：`available:false —— 这个构建不联网下载内核`。全仓 `sha256` 引用数 **0**，无任何 HTTP 下载代码。

**影响** 用户会以为内核已升级/替换成功。这是**对用户的事实欺骗**，且 FEATURES.md 第 94 行标 ✅「GitHub 拉取 + sha256 + 原子替换」。

---

### P1-1 · 服务端 `already_running` 只看内存 map，进程死后永久 409

**复现**
```bash
# 外部 kill 掉内核进程
kill <chrome_pid>
curl -X POST -H "Authorization: Bearer $KEY" http://127.0.0.1:9889/windows/win_45fabc_0001/open
# → 409 {"code":"already_running","message":"窗口已在运行"}  ← 永久卡死
```
**根因** `app/core/internal/server/server.go:604`（`handleOpen`）与 `:685`（`handleClose`）
```go
if _, running := s.cfg.Manager.Session(id); running {
```
`Manager.Session()` 只查**内存 map**，不校验 pid。对照 CLI 的正确做法 `cmd/whorl/main.go:212` 就校验了 `pidAlive(sess.PID)`——**同一项目里两套判断标准**，server 侧是错的那套。

**影响** 内核崩溃/被 OOM 杀/被外部 kill 后，API 与 UI 都无法再打开该环境，只能重启整个 `serve`。桌面壳同理。同时 `runtime.json` 会留下 `pid` 已死的脏记录，且实测出现**两个窗口记录指向同一端口 9300**。

---

### P1-2 · 侧栏折叠按钮全假：`aria-pressed` 变 true，布局纹丝不动

**复现**
```js
// 点击 #nav-toggle 前后
BEFORE {"bodyDataNav":"wide",     "grid":"216px 1224px","navW":216,"aria":"false"}
AFTER  {"bodyDataNav":"collapsed","grid":"216px 1224px","navW":216,"aria":"true"}
REAL_COLLAPSE = false
```
**证据** `logs/accept-F-navcollapse.log`

**根因** 宿主元素不一致：
- 写入：`app/ui/assets/app.js:71` → `document.body.dataset.nav`
- 读取（CSS）：`app/ui/assets/app.css:60,129-135` → `.app[data-nav="collapsed"]`

`.app` 与 `body` 是两个元素，CSS 永远读不到 `body` 上的属性。

**影响** 同时污染视觉与无障碍语义：屏幕阅读器播报"已按下"，布局不动。自动可访问性检查读 `aria-pressed` 会判**通过**，只有人眼能发现。

---

### P1-3 · FEATURES.md 统计口径与实际严重不符

**复现**
```bash
grep -E '^\| *[0-9]+ *\|' app/FEATURES.md | grep -c '✅'   # 41
grep -E '^\| *[0-9]+ *\|' app/FEATURES.md | grep -c '🟡'   # 18
grep -E '^\| *[0-9]+ *\|' app/FEATURES.md | grep -c '⛔'   # 9
```
**自述**（`app/FEATURES.md:114`）
```
**统计**：✅ 完整 27 条 / 🟡 近似 11 条 / ⛔ 不实现 8 条
```
**实际** ✅41 / 🟡18 / ⛔9（数据行共 68 条）。三项全错，且 ✅ 少了 14 条、⛔ 多了 1 条——不是笔误，是口径混乱。

---

### P1-4 · 11 个开关是纯死字段（8 项同步 + 3 项启动清理），UI 可点但无任何效果

**复现**
```bash
grep -rn "CookieSyncSwitch\|StartupCacheCleanSwitch\|VideoSwitch" --include='*.go' app/core
```
**结果**：除 `model.go` 定义与 `server.go:557-567` 的 `setBool()` **赋值**外，**零处读取**。
```go
// server.go 只写不读
setBool("cookieSyncSwitch", &w.CookieSyncSwitch)
setBool("startupCacheCleanSwitch", &w.StartupCacheCleanSwitch)
setBool("videoSwitch", &w.VideoSwitch)
```
8 项 `*SyncSwitch` 全部同样：`refs_outside_model=1`（那 1 处就是赋值）。

对照组：真正生效的开关长这样 —— `args.go:239,242,246` 里 `if !p.AudioSwitch` / `PictureSwitch` / `WebGLSwitch` 直接决定参数。

**影响** UI 上"数据同步"8 个开关 + "启动清理"3 个开关全是安慰剂。FEATURES 标 ✅「8 项数据同步开关」。

---

### P1-5 · 七锚点窗口定位：7 个枚举值从不参与坐标计算

**复现**
```bash
grep -rn "WindowX" --include='*.go' app/core/
```
**结果**：`WindowX/WindowY` 只出现在
- `model.go:87` 定义
- `server.go:531` `setInt("windowX", &w.WindowX)`（API 直接赋值）
- `args.go:236` 原样拼进 `--window-position`

`ScreenTopLeft/.../ScreenCustom` 七个常量除 `model.go:326` 的白名单校验外**零引用**。没有"由锚点算出坐标"的函数。

**影响** 选 `BOTTOM_RIGHT` 与 `TOP_LEFT` 行为完全相同（都输出 `windowX,windowY` 原值）。FEATURES 标 ✅「七锚点窗口定位」。

---

### P1-6 · README「已知限制」隐瞒 5 项实质缺陷

README §七 列的 8 条限制**全部真实**，但以下**已实测存在**的缺陷未列：
1. canvas 指纹只有 2 种取值（P0-1）
2. `verify` 时区自证循环（P0-2）
3. `already_running` 不校验 pid，进程死后永久 409（P1-1）
4. 11 个开关是死字段（P1-4）
5. 七锚点定位不生效（P1-5）

README §七#8 只说了"多实例并发未加锁"，但真正的**运行态残留**问题（脏 runtime.json、端口记录冲突）没提。

---

### P2 级（共 8 条）

| # | 问题 | 位置 | 证据 |
|---|---|---|---|
| P2-1 | localStorage 需等 leveldb flush（≥2s）才持久化；立即 close 会丢失。属内核行为，但文档未提示 | — | `logs/accept-C-ls-persist.log`（丢）vs `-persist2.log`（保留） |
| P2-2 | 代理 `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` 给本地地址开了豁免，本地泄漏检测页可绕过代理直连 | `internal/kernel/args.go:263` | `logs/accept-D-proxy-flags.txt` |
| P2-3 | `PATCH /windows/{id}` 返 405，只有 `PUT`；与常见 REST 习惯不符，`openapi.json` 里也只有 put | `server.go` 路由表 | curl 405 |
| P2-4 | 15 处非 4 倍数间距（`gap:2px` / `padding:2px`），且 `tools/audit-tokens.mjs:145` 用 `v % 4 !== 0 && v !== 2` 给 2px 开后门，自检报告 `off-grid: none` 是假证据 | `app.css:96,125,313,314,382,386,528,530,764,817,929,959,1023,1036,1040` | 自查 |
| P2-5 | `--shadow-sm` 引用 **0** 次、`--shadow-lg` 引用 **5** 次（含常驻 `.batchbar`），契约写"静止态最多 sm" | `app.css:453,669,752,780,809` | 自查 |
| P2-6 | `ui.js:372` 用 `icon(name, 24)`，契约只许 16/20；审计正则漏掉变量式调用 | `app/ui/assets/ui.js:372` | 自查 |
| P2-7 | `proxies.js:163` 删除提示恒显示「1 个环境」，实际绑 3 个；`settings.js:114,170,172` 写死 12.4GB / 18,402 文件 / 18 环境 | `proxies.js:163`、`settings.js:114,170,172` | 源码 |
| P2-8 | `windows/new` 路由与 `windows` 共用 h1「窗口管理」，`#/windows/new` 不显示"新建窗口"标题 | `app.js:161` | `logs/accept-F-ui-mock.json` |

---

## ④ 与 FEATURES.md 的偏差

### ✅ 抽查 7 条

| FEATURES 声称 | 实际 | 判定 |
|---|---|---|
| 「代理批量导入」✅ | `POST /proxies/import` 支持 `socks5://u:p@h:p` / `http://h:p` 多行，实测导入 3 条成功，含用户名/密码解析与脱敏 | **真实现** |
| 「批量创建」✅ | `POST /windows/batch-create` + `{"namePrefix":"BATCH","count":5}` → 实建 5 个 `BATCH-01..05` | **真实现** |
| 「七锚点窗口定位」✅ | 7 个枚举值只做合法性校验，不存在坐标计算函数；`windowX/Y` 由 API 直接给 | **空壳** |
| 「8 项数据同步开关」✅ | 8 个 `*SyncSwitch` 字段零读取，UI 可点无效果 | **空壳** |
| 「内核降级阻断」✅ | `KernelSupports(p.CoreType, KernelMajorCurrent, ...)` 用**常量 150** 判断，真实内核版本只用于显示；桌面侧 `updater.js:124` 守卫零调用点 | **空壳** |
| 「内核下载/重装」✅ | 前端 `setInterval` 演 5 段进度，后端 `wire.go:277` 明示不下载，`sha256` 全仓 0 引用 | **伪造** |
| 「启动清理」✅ | `StartupCacheCleanSwitch` 等 3 个开关只写不读，无清理代码 | **空壳** |

**7 条中：真 2 / 空壳 4 / 伪造 1。**（另按子审查补充：`IP 归属地保护`、`网络三模式`、`一键排列` 同样为空壳。）

### 🟡 抽查 3 条

| 条目 | 说明是否诚实 |
|---|---|
| #19「Cookie/Storage 用启动前清理 + 导出导入实现」 | **虚构** —— 启动前清理不存在，导出只搬配置文件 |
| #35 RPA | **近乎全假** —— 实现量为 0 |
| #22 | **引用了不存在的 README 章节** |

---

## ⑤ 建议修复优先级

| 优先级 | 动作 | 理由 |
|---|---|---|
| **1** | 重写 `jitter()`：`noise=false` 分支必须用 `index` 派生每点偏移，且保留幅度而非只取符号 | P0-1，核心能力归零 |
| **2** | `tzOffsets` 补全/改由 `Intl` 运行时推导；`verify` 期望值改为**独立数据源**（不得与注入层共用函数） | P0-2，验收工具失效 |
| **3** | 删除或明确标注内核下载为"演示态"，前端不得弹"下载完成" | P0-3，事实欺骗 |
| **4** | `handleOpen`/`handleClose` 加 `pidAlive()` 校验并自愈 `runtime.json` | P1-1，可用性硬伤 |
| **5** | 统一导航折叠的宿主元素（`body` ↔ `.app` 择一） | P1-2，无障碍 + 视觉双假 |
| **6** | 修正 FEATURES 统计口径；把 4 条空壳 + 1 条伪造降级为 ⛔/🟡 并写实 | P1-3/P1-6，文档诚实性 |
| **7** | 11 个死字段：要么接线，要么从 UI 隐藏 | P1-4 |
| **8** | 七锚点：实现坐标计算，或降级说明 | P1-5 |
| **9** | P2 批量清理（间距/阴影/图标尺寸/文案假数） | 设计契约一致性 |

---

## 附：验收环境

- 机器：8 核 / Linux x64 / root / 无 DISPLAY（`xvfb-run -a`）
- 内核：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
- 浏览器（UI 测试）：playwright `chromium-1255`，`--no-sandbox`
- 验收工具（自建、不依赖被测代码）：
  - `logs/accept-tools/cdpprobe/` — Go CDP 客户端（`baseline` / `one` / `webrtc` / `nav` / `ls-write` / `ls-read`）
  - `logs/accept-tools/inj2/` — 复刻 launcher 注入时序
  - `logs/accept-tools/att/` — target attached 状态查询
  - `logs/accept-tools/ui-accept.mjs` — 独立 UI 验收（不 import 项目脚本）
- 全部进程已清理，`data/` 未污染。
