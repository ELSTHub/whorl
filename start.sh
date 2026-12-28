#!/usr/bin/env bash
# start.sh —— Whorl 一键启动（统一可执行文件 Whorl：默认桌面模式；可切换 Web 控制台 / 前台服务）
#
#   ./start.sh                    # 默认：桌面模式（Whorl，无参数 = 桌面壳 + 内嵌后端）
#   ./start.sh --web              # Rust 服务 + 静态站点，打印可点的 URL
#   ./start.sh --desktop          # 桌面模式（统一 Whorl；未构建时回退到独立 whorl 的 Web 控制台）
#   ./start.sh --serve            # 只起本机服务（前台，Ctrl-C 退出）
#   ./start.sh --port 52800       # 指定 API 端口（占用则顺延）
#
# 退出（Ctrl-C / kill）时清理全部子进程：Rust 服务、静态站、桌面壳、遗留内核 chrome。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP="$ROOT/app"
CORE="$APP/core-rs"
CORE_BIN="$CORE/target/release/whorl"
if [[ ! -x "$CORE_BIN" && -x "$CORE/target/debug/whorl" ]]; then CORE_BIN="$CORE/target/debug/whorl"; fi
UI_SRC_DIR="$APP/ui"
UI_DIR="$UI_SRC_DIR/dist"
DESKTOP_DIR="$APP/desktop-tauri"
# 数据目录：显式 WHORL_HOME，否则仓库 data/。
DATA_DIR="${WHORL_HOME:-$ROOT/data}"
export WHORL_HOME="$DATA_DIR"
LOG_DIR="$ROOT/logs"
PID_DIR="$LOG_DIR"

MODE="desktop"
API_PORT_WANT=52800
WEB_PORT_WANT=8099
PORT_GIVEN=0

usage() {
  sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit 0
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --web)      MODE="web" ;;
    --desktop)  MODE="desktop" ;;
    --serve)    MODE="serve" ;;
    --port)     API_PORT_WANT="${2:?--port 需要一个值}"; PORT_GIVEN=1; shift ;;
    --port=*)   API_PORT_WANT="${1#*=}"; PORT_GIVEN=1 ;;
    --home)     DATA_DIR="${2:?--home 需要一个目录}"; shift ;;
    --home=*)   DATA_DIR="${1#*=}" ;;
    -h|--help)  usage ;;
    *) echo "未知参数: $1（--help 看用法）" >&2; exit 2 ;;
  esac
  shift
done

mkdir -p "$LOG_DIR" "$DATA_DIR"

# ---------------------------------------------------------------- 工具函数 --
c_dim=$'\033[2m'; c_ok=$'\033[32m'; c_warn=$'\033[33m'; c_err=$'\033[31m'; c_b=$'\033[1m'; c_0=$'\033[0m'
say()  { printf '%s\n' "$*"; }
ok()   { printf '%s  ✓%s %s\n' "$c_ok" "$c_0" "$*"; }
warn() { printf '%s  !%s %s\n' "$c_warn" "$c_0" "$*"; }
die()  { printf '%s  ✗%s %s\n' "$c_err" "$c_0" "$*" >&2; exit 1; }

port_busy() {
  local p="$1"
  # ss 先试；没有 ss 就退回 /proc（十六进制小端端口）
  if command -v ss >/dev/null 2>&1; then
    ss -ltnH "sport = :$p" 2>/dev/null | grep -q . && return 0
    return 1
  fi
  local hex; hex=$(printf '%04X' "$p")
  awk -v h=":$hex" '$4=="0A" && $2 ~ h"$" {found=1} END{exit !found}' /proc/net/tcp /proc/net/tcp6 2>/dev/null
}

pick_port() {          # pick_port <want> <span> → 第一个空闲端口
  local p="$1" max=$(( $1 + $2 ))
  while (( p <= max )); do
    if ! port_busy "$p"; then printf '%s' "$p"; return 0; fi
    p=$(( p + 1 ))
  done
  return 1
}

# 进程树清理用的 pidfile
PIDS=()
cleanup_done=0

# 只有真正的进程组组长才按组杀（setsid 起的是；pgrep 捞来的不一定是，
# 对非组长盲发 kill -TERM -PID 会打到别人的组上）。
kill_grp_or_pid() {
  local pid="$1" sig="$2" pgid
  pgid="$(ps -o pgid= -p "$pid" 2>/dev/null | tr -d ' ')"
  if [[ -n "$pgid" && "$pgid" == "$pid" ]]; then
    kill "-$sig" "-$pid" 2>/dev/null && return 0
  fi
  kill "-$sig" "$pid" 2>/dev/null || true
}

kill_tree() {          # kill_tree <pid> <name>
  local pid="$1" name="$2"
  [[ -n "$pid" && "$pid" =~ ^[0-9]+$ ]] || return 0
  kill -0 "$pid" 2>/dev/null || return 0
  kill_grp_or_pid "$pid" TERM
  local i
  for i in $(seq 1 40); do
    kill -0 "$pid" 2>/dev/null || { say "${c_dim}  · $name (pid $pid) 已退出${c_0}"; return 0; }
    sleep 0.15
  done
  warn "$name (pid $pid) 未响应 SIGTERM，SIGKILL"
  kill_grp_or_pid "$pid" KILL
}

# 按 /proc/<pid>/exe 的真实产物判断归属。
# 不用 `pkill -f <路径>`：命令行里提到同一路径的任何进程（编辑器、grep、调用本脚本的
# shell）都会被算进来，一 kill 就误伤。
self_chain() {
  local p=$$ out=" "
  while [[ -n "$p" && "$p" != "0" && "$p" != "1" ]]; do
    out+="$p "
    p="$(awk '{print $4}' "/proc/$p/stat" 2>/dev/null || echo 0)"
  done
  printf '%s' "$out"
}

cleanup() {
  [[ $cleanup_done -eq 1 ]] && return 0
  cleanup_done=1
  say ""
  say "${c_b}正在退出…${c_0}"
  local i
  for i in "${!PIDS[@]}"; do
    IFS='|' read -r pid name <<< "${PIDS[$i]}"
    kill_tree "$pid" "$name"
  done

  # 兜底：按 exe 精确匹配本项目产物（Go 服务 / 内核 chrome / Tauri 桌面壳）
  # 内核路径可能来自 WHORL_KERNEL 或 <home>/kernel（kernel install），
  # 只匹配 $ROOT/vendor 会漏掉这两类 —— 留下的 chrome 占着端口，下一轮起不来。
  local chain d pid exe cwd kb
  chain="$(self_chain)"
  for d in /proc/[0-9]*; do
    pid="${d#/proc/}"
    [[ "$chain" == *" $pid "* ]] && continue
    exe="$(readlink -f "$d/exe" 2>/dev/null || true)"
    [[ -n "$exe" ]] || continue
    kb=""
    if [[ -n "${KERNEL_BIN:-}" ]]; then
      kb="$(readlink -f "${KERNEL_BIN}" 2>/dev/null || true)"
    fi
    if [[ "$exe" == "$CORE_BIN" || "$exe" == "$kb" || "$exe" == "$ROOT"/vendor/*/chrome || "$exe" == "${DATA_DIR:-$ROOT/data}"/kernel/*/chrome ]]; then
      kill -TERM "$pid" 2>/dev/null || true
      continue
    fi
    if [[ "$exe" == "$DESKTOP_DIR"/* ]]; then
      kill -TERM "$pid" 2>/dev/null || true
    fi
  done

  sleep 0.8
  # 二次兜底：还没走的直接 KILL
  for d in /proc/[0-9]*; do
    pid="${d#/proc/}"
    [[ "$chain" == *" $pid "* ]] && continue
    exe="$(readlink -f "$d/exe" 2>/dev/null || true)"
    [[ -z "$exe" ]] && continue
    kb=""
    if [[ -n "${KERNEL_BIN:-}" ]]; then
      kb="$(readlink -f "${KERNEL_BIN}" 2>/dev/null || true)"
    fi
    [[ "$exe" == "$CORE_BIN" || "$exe" == "$kb" || "$exe" == "$ROOT"/vendor/*/chrome || "$exe" == "${DATA_DIR:-$ROOT/data}"/kernel/*/chrome ]] && kill -KILL "$pid" 2>/dev/null || true
  done

  rm -f "$PID_DIR"/*.pid 2>/dev/null || true
  say "${c_ok}已清理${c_0} ${c_dim}(服务 / 静态站 / 桌面壳 / 遗留内核)${c_0}"
}
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
trap cleanup EXIT

track() { PIDS+=("$1|$2"); printf '%s\n' "$1" > "$PID_DIR/$3.pid"; }

# ------------------------------------------------------------ 0. 内核就绪 --
if [[ ! -x "$CORE_BIN" ]]; then
  warn "找不到 $CORE_BIN，开始编译 Rust 后端（首次可能几分钟）"
  command -v cargo >/dev/null 2>&1 || die "缺少 cargo 工具链，且 target/{release,debug}/whorl 不存在"
  ( cd "$CORE" && cargo build --locked --release --bin whorl ) || die "cargo build 失败"
  CORE_BIN="$CORE/target/release/whorl"
  ok "编译完成: $CORE_BIN"
fi

# 内核路径**只问二进制**（whorl kernel path）：以前这里是 `ls "$ROOT"/vendor/*/chrome`，
# 而 Go 侧 ResolveKernel 另算一遍且写死了开发机绝对路径 —— 同一份 checkout 上
# 两边结论不一致（start.sh 报未找到，横幅打印一个别人机器上不存在的路径）。
# 现在 resolver 只有一份，"哪边说了算"这件事不再存在。
KERNEL_BIN="${WHORL_KERNEL:-}"
if [[ -z "$KERNEL_BIN" ]]; then
  KERNEL_BIN="$("$CORE_BIN" kernel path 2>/dev/null | tail -1 || true)"
fi
if [[ -n "$KERNEL_BIN" && -x "$KERNEL_BIN" ]]; then
  ok "内核 ${KERNEL_BIN}"
else
  KERNEL_BIN=""
  warn "未找到指纹内核 —— 指纹能力会退化（服务能起，verify 会大面积 FAIL）"
  warn "按 SETUP.md §二 放内核到 vendor/，或 whorl kernel install，或设 WHORL_KERNEL"
fi
KERNEL_VER="$( [[ -n "${KERNEL_BIN:-}" ]] && "$KERNEL_BIN" --version 2>/dev/null | head -1 || echo '未知')"
CORE_VER="$("$CORE_BIN" version 2>/dev/null | head -1 || echo 'whorl ?')"

API_KEY="$("$CORE_BIN" apikey --home "$DATA_DIR" 2>/dev/null | tail -1 || true)"
[[ -n "$API_KEY" ]] || die "读不到 api-key（$CORE_BIN apikey --home $DATA_DIR）"

# ---------------------------------------------------------------- 端口分配 --
API_PORT="$(pick_port "$API_PORT_WANT" 20)" || die "端口 $API_PORT_WANT..$((API_PORT_WANT+20)) 全被占用"
WEB_PORT="$(pick_port "$WEB_PORT_WANT" 20)" || die "端口 $WEB_PORT_WANT..$((WEB_PORT_WANT+20)) 全被占用"
[[ "$API_PORT" != "$API_PORT_WANT" ]] && warn "API 端口 $API_PORT_WANT 被占，顺延到 $API_PORT"
[[ "$WEB_PORT" != "$WEB_PORT_WANT" ]] && warn "Web 端口 $WEB_PORT_WANT 被占，顺延到 $WEB_PORT"

API_BASE="http://127.0.0.1:$API_PORT"

wait_http() {          # wait_http <url> <秒>
  local url="$1" secs="${2:-30}" i
  for (( i = 0; i < secs * 4; i++ )); do
    if curl -fsS -o /dev/null --max-time 2 "$url" 2>/dev/null; then return 0; fi
    sleep 0.25
  done
  return 1
}

start_serve() {        # 后台起 Go 服务；pid 写进全局 SERVE_PID
  : >"$LOG_DIR/serve.log"
  # 日志落盘前先过一遍脱敏：`whorl serve` 启动横幅会把 api-key 明文打到
  # stdout（这是给人看的 curl 提示），但日志文件不该留明文。
  # 脱敏跑在管道里，所以用 setsid bash -c 包一层：$! 是组长，kill 组能把
  # sed 和 whorl 一起收掉，不会留下没人管的 sed。
  setsid bash -c '"$0" serve --port "$1" --home "$2" 2>&1 | sed -u -E "s/(whorl)_[0-9a-f]{40,}/\1_****/g"' \
    "$CORE_BIN" "$API_PORT" "$DATA_DIR" >>"$LOG_DIR/serve.log" 2>&1 &
  SERVE_PID=$!
  track "$SERVE_PID" "Go 服务" serve
  wait_http "$API_BASE/health" 30 || { tail -20 "$LOG_DIR/serve.log" >&2; die "后端没起来，见 $LOG_DIR/serve.log"; }
}

print_banner() {
  local web_url="${1:-}"
  say ""
  say "${c_b}Whorl${c_0} ${c_dim}$CORE_VER${c_0}"
  say "  模式      ${c_b}$MODE${c_0}"
  say "  API       $API_BASE"
  say "  API Key   $API_KEY"
  [[ -n "$web_url" ]] && say "  Web 界面  $web_url"
  say "  数据目录  $DATA_DIR"
  if [[ -n "$KERNEL_BIN" ]]; then
    say "  内核      $KERNEL_BIN"
    say "  内核版本  $KERNEL_VER"
  else
    say "  内核      ${c_warn}未找到${c_0} ${c_dim}（服务能起，指纹能力退化）${c_0}"
    say "            ${c_dim}1) 按 SETUP.md §二 放到 $ROOT/vendor/ungoogled-chromium-<版本>-x86_64_linux/${c_0}"
    say "            ${c_dim}2) export WHORL_KERNEL=/绝对路径/chrome${c_0}"
    say "            ${c_dim}3) $CORE_BIN kernel install${c_0}"
  fi
  say "  日志      $LOG_DIR/"
  say "  停止      $ROOT/stop.sh"
  say ""
}

# ------------------------------------------------------------------- 模式 --
case "$MODE" in
  serve)
    say "${c_dim}前台运行 Rust 服务，Ctrl-C 退出${c_0}"
    print_banner
    export WHORL_WINDOWS_HEADFUL=0
    exec "$CORE_BIN" serve --port "$API_PORT" --home "$DATA_DIR"
    ;;

  web)
    if [[ ! -f "$UI_DIR/index.html" ]]; then
      command -v npm >/dev/null 2>&1 || die "缺少前端产物 $UI_DIR/index.html 且本机无 npm；请先安装 Node.js 后执行：npm --prefix app/ui install && npm --prefix app/ui run build"
      [[ -d "$UI_SRC_DIR/node_modules" ]] || die "缺少前端产物 $UI_DIR/index.html 且未安装前端依赖（$UI_SRC_DIR/node_modules 不存在）；请先执行：npm --prefix app/ui install && npm --prefix app/ui run build"
      say "未找到 $UI_DIR/index.html，自动执行 npm --prefix app/ui run build ..."
      npm --prefix "$UI_SRC_DIR" run build || die "前端构建失败（可手动执行 npm --prefix app/ui run build）"
      [[ -f "$UI_DIR/index.html" ]] || die "前端构建后仍未生成 $UI_DIR/index.html"
    fi
    # web 模式没有壳、不提供"看得见的浏览器窗口"，显式声明会话级无头，
    # 免得 store 里 `--headful-windows` 留下的 headless=false 又被捡起来。
    export WHORL_WINDOWS_HEADFUL=0
    start_serve
    command -v busybox >/dev/null 2>&1 || die "缺少 busybox（静态站点需要它）"
    : >"$LOG_DIR/web.log"
    setsid busybox httpd -f -p "127.0.0.1:$WEB_PORT" -h "$UI_DIR" >>"$LOG_DIR/web.log" 2>&1 &
    track "$!" "静态站" web
    wait_http "http://127.0.0.1:$WEB_PORT/index.html" 15 || die "静态站没起来（$LOG_DIR/web.log）"
    WEB_URL="http://127.0.0.1:$WEB_PORT/index.html?mock=0&base=$(printf '%s' "$API_BASE" | sed 's|:|%3A|g; s|/|%2F|g')&key=$API_KEY"
    print_banner "$WEB_URL"
    say "  ${c_ok}打开这个 URL 就是真后端数据${c_0} ${c_dim}（key/base 走 query，前端会存进 localStorage）${c_0}"
    say "  ${c_dim}干净地址（需在页面里手填 key）：http://127.0.0.1:$WEB_PORT/${c_0}"
    say ""
    say "${c_dim}Ctrl-C 结束${c_0}"
    wait -n || true
    ;;

  desktop)
    [[ -d "$DESKTOP_DIR" ]] || die "找不到 app/desktop-tauri 目录；改用 ./start.sh --web"

    DESKTOP_BIN=""
    for cand in \
      "$DESKTOP_DIR/src-tauri/target/release/Whorl" \
      "$DESKTOP_DIR/src-tauri/target/debug/Whorl"; do
      [[ -x "$cand" ]] && { DESKTOP_BIN="$cand"; break; }
    done
    if [[ -z "$DESKTOP_BIN" ]]; then
      warn "未找到统一可执行文件 Whorl（先 npm --prefix app/ui run build && cargo build --release --manifest-path app/desktop-tauri/src-tauri/Cargo.toml --features tauri/custom-protocol）；回退到独立 whorl 的 Web 控制台"
      MODE="web"
      # 重新进入 web 分支（独立后端 + 静态站）
      if [[ ! -f "$UI_DIR/index.html" ]]; then
        command -v npm >/dev/null 2>&1 || die "缺少前端产物 $UI_DIR/index.html 且本机无 npm；请先安装 Node.js 后执行：npm --prefix app/ui install && npm --prefix app/ui run build"
        [[ -d "$UI_SRC_DIR/node_modules" ]] || die "缺少前端产物 $UI_DIR/index.html 且未安装前端依赖；请先执行：npm --prefix app/ui install && npm --prefix app/ui run build"
        npm --prefix "$UI_SRC_DIR" run build || die "前端构建失败"
      fi
      export WHORL_WINDOWS_HEADFUL=0
      start_serve
      command -v busybox >/dev/null 2>&1 || die "缺少 busybox（静态站点需要它）"
      : >"$LOG_DIR/web.log"
      setsid busybox httpd -f -p "127.0.0.1:$WEB_PORT" -h "$UI_DIR" >>"$LOG_DIR/web.log" 2>&1 &
      track "$!" "静态站" web
      wait_http "http://127.0.0.1:$WEB_PORT/index.html" 15 || die "静态站没起来（见 $LOG_DIR/web.log）"
      WEB_URL="http://127.0.0.1:$WEB_PORT/index.html?mock=0&base=$(printf '%s' "$API_BASE" | sed 's|:|%3A|g; s|/|%2F|g')&key=$API_KEY"
      print_banner "$WEB_URL"
      say "  ${c_ok}打开这个 URL 就是真后端数据${c_0}"
      say ""
      say "${c_dim}Ctrl-C 结束${c_0}"
      wait -n || true
      exit 0
    fi

    # 统一 Whorl 默认进入桌面模式；后端由壳以自身镜像的 CLI 模式（Whorl CLI serve --ipc ...）拉起，
    # 不再需要 WHORL_BIN，也不传入独立后端。
    export WHORL_HOME="$DATA_DIR"
    : >"$LOG_DIR/desktop.log"
    # setsid --wait 很关键：不带 -w 时 setsid 会 fork 后立刻退出，捕获到的 $!
    # 是一个已经结束的壳 pid —— 随后的 wait 立即返回，脚本会误以为窗口关了，
    # 直接进 cleanup 把刚起来的后端和窗口全杀掉。带 -w 后 $! 与桌面壳同寿。
    ( cd "$ROOT" && exec setsid --wait "$DESKTOP_BIN" \
        >>"$LOG_DIR/desktop.log" 2>&1 ) &
    DESKTOP_PID=$!
    track "$DESKTOP_PID" "Whorl 桌面" desktop

    # 桌面模式的私有 IPC 端点（不开放回环 HTTP 端口），健康检查由壳在内部完成；这里只确认壳仍存活。
    sleep 2
    kill -0 "$DESKTOP_PID" 2>/dev/null || { tail -30 "$LOG_DIR/desktop.log" >&2; die "Whorl 桌面模式提前退出，见 $LOG_DIR/desktop.log"; }

    print_banner "（桌面窗口内，内嵌前端）"
    say "  ${c_ok}Whorl 桌面模式${c_0} pid $DESKTOP_PID ${c_dim}（内嵌后端经私有 IPC 通信）${c_0}"
    say "${c_dim}日志: $LOG_DIR/desktop.log${c_0}"
    say "${c_dim}CLI 模式: \"$DESKTOP_BIN\" CLI --help${c_0}"
    say ""
    say "${c_dim}关窗或 Ctrl-C 结束${c_0}"
    wait "$DESKTOP_PID" 2>/dev/null || true
    ;;
esac
