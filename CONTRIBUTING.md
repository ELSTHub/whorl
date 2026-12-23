# Contributing to Whorl

感谢你对 Whorl 的关注与贡献！本项目以 **GNU AGPL-3.0-only** 协议开源（见 [LICENSE](LICENSE)）。提交 PR 前请先阅读本指南并跑通本地门禁检查。

## 1. 开发环境要求

- **Rust**：`stable` 工具链，MSRV **1.88**（`edition = 2024`，见 `app/core-rs/rust-toolchain.toml`）
- **Node.js**：24+（运行桌面壳回归测试与 native patch 验证脚本）
- **PowerShell 7**（Windows 下运行脚本与 AST 检查）
- **浏览器内核**（可选，仅活体内核测试需要）：按 [SETUP.md](SETUP.md) 将 Chromium 150 放入 `vendor/`（不进 Git）

## 2. 仓库结构

| 目录 | 职责 |
|---|---|
| `app/core-rs/` | Rust 后端工作区（19 个 crate：CLI / HTTP API / Store / Fpgen / Kernel / Inject / Launcher / RPA / Net / Mail / ExtMgr / DetectProbe / ExtCtl / ProxyBridge） |
| `app/ui/` | 零构建原生 ESM 前端控制台（15 条路由） |
| `app/desktop/` | Electron 桌面壳（进程监管、托盘、Win32/X11 窗口控制、CDP 同步） |
| `native/` | 面向 Chromium 官方源码的 C++ Native 补丁源包与验证脚本 |
| `scripts/` | 构建、打包、安装、基线采集与开源卫生门禁脚本 |
| `docs/` | 架构计划与演进路线图（见 [docs/ROADMAP.md](docs/ROADMAP.md)） |

## 3. 代码约定

- **Rust**：
  - 遵循 workspace 统一依赖管理：新增第三方依赖只在 `app/core-rs/Cargo.toml` 的 `[workspace.dependencies]` 声明版本，各 crate 用 `workspace = true`。
  - 工作区默认 `unsafe_code = "deny"`，仅平台 FFI 模块允许显式 `#![allow(unsafe_code)]`，且每处 `unsafe` 必须附带 `// SAFETY:` 注释。
  - 库代码禁止随意 `unwrap()`/`expect()`（测试除外）。
- **脱敏与开源卫生**：
  - 严禁提交真实代理地址、账号密钥、个人本机绝对路径（如 `C:\Users\<name>\...`、`F:\...`、内部服务器路径）或未授权的第三方二进制产物。
  - 示例 IP 一律使用 RFC 5737 保留网段（`192.0.2.0/24`、`198.51.100.0/24`、`203.0.113.0/24`），示例域名使用 RFC 2606（`*.example.com`）。
  - 发布二进制产物走 GitHub Releases，不直接提交至 `dist/`。

## 4. 提交前必跑门禁（与 CI 完全一致）

### 启用本地 `pre-commit` 自动门禁（强烈推荐）

仓库内置了版本化的 [`.githooks/pre-commit`](.githooks/pre-commit)，每次 `git commit` 前自动拦截敏感密钥/私钥/真实代理凭据、禁止入库的二进制与运行时数据、JS 语法错误、未格式化 Rust 代码和 PowerShell 语法错误。首次克隆后执行一次启用：

```bash
git config core.hooksPath .githooks
```

### 全量门禁命令

在仓库根目录执行：

```powershell
# 1. Rust 格式门禁
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check

# 2. Rust Clippy 零警告门禁
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings

# 3. Rust 单元测试（离线/无内核均可运行）
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked

# 4. 桌面壳零 CDP / 默认无头回归
node app/desktop/tools/test-cdp-defaults.js

# 5. Native 补丁验证器自测
node native/verify-patches.mjs --selftest

# 6. 开源卫生与静态契约门禁
node scripts/check-repo-hygiene.mjs
```

Windows 下同时检查全部 PowerShell 脚本语法：

```powershell
Get-ChildItem -Path .\start.ps1, .\stop.ps1, .\scripts\*.ps1 | ForEach-Object {
  $tokens = $null; $errors = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($_.FullName, [ref]$tokens, [ref]$errors)
  if ($errors.Count -gt 0) { throw "Parse error in $($_.FullName)" }
}
```

## 5. PR 验收标准

- 所有 CI 门禁 job（Windows + Linux）全绿。
- 若改动接口契约或指纹行为，同步补充单测并更新对应文档。
- 涉及第三方检测站结果的表述必须附带原始采集证据与对照组说明，不预置或手改分数。
