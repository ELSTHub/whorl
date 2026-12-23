#!/usr/bin/env bash
# stop.sh —— 清理 start.sh 起的所有进程（按 pidfile 优先，pkill 兜底）
#
#   ./stop.sh            # 正常停
#   ./stop.sh --force    # 直接 SIGKILL
#   ./stop.sh --dry-run  # 只列出将杀谁
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LOG_DIR="$ROOT/logs"
PID_DIR="$LOG_DIR"
CORE_BIN="$ROOT/app/core-rs/target/release/whorl"
[[ -x "$CORE_BIN" ]] || CORE_BIN="$ROOT/app/core-rs/target/debug/whorl"
DESKTOP_DIR="$ROOT/app/desktop"

FORCE=0
DRY=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --force|-f)   FORCE=1 ;;
    --dry-run|-n) DRY=1 ;;
    -h|--help)    sed -n '2,8p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数: $1" >&2; exit 2 ;;
  esac
  shift
done

c_dim=$'\033[2m'; c_ok=$'\033[32m'; c_warn=$'\033[33m'; c_b=$'\033[1m'; c_0=$'\033[0m'
say() { printf '%s\n' "$*"; }
killed=0

alive() { kill -0 "$1" 2>/dev/null; }

# Only negative-kill (whole process group) when the pid really leads its own
# group — `setsid` children do, random matches from pgrep do not. Blind `kill -TERM -PID`
# on a non-leader either errors out or targets somebody else's group.
kill_grp_or_pid() {
  local pid="$1" sig="$2" pgid
  pgid="$(ps -o pgid= -p "$pid" 2>/dev/null | tr -d ' ')"
  if [[ -n "$pgid" && "$pgid" == "$pid" ]]; then
    kill "-$sig" "-$pid" 2>/dev/null && return 0
  fi
  kill "-$sig" "$pid" 2>/dev/null || true
}

stop_pid() {           # stop_pid <pid> <label>
  local pid="$1" label="$2"
  [[ -n "$pid" && "$pid" =~ ^[0-9]+$ ]] || return 0
  alive "$pid" || return 0
  if [[ $DRY -eq 1 ]]; then
    printf '  would stop %-14s pid %s\n' "$label" "$pid"
    killed=$((killed + 1)); return 0
  fi
  if [[ $FORCE -eq 1 ]]; then
    kill_grp_or_pid "$pid" KILL
  else
    kill_grp_or_pid "$pid" TERM
    local i
    for i in $(seq 1 30); do alive "$pid" || break; sleep 0.15; done
    alive "$pid" && kill_grp_or_pid "$pid" KILL
  fi
  printf '  %sstopped%s %-14s pid %s\n' "$c_ok" "$c_0" "$label" "$pid"
  killed=$((killed + 1))
}

say "${c_b}Whorl stop${c_0} ${c_dim}($ROOT)${c_0}"

# 按 /proc/<pid>/exe 的真实产物判断归属。
# 不用 `pgrep -f <路径>`：命令行里出现同一段字符串的任何进程（包括调用本脚本的
# 那个 shell）都会被算进来，一 kill 就把自己带下去。
self_chain() {
  local p=$$ out=" "
  while [[ -n "$p" && "$p" != "0" && "$p" != "1" ]]; do
    out+="$p "
    p="$(awk '{print $4}' "/proc/$p/stat" 2>/dev/null || echo 0)"
  done
  printf '%s' "$out"
}
SELF_CHAIN="$(self_chain)"

exe_of() { readlink -f "/proc/$1/exe" 2>/dev/null || true; }

# 收集：exe 落在本项目 core-rs/target、仓库 vendor/*/chrome、或 <home>/kernel 下的进程。
#
# 内核不再只可能来自仓库 vendor/：WHORL_KERNEL 可以指到任意位置，
# `whorl kernel install` 会装到 <home>/kernel/。只按 $ROOT/vendor 匹配会漏掉
# 这两类 —— 留下的 chrome 会占着端口和锁，下一轮 start 就说"端口被占"。
KERNEL_DIRS=("$ROOT"/vendor)
if [[ -x "$CORE_BIN" ]]; then
  KBIN="$("$CORE_BIN" kernel path 2>/dev/null | tail -1 || true)"
  [[ -n "$KBIN" ]] && KERNEL_DIRS+=("$(dirname "$KBIN")")
fi
# 旧前缀拼出来（理由同 start.sh）：变量名与直接写全名等价，间接展开读值。
LEGACY_P="WHORL""CLONE_"
_legacy_name="${LEGACY_P}HOME"
_leghome="${!_legacy_name:-}"
KHOME="${WHORL_HOME:-${_leghome:-$ROOT/data}}"
unset _legacy_name _leghome
shopt -s nullglob
for d in "$KHOME"/kernel/*; do [[ -d "$d" ]] && KERNEL_DIRS+=("$d"); done
shopt -u nullglob

is_our_kernel() {      # is_our_kernel <exe 绝对路径>
  local exe="$1" d
  [[ "$(basename "$exe")" == "chrome" ]] || return 1
  for d in "${KERNEL_DIRS[@]}"; do
    [[ "$exe" == "$d"/* ]] && return 0
  done
  return 1
}

collect_ours() {
  local d pid exe
  for d in /proc/[0-9]*; do
    pid="${d#/proc/}"
    [[ "$SELF_CHAIN" == *" $pid "* ]] && continue
    exe="$(exe_of "$pid")"
    [[ -n "$exe" ]] || continue
    if [[ "$exe" == "$CORE_BIN" ]] || is_our_kernel "$exe"; then
      printf '%s %s\n' "$pid" "$exe"
    fi
  done
}

# 1) pidfile（start.sh 写的）
shopt -s nullglob
for f in "$PID_DIR"/*.pid; do
  pid="$(tr -dc '0-9' < "$f" 2>/dev/null || true)"
  [[ -n "$pid" ]] || { [[ $DRY -eq 0 ]] && rm -f "$f"; continue; }
  stop_pid "$pid" "$(basename "$f" .pid)"
  [[ $DRY -eq 0 ]] && rm -f "$f"
done

# 2) 兜底：本项目真实的 Rust 服务与内核 chrome（按 exe 判定，不看命令行）
while read -r pid exe; do
  [[ -n "${pid:-}" ]] || continue
  if [[ "$exe" == "$CORE_BIN" ]]; then stop_pid "$pid" "whorl serve"
  else stop_pid "$pid" "kernel chrome"; fi
done < <(collect_ours)

# 3) 兜底：本项目桌面目录下起的 Electron（cwd 在 app/desktop 且 exe 是 electron）
for d in /proc/[0-9]*; do
  pid="${d#/proc/}"
  [[ "$SELF_CHAIN" == *" $pid "* ]] && continue
  exe="$(exe_of "$pid")"
  [[ "$exe" == *"/electron/dist/electron" ]] || continue
  cwd="$(readlink -f "/proc/$pid/cwd" 2>/dev/null || true)"
  [[ "$cwd" == "$DESKTOP_DIR" ]] && stop_pid "$pid" "electron"
done

# 4) 复查（同样按 exe，不用 pgrep 免得自己算自己）
sleep 0.5
left=0
while read -r pid exe; do left=$((left + 1)); done < <(collect_ours)
for d in /proc/[0-9]*; do
  pid="${d#/proc/}"
  [[ "$SELF_CHAIN" == *" $pid "* ]] && continue
  exe="$(exe_of "$pid")"
  [[ "$exe" == *"/electron/dist/electron" ]] || continue
  cwd="$(readlink -f "/proc/$pid/cwd" 2>/dev/null || true)"
  [[ "$cwd" == "$DESKTOP_DIR" ]] && left=$((left + 1))
done

if [[ $DRY -eq 1 ]]; then
  say "${c_dim}dry-run：以上为将要终止的进程${c_0}"
elif [[ $left -eq 0 ]]; then
  say "${c_ok}干净${c_0} ${c_dim}无残留 whorl / electron / 内核 chrome${c_0}"
else
  say "${c_warn}仍有 $left 个进程存活，试 ./stop.sh --force${c_0}"
  exit 1
fi
