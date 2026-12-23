# Whorl · 快速上手入口

> **Whorl** 是一个开源（`AGPL-3.0-only`）、零云端依赖的个人双模式指纹浏览器工作台：
> **Rust 单二进制后端（`app/core-rs`，17 个 crate） + 零构建原生 ESM 前端（`app/ui`，8 视图） + Tauri v2 极薄原生桌面壳（`app/desktop-tauri`）**。
>
> - **双模式**：`Stealth`（`aliasmode-chromium 159.0.8154.34`，默认零 CDP + 无头）与 `Daily`（宿主机官方 Chrome/Edge，零注入）。
> - **历史归档**：精简前完整版保留在分支 `origin/archive/full-v1`。

---

## 30 秒上手

### 方式一：安装包（推荐）

从 GitHub Releases 下载最新 `v0.0.0-YYYYMMDD.<hash>` tag 对应安装包：
- Windows：`Whorl_<ver>_x64-setup.exe`
- macOS：`Whorl_<ver>_aarch64.dmg` / `x64.dmg`（未签名首次执行 `xattr -cr /Applications/Whorl.app`）
- Linux：`Whorl_<ver>_amd64.AppImage` / `.deb`

### 方式二：源码启动

```powershell
# Windows (PowerShell 7)
cargo build --manifest-path app\core-rs\Cargo.toml --locked --release --bin whorl
.\app\core-rs\target\release\whorl.exe kernel install 159.0.8154.34
.\start.ps1 -Mode web
.\stop.ps1
```

```bash
# Linux / macOS
cargo build --manifest-path app/core-rs/Cargo.toml --locked --release --bin whorl
./app/core-rs/target/release/whorl kernel install 159.0.8154.34
./start.sh --web
./stop.sh
```

---

## 入口文档导航

| 文档 | 内容 |
|---|---|
| [`README.md`](README.md) | 项目主文档：双模式定位、架构、安装与安全模型 |
| [`SETUP.md`](SETUP.md) | 环境搭建、`aliasmode-chromium 159` 获取校验、指纹验证与探针 |
| [`STATUS.md`](STATUS.md) | 当前工程基线、CI 策略、已完成能力与未闭合项 |
| [`WINDOWS-PORT.md`](WINDOWS-PORT.md) | Windows 适配记录与实测结果 |
| [`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md) | Rust 17-crate 架构契约、62 路由与加密存储 |
| [`app/ui/README.md`](app/ui/README.md) | 零构建原生 ESM 控制台（8 视图）说明 |
| [`app/desktop-tauri/README.md`](app/desktop-tauri/README.md) | Tauri v2 极薄原生壳与打包说明 |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | 内核选型实测与演进路线图 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 贡献指南、本地必跑门禁与 PR 规范 |

---

## 架构一览

```text
Tauri v2 桌面壳 (app/desktop-tauri)  /  浏览器直接访问
          │
          ▼
原生 ESM 前端 (app/ui, 8 视图 + 出口 IP/时区一键对齐)
          │ HTTP + Bearer API Key (127.0.0.1:52800)
          ▼
Rust 后端 (app/core-rs, 17 crates, 62 路由, AES-256-GCM + DPAPI + 跨进程文件锁)
          │ KernelFlavor 路由与双层参数翻译 (whorl-kernel)
          ▼
aliasmode-chromium 159.0.8154.34 (Stealth, 零 CDP native 握手) / 宿主机 Chrome 或 Edge (Daily, 零注入)
```

---

## 本地自检与门禁

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked
cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked
node scripts/check-repo-hygiene.mjs
```

验证真实内核落地与第三方站点判读：

```powershell
# 内部自洽读回（基于 --fingerprint-explain 的 NativePersona，自动起临时 debug-CDP 并关闭）
.\app\core-rs\target\release\whorl.exe verify 1

# 第三方检测站五站实跑（需显式 debug-CDP，结果写入被 Git 忽略的 app/evidence/detectprobe/）
cargo build --manifest-path app\core-rs\Cargo.toml -p whorl-detectprobe
pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
```
