# STATUS · 当前工程状态

> 本文档汇总 Whorl 开源主线的当前工程基线、验证口径与待完成事项。
> 早期内部迭代及已移除 Go 参照阶段的历史存档保留在本地归档分支，不再作为当前构建或运行口径。

---

## 1. 基线概览

| 维度 | 现行状态 |
|---|---|
| **开源协议** | `AGPL-3.0-only`（[`LICENSE`](LICENSE)，同步声明于 `app/core-rs/Cargo.toml` 与 `app/desktop/package.json`） |
| **后端实现** | 纯 Rust Cargo workspace（[`app/core-rs/ARCHITECTURE.md`](app/core-rs/ARCHITECTURE.md)，MSRV `1.88`，edition `2024`，**19 crates**，**94 条路由**，**67 条 OpenAPI paths**） |
| **前端控制台** | 零构建原生 ESM（[`app/ui/README.md`](app/ui/README.md)，15 条视图路由，支持 `whorl serve --ui app/ui` 或 Electron 加载） |
| **桌面壳** | Electron 桌面壳（[`app/desktop/README.md`](app/desktop/README.md)，后端拉起与单次自愈、代理 407 桥、Win32/X11 窗口排列、CDP 多窗同步） |
| **默认运行口径** | 生产**零 CDP**（`port=0`，`whorl-extctl` + MV3 SW provenance 握手 fail-closed）+ 全平台**默认无头**（`--debug-cdp` / `--headful` 均显式 opt-in） |
| **持久化与并发** | AES-256-GCM 加密存储 + Windows DPAPI / Unix `0600` 密钥保护 + `main-store.json.lock` 与 `runtime.json.lock` 跨进程排它文件锁 |
| **Native 补丁源包** | [`native/patches/0001..0006`](native/README.md)（面向 Chromium `150.0.7871.186`），已通过文本级 `git apply --check` 与验证器自测，**尚未编译为二进制** |
| **分发方式** | 二进制发布产物不进 Git（`dist/` 与 `vendor/` 均忽略），通过 GitHub Releases 或源码构建获取（见 [`SETUP.md`](SETUP.md)） |

---

## 2. CI 与本地硬门禁

GitHub Actions 工作流（[`.github/workflows/ci.yml`](.github/workflows/ci.yml)）在 **Windows (`windows-latest`) + Linux (`ubuntu-latest`)** 双平台强制执行以下门禁：

| 门禁 | 命令 | 说明 |
|---|---|---|
| Rust 格式检查 | `cargo fmt --manifest-path app/core-rs/Cargo.toml --all -- --check` | 硬门禁，零格式差异 |
| Rust Clippy 检查 | `cargo clippy --manifest-path app/core-rs/Cargo.toml --workspace --all-targets --locked -- -D warnings` | 硬门禁，零警告 |
| Rust 全量单测 | `cargo test --manifest-path app/core-rs/Cargo.toml --workspace --no-fail-fast --locked` | 离线/无内核可执行，跳过依赖外网或真实内核的 `#[ignore]` 用例 |
| 零 CDP / 无头回归 | `node app/desktop/tools/test-cdp-defaults.js` | 纯 Node 零依赖回归，锁死默认零 CDP 与默认无头策略 |
| Native 补丁自测 | `node native/verify-patches.mjs --selftest` | 校验补丁应用验证工具链与损坏补丁拦截逻辑 |
| 开源卫生门禁 | `node scripts/check-repo-hygiene.mjs` | 校验 AGPL-3.0 对齐、禁止跟踪二进制/密钥、无敏感路径/非 RFC 5737 代理泄露、JS/MJS 语法 |
| PowerShell 语法检查 | PowerShell AST 解析 `start.ps1` / `stop.ps1` / `scripts/*.ps1` | Windows job 专属 |

> **边界说明**：CI 不下载外部 Chromium 内核、不连接真实代理或第三方检测站；CI 全绿代表代码契约、加密存储、默认安全策略与脚本语法通过，**不代表第三方检测站全绿**。

---

## 3. 已完成的关键加固项（Rust 基线）

- **进程与 I/O 稳定性**：Windows `open --detach` 引入 `StdInheritGuard` 临时清除 stdio 句柄继承位，避免子进程阻塞管道 EOF；`whorl-store` 与 `whorl-launcher` 均落盘跨进程排它文件锁。
- **零 CDP Fail-Closed 握手**：生产模式由 MV3 扩展后台 `sw.js` 通过 `chrome.scripting.executeScript` 在 MAIN world 读回核心属性并校验 8 个访问器与 7 个 intrinsic 的原生来源形状，`bridge.js` + `whorl-extctl` 任一步骤异常或 `preWebdriver !== false` 即销毁进程并报 `injection_unavailable`。
- **指纹与检测细节修复**：
  - `OfflineAudioContext.startRendering` 跳过全静音缓冲；
  - `whorl-fpgen` 随机生成固定为 Chrome 档（显式品牌覆盖仍保留），规避 vendor Chromium 150 下随机 Edge 触发 PDF viewer OOPIF 差异的问题；
  - Windows 候选字体表扩至 56 项覆盖宿主机已安装字体，`whorl verify` 对无拉丁字形的图标字体单独归类，避免自检误报；
  - 代理启动参数仅对实际代理主机追加 `--host-resolver-rules` `EXCLUDE`，防止非回环上游代理触发 `ERR_PROXY_CONNECTION_FAILED`。
- **零预置节点与脱敏**：移除运行时内置中转节点目录，`default_network_state` 不包含任何默认代理地址或凭据；前端示例全面迁移至 RFC 5737 / RFC 2606 保留地址。
- **前端与桌面壳一致性**：后端返回明确 HTTP 4xx/5xx（如 `409 cdp_unavailable`）时前端不再误回落 mock；各视图接入过期异步回调守卫；OpenAPI 视图实时渲染 `/openapi.json`；删除工作空间迁回 `default` 自动兜底配额上限；桌面壳 Windows 端口探测与 `vendor/` 内核目录扫描跨平台化。

---

## 4. 已知未闭合项与演进方向

完整计划与分阶段拆解见 [`docs/ROADMAP.md`](docs/ROADMAP.md)，平台细节见 [`WINDOWS-PORT.md`](WINDOWS-PORT.md)：

1. **Native Chromium 补丁编译落地**：在独立构建机执行 [`scripts/build-whorl-kernel.ps1`](scripts/build-whorl-kernel.ps1) 编译 `native/patches/0001..0006`，并补齐 Browser 侧 `RenderWidgetHostImpl::GetScreenInfos()`（彻底消除 Windows 有头 `cssLeak`）与隐蔽 CDP 补丁。
2. **统一内核抽象与三档 Profile**：在 `whorl-kernel` 引入 `KernelFlavor`，实现 `daily` / `stealth` / `agent` 三档运行模型与多内核免重启切换。
3. **第三方检测闭环**：在显式 `--debug-cdp` 环境下重采修复后五站全量基线并自动附带 `.meta.json` 元数据（本地采集脚本见 `scripts/detectprobe-baseline.ps1`）。
4. **AI Agent 与爬虫增强**：实现原生 MCP Server（`whorl mcp`）、升级 `whorl-extctl` 为零 CDP 双向控制通道、补齐代理池巡检/轮换与人机协同接管。
5. **工程与分发完善**：拆分大文件、公网真实 IMAP 验证、Windows 代码签名与标准安装包。
