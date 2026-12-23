# Whorl · 开源单机指纹浏览器环境管理器

**一句话**：一个开源（`AGPL-3.0-only`）、不依赖任何云服务的浏览器环境与指纹隔离工作台 —— Rust 写的本机 API（`app/core-rs`，Cargo workspace）负责「把环境配置翻译成内核启动参数」，Electron 壳 + 静态前端把它做成能点的桌面软件，指纹由本地 Chromium 150 内核 + 扩展注入两层落地。演进路线（日常主力 / 养号防关联 / AI Agent 与爬虫）与内核选型见 [`docs/ROADMAP.md`](docs/ROADMAP.md)，贡献与本地门禁见 [`CONTRIBUTING.md`](CONTRIBUTING.md)。

- 内核：`vendor/ungoogled-chromium-150.0.7871.186`（477 MB，运行时不下载，直接读本地目录）—— **本仓库不含内核**（第三方二进制 477MB，不进 git），克隆后按 [`SETUP.md`](SETUP.md) §二 自行放入 `vendor/` 并校验 sha256
- 服务：Rust 单二进制 `app/core-rs/target/release/whorl`（或打包后的 `resources/app/core/bin/whorl`），`127.0.0.1:52800`，Bearer 鉴权
- **默认口径（Rust）**：生产**零 CDP**（不分配环境调试端口）；`verify`、RPA、窗口排列、Agent 的 CDP 依赖动作需显式 `--debug-cdp`。零 CDP 窗口上，HTTP verify、RPA 运行（所选存活窗口全为零 CDP）、窗口排列（涉及存活窗口全为零 CDP）返回 `409 cdp_unavailable`，混合窗口则跳过零 CDP 窗口；Agent `execute` 的 CDP 依赖动作在 HTTP 200 信封内返回 `ok:false` 和同类错误。`whorl verify` CLI 自动以调试 CDP 起临时内核，属调试形态。环境窗口在 Linux 与 Windows 都**默认无头**；有头是会话级 opt-in（`WHORL_WINDOWS_HEADFUL=1`、`--headful-windows` 或 `open --headful`），Windows 有头会带 `cssLeak`（几何未知为 `"unknown"`）。
- 能做：建环境 → 设指纹（平台/UA/CPU/内存/语言/时区/屏幕/GPU/WebRTC）→ 绑代理 → 一键起实例 → 读回验证；扩展上传/商店安装并真加载、账号池填表、RPA 脚本、网络三模式（含 relay 本地转发器）、工作空间 + 角色 + 额度、IMAP 收信提码、Agent 8 动作、本机更新扫描；另有本机 OpenAPI 供外部 Agent 调用
- 不能做：多用户登录 / 计费 / 代理商店 / 接码 / 云端同步（这些在原版靠 `api.whorl.invalid`，单机版的等价物见 §三之二，仍缺的三项见 §七 #6）；内核层 native patch 仍未落地（目前仍是 JS 注入 + vendor 内核参数，见 §七 #32），第三方检测基线也仍有已知红项（见 §6.6、§七 #33–#34）
- 接口规模：**94 条路由**（GET 37 / POST 36 / PUT 12 / DELETE 9），`GET /openapi.json` 覆盖 **67 条 paths**（Rust 侧真源：`app/core-rs/crates/whorl-server/src/router.rs` 的 `IMPLEMENTED_ROUTES`，`cargo test -p whorl-server` 校验）
- **Windows 移植与缺口**：移植记录、已知缺口（有头屏幕几何伪装、排列/验收工具、installer）与「现有功能 vs 完整指纹浏览器」的差距评估见 [`WINDOWS-PORT.md`](WINDOWS-PORT.md)
- **OpenAPI 的请求体**：48 个 POST/PUT 全部带 `requestBody`，`components.schemas` 23 个对象；未登记的写操作兜底成 `JSONObject`。回归：`cargo test -p whorl-server --test golden openapi_has_request_bodies_on_every_write`。

---

## 一、30 秒上手

```bash
cd <仓库目录>
./start.sh                      # 无 DISPLAY 会自动带上 Xvfb；有桌面则直接开窗（首次自动 cargo build --release）
```

窗口起来后：

1. 左侧「窗口管理」→ 右上角 **+ 新建窗口**（填名字、选系统，其余留空自动自洽）
2. 列表里找到它 → 行尾 **▶ 打开** → 底部 toast 显示 `内核已启动 · pid … · CDP 端口 …`
3. 想确认指纹是真的：行尾 **⋯ → 验证指纹**，或终端 `./app/core-rs/target/release/whorl verify <序号>`

只想看网页版：

```bash
./start.sh --web     # 打印一个带 key 的 URL，打开就是真后端数据
```

停：

```bash
./stop.sh            # 清 Rust 服务 / 静态站 / Electron / 遗留内核
```

---

## 二、目录结构

```
<仓库目录>/
├── start.sh                   一键启动（--web / --desktop / --serve / --headful / --port）
├── stop.sh                    一键清理（pidfile 优先，pkill 兜底）
├── README.md                  本文件
├── app/
│   ├── core-rs/               Rust 后端（Cargo workspace，当前 19 个 crate；Go 参照实现已移除）
│   │   ├── target/release/whorl   已编译的 Rust 单二进制 — **git 忽略，`cargo build --release --bin whorl` 重建**
│   │   └── crates/
│   │       ├── whorl-cli/         CLI：serve/apikey/list/create/open/close/verify/detectprobe/…
│   │       ├── whorl-kernel/      args.rs —— 双层参数翻译（ArgsCore / ArgsCompat）
│   │       ├── whorl-fpgen/       种子 → 指纹派生（同 seed 完全可复现）
│   │       ├── whorl-inject/      JS 注入脚本生成（屏幕/GPU/WebRTC/Audio/Rects）
│   │       ├── whorl-launcher/    起内核进程 + 零 CDP 控制面 + verify 比对
│   │       ├── whorl-server/      HTTP API（默认仅监听 127.0.0.1）
│   │       ├── whorl-store/       AES-256-GCM 加密存储（main-store.json + .key）
│   │       ├── whorl-model/       Window / Proxy / Group / Account / Extension / Script / Workspace 模型
│   │       ├── whorl-extmgr/      扩展包管理（zip/crx 解包、路径穿越防护、Web Store 下载）
│   │       ├── whorl-rpa/         脚本执行器（CDP 驱动 navigate/eval/click/type/assert/screenshot）
│   │       ├── whorl-net/         netroute / relay / proxy：direct/system/relay、SOCKS5、代理检测
│   │       ├── whorl-mail/        真 IMAP 客户端 + mock 服务器（`whorl mailmock` 是命令壳）
│   │       ├── whorl-detectprobe/ 独立检测探针 + `sites` 第三方检测站套件
│   │       └── …                  其余 crate：cdp / consistency / extctl / proxybridge / proc / golden
│   ├── evidence/detectprobe/  第三方检测基线采集协议（不预置分数）
│   ├── ui/                    前端 · 22 个 .js / 10,363 行（原生 ES module，零构建）
│   │   ├── index.html         入口；`?mock=0` 走真后端，`?mock=1` 走 mock
│   │   ├── assets/api.js      数据层（真后端优先，8s 超时回落 mock）
│   │   ├── assets/normalize.js core 契约 → UI 形态的翻译
│   │   └── assets/views/      15 条路由（`app.js` 的 `ROUTES`）/ 15 个视图文件（窗口/代理/网络/扩展/账号/RPA/工作空间/邮件/Agent/更新…）
│   ├── desktop/               Electron 壳 · 21 个 .js / 6340 行（src 4358 + tools 1688 + control 294）
│   │   ├── src/backend.js     Rust 服务监管（拉起 / 健康检查 / 取 key / 重启一次）
│   │   ├── src/main.js        主进程、菜单、托盘、IPC
│   │   ├── src/sync.js        多窗口 CDP 同步
│   │   ├── tools/e2e-real.js  桌面壳 × 真后端 的端到端校验（11 条断言）
│   │   └── stub/              仅用于早期无后端时的启动测试，**正常不会选中**
│   ├── scripts/ui-real.mjs    前端 × 真后端 的浏览器校验
│   └── FEATURES.md            功能对照表（26 条指纹机制 / 42 条 UI / flag 生效性实测）
├── scripts/detectprobe-baseline.ps1  第三方检测站原始 JSON 采集脚本（只采显式 debug-CDP）
├── vendor/                    内核 733 MB（chromium 150 + chromedriver）— **git 忽略，需自取，见 SETUP.md**
├── artifacts/                 逆向与调研产物 319 MB（Electron 运行时二进制已清理）
│   ├── REPORT.md              原版逆向报告（42 UI / 26 指纹 / 18 flag）
│   ├── OPENSOURCE.md          开源底座实测记录
│   ├── ENV.md                 环境与依赖备忘
│   ├── unpacked/              bytenode 字节码解包结果
│   └── snippets/              关键代码片段与证据
├── data/                      默认数据目录（加密 store + profiles/）
├── logs/                      运行日志 + pidfile（start.sh 写）
└── nodeenv/ · probe/          测试依赖（playwright-core / electron 二进制）
```

---

## 三、架构

```
┌──────────────────────────────────────────────────────────────────┐
│  Electron 壳 (app/desktop)                                        │
│    main.js ── 单实例锁 / 菜单 / 托盘 / IPC (window.whorl)            │
│    backend.js ── 探活 → 拉起 → 取 key → 单次自愈重启              │
│    sync.js ── 多窗口同步（CDP Input 事件复制）                     │
└───────────────┬──────────────────────────────────────────────────┘
                │ loadFile(index.html, {query:{mock:'0', base, key}})
                ▼
┌──────────────────────────────────────────────────────────────────┐
│  前端 (app/ui)  原生 ES module                                    │
│    api.js ── 真后端优先 / mock 兜底；query 里的 base+key 落 localStorage │
│    normalize.js ── core 契约 ⇄ UI 形态（双向）                     │
└───────────────┬──────────────────────────────────────────────────┘
                │ HTTP + Bearer whorl_…
                ▼
┌──────────────────────────────────────────────────────────────────┐
│  Rust API (app/core-rs/crates/whorl-server) 127.0.0.1:52800       │
│    94 条路由 / openapi 67 paths · /health 免鉴权                   │
│    /windows /proxies /groups /kernel /export /network /extensions  │
│    /accounts /scripts /runs /workspaces /mail /agent /updates …    │
│    store: AES-256-GCM main-store.json + main-store.key            │
└───────────────┬──────────────────────────────────────────────────┘
                │ 参数翻译层（双层，见 §5）
                ▼
      ┌─────────────────────┐        ┌──────────────────────────┐
      │ kernel.ArgsCore     │        │ kernel.ArgsCompat        │
      │ 150 内核真实认的 flag │        │ 原版 flag 原名（兼容留档）│
      └──────────┬──────────┘        └──────────┬───────────────┘
                 └────────────┬──────────────────┘
                              ▼
┌──────────────────────────────────────────────────────────────────┐
│  内核进程  vendor/…150…/chrome --user-data-dir=… --fingerprint=…  │
│            默认 headless + 零 CDP；独立 profile；按需显式 opt-in   │
└───────────────┬──────────────────────────────────────────────────┘
                │ 生产零 CDP：扩展 document_start 注入 + 本机 extctl 控制面
                │ 显式 --debug-cdp：CDP Runtime.evaluate（兜底/读回/检测）
                ▼
┌──────────────────────────────────────────────────────────────────┐
│  JS 注入层 (app/core-rs/crates/whorl-inject)                       │
│    screen / DPR / GPU 串 / WebRTC IP / Audio / ClientRects / 字体  │
│    → 生产控制模式去掉页面可见标记；就绪由扩展 SW scripting 验证     │
└──────────────────────────────────────────────────────────────────┘
```

关系一句话：**壳管进程，前端管呈现，Rust 管翻译与调度，内核管执行，注入补内核不认的那部分。**

---

## 三之二、六个新增功能域（2026-12-05 独立验收实测）

> 数据全部引自 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md)（验收员 `full-accept`，未参与实现，独立数据目录 `data-all`），
> 每段末尾标了对应小节。端点名以 Rust 侧 `app/core-rs/crates/whorl-server/src/router.rs` 的 `IMPLEMENTED_ROUTES` 为准；本节旧文件行号与 Go 包名是 2026-12-05 验收快照的历史标注，只用于对照存档，不代表当前 Rust 行号。
> 这一节存在的理由：本轮代码（19:12–20:58）全部晚于文档定稿（18:32–18:42），旧版 README 对这 6 域是 0 覆盖。

### 3.2.1 扩展系统（上传 / 商店 / 绑定 / 真加载）

- **做什么**：把 zip 或 crx 解包进 `<home>/extensions/<ext_id>/`，或按 Chrome Web Store id 直连 `clients2.googleusercontent.com` 下载 crx；绑定到环境后与注入扩展**并列**进 `--load-extension` / `--disable-extensions-except`，页面 content script 真跑。Rust 对位 `app/core-rs/crates/whorl-extmgr/src/extmgr.rs`（`unpack` / `strip_crx` / `remove` / Web Store 下载）。
- **端点**（`server.go:386–393`）：`GET /extensions`、`POST /extensions/upload`（multipart）、`POST /extensions/webstore`、`GET|PUT|DELETE /extensions/{id}`、`POST /extensions/{id}/bind`、`POST /extensions/{id}/unbind`。
- **UI 入口**：侧栏「资源 → 扩展市场」（`#/extensions`，`app/ui/assets/views/extensions.js`），上传 / 商店安装 / 删除都在这一页。
- **实测**（ACCEPTANCE-ALL §C1–C4）：
  - 上传 → `POST /extensions/upload` 回 `{ok:true, filename:"accdemo.zip", files:2, sizeBytes:463, ext:{id:"ext_915c2dbbced8", name:"AccDemo Ext", version:"1.2.3", source:"upload"}}`；`GET /extensions` → `total:2`。
  - 绑定后 `/args` 与 `/proc/<pid>/cmdline` 都出现 `--load-extension=…/whorl-inject-ext,/…/extensions/ext_9a4d87250312`；页面读回 `document.documentElement.getAttribute('data-accdemo-ext') = "1.2.4"`（content script 真跑），且注入链没坏（`platform=Win32` / `langs=["de-DE","de"]` / `tz=Europe/Berlin`）。
  - 商店：`POST /extensions/webstore {"id":"fmkadmapgofadopljbjfkapdkoienihi"}` → HTTP 200，`name:"React Developer Tools" version:"8.0.0" files:61`，耗时 1.8s。
  - 安全性：zip 内 `../evil-outside.txt` → **400** `invalid_extension`「含路径穿越（..）」；`/tmp/abs-owned.txt` → **400**「是绝对路径」。
- **限制**：包体 ≤ `MAX_PACKAGE_BYTES` 60 MiB、解压后 ≤ `MAX_UNPACKED_BYTES` 100 MiB（zip bomb 防护，`whorl-extmgr/src/extmgr.rs`）；只支持解压目录形态的扩展，商店包要先解包；`pluginId` 字段只认**已解压**目录。扩展会在 `<profile>/Preferences` 留一条 unpacked 记录（见 §七 #23，Rust 现行清理已接入生命周期）。绑定/解绑两个端点现在都有入口：扩展页行内「链接」图标 → 绑定弹窗（`extOps.bind|unbind`）；`window-form` 的 `pluginId` 勾选是反方向的同一份数据。

### 3.2.2 账号池（建号 / 批量 / 绑定 / 填表）

- **做什么**：账号（用户名 + 密码 + 平台 + 备注）加密存在 store 的 `accounts`，按环境绑定；填表用 CDP 往运行中的页面真敲字，**不提交**（`submit` 由 Agent 的 `fill_account` 或 RPA 步骤决定）。批量导入逐条校验、坏的跳过并回明细；顶层 `platform` 可作整批默认值。
- **填表的目标页（2026-12-06 修）**：给了 `loginUrl` 就**先导航过去再填**，不管当前页看起来像不像表单 —— 旧实现靠 `document.querySelector('#password')` 判断"有没有表单"，而 Chrome New Tab 页里恰好有个 `<g id="password">` SVG 图标，于是永远误判为"已有表单"、跳过导航、直接 502。现在：
  - 判据是「命中的元素必须是可见的 `INPUT`/`TEXTAREA`」（`tagName` 检查 + `offsetParent` + 非按钮类 `type`）；
  - 流程改成「有 `loginUrl` → 先 `Page.navigate` → 等字段出现 → 填」；
  - 无 `loginUrl` 且当前页没有表单 → **422 `form_not_found`**（不是 502），message 里带当前 URL；
  - 选择器没命中时按字段语义兜底（`input[type=password]` / `input[autocomplete=current-password]` / `input[type=email]`），响应里的 `matched` 会写明实际命中的是哪个、是否 fallback；
  - UI 填表弹窗加了「登录页 URL（选填）」输入框，留空按平台默认。
- **端点**（`server.go:396–406`）：`GET|POST /accounts`、`POST /accounts/batch`、`POST /accounts/fill`（无 id 版，body 带 `accountId`）、`GET|PUT|DELETE /accounts/{id}`、`POST /accounts/{id}/bind`、`POST /accounts/{id}/unbind`、`POST /accounts/{id}/fill`、`GET /windows/{id}/accounts`。
- **UI 入口**：侧栏「资源 → 账号池」（`#/accounts`，`views/accounts.js`）；填表按钮在账号行内，走 `POST /accounts/{id}/fill`。
- **实测**（ACCEPTANCE-ALL §D1–D2）：
  - 建号 → `acc_c0e751`（`hasPassword:true`，**响应不回传明文密码**）；批量 4 条 → `imported:3, skipped:1, skippedDetail:[{index:2, reason:"username 为空"}]`；绑定 → `boundWindowIds:["win_5c4b66_0001"]`，`GET /windows/{id}/accounts` → `total:1`。
  - 填表到本地登录页：`POST /accounts/acc_c0e751/fill` → `{ok:true, filled:["username","password"], url:"http://127.0.0.1:18090/login.html"}`；**页面读回** `{"email":"acc-demo@example.com","password":"Sup3rSecret!","pwLen":12}` —— 这一条就是「账号不再只存不用」的直接证据。
- **限制**：`POST /accounts/batch` 现在**接受**顶层 `platform` 作为整批默认值（单条显式 `platform` 优先，非法值 400 而不是静默兜底成 `custom`）；`fill` 要求目标环境 `running`，否则回 `window_not_running`；失败时前端**不回落 mock**（`api.js` 的 `accountOps.fill` 有 `mockMode==='off'` 保护，与那 4 处假成功不同 —— 那 4 处见 §7.4 的 P0-2）。

### 3.2.3 RPA 脚本（3 步真跑 + 失败策略）

- **做什么**：脚本 = 有序步骤（`navigate` / `eval` / `click` / `type` / `assert` / `screenshot`），由 `app/core-rs/crates/whorl-rpa` 用 CDP 在指定环境里执行，日志按 `seq` 增量拉取，可取消。截图落 `<home>/rpa-shots/<run_id>/`（Rust 对位 `whorl-server/src/routes_scripts.rs` 的 `run_script`；Agent 的截图另在 `<home>/agent-shots/<win_id>/`）。**零 CDP 窗口**：所选存活窗口全为零 CDP 时 `POST /scripts/{id}/run` 返回 `409 cdp_unavailable`；混合窗口时零 CDP 窗口记入 `skipped`，其余正常入队。
- **端点**（`server.go:409–418`）：`GET|POST /scripts`、`GET|PUT|DELETE /scripts/{id}`、`POST /scripts/{id}/run`、`GET /runs`、`GET /runs/{id}`、`GET /runs/{id}/logs?after=N`、`POST /runs/{id}/cancel`。
- **UI 入口**：侧栏「自动化 → RPA 脚本」（`#/rpa`，`views/rpa.js`），脚本列表 + 运行 + 日志抽屉。
- **实测**（ACCEPTANCE-ALL §D3–D4）：`run_310829` → `status:"success"`，5 条日志齐全：`run 开始执行（3 步，stop）` / `navigate ok http://127.0.0.1:18090/login.html` / `assert ok true` / `eval ok "AccTest Login"` / `run 执行完成，共 3 步，耗时 474ms`；`/runs/{id}/logs?after=0` → `next:5, logsTotal:5`。失败语义：`stop` → `status:"failed"`、`error:"断言不成立（… 求值得到 false）"`、第 2 步**没跑**；`continue` → 第 1 步 `ok:false`、第 2 步照跑 `value:"after-fail"`。
- **限制**：`onError:continue` 时有步骤失败会给出 **`status:"partial"`**（`whorl-rpa/src/lib.rs` 的 `RUN_PARTIAL`，`exec.rs` 的 `N/M 步失败（策略 continue）`），不再是 `success` —— 这一条是第八轮 P2 指出后本轮修掉的，判成功仍要看 `status` 而不是只看有没有 `ok:false` 日志；脚本必须有步骤，否则 400 `invalid`「脚本没有步骤」；`POST /runs/{id}/cancel` 已有入口：运行行内的「取消」按钮（仅 `running`/`pending` 显示，带确认弹窗）。

### 3.2.4 网络三模式（direct / system / relay，relay 真两跳）

- **做什么**：`direct` 明确直连（绑了代理也不认）、`system` 用绑定的代理、`relay` 在本机 loopback 起一个 SOCKS5 转发器把「中转节点 → 目标代理」串起来。三个模式在**启动期**真消费（`app/core-rs/crates/whorl-net/src/netroute.rs`），不是只写进 store。
- **端点**（`server.go:382–383`）：`GET /network`、`PUT /network`。附带：`GET /windows/{id}/args` 能看到最终参数；`GET|POST /windows/{id}/risk-events`、`POST /windows/{id}/risk-check` 看出口国家变化。
- **UI 入口**：侧栏「资源 → 网络设置」（`#/network`，`views/network.js`）。
- **实测**（ACCEPTANCE-ALL §E1–E4）：
  - 参数：**direct** → `--no-proxy-server`；**system** → `--proxy-server=socks5://127.0.0.1:11081` + `--dns-over-https-mode=off` + `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1`（`source=bound-proxy`）；**relay** → `--proxy-server=socks5://127.0.0.1:38211`（`source=relay-local, relayHost=127.0.0.1:11080, target=socks5://127.0.0.1:11081`）。
  - **relay 真两跳**：`curl --socks5-hostname 127.0.0.1:38211 http://127.0.0.1:18080/relay-path` → **200** `{"ok":true,"path":"/relay-path",…}`；relay 端日志 `[socks5 #3] CONNECT 127.0.0.1:11081`，target 端日志 `[socks5 #1] CONNECT 127.0.0.1:18080` —— 两跳都真过。
  - 归属地：假 ip-api 轮换 CN→US，`risk-check` #2 → `{from:"CN", to:"US", warning:{type:"ip_country_changed", message:"出口国家变化：CN → US", notice:true}}`；`GET /windows/{id}/risk-events` → `count:1`；open 回包也带同结构 warning。
  - 排列：`POST /windows/arrange` 4 窗口 2×2 → `{ok:true, columns:2, rows:2, count:4}`，`readBack` 全部等于目标 bounds。
- **限制**：relay 节点地址来自内置目录 `whorl-model/src/relay.rs` 的 `relay_catalog()`（`sg-relay-01` / `hk-relay-02` / `us-relay-03`，统一 443 + socks5），**没有下发通道**，换节点得改代码；relay 的本地 listener 端口是随机 loopback（`127.0.0.1:0`），由 `whorl-net/src/netroute.rs` 的 `Registry` 按 `relay+target` 复用，进程退出才回收；`EXCLUDE 127.0.0.1` 让指向本地地址的请求绕过代理（见 §七 #18）。`risk-check` / `risk-events` 两个端点 **UI 没有入口**。

### 3.2.5 工作空间 + 角色 + 额度

- **做什么**：`Window` / `Proxy` / `Group` 都有 `workspaceId`（空串按 `default`），列表在 store 层按 `X-Workspace` 头或 `?workspace=` 过滤；`WHORL_ALLOW_ROLE_HEADER=1` 时 `X-Role` 头驱动 `owner/admin/operator/viewer` 权限矩阵（默认关闭，见下方「限制」）；每个空间有 `maxWindows` / `maxProxies` 额度，超限 403。
- **端点**（`server.go:422–433`）：`GET|POST /workspaces`、`GET /workspaces/current`、`GET|PUT|DELETE /workspaces/{id}`、`GET|POST /workspaces/{id}/members`、`PUT|DELETE /workspaces/{id}/members/{mid}`、`GET|PUT /workspaces/{id}/quota`。Rust 对位：`app/core-rs/crates/whorl-model/src/workspace.rs`（角色/权限常量）、`whorl-server/src/app.rs`（`gate` / `quota_exceeded`）及路由实现。
- **UI 入口**：侧栏「团队 → 工作空间」（`#/workspaces`，`views/workspaces.js`），左上是空间切换器（`#tb-ws`）、右上是角色切换（`#tb-who`）。
- **实测**（ACCEPTANCE-ALL §F1–F2）：
  - 隔离：default 见 `A-win`、B 见 `B-only`；**跨空间按 id → 404 而不是 403**（403 等于确认 id 存在）。
  - 额度：B `max=1` 再建 → **403** `{"code":"quota_exceeded","message":"该团队窗口额度已满，请切换团队或变更套餐","quota":{…}}`；批量建 2 条**一条都没写**（count 仍 1）。
  - 角色矩阵：viewer `POST /windows`→403「viewer 角色是只读的」、`GET /windows`→200；operator `PUT /settings`→403「没有 settings.write 权限」、`POST /windows`→**201**；admin `DELETE /workspaces/{id}`→403「没有 workspace.delete 权限」、`POST /workspaces`→**201**。
- **限制**：单机没有登录。`X-Role` 是**演示开关**，`X-Role: admin` 谁都能发 —— 所以它**默认关闭**（开关关着时这个头被忽略，请求按本机默认身份 owner 处理，`GET /workspaces/current` 会回 `roleHeaderEnabled:false`）。要演示权限矩阵必须显式打开：`WHORL_ALLOW_ROLE_HEADER=1 ./start.sh`，启动横幅会打印当前状态。**它是演示矩阵，不是鉴权**（§七 #6）；删空间把窗口迁回 `default` 时不做额度兜底，`usedWindows` 可能 > `maxWindows`（§7.4 的 P2 清单）；写操作要对应权限点，缺一个就 403：`workspace.write` / `workspace.delete` / `member.write` / `quota.write` / `window.write` / `proxy.write` / `group.write` / `settings.write` / `agent.execute`（`whorl-model/src/workspace.rs` 的 `permission` 模块，共 9 个），`GET /workspaces/current` 会把这 9 个里当前角色拥有的返给 UI。

### 3.2.6 邮件 + Agent + 更新

- **做什么**：
  - **邮件**：`app/core-rs/crates/whorl-mail` 是零依赖的真 IMAP 客户端（`CAPABILITY/LOGIN/SELECT/FETCH(RFC822)/LOGOUT`，自处理 `{N}\r\n` 字面量），从正文提验证码（内置规则 + `subject` 过滤 + 自定义 `regex`）。同 crate 的 mock IMAP 由 `whorl mailmock` 子命令启动，供本机手验。
  - **Agent**：`GET /agent/schema` 给 8 个动作的 JSON Schema（同时给 OpenAI 风格 `tools` 视图），`POST /agent/execute {action, params}` 统一执行；**本机不内置模型**（`model.builtin=false`），供外部 LLM / 脚本做 function calling。
  - **更新**：扫本机真实文件给三项结论（client 看 `<home>/client-versions.json`、kernel 扫 `<home>/kernel/*/chrome`、extension 读注入扩展 manifest），每项带 `source` 与 `notes`。
- **端点**（`server.go:436–450`）：`GET /updates`、`POST /updates/check`、`GET /agent/schema`、`POST /agent/execute`、`GET|POST|DELETE /mail/config`、`GET /mail/inbox`、`POST /mail/extract-code`、`POST /mail/test`。
- **UI 入口**：侧栏「自动化 → 邮件收信」（`#/mail`）、「接入 → Agent 接口」（`#/agent`）、「接入 → 版本更新」（`#/updates`），分别是 `views/mail.js` / `views/agent.js` / `views/updates.js`。
- **实测**（ACCEPTANCE-ALL §F3–F5）：
  - 邮件：`POST /mail/test`→`{ok:true, messages:3}`；`GET /mail/inbox?limit=3`→3 封，主题 MIME 解码正常 `【Demo】第 1/2/3 封验证码`；`extract-code {}` → **`400002`**（最新一封，`pattern:"builtin:验证码附近数字"`）；`{subject:"第 1 封"}`→`400000`；`{regex:"码是 (\\d{6})"}`→`400002 pattern:"custom"`；`GET /mail/config` **不回显密码**（只 `hasPassword:true`）。
  - 更新：空库三项 `available:""`；植入 `client-versions.json{versions:[{version:"0.2.0",downloaded:true}]}` + `kernel/<152…>/chrome` 后 → `updatable:2`，client `0.1.0→0.2.0`、kernel `150.0.7871.186→152.0.8100.20`、`source:local-manifest/kernel-dir`。
  - Agent：`actions=8`（`list_windows/create_window/open_window/close_window/get_fingerprint/run_script/fill_account/screenshot`）、`tools=8`；`list_windows`→`ok:true data.total:12`；`open_window`→`pid:3422548 port:9301 injectionMode:"extension"`；`screenshot`→`bytes:8667` 真落盘；`fill_account{submit:true}`→`filled:["username","password","submit"]`，页面 `__submitted=true` 且 `passwordLen:12`。
- **限制**：IMAP **只在 mock 上实测**（本机无公网邮箱账号，真实 Gmail/QQ 未验）；非 UTF-8 字符集（GBK/Shift_JIS）原样输出不解码；只支持配置里那一个文件夹；更新**只检测不替换**二进制，内核跨版本切换仍需重启（§七 #14）；`POST /updates/check` **UI 没有入口**（页面只调 `GET /updates`）。

---

## 三之三、原先 API-only 的 9 条端点：已补 7 条入口，2 条保留 API-only

> 来源：ACCEPTANCE-ALL §H3 —— 84 个「method+path」组合与 94 条路由求差为空（**UI 调后端没有 = 0 条**），反向差集是这 9 条。
> **第九轮（本轮）已把其中 7 条接进 UI**，剩下的 2 条有正当理由继续 API-only。复跑 `go test ./...` 与 `node app/scripts/p0-2-fakesuccess.mjs` 可验证相关视图无回归。

| 方法 + 路径 | 用途 | 现在的入口 |
|---|---|---|
| `PUT /groups/{id}` | 改分组名 | ✅ 窗口页工具栏「分组」按钮 → 管理弹窗（改名/删除）。`api.updateGroup` |
| `DELETE /groups/{id}` | 删分组 | ✅ 同一弹窗的删除按钮；语义与后端一致：**只清 `groupId`，不删环境** |
| `POST /extensions/{id}/bind` | 把扩展绑到环境 | ✅ 扩展页行内「链接」图标 → 绑定弹窗（勾选环境）。`extOps.bind` |
| `POST /extensions/{id}/unbind` | 解绑 | ✅ 同一弹窗取消勾选 → `extOps.unbind` |
| `GET /windows/{id}/risk-events` | 读出口国家变化历史 | ✅ 列表里的「出口变化 N」标签 → 事件表（时间/从/到/出口 IP）。`api.riskEvents` |
| `POST /windows/{id}/risk-check` | 主动比对一次出口国家 | ✅ 同一弹窗的「立即检测」按钮。`api.riskCheck` |
| `POST /runs/{id}/cancel` | 取消正在跑的 RPA | ✅ 运行行的「取消」按钮（仅 `running`/`pending` 显示，带确认）。`rpaOps.cancel` |
| `POST /updates/check` | 重新扫一次更新 | ✅ 更新页「检查更新」按钮改走 POST（首屏仍用 GET）。`api.updatesCheck` |
| `POST /accounts/fill`（不带 id 版） | 填表，body 带 `{accountId, windowId, selectors?, submit?}` | ⛔ 保留 API-only：与 `POST /accounts/{id}/fill` 走同一个 `doFill`，UI 用带 id 版（path 里带 id 更符合 REST 直觉，也避免 body 里再传一次 id）。**给 Agent / curl 用** |

> 关于 `POST /windows/batch-create`：它也在路由表里，但 UI 走的是 `POST /windows {count:N}`（同一个 `handleCreateWindow`，`batch-create` 只是保证返回数组语义的别名），所以不算"没入口"。

## 四、指纹能力表：内核级 vs JS 注入

完整 26 条逐条对照见 [`app/FEATURES.md`](app/FEATURES.md) §二；flag 生效性实测见 §四。这里只给结论表。

> **Rust 当前路径**：内核参数在 `app/core-rs/crates/whorl-kernel/src/args.rs`，注入在 `app/core-rs/crates/whorl-inject`（Go 参照实现已移除；下文历史验收记录里的 Go 文件名/行号只作存档）。

### 4.1 内核级（150 内核 flag 真实生效）

> 当前 Rust 生产基线（`whorl-kernel/src/args.rs` `common_args`）：不输出 `--no-sandbox`、`--enable-automation`、`--enable-unsafe-swiftshader`，不输出 `--remote-debugging-port`（除非显式 `--debug-cdp`）；`--enable-automation` 只保留在 golden/legacy 对照里。环境默认无头（Linux 与 Windows），`--headless=new` 由内核启动参数给出。

| 能力 | 用到的 flag |
|---|---|
| 总开关（不给则多数伪装不启用） | `--fingerprint=<int>` |
| 平台 / 平台版本 | `--fingerprint-platform` / `--fingerprint-platform-version` |
| 品牌 / 品牌版本 | `--fingerprint-brand` / `--fingerprint-brand-version` |
| CPU 核数 | `--fingerprint-hardware-concurrency` |
| 内存 | `--fingerprint-memory`（**真名**，不是 `device-memory`） |
| 时区 | `--timezone=`（**不是** `--fingerprint-timezone`，那个不存在） |
| 语言 | `--lang=` + `--accept-lang=`（双写） |
| Canvas / WebGL 图像 / Audio / 字体 / ClientRects | 由 `--fingerprint=<seed>` 统一驱动 |
| UA-CH（userAgentData） | 由 platform + platform-version 派生 |
| 第三方 Cookie | `--disable-features=ThirdPartyStoragePartitioning` |
| 反向关闭某类伪装（144+） | `--disable-spoofing=canvas,audio,clientrects` |
| 非代理 UDP 阻断 | `--disable-non-proxied-udp` + `--force-webrtc-ip-handling-policy=disable_non_proxied_udp`（非真实 WebRTC 档默认） |

### 4.2 只能靠 JS 注入（内核 flag 已失效或从未接线）

| 能力 | 为什么必须注入 |
|---|---|
| `screen.width/height/availHeight` | `--fingerprint-screen-width/height` 在 150 里**未接线**，给了也不生效 |
| `devicePixelRatio` | `--fingerprint-device-scale-factor` 同上，未接线 |
| GPU vendor / renderer 字符串 | `--fingerprint-gpu-vendor` / `-gpu-renderer` 在 **144 版本已被删除** |
| WebRTC 出口 IP | `--fingerprint-webrtc-ip` **从未存在过**；且需按代理出口 IP 动态改写 |
| 存储配额 / 任务栏高度 / 触控点数 | 原版 flag 存在但 150 实测未生效 |

### 4.3 「原版有、150 已失效」清单（最容易踩的坑）

| 原版 flag | 150 实际 | Whorl 处置 |
|---|---|---|
| `--fingerprint-device-memory` | ❌ 真名是 `--fingerprint-memory` | core 用真名，compat 保留原名 |
| `--fingerprint-timezone` | ❌ 不存在 | core 用 `--timezone` + `TZ=` + `Intl` 注入 |
| `--fingerprint-locale` | ❌ 不存在 | core 用 `--lang`/`--accept-lang` |
| `--fingerprint-gpu-vendor` | ❌ 144 已删除 | compat 留档 + JS 注入 |
| `--fingerprint-gpu-renderer` | ❌ 144 已删除 | compat 留档 + JS 注入 |
| `--fingerprint-webrtc-ip` | ❌ 从未存在 | compat 留档 + RTCPeerConnection 包装 |
| `--fingerprint-screen-width/height` | ❌ 未接线 | JS 注入 |
| `--fingerprint-device-scale-factor` | ❌ 未接线 | JS 注入 |

> **要点**：未知 flag 会被 Chromium **静默忽略**——进程照起，指纹没变。所以验收一律以「读回值」为准，不以「进程起来了」为准。这就是 `verify` 存在的原因。

---

## 五、三个关键设计决策

### 5.1 双层参数：core / compat

同一个语义拆成两套 argv：

- **core 层**（`kernel.ArgsCore`）：150 内核**真的认**的 flag。执行时只喂这一套。
- **compat 层**（`kernel.ArgsCompat`）：原版 Whorl 的 flag 原名。只用于留档、对照和排障，**不交给内核**。

为什么这么做：原版那套 flag 名有一半在 150 里已经不存在或改名。混在一起喂，Chromium 静默忽略未知项 → 你以为设了其实没设，而且没有任何报错。分两层后，`whorl fingerprint <id>` 能同时打印「我会传什么」和「原版会传什么」，差异一望即知。

### 5.2 种子与抖动分离

`fpgen.Generate(os, seed)` 里 seed 决定**基值**（Canvas 噪声基、WebGL 图像基、Audio 曲线基），抖动开关决定**每次读是否再抖一次**。

- 同 seed → 完全可复现（同一环境重启后指纹不变，这是养号的前提）
- 抖动开关 → 同一环境内多次读取得不同值（模拟真机的非确定性）

两者混在一起就完了：要么每次重启指纹漂移（号被关联），要么永远一模一样（被判定为机器）。

### 5.3 四线自洽：设备 / 网络 / 时区 / 语言

一个环境里这四样必须互相说得通，否则单看每项都对、合起来就是破绽：

| 线 | 取值来源 | 自洽约束 |
|---|---|---|
| 设备 | platform + platform-version + hardware-concurrency + memory + GPU | Windows 不可能配 0 触控点却声明触屏版；Mac 不可能有 `Win32` |
| 网络 | 代理出口 IP + 时区偏移 + WebRTC | 出口在德国就别说自己在美国；WebRTC 不得泄漏真实内网 IP |
| 时区 | `--timezone` + `TZ=` + `Intl` 三保险 | `Date.getTimezoneOffset()` 必须与 `Intl` 一致 |
| 语言 | `--lang` + `--accept-lang` + `navigator.languages` | `de-DE` 环境的时区不该是 `Asia/Tokyo` |

`fpgen` 在生成时就把这四线绑在同一个 seed 上，`create --os windows` 不给 `--timezone` / `--lang` 时，自动从自洽池里挑一对（如 `America/Chicago` + `en-US`），而不是随机乱配。

---

## 六、验证方法

### 6.1 一条命令

```bash
./app/core-rs/target/release/whorl verify 1        # 按序号；也可传 id 或名字
./app/core-rs/target/release/whorl verify 1 --json # 机器可读
./app/core-rs/target/release/whorl verify 1 --keep # 验完不关，留着手工连 CDP
```

它做的事：起临时内核（headless、**显式 debug-CDP**）→ CDP 读回逐项实际值（当前 41 行表） → 与期望值逐项比对 → 打印表 → 关实例。CLI 与 JSON 会标注 `debug-cdp` 调试形态，**不代表生产零 CDP 窗口的原生状态**。HTTP `GET /windows/{id}/verify` 不会自动改模式：零 CDP 窗口返回 `409 cdp_unavailable`，需显式 `whorl serve --debug-cdp`（或相关窗口以 `--debug-cdp` 打开）后才能走 CDP 读回。

### 6.2 真实输出（本机实测，2026-12-06 构建）

```
验证环境 win_d728af_0001（#1 README-6.2-sample）种子=1796571029070
启动完成 新建 521ms  pid=802749  CDP 端口=9301  版本=Chrome/150.0.7871.186

字段                         期望                                         实际                                         结果
----------------------------------------------------------------------------------------------------------------------------------
navigator.platform         Win32                                      Win32                                      PASS
navigator.userAgent        Mozilla/5.0 (Windows NT 10.0; Win64; x6…   Mozilla/5.0 (Windows NT 10.0; Win64; x6…   PASS
hardwareConcurrency        8                                          8                                          PASS
deviceMemory               8                                          8                                          PASS
languages                  es-MX,es                                   es-MX,es                                   PASS
timezone                   America/Mexico_City                        America/Mexico_City                        PASS
userAgentData.platform     Windows                                    Windows                                    PASS
userAgentData.platformVersion 13.0.0                                     13.0.0                                     PASS
Intl locale                es-MX（主语言子标签一致即可）                          es-MX                                      PASS
Intl locale ↔ timezone     该时区真实存在的常见语言（fpgen.LocaleAllowedForTime…   es-MX @ America/Mexico_City                PASS
userAgentData.brands       Not;A=Brand/8, Chromium/150, Google Chr…   Not;A=Brand/8, Chromium/150, Google Chr…   PASS
tzOffset(min)              360                                        360                                        PASS
时区自洽(offset vs Date.toString) 360                                        360                                        PASS
tzOffset(2026-01)          360                                        360                                        PASS
tzOffset(2026-07)          360                                        360                                        PASS
screen.width               1440                                       1440                                       PASS
screen.height              900                                        900                                        PASS
screen.availHeight         860                                        860                                        PASS
devicePixelRatio           1                                          1                                          PASS
navigator.maxTouchPoints   10                                         10                                         PASS
navigator.webdriver        false                                      false                                      PASS
navigator.vendor           Google Inc.                                Google Inc.                                PASS
WebGL vendor               Google Inc. (NVIDIA)                       Google Inc. (NVIDIA)                       PASS
WebGL renderer             ANGLE (NVIDIA, NVIDIA GeForce RTX 5060 …   ANGLE (NVIDIA, NVIDIA GeForce RTX 5060 …   PASS
fonts.check(Segoe UI)      true                                       true                                       PASS
fonts.check(Calibri)       true                                       true                                       PASS
fonts.check(Verdana)       true                                       true                                       PASS
fonts.check(Menlo)         false                                      false                                      PASS
fonts.check(PingFang SC)   false                                      false                                      PASS
fonts.size 与声称族名数一致        51（fpgen.FontsFor，随 fontRandomSwitch）      51                                         PASS
measureText 宽度可区分          两个族量出的宽度必须不同（注入层 ±0.4px 偏移落地）              Segoe=112.58365625 / Menlo=112.84765625    PASS
WebGL MAX_TEXTURE_SIZE     （信息行：无期望值，不参与 fail 计数）                     16384                                      PASS
WebGL MAX_VIEWPORT_DIMS    （信息行：无期望值，不参与 fail 计数）                     32767x32767                                PASS
WebGL MAX_VERTEX_UNIFORMS  （信息行：无期望值，不参与 fail 计数）                     4095                                       PASS
canvas hash                非 0 整数                                     -97214733                                  PASS
canvas 矩形连读一致(fillRect)    false（canvasRandomSwitch=true）             false                                      PASS
canvas 文字连读一致(fillText)    false（canvasRandomSwitch=true）             false                                      PASS
canvas 两条绘制路径可读            fillText/fillRect 均读到非 0                   fillRect=-97214733 / fillText=803504968    PASS
measureText.width          非 0 且带小数                                   112.57165625                               PASS
getBoundingClientRect().top 17（透传，不加抖动）                                17                                         PASS
注入脚本 window.__whorl__   true                                       true                                       PASS

硬指标（platform/UA/核数/内存/语言/时区）：11/11 通过（表 41 行，fail 0，信息行 3）

已关闭实例（304ms）
```

> 📌 **上面是本机实测输出（2026-12-06 构建，`bin/whorl` md5 `d40cc814a395e00b4757034044274713`），逐字照抄，未做美化**：硬指标 **11/11**、表 **41 行**、信息行 **3**、`fail 0`。这张表的 seed 派生出 `es-MX` / `America/Mexico_City` / 1440×900，所以你照抄 walk-through 时看到别的语言/时区/分辨率是正常的 —— 形状一致才是重点。
>
> 数字口径（三处必须一致）：`HardTotal()` = `HardFields` 9 + `hardExtraFields` 2 = **11**；行数 = `len(rows)` = **41**（含 3 条 `info` 行，不进 fail 计数）。CLI `verify --json` 与 HTTP `GET /windows/{id}/verify` 现在**都**返回 `summary{rowsTotal/hardTotal/hardPass/fail/info}` 与 `warnings[]`，老键 `total`/`fail`/`rows` 语义未改。依据：`logs/audit-2026-12-06/fixD-report.md` §2 / §4.1、`logs/audit-2026-12-06/closer-report.md`。
>
> **行名变更（2026-12-08）**：上面那段最后一行的原样字段名当年是 `注入脚本 window.<固定退化名>`；标记名改为中性 `__fpv1__` 之后，该行输出改为 **`注入脚本 已注入标记`**（不再把标记名印到输出里 —— 那是给检测方看的）。旧快照保持逐字不改，为的是留住"当时的读数"。

### 6.3 怎么看懂这张表

| 列 | 含义 | 读法 |
|---|---|---|
| 字段 | 被测的浏览器可见属性 | 前 6 行是**硬指标**，验收要求全绿 |
| 期望 | 由 `fpgen.ExpectedOf` 算出：**窗口显式声明的字段优先**于 seed 派生 | 你手动改过 CPU 核数，这里就该是你改的值 |
| 实际 | CDP `Runtime.evaluate` 从页面里读回来的真值 | 空/`NaN` = 读不到，通常意味着实例没起来或注入没跑 |
| 结果 | `期望 == 实际` 则 PASS | |
| 最后一列（Note） | 这个字段靠什么生效 | 写着「JS 注入」的，说明内核 flag 不管用 |

三条排障经验：

- **硬指标 PASS 但 screen 相关全 FAIL** → 注入层没跑起来，看最后一行「注入脚本（随机标记名）」是否为 `true`
- **`canvas hash` 读出 0 或 NaN** → canvas 路径死锁（内核噪声没关），不是指纹配错了
- **UA 对了但 `userAgentData.platform` 不对** → `--fingerprint-platform-version` 没传，UA-CH 走的是默认值

### 6.4 桌面端联调（本项目自己的验收）

```bash
cd app/desktop
xvfb-run -a --server-args="-screen 0 1600x1000x24" node tools/e2e-real.js
```

11 条断言，覆盖：后端解析到 Rust 后端 `core/bin/whorl`（不是 stub）、`serve --port/--home` 参数名对齐、`localStorage.whorl.apiKey` 等于 CLI 读到的 key、`window.__errs` 为 0、页面上出现只在 Rust store 里存在的 `DESKTOP-E2E`、不含 mock 种子名、DOM 不泄漏完整 key、进程树收干净。结果落 `app/desktop/screenshots/e2e-real-report.json`。

### 6.5 项目内 verify 与外部检测站的关系

**两件事，别混着看。**

| | 本项目 `verify` | 外部检测站 |
|---|---|---|
| 回答的问题 | 「**我们想要的指纹，是否真的落到了页面上**」 | 「**别人眼里，这台机器像不像真的、像不像同一台**」 |
| 判据 | 41 行逐项期望值 vs CDP 读回的实际值（`fpgen.ExpectedOf` 同源） | creepjs / pixelscan / sannysoft / EFF / browserleaks 各自的判定逻辑 |
| 能发现什么 | 参数没接线、注入没跑、flag 拼错、时区不自洽 | 自相矛盾（UA 与 UA-CH、字体与 OS）、伪造痕迹（Masking / lies）、唯一性 |
| **发现不了什么** | 「自洽的伪造」——全绿也可能一眼假（字体缺 `Segoe UI`、`brands` 与 UA 不符） | 具体是哪一层坏的（站点只给结论，不给修法） |

一句话：`verify` 是**自检**（回归用，改一行代码就能跑），外部检测站是**体检**（真实水平）。

- 回归就盯 `verify` + `cargo test --manifest-path app/core-rs/Cargo.toml --workspace`：它们保证「改完没退化」。
- **真实水平只认 [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md) 和 [`app/REALWORLD-TEST-3.md`](app/REALWORLD-TEST-3.md)** —— 三份外部体检报告（`REALWORLD-TEST*.md`）里全部数据都是独立红队亲跑、独立数据目录、含裸核对照组。
- 别拿「verify 全绿」对外说「过检测站」。那不是一回事，README §7 的每一条限制都是 `verify` 看不见的。

### 6.6 第三方检测基线（Rust `whorl-detectprobe`）

- 套件已接入 `app/core-rs/crates/whorl-detectprobe`：`sites` 子命令通过 CDP 打开 creepjs / pixelscan / sannysoft / browserleaks-canvas / browserleaks-webrtc，读取站点自身判读并输出 `json`（`whorl-detectprobe.exe sites --port <端口> --json`，或 `whorl detectprobe sites ...`）。
- 采集入口：`scripts/detectprobe-baseline.ps1`（`-Help` 看参数；默认 `-KernelVersion 150.0.7871.186`；`-Port <端口>` 或 `-Window <窗口id>` 从 whorl `runtime.json` 解析端口；原始 JSON 默认落 `app/evidence/detectprobe/<KernelVersion>/<UTC时间戳>.json`）。
- **前提与边界**：生产默认零 CDP，零 CDP 窗口没有调试端口，CDP 探针会被拒绝（`port=0` / 无 `/json/version` 时脚本退出 `1` 且不写证据）；采集必须先显式 `whorl open <窗口id> --debug-cdp --detach` 或 `whorl serve --debug-cdp`。debug-CDP 本身改变被测面，结果**不能宣称与生产零 CDP 等价**；debug 路径仍写旧版带标记注入扩展（`write_inject_extension`，无 `sw.js`/`bridge.js`，无 `scripting`/`<all_urls>` 控制权限）并保留 CDP 兜底，**不是新 SW 握手路径的实测**。
- 基线协议（两臂：`bare` 裸 vendor 内核 vs `debug-cdp-extension`；记录内核实际二进制 sha256、原始 JSON、臂名与 flags；不预置分数、不伪造结果）见 [`app/evidence/detectprobe/README.md`](app/evidence/detectprobe/README.md)。`tests/sites.rs` 的活体测试 `real_sites_run` 仍是 `#[ignore]`，需要显式 `WHORL_CDP_PORT`（或未设时的 9300）指向真实 debug-CDP 窗口。
- **已归档的 whorl 与 `bare` 真实全量采集（2026-12-22，内核 `150.0.7871.186`，5 站，修复前）**：whorl `debug-cdp-extension` 臂 [`sites-full-2026-12-22.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/sites-full-2026-12-22.json) 为 **10 绿 / 5 红**，`bare` 裸 vendor 对照 [`sites-bare.json`](app/evidence/detectprobe/150.0.7871.186/bare/sites-bare.json) 为 **11 绿 / 4 红**；当时两臂 `creepjs.fonts` 都是 `load 13/51` 按旧规则判红，creepjs 的 `lies` / `lied` 在该轮音频修复后的 whorl 报告均转绿（`totalLies=0`、page-level lied flags all false）。当时 whorl 相对裸核唯一的状态差异是 `pixelscan.fingerprint`：whorl 报 `RED: Masking detected Fingerprint`，bare 为绿。pixelscan 的 `location` / `proxy` 两臂同红，`verdict` 是 5 张卡逻辑与。这是 debug-CDP 臂记录，**不是生产零 CDP 等价结论，也不代表“通过检测站”**。
- **第二轮复测（2026-12-22，仅单站 `before`/`after`，不是新的五站全量；尚未在修复后重跑全量）**：
  - `pixelscan`：[`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-before.json)（随机 Edge）`total=6 green=2 red=4`，`fingerprint` 红：`RED: Masking detected Fingerprint`，`durationMs=34728`；[`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-after.json)（随机 Chrome）`total=6 green=3 red=3`，`fingerprint` 绿：`green: No masking detected Fingerprint`，`durationMs=8783`。`browser` 从 `Edge 150.0.0.0 on Windows` 变为 `Chrome 150.0.0.0 on Windows`。`location` / `proxy` / `verdict` 仍红，与 `bare` 相同，受主机出口 IP/时区影响。根因：随机 Edge UA 触发 pixelscan 的 `isEdge` + `PDF_PLUGIN` 测试，vendor Chromium PDF viewer OOPIF 的 `<embed>` 挂载不一致使回调卡住，20s watchdog 最终判为 `Masking detected`；`0f537de` 让随机生成永远选 Chrome（显式 Edge 覆盖不受此修复影响）。
  - `creepjs`：[`before`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-before.json) `total=6 green=5 red=1`，`fonts` 红：`load 13/51`；[`after`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-after.json) `total=6 green=6 red=0`，`fonts` 绿：`load 13/51（…达到本机裸核 Windows 基线 13/51）`。站点原始加载数仍是 `13/51`；`0f537de` 把检测规则改为对照本机裸核 Windows 基线 13/51（分母 51、报告数与实际加载数组长度一致、不低于 13）并补齐注入层 `check`/`FontFace.load` 对齐，不是加载数变成 `51/51`。
  - 逐项读数、九个原始 JSON 的清单、根因摘要与复现命令见 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)。两个全量合计**仍是修复前的 10/15 与 11/15**，不得拼接单站 `after` 计数；修复后全量窗口未重采，归档的 9 份 JSON 也都无 `.meta.json`。

### 6.7 CI / 回归（GitHub Actions）

- **工作流**：[`.github/workflows/ci.yml`](.github/workflows/ci.yml)，在 `push` 与 `pull_request` 触发，包含 `windows-latest`（全量 Rust + Node + PowerShell AST + 开源卫生门禁）与 `ubuntu-latest`（Linux 跨平台 `cargo check`/`cargo test`）双平台校验（只读 `contents: read`，不含密钥）。
- **工具链**：`app/core-rs/rust-toolchain.toml` 声明 `channel = "stable"`、`profile = "minimal"`；工作区 MSRV 为 **1.88**（`Cargo.toml` → `rust-version = "1.88"`）。注册表与 `target` 缓存用 `Swatinem/rust-cache@v2`，Node 使用 `24`。
- **硬门禁清单**（任一失败即阻断合入）：
  - `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check`
  - `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings`
  - `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked`（不跑 `--ignored` 活体/外网用例）
  - `node app/desktop/tools/test-cdp-defaults.js`（生产零 CDP 与默认无头回归）
  - `node native/verify-patches.mjs --selftest`（Native 补丁验证器自测）
  - `node scripts/check-repo-hygiene.mjs`（开源卫生门禁：禁止泄露本机绝对路径、禁止非 RFC 5737 演示 IP、禁止残留 `UNLICENSED` 与误跟踪二进制）
  - 全部 `*.ps1` 脚本的 PowerShell AST 语法解析（`start.ps1`、`stop.ps1`、`scripts/*.ps1`）
- **本地复跑**：见 [`CONTRIBUTING.md`](CONTRIBUTING.md) §4。

- **边界**：CI 不覆盖真实内核启动、第三方站实跑、Electron 端到端或下载/商店等外网 live 用例；这些需按 §6.6、[`app/evidence/detectprobe/README.md`](app/evidence/detectprobe/README.md) 与 `WINDOWS-PORT.md` 用显式 `--debug-cdp` 另采证据，不能用 CI 绿灯替代第三方检测结论。仓库白名单式 `.gitignore` 已显式放行 `.github/workflows/*.yml`（否则根锚定 `/*` 会让工作流不入库）。

---

## 七、已知限制（如实）

> 本表 2026-12-05 按独立验收结论补全：原 8 条全部保留（都真实），**2026-12-22 在 Rust 现状补注中新增 #32–#35 后现为 39 条**（编号 1–31 连续，另含 **22b / 22c / 26b / 31b** 四个补条；每条都附证据位置）。
> **条数口径（2026-12-06 历史复核；2026-12-22 更新）**：2026-12-06 的表内唯一编号逐行点数为 **35**（`31 + 4 = 35`）；2026-12-22 Rust 现状补注追加 #32–#35 后为 **39**。历史审计把补条算成 36 的算术笔误已在 2026-12-06 更正；此后引用以本行的 39 为准。
> **编号清单（供核对）**：`1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 22b 22c 23 24 25 26 26b 27 28 29 30 31 31b 32 33 34 35` = **39 个**。
> **重启复核命令**：`awk -v s=$(grep -n '^## 七、已知限制' README.md|cut -d: -f1) -v e=$(grep -n '^## 八' README.md|cut -d: -f1) 'NR>s&&NR<e&&/^\| [0-9]+[a-z]? \|/' README.md | wc -l` → **39**。
> 其中 **#30 是收尾轮刚修掉的一条**；**#6 / #16 / #17 是本轮因 6 个新功能域落地而失效的三条反向否定**（原文说"未做""只存不用""无出口"），已按「缺陷 + 修法 + 实测」改写，不留「曾经有过」的模糊说法。
> **#10 / #15 / #31 是 2026-12-06 修掉的三条**（UA 三处同源、maxTouchPoints、creepjs 判 puppeteer-extra），都带实测证据。
> **另加一条产品级一致性修复（2026-12-06 08:2x）**：两条建环境入口（表格页「批量创建」/ 抽屉「新建窗口」）的默认指纹开关曾不一致（前者 `canvasRandomSwitch=false`、后者 `true`）。现在 UI 只有一份默认值（`app/ui/assets/window-defaults.js` 的 `NEW_WINDOW_DEFAULTS`），后端 `model.DefaultWindowFingerprint` 取同一组值（**`canvasRandomSwitch=true` / `fingerprintNoise=true`**），批量弹窗按整份默认值发请求；后端 `TestBatchCreateMatchesSingleCreate` 与 `TestUIFormDefaultsMatchBackend` 双侧锁住。同一环境的并发 `verify` 也从「1 成 3 败」改为「1 个 200 + 其余 409 `verify_in_progress`」。见 [`DELIVERY.md`](DELIVERY.md) §4.3.12。
> 不写「大概」「应该」。
> **Rust 现行状态补注（2026-12-22）**：下表保留 2026-12-05/06 的历史证据；带 **Rust 现行** 注记的行以注记为准。Rust 对位源码集中在 `app/core-rs/crates/`（`whorl-kernel/src/args.rs`、`whorl-launcher/src/{open.rs,runtime.rs,openmode.rs}`、`whorl-inject/src/extinject.rs`、`whorl-server/src/routes_*.rs` 等）；行内旧 Go 文件名/行号仅作历史引用。生产默认已改为零 CDP + 全平台默认无头，详见顶部「默认口径」与 §6.6。
> **当前修复（HEAD `0f537de` 及该提交说明）**：detach 子进程在 Windows 上 spawn 前清除调用方 stdin/stdout/stderr 的继承位、spawn 后恢复（`StdInheritGuard`），管道/子进程捕获 `whorl open --detach` 时不会因后台内核仍活着而挂住；`OfflineAudioContext.startRendering` 的音频扰动跳过全静音缓冲，不再把静音样本改成非零；注入就绪由扩展后台 `sw.js` 的 `chrome.scripting.executeScript`（在请求帧 MAIN world 读回 `webdriver`/`platform`/`screen` 等）与 ISOLATED `bridge.js` 校验组成，要求 `preWebdriver === false`，旧 DOM `CustomEvent` challenge/ack 握手已移除；控制 manifest 新增 `scripting` 权限与 `<all_urls>` host 权限（仅用于 SW 探针）。`script_without_marker` 保留的 `CustomEvent` 只作幂等闸门，不是就绪证明。相关行为见 `app/core-rs/crates/whorl-inject/src/extinject.rs`、`whorl-launcher/src/open.rs`、`whorl-extctl/src/lib.rs` 与对应测试；握手以源码与回归为准。
> **注入边界（`0f537de`）**：生产零 CDP 路径由扩展 + 本机 `extctl` 启动栅栏验证就绪；`mainApplied=true`、`preWebdriver === false`、桥接 proof 与超时任一不满足即 fail-closed（`injection_unavailable`，不交出裸指纹窗口）。第三轮起 SW 返回值另带 `provenance`（8 个访问器的 getter `name`/`toString`/自有属性/原型/接收者拒绝/`__lookupGetter__` 形状 + 7 个 intrinsic 形状），`bridge.js` 的 `validProvenance` 逐字段严格校验，`EXPECT` 同时比对 `availWidth/availHeight/hardwareConcurrency/deviceMemory/userAgent`；命中受限启动页（`about:`、`chrome://` 等）时错误文案直接点名原因与两条出路（换 http/https 启动页或 `--debug-cdp`）。这是形状证据不是密码学证明，残余风险见 [`app/evidence/prefs/handshake-v4/README.md`](app/evidence/prefs/handshake-v4/README.md)。MV3 扩展在 `chrome://`、Chrome Web Store、PDF viewer / 错误页等受限或特权页面不能注入；这些内部/受限表面不承诺页面级伪装，不能直接拿上面的扩展探针结论外推。debug-CDP 路径仍用旧版带标记扩展（无 `sw.js`/`bridge.js`、无 `scripting`/`<all_urls>` 权限）并保留 CDP 兜底，其收益/结果不自动适用于生产握手路径。

| # | 限制 | 影响 | 现状 / 证据 |
|---|---|---|---|
| 1 | **headless 下 `screen.*` 靠 JS 注入** | 内核 `--fingerprint-screen-width/height` 在 150 未接线，只能页面级改 `window.screen` | 已用 `addScriptToEvaluateOnNewDocument` 在文档创建前注入，页面脚本读不到真值；但 devtools 协议层面仍可见真窗口尺寸 |
| 2 | **GPU 字符串靠 JS 注入** | 内核 144 起删了 `--fingerprint-gpu-vendor/-renderer` | 注入 `WebGLRenderingContext.getParameter` 的 `UNMASKED_VENDOR/RENDERER`，成对替换；`WEBGL_debug_renderer_info` 扩展缺失时降级 |
| 3 | **WebRTC IP 改写只在 JS 层** | 内核从未有 `--fingerprint-webrtc-ip` | 三层：内核默认 `disable_non_proxied_udp`（实测 0 candidate）+ RTCPeerConnection 包装 + 代理出口 IP 解析后改写。若内核层出现 candidate，JS 层只能拦不能改 |
| 4 | **多窗口同步是像素近似** | 点击按 `clientX/clientY` 比例换算到从窗口 | 同尺寸窗口 1:1 精确；跨尺寸按比例映射，滚动位置差异大时会偏。**且网页端当前不接桌面 IPC**：`grep "window\.whorl" app/ui` 为 0，网页里点「开始同步」只写状态不录制 |
| 5 | **内核源码延迟发布** | 上游 fingerprint-chromium 的 patch 比 Chromium 主线晚一版 | 想改内核行为（而非参数）时，得用落后一版的源码树编；参数层不受影响 |
| 6 | **单机版没有多用户登录 / 计费 / 接码 / 代理商店** | 原版这些能力在 `api.whorl.invalid` / `whorlsms.invalid` | 计费、接码、代理商店**不做**（三项都是第三方付费，清单与替代路径见 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md) §⑤）。团队协作的本地等价物**已实现**：工作空间 + 成员表 + 角色矩阵 + 额度（`GET /workspaces`、`/workspaces/{id}/members`、`/workspaces/{id}/quota`、`/workspaces/current`），viewer / operator / admin 实测 403 / 403 / 201，见 §三之二 3.2.5。**唯一没做的是"登录"本身** —— `X-Role` 头谁都能设，这是演示矩阵，不是鉴权 |
| 7 | **`canvas hash` 不可跨内核构建比对** | 不同构建/渲染后端下必然不同 | 只作为「canvas 路径没死锁」的软指标，不作为一致性断言 |
| 8 | **数据目录不支持并发多 `serve` 实例** | 同一 home 只应有一个 `serve` | `create/list/open` 等 CLI 可并发读写：<br>**Rust 现行**：`whorl-launcher/src/runtime.rs` 已持 `<home>/runtime.json.lock` 跨进程文件锁，**`whorl-store` 也已接入 `<home>/main-store.json.lock` 跨进程排它文件锁**（Windows `LockFileEx` / Unix `flock`），跨句柄与跨进程并发写不再互相覆盖；同一 home 仍只应有一个 `serve`（第二个会因服务端口占用退出）。 |
| 9 | **canvas 抖动开启时，同页多次读必不同 —— 但只对"会抖的绘制路径"成立** | `canvasRandomSwitch=true` 时，`fillText` / `strokeText`（锚点 + 字号）与 `fillRect`（w≥8/h≥8 的几何）两条绘制路径都随 tick 抖动，因此每次 `toDataURL`/`getImageData` 都会变；`canvasRandomSwitch=false` 时两条路径都逐位可复现。**读路径本身不改像素**（`getImageData` 直通） | CDP 实测（本轮 2026-12-06）：开抖动时同环境连读 3 次 → `fillRect` `[2095774557, 1005931208, -1192660128]`、`fillText` `[-843725890, 265886159, 2051344567]`，均互异；关抖动时两次独立会话 → `fillRect` 恒 `1072329035`、`fillText` 恒 `-823987557`。**小矩形（w<8 或 h<8）刻意不抖**：1×1/2×2 是逐格取色探针，任何位移都会命中 creepjs 的 'pixel data modified'（本轮实测 `totalLies:0`、`mods.pixels` 为 null 佐证）。旧版更糟：`jitter()` 丢弃 index 导致指纹空间只有 ±1 两种取值（已修，改为 `hash3` 逐像素三元哈希） |
| 10 | ~~**UA 品牌与 UA-CH `brands` 不一致**~~ **（已修，2026-12-06 复核）** | 旧结论：`--fingerprint-brand` 只改 UA 尾，`brands` 恒为 `Not;A=Brand 8`/`Chromium 150`。**实测内核实测是同步的**：`--fingerprint-brand=Edge` 下 `navigator.userAgentData.brands` = `[{Not;A=Brand,8},{Chromium,150},{Microsoft Edge,150}]`，与 UA 尾的 `Edg/150.0.0.0` 一致；Opera/Vivaldi 档内核**不单列**品牌条目（只有 Chromium），这是内核行为，`fpgen.DeriveBrands` 按同一形状给出期望值 | CDP `getHighEntropyValues` 实测（`app/evidence/last-two/run/probe2-fix4.json*.json`）。**本轮修掉的是另一半**：`PUT {"brand":"Edge"}` 过去只写 store 字段、不重算 `userAgent`，导致 store/JS/请求头三处分叉（P2-1）。现在 `applyPatch` 检测到 `brand`/`brandVersion`/`osType`/`platformVersion`/`osVersion` 任一出现在补丁里就重算 UA；手工 UA 用 `userAgentManual` 位保护（改 brand 不动它，给空串回到派生）。**注：`userAgentData` 只在安全上下文存在** —— `about:blank` 下 `typeof navigator.userAgentData === "undefined"`，`http://127.0.0.1` 页里才有。所以「看不到 userAgentData」是站点上下文问题，不是 headless 特性 |
| 11 | **8 项「数据同步」开关不是跨设备同步** | 本机版没有云端。这 8 个 `*SyncSwitch` 的真实语义 = **该类型数据是否进入 `GET /windows/{id}/export` 与 `POST /windows/{id}/import` 的包** | 实测：关掉 cookie 后 `X-Whorl-Types: storage`、`X-Whorl-Skipped: …,cookies,…`。导入时开关关掉的类型即使包里也有会被丢弃（`transfer.go`）。**别把它当云同步用** |
| 12 | **七锚点按指纹屏幕尺寸算，headless 下不真的挪窗** | 坐标由 `fpgen.FromWindow(w)` 的 `ScreenWidth/Height` 与窗口尺寸算出（`anchor.go`），不是物理屏；`--headless=new` 下没有真实窗口可挪 | 七值实测互不相同（`0,0` / `640,0` / `0,240` / `640,240` / `0,140` / `640,140` / 自定义）。要看到真实位移必须 headful + 真实显示 |
| 13 | **非法时区名会让 `Date` 与 `Intl` 可能不自洽** | 时区改用真 tzdata（`internal/tzdata`）后，合法 IANA 名完全自洽；但**非法名**时注入层整体跳过 `Date` hook，`getTimezoneOffset()` 回落到容器真实值，而 `Intl` 仍被改成目标时区 | `inject.go` 的 `CFG.timezoneInvalid` 早退分支。已有两道闸：`Window.Validate()` 写入口拒绝非法 IANA 名；`verify` 把它算 2 项硬 FAIL（退出码 1） |
| 14 | **内核下载装完不切换内核路径** | 下载是真实现（sha256 流式校验 + 原子替换 + 真实字节进度），但装完不改 `KernelPath`，需重启 `serve` 让 `ResolveKernel()` 取到新目录；且清单只有 1 个可下载版本、需外网 ~139MB | `POST /kernel/download` job 走 `running→extracting→done`、`downloadedBytes 145806232`；`launcher.ResolveKernel()` 只按目录名排序取最后一版 |
| 15 | ~~`navigator.maxTouchPoints` 恒 0~~ **（已修，2026-12-06 复核为过期条目）** | 旧结论作废：`PUT {"maxTouchPoints":5}` → 重开 → CDP 读回 **5**；显式设 0 也生效（判据改成"窗口生成过没有"，见 `fpgen.go` 的 `ExpectedOf`）。真正仍受限的只有 `webGlRandomSwitch`（见 #16） | `ExpectedOf` 里 `if w.Seed != 0 || w.MaxTouchPoints != 0` 取窗口字段为权威值；§七 #16 早已写「触控点数已修」，本条是漏改的旧结论 |
| 16 | **只剩 `webGlRandomSwitch` 一个字段只存不用**（其余六项已修） | 翻转它不影响任何启动参数：全仓只有 `model.go:189` 定义 + `server.go:840` 的 `setBool` 赋值，零消费者。随机 GPU 只发生在 `regenerate` 重新生成指纹时 | **已修（2026-12-05 本轮）**：<br>① `searchEngine` —— 从 `linkEngine` 派生（`model.go:70` 的 `searchEngines` 表，五个引擎），`PUT` 回包带 `startupUrl` / `searchEngine`，`ArgsCore` 出 `--fingerprint-search-engine=` + 末位 position URL（`args.go:537`）。实测 `PUT {linkEngine:"linkEngineBing", startupUrl:""}` → 回包 `searchEngine:"bing"`、`/args` 含 `--fingerprint-search-engine=bing`，真开内核后 CDP `/json/list` 是必应页（ACCEPTANCE-ALL §B6）。<br>② `locationAssable` / `location` / `longitude` / `latitude` —— 进注入层 `inject.go:253/306`（`GeoPoint` + `geoStateOf`），Permissions + `getCurrentPosition` 两条路都改。实测 allow+`manual(37.7749,-122.4194)` → `perm=granted`、`{lat:37.7749, lon:-122.4194, acc:30}`；切 deny → `perm=denied`、`{code:1, message:"User denied Geolocation"}`（§B5）。<br>③ `ipLocationPauseSwitch` / `ipChangeNoticeSwitch` —— `internal/server/risk.go` 真消费：前者决定 open 与 `risk-check` 是否比对出口国家，后者只决定 UI 弹不弹通知。实测假 ip-api 轮换 CN→US → `risk-check` #2 回 `{from:"CN", to:"US", warning:{type:"ip_country_changed", …}}`，`risk-events` `count:1`（§E3）。<br>④ `accounts` / `extensions` —— 见 §三之二 3.2.1 / 3.2.2：账号填表页面读回 `{"email":…,"pwLen":12}`（§D2），扩展进 `--load-extension` 且 content script 真跑（§C2）。<br>**仍属限制的只有 `webGlRandomSwitch`**，与 §七 #20 的 `FingerprintNoise` 同类 |
| 17 | **relay 的出口是"本机转发器 + 自定义中转节点"，不预置任何云端中转** | 模式切换**真的影响启动参数**（三个模式在 `whorl-net` 中真消费），独立分发版不内置任何节点地址或代理 IP，需由使用者自行填写 | `direct` → `--no-proxy-server`；`system` → 绑定代理的 `--proxy-server=` + 两条 DNS 锁；`relay` → 本机 `127.0.0.1:<随机>` SOCKS5 转发器（`whorl-net`），把「自定义中转节点 → 目标代理」串成两跳。前端 `views/network.js` 已支持自定义填写协议/主机/端口/凭据；relay 上游 `host/port` 缺失时按配置错误处理，不静默直连。 |
| 18 | **代理 DNS 规则给本地地址开了豁免** | `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` 里的 `EXCLUDE` 让指向本地地址的请求绕过代理直连——本地泄漏检测页可借此绕过代理 | `internal/kernel/args.go` 代理三件套。这是照抄原产品的写法，原版同样存在 |
| 19 | **窗口更新只支持 `PUT`，`PATCH` 返 405** | 按 REST 习惯发 `PATCH /windows/{id}` 会 405，`openapi.json` 里也只声明 PUT | `server.go` 路由表只注册 `PUT /windows/{id}` |
| 20 | **`FingerprintNoise` / `WebGLRandomSwitch` 总控开关不控制 core 行为** | 翻转 `FingerprintNoise` 前后 `ArgsCore` 输出**完全相同**；`WebGLRandomSwitch` 零消费者 | 探针实测 `identical_core=true`。canvas 抖动实际由 `canvasRandomSwitch` 决定；随机 GPU 只发生在 `regenerate` 重新生成指纹时 |
| 21 | **`startupUrl` 行为与文档不符（历史）** | 旧实现把它当 flag 拼成 `--https://…`，内核静默忽略 → 启动页 100% 无效 | 已修：`dedupe()` 现在区分位置参数与 switch（`internal/kernel/args.go` 的 `isPositional`），`TestArgsStartupURLIsBare` 钉住。**验收要用 `/windows/{id}/args` 或 `/proc/<pid>/cmdline` 核对，不是看页面** |
| 22 | **注入有两条独立机制，扩展是主、CDP 是兜底** | 关掉扩展（或内核禁扩展）后，外部客户端 `Target.createTarget` 开出的首文档要靠 CDP 兜底；兜底会**多两次导航**（`about:blank` 往返一次），页面会闪一下。一次性 POST 结果页在极端情况下（回原 URL 时被服务端要求重新提交）**可能**丢内容 —— 本轮实测**没丢**（`POST /r` 回显 `BODY:k=POSTPAYLOAD` 完整保留），所以列为"理论上可能"，不是已复现缺陷 | 主机制：`--load-extension=<profile>/whorl-inject-ext`（MV3，`document_start` + `world:MAIN`），不依赖 CDP 连接，`--detach` 也有效。兜底：`fallbackInjectCurrentDoc`（**不看 `waitingForDebugger`**，每 target 最多一次），日志写「兜底注入：…」。两条路都没起来时 open **直接拒绝**（HTTP 500 `injection_unavailable`），见 §7.2 |
| 22c | **`Error.stack` 与未捕获异常归因**（REALWORLD-TEST-3 N1，已修） | 被 patch 的 API 抛异常时，`catch(e){e.stack}` 会印出 `chrome-extension://<ID>/inject.js:731`；未捕获时 `window.onerror` 第 2 参 / `ErrorEvent.filename` 同样带扩展 URL —— 一行代码即可判定「被注入过」并拿到扩展 ID | 三层修法：<br>①`mkGetter`/`mkMethod`/`brandVia`/toString 的所有抛错过 `scrubThrow`：装临时 `Error.prepareStackTrace` → 强制物化 `err.stack`（滤掉扩展帧与空 fileName 的注入帧）→ 立刻还原/删除（`prepareStackTrace` **不常驻**，`Object.getOwnPropertyNames(Error)` 与裸核一致）；<br>②document_start 最早注册 capture `error` listener，把 `ErrorEvent.filename` 改写成页面 URL（`lineno/colno` → 0），页面自己的错误一个字不动；<br>③包装 `window.onerror` 的 setter（原生槽装包装器、getter 返回用户原函数），改写第 2/3/4 参。<br>实测：8 个 API（getImageData/measureText/getParameter/getBoundingClientRect/Date.toString/Intl.resolvedOptions/screen.width getter/AnalyserNode）× CLI 与 API 两条注入路径各 10 次，`e.stack` **0/160** 含 `chrome-extension`/`inject.js`/扩展 ID；`console.trace`、`window.onerror`、`Promise` rejection 同样全清；错误描述符形状仍为原生访问器（`get/set/enumerable/configurable`，getter name 空、`[native code]`）。<br>**仍未覆盖**：`--enable-logging` 的 stderr（内核侧，扩展帧会进 chrome_debug.log，非页面可见）、v8 inspector 的 `Debugger.paused` 栈（需先有调试器附着）。 |
| 22b | **注入标记的残余可探测性** | 标记是一个 own property：拿 `Object.getOwnPropertyNames(window)` 与干净浏览器做差集，会多出一个 `_nx<12hex>`（`Object.keys`、`for...in`、`'_nx…' in window`、退化名 `'__fpv1__' in window` 都已看不见） | 名字每次会话随机 + 不可枚举。要彻底消除差值需把状态移进 WeakMap，代价是 verify/自检读不到。当前取舍：可探测性从「一行 if 判定」降到「需对比属性全集」<br>**Rust 现行**：生产零 CDP 控制模式（`whorl-inject/src/extinject.rs` 的 `script_without_marker` + `write_inject_extension_with_control`）已移除 `window` 上的 own-property 标记（`debug-cdp` 旧路径仍保留该旧脚本）。新残余是 **`document` 上的私有幂等闸门 `CustomEvent` 监听器**（只防重复注入，不再承担就绪证明），以及 ISOLATED world `bridge.js`、扩展 `sw.js` 与 `extctl` 控制面。就绪验证走 `chrome.runtime` 消息与 `chrome.scripting.executeScript` 的 MAIN world 返回值，页面 JS 无法监听或伪造；监听器本身仍可在 `document` 上看到，**"无标记"不等于"零痕迹"**。 |
| 23 | **扩展在 profile 里留痕** | `<profile>/Preferences` 会出现一条 unpacked 扩展记录（路径派生 ID），`chrome://extensions` 在 headful 下能看到「WhorlInject」 | headless 下不可见；页面侧无差异（实测 `Object.keys(window.chrome)` / `plugins.length` / `mimeTypes.length` 与无扩展完全一致，见 §7.2）。要彻底消痕需在关窗前删 `whorl-inject-ext/` 与 Preferences 条目<br>**Rust 现行**：清理已接入生命周期——`whorl-launcher/src/open.rs` 的 `cleanup_extinject_after_exit` 在正常 `close` / 内核退出监控 / 外部关闭后清理 `<profile>/whorl-inject-ext`、锁文件和 `Default/Preferences`/`Default/Secure Preferences` 中属于本扩展的记录（best-effort，要求该 pid 已退出且同 profile 无其它存活记录）；`Manager::open` 在复用/接管检查之后调用 `cleanup_stale_traces_if_no_live` 清上次崩溃留下的陈旧残留。仍在运行的内核、并发占用或未触发下次 open 的强杀现场可能残留；清理是 best-effort，不保证强杀后立即消失。 |
| 24 | **窗口被内核等比缩放时，声明尺寸 ≠ 实际尺寸** | 用户填 1280×800、屏幕 1366×768 时内核实际拿 1064×664（`WindowSize` 的 92% 逻辑，为防七锚点塌缩） | `innerWidth/innerHeight` **不再伪造**（= `documentElement.clientWidth`，与 `matchMedia` 自洽）；`outerWidth/Height` 用实际 `--window-size`；API 另给 `effectiveWindowWidth/Height` |
| 25 | **语言靠进程环境 + 内核 flag 双写，JS 层不再补 locale** | `--lang` 单独传不生效：glibc 的 `LANGUAGE` 优先级高于 `LANG`，宿主自带 `LANGUAGE=zh_CN` 会压掉 `--lang=de-DE`，ICU 恒报 `zh-CN`（`toLocaleDateString()` 出「七月 星期三」）。修法：`kernel.Env` 三写 `LANG/LANGUAGE/LC_ALL`，并用 `kernel.OverrideEnv` 把继承环境里的同名键剔除（不是靠 `append` 的隐式去重） | 实测 12 个 locale 全部到位：`--lang=de-DE` → `nav="de-DE"`、`Intl.DateTimeFormat().resolvedOptions().locale="de"`、`toLocaleDateString()="15.7.2026"`、`NumberFormat="1.234.567,89"`、`Collator().resolvedOptions().locale="de"`；显式 `new Intl.DateTimeFormat('ja-JP')` 仍原样返回 `ja-JP`。**注意 `de` 而不是 `de-DE` 是真实 Chrome 的行为**（ICU 对默认构造返回裁剪过的 tag），不是缺陷 —— 强行补成 `de-DE` 会与 Worker 的 `de` 自相矛盾 |
| 26 | **`--ozone-override-screen-size` 只在 headless 生效；有头模式靠「display 几何 == 期望物理尺寸」保持一致** | 这是唯一能同时改 `screen.*` 与 CSS `@media device-width` 的开关（`--fingerprint-screen-width` 未接线，JS 改 `matchMedia` 管不到渲染引擎）。口径是**物理像素 = DIP × DPR**，必须与 `--force-device-scale-factor` 成对 | headless 实测：`ozone=2880,1800 + dsf=2` → `screen 1440x900`、`@media (device-width:1440px)` 命中、`(device-width:1920px)` 不命中，连测 3 次稳定。<br>**headful（X11 后端）该 flag 被 RandR 输出几何覆盖**（实测 4 组：裸 flag / `--ozone-platform=x11` / 物理像素按 DPR 放大 / DPR=2 全部无效）。但 `--force-device-scale-factor` 在有头下**生效**，且 `screen.*` = display 物理几何 ÷ DPR，所以有头一致性的条件是 display 几何 == 期望 screen × DPR：<br>• 壳（`desktop/src/env-control.js`）为**每个环境起一块几何正确的 Xvfb**（实测 1600×900 / 1920×1080 / 3200×1800 三档各自独立、退出全清）；<br>• Go 侧有头也输出 `--force-device-scale-factor`；<br>• `POST /windows/{id}/open` 响应带 `screenConsistency{expected,actual,known,leaks}` 与 `cssLeak`，几何不符时打 WARN——**读不到几何算 unknown，不算安全**。<br>实测（headful 1600×900 display）：`screen 1600×900@1`、static CSS `(device-width:1600px)` 命中、`(1920px)` 不命中、creepjs `@media` 与 `matchMedia` 哈希**相同**。 |
| 26b | **默认走无头**（有头会漏 CSS 分辨率） | 产品默认必须有头时，`start.sh` 的桌面壳曾把每个窗口都切成 headful（`env-control.js` 里 PUT `headless:false`），于是默认路径的每个窗口都在一条 CSS 查询下现形 | 现在 `start.sh` 默认 `WHORL_WINDOWS_HEADFUL=0`：管理器窗口有头（用户要看见），**环境窗口默认无头**。需要看见浏览器窗口时用 `--headful-windows`，走上面的 per-window Xvfb 路径（自动几何正确）。实测 `./start.sh` 起的环境：`screen 1536×864@1.25`、static CSS 只命中 1536、`matchMedia` 只命中 1536、三者一致。<br>**Rust 现行**：默认无头已在 **Linux 与 Windows 都恢复**——Windows 桌面壳不再强制 `WHORL_WINDOWS_HEADFUL=1`／不再把环境默认切有头，`main.js` 仅在显式 `WHORL_WINDOWS_HEADFUL=1` 或 `--headful-windows` 时把会话变量置 1；`whorl open` 默认 `headless:true`，`--headful` 是 opt-in；`env-control` 默认 `headful:false`，只有显式请求才走有头。Windows 有头走原生窗口（无 Xvfb），`open` 响应携带 `cssLeak:true`（几何可比但不等）或 `"unknown"`（几何未知），二者都不是安全结论。 |
| 27 | **GPU 型号与内核查表同源，Linux 档除外** | 内核自己就会按 `seed % len(表)` 伪装 GPU（windows 13 条 / macos 6 条，实测 dump 在 `fpgen/gputable.go`）。旧实现用另一张权重表，同一 seed 给出两个型号 → 「首帧读内核值、注入后读 fpgen 值」被判成硬件泄漏。现在 fpgen 直接复刻内核表与索引，三处（内核 / 注入 / verify 期望）同一个字符串。**Linux 档内核对 GPU 不做替换**（实测 seed 0..19 全返回宿主 SwiftShader），只能靠注入层改 | 实测对齐：`seed=880303/win` → 两边都是 RTX 3060；`seed=880303/mac` → 两边都是 M3；`seed=100001/win` → 两边都是 4060 Laptop。首文档 10/10 命中（`<head>` 第一行 inline script 读到的就是伪装值） |
| 28 | **WebGL `MAX_*` 参数表不按 GPU 型号伪造** | 参数由内核的渲染后端（SwiftShader / D3D11 软渲染）给出，不随 `--fingerprint-gpu-renderer` 变化：windows 档恒 `MAX_VIEWPORT_DIMS=[32767,32767]/MAX_VERTEX_UNIFORM_VECTORS=4095`，macos 档恒 `[16384,16384]/1024` | 这是**刻意不做**：按型号编一张表会在"内核实际参数"与"注入伪造参数"之间再造一处矛盾（P0-3 同类问题）。creepjs 把 UHD 630 压成 `600s` 是内核固有，见限制 #2 |
| 29 | **Windows 字体列表与真实 Windows 仍有差异** | 字体探测实测：windows 档 `present=["Tahoma","Consolas","Courier New","Symbol"]`，缺 `Segoe UI`/`Verdana`/`Calibri`，且 `document.fonts.check('12px Helvetica')` 为 `true`（macOS 字体）。macos 档混入 `Verdana`/`Tahoma` 类 | 未修。这是宿主 fontconfig 的真实结果，伪造需要同时接管 `document.fonts` 与 `FontFace` API（`check()` 走的是 FontFaceSet，不是 canvas 测量），改动面比三条 P0 都大，且伪造后与 `measureText` 宽度表还要对得上。**如实记录，不假装修好** |
| 30 | **store 里的 headless/display 是持久配置，可能是残留**（本轮已改为自动回落） | `./start.sh --headful-windows` 历史版本会 `PUT /settings {headless:false, display:":10x"}` 把有头档位写进加密 store；壳退出后 Xvfb 被回收，设置却留着。此时绕开壳直连 `POST /windows/{id}/open`（UI 的 `api.openWindow`、外部 Agent、curl 都走这条路）会走 headful → `Missing X server or $DISPLAY` → 500 `open_failed` | **已修（本轮）**：①`start.sh` / 桌面壳改用**会话级环境变量** `WHORL_WINDOWS_HEADFUL` / `WHORL_DISPLAY` 传递档位，不再 `PUT /settings`；②Go 侧 `resolveOpenMode`（`internal/server/openmode.go`）在 `headless=false` 而 display 不可达时**自动回落 headless**，日志写 `display 不可用，回落到 headless（原设置 headless=false）`，响应带 `fallbackReason:"display_unavailable"` + `requestedHeadless` + `requestedDisplay`；③壳启动时 `healStaleHeadful()` 顺手把残留设置清成无头。<br>实测：store 设 `{"headless":false,"display":":107"}`、`DISPLAY` 为空 → `POST /open` **200**，`{"headless":true,"fallbackReason":"display_unavailable","requestedDisplay":":107","pid":2951993,"port":9300}`，518ms 起来。回落不改 store（设置是持久配置，open 不越权改它）。<br>测试：`TestResolveOpenMode`（9 个子用例：优先级 / 三种回落 / nil 探针不改判）、`TestOpenFallsBackWhenDisplayDead`（真内核 + 死 display，断言 200 + fallbackReason + requestedDisplay 回显 + store 未被改） |
| 31 | ~~**creepjs 把注入扩展判成 `puppeteer-extra`**~~ **（已修，2026-12-06）** | 旧症状：creepjs `Resistance` 段 `extension: puppeteer-extra`（lies 仍为 0）。**根因不是内核，是我们自己的栈清污判据错**：`isOwnFrame` 把 `getFileName() === ''` 整条当成"注入帧"，而 V8 内建帧的 `getFileName()` 返回 `null`（被 `\|\| ''` 折成 `''`）、页面经 CDP eval 跑的脚本也是 `''` —— 三类帧一起被删。creepjs 的 `failed object toString error` 判据读 `err.stack.split('\n')[1]` 并要求匹配 `/at Function.toString /`（Proxy 时 `/at Object.toString/`），帧没了就每条 lie 都命中；19 个 API 的 lie 数组 hash 全等于 `55e9b959`，正好命中它的 `puppeteer-extra` 模板（`hashMini(["failed object toString error"]) === "55e9b959"`，源码 `creep.js:6788-6806`、`:6972-6997`） | **已修**：① 脚本末尾加 `//# sourceURL=<随机 sourceTag>`，注入帧因此可精确识别（V8 对带 sourceURL 的 eval 帧，`getFileName()` 返回 `undefined`、名字只在 `String(f)` 里，所以判据改成匹配文本不是匹配 `getFileName()`）；② `isOwnFrame` 不再把"空文件名"当自己的帧；③ 非法接收者分支改为**委托原生 `toString` 抛错**，让 V8 自己产出 `at Function.toString (<anonymous>)` / `at Object.toString (<anonymous>)`（逐字节与原生相同），scrub 只把位置里的 nxsrc 标记换成 `(<anonymous>)`。实测修复后：`extension: unknown`（不再是 puppeteer-extra）、`extensionHashPattern: {}`、`liedTrue: []`、`engine: Blink`。证据 `app/evidence/last-two/run/probe2-fix4.json`、`fp-lies.json`、`DIAG-P3-2.md`。**逐条诊断见 [`app/DIAG-P3-2.md`](app/evidence/last-two/DIAG-P3-2.md)** |
| 31b | **headless 仍报 `38% like headless`**（内核固有） | creepjs `Headless` 段 `chromium: true`、`38% like headless`；裸核 44~50%。这是 vendor 内核 headless 模式的固有信号，不是注入层能改的 | 未修。**`--enable-automation` 仍在命令行里**（`commonArgs` 无条件 append，`internal/kernel/args.go:284`；实测在 `/proc/<pid>/cmdline` 里）；`--headless=new` 只让 `navigator.webdriver` 报 false，不等于删了该 flag。删除它会改变下载栏/自动化提示等行为，未实测，暂不动。剩下的 `like headless` 信号来自内核自身（窗口尺寸/画面合成路径）。如实记录。**（2026-12-06 审计发现的文档错误：本行原写「`--enable-automation` 已删」，与源码方向相反，现已改正 —— 依据 `logs/audit-2026-12-06/known-gaps.md` §E4 + `args.go:284`）**<br>**Rust 现行（取代本行旧「仍在基线」结论）**：`whorl-kernel/src/args.rs` `common_args` 已把 `--enable-automation` 收进 `legacy_baseline`（只用于 golden 对照）；生产默认不输出 `--enable-automation`、`--no-sandbox`、`--enable-unsafe-swiftshader`，也不输出 `--remote-debugging-port`（除非显式 `--debug-cdp`，`whorl-launcher/src/open.rs` 传 `legacy_baseline:false`）。`headless` 的 `like headless` 内核启发式仍可能上报，须以真实站点报告为准；不要引用旧的固定百分比当当前分数。 |
| 32 | **内核层 native patch 未编入随包内核（补丁源包已落地，未构建）** | 当前仍主要依赖扩展 `document_start` 的 JS wrapper + vendor 内核参数；JS 包装在 toString、属性描述符、原型链、异常栈、DOM 事件监听等层面仍有可探测面。设计、vendor 150 能力盘点与逐能力 hook 点见 [`docs/native-kernel-patch-plan.md`](docs/native-kernel-patch-plan.md)；第三轮补丁源包已落地：[`native/README.md`](native/README.md)、`native/series`、`native/patches/0001..0006`（数据通道、离线音频、AnalyserNode、媒体设备拓扑、canvas/WebGL 读回投影、Screen getter）、`native/verify-patches.mjs`、`native/VERIFY.md` 与 [`scripts/build-whorl-kernel.ps1`](scripts/build-whorl-kernel.ps1)（`-Help` / `-CheckOnly` / `-FetchOnly` 可用）。`node native/verify-patches.mjs --tree .tmp/whorl-native-tree` 实测 6/6 `git apply --check` 通过（基于固定上游 150.0.7871.186 文件树），但**只做了文本级 apply 校验，没有编译过**。 | 未修：补丁是待构建的源码，随包 `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64` 仍是未打补丁的 monolith；本机 C: 仅约 97 GB 空闲（完整构建需 150 GB+，脚本在构建盘不足 150 GB 时会拒绝真实构建），没有编译过这些补丁。补丁开关名是 `--whorl-patch-enable/-pixel/-offline-audio/-analyser/-media-devices/-screen`，Rust `args.rs` 尚未下发，需构建出打过补丁的内核后再接。工作量评估约 **31–52 工程师日**。调试基线里 creepjs 的 `lies` / `lied` 或字体项转绿不等于 native patch 已完成；见 §6.6、`WINDOWS-PORT.md` §3.2 #1 与 `app/core-rs/crates/whorl-inject`。 |
| 33 | **creepjs 字体项 `13/51`：已解释并按本机裸 Windows 基线处理，剩余候选覆盖与安装面差距** | 首轮两臂 `creepjs.fonts` 都是 `load 13/51`（旧规则判红）。creepjs 的 51 个名字是跨平台表；本机只安装并要求其中 **13** 个，裸 vendor/裸 Chrome 同为 `13/51`。第二轮 `creepjs-fonts-after.json` 仍是 `load 13/51`，但按本机基线判**绿**（单站 6/6），不等于 `51/51`、加载完整或与真实 Windows 全量字体一致。 | 证据：[`creepjs-fonts-before.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-before.json)（5/6，fonts 红）、[`creepjs-fonts-after.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/creepjs-fonts-after.json)（6/6，fonts 绿）与 [`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)；修复前全量见首轮 JSON，修复后五站未重采。`0f537de`：`whorl-detectprobe/src/sites.rs` 的 `CREEPJS_FONTS_WINDOWS_BASELINE=13` 按“分母为站点 `FONT_LIST` 的 51、实际加载数组长度等于自报数、`reportedLoaded >= 13`”判绿，低于基线/分母不符/长度不一致仍红；`whorl-inject/templates/patch_fonts.js` 对候选表内可渲染且原生 `local()` 同步失败的族对齐 `check` 与 `FontFace.load/status/loaded`，表外名字透传宿主，不伪造 `FontFaceSet` 枚举。**候选覆盖已补齐**：`whorl-fpgen/src/tables.rs` 的 `FONTS_WIN` 由 51 项扩到 56 项，新增 `Bahnschrift`、`Cambria Math`、`MS Outlook`、`Segoe Fluent Icons`、`Segoe UI Emoji`，creepjs 实测 13 个已安装字体 13/13 在候选表内；`whorl-inject/tests/port.rs` 的 `font_candidates_contain_host_renderable_families` 断言这 5 个名字，fpgen/inject golden 已重生成。真机 `creepjs-fonts-coverage-after*.json`：creepjs 6/6 绿、`fonts` 仍 `load 13/51`（裸机基线不变）、`check` 55/56 true、`FontFace.load` 55/56 fulfilled、二者零分歧。**自检口径（2026-12-22 晚修正）**：上述 55 个 true 中，52 个能用拉丁样本测出非后备宽度；`MS Outlook`、`Segoe Fluent Icons`、`Segoe MDL2 Assets` 是已安装但无拉丁字形的图标字体——裸 vendor Chromium 同样 `check=true`、`local()` 加载成功、拉丁测宽回落。`verify` 现已将它们如实单列为「已安装但无拉丁字形」，不再误报 `true但不可渲染`；`renderable` 仍只认 52 个，不宣称 56/56 可渲染。空壳与计数/名单不一致仍判硬失败。真实内核 `verify` 修复后 14/14 硬指标、fail 0；该修复仅纠正自检判读，不表示新装字体或检测站全通过。**剩余缺口是环境事实**：候选表只是白名单，不代表本机装了那 13 个以外的字体，也不是 `51/51`。本机实际安装的 13/51 是环境事实，不能把候选枚举说成真实安装了全部字体。 |
| 34 | **pixelscan 指纹遮罩：随机窗口已修（Chrome-only）；显式 Edge 仍红，主机 IP 相关项仍红** | 首轮全量里 whorl 随机到 Edge，`pixelscan.fingerprint` 红 `Masking detected`（2/6）；第二轮 `pixelscan-before.json` 复现随机 Edge：2 绿 / 4 红，站点 `durationMs=34728`。`pixelscan-after.json` 随机 Chrome：**3 绿 / 3 红**，`fingerprint` 绿 `No masking detected`，站点 `durationMs=8783`，`browser` 为 Chrome `150.0.0.0 on Windows`。 | **已修随机窗口**：`0f537de` 的 `whorl-fpgen/src/generate.rs` 随机生成永远用 Chrome 档（保留同一次 RNG 消耗），证据见 [`pixelscan-before.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-before.json)、[`pixelscan-after.json`](app/evidence/detectprobe/150.0.7871.186/debug-cdp-extension/pixelscan-after.json)、[`baseline-summary.md`](app/evidence/detectprobe/150.0.7871.186/baseline-summary.md)。**已知限制**：显式 Edge 覆盖（`PUT brand` / `--fingerprint-brand=Edge`）仍走原档位，pixelscan 的 `isEdge` 会追加 `PDF_PLUGIN` 测试；vendor Chromium 的 PDF viewer OOPIF 挂载/`<embed>` 差异使 iframe 回调卡住，20s watchdog 最终报 `Masking detected`；bare vendor chrome + CDP UA override 成 Edge 可复现。`location` / `proxy` / `verdict` 在 before、after 与 `bare` 同为红，受主机出口 IP/时区对齐影响，不能归因于指纹注入或宣称 pixelscan 全绿；修复后五站全量尚未重采。 |
| 35 | **零 CDP 默认下 RPA / arrange / Agent 的 CDP 依赖动作被拒绝** | `POST /scripts/{id}/run`（所选存活窗口全为零 CDP）、`POST /windows/arrange`（涉及存活窗口全为零 CDP）、HTTP verify 返回 `409 cdp_unavailable`；混合窗口会跳过零 CDP 窗口。Agent `execute` 的 CDP 依赖动作在 HTTP 200 信封内 `ok:false` 返回同类错误。需要这些动作时必须显式 `--debug-cdp`（桌面壳 `WHORL_DESKTOP_DEBUG_CDP=1`）并承担 debug 臂被测面变化，见顶部默认口径、§6.6 与 `WINDOWS-PORT.md` §2.2 | 这是生产零 CDP 默认的预期行为，不是可通过普通回归绕过的失败；默认仍为无头，有头仅 `WHORL_WINDOWS_HEADFUL=1` / `--headful-windows` 等 opt-in。 |

### 7.1 第六轮修了什么（终审 A2 / A3 / A4）

终审（`app/ACCEPTANCE-FINAL.md`）剩下的三条实质问题，这一轮全部改掉，且都带可复跑的测试：

| 编号 | 问题 | 修法 | 钉它的测试 |
|---|---|---|---|
| **A2（P0）** | CDP 握手失败时 `open` 仍返回 **200 + `status:running` + `injectionMode:none`**，页面实测 `markers:[]` / `screen:[800,600]`（裸奔）；进程与 runtime 记录都留着 | `Open()` 里**任何**"注入没落地"的路径统一走销毁性失败：连 CDP 失败 / `addScript` 失败且扩展未生效 / 自检读不到标记 / 模式仍为 `none` → 杀进程 + 删 runtime 记录 + 不注册 session + 返回 `*InjectionUnavailable`。HTTP 层据此回 **500 `injection_unavailable`** 并把 status 打回 `idle`；`Reattach` 接管后也跑一次自检，没生效就不标 running | `TestOpenFailsWhenCDPHandshakeFails`（真内核 + 死 ws 夹具）、`TestOpenFailsWhenScriptBroken`、`TestFallbackModeIsLegalSuccess` |
| **A3（P0）** | Playwright `ctx.newPage()` 之后**立即**读标记只命中 3/8（37.5%），250ms 后才 8/8 | 先定位：扩展的 content script 对**顶层无 opener 的 `about:blank`** 根本不投（实测 3/3 不投、2s 内仍不投），命中率是"兜底 evaluate 约 40ms 落地"与"客户端 7ms 就首次读"的竞态 —— 不是扩展冷启动。修法：`injectSession` 在 target **暂停点**上排一次 `Runtime.evaluate`（放行前补丁就位），再加 `Open()` 返回前的 `warmUpAboutBlank` 启动栅栏（探针轮询，预算 8s，超预算则拒绝启动） | `TestNewPageInjectedImmediately`（8/8 首读命中）、`TestInjectSessionCoversIframeAndWorker` |
| **A4（P1）** | `/proc/<pid>/cmdline` 里有两项 `--load-extension`，但 `GET /windows/{id}/args` 里 **0 处** | 抽出 `launcher.PlanLaunch`，真启动与 `/args` 共用同一条构造路径（不再各拼一份 `kernel.Opts`）。顺带修掉一个连带 bug：相对 `--home` 会让扩展目录变成相对路径，而 `kernel.ExtensionLoadList` 只收绝对路径 → `--load-extension` 整条被丢弃、主机制静默失效；`NewManager` 现在把 home 绝对化 | `TestArgsMatchesActualLaunch`（对照 `/proc/<pid>/cmdline`）、`TestArgsIncludesExtensionsWithoutRunning` |

另外 `injectionMode` 现在会落进 `runtime.json`：CLI `open --detach` / serve 重启接管时
内存里没有 Session，API 也能显示「兜底注入」（`TestInjectionModeVisibleFromRuntimeRecord`）。

### 7.2 注入机制实测口径（第六轮校正）

两条独立机制，扩展是主、CDP 是兜底。**下表是第六轮修完后的实测口径**（前几轮在这两行上有过错误结论，已逐条按实测更正）：

| 场景 | 扩展（主） | CDP 暂停点注入 | 实测（第六轮，本机） |
|---|---|---|---|
| 页面自己 `window.open` / `target=_blank` | 命中 | 命中（auto-attach 抢到暂停点） | 6 条路径首文档全带补丁 |
| **外部客户端 `Target.createTarget` 一个 http 页**（Playwright / Puppeteer / Selenium / `verify`） | **命中** | 命中（兜底约 40ms 落地） | 扩展在时首读即 `whorl=true`；把扩展目录顶掉后由兜底救回 |
| **Playwright `ctx.newPage()` 的顶层 `about:blank`** | **不投**（content script 不覆盖"无 opener 的顶层空白页"） | **命中：暂停点上直接 `Runtime.evaluate`** | 修法前 3/8 立即命中；修法后 **8/8**（`TestNewPageInjectedImmediately`）。`Open()` 返回前还会自己跑一次 `warmUpAboutBlank` 作为启动栅栏 |
| `--detach` 之后（CLI 已退出） | **命中** | 失效（连接断了） | 新开页 `whorl=true` |
| 内核禁扩展 / `WithoutExtension()` / 扩展目录被顶掉 | 失效 | **命中**，每页多两次导航 | 3/3 兜底命中，日志有 `兜底注入：target=…` |
| 扩展没加载 **且** 兜底也覆盖不了 | 失效 | 失效 | **`open` 返回错误**（`injection_unavailable`，HTTP 500），不留 runtime 记录、不留进程；自检与 CDP 断连两条路径行为一致 |

**第四轮那张表错在哪**（保留记录，避免有人照着它回退）：

| 第四轮声明 | 第四轮实测 | 第五轮实际 |
|---|---|---|
| 「内核禁扩展 / `WithoutExtension()`：CDP 兜底 → 命中」 | 6/6 + 11/11 全部未命中，兜底日志 **0 次** | 命中。根因是 `if !waiting` 才兜底，而外部 `createTarget` 的 `waitingForDebugger` 是 `false` 之外还有一条更早的 `return`；现在触发条件完全不看 `waiting`，只看页面里有没有补丁 |
| 「外部客户端 `Target.createTarget`：扩展命中、CDP 兜底命中」 | 扩展命中 ✓，CDP 兜底**未命中** | 两条都命中（断开扩展时由兜底撑住） |
| 「页面侧无差异」 | 成立 ✓ | 仍成立（`Object.keys(window.chrome)` / plugins / mimeTypes 三项逐项相同） |

兜底的**触发条件**（这是 P0 的修法核心）：

1. `Target.attachedToTarget` 里无论 `waitingForDebugger` 是 true 还是 false，都先补
   `Page.enable` + `addScriptToEvaluateOnNewDocument`；
2. 然后**实测**页面里有没有补丁（不猜、不看参数）；
3. 没有 → 用 `Page.getNavigationHistory` 取 currentIndex 的 URL（不是 `location.href`：
   重定向中途它可能是空串），`navigate(about:blank)` → 等 `loadEventFired` → 回原 URL；
4. `about:blank` 无从恢复 → **直接 `Runtime.evaluate` 给当前 document 打补丁**（顶部不导航，
   不毁掉调用方随后要做的 `goto`）；
5. **每 target 最多一次**（`Client.claimFallback`），SPA 连续 `pushState` 不会触发第二次；
   空跑（页面已有补丁）会把名额**还回去**。

已知代价（兜底的固有成本，不是 bug）：兜底会多两次导航（`about:blank` 去、原 URL 回），
页面会闪一下。对"一次性 POST 结果页"这类不能重放的 URL，**理论上**可能在回原 URL 时
被服务端要求重新提交而丢内容 —— 本轮用 `POST /r` 回显夹具实测，**内容完整保留**
（`BODY:k=POSTPAYLOAD`、`hasPayload:true`、marker 已打上），所以这条列为"极端情况下可能"，
不是已复现缺陷。扩展仍是主机制，兜底只在实测到扩展没生效时才动手。

启动自检、预热栅栏与 `injectionMode`：

| 事实 | `injectionMode` | open 行为 | 日志 |
|---|---|---|---|
| 扩展生效且首文档带补丁 | `extension` | 成功 | `扩展注入生效（document_start / MAIN world，…）` |
| 扩展没生效，兜底实测救活 | `fallback` | 成功，API 带 `injectionMode:"fallback"`，UI 显示「兜底注入」tag | 大字警告块（原因 / 代价 / 自查清单） |
| 两条路都没有补丁 | `none` | **失败**（HTTP 500 `injection_unavailable`），杀进程、删 runtime 记录、不注册 session | `注入不可用，拒绝启动裸指纹浏览器: …` |
| **CDP 握手失败**（端口被占 / 内核没起好 / ws 指向死端口） | `none` | **同上**：HTTP 500 `injection_unavailable`，`GET /windows/{id}` 的 status 打回 `idle` | `连 CDP 失败，注入无法建立: …` |
| 自检通过但 about:blank 预热 8s 内没热 | `none` | **同上**（`warmUpAboutBlank` 超预算） | `预热失败（8s 内 about:blank 始终没有补丁）` |

`injectionMode` 只有 `extension` / `fallback` 两个值会出现在**成功**的 open 里；
`none` 一律等于失败。这三层（launcher 返回 `*InjectionUnavailable` → server 回 500 →
store 打回 idle）都有测试钉住：`TestOpenFailsWhenCDPHandshakeFails`（真内核 + 死 ws 夹具）、
`TestOpenFailsWhenScriptBroken`（语法错误脚本）、`TestNewPageInjectedImmediately`（预热后 8/8）。

自检本身走的是**外部客户端那条路**（`Target.createTarget` 开探针页），所以它验证的正是
Playwright/Puppeteer 会遇到的场景，而不是"我们自己的连接能不能注入"。
探针页还会比对 `screen.width×height` 与注入目标值 —— 只看 `applied` 会被"脚本跑了但 patch 没生效"骗过。

预热栅栏（`warmUpAboutBlank`）单独存在的原因是自检覆盖不到它：自检开的是 http 探针页，
而 Playwright `ctx.newPage()` 开的是**顶层无 opener 的 `about:blank`**，扩展对后者不投
content script（实测 3/3 不投，2s 内也不投）。这条路径只能靠暂停点上的 `Runtime.evaluate`，
所以 `Open()` 返回前必须自己先跑通一次，否则调用方第一次读会撞上约 40ms 的竞态窗口
（修法前 3/8 命中）。

注入标记的可探测性（第五轮改，第六轮复核）：

| 项 | 第四轮 | 第五轮（现行） |
|---|---|---|
| 全局名 | 固定名（早期 `__fpv1__`，改名后一度是 `__whorl__`） | `_nx` + 12 位十六进制，**每次构建脚本随机**；退化名 `__fpv1__`（中性，不带产品名） |
| `'__fpv1__' in window` | true（当年那个固定名） | **false**（名字不可猜） |
| `Object.keys(window)` 里可见 | — | **不可见**（`enumerable: false`） |
| `Object.getOwnPropertyNames(window)` 里可见 | 可见 | **仍可见**（已知限制，见 §23） |
| 跨会话关联 | 名字固定 → 可关联 | 名字随会话变 → 不可关联 |

`injectionLost` 的 UI 呈现：状态列显示「运行中」+ accent 描边的「注入已断」tag（`role=alert`，
带 tooltip「注入已丢失，需重新打开：内核仍在运行，但后续导航会读到真实指纹」）。只对
`running && injectionLost` 的行显示，不误标其它行。

`injectionMode=fallback` 的 UI 呈现：`running && injectionMode === 'fallback'` 的行显示
「兜底注入」tag（`role=status`，tooltip 说明"每页多两次导航、页面会闪一下"）。
它与「注入已断」是两种不同状态：前者**页面仍带补丁**（只是走兜底），后者**页面已经裸了**。

`pluginId`（第五轮接通，第六轮补上 `/args` 侧）：`PUT /windows/{id}` 的 `pluginId` 现在真的落库，并在 open 时
解析成目录与注入扩展**并列**传给 `--load-extension` / `--disable-extensions-except`。

- 绝对路径原样使用；非绝对路径按插件库约定解析成 `<home>/plugins/<id>`；
- 目录必须含可读的 `manifest.json`，否则**跳过并记日志**（坏路径会让 Chromium 丢弃
  **整个** `--load-extension` 列表，连注入扩展一起废 —— 所以必须过滤，不能透传）；
- 只支持解压目录（不含商店包）；UI 的插件字段已标注这一点。
- **`GET /windows/{id}/args` 与真启动共用同一个构造函数**（`launcher.PlanLaunch`），
  所以 `--load-extension` / `--disable-extensions-except` 在两边逐字一致。第六轮之前
  这个端点自己拼 `kernel.Opts`，漏了扩展目录，`/args` 里 `load-extension` 是 0 处 ——
  而 README #21 恰恰要求用 `/args` 做验收。`TestArgsMatchesActualLaunch` 钉住这条。

| 曾是 | 现在 |
|---|---|
| canvas 指纹实际只有 2 种取值（`jitter()` 丢弃 index，只返回符号） | 改为 `hash3` 逐像素三元哈希 + 全像素全通道扰动；`toDataURL/toBlob` 走离屏副本真写回 |
| `verify` 时区自证循环（缺表返回 0，期望值用同一函数算） | `tzOffsets` 硬表删除，改 `time.LoadLocation + Zone()`；`verify` 用独立的 `independentTZOffset()`，并加「offset vs `Date.toString`」与 DST 双点断言 |
| 注入脚本不幂等，同 seed 跨会话读数会漂 | 加 applied 幂等闸门（第五轮起挂在随机名标记上），10 次连跑 5 个环境结果一致 |
| 进程被外部 kill 后再点打开永久 409 | `liveSession()` 验 pid，死进程自动回收记录并回 idle，可正常重开 |
| 侧栏折叠按钮只改 `aria-pressed` 布局不动 | 宿主统一到 `.app`，216px ↔ 56px 真折叠，localStorage 保持 + `prefers-reduced-motion` 兜底 |
| 3 项启动清理 + 8 项同步开关是死字段 | 启动清理真删目录（起进程前）；8 项接成导出/导入类型过滤 |
| 七锚点 7 个枚举值不参与坐标计算 | `WindowPosition()` 纯函数按指纹屏幕尺寸算出 7 组坐标 |
| 内核「下载」是前端假进度条 | 真 job：sha256 流式校验 + 真实进度 + 原子替换（仍见限制 #14） |
| 删除环境声称「归档 7 天可恢复」但既不归档也不删目录 | 真归档到 `archives/<id>-<时间>.tar.gz`（跳过缓存目录）后再删 profile |

---
### 7.3 第七轮：三条 P0 的真实根因（`REALWORLD-TEST-2` ⑥⑦⑩）

独立复测报了三条 P0。三条的**现象描述都对，但根因判断有三处需要更正** —— 这一节按实测重写，
因为按错误的根因去修会修出新的矛盾（下面每条都写了"如果按原判断修会怎样"）。

| 编号 | 复测的症状 | 复测给的根因 | **实测根因** | 修法 | 验收 |
|---|---|---|---|---|---|
| **P0-1** | `--lang=de-DE` 下 `toLocaleDateString()` 出「七月 星期三」、`Collator().locale === "zh-CN"` | vendor 只装了 `zh-CN`/`en-US` 两个 locale pak，ICU 回落 | **locale pak 全都在**（`locales/` 下 82 个语言 + 性别变体）。真因是**进程环境**：glibc 的 `LANGUAGE` 优先级高于 `LANG`，宿主自带 `LANGUAGE=zh_CN`，把 `--lang=de-DE` 压掉了。`--lang` 从来没被忽略过（它成功改了 `navigator.language`），被忽略的是 ICU 默认 locale | `kernel.Env` 三写 `LANG/LANGUAGE/LC_ALL`（都用 BCP-47 形式，与 `--lang` 同源）；新增 `kernel.OverrideEnv` 把继承环境里的同名键**显式剔除**（不再依赖 `append` 的隐式去重 —— glibc getenv 取第一个、Go exec 取最后一个，方向相反）。JS 层**回滚**了旧的 `r.locale = CFG.language` 无条件改写 | `nav="de-DE"` / `dtf=nf=coll=pl=rel=list="de"` / `date="15.7.2026"` / `dateLong="Mittwoch, 15. Juli 2026"` / `num="21.000.000"` / `currency="1.234,50 €"`，与裸内核逐项一致 |
| **P0-2** | `screen.width=1600` 但 `@media (device-width:1920px)` 命中 | 只能靠 hook `insertRule` / `createElement('style')` 改写 CSS 文本 | **不需要改 CSS 层**：`--ozone-override-screen-size` 能直接从内核侧改屏幕，CSS 引擎与 `screen.*` 读同一个 PhysicalDisplaySize，天然自洽。口径是**物理像素 = DIP × DPR**，配合 `--force-device-scale-factor` | headless 启动时输出 `--ozone-override-screen-size=(screenW*dpr),(screenH*dpr)` + `--force-device-scale-factor=dpr`，两值都从 `fpgen.ExpectedFor` 取（与注入层、verify 同源） | `screen=[1440,900,1440,860]`、`cssScanDeviceWidths=[1440]`、`cssScanDeviceHeights=[900]`、`mm1440=true`、`mm1920=false`、CSS 背景色只按 1440 规则变，连测 3 次稳定 |
| **P0-3** | mac1 声明 M3，**立即读**得到 M4；win3 声明 RTX 3060 却读到 Intel | 注入时序竞态（`document_start` 晚于页面 inline script） | **不是时序问题，注入本来就没问题**。内核自己会按 `seed % len(表)` 伪装 GPU（windows 13 条 / macos 6 条），而 `fpgen` 用的是**另一张**权重表 —— 同一 seed 给出两个型号。所以"首帧内核值、注入后 fpgen 值"被误判成硬件泄漏。实测：`<head>` 第一行 inline script 在**裸内核**（无扩展无 CDP）上读到的已经是伪装值 | 新增 `fpgen/gputable.go`：把内核两张表**逐条 dump** 进代码，`KernelGPUFor(os, seed)` 用同一套 `seed % len` 索引。`generateOnce` 与**重采样路径**都用它（重采样原本会换成 `retrySeed` 对应的档，那是第二个雷） | 首文档 10/10：`<head>` inline script 读到的 renderer 与后续读完全相同（`Iris(R) Xe Graphics (0x000046A6)`）；`seed=880303` 两边都是 RTX 3060、`seed=880303/mac` 两边都是 M3 |

**如果按复测给的根因修会怎样**（这是三条里最值得记的部分）：

- P0-1 按"伪造 `resolvedOptions().locale`"修 → 会造出**新的**矛盾：主线程报 `de-DE`、Worker 报 ICU 原生的 `de`，
  而真机上两者必然相同；且显式 `new Intl.DateTimeFormat('ja-JP')` 会被改成 `de-DE`（实测旧代码就是这样）。
  实测确认**真实 Chrome 在 `--lang=de-DE` 下 `resolvedOptions().locale` 本来就返回 `de`** —— 它不是错误值。
- P0-2 按"hook `insertRule` 改 CSS 文本"修 → 只能拦住**动态插入**的规则，HTML 里静态的 `<style>`、
  外链 CSS、`@import` 全都漏；而且伪造后的查询结果与内核真实布局计算仍会打架。
- P0-3 按"加预热 / 消除竞态窗口"修 → 一个字节都不会变，因为竞态不存在。

### 7.4 第八轮：2026-12-05 独立验收查出的两条 P0（**已修**，含实测）

缺陷与复现步骤在 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md) §③。本节现在是「缺陷 → 修法 → 实测」三段，不留"曾经有过"的模糊说法。

| 编号 | 缺陷 | 修法 | 实测（本轮） |
|---|---|---|---|
| **P0-1** | **`whorl verify` 撞上已开着的环境，会把环境做成僵尸**：第二实例因 profile `SingletonLock` 起不来 → `killSession` 删掉 `runtime.json` 记录 → 但**第一个 chrome 还活着**，此后 `close` 报"未在运行"、`verify` 也永远起不来 | ①`launcher/adopt.go` 新增 `adoptExisting` / `AdoptOrOpen`：先按 pid + `/proc/<pid>/cmdline` + 端口 owner 三层校验认领已有实例（连它的 CDP、重挂注入），认领不到才新建；②`Session.ownsRecord` + `removeRuntimeIf`：**只有本进程写的记录才可删**，接管来的记录一律不动；③CLI `cmdVerify` 与 HTTP `handleVerify` 都改走 `AdoptOrOpen`，HTTP 侧有记录但接管不了时回 **409**，不再新建第二个内核去撞锁 | `app/core/bin/whorl open <id> --detach` → `verify <id>`：输出「复用已开实例 … 复用会话，未关闭（runtime.json 记录未动）」，**记录仍 1 条、pid 不变（3500974）、9300 端口不变、硬指标 8/8**（第八轮历史读数；当前口径 11/11，见 §六），随后 `close` 正常（220ms，记录清零、进程退出）。自动化：`TestVerifyReusesRunningSession`（真内核，断言 `ephemeral:false` + pid/port/记录三重不变 + close 有效）、`TestRemoveRuntimeIfSkipsForeignRecord`、`TestAdoptOrOpenRefusesWhenRecordUnavailable` |
| **P0-2** | **四类写操作"假成功"**：后端 4xx/5xx 时 `api.js` 在 `catch` 里**无条件回落 mock 并返回 ok:true**，视图直接 toast 成功 | `api.js` 新增 `mutateJson`（写操作的唯一入口）：**后端已答复（`err.status` 存在）就绝不回落 mock**，原样上抛；`call()` / `realOr()` 同步加"写方法 + 有 status → 抛"的闸。落到调用点：`extOps.upload` / `installFromWebstore` / `update` / `bind` / `unbind`、`accountOps.create` / `update` / `batch` / `bind` / `unbind`、`rpaOps.create` / `update` / `run` / `cancel`、`api.updateGroup` / `deleteGroup`。顺带修出同族的一个**更严重**的 bug：`J(body)` 把 `body` 塞进了 headers，浏览器预检因未允许 `body` 头失败（所有带 J 的写操作被 CORS 拦死，实测 `POST /extensions/{id}/bind` 直接 `ERR_FAILED`）—— 现在 `J()` 只产出头，body 走 `jsonOpts()` | `node app/scripts/p0-2-fakesuccess.mjs`（真后端 + playwright）：路径穿越 zip → 网络面板 **400**、toast「上传失败 扩展包不合法: 条目名 "../evil-outside.txt" 含路径穿越（..）」、**无 success toast**；对照组合法 zip → **200** + 「扩展已上传 P02 Demo · 151 B」。6 条断言全 PASS |

**同轮次查出的 P2（口径不一致，不是功能缺失）**，会影响直接调 API 的人：

- ~~`POST /windows` 单建返回 `{items:[…],total}` 而非窗口对象~~ **已修（2026-12-06）**：默认同时给**单对象字段平铺在顶层** + `items/total`，所以 `resp.id` 与 `resp.items[0].id` 都拿得到；想严格选一种用 `?shape=single` 或 `?shape=items`（批量建 200 个时用 `single` 省体积）。存量读 `items` 的客户端不受影响；
- ~~`POST /accounts/batch` 只吃 `{accounts:[…]}`，顶层带 `platform` 会 400~~ **已修（2026-12-06）**：顶层 `platform` 现在作整批默认值，单条显式值优先；非法默认值 400 `invalid`（不静默改成 `custom`，否则一整批账号会悄悄落到错平台）；
- `/mail/config` 的字段是 `mailbox`、`/mail/extract-code` 是 `subject` / `regex`（不是 `subjectContains` / `pattern`）——**2026-12-06 起别名也收**：`folder`→`mailbox`、`account`→`username`，且"只给 `mailbox` 而值形如邮箱地址"时按 `username` 解释（`INBOX` 这类目录名仍按目录）；
- RPA `onError:continue` 的假成功**本轮已修**：失败步骤会让终态变成 `status:"partial"` + 一条 `ok:false` 日志 + error 摘要点名步号（如 `1/4 步失败（策略 continue）：第 2 步：…`）。用旧口径对接的调用方要改判 `status === "success"`；UI 的 `RUN_STATUS` 已加 `partial` 档（accent 实心点 + 「部分失败」），Agent 的 `run_script` 对它回 `ok:false` + 「脚本部分失败」；
- ~~删工作空间把窗口迁回 `default` 后 `usedWindows` 可能 > `maxWindows`~~ **已修**：`whorl-store` 迁回后自动抬高 `default` 配额上限至不低于实际用量，不再锁死新建；
- ~~`views/api.js` 端点表只展示 mock 种子~~ **已修**：现实时拉取 `GET /openapi.json` 展示全部 67 条路径与操作，仅在离线演示模式回落种子。

## 八、二次开发

### 8.1 加一个新 flag（三步，Rust 工作区）

假设要给「电池电量」加指纹：

**① `app/core-rs/crates/whorl-kernel/src/args.rs`** —— 决定传不传给内核

```rust
// args_core：只在目标内核真的认这个 flag 时才输出
if fp.battery_level > 0 {
    args.push(format!("--fingerprint-battery-level={}", fp.battery_level));
}

// args_compat：保留历史兼容名，仅留档对照
```

**② `app/core-rs/crates/whorl-fpgen/src/generate.rs`** —— 从 seed 确定性派生（使用 splitmix64）

```rust
// Fingerprint 结构体增加字段，在 generate_once 中由同源 PRNG 派生
pub battery_level: i64, // 20..=99
```

**③ `app/core-rs/crates/whorl-inject/templates/`** —— 内核不认时才需要注入（或按 [`docs/ROADMAP.md`](docs/ROADMAP.md) 走 Native Patch）

```js
// 注意：必须在文档创建前跑，且保证幂等与原生 getter/toString 形态
(() => {
  if (!navigator.getBattery) return;
  const level = CFG.batteryLevel / 100;
  // 按 patch_gen / mkMethod 约定包装
})();
```

然后：`cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check` → `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings` → `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --locked` → `whorl verify <id>` 确认读回值。

**别忘了**：在 `app/core-rs/crates/whorl-launcher/src/verify.rs` 的比对表里同步补一行断言，否则新字段没人验。

### 8.2 换内核

```bash
# 1. 放进去（目录名要能过 sort -V，ResolveKernel 取最高版本）
tar xf chrome-linux.zip -C vendor/
mv vendor/chrome-linux vendor/ungoogled-chromium-<版本>-x86_64_linux

# 2. 让 core 认它
export WHORL_KERNEL=/abs/path/to/chrome     # 临时
# 或写进 launch 环境（start.sh 支持 WHORL_KERNEL）

# 3. 自检 + 重测 flag 生效性（换内核必做，flag 会消失）
./app/core-rs/target/release/whorl check
./app/core-rs/target/release/whorl explain | head -40
./app/core-rs/target/release/whorl verify 1

# 4. 同步 GUI 侧内核自检用的路径
#    app/desktop/src/main.js 的 VENDOR_DIR / KERNEL_BIN
```

换内核后必查三件事：`--fingerprint-*` 哪些还在（对照 §4.3）、UA 串里的版本号、`--disable-spoofing` 是否仍支持。

---

## 九、排障

| 症状 | 原因 | 处置 |
|---|---|---|
| Electron 一起来就 `SUID sandbox helper` 报错退出 | root 下 Chromium 沙箱不可用 | 必须带 `--no-sandbox`（`start.sh` 已带；手跑时别忘） |
| 满屏 `Failed to connect to the bus` / `dbus` 报错 | 容器/无桌面环境没有系统总线 | **无害**，可以忽略；要静音就 `export DBUS_SESSION_BUS_ADDRESS=/dev/null` |
| `Error: 监听 127.0.0.1:52800 失败` | 端口被占（常见于上次没退干净） | `./stop.sh` 后重试；或 `./start.sh --port 52801`（会自动顺延并打印实际端口） |
| 窗口开了但页面全是 `FB-美国-01` 这类名字 | 前端拿到了 401，静默回落 mock | 看 `logs/electron.log` 里 `UI query prepared … key=` 是否为 `MISSING`；`whorl apikey` 手工核对 key |
| `verify` 卡住不回 | canvas 噪声未关导致死锁 | 本项目已在 `ArgsCore` 里默认关噪声规避；换内核后若复现，先查 `--disable-spoofing=canvas` |
| 起内核后 0 candidate（WebRTC 完全没 IP） | `disable-non-proxied-udp` 生效（这是**预期**的） | 想测真实 ICE 就临时去掉该 flag |
| `logs/` 里出现 `api-key whorl_****` | 日志脱敏（`log-util.js` 只留前 8 后 4） | 正常；完整 key 用 `whorl apikey` 拿 |
| `start.sh` 起不来，提示缺 `busybox` | `--web` 模式用 busybox httpd 做静态站 | `apt install busybox` 或改用 `--desktop`（壳自己读文件，不需要静态站） |
| 反复跑 `start.sh` 后机器上一堆 `Xvfb :10x` | 老版本的 `xvfb-run` 会把 Xvfb 留成孤儿 | 现在 `start.sh` 自己起 Xvfb 并记 pid，`stop.sh` 会收；历史遗留可 `pkill -f 'Xvfb :1'` |

### 端口一览

| 端口 | 用途 | 谁起 |
|---|---|---|
| 52800 | Rust API | `whorl serve` / 桌面壳 |
| 8099 | 静态站点（`--web` 模式） | busybox httpd |
| 9222 | Electron 壳的 CDP（工具链用） | 桌面壳 |
| 9300+ | **显式 `--debug-cdp`** 才分配的每实例 CDP 端口；生产零 CDP 不分配 | `whorl open --debug-cdp` / `whorl serve --debug-cdp` / CLI `verify` 临时内核 |
| 随机 loopback | relay 本地 SOCKS5 转发器（`127.0.0.1:0`，按 relay+target 复用） | `whorl-net/src/netroute.rs` 的 `Registry.Ensure` |
| 1143 | mock IMAP（手工验收用，可 `-port` 改） | `whorl mailmock` |

占用了都会自动顺延（`start.sh` 顺延 52800/8099/9222；显式 debug-CDP 的内核端口由 `launcher` 找空口；relay 转发器直接要 `:0` 由内核分配）。

---

## 十、验收存档

| 项 | 命令 | 期望 | 实测 |
|---|---|---|---|
| Web 模式 | `./start.sh --web` + `curl` | 首页 200 / `/health` 200 / 打印 key | 200 / 200 / `whorl_c431…` ✅ |
| Serve 模式 | `./start.sh --serve` | 前台阻塞，`/health` 200 | 200 ✅ |
| 桌面模式 | `./start.sh --desktop` | 起 Xvfb + 壳 + 后端 | 3 件事全起 ✅ |
| 桌面真后端 | `node tools/e2e-real.js` | 11/11 PASS | 11/11 ✅ |
| 桌面页断言 | CDP 读 `localStorage`/DOM | key 52 字符 / errs 0 / 6 条真数据 / 无 mock 种子 | 全成立 ✅ |
| 端口顺延 | 先占 52800 再 `./start.sh --web` | 自动落到 52801 并提示 | `52800 被占，顺延到 52801` ✅ |
| 清理 | `./stop.sh` | whorl / electron / chrome 全 0 | 全 0 ✅ |
`grep -rE '(whorl|whorl)_[a-f0-9]{40,}' logs/`
| 指纹 | `whorl verify 10` | **硬指标 11/11**（`verify.HardTotal()` = `HardFields` 9 + `hardExtraFields` 2；2026-12-06 扩项：新增 `userAgentData.brands` 与 `Intl locale ↔ timezone` 两条硬判据） | 11/11 ✅（2026-12-06 fixD 实测：Chrome 档 11/11、Edge 档 11/11，`logs/audit-2026-12-06/fixD-report.md` §4.1–4.2） |
| **CDP 握手失败** | 死 ws 夹具 + `POST /windows/{id}/open` | 500 `injection_unavailable`，`status=idle`，无残留进程 / 无 runtime 记录 | 500 + idle + 0 残留 ✅ |
| **`injectionMode` 枚举** | `GET /windows/{id}` | 成功只有 `extension` / `fallback`；`none` 一律等于失败 | 成功响应里无 `none` ✅ |
| **`newPage()` 立即注入** | Playwright `ctx.newPage()` → 立刻读，×8 | 8/8 首读命中 | 8/8 ✅（修法前 3/8） |
| **`Open()` 耗时** | 全新 profile 冷启动 / 同 profile 热开 | < 10s（含 8s 预热预算） | 冷 2.8s / 热 0.66s ✅ |
| **`/args` 与 cmdline 一致** | `GET /windows/{id}/args` vs `/proc/<pid>/cmdline` | `--load-extension` 逐字一致（含注入扩展 + 用户插件两项） | 完全一致 ✅（`TestArgsMatchesActualLaunch`） |

### 10.1 第八轮验收存档（2026-12-05 21:14–22:30，独立验收员 `full-accept`）

对象 `app/core-rs/target/release/whorl`（验收时 14,971,797 B / 21:14 构建；回写时已重建为 15,005,302 B / 23:15，见 [`DELIVERY.md`](DELIVERY.md) §一）+ 内核 150.0.7871.186；数据目录 `data-all` 等 4 个独立 home，不碰 `data/`。
每条的完整读数在 [`app/ACCEPTANCE-ALL.md`](app/ACCEPTANCE-ALL.md)，本节只列判据。

| 域 | 条目 | 实测 | 判 |
|---|---|---|---|
| 回归 | gofmt / vet / test | `gofmt -l .` 0 文件；`go vet` exit 0；`go test ./... -count=1` exit 0，**16 包 ok / 2 包无测试文件（共 18 包；2026-12-08 实测口径），`=== RUN` 459 次（验收当时）；回写时同一命令已是 473 次 / 428 个 Test 函数 / 64 个 `_test.go`** | ✅ §A1 |
| 回归 | creepjs lies | 2 次独立跑（Win en-US / de-DE）：`numericLies:0`、`liedTrue:[]`，四节 lied 全 false | ✅ §A2 |
| 回归 | canvas 6 环境互异 | browserleaks `/canvas` 6 个 Signature 全不同，6 页都报 `uniqueness 100%` | ✅ §A3 |
| 回归 | verify 硬指标 | 第八轮历史读数 `8/8 通过`（当时口径 8 条；2026-12-06 扩项后为 **11/11**，见本节上方 §10 表） | ✅ §A4 |
| 回归 | start.sh --web → curl → stop.sh | `/health` 200、`index.html` 200、`assets/app.js` 200；`stop.sh` 后 `ss` 无监听、`干净 无残留` | ✅ §A5 |
| 指纹补全 | maxTouchPoints / speech / GPU / 字体 / 定位 / 搜索引擎 | 6/6 全部读回（`10` / 8 条 `Microsoft *` / `{vendor:"nvidia",architecture:"ampere"}` / `Segoe UI=true & Helvetica=false` / `{lat:37.7749,lon:-122.4194}` / `searchEngine:"bing"`） | ✅ §B1–B6 |
| 扩展 | 上传 / 绑定加载 / 商店 / 穿越包 | 4/4（`files:2` / content script 读回 `1.2.4` / React DevTools 8.0.0 / 400 两次） | ✅ §C1–C4 |
| 账号 + RPA | 建号批量绑定 / 填表 / 3 步 / 失败策略 | 4/4（`imported:3, skipped:1` / 页面读回 `pwLen:12` / `status:"success"` 5 条日志 / stop 与 continue 语义分明） | ✅ §D1–D4 |
| 网络 | 三模式参数 / relay 两跳 / 归属地 / 排列 | 4/4（`--no-proxy-server` / `curl` 200 两跳 / `CN→US` warning + `count:1` / 2×2 bounds 全对） | ✅ §E1–E4 |
| 工作空间 + 邮件 + Agent | 隔离与额度 / 角色矩阵 / 更新扫描 / IMAP 提码 / Agent 8 动作 | 5/5（跨空间 404 + 额度 403 / viewer 403 & operator 201 / `updatable:2` / `400002` / `bytes:8667`） | ✅ §F1–F5 |
| 前端 | 15 条路由 × mock=1/mock=0 | `totalErrors:0`，无 `.errorbox`、无空白页；6 个新视图都渲染出后端真值 | ✅ §G1–G2 |
| 文档 | 本节 6 域覆盖 + 3 条反向否定 | 本轮已回写（§三之二 / §三之三 / #6 / #16 / #17） | 已修 |
| **已知未修** | 0 条 P0 | 两条 P0 本轮已修（§7.4 有修法与实测） | ✅ §7.4 |

证据文件：

- `app/desktop/screenshots/desktop-real-backend-1600.png` —— 桌面壳加载真后端数据（1600×1000）
- `app/desktop/screenshots/e2e-real-report.json` —— 11 条断言的机器可读结果
- `app/desktop/screenshots/e2e-real-summary.log` —— 同样内容的纯文本
- `app/desktop/screenshots/e2e-real.log` —— Electron 侧原始 stdout/stderr
- `logs/acc-all/` —— 第八轮全部 JSON 原始读数与 `ui/view-*-mock0.png` 六视图截图

复跑全部验收：

```bash
./start.sh --web &        # 或 --desktop
curl -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8099/index.html   # 200
curl -o /dev/null -w '%{http_code}\n' http://127.0.0.1:52800/health      # 200
./stop.sh
cd app/desktop && xvfb-run -a --server-args="-screen 0 1600x1000x24" node tools/e2e-real.js
```
