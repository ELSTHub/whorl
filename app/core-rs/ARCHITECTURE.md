# Whorl Rust 移植 — 架构与协作契约

> 分支 `rust-port`。Go 实现（`app/core/`，18 包 / 40k 行）是**参照实现**，Rust 工作区（`app/core-rs/`）
> 是目标实现。本文是所有并行开发者的唯一契约来源；改契约先改本文。

## 1. 目标与硬约束

| 项 | 约束 |
|---|---|
| 目标 | 用 Rust 重写 Go 后端全部 18 个包，产出同名二进制 `whorl` |
| **store 兼容** | 读写现有 `data/main-store.json` + `main-store.key`：AES-256-GCM 信封 `{iv, authTag, data}`（三段 base64，12 B nonce，16 B tag），加载顺序 json → `.previous` → 空库；143 个 json 字段名逐字一致 |
| **HTTP 兼容** | 94 条路由（`grep -c "m.HandleFunc" app/core/internal/server/server.go`）的方法 / 路径 / 状态码 / 错误码 / 响应形状 / 请求头语义不变；`GET /openapi.json` 覆盖 67 paths |
| **CLI 兼容** | 子命令 `serve --port --home`、`apikey --home` 等 14 个；磁盘布局 `runtime.json` / `sessions/` / `profiles/<id>/` / `whorl-inject-ext/` |
| 指纹可复现 | `fpgen` 的 PRNG 是 **splitmix64**（`fpgen.go:98`），Rust 用 `wrapping_mul` 逐位复刻；同 seed 派生值逐位相同 |
| 注入脚本 | 生成产物与 Go 版**字节一致**（经过 8 轮红队验证，不允许"等价改写"） |
| 内部自由 | crate 内部结构、命名、模块划分可自由设计，不受 Go 文件划分约束 |

## 2. 包映射与体量（Go impl 行数 → Rust crate）

| Go 包 | 行数 | Rust crate | 所有者（第一轮） |
|---|---|---|---|
| `internal/model` | 1171 | `whorl-model`（struct 由 `tools/gen-model.mjs` 生成；常量 / 方法手写） | lead（已生成）→ `model-store` |
| `internal/store` | 1876 | `whorl-store` | `model-store` |
| `internal/fpgen` | 2603 | `whorl-fpgen` | `fpgen-kernel` |
| `internal/kernel` | 2771 | `whorl-kernel` | `fpgen-kernel` |
| `internal/inject` | 7152 | `whorl-inject` | `inject` |
| `internal/launcher`（cdp.go / cdphttp.go） | ~600 | `whorl-cdp` | `cdp-proc` |
| `internal/launcher`（job / sysproc / filelock / extlock / portalloc / runtime_*） | ~3000 | `whorl-proc` | `cdp-proc` |
| `internal/launcher`（其余：launcher.go / verify.go / adopt / selfcheck / extinject / prefs / proxyauth / kernelpath …） | ~5200 | `whorl-launcher` | 第二轮 |
| `internal/server` | 9903 | `whorl-server` | `server` |
| `internal/relay` + `netroute` + `proxy` | 1085 | `whorl-net` | `net-mail-ext` |
| `internal/mail` | 896 | `whorl-mail` | `net-mail-ext` |
| `internal/extmgr` | 776 | `whorl-extmgr` | `net-mail-ext` |
| `internal/rpa` | 959 | `whorl-rpa` | 第二轮（依赖 whorl-cdp） |
| `internal/consistency` | 218 | `whorl-consistency` | `fpgen-kernel`（第二优先） |
| `internal/detectprobe` | 515 | `whorl-detectprobe` | 第二轮 |
| `internal/tzdata` | 14 | 不建 crate：直接用 `chrono-tz` | — |
| `cmd/whorl` | 1624 | `whorl-cli`（`[[bin]] name = "whorl"`） | 第二轮 |
| `cmd/mailmock` / `fpcanvas` / `detectprobe` | 229 | 并入 `whorl-cli` 的子命令或 `examples/` | 第二轮 |

## 3. 依赖方向（只允许向下依赖）

```
whorl-cli ──► whorl-server ──► whorl-launcher ──► whorl-cdp ──► (tokio-tungstenite)
    │              │                 │      ──► whorl-proc   ──► (windows / libc)
    │              │                 │      ──► whorl-inject  ──► whorl-kernel ──► whorl-fpgen ──► whorl-model
    │              │                 │                                    (chrono-tz)
    │              ├──► whorl-store ─┴──► whorl-model
    │              ├──► whorl-net / whorl-mail / whorl-extmgr / whorl-rpa ──► whorl-cdp
    │              └──► whorl-consistency ──► whorl-fpgen
    └──► 以上全部
```

- `whorl-model` 不依赖任何内部 crate；`whorl-fpgen` / `whorl-kernel` / `whorl-inject` / `whorl-store` / `whorl-consistency` / `whorl-extmgr` / `whorl-mail` 是**同步** crate（不引 tokio）。
- 需要异步的只有 `whorl-cdp` / `whorl-proc` / `whorl-launcher` / `whorl-server` / `whorl-net` / `whorl-rpa` / `whorl-cli`。
- 新增第三方依赖：只改根 `Cargo.toml` 的 `[workspace.dependencies]`（通知 lead），crate 里只写 `xxx = { workspace = true }`。

## 4. 代码约定

| 项 | 规定 |
|---|---|
| edition | 2024；`unsafe_code = "deny"`，仅 `whorl-proc`（Win32 Job Object / LockFileEx）允许，必须带 `// SAFETY:` 注释并在 lib.rs 顶部 `#![allow(unsafe_code)]` |
| 错误 | 每个 crate 一个 `#[derive(thiserror::Error)] pub enum XxxError`；`whorl-cli` 用 `anyhow`；库代码不 `unwrap`/`expect`（测试除外） |
| 时间 | Go 的 `CreatedAt/UpdatedAt/LastOpenAt` 是 unix 毫秒 `int64` → `i64`，用 `std::time::SystemTime`；时区名 → `chrono_tz::Tz`（IANA，内嵌数据库，对应 Go 的 `time/tzdata`） |
| JSON | 结构体 `#[serde(default, rename = "...")]`（已生成）；**比对按解析后的值**（Go 会把 `<>&` 转义、`1.0` 写成 `1`，serde_json 不转义、写 `1.0`，两者等价） |
| 日志 | `tracing`，字段名与 Go 日志里的键一致，便于影子运行时对照 |
| 格式 | 提交前 `cargo fmt -p <crate>`；`cargo clippy -p <crate> --all-targets` 无 error |
| MSRV / 工具链 | workspace `rust-version = "1.88"`（edition 2024 的 let-chain 在 1.88 稳定，工作区 29 处 `&& let` 依赖它）；`rust-toolchain.toml` 跟随 `stable`（本机实测 rustc / cargo 1.100.1），不钉死版本号 |
| ID 生成 | 与 Go 同算法（`win_<hex>_0001` 等，见 `model.go` / `server.go` 的 `newID`），随机源用 `getrandom` |
| 不做 | 第一轮并行移植不改 Go 业务源码（只允许在对应 Go 包里新增 `export_golden_test.go`）。2026-12-21 收尾验收只修了 3 个 Go 测试文件的 Windows 兼容；不 commit；不碰别人的 crate |

## 5. golden 协议（契约怎么验）

1. Go 侧：在 `app/core/internal/<pkg>/` 新增 `export_golden_test.go`，提供 `TestExportGolden`，
   仅当 `WHORL_GOLDEN_OUT` 非空时把真实输出写到该目录（JSON 用 `encoding/json`，文本原样）。
2. Rust 侧：在 crate 的 `tests/` 里 `whorl_golden::assert_json(dir, "fpgen/seed-880303-win.json", &actual)`
   或 `assert_text(dir, "inject/seed-1.js", &js)`。
3. 夹具路径：`app/core-rs/crates/<crate>/testdata/`（根 `.gitignore` 已放行 `**/testdata/**`）。
4. 禁止 `WHORL_GOLDEN_UPDATE=1` 生成的夹具直接提交 —— 必须来自 Go 导出，否则是自己和自己比。
5. 夹具覆盖至少：fpgen（3 个 seed × 3 OS）、kernel ArgsCore/ArgsCompat（同上 9 组）、inject（9 组）、
   store（一组含全部集合的 Data 加解密往返 + 用 Go 写的密文能被 Rust 解开）。
6. 单独导出的夹具：`inject/fc/shuffle-allocate-seed19.json` 由 `TestExportGoldenFcShuffleAllocate` 写
   （真走 `FcShuffle(probe, 19)` → `FcAllocate`，形状 `{"assigned":[...],"dropped":[...]}`）。
   跑完整 `TestExportGolden` 之后**必须**再跑一次这个函数，否则该文件会被旧的未打乱版本覆盖
   （Rust 侧 `golden_fc.rs` 会因形状不同直接失败，不会静默通过）。

## 6. 并行协作规则

- 每个代理只写自己名下的 crate 目录与对应 Go 包的 `export_golden_test.go`。
- 需要改 `whorl-model`（加常量 / 方法 / 改生成规则）→ 发消息给 lead，不直接改。
- `cargo` 共用 `target/`，遇到 "Blocking waiting for file lock" 是正常的，等待即可；不要用 `CARGO_TARGET_DIR` 另起目录。
- 开发机 Windows，shell 是 pwsh；Go 1.24.13 / cargo 1.100.1 / node 24 都在 PATH。
- 完成报告固定格式：`crate` / 新增文件 / Rust 行数 / `cargo test -p` 结果（通过数）/ golden 覆盖清单 / 与 Go 的已知差异 / 未完成项。

## 7. 状态

### 7.1 已完成（`cargo test` 复核通过）

> 计数口径：每行是该 crate `cargo test -p <crate>` 的 **passed 总数**（golden 用例已含在内）。
> 同一 crate 只保留一行——新一轮的数字覆盖旧一轮，**不要把两轮相加**。

| crate | 测试（passed） | 备注 |
|---|---|---|
| `whorl-model` | 3 + 30 | 结构体生成 + 手写 validate / defaults / roles / relay 目录 / ids |
| `whorl-store` | 5 golden + 29 | AES-256-GCM 信封双向互认（Go↔Rust），`update` / `try_update` 语义 |
| `whorl-fpgen` | 7 + 11 golden | splitmix64 逐位复刻；21 个 Go 导出夹具 |
| `whorl-kernel` | 35（`golden.rs` 10 + `download.rs` 25） | args_core / args_compat / env / 七锚点 / manifest 的 10 份 golden；第二轮补齐 `download.rs`（fetch / extract_archive / install / integrity_of / expected_digest / version_from_meta，25 个用例 + 4 份 Go 导出夹具） |
| `whorl-consistency` | 8 golden | align / summarize |
| `whorl-inject` | 138（`golden.rs` 27 + `golden_fc.rs` 7 + `port.rs` 104，**无 ignored**） | JS 模板 8 个逐字节抽自 Go；23 组脚本/配置/预览逐字节相等；Go 侧 inject 单测全部落成可执行断言（canvas 20 / fonts_touch 10 / fcshield 27 / 其余），Go 侧本来就不跑 JS 引擎，原两条 `#[ignore]` 空桩已删 |
| `whorl-net` | 50 + 14 | relay 两跳 / netroute 三模式 / proxy |
| `whorl-mail` | 32 + 5 | IMAP + mock + TLS insecure |
| `whorl-extmgr` | 29 | zip/crx 解包 / 穿越拒绝 / Web Store 下载（本地 mock） |
| `whorl-cdp` | 3 + 28 + 1 golden（1 ignored） | 假 CDP 服务端到端；`inject.rs` 暂停点注入 / fallback / auto-attach（FFI 无）；真内核 smoke 需 vendor 内核 |
| `whorl-proc` | 15 | Job Object 杀树 / 端口分配与 PortGuard / FileLock / DirLock / cmdline / port_owner_pid；Unix 分支未在 Windows 上编译验证 |
| `whorl-launcher` | 77（主流程 75 + 2 golden） | `open.rs` Open/Close/CloseOwned/Reattach/adopt_or_open/remove_runtime_if；`verify.rs` 41 行探针表 + compare/summarize（hard_total=14）；`selfcheck.rs` / `extinject.rs` / `proxyauth.rs` / `markerprobe.rs`；runtime 接 `whorl-proc::FileLock`。规划层的 58 个用例已被主流程覆盖（`plan_launch` 6 份 Go 导出 golden 仍在），不与主流程相加。真内核 smoke 未跑 |
| `whorl-server`（第二轮） | 133 + 8 ignored | **94/94 路由全部实现**（第一轮 30 + accounts 11 + extensions 8 + mail 6 + agent 2 + scripts/runs 10 + network/sync/apiKey 6 + export/import 4 + updates 2 + kernel 5 + proxies import/check 2 + arrange 1 + risk 2 + regenerate 1 + windows runtime 4）；open/close/args/verify 真接 `whorl-launcher`；`/kernel/*` 目前走 server 侧 `kernel_jobs.rs`，待 `whorl-kernel` 的 `fetch/install/integrity_of` 落地后切过去 |
| `whorl-cli` | 36（**数字待复核**：并行修复在途，实测曾为 38） | 14 子命令 + `version` / `help` / `detectprobe`；与 Go 实机对照通过（`fingerprint` 逐字节、`inject` 归一化随机量后零 mismatch）。`kernel install` 已接真实 `whorl_kernel::install`；待接：`open --detach`、`serve --ui` 静态托管 |
| `whorl-detectprobe` | 31 + 1 ignored | 整包 + `cli::main_with_args`；probe.js SHA-256 与 Go 一致 |
| `whorl-rpa` | 26 + 1 ignored | 自包含 CDP 客户端、Runner 全步骤、Fill/DetectLoginForm、CapturePNG |

### 7.2 复核口径与真实内核验收（2026-12-21 晚）

评审前按 [§7.4](#74-验收记录2026-12-21-晚) 的命令重跑；§7.1 是各轮开发清单，**不把旧表中的数字累加，也不把 ignored 当作通过**。
未提交改动用 `git diff` / `git diff --cached` 查看；工作区不应再有 CRLF 导致的假修改或并行修复残留。

### 7.3 已接受的与 Go 的差异（移植时记录，不改行为）

- **JSON**：Go `nil` slice 落盘 `null`，Rust `Vec` 写 `[]`（`null_to_empty` 读入兼容；golden 比对按值归一）。Go 会把 `<>&` 转义；`float64` 整值文本用 `whorl_inject::gofmt` 与 Go 对齐（`ff6561b` 起的 wire 规则），store 序列化仍走原生 serde。Go 反序列化键名不区分大小写，serde 区分——入参层用 `*::JSON_KEYS` + `canonicalize_keys` 归一。
- **store**：Rust `Store` 不缓存、每次从磁盘重载（跨进程立即可见）；同一句柄的 clone 之间靠 `Arc<Mutex<()>>` 串行，跨句柄 / 跨进程写与读通过 `<home>/main-store.json.lock` 排它文件锁串行（Windows `LockFileEx` / Unix `flock`，见 `whorl-store/src/lock.rs`），并发 `update` 不再互相覆盖。`update` 返回什么都会落盘，要"Err 不落盘"用 `try_update`。加载分两条路：写路径 `load_checked()` 加载失败直接报错**不落盘**；只读路径 `load_or_last_good()` 失败时回退到本句柄最近一次成功加载的内存副本，调用方不会看到空库。信封按 Go `json.Unmarshal` 口径解码：键名大小写不敏感、缺 `version` 键照常解密、`version` 是 `i64` 且不校验范围。
- **network / relay（独立分发的明确偏离）**：Rust Release **不预置任何代理节点、地址或默认出口**，而 Go 参照仍保留复刻用的内置目录（Go 实现不随本二进制交付）。`relay_catalog()` / `relay_ids()` 为空、`lookup_relay()` 恒为 `None`；`default_network_state()` 是 `mode=system` 加零值 relay；`Store::network_state()` 与 `PUT /network` 不再按 ID 补水 host / port，也不预置凭据。已有用户配置原样读取，显式填写的 `id / host / port / protocol / username` 可落盘并用于 `relay` 路由；只有 ID 的旧配置要在运行时补上自己的地址/端口。OpenAPI 的说明文字同步为自定义节点，不举任何真实节点。不要把原来的内置示例或 golden 恢复到会被编译进二进制的路径。
- **fpgen**：`expected_for` 的 `TZOffset` 用 chrono-tz 现算（整小时时区与 Go 同刻一致）；linux 档 `kernel_gpu_for` 返回 `None`（Go `ok=false`）。
- **kernel**：`args_core/args_compat/env(&Window, Option<&Proxy>, &Opts)`；`window_size/window_position(&Window, &Fingerprint) -> (i64,i64)`；`resolve_kernel` 不含 launcher 的 vendor/Playwright 探测（在 `launcher::kernelpath`）。
- **inject**：随机源 `getrandom`（golden 用 `render_with_marker` 钉死 marker/sourceTag/sessionSalt）；`Local` 时区按 UTC；fc 探针 `Command` 无超时；`Preview` 截断按 UTF-8 边界。
- **net/mail/extmgr**：TLS 根证书用 `webpki-roots`（Go 用系统库）；`insecure` 走 rustls `ServerCertVerifier`；relay 半关闭用 `copy_bidirectional`；`proxy::check` 为 async；IMAP MIME 手写只解 UTF-8/ASCII；`DownloadWebStore` 为 async fn；错误 Display 文案与 Go 逐字一致。
- **consistency**：`align(&mut Window, Option<&Proxy>) -> AlignResult`、`summarize(&Window, Option<&Proxy>) -> Summary`。
- **「窗口是否在跑」判定（有意偏离 Go，安全优先）**：`POST /scripts/{id}/run` 与 `POST /windows/{id}/import` 用**内存 Session 优先、`runtime.json` 存活记录回退**；Go 的 `liveSession` 是**纯内存**（`Manager.Session` + `PIDAlive`）。分歧只出现在「serve 运行期间由 CLI `open --detach` 起的窗口」：Go 判未运行 → RPA 进 `skipped`、`/import` **放行**；Rust 判在跑 → RPA 正常执行、`/import` 回 **409 `already_running`**。
  - 选 Rust 侧的理由：把**确实在跑**的窗口判成"未运行"会让 `/import` 在内核仍写 profile 时覆盖它（数据损坏风险），RPA 静默跳过也不该是默认行为。改 Go 要牵动 `/open`、`/close`、`/delete`、`/accounts/{id}/fill` 与 agent 的 run_script / fill / screenshot（全部走同一个 `live_session`），风险远大于收益。
  - 要严格对齐 Go 时的改法：给 `crates/whorl-server/tests/routes_scripts.rs` 的夹具注册内存 session，并把 `routes_scripts.rs` 的 `live_session_for_run` 换成纯 `crate::runtime::live_session`（5 行）；`routes_misc.rs` 的 `runtime_is_alive` 同理。
- **代理检测失败时的耗时**：`POST /proxies/{id}/check` 失败路径 Rust 记录真实耗时（`proxy.latencyMs` 非 0），Go 记 0 并被 `omitempty` 跳过。字段本身两边都有（Go `proxyView.Latency` + 顶层 `latencyMs`），差异只在失败时是否计时。保留 Rust 行为：耗时对排障有用，且不影响前端。
- **错误消息语言**：网络层错误文案 Rust 走 `std::io::Error` 的系统本地化消息（中文 Windows 上是「由于目标计算机积极拒绝，无法连接。 (os error 10061)」），Go 是自己的英文格式（`dial tcp 127.0.0.1:11143: connectex: No connection could be made...`）。状态码与错误码一致，仅 `message` / `error` 字段的文本不同；`/mail/*` 三个端点可见。要逐字对齐需手写一层 Go 风格错误格式化，未做。

### 7.3.1 源码体量快照（2026-12-21 晚实测，供索引）

17 crate；不含 `testdata` / `target` 的 `.rs` 共 194 个：152 个实现文件（`src` + `examples`）54,945 行，42 个测试文件 25,702 行。`whorl-inject/templates` 8 个 JS 模板共 161,940 字节。行数为文件内容的换行统计，仅用于规模参照，不代替测试计数。

### 7.4 验收记录（2026-12-21 晚）

**环境**：Windows 11；rustc / cargo 1.96.0 `x86_64-pc-windows-gnu`；Go 1.24.0。内核是清单钉死的官方 `150.0.7871.186` Windows x64 包，归档 193,743,241 B，SHA-256 `4d549c326e51ebbabf562fd365eb5380d9d4a81200da2c60f075c688d9a77e03`，解压到 `<repo>/vendor/ungoogled-chromium_150.0.7871.186-1.1_windows_x64/`（git 忽略）。本机默认 crates.io 超时，本次用**临时** `CARGO_HOME` 为 rsproxy 公共镜像取锁定依赖；未改项目依赖清单，也未把配置写入仓库。`--locked` 贯穿构建与测试。

```powershell
# 以下在 app\core-rs 下；正常联网可省去 CARGO_HOME，使用自己的 Cargo 缓存。
cargo fmt --all -- --check
cargo build --locked --bin whorl
cargo test --workspace --no-fail-fast --locked
cargo clippy --workspace --all-targets --locked
```

- **Rust 全量回归**：exit 0；77 个测试目标，**891 passed / 0 failed / 11 ignored**（2026-12-22 00:33 代理规则修复后复跑，较前次 +1 为新增解析器豁免回归测试）。这 11 条需外部环境（真实内核 / 联网商店或代理 / 可挂接的 CDP 端点），不在默认全绿内。`cargo fmt --all -- --check` exit 0；`cargo clippy --workspace --all-targets --locked` exit 0、0 error（仍有 warning，未声称零 warning；代理规则改动后另实跑 `cargo clippy -p whorl-kernel --all-targets --locked` exit 0）。
- **Windows 检出字节**：新增 `.gitattributes` 对 `app/core-rs/**` 固定 `eol=lf`（DER 显式 binary），并在 `.gitignore` 放行；模板被 `include_str!` 原样编译，Go golden 要求原始 LF 字节。没改任何 golden 或 JS 生成逻辑。
- **真实内核 ignored 用例**（逐项实跑，输出见各自的 test result）：

| 用例 | 结果 | 实际测到的路径 |
|---|---|---|
| `routes_windows_runtime::open_window_real_kernel_smoke` | 1 passed（2.85s） | 真内核 open、`/json/version`、running/port/injectionMode、close |
| `routes_accounts::account_fill_live_rpa` | 1 passed（2.40s） | 本地受控登录页 → 真实填表 → CDP 读回用户名、密码、input 事件 mirror |
| `routes_mail_agent::agent_live_open_screenshot_close` | 1 passed（2.44s） | Agent 创建、真实 open、screenshot、close |
| `routes_misc::arrange_live_windows` | 1 passed（4.53s） | 真起两个内核，Browser 窗口边界读取与排列 |
| `whorl-cdp --test cdp real_kernel_smoke` | 1 passed（0.01s） | 对在跑 Rust CLI 窗口的真实 CDP 端口连接 |
| `whorl-detectprobe --test detectprobe real_browser_run` | 1 passed（0.45s） | 先 `WHORL_CDP_PORT=9300`，独立 `--ignored` 探针；该测试只断言非空 items，评分见下条 |
| `whorl-rpa --lib -- --ignored`（`tests::real_chromium_navigate_eval_assert_and_screenshot`） | 1 passed（0.16s） | `WHORL_RPA_PORT=9300`；导航、eval、assert、截图 PNG 魔数；测试自行清理临时截图目录 |

**真实 CLI 全链路**（独立临时 `WHORL_HOME`，`target\debug\whorl.exe`）：`create --name RUST-E2E --os windows --seed 1 --json` → `verify win_d77aec_0001 --json` **exit 0，硬指标 14/14，表 48 行，fail 0，info 8**，新建启动 1636 ms / 关闭 261 ms，无残留内核。`open --detach` 后台启动（pid 16972、CDP 9300、`injectionMode=extension`）；随后 `verify --json` **exit 0、14/14、fail 0**，复用 349 ms，PID 和 runtime 记录未动；`whorl detectprobe --port 9300 --json` 独立自评 **8/8 green**（native、toString、跨 realm、receiver、descriptors、iframe、matchmedia、WebGL；报告含 4 条自评边界）；`whorl fpcanvas --port 9300` exit 0、`textCanvasHash=-1601148065`。`close` exit 0、278 ms，runtime 余 0 条，进程检查确认无残留 chrome。

**Go 参照实现的 Windows short 回归**：默认用户级 `GOENV` 把 `GOOS` 固定为 linux，在 Windows 上会编出不能执行的测试二进制；本次显式 `GOOS=windows` / `GOARCH=amd64`，在 `app\core` 下运行 `go test -json ./... -short -count=1 -timeout 12m` → **exit 0，0 failed；17 个有测试的包 ok、3 个命令包无测试文件；按终止事件的 `Test` 计数（含子测试）781 pass / 44 skip**。该轮有真实内核以外的环境依赖 / `-short` 跳过项，不把它们算成通过。修复 3 个**测试**文件：`launcher_test.go` 允许回落名 `chrome.exe`，并把 `TestAllocPortConcurrent` 的固定 `Sleep(50ms)` 释放改成全部 goroutine 完成后由主 goroutine 统一释放（本机高负载时曾误报端口 9601 两次分配；根因是前一个 goroutine 已合法释放，后一个复用不算重复；修复后 `-count=20` 20/20 pass）；`server_test.go` 规范化源码 CRLF 后做结构断言；`archive_test.go` 仅当 Windows `os.Symlink` 因缺 `SeCreateSymbolicLinkPrivilege`（ERROR_PRIVILEGE_NOT_HELD）失败时 skip 两个需要链接夹具的用例，其它链接错误照常失败。被跳过的归档遍历用例不代表在 Windows 上验证过。代理规则修复同步落到 Go 参照 `internal/kernel/args.go`、其测试和重新导出的 `args-var-route-system.json`；修复后 `go test ./... -short -count=1` 再次 **exit 0（17 包 ok）**，`go test ./internal/kernel -count=1` 与 `go vet ./internal/kernel ./internal/model` 通过。

**未闭合并行执行的项**：`extension_webstore_live`（真实 Chrome Web Store 下载）、`proxy_check_requires_network` / `proxy_check_live_returns_result`（真实出口网络）、`kernel_download_live_dedup_and_progress`（145MB 下载任务）等其它 ignored 跨平台/联网用例，未全部单独启跑，**不能把「Rust 891 通过」外推为这些联网分支已通过**；真实内核验收也不等于 creepjs / pixelscan 等第三方检测站复测，更不等于 Unix 分支已实跑。Rust 的跨进程 store 写互斥仍未实现（见 §7.3）。验收与交付完成后已提交并推送到 `origin/rust-port`，未合并 `main`。

### 7.4.1 GitHub 注册页真机验收（2026-12-22 凌晨）

**标准**：通过本项目打开 `https://github.com/signup` 并实际看到 GitHub 注册表单，访问固定走用户指定的非回环上游 HTTP 代理。**实际代理地址、出口 IP 与临时环境 ID 不记入版本库**，下文用占位符表示；原始证据只保留在本地。非交付声明：只验证打开页面，没有创建账号、填写/提交表单或绕过验证码。

**发现并修复的真缺陷**：走非回环代理时，`internal/kernel`（Rust `args.rs`；Go 参照同源）同时输出 `--proxy-server=<代理>`、`--dns-over-https-mode=off`、`--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1`。Chromium 在建立代理隧道前还会解析代理自身；`MAP * ~NOTFOUND` 把这个解析也拦截，裸核最小对照确认只加代理可用、叠加该规则即 `net::ERR_PROXY_CONNECTION_FAILED`。修复：`host_resolver_rules` / `hostResolverRules` 只对**实际代理主机**追加 `EXCLUDE`，普通域名仍 `MAP * ~NOTFOUND`；IPv4 / 主机名 / 方括号 IPv6 与默认回环不重复追加，拒绝可能注入额外解析器规则的字符和通配符。既有 `core` / `compat`、direct、relay 与回环代理形态不变。新增 Rust 回归测试与 Go 金标准重导出。项目自身验收日志记录修复前 `win_079621_0004` 报 `ERR_PROXY_CONNECTION_FAILED`（`logs/github-signup-2026-12-21/proxy-upstream-before-fix/`），修复后同上游真正加载页面。

**最终通过证据**（原始日志与产物在本地 `logs/github-signup-2026-12-21/signup-proxy-observed/`，已由 `.gitignore` 排除；验证时的 debug 二进制 SHA-256 `9747f5f21d6b501da86242faa0b4720e940613b5d24c67c8b2041608221874b8`）：

- 仅经 Rust 后端 API `POST /proxies/<proxy-id>/check` 刷新到当时出口：`<egress-ip>` / United States / North Carolina / Raleigh / `America/New_York`；Rust `POST /windows` 新建 `<window-id>`（seed 19、`startupUrl=https://github.com/signup`、绑定代理、时区与语言自动匹配 `America/New_York` / `en-US`），`POST /windows/{id}/open` 返回 200，**headless=false、version `Chrome/150.0.7871.186`、`injectionMode=extension`**。验证结束后 `close` 200，runtime 空、测试 profile 的 Chrome 进程 0。
- 从真实内核命令行核实同时含 `--proxy-server=http://<proxy-host>:<port>`、`--dns-over-https-mode=off`、`--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE <proxy-host>`、`--disable-non-proxied-udp`、`--fingerprint=19`、`--load-extension=…/whorl-inject-ext`。CDP 的文档响应 `remoteIPAddress=<proxy-host>`。观测到的注册页挑战资源随后加载，应用未填表或提交。
- 经代理首次访问注册页被 GitHub/DataDome 保护返回 403 挑战（Geo 拦截页 → DataDome CAPTCHA）；测试只做了**一次普通页面刷新**（无验证码求解、无替换 UA 绕过）。当时代理出口报告为美国 Raleigh。刷新后文档事件为 `GET https://github.com/signup → 200`，最终页面标题 **`Sign up for GitHub · GitHub`**、导航 `responseStatus=200`、文档 readyState `interactive`。真实 DOM 可见字段 `Email / Password / Username / 营销同意复选框`（分别 `user[email]`、`user[password]`、`user[login]`、`user_signup[marketing_consent]`），可见按钮 `Continue with Google / Continue with Apple / Create account`，标题 `Create your free account / Sign up for GitHub`。页面含 GitHub 自己的 `octocaptcha.com/datadome?...origin_page=github_signup_redesign` **Account verification iframe**；它是注册页内部的验证部件，不影响本次「打开注册页」标准，**未验证人工验证码、提交后或账号创建**。设备面自评 `webdriver=false`、时区 `America/New_York`、语言 `en-US,en`。
- 证据文件：`live-commandline.txt`（真实参数，含用户本机暂存路径，无 API key）、`result.json`（完整事件时间线）、`signup-dom.json`（可见性与可访问性字段）、`signup.html`（310,018 B 最终 HTML）、`signup.png`（92,416 B PNG，SHA-256 `5375838c15043505b84062bef9cfda1929d654eecf6a55b6a598db56b0cc3e7d`）。截图有效性与页面 DOM 独立核验，未做人工视觉/触觉提交验收。成功不推断其它检测站可过。

### 7.4.2 独立分发生成（2026-12-22 凌晨首版，已被 §7.4.3 取代）

- **产物**：[`dist/whorl.exe`](../../dist/whorl.exe)（Windows x64 Rust CLI/后端单文件，PE32+，`14,789,632 B` = 14.10 MiB，SHA-256 `f1a90cfe9b6ba7f694e365d6444cdb3f898a187146da9a04cbd2ca680ff9870c`）。配套 [`dist/whorl.exe.sha256`](../../dist/whorl.exe.sha256) 仅含校验行；`dist/` 不放数据库、密钥、日志、配置、代理导出、源码、调试 PDB 或内核归档。**未签名**；不是 Electron 桌面包，不内嵌 Chromium/内核，浏览器内核仍须另外安装或按需下载并在运行环境配置。
- **构建**：`cargo build --manifest-path app/core-rs/Cargo.toml --release --locked --offline -p whorl-cli --bin whorl`（现有 Release profile：thin LTO、`opt-level=3`、`codegen-units=1`、`strip=true`）；PE 导入只列 Windows 系统 DLL，未导入额外 Rust 运行时 DLL。依赖在构建会话的临时 Cargo 缓存；未改锁文件，构建后未改写源码来改变产物；最后将真实 release 文件复制到 `dist` 并独立重算校验和。
- **脱敏范围**：所有代理字段均为空/不预置；删除了 Rust 版本「内置中转目录」的 3 个节点及其 IP（包括被编码到运行时 OpenAPI 文字中的示例 ID）；同时以文档示例 IP（RFC 5737）替换回归测试里的测试上游，避免真实地址进入测试源码或二进制。保留用户自选代理、环境变量代理、本地转发器与代理协议支持——这是程序联网能力，不是随包预设。扫描最终 exe：演示上游/出口、代理/环境 ID、三个旧内置节点 ID 与地址均 ABSENT；ASCII IP-like 常量仅 `127.0.0.1` / `0.0.0.0` 和版本/UA 位（`118.0.0.0`、`150.0.0.0`），无额外外部代理/中转端点字面量。
- **回归**：移除内置节点后重新实跑 `cargo test --workspace --no-fail-fast --locked --offline` → **891 passed / 0 failed / 11 ignored**（77 目标全 ok）；`cargo fmt --all -- --check` 与 `cargo clippy --locked --offline -p whorl-model -p whorl-store -p whorl-server -p whorl-kernel --all-targets` exit 0（仍有原 warning，未宣称为零）。网络金标准 `server/openapi.json` 仅更新 2 处说明文字，`routes_misc.rs`、`store.rs`、`model_parity.rs` 断言改成不发预设节点、不按 ID 补水、手动配置原样保留。这是 Rust-only 行为；Go 复刻源码保留原目录。
- **隔离冒烟**：把 `dist/whorl.exe` 复制到源码外的临时目录、换全新 `WHORL_HOME`，`--version` → `whorl 0.1.0` 退出 0。独立启动后端 `/health` 200；默认 `GET /network` 为 `mode=system`、relay.id / relay.host 均空、port 0；默认 proxies/windows 均 0。`PUT /network` 只给旧内置节点 ID 时不会恢复地址（host 空、port 0）；显式给文档示例 host/port 的自定义节点可保存、回读并产生 `relay-local` 计划。冒烟后端及 Chrome 已停止；临时状态只位于 `%TEMP%`，未进入交付目录。
- **复位/交付**：源码、测试、文档与发布附件提交到 `origin/rust-port`；当前 `dist/whorl.exe` 与校验文件已随版本库跟踪（见 §7.4.5），重构建产物 `target/`、内核归档和临时/演示数据仍不入库。旧的演示后端和浏览器已关闭。此首版的 `f1a90cfe…` 与更早的 `5a69ccb3…` 均已被 §7.4.3 取代，**不要作为当前脱敏版交付**。

### 7.4.3 最新独立分发与字体自检修复（2026-12-22 晚）

- **最终产物**：[`dist/whorl.exe`](../../dist/whorl.exe)（Windows x64 Rust CLI/后端单文件，PE32+，未签名，**15,500,288 B = 14.78 MiB**，SHA-256 `85666fa8ac8c7239105c6c18865d6dfbc3befcde87383078d51a3c935fbdb1d3`），配套 [`dist/whorl.exe.sha256`](../../dist/whorl.exe.sha256)。仅此两个文件在 `dist/`，作为发布附件随仓库提交（§7.4.5），不含数据库、密钥、代理配置、日志、临时 home、源码、PDB 或内核；不是 Electron 桌面包，也不内嵌 Chromium。此版从最新合并的 `28f9ab2` 加本文件所述自检修复离线编译（`--release --locked --offline -p whorl-cli --bin whorl`），仍为 thin LTO、`opt-level=3`、`codegen-units=1`、`strip=true`；PE 导入为 Windows 系统 DLL（含 `CRYPT32`/`ADVAPI32` 的 DPAPI 密钥路径），无额外 Rust 运行时 DLL。旧 Release（`4a01590` 的 `f1a90cfe…`）已被本包取代，不能代表最新源码。
- **重新扫描**：本包及完整源码的最终扫描不含演示代理/出口、演示或验收环境 ID、临时 home/profile 名，也不含旧内置中转节点 ID/地址；三个内置节点从 Rust 运行时移除的状态未回退，默认 `GET /network` 的 relay id/host/port 仍为空/0。ASCII 点分 IP 常量仅 `127.0.0.1`、`0.0.0.0` 及版本/UA 位 `118.0.0.0`、`150.0.0.0`。自定义代理功能保留，使用时才由用户配置。
- **回归与静态检查**：最终工作树 `cargo test --workspace --no-fail-fast --locked --offline` → **981 passed / 0 failed / 12 ignored，85 个测试目标全 ok**（`whorl-inject` golden 等均通过；未将 ignored 的活体/外网用例算通过）。修改的 `whorl-launcher/src/verify.rs` 通过 `rustfmt --check`；工作区 `cargo fmt --all -- --check` 仍有合入的 19 个文件历史格式差异（未做无关批量格式化）。`node app/desktop/tools/test-cdp-defaults.js` → 16/16 通过。
- **真实内核复验（最终产物，离线，仅本机回环页面与已有 `vendor` 内核）**：三个场景各自使用全新临时 home。① 默认无头：`POST /windows/{id}/open` → HTTP 200，`runtime.port=0`、`headless=true`、`injectionMode=extension`；网页回读 `webdriver=false`、CPU/UA/语言与生成配置一致（语言 `uk-UA`、CPU 8、1920×1080、DPR 1）。② 显式零 CDP 有头：`port=0`、`headless=false` 且有原生可见窗口；实测命令行含 `--load-extension=`，无 `--remote-debugging-port`、`--enable-automation`、`--no-sandbox`、`--enable-unsafe-swiftshader`；页面回读同样的配置。两例 `close` 均 200，runtime 会话清零，本项目 Chrome 进程 0。③ 显式 `serve --debug-cdp`：实际分配端口 9300，命令行含调试端口/允许 origin、不含 automation/no-sandbox；真实内核 `GET /windows/{id}/verify` 返回 **硬指标 14/14、fail 0、48 行**，随后 `close` 200 且无残留。此验证不等于第三方检测站全量、真实代理出口或商业浏览器兼容性验收。
- **修复的真缺陷（新字体对齐导致的自检误报）**：`0f537de` 的 `patch_fonts.js` 用原生 `FontFace.load(local(...)).status==='loaded'` 补充候选字体的 `check()`，使安装的图标字体也答 true。真实裸 vendor Chromium 实测（无 CDP、无扩展）确认：`MS Outlook`、`Segoe MDL2 Assets`、`Segoe Fluent Icons` 均原生 `check=true`、`local()` load resolved/loaded，但 72px 拉丁样本宽度等于不存在族的三档后备；降到旧版校验只以“拉丁样本变宽”为可渲染，会把这三个已安装但无拉丁字形的字体误判为 `true但不可渲染`，真实环境 `verify` 仅 13/14 硬指标。
- **修复方式**：只改 `whorl-launcher/src/verify.rs` 的自检探针与判读，不伪造候选、不改 vendor 内核。`fontCheckVsRenderAll` 对 `check=true` 但拉丁样本不可渲染的族补一条原生 `local()` 安装态证据，归类为 `installedWithoutLatin` 并单列名字；`renderable` 仍只统计真测出非后备宽度的族（本机 52），不把三个图标字体说成 56/56 可渲染。硬失败闸门仍要求 `false但可渲染` 与 `true但不可渲染` 双向为 0、各方向计数须与名单长度一致、安装态名单长度也须一致；真正无法本地加载却 `check=true` 的空壳或计数不一致继续红。新增 `fonts_check_native_icon_fonts_are_not_shells` 回归锁。最终实测：候选 56、check=true 55、拉丁可渲染 52、已安装但无拉丁字形 3（上述三族）、两个矛盾方向均 0；`verify` 由 13/14 恢复为 14/14，0 failed。该口径只描述 Latin 样本/安装态，不代表字体全量安装或第三方检测通过。

### 7.4.4 交付二进制启动实测（2026-12-22 晚）

- **启动的产物**：直接运行 `dist/whorl.exe serve --addr 127.0.0.1:52800 --home <临时>\home --ui app/ui --print-key`（工作目录为临时目录；不读取仓库 `data/`、演示 home 或任何代理配置；API key 只从重定向 stdout 读取，不写入证据）。最终文件仍是 §7.4.3 的 `85666fa8…`；本轮只改外部静态 UI 的 JS，未重建或替换 `dist/whorl.exe`。
- **后端与鉴权**：`/health` 200，`service=whorl`、`version=0.1.0`，解析到本机 vendor 内核 `150.0.7871.186`。临时 home 初始 windows=0、proxies=0、groups=0；`/windows`、`/proxies`、`/groups`、`/network`、`/settings`、`/apiKey` 不带 key 全 401，带 key 全 200。默认 `/network`：`mode=system`、`relay.id=''`、`relay.host=''`、`relay.port=0`、`effective.source=env:none`。静态 `/`、`/index.html`、JS/CSS 200，由同一二进制托管。
- **真实窗口**：通过运行中二进制 `POST /windows` 创建 Windows 环境（seed 29、CPU 8、`Chrome/150.0.0.0`、`uk-UA`/`Europe/Kyiv`），`PUT` 指向本机一次性回环探测页，`POST /windows/{id}/open` 用 `display:win32-native` 显式有头打开，约 0.9 秒 HTTP 200：`headless=false`、`port=0`、`injectionMode=extension`、`version=150.0.7871.186`。真实 Chrome 命令行含 `--load-extension=`，无 `--remote-debugging-port`、`--enable-automation`、`--no-sandbox` 或 `--headless=new`。可见窗口和页面回传值均匹配：`1920×1080`、CPU 8、`webdriver=false`、UA 与生成配置一致、`uk-UA` 语言，标题 `WHORL_DIST_TEST MATCH 1920x1080 cpu=8 webdriver=false`；页面请求仅到本机回环。零 CDP 环境上 HTTP verify 按设计返回 409 `cdp_unavailable`；`close` 200，runtime 会话清零、该 profile 的 Chrome 进程 0。随后删除测试窗口回到 0 环境，并重跑通过。全程无外网代理/站点验收、无下载。
- **管理界面**：交付版自带静态 UI 在 Chrome 中打开，显示 `Whorl · 指纹浏览器环境管理器`；200 后页面显示“本机服务”、`mockMode=off`、`isMock=false`，初始显示 0 环境且无 mock 示例数据，窗口页实际列出后端 `dist-real-window`（已停止），页面 DOM 不含 API key。测试期间同一测试实例出现 5 条与代理导入弹窗自带的“填入 5 行测试文本”完全一致的演示代理（写入时间晚于初始空列表；自动化脚本只读列表、从未调用代理写入接口），仅存于 `%TEMP%` 的测试 home；不是随包预置或真实用户数据，交付目录/二进制扫描不受影响。可见 UI 窗口在测试中由外部交互关闭，后端保持运行。
- **修复的前端竞态**：原 `app/ui/assets/views/proxies.js` 的异步 `load()` 在离开代理中心后完成时，错误分支仍向已移除的 `#p-body` 写 `innerHTML`，抛出未捕获 `TypeError: Cannot set properties of null (setting 'innerHTML')`；点击检测/批量检测的过期回调也有同类风险。现以视图级 generation + `host.isConnected` + 容器存在性，保护列表加载成功/错误、渲染、删除后刷新、单条检测回填与批量检测复位；`checkAll` 使用 `finally` 释放忙状态，页面内真实失败仍显示错误并允许重试。无头 Chrome 独立回归：正常代理页 5 条列表、零异常；人为延迟列表请求后离开，迟到成功与迟到失败均不写旧 DOM/不抛异常/不显示旧错误；页面内模拟失败仍出现「代理列表加载失败」，恢复 fetch 点「重试」回到 5 条且无异常。证据脚本与摘要仅留本地 `logs/dist-run-2026-12-22/`（已忽略）。

### 7.4.5 开源分发策略更新（2026-12-23）

- 准备开源后，`dist/whorl.exe` 与 `dist/whorl.exe.sha256` 已移出 Git 仓库跟踪（`.gitignore` 恢复屏蔽 `/dist/`），独立发布产物改走 GitHub Releases 分发，避免仓库体积膨胀及二进制与源码漂移。
- 仓库统一声明 `AGPL-3.0-only` 协议，并新增 `docs/ROADMAP.md` 与 `CONTRIBUTING.md`；CI 门禁升级为 Windows + Linux 双平台、`cargo fmt --check` 与 `cargo clippy -- -D warnings` 硬门禁。

### 7.5 历史盘点（2026-12-21 白天，所有代理收工后复核）

- 通过数 / ignored 数**不在本文写死**：并行修复会改计数，一律以 `cargo test --workspace --no-fail-fast` 的实测输出为准；17 个 crate 全部编译通过是收工门槛。
- Rust 代码行数与 `whorl-inject/templates` 8 个 JS 模板（161,940 字节，逐字节抽自 Go）在收工时重新统计，不沿用旧快照。
- Go 侧只新增 `export_golden*.go`（不改其它 Go 文件），导出夹具分布在 inject / kernel / fpgen / launcher / store / server / consistency / cdp；文件数以 `find app/core-rs -path '*testdata*' -type f` 实测为准。
- 二进制冒烟：`target/debug/whorl.exe serve --home <tmp> --port 53942` → `/health` 200、`/windows` 无 key 401、带 key 200、`/openapi.json` 200、`POST /windows` 201。
- ignored 用例全是环境依赖：真 Chromium 内核（open/verify/arrange/截图/自检 smoke、CDP real_kernel_smoke、RPA 端到端）与真外网（Web Store、代理检测）。**没有邮箱用例**；`whorl-inject` 的 canvas / fcshield / fonts / touch 断言已全部落成可执行用例，不再有"需要 JS 引擎"的空桩。
- 仍需人工验证的：vendor 内核下的 open→自检→预热→verify→close 全链路；非 Windows（Unix）分支只有语法对照、未编译跑测。
- 未 commit（按约定）；`.gitignore` 白名单已补 `*.rs` / `*.toml` / `*.lock` 与 `app/**/target/`。
