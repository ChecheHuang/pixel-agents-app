#!/usr/bin/env bash
# 產出 Windows 兩種發行檔到 dist-windows/：
#   <productName>_<版本>_x64-setup.exe     安裝版（Tauri NSIS）
#   <productName>_<版本>_x64-portable.exe  免安裝版（單一 exe，輔助程式與 server 的前端、hook 程式都內嵌）
# 四階段：先編 claude-shim / pixel-agents-mcp，再打包 server 要的前端與 hook 程式（scripts/build-server-bundle.py），
# 最後編主程式並用 PA_EMBED_DIR、PA_SERVER_BUNDLE_ZIP 把它們內嵌（見 build.rs）。
# 安裝版與免安裝版用同一支主程式，所以 NSIS 只需要打包主程式。
#
# 前端：預設從子模組 pixel-agents/ 建（npm ci && npm run package，產出 pixel-agents/dist）。
# 已經有建好的 dist 時可以設 PA_FRONTEND_DIST=<dist 資料夾> 跳過建置（要有 webview/index.html 與 assets/）。
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
release_dir="$target_dir/release"
embed_dir="$target_dir/embed"
out_dir="$root/dist-windows"

# 用 node 讀 tauri.conf.json，避免寫死名稱／版本（打包的機器本來就要有 Node 建前端）
read -r product version < <(node -e 'const c=require("./tauri.conf.json");console.log(c.productName+" "+c.version)')

echo "== 1/4 編輔助程式 =="
cargo build --release --bin claude-shim --bin pixel-agents-mcp
mkdir -p "$embed_dir"
cp "$release_dir/claude-shim.exe" "$release_dir/pixel-agents-mcp.exe" "$embed_dir/"

echo "== 2/4 打包 server 的前端與 hook 程式 =="
if [ -n "${PA_FRONTEND_DIST:-}" ]; then
  frontend_dist="$PA_FRONTEND_DIST"
  echo "用現成的前端：$frontend_dist"
else
  [ -f "$root/pixel-agents/package.json" ] || { echo "子模組 pixel-agents/ 是空的：先 git submodule update --init，或設 PA_FRONTEND_DIST" >&2; exit 1; }
  (cd "$root/pixel-agents" && npm ci && npm run package)
  frontend_dist="$root/pixel-agents/dist"
fi
[ -f "$frontend_dist/webview/index.html" ] && [ -d "$frontend_dist/assets" ] \
  || { echo "$frontend_dist 不是建好的前端（要有 webview/index.html 與 assets/）" >&2; exit 1; }
cargo build --release -p pixel-agents-server --bin pixel-agents-hook
server_bundle="$embed_dir/server-bundle.zip"
"${PYTHON:-python}" scripts/build-server-bundle.py --dist "$frontend_dist" --hook "$release_dir/pixel-agents-hook.exe" --out "$server_bundle"

echo "== 3/4 編主程式並打包 NSIS（內嵌輔助程式與 server 的檔案）=="
export PA_EMBED_DIR="$embed_dir"
export PA_SERVER_BUNDLE_ZIP="$server_bundle"
npx --yes @tauri-apps/cli@2 build --bundles nsis

echo "== 4/4 整理成品 =="
mkdir -p "$out_dir"
# 只拿這個版本的安裝檔：bundle/nsis 裡會留著舊版本的安裝檔，用萬用字元挑第一個會拿到舊的
setup="$release_dir/bundle/nsis/${product}_${version}_x64-setup.exe"
[ -f "$setup" ] || { echo "找不到 $setup" >&2; exit 1; }
cp "$setup" "$out_dir/${product}_${version}_x64-setup.exe"
cp "$release_dir/pixel-agents-app.exe" "$out_dir/${product}_${version}_x64-portable.exe"

ls -l "$out_dir"
echo "完成：$out_dir"
