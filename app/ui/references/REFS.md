# REFS.md — 参考拆解（devtool 族）

取两份定构图、两份定细节。参考用来验族的数值，不用来换族的身份：所有色值/圆角/字阶只从 `DESIGN.md` §1–§8 取。

## 来源

- https://www.adspower.com/ —— AdsPower 控制台（账号环境列表、分组管理、批量操作条），定「高密度表格 + 顶部工具条」的构图。
- https://www.bitbrowser.cn/ —— 比特浏览器（指纹环境管理、代理管理、窗口同步），定「中文运营后台的字段密度与操作列宽度」。
- https://developer.chrome.com/docs/devtools/ —— Chrome DevTools（Network 面板），定「等宽读数 + 1px 网格 + 暗底不加阴影」的细节质感。
- https://vercel.com/dashboard —— Vercel Dashboard（项目列表、状态点、空状态），定「状态点 + 骨架屏 + 空状态」三处的处理方式。
- https://multilogin.com/ —— Multilogin（Profile 列表与指纹面板分组），用于核对「指纹字段分组顺序」。

> 无网环境下的声明：以上界面按长期使用经验引用，未在本机实测截图；每条规则都在末尾附「判定」一行，改成可用本项目产出反查的量。

## 抄什么 / 不抄什么

| 来源 | 抄 | 不抄 |
|---|---|---|
| AdsPower 控制台 | 工具条一条横排、分组下拉在最左、批量条从底部浮出 | 它的品牌色与圆角（品牌蓝 + 8px 不是 devtool 族） |
| 比特浏览器 | 表格操作列固定宽度、图标按钮不带文字、删除走二次确认 | 它的彩色状态点（红/绿/黄三色，破 6 色线） |
| Chrome DevTools Network | 44px 行高、等宽数字右对齐、1px 行分割、无行阴影 | 它的虚拟滚动（静态页不需要） |
| Vercel Dashboard | 空状态一个动作、骨架屏只画结构不画内容 | 它的浅色主题与渐变空状态插画 |

## 提取的硬规则

1. **表格行高 44px，表头 36px，表头吸顶**
   判定：`document.querySelector('.table tbody tr').getBoundingClientRect().height === 44`；`getComputedStyle(thead th).position === 'sticky'`。

2. **状态列固定 96px 宽、内容左对齐留 24px 起步；操作列 148px 固定，四个图标按钮 24px 位**
   判定：`getComputedStyle(document.querySelector('td.c-status')).width === '96px'`；`td.c-actions` 内 `button` 数量 = 4（打开/编辑/复制/更多），删除收进「更多」菜单。

3. **等宽数字右对齐 + `font-variant-numeric: tabular-nums`；延迟、大小、版本号、IP 全走等宽 13px**
   判定：`getComputedStyle(document.querySelector('.mono.num')).fontVariantNumeric === 'tabular-nums'`；`.mono` 的 `font-family` 含 `monospace`，且 `p` 标签的 family 不含 `monospace`。

4. **一屏只有 1 个实心高亮按钮；其余动作全为 ghost（透明底 + hair 边）**
   判定：`.btn--primary` 在 `#view` 内计数 ≤1（`document.querySelectorAll('#view .btn--primary').length`）。

5. **暗底表格不加投影，靠 1px `#1d1d1d` 线与 72% 亮度面板分层**
   判定：`document.querySelectorAll('#view .table, #view .panel')` 的 `boxShadow` 全部为 `none`；分层色为 `color-mix` 派生而非裸 hex。

6. **空状态 = 一个 44px 数字/图标 + 一句业务说明 + 一个动作，不留大白块**
   判定：`.empty` 内 `.empty__num` 的 `font-size === '44px'`，`.empty` 内 `.btn` 数量 = 1。

7. **工具条元素间距 8px、控件高 36px；工具条与表格之间 12px**
   判定：`.toolbar` 的 `gap === '8px'`、`.input`/`.select` 的 `height === '36px'`、`.toolbar` 的 `margin-bottom === '12px'`。

8. **字段分组顺序：归属 → 资源 → 环境 → 布局 → 启动 → 同步 → 风控 → 指纹**（与 RE REPORT §5.2 的分组列一致）
   判定：`window-form` 三 Tab 内 `.fieldset__title` 的文本序列与 `artifacts/REPORT.md` 5.2 表的分组列顺序一一对应。
