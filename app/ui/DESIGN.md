# DESIGN.md — Whorl 前端设计规范（环境管理器）

> 8 项数值契约。所有 UI 代码只允许出现本文件定义过的 token；派生用 `color-mix()`，写死裸 hex 视为族外。
> 评分表与已知缺陷在文末 §12。

## §0 定族

devtool：ground `#000000`、hair 线 `#1d1d1d`、表格行高 44px、读数用等宽 13px、radius 只有 0/4/999 三档、全站唯一染色 `#a3cfff`。

三问定族（回答写在这里，供回溯）：
1. **信息密度**：一屏要放工具条 + 统计行 + 12 行环境表 + 批量条 = 7 块以上 → 落在 `devtool` / `saas-dark`。
2. **色温**：目标用户是运营/工程师长时间盯屏跑账号，夜间与暗房场景为主，暗底不刺眼 → 深底族（`devtool` / `saas-dark` / `lux`）。
3. **材质**：界面主体是表格、状态点、等宽 IP 与 UA 串、命令行示例 → 金属与硬边，不要玻璃与光 → `devtool`。

三问都指 `devtool`，取信息密度那一问的结论：**devtool**。

**离线字体替换（族内唯一改动，理由必须写清）**：族库给的是 IBM Plex Sans + IBM Plex Mono；本项目要求零 CDN、离网可跑，因此 sans 换成系统栈、mono 换成系统等宽栈，family 数仍为 2，字号/行高/字重/字距全部照族库不改。

```
--font-sans: -apple-system, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif;
--font-mono: ui-monospace, "SFMono-Regular", "JetBrains Mono", Menlo, Consolas, monospace;
```

## §1 色板（6 槽，染色 1）

| 槽 | hex | 用途 | 对比度 vs ground |
|---|---|---|---|
| `--ground` | `#000000` | 页面底色 | 1.00 |
| `--ink` | `#f9f8f9` | 标题、正文、主按钮底色（反色时作文字） | 19.82:1 |
| `--muted` | `#d6d6d5` | 表格副列、说明文字、读数单位 | 14.44:1 |
| `--hair` | `#1d1d1d` | 1px 网格线、表格行分割、面板描边 | 1.25:1（只做线） |
| `--accent` | `#a3cfff` | 链接、focus ring、当前导航、风险提示 | 12.93:1 |
| `--cta` | `#ededed` | 唯一 primary 按钮填充 | 17.94:1 |

派生色一律 `color-mix`，不算新色：

- `--surface`：`color-mix(in oklab, var(--ground) 72%, var(--hair))`（表格头、工具条、代码块底）
- `--surface-2`：`color-mix(in oklab, var(--ground) 84%, var(--hair))`（下拉、弹窗底）
- `--hover`：`color-mix(in oklab, var(--accent) 10%, transparent)`（行 hover、菜单项 hover）
- `--ink-dim`：`color-mix(in oklab, var(--ink) 34%, var(--ground))`（disabled 文字）
- `--line-soft`：`color-mix(in oklab, var(--hair) 60%, var(--ground))`
- `--overlay`：`color-mix(in oklab, var(--ground) 62%, transparent)`（模态遮罩）

为什么限 6 色：状态不靠色相区分。运行中 = 实心 `--ink` 点，已停止 = 空心 `--muted` 环，异常 = `--accent` 环 + 文案，错误态 = `--ink` 文字 + 2px 左边框。加一个绿色就会破 6 色线，也会让 `--accent` 不再是唯一焦点。

## §2 字阶（5 级，相邻比 1.300 / 1.308 / 1.647 / 1.571）

| 级 | size / line-height | 字重 | 字距 | 用在哪 |
|---|---|---|---|---|
| display | 44 / 1.06 | 600 | -0.02em | 空状态主数字、统计卡大数 |
| h2 | 28 / 1.18 | 600 | -0.01em | 视图标题、统计卡数字 |
| body | 17 / 1.60 | 500 | 0 | 段落、表单标签、抽屉标题 |
| small | 13 / 1.50 | 500 | 0 | 表格单元格、说明、按钮文字 |
| micro | 10 / 1.40 | 600 | 0.06em | 表头、状态徽标、时间戳（等宽） |

- 表格正文固定 13px，行高 44px（`--row-h`），表头 36px（`--head-h`）且 10px letter-spacing 0.06em。
- 等宽只出现在 `code`、`pre`、`.mono`（IP / UA / 代理串 / 延迟数字 / 版本号）三处。
- 行宽：说明文字 `max-width: 68ch`。

## §3 间距（4 的倍数）

`--s1: 4px` `--s2: 8px` `--s3: 12px` `--s4: 16px` `--s6: 24px` `--s8: 32px` `--s12: 48px` `--s16: 64px` `--s24: 96px`

- 视口内 section gap：24（后台不摆营销节奏，靠 24/32 两级拉开）
- 卡片 gap：12｜卡片 padding：16
- 工具条内元素 gap：8｜表格单元格 padding：0 12px
- 容器左右：桌面 24、移动 16｜代码块 padding 16

## §4 圆角（3 档）

| token | 值 | 用在哪 |
|---|---|---|
| `--radius-sharp` | 0px | 表格、面板、代码块、抽屉 |
| `--radius-sm` | 4px | 按钮、输入框、下拉、复选、标签、旗帜 |
| `--radius-full` | 999px | 状态点、计数 pill、开关轨道 |

## §5 阴影（2 档，静止态只有 sm）

- `--shadow-sm`: `0 0 0 1px #1d1d1d` —— 纯黑底上投影不可见，1px 环线就是 z 轴信号（弹出层、下拉、Toast）。
- `--shadow-lg`: `0 16px 40px -16px rgba(0,0,0,.75)` —— 模态与命令面板，只在 hover/展开后出现，静止态禁用。

实测：首屏带 `box-shadow` 的语义块 0 个（表格与面板全 `none`），比例 0.000。

## §6 动效（2 档 + reduced-motion）

- `--d1: 120ms`：hover、focus-visible、复制反馈、状态点切换
- `--d2: 240ms`：抽屉滑入、模态、下拉展开、骨架呼吸、spinner
- 缓动：`--ease: cubic-bezier(.4, 0, .2, 1)`
- `@media (prefers-reduced-motion: reduce)`：全部时长归 1ms、禁用 transform 位移。

## §7 容器与断点

- 容器：`--container: 1120px`；`#view` 最大 1600px，表格区按满宽。
- 断点：`390 / 768 / 1120`。
  - ≥1120：左侧栏 216px 常驻 + 表格 11 列全展。
  - 768–1119：左侧栏折叠为 56px 图标条，表格隐藏「操作系统 / 内核 / 最后打开」。
  - <768：导航变底部 8 项横条（每项 60×52），表格换卡片列表，可点元素全 ≥44px。
- 12 列栅格、gap 24 只在表单页与统计卡使用。

## §8 组件变体

| 组件 | 变体 | 规格 |
|---|---|---|
| 按钮 `.btn` | primary / default / ghost / danger（danger = ghost + 2px 左边框） | 高 32 / 36（`--lg`）；padding 0 12；radius 4；图标 16 |
| 输入 `.input` | 默认 / 等宽 / 错误 / 只读 / 禁用 | 高 36；padding 0 12；1px hair 边；focus 时 1px accent + 2px ring |
| 下拉 `.select` | 原生 select 外观统一 | 高 36；右侧 chevron 16 |
| 搜索选择器 `.combo` | 触发框 + 面板 + 可搜索列表 | 面板最大高 320，行高 36 |
| 状态点 `.dot` | running / stopped / error / unknown | 8px；实心 / 空心环 / accent 环 / 灰 |
| 徽标 `.tag` | plain / ink / accent | 高 20（表格内 18）；padding 0 8；radius 999；10px |
| 表格 `.table` | 表格 / 卡片（<768） | 行 44；头 36；头吸顶 |
| 抽屉 `.drawer` | 右滑 760px（<768 全宽） | 三段：头 / Tab 内容 / 底栏 |
| 弹窗 `.modal` | sm 480 / md 640 | 遮罩 `--overlay`；`aria-modal`；焦点陷阱 |
| Toast | info / ok / error | 右下；最多 3 条；4s 自动消 |
| 骨架 `.sk` | 行 / 卡 / 统计 | hair 填充 + 240ms 透明度呼吸 |
| 开关 `.switch input` | 开 / 关 / 禁用 | 32×18；轨道 radius 999 |

同屏 primary ≤1：工具条只有「新建窗口」是 primary；抽屉底栏「保存并创建」与「取消」并存时只保留一个 primary。

## §9 七态（全名单，缺一即不合格）

hover / focus-visible / active / disabled / loading / empty / error。

- hover：行底 `--hover`、按钮底 `--hover`、链接下划线
- focus-visible：`outline: 2px solid var(--accent); outline-offset: 2px`（所有 a/button/input/select/[tabindex]）
- active：按钮 `translateY(1px)` + 底 `--accent 16%`（reduced-motion 下只改底色）
- disabled：`--ink-dim` 文字、`cursor: not-allowed`、无 hover
- loading：骨架屏（`.sk`）+ 按钮内 16px spinner + `aria-busy="true"`
- empty：空状态 = 48px 图标框 + 一句业务说明 + 一个 primary 动作
- error：错误条 `2px solid var(--accent)` 左边框 + ink 文字 + 重试按钮；表单错误用 `aria-describedby` 关联

演练页：`demo-states.html`（七态逐项陈列）。

## §10 图标

- 唯一来源 lucide（内联 path，`assets/icons.js`），线性。
- `stroke-width` 全站唯一值 **1.75**；尺寸只用 **16 / 20**；颜色只 `currentColor`；不混填充图标、不混第二个库。

## §11 不做什么（写下来防止后面偷偷加）

1. 不加第二染色（绿/红/橙），状态只用明度与线宽表达。
2. 不加 8px 以上圆角（除 999 的 pill），后台面板全是硬边。
3. 不在静止态用 `--shadow-lg`；表格行不做 `translateY(-2px)` 悬浮。
4. 不加渐变、玻璃模糊、发光描边；`glow` motif 只允许出现在空状态背后 1 处。
5. 不引入第二种图标重量、不写 18/22 尺寸图标。

---

## §12 8 维评分表（Phase 4）

前提：1440×900 与 390×844 两档截图均已落 `screenshots/`，`tokens.txt` 由 `tools/audit-tokens.mjs` 生成（读变量表 + 展开 `var()`，按 computed 口径统计）。每条分数后面挂可复查的证据。

| 维度 | 分 | 证据 | 处置 |
|---|---|---|---|
| D1 视觉层级 | 3 | `windows-1440.png` y=70–150 视图标题 28px / 正文 13px（比 2.15）；y=60–90 右上唯一实心按钮「新建窗口」；表格 y=200 起列内三级：13px 白标题 → 10px 灰备注 → 10px 灰读数。页面（导航 13px 灰）→ 分区（28px 白）→ 行内三层不打架；`#view .btn--primary` = 1 | — |
| D2 间距节奏 | 2 | `tokens.txt` spacing = 2/4/8/12/16/24/32/48/64/96，4 的倍数全覆盖；工具条 12、视图头 16、行 44；`off-grid: none`。缺 3 分的「重点 section 前后显著更大」——四个视图纵向节奏接近 | 后台语义保留，见缺陷表 |
| D3 色彩克制 | 3 | `tokens.txt` colors 去重 6：`#000000 #1d1d1d #a3cfff #d6d6d5 #ededed #f9f8f9`，染色 1。灰度下层级仍清楚：状态靠实心点 / 空心环 / accent 环三档明度。正文 19.82:1、副文 14.44:1 | — |
| D4 字体与排版 | 3 | `tokens.txt` fontSizes = 10/13/17/28/44，相邻比 1.300 / 1.308 / 1.647 / 1.571（min 1.300）；display 行高 1.06、h2 1.18、body 1.6；大标题负字距、表头 +0.06em；`tabular-nums` 3 处；`68ch` 3 处；family 2 个 | — |
| D5 一致性 | 3 | `tokens.txt` radii = 0/4/999 三档；`grep -cE "border-radius: *[0-9]"` = 0（全走 token）；阴影只 2 档。同角色组件 hover/focus/active/disabled 由同一条通用规则覆盖；两档截图按钮圆角与字重一致 | — |
| D6 内容真实感 | 3 | 12 个环境全为业务名（`FB-美国-01`/`TikTok-UK-03`/`Amazon-DE-02`）+ 真实 UA + 真实 socks5 串（`socks5://us_sf_01:<pass>@proxy.example.com:7000`）+ 真实版本号 `131.0.6778.86`。数据自洽：macOS 配 `MacIntel` + `Apple M2`，Windows 配 `Win32` + `ANGLE (NVIDIA,…)`。空状态带动作、错误条带 `HTTP 502 GET /windows` | — |
| D7 响应式 | 3 | `document.documentElement.scrollWidth === 390`（7 视图逐条实测）；390 下导航重排为底部 8 项、表格换卡片（12 张）、标题 17px（0.61×）、`<40px` 触控目标 0 个（58 个可点元素全 ≥40）；首屏只讲「窗口管理 + 2 动作」 | — |
| D8 无障碍与状态完整 | 3 | 七态规则计数：hover 29 / focus-visible 4 / active 9 / disabled 12 / loading 4 / empty 6 / error 8，`demo-states.html` 可点查；`aria-modal` 2 处 + Esc + 焦点陷阱；`aria-describedby` 4 处；`role="alert"`；`prefers-reduced-motion` 有降级 | — |
| **合计** | **23/24** | | 交付 |

## §13 硬规则复核（逐条实测）

| # | 规则 | 实测 |
|---|---|---|
| 1 | font-family ≤2 | 2 |
| 2 | 总色 ≤6 / 染色 ≤2 | 6 / 1 |
| 3 | 圆角 2–3 档 | 3（0 / 4 / 999） |
| 4 | 一屏阴影块 ≤30% | 0 块，ratio 0.000 |
| 5 | 字阶 4–5 级，相邻比 ≥1.2 | 5 级，min 1.300 |
| 6 | 同屏 primary ≤1 | 1 |
| 7 | 无 lorem / 占位词 | 0 |
| 8 | 无紫粉渐变 / 三列等宽卡 | violations none |
| 9 | 无 `invert()` | 0 |
| 10 | 七态齐全 | 7/7 |
| 11 | 先有 DESIGN.md | 已先写 |
| 12 | ≥2 参考 + ≥3 规则 | 4 来源 + 8 规则 |
| 13 | 每阶段可回滚 | 截图 + tokens 时间戳 |
| 14 | 1440 + 390 双档 | 7×2 + 表单 2 + 七态 1 |
| 15 | 间距 4 的倍数 | off-grid none |
| 16 | 正文对比 ≥4.5:1 | 19.82 / 14.44 / 12.93 / 17.94 |
| 17 | 动效 ≤2 档 + reduced-motion | 120 / 240ms，降级有 |
| 18 | 图标线性 + 单一 stroke-width | 1.75，尺寸 16 / 20 |

## §14 已知缺陷清单

| 维度 | 分 | 现象 | 建议改法 |
|---|---|---|---|
| D2 | 2 | 所有视图统一 24/32 两级纵向留白，没有一处明显更大，节奏偏平 | 把「访问链路」「同步拓扑」两个可视化 section 的上间距提到 48，其余保持 24 |
| D7（附注） | 3 | 390 下表格不是逐列卡片化，而是「表格隐藏 + 卡片列表」共用同一份数据；768–1119 平板档卡片列数随 `auto-fill` 浮动 | 平板档把卡片列数钉成 2 列，避免中途出现 3 列窄卡 |
| D8（附注） | 3 | 可搜索选择器用按钮列表而非原生 `listbox` 语义；焦点陷阱未覆盖 `aria-activedescendant` | 补 `role="listbox"` + `aria-activedescendant` 键盘模型 |
| 功能 | — | mock 写操作只改内存，刷新回 12 个种子环境；「选择目录」「导出落盘」在静态页只做提示 | 接 `app/core-rs` 与 Tauri v2 桌面壳后提供 `dialog` 与真实写盘 |
| 视觉 | — | 浅色主题按钮 disabled，设置页只能切深色 | 浅色变量表就绪后补 `data-theme="light"` 的 `color-mix` 派生 |
