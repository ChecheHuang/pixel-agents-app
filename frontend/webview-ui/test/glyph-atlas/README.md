# 字形貼圖頁合併的回歸測試

驗 `src/terminal/gpuRenderer.ts` 的「合併後換一份新的字形快取」。要有 Chrome 或 Edge（可用 `CHROME_PATH` 指定），不在 `npm test` 裡，要自己跑：

```
cd frontend/webview-ui
npm run test:glyphs
```

約一分鐘。它把 `page.js` 連同真正的 `gpuRenderer.ts` 打包，在無頭瀏覽器開兩個共用字形快取的終端機，對其中一個灌兩萬個不同的中文字（字級 26px，等於 13px 放在 2 倍螢幕），跑兩次：

- **工坊的 gpuRenderer**：要全部守住才算通過。畫面跟清掉快取重畫的一模一樣、只改一列不會整面重算、貼圖不超過 32 MB、讀到舊貼圖的格數不超過「合併次數 × 終端機數」。
- **只用 xterm**：不影響通過與否，只回報上游的問題還在不在。三個都沒出現時，就可以拿掉 `gpuRenderer.ts` 的繞路。

## 在別的瀏覽器引擎跑

設 `GLYPH_EXTERNAL_PORT=<埠>` 就不自己開瀏覽器，改成在那個埠等別人來開 `/?mode=fix`，只驗工坊的 gpuRenderer。`scripts/smoke-mac.sh` 用它在 Mac 版的內建瀏覽器（WebKit，跟主畫面同一個引擎）裡跑一次。

## 什麼時候跑

- 升級 `@xterm/xterm` 或 `@xterm/addon-webgl` 之後。
- 改了 `gpuRenderer.ts` 掛、卸 renderer 的流程之後。

## 背景（2026-12-28，xterm 5.5＋addon-webgl 0.18）

字形貼圖頁用完時 xterm 會把四頁合併成一頁，之後：

1. 只用版本號判斷貼圖要不要重傳給 GPU，換了位置但版本號一樣的頁不會重傳，字去讀舊貼圖的格子（畫成別的字）。
2. 每一格都整面重算，不會恢復。
3. 合併出來的大貼圖頁只增不減。

測試頁會讀 xterm 的私有欄位（`_renderer`、`_glyphRenderer`、`_charAtlas`）來數這些事；升級後欄位改名的話測試會直接出錯，要跟著改。
