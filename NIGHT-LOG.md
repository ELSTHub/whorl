# NIGHT-LOG · 12-06 → 12-07 这一夜

> 注：本文档写于改名之前（旧名 whorl）；现行命令为 `whorl`，环境变量为 `WHORL_*`。

> 一页纸。**给下一个人（或明天的自己）读的**：这 27 轮到底做了什么、现在处在什么位置、下一步先动哪。
> 详细证据不在这里 —— 每条后面都指到对应报告。**数字打架时以 [`STATUS.md`](STATUS.md) 为准。**

---

## 1. 时间线（一轮一行）

| 轮 | 做了什么 | 结果 |
|---|---|---|
| 1 | **审计**（`audit2-report.md`）：对 12-06 交付版做全量代码/功能对码 | 查出 41 ✅ / 24 🟡 / 3 ⛔；确立"口径唯一真源"体系 |
| 2 | **集成审计**（`integration-report.md`） | 发现 verify 看不见 UA-CH brands、locale↔tz 等 3 类跨层矛盾 |
| 3 | **文档债清理**（`docs-report.md`） | `DELIVERY`/`STATUS`/`FEATURES` 三份口径对齐，登记 supersede 关系 |
| 4 | **closer 收口**（`closer-report.md`） | 修 `--enable-automation` 的**文档陈述**（flag 仍在，见 §2 未修） |
| 5 | **verify 扩项**（`fixD-report.md`）：硬指标 9→11、表格 29→41 行 | 负对照 `Asia/Tokyo+en-US` 能红了（`10/11 exit=1`） |
| 6 | **`fixA`**：taskbarHeight 跨 OS 同源 + `navigator.storage.estimate()` + 删 4 个死字段 | 四值互异（1380/1400/1415/1413）；storage quota/usage 由 seed 定档 |
| 7 | **`fixB`**：`/proc/<pid>/cmdline` 单串两级解析 | 修 su/PAM 会话 100% 起不来；顺带修"删活环境记录" |
| 8 | **`fixC`**：UI 补 7 个字段入口 + 设置页 5 处假动作整改 | 7 字段真落库；清理/选目录如实禁用 |
| 9 | **`fixD` 落地**：verify 扩项接进 CLI + HTTP | `summary{rowsTotal/hardTotal/hardPass/fail/info}` 两端一致 |
| 10 | **`fixcanvas`**：canvas 抖动语义收口 | 从"每次绘制换相位"改成"同会话恒定、跨重启换盐" |
| 11 | **`fixfonts`**：字体四者对齐 + 触控 `ontouchstart` | `51/51/51/20` → `20/20/20/20`；触控信号同向 |
| 12 | **触控 pointer 内核 flag**（`finisher-report.md` 表2） | `(pointer: coarse)` 与 `any-pointer: coarse` 同时 true，`@media`↔`matchMedia` 一致 |
| 13 | **`finisher` 收口轮** | 修 3 处"一行活"；`3410412c…` 交付 |
| 14 | **`fixfontdup`**：族间互异（18 名 → 12 字面 → 每族一个） | 20/20/20/20；`TestFontsDistinctWidthsCatchesN8` 钉死回归 |
| 15 | **`ship`**：`3410412c…` 全站终测（7 站 × 4 档 + 裸核） | creepjs/EFF/WebRTC/sannysoft/pixelscan 逐项同形；found 3 条站点侧新线索 |
| 16 | **收口轮**（`3410412c…`）：canvas/字体/触控三处语义接缝 | 667 `=== RUN`；字体四者 20/20/20/20；`-race` 全绿 |
| 17 | **全站终测**（`3410412c…`，`finalretest`） | 4 档 + 裸核 7 站；确认 §3 的 7 组修复全部成立 |
| 18 | **`fixshape` 之一**：字体五判据 + 空页 FontFaceSet 交回原生 | 空白页 `size=0`（原 12）；verify 硬指标 11→13 |
| 19 | **`accept` 全站验收**（`1f51fd0a…`，7 站 × 5 档） | EFF bits 18.36；WebRTC No Leak；pixelscan C2 仍 masking |
| 20 | **`fix-shape` 合流**：四道判据（形状向量/名字-形状/形状类/12px） | 19127223…；verify 13 条；等宽退化归零 |
| 21 | **全站复核**（`19127223…`，`finalaudit`） | 逐项同形；**定位到 N10**：brands 缺 `Google Chrome` 单独触发 masking |
| 22 | **`fix-check` 合流**：`check()` 改「实测 + 缓存」 | 双向矛盾 0/0 四档；verify 新增硬判据（14 条） |
| 23 | **`tokenfix`**：`--disable-spoofing=canvas` → `canvas,font` | 字体两条 P0 从参数层关掉；`ed50d1a9…` 交付 |
| 24 | **`verdict` 全站终测**（`ed50d1a9…` / `5b8e70e5…`） | **最近一次全站**；5/5 pixelscan inconsistent（含裸核） |
| 25 | **`fc-shield` 合流**：`FONTCONFIG_FILE` + scan 三处改名 + 按路径 reject | **`load 7/51 → 12/51`**、族名全 Windows、`lies` 0；但暴露 1–4 族同宽 |
| 26 | **`last-patch`**：verify 口径改四元 + 分配后二次剔除尝试 | 代码全绿，**四档验收未闭合**（A2 1 族 / B2 3 族仍同宽）；真机 `剔除 0` |
| 27 | **`wrapup`（本轮）**：合 verify 口径 / 关二次剔除 / 修 2 处真回归 / 全量回归 / 文档收口 | **`6932efeed…` / 15,589,198 B**；700 `=== RUN`、0 FAIL、0 DATA RACE；A2 五条回归全绿 |

---

## 2. 最后状态（三层判定，不许合并成一个"通过"）

### 第一层：工程面 —— **成立**

- 二进制 **`6932efeed5bc723ebf113f087d4ab35d` / 15,589,198 B**，`-trimpath`，两次独立构建 `cmp` **IDENTICAL**，`find *.go -newer` = **0**。
- `go test ./... -count=1` → **15 包 ok / 0 FAIL / 700 `=== RUN`**（588 顶层 + 112 子 / 695 PASS / 6 SKIP）；`go vet` exit 0、`gofmt -l` 空；`-race` **15 包全绿 / 0 DATA RACE**。

### 第二层：指纹能力 —— **部分成立，且有明确的天花板**

- ✅ **成立**：creepjs `lies 0`、canvas 抗关联且同会话恒定、WebRTC 无泄漏、时区/语言真实、`@media`↔`matchMedia` 同源、触控信号同向、字体**身份**一致（`load 12/51`、全 Windows 族名、零 Linux 族）、空白页 `document.fonts.size === 0`。
- ⚠ **残留（P1）**：**1–3 个声称族与「不存在族」逐位同宽**（A2 `Times New Roman`；B2 3 个）。检测方两行 JS 可判伪。**修法已定位，没修。**
- ⚠ **站点侧**：pixelscan 5/5 `inconsistent`（含裸核，根因未定位）；headless 固有 `38% like headless`。

### 第三层：交付 —— **可交付，但不是"干净"**

- 0 条未修 P0；已知问题按 `STATUS.md` §4 分级登记（F1 是唯一 P1 的**自洽**破绽）。
- **最近一次全站终测仍是 `verdict` 的 `ed50d1a9…`** —— `30b75803…` 与 `6932efee…` 都**没跑过七站**。任何"这代能过 X 站"的说法都缺证据。

---

## 3. 下一步（≤5 条，按影响排序）

1. **把「同宽族」修掉**（唯一 P1 自洽破绽）：按 `FcEnvSig` 把宿主字面聚类，与基线同簇的**整簇**标为不可分配（`Reserved` → `ReservedClass`），再分配。`FcPruneByEnvAbsent` 与 `WHORL_FCSHIELD_ENVPRUNE=1` 是现成入口，`FcMeasureEnv` 已经把判据同源做好了。验收：A2/B2 四档 `same == 0`，且 `load` 不低于 12/51。
2. **跑一次全站七站**（`6932efee…`，A2/B2/C2/D2 + 裸核）：现在所有站点侧结论都停在 `ed50d1a9…`，字体层换了之后没复验过。重点看 pixelscan 与 browserleaks `/fonts`。
3. **定位 pixelscan `inconsistent`**：N10 已给出第一条可执行线索（brands 缺 `Google Chrome` 单独触发 masking），下一步是做「brands 三档 × masking 有无」的正交对照，把根因钉死。
4. **处理触控档 `(pointer: fine)`**：目前二选一（`primaryPointerType=2` 选平板形状）。真触屏笔记本的主指针是 `fine`，要先决定产品要模拟哪种设备，再改 `args.go` —— 这是**产品决策**，不是技术债。
5. **补齐两条未验**：`@font-face` 声明后的 `document.fonts.size`（一行探针可测）、headful 的像素证据（一次截图对照）。

---

*本页只做索引。数字改动必须回写到 `STATUS.md` / `DELIVERY.md` / `FEATURES.md`。*

> **12-08 的续页在 [`DAY2-LOG.md`](DAY2-LOG.md)** —— 那一天七轮（`fix-samewidth` / `probe-pixelscan` / `fix-tz` / `fix-pointer` / `fix-headless` / `verify-fallback` / `merge-ship`）的结论、三条被撤销的旧口径、下一步，都在那页。
