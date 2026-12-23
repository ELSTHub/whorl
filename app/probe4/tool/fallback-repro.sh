#!/usr/bin/env bash
# fallback-repro.sh —— 兜底路径失效的独立复现（不依赖被测项目任何测试）
#
# 结论口径：
#   1) 裸内核基线 = canvas 38861867 / screen 800x600（本轮实测，见 logs/acc4）
#   2) 关掉扩展后，外部 createTarget 开出的首文档若仍是基线值且永不恢复 → 兜底失效
#   3) "关掉扩展"用不可创建目录破坏 whorl-inject-ext（不需要改项目代码/参数）
set -uo pipefail
ROOT="${WHORL_ROOT:-$(pwd)}"
P=$ROOT/app/probe4/tool/acc4probe
API=http://127.0.0.1:52900
KEY=$(grep -oE 'Bearer (whorl_|whorl_)[0-9a-f]+' $ROOT/logs/acc4/serve-52900.log | head -1 | awk '{print $2}')
api(){ curl -s -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json' "$@"; }
J='JSON.stringify({whorl:!!(window.__fpv1__&&window.__fpv1__.applied),canvas:(function(){var c=document.createElement("canvas");c.width=220;c.height=64;var x=c.getContext("2d");x.fillStyle="#f60";x.fillRect(0,0,220,64);x.fillStyle="#069";x.fillRect(11,7,83,31);var d=x.getImageData(0,0,220,64).data,h=0x811c9dc5;for(var i=0;i<d.length;i++){h^=d[i];h=Math.imul(h,0x01000193)>>>0;}return h.toString(16)})(),screen:[screen.width,screen.height],href:location.href})'

ID=$(api $API/windows | jq -r '.items[]|select(.name=="acc4-fb2")|.id')
echo "env=$ID port=$($P targets 9301 >/dev/null 2>&1 && echo 9301)"
for i in 1 2 3; do
  echo "--- run $i ---"
  R=$($P newdoc 9301 "http://127.0.0.1:8899/probe.html?via=repro$i" "$J")
  echo "  immediate : $R"
  T=$(echo "$R" | jq -r .targetId)
  sleep 4
  echo "  after 4s  : $($P evalt 9301 "$T" "$J")"
done
