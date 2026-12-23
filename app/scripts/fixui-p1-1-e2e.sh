#!/usr/bin/env bash
# fixui-p1-1 / p1-3 e2e：kill -9 后再 open 必须 200；顺带跑导出/导入过滤实测。
# 严格按 brief：数据目录 data-fixui、nice -n 15、最多 1 个 browser、跑完 kill。
set -uo pipefail

HOME_DIR=${WHORL_ROOT:-$(pwd)}/data-fixui/go-server
BIN=${WHORL_ROOT:-$(pwd)}/app/bin/whorl
LOG=${WHORL_ROOT:-$(pwd)}/logs/fixui-p1-1-p1-3.log
CORE=${WHORL_ROOT:-$(pwd)}/app/core
PORT=52988
BASE="http://127.0.0.1:${PORT}"

export WHORL_HOME="$HOME_DIR"
mkdir -p "$HOME_DIR" ${WHORL_ROOT:-$(pwd)}/logs

exec > >(tee "$LOG") 2>&1

echo "===== fixui-p1-1 / p1-3 e2e  $(date -Is) ====="
echo "WHORL_HOME=$WHORL_HOME"

# ---------- 0. 环境 ----------
echo
echo "----- 0. sysguard / 版本 -----"
sysguard check -q || true
cd "$CORE" || exit 1
go version

# ---------- 1. 静态检查 ----------
echo
echo "----- 1a. gofmt -l . -----"
gofmt -l .
echo "(以上必须为空)"
echo
echo "----- 1b. go vet ./... -----"
nice -n 15 go vet ./... 2>&1
echo "vet exit=$?"
echo
echo "----- 1c. go test ./... -count=1 -----"
nice -n 15 go test ./... -count=1 2>&1
echo "test exit=$?"

# ---------- 2. 构建 ----------
echo
echo "----- 2. build -----"
nice -n 15 go build -o "$BIN" ./cmd/whorl
echo "build exit=$?"

# ---------- 3. 起 serve ----------
echo
echo "----- 3. serve -----"
"$BIN" serve --home "$HOME_DIR" --port "$PORT" --print-key >/tmp/fixui-serve.out 2>&1 &
SERVE_PID=$!
trap 'kill -9 $SERVE_PID 2>/dev/null' EXIT
for _ in $(seq 1 60); do
  if curl -sf "$BASE/health" >/dev/null 2>&1; then break; fi
  sleep 0.2
done
curl -s "$BASE/health" | head -c 300; echo
KEY=$(head -1 /tmp/fixui-serve.out | tr -d '\r\n')
if [ -z "$KEY" ]; then KEY=$(grep -oE 'api-key   [A-Za-z0-9_-]+' /tmp/fixui-serve.out | awk '{print $2}'); fi
echo "KEY=${KEY:0:10}…"
AUTH="Authorization: Bearer $KEY"

# ---------- 4. 建一个环境 ----------
echo
echo "----- 4. create window -----"
CREATE=$(curl -s -X POST "$BASE/windows" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"name":"kill9-e2e","count":1}')
echo "$CREATE" | head -c 400; echo
WID=$(echo "$CREATE" | grep -oE '"id":"win_[^"]+"' | head -1 | cut -d'"' -f4)
echo "WID=$WID"

# ---------- 5. open #1 ----------
echo
echo "----- 5. open #1 -----"
OPEN1=$(curl -s -w '\nHTTP=%{http_code}' -X POST "$BASE/windows/$WID/open" -H "$AUTH")
echo "$OPEN1" | head -c 600; echo
PID=$(echo "$OPEN1" | grep -oE '"pid":[0-9]+' | head -1 | cut -d: -f2)
echo "PID=$PID"

# ---------- 6. kill -9 ----------
echo
echo "----- 6. kill -9 $PID -----"
if [ -n "${PID:-}" ]; then
  kill -9 "$PID" 2>/dev/null
  kill -9 -- "-$PID" 2>/dev/null
  sleep 1
  if kill -0 "$PID" 2>/dev/null; then echo "PID 还活着"; else echo "PID $PID 已死"; fi
else
  echo "没拿到 pid，跳过 kill"
fi

# 内存 map 里仍挂着这条 session（未走 close），正是 409 的触发条件
echo
echo "----- 6b. kill 之后 GET 一次确认记录还在（status 可能还是 running）-----"
curl -s "$BASE/windows/$WID" -H "$AUTH" | grep -oE '"status":"[a-z]+"' | head -1

# ---------- 7. open #2（关键断言）----------
echo
echo "----- 7. open #2 after kill -9  ← 必须 200 -----"
OPEN2=$(curl -s -w '\nHTTP=%{http_code}' -X POST "$BASE/windows/$WID/open" -H "$AUTH")
echo "$OPEN2" | head -c 600; echo
CODE2=$(echo "$OPEN2" | grep -oE 'HTTP=[0-9]+' | tail -1 | cut -d= -f2)
echo "=== open#2 HTTP=$CODE2  (期望 200；若为 409 即本 bug 未修) ==="
PID2=$(echo "$OPEN2" | grep -oE '"pid":[0-9]+' | head -1 | cut -d: -f2)
echo "PID2=$PID2"

# ---------- 8. close 幂等 ----------
echo
echo "----- 8. close（应 200）+ 重复 close（也应 200）-----"
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/close" -H "$AUTH" | head -c 400; echo
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/close" -H "$AUTH" | head -c 400; echo
echo "----- 8b. close 之后再 close 一个死 pid（先 kill 掉 pid2 再 close）-----"
if [ -n "${PID2:-}" ]; then kill -9 "$PID2" 2>/dev/null; sleep 0.5; fi
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/close" -H "$AUTH" | head -c 400; echo

# ---------- 9. 导出 / 导入 ----------
echo
echo "----- 9. 造 profile 数据（8 类各写一点）-----"
PDIR="$HOME_DIR/profiles/$WID"
mkdir -p "$PDIR/Default/Network" "$PDIR/Default/IndexedDB/h" "$PDIR/Default/Local Storage/leveldb" "$PDIR/Default/Session Storage"
for f in "Default/Bookmarks" "Default/Bookmarks.bak" "Default/History" "Default/Visited Links" \
         "Default/Current Session" "Default/Network/Cookies" "Default/Cookies" \
         "Default/Login Data" "Default/IndexedDB/h/000003.log" \
         "Default/Local Storage/leveldb/x.log" "Default/Session Storage/000001.log"; do
  printf 'payload:%s' "$f" > "$PDIR/$f"
done
find "$PDIR" -type f | sed "s|$PDIR/||" | sort | head -20

echo
echo "----- 9a. 全部开关 true + types=all → 应含 8 类 -----"
curl -s -X PUT "$BASE/windows/$WID" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"bookSyncSwitch":true,"historySyncSwitch":true,"labelSyncSwitch":true,"cookieSyncSwitch":true,"passwordSyncSwitch":true,"dbSyncSwitch":true,"storageSyncSwitch":true,"sessionSyncSwitch":true}' \
  -o /dev/null -w 'PUT switches HTTP=%{http_code}\n'
curl -s -D /tmp/exp-all.hdr "$BASE/windows/$WID/export?types=all" -H "$AUTH" -o /tmp/exp-all.tar.gz
grep -iE 'X-Whorl-|Content-Type|Content-Disposition' /tmp/exp-all.hdr
echo "tar 内类型目录："
tar -tzf /tmp/exp-all.tar.gz | awk -F/ '{print $1}' | sort -u | tr '\n' ' '; echo
echo "条目数: $(tar -tzf /tmp/exp-all.tar.gz | wc -l)"

echo
echo "----- 9b. 关掉 cookieSyncSwitch → types=cookies,storage 应无 cookies/ 且有 storage/ -----"
curl -s -X PUT "$BASE/windows/$WID" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"cookieSyncSwitch":false}' -o /dev/null -w 'PUT cookie=false HTTP=%{http_code}\n'
curl -s -D /tmp/exp-f.hdr "$BASE/windows/$WID/export?types=cookies,storage" -H "$AUTH" -o /tmp/exp-f.tar.gz
grep -iE 'X-Whorl-' /tmp/exp-f.hdr
echo "tar 内类型目录："
tar -tzf /tmp/exp-f.tar.gz | awk -F/ '{print $1}' | sort -u | tr '\n' ' '; echo
if tar -tzf /tmp/exp-f.tar.gz | grep -q '^cookies/'; then echo "!!! 仍有 cookies/ —— 过滤失效"; else echo "OK: 无 cookies/"; fi
if tar -tzf /tmp/exp-f.tar.gz | grep -q '^storage/'; then echo "OK: 有 storage/"; else echo "!!! 缺 storage/"; fi

echo
echo "----- 9c. 导入：含 cookies 的包 + CookieSyncSwitch=false → 不落盘、skippedTypes 含 cookies -----"
rm -rf "$PDIR/Default/Network/Cookies" "$PDIR/Default/Cookies"
cd /tmp && tar -czf /tmp/imp-cookies.tar.gz -C /tmp exp-fx 2>/dev/null || true
# 手搓一个只含 cookies 的包（类型段合法）
rm -rf /tmp/imp-src && mkdir -p /tmp/imp-src/cookies/Default/Network
printf 'IMPORTED-COOKIE' > /tmp/imp-src/cookies/Default/Network/Cookies
tar -czf /tmp/imp-cookies.tar.gz -C /tmp/imp-src cookies
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/import" -H "$AUTH" \
  -H 'Content-Type: application/gzip' --data-binary @/tmp/imp-cookies.tar.gz
echo "落盘检查（应不存在）: $PDIR/Default/Network/Cookies"
ls -l "$PDIR/Default/Network/Cookies" 2>&1 | head -2

echo
echo "----- 9d. 打开开关再导入 → 这次应落盘 -----"
curl -s -X PUT "$BASE/windows/$WID" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"cookieSyncSwitch":true}' -o /dev/null -w 'PUT cookie=true HTTP=%{http_code}\n'
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/import" -H "$AUTH" \
  -H 'Content-Type: application/gzip' --data-binary @/tmp/imp-cookies.tar.gz
echo "落盘内容: $(cat "$PDIR/Default/Network/Cookies" 2>/dev/null)"

echo
echo "----- 9e. 路径穿越包 ../escape.txt → 不得落盘到 profile 之外 -----"
rm -rf /tmp/evil && mkdir -p /tmp/evil/cookies
printf 'ESCAPED' > /tmp/evil/escape.txt
tar -czf /tmp/evil.tar.gz -C /tmp/evil cookies/../escape.txt 2>/dev/null || \
  tar -czf /tmp/evil.tar.gz --transform 's|^|cookies/../|' -C /tmp/evil escape.txt
tar -tzf /tmp/evil.tar.gz
curl -s -w '\nHTTP=%{http_code}\n' -X POST "$BASE/windows/$WID/import" -H "$AUTH" \
  -H 'Content-Type: application/gzip' --data-binary @/tmp/evil.tar.gz
echo "检查 $HOME_DIR/profiles/escape.txt 与 $HOME_DIR/profiles/$WID/escape.txt（都应为空）"
ls -l "$HOME_DIR/profiles/escape.txt" 2>&1 | head -1
ls -l "$PDIR/escape.txt" 2>&1 | head -1

# ---------- 10. 收尾 ----------
echo
echo "----- 10. cleanup：kill serve 与残留内核 -----"
curl -s -X POST "$BASE/windows/$WID/close" -H "$AUTH" -o /dev/null -w 'final close HTTP=%{http_code}\n'
kill -9 "$SERVE_PID" 2>/dev/null
pkill -9 -f "profiles/$WID" 2>/dev/null
sleep 0.5
pgrep -af "profiles/$WID" | head -3
echo "残留内核进程数: $(pgrep -cf "profiles/$WID" 2>/dev/null || echo 0)"

echo
echo "===== e2e done $(date -Is) ====="
sysguard check -q || true
