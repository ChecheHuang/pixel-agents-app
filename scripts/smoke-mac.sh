#!/usr/bin/env bash
# Mac 冒煙測試（build-macos.yml 在打包後跑）：真的把 dmg 裝起來、開工坊，用內建瀏覽器截圖。
# 用法：scripts/smoke-mac.sh <dmg> <放截圖與 log 的資料夾>。會覆蓋 /Applications/工坊.app，不要在自己的電腦上跑。
set -euo pipefail

dmg=$1
out=$2
app="/Applications/工坊.app"
data="$HOME/Library/Application Support/pixel-agents-app"
repo=$(cd "$(dirname "$0")/.." && pwd)
page_height=3000
mkdir -p "$out"

collect() {
  screencapture -x "$out/desktop.png" || true
  cp "$data"/workshop*.log "$out/" 2>/dev/null || true
  cp "$data"/screenshots/*.png "$out/" 2>/dev/null || true
}
trap collect EXIT

wait_for() { # <說明> <秒數> <指令...>
  local what=$1 left=$2
  shift 2
  until "$@" > /dev/null 2>&1; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || { echo "等不到：$what"; return 1; }
    sleep 1
  done
  echo "OK：$what"
}

mcp() { # <工具> <JSON>
  NOAUTO=1 PA_MCP_EXE="$app/Contents/MacOS/pixel-agents-mcp" node "$repo/.claude/skills/verify-dev-build/scripts/mcp.js" "$1" "$2" | tee "$out/last.txt"
  grep -q 'isError = true' "$out/last.txt" && return 1
  return 0
}

mount=$(mktemp -d)
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$dmg" > /dev/null
rm -rf "$app"
ditto "$mount/工坊.app" "$app"
hdiutil detach "$mount" > /dev/null

open "$app"
wait_for "後端開始服務" 60 curl -sf -o /dev/null http://127.0.0.1:3100/
wait_for "瀏覽器的控制埠" 30 test -s "$data/browser-control.json"
wait_for "log 檔有寫" 10 grep -q "啟動" "$data/workshop.log"
# 主畫面載入完才接得了內建瀏覽器
sleep 10

# 上面紅、下面藍，高度固定：看得出整頁有沒有接對
site=$(mktemp -d)
printf '<!doctype html><meta charset="utf-8"><title>smoke</title><body style="margin:0"><div style="height:%spx;background:#f00"></div><div style="height:%spx;background:#00f"></div>' \
  $((page_height / 2)) $((page_height / 2)) > "$site/index.html"
python3 -m http.server 8765 --bind 127.0.0.1 --directory "$site" > /dev/null 2>&1 &
wait_for "測試頁" 10 curl -sf http://127.0.0.1:8765/

mcp browser_open '{"url":"http://127.0.0.1:8765/"}'
sleep 3
mcp browser_screenshot '{}'
sleep 1
mcp browser_screenshot '{"full_page":true}'
full=$(ls -t "$data"/screenshots/*.png | head -1)
height=$(sips -g pixelHeight "$full" | awk '/pixelHeight/ {print $2}')
[ "$height" = "$page_height" ] || { echo "整頁截圖高 $height，應該是 $page_height"; exit 1; }
echo "OK：整頁截圖高 $height"
pgrep -f "工坊.app/Contents/MacOS/pixel-agents-app" > /dev/null || { echo "工坊已經不在了"; exit 1; }
echo "OK：工坊還活著"
