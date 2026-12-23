# 工坊的前端畫面

辦公室、終端機、側欄這些畫面（React＋Vite）。工坊的 Rust 後端（`crates/server`）把建好的 `dist/` 送給主視窗。

## 來源與授權

這個資料夾原本是 [pixel-agents](https://github.com/pixel-agents-hq/pixel-agents)（MIT 授權）的 fork
[ChecheHuang/pixel-agents](https://github.com/ChecheHuang/pixel-agents) 的 `workshop/extension-api` 分支，
2026-12-23 從 commit `2c2b9b3`（版本 `1.6.0-workshop.3`）搬進這個 repo，之後不再追上游。

- 只搬了畫面（`webview-ui/`）、畫面與素材共用的程式（`core/src/`）、lint 規則與素材。
- 沒搬：Node 後端（`server/`，已由 `crates/server` 取代）、VS Code 擴充套件（`adapters/`）、e2e 測試、上游的文件與發布腳本。
- 原作者的授權與版權聲明在 `LICENSE`，要保留。搬進來之前的修改歷史在上面那個 fork。

## 指令（都在這個資料夾跑）

| 指令 | 做什麼 |
| --- | --- |
| `npm ci` | 第一次或 `package-lock.json` 變了之後安裝套件 |
| `npm run build` | 型別檢查＋建置，產出 `dist/webview`（畫面）與 `dist/assets`（素材） |
| `npm test` | 單元測試 |
| `npm run lint`、`npm run format:check` | 檢查寫法與排版 |

開發版的工坊直接讀 `dist/`；發布版由 `scripts/build-windows.sh` 建好後內嵌進執行檔。
