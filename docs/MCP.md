# Whorl MCP 服务（Agent 控制面 + AI 定义指纹参数）

Whorl 在 `whorl-mcp` crate 中原生内置了 MCP 服务器，不依赖外部 MCP SDK。提供两种接入方式，共用同一套工具与会话实现：

- **内嵌 HTTP 端点（推荐，零额外进程）**：`whorl serve` / 桌面端（开启 `WHORL_DESKTOP_HTTP_ADDR` 或统一 `Whorl CLI serve`）的主 HTTP 服务直接挂载 `/mcp` 路由（Streamable HTTP，`POST /mcp` + `DELETE /mcp`）。本地 AI Agent 只需把 MCP 服务器地址填成 `http://127.0.0.1:52800/mcp` 并携带与主 API 相同的 `Authorization: Bearer <api-key>`，即可用 MCP 协议操作浏览器，**无需单独启动 `whorl mcp` 服务**。内嵌端点直接复用主服务的 Store、Launcher 运行时和按需初始化的爬虫会话池，窗口/代理/会话与 HTTP API、桌面端完全一致。详见下文「二、内嵌 `/mcp` 路由接入（无需额外 MCP 服务）」。
- **独立 `mcp` 子命令**：`Whorl CLI mcp`（独立 `whorl mcp`）默认 stdio，`--http <ADDR>` 开独立 Streamable HTTP 端口；适合 Claude Desktop / Cursor 等仅支持 stdio 的客户端，或需要隔离爬虫池参数的场景。

同一个服务提供 **43 个工具**：

1. **Agent 控制面（21 个，`browser_*` / `proxy_*`）**：零 CDP 控制扩展驱动的浏览器操作——会话租约、导航、A11y/DOM 快照、ref 点击/输入/按键/悬停/滚动/鼠标移动、截图、Cookie/下载、代理健康与轮换、人机协同（HITL）在无头/有头之间交接。
2. **指纹参数定义与管理（14 个，`get_capabilities` / `preview_fingerprint` / `create_window` 等）**：用语义化参数定义、预览、校验、保存、修改、启动与验收指纹环境；写库前统一经 `whorl_fpgen` 派生、`whorl_consistency` 对齐与 `Window::validate` 校验，并返回真实下发内核的 `launchArgs`。
3. **网络抓包（2 个，`network_capture` / `network_requests`）**：基于 CDP `Network` 域采集浏览器网络请求/响应元数据与响应体，支持过滤、分页、按需读取正文、WebSocket 帧查看与 HAR 1.2 导出（不启用 `Fetch` 拦截，不额外暴露调试端口）。
4. **窗口模板与相似度（3 个，`check_similarity` / `list_templates` / `create_template`）**：跨窗口指纹相似度检查（防关联）、窗口环境模板查询与保存；`create_window` 同时支持可选 `templateId` 套用模板并生成独立随机 seed。
5. **窗口回收站（3 个，`list_trash` / `restore_windows` / `purge_trash`）**：查询软删除窗口、批量从 `trash/<id>.tar.gz` 解压还原、按 id 彻底删除或清空回收站。`delete_window` 默认软删进回收站，`permanent=true` 或 `removeProfile=true` 才立即彻底删除。

无需先手动运行 `whorl serve`：MCP 直接读写同一个本地加密存储（`main-store.json`），与 HTTP 服务、桌面端和 Web UI 共享环境数据。需要 HTTP 端接入时加 `--http 127.0.0.1:52801`（端点 `/mcp`）。注意别在桌面端正在使用同一数据目录时让 MCP 并发执行大量写操作，加密库本身有跨进程文件锁保护。

## 一、构建与快速自检

```powershell
# 方式 A：单独的后端二进制
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
.\app\core-rs\target\release\whorl.exe mcp --help

# 方式 B：直接用发布版统一可执行文件
Whorl.exe CLI mcp --help
```

`mcp` 子命令参数：

| 参数 | 说明 |
|---|---|
| `--home <DIR>` | 覆盖 `WHORL_HOME` 数据目录 |
| `--http <ADDR>` | 开启独立 Streamable HTTP 监听（如 `127.0.0.1:52801`，端点 `/mcp`）；省略则走 stdio |
| `--max-concurrency <N>` | 爬虫池最大并发会话数（默认 4） |
| `--warm-size <N>` | 预热空闲会话目标数（默认 0） |
| `--token <TOKEN>` | HTTP 模式自定义 Bearer 鉴权（env `WHORL_MCP_TOKEN`）；未设置时默认使用当前存储 API Key（`whorl apikey` 查看） |
| `--ip-pause` | 启用运行期代理漂移自动暂停 |

---

## 二、内嵌 `/mcp` 路由接入（无需额外 MCP 服务）

`whorl serve`（统一可执行文件用 `Whorl CLI serve`；桌面模式可在「系统设置 → Local API 与 MCP」卡片图形化开启回环监听、查看/重置 API Key 并一键复制客户端配置，也可通过 `WHORL_DESKTOP_HTTP_ADDR=127.0.0.1:52800` 开本机回环监听且环境变量优先级更高）的主 HTTP 路由表新增：

| 路由 | 说明 |
|---|---|
| `POST /mcp` | MCP Streamable HTTP JSON-RPC 2.0 入口（`initialize` / `notifications/initialized` / `tools/list` / `tools/call` / `resources/list` / `resources/read` / `ping`），`initialize` 返回 `Mcp-Session-Id` 响应头 |
| `DELETE /mcp` | 按 `Mcp-Session-Id` 结束会话，成功 `204 No Content` |

- **鉴权**：与主 API 共用同一套中间件（回环 Host 校验 → CORS 精确白名单 → Bearer api-key）。MCP 客户端配置请求头 `Authorization: Bearer <api-key>`（`whorl apikey` 或设置页可查看）；无需 `--token` 或 `WHORL_MCP_TOKEN`。`GET /mcp` 返回 `405`（仅支持 `POST` / `DELETE`）。
- **与主服务共享状态**：内嵌端点的 `McpService` 直接使用主 `App` 的加密 Store、`LauncherRuntime` 的同一个 `Manager`，爬虫池首次收到 `/mcp` 请求时惰性初始化一次（`CrawlerPool::default()`：并发 8、预热 2、后台健康巡检开启）。通过 `/mcp` 调用 `create_window` 创建的窗口立即出现在 `GET /windows` 与桌面 UI；`browser_open` 等工具共享运行态。反向地，桌面/HTTP API 启动的窗口也可被 MCP 工具看到。
- **`--ui` 静态托管**：`/mcp` 属于 API 路径前缀，不会被 SPA fallback 吞成 `index.html`；无 api-key 直接 `401`。
- **CORS**：`Access-Control-Expose-Headers` 额外暴露 `Mcp-Session-Id`，`Access-Control-Allow-Headers` 允许 `Mcp-Session-Id`，方便浏览器内本地 Agent 读取/回传会话头。跨源写请求仍需命中精确白名单或与回环 Host 同源。
- **启动问候**：`whorl serve` 启动横幅会打印 `MCP 端点 http://<addr>/mcp`（`--ui` 模式同样可用）。

本机客户端配置示例（Streamable HTTP / HTTP MCP）：

```json
{
  "mcpServers": {
    "whorl": {
      "type": "http",
      "url": "http://127.0.0.1:52800/mcp",
      "headers": { "Authorization": "Bearer <WHORL_API_KEY>" }
    }
  }
}
```

命令行自检（PowerShell）：

```powershell
$key = (Whorl.exe CLI apikey) -replace "\s+", ""
$init = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"local-agent","version":"1"}}}'
$r = Invoke-WebRequest -Uri http://127.0.0.1:52800/mcp -Method Post -ContentType 'application/json' -Headers @{ Authorization = "Bearer $key" } -Body $init
$session = $r.Headers['Mcp-Session-Id']
# 之后每个 POST/DELETE 带 -Headers @{ Authorization = "Bearer $key"; 'Mcp-Session-Id' = $session }
```

客户端若声明 `2024-11-05` 协议版本会按旧版协商，其余保持 `2025-03-26`。通知 / 响应类消息（无 `id` 或 `notifications/*`）返回 `202 Accepted` 空体；未知 `Mcp-Session-Id` 返回 `404`（主 API 错误信封，`code: not_found`）；非法 JSON 返回 `400` + JSON-RPC `-32700`；未知方法返回 `200` + JSON-RPC `-32601`。

---

## 三、接入 AI 客户端（stdio 配置）

MCP 服务器通过 **标准输入/输出** 与客户端通信（stdout 只输出 JSON-RPC 消息，诊断信息写 stderr，绝不污染协议流）。默认数据目录按 Whorl 标准规则解析（`--home` > `WHORL_HOME` > 便携模式 > 系统目录）；建议通过 `--home` 显式指向与桌面端/CLI 一致的数据目录。

协议版本默认协商 **MCP 2025-03-26**，兼容旧客户端声明的 **2024-11-05**。

### 1. Claude Desktop

编辑 `%APPDATA%\Claude\claude_desktop_config.json`（macOS：`~/Library/Application Support/Claude/claude_desktop_config.json`）：

```json
{
  "mcpServers": {
    "whorl": {
      "command": "C:\\path\\to\\Whorl.exe",
      "args": ["CLI", "mcp", "--home", "C:\\path\\to\\whorl\\data"]
    }
  }
}
```

如果用单独编译的 `whorl.exe`，把 `command` 指向它并把 `args` 首项改成 `"mcp"` 即可。保存后重启客户端，工具列表里会出现 43 个工具。

### 2. Cursor / Windsurf / 其它兼容 stdio 的 MCP 客户端

在客户端的 MCP 配置文件（如 Cursor 的 `.cursor/mcp.json`）里加同样的 JSON 结构即可。

- `env` 为可选。只有要用 **MiniBlink 内核** 时才需要配 `WHORL_MINIBLINK_DLL`（或把 `mb132_x64.dll` 放到 `<home>/kernel/<目录>/`）。
- 用默认 aliasmode-chromium 启动真实浏览器前，需要已装内核（例如 `Whorl CLI kernel install 159.0.8154.113` 或设 `WHORL_KERNEL`）；`preview_fingerprint`、`create_window` 这类参数定义工具不要求本机已装内核。
- 注意 `settings.lockProxyFingerprint` 默认开启：期间 `update_window` 改代理或指纹字段、对已有窗口 `browser_open` 时覆盖不同的代理/指纹参数、以及 `proxy_rotate` 都会被拒绝（`isError: true`）。改代理可以在窗口表单里临时解锁单次保存，或在桌面端「系统设置 → 常规偏好」关闭该开关；改名称、备注不受影响。
- 也可加 `--http 127.0.0.1:52801` 走独立 Streamable HTTP（`/mcp` 端点）。独立 HTTP 模式默认启用 Bearer 鉴权（未指定 `--token` / `WHORL_MCP_TOKEN` 时自动使用当前存储 API Key，重置后下次请求立即生效，可通过 `whorl apikey` 查看），同时在回环监听下强制校验回环 `Host`、同源或白名单 `Origin` 与 `Content-Type: application/json`。

---

## 四、工具一览（43 个）

### A. 指纹参数、模板与相似度（17 个）

返回 `content` 文本（含 `structuredContent` 结构化 JSON）；错误以 `isError: true` 返回，方便 AI 自我纠正重试。

**能力与只读查询**

| 工具 | 作用 |
|---|---|
| `get_capabilities` | 查询宿主 OS、数据目录、已解析内核路径与 flavor、MiniBlink DLL 是否就位、可用枚举值与正在运行的环境。**AI 定义参数的第一步**。 |
| `preview_fingerprint` | **只预览不写库**：编译参数、跑校验与一致性对齐，返回真实下发内核的 `launchArgs`、`Expected` 指纹、自洽报告和 `notes`。 |
| `list_windows` | 列出环境摘要（支持 `query` 模糊过滤、`group` 过滤、`limit`）。 |
| `get_window` | 读取单个环境配置、Expected 指纹、`launchArgs` 与运行态。 |
| `list_proxies` | 列出代理（**永不返回密码明文**，只返回 `hasPassword`/`hasUsername`）。 |
| `list_groups` | 列出分组。 |

**创建、修改与管理**

| 工具 | 作用 |
|---|---|
| `create_window` | 创建环境。支持 `dryRun: true`（只试算，不落库不建代理）与 `count` 批量（`seed` 递增，上限 50）。内联 `proxy` 自动创建或复用同地址代理。可选 `templateId`：套用窗口模板参数并为每个新窗口生成独立随机 seed（不复制来源代理或备注）。 |
| `update_window` | 局部更新（只传 `patch` 想改的字段）。`regenerateFromSeed: true` + `seed` 可按新种子重派生整套指纹。运行中修改指纹字段会返回 `needsRestart: true`。默认开启的「禁止切换代理与指纹」会拦截代理/指纹字段变更。 |
| `delete_window` | 删除环境（先尝试关闭运行实例）。默认软删除：把 profile 压缩到 `trash/<id>.tar.gz` 后移入回收站；传 `permanent: true` 或 `removeProfile: true` 才立即彻底删除记录、profile 目录与压缩包（不生成 `archives/` 归档）。 |
| `create_proxy` | 新建代理（`http`/`https`/`socks5`/`socks4`，入参校验同 HTTP API）。 |
| `create_group` | 新建分组（同名幂等）。 |
| `list_templates` | **只读**：列出已存窗口环境模板（仅含非敏感环境参数）。 |
| `create_template` | 新建窗口环境模板：传 `name`（必填）、`description`，配合 `fromWindowId` 从已有窗口提取配置或直接给指纹参数。不保存 seed 或代理凭据。 |
| `check_similarity` | **只读**：跨窗口指纹相似度检查。可选 `threshold`（默认 `0.85`，`0 < threshold <= 1`）、`group`（分组 id 或名称）、`windowIds`（窗口 id 数组）；返回 `totalWindows` / `checkedPairs` / `maxSimilarity` / `highRiskPairs`（含 `windowAName` / `windowBName`、`sameSeed`、`sharedAxes`）。 |

**运行与验收**

| 工具 | 作用 |
|---|---|
| `open_window` | 真实拉起环境（后台运行并等待注入/宿主就绪）。支持 `headless` 覆盖与 `debugCdp`；MiniBlink 内核走内置宿主分支。 |
| `close_window` | 关闭环境并清理运行记录（幂等）。 |
| `verify_window` | **仅 `chrome` 内核**：临时拉起 → CDP 读回真实指纹 → 与期望比对硬指标 → 关闭临时实例，返回 `pass`/`hardPass`/`hardFail` 与失败项。MiniBlink 会明确返回不支持（无 CDP）。 |

### D. 窗口回收站（3 个）

| 工具 | 作用 |
|---|---|
| `list_trash` | **只读**：列出回收站中的窗口（软删除项），含删除时间、备注、原代理 id 与压缩暂存体积 `profileBytes`；可用 `q` 按名称或备注过滤。 |
| `restore_windows` | 批量恢复回收站窗口到正常列表（必传非空 `windowIds` 数组），保留原 id、配置与备注，并从 `trash/<id>.tar.gz` 解压还原 profile 目录。 |
| `purge_trash` | 彻底删除回收站中的指定窗口（`windowIds`）或清空回收站（`emptyAll: true`），删除 `trash/<id>.tar.gz` 与 profile 目录并返回释放字节数；只清理回收站项，绝不会删除正常窗口。 |

### B. Agent 控制面（21 个）

基于 `whorl-pool` 和 `whorl-extctl` 零 CDP 扩展通道操作浏览器，不需要 CDP 调试端口：

| 类别 | 工具 |
|---|---|
| 会话池 | `browser_open`、`browser_close`、`browser_pool_stats`、`browser_list_windows` |
| 导航与页面感知 | `browser_navigate`、`browser_tabs`、`browser_wait`、`browser_snapshot` |
| 页面交互 | `browser_click`、`browser_type`、`browser_press_key`、`browser_hover`、`browser_scroll`、`browser_mouse_move`、`browser_screenshot` |
| Cookie / 下载 | `browser_cookies`、`browser_downloads` |
| 代理风控 | `proxy_list_health`、`proxy_rotate` |
| 人机协同 | `browser_handover_human`、`browser_handover_resume` |

`browser_open` 默认保留代理池调度。测试本机页面时可用 `{ "direct": true, "ephemeral": true, "headless": true }` 跳过代理池。直连与已绑定代理、`proxyId`、`country`、`countryCode` 互斥，直连租约不能轮换代理。

`browser_navigate` 等待页面加载，主框架网络错误、标签页关闭或等待超过 15 秒时返回工具错误。HTTP 404 等能正常显示响应正文的状态码仍可加载成功。

`open_window` 默认 `detach: true`。设为 `false` 时窗口随托管服务进程退出而关闭。内嵌 HTTP 模式下结束单个 MCP 会话不会退出桌面后端，需要立即关窗时调用 `close_window`。

`browser_handover_human` 默认把切换后的有头窗口置前。传入 `noActivate: true` 可请求最小化启动，同时恢复原 Profile 和标签页。通过 `open_window` 或 `browser_open` 新开有头窗口时，也可传入 `headless: false` 与 `noActivate: true`。

Windows 已使用 AliasMode Chromium 159 实测 `open_window` 后台启动和 `browser_handover_human` 后台移交。两条路径中窗口均处于最小化状态，采样期间前台进程保持不变，CDP 端口为 0。

### C. 网络抓包（2 个）

抓包工具使用会话已有的 CDP 通道（池化会话的零端口 `--remote-debugging-pipe` 或显式 `debugCdp` 的调试端口），订阅 **`Network` 域只读事件**：

- **不调用 `Fetch.enable`**：不暂停任何页面请求，不改动请求/响应内容，不会与代理认证桥或商店 CRX 拦截冲突，也不额外打开 `--remote-debugging-port` TCP 端口。
- **新标签与跨进程导航自动覆盖**：通过 `Target.setAutoAttach`（`flatten: true`）自动附加标签页并在放行渲染进程前开启 `Network.enable`，因此新开标签和跨站跳转的请求都能被采集。停止抓包时会关闭自动附加并 detach 抓包自己的会话（不影响 `HumanInput` 等其他模块各自的会话）。
- **内存环形缓冲**：抓包数据保存在 MCP 服务进程内存中，按 `maxEntries`（默认 500，上限 5000）与 `maxBodyBytes`（默认 256 KiB）限制容量；停止抓包后已缓存的数据仍可查询、导出，`clear` 可手动清空。
- **凭据脱敏**：所有返回结果统一经过凭据过滤——`Authorization` / `Cookie` / `Set-Cookie` / `Proxy-Authorization` 等请求响应头、URL 中的账号密码与 `token`/`password`/`secret` 等敏感查询参数、JSON / 表单正文里的密码与 token 字段都会替换为 `[REDACTED]`，不会把会话凭据泄露给 AI 客户端。

| 工具 | 作用 |
|---|---|
| `network_capture` | 控制抓包生命周期与状态查询：`action` 支持 `start`（默认，需 `leaseId` 或 `windowId`）/ `stop` / `clear` / `status`（不带会话参数时汇总当前所有抓包）。`start` 支持 `urlPattern`（子串或 `*`/`?` 通配）、`method`、`resourceType`（如 `XHR`、`Fetch`、`Document`）、`statusMin`/`statusMax`、`includeBodies`（是否在请求完成时自动抓取响应体，默认 false，可随时按需获取）、`maxEntries`、`maxBodyBytes`、`excludeExtensions`、`tabId`（只抓指定 CDP targetId 的标签，缺省抓全部页面标签并自动跟随新标签）。返回 `captureId`、抓包配置与 `targets`（已附加的 `targetId`/`sessionId` 列表）。 |
| `network_requests` | 查询与导出抓包数据：`leaseId` / `windowId` / `captureId` 指定抓包来源（支持跨参数查找；窗口关闭后仍可用 `captureId` 读取已缓存结果）。`action` 支持：`list`（默认，按时间倒序返回摘要列表，支持 `urlPattern`/`method`/`resourceType`/`statusMin`/`statusMax`/`excludeExtensions` 过滤与 `limit`/`offset` 分页，可选 `includeBody`）；`get`（按 `networkId` 如 `req_3` 或 `requestId` 获取完整请求/响应头、POST 数据、正文与 WebSocket 帧）；`getBody`（只取响应正文，未自动缓存时会调用 `Network.getResponseBody` 实时拉取，支持 `maxBodyChars` 截断控制）；`har`（导出标准 **HAR 1.2** JSON，`includeBody` 默认 true）；`clear`（清空全部或按过滤条件/指定 `networkId` 清理缓冲，传 `all: true` 可清理当前服务全部抓包缓冲）。 |

支持的会话范围：

1. **`browser_open` 打开的池化会话（最推荐）**：直接用返回的 `leaseId`（或 `windowId`）抓包，零额外端口。 MiniBlink 内核无 CDP，不支持抓包。
2. **本进程或外部通过 `open_window` 启动的窗口**：若窗口以 `debugCdp: true` 且 `detach: true` 启动（`runtime.json` 记录了调试端口且端口监听 PID 与记录严格匹配），抓包会自动连接该窗口的本机调试端口；若窗口是通过 `browser_open(windowId=...)` 托管启动，则直接走零端口 `pipe_cdp`。
3. **外部进程已开调试端口的窗口**：代码层也可调用 `McpService::attach_external_cdp(windowId, wsUrl)`（仅允许 `127.0.0.1` / `localhost` / `::1` 回环 WebSocket）绑定后抓包。

典型抓包流程：

```text
1. browser_open({ windowId: "<id>" })               → 得到 leaseId
2. network_capture({ leaseId, action: "start", urlPattern: "*/api/*" })
3. browser_navigate({ leaseId, url: "https://example.com/page" })
4. network_requests({ leaseId, action: "list" })    → 查看命中的接口摘要（取 networkId）
5. network_requests({ leaseId, action: "getBody", networkId: "req_1" })  → 查看接口响应 JSON
6. network_capture({ leaseId, action: "stop" })     → 停止抓包（可选 action: "clear" 清空缓冲）
```

MCP Resources：`whorl://guide/agent`（Agent 控制面指南）、`whorl://guide/profile`、`whorl://fingerprint-schema`、`whorl://capabilities`。所有工具输出与错误在返回前统一经凭据脱敏过滤（代理密码、API Key、主密钥路径等不会回传给 AI 客户端）。

---

## 五、AI 可用的指纹参数（高层语义字段）

`preview_fingerprint` / `create_window` / `update_window.patch` 共享同一套 camelCase 字段：

| 字段 | 类型 / 取值 | 说明 |
|---|---|---|
| `name` / `remark` | string | 环境名称、备注 |
| `osType` | `windows` / `macos` / `linux` | 指纹 OS。**aliasmode-chromium 强制对齐宿主 OS**（避免 GPU `error_code=63`） |
| `coreType` | `chrome`（默认）/ `miniblink` | 内核类型；切换时自动联动 `coreVersion` |
| `seed` | 正整数（非 0） | **改变下发指纹的主入口**：种子确定性派生 UA、CPU、内存、GPU、语言、时区等 |
| `brand` / `brandVersion` | `Chrome` / `Edge` / `Opera` / `Vivaldi` | 品牌与版本（UA 派生记录） |
| `userAgent` | string | 手动 UA 覆盖（见下方「生效边界」） |
| `cpuCores` | 1..128 | 逻辑核数覆盖 |
| `deviceMemory` | `1` / `2` / `4` / `8` | 内存档位 GB |
| `screenPreset` | `1920x1080` / `2560x1440` / `2048x1152` / `3840x2160` / `3840x2160@2` | 固定屏幕档位（键名是物理档位名，逻辑分辨率分别为 1920×1080@1、2560×1440@1、2048×1152@1.25、2560×1440@1.5、1920×1080@2） |
| `windowWidth` / `windowHeight` / `screenLocation` / `windowX` / `windowY` | 数值 / 锚点枚举 | 窗口外框几何与起始位置 |
| `language` | 如 `en-US`、`de-DE` | `--fingerprint-locale`（提供即视为手动锁定 `languageManual`） |
| `timezone` | IANA 名（如 `Asia/Shanghai`） | `--fingerprint-timezone`（显式给时默认锁定 `timezoneManual`） |
| `autoTimezoneFromProxy` | boolean | 是否按代理出口自动对齐时区（默认 true） |
| `webRtc` | `proxy`（默认）/ `disabled` / `real` | WebRTC 策略 |
| `fingerprintNoise` | boolean | 是否下发裸开关 `--fingerprint-noise`。新建窗口缺省为 `true`；环境变量 `WHORL_KERNEL_NOISE` 优先于它。开启隐藏媒体设备或字体白名单时不能与它同时开启 |
| `maxTouchPoints` / `touchDeviceType` | 0..10 / `auto` `laptop` `tablet` | 触控参数记录 |
| `locationMode` / `latitude` / `longitude` | `ask`（默认）/ `autoIp` / `manual` / `deny` | 地理定位策略与手动坐标 |
| `webGlEnabled` | boolean | false 时 `--disable-webgl` |
| `webGlVendor` / `webGlRenderer` | string | WebGL 字符串记录（见「生效边界」） |
| `startupUrl` | `https://...` 或 `about:blank` | 启动页 |
| `searchEngine` | `google` / `baidu` / `bing` / `yandex` / `duck` | 默认搜索引擎 |
| `headless` | `true` / `false` / `null` | 无头模式（null = 跟随全局） |
| `audioEnabled` / `imagesEnabled` / `ignoreTlsErrors` / `portableCookies` | boolean | 音频静音、图片加载、证书错误忽略、便携 Cookie |
| `group` / `proxyId` / `proxy` | string / 对象 | 分组（id 或名称）；已有代理 id；内联代理对象（自动建/复用并绑定） |
| `extraFields` | object（白名单） | 直写 Window 原生字段；**只允许白名单键**，禁止 `id`/`seq`/`status` 等只读字段 |

---

## 六、重要边界：哪些参数真正改变页面读到的指纹？

MCP 工具**不会把「写进了数据库」误报成「改变了浏览器指纹」**。以当前主线内核 `aliasmode-chromium 159` 为准：

1. **直接进入 Chromium 命令行（原生生效）**：
   `--fingerprint=<seed>`、`--fingerprint-platform=<宿主 OS>`、`--fingerprint-locale`、`--fingerprint-timezone`、`--fingerprint-hardware-concurrency`、`--fingerprint-device-memory`、`--fingerprint-screen-width/height`（来自 `screenPreset`）、`--fingerprint-webrtc-udp`（来自 `webRtc`）、`--fingerprint-noise`（裸开关），以及 `--window-size`/`--window-position`、`--disable-webgl`、`--mute-audio`、`--blink-settings`、`--ignore-certificate-errors` 和代理参数。
2. **仅记录在 Window / 用于派生 Expected 的字段**：
   单独的 `userAgent`、`brand`、`webGlVendor`、`webGlRenderer`、`maxTouchPoints`、`locationMode`（部分）等，**当前参数层不会生成额外的 Chromium `--fingerprint-*` flag**。
   - `preview_fingerprint` 返回的 `launchArgs` 就是**真正启动时会传给内核的参数**，`notes` 会明确指出哪些手动覆盖项不会下发。
   - AI 想换一套真实不同的浏览器指纹，应优先调整 **`seed`**（或 `screenPreset`），而不是只改 `userAgent` 字符串。
3. **数据安全与失败原子性**：
   - 所有写库前都做 `Window.validate` 校验；非法参数返回错误且不修改 store。
   - `dryRun: true` 与 `preview_fingerprint` 不写任何窗口或代理。
   - 所有工具输出都会过滤代理密码。`open_window` 若发现窗口绑定的 `proxyId` 已不存在会拒绝启动，防止无代理直连泄露真实 IP。
4. **出口 IP 变化确认**：`POST /windows/{id}/open` 那条带二次确认的流程主要面向桌面端 UI；MCP 的 `open_window` 走 launcher 直接拉起，不会弹桌面确认框，因此自动化调用时要自己确认当前出口 IP 符合预期。

---

## 七、推荐对话示例

- 「帮我在 Whorl 里新建 3 个 Windows 指纹环境，种子分别用 1001 起递增，屏幕都用 1920x1080，语言德语、时区欧洲/柏林，WebRTC 走代理策略，并绑定这个 SOCKS5 代理：`socks5://user:pass@198.51.100.8:1080`。」
  - AI 会依次调用 `get_capabilities` → `preview_fingerprint` / `create_window(proxy=...)`。
- 「把刚才那个环境的分辨率换成 2560x1440，WebRTC 改成禁用候选，并告诉我实际会下发哪些参数。」
  - AI 调用 `update_window`（检查返回的 `preview.launchArgs`），若环境在运行会提示先 `close_window` 再 `open_window`。
- 「帮我建一个 MiniBlink 内核的窗口跑一下看看。」
  - 前提是本机有 `mb132_x64.dll`；AI 会设 `coreType: "miniblink"`，用 `open_window` 启动。MiniBlink 不支持 `verify_window`（无 CDP）。
- Agent 自动化（需要装好 Chromium 内核）：「打开这个页面，截图并点登录按钮；遇到验证码转人工。」
  - AI 调用 `browser_open` → `browser_navigate` → `browser_snapshot` → `browser_click` → `browser_screenshot`；遇验证码用 `browser_handover_human`。
- 网络抓包与接口分析：「帮我打开这个窗口，抓一下它登录后调用了哪些接口，看看返回了什么数据，导出 HAR 给我。」
  - AI 调用 `browser_open` → `network_capture(action: "start", urlPattern: "*/api/*")` → `browser_navigate` → `network_requests(action: "list")` → `network_requests(action: "getBody", networkId: ...)` → `network_requests(action: "har")` → `network_capture(action: "stop")`。敏感 token、Cookie 会自动打码。

---

## 八、命令行手动验证协议（排障用）

可以直接用任意 JSON 行请求测试（请求与响应均为单行 JSON；通知与服务端协商协议版本为 `2025-03-26`，兼容 `2024-11-05`）：

```powershell
'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"manual","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"preview_fingerprint","arguments":{"seed":42,"screenPreset":"1920x1080"}}}' |
  .\app\core-rs\target\debug\whorl.exe mcp --home "$env:TEMP\whorl-mcp-demo"
```

注意：不要在生产对话里让 AI 把完整带密码的配置文件贴到公开位置；若怀疑密码已暴露，请轮换代理凭据。
