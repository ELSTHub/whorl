#!/bin/bash
# acc3-drive.sh —— 环境驱动的薄封装：用 createTarget 开页、等待、读数、收集信标。
# 只用 acc3probe 这一个自建工具，不复用被测项目任何代码。
set -uo pipefail
P="${WHORL_ROOT:-$(pwd)}/app/probe3/tool/acc3probe"
B="${WHORL_ROOT:-$(pwd)}/logs/acc3/beacons.log"

open() { $P openurl -port "$1" -url "$2" | jq -r .targetId; }
targets() { $P targets -port "$1"; }
readall() { $P read -port "$1" -type "$2" -timeout "${3:-8}"; }
nav() { $P nav -port "$1" -match "$2" -url "$3" -settle "${4:-1.5}"; }
click() { $P click -port "$1" -match "$2" -sel "$3" -n "${4:-1}"; }
closeall() { $P close -port "$1"; }

waitfor() { # waitfor port urlfrag seconds
  local p=$1 frag=$2 secs=${3:-10} i
  for i in $(seq 1 $((secs * 4))); do
    if $P targets -port "$p" 2>/dev/null | grep -q -- "$frag"; then return 0; fi
    sleep 0.25
  done
  return 1
}

beacons() { tail -n "${1:-100}" "$B" 2>/dev/null; }
