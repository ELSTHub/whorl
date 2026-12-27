# Whorl Rust 后端架构与工程契约（`app/core-rs`）

> `app/core-rs` 是 Whorl 的唯一后端实现（Cargo workspace，**20 个 crate**，MSRV `1.88`，edition `2024`，协议 `AGPL-3.0-only`）。
> 早期 Go 参照实现已从仓库移除；本文档记录当前 Rust 工作区的模块划分、依赖方向、代码规范、持久化/接口契约与关键设计决策。

---

## 1. 核心契约与硬约束

| 维度 | 契约说明 |
|---|---|
| **单二进制产物** | `whorl-cli` 编译产出独立后端二进制 `whorl`（Windows 为 `whorl.exe`），集成本机 HTTP API、静态 UI 托管、CLI 管理、指纹验证与内建测试辅助子命令，并接受首参数 `CLI`（`whorl CLI ...`，大小写不敏感）作为统一入口的兼容形式。**发布版**由 `app/desktop-tauri` 将 Tauri v2 桌面壳、内嵌前端与 `whorl-cli` 一起编译为单一可执行文件 `Whorl`（Windows 为 `Whorl.exe`）：无参数/非 `CLI` 首参数为**默认桌面模式**，首参数 `CLI` 为**命令行模式**；桌面壳以自身镜像的 CLI 模式（`Whorl CLI serve --ipc <endpoint>`）启动内嵌后端。发布产物不跟踪进 Git，走 GitHub Releases 或本地构建。 |
| **加密存储格式** | `<home>/main-store.json` + `<home>/main-store.key`：AES-256-GCM 信封 `{iv, authTag, data}`（base64，12 B nonce，16 B tag）；Windows 使用 DPAPI 保护主密钥、Unix 使用 `0600` 权限；加载顺序 `main-store.json` → `.previous` → 空库；跨进程读写由 `<home>/main-store.json.lock` 排它锁串行化。 |
| **HTTP API 契约** | **62 条路由**，其中 `/health` 免鉴权，数据路由校验 `Authorization: Bearer <api-key>`。桌面壳走 Windows 命名管道或 Unix Socket，独立 `whorl serve` 默认监听 `127.0.0.1:52800`。`GET /openapi.json` 覆盖 **47 条路径**，真源在 `whorl-server/src/router.rs`。 |
| **CLI 与磁盘布局** | 提供 `serve` / `apikey` / `list` / `create` / `open` / `close` / `verify` / `check` / `explain` / `fingerprint` / `kernel` / `detectprobe` / `fpcanvas` / `version` 等子命令；运行时数据位于 `<home>/{runtime.json,sessions/,profiles/<id>/,extensions/}`。 |
| **确定性指纹派生** | `whorl-fpgen` 采用 `splitmix64`（`wrapping_mul`）从整型 seed 确定性派生全套基础指纹；同一 seed 在任意平台产出完全一致的基准配置，与会话级抖动严格解耦。Seed 随机屏幕按 OS 分表：Windows/Linux 走 `SCREEN_TIERS_DESKTOP`（仅 1920×1080@1.0、2560×1440@1.0、2048×1152@1.25、2560×1440@1.5、1920×1080@2.0，无 900p/768p/1080p 125%），macOS 走全 Retina 2.0 的 `SCREEN_TIERS_MACOS`。显式屏幕覆盖通过窗口字段 `screenPreset`（`1920x1080`、`2560x1440`、`2048x1152`、`3840x2160`→2560×1440@1.5、`3840x2160@2`→1920×1080@2.0）派生屏幕宽高与 DPR，未设置 `screenPreset` 的窗口按 `seed` 抽取。 |
| **WebRTC 策略映射** | `webRtcProxy`（默认）省略 `--fingerprint-webrtc-udp` 与 UDP 阻断守卫，由内核 `automatic` 按代理 UDP 中继能力决定候选；`webRtcDisabled` 下发 `--fingerprint-webrtc-udp=block` + `--disable-non-proxied-udp` 等 UDP 守卫（0 候选）；`webRtcReal` 仅在直连（非 `proxy_active`）时完全放开，走代理时回落 `block` 防真实 IP 泄漏。 |
| **出口 IP / 时区 / 语言跟随** | `POST /windows/{id}/open`（与 `autoOpen`）在启动内核前，若时区或语言未手工锁定（`timezoneManual` / `languageManual` 为 false 且 `autoTimezoneFromProxy` 开启），先经 `risk.rs` 做短超时（≤3.5s）出口探测（绑代理经代理、直连走直连），再调 `whorl-consistency::align` 写入合法 IANA 时区与对应语言真值表首选项并落盘；探测失败保留窗口原声明值不阻断启动（与 `ipLocationPauseSwitch` 的 fail-closed 归属地闸门相互独立）。内核参数 `--fingerprint-locale` 传 `locale,base` 列表（如 `ja-JP,ja`），避免单传 `ja-JP` 被内核裁成 `ja`。 |
| **有头 / 无头默认口径** | `Settings.headless` 默认 `false`：Windows / macOS 桌面端 UI 打开窗口默认**有头**（macOS 走原生 WindowServer，不读 `DISPLAY`）。手动启动 `POST /windows/{id}/open` 优先级：请求体 `display` 非空 > 环境变量 `WHORL_WINDOWS_HEADFUL`（`1` 有头 / `0` 无头）> 窗口 `headless`（`true` / `false`，`null` 或缺省为跟随全局）> 全局 `Settings.headless`（`resolve_mode_with` → `whorl_launcher::resolve_open_mode`）。CLI `whorl open` 默认无头（需 `--headful` 显式有头）、`autoOpen` 固定无头、Linux 无 `DISPLAY` 或 `DISPLAY` 不可达时自动回落无头。 |
| **零 CDP 安全默认** | 生产启动默认 `port=0`、无 `--remote-debugging-port` / `--enable-automation` / `--no-sandbox`；通过 `whorl-extctl` + 极薄 MV3 `sw.js` native 握手做 fail-closed 启动校验（不注入任何 JS monkey-patch）；CDP 能力仅在显式 `--debug-cdp` 时启用。 |
| **代理与指纹锁定** | `Settings.lockProxyFingerprint` 缺省视为 `true`（`whorl-server/src/lock_guard.rs`）。开启时拦截已有窗口切换 `proxyId`（携带 `allowProxyChange: true` 除外，供窗口表单临时解锁单次保存）、修改指纹快照字段（时区/语言与窗口尺寸不在快照内，`hostGpu`/`hideMediaDevices` 及开启隐藏媒体设备联动的 `fingerprintNoise=false`、`screenPreset=null` 豁免）、`POST /windows/{id}/regenerate`、修改/删除被引用代理、变更 `PUT /network` 连接参数，以及 MCP `update_window` / `browser_open` 代理与指纹覆盖和 `proxy_rotate`；统一返回 `409 proxy_fingerprint_locked`（MCP 返回 `isError: true`）。出口时区/语言对齐不受拦截。 |

---

## 2. 20-Crate 工作区一览

| Crate | 职责 |
|---|---|
| `whorl-model` | 核心领域模型（Window / Proxy / Group / Account / Extension / Script / Workspace）、默认工厂、角色权限常量与校验规则（无内部 crate 依赖） |
| `whorl-store` | AES-256-GCM 加密存储、Windows DPAPI / Unix 密钥管理、原子写盘、`.previous` 备份与跨进程排它文件锁（`main-store.json.lock`） |
| `whorl-fpgen` | `splitmix64` 确定性指纹派生器、多 OS 设备/GPU/字体/时区自洽表 |
| `whorl-consistency` | 设备 / 网络 / 时区 / 语言四线一致性对齐与摘要检查 |
| `whorl-kernel` | `KernelFlavor`（`AliasModeChromium` 原生 persona 参数 + `MiniBlink` 兼容内核）参数翻译、环境变量构造（含 `FONTCONFIG_FILE`）、七锚点窗口布局计算、内核版本清单与流式校验下载 |
| `whorl-miniblink` | MiniBlink 132 宿主（仅 Windows x64）：动态加载 `mb132_x64.dll`、创建真实窗口、原生 UA/代理/profile 目录、`document-ready` 后注入引导脚本并以控制台通道回读确认；非 Windows 返回明确错误 |
| `whorl-pool` | 零 CDP 爬虫会话池：并发租约、代理健康调度与轮换、临时 profile 生命周期 |
| `whorl-mcp` | 原生 MCP Server（stdio + 独立 Streamable HTTP 双传输）：Agent 控制面 18 工具（browser_* / proxy_* / HITL handover）+ 指纹参数定义 14 工具（get_capabilities / preview_fingerprint / create_window / update_window / open_window / verify_window 等）；凭据统一脱敏过滤 |
| `whorl-inject` | 极薄 native 零 CDP 握手扩展构建（`write_native_extension` / `write_native_handshake_extension`）、Linux fontconfig 字体屏蔽（`fcshield`）、只读字体探针模板与时区工具（无任何 JS monkey-patch 脚本） |
| `whorl-cdp` | 异步 Chrome DevTools Protocol WebSocket 客户端、`/json` 端点与 `LoadWaiter`（仅用于 `--debug-cdp`、verify 与优雅关闭，不做暂停点脚本注入） |
| `whorl-proc` | 跨平台进程与系统 FFI 封装（Win32 Job Object、`LockFileEx`/`flock`、`EnumDisplaySettingsW` 主屏物理几何、`StdInheritGuard`、端口探测与分配） |
| `whorl-extctl` | 生产零 CDP 本机一次性 token 握手控制面（配合 MV3 `sw.js` + `bridge.js` 做 fail-closed 就绪校验） |
| `whorl-proxybridge` | 本地代理认证与转发桥接辅助模块 |
| `whorl-launcher` | 内核进程生命周期（`open` / `close` / `reattach` / `adopt_or_open`）、`PlanLaunch` 扩展参数（仅通过 `--load-extension` 加载握手扩展与用户扩展，不再用白名单参数禁用其它扩展，支持窗口内手动安装 Chrome Web Store 扩展）、`runtime.json` 跨进程锁、偏好设置清理、`verify` 读回比对与内核路径解析 |
| `whorl-net` | 网络三模式（`direct` / `system` / `relay`）、本地回环 SOCKS5 两跳转发器与代理连通性检测 |
| `whorl-extmgr` | zip / crx 扩展解包（路径穿越与 zip-bomb 防护）及 Chrome Web Store 下载 |
| `whorl-detectprobe` | 独立于注入层的 8 项启发式指纹自评探针 + 第三方检测站套件（`sites`） |
| `whorl-server` | 基于 Axum 的本机 HTTP API（62 路由）、OpenAPI 生成、Bearer 鉴权中间件与静态前端托管 |
| `whorl-cli` | 顶层二进制 `whorl`，汇总全部 CLI 子命令与服务启动入口 |
| `whorl-golden` | 测试用金标准（golden fixture）JSON/文本比对辅助库（各 crate 的 `testdata/`） |

---

## 3. 依赖方向（严格单向无环）

```text
whorl-cli ──► whorl-server ──► whorl-launcher ──► whorl-cdp        ──► (tokio-tungstenite)
    │              │                 │        ──► whorl-proc       ──► (windows / libc)
    │              │                 │        ──► whorl-extctl
    │              │                 │        ──► whorl-proxybridge
    │              │                 │        ──► whorl-inject     (fcshield / 原生握手扩展 / chrono-tz)
    │              │                 │        ──► whorl-kernel ──► whorl-fpgen ──► whorl-model
    │              ├──► whorl-store ─┴──► whorl-model
    │              ├──► whorl-net / whorl-extmgr
    │              └──► whorl-consistency ──► whorl-fpgen
    └──► 以上全部 + whorl-detectprobe
```

- 同步核心 crate：`whorl-model`、`whorl-fpgen`、`whorl-kernel`、`whorl-inject`、`whorl-store`、`whorl-consistency`、`whorl-extmgr`、`whorl-golden`。
- 异步运行时 crate：`whorl-cdp`、`whorl-proc`、`whorl-extctl`、`whorl-proxybridge`、`whorl-launcher`、`whorl-net`、`whorl-server`、`whorl-detectprobe`、`whorl-miniblink`、`whorl-pool`、`whorl-mcp`、`whorl-cli`。
- 第三方依赖统一在根 `app/core-rs/Cargo.toml` 的 `[workspace.dependencies]` 声明版本，各成员 crate 仅使用 `{ workspace = true }`。

---

## 4. 代码与工程约定

| 项 | 规定 |
|---|---|
| **Edition & MSRV** | `edition = "2024"`，`rust-version = "1.88"`（工作区使用了 1.88 稳定的 let-chain 语法）；`rust-toolchain.toml` 跟随 `stable` |
| **Unsafe 策略** | 工作区默认 `unsafe_code = "deny"`；仅平台 FFI 模块（如 `whorl-proc` 与 Windows DPAPI 路径）允许显式 `#![allow(unsafe_code)]`，且每处 `unsafe` 块必须附 `// SAFETY:` 注释 |
| **错误处理** | 库 crate 使用 `thiserror` 导出结构化错误枚举；`whorl-cli` 使用 `anyhow`；库代码禁止随意 `unwrap()`/`expect()`（测试除外） |
| **时间与时区** | 持久化时间戳为 Unix 毫秒 `i64`；IANA 时区计算内嵌 `chrono-tz`，不依赖宿主系统 tzdata |
| **JSON 兼容** | 结构体使用 `#[serde(default, rename = "...")]`，入参层通过 `*::JSON_KEYS` 归一键名大小写，读盘将 `null` 列表归一为空 `Vec` |
| **换行符约定** | 根 `.gitattributes` 对 `app/core-rs/**` 固定 `eol=lf`（DER 夹具标记为 binary），确保 `include_str!` 嵌入的 JS 模板在不同平台字节一致 |
| **提交前门禁** | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --no-fail-fast --locked` |

---

## 5. 关键运行时设计决策

1. **零内置中转节点（安全与开源脱敏）**：
   - `relay_catalog()` / `relay_ids()` 返回空集合，`lookup_relay()` 恒为 `None`，`default_network_state()` 为 `mode = system` 且 relay 主机/端口为空。
   - 用户显式配置的自定义中转节点（`id` / `host` / `port` / `protocol` / `username`）正常落盘并由本地回环 SOCKS5 转发器承接；二进制与前端均不包含任何第三方节点地址或凭据。
2. **跨进程状态一致性**：
   - `whorl-store` 每次写操作持 `<home>/main-store.json.lock` 排它锁并原子落盘；写路径 `load_checked()` 遇坏盘直接报错不覆盖，只读路径 `load_or_last_good()` 在极端损坏时保护调用方不误读空库。
   - 窗口存活判定优先读内存 Session、回退核验 `runtime.json` 中活 PID，确保 CLI `open --detach` 启动的窗口也能被 HTTP API 正确识别（避免 `/import` 覆盖运行中的 profile，并让 RPA 按实际存活态执行）。
3. **非回环上游代理的 DNS 规则豁免**：
   - `whorl-kernel/src/args.rs` 的 `host_resolver_rules` 在使用代理时输出 `MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` 并仅对**实际代理主机**追加 `EXCLUDE <proxy-host>`（校验并拒绝含通配符或注入字符的主机名），确保代理隧道本身可解析而不泄漏普通站点 DNS。
4. **Golden 夹具测试（`whorl-golden`）**：
   - 各核心 crate（`whorl-fpgen`、`whorl-kernel`、`whorl-inject`、`whorl-store`、`whorl-server`、`whorl-consistency`、`whorl-launcher`、`whorl-cdp`）在 `crates/<crate>/testdata/` 保留离线回归夹具，确保重构不破坏 wire 契约与确定性指纹输出。

---

## 6. 本地构建与测试命令

```powershell
# 在仓库根目录执行
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
```

> 依赖真实 `aliasmode-chromium 159` 内核、外网下载（Chrome Web Store / 代理检测）或已启动 `--debug-cdp` 端口的集成用例标记为 `#[ignore]`，默认离线单测自动跳过；配置本地内核后可按需运行单条 `--ignored` 用例。
