# Whorl MCP 服务（Agent 控制面 + AI 定义指纹参数）

Whorl 在 `whorl-mcp` crate 中原生内置了 **Model Context Protocol（MCP）** 服务器，通过 `whorl mcp` 子命令启动，集成在 `whorl` 单二进制里（不依赖外部 MCP SDK）。同一个 MCP 服务同时提供两套能力，共 **32 个工具**：

1. **Agent 控制面（18 个，`browser_*` / `proxy_*`）**：零 CDP 控制扩展驱动的浏览器操作——会话租约、导航、A11y/DOM 快照、ref 点击/输入/按键、截图、Cookie/下载、代理健康与轮换、人机协同（HITL）在无头/有头之间交接。
2. **指纹参数定义与验收（14 个，`get_capabilities` / `preview_fingerprint` / `create_window` 等）**：用语义化参数定义、预览、校验、保存、修改、启动与验收指纹环境；写库前统一经 `whorl_fpgen` 派生、`whorl_consistency` 对齐与 `Window::validate` 校验，并返回真实下发内核的 `launchArgs`。

无需先手动运行 `whorl serve`：MCP 直接读写同一个本地加密存储（`main-store.json`），与 HTTP 服务、桌面端和 Web UI 共享环境数据。（需要 HTTP 端并发/流式接入时也可用 `whorl mcp --http 127.0.0.1:52801` 走 Streamable HTTP 传输。）

---

## 一、构建与快速自检

```powershell
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
.\app\core-rs\target\release\whorl.exe mcp --help
```

`whorl mcp` 参数：

| 参数 | 说明 |
|---|---|
| `--home <DIR>` | 覆盖 `WHORL_HOME` 数据目录 |
| `--http <ADDR>` | 开启独立 Streamable HTTP 监听（如 `127.0.0.1:52801`，端点 `/mcp`）；省略则走 stdio |
| `--max-concurrency <N>` | 爬虫池最大并发会话数（默认 4） |
| `--warm-size <N>` | 预热空闲会话目标数（默认 0） |
| `--token <TOKEN>` | HTTP 模式可选 Bearer 鉴权（env `WHORL_MCP_TOKEN`） |
| `--ip-pause` | 启用运行期代理漂移自动暂停 |

---

## 二、接入 AI 客户端（stdio 配置）

MCP 服务器通过 **标准输入/输出** 与客户端通信（stdout 只输出 JSON-RPC 消息，诊断信息写 stderr，绝不污染协议流）。默认数据目录按 Whorl 标准规则解析（`--home` > `WHORL_HOME` > 便携模式 > 系统目录）；建议通过 `--home` 显式指向与桌面端/CLI 一致的数据目录。

协议版本默认协商 **MCP 2025-03-26**，兼容旧客户端声明的 **2024-11-05**。

### 1. Claude Desktop

编辑 `%APPDATA%\Claude\claude_desktop_config.json`（macOS：`~/Library/Application Support/Claude/claude_desktop_config.json`）：

```json
{
  "mcpServers": {
    "whorl": {
      "command": "C:\\path\\to\\whorl.exe",
      "args": ["mcp", "--home", "C:\\path\\to\\whorl\\data"],
      "env": {
        "WHORL_MINIBLINK_DLL": "C:\\path\\to\\mb132_x64.dll"
      }
    }
  }
}
```

保存后重启 Claude Desktop，在工具列表里应能看到 `whorl` 下的 32 个工具。

### 2. Cursor / Windsurf / 其它兼容 stdio 的 MCP 客户端

在 MCP 配置（Cursor 为 `.cursor/mcp.json` 或全局 `~/.cursor/mcp.json`）中加入同样结构即可。

- `env` 为可选。只有要用 **MiniBlink 内核** 时才需要 `WHORL_MINIBLINK_DLL`（或把 `mb132_x64.dll` 放到 `<home>/kernel/<目录>/`）。
- 用 **aliasmode-chromium（`chrome`）** 启动真实浏览器前，需已安装 Chromium 内核（`whorl kernel install 159.0.8154.113` 或 `WHORL_KERNEL` 指定）；`preview_fingerprint`、`create_window` 等参数定义类工具不依赖本地已装内核。
- Agent 控制面工具（`browser_open/navigate/snapshot/...`）需要可用的 Chromium 内核与爬虫池；遇到验证码可调用 `browser_handover_human` 转人工，或 `proxy_rotate` 轮换代理。注意：`settings.lockProxyFingerprint` 默认开启，开启期间 `update_window` 改代理或指纹参数、对已有窗口调用 `browser_open` 时覆盖不同的 `proxyId` 或指纹参数、以及 `proxy_rotate` 都会被拒绝（`isError: true`），需先在桌面端「系统设置 → 常规偏好」关闭该开关；改名等非指纹/非代理修改不受影响。
- 也可选 `whorl mcp --http 127.0.0.1:52801 --token <TOKEN>` 走 Streamable HTTP（`/mcp` 端点），便于远程/多客户端共用。

---

## 三、工具一览（32 个）

### A. 指纹参数定义与管理（14 个）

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
| `create_window` | 创建环境。支持 `dryRun: true`（只试算，不落库不建代理）与 `count` 批量（`seed` 递增，上限 50）。内联 `proxy` 自动创建或复用同地址代理。 |
| `update_window` | 局部更新（只传 `patch` 想改的字段）。`regenerateFromSeed: true` + `seed` 可按新种子重派生整套指纹。运行中修改指纹字段会返回 `needsRestart: true`。默认开启的「禁止切换代理与指纹」会拦截代理/指纹字段变更。 |
| `delete_window` | 删除环境（先尝试关闭运行实例）。默认保留 profile 目录；`removeProfile: true` 才删除。 |
| `create_proxy` | 新建代理（`http`/`https`/`socks5`/`socks4`，入参校验同 HTTP API）。 |
| `create_group` | 新建分组（同名幂等）。 |

**运行与验收**

| 工具 | 作用 |
|---|---|
| `open_window` | 真实拉起环境（后台运行并等待注入/宿主就绪）。支持 `headless` 覆盖与 `debugCdp`；MiniBlink 内核走内置宿主分支。 |
| `close_window` | 关闭环境并清理运行记录（幂等）。 |
| `verify_window` | **仅 `chrome` 内核**：临时拉起 → CDP 读回真实指纹 → 与期望比对硬指标 → 关闭临时实例，返回 `pass`/`hardPass`/`hardFail` 与失败项。MiniBlink 会明确返回不支持（无 CDP）。 |

### B. Agent 控制面（18 个，远端团队提供）

| 类别 | 工具 |
|---|---|
| 会话池 | `browser_open`、`browser_close`、`browser_pool_stats`、`browser_list_windows` |
| 导航与页面感知 | `browser_navigate`、`browser_tabs`、`browser_wait`、`browser_snapshot` |
| 页面交互 | `browser_click`、`browser_type`、`browser_press_key`、`browser_screenshot` |
| Cookie / 下载 | `browser_cookies`、`browser_downloads` |
| 代理风控 | `proxy_list_health`、`proxy_rotate` |
| 人机协同 | `browser_handover_human`、`browser_handover_resume` |

`browser_handover_human` 默认把切换后的有头窗口置前。传入 `noActivate: true` 可请求最小化启动，同时恢复原 Profile 和标签页。通过 `open_window` 或 `browser_open` 新开有头窗口时，也可传入 `headless: false` 与 `noActivate: true`。

Windows 已使用 AliasMode Chromium 159 实测 `open_window` 后台启动和 `browser_handover_human` 后台移交。两条路径中窗口均处于最小化状态，采样期间前台进程保持不变，CDP 端口为 0。

MCP Resources：`whorl://guide/agent`（Agent 控制面指南）、`whorl://guide/profile`、`whorl://fingerprint-schema`、`whorl://capabilities`。所有工具输出与错误在返回前统一经凭据脱敏过滤（代理密码、API Key、主密钥路径等不会回传给 AI 客户端）。

---

## 四、AI 可用的指纹参数（高层语义字段）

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
| `screenPreset` | `1920x1080` / `1536x864` / `2560x1440` / `3840x2160` | **直接下发 `--fingerprint-screen-width/height` 的屏幕档位** |
| `windowWidth` / `windowHeight` / `screenLocation` / `windowX` / `windowY` | 数值 / 锚点枚举 | 窗口外框几何与起始位置 |
| `language` | 如 `en-US`、`de-DE` | `--fingerprint-locale`（提供即视为手动锁定 `languageManual`） |
| `timezone` | IANA 名（如 `Asia/Shanghai`） | `--fingerprint-timezone`（显式给时默认锁定 `timezoneManual`） |
| `autoTimezoneFromProxy` | boolean | 是否按代理出口自动对齐时区（默认 true） |
| `webRtc` | `proxy`（默认）/ `disabled` / `real` | WebRTC 策略 |
| `fingerprintNoise` | boolean | `aliasmode` `--fingerprint-noise` 裸开关 |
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

## 五、重要边界：哪些参数真正改变页面读到的指纹？

MCP 工具**不会把「写进了数据库」误报成「改变了浏览器指纹」**。以当前主线内核 `aliasmode-chromium 159` 为准：

1. **直接进入 Chromium 命令行（原生生效）**：
   `--fingerprint=<seed>`、`--fingerprint-platform=<宿主 OS>`、`--fingerprint-locale`、`--fingerprint-timezone`、`--fingerprint-hardware-concurrency`、`--fingerprint-device-memory`、`--fingerprint-screen-width/height`（来自 `screenPreset`）、`--fingerprint-webrtc-udp`（来自 `webRtc`）、`--fingerprint-noise`（裸开关），以及 `--window-size`/`--window-position`、`--disable-webgl`、`--mute-audio`、`--blink-settings`、`--ignore-certificate-errors` 和代理参数。
2. **仅记录在 Window / 用于派生 Expected 的字段**：
   单独的 `userAgent`、`brand`、`webGlVendor`、`webGlRenderer`、`maxTouchPoints`、`locationMode`（部分）等，**当前参数层不会生成额外的 Chromium `--fingerprint-*` flag**。
   - `preview_fingerprint` 返回的 `launchArgs` 就是**真正启动时会传给内核的参数**，`notes` 会明确指出哪些手动覆盖项不会下发。
   - AI 想换一套真实不同的浏览器指纹，应优先调整 **`seed`**（或 `screenPreset`），而不是只改 `userAgent` 字符串。
3. **数据安全与失败原子性**：
   - 所有写库前都做 `Window.validate` 校验；非法参数返回错误且**不修改 store**。
   - `dryRun: true` 与 `preview_fingerprint` 不写任何窗口或代理。
   - 所有工具输出都会过滤代理 `password`；`open_window` 若发现窗口绑定的 `proxyId` 已不存在会拒绝无代理启动，防止泄露真实 IP。Agent 控制面工具输出同样经过统一的凭据脱敏。

---

## 六、推荐对话示例

- 「帮我在 Whorl 里新建 3 个 Windows 指纹环境，种子分别用 1001 起递增，屏幕都用 1920x1080，语言德语、时区欧洲/柏林，WebRTC 走代理策略，并绑定这个 SOCKS5 代理：`socks5://user:pass@198.51.100.8:1080`。」
  - AI 会依次调用 `get_capabilities` → `preview_fingerprint` / `create_window(proxy=...)`。
- 「把刚才那个环境的分辨率换成 2560x1440，WebRTC 改成禁用候选，并告诉我实际会下发哪些参数。」
  - AI 调用 `update_window`（检查返回的 `preview.launchArgs`），若环境在运行会提示先 `close_window` 再 `open_window`。
- 「帮我建一个 MiniBlink 内核的窗口跑一下看看。」
  - 前提是本机有 `mb132_x64.dll`；AI 会设 `coreType: "miniblink"`，用 `open_window` 启动。MiniBlink 不支持 `verify_window`（无 CDP）。
- Agent 自动化（需要装好 Chromium 内核）：「打开这个页面，截图并点登录按钮；遇到验证码转人工。」
  - AI 调用 `browser_open` → `browser_navigate` → `browser_snapshot` → `browser_click` → `browser_screenshot`；遇验证码用 `browser_handover_human`。

---

## 七、命令行手动验证协议（排障用）

可以直接用任意 JSON 行请求测试（请求与响应均为单行 JSON；通知与服务端协商协议版本为 `2025-03-26`，兼容 `2024-11-05`）：

```powershell
'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"manual","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"preview_fingerprint","arguments":{"seed":42,"screenPreset":"1920x1080"}}}' |
  .\app\core-rs\target\debug\whorl.exe mcp --home "$env:TEMP\whorl-mcp-demo"
```

注意：不要在生产对话里让 AI 把完整带密码的配置文件贴到公开位置；若怀疑密码已暴露，请轮换代理凭据。
