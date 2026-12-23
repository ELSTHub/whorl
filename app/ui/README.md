# Whorl 环境管理器 · 前端

Whorl 的单机指纹浏览器环境管理控制台。纯静态 HTML/CSS/ESM，零构建、无 CDN、离网可跑，Electron 或任意静态服务器（或 `whorl serve --ui app/ui`）可直接打开。

功能面来自 `../../artifacts/REPORT.md`：§⑦ 的 42 条 UI 功能（单机可实现的全部）与 §⑤ 的 Window 字段表（字段名、UI 文案照抄）。

## 启动

```bash
cd <repo>/app/ui
python3 -m http.server 8099
# 打开 http://127.0.0.1:8099/index.html?mock=1
```

`npx serve -l 8099 .` 等效。`index.html` 里全部是原生 ES module，直接双击 `file://` 打开会因为 module CORS 限制失败，必须经 HTTP。

## 数据模式

| 参数 / 设置 | 行为 |
|---|---|
| `?mock=1` | 强制离线演示，所有写操作只改内存 |
| `?mock=0` | 只连后端，失败直接报错，不回落 |
| 无参数 | 自动：先请求 `http://127.0.0.1:52800`，网络不可达时回落离线演示数据；后端返回明确 HTTP 4xx/5xx 时直接上抛，不回落 |
| 设置页「数据模式」 | 同上三档，写入 localStorage |

后端契约见 `app/core-rs`（94 条路由 / 67 条 OpenAPI paths）：`/windows`（含 open / close / regenerate / batch-create / args / verify）、`/proxies`（含 import / check）、`/groups`、`/kernel/versions`、`/settings`、`/export`、`/import` 等。鉴权头 `Authorization: Bearer <api-key>`，base URL 与 key 都在设置页可改。

## 视图与路由

| 路由 | 视图 |
|---|---|
| `#/windows` | 窗口管理：工具条（搜索/分组/状态/视图切换/重置/导入/导出）、表格与卡片双视图、批量浮动条、空/骨架/错误三态 |
| `#/windows/new` | 创建窗口抽屉（打开后自动回到列表） |
| `#/windows/:id` | 编辑窗口，`:id` 支持 `id` / 序号 / 窗口标题 |
| `#/proxies` | 代理中心：统计卡、列表、添加、批量导入（真解析）、批量检测、续费 |
| `#/network` | 网络设置：三模式单选卡 + 四段访问链路 |
| `#/sync` | 多窗口同步：1 主 N 从拓扑 + 一键排列预览 |
| `#/kernel` | 内核管理：版本表、下载/重装、切换迁移、降级阻断 |
| `#/api` | 本机 OpenAPI：Key 显示/复制/重置、鉴权示例、实时 `/openapi.json` 端点表、curl |
| `#/settings` | 设置：主题、服务地址、Key、IP 检测、数据模式、缓存、清理、上限、开机自启、快捷键 |

`demo-states.html` 是七态陈列页，用于逐项点查 hover / focus-visible / active / disabled / loading / empty / error。

## 目录

```
index.html                 壳（app 网格 + 顶栏 + nav 挂载点）
demo-states.html           七态演示
DESIGN.md                  8 项数值契约 + §0 族名 + 评分表 + 已知缺陷
references/REFS.md         4 份参考拆成 8 条可判定规则
screenshots/               7 视图 × 1440/390 + 表单两档 + 七态页 + tokens.txt
assets/tokens.css          全部设计 token（唯一数值来源）
assets/app.css             布局 + 组件 + 七态 + 响应式
assets/api.js              请求层：8s 超时、Bearer、自动回落、内存 store
assets/mock.js             12 个环境 / 6 条代理 / 4 个分组 / 5 个内核版本（数据自洽）
assets/icons.js            lucide 内联 SVG（stroke-width 1.75，尺寸 16/20）
assets/ui.js               toast / modal / drawer / confirm / combo / menu / 骨架 / 错误条
assets/parse-proxy.js      代理批量导入解析器（纯函数，可直接单测）
assets/app.js              壳层 + hash 路由 + 顶栏菜单
assets/views/*.js          每视图一个 module
```

## 代理批量导入

模板 `http://user:pass@ip:port 备注`，每行一个；`https` / `socks5` / `socks4` 同格式；`#` 开头按注释跳过。解析实时回填「解析到 N 条 / 失败 M 条」并逐行列出结果与失败原因。

可直接跑的单测（不启动浏览器）：

```bash
node -e "import('./assets/parse-proxy.js').then(m=>{
  console.log(m.parseProxyText(\`http://user_01:pa55word@198.51.100.22:8000 示例-美国西岸
socks5://de_user:pw88@198.51.100.117:1080 示例-德国法兰克福
socks5://uk_user:uk_pass@203.0.113.9:1080 示例-英国伦敦
https://sg_user:sgpw@203.0.113.43:3128 示例-新加坡
http://jp_user:jppw@192.0.2.204:9000 示例-日本东京\`));
})"
```

输出：`total 5 / ok 5 / failed 0`，逐行带协议、主机、端口、账号、密码、备注；错误行会给出「缺少协议前缀」「端口超出 1–65535」「主机或端口格式不正确」等原因。

## 设计与验收

- 族：`devtool`（纯黑底、1px 网格、等宽读数、0/4/999 三档圆角），数值契约在 `DESIGN.md` §0–§8。
- 七态、图标、字阶、间距、圆角、阴影、动效口径见 `DESIGN.md` §9/§10；`screenshots/tokens.txt` 是实测统计。
- 截图：`screenshots/<view>-1440.png`（1440×900）与 `<view>-390.png`（390×844 整页）。

## 已知限制

- 写操作在 mock 模式下只改内存，刷新即回到 12 个种子环境。
- 「选择目录」「导出文件落盘」在纯静态页里只做到提示层，实际能力由 Electron 主进程提供。
- 浅色主题按钮处于 disabled，变量表未随本构建提供。
