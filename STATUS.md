# STATUS · 现在到底什么状态

## 0. 现行 Rust 开源状态（以此为准，2026-12-23 更新）

> **注意**：下文中 §1–§4 的 `go build` / `go test` / `15,719,757 B` 等读数属于 **2026-12-06~12-08 的历史 Go 参照阶段存档**（Go 后端代码已从仓库移除）。**当前现役主线全面基于 Rust（`app/core-rs`，19 个 crate）**，最新状态与规划请优先看本节与 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

| 维度 | 现行状态 |
|---|---|
| **开源协议** | `AGPL-3.0-only`（[`LICENSE`](LICENSE)，同步写入 `app/core-rs/Cargo.toml` 与 `app/desktop/package.json`） |
| **后端实现** | Rust Cargo workspace（[`app/core-rs`](app/core-rs/Cargo.toml)，MSRV `1.88`，edition `2024`，19 crates，94/94 路由，67 OpenAPI paths） |
| **默认运行口径** | 生产**零 CDP**（`port=0`，`whorl-extctl` + MV3 SW provenance 握手 fail-closed）+ 全平台**默认无头**（`--debug-cdp` / `--headful` 均为显式 opt-in） |
| **持久化与并发** | AES-256-GCM 加密存储 + Windows DPAPI 密钥保护 + `<home>/main-store.json.lock` 跨进程文件锁；`runtime.json` 跨进程文件锁 |
| **分发方式** | `dist/whorl.exe` 已移出 Git 跟踪，发布产物改走 GitHub Releases；`vendor/` 内核不进 Git（按 [`SETUP.md`](SETUP.md) 获取） |
| **CI 与门禁** | Windows + Linux 双平台 CI：`cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test --workspace --locked`、Node 零 CDP 回归、`native/verify-patches.mjs --selftest`、全量 PowerShell AST 与开源卫生检查 |
| **已知未完成主项** | Native Chromium 补丁编译落地（`native/patches/0001..0006` 已 apply-check 未编译）、修复后五站全量重采、三档 Profile（`daily`/`stealth`/`agent`）与 `whorl mcp`，详见 [`docs/ROADMAP.md`](docs/ROADMAP.md) |

---

## 历史 Go 参照阶段存档（2026-12-06 ~ 2026-12-08，仅供追溯）

> 以下内容保留自 Go 阶段多轮红队与字体/指针回归记录；Go 源码目录 `app/core/` 已移除，请勿再按下列 Go 命令执行构建。

> 一页纸。**数字打架时以本页为准。** 更新于 **2026-12-08 13:2x（改名修复轮）**：`inject.DefaultMarkerKey` 改为中性 `__fpv1__`、`desktop` userData 迁移死代码修掉、二进制重建 **`6b535ddf…` / 15,719,757 B**；上一轮是 2026-12-08 凌晨（**第二十八轮：`final-merge` 收口 —— 合流 `fix-desktop-pointer` + 重建 + 全绿回归 + `-race`**；二进制 `e83e1053…` / 15,687,112 B，**0 触控桌面档的 pointer/hover 翻对了**，见 §1 与 [`DELIVERY.md`](DELIVERY.md) §4.3.24）。上一轮是第二十七轮 `merge-ship`（五路合流 + B2 `standard` font bug 修掉，`849c4df9…` / 15,686,704 B，**B2 `sameWidthCount` 3 → 0**）；再上一轮是第二十六轮 `wrapup`（`last-patch` 合流 + 全量回归），再上一轮是第二十五轮 `fc-shield`（字体层从「等于裸核」修到「身份一致」）。
> 证据目录：`logs/audit-2026-12-06/`（`verify-report.md` / `features-recheck.md` / `known-gaps.md` / `fixA`–`fixD` 四份修复报告 / `fixcanvas-report.md` / `fixfonts-report.md` / `fixfontdup-report.md` / `fixshape-report.md` / `deliver-report.md` / `finisher-report.md` / `ship-report.md` / **`lastpatch-report.md`（第二十六轮的输入）** / **`wrapup-report.md`（本轮）**）；全站终测 `logs/finalretest-2026-12-07/`（`final-report.md` + `raw/`，跑在 `3410412c…`）；**最终验收 `logs/accept-2026-12-07/`（`FINAL-ACCEPTANCE.md` + `raw/`，跑在 `1f51fd0a…`）**；**第二十一轮全站复核 `logs/finalaudit-2026-12-07/`（`FINAL-VERDICT.md` + `raw/`，跑在 `19127223…`，含旧版 A/B）**；**第二十四轮 `verdict` 全站终测 `logs/verdict-2026-12-07/FINAL-VERDICT.md`（`ed50d1a9…` / `5b8e70e5…`，**最近一次全站**）**；**第二十七轮五路报告 `logs/audit-2026-12-08/`（`fallback-verdict.md` / `fixsamewidth-report.md` / `fixtz-report.md` / `fixpointer-report.md` / `fixheadless-report.md` / `pixelscan-probe.md` / **`mergeship-report.md`** / `fixdesktoppointer-report.md` / `regreen-report.md` / **`finalmerge-report.md`（本轮）**）**。

---

## 1. 一句话结论

**0 触控桌面档的 pointer/hover 翻对了（9 条查询全部对上真 Windows 桌面），B2 的等宽 CJK 仍是 0 —— 这两句一起读。**

现役二进制 **`6b535ddf74cc1abeb99cfdc26b0861b8` / 15,719,757 B** / sha256 `e5c30cf9…`（**2026-12-08 13:21 `go build -trimpath` 重建**，改名修复轮：`inject.DefaultMarkerKey` 改为中性 `__fpv1__` + userData 迁移修死代码；两次独立构建 `cmp` = IDENTICAL）。**上一代 `e83e1053df9d70ec7ed17edbbb90278b` / 15,687,112 B**（第二十八轮 `final-merge` 收口，下面所有 §3.x 的站点读数都是那一代跑的 —— 本轮只改常量与迁移，未重跑七站）。上一代 `e83e1053…` 自身 = 更早的 `849c4df9…` + `fix-desktop-pointer`（0 触控档的桌面 pointer/hover blink-settings）。以下 A2/B2 站点读数均来自 `e83e1053…`，本轮未复测：**A2（windows / maxTouchPoints=0）实测**：`(pointer: fine)=true` / `(pointer: coarse)=false` / `(pointer: none)=false` / `(any-pointer: fine)=true` / `(any-pointer: coarse)=false` / `(hover: hover)=true` / `(any-hover: hover)=true` —— 逐条对上真 Windows 桌面；30 条 `@media`↔`matchMedia` `diff=[]`（`e896adcf`）；creepjs `lies=0`、`likeHeadlessRating` **31%**、两条哈希相等在 `ff9efd09`。**B2（10 点）逐位不变**：`b8f6ae60` 哈希、31%、`diff=[]`。回归 **16 包全 ok / 0 FAIL**，`-race` **16 包 ok / 0 处 DATA RACE**。

**这一代最重要的一条不是代码，是判据：**

> **「与裸核一致」不等于「正确」。** 裸核读数是「**我们跑在哪**」（headless Linux，无输入设备 → `pointer: none`），不是「**我们声称是什么**」（Windows 桌面，必有鼠标）。判正确性的标准是**真机形状**。裸核只用来排除「本来就这样」的项（sannysoft 全绿、EFF 恒唯一 —— 裸核也一样，无区分力），不能拿它判定「我们应该怎样」。两个方向都对且必须不同：**Linux 档要的是与裸核一致**（`ae11403f`），**Windows 档要的是与裸核不一致**（`e896adcf` ≠ `ae11403f`）。

上一轮 `fix-pointer` 把「A2 与 bare 逐条相同」当成了达成条件 —— 那个陈述本身是真的，但被误用作"正确"的判据。本轮把该子测换成 `windows/touch=0/desktop` 并在注释里写明翻案理由（避免下一个人看到 diff 以为是回退）。详见 [`DELIVERY.md`](DELIVERY.md) §4.3.24 与 [`fixdesktoppointer-report.md`](logs/audit-2026-12-08/fixdesktoppointer-report.md) §7。

**上一代（第二十七轮 `merge-ship`，`849c4df9…` / 15,686,704 B）留下的读数仍然成立**，下列四段是它的账，本节保留以便对照：


**B2 的 3 个已归零**：`sameWidthCount` **3 → 0**（36 族全保留）。根因不是「挑错字面」，是 conf 把 `NotoSansCJK*` 全 reject 之后 `standard.Zyyy` 退化成宿主上**不存在**的 `Noto Sans JP`（该名来自 Chromium 的 lang→family 候选表，`fc-list` 零命中）→ absent 穿透到 `Unifont`（等宽位图）→ 而 `Unifont` 又被改名成 `Courier New`，**落点自己钉在 claim 上**。修法：比例 CJK 面当「回退锚点」保留。absent 四元回到裸核 ja 的 `499.032|632.160|1092.816|159.696`（i/m=**0.297 比例**，与真机 `MS PGothic` 同型）。

**A2 仍有 2 个，但已改判**：`Times New Roman`（真 Windows 的 `standard` 就是 TNR，absent 必然落它 → **正确形状，P1 撤销**）+ `Segoe UI Emoji`（同一字面承载两条 claim 的次生项，真机可区分所以是真破绽，但检测方得**同时**量两个具名族并比对 → **P2，不修**）。详见 §4 F1 与 [`mergeship-report.md`](logs/audit-2026-12-08/mergeship-report.md) §2。

**工程面（本轮实跑，`e83e1053…` 上）**：`gofmt -l .` **空**；`go build ./...` exit 0；`go vet ./...` exit 0；`go test ./... -count=1 -timeout 30m` → **16 包全 ok / 0 FAIL**（`launcher` 90.995s / `server` 241.911s / `store` 11.981s，其余 ≤2s，全程 load1 4.2–8.3）；`go test ./... -race -count=1 -timeout 40m` → **16 包 ok / 0 FAIL / 0 处 `DATA RACE`**；`go build -trimpath` 两次 → `cmp` **IDENTICAL**。verify 硬指标 B2 **`14/14`**、exit 0（软红 1 条，是过期判据 —— 「measureText 无假偏移」要求未安装族与乱写族名同宽，而 `Segoe UI` 现在是真装的真族，该判据方向已过时；本轮未跑 verify，引用上一代同二进制内核路径）。

**上一代「四条必须记账的」（第二十七轮口径，仍然成立，不合并成"全过"）**：

1. **同宽族：B2 已归零（3 → 0，本轮修掉）；A2 = 2，一条撤销一条降 P2**。A2 的 `Times New Roman ≡ absent` 是真机语义（真 Windows 的 `standard` 就是 TNR）→ **P1 撤销**；`Segoe UI Emoji` 与 TNR 撞同一字面是真破绽，但检测方得**同时**量两个具名族并比对（成本高一个量级）→ **P2，不修**。见 §4 F1 与 [`fallback-verdict.md`](logs/audit-2026-12-08/fallback-verdict.md)。
2. **判据口径已统一到四元签名**（本轮合流）：硬行「字体度量签名互异(四元)」取代旧的「三重相等(存活/形状类/12px整数宽)」；整数宽降为**信息行**（`A2 18/18` 这类读数如实显示、不进 fail）；名字-形状降为软行（硬判折进四元那条）。`HardTotal` 仍 **14**、表 **48 行**、`info` **8**。
3. **二次剔除默认关闭 + 平台默认族预剔除已撤销**：`FcPruneByEnvAbsent` 在真机上从未生效（恒 `剔除 0 换字面 0`），却让每窗口多起 2 个 chrome（Open 18.9s > 预算）→ 代码保留、`WHORL_FCSHIELD_ENVPRUNE=1` 才启用。**本轮另外撤销了 `FcDefaultFontClaims` 的预剔除调用** —— 它当初是为掩盖 B2 那个 `standard` bug 才砍掉 5 个声称族（`Times New Roman`/`Arial`/`Consolas`/`Lucida Console`/`Segoe UI Emoji`/`MS Gothic`/`Yu Gothic`）；锚点修好之后构造性恒等消失，这 5 个族该还回来 —— 实测 `load` 11/51 → **12/51**。
4. **站点侧：最近一次全站终测仍是 `verdict` 那轮的 `ed50d1a9…`**（见 §5 前置警告）。第二十七轮只跑了 B2 的 creepjs；**第二十八轮（本轮）跑的是 creepjs 的 A2 + B2 两档**，browserleaks `/fonts`、browserleaks `/canvas`、pixelscan、EFF、WebRTC、sannysoft **在新二进制 `e83e1053…` 上一个都没跑**。这是仍然最该记账的未验项。

---

## 2. 当前口径清单（谁说了算）

| 维度 | 当前口径文件 | 为什么是它 |
|---|---|---|
| **工程/功能完成度** | [`app/FINAL-SIGNOFF.md`](app/FINAL-SIGNOFF.md) + [`DELIVERY.md`](DELIVERY.md) §4.3.13 | 唯一覆盖 12-06 构建的签收；§4.3.x 是逐轮修复登记簿，晚于所有验收单（最新 §4.3.15 是 12-06 第十五轮复核） |
| **功能做没做（逐条）** | [`app/FEATURES.md`](app/FEATURES.md) | **41 ✅ / 24 🟡 / 3 ⛔**（68 条；§二 26 行 21/5/0、§三 42 行 20/19/3）。这是 2026-12-06 对码后的口径，晚于 40/25/3 |
| **指纹能力边界** | [`app/REALWORLD-SUMMARY.md`](app/REALWORLD-SUMMARY.md) + [`app/REALWORLD-TEST-3.md`](app/REALWORLD-TEST-3.md) | 没有文档 supersede 它们；但**测的是 12-05 18:03 之前的二进制** |
| **二进制/回归事实** | [`DELIVERY.md`](DELIVERY.md) §一（md5 **`e83e1053df9d70ec7ed17edbbb90278b`** / **15,687,112 B**，第二十八轮 `final-merge` 收口重建、两次独立重建 `cmp` = IDENTICAL、`find *.go -newer` = 0；上一版 `849c4df94eaffcb2d20fa7c40c109756` / 15,686,704 B 是第二十七轮 `merge-ship`（不含 `fix-desktop-pointer`）；再上一版 `6932efeed5bc723ebf113f087d4ab35d` / 15,589,198 B 是第二十六轮 `wrapup`；再上一版 `30b75803c3f123ee4ba3214d003b5cf0` / 15,546,396 B 是第二十五轮 `fc-shield`；再上一版 `ed50d1a9639fcaa72bd6788bf4e1208b` / 15,381,456 B 是第二十三轮 `tokenfix`（**最近一代跑过全站终测**，`logs/verdict-2026-12-07/`）；再上一版 `1f51fd0a…` / 15,345,378 B 是第十八轮） | 唯一给了最终 md5 的地方 |
| **已知限制** | [`README.md`](README.md) §七（**35 条**） | 限制清单唯一真源；`DELIVERY`/`START-HERE` 只是引用 |
| **verify 口径** | [`app/FEATURES.md`](app/FEATURES.md) §六 | 硬指标 **14 条**（`HardFields` + `hardExtraFields`）、表格 **48 行**（第二十六轮：新增「字体整数宽互异(信息)」，A2 实测 `rowsTotal 48 / info 8`）。字体核心硬行 = **「字体度量签名互异(四元)」**（`sig4Distinct == survivors` 且 `violations == 0`，把名字-形状折叠进来）；「字体整数宽互异(信息)」是**信息行**（不进 fail）；「字体名字-形状零矛盾」降为**软行**（仍红仍进 `summary.fail`）。历史：第二十轮 `fix-shape` 增 `字体名字-形状零矛盾` / `空白页 FontFaceSet 为空`，核心行改「三重相等」；第二十二轮 `fix-check` 增 `fonts.check↔可渲染零矛盾(全候选)` 判硬；第二十三轮 `tokenfix` 把表外族与 `NoSuchFontXYZ` 降为信息行；**第二十六轮 `wrapup` 把核心行换成四元、整数宽降信息**（`HardTotal` 三次改动均保持 14）。CLI `--json` 与 HTTP `GET /windows/{id}/verify` 均已返回 `summary{rowsTotal/hardTotal/hardPass/fail/info}` 与 `warnings[]`。**退出码只看硬指标**（`fail>0` → exit 1，含 `--json` 三种语序；软项红只出 stderr 提示）。JSON 里 `fail`（别名 `hardFail`）= 硬指标失败数，`summary.fail` = 含软项失败数 |

**被 supersede 的（别当现状读）**：

| 文档 | 内容日期 | 被谁覆盖 | 覆盖点 |
|---|---|---|---|
| `app/SHIP.md` | 12-06 00:00–00:50 | `DELIVERY.md` §4.3.9 / §4.3.10 | 填表、race、brand→UA、OpenAPI、puppeteer-extra 全已修 |
| `app/SHIP-FINAL.md` | 12-06 02:40–03:10 | 同文 §⑥ 自身 | P0 端口竞态、P1 代理校验等全已修 |
| `app/DELIVERY-SIGNOFF.md` | 12-06 04:13–05:12 | `DELIVERY.md` §4.3.11 | B1 空 profile 导出、B2 platformVersion |
| `app/ACCEPTANCE-ALL.md` | 12-05 21:14–22:30 | `DELIVERY.md` §4.3.7 / §4.3.9 | 两条 P0、五条 P1、两条 P2 |
| `app/FINAL-CHECK.md` | 12-05 16:37–17:18 | `SHIP.md` / `FINAL-SIGNOFF.md` | `-race` 结论曾推翻后修正（`:129-135`） |
| `app/REALWORLD-TEST.md` / `-2.md` | 12-05 | `REALWORLD-TEST-3.md` | 392 lies 与中间态 |

> ⚠ **mtime 陷阱**：`ACCEPTANCE-ALL.md` / `SHIP.md` / `DELIVERY-SIGNOFF.md` / `FINAL-CHECK.md` 的 mtime 都是 12-06 08:31–08:34，但**内容是 12-05 / 12-06 早晨的**。判新旧只看文内日期 + 有没有更晚的修复登记，**不看 `ls -l`**。

---

## 3. 修了什么（截至第二十轮共 13 组，一条一行；⑦–⑪ 是第十六轮，⑫ 是第十八轮，⑬ 是第二十轮）

> ⑦–⑪ 四组（canvas 语义 / 字号漂移 / 字体四者 / 触控同向）**已在 12-07 交付版 `3410412c…` 的全站终测里复核成立**（⑨「四者」在 §4.3.17 / ⑫ 里扩成**五者**，⑬ 又把判据换层），读数见 §3.2 与 [`logs/finalretest-2026-12-07/final-report.md`](logs/finalretest-2026-12-07/final-report.md)。

| 组 | 一句话 | 报告 |
|---|---|---|
| ① | **taskbarHeight 跨 OS 同源**：`fpgen/taskbar.go` 新文件，`ExpectedOf` 单一出口，mac/linux 默认置 0 让 OS 兜底（实测 1380/1400/1415/1413 四值互异，改前后三个全是 1400） | `fixA-report.md` §问题 1 |
| ② | **`navigator.storage.estimate()` 注入**：`patchStorage`，quota = `storageQuota` MB，usage 由 seed 定档 3%–7%（实测 `quota=10737418240 / usage=322122547`、`ownKeys=quota,usage`、幂等） | `fixA-report.md` §问题 2 |
| ③ | **4 个死字段删除**：`CanvasValue`/`AudioContextValue`/`WebGLMirrorValue`/`SpeechVoicesValue`；`ClientRectsValue` 保留并标「预留」（判据是"替代路径已达成同样效果"） | `fixA-report.md` §问题 3 |
| ④ | **`/proc/<pid>/cmdline` 单串两级解析**：`cmdline.go` 新文件，修 su/PAM 会话 100% 起不来；顺带修 `PIDIsChromeFor` 会删活环境记录（修后 `fail=0 total=11`、`复用已开实例 76ms`） | `fixB-report.md` §问题 1 |
| ⑤ | **UI 补 7 个字段入口 + 设置页 5 处假动作整改 + `collect()` 无条件回传 readonly UA**：7 字段真落库、清理/选目录如实禁用、快捷键真录制、`userAgentManual` 不再被冻住 | `fixC-report.md` |
| ⑥ | **verify 扩项**：硬指标 9→11、表格 29→41 行、新增 `summary`（CLI `--json` 与 HTTP `/verify` 双端已接）；负对照 `Asia/Tokyo+en-US` 现在能红（`10/11 exit=1`） | `fixD-report.md` §2/§4 |
| ⑦ | **canvas 抖动语义收口**：verify 两条软判据从「开抖就期望每次读不同」改成「同会话内恒定（跨重启换盐）」，两档都 `fail=0` | `fixcanvas-report.md` §6；`finisher-report.md` 表2 |
| ⑧ | **字号累积漂移**：抖动后的字号不再写回 `this.font`（改 save/restore），3500 次 `fillText` 后 `ctx.font` 从 43.812px 回到原值 | `fixcanvas-report.md` §2 |
| ⑨ | **字体四者对齐**：`51/51/51/20` → **20/20/20/20**；删 ±0.4px 假偏移；`check(NoSuchFontXYZ)` 改回 false | `fixfonts-report.md` §3.3/§4 |
| ⑩ | **触控信号同向**：注入层装 `ontouchstart` + `TouchEvent`，`maxTouchPoints=10` 时 `'ontouchstart' in window` 与 `maxTouchPoints` 同向 | `fixfonts-report.md` §3.2/§3.3 |
| ⑪ | **触控 pointer 内核 flag**：`ArgsCore` 在 Windows + `maxTouchPoints>0` 时合并 `--blink-settings=primaryPointerType=2,availablePointerTypes=6,primaryHoverType=2,availableHoverTypes=2`，`(pointer: coarse)` 与 `(any-pointer: coarse)` 同时翻 true 且 `@media` 与 `matchMedia` 一致；`ArgsCompat` 刻意不加 | `finisher-report.md` 表2 |
| ⑫ | **字体族间互异 + verify 第五判据**（第十八轮）：注入层按三档宽度签名分组只留一个族名（`fix-fontdup` 定版，本轮未动）；verify 新增 `fontDistinctWidthCount` 探针，核心行从「四者相等」扩成「五者相等」（+`render == distinct`），字段名 `字体五者相等(size/枚举/check/可渲染/互异宽度)`，判**软**（红进 `summary.fail` 不进退出码）；新增 `TestFontsDistinctWidthsCatchesN8` 用「20 名 / 12 字面」的假读数钉死回归 | `fixfontdup-report.md` §3/§8；`ship-report.md` 表 2 |
| ⑬ | **字体四道判据换层 + verify 硬指标 11→13**（第二十轮，`fix-shape` 定版）：① 空白页 `document.fonts` 交回原生（`size/forEach/has/迭代` 不再接管，`add/delete/clear` 随之正确）；② 名字-形状硬校验（等宽表 30 名 / 比例表 120+ / 符号字体无条件砍）；③ 形状向量 `(mono, i/m, kern, W/i)` 分组只留一个（保留序 `fontRank`→`fontCanon`）；④ 12px 整数宽去重；verify 新增两条硬判据（名字-形状零矛盾、空白页 FontFaceSet 为空），字体核心行由「五者相等」改为「三重相等」，表格 42→46 行 | `fixshape-report.md` §§3–5；`deliver-report.md` |
| ⑭ | **字体「回退锚点」保住 + 平台默认族预剔除撤销**（第二十七轮）：比例 CJK 面（`NotoSansCJK*`/`NotoSerifCJK*`/`SourceHan*`）识别为 `fcFallbackAnchorPath`，**可存在、不可分配、不许 reject**；`FcDefaultFontClaims` 的预剔除调用撤销；落点簇收窄为「只留落点」。实测 **B2 `sameWidthCount` 3→0**、absent 回到裸核 ja 的 `499.032\|632.160\|1092.816\|159.696`（i/m=0.297 比例）、`load` 11→**12/51**、Linux 族名漏出 11→**0** | [`mergeship-report.md`](logs/audit-2026-12-08/mergeship-report.md) §2 |

---

## 3.1 第十六轮（收口轮）专属：只在这一轮成立的读数

| 项 | 读数 |
|---|---|
| 交付二进制 | `15,332,442 B` / md5 `3410412c5acacc610848abead35f0584` |
| 全量回归 | 15 包 ok / 0 FAIL / **667** `=== RUN`（552 顶层 + 115 子 / 663 PASS / 5 SKIP） |
| `-race` | 15 包全绿 / **0 处 DATA RACE**（load1≈4.2 实跑） |
| canvas 同页三次 | `7998133d` / `7998133d` / `7998133d`（`allSame=true`） |
| 字体四者 | 20 / 20 / 20 / 20（`fourWayEqual=true`） |
| 触控 pointer | `(pointer: coarse)=true`、`(any-pointer: coarse)=true`、`@media`↔`matchMedia` `diff=[]` |
| 矛盾环境 verify | 文本 exit 1 / `--json` exit 1（`hardPass 10/11`） |

## 3.2 第十七轮（全站终测）专属：交付版上跑出来的读数

二进制 `3410412c…` / 15,332,442 B，2026-12-07 03:44:20–04:48:05，二进制全程未变（起测/收尾 md5 一致、`find -newer` 均 0）。环境与上一轮同 seed 同参数（A2/B2/C2/D2 + 裸核）。

| 项 | A2 | B2 | C2 | D2 | 裸核 |
|---|---|---|---|---|---|
| canvas Signature（会话内恒定） | `B35B322C…077E` | `3B16AA90…CB2E` | `DC973288…F61F` | `C68A37E0…FD21` | `F73CB0E4…0BEA` |
| sannysoft Canvas1..5 | `-1019933326` ×5 | `1465857189` ×5 | `373121122` ×5 | `2007962523` ×5 | `-419353324` ×5 |
| 字体 size/枚举/check/render | 20/20/20/20 | 25/25/25/25 | 32/32/32/32 | 25/25/25/25 | 0–1 |
| 名字数 → 宿主字面数 | **20 → 12** ⚠️ | 25 → 13 | 32 → 13 | 25 → 13 | — |
| `check(NoSuchFontXYZ)` | false | false | false | false | true |
| `(pointer: coarse)` / `ontouchstart` | false / false | **true / true** | false / false | **true / true** | false / false |
| `@media`↔`matchMedia`（30 条 MQ） | `diff=[]` | `diff=[]` | `diff=[]` | `diff=[]` | `diff=[]` |
| EFF canvas 项 | 真实哈希 | 真实哈希 | 真实哈希 | 真实哈希 | 真实哈希 |
| EFF bits / 判定 | 18.35 unique | 18.35 unique | 18.35 unique | 18.35 unique | 17.35 nearly-unique |
| pixelscan | inconsistent / 无 masking / 无 bot | 同 | inconsistent / **有 masking** / 无 bot | inconsistent / 无 masking / **有 bot** | inconsistent / 有 masking / 无 bot |
| sannysoft pass/fail | 31/0 | 31/0 | 31/0 | 30/1（`CHR_MEMORY`） | 30/1（SwiftShader） |
| verify（独立复跑，第十七轮历史口径 11 条；第二十轮 13 条、第二十二轮现 **14** 条） | `hardPass 11/11`、`fail 0`、exit 0 | 同 | 同 | `hardPass 10/10`、`summary.fail 1`（brands 软红）、exit 0 | — |

---

## 3.3 第十八轮（交付收尾）专属：只在这一轮成立的读数

> 这一轮的改动**只有一处**：verify 补第五判据（字体族间互异宽度）。注入层由 `fix-fontdup` 定版，本轮未动。

| 项 | 读数 |
|---|---|
| 交付二进制 | `15,345,378 B` / md5 `1f51fd0ad5d3c62c14498492c22dac31`（**已由第十九轮验收全站实测**；再上一版 `3410412c…` 是跑过全站终测的第十六轮构建） |
| 全量回归 | 15 包 ok / 0 FAIL / **673** `=== RUN`（557 顶层 + 116 子 / 669 PASS / 5 SKIP）；第十九轮独立复跑一致 |
| **可重建（第十九轮新增实测）** | `GOFLAGS=-p=4 go build -trimpath -o rebuild ./cmd/whorl` → md5 `1f51fd0a…` / 15,345,378 B，**与交付件逐字节同** |
| `-race` | 15 包全绿 / **0 处 DATA RACE**（load1≈3.6 实跑，未跳过） |
| 字体五者 A2 | **12 / 12 / 12 / 12 / 12**（`size/enum/check/render/distinct`，`fiveEqual=true`） |
| 字体五者 B2 | **13 / 13 / 13 / 13 / 13** |
| 字体五者 C2 | **13 / 13 / 13 / 13 / 13** |
| 删掉的族名数 | A2 `20→12`（−8）/ B2 `25→13`（−12）/ C2 `32→13`（−19） |
| **12px 取整后互异宽度（第十九轮新增）** | A2 **7/12**、B2 **7/13**、C2 **6/13**、D2 **7/13**；宿主真字体对照 19 → 14 |
| **等宽退化族（第十九轮新增）** | A2 `Georgia`/`Malgun Gothic`/`Courier New`；B2/D2 `Ink Free`/`Verdana`/`Courier New`；C2 `Impact`/`Rockwell`/`Courier`（`i/m=1`） |
| canvas 同页三次（A2） | `d4a9b5f5` / `d4a9b5f5` / `d4a9b5f5`（`allSame=true`），`ctx.font`=`14px Arial` |
| `check(NoSuchFontXYZ)` | false（A2/B2/C2 三档） |
| verify A2 | `hardPass 11/11`、`fail 0`、`rowsTotal 42`、文本 exit 0 / `--json` exit 0（第十八轮口径；第二十轮 13/13 / 46 行；第二十二轮现 **14/14 / 47 行**，见 §3.5） |
| verify D2（Vivaldi 档） | `hardPass 10/10`、`hardFail 0`、`summary.fail 1`（`userAgentData.brands` 软红）、exit 0 —— **对外表述不能写「14/14」**（D2 档硬指标总数只有 13：`userAgentData.brands` 在 Vivaldi 档降级为软） |
| 矛盾环境（Tokyo+en-US） | 文本 exit 1 / `--json` exit 1（`hardFail 1`、`hardPass 10/11`、红的是 `Intl locale ↔ timezone`） |

> ⚠ 上面这张表是**第十八轮 `1f51fd0a…` 的历史读数**。第二十轮 `fix-shape` 合流后，字体口径与硬指标口径都变了：见 §3.4。

---

## 3.4 第二十轮（`fix-shape` 合流 + 交付收口）专属：该轮读数（**已不是现役**，现役见 §3.5）

> 这一轮**没改一行 `.go` / `.js`** —— `fix-shape` 已定版（`internal/inject/fonttables.go` 新建 + `internal/launcher/verify*.go` 重写字体探针），本环节只做合流、重建、回归、真机终验、文档收口。

| 项 | 读数 |
|---|---|
| 交付二进制 | **`15,370,272 B` / md5 `191272231c7f0c0447930ad3ecd6fd5e`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0） |
| **可重建** | 再构建到 `<work-dir>/deliver/rebuild` → `cmp` **IDENTICAL**（同 md5 / 同大小） |
| 全量回归 | 15 包 ok / 0 FAIL / **674** `=== RUN`（560 顶层 + 114 子 / **669 PASS / 5 SKIP**） |
| `-race` | 15 包全绿 / **0 处 DATA RACE**（load1≈10 实跑，未跳过） |
| **① 空白页 `document.fonts.size`** | **0 / 0 / 0**（A2/B2/C2；`about:blank` 与 `data:text/html,` 双验，`enum=0 / iter=0 / sheets=0`） |
| **② `add/delete` 跟随** | `0 → 1 → 0`，`grew=1 shrank=1 seenAdd=1`（三档一致） |
| **③ 等宽退化** | **0 个**（三档都只有 `Courier New` 的 `i/m=1`，那是它本该有的） |
| **④ 12px 整数宽** | 族名数 == 互异整数宽数：**6/6、6/6、6/6**（A2 `130/152/159/162/172/182`；B2/C2 `130/152/159/172/176/182`） |
| 存活族 | A2 `Arial / Constantia / Courier New / Impact / MS Gothic / Times New Roman`；B2 `Arial / Cambria / Courier New / Franklin Gothic Medium / Gadugi / Times New Roman`；C2 `Apple Chancery / Arial / Avenir / Baskerville / Courier New / Times New Roman` |
| canvas 同页三次 | A2/B2/C2 全部 `threeDrawsIdentical=true`、同 canvas 两次读同（回归锁未被碰） |
| verify A2 / B2 / C2 | 三档 **`hardPass 13/13`**、`rowsTotal 46`、`info 4`、exit 0（B2 另有 `summary.fail 1` 软红：`fonts.check↔可渲染(Verdana)`，不动退出码）—— **该轮口径；第二十二轮已 14/14 / 47 行，见 §3.5** |
| 字体两条新硬判据 | `字体名字-形状零矛盾 = 0` PASS、`空白页 FontFaceSet 为空 = 0/0/0` PASS（三档） |
| 矛盾环境（Tokyo+en-US） | 文本 **exit 1** / `--json` **exit 1**（`hardPass 12/13`，红的是 `Intl locale ↔ timezone`） |
| creepjs `lies` | **0**（A2/B2/C2，`sectionsWithLiedTrue:[]`） |
| creepjs `fonts.load` | `load (5/51)`（分母是站点自己的 51；我们只声称 6） |

---

## 3.5 第二十二轮（`fix-check` 合流 + 交付收口）专属：**现役读数**

> 这一轮同样**没改一行 `.go` / `.js`** —— `fix-check` 已定版（`check()` 改「实测 + 缓存」、判据抽成唯一实现 `nxFontSig`），本环节只做合流、重建、全量回归、八项真机终验、文档收口。

| 项 | 读数 |
|---|---|
| 交付二进制 | **`15,381,920 B` / md5 `a62a558e88307b35f83266b89ee54266`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0） |
| **可重建** | 再构建到 `<work-dir>/finalbuild/rebuild` → `cmp` **IDENTICAL**（同 md5 / 同大小） |
| 全量回归 | 15 包 ok / 0 FAIL / **676** `=== RUN`（562 顶层 + 114 子 / **671 PASS / 5 SKIP**） |
| `-race` | 15 包全绿 / **0 处 DATA RACE**（load1≈12 实跑，未跳过） |
| **① 空白页 `document.fonts.size`** | `about:blank` **0/0/0**、`data:text/html,` **0/0/0**、内容页 **0/0/0** |
| **② `add/delete` 跟随** | `0 → 1 → 0`，`grew=1 shrank=1 seenAdd=1` |
| **③ `check(f) === canRender(f)`（四档）** | A2 **51 / 20 / 20**、B2 **51 / 25 / 25**、C2 **66 / 32 / 32**、D2 **51 / 25 / 25**（候选 / `check=true` / 可渲染）；两个方向矛盾 **0 / 0 / 0 / 0** |
| **④ 等宽退化** | 仅 `Courier New` 的 `i/m=1`（A2：`Arial .267 / Constantia .285 / Impact .279 / MS Gothic .276 / Times New Roman .357`） |
| **⑤ 12px 整数宽** | 族名数 == 互异整数宽数：A2 **6 / 6**（`130/152/159/162/172/182`）；B2/C2/D2 的 verify 行同为 `6/6/6`（存活/形状类/12px整数宽） |
| ⑥ canvas 同页三次 | `threeDrawsIdentical=true`、同 canvas 两次读同 |
| ⑦ verify | A2 / B2 / C2 **`hardPass 14/14`**、`rowsTotal 47`、`info 4`、`fail 0`、exit 0；**D2 13/13**（brands 软红不计硬）、exit 0 |
| ⑧ 矛盾环境（Tokyo+en-US） | 文本 **exit 1** / `--json` **exit 1**（`hardPass 13/14`，红的是 `Intl locale ↔ timezone`） |
| 存活族 | A2 `Arial / Constantia / Courier New / Impact / MS Gothic / Times New Roman`；B2/D2 `Arial / Cambria / Courier New / Franklin Gothic Medium / Gadugi / Times New Roman`；C2 `Apple Chancery / Arial / Avenir / Baskerville / Courier New / Times New Roman` |

> ⚠ 本轮的 `check=true` 数（20/25/32）**大于**存活族数（6）：这是真相 —— 批次因形状类 / 12px 去重砍掉的族仍画得出来，`check()` 如实答 true。修前之所以是 6，是因为 `check()` 被候选表闸门压到了存活集上。

---

## 3.6 第二十三轮（`tokenfix`）专属：**现役读数**（`--disable-spoofing=canvas,font`）

> 这一轮只改一处 `.go` 逻辑（`internal/kernel/args.go` 一行 token + 注释）、一处 `verify` 判据分流、三处测试，注入层与 `fpgen` / `model` / `server` / `cmd` 一行未动。根因见 [`logs/rootcause-2026-12-07/ROOTCAUSE.md`](logs/rootcause-2026-12-07/ROOTCAUSE.md) §6，完整登记见 [`DELIVERY.md`](DELIVERY.md) §4.3.20 与 [`logs/audit-2026-12-06/tokenfix-report.md`](logs/audit-2026-12-06/tokenfix-report.md)。

| 项 | 读数（A2 / B2 / C2 / D2） |
|---|---|
| 交付二进制 | **`15,381,456 B` / md5 `ed50d1a9639fcaa72bd6788bf4e1208b`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0） |
| **独立终审（第二十四轮 `verdict`）** | 上一行 md5 与任务书基线 `5b8e70e57a122c3b8ad7b92251486275` / 15,381,432 B **是两个构建**（17:57:12 重建，差 24 B）。**两个都在四档八条上各跑一遍，读数逐项一致** ⇒ 换桩不改行为。报告 [`logs/verdict-2026-12-07/FINAL-VERDICT.md`](logs/verdict-2026-12-07/FINAL-VERDICT.md) |
| **可重建** | 两次独立 `go build -trimpath` → `cmp` **IDENTICAL**（同 md5 / 同大小） |
| 全量回归 | `go test ./... -count=1` → **全部包 ok / 0 FAIL**；`go vet` exit 0；`gofmt -l` 空 |
| **① 比例族等宽退化** | **0 / 0 / 0 / 0**（`i/m=1` 只剩 `Courier New`，那是真等宽） |
| **② 12px 互异整数宽** | **3 / 3 / 3 / 3**，族名数同为 **3**（零撞车；C2 可渲染 6 名但同形 3 类，去重后 3） |
| **③ 形状类** | **3 / 3 / 3 / 3**（零塌缩） |
| **④ `check`↔可渲染双向矛盾** | **0-0 / 0-0 / 0-0 / 0-0**（A2 51/3/3、B2 51/3/3、C2 66/6/6、D2 51/3/3；候选/check=true/可渲染） |
| **⑤ 空白页 `document.fonts.size`** | **0/0/0**（`about:blank` / `data:` / 内容页，四档一致） |
| **⑥ `add`→1→`delete`→0** | **0→1→0**，`grew=1 shrank=1 seenAdd=1`（四档一致） |
| **⑦ canvas 未受损** | sannysoft `Canvas1..5` **全等**（`-507932768` / `-546014064` / `518231151` / `-546014064`）且**与改前二进制 `a62a558e` 逐位相同**；自写 `repeat` 文本哈希 ×4 同值（`9a009379` / `deb7032f` / `5786bb32` / `deb7032f`）且与改前逐位相同；`three.js` `identical=true`；`creepjs lies=0`（注意：creepjs 用本地 dist 镜像，非线上站） |
| sannysoft 逐行 | pass 31 / fail 0 / warn 0（A2/B2/C2）；D2 30/1/0，失败行 `CHR_MEMORY`，裸核同 |
| **⑧ verify** | A2/B2/C2 **`hardPass 14/14`**（46 / 46 / 47 行，`info 6 / 6 / 7`，fail 0，exit 0）；D2 **13/13**（`summary.fail 1` = `userAgentData.brands` 软红，既有，exit 0） |
| 声称面 | A2/B2/D2 = `Arial` / `Courier New` / `Times New Roman`；C2 可渲染 `Arial / Courier / Courier New / Helvetica / Times / Times New Roman` → 去重后声称 3 |
| 修前对照（同探针、同档 A2、上一代二进制） | 声称面 **20**、等宽退化 **4**、12px 互异宽 **7**（5 组撞车）、形状类 **12/20** —— 与 `ROOTCAUSE` 表 1/表 2 逐项复现 |

> ⚠ 本轮 `verify` 有三行降为信息行（不进 fail、不改退出码）：`fonts.check(NoSuchFontXYZ)` 与表外族 `Menlo` / `PingFang SC`（Windows 档；macOS 档是 `Segoe UI` / `Calibri` / `Verdana`）。原因**不是** `font` token：`patch_gen.go` 在 16:01 被别的会话改成「候选表内实测、表外转发宿主」，表外名字经 Linux fontconfig 恒答 true（裸核同）。换 token 不变、换注入脚本才变（2×2 已验）。真正的阴性对照仍是判硬的「`check↔可渲染零矛盾(全候选)`」。
---

## 3.7 第二十五轮（`fc-shield` 合流）专属：**当轮读数（历史，四档）**

> ⚠ **本节的二进制与回归数字是 `fc-shield` 当轮的（`30b75803…` / 694 RUN），已被 §3.9 的 `849c4df9…` / 739 RUN 与 §3.10 的 `e83e1053…` / 741 RUN 相继取代**；四档的字体读数仍是这一代唯一一份，别删。

> 这一轮把 fontconfig 屏蔽方案合进交付二进制。落点见 [`DELIVERY.md`](DELIVERY.md) §4.3.21；完整报告 [`logs/audit-2026-12-06/finalship-report.md`](logs/audit-2026-12-06/finalship-report.md)；原始证据 `<work-dir>/finalship/out/{A2,B2,C2,D2}/`。

| 项 | 读数（A2 / B2 / C2 / D2） |
|---|---|
| 交付二进制 | **`15,546,396 B` / md5 `30b75803c3f123ee4ba3214d003b5cf0`**（`-trimpath`；`find app/core -name '*.go' -newer bin/whorl` = 0；两次独立构建 `cmp` = IDENTICAL） |
| 全量回归 | **15 包 ok / 0 FAIL / 694 `=== RUN`**（581 顶层 + 113 子 / 688 PASS / 6 SKIP）；`go vet` exit 0、`gofmt -l` 空 |
| `-race` | **0 处 DATA RACE**；`internal/launcher` 因 `TestNewPageInjectedImmediately` 超时红（16.2s > 10s 预算），单跑 **PASS**（9.37s）—— 负载型计时 flake |
| 声称族数（conf 里真实改名的 `match`） | **36 / 36 / 25 / 36**（conf 40,153 / 40,158 / 36,795 / 40,158 B） |
| **creepjs `load (n/51)`** | **12 / 12 / 2 / 12**（旧版 `ed50d1a9` 是 7，与裸核逐字相同） |
| creepjs 列出族名 | A2/B2/D2 同为 12 个全 Windows 族（`Cambria Math, Ink Free, Javanese Text, Leelawadee UI, Lucida Console, Myanmar Text, Nirmala UI, Segoe MDL2 Assets, Segoe UI Emoji, Aldhabi, Bahnschrift, Gadugi`）；C2 `Helvetica Neue, Geneva`；**四档零 DejaVu/Noto/Liberation** |
| creepjs `lies` | **0 / 0 / 0 / 0** |
| 等宽退化（比例族 `i/m==1`，符号/非拉丁族除外） | **0 / 0 / 0 / 0** |
| 12px 互异**整数**宽 / 声称族数 | **20/36 / 18/36 / 18/25 / 18/36** —— ⚠ 字面口径**不成立** |
| **四元签名（0.001px）/ 声称族数** | **36/36 / 34/36 / 25/25 / 34/36** —— ✅ 零撞车（撞车组仅 3 个真等宽） |
| 形状类 / 声称族数 | **26/36 / 26/36 / 21/25 / 26/36** —— ⚠（8 个符号/非拉丁族共用回退形状 = 正确形状；3 个真等宽同形状；A2 另有 `Georgia`≡`Impact`） |
| `check↔可渲染` 双向矛盾 | **0/0 ×4**（危险方向 `true` 但画不出：四档全 0） |
| 空白页 `document.fonts.size`（`about:blank` / `data:`） | **0/0 ×4** |
| `add`→1→`delete`→0 | **0→1→0 ×4** |
| sannysoft `Canvas1..5` | `2134588333`×5 / `-1126337221`×5 / `-1940623469`×5 / `-1126337221`×5 —— 每档 5 个全等 |
| sannysoft 逐行 | pass 31 / fail 0（A2/B2/C2）；D2 30/1（`CHR_MEMORY`，既有） |
| **换 seed 映射** | A2(seed 1) vs B2(seed 19)：**36/36 签名不同**；B2 vs D2（同 seed 19）：**36/36 逐字相同** ⇒ 抗关联成立、同 seed 可复现 |
| `verify` | `14/14`(fail 1 软) / `14/14`(fail 1 软) / `14/14`(fail 0) / `13/13`(fail 2 软)；**四档 exit 0** |
| 软红内容 | A2/B2/D2：`measureText 无假偏移` 红（`Segoe=1036.224 / NoSuch=777.727`、`908.016/648`）—— **判据过期**：屏蔽的目的就是让声称族与不存在族**不同**宽；C2 无红 |
| **特别验：`/proc/<pid>/environ`** | 四档均含 `FONTCONFIG_FILE=…/profiles/<id>/whorl-fonts.conf` + `FONTCONFIG_PATH=/etc/fonts` + 各自 `TZ`/`LANG` |
| **特别验：同 conf 下 `fc-list`** | 39 / 40 / 30 / 40 个族，`dejavu|noto|liberation|ubuntu|arimo|cousine` 命中 **0**；`fc-match Arial → "Arial" C059-Roman.pfb`、`fc-match 'DejaVu Sans' → Verdana,GB_KT_GB18030` |
| **新暴露：与「不存在族」逐位同宽** | A2/C2 = `Times New Roman`；B2/D2 = `Lucida Console`/`Consolas`/`Segoe UI Emoji`（ja-JP 档回退是等宽 CJK）。见 [`finalship-report.md`](logs/audit-2026-12-06/finalship-report.md) §2.2 |

---

## 3.8 第二十六轮（`wrapup` 收口）：合流 `last-patch` + 全量回归 + 只建 A2 的回归锁

> 报告：[`logs/audit-2026-12-06/wrapup-report.md`](logs/audit-2026-12-06/wrapup-report.md)；输入：[`lastpatch-report.md`](logs/audit-2026-12-06/lastpatch-report.md)；证据 `<work-dir>/wrapup/out/`。
> **这一轮不追四档、只验 A2 五条** —— 目的是「没把已有成果弄坏」，不是「修好新东西」。

| 项 | 读数（A2：windows / 1920×1080 / en-US / America/New_York / seed 1 / 16C / 8G） |
|---|---|
| 交付二进制 | **`6932efeed5bc723ebf113f087d4ab35d` / 15,589,198 B**（`-trimpath`；`find *.go -newer` = 0；两次独立构建 `cmp` **IDENTICAL**） |
| 全量回归 | **15 包 ok / 0 FAIL / 700 `=== RUN`**（588 顶层 + 112 子 / **695 PASS / 6 SKIP**）；`vet` exit 0、`gofmt -l` 空 |
| `-race` | **15 包全绿 / 0 处 DATA RACE**（首跑两条红均为环境干扰：一条计时 flake、一条是我把 A2 的 CDP 开在 9450 撞了测试区间） |
| 声称族数 | **36**（`whorl-fonts.conf` 36 条 `match target="scan"`，md5 `1a3b2d27cfc23e1594751df813714428`） |
| **① creepjs `load (n/51)`** | **`12/51`** —— 未掉 |
| **② 列出族名** | 12 个全 Windows 族（`Cambria Math, Ink Free, Javanese Text, Leelawadee UI, Lucida Console, Myanmar Text, Nirmala UI, Segoe MDL2 Assets, Segoe UI Emoji, Aldhabi, Bahnschrift, Gadugi`）；页面全文与同 conf 下 `fc-list`（50 族）双查 **零 DejaVu/Noto/Liberation** |
| **③ creepjs `lies`** | **0**（`totalNumericLies: 0`、`sectionsWithLiedTrue: []`；DOM `.lies` 0） |
| **④ 空白页** | `about:blank` `size=0 / iter=0 / fams=[]`；`add→1→delete→0`、`clear→0`，`addGrew/delShrank/clearZeroed` 全 true |
| **⑤ `verify`** | HTTP `{"fail":1,"hardPass":14,"hardTotal":14,"info":8,"rowsTotal":48}`；CLI `-json` **exit 0** |
| ⚠ 已知未闭合（**已被 §3.9 处置**） | 当轮 **同宽族 = 1**（`Times New Roman`，基线 `392.766\|629.297\|971.508\|118.969`）。第二十七轮改判：A2 的 TNR 是**正确形状**（P1 撤销）、`Segoe UI Emoji` 降 P2、B2 的 3 个**已修到 0** —— 见 §3.9 与 §4 F1 |
| 软红（唯一） | `measureText 无假偏移`（`Segoe=1036.224 / NoSuch=777.727`）—— **判据过期**，`fc-shield` 的预期结果，不进退出码 |

**本轮做的三件事**

1. **合流判断**：只合 verify 口径，二次剔除保留代码、默认关闭。理由见 §4 「二次剔除」条与 `wrapup-report.md` §1。
2. **修两处真回归**（都是 `last-patch` 带来的）：① `TestWebGLInfoRowsDoNotCount` 不认识新增的整数宽信息行，直接红（测试与现实脱节，补第 4 类信息行、`n: 6→7`）；② 该信息行的 Note 缺「已知差异」前缀，违反同测试的通用约束（补前缀，不放宽测试）。
3. **`FloorBackoff` 落地**：`FcPruneResult.FloorBackoff` / `FcShield.FloorBackoff` 字段 + `[fcshield]` 日志尾 `下限退让 %v`。`lastpatch-report.md` 的核心教训是「判到了但策略退让，日志只打 `剔除 0`，被读成没判到」—— 现在两种情况能分开。

---

## 3.9 第二十七轮（`merge-ship` 收口）：五路合流 + B2 `standard` font bug 修掉 —— **当轮读数（历史；现役见 §3.10）**

> 报告：[`logs/audit-2026-12-08/mergeship-report.md`](logs/audit-2026-12-08/mergeship-report.md)；输入：[`fallback-verdict.md`](logs/audit-2026-12-08/fallback-verdict.md) + `fixsamewidth` / `fixtz` / `fixpointer` / `fixheadless` / `pixelscan-probe` 五份；证据 `<work-dir>/mergeship/{raw,exp,out,srv}/`。
> **本轮只追 B2 的核心两项 + 二进制落地**；A2 按 owner 拍板**不动**（见 §4 F1）。

| 项 | 读数（B2：windows / 1920×1080 / ja-JP / Asia/Tokyo / seed 19 / maxTouchPoints=10） |
|---|---|
| 交付二进制 | **`849c4df94eaffcb2d20fa7c40c109756` / 15,686,704 B**（`-trimpath`；`find *.go -newer` = 0；两次独立构建 `cmp` **IDENTICAL**）—— **当轮值；现役见 §3.10** |
| 全量回归 | **14 包 ok** / `launcher` 1 条负载超时；`=== RUN` **739** / PASS **732** / SKIP **6** / FAIL **1**；`vet` exit 0、`gofmt -l` 空；`-race` **未跑** |
| 声称族数 | **36**（36 条 `match target="scan"`，**平台默认族预剔除已撤销**，旧版只 31 条） |
| **① `sameWidthCount`** | **0 / 36** —— 旧版 B2 是 **3**（`Lucida Console`/`Consolas`/`Segoe UI Emoji`） |
| **② creepjs `load (n/51)`** | **`12/51`**（旧版 11/51，因预剔除砍了 5 族） |
| **③ absent 四元** | `499.032\|632.160\|1092.816\|159.696`，i/m=**0.297（比例）** —— 与**裸核 ja 逐位相同**，与真机 `MS PGothic` 同型 |
| **④ 列出族名** | 12 个全 Windows 族；**零 `Liberation` / 零 `DejaVu`**（页面全文 grep 均 -1；旧版漏 `Liberation Mono`，已由「落点簇只留落点」收窄修掉，Linux 族名命中 11 → 0） |
| **⑤ `likeHeadlessRating`** | **31%**（`fix-headless` 把 38% → 31%；剩余 5 项判为不该修，同批启用会把 Windows 平台分从 1.00 拉到 0.73） |
| **⑥ 触控 pointer** | `(pointer: fine)=true` / `(pointer: coarse)=false` / `(any-pointer: coarse)=true` / `hover: hover` / `@media`↔`matchMedia` `diff=[]` / `maxTouchPoints=10` |
| **⑦ 时区自动对齐** | 代理 `Australia/Sydney` → 窗口 `Australia/Sydney`、语言随动 `en-AU`（`GET /windows/{id}` 实测） |
| **⑧ `verify`** | `{"fail":1,"hardPass":14,"hardTotal":14,"info":8,"rowsTotal":48}`；CLI **exit 0** |
| 软红（唯一） | `measureText 无假偏移`（`Segoe=1057.392 / NoSuch=648`）—— **判据方向已过时**：它要求「未安装族」与「乱写族名」同宽，而 `Segoe UI` 现在是真装的真族。不进退出码 |
| ⚠ 已知未闭合 | **A2 `sameWidthCount` = 2**（`Times New Roman` 已撤销 P1 + `Segoe UI Emoji` 降 P2，owner 拍板不动）；**七站全测仍未有**（本代只跑 B2 的 creepjs）；C2/D2 未跑 |

**B2 的 bug：根因一句话** —— 我们把 `NotoSansCJK*` 全 reject 之后，`standard.Zyyy` 退化成宿主上**不存在**的 `Noto Sans JP`（该名来自 Chromium 的 lang→family 候选表，`fc-list` 零命中），absent 穿透到 `Unifont`（等宽位图），而 `Unifont` 又被改名成 `Courier New` —— **落点自己钉在 claim 上**。修法：比例 CJK 面当「回退锚点」保留（可存在、不可分配、不许 reject）。三档对照实验与完整推理见 `mergeship-report.md` §2。

---

## 3.10 第二十八轮（`final-merge` 收口）：合流 `fix-desktop-pointer` + 重建 + 全绿回归 + `-race` —— **现役读数**

> 报告：[`logs/audit-2026-12-08/finalmerge-report.md`](logs/audit-2026-12-08/finalmerge-report.md)；输入：[`fixdesktoppointer-report.md`](logs/audit-2026-12-08/fixdesktoppointer-report.md) + [`regreen-report.md`](logs/audit-2026-12-08/regreen-report.md)；证据 `<work-dir>/finalmerge/{out,js,tmp,home}/`。
> **收口轮**：本轮不改产品代码（`fix-desktop-pointer` 已定版），只做合流 + 重建 + 回归 + 真机抽查 + 文档。

| 项 | 读数（A2 = windows / 1920×1080 / en-US / seed 1 / 16C / 8G / **maxTouchPoints=0**） |
|---|---|
| 交付二进制 | **`e83e1053df9d70ec7ed17edbbb90278b` / 15,687,112 B**（`-trimpath`；`find *.go -newer` = 0；两次独立构建 `cmp` **IDENTICAL**） |
| 全量回归 | **16 包全 ok / 0 FAIL**；`-v` 口径 `=== RUN` **741** / PASS **736** / SKIP **6** / FAIL **0**；`vet` exit 0、`gofmt -l` 空 |
| `-race` | **16 包 ok / 0 FAIL / 0 处 `DATA RACE`** |
| `gofmt` / `build` / `vet` | 空 / exit 0 / exit 0 |
| **① `(pointer: fine)`** | **true** |
| **② `(pointer: coarse)`** | **false** |
| **③ `(pointer: none)`** | **false** |
| **④ `(any-pointer: coarse)`** | **false**（取 `availablePointerTypes=4` 而非 6 的直接效果） |
| **⑤ `(hover: hover)` / `(any-hover: hover)`** | **true / true** |
| **⑥ `@media`↔`matchMedia` 30 条** | **`diff=[]`**，`mmHash=cssHash=`**`e896adcf`** |
| **⑦ creepjs `lies`** | **0**（`sectionsWithLiedTrue:[]`） |
| **⑧ `likeHeadlessRating`** | **31%** |
| **⑨ creepjs `@media` / `matchMedia`** | **`ff9efd09` / `ff9efd09`（相等）** |
| **⑩ `--blink-settings` 实际输出** | `primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2` |
| **B2 回归（10 点）** | `b8f6ae60` / `b8f6ae60`、`diff=[]`、`lies=0`、31% —— **与上一轮逐位相同** |
| ⚠ 已知未闭合 | **七站全测仍未有**（本代只跑 creepjs A2+B2）；`PointerEvent.pointerType` 未验；macOS 档只有单测；headful 未验 |

**判据纠偏（本轮最重要的一条）**：见 §1 的引用块 ——「与裸核一致」不等于「正确」。裸核是「我们跑在哪」的证据，不是「我们声称是什么」的答案。

---

## 4. 仍未修 / 明知有缺的（按严重度，只留仍然成立的）

> 第二十八轮删除项：原 **#18「0 触控档在 headless Linux 上 9 条 pointer 全 false」** 已由 `fix-desktop-pointer` 修掉（桌面档 9 条查询全部对上真 Windows 桌面，见 §3.10 与 [`DELIVERY.md`](DELIVERY.md) §4.3.24），从本表移除。

| # | 问题 | 严重度 | 状态 | 一句话后果 |
|---|---|---|---|---|
| F1 | ~~**同宽族 1–3 个（P1 可判伪）**~~ **已在第二十七轮 `merge-ship` 处置完毕，P1 撤销**：<br>① **A2 = 2 个（`Times New Roman` / `Segoe UI Emoji`），改判为「正确形状」→ P1 撤销**。`verify-fallback` 用决定性实验（`Page.setFontFamilies` 改 standard，absent 严格跟随）证明：真 Windows 的 `standard.Zyyy` 就是 `Times New Roman`，absent 必然落到 TNR 那个字面 —— **检测方在真机与我们身上得到同一个结果，无法区分**。<br>② **B2 旧版的 3 个（`Lucida Console`/`Consolas`/`Segoe UI Emoji`）是真缺陷，已修到 0**。根因不是「挑错字面」，是 conf 把 `NotoSansCJK*` 全 reject 之后 `standard.Zyyy` 退化成宿主上**不存在**的 `Noto Sans JP`（该名来自 Chromium 的 lang→family 候选表，`fc-list` 零命中），absent 穿透到 `Unifont`（等宽位图），而 `Unifont` 又被改名成 `Courier New` —— 落点自己钉在 claim 上。修法：比例 CJK 面当「回退锚点」（可存在、不可分配、不许 reject）。实测 **B2 `sameWidthCount` 3 → 0**、`absent` 四元回到裸核 ja 的 `499.032\|632.160\|1092.816\|159.696`（i/m=0.297 比例）。<br>③ **`Segoe UI Emoji` 是真破绽但降为 P2**：真 Windows 上它是彩色位图、TNR 是衬线，宽度绝不相同，所以真机**可区分**；但检测方得**同时**量两个具名族并比对，成本比「名字说比例、度量说等宽」高一个量级。**不修**（为它动 conf 会重蹈「修一个换一个」） | ~~P1~~ → **A2 已撤销 / `Segoe UI Emoji` 降 P2 / B2 已归零** | **已处置** | A2 那条检测方拿真机做对照会得到同一个数 → 不是破绽。`Segoe UI Emoji` 仍可被「同时量两个具名族」发现（P2）。B2/D2 的等宽 CJK 恒等已消失。详见 [`mergeship-report.md`](logs/audit-2026-12-08/mergeship-report.md) §2、[`fallback-verdict.md`](logs/audit-2026-12-08/fallback-verdict.md) §5–6 |
| F2 | **声称族 36（C2 25） vs 真机 40+，宿主天花板 49**：宿主 450 个字体文件 / 358 个互异 family / 239 个 chrome 可测字面 / 94 个互异四元签名，**有拉丁字形的只有 48–49 个**（117 个 Noto 各文种字面没有 `i`/`m`）。已用 36，余量 13 | P2（能力缺口） | 刻意不做 | 再往上加只能撞车或造假。creepjs `load 12/51` 落在真机 13–14 的邻域，方向是对的，但"族够多"这件事本身就是天花板 |
| F3 | **候选表外族在 `document_start` 可能答保守 `false`**：`DejaVu Sans` / `Liberation Sans` / `黑体` 这类表外名字，慢路早于字体子系统就绪时会答 `false`，而宿主实际可渲染 | P3 | 未修（修前同路如此，**未变差**） | 彻底解要把慢路延到 `document.fonts.ready` 之后，与「首屏不卡」冲突；只有主动构造表外名字的检测方才看得到 |
| F4 | **`@font-face` 声明之后 `document.fonts.size` 未验**：本轮只验了空白页（`0/0/0`）与 `add/delete/clear` 跟随（`0→1→0`），页面自带 `@font-face` 的那条路径没测 | P3 | 未验 | 如果那条路上 size 与原生不同，就是一行 `size` 断言可判伪；目前**没有证据说它错**，但也**没有证据说它对** |
| F5 | **headful 像素证据未验**：无头档有像素级证据，headful（per-window Xvfb）只验过 `@media`/`matchMedia`，没验截图 | P3 | 未验 | 几何不匹配时 `@media` 报真实分辨率（见旧 #3），但"画出来的像素长什么样"一直没拍过对照 |
| 1 | **字体已收敛到 36 族（C2 25）、`check↔可渲染` 双向零矛盾（第二十五轮 `fc-shield` 四档实测）**—— A2 51/28/28、B2 51/28/28、C2 66/25/25、D2 51/28/28（候选 / `check=true` / 可渲染），两个方向矛盾数全 **0**。族数与天花板见 **F2**，表外族保守 `false` 见 **F3** | P2（能力缺口） | **已收敛**（原 P0 `check=false 但可渲染` 已归零） | 一行 `!check(f) && 测宽≠不存在族` 的枚举路径已失效（四档 0 个）；剩下的是「族少」与「注入早期表外族偏保守」，都能被预知真机字体表的检测方看出，但不是一行 JS 的自洽破绽。证据：`logs/audit-2026-12-06/fixcheck-report.md` §5、`finalbuild-report.md` 表 A |
| 2 | **`check` 比声称面宽**：`check=true` 20/25/32 个族，而 `document.fonts` 里 0 个（真机语义：系统字体不进 `FontFaceSet`）。另：同页 `size=1`（页面自己的图标字体）而站点报 42/50/199（裸核 1 vs 241）—— 语义正确，但两个数相减时观感更刺眼 | P2（残留风险，非自洽缺陷） | 刻意取舍，不修 | 若将来要做「`check` 与 `document.fonts` 内容对得上」的形状，得重新设计声称面；本轮按「至少不能撒谎」选了真相（`fixcheck-report.md` §8 遗留风险） |
| 3 | **headful 显式入口仍在**：默认已无头 + per-window Xvfb，但桌面壳菜单「打开环境（有头）」与 `window.whorl` 桥仍以 `headful:true` 打开 | **P1** | 部分修（默认路径已修） | 几何不匹配时 `@media` 仍报真实分辨率；读不到几何算 `unknown`，不算安全 |
| 4 | ~~**pixelscan 仍判 `inconsistent`，根因未定位**~~ **第二十七轮改判：不是我们的缺陷，降级为「机房 IP 属性」**（`pixelscan-probe` 的诊断结论 + `verdict` 轮的裸核对照：**裸核同红** 5/5）。同一个出口 IP 上，裸核（零注入、零 conf、零 flag）与四档实验组得到**同一条判定** → 触发源在 IP/ASN 侧，不在指纹层 | ~~P1~~ → **P3（机房 IP 属性，非缺陷）** | **撤销（改判）** | 换住宅出口即可消失；与我们的实现无关。N10 那条线索（`brands` 缺 `Google Chrome` 单独触发 masking）仍成立，但它是**独立的** UA-CH 问题（见 #6），不是 pixelscan 的主因。详见 [`pixelscan-probe.md`](logs/audit-2026-12-08/pixelscan-probe.md) |
| 5 | **headless 固有 `31% like headless`**（`chromium: true`；裸核 44–50%）+ `--enable-automation` 仍在基线。第二十七轮 `fix-headless` 把 **38% → 31%**（windows/macos 档加 `--enable-blink-features=WebShare`）。**剩余 5 项判为不该修**：同批启用会把 Windows 平台分从 **1.00 拉到 0.73**（`fix-headless` 实测，见其报告 §5） | **P2**（原 P1，已降） | 部分修（38% → 31%）；剩余 5 项**刻意不修** | 31% 已是「同批改动不伤平台分」的边界。裸核 44–50%，我们 31% 反而更低。见 [`fixheadless-report.md`](logs/audit-2026-12-08/fixheadless-report.md) |
| 6 | **UA-CH brands 在 Opera/Vivaldi 档仍分叉**：`brands` 只有 `Not;A=Brand/8 + Chromium/150`（`Google Chrome` 被一并删掉），`uaFullVersion=150.0.7871.187` ≠ UA 尾 `150.0.0.0`，`navigator.vendor` 恒 `Google Inc.` | **P1** | 部分修（Chrome/Edge 已同源；这两个品牌内核不单列，无解） | verify 判「软红但不静默」（`summary.fail=1`、`hardFail=0`、exit 0）。**12-07 终测加了站点侧后果**：pixelscan 对 D2 判 `Automated behavior detected`（3 次复现）；裸核只加 `--user-agent=… Vivaldi/7.0.0.0` 同样被判 → 触发词是 UA 尾本身，不是注入实现 |
| 7 | ~~**触控档 pointer 是二选一**~~ **第二十七轮 `fix-pointer` 已解决**：`model.Window.TouchDeviceType`（`auto`/`laptop`/`tablet`）+ `args.go` 按档给 blink-settings + 修正 tablet 档 `hover`，不再靠 `primaryPointerType` 单选硬顶。**B2 实测（`auto`，10 点）**：`(pointer: fine)=true`、`(pointer: coarse)=false`、`(any-pointer: coarse)=true`、`hover: hover`、`@media`↔`matchMedia` `diff=[]` —— 这正是真触屏笔记本的形状（主指针 fine + 可用指针含 coarse） | ~~P2~~ | **已修** | `auto` 档给的是「真笔记本」形状而不是「纯平板」形状，这是本轮的产品裁决。纯平板形状改用 `tablet` 档显式指定。见 [`fixpointer-report.md`](logs/audit-2026-12-08/fixpointer-report.md) |
| 8 | ~~现行二进制 `1f51fd0a…` 未跑全站检测站~~ **已在第十九轮全站实测** | — | ✅ 已跑 | `1f51fd0a…` 于 2026-12-07 06:04–07:05 跑完 A2/B2/C2/D2 + 裸核七站，读数见 `logs/accept-2026-12-07/FINAL-ACCEPTANCE.md`。**结论：站点侧读数与 `3410412c…` 那代基本同形**（creepjs/EFF/WebRTC/sannysoft/pixelscan 逐项一致），字体那两格按 §5「过不了的」第 1、2 条读 |
| 9 | **WebGL `MAX_*` 不随 GPU 型号**（win 恒 `32767x32767`/`4095`）+ **Linux 档 GPU 不替换**、`requestAdapter()` 恒 null | P2 | 刻意不做 / 未修 | 「RTX 3060 却有 32767 视口上限」+「gpu 在、adapter 永远 null」 |
| 10 | **注入痕迹三处**：`getOwnPropertyNames(window)` 多一个 `_nx<12hex>`；`<profile>/Preferences` 留 unpacked 扩展记录；`--enable-logging` / v8 栈带扩展帧 | P2 | 未修（前两条刻意取舍，第三条页面不可见） | 页面侧大多不可见，本机取证能拿到 |
| 11 | **字体身份：已修（第二十五轮 `fc-shield`），主体判伪点见 F1** —— 旧版 `7/51` 且与裸核逐字相同、列出的全是 Linux 宿主族（`DejaVu Sans` / `Liberation Mono` / `Noto *`）。现役 **`12/51`**（A2/B2/D2；C2 `2/51` 是分母错配）、**列出族名 12/12 全是 Windows 族、零 DejaVu/Noto/Liberation**、同 conf 下 `fc-list` Linux 名归零。**残留**：① **1–3 个声称族与「不存在族名」的 `measureText` 四元逐位相同** —— 见 **F1**（P1、修法已定位）；② 判据口径**已在本轮统一**（第二十六轮：核心硬行改四元、整数宽降信息行），不再有双口径问题 | P1（残留可判伪形状，升格见 F1） | **已修主体** | 身份矛盾（"Windows 机器装 Linux 字体"）这条最便宜的破绽已消；剩下的是「个别族度量撞回退」 |
| 12 | **多进程/多实例不安全**：同 home 两个 `serve` 撞写库（16 次并发建窗口 1 次 500）；全局 `POST /import` 覆盖式 `Replace` 不 close 活内核 | P2 | 未修（`/windows/{id}/import` 有 409，全局没有） | 两个 serve 起同一 home 会随机 500 |
| 13 | **写入口校验缺失**：`count=0/-1` 静默变 1；`name` 无长度上限（10 万字符 201 入库）；`<home>/kernel/*/chrome` 任意可执行文件被当内核；`/updates` 非空即已装 | P2 | 未修 | 商业产品用户第一时间撞到 |
| 14 | **`verify` 仍看不见站点侧判定**：字体这层已进（**四元签名互异（判硬，第二十六轮）** / 名字-形状零矛盾（软行）/ 空页 size=0（硬）/ add-delete 跟随 / **`check↔可渲染` 全候选双向零矛盾（第二十二轮，硬）** / 整数宽互异（信息行）），但跨站矛盾（pixelscan 那类）仍在它视野外 | P2 | 部分修（字体六条判据进 verify，其中三条判**硬**） | 它能抓 `Asia/Tokyo+en-US`、字体空壳、等宽退化、四元撞车、空白页 size 非 0、`check↔渲染` 双向矛盾；站点侧判定仍要靠外部检测站 |
| 15 | **`FcPruneByEnvAbsent`（分配后二次剔除）默认关闭**：`last-patch` 的这层在真机上从未生效（A2/B2 恒 `剔除 0 换字面 0`），却让每窗口多起 2 个 chrome、把 `Open` 推到 18.9s（预算 10s）。第二十六轮改为**保留代码 + `WHORL_FCSHIELD_ENVPRUNE=1` 才启用**，并给 `FloorBackoff` 加字段与日志 | P3（不算缺陷，是**未启用的实验代码**） | 默认关 | 同宽族（F1）因此没被修掉 —— 但这层开着也修不掉（收益 0）。下一轮按 `FcEnvSig` 整簇排除时再打开 |
| 16 | **SingletonLock 残留**：`open --detach` → 内核 kill -9 → 同 profile `POST /open` 撞锁 → CDP 30s 超时 `open_failed` | P3 | 部分缓解（只清死 pid 记录，不删锁文件） | 需要手工清 profile 才能 reopen |
| 17 | **测试 flaky**：`TestConcurrentOpenDistinctPorts` / `TestFillE2ENewTabWithLoginURL` 在 `load1≥8` 时偶发抢不到端口；`TestNewPageInjectedImmediately` 在 `-race` 构建下 Open 会超 10s 预算（单跑 PASS 8.3–9.4s）；**`TestAllocPortClearsStaleLock` 会与任何占用 9450 的外部进程/服务撞车**（本轮亲历：A2 的 CDP 开在 9450 → 假红） | P3 | 规避（负载闸 Skip，不是修） | 高负载或端口被外部占用时首跑可能 1 包 FAIL，复跑即绿。**跑测试时别在同一区间开 serve 的窗口** |

**从「仍未修」里删掉的字体条目（分两轮：第二十轮 `fix-shape` 按名字-形状硬校验砍族；第二十三轮 `tokenfix` 直接把根因从内核参数层关掉）**：
- ~~**等宽退化**~~（原 §4 #1）：A2 的 `Georgia`/`Malgun Gothic`/`Courier New` 每字符 advance 全同 —— 现已按名字-形状硬校验砍掉，三档**等宽退化族 = 0**，只剩 `Courier New` 的 `i/m=1`（它本该等宽）。
- ~~**12px 整数宽撞车**~~（原 §4 #1）：A2 12 名 → 7 个互异整数宽 —— 第二十轮 `fix-shape` 先把声称面砍到 6 族（6 个互异宽，零撞车），第二十三轮 `tokenfix` 再把根因从参数层关掉后是 **3 族 → 3 个互异宽**（四档一致），零撞车。
- ~~**空页 `document.fonts.size` 非 0**~~（原 §4 #1）：修前空白页 `size=12/13`（真机 0）—— 现 `size/forEach/迭代` 全部交回原生，`about:blank` 与 `data:text/html` 双验都是 **0/0/0**；顺带 `add/delete` 跟随（0→1→0）。
- ~~等宽退化的**根因**~~（第二十三轮 `tokenfix`）：上面两条是「按名字-形状硬校验砍族」的结果（代价：声称面缩水）；本轮把根因（内核 Windows 字体度量替代表）从参数层关掉，`--disable-spoofing=canvas,font` 之后同一判据下**退化 0 / 12px 3==3 / 形状类 3==3** 四档一致，且注入层一行未改。见 [`DELIVERY.md`](DELIVERY.md) §4.3.20、[`logs/audit-2026-12-06/tokenfix-report.md`](logs/audit-2026-12-06/tokenfix-report.md)。
- ~~`FontFaceSet.add/delete/clear` 未接管~~（原 §4 #10 —— 已随上面那条一并修掉，本代实测 `grew=1 shrank=1`）。

**本轮从「仍未修」里删掉的两条**（已修，**12-07 交付版全站终测已复核成立**）：
- ~~canvas 同一页内不可复现~~ —— 随机粒度从「每次绘制」下移到「每次启动」。12-07 终测：sannysoft Canvas1..5 **逐环境全等**（`-1019933326`/`1465857189`/`373121122`/`2007962523` ×5），自写探针同页 3 张 `identical=true`，browserleaks 同页连读 ×3 与跨导航 ×3 恒定；**跨重启仍换签名（设计语义，非回退）**。字号累积漂移也已修（3500 次 `fillText` 后 `ctx.font` 读回原值）。
- ~~字体 62% 空壳~~ —— 改为「声称 = 实际」（**该轮读数**；第十八轮 ⑫ 又把它推进到「五者相等」，见 §3.3）。12-07 终测：A2 20/20/20/20、B2/D2 25/25/25/25、C2 32/32/32/32，`fallbackOnly=[]`，`check('12px NoSuchFontXYZ')=false`（4/4；裸核仍 true 属宿主固有）。**残留的那一层（20 个名字只落 12 个互异字面 / 等宽退化 / 12px 撞车）已在第二十轮修掉**，见本节上方「删掉的三条」与 §3.4。
- ~~EFF canvas 项 `randomized`~~（新增删除项） —— 12-07 终测 4/4 实验组均为**真实哈希**且同会话稳定，`randomized` 字样在 5/5 `eff.txt` 中出现 0 次。bits 因此从 17.35 回到 18.35（canvas 重新计入），**是判词修好的结果，不是回退**。

**已修但旧文档仍写成"问题"的**（别照旧报告回退）：Error.stack 泄漏、桌面壳默认 headful、`verify` 撞活环境成僵尸、四类写操作假成功、填表 100% 失败、`-race` DATA RACE、brand 不重算 UA、creepjs 判 puppeteer-extra、B1 空 profile 导出、B2 platformVersion、Q1 两入口默认值、Q2 并发 verify、`--enable-automation` **文档陈述**（flag 本身仍在，见第 4 条）。逐条对照 `logs/audit-2026-12-06/known-gaps.md` §A-2。

---

## 5. 能力边界

> ⚠ **前置警告（必读）**：**最近一次全站终测（creepjs / browserleaks /fonts / browserleaks /canvas / sannysoft / pixelscan / EFF / WebRTC 七站）是第二十四轮 `verdict` 在 `ed50d1a9…` / `5b8e70e5…` 两个构建上跑的**，见 [`logs/verdict-2026-12-07/FINAL-VERDICT.md`](logs/verdict-2026-12-07/FINAL-VERDICT.md) §6。**之后的每一代都没跑过七站全测**：第二十五轮 `fc-shield`（`30b75803…`）只跑 creepjs + sannysoft（四档）；第二十六轮 `wrapup`（`6932efee…`）只跑 creepjs + sannysoft（**A2 单档**）；第二十七轮 `merge-ship`（`849c4df9…`）**只跑了 creepjs 的 B2 单档**；**第二十八轮 `final-merge`（现役 `e83e1053…`）跑的是 creepjs 的 A2 + B2 两档**。browserleaks /fonts、browserleaks /canvas、pixelscan、EFF、WebRTC、sannysoft **对现役 `e83e1053…` 全部未复验**，不能套用。字体层的站点侧读数以 §3.7 / §3.8 / §3.9 的 creepjs 为准，pointer 层以 §3.10 的 `mq2`/`csscmp`/`creepmedia2` 为准。**`e83e1053…` 未跑 browserleaks /fonts、pixelscan、EFF、WebRTC、sannysoft —— 一个都没有。**
> 更早的几代（仅作历史对照，别当现状读）：
> - **12-05**（`REALWORLD-TEST-3` 13:42–14:47、`FINAL-CHECK` 16:37–17:18）：最早的像素级证据，二进制 `75117902…` 之前。
> - **12-07 全站复测（`5e4ac141…`）**（[`logs/retest-2026-12-06/realtime-report.md`](logs/retest-2026-12-06/realtime-report.md)）：跑在 canvas 与字体修复**之前**。
> - **12-07 交付版全站终测（`3410412c…`）**：[`logs/finalretest-2026-12-07/final-report.md`](logs/finalretest-2026-12-07/final-report.md)（A2/B2/C2/D2 + 裸核，7 站，03:44–04:48）。
> - **第十九轮全站终测（`1f51fd0a…`）**：[`logs/accept-2026-12-07/FINAL-ACCEPTANCE.md`](logs/accept-2026-12-07/FINAL-ACCEPTANCE.md)（7 站，06:04–07:05）。
> - **第二十一轮全站复核（`19127223…`）**：[`logs/finalaudit-2026-12-07/FINAL-VERDICT.md`](logs/finalaudit-2026-12-07/FINAL-VERDICT.md)（A2/B2/C2/D2 + 裸核七站，08:30–09:05）。
> - **第二十四轮 `verdict`（`ed50d1a9…` / `5b8e70e5…`）**：**最近一次全站**。

**能过的（有实证，且带裸核对照排除"本来就这样"）**：

1. **creepjs lies = 0** —— 第十九轮 5/5（A2/B2/C2/D2 + 裸核）；**本代 A2/B2/C2 复跑仍 0**（`totalNumericLies:0`、`sectionsWithLiedTrue:[]`，canvas2d/canvasWebgl/timezone/offlineAudioContext 四节 `lied` 全 false）。
2. **canvas 抗关联 + 同会话可复现** —— 第十九轮 5/5 Signature 互异（`777C8904…`/`573BBB9C…`/`6D29A362…`/`5E8A2834…`/`F73CB0E4…`），size 6457–6757、colors 920–966 全不同；**同页连读 ×3 + 跨导航 ×3**（且两批同值）、自写探针 ×3 `identical=true`、sanny Canvas1..5 逐环境全等。**本代 A2/B2/C2 同页三次仍恒等**（`threeDrawsIdentical=true`）。
3. **browserleaks /webrtc** —— `No Leak`，`candidates:[]`，Local/Public IP 皆 `-`（5/5，第十九轮）。
4. **pixelscan `Masking detected` 已消（Windows 三档）** —— 第十九轮 A2/B2/D2 不报，裸核报；**C2（macOS）仍报**。（本代未复跑 pixelscan。）
5. **`@media` ↔ `matchMedia` 同源** —— 19 表读数：`mq2.js` 9 条 + `csscmp.js` 30 条，**五档全部 `diff=[]`**（含触控档）。creepjs 自己那两条哈希在 B2/D2 分开，是它取值顺序 + 混合指针所致（`390b51ce` ≠ `9d213163`，两轮同一对值），非本实现分叉。
6. **时区/语言真实性** —— 真 tzdata 算偏移，`Date` 与 `Intl` 同源；de/ja/ru/en 四语输出该语言真实格式（C2 `1.234.567,89` vs 其余 `1,234,567.89`）。
7. **一行 JS 判注入的路径** —— `catch(e){e.stack}` / `window.onerror` / `ErrorEvent.filename` / `console.trace` / Promise rejection 五条路 0/160（12-05 口径；未复打）。
8. **触控信号同向** —— `maxTouchPoints=10` 档：`(pointer: coarse)`、`(any-pointer: coarse)`、`(hover: hover)`、`'ontouchstart' in window`（`typeof=object`）全部同向，`@media`↔`matchMedia` 39 条 `diff=[]`。
9. **EFF canvas 项是真实哈希** —— 4/4 实验组各一个稳定哈希，`randomized` 0 次；bits 裸核 16.77 / 实验组 18.36（方向与上一代一致，**不可跨轮次逐位比**；来自第十九轮）。
10. **字体七条判据（第二十五轮 `fc-shield` 四档实测）** —— ⓪ `check↔可渲染` 两个方向矛盾 **0/0 ×4**；① 空白页 `size` **0/0 ×4**（`about:blank` + `data:`）；② `add/delete` **0→1→0 ×4**；③ 等宽退化 **0 ×4**；④ 12px 整数宽 **整数口径不成立**（`20/36` 等）、**四元签名口径** `36/36 / 34/36 / 25/25 / 34/36`；⑤ 名字-形状矛盾 **0 ×4**（符号/非拉丁族按真机语义豁免）；⑥ **`creepjs load 12/51`、列出族名全 Windows 族、零 DejaVu/Noto/Liberation**。**残留**：1–4 个声称族与「不存在族」同宽（见 §4 #11）。旧读数（`--disable-spoofing=canvas,font` 那代） —— ⓪ `check(f)` 与真可渲染逐族交叉比对，候选表内两个方向矛盾 **0/0/0/0**（A2 51/20/20、B2 51/25/25、C2 66/32/32、D2 51/25/25）；① `document.fonts.size` 与原生**逐位相同**（`example.com` 0 / 同源空 iframe 0 / 新标签页 3 / `browserleaks/fonts` 1；旧版同四条路径全是 12）；② `add/delete` 跟随（0→1→0，四档）；③ 等宽退化 0 个（只有 `Courier New` 的 `i/m=1`）；④ 12px 族名数 == 互异整数宽数 **`3/3`**（A2/B2/D2；**C2 只有 `3/6`** —— 三对别名同度量）；⑤ 名字-形状零矛盾；⑥ `check(NoSuchFontXYZ)=false`。**第二十四轮 `verdict` 独立复验（`canvas,font` 版，四档）**：⓪ 双向矛盾 **0/0** 四档；③ 退化 **0** 四档；④ A2/B2/D2 `3/3`、C2 `3/6`；空白页 **0/0**（`about:blank` + `data:`）；`add/delete` **0→1→0**。**注意：这只证明「剩下的族各自站得住」，不证明「族够多」（36 已进真机区间但仍是 49 个拉丁面的天花板），也不证明「与裸核有区别」在所有站点上都成立 —— 站上只验了 creepjs。**
11. **工程可重建（第二十二轮复测）** —— `go build -trimpath` → `cmp` **IDENTICAL**（md5 `a62a558e…` / 15,381,920 B）。

**过不了的**：*（第 1 条已修、留残留；第 2 条是能力缺口，其余按权重顺延）*
1. ~~**`check()` 说 false 但字体画得出来**~~ —— **第二十二轮 `fix-check` 已修**：四档两个方向矛盾全 0（A2 51/20/20、B2 51/25/25、C2 66/32/32、D2 51/25/25），`verify` 也新增了这条硬判据（不再全绿通过）。**残留**：候选表外族（`DejaVu Sans` / `Liberation Sans` / `黑体`）在 `document_start` 早期可能答保守的 `false`（慢路先于字体子系统就绪），修前同路如此、未变差。
2. **字体族 36 个（C2 25）已进入真机区间，但仍有天花板** —— 宿主能提供的「拉丁可冒充面」只有 48–49 个（117 个 Noto 各文种字面没有 `i`/`m` 字形），声称 36 名已用掉 13 个余量。**再往上加就要开始撞车或造假**。另有两处残留：① 1–4 个声称族与「不存在族名」逐位同宽（可判伪，`finalship-report.md` §2.2）；② 判据 3/4 的整数宽口径不成立，应统一到四元签名口径。
   - **连带（同轮新发现）**：`font` token 让 `measureText` 回到宿主真值，于是**画了字的 canvas 图变了**（`Canvas4` 用 `Microsoft YaHei` 画 CJK、`Canvas5` 用 `Georgia` 画文字：`6340d2e6→0ed7ec9d`、`c0ca9edb→05c8a9b6`）。**纯图元 canvas（Canvas1/2/3）、sannysoft `Canvas1..5`、browserleaks `/canvas` 签名仍与旧版逐位相同**（`A063C243…`、`-507932768`），故**不构成 canvas P0 回退**；但"画字 canvas"变得更像裸 Linux 是真实代价。
4. **pixelscan 总结论 `inconsistent`（5/5，含裸核）→ 第二十七轮改判「机房 IP 属性，非我们缺陷」；`Timezone spoofed`（5/5，含裸核）→ **第二十七轮已修**（`fix-tz` 接线：窗口 tz 现在跟随代理出口 tz）；C2 `Masking detected`；D2 `Automated behavior detected`（触发词是 UA 尾 `Vivaldi/7.0.0.0`）** —— 前两条的改判依据见 [`pixelscan-probe.md`](logs/audit-2026-12-08/pixelscan-probe.md) 与 [`fixtz-report.md`](logs/audit-2026-12-08/fixtz-report.md)。`Timezone spoofed` 的真实成因**不是「两库打架」**，是**我们没接线**：窗口时区按 seed/默认派生，与代理出口无关；代理时区变了窗口不动，站点一比就报。已由 `internal/consistency.Align` 在四个入口（`POST /windows`、`PUT /windows/{id}`、`POST /proxies/{id}/check`、CLI `create`）统一对齐，本轮实测代理 `Australia/Sydney` → 窗口 `Australia/Sydney` + 语言随动 `en-AU` ✅
5. **EFF 恒唯一**（18.36 bits 4/4，裸核 16.36）、**31% like headless**（`fix-headless` 38% → 31%；裸核 44–50%）、**UA-CH brands**（Opera/Vivaldi 档 `hardTotal` 只有 12）、**WebGL `MAX_*`**、**Linux 档 GPU**、**注入痕迹三处**。~~触控档主指针 `coarse`~~ 已由 `fix-pointer`（触控档）与 `fix-desktop-pointer`（0 触控桌面档）两轮修掉：10 点档 `fine=true` + `any-coarse=true`，0 点 windows/macos 档 `fine=true` + `any-coarse=false`。

> **判据纪律补充（第二十八轮新增，必读）**：上面每一条「能过的」都带裸核对照，但**对照的用途只有一种 —— 排除「本来就这样」**（sannysoft 裸核也全绿、EFF 裸核也恒唯一 → 这两项无区分力，不能计入能力）。**不能反过来用「与裸核一致」当正确性的判据** —— 裸核的读数是「我们跑在哪」（headless Linux 容器），不是「我们声称是什么」（Windows 桌面）。参见 §1 的引用块与 [`fixdesktoppointer-report.md`](logs/audit-2026-12-08/fixdesktoppointer-report.md) §7。

**sannysoft 31 行全绿 —— 不计入能力**：裸核也全绿，无区分力。

---

## 6. 怎么验（三条命令）

```bash
cd <repo-root>/app/core

# ① 全量回归（**现役基线：16 包全 ok / 0 FAIL**；2026-12-08 第二十八轮 `final-merge` 收口后实测）
export TMPDIR=<work-dir>/finalmerge/tmp GOTMPDIR=<work-dir>/finalmerge/tmp
GOFLAGS=-p=4 nice -n 15 go test ./... -count=1 -timeout 30m | tee <work-dir>/finalmerge/test-full.log
GOFLAGS=-p=4 nice -n 15 go test ./... -race -count=1 -timeout 40m | tee <work-dir>/finalmerge/test-race.log
#    取精确 RUN 计数用 -v：nice -n 15 go test ./... -count=1 -v | tee t.log; grep -c '^=== RUN' t.log
#    （第二十八轮实测：`-v` 口径 RUN **741** / PASS **736** / SKIP **6** / FAIL **0**；上一轮是 738/733/6 + 1 FAIL。16 包 ok 是在 load1 4.2–8.3 下拿到的）

# ② 单环境 verify（当前口径：48 行表 / 硬指标 14/14 / 四元签名互异（硬）+ 名字-形状（软）+ 空页 size=0（硬）+ check↔可渲染零矛盾（硬）+ 整数宽（信息））
WHORL_HOME=<work-dir>/status-home ./bin/whorl serve --port 52899 &
KEY=$(WHORL_HOME=<work-dir>/status-home ./bin/whorl apikey)
WHORL_HOME=<work-dir>/status-home ./bin/whorl verify <id> -json | jq '{hardFail,summary}'; echo "exit=$?"   # 硬指标红时 exit=1（三种语序一致）

# ③ 全站复测（必带裸核对照；这块是唯一能判"像不像真机"的证据）
#    ⚠ 现役 `e83e1053…` **未跑全站**。最近一次七站全测仍是第二十四轮 `ed50d1a9…`（见 §5 前置警告）。
#    历史全站证据：第二十一轮 `19127223…` A2/B2/C2/D2 + 裸核，七站全跑（08:30–09:05）
#      logs/finalaudit-2026-12-07/FINAL-VERDICT.md + raw/（288 JSON）
#    复跑脚本：logs/finalaudit-2026-12-07/raw/drive2.sh <ENV> <PORT> <OUT>（七站）
#              logs/finalaudit-2026-12-07/raw/pass2.sh <ENV> <PORT> <OUT>（字体补充轮）
#    探针：logs/finalaudit-2026-12-07/raw/_js-new/（136 个，含 claimenv-*.js / cfb.js / srcdoc.js）
#    ⚠ 字体「声称集」必须按**各环境自己的候选表**测（claimenv-*.js），不能用固定的 61 个候选：
#      后者会测出 check()=true 的候选表外族（Cambria Math / Segoe UI Historic 等），那不是产品声称面。
#
# ④ pointer 三件套（第二十八轮用的最小集，A2 桌面档 + B2 触控回归各一遍）
#    探针与驱动脚本：<work-dir>/finalmerge/{js/mq2.js,js/csscmp.js,js/creepmedia2.js,js/creep.js} + run.sh
#      bash <work-dir>/finalmerge/up.sh 52311
#      nice -n 15 bash <work-dir>/finalmerge/run.sh A2 52311 9411 0  <work-dir>/finalmerge/out/A2
#      nice -n 15 bash <work-dir>/finalmerge/run.sh B2 52311 9412 10 <work-dir>/finalmerge/out/B2
#    判据：mq2 九条 diff=[]；csscmp 30 条 diff=[] 且 mmHash==cssHash（A2 `e896adcf` / B2 `b8f6ae60`）；
#          creepmedia2 diff=[]（B2 例外：`["any-pointer"]`，与上一轮同因）；creepjs lies=0、31% like headless
WHORL_HOME=/tmp/rw ./bin/whorl serve --port 8899 &
```

**三条判据纪律**：① 外部检测必带裸核对照组（sannysoft 与 EFF 裸核也全绿/也唯一；`Masking detected` 与 `Timezone spoofed` 裸核也报）；② 看互异性不看单值（canvas 要 5/5 互异，且**同页/同导航**必须恒定，只有跨重启可变）；③ 看内部矛盾不看总分（pixelscan 只给 consistent/inconsistent，不给原因；EFF 的 bits 越低越好，`randomized` 是判词不是分数）。

---

*本页只做索引，不做第二本账。数字改动必须回写到对应源文档并在 `logs/audit-2026-12-06/docs-report.md` 留「旧值/新值/依据」。*
