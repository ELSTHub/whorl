# DAY2-LOG · 12-08 这一天

> 续 [`NIGHT-LOG.md`](NIGHT-LOG.md)（那页是 12-06 → 12-07 那一夜的档案，保持它原样不动）。
> **数字打架时仍以 [`STATUS.md`](STATUS.md) 为准。** 本页只做时间线与索引。

---

## 1. 一天八轮

| 轮 | 做了什么 | 结果 |
|---|---|---|
| 1 | **`fix-samewidth`**：字体簇排除（`fcclass.go` / `fcclasscache.go`） | **未达成 `sameWidthCount == 0`**。得出「构造性恒等」的结论 —— **归因错误**（真因是下一轮的 B2 `standard` bug）。但落地了三条真基建：`fc-match` 判据同源、按四元整簇排除、内容哈希缓存（`Open` 15.1s → 8.0s） |
| 2 | **`probe-pixelscan`**：纯诊断 | 两条结论：① pixelscan `inconsistent` **连裸核都红** → 是机房 IP 属性，不是我们的缺陷；② `Timezone spoofed` **是我们错** —— 窗口时区按 seed/默认派生，与代理出口无关 |
| 3 | **`fix-tz`**：`internal/consistency` 包 + 四入口接线 | 建代理 → 建窗口（不给 tz）→ 窗口 tz 自动等于代理出口 tz；语言随时区重配。四处入口共用 `consistency.Align` 一个函数 |
| 4 | **`fix-pointer`**：`model.Window.TouchDeviceType`（auto/laptop/tablet） | `args.go` 按档给 blink-settings；触控档不再是 `pointer: coarse` 吃掉 `pointer: fine` 的二选一 |
| 5 | **`fix-headless`**：`--enable-blink-features=WebShare`（windows/macos 档） | `likeHeadlessRating` **38% → 31%**；剩余 5 项判为不该修（同批启用会把 Windows 平台分从 1.00 拉到 0.73） |
| 6 | **`verify-fallback`**：证伪「同宽族」的缺陷判定 | **决定性发现**：A2 的 `TNR ≡ absent` 是真机语义（P1 撤销）；B2 的 3 个是**我们造的** —— conf 把 `standard.Zyyy` 改成了宿主上不存在的 `Noto Sans JP` |
| 7 | **`merge-ship`（收口）**：五路合流 + 修 B2 bug + 重建 + 终验 | **`849c4df9…` / 15,686,704 B**；**B2 `sameWidthCount` 3 → 0**、`load` 12/51、headless 31%、时区对齐 ✅、触控 pointer ✅、verify 14/14 |
| 8 | **`fix-desktop-pointer` + `final-merge`（收口，本轮）**：0 触控桌面档的 pointer/hover blink-settings；合流 + 重建 + 全绿回归 + `-race` | **`e83e1053…` / 15,687,112 B**；A2 桌面档 9 条 pointer **全对**（`fine=true` / `none=false` / `hover:hover`）、30 条 `diff=[]`（`e896adcf`）、creepjs `lies=0` / 31% / `ff9efd09`；B2 逐位不变；**16 包全 ok / 0 FAIL**、`-race` **0 处 DATA RACE** |

---

## 2. 这一天最硬的四条

### 2.1 B2 的「等宽 CJK ≡ 不存在族」不是挑错字面，是**我们自己把回退锚点拆了**

三档对照（各起一个真 chrome 读 `chrome://prefs-internals`）：

| conf | `standard.Zyyy` | absent 四元 | i/m |
|---|---|---|---|
| 裸核 ja | `Noto Sans CJK JP` | `499.032\|632.160\|1092.816\|159.696` | 0.297 比例 |
| 我们的 conf，不拒绝 `NotoSansCJK*` | `Noto Sans CJK JP` | 同上，逐位相同 | 0.297 |
| 我们的 conf，拒绝 `NotoSansCJK*` | **`Noto Sans JP`** ← `fc-list` 零命中 | `396.000\|360.000\|1080.000\|252.000` | 1.000 等宽 |

`Noto Sans JP` 这个幽灵名来自 **Chromium 的 lang→family 候选表**（`locales/de.pak` 里有这个串，chrome 主二进制里 0 命中）。候选全落空时 fontconfig 把没能解析的那个名字当 family 报回来。旧版又把 `:lang=ja` reject 到只剩 `Unifont` + `SourceHanSansSC`，末端是 `Unifont`（等宽位图），而 `Unifont` 被改名成 `Courier New` —— **落点自己钉在 claim 上**。

修法：比例 CJK 面当「回退锚点」保留（可存在、不可分配、不许 reject）。B2 `sameWidthCount` **3 → 0**。

### 2.2 `fix-samewidth` 的 `FcDefaultFontClaims` 是「用少 5 个族换一个假干净」

它把 `Times New Roman`/`Arial`/`Consolas`/`Lucida Console`/`Segoe UI Emoji`/`MS Gothic`/`Yu Gothic` 整批不声称，理由是「absent 落到 platform default，改名必然同宽」。那个推理的前提是 **standard 被我们自己改坏了**。锚点修好之后构造性恒等消失，这 5 个族该还回来 —— 实测 `load` **11/51 → 12/51**。该调用已撤销。

### 2.3 A2 的 `TNR ≡ absent` 是正确的形状

`verify-fallback` 用 `Page.setFontFamilies` 做决定性实验：改 standard，absent 严格跟随（四个实例、四种取值，无一例外）。而 A2 的 `standard.Zyyy` **我们没动过**（与裸核逐字相同）。真 Windows 的 standard 就是 TNR → 检测方在真机与我们身上得到同一个数 → **无法区分 → 不是破绽**。

`Segoe UI Emoji` 与 TNR 撞同一字面是真破绽（真机可区分），但检测方得**同时**量两个具名族并比对，成本高一个量级 → 标 **P2，不修**。

### 2.4 「与裸核一致」不等于「正确」—— 判据纠偏

`fix-pointer` 把「A2（0 触控桌面档）与 bare 裸核逐条相同」写成了正面结论。那个陈述**本身是真的**，但它被当成了"正确"来用，这是错的：

- 裸核跑在 **headless Linux 容器**里，没有输入设备 → Blink 报 `pointer: none`。这是**宿主环境的真实描述**。
- 我们要交付的是「声称 Windows 11 / Win32 / 1920×1080 的窗口」。这个声明里没有任何一处说"没有鼠标"。真 Windows 桌面上 `(pointer: fine)` 必然 true。
- 所以 **A2 与 bare 一致 = A2 在说自己是容器**，与「A2 与真 Windows 桌面一致」是**两个互斥的目标**。

一句话记法：

> **裸核读数是「我们跑在哪」的证据，不是「我们声称是什么」的答案。**
> Linux 档要的是前者（L2 与 bare 哈希相同 `ae11403f` = 对），Windows 档要的是后者（A2 与 bare 不同 `e896adcf` = 对）。两个方向都对，且必须不同。

`fix-desktop-pointer` 据此把 `windows/touch=0` 那条子测（断言"0 档不该有 pointer 覆盖"）换成 `windows/touch=0/desktop`，并在注释里写明翻案理由，避免下一个人看到 diff 以为是回退。

---

## 3. 四条被撤销的旧结论（别照旧报告读）

| 旧结论 | 撤销理由 |
|---|---|
| ~~「同宽族」是 P1 缺陷，修法未知~~ | A2 是真机语义（P1 撤销）；B2 是真 bug 且**已修到 0** |
| ~~pixelscan `inconsistent` 是我们的缺陷~~ | **裸核同红** → 机房 IP 属性，降 P3 |
| ~~`Timezone spoofed` 是两库打架~~ | **我们没接线**（窗口 tz 与出口无关），已由 `internal/consistency` 修掉 |
| ~~「0 触控档与裸核一致 = 0 档正确」~~ | **判据本身错了**（§2.4）：裸核是宿主环境描述，不是声称目标的答案。已由 `fix-desktop-pointer` 修掉并翻案该子测 |

---

## 4. 下一步（≤5 条，按影响排序）

1. **跑一次七站全测**（现役 `e83e1053…`）：本代只跑了 creepjs 的 **A2 + B2 两档**，browserleaks `/fonts`、browserleaks `/canvas`、pixelscan、EFF、WebRTC、sannysoft 一个都没跑。所有站点侧结论都停在 `ed50d1a9…`。
2. **`PointerEvent.pointerType` 未验**（`fix-desktop-pointer` 点出）：`matchMedia` 9 条全对了，但 `PointerEvent.pointerType === 'mouse'` 这条（真桌面是 `'mouse'`）没读。它由内核合成事件路径决定，headless 无真实输入可能仍报 `''`。与 `ontouchstart` 同类 —— "媒体查询对了但事件面还没对"。
3. **C2 / D2 两档的 `sameWidthCount`**：本轮只验 A2/B2；D2 与 B2 同 seed/语言、brand 不影响 `standard.Zyyy`，按同构推断，但没实测。
4. **`@font-face` 后的 `document.fonts.size`**（F4，一直未验）。
5. **macOS 档只有单测、headful 模式未验**：`macos/touch=0/desktop` 子测验了 flag 会被加上，但没开 macos 窗口读那 9 条；headful 下宿主有真指针，`--blink-settings` 会覆盖宿主真值，覆盖方向未单独确认。

---

*本页只做索引。数字改动必须回写到 `STATUS.md` / `DELIVERY.md` / `FEATURES.md`。*
