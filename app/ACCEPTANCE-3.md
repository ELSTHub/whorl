# Whorl 第三轮独立验收报告（N1–N7 修复核实）

> 验收员：校验员（**未参与本项目任何环节**，第三轮独立复跑）
> 日期：2026-12-05
> 对象：`<repo-root>`。第一轮 FAIL（`app/ACCEPTANCE.md`）、第二轮 FAIL（`app/ACCEPTANCE-2.md`，3×P0 修好 + 7 条新缺陷）
> 原则：**不信任任何修复报告**。全部结论来自本轮亲手执行的命令与自建探针输出；项目的 `verify` 只作旁证，不作口径。
> 数据隔离：`data-acc3/`（本轮全部实验）、`data-acc3-e2e/`（e2e）、`data-acc3-start3/`（start.sh）。`data/` 未被触碰（mtime 仍为 `12-04 22:58`，`main-store.json` 仍 `12-04 22:08`）。
> 日志：`logs/acc3-*.log`、`logs/acc3/beacons.log`（document 自报信标）、`logs/acc3-e2e.log`、`logs/acc3-ui.log`
> 探针与测试页（可复用）：`app/probe3/site/`（主源 8899）、`app/probe3/cross/`(跨源 127.0.0.2:8898)、`app/probe3/tool/`（`acc3probe`，Go 单文件 CDP 工具，**不 import 被测项目任何包**）

---

## ① 结论

**不通过（FAIL），但比第二轮大幅前进：N1–N6 的主路径确实修好了，N7 仍有残留；同时新代码引入 4 条新缺陷（1×P0、2×P1、1×P2）。**

关键进展（全部经我自己的探针实测，非项目自证）：

- **N1 弹窗注入真修好了。** `target=_blank` 链接、`window.open()`、连点 5 次、3 层嵌套弹窗、动态插入的跨进程 iframe（OOPIF）、Worker 里的 `OffscreenCanvas` —— **六条路径的首个 document 全部带补丁**。判定依据不是"事后再读"，而是**页面自己在 `document_start` 同步阶段通过 `new Image()` 打的信标**：`hasWhorl:true`、`canvas` 与主 tab 逐字节相同、`screen` 是伪装的 1920×1080 而不是裸内核的 800×600。
- **N2 CLI open 真修好了。** 前台阻塞模式下连导航 3 次全部 `hasWhorl:true`；弹窗也注入；Ctrl-C 后 CLI 退出、chrome 归零、`runtime.json` 清空。
- **N3 400 脏写真修好了。** 4 组非法值全部 400 且**回读仍是旧值**；部分合法+部分非法的混合请求（`deviceCpu:32` + 合法字段）也是原子拒绝，合法字段没被顺手写进去。
- **N5 真修好了，而且双向都验过。** `kill -9 serve` → chrome 存活 → 重启 serve → 日志明确 `已接管`，导航后 `hasWhorl:true` 恢复；我手工把一条记录的端口改成不可达端口后重启，API 返回 `injectionLost: true` 且 stderr 有 `⚠` 告警块 —— **不是静默假装正常**。
- **N6 真修好了。** 纯函数矩阵 10 种「屏幕×窗口」组合，**全部 7 组互异、全部无负坐标**，包括「窗口 3000×2000 / 屏幕 1366×768」和「窗口 1366×768 / 屏幕 1366×768」（贴满）这两个上一轮塌缩的场景。
- 回归全绿：`gofmt`/`vet` 空、`go test` **10 包 / 166 个 Test 函数 / 171 次 RUN / 163 PASS / 3 SKIP / 0 FAIL**、`go test -race ./...` **9 包全 ok、0 个 DATA RACE**、e2e **94/0**、ui-real **33/0**（console error 0）、start→curl→stop 无残留。

本轮新发现（这是判 FAIL 的原因）：

1. **P0 · `startupUrl` 被拼成 `--http://...`，启动页彻底失效。** `internal/kernel/args.go` 的 `dedupe()` 对**所有**参数条目做 `"--"+name` 归一化，而 `commonArgs` 把裸 URL 当成一条参数塞进去 → 真实 cmdline 里出现 `--http://127.0.0.1:8899/`。后果不是"少开一页"：每个环境启动都停在 `chrome://newtab`，用户设的启动页 100% 不生效，且这是**内核会当成未知 flag 静默吞掉**的一类脏参数。上一轮两个验收员都没发现，因为都在"手工导航之后"才读数。
2. **P0 · 外部客户端开页的首个 document 仍然是裸的（N1 的残留面）。** 只要页面不是由"页面自己 `window.open`"打开的，而是由 CDP `Target.createTarget`（Selenium / Puppeteer / Playwright / 任何自动化或第三方工具）打开的，**首个 document 8/8 没有注入**：`hasWhorl:false`、`canvas=36dd7ba4`、`screen=[800,600]`。信标证据：`g1..g8` 全部 `whorl=false`。项目自己的 `verify` 恰好走的就是 `Target.createTarget`，所以它**靠 `addScript + Page.reload` 手动补救**（`verify.go:256` 注释自认"探针页这种一帧就加载完的页面很可能在注入落地之前就跑完了"）—— 也就是说，项目**知道**这条路径有竞态，只在自己的验收工具里补了，产品路径没补。
3. **P1 · `open <id> --detach` 被静默忽略。** Go `flag` 包在遇到第一个非 flag 参数后停止解析，`open win_xxx --detach` 的 `--detach` 变成位置参数被丢掉：实测 CLI **仍然前台阻塞 60s 直到超时**，stderr 一个字都没有。只有 `open --detach <id>` 才生效。README / help 写的都是 `open <id> --detach` 的语序。
4. **P1 · `ReattachAll` 串行 + `PIDAlive` 误判，serve 启动被拖到 24.5s。** 3 条不可达记录让启动等了 **24560ms**（每条 8s CDP 超时，串行）；`runtime.json` 里 10 个会话就是 80s。更糟的是 `zz_dead1/zz_dead2`（pid=1/2，是我造的假 pid，`syscall.Kill(1,0)` 因为 root 权限返回 nil）被**判成"已接管，注入链恢复"**并写进 `ok` 清单 —— 明明没有任何 CDP 连接建立。
5. **P2 · UI 完全不显示 `injectionLost`。** API 字段有了（`{"injectionLost":true}` 实测可见），但 `app/ui/assets/views/windows.js` 与 `ui.js` 里 `injectionLost` **零出现**，`statusText` 只有 `running/stopped/error/unknown`。用户看到的仍是绿色"运行中"。这正是 N5 修复声称要避免的"UI 无任何提示"。
6. **P2 · `--window-size` 静默缩放与 `windowWidth/windowHeight` 字段语义冲突。** 用户设 1280×800、屏幕 1366×768 时，内核真实拿到 `--window-size=1064,664`，但 API 回读字段仍是 `1280×800`，注入层 `outerWidth` 也报 1280 —— **同一个环境的"声明尺寸"和"实际尺寸"三处不一致**（API 1280 / cmdline 1064 / `clientWidth` 1064 / `innerWidth` 伪造 1280），且 `matchMedia('(min-width:1280px)')` 返回 **false** 而 `innerWidth===1280`，这是一条自相矛盾的强检测信号。
7. **P2 · N7 文档残留未清。** `startupUrl` 仍不在 README §7「只存不用」清单（而它是**真的用了、且用错了** —— 比"只存不用"更该写）；`FEATURES.md` 有 **2 处**引用「README 限制 #8」指代"噪声总开关 / IP 归属地"，而 README 现 #8 是"数据目录并发"，编号漂移照旧。

---

## ② 逐项结果表

| 编号 | 方法 | 实测输出 | 判定 |
|---|---|---|---|
| **1-a** | 3 环境（Win/Mac/Linux，不同 canvasSeed / 不同 timezone）× 主 tab | `9ecd6f31`/Win32/NY `-300`；`82282478`/MacIntel/Bangkok `+420`；`b9dc8450`/Linux x86_64/Berlin `+60` —— 3 组互异 | PASS |
| **1-b** | 同 3 环境 `target=_blank` 链接真实鼠标点击（`Input.dispatchMouseEvent`）→ 弹窗信标 | 3 个弹窗 `sync` 阶段即 `hasWhorl:true`，canvas 与各自主 tab **逐字节相同**，`screen=[1920,1080]`；`bodyText` 13→290→303（非白屏） | PASS |
| **1-c** | `window.open()` 按钮点击 × 3 环境 | 同上，`sync` 阶段 `hasWhorl:true`；`who=windowopen` 9 条信标全部命中 | PASS |
| **1-d** | 连点 5 次 `window.open()` × 3 环境 | 每个环境 5/5 弹窗全部注入；信标 `5 Win32 / 5 MacIntel / 5 Linux` 全部 `hasWhorl:true`，canvas 与主 tab 一致 | PASS |
| **1-e** | 3 层嵌套：主→nest1→nest2→probe | 第 3 层 `via=nest3` 的 `sync` 信标 `hasWhorl:true`、canvas 与主 tab 相同；3 环境全绿 | PASS |
| **1-f** | 跨进程 iframe（OOPIF，`127.0.0.2:8898`）× 3 环境 | `type=iframe` 独立 target 真实出现（证明 si 隔离生效）；`hasWhorl:true`、canvas 与主 tab 相同 | PASS |
| **1-g** | 页面 `load` 后动态 `appendChild(iframe)` + `new Worker()` | 动态 OOPIF 与动态 worker 均 `hasWhorl:true`、canvas 与主 tab 相同 | PASS |
| **1-h** | Worker 内 `new OffscreenCanvas(220,50)` + `getImageData` × 3 环境 | worker target 读到 `hasWhorl:true`、`canvas` 与主 tab **相同**、`tz`/`off`/`platform`/`hwc` 全部一致 | PASS |
| **1-i** | 裸内核基线对照 | 任何未注入的 document 一律 `canvas=36dd7ba4`、`screen=[800,600]`（= ACCEPTANCE-2 记录的 `38861867`/`800x600` 同类基线，哈希算法不同故值不同） | 基线确立 |
| **1-j** | 外部客户端 `Target.createTarget` 开页 × 8 次（信标口径） | **8/8 `hasWhorl:false`、`canvas=36dd7ba4`、`screen=[800,600]`** | **FAIL（新缺陷 P0-2）** |
| **2-a** | `whorl open <id>` 前台 → 连导航 3 次 | 3 次全部 `hasWhorl:true`、`canvas=e20b4ba0` 恒定、`screen=[1920,1080,1040,24]` | PASS |
| **2-b** | 前台模式下再 `window.open` 弹窗 | 弹窗 `hasWhorl:true`、canvas 与主 tab 相同 | PASS |
| **2-c** | `open <id> --detach`（help/README 的语序） | **前台阻塞至 60s timeout，stderr 无任何警告** —— flag 被当位置参数丢弃 | **FAIL（新缺陷 P1-1）** |
| **2-d** | `open --detach <id>`（正确语序） | stderr 有完整 `⚠ detach 模式：…注入不再生效…`；进程立即退出（exit 0）；随后导航实测 `hasWhorl:false`（警告属实） | PASS |
| **2-e** | 前台模式 SIGINT | CLI 退出、`已关闭。`、chrome 计数 **0**、`runtime.json` → `[]`、端口 9300 关闭 | PASS |
| **3-a** | `PUT {"deviceMemory":999}` | 400 `deviceMemory 只接受 1/2/4/8 档`，回读仍 `8` | PASS |
| **3-b** | `PUT {"timezone":"Mars/Olympus"}` | 400 `不是合法 IANA 时区`，回读仍 `Asia/Bangkok` | PASS |
| **3-c** | `PUT {"windowWidth":-1}` | 400 `windowWidth 越界`，回读仍 `1280` | PASS |
| **3-d** | `PUT {"maxTouchPoints":999}` | 400 `maxTouchPoints 必须在 0..10`，回读仍 `0` | PASS |
| **3-e** | 混合请求 `{"name":"acc3-mac","deviceCpu":32}`（合法名 + 非法核数） | 400；`deviceCpu` 未被写入（仍 8）→ 原子拒绝，无部分脏写 | PASS |
| **3-f** | `serve` 重启后回读 | 全部旧值保持（不是只看内存） | PASS |
| **5-a** | `kill -9 serve` → chrome 存活 → 同 tab 导航 | `hasWhorl:false`、`screen=[800,600]`（证明确实断链，非假象） | 基线确立 |
| **5-b** | 重启 serve（真实端口） | 日志 `已接管 3 个存活窗口（注入链已恢复）`；API `injectionLost:null`；导航后 `hasWhorl:true`、canvas 恢复 | PASS |
| **5-c** | 手工把一条记录端口改成 9999 → 重启 serve | 日志 `接管失败: CDP 不可达 …（injectionLost=true）` + stderr `⚠ 1 个存活窗口的注入链无法恢复` 块；API `{"injectionLost":true}` | PASS |
| **5-d** | 把端口改回真实值 → 再重启 | `已接管 3 个`，`injectionLost` 回到 `null`（标记可清除） | PASS |
| **5-e** | UI 是否显示 `injectionLost` | `grep -rn injectionLost app/ui` → **0 处**；`statusText` 无此状态；窗口行仍渲染绿色"运行中" | **FAIL（新缺陷 P2-1）** |
| **6-a** | 纯函数矩阵 10 组（见下表） | 全部 `uniq=7`、全部 `neg=false` | PASS |
| **6-b** | `xvfb-run` 1366×768 + 窗口 1280×800（API 路径） | `--window-size=1064,664`；7 组坐标 `0,0 / 302,0 / 0,64 / 302,64 / 0,52 / 302,52 / 111,222` —— 7 组互异 | PASS |
| **6-c** | 窗口 3000×2000 / 屏幕 1366×768 | `size=1000x664`，7 组互异，无负值 | PASS |
| **6-d** | 1920×1080 + 1280×800 | `0,0 / 640,0 / 0,240 / 640,240 / 0,140 / 640,140 / 111,222` | PASS |
| **6-e** | 缩放后的"声明 vs 实际"一致性 | API 字段 `1280×800`；cmdline `1064,664`；`innerWidth=1280`（伪造）vs `clientWidth=1064`（真实）；`matchMedia('(min-width:1280px)')=false` 而 `innerWidth=1280` | **FAIL（新缺陷 P2-2）** |
| **15** | `gofmt -l .` / `go vet ./...` | 均空 | PASS |
| **15-b** | `go test ./... -count=1` | 10 包全 ok；`=== RUN` 171、`--- PASS` 163、`--- SKIP` 3、`func Test` 166、FAIL 0 | PASS |
| **16** | `bash app/scripts/e2e.sh` | **PASS 94 / FAIL 0**（上轮那条 `available` 断言已按真下载语义改对） | PASS |
| **17** | `node app/scripts/ui-real.mjs` | **PASS 33 / FAIL 0**；`console error 0 / pageerror 0 / window.__errs 0` | PASS |
| **18** | `./start.sh --web` → curl → `./stop.sh` | API 52800 `200`、Web 8099 `200`、`/windows` 返回 `{"items":[],"total":0}`；stop 输出 `stopped serve` + `干净 无残留 whorl / electron / 内核 chrome`；复查 `pgrep` 空 | PASS |
| **19** | 同时 Win + Mac + Linux | 端口 9300/9301/9302；`user-data-dir` 三个不同；`Win32`/`MacIntel`/`Linux x86_64`；UA 分别 `Windows NT 10.0`/`Macintosh; Intel Mac OS X 10_15_7`/`X11; Linux x86_64`；语言 `en-US`/`de-DE`/`ko-KR` | PASS |
| **20** | `RTCPeerConnection` 收 ICE × 2 环境 | 两次均 `{"c":[],"e":null}` —— candidate **0** | PASS |
| **21** | 同环境 open/close 3 轮，每轮读 canvas | `82282478` × 3 轮，`whorlSeed` 恒定 `2901968648` → 幂等有效 | PASS |
| **22-a** | `Send` 的 pending 表（200 条不回包命令） | 连接关闭后 200/200 个 done channel 全部关闭，无永久阻塞 | PASS |
| **22-b** | `Send` 与 `Call` 并发混用（50×2） | 无 id 冲撞、无 Call 失败 | PASS |
| **22-c** | 看门狗重复放行 | 超过 page deadline(3s)+0.8s 后 `runIfWaitingForDebugger` 计数 = **1**（`sync.Once` 生效） | PASS |
| **22-d** | 看门狗 goroutine 峰值 | 60 次注入后 goroutine 5→**305**；**31s 后回到 5**，pending 表回到 **0** | 峰值高但不泄漏（P2 级观感问题） |
| **22-e** | 未知 target 类型 | 仍发 `runIfWaitingForDebugger`（不卡死用户 tab） | PASS |
| **22-f** | 连接已关后再 `Send` | 不 panic、done channel 2s 内关闭 | PASS |
| **22-g** | `ReattachAll` 串行代价 | 3 条不可达记录 → serve 启动等待 **24560ms**；且 `pid=1/2` 的假记录被判成"已接管" | **FAIL（新缺陷 P1-2）** |
| **23** | `go test -race ./...` | 9 包全 ok，**DATA RACE 计数 0** | PASS |
| **24** | `injectinto_test.go` 测的是"发了命令"还是"生效了" | 全部断言在**假 WS 服务端**上：`callsOf("Page.addScriptToEvaluateOnNewDocument")`、参数里的 `waitForDebuggerOnStart`、`runIf` 的**发送序**。**没有任何一条验证"首文档真的带补丁"** | 见 ④ 假绿分析 |

---

## ③ N1–N7 核实表

| 条目 | 原缺陷 | 声称修法 | 实测 | 判定 |
|---|---|---|---|---|
| **N1** | 弹窗/新标签首文档完全未注入，泄漏宿主真指纹（P0） | `waitForDebuggerOnStart:true` + 对暂停 target 用 `Send` 不等待 + `runIfWaitingForDebugger` 放行 + 3s/1.5s/2s 看门狗 | **页面自报信标**证明 6 条路径全部命中：`target=_blank`、`window.open`、连点 5 次、3 层嵌套、OOPIF（静态+动态）、Worker OffscreenCanvas。全部 `sync` 阶段即 `hasWhorl:true`，canvas 与主 tab 逐字节相同，`screen` 为伪装值 | **真修好（限"页面自己开页"这条路）**；外部 `Target.createTarget` 仍全裸 → 新 P0-2 |
| **N2** | CLI `open` 注入全失效（P0） | 改前台阻塞 + `--detach` 标志 + `ReattachAll` | 前台：3 次导航全 `hasWhorl:true`、弹窗也注入、Ctrl-C 后 chrome/runtime 全清。`--detach` **语序错时被静默忽略**（P1-1） | **真修好**（detach 语序是新 P1） |
| **N3** | 400 校验失败仍落盘（P1） | 先在副本上 applyPatch + Validate，通过才 PatchWindow | 4 组非法值全部 400 + 回读旧值；混合合法/非法请求原子拒绝；重启后仍旧值 | **真修好** |
| **N4** | e2e `available` 断言与真下载语义冲突 | 改成"首行 false，其余与清单完整性一致" | `PASS 94 / FAIL 0`，日志可见两条针对性断言均 PASS | **真修好** |
| **N5** | serve 崩溃后注入丢失且无提示（P2） | `InjectionLost` 标记 + `Reattach` + `ReattachAll` | 成功分支：接管 → 导航恢复注入，标记清空。失败分支：`injectionLost:true` + stderr `⚠` 块。**但 UI 零显示**，且 `PIDAlive(1/2)` 误判导致假接管（P1-2） | **真修好（后端）**；UI 与新发现的误判 → P2-1 / P1-2 |
| **N6** | 七锚点在小屏/大窗口下塌缩（P2） | `WindowSize` 等比缩到可用区 92% + `hasSlack` 三个必要条件 + 8px 兜底 | 10 组矩阵全部 7 组互异、无负值，含贴满与超大窗口两个塌缩场景 | **真修好**；但缩放与 `windowWidth` 字段语义冲突 → P2-2 |
| **N7** | 文档残留（`startupUrl` 未收录、FEATURES 编号漂移） | "待核" | `startupUrl` 仍不在 README §7；`FEATURES.md` 仍有 2 处「README 限制 #8」指代噪声/IP 归属地，而现 #8 是数据目录并发 | **未修（P2）** |

### N6 纯函数矩阵（10 组，全部 7 组互异）

| 屏幕 | 窗口 | 实际 `--window-size` | 互异坐标数 | 负坐标 |
|---|---|---|---|---|
| 1920×1080 | 1280×800 | 1280×800 | 7 | 无 |
| 1366×768 | 1280×800 | 1064×664 | 7 | 无 |
| 1366×768 | 3000×2000 | 1000×664 | 7 | 无 |
| 1366×768 | 1366×768（贴满） | 1184×664 | 7 | 无 |
| 1024×768 | 1280×800 | 936×584 | 7 | 无 |
| 800×600 | 1280×800 | 736×456 | 7 | 无 |
| 1920×1080 | 0×0（缺省） | 1280×800 | 7 | 无 |
| 3840×2160 | 1280×800 | 1280×800 | 7 | 无 |
| 1366×768 | 640×480 | 640×480 | 7 | 无 |
| 1920×1080 | 2400×1400 | 1632×952 | 7 | 无 |

---

## ④ 新发现的缺陷

### P0-1 · `startupUrl` 被拼成 `--http://...`，启动页 100% 失效

```
GET /windows/win_9e4c3c_0001/args  →  core 参数里出现：
    --http://127.0.0.1:8899/
真实 cmdline（/proc/<pid>/cmdline）同样出现：
    ...--remote-allow-origins=*
    --http://127.0.0.1:8899/
```
- 根因：`internal/kernel/args.go` 的 `dedupe()` 把**每一条**参数当 flag 处理（`splitArg` 去 `--` 前缀、`out = append(out, "--"+name)`），而 `commonArgs` 把裸 URL（`p.StartupURL`）作为参数条目追加。URL 里没有 `=`，于是被当成布尔 flag 输出。
- 影响：三个环境的启动页全部无效，实测所有 `open` 都停在 `chrome://newtab/`；用户设的启动页彻底不生效。这是**产品级功能失效**，不是指纹泄漏但也绝不是小事。
- 旁证：`README` / `FEATURES` 都**没有**把 `startupUrl` 列进任何限制表，`grep startupUrl README.md` 为 0 —— 它被当成"已工作"的字段。
- 该缺陷**自第二轮就存在**（`/tmp/audit-snap/core` 与当前源码在这一段完全一致），只是两轮验收都在"手工导航之后"读数，永远看不到。本轮改用 `/args` 与 `/proc/<pid>/cmdline` 对账才暴露。
- 影响面判定：P0 不因为"能手工导航绕过"而降级 —— `startupUrl` 是环境配置的核心字段之一，且脏参数被内核静默吞掉（无报错、无日志）。

### P0-2 · 外部客户端开页的首个 document 全裸（N1 残留面）

```
外部连接 Target.createTarget(url=probe.html?via=g1..g8) → 页面自报信标：
  g1..g8 全部  hasWhorl=false  canvas=36dd7ba4  screen=[800,600]
同环境由页面自己 window.open 打开：
  hasWhorl=true   canvas=9ecd6f31   screen=[1920,1080]
```
- 结论：N1 的修复覆盖的是"**页面自己 `window.open`**"这一条路（`Target.attachedToTarget` 确实到了、`waitForDebugger` 确实生效、注入确实落到了第一个 document）。**由浏览器外部命令创建的 target 走的是另一条路径**：实测 `create=37ms / eval=17ms / readyState=loading`，即 target **没有被暂停**，`setAutoAttach(wait=true)` 对该 target 不产生 `waitingForDebugger:true`。
- 为什么项目自己发现不了：`launcher/verify.go:240` 恰好用的就是 `c.NewPage(...)`（`Target.createTarget`），并在 256 行显式补了"再 addScript 一次 + reload"来规避竞态。**这条补丁只在验收工具里，不在 `Manager.Open` / `injectInto` 的产品路径里。** 项目知道这个坑，但没有把它修在产品上。
- 攻击面：任何用 Selenium / Puppeteer / Playwright / 自研 CDP 客户端开页的自动化场景，以及任何"从外部唤起新窗口"的集成，首个 document 一律裸奔，返回与裸内核**完全相同**的 `canvas=36dd7ba4 / screen=800x600`，且跨环境无差别 —— 与 ACCEPTANCE-2 里 N1 的后果（"弹窗把全部环境聚成一簇"）在检测强度上等价。
- 判定：P0。理由是它和 N1 是**同一个缺陷类别**（首文档缺口），只是入口从"网页触发"变成"客户端触发"，而后者恰恰是这类指纹浏览器最核心的使用方式（自动化批量管理）。

### P1-1 · `open <id> --detach` 被静默忽略（flag 语序陷阱）

```
$ whorl open win_967973_0005 --detach     # README/help 的语序
  …前台运行中（注入连接已保持）。退出：Ctrl-C 或关掉浏览器窗口
  → 一直阻塞，60s 后被 timeout 杀掉；stderr 除 inject 日志外**一个字都没有**

$ whorl open --detach win_967973_0005     # 正确语序
  ⚠ detach 模式：本进程退出后指纹注入不再生效（…）。   ← 有警告
  → 立即 exit 0
```
- 根因：Go `flag` 包在遇到第一个非 flag 参数后停止解析；`fs.Parse(args)` 把 `win_967973_0005` 当 `Arg(0)`，后面的 `--detach` 就不再被识别。
- 影响：用户按文档写的语序调用，得到的是**完全相反**的行为（以为后台、实际前台阻塞），而且**没有任何提示**。若放进脚本（`nohup whorl open $id --detach &`），表现为"脚本挂住"。
- 同类隐患：`--headful` / `--compat` / `--display` / `--timeout` 都有同样问题（`grep` 全部走同一个 `fs.Parse`）。

### P1-2 · `ReattachAll` 串行阻塞启动 + `PIDAlive` 误判假接管

```
runtime.json 加 3 条不可达端口记录后启动 serve：
  serve ready in 24560ms          ← 3 × 8s CDP 超时，串行
  日志：
    02:48:33 [reattach] 窗口 zz_dead2（pid 2, port 9301）已接管，注入链恢复
    02:48:41 [reattach] 窗口 zz_bad  接管失败: CDP 不可达…（injectionLost=true）
    02:48:49 [reattach] 窗口 zz_bad2 接管失败…
    02:48:57 [reattach] 窗口 zz_bad3 接管失败…
    02:48:58 [reattach] 窗口 win_... 已接管（真的那三个）
  已接管 5 个存活窗口（注入链已恢复）: [zz_dead2 win_1e4f81_0002 win_5ba2a8_0003 win_9e4c3c_0001 zz_dead1]
```
- **串行**：`ReattachAll` 是 `for range ListRuntime(...)` 里逐个 `m.Reattach()`，每个失败要等满 8s。任务书里问的"10 个会话会不会串行卡住启动"——答案：**会，80s**。
- **误判**：`zz_dead1`/`zz_dead2`（pid=1/2）被写进 `ok` 清单并打"注入链恢复"。`PIDAlive` 用 `syscall.Kill(pid, 0)`，root 下对任意存在的 pid 都返回 nil，pid 1/2 永远存活 → 这两个**根本没有内核**的记录拿到了最正面的状态。这批记录随后会一直以"已接管"存在于 `m.sessions`，`withRuntime` 会把它们报成 `running:true` + 一个假端口。
- 顺带：`Reattach` 成功分支里那个轮询 goroutine 用 `time.NewTicker(2*time.Second)` + `for range t.C`，**没有 `<-s.done` 的退出路径**（`select` 里的 `case <-s.done` 只在 tick 到达时才被检查一次，且 `close(s.done)` 之后 ticker 仍在跑直到下一次 tick 才发现）。低危但确实是活的 goroutine 直到 pid 死。
- 判定：P1（启动被拖慢 + 状态说谎）。

### P2-1 · UI 不显示 `injectionLost`

- `grep -rn injectionLost app/ui app/desktop` → **0 处**。
- `app/ui/assets/ui.js:36` `statusText` 只有 `running/stopped/error/unknown`；`windows.js` 的状态列只按 `w.status` 上色，不读 `w.injectionLost`。
- 后果：N5 声称的"UI/JSON 能看到"只兑现了 JSON 一半。用户面对一个"运行中"的绿色窗口，实际后续每次导航都在泄漏真机指纹 —— 这正是 N5 原文描述的危险（"看起来正常，比'没打开'更危险"）。

### P2-2 · 窗口等比缩放与 `windowWidth/windowHeight` 语义冲突（三处数据不一致）

```
窗口字段：windowWidth=1280 windowHeight=800      （API 回读）
cmdline ：--window-size=1064,664                 （内核实际）
注入层 ：innerWidth=1280 innerHeight=768 outerWidth=1280 outerHeight=853
真实   ：document.documentElement.clientWidth=1064 clientHeight=472
           matchMedia('(min-width:1280px)') === false
```
- N6 的缩放本身是**正确的修复**（否则 7 锚点塌缩），但它没有同步到其余三处：
  1. `Window.WindowWidth/Height` 字段不变（用户看到的是自己填的值）；
  2. `inject.BuildConfig` 的 `innerWidth/outerWidth` 仍按**未缩放**的字段伪造；
  3. 于是 `innerWidth(1280) > clientWidth(1064)` 且 `matchMedia('(min-width:1280px)')` 为 false —— **JS 层自相矛盾**，`documentElement.clientWidth` 与 `window.innerWidth` 不等本身就是一条经典检测信号。
- 另：缩放只写日志 `window-position: …已缩放到 1064x664`，API/UI 都没有任何"你的窗口被改小了"的提示。
- 判定：P2（不是崩溃，但把 N6 的修复代价外溢成了新的指纹破绽）。

### P2-3 · `Send` 峰值 goroutine（不泄漏，但峰值 60×）

- 60 次注入 → goroutine 5 → **305**，`pending` 表同步膨胀；31s 后全部回落到 5/0。
- 结论：**没有永久泄漏**（每个 Send 的 goroutine 有 30s `time.After` 兜底并自清 pending），任务书担心的"pending map 泄漏 / ID 冲撞"经 -race 与专项测试**均不成立**。但 30s 窗口内每个未回包的 Send 占一个 goroutine + 一个 map 项，正常浏览器会回包所以实际到不了这个量级；只是在"target 刚建就崩"这类场景下会短时堆积。
- 判定：P2（观察项，非缺陷级）。附带一个真问题：`Send` 超时/关闭时**返回 nil error**（`done` channel 只是 close，不带值），调用方无法区分"成功"与"超时放弃"。

---

## ⑤ `-race` 结果

```
$ go test -race ./... -count=1
ok  whorl/internal/fpgen     1.061s
ok  whorl/internal/inject    1.251s
ok  whorl/internal/kernel    1.178s
ok  whorl/internal/launcher  1.545s
ok  whorl/internal/model     1.028s
ok  whorl/internal/proxy     1.024s
ok  whorl/internal/server    1.479s
ok  whorl/internal/store     1.033s
ok  whorl/internal/tzdata    2.023s
→ 9 包全 ok，`WARNING: DATA RACE` 计数 = 0
```
另加 6 条我自己写的对抗测试（`Send` 200 条并发不回包、`Send`/`Call` id 混用 50×2 并发、看门狗重复放行、60 次注入 goroutine 计数、未知类型放行、关闭后 `Send`），在 `-race` 下全部通过（唯一"失败"的是我按 4.2s 窗口判泄漏的那条，延长到 31s 后证明是**峰值不是泄漏**）。

**结论：`-race` 干净。** 新加的 goroutine（每 target 一个 `injectSession` + 每 Send 一个等待协程 + `Reattach` 的轮询）没有数据竞争。

---

## ⑥ 假绿审查（任务书第 24 条）

**结论：`injectinto_test.go` 测的是"命令有没有发"，不是"注入有没有生效"。它测的东西都对，但覆盖面被高估了。**

`injectinto_test.go`（374 行）四条核心断言：
1. `waitForDebuggerOnStart` 必须是 `true` —— 断言的是**发出的参数**；
2. 对暂停 target 的注入不能同步等（耗时 < 1s）、必须发 `runIfWaitingForDebugger` —— 断言的是**命令到达序**；
3. 看门狗在发送失败时也要放行 —— 断言 `injectSession` 不 panic、不阻塞；
4. `page/iframe/worker` 各发对应命令 —— 断言 `Page.enable` / `Runtime.evaluate` 的**存在性**。

**没有一条**验证"某个 document 真的带上了补丁"。这一点在真实浏览器里由我本轮的**页面自报信标**补上了（1-b..1-h 全 PASS），所以 N1 的结论**不是**靠这些单测站住的。

但也正因为单测只测"发命令"，P0-2（外部 createTarget 全裸）才能完整躲过：命令确实发了（`attachedToTarget` 到了、`addScript` 也发了），只是**那个 target 从来没被暂停**，脚本落在了一个已经跑完的 document 上。假 WS 服务端无法区分这两种情况 —— 它只会回答"我收到了命令"。

**没有发现"为让新代码通过而削弱旧断言"的情况**：e2e 的 `available` 断言（N4）是**改对了语义**（首行 false + 其余按清单完整性），不是削弱；`go test` 的 166 个 Test 函数比第二轮的 157 个**多**，且我逐条跑了 -race。

**新出现的一处口径风险**：`verify.go:256` 的注释自认"探针页这种一帧就加载完的页面很可能在注入落地之前就跑完了 document，所以这里显式再 addScript 一次，然后 reload"——这意味着 **`whorl verify` 的 PASS 永远不能证明产品路径的注入有效**。任何以 `verify` 为唯一口径的自检都会对 P0-2 完全免疫。

---

## ⑦ 与文档的偏差（N7 相关）

| 位置 | 声明 | 实测 | 判定 |
|---|---|---|---|
| README §7 #16「一批字段只存不用」 | 列了 `searchEngine`/`locationAssable`/… | `startupUrl` **不在清单里**，但它不仅"用了"，还**用错了**（P0-1） | 遗漏（且是反向遗漏：不是死字段，是坏字段） |
| README §7 #12「七锚点…七值实测互不相同」 | 无条件表述 | 本轮 10 组矩阵确实全 7 组互异（修复后成立），但代价是窗口被静默缩放（P2-2），README 未提 | 表述仍不完整 |
| `FEATURES.md` 第 63 行 | 「canvas 抖动实际由 `canvasRandomSwitch` 控制（README 限制 #8）」 | README 现 #8 = 数据目录并发；噪声是 #20 | **编号漂移，未修** |
| `FEATURES.md` 第 101 行 | 「开关是死字段…（README 限制 #8）」 | 同上，#8 与 IP 归属地无关 | **编号漂移，未修** |
| README / help 的 `open` 用法 | `open <id>` + `--detach` | 语序错时 `--detach` 被丢弃（P1-1） | 文档与实现不一致 |
| FEATURES 统计 | `✅27 / 🟡18 / ⛔23`（68 行） | 未重新自数（本轮改动未触及该表），但 N1–N6 的实测结论与表中对应条目的 🟡/✅ 标记基本吻合 | 未复核（超范围） |

---

## ⑧ 最终结论

| 维度 | 结果 |
|---|---|
| N1 弹窗/iframe/worker（页面自开页路径） | **真修好**：6 条路径（链接/`window.open`/连点5/3层嵌套/OOPIF静态+动态/Worker）首文档全部注入，信标口径，canvas 与主 tab 逐字节一致 |
| N1（外部 `Target.createTarget` 路径） | **未修**：8/8 首文档全裸，新 P0-2 |
| N2 CLI open | **真修好**（前台 3 次导航 + 弹窗 + Ctrl-C 清理全绿）；`--detach` 语序陷阱为新 P1-1 |
| N3 400 脏写 | **真修好**（含混合请求原子性 + 重启回读） |
| N4 e2e 断言 | **真修好**（94/0） |
| N5 serve 崩溃 | **后端真修好**（成功/失败双分支 + 标记可清除）；UI 零显示为新 P2-1，`PIDAlive` 误判为新 P1-2 |
| N6 小屏锚点 | **真修好**（10 组矩阵全 7 互异、无负值）；缩放外溢为新 P2-2 |
| N7 文档残留 | **未修**（P2） |
| 回归 | **全绿**：gofmt/vet 空、10 包 166 Test 函数 171 RUN 163 PASS 3 SKIP 0 FAIL、e2e 94/0、ui-real 33/0 console error 0、start→stop 无残留 |
| `-race` | **干净**（9 包 0 DATA RACE；另 6 条自写对抗测试 -race 通过） |
| 新增缺陷 | **4+3 条**：P0×2（startupUrl 失效、外部开页裸奔）、P1×2（detach 语序、ReattachAll 串行+误判）、P2×3（UI 无 injectionLost、缩放三处不一致、Send 峰值/错误不可辨） |
| 数据隔离 | `data/` 未触碰（mtime `12-04 22:58`）；全部实验在 `data-acc3*` |
| 进程清理 | 全部 serve / chrome / 探针 / 静态服务已终止（复查 chrome=0、`whorl`=0、端口 8898/8899/52850/9400/93xx 全关） |

**判定：FAIL。**

理由不是"没修"——N1–N6 是**实打实地修好了**，而且这一轮的修复质量明显高于前两轮：`waitForDebuggerOnStart` + `Send` 不等待 + 看门狗这套时序是对的，我用自建探针在真实浏览器上逐路径验证过；N3 的"先校验副本再提交"也是干净的实现；N5 的双分支和 N6 的 `hasSlack` 三条件都是想清楚了才写的。

判 FAIL 的原因是**修复的边界被当成了缺陷的边界**：

> 注入的可靠性仍然绑在"**谁开的这个 target**"上。页面自己 `window.open` → 全套伪装；浏览器外部 `Target.createTarget` → 首个 document 原样裸奔，返回 `canvas=36dd7ba4 / screen=800x600` 这组**跨环境完全相同**的宿主真值。而项目自己的 `verify` 恰好走的就是后一条路，并用一行 `addScript + reload` 把它补住了 —— 于是**自检永远看不到产品路径的缺口**。

叠加 P0-1（`startupUrl` 被拼成 `--http://…`，启动页彻底失效且无报错），这一轮依然不能放行。

**修复建议优先级**
1. **P0-1**：`dedupe()` 不能对非 flag 条目做 `"--"+name`。最小改法：在 `commonArgs` 里把 URL 单独放行（或 `dedupe` 只处理 `strings.HasPrefix(s,"--")` 的条目，其余原样透传），并补一条 `TestArgsCoreStartupURLIsBare`。
2. **P0-2**：把"首文档兜底"从 `verify` 搬到产品路径 —— `injectSession` 在 `addScript` 之后、`release` 之前，检查 `waitingForDebugger`；对**未暂停**的 target（`waiting=false` 且 `readyState!=="loading"`）补一次 `Page.reload()`（或 `Page.addScriptToEvaluateOnNewDocument` + `Page.navigate` 同一 URL）。这一步做完，`verify.go:256` 那段"探针页专用补丁"才可以删掉。
3. **P1-1**：`cmdOpen` 里先扫描一遍 `args`，把 `--detach` 等 flag 前移到位置参数之前再 `fs.Parse`；或直接用 `flag.ContinueOnError` + 手工分段解析。
4. **P1-2**：`ReattachAll` 改成并发（`errgroup` + 上限 4），单条超时从 8s 降到 3s；`PIDAlive` 增加"必须存在 `<home>/profiles/<id>` 且 `runtime.json` 端口有监听"的二次确认，避免 pid 1/2 这类假记录被判成已接管。
5. **P2-1**：`windowView` 已有 `injectionLost`，UI 只需在 `windows.js` 状态列加一个 `w.injectionLost ? '注入已断' : …` 分支 + `statusText` 补一项。
6. **P2-2**：`WindowSize()` 的结果回写进 `inject.BuildConfig` 的 `inner/outer`（或至少在 API 的 `windowView` 里加 `effectiveWindowWidth/Height`），消除"声明 1280 / 实际 1064 / innerWidth 1280"三重矛盾。
7. **N7**：README §7 补 `startupUrl`（写明 P0-1 修好前它不可用）；`FEATURES.md` 两处 `#8` 改成 `#20`。

---

## 附：本轮验收环境

- 机器：8 核 / 7.7GiB / Linux x64 / root / 无 DISPLAY（headless=new）
- 内核：`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`
- 被测二进制：`logs/acc3-bin/whorl`（**本轮从源码现编**，`md5=6fc0836c3ddee13b534197b86ce98d67`，与 `app/core/bin/whorl` **逐字节一致**）
  > 交付清理：`logs/acc3-bin/` 已删（13MB，中间编译产物），与 `app/core/bin/whorl` 逐字节相同，不需要另存。
- 探针：`app/probe3/tool/acc3probe`（Go，`gorilla/websocket`，不 import 被测项目任何包）；子命令 `serve/targets/read/nav/click/openurl/close/watch/xwatch/injm/pause`
- 测试页：`app/probe3/site/index.html`（`target=_blank` 链接 + `window.open` 按钮 + 连点5按钮 + 嵌套按钮 + OOPIF iframe + Worker）、`probe.html`、`nest1/nest2.html`、`dyn.html`、`early.html`、`w.js`；`app/probe3/cross/probe.html`（127.0.0.2:8898，真跨站）
- 信标：每个探针页在 `document_start` 同步阶段用 `new Image().src='/collect?d=…'` 自报 `{hasWhorl,seed,canvas,screen,platform,tz,off,bodyText,stage}`，落 `logs/acc3/beacons.log` —— 这是"首文档到底有没有注入"最硬的口径，不受"事后再读时页面已被 reload"干扰
- 负载：全程 `nice -n 15`；同时最多 3 个内核（分先后启动）
- 清理：`data-acc3/`（隔离数据）、`data-acc3-e2e/`、`data-acc3-start3/`；收尾复查 chrome=0、whorl=0、8898/8899/52850/9400/93xx 全关
