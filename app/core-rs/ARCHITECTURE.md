# Whorl Rust 后端架构（`app/core-rs`）

`app/core-rs` 是 Whorl 的后端 Cargo workspace：20 个 crate，MSRV `1.88`，edition `2024`，协议 `AGPL-3.0-only`。

它会编出两种形态：

- 独立二进制 `whorl`（Windows 为 `whorl.exe`，由 `whorl-cli` 编译）：包含本机 HTTP API、静态 UI 托管、CLI 和 MCP Server，供 CI、无头服务器和自动化使用。它也接受首参数 `CLI`（`whorl CLI ...`，大小写不敏感）作为兼容写法。
- 发布用的统一可执行文件 `Whorl`（Windows 为 `Whorl.exe`）：由 `app/desktop-tauri` 把 Tauri v2 桌面壳、前端和 `whorl-cli` 链进同一个文件。无参数或非 `CLI` 首参数走桌面模式，壳再拉起自身镜像的 `Whorl CLI serve --ipc <endpoint>` 跑后端；`__miniblink-host` 这个内部子命令不带 `CLI` 也会路由进 CLI。发布包里不含独立的 `whorl` sidecar。

## 1. 核心契约

| 项目 | 约定 |
|---|---|
| 加密存储 | `<home>/main-store.json` + `<home>/main-store.key`：AES-256-GCM 信封 `{iv, authTag, data}`（base64，12 字节 nonce，16 字节 tag）。密钥在 Windows 用 DPAPI 保护，在 Unix 用 `0600` 权限。读盘顺序为 `main-store.json` → `.previous` → 空库，跨进程读写由 `<home>/main-store.json.lock` 排它锁串行化 |
| HTTP API | **82 条路由**（`whorl-server/src/router.rs` 中 `ROUTES: [(&str, &str); 82]`，共 **64 个不同 path**）。Axum 只挂一条兜底 `dispatch`，按 `ROUTES` 匹配「方法 + 路径形状」。只有 `/health` 与 `/openapi.json` 免鉴权，其它数据接口（含内嵌 MCP `POST /mcp` / `DELETE /mcp`）要求 `Authorization: Bearer <api-key>`。`GET /openapi.json` 来自 `openapi_spec.json`（56 个 path）再经 `openapi.rs` 的 `enrich` 补 schema。桌面壳走 Windows 命名管道或 Unix Socket（开启「Local API 与 MCP」或设 `WHORL_DESKTOP_HTTP_ADDR` 时额外开端口），独立 `whorl serve` 默认监听 `127.0.0.1:52800` |
| CLI 子命令 | `serve` / `apikey` / `list` / `create` / `open` / `close` / `verify` / `fingerprint` / `persona` / `check` / `explain` / `kernel` / `version` / `detectprobe` / `fpcanvas` / `mcp`，默认特性 `server-runtime` 开启时还含 `sync`。运行时数据在 `<home>/{runtime.json,sessions/,profiles/,trash/,extensions/,kernel/}`；窗口删除默认软删进 `trash/` 压缩暂存（`profile_archive.rs`），不写 `archives/` |
| 指纹派生 | `whorl-fpgen` 用 `splitmix64`（`wrapping_mul`）从整数 `seed` 确定性派生指纹，同一 seed 跨平台得到同一套基准。Windows/Linux 随机屏幕池 `SCREEN_TIERS_DESKTOP` 只含 1080p@1.0、2K@1.0、2048×1152@1.25、2K@1.5、1080p@2.0（不含 900p、768p、1080p@1.25） |
| 屏幕档位 `screenPreset` | 5 个键：`1920x1080`（1920×1080，DPR 1）、`2560x1440`（2560×1440，DPR 1）、`2048x1152`（2048×1152，DPR 1.25）、`3840x2160`（逻辑 2560×1440，DPR 1.5）、`3840x2160@2`（逻辑 1920×1080，DPR 2）。注意 `3840x2160` 是物理 4K 在 150% 缩放下的叫法，CSS 像素宽是 2560。未设预设时从 seed 档位抽取并显式下发 `--fingerprint-screen-width/height` 与 `--force-device-scale-factor`，保证 `window-position`、`window-size`、`availHeight` 用的是同一个屏幕尺寸（`whorl-kernel/src/args.rs`）。宿主设备画像（有 `allowedLocalFonts` 或 `hideMediaDevices`）除外，此时把宿主屏幕写进 `--apostate-profile`，不强加 DPR flag |
| 指纹噪声 `fingerprintNoise` | `whorl-model/src/defaults.rs` 中新建窗口默认 `true`，`whorl-launcher/src/launchargs.rs` 的 `resolve_fingerprint_noise` 先看 `WHORL_KERNEL_NOISE`（`1/true/on/yes` 开，`0/false/off/no` 关），否则用窗口字段。开启时只输出裸参数 `--fingerprint-noise`，关闭时完全不输出（绝不写 `=true`/`=false`，内核按存在性判断） |
| WebRTC 策略 | `webRtcProxy`（默认）省略 `--fingerprint-webrtc-udp` 和 UDP 守卫，由内核 `automatic` 处理；`webRtcDisabled` 下发 `--fingerprint-webrtc-udp=block` 加 UDP 阻断守卫（0 候选）；`webRtcReal` 只在直连时放开，走代理时回落 `block` |
| 出口 IP / 时区 / 语言 | 未手动锁定（`timezoneManual`/`languageManual` 为 false）且 `autoTimezoneFromProxy` 开启时，启动前经 `risk.rs` 探测出口（≤3.5s，走窗口代理）并用 `whorl-consistency::align` 写入 IANA 时区和语言，探测失败不阻断启动。若探测到出口 IP 和上次记录不同且调用方没传 `ignoreRisk` 或 `confirmExitChange`，`POST /windows/{id}/open` 返回 `409 exit_change_confirm`（`routes_windows_runtime.rs`），确认后带 `confirmExitChange: true` 重试，先调 `align_after_exit_confirmed` 对齐时区语言再开窗口。`--fingerprint-locale` 传 `ja-JP,ja` 形式 |
| 有头 / 无头 | `Settings.headless` 默认 `false`（UI 打开默认有头）。手动打开优先级：请求体 `display` > `WHORL_WINDOWS_HEADFUL`（`1`/`0`）> 窗口 `headless` > 全局 `Settings.headless`。CLI `whorl open` 默认无头（`--headful` 覆盖）、`autoOpen` 固定无头、Linux 无可用 `DISPLAY` 时回落无头 |
| 零 CDP 默认 | 默认 `port=0`，不输出 `--remote-debugging-port` / `--enable-automation` / `--no-sandbox`，通过 `whorl-extctl` + MV3 `sw.js` 握手做 fail-closed 就绪校验。只有显式 `--debug-cdp` 才开 CDP |
| 代理与指纹锁 | `Settings.lockProxyFingerprint` 默认 `true`（`lock_guard.rs`）。开启时拦截：改已有窗口 `proxyId`（除非带 `allowProxyChange: true` 临时解锁当前窗口）、改指纹快照字段（`hostGpu`/`hideMediaDevices` 及开启隐藏媒体设备连带的 `fingerprintNoise=false`、`screenPreset=None` 放行）、重置指纹（`regenerate`）、修改/删除被引用代理、改 `PUT /network` 连接参数，以及 MCP 对应操作。统一返回 **HTTP 409**，错误码 `proxy_fingerprint_locked`（MCP 里为 `isError: true`）。出口时区/语言对齐不受拦截 |

## 2. 20 个 crate

| Crate | 职责 |
|---|---|
| `whorl-model` | 核心领域模型（Window / Proxy / Group / Account / Extension / Script / Workspace）、默认值工厂、校验规则（不依赖内部 crate） |
| `whorl-store` | AES-256-GCM 加密存储、DPAPI / Unix 密钥管理、原子写入、`.previous` 备份、跨进程排它锁 |
| `whorl-fpgen` | `splitmix64` 指纹派生器、各 OS 设备/GPU/字体/时区表、屏幕预设定义 |
| `whorl-consistency` | 设备、网络、时区、语言对齐与一致性检查 |
| `whorl-kernel` | `KernelFlavor`（`AliasModeChromium` 和 `MiniBlink`）参数翻译、环境变量、窗口布局、内置内核清单（`159.0.8154.113` 默认，`159.0.8154.34` 兼容）与流式下载 |
| `whorl-miniblink` | MiniBlink 132 宿主（仅 Windows x64）：加载 `mb132_x64.dll`、开窗、设代理/profile、`document-ready` 后注入并回读确认；其它平台报错 |
| `whorl-pool` | 零 CDP 会话池：并发租约、代理健康调度与轮换、临时 profile 生命周期 |
| `whorl-mcp` | 原生 MCP Server（stdio + Streamable HTTP；提供可嵌入宿主的 `StreamableHttpEndpoint`，`whorl-server` 的 `/mcp` 路由与独立 `whorl mcp` 共用）：Agent 控制面 21 个工具 + 指纹参数定义与管理 14 个工具 + 回收站 3 个工具（`list_trash` / `restore_windows` / `purge_trash`）+ 网络抓包 2 个工具（`network_capture` / `network_requests`）+ 模板与相似度 3 个工具（`check_similarity` / `list_templates` / `create_template`），共 43 个，输出统一脱敏；不依赖 `whorl-server` |
| `whorl-inject` | 极薄 native 零 CDP 握手扩展生成、Linux `fcshield` 字体屏蔽（无 JS monkey-patch） |
| `whorl-cdp` | CDP WebSocket 客户端、`/json` 与 `LoadWaiter`（仅用于 `--debug-cdp`、`verify` 和优雅关闭） |
| `whorl-proc` | 跨平台进程与 FFI 封装（Win32 Job Object、`LockFileEx`/`flock`、主屏物理几何、`StdInheritGuard`、无头进程创建属性） |
| `whorl-extctl` | 零 CDP 本机一次性 token 握手控制面 |
| `whorl-proxybridge` | 本地代理认证与转发桥接 |
| `whorl-launcher` | 内核生命周期（`open`/`close`/`reattach`/`adopt_or_open`）、启动参数计划、`runtime.json` 锁、偏好清理、`verify` 读回比对、内核路径解析、回收站 Profile 压缩/还原（`profile_archive.rs`） |
| `whorl-net` | 网络三模式（`direct`/`system`/`relay`）、本地回环 SOCKS5 转发器、代理连通检测 |
| `whorl-extmgr` | zip/crx 扩展解包（防路径穿越和 zip-bomb）与 Chrome 商店下载 |
| `whorl-detectprobe` | 独立指纹探针与第三方 5 站套件（`sites`） |
| `whorl-server` | Axum HTTP API（82 路由，`ROUTES` 分发；`/mcp` 为内嵌 MCP Streamable HTTP 端点，`mcp.rs`）、OpenAPI、鉴权中间件、`lock_guard`、内核下载任务（`kernel_jobs.rs`，暂存/取消/进度）、回收站（`trash.rs`）与窗口模板（`templates.rs`）、`.whorl` 导入导出（`bundle_*`）、静态托管 |
| `whorl-cli` | 顶层 `whorl` 二进制入口、全部 CLI 子命令、MCP 启动入口和 `sync` 命令 |
| `whorl-golden` | golden JSON/文本夹具比对辅助库 |

`whorl-server` 中值得知道的模块：`kernel_jobs.rs` 管理内核下载任务（`JobStage` 阶段进度、`Cancel` 取消令牌，取消时安装链路在检查点返回 `context canceled` 并自行清理 `.part` 与 `.whorl-extract-*` 临时目录，全部就绪后把暂存目录改名替换到目标目录）；`bundle_routes.rs` / `bundle_crypto.rs` 处理 `.whorl` 归档，运行中的窗口导出历史/IndexedDB 等离线数据会被拒绝（409）以防与启动并发冲突。

## 3. 依赖方向（单向无环）

```text
whorl-cli ──► whorl-server ──► whorl-launcher ──► whorl-cdp
    │              │                 │        ──► whorl-proc
    │              │                 │        ──► whorl-extctl / whorl-proxybridge / whorl-inject
    │              │                 │        ──► whorl-kernel ──► whorl-fpgen ──► whorl-model
    │              ├──► whorl-store ─┴──► whorl-model
    │              ├──► whorl-net / whorl-extmgr
    │              └──► whorl-consistency ──► whorl-fpgen
    └──► 以上全部 + whorl-detectprobe + whorl-mcp（MCP 复用 fpgen / consistency / launcher）
```

第三方依赖版本只写在根 `app/core-rs/Cargo.toml` 的 `[workspace.dependencies]`，子 crate 用 `workspace = true`。

## 4. 编码约定

| 项 | 规定 |
|---|---|
| Edition 与 MSRV | `edition = "2024"`，`rust-version = "1.88"`，`rust-toolchain.toml` 跟随 `stable` |
| Unsafe | workspace 默认 `deny`，只有 FFI 模块局部允许，且每处 `unsafe` 必须写 `// SAFETY:` 注释 |
| 错误处理 | 库 crate 用 `thiserror`，`whorl-cli` 用 `anyhow`；非测试代码避免 `unwrap()`/`expect()` |
| 时间与时区 | 持久化时间戳用 Unix 毫秒 `i64`；IANA 时区用 `chrono-tz` 内置数据 |
| JSON 兼容 | 结构体用 `#[serde(default, rename = "...")]`，入参经 `JSON_KEYS` 归一大小写，`null` 列表读盘时归一为空 `Vec` |
| 换行符 | `.gitattributes` 对 `app/core-rs/**` 固定 `eol=lf`，保证 `include_str!` 嵌入模板字节一致 |
| 提交前 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --no-fail-fast --locked`。改指纹相关 crate 还会触发本地 `pre-commit` 的 `verify-benchmark-gate.mjs`（详见根目录 `CONTRIBUTING.md`） |

## 5. 关键运行时设计

1. **不带内置中转节点**：`relay_catalog()` 返回空集合，`default_network_state()` 的 relay 地址为空。用户自配的中转节点正常落盘，由本地回环 SOCKS5 转发器承接。
2. **跨进程状态一致性**：写盘持 `main-store.json.lock` 排它锁并原子替换，坏盘时写路径报错退出而不是覆盖空库。窗口是否存活优先看内存 Session，再核对 `runtime.json` 里的活 PID，避免 CLI `open --detach` 启动的窗口被 `/import` 覆盖 Profile。
3. **非回环代理的 DNS 豁免**：走代理时 `host_resolver_rules` 输出 `MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` 并只对实际代理主机加 `EXCLUDE <proxy-host>`（主机名拒绝通配符和注入字符），防止普通域名 DNS 泄漏又保证代理服务器自己能解析。
4. **Golden 夹具**：`whorl-fpgen`、`whorl-kernel`、`whorl-inject`、`whorl-store`、`whorl-server`、`whorl-consistency`、`whorl-launcher`、`whorl-cdp` 都在各自 `testdata/` 下有离线 golden 文件。改 `router.rs` 或 `openapi_spec.json` 时要同步更新 `testdata/server/openapi.json` 等对应夹具。

## 6. 构建与测试

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
```

需要真实内核、外网（Chrome 商店/代理检测）或已开启 `--debug-cdp` 的集成用例标了 `#[ignore]`，默认单测会跳过，本地装好内核后可按需 `-- --ignored` 单独跑。窗口、代理、备份与升级的回归场景清单见 [docs/regression-cases.md](../../docs/regression-cases.md)。
