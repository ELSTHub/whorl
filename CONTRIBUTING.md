# Contributing to Whorl

感谢参与 Whorl。项目使用 **AGPL-3.0-only** 协议开源（见 [LICENSE](LICENSE)），提 PR 前请读完本文并在本地跑过对应门禁。

## 1. 开发环境

- **Rust**：`stable`，MSRV **1.88**（`edition = 2024`）
- **Node.js**：**24+**
- **PowerShell 7（`pwsh`）**：`pre-push` 钩子、指纹测试脚本和 PowerShell AST 检查都需要
- **浏览器内核**：只有跑真内核测试或推送时触发 `pre-push` 才需要，安装方法见 [SETUP.md](SETUP.md)

## 2. 目录结构

| 目录 | 内容 |
|---|---|
| `app/core-rs/` | Rust 后端 workspace（20 个 crate：model / store / fpgen / consistency / kernel / miniblink / pool / mcp / inject / cdp / proc / extctl / proxybridge / launcher / net / extmgr / detectprobe / server / cli / golden）。`whorl-cli` 同时被桌面壳依赖 |
| `app/ui/` | React 19 + TypeScript + Tailwind + Vite 前端，主代码在 `src/components/`、`src/lib/`、`src/queries/` |
| `app/desktop-tauri/` | Tauri v2 桌面壳（独立 Cargo 工程），和前端、`whorl-cli` 一起编成单个 `Whorl` 可执行文件 |
| `scripts/` | 卫生门禁、Changelog 生成与检查、基准门禁、L1/L2 指纹验证脚本 |
| `docs/` | 路线图、MCP、同步、指纹验证指南和调研笔记（`/docs/*` 默认被 `.gitignore` 忽略，只放行顶层 `*.md` 和 `*.json`） |
| `.githooks/` | 版本化的 `pre-commit`、`commit-msg`、`pre-push` |

精简前的 Electron 壳和自编译补丁在 `origin/archive/full-v1`。

## 3. 代码约定

- **Rust**：第三方依赖版本统一写在 `app/core-rs/Cargo.toml` 的 `[workspace.dependencies]`，各 crate 用 `{ workspace = true }`。workspace 默认 `unsafe_code = "deny"`，只有平台 FFI 模块允许局部放开且每处 `unsafe` 带 `// SAFETY:` 说明。库代码（非测试）不要随手 `unwrap()`/`expect()`。
- **前端**：改组件逻辑配 `__tests__/` 下的 Vitest 测试；PR 前 `typecheck` 和 `test` 必须过。二次确认统一用独立的 `ConfirmModal`，按钮文案尽量短。
- **脱敏**：不要提交真实代理地址、账号密码、API Key、个人绝对路径（如 `C:\Users\<名字>\...`）或二进制产物。示例 IP 用 RFC 5737 网段（`192.0.2.0/24`、`198.51.100.0/24`、`203.0.113.0/24`），示例域名用 `*.example.com`。
- **发布产物**：只传 GitHub Releases，不要提交进仓库。

## 4. Git 钩子与提交规范

### 启用钩子

在仓库根目录（或 `app/ui`）执行 `npm install` 会自动运行 `scripts/setup-git-hooks.mjs`，设置 `core.hooksPath=.githooks` 和 `commit.template=.gitmessage.txt`。手动配置：

```bash
node scripts/setup-git-hooks.mjs
```

### `commit-msg` 与中文 Changelog（CI 强制）

1. 标题用英文 Conventional Commits：`type(scope): english subject`。允许的类型：`feat`、`fix`、`perf`、`security`、`refactor`、`docs`、`chore`、`ci`、`test`、`style`、`build`。
2. `feat` / `fix` / `perf` / `security` 必须在正文写 1～5 行 `Changelog: <中文>`，描述用户能感知的变化，8～80 字、含中文、结尾不加句号。`Merge` 和 `Revert` 提交豁免。
3. 其他类型（`docs` 等）不强制写 `Changelog:`，写了会进更新日志的「其他变更」。
4. **不要加 `Claude` 或 `Co-Authored-By: Claude` 尾注。**

示例：

```text
fix(window): bind proxy atomically on window creation

Changelog: 修复创建窗口失败时遗留孤立代理记录的问题
```

CI 的 `changelog` job 会对 push 区间或 PR 提交跑同一套校验，历史存量提交的中文映射在 `scripts/changelog-legacy.json`。

### `pre-commit`

每次 `git commit` 前执行：

1. `node scripts/check-repo-hygiene.mjs --staged`：拦截密钥、禁止入库的文件和 JS 语法错误。
2. 暂存了 `app/core-rs` 的 `.rs` 文件：跑 `cargo fmt --all -- --check`。
3. 暂存了 `.ps1`：跑 PowerShell AST 语法检查。
4. **暂存了指纹相关文件**（`whorl-kernel`、`whorl-launcher`、`whorl-fpgen`、`whorl-model`、`whorl-proc` 目录下的文件，`app/core-rs/Cargo.toml` 或 `Cargo.lock`，`app/ui/src/components/WindowFormModal.tsx`，或 `scripts/verify-benchmark-gate.mjs`）：
   - 如果改了 Rust 部分，先 `cargo build --manifest-path app/core-rs/Cargo.toml -p whorl-cli` 编出 debug `whorl`，再跑 `node scripts/verify-benchmark-gate.mjs --whorl <debug二进制>`；只改了前端或门禁脚本时直接跑 `node scripts/verify-benchmark-gate.mjs`。
   - 门禁默认无头运行（脚本里设 `WHORL_WINDOWS_HEADFUL=0`），不会弹浏览器窗口。内核查找顺序为：命令行 `--kernel`（或环境变量 `WHORL_KERNEL`）> `data/kernel/aliasmode-chromium-159.0.8154.113-<platform>/` > `vendor/aliasmode-chromium-159.0.8154.113-<platform>/` > `kernel/...` > Windows 上已安装 Whorl 目录下的 `kernel/`。注意它**不会**去 `<home>/kernel/159.0.8154.113/...` 这种默认 `kernel install` 目录找，不在上述位置时用 `--kernel <chrome.exe>` 或 `WHORL_KERNEL` 指一下路径。

单独手动跑基准门禁：

```bash
node scripts/verify-benchmark-gate.mjs
# 指定内核路径（支持可执行文件、版本目录，或 <版本目录> 的上一层目录）：
node scripts/verify-benchmark-gate.mjs --whorl app/core-rs/target/debug/whorl.exe --kernel "<...>/aliasmode-chromium-159.0.8154.113-windows-x64/chrome.exe"
```

### `pre-push`

`git push` 前（删除分支/标签的推送除外）执行 `scripts/verify-fingerprint-gate.ps1 -Mode all`，即 L1 离线真内核 E2E（full 模式）加 L2 第三方 5 站门禁，全程无头。需要提前准备好：

```powershell
cargo build --manifest-path app/core-rs/Cargo.toml --release --locked -p whorl-cli -p whorl-detectprobe
./app/core-rs/target/release/whorl.exe kernel install 159.0.8154.113
```

手动单独运行：

```powershell
pwsh -NoProfile -File .\scripts\verify-fingerprint-gate.ps1 -Mode all   # all | l1 | l2
```

`--no-verify` 能跳过本地钩子，但跳不过 CI。CI 在 `push` 到 `main` 和所有 `pull_request` 上都会跑 `fingerprint-verify.yml` 的 L1（含基准门禁）和 L2（五站）。

## 5. 提交前必跑检查

前端有改动时：

```powershell
npm --prefix app/ui run typecheck
npm --prefix app/ui run test
npm --prefix app/ui run build
```

Rust 和桌面壳（`app/ui/dist` 已构建）：

```powershell
cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check
cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked

cargo fmt --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --all-targets --locked --features tauri/custom-protocol -- -D warnings
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --features tauri/custom-protocol

node scripts/check-repo-hygiene.mjs
node --test scripts/changelog.test.mjs
```

Windows 下顺手做一次全部 PowerShell 脚本 AST 检查：

```powershell
Get-ChildItem -Path .\start.ps1, .\stop.ps1, .\scripts\*.ps1 | ForEach-Object {
  $tokens = $null; $errors = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($_.FullName, [ref]$tokens, [ref]$errors)
  if ($errors.Count -gt 0) { throw "Parse error in $($_.FullName)" }
}
```

## 6. PR 验收与发版约定

- CI `windows`、`linux`、`changelog` 以及 `fingerprint-verify.yml` 的相关 job 全绿。仓库已没有 macOS CI job，涉及跨平台 FFI 时请自行在本机或交叉编译环境确认。
- 改了 API 路由或请求响应契约，同步更新 `openapi_spec.json`、`testdata/server/openapi.json` 和 golden 测试，并更新 `app/core-rs/ARCHITECTURE.md`。
- 引用第三方检测站结果时附采集条件和原始证据说明，不要手改分数。
- **平时只提交代码，绝不主动打 tag 或发版**。只有用户明确要求发版时才打 `vX.Y.Z-YYYYMMDD.<shortsha>` tag。发版前在 `CHANGELOG.md` 顶部写好对应基础版本号（如 `## 0.1.7`）的中文段落，可用 `node scripts/changelog.mjs --version 0.1.7 --write` 生成再润色，`release.yml` 会强制检查非空。
