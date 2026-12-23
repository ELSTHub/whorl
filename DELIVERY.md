# 交付清单 · Whorl

> 交付日期：2026-12-05（23:29 按独立验收重统计；代码树当日仍在被并行修改，本文所有数字为该时刻实测快照，重跑命令见 §附）
> 交付对象：`<repo-root>`（Whorl 0.1.0 复刻：Electron 壳 + 原生 ESM 前端 + Go 后端 + ungoogled-chromium 150）
> 状态：**可交付，0 条未修 P0**（第八轮两条 P0 已修，见 §4.3.7）；回归已转绿（16 包 ok / 0 FAIL，`go test ./... -count=1` **700** 次 `=== RUN`（2026-12-07 第二十六轮 `wrapup` 收口后复核：588 顶层 + 112 子 / **695 PASS / 6 SKIP / 0 FAIL**）、`go test ./... -race -count=1` **16 包全绿 / 0 处 DATA RACE**，2026-12-07 23:2x–23:3x 实跑）；2 条 P1 + 5 条 P2/P3 已修，**另加本轮 P2-1（PUT brand 不重算 UA）与 P3-2（creepjs 判 puppeteer-extra）两条已修**，见 §4.3.9 / §4.3.10）。字体层残留 **1–3 个声称族与「不存在族」同宽（P1，修法已定位）**，见 §4.3.22 与 `STATUS.md` §4 F1。依据：定稿终验 10 项全过（[`app/FINAL-CHECK.md`](app/FINAL-CHECK.md)）+
> 第八轮全功能独立验收 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md)（6 个新域全部真跑通，零空壳；查出 2 条 P0 见该文 §③，已在 [`README.md`](README.md) §7.4 登记）。
> **不宣称「能过检测站」** —— 真实水平见 [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md) §「现在还过不了什么」。
>
> 本清单全部数字为实跑结果：行数 `wc -l` / `find | wc -l`，测试数 `grep -c "func Test"` 与 `go test -v | grep -c "^=== RUN"`，大小 `stat -c%s`，md5 `md5sum`。

---

## 一、可执行产物

| 路径 | 大小 | 说明 | 怎么用 |
|---|---|---|---|
| [`start.sh`](start.sh) | 15,678 B | 一键启动：Go API + 静态站 + Electron 壳；退出时按 pidfile 收拾全部子进程。档位（`--headful-windows`）走**会话级环境变量** `WHORL_WINDOWS_HEADFUL` / `WHORL_DISPLAY`，不写 store | `./start.sh`（桌面）/ `./start.sh --web`（浏览器）/ `--serve`（只起 API）/ `--headful` / `--headful-windows` / `--port N` / `--home DIR` |
| [`stop.sh`](stop.sh) | 4,676 B | 一键清理：pidfile 优先、按 exe 精确匹配兜底，只动本项目进程 | `./stop.sh` |
| [`app/core/bin/whorl`](app/core/bin/whorl) | **15,719,757 B**（14.99 MiB；md5 **`6b535ddf74cc1abeb99cfdc26b0861b8`** / sha256 **`e5c30cf97105c086c5d3e912ab9c1d4c5e5e6056b25ef5838ceef18544c1e2ff`**）**以本文件为准**（`stat -c%s` + `md5sum`/`sha256sum` 实测，构建时间 **2026-12-08 13:21（改名修复轮）**（`-trimpath`），两次独立 `go build -trimpath` 后 `cmp` → **IDENTICAL**）。上一版 `e83e1053df9d70ec7ed17edbbb90278b` / 15,687,112 B 是第二十八轮 `final-merge` 收口（其下依次为 `849c4df94eaffcb2d20fa7c40c109756` / 15,686,704 B 第二十七轮 `merge-ship`、`6932efeed5bc723ebf113f087d4ab35d` / 15,589,198 B 第二十六轮 `wrapup`、`30b75803c3f123ee4ba3214d003b5cf0` / 15,546,396 B 第二十五轮 `fc-shield`、`ed50d1a9639fcaa72bd6788bf4e1208b` / 15,381,456 B 第二十三轮 `tokenfix`——**最近一代跑过全站终测**，`logs/verdict-2026-12-07/`） |
| `app/bin/whorl` | 软链 → `../core/bin/whorl` | 兼容路径（旧脚本 `app/scripts/fixui-p1-1-e2e.sh` 用这个）。原先是一份 13MB 的旧构建拷贝，已换成软链 | 同上 |
| [`vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`](vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome) | 476.6 MiB (499,794,496 B) | 指纹内核本体（fingerprint-chromium 150），`start.sh` 自动挑 `vendor/` 下最高版本 | 由 `whorl` 拉起，不用手调；直接验证：`chrome --version` → `Chromium 150.0.7871.186` |
| [`app/probe4/tool/acc4probe`](app/probe4/tool/acc4probe) | 10.7 MiB (11,189,826 B) | 第四轮自建 CDP 探针（`srv targets create evalt newdoc attachnew nav hist chrome shot close evalurl webrtc watch`） | `./acc4probe -h`；`newdoc` 是验「新 target 首文档是否被注入」的核心口径 |
| [`app/probe3/tool/acc3probe`](app/probe3/tool/acc3probe) | 10.7 MiB (11,170,151 B) | 第三轮探针（含 `watch` 抓 `waiting` 原始标志） | 同上 |
| [`probe/go/probe-bin`](probe/go/probe-bin) | 2.3 MiB (2,367,958 B) | 环境自检小工具（打印 `GOARCH` / `NumCPU`），证明 Go 工具链可用 | `./probe/go/probe-bin` → `hello from go, arch=amd64 numcpu=8` |

> 桌面壳本身不是独立可执行文件：`app/desktop` 是 Electron 主进程代码，靠 `probe/npm/node_modules/electron` 的二进制跑。
> 该软链关系见 §五，**不要删 `probe/npm`**。

---

## 二、源码

| 目录 | 行数 | 语言 | 说明 |
|---|---|---|---|
| [`app/core`](app/core) | **35,356**（非测试）+ **22,885**（测试）= 58,241 | Go 1.27 | 后端全量。**174 个 `.go`**（91 实现 + 83 测试），**588 个顶层 `func Test`**、`go test ./... -count=1` → **16 包 ok / 0 FAIL**，`=== RUN` **700** 次（2026-12-07 第二十六轮 `wrapup` 收口后复核；588 顶层 + 112 子测试 / 695 PASS / 6 SKIP / 0 FAIL）|
| ├ `app/core/internal/server` | 10,226（23 实现）+ 8,493（22 测试） | Go | HTTP API：窗口/代理/分组/内核/设置/同步/网络/**扩展/账号/RPA/工作空间/邮件/Agent/更新** + OpenAPI，**94 条路由 / 67 条 openapi paths**（2026-12-06 第十五轮复核：路由 94、paths 67，未变）。含 `openmode.go`（回落策略）、`workspace.go`（角色+额度）、`risk.go`（出口国家）、`agent.go`（8 动作） |
| ├ `app/core/internal/launcher` | 6,945（18）+ 5,435（23） | Go | 起内核进程、CDP 读回、`verify` 比对、扩展注入、兜底注入、reattach |
| ├ `app/core/internal/kernel` | 2,219（6）+ 2,097（9） | Go | 双层参数翻译（`ArgsCore` / `ArgsCompat`）+ 内核版本/下载/完整性 |
| ├ `app/core/internal/inject` | 4,439（7）+ 1,913（7） | Go | 注入脚本生成（屏幕/GPU/WebRTC/Audio/Rects/时区/字体/定位/栈清洗）+ 随机 marker |
| ├ `app/core/internal/fpgen` | 2,726（7）+ 1,590（6） | Go | seed → 指纹派生（同 seed 完全可复现，零碰撞）+ 内核查表复刻 |
| ├ `app/core/internal/store` | 2,005（6）+ 591（3） | Go | AES-256-GCM 加密存储（`main-store.json` + `.key`，原子写 + `.previous` 回退） |
| ├ `app/core/internal/model` | 1,196（6）+ 356（2） | Go | `Window` / `Proxy` / `Group` / `Account` / `Extension` / `Script` / `Workspace` + 内置 relay 节点表 |
| ├ `app/core/internal/extmgr` | 820（1）+ 419（1） | Go | 扩展包管理：zip/crx 解包、条目名校验（路径穿越）、zip bomb 上限、Web Store 下载、删除 |
| ├ `app/core/internal/rpa` | 1,028（4）+ 213（1） | Go | 脚本执行器：CDP 拨号、navigate/eval/click/type/assert/screenshot、填表选择器、截图落盘 |
| ├ `app/core/internal/relay` | 574（1）+ 549（1） | Go | 本地 SOCKS5 转发器：一跳/两跳、随机 loopback 端口、连接池与优雅关闭 |
| ├ `app/core/internal/netroute` | 350（1）+ 253（1） | Go | 三模式启动期消费者：`Ensure()` 解析 direct/system/relay，按 relay+target 复用转发器 |
| ├ `app/core/internal/mail` | 969（2）+ 282（1） | Go | 真 IMAP 客户端（零依赖）+ 同包 mock 服务器 |
| ├ `app/core/internal/proxy` | 246（1）+ 68（1） | Go | 代理解析 + 连通性检测 |
| ├ `app/core/internal/tzdata` | 15（1）+ 123（1） | Go | 内嵌 IANA tzdata（离线时区换算） |
| ├ `app/core/cmd/whorl` | 1,289（5 个 .go：4 实现 + 1 测试） | Go | CLI 子命令分发 |
| ├ `app/core/cmd/mailmock` | 58（1） | Go | mock IMAP 服务器命令壳（`-port` / `-user` / `-pass` / `-count`） |
| └ `app/core/cmd/fpcanvas` | 72（1） | Go | 指纹 canvas 探针小工具 |
| [`app/ui`](app/ui) | **11,215**（23 个 `.js`）+ `app.css` 1,297 | HTML / CSS / 原生 ESM | 零构建前端。`index.html` 42 + 15 条路由（15 个视图文件）+ 数据层 `api.js` 1,934 + `mock.js` 518 + `normalize.js` 534 + `ui.js` 411 + `app.js` 367 + `icons.js` 73 + `tokens.css` 76 + `app.css` 1,297（2026-12-06 第十五轮复核）。第九轮新增：`mutateJson` 写操作闸、`jsonOpts`、分组管理弹窗、扩展绑定弹窗、出口事件弹窗、运行取消按钮 |
| [`app/desktop`](app/desktop) | **6,340**（21 个 `.js`）= `src/` 4,358 + `tools/` 1,688 + `resources/control` 294；含 html/css 共 24 文件 / 6,848 行 | JavaScript (Node/Electron) | Electron 壳：服务监管、菜单托盘、CDP 同步、代理认证桥、每窗口几何正确的 Xvfb、`clearStorage` 自愈。`--headful-windows` 只设会话级环境变量、`healStaleHeadful()` 自愈残留、`open` 识别 `fallbackReason` |
| [`app/probe3`](app/probe3) | 1,036（Go）+ 260（页面） | Go + HTML/JS | 第三轮探针与测试页（含 3 层嵌套、OOPIF、Worker 场景） |
| [`app/probe4`](app/probe4) | 749（Go）+ 308（页面/脚本） | Go + HTML/JS | 第四轮探针与测试页（含 strict-CSP / sandbox-CSP / SPA / postMessage） |
| [`app/scripts`](app/scripts) | 895 | Bash + ESM | `e2e.sh`（359）、`ui-real.mjs`（338）、`fixui-p1-1-e2e.sh`（198） |
| [`nodeenv`](nodeenv) | 1,012 | JavaScript | 7 个指纹 API 的原理验证脚本（canvas/webgl/audio/navigator/webrtc/proxy/launcher） |
| `artifacts/snippets` | 941 | JavaScript | 7 个开源实现片段，每个可 `node <file>` 独立自检 |
| `artifacts/tzctl` | 33 | Go | 时区控制实验（embedded / plain 两种打法） |
| `probe/go/main.go` | 10 | Go | 环境自检 |

---

## 三、文档

| 文件 | 行数 | 内容 |
|---|---|---|
| [`START-HERE.md`](START-HERE.md) | 87 | 入口一页纸：30 秒上手 / 入口文档索引 / 怎么验（自检 vs 外部检测）/ 已知限制摘要 |
| [`README.md`](README.md) | 824 | 主文档：30 秒上手、目录结构、架构图、26 条指纹机制、**六个新增功能域（§三之二）+ API-only 端点（§三之三）**、部署、故障排查、**35 条缺陷清单（§七，2026-12-06 逐行复核定案）**、第八轮验收存档（§10.1） |
| [`app/FEATURES.md`](app/FEATURES.md) | 304 | 功能对照表：68 条（**41 ✅ / 24 🟡 / 3 ⛔**，2026-12-06 第三轮对码复核；§二 26 行 = 21/5/0、§三 42 行 = 20/19/3），每条 ✅ 都挂可复现命令（50 个引用的测试名已逐个核对存在、11 条 `go test -run` 已逐条真跑）；升降明细见文末 §七 |
| [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md) | 125 | **一页纸**：三次真实检测对比 + 现在能过什么 / 过不了什么（15 条诚实清单）+ 复现步骤 |
| [`STATUS.md`](STATUS.md) | 一页纸 | **当前口径索引（2026-12-06 新增）**：一句话结论 / 当前口径清单（谁 supersede 了谁）/ 本轮 6 组修复 / 仍未修按严重度排 / 能力边界 / 三条验证命令。数字打架时以它为准 |
| [`app/FINAL-CHECK.md`](app/FINAL-CHECK.md) | 247 | **定稿终验**（独立校验员，10 项全过 + 3 条新发现；§五 A 本轮已修） |
| [`app/REALWORLD-TEST-3.md`](app/REALWORLD-TEST-3.md) | 439 | 第三次真实检测（**当前水平以此为准**） |
| [`app/REALWORLD-TEST-2.md`](app/REALWORLD-TEST-2.md) | 556 | 第二次真实检测（独立红队复测） |
| [`app/REALWORLD-TEST.md`](app/REALWORLD-TEST.md) | 350 | 第一次真实检测（392 lies 的原始证据） |
| [`app/ACCEPTANCE-FINAL.md`](app/ACCEPTANCE-FINAL.md) | 185 | **第五轮终审**（当前状态以此为准；第六轮已修完其中 A2/A3/A4 三条） |
| [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md) | 209 | **第八轮全功能独立验收**（2026-12-05 21:14–22:30，独立验收员 `full-accept`，未参与实现）：A 回归 + B 指纹 6 项 + C 扩展 + D 账号/RPA + E 网络 + F 工作空间/邮件/Agent + G 前端 15 路由 + H 文档一致性；**6 个新域全部真跑通、零空壳、UI 调空端点 0 条**，另查出 2 条 P0（`verify` 僵尸环境 / 四类写操作假成功）—— **两条均已在本轮修掉，见 §4.3.7** |
| [`app/ACCEPTANCE-4.md`](app/ACCEPTANCE-4.md) | 422 | 第四轮终审 |
| [`app/ACCEPTANCE-3.md`](app/ACCEPTANCE-3.md) | 318 | 第三轮：扩展注入主路径修好，但引入 4 条新缺陷 |
| [`app/ACCEPTANCE-2.md`](app/ACCEPTANCE-2.md) | 187 | 第二轮：3×P0 修好 + 7 条新缺陷 |
| [`app/ACCEPTANCE.md`](app/ACCEPTANCE.md) | 347 | 第一轮：3×P0 + 6×P1，canvas 伪装的「自证循环」 |
| [`artifacts/REPORT.md`](artifacts/REPORT.md) | 479 | 原版逆向主报告：NSIS → 7z → Electron → asar 全链路，42 UI / 26 指纹 / 18 flag |
| [`artifacts/OPENSOURCE.md`](artifacts/OPENSOURCE.md) | 558 | 开源底座实测：camoufox / browserforge / playwright-stealth / fingerprint-generator 等 |
| [`artifacts/ENV.md`](artifacts/ENV.md) | 569 | 环境备忘：下载源可用性矩阵、编译产物、目录树 |
| [`artifacts/README.md`](artifacts/README.md) | 46 | 证据目录说明 + Electron 运行时清理记录与重新解包方法 |
| [`app/ui/DESIGN.md`](app/ui/DESIGN.md) | 195 | UI 设计契约（族定 `swiss`、色板/字阶/间距/圆角/阴影/动效 8 项写死数值） |
| [`app/ui/references/REFS.md`](app/ui/references/REFS.md) | 48 | 参考规则（≥2 份同类真实界面拆成的可判定规则） |
| [`app/core/README.md`](app/core/README.md) | 191 | 后端设计说明（包职责、存储格式、API 契约、测试策略） |
| [`app/desktop/README.md`](app/desktop/README.md) | 183 | 桌面壳说明（服务监管、单实例、IPC、同步、代理认证） |
| [`app/LOCAL-SERVICES.md`](app/LOCAL-SERVICES.md) | 211 | **本地依赖服务清单**：5 项云端功能的本地等价物（工作空间 / 角色 / 额度 / 更新 / Agent / IMAP）+ §10 十项本机依赖（API 52800、静态站 8099、mock IMAP 1143、relay 转发器、Xvfb、内核 vendor、数据目录布局、Electron、playwright-core、pidfile/日志），文末「覆盖清单：10 项」 |
| [`app/ui/README.md`](app/ui/README.md) | 91 | 前端说明（视图清单、mock/真后端切换、截图与 tokens） |
| [`logs/fixui-SUMMARY.md`](logs/fixui-SUMMARY.md) | 240 | 修复轮汇总（P1-1…P1-7 改了什么、怎么验的） |
| [`logs/install-history.md`](logs/install-history.md) | 33 | **依赖安装摘要**（替代已删的 5 个安装期日志）：版本、落点、复现命令 |
| [`logs/accept-F-ui-static.md`](logs/accept-F-ui-static.md) | 532 | 第一轮 UI 静态契约审查（逐条对照 DESIGN.md） |
| [`logs/accept-I-features-audit.md`](logs/accept-I-features-audit.md) | 103 | 第一轮 FEATURES 诚实性审查 |
| [`logs/fixui-features-audit.md`](logs/fixui-features-audit.md) | 117 | 修复轮后的 FEATURES 复检 |

---

## 四、验证证据

| 报告 | 结论 | 轮次 |
|---|---|---|
| [`app/ACCEPTANCE.md`](app/ACCEPTANCE.md) | **不通过（FAIL）** —— 3×P0 + 6×P1。核心缺陷：canvas 指纹「看起来伪装、实际同 seed 与不同 seed 结果一致」，且 `verify` 因期望值算错而全程自证 PASS。指纹六项硬指标 6/6 真实可用 | 第 1 轮（2026-12-04） |
| [`app/ACCEPTANCE-2.md`](app/ACCEPTANCE-2.md) | **不通过（FAIL）** —— 3×P0 真修好（仅 serve 路径），7 条 P1 中 6 真修 + 1 部分修；新增 7 缺陷（1×P0）。CLI `open` 路径仍裸奔 | 第 2 轮 |
| [`app/ACCEPTANCE-3.md`](app/ACCEPTANCE-3.md) | **不通过（FAIL）** —— N1–N6 主路径修好（弹窗/嵌套/OOPIF/Worker 六条路径全部首文档带补丁），N7 有残留；新代码引入 1×P0 + 2×P1 + 1×P2。回归全绿：166 测试函数 / 171 RUN / 163 PASS / 3 SKIP / 0 FAIL，`-race` 0 数据竞争 | 第 3 轮 |
| [`app/ACCEPTANCE-FINAL.md`](app/ACCEPTANCE-FINAL.md) | **有条件交付（CONDITIONAL PASS）** —— 第五轮终审：主路径（扩展注入）全绿，回归四件套全绿；卡两条 P0（交付二进制落后、CDP 断连仍给裸浏览器）。**第六轮已修完 A2/A3/A4 + 文档 4 处，二进制已重建** | 第 5 轮 |
| [`app/ACCEPTANCE-4.md`](app/ACCEPTANCE-4.md) | **有条件交付（CONDITIONAL PASS）** —— 扩展注入主路径 20/20 全绿、3 环境 canvas 逐字节一致、CSP 免疫、`--detach` 后仍有效。**留 1 条 P0**：扩展缺席时 CDP 兜底对 `waiting==true` 的 target 直接跳过，11/11 首文档裸奔，`兜底注入` 日志 0 次 | 第 4 轮 |
| [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md) | **可交付（6 域真跑通）+ 2 条 P0 未修** —— 第八轮独立验收：指纹补全 6/6、扩展 4/4、账号+RPA 4/4、网络 4/4、工作空间/邮件/Agent 4/4，creepjs lies 0、canvas 6/6 互异、verify 硬指标 8/8（第八轮历史口径；2026-12-06 扩项后 11/11；2026-12-07 第二十轮起 13/13；第二十二轮 `fix-check` 起 **14/14**）、15 条前端路由 × mock=1/0 全 0 错误；同时查出 `verify` 撞已开环境成僵尸、四类写操作后端失败 UI 仍报成功 | 第 8 轮（2026-12-05） |

**关键证据文件**（都在 [`logs/`](logs)，共 1,212 个文件（23 MB），目录结构见 §七；第八轮的原始读数在 `logs/acc-all/`）：

| 结论 | 证据 |
|---|---|
| 第四轮扩展路径修好 | `logs/acc4/beacons.log`（1,243 行，225 条 `document_start` 信标，`who=ext9300/9301/9302` 全 `whorl=true`） |
| **第四轮 P0-兜底未修** | `logs/acc4/serve-fb2.log` / `serve-fb3.log`（`兜底注入` = 0）、`logs/acc4/fallback-repro.log`、`logs/acc4/watch-fb2.log`（`waiting` 在 7 次 `false` / 2 次 `true` 间跳，是竞态） |
| 第二轮回退重开保持 | `logs/acc2-p01.log`、`logs/acc2-idem-{1,2,3}.json` |
| 六项硬指标（平台/UA/核数/内存/语言/时区） | `logs/accept-B4-verify-win.log`、`logs/accept-B4-verify-mac.log` |
| 时区换算 | `logs/accept-B-bangkok-offset.log`（`-420` 与 CDP 独立读一致） |
| 代理认证 | `logs/fixui-p1-7-proxyauth.log` |
| 删除即归档 | `logs/fixui-delete-archive.log` |
| 真后端 UI 联调 | `app/desktop/screenshots/e2e-real-report.json`（11 条断言）、`app/ui/screenshots/real-backend.log` |
| 截图（终版） | [`app/shots-final/`](app/shots-final) 6 张：`1440-{windows,settings}.png` / `390-{windows,settings}.png` / `nav-{wide,collapsed}.png` |

---

## 四之二、外部检测结论

> 上面 §四 里全是**项目自己的**验收（引擎能不能起、参数对不对、注入有没有落地）。
> 这一节是**外部检测站**给的结论 —— 两者不能互相替代，见 [`README.md`](README.md) §6.5。

### 三次体检的演进（数字全部来自独立红队实跑，带裸核对照组）

| 指标 | 第 1 次 | 第 2 次 | 第 3 次 | 定稿终验 |
|---|---|---|---|---|
| creepjs lies | 392 | 0 | **0** | **0** |
| canvas 互异（browserleaks Signature） | 0/6 | 6/6 | **6/6** | **6/6** |
| sannysoft | 30/0/1 | 31/0/0 | **31/0/0** | **58 行全绿** |
| pixelscan | `Masking detected` + `inconsistent` | `inconsistent` | **`inconsistent`** | — |
| creepjs headless% | **33%** | 0% | **0%** | 0% |
| `Error.stack` 扩展泄漏 | — | 未测 | **泄漏（P0）** | **0/160** |
| headful CSS `@media` | — | 报真值 | 半修（headless 对） | **六档全对** |

### 结论（原话照抄，不改口径）

> 已经把「被抓到在撒谎」（392 lies / canvas 全同 / ICU 恒中文 / CSS 报真值）全部清掉了 …… 但还没到「像一台真机器」：
> pixelscan 依然判 `inconsistent`，字体/品牌/UA-CH 三处矛盾仍是真机绝不会有的形状 …… 所以现在的定位是
> **「能过大多数轻量指纹脚本的隔离环境」，不是「能过专业反欺诈的伪装机器」。**

### 指向

| 想看的 | 文件 |
|---|---|
| **一页纸结论**（给人看「这东西到底行不行」） | [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md) |
| 第三次体检全文（**当前水平以此为准**，含 A–F 六节 + 证据索引） | [`app/REALWORLD-TEST-3.md`](app/REALWORLD-TEST-3.md) |
| 定稿终验（10 项全过 + 3 条新发现，独立校验员） | [`app/FINAL-CHECK.md`](app/FINAL-CHECK.md) |
| 第二次 / 第一次（演进对照，含 392 lies 原始证据） | [`app/REALWORLD-TEST-2.md`](app/REALWORLD-TEST-2.md) / [`app/REALWORLD-TEST.md`](app/REALWORLD-TEST.md) |
| 原始 JSON | `logs/real3/`（274 个）· `logs/realworld2/`（115 个）· `logs/realworld/`（89 个）· `logs/evidence/`（定稿终验 + 探针源码，216 个文件 / 1.1 MB） |

### 本轮（收尾轮）从外部结论里修掉的两条

| 来源 | 缺陷 | 修法 | 钉它的测试 / 实测 |
|---|---|---|---|
| `REALWORLD-TEST-3` ④-N1 | `Error.stack` 泄漏 `chrome-extension://<id>/inject.js`（一行 JS 判定） | `scrubThrow` + `ErrorEvent.filename` 改写 + `onerror` 包装三层 | 8 API × 4 轮 = **0/160**；15 次异步面 0 命中（`FINAL-CHECK` §2.1/§2.2） |
| `FINAL-CHECK` §五 A | `--headful-windows` 把 `headless=false` + 死 display 持久化进 store，之后直连 `/open` 必 500 | ①会话级环境变量替代 `PUT /settings`；②`resolveOpenMode` 自动回落 + `fallbackReason`；③壳启动 `healStaleHeadful()` | `TestResolveOpenMode`（9 子用例）、`TestOpenFallsBackWhenDisplayDead`（真内核）；实测 200 + `fallbackReason:"display_unavailable"`，518ms |

---

## 四之三、六个新增功能域（第八轮独立验收，2026-12-05 21:14–22:30）

> 旧版本清单对 `账号池 / RPA / IMAP / 邮件 / 工作空间 / relay` 六个关键字 **0 命中**（ACCEPTANCE-ALL §H2），本节补齐。
> 每个域的端点以 `internal/server/server.go` 路由表为准，「实测」列的读数全部来自 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md)，括号内为该文小节号。
> 共同前提：这 6 域的代码全部落在 19:12–20:58，晚于旧文档定稿（18:32–18:42）；验收用的二进制是 `14,971,797 B`（21:14），交付二进制已重建为 `15,005,325 B`（含两条 P0 与 verify 口径的修复）。

### 4.3.1 扩展系统

- **端点（8 条）**：`GET /extensions`、`POST /extensions/upload`、`POST /extensions/webstore`、`GET|PUT|DELETE /extensions/{id}`、`POST /extensions/{id}/bind`、`POST /extensions/{id}/unbind`。
- **关键文件**：`internal/extmgr/extmgr.go`（`Unpack` / `StripCRX` / `DownloadWebStore` / `checkEntryName` / `Remove`，`MaxPackageBytes=60MB`、`MaxUnpackedBytes=100MB`）、`internal/server/extensions.go`（handler + manifest 解析）、`kernel.ExtensionLoadList`（拼 `--load-extension`）、`ui/assets/views/extensions.js`。
- **实测证据**：`POST /extensions/upload` → `{ok:true, filename:"accdemo.zip", files:2, sizeBytes:463, ext:{id:"ext_915c2dbbced8", …}}`；绑定后 `/proc/<pid>/cmdline` 含 `--load-extension=…/whorl-inject-ext,…/extensions/ext_9a4d87250312`，页面读回 `data-accdemo-ext="1.2.4"`；商店 `fmkadmapgofadopljbjfkapdkoienihi` → React DevTools 8.0.0 / 61 文件 / 1.8s；路径穿越包与绝对路径条目各 **400**（§C1–C4）。

### 4.3.2 账号池

- **端点（10 条）**：`GET|POST /accounts`、`POST /accounts/batch`、`POST /accounts/fill`、`GET|PUT|DELETE /accounts/{id}`、`POST /accounts/{id}/bind`、`POST /accounts/{id}/unbind`、`POST /accounts/{id}/fill`、`GET /windows/{id}/accounts`。
- **关键文件**：`internal/server/accounts.go`（CRUD + 批量校验 + 绑定）、`internal/rpa/fillform.go`（`SelectorsFor` / `Fill` / `DetectLoginForm`，平台选择器表）、`ui/assets/views/accounts.js`。
- **实测证据**：建号 `acc_c0e751`（`hasPassword:true`，不回传明文）；批量 4 条 → `imported:3, skipped:1`（`reason:"username 为空"`）；绑定 `boundWindowIds:["win_5c4b66_0001"]`；填表→本地登录页 `{ok:true, filled:["username","password"]}`，**页面读回 `{"email":"acc-demo@example.com","password":"Sup3rSecret!","pwLen":12}`**（§D1–D2）。

### 4.3.3 RPA

- **端点（10 条）**：`GET|POST /scripts`、`GET|PUT|DELETE /scripts/{id}`、`POST /scripts/{id}/run`、`GET /runs`、`GET /runs/{id}`、`GET /runs/{id}/logs`、`POST /runs/{id}/cancel`。
- **关键文件**：`internal/rpa/exec.go`（`Runner.Run` / `step`，含 `RunSuccess` / `RunFailed` / `RunPartial` / `RunCancelled`）、`internal/rpa/cdp.go`（拨 `127.0.0.1:<cdpPort>` 的 ws）、`internal/rpa/capture.go`（`CapturePNG`）、`internal/server/rpa.go`（异步执行 + 增量日志 + 截图落 `<home>/rpa-shots/<run_id>/`，`rpa.go:288`）、`ui/assets/views/rpa.js`。
- **实测证据**：`run_310829` → `status:"success"`，5 条日志（`navigate ok` / `assert ok true` / `eval ok "AccTest Login"` / `共 3 步，耗时 474ms`），`/logs?after=0` → `next:5, logsTotal:5`；`stop` 策略下第 2 步不跑、`continue` 下照跑（§D3–D4）。测试侧 `TestRPAScriptE2E` / `TestRPAOnErrorStop` / `TestRPAOnErrorContinue` / `TestRPACancelRunning` 全绿（23:28 实跑，`server` 包 10.819s）；`onError:continue` 的最终状态已由 `success` 收紧为 `model.RunPartial`（`model/rpa.go:70`），判成功要看 `status` 而不是只看 `ok:false` 日志存不存在。

### 4.3.4 网络三模式（含 relay）

- **端点（2 + 3 条）**：`GET|PUT /network`；配套 `GET /windows/{id}/args`（看最终参数）、`GET /windows/{id}/risk-events`、`POST /windows/{id}/risk-check`、`POST /windows/arrange`。
- **关键文件**：`internal/netroute/netroute.go`（`Ensure` / `ensureRelay` / `Registry` 缓存 / `relayFallback`）、`internal/relay/relay.go`（`Start` 起 `127.0.0.1:0` 的 SOCKS5，`Upstream.Valid()` 拒绝空 host/port）、`internal/model/relay_catalog.go`（三个内置节点）、`internal/kernel/args.go` 的代理三件套。
- **实测证据**：三模式参数逐条对上（`--no-proxy-server` / `socks5://127.0.0.1:11081` + 两条 DNS 锁 / `socks5://127.0.0.1:38211`）；**relay 真两跳** `curl --socks5-hostname 127.0.0.1:38211` → **200**，两端日志各有一条 `CONNECT`；出口国家 `CN→US` 触发 `ip_country_changed` 且 `risk-events count:1`；`arrange` 4 窗口 2×2 bounds 全对（§E1–E4）。

### 4.3.5 工作空间 + 角色 + 额度

- **端点（12 条）**：`GET|POST /workspaces`、`GET /workspaces/current`、`GET|PUT|DELETE /workspaces/{id}`、`GET|POST /workspaces/{id}/members`、`PUT|DELETE /workspaces/{id}/members/{mid}`、`GET|PUT /workspaces/{id}/quota`。
- **关键文件**：`internal/server/workspace.go`（`withScope` 解析 `X-Workspace`/`X-Role`、`gate(w,r,perm)` 权限点、`checkQuota` 同一把写锁）、`internal/store/store.go` 的 `FilterWindows/FilterProxies/FilterGroups`、`ui/assets/views/workspaces.js`。
- **实测证据**：default 见 `A-win` / B 见 `B-only`，跨空间按 id **404**；B 额度 `max=1` 再建 → **403 `quota_exceeded`**（原版文案），批量 2 条一条未写；角色矩阵 viewer→403 / operator `PUT /settings`→403 且 `POST /windows`→**201** / admin `DELETE /workspaces`→403 且 `POST /workspaces`→**201**（§F1–F2）。

### 4.3.6 邮件 + Agent + 更新

- **端点（12 条）**：`GET|POST|DELETE /mail/config`、`GET /mail/inbox`、`POST /mail/extract-code`、`POST /mail/test`、`GET /agent/schema`、`POST /agent/execute`、`GET /updates`、`POST /updates/check`。
- **关键文件**：`internal/mail/mail.go`（IMAP 客户端：`CAPABILITY/LOGIN/SELECT/FETCH(RFC822)/LOGOUT` + 字面量解析）、`internal/mail/mock.go`（同进程 mock）、`cmd/mailmock/main.go`（命令壳，默认 `-port 1143`）、`internal/server/mail.go`、`internal/server/agent.go`（8 动作 + `agent-shots/` 落盘）、`internal/server/updates.go`（三项真实来源）、`ui/assets/views/{mail,agent,updates}.js`。
- **实测证据**：`POST /mail/test` → `{ok:true, messages:3}`；`inbox?limit=3` 三封主题 MIME 正确；`extract-code {}` → **`400002`**（`pattern:"builtin:验证码附近数字"`），`{subject:"第 1 封"}`→`400000`，自定义正则→`400002 pattern:"custom"`，`GET /mail/config` 只回 `hasPassword`；更新植入清单后 `updatable:2`（`0.1.0→0.2.0`、`150.0.7871.186→152.0.8100.20`）；Agent `actions=8` / `tools=8` / `model.builtin=false`，`open_window` 回 `pid/port/injectionMode:"extension"`，`screenshot bytes:8667`，`fill_account{submit:true}` 后页面 `__submitted=true`（§F3–F5）。

### 4.3.7 第八轮两条 P0：已修（修法 + 实测）

| 编号 | 缺陷 | 修法 | 实测 |
|---|---|---|---|
| **P0-1** | `whorl verify` 撞上已打开的环境 → 删 `runtime.json` 但 chrome 仍活，成僵尸 | 新增 `internal/launcher/adopt.go`（`adoptExisting` / `AdoptOrOpen` / `removeRuntimeIf` / `CloseOwned` / `RecordOwnership`）：先认领已有实例（pid + cmdline + 端口 owner 三层校验）再考虑新建；`Session.ownsRecord` 保证**只删自己写的记录**；CLI `cmdVerify` 与 HTTP `handleVerify` 统一走 `AdoptOrOpen`，HTTP 侧接管不了回 409 | `open --detach` → `verify`：输出「复用已开实例 / 复用会话，未关闭（runtime.json 记录未动）」，记录仍 1 条、pid 3500974 不变、硬指标 8/8（历史读数；当前口径 **14/14**），随后 `close` 220ms 正常。测试：`TestVerifyReusesRunningSession`（真内核 e2e）、`TestAdoptExistingKeepsRecordAndPID`、`TestRemoveRuntimeIfSkipsForeignRecord`、`TestAdoptOrOpenRefusesWhenRecordUnavailable` |
| **P0-2** | 四类写操作后端 4xx/5xx 时 UI 仍 toast 成功（`api.js` 无条件回落 mock 并返回 `ok:true`） | `api.js` 新增 `mutateJson`：**后端已答复（有 `err.status`）就不回落 mock**；`call()` / `realOr()` 加同一道闸；14 个写方法改走它。顺带修 `J(body)` 把 body 塞进 headers 导致预检失败（所有 JSON 写操作被 CORS 拦死） | `node app/scripts/p0-2-fakesuccess.mjs`：穿越 zip → **400** + 「上传失败 扩展包不合法…」+ 无 success toast；合法 zip → 200 + 「扩展已上传」。6/6 PASS |

### 4.3.8 空壳与假成功清理（第九轮）

| 项 | 处置 |
|---|---|
| UI 调不存在的端点 | **0 条**（原本就是 0，本轮复核仍为 0） |
| 后端有、UI 没入口（9 条） | 已补 **7** 条真入口：`PUT/DELETE /groups/{id}` → 窗口页「分组」弹窗（改名/删除；删除只清 `groupId` 不删环境）；`POST /extensions/{id}/bind|unbind` → 扩展页「链接」图标 → 绑定弹窗；`GET /windows/{id}/risk-events` + `POST /windows/{id}/risk-check` → 「出口变化 N」标签点开的事件表 + 立即检测；`POST /runs/{id}/cancel` → 运行行「取消」按钮；`POST /updates/check` → 更新页按钮改走 POST。剩 **2** 条保留 API-only：`POST /accounts/fill`（无 id 版，与 `/accounts/{id}/fill` 同一个 `doFill`，UI 用带 id 版）与 `POST /windows/batch-create`（`POST /windows {count:N}` 的别名）。见 README §三之三 |
| UI 假成功 | **0 条**（P0-2 修完后四类写操作全部走 `mutateJson`；复测见 4.3.7） |
| 「只改本地不调后端」 | 2 处已核：`views/sync.js` 的排列改为真调 `POST /windows/arrange`（上轮已修），`settings.js` 的清理按钮有明确「离线演示」文案 |

### 4.3.9 第十轮：SHIP.md 的 2×P1 + P2/P3（2026-12-06 01:00–01:35）

派工单：`app/SHIP.md`（独立验收员 `ship`，未参与实现）。本轮只修它列的问题，不改架构。

| 编号 | 问题 | 修法（文件） | 实测 |
|---|---|---|---|
| **P1-1** | 账号填表在新开环境上 100% 失败（默认路径）：`hasFormField()` 用 `#password` 探测，撞上 Chrome New Tab 页的 `<g id="password">` SVG 图标 → 误判"有表单" → 跳过 `loginUrl` 导航 → 502 | `internal/rpa/fillform.go` 重写：①探测改 `probeJS`，命中元素必须是 `tagName==INPUT/TEXTAREA`、`type` 非按钮类、`offsetParent!==null`；②流程反转成「有 `loginUrl` 先 `Page.navigate` 再填」；③`fillJS` 命中非输入元素直接 `{ok:false,err:'not an input'}`，选择器落空时按字段语义兜底；④新增 `FormNotFoundError` → HTTP **422 `form_not_found`**（不再 502），message 带当前 URL；⑤响应新增 `matched` / `navigated`。UI：`views/accounts.js` 填表弹窗加「登录页 URL（选填）」输入框，`api.js` 的 `accountOps.fill` 加第 4 参 | **A** `new-tab + 无 loginUrl` → `422 {"code":"form_not_found",…,"页面 URL=chrome://new-tab-page-third-party/"}`（**非 502**）；**B** `new-tab + loginUrl=http://127.0.0.1:18173/login.html` → `200 {filled:["username","password"],navigated:true,matched:{password:"…",username:"input[autocomplete=\"username\"] (fallback)"}}`，CDP 读回 `user="ship-fix@example.com" pwLen=13 mirror="ship-fix@example.com"`（input 事件真派发）。以上两条在**自定义测试页**（输入框只有 `name="login"` + `autocomplete="current-password"`，没有 `#email`/`#pass`）上完成。测试：`TestFillE2ENewTabNoLoginURL` / `TestFillE2ENewTabWithLoginURL` |
| **P1-2** | `go test -race` 报真实 DATA RACE：`launcher/cdp.go:142` 读 `c.onEvent` vs `:310 SetEventHook` 写，`TestVerifyReusesRunningSession` 3 次挂 1 次 | `Client.onEvent` 加 `hookMu sync.RWMutex`；readLoop 改 `eventHook()` 快照读（拿到函数值立刻放锁，回调仍在独立 goroutine）；`SetEventHook` 走写锁；新增 `ChainEventHook(fn) (restore)` 把"读旧值+写新值"放进同一写锁（`proxyauth.attach` 改用它）；`verify.waitLoad` 从"链式包装 onEvent"改走 `waitLoadOnce` 的 waiter 表 —— 从根上不再写这个字段 | `go test -race ./... -count=5` 连跑 **3 轮全部 EXIT=0、0 处 `DATA RACE`**（`launcher` 187s / `server` 68s 每轮）。真机 `verify` 连跑 2 次：`fail=0 total=8`、pid 不变（会话复用） |
| **P2-1** | `POST /windows` 单建只回 `{items}`，`resp.id` 是 null | `server.go` 新增 `writeWindowCreated`：默认**单对象字段平铺 + items/total**；`?shape=single` / `?shape=items` 可择一 | `POST /windows` → 顶层 `id=win_23d9c6_0002 name=shape-a total=1` 且 `items[0].id` 相同；`?shape=single` 无 `items`；`?shape=items` 只有 `items/total` |
| **P2-2** | `POST /accounts/batch` 不吃顶层 `platform` | `accounts.go`：顶层 `platform` 作整批默认值（单条显式优先）；非法值 **400** 不静默兜底成 custom；`model.ValidPlatform` 新增 | `{"platform":"twitter","accounts":[{…},{…,"platform":"custom"}]}` → `imported:2`，两条分别 `twitter` / `custom`；`"platform":"wework"` → `400 invalid` |
| **P2-3** | `/mail/config` 的 `mailbox` / `username` 容易混淆，别名不收 | `mail.go`：收 `folder`→`mailbox`、`account`→`username`；"只给 `mailbox` 且值形如邮箱"按 `username` 解释；缺 `mailbox` 时沿用已存的再退 `INBOX` | 只给 `mailbox:"me@test.local"` → `username=me@test.local mailbox=INBOX`；`folder:"Archive"` → `mailbox=Archive`；老写法 `mailbox:"INBOX"` 不变、`hasPassword:true` 保持 |
| **P2-4** | `X-Role` 谁设谁是 admin（单机版演示矩阵的"洞"） | 新增 `Config.AllowRoleHeader` + 环境变量 `WHORL_ALLOW_ROLE_HEADER`（`1/true/yes/on` 才算开），**默认关闭**；关着时 `X-Role` 被忽略（不报错）、按 owner 处理、`RoleSource=default`；`/workspaces/current` 回 `roleHeaderEnabled` + `roleHeaderDoc`；启动横幅打印状态 | 默认形态：`X-Role: viewer` 发 `POST /windows` → **201**（不降权），`/workspaces/current` 回 `role=owner roleSource=default roleHeaderEnabled=false`；`WHORL_ALLOW_ROLE_HEADER=1` 时 → `role=viewer roleSource=header` 且写操作 **403**；`=0` 后再关。测试：`TestRoleHeaderDisabledByDefault` / `TestRoleHeaderEnvSwitch` |
| **P2-5** | OpenAPI 94 个 operation 零 `requestBody`，`schemas` 只有 `Error` | 新增 `internal/server/openapi_body.go`：23 个按域命名的 schema + 48 条写操作逐个登记 + `JSONObject` 兜底；`init()` 灌进 `openAPISpec` | 实测 `GET /openapi.json`：**48 个写操作全部有 requestBody**（41 具体 schema / 7 兜底）、`components.schemas` **23** 个。测试：`TestOpenAPIHasRequestBodies` |
| **P2-6** | `app/FINAL-CHECK.md` 写「`-race` EXIT=0」但实测有 race | 改成当前真实结果 + 一段「修正说明」，写明原陈述为何不成立 | 该文件 §2.6 已重写（479 次 RUN / 3×5 race 绿） |
| **P3-1** | 全量 `go test` 偶发 TempDir 清理失败（chrome 还在写 profile） | `launcher/tempdir_test.go` 新增 `tempHome(t)`：自建 `MkdirTemp` + 重试 20×100ms，只忽略 `ENOTEMPTY`/`EBUSY`，其它错误照常报；13 处 `home := t.TempDir()` 换成它 | 全量 + `-race` 多轮无该失败 |
| **P3-2** | creepjs 把注入扩展认成 `puppeteer-extra` | **已查清 + 已修（2026-12-06，见 §4.3.10）**：根因在 `internal/inject/inject.go` 的 `isOwnFrame`（把 `getFileName() === ''` 当成注入帧，而 V8 内建帧是 `null`、页面 CDP eval 帧也是 `''`，三类一起被删）。修法：脚本带 `//# sourceURL=<随机 sourceTag>` 精确识别 + 非法接收者**委托原生 `toString` 抛错**让 V8 自己给 `at Function.toString (<anonymous>)` | 修后 creepjs：`extension: unknown`（不再是 puppeteer-extra）、`extensionHashPattern: {}`、`liedTrue: []`。诊断报告 [`app/DIAG-P3-2.md`](app/evidence/last-two/DIAG-P3-2.md) |
| 文档 | `FEATURES.md` 39/25/3（数漏一行）、`README` #15「maxTouchPoints 恒 0」过期 | 改成实测 **40/25/3**（第九轮历史值；2026-12-06 复核后为 **41/24/3**，见 §4.3.13）；#15 标为已修并写明判据 | 见 `app/FEATURES.md:11`、`README.md:432` |


---

### 4.3.10 第十一轮：SHIP.md 最后两条（P2-1 / P3-2，2026-12-06 01:40–02:25）

> 交付物同上一个二进制路径；本轮只动 `app/core/internal/{model,fpgen,server,inject}` 与文档。

| 条目 | 处置 | 实测 |
|---|---|---|
| **P2-1** `PUT brand` 不重算 UA | **已修** | `PUT {"brand":"Edge","brandVersion":"150.0.0.0"}` → `userAgent` = `…Chrome/150.0.0.0 Safari/537.36 Edg/150.0.0.0`；再 `PUT {"brand":"Chrome"}` → 回到 `…Safari/537.36`（无 `Edg/`）。真机 CDP 读回 `navigator.userAgent` 与 store 一致、`navigator.userAgentData.brands` = `[{Not;A=Brand,8},{Chromium,150},{Microsoft Edge,150}]`。实现：`model.Window.UserAgentManual`（落盘判别位）+ `fpgen.DeriveUserAgent(osType,brand,brandVersion)` + `fpgen.DeriveBrands` + `applyPatch` 的 `uaInputsIn` 触发 + `ExpectedOf` 三级优先级（手工 > 品牌派生 > fp 兜底） |
| **P3-2** creepjs 判 `puppeteer-extra` | **已诊断 + 已修** | 根因：`inject.go` 的 `isOwnFrame` 用 `getFileName() === ''` 判"注入帧"，而 V8 内建帧返回 `null`、页面 CDP eval 帧也是 `''` → 整条栈被删空（实测 `len: 1`）→ creepjs 的 `failed object toString error` 对每个替身命中 → 19 条 lie hash 全等 `55e9b959`（= `hashMini(["failed object toString error"])`）→ 命中其 `puppeteer-extra` 模板。修法：① `//# sourceURL=<随机 sourceTag>` 精确识别注入帧（V8 对带 sourceURL 的 eval 帧 `getFileName()` 是 `undefined`，名字只在 `String(f)`）；② 非法接收者委托原生 `toString` 抛错，V8 自动给 `at Function.toString (<anonymous>)` / `at Object.toString (<anonymous>)`；③ scrub 只把位置换成 `(<anonymous>)`。修后：`extension: unknown`、`extensionHashPattern: {}`、`liedTrue: []`、`engine: Blink` |

**回归（本轮 · FINAL-SIGNOFF Q1/Q2 修复后）**：`gofmt -l .` 空；`go vet ./...` 干净；`go test ./... -count=1` 15 包 ok、**638 个 `=== RUN` / 0 FAIL / 5 SKIP**（第十四轮当时的读数；现行基线 667，见 §4.3.16）；`go test ./... -race -count=1` 全绿 **0 race**；creepjs `liedTrue: []`、`extension: unknown`；canvas 文本哈希跨环境互异、同页连读**两档都恒定**（第十六轮收口：随机粒度下移到每次启动，跨重启才换盐；verify 两行在 switch=true/false 下均 `pass=true`）。

**新增测试 9 条**：`TestUpdateBrandRecalculatesUserAgent` / `TestUpdateBrandKeepsManualUserAgent` / `TestRegenerateClearsManualFlag`（server）；`TestDeriveUserAgentFollowsBrand` / `TestDeriveUserAgentHonoursBrandVersion` / `TestExpectedOfDerivesUAFromBrand` / `TestDeriveBrandsMatchesKernelShape` / `TestApplyClearsManualUAFlag`（fpgen）；`TestScriptSourceTag` / `TestValidSourceTag`（inject，其中 `TestScriptStackScrub` 两条断言按新判据改写）。

---

### 4.3.11 第十三轮：签收单 B1 / B2 两个阻塞项（2026-12-06 05:15–05:58）

> 对象：`app/DELIVERY-SIGNOFF.md` 的 §③。两个阻塞项都是「正常使用顺序一碰就中」的问题，
> 所以这一轮只修它们，不动别的。数据目录 `data-b`（独立），内核 `--no-sandbox`，并发 ≤ 2。

#### ① B1 · 新建环境后直接导出 → 404 `no_profile`

**根因**：`profiles/<id>/` 只由 `launcher.Open` 懒创建，导出流程假定它一定存在。

| 修法 | 落点 |
|---|---|
| 创建时立刻建目录（不懒创建） | `handleCreateWindow`：`AddWindowsQuota` 成功后对每条 created 调 `os.MkdirAll(s.profileDirOf(id), 0o700)`；失败只记日志、不阻断创建 |
| 导出容错：目录不在也出**空结构化包** | `handleWindowExport` 去掉 `404 no_profile` 早退；`collectEntries` 自然返回空，再补 8 个类型目录头 |
| 包里加机器可读标记 | tar 第一段 `manifest.json`（`profileData` / `hasBrowserData` / 完整 `window` 记录）+ 响应头 `X-Whorl-Profile-Data` / `X-Whorl-Has-Browser-Data` |
| 顺带修 P3（note 乱码） | `X-Whorl-Note` 改 ASCII（`no browser data yet; exported config-only empty package`），中文说明进 manifest —— RFC 7230 的头是 latin-1 语义，中文必然乱码 |

**实测**（`data-b`，`POST /windows` 后**不 open** 直接导出）：

```
POST /windows {"name":"B1-NOOPEN","osType":"windows","osVersion":"Windows 11 23H2"} → 201 win_f1c6a0_0001
data-b/profiles/win_f1c6a0_0001 存在（create 时就建了）

GET /windows/win_f1c6a0_0001/export?types=bookmarks,history,tabs,cookies,passwords,indexeddb,storage,session
HTTP/1.1 200 OK
X-Whorl-Files: 0
X-Whorl-Bytes: 0
X-Whorl-Profile-Data: empty
X-Whorl-Has-Browser-Data: false
X-Whorl-Note: no browser data yet; exported config-only empty package
包大小 1,645 B；tar tzf → manifest.json / bookmarks/ / history/ / tabs/ / cookies/ /
                          passwords/ / indexeddb/ / storage/ / session/
```

```
POST /windows/win_f1c6a0_0001/open → 200 (4.8s, pid 4056559, port 9300)
GET  /windows/win_f1c6a0_0001/export?types=…（同一组类型）
HTTP/1.1 200 OK
X-Whorl-Files: 19        X-Whorl-Bytes: 383201
X-Whorl-Profile-Data: present   X-Whorl-Has-Browser-Data: true
tar 内：history/Default/History、cookies/Default/Cookies、passwords/Default/Login Data …
```

#### ② B2 · 「系统版本」下拉空转（`buildPlatform` 不读 `OSVersion`）

**根因**：`fpgen.buildPlatform` 对 windows 恒 `rg.pick("10.0.0","13.0.0","15.0.0")`，完全不看
`Window.OSVersion`；verify 的 26 行里也没有这项比对，所以自动化看不见。

| 修法 | 落点 |
|---|---|
| 建立映射表（唯一真相） | 新文件 `internal/fpgen/platformversion.go`：`PlatformVersionFor(osType, osVersion)` |
| `Apply` 时按 `osVersion` 覆盖派生值 | `fpgen.Apply` 末尾调 `PinPlatformVersion(w)` |
| 写入口同步（POST/PUT/导入三条路同一个落点） | `applyPatch`：补丁里带 `osVersion`/`osType` 且**没带** `platformVersion` 时派生；显式带 `platformVersion` 则尊重调用方 |
| 内核参数与期望值同源 | `kernel.ArgsCore` / `ArgsCompat` 的 `--fingerprint-platform-version` 改读 `exp.PlatformVersion`；`ExpectedOf` 新增 `PlatformVersion` 字段（`PlatformVersionOf` 出口） |
| verify 增加该项（**硬指标**） | `probeItems` 新增 `uaPlatformVersion`（走 `getHighEntropyValues(['platformVersion'])`）；`Compare` 新增 `userAgentData.platformVersion` 行；`HardFields` 加一项 |
| 认不出的系统版本要警告 | `PinPlatformVersion` 对非空但未收录的 `osVersion` 打 `log.Printf` |

**映射表**（取值口径见文件头；16.0.0/17.0.0 是 Chromium 内部跳号，从未随任何 Windows 版本发布，表里一个不用）：

| osVersion | platformVersion | store 实测 | 站点 CDP 读回 |
|---|---|---|---|
| Windows 10 22H2 | 10.0.0 | 10.0.0 | **10.0.0** ✅ |
| Windows 10 21H2 | 10.0.0 | 10.0.0 | **10.0.0** ✅ |
| Windows 11 21H2 | 13.0.0 | 13.0.0 | **13.0.0** ✅ |
| Windows 11 22H2 | 14.0.0 | 14.0.0 | **14.0.0** ✅ |
| Windows 11 23H2 | 15.0.0 | 15.0.0 | **15.0.0** ✅ |
| Windows 11 24H2 | 19.0.0 | 19.0.0 | **19.0.0** ✅ |
| macOS 12.6 Monterey / 13.6 Ventura / 14.5 Sonoma / 15.1 Sequoia | 12.6.0 / 13.6.0 / 14.5.0 / 15.1.0 | 单测覆盖 | 表内单测 ✅ |
| Ubuntu 24.04 / 22.04 / Debian 12 | 6.8.0 / 5.15.0 / 6.1.0 | 单测覆盖 | 表内单测 ✅ |

真实 chrome 读回（`https://example.com/`，安全上下文）：

```json
{"platform":"Windows","platformVersion":"15.0.0","brands":[{"brand":"Not;A=Brand","version":"8"},{"brand":"Chromium","version":"150"}],"uaFullVersion":"150.0.0.0"}
```
（对照修复前：同一份 store 写 23H2，读回 `10.0.0`。）

**verify 新增项生效**（项数 26 → 27 行，硬指标 8 → 9）：

```
win_0e2637_0002 (Win10 22H2)  fail=0/9  userAgentData.platformVersion  expected=10.0.0 actual=10.0.0 pass=true hard=true
win_26ad98_0003 (Win10 21H2)  fail=0/9  … expected=10.0.0 actual=10.0.0
win_254e4b_0004 (Win11 21H2)  fail=0/9  … expected=13.0.0 actual=13.0.0
win_55aad0_0005 (Win11 22H2)  fail=0/9  … expected=14.0.0 actual=14.0.0
win_3eb587_0006 (Win11 23H2)  fail=0/9  … expected=15.0.0 actual=15.0.0
win_22217f_0007 (Win11 24H2)  fail=0/9  … expected=19.0.0 actual=19.0.0
```

**默认表单 8 连建**（不切 tab、不动下拉，载荷同 `window-form.js` 的新建模型）：
`platformVersion` **8/8 全为 15.0.0，0 个 10.0.0**（修复前 2/8 报 Win10）。
抽一个真开浏览器读回：`platformVersion: "15.0.0"` ✅。

#### ③ P2 · 文档 / start.sh 的 `-trimpath` 口径不一致（顺带修）

`start.sh:185` 的 `go build` 补上 `-trimpath`，与 `DELIVERY.md` 的重建命令统一。
现状：二进制 **15,370,272 B / md5 `191272231c7f0c0447930ad3ecd6fd5e`**（`-trimpath` 构建，2026-12-07 第二十轮 `fix-shape` 合流，重建 `cmp` = IDENTICAL；上一版 15,345,378 B / `1f51fd0a…` 是第十八轮收尾轮、唯一跑过全站检测站终测；再上一版 `3410412c…` / 15,332,442 B 是第十六轮收口轮，也跑过全站终测；再上一版 `5e4ac141…` / 15,310,051 B 是第十五轮 final-fix），
`find app/core -name '*.go' -newer bin/whorl` = 0）。

#### ④ 回归

```
gofmt -l .            → 空
go vet ./...          → 无输出
go test ./... -count=1        → 15 包 ok / 0 FAIL / **676** 个 === RUN（2026-12-07 第二十二轮 `fix-check` 合流后复核；562 顶层 + 114 子 / 671 PASS / 5 SKIP；早前 674 是第二十轮、673 第十八轮、667 第十六轮、638 第十五轮、548 是 Q1/Q2 之后的口径）
go test ./... -race -count=1  → 全绿 / 0 处 DATA RACE
```

**新增测试 12 条**：
- `internal/fpgen/platformversion_test.go`（6）：`TestPlatformVersionForTable` / `TestPinPlatformVersionOverridesRandom` / `TestPlatformVersionOfHealsStaleStore` / `TestPlatformVersionNeverRandomlyWin10ForWin11` / `TestWindowsVersionTableHasNoPhantomReleases`
- `internal/launcher/platformversion_verify_test.go`（5）：`TestProbeCollectsUAPlatformVersion` / `TestPlatformVersionIsHardField` / `TestComparePlatformVersionDrift` / `TestCompareWindows10StaysWindows10` / `TestPlatformVersionMatchesKernelArgs`
- `internal/server/server_test.go`：`TestExportProfileMissing`（按新契约重写）/ `TestExportHasBrowserDataAfterProfile` / `TestExportMissingProfileDirStillOK`

---

### 4.3.12 第十四轮：签收单最后两条不一致（Q1 / Q2，2026-12-06 08:00–08:30）

> 对象：`app/FINAL-SIGNOFF.md` §③ 的 Q1（两条建环境入口默认值漂移）与 Q2（并发 verify 抢内核）。
> 两条都是非阻塞项，但都是"同一产品两种行为"。数据目录 `data-fin2`（独立），内核自带 `--no-sandbox`，并发 ≤ 4。

#### Q1 · 批量创建 vs 新建表单的默认指纹开关不一致

**根因**：默认值有**两处**真理 —— UI 表单自带一份、后端 `DefaultWindowFingerprint` 一份，
而批量弹窗只送 `{count,namePrefix,osType}`，落到后端那份（`false/false`）。

| 修法 | 落点 |
|---|---|
| 后端默认值改为 `true/true` | `internal/model/model.go` `DefaultWindowFingerprint`：`CanvasRandomSwitch: true` / `FingerprintNoise: true`（噪音开着更安全，关掉是用户主动行为） |
| UI 默认值收敛为**唯一一份** | 新文件 `app/ui/assets/window-defaults.js`：`NEW_WINDOW_DEFAULTS` + `batchCreateBody()`；表单与批量弹窗都从这里取 |
| 批量请求体整份带上默认值 | `api.js` `batchCreate` 改用 `batchCreateBody(p)`，不再只发三个键 |
| 表单不再自带一份 | `window-form.js` 的 `model = {...}` 大对象换成 `newWindowModel({groupId})` |
| 应用内两条入口同源锁 | `internal/server/q1q2_test.go` 的 `TestBatchCreateMatchesSingleCreate` / `TestDefaultFingerprintSwitchesOn` / `TestUIFormDefaultsMatchBackend`（后者真的解析 JS 常量与 Go 默认值对比） |

**实测 1 · 后端两条入口（`data-fin2`，最终二进制）** —— `POST /windows/batch-create {count:3}` vs 三次 `POST /windows`，逐字段 diff：

```
=== batch#1 vs single#1 ===  IDENTICAL (36 字段)
=== batch#2 vs single#2 ===  IDENTICAL (36 字段)
=== batch#3 vs single#3 ===  IDENTICAL (36 字段)
canvasRandomSwitch=true  fingerprintNoise=true   （两条入口 3+3 全部 true/true）
```

**实测 2 · UI 两条入口（真 Chrome 150 + `--no-sandbox` + CDP，点真按钮）**：

```
点「批量创建」（count=3, 前缀 UIFINAL）→ UIFINAL-01..03  canvas=true noise=true url=https://www.google.com
点「新建窗口」→「保存并创建」（UIFS4）    → UIFS4         canvas=true noise=true url=https://www.google.com
36 字段 diff → 完全一致（含 startupUrl / startupWorkbenchSwitch / ipLocationPauseSwitch）
```

**刻意不改的一条**：`startupWorkbenchSwitch` / `ipLocationPauseSwitch` / `ipChangeNoticeSwitch` 在 UI 里默认勾上、
后端默认仍是 `false`。理由是 `ipLocationPauseSwitch=true` 会让每次 open（绑代理时）触发一次出口归属地公网探测
（`risk.go riskDetect`，8s 硬超时）—— 那是产品行为变更，不是"默认值统一"。两条 UI 入口都发这几个键，
所以产物仍然一致（上面 36 字段 diff 已覆盖）。

#### Q2 · 同一环境并发 verify：1 成 3 败（`use of closed network connection`）

**根因**：`TargetLock` 只锁"探针页"那一小段，**不锁临时内核的创建/关闭**。四个请求同时看到
`liveSession` 为空 → 各自 `Open` 一台内核 → 后到的撞 SingletonLock、失败清理又把前一个刚连上的 CDP 连接关掉。

**修法**（选"409 语义清晰"那条，不选排队）：

| 修法 | 落点 |
|---|---|
| 按 windowId 的 `TryLock` 互斥 | `internal/server/server.go`：`Server.verifyLocks map[string]*sync.Mutex` + `tryVerifyLock(id)` |
| 拿不到立刻回 409 | `handleVerify` 开头：`409 verify_in_progress` + `Retry-After: 1`，文案说明"等前一个返回" |
| 锁粒度按环境 | 不同环境互不影响（`TestVerifyLockIsPerWindow` / `TestVerifyDifferentWindowsNotBlocked`） |
| 回归锁 | `TestVerifyRejectsWhileLockHeld`（手工持锁 → 必须 409；释放后必须能再进） |

**实测**（最终二进制，`data-fin2`，同一个空闲环境，4 个 curl 同时发）：

```
req1=200   {"total":9,"fail":0,"ephemeral":true,"pid":127900}
req2=409   {"code":"verify_in_progress"}
req3=409   {"code":"verify_in_progress"}
req4=409   {"code":"verify_in_progress"}
grep "use of closed network connection" → none（4 个响应体全查，0 命中）
serial retry → 200 {"total":9,"fail":0}
```

**verify 语义不受影响**：`canvasRandomSwitch=true` 下 canvas 两行仍 `pass=true`
（`expected="false（canvasRandomSwitch=true）"`），`hardFail=0`。

---

---

### 4.3.13 第十五轮：2026-12-06 独立审计后的六组修复

审计基线：`app/core/bin/whorl` 15,223,841 B / md5 `75117902fa467ec7199d011cc216eee6`（08:2x 构建）。
三份审计报告（`logs/audit-2026-12-06/`）：`verify-report.md`（实测读数 548 RUN / 9/9 硬指标 / 二进制 md5）、`features-recheck.md`（41✅24🟡3⛔、6 条假✅、15 条新缺口）、`known-gaps.md`（未修 15 / 已修 14 / 12 组口径裁决 / 未决 5）。

> 本节的每个数字都摘自四份修复报告，未自行估算。四份报告：`fixA-report.md` / `fixB-report.md` / `fixC-report.md` / `fixD-report.md`。

| 组 | 内容 | 落点 | 关键实测读数（摘自 fix 报告） |
|---|---|---|---|
| **①** | **taskbarHeight 跨 OS 同源** | `internal/fpgen/taskbar.go`（新文件 1–140 行：`TaskbarFallbackFor` / `TaskbarRangeFor` / `TaskbarFor` / `availHeightFor` / `ScreenWarnings`）；`fpgen.go:1002` `generateOnce` 改调 `TaskbarFallbackFor`；`fpgen.go:1411-1437` `ExpectedOf` 里窗口声明优先；`model.go:687/691` mac/linux 默认 `TaskbarHeight = 0`；`model.go:497-507` `Validate` 只拦负数 | 同 seed（20261206）、同窗口结构，只改 `w.TaskbarHeight`：`60/win → avail 1380`（delta 60）、`0/win → 1400`（40）、`0/mac → 1415`（25）、`0/linux → 1413`（27）。**改前这四个里的后三个全是 1400**（windows 硬编码 40）。新增 4 条测试（`TestAvailHeightFollowsTaskbarHeight` 等），`go build`/`go vet` exit 0、`gofmt -l .` 空、`fpgen`/`inject`/`model` 三包 `go test` 全 ok。详见 `logs/audit-2026-12-06/fixA-report.md` §问题 1 |
| **②** | **`navigator.storage.estimate()` 注入**（`patchStorage`） | `inject.go:110-120` Config 三字段（`StorageQuotaBytes`/`StorageUsageBytes`/`StorageEstimateOn`）；`inject.go:414-455` `storageEstimateFor`（quota = `storageQuota` MB × 1024²，0 兜底 10240MB；usage = quota × 3%–7%，档位由 `fp.Seed` 经 `Hash3(seed,0x53544f52,0,0)%5` 定）；`patch_gen.go:839-921` `patchStorageJS`；`inject.go:2196` `boot()` 挂 `patchStorage()` | node vm 沙箱读数：`quota=10737418240 / usage=322122547`（3.000% 档）、`stable=true`（连读逐字节相同）、`ownKeys=quota,usage`、`toString=function estimate() { [native code] }`、`name=estimate length=0 hasProto=false`、`badReceiver=TypeError Illegal invocation`、`idempotent=true`；新增 6 条测试。**真内核读数未验**（node 桩级证据，报告「未做/未验」第 1 条已登记）。详见 `fixA-report.md` §问题 2 |
| **③** | **4 个死字段删除 + `ClientRectsValue` 保留标注** | 删 `model.Window.CanvasValue` / `AudioContextValue` / `WebGLMirrorValue` / `SpeechVoicesValue`（`model.go:229-248`）与对应 4 行 `fpgen.Apply` 赋值（`fpgen.go:1223-1234`）；`ClientRectsValue` 保留并注明「预留、当前无消费者」 | 判据不是"零读取"，是"**替代路径已达成同样效果**"：canvas→`CanvasSeed`+`patchCanvas`、audio→`AudioSeed`+`patchAudio`、WebGL→`WebGLVersion` 全串、speech→`inject.Config.SpeechVoiceList`。UI 侧 `grep -rn "canvasValue\|audioContextValue\|webGlMirrorValue\|clientRectsValue\|speechVoicesValue" app/ui` **无命中**。未保留 `json:"-"` 占位（会让读者以为还有消费者）。详见 `fixA-report.md` §问题 3 |
| **④** | **`/proc/<pid>/cmdline` 单串形态两级解析**（修 su/PAM 会话 100% 起不来，P0） | `internal/launcher/cmdline.go`（新文件 168 行：`kernelCmdlineArgs` / `debugPortFromArgs` / `parseDebugPort` / `chromeForFromCmdline`）；`portalloc.go:322` `kernelDebugPort` 与 `runtime.go:159` `PIDIsChromeFor` 两处解析点都改走它；`testdata/cmdline_su_collapsed.bin`（441 B 原样 fixture）；7 条回归测试 | 真机 `su zninggo`（uid 1000）+ vendor 真 chrome：**修前**旧二进制「端口绑定校验失败（pid 652528, port 9300）: cmdline 里没有 --remote-debugging-port」（与审计 A2 原文逐字一致）；**修后**同一会话同一窗口 → 40 行表、**硬指标 11 条全 PASS**、`verify -json → fail=0 total=11`。逐字节对照：`pid=647106 bytes=468 NUL=1 collapsed=true tokens=17`，`OLD => FAIL` / `NEW => port=9477`。**顺带修掉更毒的第二处**：`PIDIsChromeFor` 在单串形态下会删掉活环境记录 —— 修前「清理无效记录 win_5c5acc_0001 … 记录已清理」，修后「复用既有实例（pid 652716, port 9300）… 复用已开实例 76ms」。四层端口防线一层没丢（`argPort != port` 判据原样保留）。详见 `fixB-report.md` §问题 1 |
| **⑤** | **UI 补 7 个字段入口 + 设置页 5 处假动作整改 + `collect()` 无条件回传 readonly UA 的缺陷** | `app/ui/assets/window-defaults.js`（`NEW_WINDOW_DEFAULTS` 增 9 键）；`normalize.js`（`denormalizeWindow` 剥空串/收敛整数/夹逼值域，`WINDOW_READONLY` 增 `userAgentManual`）；`views/window-form.js`（品牌/品牌版本/存储配额/任务栏高度/自定义定位四档+经纬度/字体随机/便携 Cookie）；`views/settings.js`（整页行为重写）；`views/windows.js`（品牌改读 `w.brand`） | 7 个字段全部真实落库并回读（例：`storageQuota 20480/30720/40960`、`taskbarHeight 27/48`、`latitude 51.5074`、`longitude -0.1278`）；`==== 失败 0 项 ====`（11 项字段/UA 断言 + 8 项批量一致性 + 2 项 settings）。设置页：「立即清理」与「选择目录」改**如实禁用**（`grep -c HandleFunc server.go` = 94，匹配 `clean\|cache` = 0）、快捷键真录制（`GET /settings` 回读 `Ctrl+Alt+F9`）、托盘本地持久化（`localStorage.whorl.minimizeToTray = "0"`）、7 处「仅保存，不生效」灰字。**`collect()` 修法**：readonly UA 只在值真被改过时才发 + 新增「回到派生」按钮 → 只改备注前后 `userAgentManual` 均为 `false`，改 brand 时 UA 从 `Edg/149.0.0.0` 正确切回 `Safari/537.36`。`node --check` 全部 exit 0；`audit-tokens.mjs` 与改动前**逐字节相同**（无新裸 hex、字阶 min-ratio 1.3、off-grid none）；无头 Chrome CDP 真点：新建 Opera 档 toast「已创建窗口 · UA 已按品牌重算 \| … Opera 118.0.0.0 → … OPR/118.0.0.0」，14 条路由 `window.__errs` 全 `[]`（mock=0/1 各一遍）。详见 `fixC-report.md` |
| **⑥** | **verify 扩项：硬指标 9→11、表格 29→41 行、新增 `summary`**（历史登记；第二十轮 `fix-shape` 再推到 13 条 / 46 行，见 §4.3.18；第二十二轮 `fix-check` 起 **14 条 / 47 行**，见 §4.3.19） | `internal/launcher/verify.go`：`HardFields` 增 `userAgentData.brands` / `Intl locale ↔ timezone`（`verify.go:502-532`，`HardTotal()=9+2=11`）；`Row` 增 `Info bool`；`Compare` 增 4 组行（locale↔tz、brands、字体 7 行、WebGL 3 信息行）；新增 `Summary` / `Summarize` / `Summary.Map` / `CountFail`（`verify.go:943-949`：`rowsTotal/hardTotal/hardPass/fail/info`，**老 `total`/`rows` 语义未改**；`summary` 已接进 CLI `verify --json`（`main.go:988-999`）与 HTTP `GET /windows/{id}/verify`（`server.go:1667-1706`，返回体新增 `summary`/`warnings`、老键 `total`/`fail`/`rows` 语义未改）；`verify_a12_test.go` 新增 14 条测试 | 真机五档：Chrome `11/11 exit=0`、Edge `11/11 exit=0`（brands 与 `DeriveBrands` 逐项相同）、Opera `10/10 + 1 软红 exit=0`、Vivaldi `10/10 + 1 软红 exit=0`、**负对照 `Asia/Tokyo + en-US` → `10/11`、`exit=1`**（旧 verify 里这四条全绿，矛盾完全看不见）。JSON 口径：`rows=41 / json.total=11 / json.fail=0 / hard=11 / info=3`。判据一条没放宽：`gofmt -l .` 空、`go vet` exit 0、`-run 'A12\|Brands\|Fonts\|MeasureText\|Locale\|WebGL\|Summarize'` 14 条全 PASS。详见 `fixD-report.md` §2 / §4 |

**这一轮的文档联动**（本轮只改文档，代码由 fixA–fixD 各人改完）：

- `app/FEATURES.md`：统计口径统一为 **41/24/3**（§二 21/5/0、§三 20/19/3）；§2#7 ClientRects 由 🟡 升 ✅；§2#19/#2#20 证据句换成新出口；§3#38 的「缺什么」措辞改正；§六 硬指标改 **11 条（9+2）**；§7.5 注释改 `11/11`；新增 §7.7。
- `README.md`：#31b 的「`--enable-automation` 已删」**改成事实**（`commonArgs` 无条件 append，`args.go:284`）；§6.2 的 8/8 样本标注为历史输出 + 给当前口径；§六 5 条 stale 计数（20 项 / 8/8 / 分节统计）更新；§七 表头写明条数口径。
- `DELIVERY.md`：文档表 3 处（README 794→**799** 行、FEATURES 261→**304** 行并改 41/24/3、START-HERE 85→**87** 行）；README 行内「33 条」→「36 条」（当时读数；本轮已定案 **35**，见 §4.3.14）；新增本节与 `STATUS.md` 索引行。
- `START-HERE.md`：FEATURES 27/18/23 → **41/24/3**；README「33 条」→「36 条」（两处，当时读数；本轮已定案 **35**，见 §4.3.14）；verify 行 20 项 → 41 行表 / 11 条硬指标；新增 `STATUS.md` 入口。
- 新建 `STATUS.md`（一页纸口径索引，118 行）。逐条改动的「文件 / 行 / 旧值 / 新值 / 依据」在 `logs/audit-2026-12-06/docs-report.md`。

**未纳入本轮修复的**（审计已登记，属能力层或边界外）：A1 字体真实性（集合/宽度仍由宿主 fontconfig 决定）、A3 headful 显式入口仍在、A5 pixelscan 仍 `inconsistent`、A6 headless 固有 38%、A12 `verify` 仍看不见字体与跨站矛盾（本轮已补 brands/locale 两条）、A13 SingletonLock 残留。逐条见 `logs/audit-2026-12-06/known-gaps.md` §A-1 与 `STATUS.md` §4。

### 4.3.14 收口轮：审计留下的三处「一行活」（2026-12-06 23:2x）

上一轮（§4.3.13）在边界内留了三条尾巴，本轮一次改全。三处都不改既有语义，只补新增字段 / 补文档 / 定案一个数。

| # | 根因 | 改法 | 落点 |
|---|---|---|---|
| **①** | HTTP `GET /windows/{id}/verify` 只写老口径 `total`/`fail`/`rows`，`launcher.Summary` 只接进了 CLI —— 同一份 `verify` 两个产出侧口径分叉 | 响应体**新增** `summary{rowsTotal/hardTotal/hardPass/fail/info}`（`launcher.Summarize(rows).Map()`）与 `warnings[]`（`fpgen.ScreenWarnings`，nil 归一为 `[]`）；老键 `total`/`fail`/`rows` **原样保留**（`total` 仍是 `CountHard` 的硬指标数）。桌面壳 `env-control.js` 优先读 `summary.hardPass/hardTotal`，缺失回落 `total - fail` | `internal/server/server.go:1666-1706`；`app/desktop/src/env-control.js:923-951`；`internal/server/openapi.go:87-140`（verify 的 200 响应改为具体 schema，含 summary/warnings）；测试 `internal/server/verify_summary_e2e_test.go`（真内核 2 条 + OpenAPI 1 条） |
| **②** | `README.md` §6.2 的示例输出是 2026-12-05 构建的副本（硬指标 8/8、表 20 行），与当时 11/11 / 41 行脱节（现 14/14 / 47 行） | **真跑一次照抄**（`whorl verify` 的原始 stdout，未做任何美化），并改写标题与注：写明构建 md5、11/11、41 行、信息行 3、`fail 0`，以及 seed 会派生不同语言/时区/分辨率 | `README.md` §6.2（342–397 行区段） |
| **③** | README §七 自述「36 条」，但逐行唯一编号只有 35（`31 + 4 = 35`，`known-gaps.md` §E9 把它算成了 36） | 逐行点数得 **35**，定案为 **35**，表头改写并把编号清单与复核命令写进去；`DELIVERY` / `START-HERE` / `STATUS` / `app/FEATURES.md` 的引用同步 | `README.md:445-451`；`DELIVERY.md:70`；`START-HERE.md:21,87`；`STATUS.md:22,23,49`；`app/FEATURES.md:203` |

**二进制**：`app/core/bin/whorl` 重建为 **15,332,442 B / md5 `3410412c5acacc610848abead35f0584`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0）。

**实测读数（本轮真跑）**：HTTP verify 同一响应里老键 `total=11 / fail=0 / rows=41` 与 `summary{rowsTotal:41, hardTotal:11, hardPass:11, fail:0, info:3}`、`warnings:[]` 并存；CLI `verify` 输出 `硬指标…11/11 通过（表 41 行，fail 0，信息行 3）`。全量回归 15 包 ok / 0 FAIL。逐项证据见 `logs/audit-2026-12-06/closer-report.md`。

### 4.3.15 最终收口：独立复核查出的 P1 真回归 + 两处「存得进零消费」（2026-12-06 第十五轮复核）

第二轮独立复验（`logs/audit-2026-12-06/audit2-report.md`）判**六组修复全部真修**，但另查 6 条新问题。本轮修其中 3 条，并把主文档数字回灌到实跑值。

| # | 严重度 | 根因 | 改法 | 落点 |
|---|---|---|---|---|
| **①** | **P1 真回归** | `cmdVerify` 的 JSON 分支 `fmt.Println` 后**直接 `return nil`**，把 `failN` 丢了；只有文本分支判 `if failN > 0`。同一矛盾环境下文本 exit 1、JSON exit 0（三种语序全 0）→ CI 用 `verify --json` 做门禁**永远放行** | 判据抽成 `verifyExitError(failN)`，文本/JSON 两个分支**共用一处**；JSON 输出后同样按硬指标返回非 0。**退出码口径**：只看硬指标（`failN > 0` → 1）；软项失败（`summary.fail`）不改退出码，只在 stderr 打一行 `提示: 有 N 项软判据未通过（不影响退出码）`。另加并列别名 **`hardFail`**（= 顶层 `fail`，CLI 与 HTTP 两侧都加），把「顶层 fail / summary.fail 同名不同义」变成可判定的选择 | `cmd/whorl/main.go`（`verifyExitError` / `verifySoftHint` / `verifyJSONPayload`）；`internal/server/server.go` verify 响应；`internal/server/openapi.go` 的 verify description/200 schema；CLI `--help`；测试 `cmd/whorl/verifyexit_test.go`（5 条 / 17 个 `=== RUN`，三种语序 × 两种环境） |
| **②** | P2 半修 | `settings.startPort` 可写可回读，但 `WithPortRange` **只有测试在调**，生产 `Open` 调用点全不传，`launcher.go` 硬编码 9300 | **方案 A（接上）**：新增 `launcher.PortRangeFor(start)`（唯一折区间入口，起点越界回落 9300、贴顶截断）+ `server.portRangeOpt()`；**四个** HTTP 入口 / **5 处**调用（`handleOpen` / `openAsync` / verify 的临时内核含 `AdoptOrOpen` / `agent` 的 open）与 **CLI 两个**入口（`open` / `verify` 的 `AdoptOrOpen`）全部接上；`/settings` 新增只读派生键 `portSpan` | `internal/launcher/launcher.go`（`DefaultStartPort/DefaultPortSpan/MaxPort` + `PortRangeFor`）；`internal/launcher/portalloc.go`（兜底改用同一组常量）；`internal/server/server.go`（`portRangeOpt` + 4 处调用 + `settingsView`）；`internal/server/agent.go`；`cmd/whorl/main.go`；`internal/server/openapi.go` 的 `/settings`；测试 `internal/server/portrange_test.go`（5 条 / 11 个 `=== RUN`，含 2 条真内核 E2E） |
| **③** | P2 文档脱节 | `DELIVERY.md:5,35,259,367,675` 与 `STATUS.md:10,101` 全写 `548`，实跑已不是它 | 本轮实跑 `go test ./... -count=1 -timeout 25m -v` 得 **638 RUN / 0 FAIL / 5 SKIP / 15 包 ok**，全部回灌并注明「2026-12-06 第十五轮复核」；同时抽查并修正源码行数、`.go` 数、`func Test` 数、UI 行数、二进制 md5/size | `DELIVERY.md`、`STATUS.md` |

**二进制**：`app/core/bin/whorl` 重建为 **15,332,442 B / md5 `3410412c5acacc610848abead35f0584`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0）。

**退出码矩阵（真机实测，交付二进制 md5 `5e4ac141…`（第十五轮）；第十六轮为 `3410412c…`）**：

| 环境 | 文本 | `verify <id> --json` | `verify --json <id>` | `verify <id> -json` |
|---|---|---|---|---|
| 矛盾（Asia/Tokyo + en-US，10/11） | 1 | 1 | 1 | 1 |
| 修前 JSON 三档 | — | **0** | **0** | **0** |
| 全绿（Asia/Tokyo + ja-JP，11/11；第二十轮起 13/13；第二十二轮起 14/14） | 0 | 0 | 0 | 0 |

**`startPort` 落地实测**：`PUT /settings {"startPort":9400}` → 回读 `9400 / portSpan 100` → `POST /windows/{id}/open` 返回 **`port: 9400`**；改回 9300 → `port: 9300`；`PUT {"startPort":70000}` → 400；store 被手改成 70000 → open 回落 9300–9399 正常起。详见 `logs/audit-2026-12-06/final-report.md`。

---

### 4.3.16 第十六轮（收口轮）：canvas/字体/触控三处语义接缝收口（2026-12-07 03:2x–04:0x）

这一轮做的是**两个修复工留下的接缝**：`fix-canvas` 把 canvas 抖动的随机粒度从「每次绘制」下移到「每次启动」，`fix-fonts` 把字体口径从「声称 51 / 实际 20」改成「声称 = 实际」，两处都改了语义而 verify 的期望值还停在旧语义，于是**表里恒红两条 canvas + 五条字体**（`hardPass` 仍 11/11、退出码 0，但用户看到 7 行红字）。本轮把这些期望值改到新语义，并接上 `fix-fonts` 边界外的那条内核 flag。

| # | 组 | 改法 | 实测读数（摘自两份 fix 报告，未重编） | 落点 |
|---|---|---|---|---|
| **①** | canvas 抖动语义 | verify 两条软判据的 `wantStable` 从 `!canvasRandomSwitch` **恒置 true**，期望值文案改为「同会话内恒定（跨重启换盐）」；测试改成 `true`/`false` 两档都 `fail=0` | sannysoft 同一函数画 5 张 canvas：修前 `559671 ≠ 1455747867`，修后 **5 个全为 `-1671329518`**（= 裸核行为）；EFF canvas 项从 `randomized` 变回真实哈希 `79e75c7df603cadef2c810b7f5472cc8` | `internal/launcher/verify.go`（两条 Row + 探针注释）、`internal/launcher/launcher_test.go`、`internal/launcher/verify_a12_test.go` |
| **②** | 字号累积漂移 | （修在 `fix-canvas`，本轮只登记 + 加回归锁）抖动后的字号不再写回 `this.font`，改 save/restore；相位输入去掉 draw-call 序号 | 修前 3500 次 `fillText` 后 **`ctx.font` 从 `14px` 涨到 `43.812px`**（noise=off 也漂到 `14.151px`）；修后 `ctx.font` 读回仍是用户原值 | `internal/inject/inject.go`（fix-canvas 改） |
| **③** | 字体四者对齐 | verify 删掉「size 必须等于 fpgen 表长 51」与「Segoe 与 Menlo 必须不同宽」（两条都以已删的 ±0.4px 假偏移为前提）；改为三条新判据：四者相等 / check↔可渲染逐族一致 / 无假偏移 | A2 上 **`51/51/51/20` → `20/20/20/20`**；`check('12px NoSuchFontXYZ')` 从 `true` 变 `false`；`measureText` 假偏移差值 **0.0000**（Segoe 与 NoSuch 等宽） | `internal/launcher/verify.go`（新增 `fontEnumCount`/`fontCheckTrueCount`/`fontRenderableCount`/`fontCheckVsRender`/`fontCheckNoSuch`/`fontSegoeWidth`/`fontNoSuchWidth` 七只探针 + 重写 `fontsRows`）、`internal/launcher/verify_a12_test.go`（重写字体那组 4 条测试） |
| **④** | 触控信号同向 | （修在 `fix-fonts`，本轮只登记）注入层装 `ontouchstart` 访问器 + `TouchEvent`，门控 `maxTouchPoints>0`；0 档不动 | T19（windows/seed 19/maxTouchPoints=10）：`'ontouchstart' in window` **false → true**、`typeof window.ontouchstart` **"undefined" → "object"**、`'ontouchstart' in div` **false → true** | `internal/inject/touch_gen.go`（fix-fonts 新增 192 行） |
| **⑤** | 触控 pointer flag | **本轮接上**：`ArgsCore` 里 Windows 且 `maxTouchPoints>0` 时合并 `--blink-settings=primaryPointerType=2,availablePointerTypes=6,primaryHoverType=2,availableHoverTypes=2`；**`ArgsCompat` 刻意不加**（compat 只用于与原产品对账，加了会让两层 flag 集合分叉）；合并走 `mergeBlinkSettings`，避免顶掉既有的 `imagesEnabled=false` | 修前 `(pointer: coarse)` / `(any-pointer: coarse)` 全 false（与 `maxTouchPoints=10` 矛盾）；加 flag 后 **`(pointer: coarse)=true` / `(any-pointer: coarse)=true` / `(hover: hover)=true`**，且 `@media` 与 `matchMedia` **逐条一致**（`diff=[]`） | `internal/kernel/args.go`（`touchPointerBlinkSettings` + `mergeBlinkSettings`）、`internal/kernel/touch_pointer_test.go`（新增 5 条 / 9 个 `=== RUN`） |

**关于第 ⑤ 组的取值，有一处必须写清楚**：`fixfonts-report.md` §3.4/§6 给的是 `primaryPointerType=4`，本轮在本机内核上重测发现 **`4` 是 `fine`、「`2` 才是 `coarse`**：

| flag | `(pointer: coarse)` | `(pointer: fine)` | `(any-pointer: coarse)` |
|---|---|---|---|
| `primaryPointerType=4,availablePointerTypes=7,…` | **false** | true | true |
| `primaryPointerType=2,availablePointerTypes=6,…` | **true** | false | true |

`availablePointerTypes=6`（coarse+fine，去掉 none 位）才是「触屏笔记本 + 鼠标」并存、且不会同时"有指针"又"无指针"的形状。这组读数本轮重新跑过（`--dump-dom` 读 `matchMedia` + `@media` computed style，两路一致）。

（**该轮记录**；现行二进制见 §一 与 §4.3.17）**二进制**：`app/core/bin/whorl` 重建为 **15,332,442 B / md5 `3410412c5acacc610848abead35f0584`**（`-trimpath`；`gofmt -l .` 空、`go build ./...` / `go vet ./...` exit 0；`find app/core -name '*.go' -newer bin/whorl` = 0）。

**回归**：`go test ./... -count=1 -timeout 25m` → **15 包 ok / 0 FAIL / 667 个 `=== RUN`**（552 顶层 + 115 子 / 663 PASS / 5 SKIP）。**该轮记录** —— 现行 `=== RUN` 见 §4.3.17。

**真机 E2E（独立 HOME + 冷门端口 53901 / 窗口段 53960）**：

| 步骤 | 读数 |
|---|---|
| canvas 同页连画 3 张 220×30 的 `getImageData` 哈希 | **三者为 `7998133d`，`allSame=true`**；`ctx.font` 读回 `14px Arial`（未被写脏） |
| 字体四者 | **`size=20` / `enum=20` / `check(true)=20` / `renderable=20`**，`fourWayEqual=true` |
| `check('12px NoSuchFontXYZ')` | **`false`** |
| `verify`（seed 1 / 1920×1080 / en-US / America/New_York） | **`hardPass 11/11`（第十六轮口径；第二十轮起 13/13；第二十二轮起 14/14）、`summary.fail=0`、`rowsTotal=42`（现 47）、exit 0** |
| 触控档（`maxTouchPoints=10`） | `'ontouchstart' in window`=**true**、`typeof`=`object`、`(pointer: coarse)`=**true**、`(any-pointer: coarse)`=**true**、`@media`↔`matchMedia` `diff=[]` |
| 矛盾环境（`Asia/Tokyo` + `en-US`）| 文本 **exit 1**、`--json` **exit 1**；`hardPass 10/11`，红的是 `Intl locale ↔ timezone` |

**已知限制（本轮新增/改写，见 `STATUS.md` §4）**：
- `(pointer: coarse)` 现在跟随 `maxTouchPoints`，但 `(pointer: fine)` 也被一并改掉 —— 当前是**二选一**（primary 只能报 coarse 或 fine 之一）。真机触屏笔记本可能 `pointer: fine` + `any-pointer: coarse` 并存，那种形状本轮没有表达。
- 字体「声称 = 实际」成立（20/20/20/20），但 Windows 档字体**数量偏少**（20 vs 真机 40+）。检测方需预知真机字体表才能发现 —— 那是能力缺口，不是欺骗证据。

### 4.3.17 第十八轮（交付收尾轮）：字体「族间互异」+ verify 第五判据（2026-12-07 05:4x–06:0x）

**触发**：`logs/finalretest-2026-12-07/final-report.md` §5 **N8（P1）** —— 交付版 `3410412c…` 全站终测抓到「字体 20 个族名只落 12 张宿主字面」。`fix-fontdup` 在**注入层**修掉了（探测加第二道判据：按三档宽度签名分组，同组只留一个），但它自己写明「verify 不需要改，但现在也拦不住 N8 再次出现」。本轮把那条判据补进 verify，重建交付二进制，跑全量回归 + 真机 E2E。

| # | 组 | 改法 | 落点 |
|---|---|---|---|
| **①** | **字体族间互异（注入层，`fix-fontdup` 已定版，本轮不改）** | `probeRenderable` 在「三档宽度 ≠ 后备基线」之后加第二道判据：三档宽度拼 `toFixed(3)` 签名，同签名只留 `fontRank` 优先者 | `internal/inject/patch_gen.go:579-650`（**本轮未动**，只登记） |
| **②** | **verify 第五判据** | 新增探针 `fontDistinctWidthCount`（枚举 → 三档签名 → `Set` 去重）；核心行从「四者相等」扩成「五者相等」：`size == enum == check(true) == renderable == distinct`；字段名改 `字体五者相等(size/枚举/check/可渲染/互异宽度)`，Actual 列把**五个数字全打出来**，`render > distinct` 时额外打出撞车条数 | `internal/launcher/verify.go`（探针 `:174`、`fontsRows` `:1385-1414`） |
| **③** | **判软不判硬** | `Hard:false`，理由写进 Note：真机 Windows 族间自然互异，宿主是 Linux，某些环境（CJK 字面）天然会撞，判硬会让正常交付永久红。但**必须进 `summary.fail`** —— 它是结构可辨判据，红了说明有族名在撒谎 | 同上 |
| **④** | **测试镜像** | fixture 加 `fontDistinctWidthCount:20`（`verify_a12_test.go:86`）、探针存在性表加一项（`:133`）；`TestFontsFourWayInvariant` → `TestFontsFiveWayInvariant`（五个偏离子用例 + 两个 NaN 子用例）；**新增 `TestFontsDistinctWidthsCatchesN8`**：造「20 名 / 12 互异」的假读数 → 必须红、必须软、必须进 `summary.fail`、Note 必须含「结构可辨」 | `internal/launcher/verify_a12_test.go:292-395` |

**实测读数（本轮真机 E2E，独立 HOME `<work-dir>/ship/homeA`，API `52801` / 窗口段 `52860`，headless）**：

| 环境 | 修前（12-07 终测，`3410412c…`） | 修后五者（本轮 `1f51fd0a…`） | 删掉的族名数 |
|---|---|---|---|
| A2 `windows/seed 1` | 20 名 → 12 字面 | **12 / 12 / 12 / 12 / 12**，`fiveEqual=true`，`check(NoSuchFontXYZ)=false` | **8** |
| B2 `windows/seed 19` | 25 名 → 13 字面 | **13 / 13 / 13 / 13 / 13**，`fiveEqual=true` | **12** |
| C2 `macos/seed 7` | 32 名 → 13 字面 | **13 / 13 / 13 / 13 / 13**，`fiveEqual=true` | **19** |

> 「删掉的族名数」= 修前名字数 − 修后名字数：A2 `20-12=8`、B2 `25-13=12`、C2 `32-13=19`。三个环境都是「每个留下的族名一个独立宽度签名」，即五者相等。

| 步骤 | 读数 |
|---|---|
| canvas 同页连画 3 张 220×30（A2） | `["d4a9b5f5","d4a9b5f5","d4a9b5f5"]`、`allSame=true`、`ctx.font` 读回 `14px Arial` |
| 字体五者（A2，`five.js`） | `size=12` / `enumCount=12` / `checkTrueCount=12` / `renderableCount=12` / **`distinctWidthSigs=12`**、`fiveEqual=true` |
| `check('12px NoSuchFontXYZ')`（A2/B2/C2） | **false / false / false** |
| `verify` A2（文本 + `--json`） | `hardPass 11/11`（第十八轮口径；现 14/14）、`summary.fail=0`、`rowsTotal=42`（现 47）、**exit 0 / exit 0**；行文案 `12/12/12/12/12（size/enum/check/render/distinct）（fpgen 表长 51，仅留档）`（五个数字打在最前，CLI 文本表截 40 字符也不会吃掉第五个） |
| `verify` C2 | `hardPass 11/11`（第十八轮口径；现 14/14）、`fail=0`、`rowsTotal=42`（现 47） |
| 矛盾环境 X（`Asia/Tokyo` + `en-US`） | 文本 **exit 1**、`--json` **exit 1**、`hardFail=1` / `hardPass 10/11`，红的是 `Intl locale ↔ timezone` |

**二进制**：`app/core/bin/whorl` 重建为 **15,345,378 B / md5 `1f51fd0ad5d3c62c14498492c22dac31`**（`-trimpath`；`gofmt -l .` 空、`go build ./...` / `go vet ./...` exit 0；`find app/core -name '*.go' -newer bin/whorl` = 0）。上一版 `3410412c…` / 15,332,442 B 保留为历史（**它是唯一跑过全站终测的构建**）。

**回归**：`go test ./... -count=1 -timeout 25m` → **15 包 ok / 0 FAIL / 673 个 `=== RUN`**（557 顶层 + 116 子 / 668 PASS / 5 SKIP）。相对第十六轮的 667 的 **+6** = `fix-fontdup` 的 4 条 inject 顶层测试首次进基线（`TestFontsProbeGroupsByWidth` / `TestFontsRankAliasBeatsFallback` / `TestFontsFiveWayEqualInvariant` / `TestFontsNoSyntheticWidthPadding`）+ 本轮新增 `TestFontsDistinctWidthsCatchesN8`（1）+ 四者→五者的子用例 4→5（1）。`-race -count=1` → 15 包全绿、**0 处 DATA RACE**（load1≈3.6 实跑）。

**已知限制（本轮改写，见 `STATUS.md` §4）**：
- 字体已修到**五者相等**（声称 = 枚举 = check = 可渲染 = 互异宽度），但 Windows 档只剩 **12 个族名**（真机 40+），且宿主是 Linux —— **数字不能照抄真机**。能力缺口仍在，只是「结构可辨」这一层被堵死了。
- verify 的第五判据判**软**。判软意味着：它红了不进退出码（`hardFail` 不变），只进 `summary.fail` 与 stderr 提示。这是有意的（宿主是 Linux，CJK 字面天然会撞），代价是「有人把分组删了」这件事只在一行红字上，不在 exit code 上。

---

### 4.3.18 第二十轮（`fix-shape` 合流 + 交付收口）：字体四道判据 + verify 硬指标 11→13（2026-12-07 07:4x–08:1x）

**触发**：`logs/accept-2026-12-07/FINAL-ACCEPTANCE.md` §5.2 证据 B/C/D + §7.4 第 1/2/3/5/9 条。
上一轮（§4.3.17）守的是「三档 72px **浮点**宽度签名互异」，它选错了层：`Georgia` 与 `Courier New` 的三档签名确实不同（43.348 vs 43.207），但**每个字符 advance 全同** —— 几何上就是等宽字体，一行 `i/m` 就能识破。本轮由 `fix-shape` 改注入层（新建 `internal/inject/fonttables.go` + 重写 `internal/launcher/verify*.go` 的字体探针），本环节只做**合流 + 重建 + 回归 + 真机终验 + 文档收口**，未改任何 `.go` / `.js`。

| # | 组 | 改法（`fix-shape` 定版） | 落点 |
|---|---|---|---|
| **①** | **空白页 `document.fonts` 交回原生** | 旧实现把 12 个系统族名塞进 `FACES`，`size` 报 `FACES.length` → 空白页 `size=12`（真 Chrome = 0）。现在 `size`/`forEach`/`entries`/`values`/`keys`/`Symbol.iterator`/`has` **一律不接管**；系统字体只通过 `check()` 与渲染体现。`add`/`delete`/`clear` 随之自动正确 | `internal/inject/patch_gen.go:~990-1030`（删整块） |
| **②** | **名字-形状一致性硬校验** | 两张真实字体知识表（`MonospaceFamilies` 30 个 / `ProportionalFamilies` 120+）+ `SymbolOnlyFamilies`（Marlett / Webdings / Segoe MDL2 …，无拉丁字形，无条件砍）。规则：名字在等宽表却量出比例宽度 ⇒ 砍；名字在比例表却量出等宽 ⇒ 砍；两表都没收录 ⇒ 不判 | `internal/inject/fonttables.go:1-280` |
| **③** | **形状向量 + 形状类分组** | 无后备测量算四元组 `(mono, im=i/m, kern=AV/(A+V), capX=W/i)`；量化后同组只留一个（保留序 `fontRank` → `fontCanon`，后者为新增次级序，保证 `Times New Roman` 不被字母序的 `Palatino` 挤掉） | 同上；`patch_gen.go:~570-660` |
| **④** | **12px 整数宽去重 + `check()` 跟随存活集** | 额外算 12px 下的整数宽，同宽度最多留 1 个；`check()` 对本环境候选表内的族只认批次判定（不再单族重算），表外族才单族探测 | `internal/inject/patch_gen.go:~700-730` |
| **⑤** | **verify 硬指标 11 → 13 + 表格 42 → 46 行** | `HardFields` 增 `字体名字-形状零矛盾` / `空白页 FontFaceSet 为空`（两条都与宿主无关，不走判软）；字体核心行由「五者相等」改为「**三重相等（存活/形状类/12px整数宽）**」+ 新增「字体被砍清单（信息行）」「FontFaceSet.add/delete 后 size 跟随」；判据由 `inject.FontProbeJS()` 单一实现，注入层与 verify 共用同一段 JS（两处重写必然漂移） | `internal/launcher/verify.go:677-706`、`:1440-1560` |

**实测读数（本轮真机终验，`deliver` 轮；独立 HOME `<work-dir>/deliver/home`，API **52510** / CDP 9400，`TMPDIR=<work-dir>/deliver/tmp`，headless，三档串行、同时最多 1 个 chrome）**

| 步骤 | A2（win/1920×1080/en-US/New_York/seed 1/16C/8G） | B2（win/1600×900/ja-JP/Tokyo/seed 19/8C/8G/touch 10） | C2（macos/2560×1440/de-DE/Berlin/seed 7/12C/8G） |
|---|---|---|---|
| ① 空白页 `document.fonts.size`（`about:blank`） | **0**（enum 0 / iter 0 / sheets 0） | **0**（0 / 0 / 0） | **0**（0 / 0 / 0） |
| ① 空白页（`data:text/html,`） | **0** | **0** | **0** |
| ② `add`→`delete` 跟随 | `0 → 1 → 0`，`grew=1 shrank=1 seenAdd=1` | 同 | 同 |
| ③ 等宽退化族数 | **0**（仅 `Courier New` 的 `i/m=1`，合规） | **0**（仅 Courier New） | **0**（仅 Courier New） |
| ④ 12px 整数宽：族名数 / 互异宽数 | **6 / 6**（130/152/159/162/172/182） | **6 / 6**（130/152/159/172/176/182） | **6 / 6**（130/152/159/172/176/182） |
| ⑤ canvas 同页三次 | `threeDrawsIdentical=true`、同 canvas 两次读同 | true | true |
| ⑥ `verify` `hardPass` | **13/13**（rowsTotal 46 / info 4 / fail 0 / exit 0） | **13/13**（`summary.fail 1` 软红、exit 0） | **13/13**（fail 0 / exit 0） |

> ↑ 这张表是 **`fix-shape` 轮（`19127223…`）的读数**。`fix-check` 合流后（`a62a558e…`）A2/B2/C2 为 **14/14 / 47 行**、D2 为 **13/13**（brands 软红不计硬），见 §4.3.19。
| ⑦ 矛盾环境（Tokyo + en-US） | 文本 **exit 1** / `--json` **exit 1**，`hardPass 12/13`（`fix-check` 后 13/14），红的是 `Intl locale ↔ timezone` | — | — |
| ⑧ creepjs `lies` | **0**（`sectionsWithLiedTrue:[]`） | **0** | **0** |

字体那两行新判据（CLI 文本表原文，A2）：`字体名字-形状零矛盾  0  0  PASS`、`空白页 FontFaceSet 为空  size=0 / forEach=0 / 迭代=0 …  0/0/0  PASS`。
存活族清单：A2 `Arial / Constantia / Courier New / Impact / MS Gothic / Times New Roman`；B2 `Arial / Cambria / Courier New / Franklin Gothic Medium / Gadugi / Times New Roman`；C2 `Apple Chancery / Arial / Avenir / Baskerville / Courier New / Times New Roman`。三档都是 **6/6/6/6**（存活 = 形状类 = 12px 互异宽）。

**代价（诚实登记）**：
- **字体族 12–13 → 6**。真机 Windows 有 40+ 族；现在的取舍是「只声称宿主上真有独立字形、且名字-形状不矛盾的族」。少声称 = 能力弱（creepjs 上 `load (5/51)`，分母是站点自己的 51），漏砍 = 结构可辨（一行 `i/m` 即识破）。选了前者。
- **verify 硬指标 11 → 13**、表格 **42 → 46 行**。多出的两条与宿主无关（名字-形状、空白页），因此判硬；字体核心行（三重相等）仍判**软**（宿主是 Linux，CJK 字面天然可能撞）。

**二进制**：`app/core/bin/whorl` 重建为 **15,370,272 B / md5 `191272231c7f0c0447930ad3ecd6fd5e`**（`-trimpath`；`gofmt -l .` 空、`go build ./...` / `go vet ./...` exit 0；`find app/core -name '*.go' -newer bin/whorl` = **0**）。**可重建性**：再构建一次到 `<work-dir>/deliver/rebuild` → `cmp` **IDENTICAL**（同 md5）。上一版 15,345,378 B / `1f51fd0a…` 保留为历史（**它是唯一跑过全站检测站终测的构建**，见 §4.3.17 与 `logs/accept-2026-12-07/`）。

**回归**：`go test ./... -count=1 -timeout 25m` → **15 包 ok / 0 FAIL / 674 个 `=== RUN`**（560 顶层 + 114 子 / **669 PASS / 5 SKIP / 0 FAIL**）。相对上一轮 673 的 **+1** 净增，逐项对账：**+4** = `verify_a12_test.go` 新增 4 条回归锁（`TestFontsShapeCollapseIsRed` / `TestFontsNameShapeContradictionIsHard` / `TestFontsBlankPageFaceSetIsEmpty` / `TestFontsAddDeleteSync`）；**−1** = 删掉 `TestFontsDistinctWidthsCatchesN8`（它钉的「五者相等」已被本轮三重相等取代）；**−2** = 子用例 `TestFontsFiveWayInvariant` 由 5 个降到 3 个（存活 / 形状类 / 12px 整数宽，去掉 `distinct` 与 `NaN` 两个）。`TestFontsProbeGroupsByWidth` → `TestFontsProbeGroupsByShape`、`TestFontsRowsAreSoft` → `TestFontsRowsSoftHardSplit` 均为原位改名，不计增减。净 `674 = 673 + 4 − 1 − 2`。`-race -count=1` → 15 包全绿、**0 处 DATA RACE**（load1≈10 实跑，未跳过）。

**未在本轮复验（见 §4.3.18 报告「未验项」）**：`@font-face` 声明后 `size` 是否 +1、`clear()` 归零、D2（Vivaldi）档 verify、裸核对照、全站七站复测（本轮只跑 creepjs）。

### 4.3.19 第二十二轮（`fix-check` 合流 + 交付收口）：`check()` 改「实测 + 缓存」，verify 硬指标 13→14（2026-12-07 10:0x–11:2x）

**触发**：`logs/finalaudit-2026-12-07/FINAL-VERDICT.md` §6.3 回退 A（P0，§4 #1）—— 上一代 `19127223…` 实测 `check()` 说 `false` 但字体画得出来：A2 **14** / B2 **19** / C2 **26** / D2 **19** 个族，而 `verify` 四档**全绿通过**（自检器有盲区）。根因是三份真相：渲染走宿主 fontconfig、探测存活集走形状/12px 去重、`check()` 走「批次存活集 + 候选表闸门」——`check` 的 `false` 只表示「我们决定不声称」，不代表「宿主画不出来」。

`fix-check` 把 `check()` 的判据从「查表」换成「实测」：判据抽成**唯一实现** `nxFontSig`（`internal/inject/fonttables.go:231-279`），探测与 `check()` 共用同一份测量上下文与基线（`nxFontMeasureCtx`）；`CAND_SET` 闸门与 `KNOWN[k]→true` 整段删除，候选表内的族在注入时一次性进 `RENDER_SET`（O(1) 查表），表外族首次询问时实测一次并进 `CHECK_CACHE`。本环节只做**合流 + 重建 + 全量回归 + 八项真机终验 + 文档收口**，未改任何 `.go` / `.js`。

| # | 组 | 改法（`fix-check` 定版） | 落点 |
|---|---|---|---|
| **①** | **判据唯一实现** | `nxFontMetrics` / `nxFontMeasureBase` / `nxFontSig` / `nxFontRenderable` 四个共享函数（`PX=72` / 三档后备 / `THRESH=1.0`）；`nxFontProbe` 也改调 `nxFontSig`，并**额外返回 `renderable` 集合**（真实可渲染集 ≠ 批次存活集） | `internal/inject/fonttables.go:231-279`、`:330-347`、`:390` |
| **②** | **`check()` 走实测 + 缓存** | 删 `CAND_SET` 闸门；候选表内查 `RENDER_SET`（注入时一次探测后全量入缓存）；表外族实测一次进 `CHECK_CACHE`；测量上下文单源 `nxFontMeasureCtx()` | `internal/inject/patch_gen.go:588-616`、`:639`、`:660-690`、`:750-800` |
| **③** | **verify 硬指标 13 → 14 + 表格 46 → 47 行** | 新探针 `fontCheckVsRenderAll`（**整张候选表**逐族双向计数）；`HardFields` 增 `fonts.check↔可渲染零矛盾(全候选)`，**判硬**（两方向都是自洽对错，不是能力读数）；新增归因信息行「字体可渲染但未声称」 | `internal/launcher/verify.go:261-290`、`:747`、`:1500-1556` |
| **④** | **回归锁** | `TestFontsCheckIsMeasuredNotTabulated`（判据必须唯一实现、`renderable` 必须返回并落缓存、闸门必须不存在）、`TestFontsCheckVsRenderAllZero`（造 14 / 31 条矛盾必红、读不到必红、`cands=0` 必红） | `internal/inject/fonts_touch_test.go:30-45,66-90,356-430`；`internal/launcher/verify_a12_test.go:91,536-600,611-618,828-836` |

**实测读数（本轮真机终验；独立 HOME `<work-dir>/finalbuild/home`，API **52311** / CDP 窗口段 **9400**，`TMPDIR=<work-dir>/finalbuild/tmp`，headless，四档串行、同时最多 1 个 chrome，全部 `nice -n 15`）**

**表 A — 四档 `check ↔ 可渲染` 双向矛盾（候选表逐族，两个方向都必须 0）**

| 档 | 候选数 | `check=true` 数 | 真可渲染数 | `check=false` 但可渲染 | `check=true` 但不可渲染 |
|---|---|---|---|---|---|
| A2（win/1920×1080/en-US/New_York/seed 1/16C/8G） | **51** | **20** | **20** | **0** | **0** |
| B2（win/1600×900/ja-JP/Tokyo/seed 19/8C/8G/touch 10） | **51** | **25** | **25** | **0** | **0** |
| C2（macos/2560×1440/de-DE/Berlin/seed 7/12C/8G） | **66** | **32** | **32** | **0** | **0** |
| D2（= B2 + Vivaldi 7.0.0.0） | **51** | **25** | **25** | **0** | **0** |

修前（同一探针，`FINAL-VERDICT` §6.3）：14 / 19 / 26 / 19。**四档全部归零**，且 `check=true` 集合与可渲染集合**逐位相等**（不是各错各的正好抵消）。`check('12px NoSuchFontXYZ')` 四档全 `false`。

**表 B — 八项终验（A2 主档，眼见为实）**

| # | 项 | 读数 |
|---|---|---|
| 1 | 空白页 `document.fonts.size` | `about:blank` **0/0/0**、`data:text/html,` **0/0/0**、内容页 `example.com` **0/0/0**（size/enum/iter） |
| 2 | `add`→size=1→`delete`→size=0 | `0 → 1 → 0`，`grew=1 shrank=1 seenAdd=1 enumAdd=1` |
| 3 | `check(f) === canRender(f)` | 候选 **51** / `check=true` **20** / 可渲染 **20**，两方向矛盾 **0 / 0**（见上表） |
| 4 | 等宽退化 | 存活 6 族里 `i/m=1` 的**只有 `Courier New`**（`monoOnlyCourier=true`）；其余 `Arial .267 / Constantia .285 / Impact .279 / MS Gothic .276 / Times New Roman .357` |
| 5 | 12px 整数宽 | 族名数 **6** == 互异整数宽数 **6**（`130 / 152 / 159 / 162 / 172 / 182`），零撞车 |
| 6 | canvas 同页三次 | `threeDrawsIdentical=true`、同 canvas 两次读同（`sameCanvasTwoReads=true`） |
| 7 | `verify` | A2 / B2 / C2 **`hardPass 14/14`**、`rowsTotal 47`、`info 4`、`fail 0`、**exit 0**；D2 **`hardPass 13/13`**（`summary.fail 1` = `userAgentData.brands` 软红，**不计硬**）、exit 0 |
| 8 | 矛盾环境（`Asia/Tokyo` + `en-US`） | 文本 **exit 1** / `--json` **exit 1**（`hardPass 13/14`，红的是 `Intl locale ↔ timezone`） |

新增硬判据行（A2 CLI 原文）：`fonts.check↔可渲染零矛盾(全候选)  0 / 0（两个方向都必须 0）  false但可渲染 0 / true但不可渲染 0（候选 51，check=true 20，可渲染 20）  PASS`。
其余字体行保持 PASS：三重相等 `6/6/6`、名字-形状零矛盾 `0`、空白页 `0/0/0`、`add/delete` 跟随、`NoSuch=false`、`measureText 无假偏移`（`Segoe=780.258 / NoSuch=780.258`）。

**代价与遗留（诚实登记）**：
- **`check=true` 的族从 6 变成 20/25/32**。这是**真相**（宿主真能画），但同时让「`check` 比声称面宽」的比值变大。真机语义下这是正确的（系统字体不进 `FontFaceSet`），但若要做「`check` 与 `document.fonts` 内容对得上」的形状，得重新设计声称面 —— 本轮按「至少不能撒谎」选了真相。
- **候选表外族在注入早期可能答保守的 `false`**：慢路实测在 `document_start`，早于字体子系统就绪 → `DejaVu Sans` / `Liberation Sans` / `黑体` 可能答 `false` 而宿主实际能画。修前同一条路同样如此（`probeRenderable([fam])`），**未变差**；彻底解决需把慢路延到 `document.fonts.ready` 之后，属另一层。
- **声称面仍是 6 族**（`load 5/51`），本轮明确不碰 —— 那是「族数 6」的既定取舍。

**二进制**：`app/core/bin/whorl` 重建为 **15,381,920 B / md5 `a62a558e88307b35f83266b89ee54266`**（`-trimpath`；`gofmt -l .` 空、`go build ./...` / `go vet ./...` exit 0；`find app/core -name '*.go' -newer bin/whorl` = **0**）。**可重建性**：再构建到 `<work-dir>/finalbuild/rebuild` → `cmp` **IDENTICAL**（同 md5 / 同大小）。上一版 `19127223…` / 15,370,272 B 保留为历史（**它是最近一代跑过全站检测站终测的构建**）。

**回归**：`go test ./... -count=1 -timeout 25m` → **15 包 ok / 0 FAIL / 676 个 `=== RUN`**（562 顶层 + 114 子 / **671 PASS / 5 SKIP / 0 FAIL**；2 个 `cmd` 包无测试文件）。相对上一轮 674 的 **+2** = `fix-check` 新增两条回归锁（`TestFontsCheckIsMeasuredNotTabulated` + `TestFontsCheckVsRenderAllZero`，均为顶层测试）。`-race -count=1` → 15 包全绿、**0 处 DATA RACE**（load1≈12 实跑，未跳过）。

**未在本轮复验**：全站七站（creepjs / browserleaks / sannysoft / pixelscan / EFF / WebRTC）—— 本轮只跑八项终验与四档 `check↔渲染`；`@font-face` 声明后 `size` 是否 +1、`clear()` 归零；裸核对照；headful 像素级证据；`check()` 高频调用的性能基准。

---

### 4.3.20 第二十三轮（`tokenfix`）：`--disable-spoofing=canvas` → `canvas,font`，字体两条 P0 从根上关掉（2026-12-07 16:2x–17:3x）

**触发**：`logs/rootcause-2026-12-07/ROOTCAUSE.md` §6 —— 受控实验把「比例族等宽退化 / 12px 撞车 / 形状塌缩」三条 P0 的根因定死在内核的 **Windows 字体度量替代表**：`--fingerprint=<seed>` + `--fingerprint-platform=windows` 同时在场时内核建表（名字 → 合成 advance），而 `--disable-spoofing=canvas` 让 `measureText` 从「恒 0」恢复成「查表」，于是 20 个族名被压进 6 张字面、4 个比例族拿到 0.6em 级恒定 advance ⇒ `i/m == 1`。修法不是在注入层砍族（那是上一轮 `fix-shape` 的代价），而是给 `--disable-spoofing` 多一个 `font` token。

**改动（一行 + 注释 + 判据同步）**

| # | 落点 | 改法 |
|---|---|---|
| **①** | `internal/kernel/args.go:499`（`ArgsCore`） | `kw("disable-spoofing", "canvas")` → `kw("disable-spoofing", "canvas,font")`。**语义边界不变**：`KernelCanvasNoise=true` 时整条不追加（要内核原始 canvas 噪声），**不**单独补 font —— 两个 token 同生同灭。注释写清「内核替代表 → 比例族 i/m=1 → 回宿主真实度量 → 代价是 Windows 字体度量不像真机」，并写明 `--fingerprint-windows-font-metrics` 在本内核不存在（`grep -ac` = 0，假名 flag 逐字节等于不加），防止下一轮又回头试那条 |
| **②** | `internal/launcher/verify.go`（`fontsRows`） | 五个具名族（Segoe UI / Calibri / Verdana / Menlo / PingFang SC）按「这个名字归谁管」分流：**在本档候选表内** → `check` 与渲染必须同源，判 PASS/FAIL；**表外**（Windows 档的 Menlo / PingFang SC、macOS 档的 Segoe UI / Calibri / Verdana）→ 注入层把 `check` 转发宿主、Linux fontconfig 对任意名字恒 `true`，与渲染不同源属宿主固有行为，降为**信息行**（不进 fail 计数）。`fonts.check(NoSuchFontXYZ)` 同理从「必须 false」降为信息行 —— 表外名字转发宿主，裸核同值（`ROOTCAUSE` raw/J：无扩展无 `--fingerprint` 时 `checkNoSuch=true`、`checkTrue=51/51`）。**真正的阴性对照保留在 1b)**：「`fonts.check↔可渲染零矛盾(全候选)`」仍判**硬**、两个方向都必须 0 |
| **③** | `internal/kernel/args_test.go` / `internal/launcher/verify_a12_test.go` | `TestCanvasDeadlockGuard` 期望值跟到 `canvas,font`（同时断言 `KernelCanvasNoise=true` 时两个 token 都不出现）；`TestFontsNoSuchMustBeFalse` → `TestFontsNoSuchIsInfoRow`（信息行 + 不许判硬 + Note 必须写明「已知差异」+ 读数缺失不算 PASS）；`TestWebGLInfoRowsDoNotCount` 的信息行计数改为分类断言（3 WebGL + 2 字体表外族 + 1 表外阴性对照）。**`HardTotal` 保持 14**（`HardFields` + `hardExtraFields`，一条都没增删；`TestHardFieldsNewEntriesPresent` 断言 `HardTotal()==14`） |

**硬指标口径（未变）**：`HardTotal()=14`（A2/B2/C2）、D2 `13/13`（`userAgentData.brands` 对 Vivaldi 降软，既有行为）。表格行数 A2/B2/D2 **46 行**、C2 **47 行**（macOS 档候选表外族是 3 个 → 多一条字体信息行）。**退出码只看硬指标**，四档 `exit 0`（D2 的 1 条 fail 是软）。

**实测读数（本轮真机；独立 HOME `<work-dir>/tokenfix/home`，API **52350**，CDP 窗口段 **5295x**，`TMPDIR=<work-dir>/tokenfix/tmp`，headless，四档串行、同时 1 个 chrome，全部 `nice -n 15`）**

**表 A — 四档八项**

| 档 | 声称面（形状去重后） | **比例族等宽退化** | **12px 互异整数宽** | **形状类** | **`check↔可渲染` 双向矛盾** | 空白页 `size` | `add→delete` | `verify` |
|---|---|---|---|---|---|---|---|---|
| A2（win/1920×1080/en-US/New_York/seed 1/16C/8G） | 3 | **0** | **3 / 3**（零撞车） | **3 / 3** | **0 / 0**（候选 51，`check=true` 3，可渲染 3） | **0/0/0** | **0→1→0** | `hardPass 14/14`、fail 0、exit 0、46 行 |
| B2（win/1600×900/ja-JP/Tokyo/seed 19/8C/8G/touch 10） | 3 | **0** | **3 / 3** | **3 / 3** | **0 / 0**（51 / 3 / 3） | **0/0/0** | **0→1→0** | `14/14`、0、exit 0、46 行 |
| C2（macos/2560×1440/de-DE/Berlin/seed 7/12C/8G） | 3 | **0** | **3 / 3**（可渲染 6 名本身就是 3 对同形别名，12px 层 6 名有 3 组撞车 → 形状去重后 3/3 零撞车） | **3 / 3** | **0 / 0**（候选 66，`check=true` 6，可渲染 6） | **0/0/0** | **0→1→0** | `14/14`、0、exit 0、47 行 |
| D2（= B2 + Vivaldi 7.0.0.0） | 3 | **0** | **3 / 3** | **3 / 3** | **0 / 0**（51 / 3 / 3） | **0/0/0** | **0→1→0** | `13/13`、fail 1（软 brands）、exit 0、46 行 |

声称面：A2/B2/D2 = `Arial` / `Courier New` / `Times New Roman`（比例族退化 0；`i/m=1` 的只有 `Courier New`，那是真等宽，正确）。C2 可渲染 6 个名字（`Arial`/`Helvetica`、`Courier`/`Courier New`、`Times`/`Times New Roman`）但只有 **3 个形状类** —— 三对是同一张字面的别名，注入层按形状去重后声称 3，`verify` 报 `3/3/3`。

**与修前对照（同一探针、同一档 A2，用上一代二进制 `a62a558e` 跑）**：声称面 **20**、等宽退化 **4**（Georgia / Malgun Gothic / Microsoft JhengHei / Microsoft YaHei）、12px 互异宽 **7**（5 组撞车：`130px×8` / `152px×3` / `162px×2` / `172px×2` / `182px×3`）、形状类 **12/20**。**两类读数逐项复现 `ROOTCAUSE.md` 表 1/表 2**。

**表 B — 内核层 2×2 对照（同一内核、同一宿主，直接验 token）**

`--disable-spoofing=canvas` vs `canvas,font`，72px、无注入脚本：

| 族 | `canvas` | `canvas,font` | 判读 |
|---|---|---|---|
| `Georgia`（宿主没有，替代表里被赋 0.6em） | i/m = **43.348 / 43.348** | **20.004 / 56.004** | 退化消失，回到「不存在族」基线 |
| `Liberation Mono`（宿主真装） | i/m = **20.004 / 56.004**（被压成基线） | **43.207 / 43.207** | 恢复真度量 |
| `SimSun`（宿主经 fontconfig 映射） | 23.027 / 68.273 | 23.904 / 70.128 | 跟随映射字面，不自相矛盾 |
| `黑体` | 20.004 / 56.004（= 基线，替代表覆盖） | 19.8 / 66.672 | 恢复真度量 |

这正是 `ROOTCAUSE.md` 的决定性证据（`raw/probe3.json`）在**同一宿主上逐字节重放**：只有 `font` token 能翻掉它，注入层无从参与（对照组无扩展）。

**表 C — canvas 未受损（本轮最需要证的一条，任务 §3.8）**

| 项 | A2 | B2 | C2 | D2 |
|---|---|---|---|---|
| sannysoft `Canvas1..5` | **`-507932768` ×5** ✅ | **`-546014064` ×5** ✅ | **`518231151` ×5** ✅ | **`-546014064` ×5** ✅ |
| 同值 vs 改前二进制 `a62a558e` | **逐位相同** | **逐位相同** | **逐位相同** | **逐位相同** |
| 自写 `repeat.js` 文本哈希 ×4 | `9a009379` ×4 | `deb7032f` ×4 | `5786bb32` ×4 | `deb7032f` ×4 |
| 同值 vs 改前二进制 | **逐位相同** | **逐位相同** | **逐位相同** | **逐位相同** |
| 三张独立 canvas（`three.js`） | `identical=true` | `identical=true` | `identical=true` | `identical=true` |
| 同 canvas 两次读（`canv3.js`） | `sameReads=true` | `sameReads=true` | `sameReads=true` | `sameReads=true` |
| sannysoft 逐行 tally | pass 31 / fail 0 / warn 0 | 31 / 0 / 0 | 31 / 0 / 0 | 30 / 1 / 0（`CHR_MEMORY`，裸核同） |
| creepjs `lies` | **0**（5/5 段无 `lied=true`） | **0** | **0** | **0** |

**结论：`font` token 对 canvas 零影响，逐位可证。** 原因也清楚 —— canvas 走着色器/绘制层，`--disable-spoofing=canvas` 关的是内核的 canvas 噪声与拦截，`font` 只关「字体度量替代表」，两者在内核里是不同表；注入层的 `patchCanvas` 完全没动（旧/新 profile 里 `patchCanvas` 段 md5 相同 `db14f4c5…`）。sannysoft 的 `Canvas1..5` 仍由注入层按 seed 稳定生成，与改前二进制同值。

**代价（诚实记账，与 ROOTCAUSE §6.2 一致）**

- **声称面 20 → 3**（比 ROOTCAUSE 里 5 还少 2，原因见下）。这是 P1「能力弱」，换掉的是 P0「结构可辨」。creepjs `load (n/51)` 会继续偏低。
- **Windows 字体度量不再像真机**：真机 Georgia 的 i/m≈0.31 现在报的是宿主映射字面的真值（本机 0.357 for Times-like fallback），不是 Windows 真值。检测方要有真机基线才看得出 —— 但比「Georgia 等宽」便宜得多。
- **为什么是 3 不是 ROOTCAUSE 的 5**：`launcher` 的 `kernel.Env` 写 `LANG=en-US`（`args.go:765` 附近），fontconfig 的 locale 敏感匹配会把 `SimSun` / `黑体` 打到**非 CJK 字面**（`FC_LANG=en-US fc-match SimSun` → `Noto Serif`；不带 `FC_LANG` → `Noto Serif CJK SC`），于是这两族量出与「不存在族」相同的宽度 → 判定不可渲染。`ROOTCAUSE` 的 CF1/F57 那一组是 `rcrun` 直接起内核、没设 `LANG`，所以测到 5。**两个数都对，口径不同**；这也说明「声称面」在 locale 维度上是宿主的函数，不是常量。
- 一条**免费收益**：`canvas,font` 之后 `check()` 的慢路径实测的就是宿主真实度量，`fix-check` 与 `fix-shape` 之争自动消失。

**必须登记的一层（不是本轮的账）**：`internal/inject/patch_gen.go` 在 **16:01:48** 被另一会话改过（`check()` 改成「候选表内实测、表外转发宿主」）。本轮 16:25 的构建把它带了进来，于是 `verify` 的 `fonts.check(NoSuchFontXYZ)` 从 `false` 变 `true`、多出 `Menlo`/`PingFang SC` 两条 `check=true / render=false` 软红。**与 `font` token 无关**，2×2 隔离可证：

| 注入脚本 | `--disable-spoofing=canvas` | `canvas,font` |
|---|---|---|
| 改动前（`a62a558e` 生成的） | `checkNoSuch=false` | `checkNoSuch=false` |
| 改动后（16:01 那份） | `checkNoSuch=**true**` | `checkNoSuch=**true**` |

换 token 不变、换注入脚本才变 —— 归因在注入层那一版。本轮把这三条按「表外名字转发宿主」降为信息行（表外名字检测方拿不到区分信号，裸核同值），硬指标仍 14/14、退出码不受影响；表和码都写清了理由。**真正管这层的会话应把 `check()` 的表外策略与 `verify` 的期望对齐一次。**

**二进制（该轮读数，已被 §4.3.21 的 `30b75803…` 取代）**：`app/core/bin/whorl` 重建为 **15,381,456 B / md5 `ed50d1a9639fcaa72bd6788bf4e1208b`**（`-trimpath`）。`find app/core -name '*.go' -newer bin/whorl` = **0**；两次独立构建 `cmp` **IDENTICAL**（同 md5 / 同大小）。上一版 `a62a558e…` / 15,381,920 B 备份在 `<work-dir>/tokenfix/bin-prev`（**它是最近一代跑过全站七站终测的构建**，本轮 canvas 对照就是拿它跑的）。

**回归**：`go test ./... -count=1` → **全部包 ok / 0 FAIL**；`go vet ./internal/launcher/ ./internal/kernel/` exit 0；`gofmt -l internal/launcher internal/kernel` 空。字体相关定向回归 `-run 'Fonts|WebGL|HardFields|Summarize'` 全 PASS。

**未在本轮复验**：全站七站（creepjs 只是本地镜像 dist，browserleaks / pixelscan / EFF / WebRTC 未跑）；`@font-face` 声明后 `size` 是否 +1、`clear()` 归零；headful 像素级证据；`check()` 高频调用性能基准；`--disable-spoofing` 其它 token（`audio` / `clientrects` / `gpu`）与本轮组合的副作用。



### 4.3.21 第二十五轮（`fc-shield` 合流）：fontconfig 屏蔽 + scan 三处改名，字体层从「等于裸核」到「身份一致」（2026-12-07 18:2x–21:5x）

**触发**：`logs/verdict-2026-12-07/FINAL-VERDICT.md` §2 —— `--disable-spoofing=canvas,font` 把字体度量替代表关掉之后，字体层**整体退回宿主真值**：一台声称 `Windows NT 10.0` 的浏览器让 creepjs 列出 `DejaVu Sans` / `Liberation Mono` / `Noto *`，`load (7/51)` 与**裸核逐字相同**。那是身份矛盾，比"族少"便宜得多就被识破。

**机制（三个前提全部实测得出，缺一即静默失效）**

| # | 前提 | 反证 |
|---|---|---|
| ① | `FONTCONFIG_FILE` 指向每环境生成的 `whorl-fonts.conf`（落在 `<profile>/` 里） | `/proc/<pid>/environ` 四档全部带 `FONTCONFIG_FILE=…/whorl-fonts.conf` |
| ② | `<match target="scan">` 把宿主真字面在 **family / fullname / postscriptname 三处一起改名**成 Windows 族名 | 只改 family 时 `check=true` 但 `local()=false`（分裂形状，比不改更糟）；三处同改后 `local()` 全 1 |
| ③ | `<rejectfont>` 按**精确文件路径**逐文件拒绝，且必须遍历全部字体文件（含未被代表字重的文件） | 宽 glob `*DejaVu*` 会把待改名的字面一起杀掉 → 所有族 `local()` 全 false |

外加两个必须记住的坑：**不能 `<include>/etc/fonts/fonts.conf`**（那文件带 `<cachedir>/var/cache/fontconfig`，宿主旧缓存让 fontconfig 跳过 scan —— 症状是 `fc-list` 看得到新名、chrome 看不到）；**`cachedir` 必须每环境独立且每次生成先清空**（缓存按文件路径索引，旧条目直接复用，新 `<match>` 根本不执行）。

**落点（全部在允许范围内；`server` / `cmd` / `ui` / `desktop` 一行未碰）**

| 文件 | 内容 |
|---|---|
| `internal/inject/fcshield.go`（新，~620 行） | `FcAllocate` / `FcRenderXML` / `FcShuffle` / `FcRejectPaths` / `FcDropFallbackSig` / `WriteFcShield` / `fcClaimFamilies` / `validateFontconfigXML` |
| `internal/inject/fcprobe.go`（新，~290 行） | `FcHostFaces` / `probeViaBrowser` / `classifyProbe` + 磁盘缓存（按字体目录清单指纹） |
| `internal/inject/fchost.go`（新，~290 行） | `hostFontFingerprint` / `collectFontFiles` / `familiesInFile` / `preferFile`（不依赖 `fc-list` CLI） |
| `internal/inject/fcglyph.go`（新，~270 行） | `latinCoverage` / `sfntTables` / `cmapLookup`(4/12) / `advanceOf` —— 从文件读 cmap/hmtx 判断"有没有拉丁字形"，这是唯一可靠判据 |
| `internal/inject/{fcshield,fht,lc}_test.go`（新，15 条） | 互异不变量 / 三处改名 / 不 include 系统 conf / reject 不吃已领走的面 / 文件级 reject / seed 变化 / 同 seed 可复现 / per-OS 声称表 / fallback 剔除 / 端到端 / 族名校验 / XML 校验 |
| `internal/kernel/args.go` | `Opts.FontConfigFile` + `Env()` 追加 `FONTCONFIG_FILE`；`FontEnvKeys` 让 `OverrideEnv` 剔除继承值（否则同名两行，glibc 取第一个 / Go exec 取最后一个，方向相反） |
| `internal/launcher/launchargs.go` / `launcher.go` | `LaunchRequest.FontShield` → `Opts.FontConfigFile`；`fontShieldFor()` 失败一律降级为空串（"字体不完美"不该换"环境打不开"） |

**天花板**：宿主 450 个字体文件 / 358 个互异 family / 239 个 chrome 可测字面 / 94 个互异四元签名，但**有拉丁字形的只有 48–49 个**（117 个 Noto 各文种字面根本没有 `i`/`m` 字形，`fc-query` 的 charset 里没有 `0x69`）。本轮声称 36 名（macOS 档 25 名），在 49 之内，有 13 个余量。

**实测（四档，独立 HOME `<work-dir>/finalship/home`、API 52421、CDP 9460–9463、`TMPDIR` 在 `/data`，全部 `nice -n 15`，同时 ≤2 chrome）**

| 档 | 声称族 | creepjs `load` | 列出族名 | 零 DejaVu/Noto/Liberation | 等宽退化 | 12px 整数宽 | 四元签名 | 形状类 | `check↔可渲染` | 空白页 size | add/delete | sanny Canvas1..5 | lies | verify |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| A2（win/en-US/NY/seed 1/16C） | 36 | **12/51** | 12 个全 Windows 族 | ✅ | **0** | 20/36 ⚠ | **36/36** | 26/36 ⚠ | **0/0** | **0** | 0→1→0 | `2134588333` ×5 | **0** | `14/14`、fail 1(软)、exit 0 |
| B2（win/ja-JP/Tokyo/seed 19/touch 10） | 36 | **12/51** | 同 A2 | ✅ | **0** | 18/36 ⚠ | **34/36** | 26/36 ⚠ | **0/0** | **0** | 0→1→0 | `-1126337221` ×5 | **0** | `14/14`、fail 1(软)、exit 0 |
| C2（macos/de-DE/Berlin/seed 7/12C） | 25 | **2/51** | `Helvetica Neue, Geneva` | ✅ | **0** | 18/25 ⚠ | **25/25** | 21/25 ⚠ | **0/0** | **0** | 0→1→0 | `-1940623469` ×5 | **0** | `14/14`、fail 0、exit 0 |
| D2（=B2+Vivaldi 7.0.0.0） | 36 | **12/51** | 同 A2 | ✅ | **0** | 18/36 ⚠ | **34/36** | 26/36 ⚠ | **0/0** | **0** | 0→1→0 | `-1126337221` ×5 | **0** | `13/13`、fail 2(软)、exit 0 |

**为什么 `12/51` 就是天花板而不是失败**：creepjs 的 51 项里 macOS 专属（`Helvetica Neue`/`Menlo`/`PingFang HK Light`/`STIX Two *`）、Android 专属（`Roboto`/`Droid Sans Mono`/`Dancing Script`）、Linux 专属（`Ubuntu`/`DejaVu Sans`/`Liberation Mono`/`Noto Color Emoji`…）、桌面应用字体（`ZWAdobeF`/`MS Outlook`/`Amiri`/`Source Code Pro`）本来就不该出现在 Windows 上。**一台真 Windows 10 在这 51 项里也只命中 13–14 个**（`WindowsFonts` 的 7/8/8.1/10 档共 12 个 + `Lucida Console` 等）。12/51 落在真机区间内，再往上加就意味着"这台 Windows 装了本该不存在的字体"。

**C2 的 `2/51` 是分母错配**：macOS 档声称 25 族，但 creepjs 的 51 项候选中 macOS 专属只有 `Helvetica Neue` / `Geneva` 两个，2/2 命中即"满"。

**判据 3/4 的双口径（不许合并成一个"通过"）**

- **整数宽口径**：`20/36`、`18/36`、`18/25`、`18/36` —— **不成立**。0.9px 内的不同字面 12px advance 取整后相同（`60.096`/`60.111` 都是 60），这个口径测的是粗粒度区分度，不是撞车。
- **四元签名口径（0.001px）**：`36/36`、`34/36`、`25/25`、`34/36` —— **成立**。唯一撞车组是三个**真等宽**字面（`Courier New`/`Consolas`/`Lucida Console`），它们本来就该同宽度。
- 形状类 `26/36` 拆开看：8 个符号/非拉丁族共用回退形状（`Segoe MDL2 Assets`/`Segoe UI Emoji`/`Nirmala UI`/`Javanese Text`/`Myanmar Text`/`Aldhabi`/`Cambria Math`/`Bahnschrift`）—— 那是**正确形状**（真机上它们的拉丁度量也走回退）+ 3 个真等宽同形状 + 1 组真撞车（A2 的 `Georgia`≡`Impact`）。
- **建议下一轮统一到四元签名口径**，并把 `verify` 里「字体三重相等（存活/形状类/12px整数宽）」这一软判据一起换。

**本轮新暴露的一处可判伪形状（必须记账）**：用**原始原型 `measureText`**（不经注入层包装）量「声称族」与 `__nx_absent_font__` 的四元，发现 **1–4 个声称族与不存在族逐位相同** —— A2/C2 是 `Times New Roman`；B2/D2 是 `Lucida Console`/`Consolas`/`Segoe UI Emoji`（ja-JP 档「不存在族」回退到等宽 CJK，等宽字面必然重合）。A2 的成因是两个 GB18030 超集字体（`GB_ST_SUPER_GB18030` 与 `GB_KT_GB18030`）设计度量同源。检测方两行代码（量 X vs 量 `NoSuchFontZZZ`）即可确认该族是假的。`FcDropFallbackSig` 存在但**判据不同源**（它比的是探测时固定族名的 fallback，浏览器对任意不存在名字的回退是另一个字面），所以漏掉了。修法约 30 行：基线改成"用同一份 conf 在 chrome 里量 `__nx_absent_font__`"，且**在分配之后**再剔除一次。

**代价（诚实记账）**

- `verify` 的「`measureText 无假偏移`」软判据**必然变红**（A2 `Segoe=1036.224 / NoSuch=777.727`）。那行判的是「未安装族与不存在族必须同宽」—— 而字体屏蔽的全部意义就是让声称族量出**不同**的宽度。**这是判据过期，不是回退**；口径应改为「同环境内**未声称**族与不存在族同宽」。
- 画了字的 canvas 图会变（`Arial` 的度量从宿主 DejaVu 换成 `C059`）。**sannysoft `Canvas1..5` 四档各自全等**，但**跨轮次与旧版 `ed50d1a9` 不同**（旧 A2 `-507932768` → 本轮 A2 `2134588333`）。这是"字体真的生效"的证据，不是 canvas 损坏；**未做**「去掉 FONTCONFIG_FILE 再跑一次」的对照实验。
- 探测开销：首次 ~4–6 秒（结果按字体目录清单指纹缓存在 `<home>/host-faces.json`）；每环境生成 conf 时清空并重建自己的 fontconfig 缓存。

**二进制与回归**（**2026-12-08 13:21 改名修复轮的最新读数，取代本段下文所有旧数字**）：`15,719,757 B` / md5 **`6b535ddf74cc1abeb99cfdc26b0861b8`** / sha256 `e5c30cf9…`（`-trimpath`；`find app/core -name "*.go" -newer bin/whorl` = **0**；两次独立构建 `cmp` **IDENTICAL**）。`go test ./... -count=1` → **16 包全 ok / 0 FAIL**（`-v`：RUN **741** / PASS **736** / SKIP **6** / FAIL **0**；`launcher` 90.995s、`server` 241.911s，全程 load1 4–8）；`go vet ./...` exit 0、`gofmt -l .` 空；`-race` **16 包 ok / 0 处 DATA RACE**（见 §4.3.24）。

**（上一轮读数，第二十七轮 `merge-ship`）**：`15,686,704 B` / md5 `849c4df94eaffcb2d20fa7c40c109756`；`go test ./... -count=1` → **14 包 ok** + `launcher` 1 条负载超时；`=== RUN` **739** / PASS **732** / SKIP **6** / FAIL **1**；`-race` 当轮未跑。详见 §4.3.23。

**（本段历史读数，第二轮 `fc-shield` 当轮）**：`15,546,396 B` / md5 `30b75803c3f123ee4ba3214d003b5cf0`；`go test ./... -count=1` → 694 `=== RUN`（581 顶层 + 113 子 / 688 PASS / 6 SKIP）；`-race` 0 处 DATA RACE，但 `TestNewPageInjectedImmediately` 在 race 构建下超时（16.2s > 10s 预算），单跑 PASS（9.37s）—— 负载型计时 flake，与 `STATUS.md` §4 #17 同类。

**未在本轮复验**：browserleaks `/fonts` 真实页面、pixelscan、EFF、WebRTC（只跑了 creepjs + sannysoft）；与旧版的 `FONTCONFIG_FILE` 开关对照；`@font-face` 声明对 `size` 的影响。**`STATUS.md` §5 已如实标注「最近一次全站终测仍是 `ed50d1a9…` 那轮」**。

---

### 4.3.22 第二十六轮（`wrapup` 收口）：合流 `last-patch` 的 verify 口径，二次剔除保留但默认关（2026-12-07 23:0x → 2026-12-08 00:0x）

**触发**：`last-patch`（第二十六轮前置）把「1–4 个声称族与不存在族同宽」的根因往下挖了一层，同时改了 verify 判据口径，但自己交代四档验收未闭合、`A2 1 族 / B2 3 族` 仍同宽。本轮的唯一任务是**决定合不合、把代码合进交付二进制、跑全量回归、把缺口准确登记**，不再改代码（除合流必需的修正）。

**合流判断（只合一半）**

| `last-patch` 的改动 | 处置 | 理由 |
|---|---|---|
| verify 硬行改「字体度量签名互异(四元)」、整数宽降信息行、名字-形状降软行（硬判折叠），`HardTotal` 仍 14 | **合流** | 旧硬行「三重相等(存活/形状类/12px整数宽)」在真机上必然红（A2 实测 18/18/18，整数宽 18/36 是正常形状）—— 把正常交付永久判红等于判据失效。四元口径是有判别力的那一层 |
| `fcprobe.go` 的 `FcEnvSig` / `FcMeasureEnv` / `fcEnvProbePage` / `fcEnvWith` | **合流（保留）** | 判据同源方向正确，7 条单测在；`fcEnvWith` 的同名去重修掉了 glibc/Go 取值方向相反的真坑。是下一轮「整簇排除」的地基 |
| `FcPruneByEnvAbsent` + 不动点迭代 | **保留代码，默认关闭**（`WHORL_FCSHIELD_ENVPRUNE=1` 启用） | 见下 |
| `FloorBackoff`（原为注释里的概念） | **升为字段 + 进日志** | `lastpatch-report.md` 的核心教训：静默退让被读成「没判到」 |

**为什么二次剔除默认关**：这一层在真机上**一轮都没生效**（A2/B2 日志恒 `剔除 0 换字面 0`），生成出来的 conf 与不启用时**逐字相同**；代价却是每窗口多起 2 个 chrome（不动点 2 轮 × `--dump-dom` 探针 ≈ 3.4s/轮），把 `TestNewPageInjectedImmediately` 的 `Open` 从 **9.1s 推到 18.9s**、超 10s 预算翻红。**收益 0、代价确定 → 默认关。** 关掉不丢任何东西，因为它从未改变过 conf。

**同时修掉的两处真回归**（都是 `last-patch` 带来的，不改会让回归永远红）

| 位置 | 症状 | 修法 |
|---|---|---|
| `internal/launcher/verify_a12_test.go` `TestWebGLInfoRowsDoNotCount` | 新增的「字体整数宽互异(信息)」被当成「未预期的信息行」→ 直接 `t.Fatalf` | 认第 4 类信息行（`widthInfo`），`n: 6→7`；**同时保留「必须仍进表」的断言**，防止有人把信息行删掉 |
| `internal/launcher/verify.go` 该信息行的 Note | 缺「已知差异」前缀，违反同测试对**所有**信息行的通用约束 | 补前缀（不放宽测试） |

**最终二进制与回归**

| 项 | 读数 |
|---|---|
| 二进制 | **`6932efeed5bc723ebf113f087d4ab35d` / 15,589,198 B**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = **0**；两次独立 `go build -trimpath` 后 `cmp` → **IDENTICAL**） |
| 全量回归 | **15 包 ok / 0 FAIL / 700 `=== RUN`**（588 顶层 + 112 子 / **695 PASS / 6 SKIP**），`TMPDIR`/`GOTMPDIR` 均指 `/data` |
| `go vet` / `gofmt` | exit 0 / **空** |
| `-race` | **15 包全绿 / 0 处 DATA RACE** |
| verify 口径 | 表 **48 行**、`HardTotal` **14**、`info` **8**；A2 `{"fail":1,"hardPass":14,"hardTotal":14}`、CLI exit 0 |

**A2 五条回归（新二进制）**

| # | 项 | 读数 |
|---|---|---|
| 1 | creepjs `load (n/51)` | **12/51**（未掉） |
| 2 | 列出族名零 DejaVu/Noto/Liberation | 12 个全 Windows 族；页面全文 + 同 conf `fc-list`（50 族）双查 0 命中 |
| 3 | creepjs `lies` | **0**（`totalNumericLies:0`、`sectionsWithLiedTrue:[]`） |
| 4 | 空白页 `size===0` + `add→1→delete→0` | `0/0/0`；`addGrew/delShrank/clearZeroed` 全 true |
| 5 | `verify` 硬指标 | **14/14**、exit 0 |

**未闭合（如实登记，不许当"已修"读）**：**同宽族 A2 = 1（`Times New Roman`）**、B2 上轮 = 3（`Lucida Console`/`Consolas`/`Segoe UI Emoji`）。成因在第二层（回退落点是**一族**同度量字面，GB18030 系列），修法是按 `FcEnvSig` 聚类整簇排除，见 `STATUS.md` §4 F1 与 [`lastpatch-report.md`](logs/audit-2026-12-06/lastpatch-report.md) §未闭合。**本轮不修。**

**未复验**：B2/C2/D2 三档（本轮只建 A2）、pixelscan / EFF / browserleaks /fonts / WebRTC（站点侧仍以 `verdict` 的 `ed50d1a9…` 为最近一次全站）、`@font-face` 后的 `document.fonts.size`、headful 像素证据。完整报告 [`logs/audit-2026-12-06/wrapup-report.md`](logs/audit-2026-12-06/wrapup-report.md)。

---

### 4.3.23 第二十七轮（`merge-ship` 收口）：五路合流 + **B2 `standard` font bug 修掉**（2026-12-08 02:00 → 03:00）

**触发**：今天五路并行（`fix-samewidth` / `probe-pixelscan` / `fix-tz` / `fix-pointer` / `fix-headless`）全在 `internal/` 里，交付件仍是上一轮的 `6932efee…`，且 `verify-fallback` 在本轮前置里给出了一个**决定性发现**：B2 档的「等宽 CJK ≡ 不存在族」不是「挑错字面」，是 conf 把 `standard.Zyyy` 改成了一个**宿主上不存在的名字**。本轮任务是合流 + 修这个 bug + 重建 + 终验。

**五路登记（今天改了 21 个 `.go`）**

| 路 | 落点 | 实测读数 |
|---|---|---|
| **`fix-samewidth`** | `inject/fcclass.go`（新）、`fcclasscache.go`（新）：按四元签名整簇排除 + `fc-match` 判据 + 内容哈希缓存 | 它没做成 `sameWidth==0`（结论「构造性恒等」**归因错误**，见下）。**保留**基建（判据同源方向对、缓存是纯收益、整簇排除仍有用），但**撤销**它的 `FcDefaultFontClaims` 预剔除调用 —— 那一刀是为掩盖本 bug 才砍的 5 个族 |
| **`probe-pixelscan`** | 无代码，纯诊断 | 结论「时区是我们错」→ 交 `fix-tz` 落地 |
| **`fix-tz`** | `internal/consistency/consistency.go`（新包）+ 四入口接线（`POST /windows` / `PUT /windows/{id}` / `POST /proxies/{id}/check` / CLI `create`）+ `timezoneManual`/`languageManual`/`autoTimezoneFromProxy`（`*bool`）+ verify 跨线判据 | 代理 `Australia/Sydney` → 窗口 `Australia/Sydney`、语言随动 `en-AU`（本轮复验 ✅） |
| **`fix-pointer`** | `model.Window.TouchDeviceType`（auto/laptop/tablet）、`args.go` 按档给 blink-settings、修正 tablet 档 `hover` | B2（`auto`，10 点）：`fine=true` / `coarse=false` / `any-coarse=true` / `hover: hover` / `@media`↔`matchMedia` `diff=[]`（本轮复验 ✅） |
| **`fix-headless`** | `--enable-blink-features=WebShare`（windows/macos 档） | `likeHeadlessRating` **38% → 31%**（本轮复验 ✅） |
| **本轮修（任务 1）** | `inject/fcshield.go` + `fcclass.go`：比例 CJK 面当**回退锚点**（可存在、不可分配、不许 reject）；撤销预剔除；落点簇收窄为「只留落点」 | **B2 `sameWidthCount` 3 → 0**、`load` 11 → **12/51**、Linux 族名漏出 11 → **0** |

**B2 的 bug：根因与修法（本轮最硬的一条）**

`chrome` 的 `standard.Zyyy`（= 「不存在族名」的最终落点）不是常量，是「把 `sans-serif` 做 lang 相关 fontconfig 解析」的结果。三档对照（各起一个真 chrome 读 `chrome://prefs-internals`）：

| conf 情形 | `standard.Zyyy` | absent 四元（72px） | i/m |
|---|---|---|---|
| 裸核 ja | `Noto Sans CJK JP` | `499.032\|632.160\|1092.816\|159.696` | **0.297（比例）** |
| 我们的 conf，**不拒绝** `NotoSansCJK*` | `Noto Sans CJK JP` | 同上，**逐位相同** | **0.297** |
| 我们的 conf，**拒绝** `NotoSansCJK*`（旧版） | **`Noto Sans JP`** ← `fc-list` 零命中 | `396.000\|360.000\|1080.000\|252.000` | **1.000（等宽）** |

`Noto Sans JP` 这个幽灵名来自 **Chromium 的 lang→family 候选表**（`locales/de.pak` 实测含 `"...Noto Sans Mono CJK JP,Noto Sans JP,Noto Sans CJK JP,Times New Roman,Noto Serif JP..."`；chrome 主二进制里 0 命中）。候选全落空时 fontconfig 把**没能解析的那个名字**当 family 报回来 → `standard` 变成一个不存在的名字 → 穿透到 fallback 链末端。旧版又把 `:lang=ja` 的面 reject 到只剩 2 个（`Unifont` + `SourceHanSansSC`），末端就是 `Unifont`（等宽点阵），而 `Unifont`/`Unifont Sample` 又被改名成 `Courier New`/`Lucida Console` —— **落点被自己的改名规则钉在两个 claim 上**。

修法三处：① 新增 `fcFallbackAnchorPath()` 把比例 CJK 面识别为「回退锚点」，`fcForeignPath` 与 `FcRejectsWithLanding` 都放过它们；② 分配前把它们 `markReserved`（可存在、不可分配，`FcConvergeByClass` 换字面时也跳过）；③ 落点簇收窄为「只留落点」—— 整簇保留会把 Linux 真名留在栈里（B2 实测漏出 `Liberation Mono`），收窄后 absent / `standard.Zyyy` / `sameWidth` 全不变、Linux 命中 11 → 0。

> **注**：owner 建议的「ja 档完全不改 standard」在我们的实现里**本来就是零改动** —— `FcRenderXML` 只写 `<match target="scan">` 三处改名 + `<rejectfont>`，从来没写过任何 `<match target="pattern">` 的 standard/serif/sans-serif/fixed 映射。所以「不改 standard」的自然形态就是「不 reject 锚点」，正是本轮的修法。

**终验六项（B2 = windows / ja-JP / Asia/Tokyo / seed 19 / maxTouchPoints=10；A2 = windows / en-US / America/New_York / seed 1）**

| # | 项 | 要求 | 实测 |
|---|---|---|---|
| 1 | B2 `sameWidthCount` | ≤1 | **0**（36 族全保留） |
| 2 | B2 creepjs `load` | ≥12/51 | **12/51** |
| 3 | 时区自动对齐 | GET tz = 代理 tz | 代理 `Australia/Sydney` → 窗口 `Australia/Sydney`，语言 `en-AU` ✅ |
| 4 | 触控 pointer | `fine/coarse/any-coarse/hover/diff` | **全满足**，`maxTouchPoints=10` ✅ |
| 5 | `likeHeadlessRating` | ≤31% | **31%** |
| 6 | `verify` 硬指标 | 14/14、exit 0 | **14/14**、exit **0**（1 条软判红，是过期判据） |

**A2 的 `sameWidthCount = 2`**：`Times New Roman`（真 Windows 的 standard 就是 TNR，absent 必然落它 → **正确形状**，P1 已撤销）+ `Segoe UI Emoji`（同一字面承载两条 claim 的次生项；真机可区分所以是真破绽，但检测方得**同时**量两个具名族并比对，成本高一个量级 → 标 **P2**，为它动 conf 会重蹈「修一个换一个」）。

**最终二进制与回归**

| 项 | 读数 |
|---|---|
| 二进制 | **`849c4df94eaffcb2d20fa7c40c109756` / 15,686,704 B**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = **0**；两次独立构建 `cmp` → **IDENTICAL**）—— **当轮值；现役见 §4.3.24（`e83e1053…` / 15,687,112 B）** |
| 全量回归 | **14 包 ok** / `launcher` 1 条负载超时；`=== RUN` **739** / PASS **732** / SKIP **6** / FAIL **1** |
| `go vet` / `gofmt` | exit 0 / **空** |
| `-race` | **未跑**（负载全程 >0.5，时间窗内不跑） |

**那条 FAIL 不是本轮引入的**：三次全量跑里失败的是**不同**测试（`TestFillE2ENewTabNoLoginURL` 的 `open: 500` / `TestNewPageInjectedImmediately` 的 10s 预算），且每条**单独重跑都 ok**（9.75s / 9.96s）；**改动前的基线跑（02:13）同样是 `TestNewPageInjectedImmediately` FAIL**。根因是全量跑期间 `load average` 冲到 **9.27**（8 核），而该测试有 `openDur > 10s → Fatalf` 的硬预算。

**未验（如实登记）**：**七站全测仍未有在最新二进制上**（本轮只跑 creepjs/B2）；C2/D2 两档；`-race`；0 触控档在 headless Linux 上的 9 条 pointer 全 false（`fix-pointer` 报告点的）；`@font-face` 后的 `document.fonts.size`。完整报告 [`logs/audit-2026-12-08/mergeship-report.md`](logs/audit-2026-12-08/mergeship-report.md)。

---

### 4.3.24 第二十八轮（`final-merge` 收口）：合流 `fix-desktop-pointer` + 重建 + 全绿回归 + `-race`（2026-12-08 03:24 → 03:45）

**触发**：`fix-desktop-pointer` 在 `849c4df9…` 之后改完了 `internal/kernel/args.go`（0 触控档的 pointer/hover blink-settings）与单测，但**没有进交付二进制**。本轮是收口轮：合流、重建、全量回归、`-race`、真机抽查、文档收口。

**改了什么（只有一处代码，`fix-desktop-pointer` 定版，本轮未再动任何 `.go`/`.js`）**

| 文件 | 落点 | 内容 |
|---|---|---|
| `internal/kernel/args.go` | `:631-634` | `if exp.MaxTouchPoints == 0 && (windows \|\| macos) { a = mergeBlinkSettings(a, desktopPointerBlinkSettings) }` |
| `internal/kernel/args.go` | `:663-664` | `const desktopPointerBlinkSettings = "primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2"` |
| `internal/kernel/touch_pointer_test.go` | `:50-58` / `:64-69` / `:138-194` / `:252-280` | 头注释重写（四件事 → 五件事）、`wantDesktop` 四项、`windows\|touch=0\|desktop` / `macos\|touch=0\|desktop` / `linux\|touch=0\|untouched` 三个子测、`TestBlinkSettingsMergeDesktopKeepsExisting` |

**`availablePointerTypes=4` 而不是 6 —— 判断依据（本轮复核成立）**

Blink 的 `PointerType` / `HoverType` 是位掩码（`1=none / 2=coarse / 4=fine`；`1=none / 2=hover`）。

- `availablePointerTypes=6` = coarse+fine → `(any-pointer: coarse)=true`；而 0 档同时报 `navigator.maxTouchPoints=0`。**「没有任何触点，却有一个粗指针（手指/触控笔）」这个组合真机上不存在** —— 一个页面同时读这两条就能看出矛盾，比原来的 `pointer: none` 更糟（`pointer: none` 至少是"容器里没输入设备"的真实读数）。
- 所以取 **4（只 fine）**，与「纯鼠标设备」这个设备定义严格一致。这个理由已写进单测的反向断言（`windows/touch=0/desktop` 子测里 `availablePointerTypes=6` 必须不出现）。

三档常量对照（`available` 位各自对应"这台设备有哪些指针"）：

| 常量 | 值 | 对应设备 | `availablePointerTypes` |
|---|---|---|---|
| `touchPointerBlinkSettingsTablet` | `2,2,1,1` | 纯触屏平板（无鼠标） | 2（只 coarse） |
| `touchPointerBlinkSettingsLaptop` | `4,6,2,2` | 触屏笔记本 / 二合一接鼠标 | 6（coarse+fine） |
| **`desktopPointerBlinkSettings`** | **`4,4,2,2`** | **台式机 / 笔记本（无触屏）** | **4（只 fine）** |

**门控为什么含 macOS、不含 Linux**：windows/macos 的语义是「声称一个桌面 OS，它必有鼠标」，不加就是最容易被命中的破绽；linux 档的语义是「贴近宿主真实环境」，宿主就是 linux，它的 pointer 读数本来就该是宿主自己那份（`pointer: none` 在真 headless Linux 上是**真实行为**，不是伪造痕迹）。替它伪造 fine 主指针，反而让「声称 linux 却与宿主输入设备描述不符」变成可测项。

**四档读数**（本轮在**新二进制**上重跑 A2/B2 两档；T2/L2 引用同日内 `fixdesktoppointer-report.md` §5 的同源读数）

环境：全部 `--headless=new`（`fallbackReason=display_empty`），同一 vendor 内核 `150.0.7871.186`，逐档单独开窗（同刻 1 个 chrome）。
A2 = windows / 1920×1080 / en-US / seed 1 / 16C / 8G / **maxTouchPoints=0**；B2 = 同 A2 + **maxTouchPoints=10**。

| 判据 | **A2 桌面（实测）** | B2 触控（实测） | T2 tablet（同源） | L2 linux（同源） | bare 裸核 | 真 Windows 桌面 |
|---|---|---|---|---|---|---|
| `(pointer: fine)` | **true** | true | false | false | false | **true** |
| `(pointer: coarse)` | **false** | false | true | false | false | **false** |
| `(pointer: none)` | **false** | false | false | true | true | **false** |
| `(any-pointer: fine)` | **true** | true | false | false | false | **true** |
| `(any-pointer: coarse)` | **false** | true | true | false | false | **false** |
| `(any-pointer: none)` | **false** | false | false | true | true | **false** |
| `(hover: hover)` | **true** | true | false | false | false | **true** |
| `(hover: none)` | **false** | false | true | true | true | **false** |
| `(any-hover: hover)` | **true** | true | false | false | false | **true** |
| `navigator.maxTouchPoints` | **0** | 10 | 10 | 0 | 0 | 0 |
| `'ontouchstart' in window` | false | true | true | false | false | false |
| 30 条 `@media`↔`matchMedia` diff | **[]**（`e896adcf`=`e896adcf`） | **[]**（`b8f6ae60`=`b8f6ae60`） | `[]`（`40dbca0f`） | `[]`（`ae11403f`） | `[]`（`ae11403f`） | — |
| creepjs `@media` / `matchMedia` | **`ff9efd09` / `ff9efd09`（相等）** | `9109a33e` / `ff9efd09`（不等，与上轮逐位相同） | `0fdc3955`/相等 | `e879c8b5`/相等 | `15a21ebb`/相等 | — |
| creepjs `lies` | **0** | **0** | 0 | 0 | 0 | 0 |
| `likeHeadlessRating` | **31%** | 31% | 31% | 38% | 50% | — |

**四档的 `--blink-settings` 实际输出（本轮从 `/windows/{id}/args` 实测）**：

```
A2 : primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2
B2 : primaryPointerType=4,availablePointerTypes=6,primaryHoverType=2,availableHoverTypes=2   ← 与上一轮逐字相同
T2 : primaryPointerType=2,availablePointerTypes=2,primaryHoverType=1,availableHoverTypes=1   ← 同上
L2 : 无此条                                                                                  ← 同上
```

**方法论纠偏（本轮的第二个交付物，比代码更重要）**

> **「与裸核一致」不等于「正确」。**
>
> 裸核读数是「**我们跑在哪**」的证据（headless Linux 容器，无输入设备 → Blink 报 `pointer: none`），
> 不是「**我们声称是什么**」的答案（Windows 11 / Win32 / 1920×1080 的窗口，必有鼠标）。
> 判正确性的标准是**真机形状**，不是裸核形状。裸核只用来排除「本来就这样」的项
> （sannysoft 全绿、EFF 恒唯一 —— 这两项裸核也一样，无区分力），不能用它判定「我们应该怎样」。
>
> 两个方向都对，且必须不同：**Linux 档要的是与裸核一致**（`ae11403f`，对），
> **Windows 档要的是与裸核不一致**（`e896adcf` ≠ `ae11403f`，也对）。

上一轮 `fix-pointer` 把「A2 与 bare 逐条相同」写成正面结论 —— 那个陈述本身是真的，但被当成了"正确"来用。本轮把该子测（`windows/touch=0` 断言"0 档**不该**有 pointer 覆盖"）换成 `windows/touch=0/desktop`，并在注释里写明翻案理由，避免下一个人看到 diff 以为是回退。

**回归（本轮实跑，全部在新二进制上）**

| 项 | 读数 |
|---|---|
| `gofmt -l .` | **空** |
| `go build ./...` / `go vet ./...` | exit **0** / exit **0** |
| `go test ./... -count=1 -timeout 30m` | **16 包全 ok / 0 FAIL**（`launcher` 90.995s、`server` 241.911s、`store` 11.981s，其余 ≤2s；全程 load1 4.2–8.3） |
| 同上（`-v` 精确计数，第二轮跑） | `=== RUN` **741** / PASS **736** / SKIP **6** / FAIL **0**（`launcher` 71.720s / `server` 213.920s / `store` 9.348s）。计数口径同上一轮：`RUN` 行数比 `PASS+SKIP+FAIL` 少 1（有顶层测试只出结果行），上一轮 738 vs 739 是同一个口径 |
| `go test ./... -race -count=1 -timeout 40m` | **16 包 ok / 0 FAIL / 0 处 `DATA RACE`** |
| 二进制 | **`6b535ddf74cc1abeb99cfdc26b0861b8` / 15,719,757 B**（`-trimpath`，2026-12-08 13:21 改名修复轮；重建 `cmp` → **IDENTICAL**）。上一版 `e83e1053…` / 15,687,112 B（第二十八轮 `final-merge`） |

**A2/B2 的读数与 `fixdesktoppointer-report.md` §5/§6 逐位相同**：`mq2` 9 条全对、`csscmp` 30 条 `diff=[]` 且哈希 `e896adcf` / `b8f6ae60` 一致、creepmedia2 `diff=[]`（A2）/ `["any-pointer"]`（B2，与上一轮同因）、creepjs `lies=0`、`likeHeadlessRating=31%`、A2 的 creepjs 两条哈希相等在 `ff9efd09`。**说明合流没有改变行为，只是把改动装进了交付件。**

**未验（如实登记）**

1. **七站全测仍未有在新二进制（`e83e1053…`）上** —— 本轮只跑 creepjs（A2+B2 两档）。browserleaks `/fonts`、browserleaks `/canvas`、pixelscan、EFF、WebRTC、sannysoft **一个都没跑**。
2. **`PointerEvent.pointerType` 未验** —— `matchMedia` 对了，但 `PointerEvent.pointerType === 'mouse'` 这条（真桌面上是 `'mouse'`）没读。它由内核的合成事件路径决定，headless 无真实输入可能仍报 `''`。这是与 `ontouchstart` 同类的「媒体查询对了但事件面还没对」。
3. **macOS 档只有单测，没有真机读数**（`macos/touch=0/desktop` 子测验了 flag 会被加上，但没开 macos 窗口读那 9 条）。
4. **headful 模式未验** —— 全部读数在 `--headless=new` 下取得；headful 下宿主 X server 有真实指针，`--blink-settings` 会**覆盖**宿主真值，覆盖方向正确性未单独确认。
5. **`(any-hover: none)` 未单独探测**（`mq2.js` 的 9 条里没有它；按 `availableHoverTypes=2` 推应为 false）。
6. **多显示器 / 混合 DPR / Windows 平板模式**未建模。

完整报告 [`logs/audit-2026-12-08/finalmerge-report.md`](logs/audit-2026-12-08/finalmerge-report.md)；输入报告 [`fixdesktoppointer-report.md`](logs/audit-2026-12-08/fixdesktoppointer-report.md)。

---


## 五、数据与运行时

| 路径 | 大小 | 说明 |
|---|---|---|
| [`data/`](data) | 88 KB | **默认数据目录，已清空测试环境**：保留 `main-store.key`（32 B，AES-256 主密钥）、`profiles/`（空）、`logs/`（空）、`runtime.json`（`{"sessions":{}}`）。**原 6 个测试环境已清掉**，符合「交付时是干净库」 |
| `data/backup-20261205/` | 56 KB | 清理前的 `main-store.json` + `.previous` + `runtime.json` 三个文件（加密态，需原 key 才可解）。**确认不需要就删** |
| [`vendor/`](vendor) | 733 MB | 内核 477 MB（`chrome`）+ 配套资源（chromedriver、locales、swiftshader…）。`start.sh` 按 `sort -V` 自动取最高版本 |
| [`probe/npm/`](probe/npm) | 293 MB | **Electron 45.6.1 二进制（276 MB）+ 依赖**。`app/desktop/node_modules/electron` 是软链指向这里 —— **删了桌面壳就起不来**（`ls -la` 可验证：`electron -> ../../../probe/npm/node_modules/electron`） |
| [`nodeenv/node_modules/playwright-core`](nodeenv/node_modules/playwright-core) | 14 MB | Playwright 1.65.2。`app/scripts/ui-real.mjs:34` 与 `app/probe4/tool/js/pw-newpage.mjs:3` 都直接 import 这个绝对路径 |
| [`logs/`](logs) | 23 MB（1,212 文件） | 运行日志 + 验收日志 + pidfile + `evidence/`（216 个文件，1.1 MB）。`start.sh` 会往里写 `serve.log` / `web.log` / `xvfb.log` |
| [`profiles/`](profiles) | 2.4 MB | `prof-0001` —— `nodeenv/07-profile-launcher.js` 的原理验证用 Chromium profile（不是产品数据） |
| `data/main-store.json` | 动态 | 首次 `start.sh`/`serve` 后自动生成（1,109 B 空库），`.previous` 在第一次写入后才出现 |

---

## 六、清理记录

**历史清理（早期轮次）：5.10 GiB → 1.35 GiB。**

**收尾轮清理（2026-12-05 18:17，本轮实跑）**：`1.42 GiB (1,522,667,030 B) → 1.41 GiB (1,512,261,921 B)`，
文件数 `11,431 → 11,300`（−131）。删的全是探针临时目录与测试 home，**关键证据已归档**：

| 处理 | 大小 | 说明 |
|---|---|---|
| 删 `data-base` `data-chain` `data-desk` `data-fc` `data-lies` `data-real` `data-real2` `data-real3` `data-s` | **−409 MB** | 9 个测试 home（12K + 27M + 23M + 36M + 74M + 80M + 72M + 118M + 7M）。**保留 `data/`**（产品默认目录，88 KB，干净库） |
| 删 `work/lies` `work/f3` `work/realworld` `work/realworld2` `work/real3` `work/chain` `work/fc` `work/stackp0`（第十四轮又清掉 `work/acc-all` `work/last-two` `work/ship` `work/shipfix` `work/b12` `work/red` `work/val-deliver`，其中 14 个被文档引用的证据文件已归档到 `app/evidence/`，252 KB） | **−66 MB + −34 MB** | 各轮探测目录（2.5M / 18M / 16M / 11M / 8.7M / 84K / 564K / 9.9M）。`work/` 整个目录因此清空并删除 |
| **保留 → `logs/evidence/`** | 1.1 MB / 216 文件 | 关键证据：`getter-table.json`（`Object.getOwnPropertyNames` 差集全表）+ `.js`、`stats-10000-final.json`、`consistency-10env.json`、`f3-final-creep.json`、`creep.json`、六环境 canvas `cv-*.json`、`stack8-*.json`、`sanny*.json`、`hf-css-*.json`；**探针源码** `probes/{main,tap,net,hdr,hdrsrv,fs,fs2,http}.go` + `probes/real3-js`、`probes/real3-www`、`probes/real3srv`、`probes/realworld2-js`、`probes/{fc,stackp0}` |
| 删孤儿进程 | — | 9 个 `Xvfb :97/:99/:100…/:105`（12-04 21:41 起，各轮验收遗留）、1 个 `whorl serve --port 8771`（12-05 起的 f3 会话）、2 个孤儿 chrome（`--user-data-dir=/tmp/cdp-profile-1`、`/tmp/chrome-audit`）、1 个 `busybox httpd :18911`（work/fc/www 静态站） |

清理后 `du -sh` = **1.5G**（`du -sb` 1,512,261,921 B），`find . -type f | wc -l` = **11,300**。

### 6.1 早期轮次：测试数据目录（整目录删除，−3.42 GiB）

| 目录 | 大小 | 是什么 |
|---|---|---|
| `data-fix` | 900 MB | 修复轮实验 home |
| `data-acc2` | 757 MB | 第二轮验收 home |
| `data-audit2` | 749 MB | 审计轮 home |
| `data-audit3` | 743 MB | 审计轮 home |
| `data-accept` | 49 MB | 第一轮验收 home |
| `data-acc3` | 40 MB | 第三轮验收 home |
| `data-acc4` | 40 MB | 第四轮验收 home |
| `data-r4` | 22 MB | 第四轮重挂实验 |
| `data-audit` | 21 MB | 审计轮 home |
| `data-accept2` | 8.5 MB | 第二轮验收 home |
| `data-acc4-fb2` | 7.3 MB | 兜底路径对照（无扩展） |
| `data-acc4-fb` | 3.2 MB | 兜底路径对照 |
| `data-acc2-start` | 2.7 MB | start.sh 冒烟 |
| `data-tz` | 2.6 MB | 时区实验 |
| `data-accept-e2e` | 2.6 MB | e2e home |
| `data-ui-smoke` | 2.4 MB | UI 冒烟 |
| `data-e2e` | 88 KB | e2e home |
| `data-acc3-e2e` | 76 KB | e2e home |
| `data-r4-reattach` | 60 KB | 重挂实验 |
| `data-desktop-e2e` | 20 KB | 桌面 e2e |
| `data-acc2-k4` / `data-acc2-empty` / `data-acc3-start3` | 各 12 KB | 空目录占位 |

**为什么能删**：全部是各轮验收/修复用的独立 home（`--home` 指过去的），报告里已注明「数据隔离」，产品不引用。
删前逐个确认：无进程 cwd 落在其中、无打开 fd、`pgrep` 无 `whorl|ungoogled-chromium|electron`。
所有脚本（`app/scripts/e2e.sh:86`、`app/scripts/ui-real.mjs:87`、`app/desktop/tools/e2e-real.js:92`）都会自己 `mkdir -p`，删掉不影响重跑。

### 6.2 早期轮次：logs（108 MB → 1.7 MB，−106 MB）

| 删了什么 | 大小 | 为什么 |
|---|---|---|
| `logs/accept-tools/{att,cdpprobe,inj2,injtest,probesrv}/*` 的编译产物 | 48 MB | 5 个探针的**可执行文件**（各 8–10 MB），`main.go` 源码全保留，`go build` 一条命令重出 |
| `logs/r4/whorl` | 13 MB | 与 `app/core/bin/whorl` **逐字节相同**（md5 `325c6912`） |
| `logs/acc2-bin/whorl` | 13 MB | 第二轮临编产物，报告已注明「差异只在构建时间」 |
| `logs/acc3-bin/whorl` | 13 MB | 第三轮临编产物，报告已注明「与 core/bin 逐字节一致」 |
| `logs/r4/tools/{chrome.bin,mkchrome.bin,portown.bin,srv/srv}` | 17 MB | 假内核/端口占位夹具的**编译产物**，`.go` 源码都在 |
| `logs/electron-profile/` | 2.2 MB | Electron 运行时缓存（`Cache` / `Code Cache` / `Crashpad`），启动会自动重建 |
| `logs/bak-fixui-delete/` | 136 KB | 修 P1-1 前的 `server.go` / `server_test.go` / `windows.js` 备份，改动已进主干并被 4 轮验收覆盖 |
| `logs/assets.html` | 21 KB | GitHub 页面排版垃圾（抓取残留，无内容） |
| `logs/e2e-serve.log` | 4 KB | 临时静态服务日志 |
| `logs/pw-install.log` / `npm-electron.log` / `electron-install.log` / `fp-flag.err` / `fp-chromium-dl.log` | 12 KB | 安装期日志 → 压成 [`logs/install-history.md`](logs/install-history.md)（33 行，含版本/落点/复现命令） |
| `logs/accept-key.txt` | 42 B | **明文 API key**，已删；同时把 9 个日志里出现的明文 key 全部替换成 `whorl_REDACTED` |

**保留**：`logs/acc*/`（acc2-p01、acc2-p02、acc3、acc3-e2e、acc4、r4）、`logs/accept-*.log`、`logs/fixui-*.log`、各轮 `.md` 报告、`logs/shots/`、`serve.log`、`web.log`、`xvfb.log`、`electron.log` —— 都是 4 份验收报告正文点名的证据。

### 6.3 早期轮次：probe / nodeenv（−0）

| 判断 | 依据 | 结论 |
|---|---|---|
| `probe/npm/node_modules`（290 MB） | `ls -la app/desktop/node_modules/electron` → `-> ../../../probe/npm/node_modules/electron`（**软链**） | **不能删**。`app/desktop/package.json:21` 也是 `"electron": "file:../../probe/npm/node_modules/electron"` |
| `probe/pw/` | 空目录（0 文件） | 删（`rmdir`） |
| `probe/fp/probe.html` | 783 B，`artifacts/ENV.md:310` 点名的早期探针页 | 保留（成本为零） |
| `probe/go/` | 2.3 MB，含 `probe-bin`，`artifacts/ENV.md:217-224` 的 Go 工具链证据 | 保留 |
| `nodeenv/node_modules/playwright-core`（14 MB） | `app/scripts/ui-real.mjs:34` 与 `app/probe4/tool/js/pw-newpage.mjs:3` 硬编码绝对路径 import | **不能删** |
| `nodeenv/node_modules_backup/` | 空目录 | 删（`rmdir`） |

### 6.4 早期轮次：artifacts（657 MB → 319 MB，−338 MB）

| 处理 | 大小 | 说明 |
|---|---|---|
| 删 `artifacts/unpacked/app/`（Electron 40.8.3 Windows 运行时） | −338 MB | `Whorl.exe` 205 MB + `resources/` 85 MB + `icudtl.dat` 11 MB + DLL/pak 若干。**是 Windows PE，本机无法执行**，删掉不影响任何流程 |
| 留 `artifacts/unpacked/asar/` | 106 MB | `app.asar` 解包结果（bytenode 字节码 + 业务 JS），逆向核心证据 |
| 留 `artifacts/unpacked/$PLUGINSDIR/app-64.7z` | 87 MB | electron-builder 载荷原始压缩包，重新解包的入口 |
| 新增 `artifacts/unpacked/TREE-removed.txt` | 752 KB / 8,723 条 | 删前生成的完整文件树（`类型 大小 路径`），删了什么一目了然 |
| 新增 [`artifacts/README.md`](artifacts/README.md) | 46 行 | 逐目录「是什么 / 能不能删」+ 重新解包命令 + 「原始 Electron 运行时二进制已清理」声明 |
| 删 `artifacts/raw/` 中 4 个与 `evidence/` 完全重复的文件 | ~1.2 MB | `camoufox_{npm,pypi}.json` / `camoufox_README.md` / `browserforge_pypi.json`，md5 相同 |
| 留 `artifacts/work/` | 96 MB | `Whorl-Setup-0.1.0.exe`（87 MB，一切复现的起点）+ `asar-tool/` 解包工具（8.6 MB） |
| 留 `artifacts/raw/` | 15 MB | 调研期抓的网页/包原件 |
| 留 `artifacts/evidence/` | 11 MB | 文件树/asar 清单（8,569 条）/flag 矩阵/符号表 |

### 6.5 早期轮次：app/（65 MB → 49 MB）

| 处理 | 说明 |
|---|---|
| `app/shots-accept/` + `app/shots-acc2/` + `app/shots-small/` → **`app/shots-final/`** | 保留 6 张终版：`1440-{windows,settings}.png`、`390-{windows,settings}.png`（第一轮 F18 证据）、`nav-{wide,collapsed}.png`（第二轮 P1-2 折叠证据）。删掉 18 张 22:20 的中间 JPG 与重复 PNG。`ACCEPTANCE.md` / `ACCEPTANCE-2.md` 里的路径已同步改到 `shots-final` |
| 删 `app/desktop/.e2e-real-userdata/` | 2.2 MB Electron 临时 userData（`Cache` / `Code Cache` / `Crashpad`），`tools/e2e-real.js:119` 每次跑会重建 |
| `app/probe3/`、`app/probe4/` | **保留**（可复现验收）。已确认无临时 Chromium profile / `Singleton*` / `Cache` |
| `app/bin/whorl` 13 MB 旧构建 | 换成软链 → `../core/bin/whorl`（`app/scripts/fixui-p1-1-e2e.sh:7` 仍可用） |

### 6.6 早期轮次：清理前的安全检查

- `pgrep -af 'whorl|ungoogled-chromium|electron|http.server'` → 无匹配进程
- `ss -tlnp | grep -E '5280|9300|8099|8899|8898'` → 只有无关的 `18099`
- 遍历 `/proc/*/cwd` 与 `/proc/*/fd` → 无进程落在任何 `data-*` 目录
- `sysguard check` → load1 2.58 / 8 核（32%），内存 32%，判定「闲」；全程 `nice -n 15`

---

## 七、目录大小总览

```
1.6G  <repo-root>          （2026-12-06 08:3x du -sb = 1,577,994,150 B ≈ 1.47 GiB；文件 11,611）
├── 733M  vendor/                    内核 477MB + 配套资源
├── 348M  artifacts/                 逆向证据（unpacked / work / raw / evidence / tzctl）
├── 293M  probe/                     Electron 二进制 276M（desktop 软链依赖，不能删）
├── 128M  app/                       core 47M / shots-real 34M / shots-real2 13M / desktop 11M / probe3 11M / probe4 11M / ui 2.5M
│         ├── 47M  app/core          34,198 行实现 + 21,945 行测试（170 个 .go：89 实现 / 81 测试 / 537 个 func Test）
│         ├── 11M  app/desktop       6,340 行 JS（src 4,358 + tools 1,688 + control 294）
│         ├── 11M  app/probe3        探针 + 测试页
│         ├── 11M  app/probe4        探针 + 测试页
│         ├── 2.5M app/ui            23 个 .js / 11,215 行 + 截图（2026-12-06 复核）
│         ├── 712K app/shots-final   6 张终版截图
│         └── 416K app/evidence      第十四轮从 work/ 归档的 23 个被文档引用的证据文件
├──  23M  logs/                      1,2xx 个文件（含 logs/evidence/ 探针源码）
├──  14M  nodeenv/                   playwright-core 14M（ui-real.mjs 硬依赖）
├── 2.4M  profiles/                  prof-0001 原理验证 profile
├──  88K  data/                      key + 空库 + backup-20261205 (56K)
└── 186K README.md + DELIVERY.md + start.sh + START-HERE.md + stop.sh + go.mod/go.sum
```

详细分布（`du -sh * | sort -h`，2026-12-06 08:3x 实测）：

| 大小 | 路径 |
|---|---|
| 733M | `vendor/` |
| 348M | `artifacts/` |
| 293M | `probe/` |
| 128M | `app/` |
| 23M | `logs/`（含 `evidence/` 探针源码） |
| 14M | `nodeenv/` |
| 2.4M | `profiles/` |
| 88K | `data/` |
| 95K | `README.md`（97,133 B） |
| 65K | `DELIVERY.md`（66,374 B） |
| 8K | `START-HERE.md` |
| 16K | `start.sh` |
| 8K | `stop.sh` |
| 4K | `go.mod` / `go.sum` |

**第十四轮清理**：删 `work/`（35 MB，整目录）、`data-fin2`（2.9 MB）、`data-b`（31 MB）、`data-red`（29 MB），
合计 **≈98 MB**；其中 23 个被文档引用的证据文件先归档到 `app/evidence/`（416 KB）再删。测试残留的
`/tmp/Test*` / `/tmp/whorlc-test-*` 同步清掉，`pgrep` 复查本项目进程 **0**。

## 附：验收复现（清理后实跑）

```bash
cd <repo-root>

bash -n start.sh && bash -n stop.sh     # 语法：通过
./start.sh --web                        # 起 Go API :52800 + 静态站 :8099
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:52800/health    # → 200
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8099/index.html # → 200
./stop.sh                               # → 干净，无残留 whorl / electron / 内核 chrome

WHORL_HOME=<repo-root>/data app/core/bin/whorl check
# → 内核 OK / 数据目录 OK / store 内容 windows=0 / 结果: 0 项失败

cd app/core && go build ./... && go test ./... -count=1
# 2026-12-07 第二十二轮（`fix-check` 合流）实跑：**15 包全 ok / 0 FAIL / 676 RUN / 671 PASS / 5 SKIP**
#   `=== RUN` 676 次（562 顶层 + 114 子）/ 562 个 Test 函数 / 174 个 .go（91 实现 + 83 测试）—— 2026-12-07 第二十二轮复核
#   -race -count=1 → 15 包全绿、0 处 DATA RACE（2026-12-07 第二十二轮实跑；load1≈12，未跳过）
# 规模：实现 35,356 行 + 测试 22,885 行 = 58,241
# 交付的 app/core/bin/whorl（2026-12-07 第二十二轮构建）：
#   15,381,920 B / md5 a62a558e88307b35f83266b89ee54266（以本文件为准，与源码同步；2026-12-07 第二十二轮）
#   落后于源码树：`find app/core -name '*.go' -newer app/core/bin/whorl` = 0
#   可重建：再构建到另一路径后 `cmp` → IDENTICAL（同 md5、同大小）
# 重建命令：cd app/core && go build -trimpath -o bin/whorl ./cmd/whorl

`/health` 实测响应：

```json
{"groups":0,"kernel":"<repo-root>/vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome","ok":true,"proxies":0,"running":0,"service":"whorl","time":"2026-12-05T04:29:44+08:00","version":"0.1.0","windows":0}
```

## 附：清理带来的已知影响

1. **`logs/acc2-bin/` / `logs/acc3-bin/` / `logs/r4/whorl` 已删** —— 三份 13 MB 的 `whorl` 编译产物与 `app/core/bin/whorl` 逐字节或仅构建时间不同。两份验收报告的原句已在对应位置加了清理批注。
2. **`artifacts/unpacked/app/` 已删** —— 原文件树在 `artifacts/unpacked/TREE-removed.txt`，重解包路径见 `artifacts/README.md`。
3. **`data/` 现在是空库** —— 6 个测试环境（`测试 1/2/3`、`验收 1/2/3`）已清掉，`main-store.key` 保留，所以 `main-store.json` 可以在同 key 下重新生成。清理前的三份加密态文件在 `data/backup-20261205/`。
4. **API key 变了** —— 删掉明文 `logs/accept-key.txt` 后，`start.sh` 每次从 `whorl apikey` 现取；旧 key 已作废（库被重置，key 记录在 store 的 settings 里）。
