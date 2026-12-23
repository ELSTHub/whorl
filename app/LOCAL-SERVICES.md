# 本地服务：把「依赖云端」的 6 项做成本地等价物

> 原版 `Whorl-Setup-0.1.0.exe` 有 6 项功能依赖 `api.whorl.invalid`（团队协作、成员角色、套餐额度、内置 AI Agent、更新检查、IMAP 收信）。
> 单机版没有云端，但**这些能力本身大多不需要云端**。本文逐项说明本机是怎么做的、边界在哪、以及怎么验证。

## 0. 总览

| 原版能力 | 原版实现 | 本机等价物 | 真跑通？ |
|---|---|---|---|
| #31 团队协作 | 云端 `TeamID` + 成员表 | **工作空间**：`Window/Proxy/Group.workspaceId`，按 `X-Workspace` 头过滤 | ✅ 实测隔离 |
| #32 成员与角色 | 云端成员域 | **本地成员表 + `X-Role` 头权限矩阵**（owner/admin/operator/viewer） | ✅ 403/201 实测 |
| #33 套餐与额度 | 云端套餐 | **本地 `Quota`**（maxWindows/maxProxies），超限 403 `quota_exceeded` | ✅ 实测 |
| #25 更新检查 | 拉 `api.whorl.invalid` | **扫本机**：`<home>/kernel/` 实装版本 + 本地清单 JSON + 编译期版本常量 | ✅ 放清单即报新版本 |
| #36 内置 AI Agent | 接大模型 | **MCP 风格结构化接口**：`GET /agent/schema`（8 动作 JSON Schema）+ `POST /agent/execute` | ✅ 真启动内核 + 真截图 |
| #41 邮件服务 | IMAP 收信读验证码 | **手写 IMAP 客户端**（LOGIN/SELECT/FETCH/LOGOUT，标准库）+ 本地 mock IMAP 服务器 | ✅ mock 起 → 拉 3 封 → 提码 |
| #38 临时邮箱 | 第三方付费 | **不做**（见 §6） | — |
| #39 接码平台 | 第三方付费 | **不做**（见 §6） | — |
| #40 代理商店 | 第三方付费 | **不做**（见 §6） | — |

## 1. 工作空间（#31 的本地等价物）

```go
type Workspace struct { ID, Name, Owner string; CreatedAt int64 }
type Member    struct { ID, WorkspaceID, Name, Role string; CreatedAt int64 }
type Quota     struct { WorkspaceID string; MaxWindows, MaxProxies, UsedWindows, UsedProxies int }
```

- `Window` / `Proxy` / `Group` 都加了 `workspaceId`（空串按 `default` 处理，**老库不需要迁移**）。
- 当前工作空间由 `X-Workspace` 头或 `?workspace=` 查询参数给出，缺省 `default`。
- **所有**列表查询（窗口/代理/分组/健康统计/装饰器里的 group 计数）都按它过滤 —— 过滤落在 `store` 层（`FilterWindows/FilterProxies/FilterGroups`），不在每个 handler 里各写一遍。
- 跨工作空间按 id 访问返回 **404 而不是 403**：403 等于确认"这个 id 存在"，会泄露别的空间有哪些环境。
- 删除工作空间时，其中的环境/代理/分组**迁回 `default`**，不删数据。

**额度**：`POST /windows`（含批量）与 `POST /proxies` 在**同一把写锁内**判额度，超了回：

```json
HTTP 403
{"error":{"code":"quota_exceeded","message":"该团队窗口额度已满，请切换团队或变更套餐"},
 "quota":{"maxWindows":2,"usedWindows":2,...}}
```

文案照抄原版。批量创建要么全成、要么一条都不写（不会留下"建了一半"的残局）。

## 2. 角色矩阵（#32 的本地等价物）

单机没有真正的多用户登录，用 `X-Role` 头模拟：

| 角色 | 能做 | 不能做 |
|---|---|---|
| `owner` | 全部 | — |
| `admin` | 成员、额度、设置、环境/代理/分组 | **删除工作空间** |
| `operator` | 增删改环境/代理/分组、执行 Agent 动作 | 改设置、成员、额度 |
| `viewer` | 只读 | 一切写操作 |

两层拦截：middleware 先按方法+路径粗拦（viewer 的写请求直接 403），handler 里再用 `s.gate(w,r,perm)` 判业务权限。**服务端才是权威** —— 前端隐藏按钮只是 UX，curl 直接打 API 一样会被挡。

`GET /workspaces/current` 返回当前角色与权限点列表，UI 据此禁用按钮。

## 3. 更新检查（#25 的本地等价物）

`GET /updates` 返回三项，每项都带 `source` 与 `notes` 说明"这个结论哪来的"：

| 组件 | current | available 的来源 |
|---|---|---|
| `client` | 编译期版本常量（`server.SetAppVersion` 由 `main` 注入） | `<home>/client-versions.json` 里比 current 高的最高版本 |
| `kernel` | `chrome --version`（失败退回 store 里的 coreVersion） | 扫 `<home>/kernel/*/chrome` 真实存在的目录，取比 current 高的最高版本 |
| `extension` | 注入扩展 manifest 的 version（读 `launcher.InjectExtVersion`） | `<home>/extension-versions.json` |

三条硬规则（上一轮"假进度条"的教训）：

1. `available` 只来自**真实存在**的清单条目/磁盘目录，没有就是空串；
2. `downloaded` 只在文件真落盘时为 true；
3. `notes` 写清扫描路径与判断依据。

**实测**（本机）：空库时三项 `available: ""`；放入 `client-versions.json` 写 `0.2.0` + 建 `kernel/ungoogled-chromium-152.0.8100.20-.../chrome` 之后，立刻报 `available: "0.2.0"` / `"152.0.8100.20"`、`updatable: 2`。

UI 的「版本更新」页不画任何百分比进度条，「检查更新」按钮真调 API。

## 4. Agent 接口（#36 的本地等价物）

**本机不内置模型**，这一点在 `GET /agent/schema` 的 `model.builtin=false` 与页面第一句都写明了。
做的是把原版"模型能调的那批工具"直接以 JSON Schema 暴露出去，供外部 LLM / 脚本 function calling：

```
GET  /agent/schema   → 8 个动作的 input_schema（同时给扁平 tools 视图，OpenAI/Anthropic 兼容）
POST /agent/execute  → {"action":"open_window","params":{"windowId":"win_x"}}
```

8 个动作：`list_windows` / `create_window` / `open_window` / `close_window` / `get_fingerprint` / `run_script` / `fill_account` / `screenshot`。

- 全部动作受 `X-Workspace` / `X-Role` 约束（与 UI 同一条权限线）；
- 每个动作**真执行**：`open_window` 真起内核（返回 pid/port/injectionMode），`screenshot` 真走 CDP `Page.captureScreenshot` 落盘；
- 业务失败用 `200 + ok:false + error`，只有参数校验错才 4xx —— 外部 Agent 要能区分"调用成功但业务失败"和"HTTP 都没通"。

## 5. 邮件服务（#41 的本地等价物）

`internal/mail` 是一个**真** IMAP 客户端（零第三方依赖，标准库 `net/mail` + `mime/multipart` + `crypto/tls`）：

- 实现 `CAPABILITY / LOGIN / SELECT / FETCH (RFC822) / LOGOUT`；
- 自己处理 IMAP 的 `{N}\r\n<bytes>` 字面量与响应分段；
- 正文解析优先 `text/plain`，退回 HTML 去标签；MIME 单词编码（`=?UTF-8?B?...?=`）与 base64/QP 都走标准库。

配套 `internal/mail.MockServer`（同包，也在 `cmd/mailmock` 里包了一层命令）：真实走 TCP、真实收发命令，只是把服务器端换成 mock。它**不假装成功** —— `STORE/SEARCH/IDLE` 明确回 `BAD`。

```bash
./bin/mailmock -port 11443 -count 3          # 起 mock（不是真实服务器）；不带 -port 默认 1143
./bin/mailmock -h                            # -port 1143 / -user inbox@test.local / -pass pw-123 / -count 3
# 然后 POST /mail/config {host:127.0.0.1, port:11443, tls:false, mailbox:"INBOX", username:"inbox@test.local", password:"pw-123"}
curl -X POST api/mail/extract-code            # → {"found":true,"code":"400002",...}
```

**实测**：mock 起 → 配置 → `GET /mail/inbox?limit=3` 拉到 3 封（主题 MIME 解码正确）→ 默认提取取最新一封 `400002`，主题过滤取到第 1 封 `400000`，自定义正则同样成功。密码在 store 里加密，`GET /mail/config` 只回 `hasPassword`。

**如实说明**：本机没有真实 IMAP 服务器，所有实测都跑在 mock 上；连接真实 Gmail/QQ/Dovecot 的路径是同一份代码、同一条命令序列，但没有公网账号可测（见 §7）。

## 6. 没做的三项（#38 / #39 / #40）

临时邮箱、接码平台、代理商店都要第三方付费账号，本机版不做。**不影响单机使用**：

- 邮箱：用 §5 的 IMAP 收自己的真实邮箱代替临时邮箱；
- 验证码：同上，从自己的邮箱里读；
- 代理：`POST /proxies/import` 手填或粘贴，代理中心照常检测连通性。

`GET /health` / UI 都不会显示这三个入口，不存在"点了没反应"的空壳。

## 7. 已知边界（如实）

| 项 | 状态 |
|---|---|
| 真实 IMAP 服务器 | 未实测（无公网邮箱账号）。协议实现完整，mock 覆盖同一条链路 |
| IMAP 非 UTF-8 字符集（GBK/Shift_JIS） | 原样输出，不解码（没引 `x/text`，遵守零新依赖） |
| IMAP 多文件夹 | 只支持配置里那一个（默认 INBOX） |
| 更新检查的"客户端更新" | 只做**检测**，不做实际替换二进制（替换正在运行的进程没有安全做法） |
| 内核更新 | 只报"已装更高版本"，跨版本切换仍需重启进程 |
| 角色 | 单机没有登录，"成员"只是演示矩阵用的表，`X-Role` 头谁都能设 |

## 8. 验证命令

```bash
cd app/core
go test ./... -count=1                                   # 全绿
go test ./internal/server -run 'Workspace|Quota|Role|Updates|Agent|Mail' -v
go test ./internal/mail -v                               # IMAP 客户端 + mock

# 起服务实测
./bin/whorl serve --port 52810 --home data-ws --ui ../ui
K=$(./bin/whorl apikey --home data-ws)

# 工作空间与额度
curl -s -X POST api/workspaces -H "Authorization: Bearer $K" -d '{"name":"团队B"}'
curl -s -X PUT  api/workspaces/default/quota -H "Authorization: Bearer $K" -d '{"maxWindows":2}'
curl -s -X POST api/windows -H "Authorization: Bearer $K" -H 'X-Role: viewer' -d '{"name":"x"}'   # 403

# 更新 / Agent / 邮件
curl -s api/updates -H "Authorization: Bearer $K"
curl -s api/agent/schema -H "Authorization: Bearer $K"
curl -s -X POST api/agent/execute -H "Authorization: Bearer $K" -d '{"action":"list_windows"}'
./bin/mailmock -port 11443 -count 3 &   # 另开一个终端
```

## 9. API 一览（新增 22 个端点，总路由 94 条）

```
GET/POST            /workspaces
GET                 /workspaces/current
GET/PUT/DELETE      /workspaces/{id}
GET/POST            /workspaces/{id}/members
PUT/DELETE          /workspaces/{id}/members/{mid}
GET/PUT             /workspaces/{id}/quota
GET/POST            /updates  /updates/check
GET                 /agent/schema
POST                /agent/execute
GET/POST/DELETE     /mail/config
GET                 /mail/inbox
POST                /mail/extract-code  /mail/test
```

> 计数口径：22 个「方法 + 路径」条目（折叠写法下同一行可含多个方法），对应 94 条路由里的 24 个注册项（`POST /updates/check` 与 `GET /updates` 共用一个 handler，`PUT|DELETE /workspaces/{id}/members/{mid}` 各算一条）。以 `grep -c "m.HandleFunc" app/core/internal/server/server.go` = **94** 为准。

## 10. 本机依赖服务清单（跑起来需要哪些本地东西）

> 这一节回答的是另一个问题：**这台机器上到底有哪些进程/目录是「本地依赖」**。上面 §1–§9 讲的是「云端功能怎么本地化」，本节讲「本地化之后依赖哪些真实存在的本机部件」。
> 每项都标了「谁起 / 端口 / 怎么确认它还活着」。凡是本机不存在的（真实 IMAP 服务器、公网代理、云手机号）都不列。

| # | 部件 | 地址 / 路径 | 谁起 | 怎么确认 |
|---|---|---|---|---|
| 1 | **HTTP API**（Go 单二进制） | `127.0.0.1:52800`（占用顺延 +20） | `whorl serve` / 桌面壳 `backend.js` / `./start.sh` | `curl -s 127.0.0.1:52800/health` → `{"ok":true,…}`；`/health` 免鉴权，其余要 `Authorization: Bearer whorl_…` |
| 2 | **静态站**（`--web` 模式） | `127.0.0.1:8099`，根目录 `app/ui` | `busybox httpd -f -p 127.0.0.1:8099 -h app/ui` | `curl -o /dev/null -w '%{http_code}' 127.0.0.1:8099/index.html` → `200`；`busybox` 不在就起不来（`start.sh` 会 `die`） |
| 3 | **mock IMAP 服务器** | `127.0.0.1:1143`（`-port` 可改；本轮验收用 11443） | `app/core/bin/mailmock -port … -user … -pass … -count 3`（源码 `cmd/mailmock`，底层 `internal/mail.MockServer`） | `nc -z 127.0.0.1 1143`；或 `POST /mail/test` → `{ok:true, messages:3}`。**只用于手验，不是真实收信** |
| 4 | **relay 本地转发器** | `127.0.0.1:0`（内核分配，随机高位端口） | 进程内起：`netroute.Registry.Ensure()` → `relay.Start()`（`internal/relay`），`PUT /network` 切到 relay 且绑了代理时触发 | `GET /network` 回 `source:"relay-local"` + `relayHost`；`GET /windows/{id}/args` 里 `--proxy-server=socks5://127.0.0.1:<port>`；进程退出即回收（`Registry` 按 relay+target 复用，不泄漏） |
| 5 | **Xvfb / X display** | `:90`–`:129`（`start.sh` 自起，找空号）；壳自管时 `:101`–`:145`（`env-control.js` 的 `ensureDisplay` / `ensureDisplayForScreen`） | `start.sh` 无 `DISPLAY` 时 `setsid Xvfb :N -screen 0 1600x1000x24 -nolisten tcp`；桌面壳每个有头环境一块**几何正确**的独立 Xvfb | `ls /tmp/.X11-unix/`；`xdpyinfo -display :N` 能回几何；`stop.sh` 后应无残留 `Xvfb` |
| 6 | **内核 vendor 目录** | `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome`（477 MB，整目录 733 MB） | 随仓库交付，不下载 | `vendor/.../chrome --version` → `Chromium 150.0.7871.186`；`launcher.ResolveKernel()` 按目录名 `sort -V` 取最高版本；`<home>/kernel/*/chrome` 可覆盖它（更新检查就扫这里） |
| 7 | **数据目录布局**（`--home`，默认 `data/`） | `main-store.json` + `.key`（AES-256-GCM）/ `main-store.json.previous` / `runtime.json` / `profiles/<win_id>/` / `logs/<win_id>.log` / `extensions/<ext_id>/` / `archives/<id>-<时间>.tar.gz` / `agent-shots/<win_id>/*.png` / `client-versions.json` / `extension-versions.json` / `kernel/<版本>/chrome` | `whorl serve` / CLI 首次写入时建 | `WHORL_HOME=<home> whorl check` → 逐项 `[ OK ] home / 可写 profiles / 可写 logs / main-store.json / main-store.key / store 内容 windows=N` + 末行 `结果: 0 项失败`；`data/` 是交付时的干净库（`windows=0 proxies=0 groups=0 seq=10`） |
| 8 | **Electron 运行时**（桌面壳依赖） | `probe/npm/node_modules/electron`（293 MB），`app/desktop/node_modules/electron` 是指向它的软链 | 随仓库交付 | `ls -la app/desktop/node_modules/electron` 看软链；**删了桌面壳就起不来**，`--web` 模式不受影响 |
| 9 | **playwright-core**（前端×真后端联调） | `nodeenv/node_modules/playwright-core`（14 MB，1.65.2） | 随仓库交付 | `app/scripts/ui-real.mjs:34`、`app/probe4/tool/js/pw-newpage.mjs:3` 直接 import 这个绝对路径；`node app/scripts/ui-real.mjs` 能跑即通 |
| 10 | **pidfile / 运行日志** | `logs/`（`serve.log` / `web.log` / `xvfb.log` / `electron.log` + 各窗口日志） | `start.sh` 写、`stop.sh` 读 pidfile 收进程 | `cat logs/*.pid`；`stop.sh` 输出「干净 无残留」；`logs/` 里不应出现明文 key（`log-util.js` 脱敏） |

**这十项之外没有别的本地依赖**：无数据库（加密 JSON 文件即存储）、无消息队列、无反向代理、无 systemd 单元。Go 侧只有一个第三方包 —— `github.com/gorilla/websocket`（CDP 用），IMAP 与 SOCKS5 都是标准库手写，时区走内嵌 `internal/tzdata`（`app/core/go.mod` 只有这一条 require）。

**端口一览**（与本机实际监听一致）：

| 端口 | 用途 | 备注 |
|---|---|---|
| 52800 | Go API | 与 `README.md` §九「端口一览」同源 |
| 8099 | 静态站（`--web`） | 只在 `--web` 模式起 |
| 9222 | Electron 壳的 CDP | 工具链用，不是产品功能 |
| 9300+ | 每个内核实例的 CDP | `launcher` 找空口 |
| 随机高位 | relay 本地 SOCKS5 转发器 | `127.0.0.1:0` |
| 1143 | mock IMAP | 仅手验 |

覆盖清单：10 项
