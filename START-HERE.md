# Whorl · 快速上手入口

> **Whorl** 是一个开源（`AGPL-3.0-only`）、零云端依赖的浏览器环境与指纹隔离工作台：
> **Rust 单二进制后端（`app/core-rs`，19 个 crate） + 零构建原生 ESM 前端（`app/ui`） + Tauri v2 极薄原生壳（`app/desktop-tauri`，与旧 `app/desktop` Electron 壳过渡并存）**。
>
> - **默认安全口径**：生产**零 CDP**（不分配调试端口）+ 全平台**默认无头**（有头/调试端口均显式 opt-in）。
> - **演进路线**：面向日常主力（Daily）、养号防关联（Stealth）、AI Agent 与爬虫（Agent/Crawler）的统一演进，详见 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

---

## 30 秒上手

### Windows (PowerShell 7)

```powershell
# 1. 编译 Rust 后端（MSRV 1.88，首次 release 构建约 2 分钟）
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl

# 2. 启动（需先按 SETUP.md 放入 vendor 内核，或运行 whorl kernel install）
.\start.ps1 -Mode web     # 后端 API + 托管静态前端
.\start.ps1               # Electron 桌面壳
.\stop.ps1                # 停止全部本机进程
```

### Linux / macOS

```bash
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
./start.sh --web          # 后端 API + 静态前端
./start.sh                # Electron 桌面壳（无 DISPLAY 自动拉起 Xvfb）
./stop.sh
```

---

## 入口文档导航

| 文档 | 内容 |
|---|---|
| [`README.md`](README.md) | 项目主文档：核心架构、快速上手、安全与隐私模型、当前状态与已知限制 |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | **演进路线图与内核选型**：三位一体定位、内核选型策略、已修复清单与四阶段里程碑 |
| [`SETUP.md`](SETUP.md) | 本地环境搭建：Rust 工具链、Electron 运行时、内核获取与校验、Windows 打包安装 |
| [`STATUS.md`](STATUS.md) | 当前 Rust 开源基线的工程状态摘要、CI 门禁与待办事项 |
| [`WINDOWS-PORT.md`](WINDOWS-PORT.md) | Windows 平台适配记录、已知平台差距与复现命令 |
| [`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md) | Rust 19-crate 架构契约、依赖方向与加密存储规范 |
| [`native/README.md`](native/README.md) | 面向 Chromium 官方源码的 C++ Native 补丁源包（`0001..0006`）与构建步骤 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 开源贡献指南、本地必跑门禁与 PR 规范 |

---

## 架构一览

```text
Tauri v2 桌面壳 (app/desktop-tauri) / 旧 Electron 壳 (app/desktop, 过渡中) / 浏览器直接访问
          │
          ▼
原生 ESM 前端 (app/ui, 15 路由)
          │ HTTP + Bearer API Key (127.0.0.1:52800)
          ▼
Rust 后端 (app/core-rs, 19 crates, 99 routes, AES-256-GCM + DPAPI + 跨进程文件锁)
          │ 双层参数翻译 (whorl-kernel: core / compat)
          ▼
本地 Chromium 内核进程 (默认零 CDP + 默认无头；计划由 adryfish 150 切至 aliasmode-chromium 159 / camoucat 159 / 本机 Chrome)
          │ 生产零 CDP: MV3 扩展 document_start + SW provenance 握手 + whorl-extctl
          ▼
JS 注入层 (whorl-inject) / 冻结备用 Native Patch 源包 (native/patches)
```

---

## 本地自检与门禁

```powershell
# Rust 格式化 + 零警告 Clippy + 全量单测（无需内核与外网）
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked

# Node 零 CDP 回归 + Native 补丁自测 + 开源卫生检查
node app/desktop/tools/test-cdp-defaults.js
node native/verify-patches.mjs --selftest
node scripts/check-repo-hygiene.mjs
```

需要验证真实内核读回时（须已配置 `vendor/` 内核）：

```powershell
.\app\core-rs\target\release\whorl.exe verify 1        # 自动以临时 debug-CDP 启动并逐项读回比对
```

> **提示**：`verify` 只验证“期望配置是否真实落到页面上”，不等价于外部检测站结论；外部检测套件（`whorl-detectprobe sites`）采集说明与已知基线差距见 [`SETUP.md`](SETUP.md) 与 [`WINDOWS-PORT.md`](WINDOWS-PORT.md)。本地采集的原始 JSON 证据默认写入被 Git 忽略的 `app/evidence/detectprobe/` 目录。
