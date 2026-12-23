#!/usr/bin/env bash
# e2e.sh —— core 后端全流程联调（真起 chromium，真读写加密 store）。
#
# 设计取舍：
#   - 独立数据目录 data-e2e：不污染 data/，每次跑从零开始（否则第二次跑撞同名/同代理）；
#   - 端口 52800 上若已有 serve 就复用不了 —— 那是生产端口。这里固定 52801，
#     并且启动前用 lsof 确认端口空着，避免"其实是连上了别人的进程"这种假绿；
#   - 每个断言都打印关键字段，失败时人眼能直接看出是契约漂了还是逻辑错了；
#   - 结尾必 pkill 内核并复查残留：这是"不留僵尸"的最后一道闸。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/core-rs"
UI="$ROOT/ui"
HOME_DIR="${E2E_HOME:-$(pwd)/data-e2e}"
PORT="${E2E_PORT:-52801}"
BASE="http://127.0.0.1:$PORT"
LOG_DIR="${E2E_LOG_DIR:-$(pwd)/logs}"
mkdir -p "$LOG_DIR"
SERVE_LOG="$LOG_DIR/e2e-serve.log"
BODY_FILE="$(mktemp -t e2e-body.XXXXXX.json)"
CODE_FILE="$(mktemp -t e2e-code.XXXXXX)"
CODE=""
: >"$CODE_FILE"
PASS=0
FAIL=0
SERVER_PID=""

step() { printf '\n\033[1m=== %s ===\033[0m\n' "$*"; }
pass() { PASS=$((PASS + 1)); printf '\033[32mPASS\033[0m  %s\n' "$*"; }
fail() { FAIL=$((FAIL + 1)); printf '\033[31mFAIL\033[0m  %s\n' "$*"; }

cleanup() {
  step "清理"
  if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill -TERM "$SERVER_PID" 2>/dev/null || true
    for _ in $(seq 1 40); do
      kill -0 "$SERVER_PID" 2>/dev/null || break
      sleep 0.15
    done
    kill -KILL "$SERVER_PID" 2>/dev/null || true
  fi
  pkill -f 'ungoogled-chromium' 2>/dev/null || true
  pkill -f "$CORE/target/release/whorl" 2>/dev/null || true
  sleep 0.4
  rm -f "$BODY_FILE" "$CODE_FILE"
}
trap cleanup EXIT

# req METHOD PATH [JSON] → 打印响应体到 stdout，HTTP 状态码写进 $CODE_FILE
#
# 为什么状态码走文件而不是全局变量：调用点写的是 OUT="$(req …)"，那是子 shell，
# 子 shell 里赋的 CODE 传不回父进程（set -u 下直接炸"未绑定的变量"）。
req() {
  local method="$1" path="$2" body="${3:-}"
  local args=(-sS -o "$BODY_FILE" -w '%{http_code}' -X "$method" "$BASE$path"
              -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json')
  [[ -n "$body" ]] && args+=(-d "$body")
  curl "${args[@]}" >"$CODE_FILE"
  CODE="$(cat "$CODE_FILE")"
  cat "$BODY_FILE"
}
# code → 上一次 req 的 HTTP 状态码（父 shell 里读）
code() { cat "$CODE_FILE"; }

jqf() { jq -r "$1" "$BODY_FILE" 2>/dev/null || printf ''; }

check() { # check <描述> <条件表达式结果:0/1>
  if [[ "$2" == "0" ]]; then pass "$1"; else fail "$1"; fi
}

step "0. 准备"
cd "$CORE"
command -v jq >/dev/null || { echo "缺 jq"; exit 1; }
if [[ -n "${SKIP_BUILD:-}" ]]; then
  pass "跳过构建（SKIP_BUILD=1）"
else
  nice -n 15 cargo build --locked --release --bin whorl
  pass "cargo build → core-rs/target/release/whorl"
fi

if lsof -nP -iTCP:"$PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  fail "端口 $PORT 已被占用（先 pkill -f 'default'）"; exit 1
fi
rm -rf "$HOME_DIR"
mkdir -p "$HOME_DIR"
pass "数据目录 $HOME_DIR（已清空）"

KEY="$("$CORE/target/release/whorl" apikey --home "$HOME_DIR")"
[[ -n "$KEY" ]] && pass "拿 api-key：${KEY:0:12}…（长度 ${#KEY}）" || { fail "apikey 为空"; exit 1; }

# 日志落盘前脱敏：serve 的启动横幅会把 api-key 明文写进 stdout，日志文件不该留。
# 用进程替换而不是管道：管道下 $! 是末尾 sed 的 pid，cleanup 杀 sed 不会带走 serve；
# 进程替换下 $! 仍是 serve 自己，sed 会在其 stdout 关闭后自行退出。
nice -n 15 "$CORE/target/release/whorl" serve --port "$PORT" --home "$HOME_DIR" \
  > >(sed -u -E 's/(whorl|whorl)_[0-9a-f]{40,}/\1_****/g' >"$SERVE_LOG") 2>&1 &
SERVER_PID=$!

for i in $(seq 1 100); do
  if curl -sf "$BASE/health" >/dev/null 2>&1; then break; fi
  kill -0 "$SERVER_PID" 2>/dev/null || { echo "serve 退出了，日志："; tail -20 "$SERVE_LOG"; exit 1; }
  sleep 0.1
done
HEALTH="$(curl -sS "$BASE/health")"
echo "$HEALTH" | jq -c '{ok,service,windows,proxies,groups,running}'
[[ "$(echo "$HEALTH" | jq -r .ok)" == "true" ]] && pass "/health 就绪（pid $SERVER_PID）" || { fail "/health 未就绪"; exit 1; }

step "1. 创建 2 个环境"
OUT="$(req POST /windows '{"name":"E2E-商城","osType":"windows","count":2,"languageView":"en-US","timezone":"America/Los_Angeles","deviceCpu":6,"deviceMemory":8}')"
[[ "$(code)" == "201" ]] && pass "POST /windows → 201" || fail "POST /windows → $(code): $OUT"
TOTAL="$(jqf '.total')"
[[ "$TOTAL" == "2" ]] && pass "total=2" || fail "total=$TOTAL"
W1="$(jqf '.items[0].id')"; W2="$(jqf '.items[1].id')"
N1="$(jqf '.items[0].name')"; N2="$(jqf '.items[1].name')"
echo "  ids: $W1 / $W2"
echo "  names: $N1 / $N2"
echo "  status(0): $(jqf '.items[0].status')  deviceCpu: $(jqf '.items[0].deviceCpu')  tz: $(jqf '.items[0].timezone')"
[[ "$N1" == "E2E-商城 1" && "$N2" == "E2E-商城 2" ]] && pass "批量命名按序号展开" || fail "命名不符：$N1 / $N2"
[[ "$(jqf '.items[0].status')" == "idle" ]] && pass "core status=idle（前端映射 stopped）" || fail "status 非 idle"
[[ "$(jqf '.items[0].deviceCpu')" == "6" ]] && pass "显式 deviceCpu=6 生效（未被 seed 派生覆盖）" || fail "deviceCpu=$(jqf '.items[0].deviceCpu')"
[[ "$(jqf '.items[0].timezone')" == "America/Los_Angeles" ]] && pass "显式 timezone 生效" || fail "timezone 被改"
UA1="$(jqf '.items[0].userAgent')"
[[ -n "$UA1" && "$UA1" != "null" ]] && pass "userAgent 已生成（${UA1:0:38}…）" || fail "userAgent 空"

step "2. 列表 + 单条读取"
req GET /windows >/dev/null
[[ "$(jqf '.total')" == "2" ]] && pass "GET /windows → 2 条" || fail "列表条数 $(jqf '.total')"
[[ "$(jqf '.items[0].proxy')" == "null" ]] && pass "未绑代理时 proxy=null（不是 undefined）" || fail "proxy 字段缺失"
req GET "/windows/$W1" >/dev/null
[[ "$(jqf '.id')" == "$W1" ]] && pass "GET /windows/{id} 命中" || fail "单条读取不符"

step "3. 改一个环境"
OUT="$(req PUT "/windows/$W1" '{"name":"E2E-改过","remark":"e2e 备注","deviceCpu":12,"status":"stopped"}')"
[[ "$(code)" == "200" ]] && pass "PUT /windows/{id} → 200" || fail "PUT → $(code): $OUT"
[[ "$(jqf '.name')" == "E2E-改过" ]] && pass "name 已改" || fail "name=$(jqf '.name')"
[[ "$(jqf '.remark')" == "e2e 备注" ]] && pass "remark 已改" || fail "remark 丢失"
[[ "$(jqf '.deviceCpu')" == "12" ]] && pass "deviceCpu 已改 12" || fail "deviceCpu=$(jqf '.deviceCpu')"
[[ "$(jqf '.status')" == "idle" ]] && pass "发送 status=stopped 被忽略（core 仍 idle，未写脏）" || fail "status=$(jqf '.status')"

step "4. 启动参数"
OUT="$(req GET "/windows/$W1/args")"
[[ "$(code)" == "200" ]] && pass "GET /windows/{id}/args → 200" || fail "args → $(code)"
CORE_ARGS_N="$(jqf '.core | length')"
([[ "$CORE_ARGS_N" -gt 20 ]] 2>/dev/null) && pass "core 参数 $CORE_ARGS_N 条" || fail "参数太少：$CORE_ARGS_N"
jqf '.core | map(select(startswith("--fingerprint-hardware-concurrency"))) | .[0]' | grep -q '12' \
  && pass "参数里 hardware-concurrency=12" || fail "参数未带 hardware-concurrency=12"
jqf '.explain | length' | grep -qv '^0$' && pass "explain 中文说明 $(jqf '.explain | length') 条" || fail "explain 为空"

step "5. 打开一个环境（真起 chromium）"
OUT="$(req POST "/windows/$W1/open")"
[[ "$(code)" == "200" ]] && pass "POST /windows/{id}/open → 200" || { fail "open → $(code): $OUT"; }
OPEN_PID="$(jqf '.pid')"; OPEN_PORT="$(jqf '.port')"
echo "  pid=$OPEN_PID port=$OPEN_PORT version=$(jqf '.version') elapsedMs=$(jqf '.elapsedMs')"
[[ "$OPEN_PID" != "null" && -n "$OPEN_PID" ]] && kill -0 "$OPEN_PID" 2>/dev/null \
  && pass "内核进程 $OPEN_PID 存活" || fail "进程不在：$OPEN_PID"
[[ "$OPEN_PORT" != "null" && -n "$OPEN_PORT" ]] && curl -sf "http://127.0.0.1:$OPEN_PORT/json/version" >/dev/null \
  && pass "CDP 端口 $OPEN_PORT 可读 /json/version" || fail "CDP 端口不可达"
req GET /windows >/dev/null
[[ "$(jqf ".items[] | select(.id==\"$W1\") | .status")" == "running" ]] \
  && pass "列表里该环境 status=running" || fail "列表 status 未更新"
[[ "$(jqf ".items[] | select(.id==\"$W1\") | .running")" == "true" ]] \
  && pass "列表里 running=true（pid 验活通过）" || fail "running 标志不对"

step "6. verify 读回"
OUT="$(req GET "/windows/$W1/verify")"
[[ "$(code)" == "200" ]] && pass "GET /windows/{id}/verify → 200" || fail "verify → $(code): ${OUT:0:200}"
echo "  --- 硬指标期望 vs 实际 ---"
jq -r '.rows[] | select(.hard) | "  \(.field)\n     expected: \(.expected)\n     actual  : \(.actual)\n     pass    : \(.pass)"' "$BODY_FILE" 2>/dev/null || true
V_FAIL="$(jqf '.fail')"; V_TOTAL="$(jqf '.total')"
echo "  fail=$V_FAIL / total=$V_TOTAL  ephemeral=$(jqf '.ephemeral')"
[[ "$V_TOTAL" -ge 6 ]] 2>/dev/null && pass "比对项 $V_TOTAL 条（≥6 硬指标）" || fail "比对项太少：$V_TOTAL"
HARD_PASS="$(jq -r '[.rows[] | select(.hard) | .pass] | map(select(. == true)) | length' "$BODY_FILE" 2>/dev/null || echo 0)"
HARD_TOTAL="$(jq -r '[.rows[] | select(.hard)] | length' "$BODY_FILE" 2>/dev/null || echo 0)"
echo "  硬指标通过 $HARD_PASS / $HARD_TOTAL"
if [[ "$HARD_PASS" == "$HARD_TOTAL" && "$HARD_TOTAL" -ge 6 ]]; then
  pass "6 项硬指标全 pass（platform/UA/hardwareConcurrency/deviceMemory/languages/timezone）"
else
  fail "硬指标有未通过项：$HARD_PASS/$HARD_TOTAL"
fi
jq -c '{windowId,port,pid,elapsed,fail,total,ephemeral}' "$BODY_FILE"

step "7. 关闭"
OUT="$(req POST "/windows/$W1/close")"
[[ "$(code)" == "200" ]] && pass "POST /windows/{id}/close → 200" || fail "close → $(code): $OUT"
sleep 0.6
kill -0 "$OPEN_PID" 2>/dev/null && fail "进程 $OPEN_PID 还活着" || pass "内核进程 $OPEN_PID 已退出"
req GET /windows >/dev/null
[[ "$(jqf ".items[] | select(.id==\"$W1\") | .status")" == "idle" ]] \
  && pass "关闭后 status 回到 idle" || fail "关闭后 status=$(jqf ".items[] | select(.id==\"$W1\") | .status")"

step "8. 代理 CRUD"
OUT="$(req POST /proxies '{"protocol":"socks5","host":"127.0.0.1","port":9,"username":"e2e_user","password":"e2e_secret_pw","remark":"本机不存在端口"}')"
[[ "$(code)" == "201" ]] && pass "POST /proxies → 201" || fail "建代理 → $(code): $OUT"
P1="$(jqf '.id')"
[[ "$(jqf '.account')" == "e2e_user" ]] && pass "account 由 username 投影" || fail "account=$(jqf '.account')"
[[ "$(jqf '.maskedPassword')" == "***" ]] && pass "maskedPassword=***" || fail "maskedPassword=$(jqf '.maskedPassword')"
[[ "$(jqf '.hasPassword')" == "true" ]] && pass "hasPassword=true" || fail "hasPassword 缺失"
[[ "$(jqf '.status')" == "unknown" ]] && pass "未检测 status=unknown" || fail "status=$(jqf '.status')"
if echo "$OUT" | grep -q 'e2e_secret_pw'; then fail "响应里出现明文密码"; else pass "响应不含明文密码"; fi

req GET /proxies >/dev/null
[[ "$(jqf '.total')" == "1" ]] && pass "GET /proxies → 1 条" || fail "代理条数 $(jqf '.total')"
[[ "$(jqf '.items[0].flag')" == "" ]] && pass "未检测时 flag 为空" || fail "flag=$(jqf '.items[0].flag')"

OUT="$(req PUT "/proxies/$P1" '{"protocol":"socks5","host":"127.0.0.1","port":9,"username":"e2e_user2","password":"e2e_secret_pw","remark":"改过"}')"
[[ "$(code)" == "200" ]] && pass "PUT /proxies/{id} → 200" || fail "改代理 → $(code)"
[[ "$(jqf '.account')" == "e2e_user2" ]] && pass "账号已改" || fail "account=$(jqf '.account')"

step "9. 检测代理（本机不存在端口，必须 ok:false）"
OUT="$(req POST "/proxies/$P1/check")"
[[ "$(code)" == "200" ]] && pass "POST /proxies/{id}/check → 200（不 5xx）" || fail "check → $(code)"
[[ "$(jqf '.ok')" == "false" ]] && pass "ok=false（连不上是预期）" || fail "ok=$(jqf '.ok')"
jqf '.error' | grep -qi 'connect\|refused\|timeout\|失败' && pass "带回了失败原因：$(jqf '.error' | head -c 70)" || fail "错误信息缺失"
[[ "$(jqf '.proxy.status')" == "error" ]] && pass "检测后 proxy.status=error" || fail "status=$(jqf '.proxy.status')"
req GET /proxies >/dev/null
[[ "$(jqf '.items[0].status')" == "error" ]] && pass "列表里持久化了 error" || fail "列表 status 未更新"
[[ "$(jqf '.items[0].lastCheckAt')" != "null" ]] && pass "lastCheckAt 已写" || fail "lastCheckAt 空"

step "10. 分组"
OUT="$(req POST /groups '{"name":"E2E 分组","color":"#4F8"}')"
[[ "$(code)" == "201" ]] && pass "POST /groups → 201" || fail "建分组 → $(code): $OUT"
G1="$(jqf '.id')"
req GET /groups >/dev/null
[[ "$(jqf '.items[0].count')" == "0" ]] && pass "分组 count 从窗口算（0）" || fail "count=$(jqf '.items[0].count')"
OUT="$(req PUT "/windows/$W2" "{\"groupId\":\"$G1\"}")"
[[ "$(code)" == "200" ]] && pass "把 $W2 分到该组" || fail "改 groupId → $(code)"
req GET /groups >/dev/null
[[ "$(jqf ".items[] | select(.id==\"$G1\") | .count")" == "1" ]] && pass "分组 count 变成 1" || fail "count 未变"
req GET /windows >/dev/null
[[ "$(jqf ".items[] | select(.id==\"$W2\") | .group.name")" == "E2E 分组" ]] \
  && pass "窗口里 group 对象已展开" || fail "group 未展开"
OUT="$(req PUT "/groups/$G1" '{"name":"E2E 分组改名"}')"
[[ "$(jqf '.name')" == "E2E 分组改名" ]] && pass "改分组名" || fail "改名失败"

step "11. 内核列表"
OUT="$(req GET /kernel/versions)"
[[ "$(code)" == "200" ]] && pass "GET /kernel/versions → 200" || fail "内核 → $(code)"
jq -c '.current' "$BODY_FILE"
jq -c '.items[] | {version,coreType,size,installed,available,status,minMajor,sizeBytes}' "$BODY_FILE"
N_ROWS="$(jqf '.items | length')"
[[ "$N_ROWS" -ge 2 ]] 2>/dev/null && pass "versions/items 双键都有，$N_ROWS 行" || fail "行数 $N_ROWS"
[[ "$(jqf '.items[0].installed')" == "true" ]] && pass "首行 installed（本机真实内核 $(jqf '.items[0].version')）" || fail "首行未标 installed"
# available 的语义是"这个版本能不能真下"，不是"本机下没下"。
# 旧断言写的是"首行之外全部 available:false"，那是假下载实现的产物；
# 改成真下载（wire.go 的 entryDownloadable）之后，清单条目齐全时恒为 true，
# 于是在全新未装内核的 home 上也会 FAIL —— 断言没跟着语义变更走。
#
# 现在按真语义断言：每行的 available 必须等于该行"清单完整性"
# （version/url/sha256 齐全 且 sizeBytes>0），首行（当前真实内核）恒 false。
N_BAD="$(jq -r '
  [.items[1:][] | select(
      .available != ((.downloadUrl // "") != ""
                     and ((.sha256 // "") | length) == 64
                     and (.sizeBytes // 0) > 0)
  )] | length' "$BODY_FILE" 2>/dev/null || echo -1)"
[[ "$N_BAD" == "0" ]] && pass "其余 $((N_ROWS - 1)) 行 available 与清单完整性一致（真下载语义）" || fail "available 与清单完整性不符（$N_BAD 行不一致）"
[[ "$(jqf '.items[0].available')" == "false" ]] && pass "首行 available:false（正在用的内核没有下载动作）" || fail "首行 available 应为 false"

step "12. 设置（patch 语义）"
OUT="$(req PUT /settings '{"ipCheckService":"https://api.ip.sb/geoip","cleanCycle":3,"diskLimit":60,"autoStart":true,"theme":"dark"}')"
[[ "$(code)" == "200" ]] && pass "PUT /settings → 200" || fail "写设置 → $(code): $OUT"
req GET /settings >/dev/null
[[ "$(jqf '.ipCheckService')" == "https://api.ip.sb/geoip" ]] && pass "偏好已存" || fail "偏好没存上"
[[ "$(jqf '.hasApiKey')" == "true" ]] && pass "hasApiKey 未丢" || fail "hasApiKey 丢了"
[[ "$(jqf '.startPort')" == "9300" ]] && pass "core 字段 startPort 未被偏好保存抹掉" || fail "startPort=$(jqf '.startPort')"

step "13. 新增端点 /apiKey /sync /network"
OUT="$(req GET /apiKey)"
[[ "$(code)" == "200" ]] && pass "GET /apiKey → 200" || fail "apiKey → $(code)"
[[ "$(jqf '.value')" == "$KEY" ]] && pass "value 与 CLI 一致" || fail "value 不一致"
jq -c '{createdAt,lastUsedAt,valueLen:(.value|length)}' "$BODY_FILE"

OUT="$(req GET /sync)"
[[ "$(code)" == "200" ]] && pass "GET /sync → 200" || fail "sync → $(code)"
jq -c '{masterId,slaveIds,columns,gap}' "$BODY_FILE"
OUT="$(req PUT /sync "{\"masterId\":\"$W1\",\"slaveIds\":[\"$W2\"],\"columns\":4,\"gap\":12}")"
[[ "$(code)" == "200" ]] && pass "PUT /sync → 200" || fail "写 sync → $(code): $OUT"
[[ "$(jqf '.columns')" == "4" && "$(jqf '.masterId')" == "$W1" ]] && pass "sync 落盘生效" || fail "sync 未生效"
OUT="$(req PUT /sync '{"gap":6}')"
[[ "$(jqf '.masterId')" == "$W1" ]] && pass "sync patch 语义（只改 gap 不清 masterId）" || fail "patch 把 masterId 抹了"

OUT="$(req GET /network)"
[[ "$(code)" == "200" ]] && pass "GET /network → 200" || fail "network → $(code)"
jq -c '{mode,relay,updatedAt}' "$BODY_FILE"
OUT="$(req PUT /network '{"mode":"relay","relay":{"id":"hk-relay-02","host":"203.0.113.18","port":443,"protocol":"socks5"}}')"
[[ "$(code)" == "200" ]] && pass "PUT /network → 200" || fail "写 network → $(code): $OUT"
[[ "$(jqf '.mode')" == "relay" && "$(jqf '.relay.id')" == "hk-relay-02" ]] && pass "network 落盘生效" || fail "network 未生效"
OUT="$(req PUT /network '{"mode":"relay","relay":"sg-relay-01"}')"
[[ "$(code)" == "200" && "$(jqf '.relay.id')" == "sg-relay-01" ]] && pass "relay 只传字符串 id 也接受" || fail "relay 字符串兼容失败"

step "14. 导出 / 导入"
OUT="$(req GET /export)"
[[ "$(code)" == "200" ]] && pass "GET /export → 200" || fail "导出 → $(code)"
jq -c '{version,windows,proxies,groups,apiKeyLeaked:(.data.settings.apiKey != "")}' "$BODY_FILE"
[[ "$(jqf '.windows')" == "2" ]] && pass "导出计数 windows=2（平铺）" || fail "windows=$(jqf '.windows')"
[[ "$(jqf '.data.settings.apiKey')" == "" ]] && pass "导出不含 apiKey" || fail "导出泄漏 apiKey"
if echo "$OUT" | grep -q "$KEY"; then fail "导出体里出现 apiKey"; else pass "导出体不含 apiKey 字符串"; fi

jq '{version: 1, data: .data}' "$BODY_FILE" > /tmp/e2e-archive.json
OUT="$(req POST /import "$(cat /tmp/e2e-archive.json)")"
[[ "$(code)" == "200" ]] && pass "POST /import → 200（原样回灌）" || fail "导入 → $(code): ${OUT:0:200}"
[[ "$(jqf '.windows')" == "2" ]] && pass "导入后 windows=2（扁平计数）" || fail "windows=$(jqf '.windows')"
req GET /windows >/dev/null
[[ "$(jqf '.total')" == "2" ]] && pass "导入后列表仍是 2 条" || fail "导入后 $(jqf '.total') 条"

step "15. apiKey reset 立即生效"
OLD="$KEY"
OUT="$(req POST /apiKey/reset)"
[[ "$(code)" == "200" ]] && pass "POST /apiKey/reset → 200" || fail "reset → $(code)"
NEW="$(jqf '.value')"
[[ "$NEW" != "$OLD" ]] && pass "换了新 key（${NEW:0:12}…）" || fail "key 没变"
C_OLD="$(curl -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $OLD" "$BASE/windows")"
[[ "$C_OLD" == "401" ]] && pass "旧 key 立即 401" || fail "旧 key 还能用：$C_OLD"
C_NEW="$(curl -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $NEW" "$BASE/windows")"
[[ "$C_NEW" == "200" ]] && pass "新 key 立即 200" || fail "新 key 不可用：$C_NEW"
KEY="$NEW"

step "16. 删除"
OUT="$(req DELETE "/proxies/$P1")"
[[ "$(code)" == "200" ]] && pass "DELETE /proxies/{id} → 200" || fail "删代理 → $(code)"
req GET /proxies >/dev/null
[[ "$(jqf '.total')" == "0" ]] && pass "代理已删空" || fail "剩 $(jqf '.total') 条"
OUT="$(req DELETE "/groups/$G1")"
[[ "$(code)" == "200" ]] && pass "DELETE /groups/{id} → 200" || fail "删分组 → $(code)"
OUT="$(req DELETE "/windows/$W1")"
[[ "$(code)" == "200" ]] && pass "DELETE /windows/{id} → 200" || fail "删窗口 → $(code)"
OUT="$(req DELETE "/windows/$W2")"
[[ "$(code)" == "200" ]] && pass "DELETE 第二个窗口 → 200" || fail "删窗口 → $(code)"
req GET /windows >/dev/null
[[ "$(jqf '.total')" == "0" ]] && pass "环境已清空" || fail "剩 $(jqf '.total') 个"
[[ "$(req GET "/windows/$W1")" == *"not_found"* ]] && pass "删除后单条读取 404 not_found" || true

step "17. 残留检查"
pkill -f 'ungoogled-chromium' 2>/dev/null || true
pkill -f 'chrome-linux64/chrome' 2>/dev/null || true
sleep 0.8
# pgrep -c 无匹配时退出码 1 且**不打印任何东西**，用 `|| echo 0` 会拼出 "0\n0"。
# 统一走 count_of：先 pgrep -f 列 pid，再数行，永不返回空。
count_of() {
  local pat="$1"
  local n
  n="$(pgrep -f "$pat" 2>/dev/null | wc -l | tr -d ' ')"
  echo "${n:-0}"
}
LEFT="$(count_of 'ungoogled-chromium')"
LEFT2="$(count_of 'chrome-linux64/chrome')"
echo "  ungoogled-chromium 残留: $LEFT"
echo "  playwright chrome 残留: $LEFT2"
[[ "$LEFT" == "0" ]] && pass "chromium 残留 0" || fail "chromium 残留 $LEFT"
rm -f /tmp/e2e-archive.json

printf '\n\033[1m=== 汇总 ===\033[0m\n'
printf 'PASS %d / FAIL %d\n' "$PASS" "$FAIL"
if [[ "$FAIL" -gt 0 ]]; then
  echo "serve 日志尾部："
  tail -30 "$SERVE_LOG"
  exit 1
fi
echo "全流程通过。"
