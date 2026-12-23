# SIGNOFF · 签发前最后确认（8 条精简版）

> 注：本文档写于改名之前（旧名 whorl）；现行命令为 `whorl`，环境变量为 `WHORL_*`。

- 校验员：独立子代理 `signoff`（不读前五轮结论，全部实测重跑）
- 时间：2026-12-05 06:52 → 07:02（Asia/Shanghai）
- 环境：Linux x64 / root / 无 DISPLAY / headless `--new` + `--no-sandbox` / 全部重活 `nice -n 15`
- 数据隔离：`data-signoff/`（本轮独立 home），未复用任何历史 `data-*`
- 代码：**零改动**（`go build ./...` 只写缓存；源树无 `.go` 落盘）
- 探针：本轮自建独立 CDP 客户端 `cdptool`（gorilla/websocket，不 import 被测包、不调项目 `verify` 逻辑）与「死 ws」夹具内核 `cdpdead`，源码留存于 `logs/signoff/tools/src/`
- 原始证据：`logs/signoff/`（`newpage8.json` / `fallback-screen.json` / `args-*.json` / `cmdline-win1.txt` / `open-dead2.json` / `verify-*.clean.json` / `serve*.log` / `startweb.log`）
- 注：文中出现的 `data-signoff/profiles/…` 等路径是校验当时的**历史路径**，按清理要求该目录已删除；对应证据已固化在 `logs/signoff/`。

---

## 一、8 条结果

| # | 校验项 | 结论 | 实测证据 |
|---|---|---|---|
| 1 | **构建一致性** | **PASS** | `go build ./...` exit 0 无输出；`go vet ./...` exit 0 无告警；`gofmt -l .` 空（70 个 `.go`）；`go test ./... -count=1` exit 0，**9 包 ok + 1 包 no test files（cmd/whorl）= 0 FAIL**（launcher 33.19s）；`find . -name '*.go' -newer bin/whorl` 空；最新 `.go`=06:47:25.687，`bin/whorl`=06:48:12.220（晚 46.5s） |
| 2 | **CDP 失败拒绝启动** | **PASS** | `cdpdead` 夹具（真 chrome + `/json/version` 的 ws 指向 `127.0.0.1:1` + 剥掉 `--load-extension`）→ `POST /open` **HTTP 500**，`error.code=injection_unavailable`；`GET /windows/{id}` → `status=idle`、`running=false`；`runtime.json` = `{"sessions":{}}`；按 `/proc/*/exe` 精确匹配真 chrome 残留 **0**。两次独立复跑（53901 / 53902）结果一致 |
| 3 | **newPage 8/8** | **PASS** | 自建 CDP 客户端在 `Open()` 后连浏览器级 ws，连做 8 次 `Target.createTarget(about:blank)` + `attachToTarget` + **立即** `Runtime.evaluate`（不 sleep、不重试）→ **8/8 首读命中**，单次读取 7.24–9.48ms，标记名 `_nxddafbe747c86` |
| 4 | **兜底模式** | **PASS** | 把 `<profile>/whorl-inject-ext` 顶成**普通文件** → 日志 `生成注入扩展失败（降级为仅 CDP 注入）: … not a directory`；open 成功且 `injectionMode: "fallback"`；外部 createTarget 开 `http://127.0.0.1:8899/` 后读回 `screen 1920×1080`（**不是** 800×600）、`applied:_nx954651a5fc9e`、UA/平台/核数/语言/时区全部为环境值 |
| 5 | **/args 与实际一致** | **PASS** | `GET /windows/{id}/args?port=9300` 的 `core[]` 与 `/proc/<pid>/cmdline`（去掉 argv[0]）**逐行 diff = 0 行**（29 项）；`--load-extension` 两边各 1 项且逐字相同：`--load-extension=<repo-root>/data-signoff/profiles/win_e7b731_0001/whorl-inject-ext` |
| 6 | **指纹抽查（3 环境）** | **PASS** | `win_e7b731_0001`(Win) 8/8、`win_5b5a01_0002`(Mac) 8/8、`win_732a42_0003`(Linux) 8/8，`fail=0`；canvas hash **1878047666 / 386502343 / 89007250** 三者互异；同时 `platform=Win32/MacIntel/Linux x86_64`、`cores=32/8/12`、`tz=America/Chicago/America/Los_Angeles/Asia/Shanghai`、`screen=1920×1080/3840×2160/1536×864` |
| 7 | **一键启动** | **PASS** | `./start.sh --web --home data-signoff` → 首页 `http://127.0.0.1:8099/index.html` **200**、`/health` **200**、鉴权后 `/windows` **200**；`./stop.sh` → `pgrep -f bin/whorl` **0**、按 exe 精确匹配 chrome **0**、httpd 8099 **0**、`logs/*.pid` 已清、52800/8099 无监听 |
| 8 | **交付物齐全** | **PASS** | 10 项全部存在且非空（见下表），`README.md` **595 行** > 550 |

### 1.1 关键补充：二进制与源码**可复现一致**

`cd app/core && go build -trimpath -o /tmp/whorl-signoff2 ./cmd/whorl` → md5 **`6494d9e8d8fef4f0033fd4d7c1dd919f`**，与 `app/core/bin/whorl` **完全相同**（13,531,531 B）。
即：交付的二进制逐字节等于当前源码按文档命令重建的结果，不存在「源码改了、二进制没跟」。

---

## 二、一句话结论

**8 条全 PASS，构建与二进制逐字节同步，可交付。**

---

## 三、交付物清单核对

| 交付物 | 大小 | 行数 | 状态 |
|---|---|---|---|
| `README.md` | 48,137 B | **595** | ✅ 存在 / 非空 / >550 行 |
| `DELIVERY.md` | 24,126 B | 297 | ✅ |
| `app/FEATURES.md` | 25,681 B | 189 | ✅ |
| `app/ACCEPTANCE-FINAL.md` | 23,871 B | 185 | ✅ |
| `start.sh` | 13,656 B | — | ✅ 可执行 |
| `stop.sh` | 4,676 B | — | ✅ 可执行 |
| `app/core/bin/whorl` | 13,531,531 B（12.90 MiB ≈ 13.5MB） | — | ✅ md5 `6494d9e8…` |
| `vendor/ungoogled-chromium-150.0.7871.186-1-x86_64_linux/chrome` | 499,794,496 B | — | ✅ 可执行 |
| `app/ui/index.html` | 2,114 B | — | ✅ |
| `app/desktop/src/main.js` | 33,879 B | — | ✅ |

---

## 四、遗留观察（不影响签发，供知悉）

1. **`README.md` 里 `bin/whorl` 描述为「12.8 MB」**，实际 12.90 MiB ≈ 13.5 MB（十进制）。属文案口径，不是缺陷。
2. **各轮 `data-*` 残留已按要求清掉**（`data-final` / `data-r5` / `data-r5-final` / `data-r6` / `data-signoff`，共约 267 MB），以及第五轮残留 `app/bin/whorl-r5`（13 MB，`ACCEPTANCE-FINAL.md` ④P3-1 点名的那份）。
   代价：`app/ACCEPTANCE-FINAL.md` 中引用 `data-final/verify/…` 的**证据路径**随之失效（报告正文保留，`README`/`DELIVERY` 均未引用这些路径）。已把 `data-final/verify/` 里**纯文本**证据（`js/*.mjs`、`site/*`、`script1/2.js`、`home-cdpfail/main.go`）抢救到 `logs/signoff/data-final-evidence-mini/`（144 KB），二进制探针可用 `go build` 重出。`app/bin/whorl` 软链保留，`start.sh` 不需要它。
3. `logs/signoff/` 保留本轮原始证据与探针源码（`tools/src/` 下 2 个 `main.go` + `go.mod`），可复跑。
4. 收尾时 `sysguard check -q` → 闲（load1 2.43 / 8 核）。
5. **清理后磁盘**：`du -sh <repo-root>` = **1.4G**（清理前 1.7G，净减 ≈ 267 MB）。清理后 `pgrep` 无 whorl / chrome / cdpdead，`/proc/*/exe` 精确扫描 0 命中，5280x / 53xxx / 8099 / 9300 / 8899 端口全部无监听，`logs/*.pid` 已清空。
