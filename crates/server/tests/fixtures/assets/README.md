# 素材的比對資料（assets 區塊）

Rust 版的素材訊息要跟 Node 版（`assetLoader.ts`＋`assetReload.ts`＋pngjs）的 `JSON.stringify` 結果逐位元組相同。
這裡放一份小素材資料夾和 Node 版對它的輸出雜湊，`cargo test -p pixel-agents-server assets` 會比對。

| 檔案 | 內容 |
| --- | --- |
| `bundled/` | 當作內建 dist：真素材的子集（地板 RGB／調色盤、牆、兩張地毯、PC／BIN／SOFA 家具、Claudio 寵物、預設版面），加上各種色彩型態與位元深度（1／2／4／16 位元灰階、灰階＋alpha、RGB、RGBA、調色盤＋tRNS）、壞檔（截斷、CRC 錯、adler32 錯、沒有 IEND、不認得的 chunk、檔尾多餘位元組）、尺寸不符、manifest 的各種邊界情況 |
| `external/` | 當作外部素材資料夾：`char_N.png`（128 寬、112 寬舊格式、壞檔、太小）、外部寵物、蓋掉內建同 id 的家具 |
| `node-reference.json` | Node 版對 `bundled/`＋外部資料夾清單 `[external, does-not-exist]` 產生的六則訊息的 sha256 與長度（UTF-16 單位）、預設版面的雜湊 |
| `node-reference-dist.json` | Node 版對完整真素材（`pixel-agents/dist`，子模組 681f007）的同樣資料；`real_dist_matches_node` 測試（`#[ignore]`）用 |
| `tools/make-fixture.mjs` | 重建 `bundled/`、`external/` |
| `tools/node-reference.mts` | 用 Node 版的載入器算參考值 |

## 重新產生

在 pixel-agents 的工作目錄（要先 `npm install`、`npm run build` 出 `dist/assets`）：

```bash
FIX=<工坊>/crates/server/tests/fixtures/assets
node $FIX/tools/make-fixture.mjs . $FIX
# 家目錄指到暫存資料夾，免得載入器讀到真的 ~/.pixel-agents
HOME=/tmp/pa-home USERPROFILE=/tmp/pa-home npx tsx $FIX/tools/node-reference.mts . $FIX/bundled $FIX/external $FIX/does-not-exist > ref.txt
# 輸出最後那段 JSON 就是參考值（前面是載入器的 log），拿掉 loadMs、serializeMs 後存成 node-reference.json
```

真素材：`npx tsx $FIX/tools/node-reference.mts . ./dist`，存成 `node-reference-dist.json`，然後

```bash
PIXEL_AGENTS_ASSETS_DIR=<pixel-agents>/dist cargo test -p pixel-agents-server real_dist -- --ignored --nocapture
```

加 `--dump <資料夾>` 會把每則訊息的完整 JSON 寫出來，比對不過時拿來 diff。
