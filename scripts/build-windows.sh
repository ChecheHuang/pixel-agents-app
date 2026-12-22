#!/usr/bin/env bash
# 產出 Windows 兩種發行檔到 dist-windows/：
#   <productName>_<版本>_x64-setup.exe     安裝版（Tauri NSIS）
#   <productName>_<版本>_x64-portable.exe  免安裝版（單一 exe，輔助程式與 Node.js 執行環境內嵌）
# 五階段：先編 claude-shim / pixel-agents-mcp，再打包內附的 Node.js 加 pixel-agents（scripts/build-runtime.py），
# 再打包內建 Rust server 要的前端與 hook 程式（scripts/build-server-bundle.py），
# 最後編主程式並用 PA_EMBED_DIR、PA_RUNTIME_ZIP、PA_SERVER_BUNDLE_ZIP 把它們內嵌（見 build.rs）。
# 安裝版與免安裝版用同一支主程式，所以 NSIS 只需要打包主程式。
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
release_dir="$target_dir/release"
embed_dir="$target_dir/embed"
out_dir="$root/dist-windows"

# 用 node 讀 tauri.conf.json，避免寫死名稱／版本
read -r product version < <(node -e 'const c=require("./tauri.conf.json");console.log(c.productName+" "+c.version)')

echo "== 1/5 編輔助程式 =="
cargo build --release --bin claude-shim --bin pixel-agents-mcp
mkdir -p "$embed_dir"
cp "$release_dir/claude-shim.exe" "$release_dir/pixel-agents-mcp.exe" "$embed_dir/"

echo "== 2/5 打包內附的 Node.js 與 pixel-agents =="
"${PYTHON:-python}" scripts/build-runtime.py --platform win32-x64 --out "$embed_dir/runtime.zip"

# 內建 server 暫時只在 PIXEL_AGENTS_BACKEND=rust 時用（docs/takeover-node-removal.md）。
# 前端用子模組建好的 dist：上一步從子模組 npm pack 時會順便建出來。子模組沒抓下來就沒有 dist，
# 這時略過（Node 版照常打包），只是這一版設了 PIXEL_AGENTS_BACKEND=rust 會顯示找不到前端
echo "== 3/5 打包內建 server 的前端與 hook 程式 =="
fork_dist="$root/pixel-agents/dist"
server_bundle="$embed_dir/server-bundle.zip"
rm -f "$server_bundle"
if [ -f "$fork_dist/webview/index.html" ] && [ -d "$fork_dist/assets" ]; then
  cargo build --release -p pixel-agents-server --bin pixel-agents-hook
  "${PYTHON:-python}" scripts/build-server-bundle.py --dist "$fork_dist" --hook "$release_dir/pixel-agents-hook.exe" --out "$server_bundle"
  export PA_SERVER_BUNDLE_ZIP="$server_bundle"
else
  echo "⚠️ 找不到 $fork_dist（子模組沒抓下來？），這一版不內嵌內建 server 的檔案" >&2
fi

echo "== 4/5 編主程式並打包 NSIS（內嵌輔助程式、執行環境與內建 server 的檔案）=="
export PA_EMBED_DIR="$embed_dir"
export PA_RUNTIME_ZIP="$embed_dir/runtime.zip"
npx --yes @tauri-apps/cli@2 build --bundles nsis

echo "== 5/5 整理成品 =="
mkdir -p "$out_dir"
# 只拿這個版本的安裝檔：bundle/nsis 裡會留著舊版本的安裝檔，用萬用字元挑第一個會拿到舊的
setup="$release_dir/bundle/nsis/${product}_${version}_x64-setup.exe"
[ -f "$setup" ] || { echo "找不到 $setup" >&2; exit 1; }
cp "$setup" "$out_dir/${product}_${version}_x64-setup.exe"
cp "$release_dir/pixel-agents-app.exe" "$out_dir/${product}_${version}_x64-portable.exe"

# 內嵌確認：免安裝版要比主程式本身大過兩支輔助程式的總和的量級，且含 MCP 的字串標記
ls -l "$out_dir"
echo "完成：$out_dir"
