## whorl 原生内核补丁工程计划（R3：JS 注入 → 内核 C++）

> **状态更新（2026-12-23，主线已暂缓自编译）**：经本机 Windows x64 对比实测与上游核查，本计划中的自编译路径（Option A）与 `native/patches/0001..0006` 已**冻结为按需备用档案**，不再作为当前主线阻塞项。详见 [`docs/ROADMAP.md`](ROADMAP.md) §二：
> - **`adryfish/fingerprint-chromium 150.0.7871.186`** 已证实无头与有头 Windows 下带 `--fingerprint`（不关 canvas）均触发 **12 s 读回超时挂起**（上游 open issue `#104` / `#112` / `#114` / `#115`），无 macOS 预编译包（`#113`），且 150 源码至今未公开；
> - **替代预编译方案 `aliasmode/aliasmode-chromium`（`v159.0.8154.34-aliasmode.1`，GPL-3.0，基于 Apostate 157 补丁）** 实测覆盖四平台（Win x64 / macOS arm64 / macOS x64 / Linux x64 `.tar.zst`）：Windows 无头/有头 Canvas & WebGL `readPixels` 均毫秒级通过且 `subRectDiffs = 0`；Windows 有头 `--fingerprint-screen-*` 原生对齐 `screen`、`outerW/H` 与 `matchMedia(device-width/height)`（消除单屏 `cssLeak`）；opt-in `--fingerprint-noise`（仅存在性触发）跨启动确定且不同种子显著区分；主线程 / iframe / Worker 全一致。禁止跨 OS 伪装（Windows 宿主传 `macos` 会导致 GPU 进程 `error_code=63` 退出）；Linux / macOS 硬反爬 AI 与爬虫搭配 `daijro/camoucat`（MPL-2.0，`v159.0-beta.52`，含 `linux-arm64`），Daily 档直连宿主机官方 Chrome / Edge。
>
> 以下为 2026-12-22 原始调研正文，完整保留供历史参考与未来重启自编译时对照。

> 范围：本文件是设计与工程计划，不是已实现补丁。核对时间 2026-12-22。whorl 当前未修改源码；本文所有 whorl 行为来自静态读取 `whorl-kernel/src/args.rs`、`whorl-launcher/src/launchargs.rs`、`whorl-inject/templates/*.js`，所有 vendor 行为来自本机 `chrome.dll` 字符串 / 代码引用扫描与一次 headless CDP 只读探针（命令与读数见 §4、§9）。未伪造行号；Chromium 源码位置用“文件 + 函数名”，已下载的 Chromium 150 tag 源码用于确认函数名存在，不声称验证了补丁能编译通过。

## 1. 结论先行

1. **whorl 的缺口不是“内核完全没做”，而是“实测有效的那几样被 `--disable-spoofing=canvas,font` 关掉了，其余要么做了没过关、要么 vendor 150 根本没有对应开关”。** 静态：`args_core` 在 `kernel_canvas_noise == false`（默认；`whorl-server/src/runtime.rs` 传 false，`Opts::default()` 也是 false）时输出 `--disable-spoofing=canvas,font`（`args.rs` 438–440）。这会把 vendor 自带的 Canvas / WebGL `readPixels` / `toDataURL` / `getImageData` 像素噪声、字体伪装关掉，随后全部落到 `whorl-inject` 的 JS 包装上；JS 包装遇到 sandbox iframe、`toString`/描述符/异常栈、离线 API 原生对象身份等仍可被识破（README #32、REALWORLD-TEST §4）。
2. **vendor `chrome.dll`（指纹版本 150.0.7871.186，文件 SHA-256 `6464a50a8f8eae824f85733b52bc42912405390ac7dcb2a7fda7228ea51cbbac`）里没有任何 `prism-*` / `kPrism` / `PrismAudio` 符号**；`prism` 的 20 个命中全是 USB 无线网卡字符串（Intersil PRISM）和游戏手柄名称，与 Prism Community 的商业内核无关。**不能把 Prism 的 14 native policies 直接当成 vendor 已有能力。**
3. **vendor 已有、whorl 没用的原生面**：`--disable-spoofing=gpu/audio/clientrects` 分离关闭；`--fingerprint=<seed>` 本身已能驱动 `hardwareConcurrency` / `deviceMemory` / WebGL 型号（seed 索引的 13 条带参数的 GPU 真值表）/ ClientRects 亚像素偏移 / 离线音频采样率微扰。**这三个 `--disable-spoofing` 类别和 seed 驱动能力可在不重编译内核的前提下改变 whorl 现状**：至少可以做到“先拿原生能力，再逐步替换 JS 包装”。
4. **实测发现一个 vendor 150 的可复现缺陷：无头（`--headless=new`）下带 `--fingerprint` 且不关闭 Canvas spoof 时页面渲染/求值卡死（约 31 s 超时），加 `--disable-spoofing=canvas` 立刻 1.3–2 s 正常。** `--disable-gpu`、`--disable-software-rasterizer` 均不能解除；这是 whorl 默认 `--disable-spoofing=canvas,font` 能“稳定跑”的一个现实原因，也是任何移除该开关的方案必须先处理的阻塞项（需 headed 复测 / 拿到 150 源码后定位，见 §4.4、§6）。
5. **真实可落地的路线只有一条：Option A，fork `adryfish/fingerprint-chromium` 的源码树，在它的 patch 系列上增加 `prism` 风格的 native hooks，重编译 monolithic 内核。** Option B（直接二进制补丁 vendor `chrome.dll`）对少量 `jz↔jnz` 级补丁可行，但无法承载跨 renderer → GPU/mojo 进程的数据通道与安全参数校验，不建议作为主路线。Option C（切 Prism 内核）有许可不清、版本 155、同样不可改源码、且当前包缺激活数据的问题，只能作为外部依赖评估，不应写进 whorl 的交付路径。

## 2. 现状与证据

### 2.1 版本与构建形态

| 项 | vendor（whorl 使用） | Prism Community v0.2.14（参考） |
|---|---|---|
| 版本 | fingerprint-chromium `150.0.7871.186`（`chrome.exe` FileVersion `150.0.7871.186`；内置 UA full version 报 `150.0.7871.187`，见 §4.1） | Chromium `155.0.8059.84`，patchSet `stealth-v2`，sourceRevision `5869fe31…` |
| 构建 | monolithic：`chrome.dll` 315,028,992 B（300.44 MiB），16 个 PE（DLL+EXE）合计 384,607,472 B（366.79 MiB）；整目录 77 文件 / 453,943,285 B（0.42 GiB，含资源与 locales） | component build：547 个 DLL，约 1.7 GB；`blink_core.dll` / `blink_modules.dll` / `blink_platform.dll` / `gpu_gles2.dll` / `content.dll` 等分别存在 |
| 模块位置 | 全部 Blink、content、ANGLE 客户端均在 `chrome.dll`；`libGLESv2.dll` 8.2 MiB、`libEGL.dll` 0.5 MiB、ANGLE 的 `gl_init.dll` / `gpu_gles2.dll` 不存在 | 单独 DLL |
| 上游补丁集 | adryfish/fingerprint-chromium 公开源：GitHub tag `150.0.7871.186` / `main` 树只有 `LICENSE`、`README.md`、`README-ZH.md`、`qqgroup.png`（4 文件，无补丁正文）；`148.0.7778.215` 分支 216 文件含 `patches/extra/fingerprint/*.patch` 共 18 个补丁。README 明言源码随下一版本发布（延迟开源）。 | 源码树不公开，只发二进制；patch 正文不在包内 |
| SHA / 指纹 | `chrome.dll` SHA-256 `6464a50a8f8eae824f85733b52bc42912405390ac7dcb2a7fda7228ea51cbbac`；`chrome.exe` `65d0807599b5430ffbd9dffb60cd020464815f10557352959e3aa4c125a5c439` | 自定义 policy/switch |

> 说明：`chrome.dll` 的大小是 **300.44 MiB**，不是“几百 KB / 几 MB”；整目录 0.42 GiB。之前“monolithic ~? GB”一栏的答案是 **0.42 GiB（整目录）/ 0.30 GiB（chrome.dll）**。

### 2.2 whorl 当前 kernel args（代码事实）

`whorl-kernel/src/args.rs` `args_core`（core 模式是生产路径；CLI `cmd_open` 默认 `Mode::Core`，见 `whorl-cli/src/commands.rs` 960–975）：

| 组 | 实际输出（core） | 备注 / 实测 |
|---|---|---|
| 种子与身份 | `--fingerprint=<seed>`、`--fingerprint-platform`、`--fingerprint-platform-version`、`--fingerprint-brand`、`--fingerprint-brand-version` | vendor `chrome.dll` 字符串可见所有 token；§4.1 实测出 Edge 品牌、`15.0.0` platformVersion、NVIDIA renderer、hwc=16、mem=8 |
| 资源 | `--fingerprint-hardware-concurrency=<n>`、`--fingerprint-memory=<n>` | 命中 `chrome.dll` 的 `fingerprint-hardware-concurrency` / `fingerprint-memory` 字面量（各 1 次） |
| 语言时区 | `--lang`、`--accept-lang`、`--timezone`；环境 `TZ=` 同源 | 实测 `navigator.language=en-US`、`Intl` tz `America/New_York` |
| **关闭原生伪装** | `--disable-spoofing=canvas,font`（仅当 `!opts.kernel_canvas_noise`；默认即如此） | 把 vendor 原生 Canvas / WebGL 像素 + font 伪装全部关掉；`whorl-server/src/runtime.rs` `PlanOpts.kernel_canvas_noise: false`，`Opts::default()` false |
| 指针 / 触控 | `--blink-settings=primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2`（无触控）等 | 非本计划重点 |
| GPU | 仅在 `p.device_gpu_accelerate_switch` 时 `--ignore-gpu-blocklist`；**没有** `--disable-spoofing=gpu`、也不传 `--fingerprint-gpu-vendor`（vendor 150 已删除） | 当前 `args_core` 不输出 `--fingerprint-gpu-renderer`；compat 仍照抄旧参数（已被删除，无效） |
| 原生伪装中未显式关闭的 | `--disable-spoofing` 里没有 `gpu` / `audio` / `clientrects` | 所以 vendor 原生 GPU 型号、音频、ClientRects 没有被 whorl 关掉；但 `--fingerprint` 触发的 canvas 卡死问题使 whorl 用 `--disable-spoofing=canvas,font` 换稳定 |
| 总开关以外的指纹参数 | core **不输出** `--fingerprint-screen-width/height/device-scale-factor`（未接线）、`--fingerprint-noise`、`--fingerprint-storage-quota`、`--fingerprint-taskbar-height`、`--fingerprint-max-touch-points`、`--fingerprint-search-engine`、`--fingerprint-windows-font-metrics`；这些是 compat-only 或 JS 注入 | 这些 token 在 vendor `chrome.dll` 中**要么只有参数名字符串、要么完全不存在**（见 §4.3） |

### 2.3 vendor `chrome.dll` 原生开关全表（静态扫描）

命令：`pe.mjs strings ... --grep=<kw>` 与 `policy-xrefs --kw=<kw>`，以及对 `chrome.dll` 的字节/指针检查。`pe.mjs policy-xrefs` 给出的“code refs”是 rip-relative `lea` 指令计数，不含立即数/寄存器构造的引用；`refs=0` 只能说明该字符串未在 `.text` 中作为 `lea` 目标直接出现，不单独证明运行时不生效（需结合动态探针）。

| 字符串 / 开关 | `chrome.dll` 文件偏移（RVA，fileoff→RVA 为 +0xC00） | `policy-xrefs` 代码引用数（`.text` `lea`） | 动态结论（本机探针） |
|---|---:|---:|---|
| `fingerprint` | `0x10de0ea8`（RVA `0x10de1aa8`） | — | 主开关，存在且驱动大量原生伪装 |
| `fingerprint-brand` | `0x10de0e30`（RVA `0x10de1a30`） | 1（`refs=3` 按串命中合并） | 生效：`--fingerprint-brand=Edge` → UA 尾部 `Edg/150.0.0.0`、UA-CH brands 含 `Microsoft Edge` / `150.0.0.0` |
| `fingerprint-brand-version` | `0x10de0e50`（RVA `0x10de1a50`） | 3 | 生效：UA-CH fullVersionList 中 Edge `150.0.0.0` |
| `fingerprint-platform` | `0x10de1040`（RVA `0x10de1c40`） | 9 | 生效（Windows 表选 NVIDIA renderer；§4.1） |
| `fingerprint-platform-version` | `0x10de0ec0`（RVA `0x10de1ac0`） | 1 | 生效：UA-CH `platformVersion: 15.0.0` |
| `fingerprint-hardware-concurrency` | `0x11079eb0`（RVA `0x1107aab0`） | 1 | 生效：`16`；无显式开关时 seed 派生：seed 100001→18，100002→20（与 148 patch 的 `((seed%13)+4)*2` 逆推一致但不作为 150 源码事实） |
| `fingerprint-memory` | `0x11079f00`（RVA `0x1107ab00`） | 1 | 生效：`8`；seed 100001→32，100002→8 |
| `disable-spoofing` | `0x11079e30`（RVA `0x1107aa30`） | 13 | 分类生效：`canvas`、`font`、`gpu`、`audio`、`clientrects`；另有未明类 `webgpu`/`webgpu-info` 的 `spoof-webgl-info` 字符串，**不在** 148 的公开 `--disable-spoofing` 文档清单中，不能当正式分类 |
| `fingerprint-screen-width` | `0x11079e50` | **0** | 仅字符串存在，探针加 `--fingerprint-screen-width=1366 --fingerprint-screen-height=768 --fingerprint-device-scale-factor=1.25` 无变化（Readme / args.rs 已标注未接线；**不能依赖**） |
| `fingerprint-screen-height` | `0x11079e70` | **0** | 同上 |
| `fingerprint-device-scale-factor` | `0x11079e90` | **0** | 同上；DPR 实际由 `--force-device-scale-factor` 接管（正常） |
| `fingerprint-location` | `0x11079ee0` | **0** | 未接线；whorl 的地理由 JS `patch_geo.js` 覆盖 |
| `fingerprint-device` | `0x11079f20` | **0** | 仅字符串；无消费者 |
| `fingerprint-gpu-vendor` / `fingerprint-gpu-renderer` / `disable-gpu-fingerprint` / `fingerprint-gpu` / `fingerprint-timezone` / `fingerprint-webrtc-ip` / `fingerprint-noise` / `fingerprint-storage-quota` / `fingerprint-taskbar-height` / `fingerprint-max-touch-points` / `fingerprint-search-engine` / `fingerprint-locale` / `fingerprint-windows-font-metrics` / `fingerprint-allow-3p-cookies` / `fingerprint-portable-cookies` / `fingerprint-device-memory` | 全部 **0 命中** | 0 | whorl compat 层中保留这些旧名只是留档，**vendor 150 不消费**；core 不输出（正确） |
| `fingerprinting-client-rects-noise` / `fingerprinting-canvas-measuretext-noise` / `fingerprinting-canvas-image-data-noise` | 各 2 组（`.rdata` 中的 flag 名称与另一份资源）；`Fingerprinting*Noise` 特性名各 1 | 0（作为独立字符串 `lea`） | 这些是 Bromite/ungoogled 遗留的 flag/特性名称；vendor 150 中 `--fingerprint=<seed>` 已经直接接管 ClientRects/Canvas 噪声（§4.2），**不需要也不应再传**这些旧 ungoogled flag（它们不是 adryfish 的 `--disable-spoofing` 语义） |
| `prism-*` / `kPrism*` / `PrismAudio*` / `PIX1` / `AUD1` | **0**（`prism` 的 20 次命中全为 Intersil PRISM 无线网卡和游戏手柄名称） | — | **vendor 是上游 fingerprint-chromium，不含 Prism 任何 native policy / switch / 内核函数** |
| `glPrismReadPixelsRobustANGLE` / `readFromAttachmentForPrism` / `ReadPixelsPrismIfEnabled` | 全部 DLL/EXE **0 命中** | — | Prism 的 ANGLE/D3D11 读回链在 vendor 中完全不存在 |
| `PIX1` / `AUD1` | 全部 DLL/EXE **0 命中** | — | 同源因：Prism 的 ChaCha20 行 nonce 协议不在 vendor 中 |

**关于“能否 leverage Prism 的钩子”结论**：不能。vendor 是 adryfish/fingerprint-chromium 150（BSD-3 开源底座），与 Prism 的 Chromium 155 自定义内核没有任何符号或协议交集。能 leverage 的是 **adryfish 自己的补丁**（见 §4.2、§5.2）。

### 2.4 whorl JS 注入层逐能力盘点（`whorl-inject/templates/`）

| 能力 | 当前 JS 位置（模板/行） | 包装实际做了什么 | 原生缺口 / 风险 |
|---|---|---|---|
| `OfflineAudioContext.startRendering` | `script.js` 1564–1610 附近：包装 `OfflineAudioContext.prototype.startRendering`，在原 Promise `.then` 上对 `buffer.getChannelData(ch)` 的**非零样本**加 `deltaF(EFF,i,ch,9,1e-7)`；全零缓冲不改 | **改输出样本**（±1e-7 量级），保持原 Promise 对象 | 只在 JS 可见的 `AudioBuffer` 之后改；原生 `AudioBuffer`/事件对象仍可被 toString/描述符对比；`AudioWorklet` 路径无注入。vendor `--disable-spoofing=audio` 被重置后可关闭原生路径，但 vendor 的原生微扰只改采样率（§4.2），不覆盖样本逐点 LSB |
| `AnalyserNode` float 频域/时域 | `script.js` 1480–1550：包装 `getFloatFrequencyData` / `getFloatTimeDomainData`，只对有限值加 1e-7 噪声；`getByteFrequencyData` 透传；`AudioBuffer.getChannelData` 透传 | 改数组值 | vendor 原生 analyser 输出实测与 baseline 相同（§4.1），但 150 源码路径未逐行确认；没有 `getByteTimeDomainData` 包装（探针里 0 命中，但原生值仍可读）。需内核 `RealtimeAnalyser` 投影 |
| `MediaDevices.enumerateDevices` | `script.js` 1613–1680：返回 `Promise.resolve([...])` 自制 `{deviceId, kind, label, groupId}` 普通对象；数量/标签从 hash 派生 | 替换方法，普通对象 | **不是原生 `MediaDeviceInfo` 实例**，原型/`instanceof`/`Object.prototype.toString` 可识别；只包 web page realm（sandbox iframe 逃逸）。vendor 原生只有 3 个空标签条目且无 `--fingerprint` 覆盖（§4.1） |
| 本地字体 / `FontFace` / `document.fonts` | `patch_fonts.js` 194–430：`patchFonts` 重写 `FontFaceSet.check` 等；`script.js` 的 Canvas `measureText` 被包装为透传（1163–1176） | 以 canvas 测宽构造可渲染字体集合；`FontFaceSet.check` 自定义；**`new FontFace` 不拦截**（全模板仅 1 处注释/wiki 式提及 `new FontFace`，无方法替换） | `new FontFace('X', url/local)` 走原生字体加载，窗口对象仍可见原型；只改 JS 层 `check` 结果与探测集合，Linux 宿主上 whorl 还伴随 fontconfig XML shield（另层） |
| WebGL `readPixels` | `script.js` 1458–1466：`readPixels` **完全透传**（不改值），只补 `toString` 形态 | 不改像素 | vendor 原生在 `--fingerprint` 下把 RGBA 读回的 RGB LSB 按 seed 改写；但 `--disable-spoofing=canvas,font` 把此链一起关掉。JS 层不改读回，所以 whorl 现在的“不重复改”是对的，但底层已关 → 读回真实 GPU 输出 |
| WebGL vendor/renderer | `script.js` 1398–1455：包装 `getParameter` 对 `UNMASKED_VENDOR_WEBGL`/`UNMASKED_RENDERER_WEBGL` 返回 `CFG.gpuVendor/gpuRenderer`；补 `WEBGL_debug_renderer_info` 扩展对象和 `getSupportedExtensions`；`MAX_*` 不伪造 | 改 `getParameter` 返回值、伪造扩展对象 | 只改 JS 可见参数；vendor 原生有更完整的 GPU 参数表（MAX_* 等）与 seed 选型（§4.1 实测原生 `glInfo` 直接是 NVIDIA 4060 + 所有参数表；whorl 却用 JS 改 renderer 且原生 GPU 表的 `MAX_*` 与之可能不一致，JS 注释已注明） |
| ClientRects | `script.js` 1687–1722：`getBoundingClientRect` / `getClientRects` **纯透传**，只补原型形态 | 不改数值 | vendor 原生 `--fingerprint` 会加 ±0.001 px 偏移（§4.1 实测 `20.999071121` vs baseline `21.000000000`）；whorl 没关 `clientrects` 所以原生已生效；但 JS 包装包裹了原生方法（可被 `Function.prototype.toString`/调用栈测到，虽已做 toString 形态） |
| Canvas `getImageData` | `script.js` 1142–1161：**不再逐像素噪**，`origGetImageData.apply` 原样 | 不读改像素 | 当前 `--disable-spoofing=canvas,font` 关掉了 vendor 原生 Canvas 像素策略，JS 也不加噪，只剩绘制期 `fillText`/`fillRect` 参数扰动（1179–1335）→ **读取层没有按 seed 的确定像素噪声**；与 Prism 的 readback-governed 策略不同 |
| Canvas `toDataURL` / `toBlob` / `OffscreenCanvas.convertToBlob` | `script.js` 1350–1385：全部透传，不改像素 | 不改像素 | 同上，依靠“绘制期输入扰动”；但对页面直接 `putImageData` 后读回、`drawImage` 到无噪画布、WebGL canvas → 2D `drawImage → getImageData` 等路径，读回真实像素且无 seed 参与 |
| `measureText` | `script.js` 1163–1176：透传，不改返回值；`patch_fonts.js` 用原始 desc.value 做探测 | 只补形态 | vendor 原生 `measureText` 在 `--fingerprint` 下有微扰（148 补丁确认，150 未逐行核）；`--disable-spoofing=canvas,font` 下原生被关 → 文本度量只剩字体差异（若字体被 Native 隐藏） |
| Screen.info（Windows headful） | `script.js` 787–925：`patchGetters(Screen.prototype, ...)` + `window.devicePixelRatio/outerWidth/OuterWidth` + `matchMedia` 覆写；`args.rs` headless 用 `--force-device-scale-factor` + Linux `--ozone-override-screen-size` | 改 JS getter / `matchMedia` | **Windows headful 无 `--ozone-override-screen-size`（Linux-only；`args.rs` `host_has_ozone` 分支）；vendor 没有已接线的 screen-width/height 开关**。原生屏幕信息来自 browser 进程 `RenderWidgetHostImpl::GetScreenInfos()`；只在 JS 层改 `screen.*` 时 `window.open`、CSS `@media (device-width)`、`screenX/Y`、popup 位置等仍可能露真实屏。这是 P0 |
| `navigator.hardwareConcurrency` / `deviceMemory` | `script.js` 927–962 也有 JS patchNavigator；同值由 `--fingerprint-hardware-concurrency` / `--fingerprint-memory` 原生注入 | 双保险 | 原生已生效（§4.1）；JS 只是形状兜底 |
| WebGPU | `patch_webgpu.js` 131–223：包装 `navigator.gpu.requestAdapter`，原生返回非 null 用真值、null 时造 adapter | 原生 `requestAdapter` 在宿主机 Windows headless 实测可返回 adapter（`amd/rdna-4`），JS 逻辑是 fallback；不覆盖 `GPUAdapter.info` | 非当前 P0/P1 重点（Prism 也没在 150 vendor 里提供 WebGPU info 原生开关） |
| Speech / Geo / Storage / Touch | `patch_speech.js`、`patch_geo.js`、`patch_storage.js`、`patch_touch.js` | 均为 JS 包装 | 均不在本期 P0/P1 的核心；保留为 P2/P3，native 化收益低（Prism 有但实现复杂） |

> 一句话总结上表：whorl 的“读回不改、只改绘制输入”的设计对 creepjs 的 `pixel data modified` 类检查是合理妥协，但它把差异来源押在 JS 层调用参数上；**sandbox iframe、原生 `toString`、属性描述符、其他 realm、离线 API 对象身份、screen 信息、媒体设备原型** 仍是 JS-only。vendor 原生能力能补的只有 `--fingerprint` 已经做的几项（Canvas/WebGL 读回、字体、GPU 真值表、ClientRects、音频采样率），**离 Prism 的 14 native policies 还差 10+ 项**。

## 3. 目标架构（建议）

数据流两层，按 Prism 的“policy 值 + switch 同名转发”思路，但**不复用 Prism 的私有名与闭源二进制**：

```
whorl-kernel args.rs（Rust）
  └─ 新增：NativePatch 配置组（由 seed + Window 派生，集中一个函数，如 whorl-fpgen::native_patch_values(w)）
       ├─ 只给 browser 进程的 policy 级参数：--whorl-policy-*（不落盘；不走 JS）
       └─ 生成时校验类型/范围/长度，非法值拒绝并保持默认
            │ Chromium browser 启动后读取
            ▼
chrome.dll（patched build）
  ├─ browser 进程：content/browser/...（ScreenInfo、MediaDevicesManager、权限延迟、UA-CH 等）
  ├─ renderer 进程：Blink（Canvas/WebGL/WebAudio/Fonts/ClientRects）
  ├─ GPU 进程（可选）：ANGLE/D3D11 读回（Monolithic 时同 chrome.dll，但逻辑在 gpu 进程）
  └─ 所有子进程：通过 base::CommandLine::AppendSwitchASCII 转发同一组 --whorl-patch-* 开关

whorl-inject（JS）只保留：
  - DOM/事件/Error.stack 清污等纯文档层兜底（要逐步减薄，不新增 JS patch）
  - 不再改任何已被 native 接管的 API返回值
```

关键约束（从 Prism 逆向学到的）：

- **每条 hook 必须有“开关 + 参数校验 + 默认回退”三件套**：无开关走原生值；有开关但值非法也走原生值，且不崩溃。这样内核后才能逐项灰度、回归、回滚。
- **确定性**：同 seed 同输入同输出；不要用 `std::hash<std::string>` 跨编译器/跨构建版本做持久种子（adryfish 148 补丁正用 `std::hash`，它在 MSVC/libc++ 下稳定但未标准化，不能作为长期格式承诺）；whorl 原生层建议显式使用 `base::hash` 固定算法或 seed 的 32-bit 值做索引/派生。
- **值来源优先级**：显式 `--whorl-patch-*` > vendor `--fingerprint` 既有原生语义 > 原生默认。不要在同一能力上同时保留两套算法（whorl JS + native）产生叠加。
- **数据不写成双份**：seed / 派生参数只从 `whorl-kernel` 一处生成；renderer 与 browser 所需值各自从同一命令行派生。

## 4. 现有证据：vendor 实测

### 4.1 只用 vendor 现有开关、不重编译的内核读数

测试环境：仓库根目录，Windows，vendor 150 原版 `chrome.exe`，`--headless=new --no-sandbox --no-first-run --no-default-browser-check --user-data-dir=<临时> --remote-debugging-port=<随机> about:blank`，再用 CDP `Runtime.evaluate` 对探针页求值。探针脚本保存在会话 `.tmp`（见 §10），不是仓库交付物。所有数字为本次机器实测，不外推到其他 GPU。

**基线（无任何 `--fingerprint`）**（`.tmp/ds-baseline.txt`）

| 面 | 读数 |
|---|---|
| GPU | `AMD Radeon RX 9070 XT (0x00007550) Direct3D11`，`Google Inc. (AMD)`，maxTex=16384，maxVP=32767,32767 |
| hardwareConcurrency / deviceMemory | 32 / 16 |
| screen / DPR | screen=512,384, avail=640,480（headless 默认视口异常值）；`--force-device-scale-factor=1.25` → DPR 1.25，outer 1367×770，inner 1350×583；`screenX/Y=10,10` |
| Canvas（200×60 白底黑字 `Hello fingerprint`） | FNV=4134786856，sum=11761875；toDataURL PNG len=3690 |
| Canvas `getBoundingClientRect`（margin 13 padding 7 w100.5 h50.25） | `21.000000000,117.650001526,114.500000000,64.250000000,135.500000000,181.900001526` |
| WebGL `readPixels` | 常量 clear `51,102,153,255`；FBO 渐变读回 FNV=946445765 / FNV2=3497303493，但 **`first8=0,…,0 sum=0`**（本机 headless + 无 swiftshader 标志下渐变读回为 0；不依赖此值做判断） |
| 离线音频 48000Hz | sr=48000，len=48000，FNV=3237994679，sum=0.009910 |
| 离线音频 请求 44100 | sr=44100（可能 44100.0078 等微扰）len=48000，first4 浮点尾部不同 |
| Analyser（`AudioContext`，SR=192000，fft=2048） | tdFinite=2048，tdFNV=3166903749，fdFNV=599162309，bdSum=262144 |
| enumerateDevices（无权限） | 3 条，label 空，deviceId/groupId 空 |
| speechSynthesis.getVoices() | 3 条中文 SAPI 语音：Huihui / Kangkang / Yaoyao，localService=true，Huihui default=true |
| 字体测宽 40px Arial 等 | Arial 529.3359 / Consolas 395.8594 / Segoe UI 540.3125 / Microsoft YaHei 587.5195 / NoSuchFontPrismX 563.7023；`document.fonts.check` 全部 true（包括不存在的字体）|
| storage.estimate | quota=10737418240（10 GiB），usage=0 |
| UA-CH（未加 brand 参数） | platformVersion 19.0.0，brands 只有 Chromium 150（无 Google Chrome brand） |

**原生 `--fingerprint=100001 --disable-spoofing=canvas`**（`.tmp/ds-fp100001-canvasoff.txt`；为避开 §4.4 的 canvas 卡死而关闭 canvas）

| 面 | 读数 | 对比结论 |
|---|---|---|
| `navigator.hardwareConcurrency` / `deviceMemory` | 18 / 32 | seed 派生原生生效（whorl 传显式 `16`/`8` 时见下） |
| `navigator.platform` | `Win32`（两者同） | — |
| `getBoundingClientRect` | `20.999071121,122.449317932,114.500000000,64.250000000,135.499071121,186.699317932` | 相对基线存在约 0.00093 px 的亚像素偏移；**`--disable-spoofing=clientrects` 去掉偏移**（见下） |
| GPU vendor/renderer | `Google Inc. (NVIDIA)` / `ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028E0) Direct3D11 vs_5_0 ps_5_0, D3D11)` | 原生 seed→GPU 表选择生效（本机真实 GPU 是 AMD RX 9070 XT） |
| 同 seed GPU 参数表 | maxTex=16384，maxVP=32767,32767 | 与真卡一致与否未全项核；vendor 有完整表 |
| 离线音频 48000 | sr=48000，FNV=3237994679（与基线相同） | 本 seed/本采样率下微扰质量为 0 或不可见，不是“一定生效” |
| 离线音频 请求 44100 | **sr=44100.0078125**，first4 变化（`0.0626483038…` vs 基线 `0.0626483112…`） | 原生修改的是 `OfflineAudioContext` 构造时的采样率（±0.01 内），**不改 `AudioBuffer` 的逐样本值** |
| 离线音频 请求 44100（seed=100002） | sr=44099.9921875，见 `.tmp/ds-fp100002-canvasoff.txt` | 采样率微扰随 seed 变号，确定性 |
| Analyser getFloat* | tdFNV=3166903749，fdFNV=599162309（与基线相同） | 150 上没观察到分析器原生噪声 |
| `enumerateDevices` / `getVoices` | 同基线，3 条，标签空 / 3 条 SAPI | **无原生媒体设备与语音伪造** |
| `fontWidths` | 与基线相同（NoSuchFontPrismX 563.7023） | 默认 Windows↔Windows 平台下字体基本不隐藏（148 补丁只以 2% 概率隐藏当前平台字体；且 `--disable-spoofing=canvas` 未关 font）；不是 whorl JS 的 48 族方案 |
| `--disable-spoofing=font` 对照 | 同基线；字体隐藏仍未见 | 需注意：**vendor 原生 font 伪造在 `--fingerprint-platform=windows` 同平台时几乎不可见**，不能替代 whorl 的 `patch_fonts.js` |
| `--disable-spoofing=canvas` 下 Canvas | FNV 同基线 | vendor Canvas 像素伪造只在没有关闭 canvas 时生效；与 whorl 默认一致会关掉，需另行确认（§4.4） |
| `--disable-spoofing=canvas,gpu` | renderer 回落真实 `AMD Radeon RX 9070 XT`（`.tmp/ds-fp100001-canvas-gpuoff.txt`） | gpu 分类控制原生 GPU 伪装 |
| `--disable-spoofing=canvas,audio` | 离线音频变回 `sr=44100`（`.tmp/ds-fp100001-canvas-audiooff.txt`） | audio 分类控制原生音频采样率微扰 |
| `--disable-spoofing=canvas,clientrects` | rect=`21.000000000,122.450004578,114.500000000,64.250000000,135.500000000,186.700004578`（x/w 回到整数 `.000000000`；y 偏移来自字体/行布局原生 0.000004578） | clientrects 分类控制原生亚像素偏移 |

**whorl core 实际参数组合的探针**（`.tmp/probe-coreflags-async.txt`；把 `--disable-spoofing=canvas,font` 改成 `--disable-spoofing=canvas` 以免卡死，其他逐项等于 `args_core`）

| 面 | 读数 |
|---|---|
| `navigator.hardwareConcurrency` / `deviceMemory` | 16 / 8（命令行显式值生效） |
| UA / UA-CH | UA 尾部 `Edg/150.0.0.0`；brands 含 `Chromium` 150、`Microsoft Edge` 150；fullVersionList 中 Chromium `150.0.7871.187`、Edge `150.0.0.0`；`platformVersion 15.0.0`；`architecture x86`、`bitness 64` |
| lang / tz | `en-US`、`["en-US","en"]`、`America/New_York`（`--lang`/`--accept-lang`/`--timezone` 原生生效） |
| GPU | vendor `Google Inc. (NVIDIA)` + RTX 4060 Laptop（whorl 自己的 `fpgen::gputable` 是 seed=100001 → 也应为 NVIDIA 4060 Laptop，与原生一致；但 whorl 的 JS `patchWebGL` 又用 `CFG.gpuRenderer` 覆写一次，若两者同值则无差；若 whorl 自己在 JS 里选的卡与 native 不同就会冲突） |
| 离线音频 48000 | sr=48000，FNV=3237994679（与基线相同） |
| 离线音频 44100 | sr=44100.0078125（Native audio 开启时） |
| Analyser | 同基线（Native analyser 未观察到变化） |
| 媒体设备 / 语音 / storage / WebGPU | 同基线，原生没有伪造；全部依赖 whorl JS（或当前没有 native hook） |

**结论**：不重编译 vendor 也能立刻 leverage 的原生面只有：`--fingerprint` + 显式 `--fingerprint-hardware-concurrency` / `--fingerprint-memory` / `--fingerprint-brand*` / `--fingerprint-platform*`（whorl 已用）、seed 驱动的 GPU 表与 ClientRects 偏移与离线音频采样率微扰（whorl 已部分用，但 audio 在默认 `--disable-spoofing=canvas,font` 中未关，所以已生效）；**没有**原生 Analyser、媒体设备、语音、WebGPU、屏幕信息、字体白名单、ClientRect 双系数等。`--disable-spoofing` 的 5 个公开分类里，whorl 当前只显式关了 `canvas,font`，`gpu`/`audio`/`clientrects` 未关（保留了原生兜底）。

### 4.2 上游 adryfish 150 的源码可用性（关键风险）

- `git ls-remote --heads https://github.com/adryfish/fingerprint-chromium`：只有 `144.0.7559.132`、`148.0.7778.215`、`main`。
- `main`（`46163ed44a5f`）与 tag `150.0.7871.186`（`698a1002bd54`）的树都只有 4 个文件（LICENSE / README / README-ZH / qqgroup.png）。**150 的补丁正文尚未随 tag 发布**。
- 可读的只有 `148.0.7778.215` 分支：`patches/extra/fingerprint/` 18 个补丁（000、001、002、003、005、006、007、009、010、011、012、013、014、015、016、018、020、021）。README 声明源码随下一版发布，也就是 150 的补丁正文预计在 151 发布后可获得（不能当作时间承诺）。

**148 补丁给 150 移植的锚点**（文件名、函数名、改动性质；详见 `git show refs/remotes/origin/b148:<path>`）：

| 148 补丁 | Chromium 文件 / 函数（148 路径） | 做了什么 | 对 whorl 150 的直接价值 |
|---|---|---|---|
| `000-add-fingerprint-switches` | `components/ungoogled/ungoogled_switches.cc/.h`；`content/browser/renderer_host/render_process_host_impl.cc` `PropagateBrowserCommandLineToRenderer` | 新增 `kFingerprint*`、`kDisableSpoofing` 并向 renderer 转发 | **数据通道模板**：150 上新增 `whorl-patch-*` switch 按同一位置转发 |
| `002-user-agent-fingerprint` | `components/embedder_support/user_agent_utils.cc`、`client_hints.cc`、`blink/.../navigator*.cc` 等 10 文件 | UA 字符串/UA-CH 平台版本品牌 | whorl 已用；无需重做 |
| `003-audio-fingerprint` | `modules/webaudio/offline_audio_context.cc` `OfflineAudioContext` ctor + 新增 `getSampleRateNoise` | 构造时改采样率 ±0.01；有 `disable-spoofing=audio` gate | 只证明离线音频有原生入口；**不是 Prism 的逐样本 LSB 投影**，必须新增 |
| `005-hardware-concurrency-fingerprint`、`021-device-memory-cap` | `core/frame/navigator_concurrent_hardware.cc`、`navigator_device_memory.cc` | 显式开关与 seed 派生 | whorl 已用，仅说明 150 行为与 148 同源（150 实测 100001→18/32、100002→20/8） |
| `006-font-fingerprint` | `platform/fonts/font_cache.cc` `FontCache::GetFontPlatformData` | 基于平台字体表将伪装平台字体替换成当前平台字体，不匹配时 95% 概率隐藏；与当前平台相同时只随机隐藏 2% | **离 whorl 需要的 48 族白名单很远**；whorl 应在 150 上新增 `--whorl-patch-font-allowlist` 直接控制 `GetFontPlatformData`，而不是依赖 148 的概率隐藏 |
| `011-gpu-info` | `modules/webgl/webgl_fingerprint.cc/.h`（新文件）、`webgl_rendering_context_base.cc`、`webgl2_rendering_context_base.cc`、`components/ungoogled/webgl_config_data.h` 122 KB 参数表 | 按 `seed % configs.size()` 选真实 GPU 参数集；`disable-spoofing=gpu` gate；覆盖 `getParameter` 的所有 WebGL1/2 参数；Linux 无表 | **可直接复用（若 150 源码发布）**；whorl 应该停止 JS 覆盖 `UNMASKED_*`，改由 native 全参数表驱动，或至少不再双重改写 |
| `012-canvas-get-image-data` | `modules/canvas/canvas2d/base_rendering_context_2d.cc` `getImageDataInternal`（`read_pixels_successful` 后）；`platform/graphics/image_data_buffer.cc` `PixelData`；`platform/graphics/static_bitmap_image.cc` `ShuffleSubchannelColorData` | 对非黑非白边缘像素翻转 RGB LSB（`std::hash(seed+"_x"+x+"_y"+y)`，每条边至多 `w*h/128` 个像素）；`disable-spoofing=canvas` gate | **whorl 可 leverage 的现成原型**；但 Prism 的 ChaCha20 行密钥 / 平坦区抑制 / alpha 跳过更强，计划里新增自己的投影而不是依赖 148 的 `std::hash` |
| `013-canvas-toDataURL`、`015-canvas-measure-text` | `core/html/canvas/html_canvas_element.cc` `ToDataURLInternal`；`.../base_rendering_context_2d.cc` `measureText` | 在 `ToDataURLInternal` 创建 `ImageDataBuffer` 前修改副本；`measureText` 给非空文本加噪 | 说明这两个入口可改；但 148 的 `ShuffleSubchannelColorData` 与 `std::hash` 不适合长期作为格式 |
| `014-client-rects` | `core/dom/document.cc`（ctor 中根据 seed 计算 `noise_factor_x/y`，每轴由 `std::hash(seed+"offset_x/y")` 映射 ±0.002）；`core/dom/element.cc` `Element::getClientRects`、`GetBoundingClientRectNoLifecycleUpdate`、新增 `ShouldSkipClientRectsOffset`；`core/dom/range.cc` `getClientRects`、`getBoundingClientRect`；`ui/gfx/geometry/quad_f.cc/.h` | 对所有非绝对定位/无确定 top-left 的元素与 Range 的矩形**Offset**（平移，非缩放）±0.002 px；有 `disable-spoofing=clientrects` gate | **whorl 需要的是 Prism 式双系数缩放**（x/y/w/h 同系数，保持 `right-left==width` 等四条自洽检查）；148 的平移也是自洽的，但 whorl 的 JS 现在是透传，应该先启用原生或新增双系数 |
| `016-webgl-readPixels` | `modules/webgl/webgl_rendering_context_base.cc` `ReadPixelsHelper`（`ContextGL()->ReadPixels(...)` 之后） | 根据 format/type 构造 `SkImageInfo`，调 `StaticBitmapImage::ShuffleSubchannelColorData(data, info, 0, 0)` | **读回链原型**；只覆盖 RGBA/RGB/ALPHA UNSIGNED_BYTE，其他格式直接当 RGBA 有风险；无 PBO/async 特殊处理（Blink 层的 `pixels` 最终都落到这里或异步路径） |
| `018-timezone` | `core/timezone/timezone_controller.cc` `GetCurrentTimezoneId`、`TimeZoneController` ctor、`SetIcuTimeZoneAndNotifyV8` | 用 `timezone` 覆盖默认时区并 `icu::TimeZone::adoptDefault` | whorl 用原生 `--timezone` 已生效，无需重做；参考它的“在 UI 线程改 ICU 全局”方式 |
| `020-webgl-getparameter-timing`、`001-disable-runtime.enable`、`007-shadow-root`、`009-webdriver`、`010-headless` | 对应 v8 inspector、DOM element、navigator、headless | CDP/自动化反检测类，不属于本 R3 的指纹缺口 | 暂不纳入 |

> 148 的补丁只是原型参考；150 的具体函数签名已变化（比如 150 的 `OfflineAudioContext` 用 `startOfflineRendering` + `FireCompletionEvent`；`GetFontPlatformData` 现在直接委托 `FontPlatformDataCache::GetOrCreateFontPlatformData`；`WebGLRenderingContextBase::readPixels` 在 150 的源码仍是实际入口）。任何移植必须对 150 的源码重写，不能直接 `git apply` 148 的 patch。

### 4.3 “不构建 Chromium 能做什么” vs “必须构建”

**不重编译就能做（今天可做，风险低）**

1. 把 `--disable-spoofing=canvas,font` 改成**可控的细分策略**（例如：`canvas` 仍默认关闭以防 §4.4 卡死；`font` 只在确认 headed 不卡死且 whorl 的 JS `patch_fonts.js` 可以退场时关闭）。这一步不涉及新代码，只改 `args.rs` 条件，但必须先复测 §4.4。
2. 用 vendor 原生 GPU 表（`--fingerprint=<seed>` + 不传 `disable-spoofing=gpu`）与 whorl `fpgen::gputable` 对齐：**停用** `patchWebGL` 对 `UNMASKED_*` 的 JS 二次覆盖，或只在原生不可用时兜底。原生最大值/扩展表比 whorl 的 JS 覆盖更完整，但 `patchWebGL` 还补 `WEBGL_debug_renderer_info` 扩展列表，需要以实测为准（vendor 已支持该扩展：`WEBGL_debug_renderer_info=2` 命中，探针拿到 `UNMASKED_*`）。
3. 对 ClientRects：默认可直接使用 vendor 原生 `seed` 偏移（`--disable-spoofing` 不要加 `clientrects`），并**移除/停用** JS 对 `getBoundingClientRect` / `getClientRects` 的无意义包装（它们目前只做形态，等于白送可探测面）。
4. 对 `hardwareConcurrency`/`deviceMemory`/UA/UA-CH/lang/timezone：原生已生效，JS `patchNavigator` 对应分支可逐步停用并回归。
5. 新增一个可重复的 **vendor 行为矩阵脚本**（本文 `scripts/inspect-vendor-fingerprint.mjs` 只做静态 token；动态探针脚本见 §10，可将它整理后入库 `scripts/`，按 `--fingerprint` seed × `--disable-spoofing` 类别自动产出差分报告）。
6. 如果你只需要“少暴露 JS 补丁面”而不是新能力：**缩小 whorl JS 包装的范围**（`getImageData`、`measureText`、`toDataURL`、`readPixels`、`getChannelData`、`getBoundingClientRect/getClientRects`、`Permissions.query`、`AudioBuffer.getChannelData` 的纯透传包装目前都只补 toString，实际增加可探测面；先评估删除后 `whorl detectprobe` 的自评是否仍过）。

**必须重编译 Chromium（native kernel patch）**

- 原生 `AnalyserNode` 时域/频域 float 与 byte 读回的 seed 投影（Prism `RealtimeAnalyser` 对应）。
- 原生 `OfflineAudioContext` 输出样本的 LSB/投影（需要新增，vendor/148 只有采样率微扰）。
- 原生 `MediaDevices.enumerateDevices` 设备拓扑覆盖（标签/设备 ID/组 ID，`MediaDevices::DevicesEnumerated`）。
- 原生字体白名单（`FontCache::GetFontPlatformData`）与 `FontFace`/`FontFaceSet.check` 联动（`FontFaceSet::check` 用到 `FontSelector::IsPlatformFamilyMatchAvailable` → `FontPlatformDataCache`）。
- 原生 `WebGL` readPixels 的确定性 seed 像素策略（150 已有简单原型；若要求严格则新增 Prism 式行密钥/LSB 替换）。
- 原生 `screen.*` / `RenderWidgetHostImpl::GetScreenInfos()` 的 `ScreenInfo` 注入（Windows headful 的 P0）。
- 原生 `ClientRects` 双系数（若接受 vendor 现有平移，可不做）。
- 原生 Canvas `getImageData` / `toDataURL` / `toBlob` / `drawImage→getImageData` 的读回策略（148 是随机 LSB 翻转原型；150 有没有同款需要发布源码确认）。
- 原生权限应答延迟（Prism `kPrismPermissionDelay` / `kPrismDisplayCaptureDelay` 属于 base::Feature 邻域，不是必需但可做）。
- 原生 `SpeechSynthesis`、Geolocation、WebGPU、storage quota 等：优先级 P2/P3，vendor 150 无入口。

### 4.4 实测阻塞项：vendor 150 在无头模式下带 `--fingerprint` 且 canvas spoof 开启会卡死

现象（本机，Windows，headless=new，`--no-sandbox`，vendor 原版）：

| 启动参数 | CDP `Runtime.evaluate('1+1')` 结果 | 耗时 |
|---|---|---:|
| `--fingerprint=100001`（无 disable-spoofing） | 超时（EVAL-TIMEOUT），`--disable-gpu`、`--disable-software-rasterizer` 同样超时 | ~31.4–32.0 s（脚本硬超时） |
| `--fingerprint=100001 --disable-spoofing=font` | 超时 | ~31.3 s |
| `--fingerprint=100001 --disable-spoofing=gpu` | 超时 | ~31.4 s |
| `--fingerprint=100001 --disable-spoofing=audio` | 超时 | ~31.4 s |
| `--fingerprint=100001 --disable-spoofing=clientrects` | 超时 | ~31.4 s |
| `--fingerprint=100001 --disable-spoofing=canvas` | **正常返回** | ~1.4–2.0 s |
| `--fingerprint=100001 --disable-spoofing=font,canvas,gpu,audio,clientrects` | 正常 | ~1.5 s |
| `--fingerprint=100001 --disable-spoofing=font,gpu` | 超时 | ~31.3 s |

解读：只要 `canvas` 不是被禁用，且 `--fingerprint` 存在，无头页面 evaluate 就卡住；**不是 GPU 驱动问题**（关闭 GPU/软件光栅仍卡）。可能根因（均未证实，按优先级）：150 的 Canvas `getImageData`/`toDataURL` 噪声路径在 headless 的某个原生调用里重入/阻塞；或 148 的 `ShuffleSubchannelColorData` 在 150 中演化为高成本遍历。whorl 现在能稳定跑，一部分原因是生产默认 `--disable-spoofing=canvas,font` 恰好绕开了它——**这也意味着 whorl 目前没有承担任何原生 Canvas 读回噪声，所有环境 Canvas 哈希相同（除非 JS 绘制扰动）**。

处置：

1. 立即：不要为了“启用 vendor 原生 Canvas”而直接去掉 `--disable-spoofing=canvas` 做无头生产。先保持该默认，或做 headed 测试。
2. 排查：在有头（`--no-startup-window` 或真实窗口）下复测带 `--fingerprint=100001` 的同探针；并用 `--enable-logging=stderr --v=1` 抓 renderer 卡住位置。若 headed 也卡，属于 vendor 150 的 bug；若只有 headless 卡，whorl 是默认 headless 启动的，仍不能启用。
3. 若要拿 150 源码：在 `base_rendering_context_2d.cc` / `html_canvas_element.cc` / `static_bitmap_image.cc` 的 150 版本定位对应噪声函数；在补丁中重构。获取源码前不应靠二进制 patch 猜。

## 5. 逐能力原生补丁规格

> 以下函数名来自对 `chromium.googlesource.com` tag `150.0.7871.186` 的源码下载（存于会话 `.tmp/src150`，未入库）；以“文件 / 函数”给出，不给行号（版本变动快，行号不稳定）。若上游 150 补丁发布后发现同名函数签名不同，以那一版源码为准。

### 5.0 数据通道（所有 hook 共用）

- **命令行**：在 `args.rs` 的 `args_core` 内新增 `native_patch_args(p, &exp, o) -> Vec<String>`；仅当 `o.native_patch`（新 bool，默认 false 直到验证通过）时追加 `--whorl-patch-<name>=<value>`。名称用 `whorl-` 前缀，避免与 Prism `prism-*` 撞名。值全部 ASCII、URL-safe 或 hex；**不要传 JSON**（命令行长度和转义都不可控）。
- **browser→renderer 转发**：在 `content/browser/renderer_host/render_process_host_impl.cc` 的 `RenderProcessHostImpl::PropagateBrowserCommandLineToRenderer` 的 `switch_names`/`kSwitchNames`（Chromium 150 源码该函数存在，位于文件约 3792 起；以源码为准）加入每个 `--whorl-patch-*`。GPU/utility 进程如果也要用，查该进程的启动 switch 过滤（例如 `content/gpu/gpu_process_host.cc` 的 `kSwitchNames`），逐项加。
- **公共解析模块**：新增 `components/whorl/whorl_patch.{h,cc}`（不依赖 Blink，可供 browser/content/gpu 引用）：
  - `std::optional<std::string> WhorlSwitch(base::StringPiece name);`
  - `bool IsHex(const std::string&, size_t len);`
  - 值校验失败**返回空**并仅在 `--v=1` 时 `VLOG(1)`，不 `CHECK`、不崩渲染进程。这是从 Prism 逆向学到的“非法值回落默认，不抛错”的一致性。
- **每个 hook 必须有总开关**：`--whorl-patch-enable=<comma-list>`，只有列出者生效；未列出走原生默认（即与 vendor 未 patch 行为一致，方便对照实验）。
- **确定性算法**：不要在 whorl 补丁里用 `std::hash<std::string>`；用固定的 FNV-1a/ChaCha20（见各节），同 `seed` 在不同编译/不同机器（同平台）输出一致。

### 5.1 P0-A：Screen Info（Windows headful）— browser 进程

**问题**：`Screen::GetRect` 取 `frame->GetChromeClient().GetScreenInfos(*frame)`；Chrome 的 `RenderWidgetHostImpl::GetScreenInfo()` 在 `view_` 存在时直接 `return view_->GetScreenInfo()`，否则默认屏幕；`GetScreenInfos()` 同理。`content/` 里最终把 `visual_properties.screen_infos` 送到 renderer。whorl 现在只在 `Screen.prototype` + `matchMedia` + `window.devicePixelRatio` 上做 JS getter；Windows headful 的 `--ozone-override-screen-size` 不可用（`args.rs` 只在 Linux host 输出）；`--fingerprint-screen-width/height/device-scale-factor` 未接线（§2.3）。

**Hook 点（推荐）**：

1. `content/browser/renderer_host/render_widget_host_impl.cc` `RenderWidgetHostImpl::GetScreenInfos()`：调用 `view_->GetScreenInfos()` 取得 `display::ScreenInfos infos` 后，若本进程有 `--whorl-patch-screen=` 且合法，改写 `infos.mutable_current()`（或对 `infos.screen_infos` 中 `is_primary` / `display_id == current.display_id` 那条）的 `rect` / `available_rect` / `device_scale_factor`，并确保其他屏幕不与其矛盾（`is_extended=false` 时只留一条？谨慎：不要凭空造显示器列表，只改当前屏可避免 popup/multi-display 路径崩）。
   - 注意 `GetScreenInfo()`（单数）独立返回 `view_->GetScreenInfo()`；`Screen::GetScreenInfo()` 走的是 `GetScreenInfos`，但 `RenderWidgetHostImpl::GetScreenInfo()` 的其他调用方（如 `visual_properties.screen_info` legacy 路径）也需覆盖，否则不同 mojom 消费者读数不一致。**两处都要包**；或在 `view_->GetScreenInfos()` 后统一用一个 helper 改写，两个函数都过 helper。
   - 更底层的 `WebContentsViewDelegate`/`WebContentsView` 也可行，但 `RenderWidgetHostImpl` 是 Prism 已验证的 hook 层（ANALYSIS.md §3.3 / §12.4 的 `prism-screen-info-v1` 消费点就是 `RenderWidgetHostImpl::GetScreenInfos`），优先照它。
2. 若 headful Windows 下 `visual_properties.screen_infos` 仍被 `display::Screen` 的现实值回填或触发 `screen.isExtended`/`window.moveTo` 等副作用：补充在 `content/browser/renderer_host/render_widget_host_view_base.cc` 的 `GetScreenInfo/GetScreenInfos` 做最后拦截，或在 renderer 侧 `third_party/blink/renderer/core/frame/screen.cc` 的 `Screen::GetScreenInfo()` 返回一个进程内 overlay（见下），但 `Screen::GetScreenInfo()` 的返回引用必须指向持久对象，不能返回临时。优先 browser 端。

**值格式（`--whorl-patch-screen=`）**：`W,H,AW,AH,AX,AY,DSF`，例如 `2560,1440,2560,1400,0,0,1.25`（7 段；全整数除 DSF 为十进制，DSF 范围 0.5–4.0，AX/AY 为非负整数，AW≤W，AH≤H，AX+AW≤W 等一致性校验）。原 `ScreenInfo` 的 `rect` 用 DIP 还是物理像素要跟 `device_scale_factor` 的口径一致（参考 Prism 的 `screen-avail` 只缩 DIP；`screen-info` 六字段实测原样不随 `--force-device-scale-factor` 缩放，见 ANALYSIS.md §28.3）。**初版只改 `rect` + `available_rect` + `device_scale_factor`，不动 `orientation_type/is_internal/display_frequency`**。

**验证**：headed Windows 上 `page.evaluate` 读 `screen.width/height/availWidth/availHeight/availLeft/availTop`、`devicePixelRatio`、`matchMedia('(device-width: Wpx)').matches`、`window.open` 的 `screenX/Y`；还要验证 `window.outerWidth/innerWidth` 不受 ScreenInfo 影响（它们是窗口尺寸，应由 `--window-size` 控）。

**风险**：多显示器/高 DPI 缩放、`--force-device-scale-factor` 与自报 DSF 交互（现有 `--force-device-scale-factor` 会同时影响 `screen.width` 与 CSS `device-width`，不要双重重算）；`ScreenInfo` 被缓存到 `VisualProperties`，改一次后可能被后续真实屏幕事件覆盖，纯 override 函数每次计算并返回新值，不要写回 `view_` 的状态；`RenderWidgetHostView` 的输入坐标映射用真实屏幕坐标，如果只改 `screen.*` 不改 `window.screenX`，几何可被检测方用“窗口位置+宽高≤可用区”交叉核。需要同步用 `--window-size/--window-position` 保证几何自洽。

### 5.2 P0-B：Canvas / WebGL 读回（确定性像素投影）

**问题**：whorl 当前读回（`getImageData`、`readPixels`、`toDataURL`、`toBlob`）全是透传，且 `--disable-spoofing=canvas,font` 关掉了 vendor 原生 Canvas/WebGL 策略；剩下的只有绘制期 JS 对 `fillText/fillRect` 参数的扰动，覆盖不了 `putImageData`→读回、原生 `drawImage(WebGL→2D)`、Worker OffscreenCanvas 直接 putImageData 后读回、skia 图像解码再画到 canvas 等。

**Hook 点（Blink，renderer 进程；monolithic 下在 `chrome.dll` 的同一函数）**：

| 路径 | 150 文件/函数 | 建议 |
|---|---|---|
| Canvas 2D 读回 | `third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc` `BaseRenderingContext2D::getImageDataInternal`（在 `snapshot->PaintImageForCurrentFrame().readPixels(...)` 之后；`ImageData* image_data` 的 `GetSkPixmap().writable_addr()` 可写） | **主 hook**：在返回前对 `image_data` 的像素做投影。等价于 Prism 的 `ApplyPrismCanvasReadback`（在 blink_modules `CanvasRenderingContext2D::getImageData()` 路径的 CPU 读回处） |
| Canvas `toDataURL` / `toBlob` | `third_party/blink/renderer/core/html/canvas/html_canvas_element.cc` `HTMLCanvasElement::ToDataURLInternal`（`image_bitmap = Snapshot(...)` 之后、`ImageDataBuffer::Create(image_bitmap)` 之前）；toBlob 的异步编码路径需查 `third_party/blink/renderer/core/html/canvas/canvas_async_blob_creator.cc`（150 存在，需读） | 和 148 patch 013 同位置；对 `ImageDataBuffer`/`PaintImage` 副本做投影，不要改原 canvas 的像素（否则页面后续 getImageData 读回不一致）。若只改 `getImageDataInternal` 与 `ToDataURLInternal`，`toBlob`/`convertToBlob` 会漏，需补 `CanvasAsyncBlobCreator` 使用的 pixel buffer |
| OffscreenCanvas / Worker | `third_party/blink/renderer/core/html/canvas/html_canvas_element.cc` 的 snapshot/`ImageDataBuffer` 路径在 OffscreenCanvas 的 `convertToBlob`/`getImageData` 也会走 `BaseRenderingContext2D::getImageDataInternal`（同一函数覆盖 2D context 的 page/worker/Offscreen）；`toDataURL` 不适用 OffscreenCanvas | 依赖同一个 `getImageDataInternal` + 找到 OffscreenCanvas 的 blob 路径；务必验证 Worker 与跨站 iframe |
| Canvas `measureText` | `.../base_rendering_context_2d.cc` `BaseRenderingContext2D::measureText` 返回的 `TextMetrics` | 可选：若原生字体度量已随字体集合变，可不动；Prism 的 client-rect 策略里不覆盖 measureText；148 的 015 加噪声，但 whorl 的 JS 明确不噪声（creepjs metric noise 检测），**不要加噪声**；如果 whorl 要让 `measureText` 读回与遮罩字体一致，由字体链解决 |
| WebGL 1 `readPixels` / 2 | `third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.cc` `WebGLRenderingContextBase::readPixels` → `ReadPixelsHelper`（`ContextGL()->ReadPixels(...)` 之后）；WebGL2 继承同一 helper；PBO 异步读回走 `gpu` 进程/command buffer，需核 GPU 侧（`gpu/command_buffer/client/gles2_implementation.cc` 的 `ReadPixels`、`gpu/command_buffer/service/gles2_cmd_decoder_passthrough.cc` 的 `ReadPixels` 等；Prism 在 `GLES2DecoderPassthroughImpl::ReadPixelsPrismIfEnabled` 做服务端） | **初版在 Blink 的 `ReadPixelsHelper` 统一后处理**（148 patch 016 位置）覆盖普通 `readPixels`；PBO、`texImage2D(canvas)` 等路径若不经过该 helper 会漏；如果要有 PBO 覆盖，需在 GPU 进程解码器或 `gpu::gles2::GLES2Implementation::ReadPixels` 处再挂（Prism 走的是 D3D11/ANGLE 层，工作量更大） |

**算法（Go 了 Prism 的验证成果，建议采用并保持 whorl 自洽）**：

- Prism 的 Canvas 与 WebGL 位写核（ANALYSIS.md §28.4）：
  - 每行 `r`：nonce 块 = `PIX1`（`0x31584950` LE）+ `uint32(srcY + r)` + 4 字节 0；key = 32 字节 seed；ChaCha20（IETF，20 轮，counter 在 block 内）生成每行密钥流字节 `K[x..]`。
  - 每个像素取 `K` 的一个字节；**门控** `(K & 0x1F) == 0`（约 1/32 像素入选）；**alpha==0 跳过**；**平坦区抑制**：相邻像素仅 LSB 差异且 alpha 相同则跳过；**alpha 永不改**。
  - 写入：通道 `p[ia]`（RGBA 时 R、BGRA 时 B，取决于色彩类型）、`p[1]=G`、`p[ib]`（互补）分别 `(C & 0xFE) | bit5 / bit6 / bit7` from `K`。Prism 实测 RGBA8 key1 key2 的 Δsum 只来自 bit0 翻转（每通道每像素 |Δ|≤1）。
  - Canvas 和 WebGL 共用同一行密钥核，区别在输入像素布局（Canvas 2D 的 ImageData 顶层行 vs GL readPixels 底部行；见 ANALYSIS.md §28.4/§29.1）；whorl 初版允许 Canvas 与 WebGL 使用独立的 seed/域标签，不要求两链输出同值。
  - 确定性：同 seed + 同像素坐标 + 同画布内容 → 同输出（跨进程/重启一致）；不可用随机盐，否则 whitepaper “每环境稳定但环境间不同”的语义丢一半。**若 whorl 的 `canvasRandomSwitch` 需要会话内变化，用显式 `--whorl-patch-canvas-seed=<session nonce>` 而不是内核随机**。
- 参数/格式校验：只改 RGBA8/BGRA8/RGB8 这类 8-bit 通道；RGBA4/RGB565/浮点等读回不做（原值返回）。在 hook 内对 stride/rowBytes、宽高上限（如 w*h ≤ 16M 像素）做保护，超限直接不投影，避免 OOM。输出 buffer 的 offset 处理：Canvas 的 `getImageDataInternal` 会处理 `sx/sy` 子矩形，只对返回的 `image_data` 像素做全图投影即可（子矩形像素属于同一画布的坐标要拿 `image_data` 对应的真实 canvas 坐标，如果只拿子矩形坐标，不同 getImageData 子区投影不一致；建议初版仅对 `(sx,sy)==(0,0)` 且整幅返回的 `image_data` 投影，其他原样；或把 canvas 全坐标传入，确保同一像素被任意子区读取时结果一致）。
- `toDataURL` 路径：对 `image_bitmap` 的副本做投影再编码，**不改原 canvas 的 snapshot**；PNG 编码前像素变了，解码后的图像数据与 `getImageData` 路径若投影函数相同就能一致（若 `image_data` 用 unpremul 与 PNG 的 premul 转换不同，需在相同颜色格式上调用）。

**数据格式（`--whorl-patch-pixel=`）**：`<policy>:<64 hex>`，`policy=0` 关闭、`1=Prism-style ChaCha20 LSB`；示例 `1:000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`。归一到 32 字节 seed 后在功能进程内只读缓存（`base::NoDestructor`），不每像素解析命令行。

**验证**：同 seed 冷启两次 `getImageData` 字节完全相等；不同 seed 不等；alpha 全 255 时保持 255；纯色 (`fillRect` 同色) 不变（平坦区抑制）；alpha=0 像素不变；`putImageData(x,y)+getImageData` 与直接画同图一致；`toDataURL` 解码结果与 `getImageData` 的差的统计符合投影（或只投影一次，不可双改）；Worker/OffscreenCanvas、sandbox iframe、cross-site iframe 同 seed 同值；`WebGL readPixels` 在 FBO RBO、纹理、PBO 路径同值；`gl.getError()==0`；关闭开关时逐字节等于未 patch build（可先与 vendor 现版比对）。

**风险**：颜色空间转换（premul/unpremul、RGBA/BGRA、F16）导致同一像素在不同 API 上不是同一字节布局；`drawImage(glCanvas→2d)` 是 GPU→CPU 的 snapshot 路径，若只有 `getImageDataInternal` 后处理，`drawImage` 结果进入 2D canvas 的像素也可能已在 Skia 内部被预乘/取整；PBO 异步路径绕过 Blink；`toBlob` 是异步编码线程中发生，需要确认它从哪个 buffer 读，不能在已释放的 `DOMArrayBuffer` 上后处理。这些是 P0 研发重点，不是“加一行即可”。

### 5.3 P1-A：WebAudio `AnalyserNode` 原生投影

**问题**：whorl `patchAudio` 只在 JS 里包装 `getFloatFrequencyData` / `getFloatTimeDomainData`（`script.js` 1480–1550），加 ±1e-7；`getByteFrequencyData` 透传；没有 `getByteTimeDomainData` 包装（`script.js` 0 命中）。结果是页面可以在 `AnalyserNode.prototype.getFloatTimeDomainData` 的原始函数调用（`Function.prototype.call` 仍指向原函数）之外，任何绕过 JS wrapper 的方式（Worker、iframe、AudioWorklet、已缓存原生函数）读到真值。

**Hook 点（150 源码）**：

- `third_party/blink/renderer/modules/webaudio/realtime_analyser.cc`：`RealtimeAnalyser::GetFloatFrequencyData`、`GetByteFrequencyData`、`GetFloatTimeDomainData`、`GetByteTimeDomainData`。Prism 的注入点在**这四个函数的输出 buffer（`DOMFloat32Array`/`DOMUint8Array`）上逐元素投影**；频域先 dB 变换再投影；字节版在投影后做 float→byte 量化（Prism 实测 byte 路径有动静但未细化到 150）。
- `third_party/blink/renderer/modules/webaudio/analyser_node.cc` 的四个 `get*Data` 只是委托到 `GetAnalyserHandler().Get*Data(...)`，**不在这里改**（改了以后找不到 `RealtimeAnalyser` 的输入缓冲状态；在 DSP 类里改才能拿到 `fft_size` 与 `domain`）。
- 门控用 `FftSize()` 与调用类型（时域/频域、float/byte）。
- **算法（Prism `PrismAudioAnalysisReadback` 的已验证语义，ANALYSIS.md §4.6 / §28.4）**：
  - `fft_size ∈ [32, 32768]` 且为 2 的幂；`count = fft_size`（时域）或 `fft_size/2`（频域）。
  - nonce：`ANT1`（时域）或 `ANF1`（频域） + `LE32(fft_size)` + 4 字节 0（12 B）；key=32 B seed。
  - 密钥流按 64 元素块生成 ChaCha20；`e = table[index & 63]`；`(e & 0x1F) != 0` → 原值；否则 `float_from_bits((bits & 0xFFFFFFFE) | ((e>>5)&1))`（只改 float LSB）。对 0/denormal/Inf/NaN 原值跳过。Prism 实际只在 float 版看到变动，byte 版是量化后不那么显著。whorl 先实现 float time-domain + float frequency-domain 两个；byte 版可同法对 `float v` 投影后再量化（或原样透传，需验收）。
  - 频域的 `LinearToDecibels` 之后投影的是 dB float 的 LSB，不改变 dB 的数值语义（±极小）。
- `--whorl-patch-analyser=<0|1>:<64hex>`；与 `--whorl-patch-enable` 配套。

**验证**：`OfflineAudioContext + suspend` 冻结后读 `getFloatTimeDomainData`/`getFloatFrequencyData` 的 FNV 随 seed 变；fftSize ∈ {32,256,2048,32768} 四档；同一输入重复读值恒定；FFT peak 位置不变（只在 LSB）；`getByte*` 与 `AnalyserNode` 默认参数（minDecibels=-100,max=-30,smoothing=0.8）保持可解释；`--whorl-patch-enable` 不含 `analyser` 时等 baseline；脚本 Worker/iframe 都生效。**限制**：Prism 自己的实测显示 `getByte` 路径未必可见变化；不要把它当作区分信号。`AudioWorklet` 不走 `RealtimeAnalyser`，即使 native 化此层也不覆盖 AudioWorklet 自己的处理。

### 5.4 P1-B：`OfflineAudioContext` 输出样本原生投影

**问题**：whorl `script.js` 包装 `OfflineAudioContext.prototype.startRendering` 的 Promise，在原 buffer 上改 `getChannelData(ch)` 的非零样本。风险：原生 Promise/方法被替换；页面可绕过 wrapper 拿原 startRendering；`buffer.getChannelData` 的原生函数直接调用仍返回真实数组（但 whorl 已对 `getChannelData` 透传包装，所以取到同一 buffer）；另有 `OfflineAudioCompletionEvent` 的 buffer 与 Promise resolve 同一份，但事件监听早于 Promise `.then` 时看到的是未改样本。vendor 150 没有 Prism 式样本投影，只有采样率微扰（§4.1）。

**Hook 点（150 源码）**：`third_party/blink/renderer/modules/webaudio/offline_audio_context.cc` 的 `OfflineAudioContext::FireCompletionEvent()`：拿到 `AudioBuffer* rendered_buffer = static_cast<OfflineAudioDestinationNode*>(destination())->DestinationBuffer();` 后、`DispatchEvent(*OfflineAudioCompletionEvent::Create(rendered_buffer))` 与 `complete_resolver_->Resolve(rendered_buffer)` 之前，对每个 channel 的 `getChannelData(ch)` 原地投影。这等价于 Prism 在 `offline_audio_context.cc` 的 `rendered_buffer` 上逐声道的处理（ANALYSIS.md §4.5）。

**算法（Prism `OfflineAudioCore` 语义，ANALYSIS.md §4.5 / §28.2）**：

- 头部 12 字节 nonce：`AUD1`（`0x31445541` LE）+ `float_bits(sample_rate)` + `channel`（u32）。Prism 语义是 `block = (byte_size + i) >> 6`，其中 `byte_size` 是 params 的字节偏移（first-party 调用时同一 buffer 内偏移；whorl 若整段从 i=0 开始就是 `block = i>>6`）；key=32 B seed。
- 每 64 个采样一块 ChaCha20 表 `table[64]`；`e = table[i & 63]`；`(e & 0x1F) != 0` → 跳；否则 `nb = (bits & 0xFFFFFFFE) | ((e>>5)&1)` 写回。
- 跳过 0、denormal、Inf、NaN（`((bits & 0x7f800000) - 1) > 0x7f7ffffe` 等判断）；全零缓冲自然保持全零（creepjs `hasFakeAudio` 的 100 个零样本检测）。
- 只改 float32 LSB，保持 `AudioBuffer` 对象身份；样本前后和变化极小，但同 seed 同 buffer 可复现。
- Prism 的 `ApplyPrismOfflineAudio` 是 `span<float>, uint32_t channel, float sample_rate`（ANALYSIS.md §4.5），whorl 用相同参数语义。
- 是否保留 vendor 采样率微扰：如果 `audio` 不列入 `--disable-spoofing`，vendor 会把构造请求的 `sampleRate` 改 ±0.01（实测 `44100.0078125`）；它自身可被检测为“请求 44100 却得 44100.0078”。**whorl 应该把 `audio` 放入 `--disable-spoofing` 并用自己的 `AUD1` 投影**，或在评估后接受 vendor 的行为；不要两层叠加（Prism 的投影用真实 `sample_rate` 作为 nonce，若被改了值，Whorl oracle 要用改后的值，否则和预期不一致）。
- `--whorl-patch-offline-audio=<0|1>:<64hex>`。

**验证**：`OfflineAudioContext.startRendering` 在 page / Worker / iframe 的 FNV 结果随 seed 变；全零（oscillator freq=0）保持全零；同 seed 重跑逐位相同；`oncomplete` 事件与 Promise 拿到的 samples 相等且都已是投影值；`sampleRate` 为整数（若我们 disable 了 vendor 音频采样率微扰）；关闭开关时与 stock vendor 一致。

### 5.5 P1-C：`MediaDevices.enumerateDevices` 原生设备拓扑

**问题**：whorl 用 JS 返回普通对象数组，`instanceof MediaDeviceInfo` 为 false，`Object.prototype.toString.call` 也非原生类；只在安装到的 realm 生效。Prism 在 content（browser-side `DevicesEnumerated` 回调）伪造整个设备集，blink 自然构造 `InputDeviceInfo`/`MediaDeviceInfo` 对象，原型正确。

**Hook 点（150 源码）**：

- `third_party/blink/renderer/modules/mediastream/media_devices.cc` `MediaDevices::DevicesEnumerated(...)`：参数 `const Vector<Vector<WebMediaDeviceInfo>>& enumeration`、`video_input_capabilities`、`audio_input_capabilities`。它先 `LogDevicesEnumerated`，再构造 `InputDeviceInfo`（audio/video input）与 `MediaDeviceInfo`（audio output）。
  - 这是 Prism 的 hook 层（ANALYSIS.md §17.2 的 `--prism-media-devices-v1` 消费点在 content，但 148/Prism 的做法在 `MediaDevices::DevicesEnumerated` 处伪造）。改 `enumeration` 内容或替换 `media_devices` 构造：在函数入口用 whorl 的无序/有序表替换三个 device type 的 `WebMediaDeviceInfo`（`device_id`, `label`, `group_id`），清空 `video_input_capabilities`/`audio_input_capabilities`（或同步构造对应 size 的 caps，否则 `DCHECK_EQ(enumeration[type].size(), caps.size())` 会触发；未授予权限时 caps 可能为空，需仔细）。这不是简单字符串替换，要读 150 源码完整函数。
  - 权限门：`enumerateDevices` 在无权限时 label/deviceId 由 browser 的 `MediaDevicesManager` 置空；whorl 要伪造非空标签/ID 时，是“未授权也报出具体设备标签”的策略；Prism 的 `enumerateDevices` 动态实测需要 `grantPermissions(['videoCapture','audioCapture'])` 才能读回伪造标签（ANALYSIS.md §24.4），说明它的覆盖也受权限路径影响。whorl 必须在有权限/无权限两种情况下分别决定行为（推荐：只替换已授权时的枚举；无权限保持空标签，避免与 Permissions 状态矛盾）。

- 备选 browser-side：`content/browser/renderer_host/media/media_devices_manager.cc` 的 `MediaDevicesManager::EnumerateDevices` / `EnumerateAndRankDevices` / `HandleEnumerateDevicesRequest` 替换设备缓存，是“真设备替代”，但会牵动 `getUserMedia`、权限、设备变更事件，风险更高；只在需要 `getUserMedia` 也映射到假设备时才走它。初版选 Blink 层 `DevicesEnumerated`。

**值格式（`--whorl-patch-media-devices=`）**：初版做可预测的三个数量 + 固定标签池 + 由 seed 派生的十六进制 ID，例如 `<speakers>,<mics>,<cams>,<16 hex seed>`，如 `2,1,1,0123456789abcdef`（Prism 的 wire 形态也是 4 字节左右：speakers/mic/cam/种子）。每个 `deviceId` 用 HMAC-SHA256(seed, "whorl/dev/<kind>/<i>") 前 32 字节转 hex（或 base64url），`groupId` 同类派生；`label` 用固定 Windows 风格池（Prism 的标签池见 ANALYSIS.md §4.10，含 `Realtek(R) Audio`、`Microphone (USB Audio Device)`、`Integrated Camera (04f2:b6d9)`、`Speakers (High Definition Audio Device)` 等）。数量上界（如每种 ≤8）与 ID 长度固定，避免构造超大对象。

**验证**：`enumerateDevices()` 结果每个元素的 `Object.getPrototypeOf(x) === MediaDeviceInfo.prototype`（实际 `InputDeviceInfo.prototype` 用于 input）且 `Object.prototype.toString.call(x) === '[object MediaDeviceInfo]'` / `'[object InputDeviceInfo]'`；`kind` 分布与数量一致；无权限时是否返回空 label 与原生一致；`devicechange` 事件不伪造；`getUserMedia` 不在初版范围（仍会走真设备或拒绝），需文档化；sandbox iframe、Worker（MediaDevices 在 Worker 不可用）正常；`--whorl-patch-enable` 不含 `media-devices` 时原生 3 条空标签。

### 5.6 P2-A：字体白名单 / `FontFace`

**问题**：whorl 的字体控制是“JS `FontFaceSet.check` + canvas 测宽 + fontconfig XML（Linux 宿主；Windows 上走 `font_shield` 吗？）”，`new FontFace` 不被拦截；Windows headful 下 `document.fonts.check`/`measureText` 由渲染器真实的字体查找决定。Prism 在 `FontCache::GetFontPlatformData`（blink_platform）用 `PrismAllowsFontSelection`/`PrismAllowsPlatformLocalFont`/`PrismAllowsCanonicalLocalFamily`（ANALYSIS.md §4.8）做白名单并影响原生字体选择。

**Hook 点（150 源码）**：

- `third_party/blink/renderer/platform/fonts/font_cache.cc` `FontCache::GetFontPlatformData`：150 上先检查 `kSystemUi` 特殊分支，然后 `return font_platform_data_cache_.GetOrCreateFontPlatformData(this, font_description, creation_params, alternate_font_name)`。whorl 可以在此函数内、调用 `GetOrCreateFontPlatformData` 之前判断 `creation_params.CreationType() == kCreateFontByFamily` 且请求 family 不在白名单：
  - 选项 1（Prism 式）：返回一个白名单内允许的替代 family 的 `GetOrCreateFontPlatformData` 结果（例如映射到默认字体）；这会改变 `measureText` 的抗锯齿/字形，从而在 canvas 上可测。
  - 选项 2（拒绝）：返回 `nullptr`（148 的隐藏路径；会让字体回退到下一个 family 或 last-resort，效果可能与选项 1 不同；实测 148 的隐藏会导致 `measureText` 落回 fallback 宽度）。
  - whorl 已有 `fcshield.rs`（fontconfig XML 的 claim/class 分配）与 `patch_fonts.js` 的 48 族白名单；native 层应以 **whorl 的 FNT1 值格式**为准，不要直接搬 Prism 的 32 条目 × 48 B 上限。初版格式可复用 whorl 现有的 `--whorl-patch-fonts=<hex(FNT1...)>` 或将 FNT1 hex 直接作为一个 switch值；内核解析后得到允许的 family 集合，`FontCache::GetFontPlatformData` 用 `WTF::String`/`creation_params.Family().Utf8()` 查白名单。
- `third_party/blink/renderer/core/css/font_face_set.cc` `FontFaceSet::check`：150 的实现中 `font_selector->IsPlatformFamilyMatchAvailable(font->GetFontDescription(), *f)` 决定是否跳过平台字体检查；它最终会经过 `FontCache::GetFontPlatformData`/`FontPlatformDataCache`。如果 native `GetFontPlatformData` 已按白名单隐藏/替代，`check` 的结果会自然与 `measureText` 一致；**不要单独改 `check`**，以免与原生字体选择不一致。`new FontFace` 的本地字体加载（`third_party/blink/renderer/core/css/font_face.cc` `FontFace::InitCSSFontFace` 的 `item.IsLocal()` 路径）需确认它是否走 `FontCache::GetFontPlatformData`；若是，白名单自动生效；若不是（走 `FontFaceCache`/CSS font load），需要在 `FontFace` 的 local 分支前加 gate，阻止不在白名单的本地 family 被加载。
- `core/frame/settings` / `font_family_names` 的默认字体不受影响（白名单外的请求返回 null 时，浏览器回退到默认字体是预期）。

**值格式（`--whorl-patch-fonts=`）**：沿用 `FNT1` 的 hex 字节串：Prism 的 `FNT1` 是 `FNT1|count|len|utf8…`，whorl 已有对应概念；**本期初版**只要 ASCII family 名列表，例如 `hex("FNT1" + 1 + len("Consolas") + "Consolas" ...)`；在 150 内核端先解 hex 再按 whorl 的格式解析（看到的只是 ASCII 子集即可）；格式必须与 whorl `fpgen` 现有 `--fingerprint` 数值分开，避免直接读取不可信长度造成越界。把长度上限（例如总字节 ≤ 8261，与 Prism 上限相当）写进校验。

**验证**：`--whorl-patch-fonts=<FNT1 with Consolas>` × 无开关 对照：`canvas.measureText("Prism fountain…")` 的 Consolas 宽度不变，Arial/Segoe UI/Microsoft YaHei/NoSuchFontPrismX 全塌到 fallback（与 ANALYSIS.md §24.4 的 Prism 动态结果同形）；`document.fonts.check` 与 `measureText` 结果一致；`new FontFace('Arial', 'local("Arial")').load()` 在白名单外应 reject；多语言/emoji fallback 不能被误伤；字体缺失时的回退与原生行为一致。

### 5.7 P2-B：ClientRects（双系数）

**现状**：whorl JS 是纯透传；vendor 原生 `--fingerprint` 已在 `--disable-spoofing=clientrects` 未设置时加偏移（§4.1 实测 `20.999071121` vs 基线 `21.000000000`），说明当前 whorl 已有原生 clientrects 微扰。若要做 Prism 式“双系数线性缩放”（x,y,w,h 都乘系数），150 的 hook 点在 `third_party/blink/renderer/core/dom/element.cc` 的 `Element::getClientRects` 与 `Element::GetBoundingClientRectNoLifecycleUpdate`、`third_party/blink/renderer/core/dom/range.cc` 的 `Range::getClientRects` 和 `getBoundingClientRect`；150 的这些函数最终走 `gfx::QuadF`/`gfx::RectF`，可以在这些返回处统一乘 `sx,sy`（保持 `right-left==width` 等恒等式由 `DOMRect` 构造链保证）。Prism 的做法是 `ProjectPrismClientRect(p, double r[4])`：`r[i] *= coef[i]`，只改对外 API，内部布局/命中测试不动。

- 若接受 vendor 现有 ±0.002 px 平移，**P2 可以只停用 JS 包装，不再新增缩放**；新增双系数仅当 CreepJS 类探针有检测价值时做。记住：148 的 `std::hash(seed+"offset_x")` 是平台相关哈希，若 whorl 要跨构建稳定，应改为固定 FNV/ChaCha seed 派生。
- 双系数会破坏真实布局与 DOMRect 非负性/小数位；Prism 的做法是 `x*=sx, y*=sy, w*=sx, h*=sy` 且对非有限值/溢出做 guard（`ANALYSIS.md §4.7`），不要试图同时缩放 `getClientRects()` 返回的所有 quad 的内部布局坐标。

### 5.8 P2-C：权限应答延迟

Prism 的 `kPrismPermissionDelay` / `kPrismDisplayCaptureDelay` 是 chrome.dll 里的 `base::Feature`，邻域 `PermissionStatus`、`display_media_access_handler.cc`（ANALYSIS.md §4.13/§16.1），具体延迟毫秒数和语义未被静态解出；whorl 没有对应代码。若要实现，属于可选研发项：`content/browser/.../permission_controller` 或 Blink `permissions` 的 resolve 时序加一个 `base::ThreadPool` 延迟；必须保证不影响正常页面功能，且有明确时间参数（如 `--whorl-patch-permission-delay-ms=120`）。**不排在 P0/P1**。

### 5.9 不做 / 保留 JS 的能力（明确边界）

- `navigator.webdriver`：不是指纹 patch，不要 native 化；whorl 生产不带 `--enable-automation`/调试端口（README #32 邻域）。Prism 静态判定它也是原版行为（ANALYSIS.md §17.3）。
- WebRTC：whorl 走网络策略（`--force-webrtc-ip-handling-policy`、host-resolver 阻断、代理桥）+ JS 兜底；需要真实出口 IP 动态；native 化优先级最低。
- Speech / Geolocation / Storage quota / WebGPU：whorl 的 JS 包装保留；若要 native 化，需单独评估（Prism 有，但源码不公开，且 150 vendor 无入口）。
- `Error.stack`、`Function.prototype.toString` 清污：继续 JS/扩展层；native 可另做但不在本计划。

## 6. 构建选项对比

### Option A：fork adryfish/fingerprint-chromium 源码 + 新增 whorl patch（推荐唯一主路线）

**前提**：拿到 150.0.7871.186 的补丁正文（目前 GitHub tag/main 无，148 分支有；README 说明随下一版本发布）。若 151 源码发布时对应树不是 150，需在 Chromium 150.0.7871.186 官方 tag 上重新基底 adryfish 148/151 补丁中与指纹相关部分，或直接用 151 重建 whorl 内核（版本变化需回归 UA/指纹预期）。

**步骤**：

1. 工具链：Windows x64，`depot_tools`、Visual Studio 2022（含 C++ ATL/MFC、Windows 10/11 SDK）、Python 3、Node（Chromium 自带）；Git。磁盘：Chromium 全量 checkout + 工具链 + 两个构建输出（Debug/Release）建议 **≥120 GB 空闲**（官方建议 100 GB 是裸 checkout + 一个构建的乐观值；加 PDB、ccache/sccache 和多次增量建议 150 GB+）。内存 ≥32 GB 推荐。
2. 取源码：
   ```powershell
   git clone https://github.com/adryfish/fingerprint-chromium.git <build-root>\fingerprint-chromium
   cd <build-root>\fingerprint-chromium
   git checkout 148.0.7778.215     # 当前可读的最近源码；待 150 补丁正文发布后切到对应 tag/branch
   # 按 README 指引把 ungoogled-chromium submodule / utils 指向该仓库后执行；
   # 或直接按 adryfish 的 utils 脚本（148 分支 utils/ 目录）拉取 Chromium 并应用 patches/series
   ```
3. 新建 `patches/extra/whorl/000-whorl-patch-switches.patch`（`components/whorl/whorl_patch.*`、switch 注册、`render_process_host_impl.cc` 转发）、`001-whorl-screen-info.patch`、`010-whorl-canvas-readback.patch`、`011-whorl-webgl-readback.patch`、`020-whorl-analyser.patch`、`021-whorl-offline-audio.patch`、`030-whorl-media-devices.patch`、`040-whorl-fonts.patch`、`050-whorl-clientrects.patch`。每个补丁可独立开关；放进 `patches/series` 的顺序由构建系统决定（在 148 中系列是 `patches/series`，fingerprint 补丁按 000→021 排列；whorl 的放最后，避免依赖顺序冲突）。
4. 构建命令（Chromium 标准）：
   ```powershell
   # 在已配置的 depot_tools 环境（gn/ninja/autoninja 可用）中：
   gn gen out\whorl-release --args="is_debug=false is_component_build=false target_cpu=`"x64`" is_official_build=true symbol_level=0 blink_symbol_level=0 enable_nacl=false treat_warnings_as_errors=false proprietary_codecs=true ffmpeg_branding=`"Chrome`""
   autoninja -C out\whorl-release chrome
   ```
   `is_component_build=false` 保持单调（与 vendor 一致，便于替换 `chrome.dll`）；如果加速调试可先用 `is_component_build=true` 但**发布必须是 monolithic**，否则 whorl manifest 的目录名/文件集（16 PE）需重写成几百 DLL，不能直接复制 vendor 的 kernel.json。148 的 `flags.gn` 给了 `chrome_pgo_phase=0`、`clang_use_chrome_plugins=false`、`disable_fieldtrial_testing_config=true`、`enable_widevine=true` 等，150 可参考但按实际调整。
5. 产物签入 whorl：新建 `vendor/whorl-chromium-150.0.7871.186+whorl.1/`（或作为新的 kernel 条目），在 `manifest.rs` 加新版本/来源，保留旧 vendor 作回退；更新 `scripts/build-win.ps1` 复制逻辑（它目前硬编码 `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\`，需参数化目录名）。

**构建时间**：冷配置 + 首次全量 Windows Release 构建在 16 核 / 64 GB 上通常 2–4 小时（Chromium 官方对全量构建的常见估计为 2–6 小时，视机器与是否 `is_official_build`）；增量改 1–2 个 `.cc` 链接 `chrome.dll` 约数分钟到十几分钟。工程师日：首次环境搭建/工具链排错 2–4 天；每个 hook 的编码+移植+测试见 §7；不能把全量构建时间折算为工程师日。

**风险**：adryfish 150 补丁正文未发布（阻塞）；非官方构建的签名/更新链/校验和需 whorl 自行管理；150 的 Blink 签名变化（本文件已给 150 源码函数名，但补丁需在真实 150源码上编译，不是一次性工作）；monolithic 下 `chrome.dll` 约 300 MiB，加 debug PDB 会数倍；必须同步更新 whorl 的 `kernel.json`、SHA-256、`manifest.rs` 的下载条目（若分发给用户）。

### Option B：直接二进制 patch vendor `chrome.dll`（不推荐作为主路线）

- 能做：单个条件跳转反转、IAT hook、少量常量替换（例如把一个开关 `cmp` 恒真），针对固定 SHA 的 `chrome.dll`。没有源码符号/PDB，任何 Chromium 安全更新或 vendor 版本升级都会让偏移全部失效。
- 不能做（本计划的绝大多数需求）：新增 `--whorl-patch-*` 命令行解析与校验、向 renderer 转发新开关（要改 `PropagateBrowserCommandLineToRenderer` 的数据数组长度/字符串搬移）、跨进程/GPU 的读回投影（`getImageDataInternal` 后插入自定义 ChaCha20+Skia 代码需要代码洞/注入壳）、媒体设备伪造（要造 `WebMediaDeviceInfo` 对象与字符串，生命周期复杂）。Prism 的 14 policies 的体量在二进制层不可维护。
- 若只想要一个极小的“应急补丁”（例如把 vendor 的 `disable-spoofing` 默认行为翻转），可做，但需要独立工具与签名/哈希校验；**不要把它写进 whorl 交付物**，因为 whorl 的 kernel 完整性校验（`whorl-kernel/src/download.rs` 的 `verify_file`/`integrity_of`）会拒绝或污染 vendor 校验。

### Option C：切换到 Prism 的内核（不推荐）

- 许可/再分发：Prism Community 只公开 `scripts/*.ps1`/`package.json`/THIRD_PARTY_NOTICES，内核（`runtime/kernels/prism-155…`）无源码、无再分发许可声明；Prism 是商用指纹浏览器的社区包，直接把其 `chrome.dll` 等打包进 whorl（BSD-3 项目）存在许可风险。
- 兼容：Prism 是 component build 的 155，有 547 个 DLL、约 1.7 GB；whorl 期望的目录结构/参数（`--fingerprint`、`--fingerprint-platform`、`--disable-spoofing` 等 adryfish 开关）与 Prism 的 `--prism-*` 完全不同；切换要重写 `manifest.rs`、`args.rs`、`verify.rs`、`whorl-fpgen` 的期望模型，且需要管理端派生 seed/策略值（Prism 的激活与 Node 管理端不在 whorl 内）。
- 功能优势：Prism 有成熟的 14 policies（Canvas/音频/字体/时区/UA-CH/屏幕/ClientRects 等），但 0.2.14 包的 `runtime/prism-webauthn`/`aigo-background` 缺失，且部分能力（disk-bytes、GPU 读回）存在已知未动态证实项（ANALYSIS.md §24–§29）。只能把 Prism 当“技术参考实现”（如本文件所引用的 hook 位置与算法语义），不能当 whorl 的运行依赖。

### 选项对比表

| 维度 | A：fork adryfish + whorl patches | B：二进制 patch vendor | C：用 Prism 内核 |
|---|---|---|---|
| 实现全部 P0/P1 | 是 | 否（仅极小补丁） | 是（但只能当黑盒） |
| 源码可控 / 可维护 | 是（补丁化） | 否 | 否 |
| 许可 | BSD-3 底座（可再分发需保留 notices） | 污染 vendor 校验；许可同 adryfish | 内核无再分发许可，风险高 |
| 初始成本 | 高（工具链 + 全量构建 + 源码获取） | 低（单个 patch）/高风险 | 中（集成）+高（许可） |
| 长期成本 | 低-中（每次 Chromium/adryfish 升级 rebase） | 极高（每次 vendor 更新偏移重找） | 高（黑盒无修复能力） |
| 依赖阻塞 | adryfish 150 源码未发布 | vendor SHA 固定 | 需 Prism 包与激活 |

## 7. 工作量、前置条件、里程碑

以下工程师日（E-days）为**估算**（单名熟悉 Chromium 构建与 Blink 的工程师；不含等待 adryfish 发布源码的时间）。不含全量首次构建的机器墙钟时间。

| 优先级 | 工作包 | 估算（E-days） | 前置条件 | 交付判据 |
|---|---|---:|---|---|
| P-1 | 构建环境：depot_tools、VS 工具链、Chromium 150 源码（或 148 先跑通）、首次 monolithic 构建 | 3–5 | 150–200 GB 磁盘；网络拉源码/工具链 | 能构建出原版 150.0.7871.186 可启动内核；`chrome.dll` SHA 记录；whorl 能以其启动 |
| P-1 | adryfish 150 补丁正文获取/移植到 150 官方 tag | 2–5（若需人工移植 148） | 500 MB 源码、对 148 patch 熟悉 | 148 指纹补丁在 150 编译通过并产出 vendor 等价行为（至少 GPU/ClientRects/离线采样率） |
| P0-0 | 细化数据通道 + 安全校验模块 + canvas 卡死定位 | 2–3 | 构建通 | 新增 `--whorl-patch-*` 全链路（browser→renderer）可经 `chrome://version`/探针读回；无 `--whorl-patch-enable` 时与基线逐位一致；定位 §4.4 卡死根因 |
| P0-1 | Canvas 读回投影（getImageData + toDataURL，含 OffscreenCanvas/Worker） | 4–6 | P0-0；Prism 算法对照可用 | §5.2 验证清单全过；平坦/alpha/透明/Worker/跨 iframe 一致；同 seed 重启确定 |
| P0-2 | WebGL readPixels 投影（Blink helper；PBO/GPU 路径评估） | 3–5 | P0-0 | §5.2 验证：FBO/RBO、纹理、PBO（如覆盖）、WebGL1/2、`gl.getError()==0`；不破坏 `toDataURL(glCanvas)` 等 |
| P0-3 | ScreenInfo 原生注入（Windows headful） | 3–4 | P0-0；Windows 有头测试机 | §5.1 验证：6 字段 + matchMedia + outer/inner 不变；多显示器/DSF 组合；`--whorl-patch-enable` 关时回到真实屏 |
| P1-1 | AnalyserNode 四读 API native 投影 | 3–4 | P0-0；150 build | §5.3 验证；fftSize 四档；FK/字节路径（若做）不回归 FFT peak；性能在 Prism 的 `on` 相对 `off` 的中位延迟容差内（参考 Prism 1.25× / 0.005–0.75 ms，自行量） |
| P1-2 | OfflineAudioContext FireCompletionEvent 投影 | 2–3 | P0-0 | §5.4 验证；全零保持；事件与 Promise 一致；`--disable-spoofing=audio` 关系确定 |
| P1-3 | MediaDevices.enumerateDevices 原生拓扑 | 3–5 | P0-0；读透 150 `DevicesEnumerated` 权限分支 | §5.5 验证：原型/toString/数量/标签/无权限对照；`getUserMedia` 不回归 |
| P2-1 | 字体白名单（FontCache::GetFontPlatformData + FontFace local gate） | 4–6 | P1 完成或可并行 | §5.6 验证；全语言 fallback 不回归；`document.fonts.check` 与 `measureText` 一致 |
| P2-2 | ClientRects 双系数（若 vendor 原生偏移不够） | 2–3 | P0-0 | §5.7 验证：4 条恒等式成立；x/y 不同系数下 Range/Element 同源；`offsetWidth` 等内部布局值不变 |
| P2-3 | 权限应答延迟 | 2–3 | P1 完成 | 定义延迟 ms 参数；`navigator.permissions.query` 的时序在 `on` 与 `off` 可测；不影响正常交互 |
| P3 | 扩展面：Speech/Geo/Storage/WebGPU 原生化评估 | 3–6 | 以上完成 | 每项先写“是否值得”的测量结论；不默认投入 |
| CI/回归基础设施 | 见 §8 | 2–3 | 随每阶段 | 每个 PR 自动跑 golden/detectprobe/native-matrix；无人工复核不合并 |

合计（不含 P3 与等待源码）：约 **31–52 E-days**（仅 P-1 到 P1-3 + P2 全部约 31–48；加构建/移植波动按高值计）。**不包含** adryfish 150 源码不可得时重造 148 指纹补丁的人工天数；若需要从 148 手工移植全部到 150，另加约 8–15 E-days。

## 8. CI 回归计划

### 8.1 必须跑的层次

1. **纯 Rust 单元 / golden（不启动内核）**
   - `cargo test --manifest-path app/core-rs/Cargo.toml -p whorl-kernel`：`args_core` golden 会被新 `--whorl-patch-*` 开关影响；**新增**的开关仅在 `native_patch` 显式开启时输出，现有 fixture（`testdata/kernel/args-*.json`）默认路径逐字节不变；对 `native_patch=true` 新增单独 fixture（每个 seed/平台/headless 组合至少 1 个），并断言每条开关值格式与范围。
   - `cargo test -p whorl-fpgen`：新 `native_patch_values(w)` 的派生值确定性/范围；与 vendor `gputable` 一致性（如果继续使用）。
   - `whorl-launcher` golden plan（`testdata/launcher/plan/*.json`）：`/args` 与真实启动参数一致性（`launchargs.rs` 文件头声明“唯一构造入口”），新增字段两路同源。
2. **内核存在性校验**：`scripts/inspect-vendor-fingerprint.mjs <kernel-dir> --json` 每夜跑，记录 `chrome.dll` SHA-256、16 PE 大小、关键 token 出现情况；**若 SHA 变了而 whorl 没打算换内核，立刻红灯**（防 vendor 升级静默漂移）。同时跑 `whorl-kernel/src/download.rs` 的 SHA 校验单测。
3. **动态 native 回归（真内核，临时 profile）**
   - 矩阵脚本（建议新增 `scripts/` 下 Node ESM 或 PowerShell）：对每个 `--fingerprint` seed（≥3 个：100001、100002、0/absent） × `--disable-spoofing` 集合（无、canvas、canvas,font、全量）× headless/headful × DSF∈{1,1.25,1.5} 启动临时内核，CDP 读回 §4.1 列表的每个面；比较：
     - 同 seed 冷启两次完全相等；
     - 不同 seed 在原生支持的面不同（GPU renderer、hwc、mem、rect、offline SR 微扰）；
     - `--whorl-patch-enable` 关时与未 patch 构建相同；开时每个 hook 按 §5 验证。
   - 现有 `whorl detectprobe`（`app/core-rs/crates/whorl-detectprobe`，外站套件）与 `whorl verify`（`whorl-launcher/src/verify.rs` 14 项硬指标 + 字体/屏幕/WebGL 行）在每阶段重跑；**JS 退场前先跑**，记录基线分数（README §6.6 第三方检测红项）；退场后看分数不下降。
   - 冷启动/崩溃稳定性：至少 20 次启停 × 两种模式；跟踪 `chrome_debug.log`/stderr `FATAL`/sandbox 错误；headless 卡死回归用 30 s 超时断言（§4.4）。
4. **BSides：第三方检测站**（可选，手动/夜间，依赖外网）：
   - `whorl detectprobe`（内置）为门禁；`browserleaks.com/canvas`、`pixelscan.net/fingerprint-check`、`creepjs` 作“参考分”，记录 JSON 存档，不在 CI 当硬门（外站不稳定/可能被墙）；README #33–#34 已有红项历史。
5. **每个补丁开关的关/开差分**：
   - `on` 与 `off` 两次启动，对比 §5 的读数集；`off` 必须等于 #3 的未 patch 基线（防“补丁已生效但开关关不掉”）。
   - 每个 hook 的性能：参考 Prism 的局部成本守卫（ANALYSIS.md §20.5：读回类 `onMedian ≤ offMedian×1.2 + allowance`），至少记录 Canvas getImageData 100 次、readPixels 100 次、Analyser 1000 次的中位数；超过 2× 视为回归。
6. **构建 PR 门禁**：`cargo fmt --check`、`cargo clippy`、`whorl-inject` golden 测试（JS 模板若删透传包装，会改 golden 期望，需 PR 说明）；不允许提交带 `--whorl-patch-*` 默认启用的代码直到 P0 全部验证通过。

### 8.2 测试环境注意

- 本机仓库的 vendor 150 实测中 `--fingerprint=100001`（无 `disable-spoofing`）在 headless 会卡死（§4.4）；CI 的 vendor 参考任务先带 `--disable-spoofing=canvas` 防止卡住，待根因定位再改。
- Windows headful 必须有真实桌面会话（Electron 桌面壳下）；GitHub Actions 的 Windows runner 可启 headed 但无真实物理屏；ScreenInfo 测试建议用有头 + `--window-size` 与 CDP，不要依赖 GitHub runner 的 1024×768 默认桌面。
- 临时 `--user-data-dir` 必须每次独立（同一目录连续启停有单实例/锁竞争，参考 ANALYSIS.md §28.3 的 ws error 间歇失败）；隔离测试结束清理临时 profile。
- 静态 token 扫描器 `scripts/inspect-vendor-fingerprint.mjs` 已含 `selftest`；它只做字符串存在性，不能替代动态；不要把它输出的 `prism` 命中（USB 无线网卡）误判为内核能力。

## 9. 无构建情况下的即时建议（按优先级）

1. **先不改内核**：
   - 保留 vendor 150 原版（不二进制改）。
   - 先跑 `scripts/inspect-vendor-fingerprint.mjs vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64 --json` 存档；把 §4.1 的读数与 whorl 的 `verify` 输出对一遍（native GPU/renderer/hwc/mem/rect/audio 是否与 whorl JS 的期望一致）。
   - 把 `whorl-kernel/src/args.rs` 的 `--disable-spoofing=canvas,font` 改为可配置枚举（`canvas`、`font`、两者）并**默认仍保留现状**；等 §4.4 的 headless 卡死解决再打开 canvas。
   - 评估**停用重复 JS 包装**：`script.js` 的 `getImageData`/`measureText`/`toDataURL`/`toBlob`/`convertToBlob`/`readPixels`/`getChannelData`/`getBoundingClientRect`/`getClientRects`/`Permissions.query` 都是纯透传或只补 toString，先移除它们看 `whorl detectprobe` 与第三方基线是否变差；同理 `patchWebGL` 的 `getParameter` 若与 vendor 原生 GPU 表重复，优先原生。
2. **再评估“不构建但能落地”的 2 项**：`--disable-spoofing=canvas` 单独控制（如果确认 headed 不卡）；`--disable-spoofing=audio` 由 whorl 自己决定是否关闭 vendor 采样率微扰（避免与 whorl JS 的样本噪声叠加/矛盾）。
3. **启动源码获取**：向 adryfish 发布的下一版本（151）跟踪 `150/151` 分支的 `patches/extra/fingerprint` 是否出现；把 148 的 18 个补丁作为“行为参考 + 移植起点”，不要直接应用到 150。
4. **同时准备构建机**：在等源码期间完成 depot_tools/VS/SDK 安装与 Chromium 150.0.7871.186 官方 tag 的干净构建（不含 adryfish 补丁）成功，验证机器/磁盘/时间；这是 Option A 的前置，不浪费。

## 10. 附：可复现命令与证据位置

### 10.1 已入库工具

`scripts/inspect-vendor-fingerprint.mjs`（本次新增；零依赖 Node ESM；没有修改 whorl 源码）：

```powershell
node scripts\inspect-vendor-fingerprint.mjs --selftest
node scripts\inspect-vendor-fingerprint.mjs 'vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64'
node scripts\inspect-vendor-fingerprint.mjs 'vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64' --json | Set-Content .tmp\vendor-inventory.json
```

本次输出摘要：`PE files: 16`、`bytes: 384607472 (366.79 MiB)`；`chrome.dll` 含 `fingerprint`（4 次，含子串）、`fingerprint-brand`、`fingerprint-brand-version`、`fingerprint-platform`、`fingerprint-platform-version`、`fingerprint-hardware-concurrency`、`fingerprint-memory`、`fingerprint-screen-width/height`、`fingerprint-device-scale-factor`、`fingerprint-location`、`fingerprint-device`、`disable-spoofing`、三个 `Fingerprinting*Noise` 特性名；**没有** `prism-*`、`fingerprint-gpu-*`、`fingerprint-timezone`、`fingerprint-noise`、`fingerprint-storage-*`、`fingerprint-taskbar-height` 等。

### 10.2 本次使用的静态分析脚本（本地外部工具，不在仓库）

```powershell
$a='<external-pe-analysis-dir>'
$dll='vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\chrome.dll'
node "$a\pe.mjs" info $dll
node "$a\pe.mjs" strings $dll --min=4 --grep='fingerprint' --limit=100000
node "$a\pe.mjs" policy-xrefs $dll --kw=disable-spoofing --limit=20
node "$a\pe.mjs" policy-xrefs $dll --kw=fingerprint-hardware-concurrency --limit=4
node "$a\pe.mjs" policy-xrefs $dll --kw=fingerprint-location --limit=4
node "$a\pe.mjs" strings $dll --min=4 --grep='prism' --limit=100
```

关键原样结果：`pe.mjs info` → `size 315028992 bytes (300.44 MiB)`、`machine 0x8664`、`entryPoint RVA 0x10592db0`、15 节；`policy-xrefs --kw=disable-spoofing` → `1 strings, 13 code refs`（所有 ref 在 `.text` 的 `lea` 指令中）；`fingerprint-location` / `fingerprint-device` / `fingerprint-screen-width/height` / `fingerprint-device-scale-factor` → 各 `refs 0`；`prism` 命中的 20 条全部是 `Intersil PRISM` 无线网卡、`Prism 2.x 802.11b Adapter`、`Afterglow Prismatic Wired Controller for Xbox One` 等。

### 10.3 本次动态探针（临时文件，供复核；未入库）

探针原理：以 vendor 原版 `chrome.exe` 起临时 profile、`--headless=new`、`--remote-debugging-port=<random>`，用最少 CDP 客户端 `Page.navigate` 到本地 `file://` 探针页，`Runtime.evaluate` 读屏幕/Canvas/WebGL/WebAudio/MediaDevices/Speech/字体/Storage/WebGPU。会话中文件在 `.tmp/probe-cdp.mjs`、`.tmp/probe-sync.js`、`.tmp/probe-expr.js`、`.tmp/ds-*.txt`、`.tmp/probe-native-disabled.txt`、`.tmp/probe-baseline-cdp.txt`、`.tmp/probe-coreflags-async.txt`、`.tmp/probe-native-fponly*.txt`（后者多为 EVAL-TIMEOUT，对应 §4.4）。这些不是 whorl 交付物，不应提交；若要固化，整理成一个带超时/清理的 `scripts/` 工具，并补 `--selftest`。

### 10.4 本次上游源码核查（会话 `.tmp`，下载自 chromium.googlesource.com tag `150.0.7871.186`）

- 已下载并确认存在的文件（相对 Chromium 根）例如：
  - `third_party/blink/renderer/modules/webaudio/offline_audio_context.cc`（`OfflineAudioContext::FireCompletionEvent` 中 `rendered_buffer = static_cast<OfflineAudioDestinationNode*>(destination())->DestinationBuffer();` 后 `DispatchEvent(OfflineAudioCompletionEvent::Create(rendered_buffer))` 与 `complete_resolver_->Resolve(rendered_buffer)`）
  - `third_party/blink/renderer/modules/webaudio/realtime_analyser.cc`（`RealtimeAnalyser::GetFloatFrequencyData` / `GetByteFrequencyData` / `GetFloatTimeDomainData` / `GetByteTimeDomainData`）
  - `third_party/blink/renderer/modules/webaudio/analyser_node.cc`（`AnalyserNode::getFloatTimeDomainData` 等只委托 `GetAnalyserHandler()`）
  - `third_party/blink/renderer/modules/mediastream/media_devices.cc`（`MediaDevices::enumerateDevices` 发起 mojo `dispatcher_host_.EnumerateDevices(...)`；`MediaDevices::DevicesEnumerated` 构造 `InputDeviceInfo`/`MediaDeviceInfo`）
  - `content/browser/renderer_host/render_widget_host_impl.cc`（`RenderWidgetHostImpl::GetScreenInfo()` / `GetScreenInfos()`）
  - `third_party/blink/renderer/core/frame/screen.cc`（`Screen::GetRect` / `Screen::GetScreenInfo`）
  - `third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc`（`BaseRenderingContext2D::getImageDataInternal` 的 `read_pixels_successful` 与 `measureText`）
  - `third_party/blink/renderer/platform/graphics/image_data_buffer.cc`（`ImageDataBuffer::PixelData`）、`static_bitmap_image.cc`
  - `third_party/blink/renderer/core/html/canvas/html_canvas_element.cc`（`HTMLCanvasElement::ToDataURLInternal`）
  - `third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.cc`（`WebGLRenderingContextBase::readPixels` / `ReadPixelsHelper`；`getParameter` 中 `WEBGL_debug_renderer_info` 的 `kUnmaskedRendererWebgl` / `kUnmaskedVendorWebgl` 分支）
  - `third_party/blink/renderer/platform/fonts/font_cache.cc`（`FontCache::GetFontPlatformData` 返回 `font_platform_data_cache_.GetOrCreateFontPlatformData(...)`）
  - `third_party/blink/renderer/core/css/font_face_set.cc`（`FontFaceSet::check` 使用 `font_selector->IsPlatformFamilyMatchAvailable(...)`）
  - `third_party/blink/renderer/core/dom/element.cc` / `range.cc` / `document.cc` / `document.h`（150 的 `Element::getClientRects` / `GetBoundingClientRectNoLifecycleUpdate`、`Range::getClientRects`；**注意 150 源码中未查到 `NoiseFactor` / `ClientRects` 相关字段** → 说明 adryfish 150 的 ClientRects 补丁是在 150 源码上新增/修改的私有补丁，不是 Chromium 原生；`FingerprintingClientRectsNoise` 等 Chromium 原生特性名虽在 150 源码/二进制中有遗留，但 150 的 DOM 代码已不再以 `RuntimeEnabledFeatures::Fingerprint*` 调用；whorl 不能假设原生有待开启的 Blink feature）
  - `content/browser/renderer_host/render_process_host_impl.cc`（`RenderProcessHostImpl::PropagateBrowserCommandLineToRenderer`）
  - `ui/display/screen_info.cc/.h`
  - `third_party/blink/renderer/core/css/font_face.cc`
  - `third_party/blink/renderer/platform/fonts/win/font_cache_skia_win.cc`
  - `third_party/blink/renderer/modules/webaudio/audio_buffer.cc/.h`
  - `third_party/blink/renderer/core/html/canvas/canvas_async_blob_creator.cc`
  - `third_party/blink/renderer/core/frame/navigator_concurrent_hardware.cc`、`navigator_device_memory.cc`
  - `third_party/blink/renderer/modules/permissions/permission_status_listener.cc`
  - `third_party/blink/renderer/core/timezone/timezone_controller.cc`

### 10.5 上游 adryfish 148 补丁的可复现取法（本次已克隆到 `.tmp/fc150`，未入库）

```powershell
$env:GIT_TERMINAL_PROMPT='0'
git clone --depth 1 --single-branch --branch 148.0.7778.215 --filter=blob:none --no-checkout https://github.com/adryfish/fingerprint-chromium .tmp\fc150
git -C .tmp\fc150 fetch --depth 1 --filter=blob:none origin main:refs/remotes/origin/main
git -C .tmp\fc150 ls-tree -r --name-only refs/tags/150.0.7871.186   # 仅 4 个文件：LICENSE/README/README-ZH/qqgroup.png
git -C .tmp\fc150 ls-tree -r --name-only refs/remotes/origin/b148 | Select-String 'patches/extra/fingerprint/'
```

注意：克隆 tag `150.0.7871.186` 时浅克隆的默认 fetch refspec 只取 tag；`origin/main` 需要显式 `fetch ... main:refs/remotes/origin/main`；`main` 与 tag 150 树都只有 4 个文件，不是源码缺失的误判（`ls-tree` 计数 = 4）。

## 11. 建议的决策点

- **马上（无内核改动）**：按 §9 保存 vendor 证据；把 `--disable-spoofing` 默认值做成可配；在停用纯透传 JS 包装前先跑 `whorl detectprobe`/`verify` 记录分数。确认 tied-to-default 的 `kernel_canvas_noise` 字段是否应该改名（它现在语义是“是否保留 vendor 原生 canvas 噪声”，不是开关 canvas 噪声）。
- **先获得/确认源码**：跟踪 adryfish 151 发布的 `150.0.7871.186` 补丁正文；若 150.0.7871.186 的源码始终不发布，评估以 151 重建 whorl 内核的版本迁移成本（UA 预期、gputable 表变化、`--fingerprint` 行为变化）。
- **P0 立项**：先做数据通道 + screen-info + canvas 卡死定位（P0-0/P0-3）以及 Canvas/WebGL 读回（P0-1/P0-2）；R3 的核心“sandbox iframe 里全部逃逸”是任何顶层 JS wrapper 都挡不住的，只有把屏幕与读回挪进内核后才算修根因；其余 P1/P2 是可增量交付的。
- **验收口径**：R3 关闭条件不是“补丁编译通过”，而是 §8.3 全过 + `whorl detectprobe` 分数不低于基线 + 在 `<iframe sandbox="allow-same-origin">` 和 Worker 里同 seed 读回与顶层一致。

