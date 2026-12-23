# Whorl 环境管理器 · 前端（`app/ui`）

Whorl 的单机多环境管理控制台。纯静态 HTML / CSS / 原生 ES Module，**零构建、无 CDN、离网可跑**，可由 Electron 桌面壳加载，也可直接通过 Rust 后端托管（`whorl serve --ui app/ui`）或任意本地静态服务器打开。

---

## 启动方式

推荐直接由 Rust 后端托管（同一端口同时提供 API 与静态页）：

```bash
# Windows
.\start.ps1 -Mode web

# Linux / macOS
./start.sh --web

# 或直接运行二进制
whorl serve --port 52800 --ui app/ui
```

仅调试纯静态离线演示模式时，也可以用任意静态服务器直接打开：

```bash
cd app/ui
python3 -m http.server 8099
# 浏览器访问 http://127.0.0.1:8099/index.html?mock=1
```

> `index.html` 使用原生 ES Module，直接双击 `file://` 会被浏览器 CORS 拦截，必须经 HTTP 或 Electron 加载。

---

## 数据模式

| 参数 / 设置 | 行为 |
|---|---|
| `?mock=1` | 强制离线演示模式，所有写操作仅改内存，刷新还原 |
| `?mock=0` | 严格直连真后端，失败直接报错，不回落演示数据 |
| 无参数（自动） | 优先请求 `http://127.0.0.1:52800`；仅在网络不可达时回落离线演示，后端返回明确 HTTP 4xx/5xx（如零 CDP 下的 `409 cdp_unavailable`）直接上抛错误，绝不假成功 |
| 设置页「数据模式」 | 同上三档，持久化到 `localStorage` |

后端 API 契约位于 [`app/core-rs`](../core-rs/ARCHITECTURE.md)（94 条路由 / 67 条 OpenAPI paths），所有业务接口通过 `Authorization: Bearer <api-key>` 鉴权。

---

## 视图与路由（15 个路由）

| 路由 | 视图说明 |
|---|---|
| `#/windows` | 窗口管理：搜索/分组/状态筛选、表格与卡片双视图、批量操作、导入/导出、启停与指纹验证 |
| `#/windows/new` | 新建环境抽屉（保存后回到列表） |
| `#/windows/:id` | 编辑环境（支持按 id / 序号 / 名称定位） |
| `#/proxies` | 代理中心：统计卡、列表、添加、批量导入解析、连通性单条/批量检测 |
| `#/network` | 网络设置：`direct` / `system` / `relay` 三模式切换与自定义中转节点配置 |
| `#/sync` | 多窗口同步：1 主 N 从同步控制（接入桌面壳 IPC）与窗口排列 |
| `#/extensions` | 扩展管理：本地 zip/crx 上传、Chrome Web Store 安装、环境绑定/解绑 |
| `#/accounts` | 账号池：加密账号增删改、批量导入、绑定环境与 CDP 自动填表 |
| `#/rpa` | RPA 脚本：多步骤脚本管理、执行、增量日志与运行取消 |
| `#/workspaces` | 工作空间：多空间隔离、成员角色与窗口/代理配额管理 |
| `#/mail` | 邮件收信：IMAP 配置、连通性测试、收件箱查看与验证码提取 |
| `#/kernel` | 内核管理：本机内核版本表、下载/安装、切换与降级阻断 |
| `#/agent` | Agent 接口：8 个动作 JSON Schema / OpenAI `tools` 视图与在线调试执行 |
| `#/api` | 本机 OpenAPI：API Key 查看/复制/重置、鉴权示例与实时 `/openapi.json` 端点表 |
| `#/updates` | 版本更新：本机客户端、内核与注入扩展版本扫描 |
| `#/settings` | 系统设置：服务地址、API Key、数据模式、默认参数与快捷键 |

`demo-states.html` 为七态（hover / focus-visible / active / disabled / loading / empty / error）集中展示页。

---

## 目录结构

```text
app/ui/
├── index.html                 应用壳（网格布局 + 顶栏 + 侧栏导航）
├── demo-states.html           七态演示页
├── DESIGN.md                  devtool 视觉系统与数值契约
├── references/REFS.md         视觉参考拆解与硬规则
├── assets/
│   ├── tokens.css             设计 token 唯一真源
│   ├── app.css                全局布局、组件、七态与响应式样式
│   ├── api.js                 HTTP 请求层（8s 超时、Bearer 鉴权、防假成功守卫）
│   ├── normalize.js           后端契约 ⇄ 前端视图模型双向适配
│   ├── mock.js                离线演示数据（全部使用 RFC 5737 / RFC 2606 占位地址）
│   ├── icons.js               lucide 内联线性 SVG（stroke-width 1.75，16/20px）
│   ├── ui.js                  toast / modal / drawer / confirm / combo / 视图守卫
│   ├── parse-proxy.js         代理批量导入纯函数解析器
│   ├── app.js                 路由壳与顶栏状态管理
│   └── views/*.js             各功能视图模块
└── README.md
```

---

## 代理批量导入解析单测

格式：`http://user:pass@ip:port 备注`（支持 `http` / `https` / `socks5` / `socks4`，`#` 开头为注释）。可直接用 Node 验证纯函数解析器：

```bash
cd app/ui
node -e "import('./assets/parse-proxy.js').then(m=>{
  console.log(m.parseProxyText(\`http://user_01:pa55word@198.51.100.22:8000 示例-美国西岸
socks5://de_user:pw88@198.51.100.117:1080 示例-德国法兰克福
socks5://uk_user:uk_pass@203.0.113.9:1080 示例-英国伦敦
https://sg_user:sgpw@203.0.113.43:3128 示例-新加坡
http://jp_user:jppw@192.0.2.204:9000 示例-日本东京\`));
})"
```

---

## 设计与已知限制

- 视觉体系遵循 [`DESIGN.md`](DESIGN.md) 的 `devtool` 规范（纯黑底、1px 网格、等宽读数、6 色槽 + 单一染色 `#a3cfff`、0/4/999 三档圆角）。
- 离线 mock 模式下写操作只改内存，刷新即还原。
- 系统目录选择与原生桌面窗口控制需在 Electron 桌面壳内运行，纯浏览器模式仅展示提示。
- 浅色主题尚未提供变量表，当前设置页保持深色主题。
