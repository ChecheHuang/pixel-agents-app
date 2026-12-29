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

newest_shot() { ls -t "$data"/screenshots/*.png | head -1; }

# 圖最上面與最下面中間那一點的顏色：截圖「成功」但全白的情況只有看顏色才抓得到
colors_of() { # <png>
  sips -s format bmp "$1" --out "$out/check.bmp" > /dev/null
  python3 - "$out/check.bmp" << 'PY'
import struct, sys
data = open(sys.argv[1], 'rb').read()
start, = struct.unpack_from('<I', data, 10)
width, height, _, bits = struct.unpack_from('<iiHH', data, 18)
step = bits // 8
stride = (width * step + 3) // 4 * 4
def name(row):
    at = start + (row if height < 0 else abs(height) - 1 - row) * stride + width // 2 * step
    blue, green, red = data[at:at + 3]
    return 'red' if red > 180 > max(green, blue) else 'blue' if blue > 180 > max(green, red) else f'rgb({red},{green},{blue})'
print(name(2), name(abs(height) - 3))
PY
  rm -f "$out/check.bmp"
}

expect() { # <說明> <實際> <應該>
  [ "$2" = "$3" ] || { echo "$1 是「$2」，應該是「$3」"; exit 1; }
  echo "OK：$1 $2"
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
expect "可視範圍截圖的顏色" "$(colors_of "$(newest_shot)")" "red red"
sleep 1
mcp browser_screenshot '{"full_page":true}'
full=$(newest_shot)
expect "整頁截圖的高度" "$(sips -g pixelHeight "$full" | awk '/pixelHeight/ {print $2}')" "$page_height"
expect "整頁截圖的顏色" "$(colors_of "$full")" "red blue"

# Mac 版做不到的工具（桌面操作等）不列出來，硬叫要講清楚原因
if mcp desktop_help '{}'; then
  echo "desktop_help 在 Mac 上不該能用"
  exit 1
fi
grep -q "只有 Windows 版" "$out/last.txt" || { echo "desktop_help 沒有說明是 Windows 才有"; exit 1; }
echo "OK：Mac 做不到的工具有講清楚"

# 終端機的字形貼圖（frontend/webview-ui/test/glyph-atlas）：用內建瀏覽器開，它跟主畫面是同一個 WebKit。
# 先只留紀錄不擋打包：這台機器的 WebKit 跑不跑得動 WebGL、結果穩不穩，還在觀察
glyph_port=8766
# 下面會換資料夾，輸出檔要用絕對路徑
glyph_log="$(cd "$out" && pwd)/glyph-atlas.txt"
(cd "$repo/frontend/webview-ui" && GLYPH_EXTERNAL_PORT=$glyph_port node test/glyph-atlas/run.mjs > "$glyph_log" 2>&1) &
glyph_run=$!
if wait_for "字形測試頁" 90 curl -sf "http://127.0.0.1:$glyph_port/"; then
  mcp browser_open "{\"url\":\"http://127.0.0.1:$glyph_port/?mode=fix\",\"browser\":1}" || true
fi
if wait "$glyph_run"; then
  echo "OK：字形貼圖測試通過"
else
  echo "字形貼圖測試沒過（先不擋）"
fi
cat "$glyph_log" || true
mcp browser_screenshot '{}' || true
cp "$(newest_shot)" "$out/glyph-atlas.png" || true

pgrep -f "工坊.app/Contents/MacOS/pixel-agents-app" > /dev/null || { echo "工坊已經不在了"; exit 1; }
echo "OK：工坊還活著"
