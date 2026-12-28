# Contributing to Whorl

感谢你对 Whorl 的关注与贡献！本项目以 **GNU AGPL-3.0-only** 协议开源（见 [LICENSE](LICENSE)）。提交 PR 前请先阅读本指南并跑通本地门禁检查。

## 1. 开发环境要求

- **Rust**：`stable` 工具链，MSRV **1.88**（`edition = 2024`，见 `app/core-rs/rust-toolchain.toml`）
- **Node.js**：24+（运行仓库卫生与 JS 语法检查脚本）
- **PowerShell 7**（Windows 下运行脚本与 AST 检查）
- **浏览器内核**（可选，仅活体内核测试需要）：按 [SETUP.md](SETUP.md) 通过 `whorl kernel install 159.0.8154.113` 获取（不进 Git）

## 2. 仓库结构

| 目录 | 职责 |
|---|---|
| `app/core-rs/` | Rust 后端工作区（20 个 crate：CLI / HTTP API / Store / Fpgen / Kernel / Inject / Launcher / Net / ExtMgr / DetectProbe / ExtCtl / ProxyBridge / Consistency 等）；`whorl-cli` 同时被桌面壳依赖，输出统一可执行文件的 CLI 模式 |
| `app/ui/` | React 19 + TypeScript + Tailwind + Vite 前端控制台 |
| `app/desktop-tauri/` | Tauri v2 原生桌面壳 + 内嵌后端/CLI → 单一可执行文件 `Whorl`（默认桌面模式；`Whorl CLI ...` 进入命令行模式；托盘、单实例锁、Updater 自动更新、自镜像内嵌后端守护） |
| `scripts/` | 开源卫生门禁、指纹验证与基线采集脚本 |
| `docs/` | 演进路线图、分层验证指南与架构调研笔记 |

> 精简前完整版（旧 Electron 壳、Native 补丁源包及已移除的 Mail/RPA 等模块）归档保留在 `origin/archive/full-v1`。

## 3. 代码约定

- **Rust**：
  - 遵循 workspace 统一依赖管理：新增第三方依赖只在 `app/core-rs/Cargo.toml` 的 `[workspace.dependencies]` 声明版本，各 crate 用 `workspace = true`。
  - 工作区默认 `unsafe_code = "deny"`，仅平台 FFI 模块允许显式 `#![allow(unsafe_code)]`，且每处 `unsafe` 必须附带 `// SAFETY:` 注释。
  - 库代码禁止随意 `unwrap()`/`expect()`（测试除外）。
- **脱敏与开源卫生**：
  - 严禁提交真实代理地址、账号密钥、个人本机绝对路径（如 `C:\Users\<name>\...`、`F:\...`、内部服务器路径）或未授权的第三方二进制产物。
  - 示例 IP 一律使用 RFC 5737 保留网段（`192.0.2.0/24`、`198.51.100.0/24`、`203.0.113.0/24`），示例域名使用 RFC 2606（`*.example.com`）。
  - 发布二进制产物走 GitHub Releases，不直接提交至 `dist/`。

## 4. 提交前必跑门禁（与 CI 一致）

### 启用本地 `pre-commit` 与 `pre-push` 自动门禁

仓库内置了版本化的 [`.githooks/pre-commit`](.githooks/pre-commit) 与 [`.githooks/pre-push`](.githooks/pre-push)：
`pre-commit` 在每次 `git commit` 前拦截敏感密钥、禁止入库的二进制/运行时数据、JS/Rust/PowerShell 格式问题；
`pre-push` 在每次 `git push` 前强制运行 L1 离线真内核 E2E + L2 第三方 5 站指纹门禁（调用
[`scripts/verify-fingerprint-gate.ps1`](scripts/verify-fingerprint-gate.ps1)，需要本机已装默认内核 `159.0.8154.113`、
`pwsh` 7、Node.js 及已构建的 `whorl.exe` / `whorl-detectprobe.exe`），任一失败直接拒绝 push：

```bash
git config core.hooksPath .githooks
# 首次启用前确保 release 二进制和内核已就绪
cargo build --manifest-path app/core-rs/Cargo.toml --release --locked -p whorl-cli -p whorl-detectprobe
./app/core-rs/target/release/whorl.exe kernel install 159.0.8154.113
```

手动单独运行指纹门禁：

```powershell
pwsh -NoProfile -File .\scripts\verify-fingerprint-gate.ps1 -Mode all   # all | l1 | l2
```

> `git push --no-verify` 可以跳过本地钩子，但 GitHub Actions 在 `push`（main）、所有 `pull_request` 和 `release.yml`
> 发布流程中同样强制执行 L1 + L2（`.github/workflows/fingerprint-verify.yml`），失败不会发布任何产物。

### 中文 Changelog 门禁（`commit-msg` + CI）

- 启用方式：在仓库根目录或 `app/ui` 运行 `npm install` 会自动配置 `core.hooksPath=.githooks` 和提交模板 `.gitmessage.txt`；也可手动执行 `node scripts/setup-git-hooks.mjs`。
- 提交标题写英文 Conventional Commits（`feat` / `fix` / `perf` / `security` / `refactor` / `docs` / `chore` 等）。
- `feat` / `fix` / `perf` / `security` 必须在正文写 1～5 行 `Changelog: <中文说明>`（8～80 字、含中文、末尾不加句号），例如：

  ```text
  fix(window): bind proxy atomically on window creation

  Changelog: 修复创建窗口失败时遗留孤立代理记录的问题
  ```

- CI 的 `changelog` job 会对 push 区间或 PR 提交执行同一校验；`--no-verify` 只能绕过本地，绕不过 CI。
- 发版时在打 tag 前执行 `node scripts/changelog.mjs --version vX.Y.Z-YYYYMMDD.<sha7> --write` 生成 `CHANGELOG.md` 中文段落，Release 工作流强制检查该版本条目存在。

### 全量门禁命令

在仓库根目录执行：

```powershell
# 1. Rust 后端门禁
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked

# 2. 统一可执行文件（Tauri v2 桌面壳 + 内嵌后端）门禁；前端 app/ui/dist 需先构建
cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked --features tauri/custom-protocol -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --features tauri/custom-protocol

# 3. 开源卫生与静态契约门禁（含 JS/MJS 语法检查）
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

- 所有普通 push 必跑的 CI job（Windows + Linux）全绿；涉及 macOS 跨平台路径/FFI 时同时触发或关注 `macos` job（PR / tag / 手动 `workflow_dispatch` 运行，`continue-on-error: true`）。
- 若改动接口契约或指纹行为，同步补充单测并更新对应文档。
- 涉及第三方检测站结果的表述必须附带原始采集证据与对照组说明，不预置或手改分数。
