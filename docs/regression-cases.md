# 窗口、代理、备份和升级回归用例

以下用例使用临时目录、测试进程和虚构凭据。手工联调前单独设置测试数据目录，不要对正在使用的环境执行删除或迁移。Windows 安装版布局迁移使用独立测试机或虚拟机，设置 `WHORL_HOME` 会跳过该迁移。

## 用例与通过条件

| 编号 | 场景和步骤 | 预期结果 | 自动化测试位置 |
|---|---|---|---|
| 01 | 将测试辅助进程的 PID 写入过期窗口记录，调用关闭；再让另一进程占用记录中的调试端口 | 无关进程继续运行，端口归属不符时拒绝发送关闭命令 | `whorl-launcher/src/open.rs` |
| 02 | 新建未绑定代理的窗口，再将已绑定窗口切回跟随全局并重新编辑 | 未绑定时只展示跟随全局，提交空代理 ID，不改全局网络模式 | `WindowFormModal.test.tsx` |
| 03 | 导出包含超限文件、过多条目、超限 Cookie 的备份；收集后缩短或删除文件；另用正常数据往返导入 | 异常时明确失败，正常备份可恢复。条目预算包含清单、目录和 Cookie | `bundle_crypto_archive.rs`、`bundle_routes.rs` |
| 04 | 自动模式下断开后端后创建、编辑和删除窗口，再模拟写请求超时 | 请求报错，不写演示数据，不重复提交。显式演示模式仍可用 | `api.test.ts` |
| 05 | 保存探测前的代理快照，分别在返回前重命名、改密码、删除代理 | 保留新名称，密码变化或代理删除时拒绝过期结果，不复活记录 | `whorl-server/src/routes_misc.rs` |
| 06 | 只改协议或密码再测试；在结果返回前修改草稿 | 检测使用当前表单，丢弃迟到结果，清理临时代理 | `WindowFormModal.test.tsx` |
| 07 | 在迁移完成标记的位置创建同名目录，令最后一步失败，移除冲突后重试 | 失败时旧数据、密钥、原目标及标记保持完整，阻止启动；重试成功 | `migration.rs` |
| 08 | 分别执行默认删除（移入回收站）、勾选「跳过回收站」彻底删除、回收站恢复与清空；覆盖归档成功、失败与原目录不存在的情况 | 默认软删把 profile 压缩到 `trash/<id>.tar.gz`（跳过纯缓存目录）并可解压恢复；恢复失败保留回收站记录和压缩包；彻底删除或清空清理本地目录与压缩包，绝不生成 `archives/`；删除弹窗为独立确认框，toast 为单行结果 | `whorl-server/tests/trash.rs`、`WindowsWorkbench.test.tsx`、`TrashView.test.tsx` |
| 09 | 从服务端修改内核路径，检查 CLI 管理器；接管测试浏览器后执行关闭全部 | 两端共享状态，接管的测试进程退出，正确清理记录 | `whorl-cli/src/commands.rs`、`whorl-launcher/src/open.rs` |
| 10 | 同窗口重开后触发旧会话的退出清理和接管回写，覆盖 PID 相同但启动时间不同的情况 | 新会话和运行记录保持不变 | `whorl-launcher/src/runtime.rs`、`open.rs` |
| 11 | 开启全局锁，临时解锁一个窗口，仅修改代理密码后保存 | 为当前窗口创建新绑定，不更新共享代理，不关闭全局锁 | `WindowFormModal.test.tsx` |
| 12 | 更换代理端口，密码留空，检查新代理请求 | 明确提示不继承原密码，不自动向新节点发送旧凭据 | `WindowFormModal.test.tsx` |
| 13 | 向已有窗口连续导入两次包含同一新代理的备份 | 首次返回 `proxyCreated=true`，复用时为 `false` | `bundle_routes.rs` |
| 14 | 分别准备内容相同、缺文件、同长度不同内容的同名内核目录 | 仅删除完全一致的冗余副本，另外两种情况保留源并报告警告 | `migration.rs` |
| 15 | 窗口运行时导出历史、IndexedDB 或全部数据，再分别导出配置和 Cookie | 离线数据返回 409，原窗口保持运行。配置可以导出，Cookie 需要可用的控制会话 | `bundle_routes.rs` |
| 16 | 模拟独立 CLI 启动期间持有窗口文件锁，在锁释放前写入运行记录 | 导出等待启动完成，再检查进程状态，拒绝读取运行中的 Profile | `bundle_routes.rs` |
| 17 | 用统一版 `Whorl CLI serve` 启动本机服务，持续读取输出并轮询健康检查 | 服务启动后 `/health` 返回 200，测试退出时回收子进程及输出读取线程 | `unified_cli.rs` |
| 18 | 内核下载/安装过程中取消任务，或同时取消多个任务 | 只有运行中的任务被取消；暂存目录的 `.part` 和临时解压目录被清理，已安装的旧内核目录保持完整可用 | `whorl-server/src/kernel_jobs.rs`（`cancel_during_download_keeps_old_kernel_and_cleans_staging` 等） |
| 19 | 有历史出口记录的窗口，探测到本次出口 IP 变化时请求 `POST /windows/{id}/open` | 首次返回 `409 exit_change_confirm` 并附变化前后 IP，不启动窗口；带 `confirmExitChange: true` 重试后按新出口对齐时区语言再打开 | `whorl-server/tests/routes_windows_runtime.rs`、`whorl-server/src/risk.rs` |
| 20 | 未设 `screenPreset` 的默认窗口、显式设预设的窗口，以及开启宿主设备画像（字体白名单/隐藏媒体设备）的窗口分别生成启动参数 | 屏幕宽高与 DPR 来自同一组数值，下发配对的 `--fingerprint-screen-width/height` 与 `--force-device-scale-factor`，窗口位置不超出屏幕边界；宿主设备画像把宿主屏幕写入 `--apostate-profile` 且不强加 DPR flag | `whorl-kernel/src/args.rs`、`whorl-kernel/tests/flavor.rs`、`whorl-launcher` golden 测试 |

## 执行自动化测试

在仓库根目录使用已安装的前端依赖和 Rust 工具链运行。跑桌面壳的 `cargo test` 前先执行 `npm --prefix app/ui run build` 生成 `app/ui/dist`（或者临时建一个空的 `app/ui/dist` 目录，编译期宏只检查目录存在）。网络集成测试需要允许本机回环连接。改了 `whorl-kernel` / `whorl-launcher` 等指纹相关 crate 时，`git commit` 的 `pre-commit` 钩子还会自动跑无头的 `verify-benchmark-gate.mjs` 基准门禁（本机需已装默认内核，必要时用 `--kernel` 指定路径）。

```powershell
npm --prefix app/ui run typecheck
npm --prefix app/ui run test
cargo test --manifest-path app/core-rs/Cargo.toml --workspace --locked --no-fail-fast
npm --prefix app/ui run build
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --features tauri/custom-protocol
```

## 真机补充验收

Windows 跨盘自动化用例需要两个可写卷。将 `WHORL_TEST_OTHER_VOLUME` 设置为与 `TEMP` 不同卷上的现有可写目录。测试只在两个目录下创建独立的临时子目录。

```powershell
cargo test --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --locked --lib migration::tests::layout_upgrade_across_real_windows_volumes -- --ignored --exact
```

- 使用临时环境分别选择全局直连和系统代理，启动未绑定窗口，通过受控测试服务核实两次请求的实际出口。
- 通过 API 启动测试窗口，写入可识别的本地数据，向独立运行的 `serve` 发送 Ctrl+C。确认浏览器退出，运行记录清理，重开后数据可读。
- 在隔离的 Windows 安装环境执行一次跨盘升级，检查新目录、备份目录与日志。用测试环境打开迁移后的窗口并核对书签和设置，再重启确认不会重复迁移。
