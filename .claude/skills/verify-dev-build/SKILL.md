---
name: verify-dev-build
description: 工坊（pixel-agents-app）改完功能後，自己開開發版並叫裡面的 agent 做事來完整驗收，不用請使用者手動測。使用時機：改完 Rust／前端 JS／MCP 工具（交接、send_to_agent、卡片徽章與對話框、browser_* 工具、LINE 遙控）要驗收時；使用者說「自己驗收」「跑開發版驗一下」「叫 agent 測」「verify dev build」。不用在純文件或只改 Rust 單元測試就能涵蓋的純計算。
---

# 工坊開發版自動驗收

改完要驗收時，自己開開發版（帶 CDP 除錯埠）、用 MCP 驅動腳本叫測試 agent 做事、用 CDP 讀畫面與截圖。專案 CLAUDE.md 規定「改完要請使用者確認再 commit」：本流程做完先回報結果，commit 仍等使用者說好。

腳本在 `scripts/`（Node 18+，不需安裝套件，路徑以此 skill 資料夾為準）：

| 腳本 | 用途 |
| --- | --- |
| `cdp.js eval "<JS>"` / `cdp.js shot <png>` | 在主視窗頁面執行 JS（可呼叫 `window.__paLinks`、`__TAURI_INTERNALS__.invoke(...)` 等）、截圖。截圖用 Read 看 |
| `mcp.js <工具名> '<JSON>'` | 起一個 `pixel-agents-mcp.exe` 做 stdio JSON-RPC，呼叫 list_agents、launch_agent、send_to_agent、handoff_agent、read_agent_reply、browser_* 等。會跳確認視窗的工具預設用 CDP 自動按「允許」；`NOAUTO=1` 關掉自動允許 |
| `key.js <agentId> '<按鍵>'` | 直接寫按鍵進 agent 終端機（選單用，如 `'\u001bOB'`、`'\r'`）。下方向鍵要送 `\u001bOB`：Claude 的選單不吃 `\u001b[B` |
| `cleanup.js <資料夾關鍵字> [--kill]` | 列出（加 `--kill` 結束）工作目錄含該關鍵字的 Claude 程序，收尾用 |

測試頁 `assets/test-page.html`：含 select、`role=switch`、藏起來的 checkbox、假金鑰，用來驗 browser_* 工具（用 `node -e` 起一個 http 伺服器在 127.0.0.1 提供，再 `mcp.js browser_open`）。各項驗收的做法見 [references/recipes.md](references/recipes.md)。

## 流程

1. **單元測試與編譯**：`cargo test --bins`，全過、無警告。
2. **確認沒有別的實例**：`Get-Process pixel-agents-app`、`Get-NetTCPConnection -LocalPort 3199`。開發版預設用 3199 開自己的 server（腳本也預設連 3199，要換就設 `PIXEL_AGENTS_APP_PORT`），不會連進正式版；但**仍與正式版共用家目錄（`~/.pixel-agents`、Claude 的 hook 設定）、token 檔、LINE bot 設定**：會動到這些的驗收要用獨立的 `USERPROFILE`／`LOCALAPPDATA`／`APPDATA`，也不能同時開 LINE 遙控。有別的實例就停下來問使用者。
3. **編譯**：`cargo build`。執行檔被佔用會失敗，只關開發版主程式（`Stop-Process` 指定 pixel-agents-app），**不要殺 `pixel-agents-mcp.exe`**：使用者其他 Claude session 的 MCP 可能就連著它。JS 是 `include_str!` 嵌進去的，改 JS 也要重編。
4. **開開發版**：`$env:PIXEL_AGENTS_CDP_PORT='9333'; $env:PIXEL_AGENTS_DEV_BACKGROUND='1'; Start-Process conhost.exe -ArgumentList '--headless', (Resolve-Path .\target\debug\pixel-agents-app.exe)`（除錯埠由工坊自己帶給 WebView2，環境變數 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 帶的新版已經不認；`PIXEL_AGENTS_DEV_BACKGROUND` 讓視窗開在最後面、不搶使用者的焦點，CDP 連線要先送 `Emulation.setFocusEmulationEnabled`），等約 14 秒，`http://127.0.0.1:9333/json` 看得到頁面才算好。
5. **開測試 agent**：在**暫存資料夾**（scratchpad 下建兩個空資料夾）用 `mcp.js launch_agent` 開 2 個。JSON 裡的路徑一律用正斜線。
6. **照 recipes 驗收**，每項都要讀回結果（終端機畫面、`read_agent_reply`、CDP 查值、截圖），不要只看工具回成功。
7. **收尾**：`cleanup.js` 結束測試 agent；回報通過／沒驗到的項目。

## 坑（都踩過）

- **只對自己開的測試 agent 送字**。`list_agents` 裡 `external: true`（使用者自己的 session，可能正在工作）一律不碰。測「對自己送字被拒絕」時用 `NOAUTO=1`，防呆萬一失效也不會真的把字打進自己的 session。
- **自動按允許只在這支開發版、而且使用者要求自動驗收時用**。這是繞過確認視窗，所以先跟使用者確認過才開始。
- **新資料夾會卡「信任這個資料夾？」選單**：數字鍵沒用。`key.js` 先送下方向鍵，用 `read_agent_output` 確認游標在「Yes, I trust this folder」，再送 `'\r'`。一次一個鍵、每次讀畫面，按錯會選到 "No, exit" 讓 agent 直接退出。信任會被記住，同資料夾第二次不會再問。
- **agent 不在「+」選單的專案清單時，pixel-agents 不給 sessionId**（title、folderPath 是 null）。`transcript::session_of` 有退路：同資料夾名稱只有一個 agent 才取最新紀錄。測試 agent 兩個要放不同名稱的資料夾。
- **開發版會自動恢復使用者的 LINE 遙控**（用真實 bot），驗收期間 LINE 訊息進的是開發版。不要在驗收中對 LINE 做會動到使用者帳號的操作；回報時提醒。
- 測試頁的 browser 驗收開在 `127.0.0.1`：金鑰遮蔽只限 `line.biz`，這裡驗不到，要另外用 node 測 `redact`，或請使用者在真實頁面實測。
- LINE 後台、LINE Developers 的真實頁面、手機掃碼綁定：需要使用者登入或手機，驗收不涵蓋，要明講。
- 常駐成本：`pwsh -NoProfile -File scripts/measure-perf.ps1 -Seconds 10`，回報時附數字。
