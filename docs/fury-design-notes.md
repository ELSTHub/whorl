# 架构参考笔记：`furyteamtop/fury-antidetect-browser`

> 调研日期：2026-12-23
> 参考仓库：`https://github.com/furyteamtop/fury-antidetect-browser`（核心参考文件：`README.md`、`CONTRIBUTING.md`、`docs/01-architecture.md`、`core/patches/series`）
> 用途：沉淀同类开源防关联浏览器在**安全边界、指纹工程方法论、验证门禁与 AI/MCP 集成**上的成熟实践，作为 Whorl 后续迭代的定向输入；同时明确与 Whorl 当前路线（免自编 `aliasmode-chromium` 单一原生指纹内核 + 零 CDP `extctl`）的取舍边界。

## Whorl 当前实现

| 借鉴方向 | Whorl 的实现与边界 |
|---|---|
| 进程与凭据隔离 | 桌面壳通过当前用户的 Windows 命名管道或 Unix Socket 访问本机 Rust 后端。桌面 Local API 可显式开启回环监听，独立 `whorl serve` 也提供回环 API。密钥使用 DPAPI 或 Unix 文件权限保护。手动 `.whorl` 归档由本地后端加密，可用口令在另一台机器导入。Cookie 通过浏览器接口导出和恢复，系统加密的浏览器密码留在原设备。 |
| 真机 Persona 与「只缩不扩」 | `whorl persona capture` 从独立临时 Chrome 会话采集 JSON。`whorl create --persona` 在同系统下用 Chrome 观测和当前宿主机共同约束 CPU、内存。显式屏幕预设同时受采集的逻辑和物理像素尺寸约束。其余观测值供核对。 |
| 跨 API 行为一致性 | 内置离线探针检查 Canvas 纯色和渐变的 PNG 往返、可用时的 WebGL 纯色读回及 Web Audio 静音渲染结果。 |
| 验证门禁 | `whorl verify` 和 `whorl detectprobe` 共享本机探针。主页面、3 种 Worker、AudioWorklet、3 种同源 iframe 按各自可用的字段校验。反向对照覆盖上下文缺失和字段分歧。`verify --control-chrome` 可附加真实未配置 Chrome 的 CPU 对照。五站历史回放详见验证指南。 |
| MCP 与许可 | `whorl mcp` 原生提供 stdio 和可选 HTTP，附内置资源，统一脱敏工具结果及错误。`open_window`、`browser_open` 和 `browser_handover_human` 支持 `noActivate`。Whorl 沿用 `AGPL-3.0-only`，Fury 的内核补丁分层许可仅作历史参考。 |

命令和字段口径见 [验证指南](VERIFICATION.md) 与 [MCP 文档](MCP.md)。下文保留原始调研和当时的落地规划。

---

## 一、可借鉴的五大设计维度

### 1. 进程边界与秘密隔离

Fury 采用 `desktop (Tauri v2)` ↔ `agent (Rust 守护进程)` ↔ `core (Chromium fork)` + 可选 `server (Rust/axum + Postgres)` 四层模型，隔离粒度非常清晰：

- **本地控制面去 TCP 端口**：`desktop ↔ agent` 通过 **Unix Socket / Windows Named Pipe** 通信，不默认暴露本机 TCP 端口给网页脚本或本地端口扫描；Local Automation API（`127.0.0.1:35000`）显式开启才监听。
- **配置传递不污染进程命令行（`argv`）**：不用 `--fingerprint-*` 传递敏感或长 JSON 配置（避免被 `ps` / Process Explorer 或风控伴生程序读取，且防止泄露到子进程树），而是创建 `0600` 匿名已删文件（POSIX `fd=3`，`--fury-fp-fd`）或 Windows 继承句柄（`--fury-fp-file-handle`），Browser 进程启动时一次读入并冻结不可变；再复用 Chromium Field Trial 自身的只读共享内存通道（`base::shared_memory::SharedMemorySwitch`，`--fury-fp-handle`）分发给全部 renderer / worker / worklet。
- **指纹配置与 Cookie 加密密钥分通道**：`os_crypt` 密钥走独立句柄（`fd=4`，`--fury-oscrypt-fd` / `--fury-oscrypt-file-handle`），**严禁放进指纹共享内存**——因为共享内存会下发到执行不可信网页 JS 的 renderer 进程；同时用 AES-256-GCM 替代平台默认 CBC（并保证 `IsCompatibleWithOsCryptSync() == true`），使 Profile Cookie 罐具备跨机可迁移性。
- **哑服务端（Deliberately Dumb Server）与本地优先**：默认 Solo 模式零服务端运行；团队模式启用后，Server 只管组织/项目、RBAC（加 PostgreSQL RLS 二道防线）、分布式锁（30s 心跳）与密文包存放，不生成指纹、不碰代理密码、不持有解密密钥（客户端用 XChaCha20-Poly1305 加密 Bundle）。

### 2. 指纹工程方法论：克制、实测、只缩不扩

- **一补丁一向量（One patch, one vector）+ 热点标记**：补丁按职责分层编号，并用 `!` 标出上游高频冲突文件，使版本升级冲突可局部化到单一向量。
- **先测再改、与真 Chrome 一致就不改**：Fury 实测后主动退役了多组常见“商业清单项”——
  - `navigator.plugins`：Chrome 94+ 已全局固定 5 项，改动反而暴露；
  - `TLS/JA3`：BoringSSL 本身每次连接随机排列扩展并启用 GREASE，固定 JA3 反而制造异常；
  - `navigator.connection`：Chrome 本身按 renderer 进程采样 `[0.90, 1.10]` 抖动并分桶，固定值反而引入新特征。
- **只缩不扩（Narrowing Only）**：WebGPU 特性、媒体设备数量、本地字体（采用**黑名单**而非白名单，且在 fallback 层而非仅枚举 API 拦截）只允许隐藏宿主机已有能力，严禁凭空虚构硬件能力，防止 `requestDevice()` / `getUserMedia()` 以真机不可能出现的方式失败。
- **真机采集 Persona，拒绝种子拍脑袋拼凑**：通过 `collector.py` + `fury-detect persona` 从真实 Chrome 采集整套 GPU / 屏幕 / 字体 / 音频延迟 / 语音基线，避免生成“每项参数合法但现实不存在的硬件组合”。

### 3. 深入到“二阶信号”的抗检测细节

- **图形与音频加噪模拟物理渲染，而非全图撒盐**：
  - Canvas / WebGL 读回加噪采用 `(seed, abs_x, abs_y)` 确定性函数；**纯色像素对齐矩形与平滑渐变不加噪**（避开 `fv.pro` / `pixelscan` 的纯色块与斜坡检测），仅在抗锯齿边缘的预乘覆盖率上微扰；同时注意堵住 `toBlob()` 主线程渐进编码绕过 `ImageDataBuffer` 的漏洞。
  - Audio 静音/平坦段保持精确 `0`（应对 0 Hz 振荡器检测），仅对变化信号加噪。
- **在“单点咽喉”拦截而非 JS Getter**：
  - 电池 API 区分“与真 Chrome 一致”和“跨 Profile 关联风险”（同机多开读到同步递减的 `dischargingTime` 会串号），且必须在 `BatteryDispatcher::OnDidChange` 拦截而非 getter 拦截，否则 `levelchange` 事件照发但值不变，立刻露馅。
  - 地理定位与权限 API 需保持联动，且仅在用户尚未决策前生效，避免覆盖用户显式授权后的真实状态。
- **WebRTC 与零候选特征**：Chromium 自带 `--force-webrtc-ip-handling-policy` 在该内核 `//chrome` 层不足以单独控制候选；`aliasmode-chromium` 的原生开关是 `--fingerprint-webrtc-udp`（取值 `block` / `direct`，省略即 `automatic`）。2026-12-24 CDP 实测：省略 flag（`automatic`）时直连返回正常候选、SOCKS5 返回经代理候选、HTTP 代理因不能中继 UDP 返回 0 候选；`--disable-features=WebRTC` 与 `--disable-blink-features=RTCPeerConnection` 对该内核**均无效**（`RTCPeerConnection` 仍为 `function`）。因此 `webRtcProxy` 默认省略 flag 交由内核 `automatic` 处理（避免恒下发 `block` 造成所有站点都报 `No WebRTC candidates reported` 的“0 候选特征”），只有显式 `webRtcDisabled` 才下发 `block` + UDP 守卫实现 0 候选，且不使用 JS monkey-patch。
- **非官方 Chrome 隐蔽特征**：如 `document.lastModified` 走 OS 时区（`LocalExplode`）而非 ICU 时区、无 Google 品牌构建缺少网络 TTS 语音或 `Google Docs Offline` 默认扩展等。

### 4. 以“8 上下文门禁 + 反向对照”为核心的验证闭环

- **8 上下文零分歧门禁**：主页面、Dedicated Worker、SharedWorker、ServiceWorker、AudioWorklet 以及 3 类 iframe 的关键属性必须完全一致（`crossContext.disagreements == 0`），用自动化 gate 脚本卡死回归。
- **验证脚本包含反向对照（Negative Control）**：断言“配置生效后通过”的同时，断言“未配置/篡改配置时确实会暴露或被拒绝”（例如测试 DevTools 锁时专门向 `Preferences` 写入 `availability_allowlist` 模拟绕过），避免测试假绿。
- **工程文档如实记录未验证与已知缺口**：明确标出每个能力是否已真机编译实测、当前未闭环的限制（如 `Runtime.enable` 耗时特征、QUIC 代理边界），并附带源码证据。

### 5. AI / MCP 与许可边界

- **原生内置 MCP Server**：随本地守护进程直接分发，内置使用 Skill，**代理密码与本地主密钥绝不暴露给 MCP 客户端**；支持后台无焦点启动窗口（避免批量/自动化任务反复抢占用户桌面焦点）。
- **分层协议边界**：若未来存在对外分发的内核补丁，补丁目录采用 `BSD-3-Clause`（与 Chromium 兼容），应用与服务端采用 `AGPL-3.0`。

---

## 二、对 Whorl 后续开发的落地映射与取舍

结合 Whorl 当前架构（Rust 单二进制 + React 19 / Vite UI + Tauri v2 极薄壳 + 预编译 `aliasmode-chromium` 单一原生指纹内核 + 默认零 CDP `extctl`），按优先级拆分为三类：

### A. 近期直接吸收（纳入主线迭代）

| 方向 | Whorl 对应模块 | 具体动作 |
|---|---|---|
| **8 上下文一致性门禁 + 反向对照** | `whorl-launcher` (`verify`) / `whorl-detectprobe` / `probe/` | 扩展验证套件，把主页面 + Dedicated/Shared/Service Worker + AudioWorklet + 3 类 iframe 的一致性检查设为硬门禁；为关键校验补充“关闭/未配置态”反向对照，并将五站基线与已知限制如实落盘。 |
| **真机 Persona 采集与“只缩不扩”校验** | `whorl-fpgen` / `whorl-consistency` | 增加本地真机 Chrome 采集导出 Persona 模板的工具链，逐步减少纯随机/合成组合；在一致性校验层引入“不虚构宿主机不存在的硬件能力”及同 OS 对齐约束。 |
| **原生 MCP Server + 凭据隔离 + 后台无焦点启动** | `whorl mcp`（阶段 2）/ `whorl-launcher` | `whorl mcp` 默认不回显代理密码、API Key 与密钥路径，附带内置 Skill/Prompt 约定；为无头切有头或后台自动化任务补充“不抢前台焦点”的窗口启动选项。 |
| **克制伪装原则（与真 Chrome 一致就不额外改）** | `whorl-inject` / `whorl-kernel` | 随着 `aliasmode-chromium 159` 接管原生面，持续退场与原生重叠或反而引入二阶特征的 JS 包装，保持 `--fingerprint-noise` 默认关闭（按需 opt-in），把精力集中在高熵漏点（出口 IP/时区/语言/WebRTC/字体）。 |

### B. 中长期演进评估（纳入阶段 4 架构打磨）

| 方向 | Whorl 对应模块 | 评估要点 |
|---|---|---|
| **桌面壳 ↔ 后端 IPC 去 TCP 化** | `app/desktop-tauri` / `whorl-server` | 评估桌面壳与本地 `whorl` Sidecar 改走 **Unix Domain Socket / Windows Named Pipe**（Web 控制台与外部 Local API 仍保留显式开启的 `127.0.0.1` 监听），进一步收紧本机端口暴露面。 |
| **可迁移加密 Profile Bundle（可选）** | `whorl-store` / 备份导入导出 | 若后续扩展多机备份或自建同步，坚持**客户端加密 + 零知识存储**原则（不引入依赖明文服务端的同步方案）；Cookie 跨机迁移边界需视上游内核是否支持自定义 `os_crypt` 密钥再定。 |

### C. 明确不照搬（保持 Whorl 自身路线）

- **不重启全量自编译 Chromium Fork**：Fury 维护 52 个自研 C++ 补丁与每版本全平台重编/签名，适合专职团队重投入；Whorl 已在 [`docs/ROADMAP.md`](ROADMAP.md) 明确采用**预编译 `aliasmode-chromium` + `camoucat`（规划，`KernelFlavor` 预留扩展）** 的内核路线。上述 C++ 补丁设计（匿名 fd + `SharedMemorySwitch`、独立 `os_crypt` fd、边缘覆盖率噪声、单点拦截等）仅作为阶段 3 冻结方案的**架构蓝图存档**，待未来确需重启自编译时再启用。
- **不引入重量级团队后端**：Whorl 当前定位为本地优先的个人工作台，不因参考 Fury 而提前引入 PostgreSQL / 组织 RBAC / 分布式锁复杂度。
