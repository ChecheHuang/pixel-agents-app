# 接管 pixel-agents：計畫

2026-12-22 決定的方向：不再追 pixel-agents 上游，把 fork 當成工坊自己的一部分；後端從 Node 逐塊搬到 Rust，最後拿掉 Node。

這份文件記錄為什麼這樣做、分幾步、每一步怎麼算完成。做的過程中有新發現就回來改這份。

## 為什麼

- 工坊靠 67 支腳本在 pixel-agents 的畫面「出來之後再蓋一層」。蓋層會蓋歪、閃一下，pixel-agents 一改畫面就壞。
- 同一件事分在兩邊做：Node server 讀對話紀錄、管 agent 狀態，工坊的 Rust 也在讀對話紀錄、管 session。
- 多一個 Node 程序（實測約 98 MB），安裝檔要內附 Node，第一次開要跑 npm install。
- 上游 1.7.0 動了 747 個檔案。繼續追上游，每次都要重新對一次 60 多支腳本；不追就不必付這個成本。

## 預期得到什麼（先講清楚，免得期待落差）

| 項目 | 預期 |
| --- | --- |
| 記憶體 | 省約 100 MB（Node）。WebView2 約 460 MB 不會變 |
| CPU | 幾乎沒差。大頭已在 2026-12-22 處理掉（閒置與串流各少約七成） |
| 程序數、安裝檔、啟動 | 少一個程序、不必內附 Node、不再需要 npm install |
| 維護 | 一份程式、沒有蓋層；資料只有一個來源 |

做過但沒用的：終端機改 GPU 繪製（xterm 的 WebGL 外掛）。實測閒置 115 → 370 ms、串流 290 → 1030 ms，反而更慢，已還原。不要再試。

## 已決定的事（2026-12-22）

- **只搬工坊用得到的**：VS Code 擴充套件模式、pixel-agents 自己的「開放給其他主機連線」選項、多台 server 互相沿用的機制都不搬。之後真的需要再加。
- **驗證方式**：使用者在隔離的開發版裡登入一次 Claude，之後由 Claude 自己開測試 agent 反覆驗；不動正式版、不碰使用者真正的 Claude 設定。
- **Node 不留後路**：Rust 後端驗證通過就直接拆掉 Node，不做切換開關。所以驗證要做足（終端機還原、hook、對話狀態都要用真的 Claude 跑過）。
- **效能最後一次量**：改寫中途只檢查功能有沒有壞，全部接合後再量。

## 不做的事

- 不合併上游 1.7.0，之後也不追。上游有想要的功能，個別看、個別搬。
- 畫面不改成純 Rust。終端機、HTML 回答頁面、內建瀏覽器、手機連線都靠網頁技術，換掉等於全部重做，手機連線會直接沒了。
- 不先換前端框架（React → Svelte）。這是第三階段才考慮的事，見最後。

---

## 第一階段：fork 變成自己的前端，注入腳本搬進原始碼

### 現況

- 前端在 `frontend/`（2026-12-23 從 fork 的 `workshop/extension-api` 分支 `2c2b9b3` 併進這個 repo，只搬畫面、共用程式與素材；Node 後端、VS Code 擴充套件、e2e 沒搬）。
- 工坊用 `initialization_script(include_str!(...))` 注入 64 支腳本，共約 2.3 萬行。
- 腳本跟 pixel-agents 之間已經只走正式接口 `window.__pixelAgents`（讀 React 內部結構的寫法只剩官方版後備）。

### 怎麼搬

腳本分三類，處理方式不同：

| 類別 | 例子 | 做法 |
| --- | --- | --- |
| 改 pixel-agents 自己畫面的 | 名字顯示（`agent-status.js`）、繁中化（`zh-tw.js`）、已結束的 agent、對話與資料夾的右鍵選單、卡片徽章、用量條 | 直接改對應的 React 元件，刪掉工坊的蓋層腳本 |
| 工坊自己的面板 | Git、檔案、設定、收件匣、內建瀏覽器的殼、手機連線、LINE | 搬進前端原始碼成為正常模組（先原樣搬、能動就好，之後再整理） |
| 跟畫面無關的橋接 | `mcp-bridge.js`、`notify.js`、`session-restore.js` | 搬進前端原始碼；第二階段後端搬到 Rust 時，一部分會直接消失 |

### 順序

1. **前端建置接進工坊**：工坊的 `cargo build`／打包流程直接建 `pixel-agents/webview-ui`，不再經過 npm 套件與 GitHub Release。做完這步，改前端就不用再「打包 → 發 Release → 改版本常數」。
2. **搬第一類**，一次一項，由使用者抱怨過的開始：名字顯示 → 已結束的 agent（連根源一起修）→ 繁中化 → 選單與徽章。每搬一項刪掉對應的蓋層腳本。
3. **搬第二、三類**：一支一支從 `include_str!` 清單移到前端原始碼。
4. **收尾**：刪掉 `window.__pixelAgents` 裡沒人用的部分、官方版後備寫法、`ticker.js` 裡只為注入而存在的機制。

### 怎麼算完成

- `main.rs` 的注入清單是空的（或只剩真的必須最早執行的一兩支）。
- 畫面上沒有任何「蓋在原本文字上」的元素。
- 每搬一項都比對過：功能跟搬之前一樣，閒置與串流的腳本時間沒有變差（量法見 `CLAUDE.md`）。

### 風險

- **繁中化**：760 行的對照表要變成元件裡的字。量大但機械化，漏掉的會顯示成英文，容易發現。
- **搬的過程中兩邊並存**：同一個功能不能同時有蓋層版和原生版，每一項要「搬完就刪」，不要留一半。

---

## 第二階段：後端逐塊搬到 Rust，最後拿掉 Node

### 現況

Node server 扣掉測試約 1.6 萬行，加共用程式約 0.3 萬行。對外只有三個入口：`/api/health`、主連線 `/ws`、每個終端機一條 `/terminal/<id>`。

工坊的 Rust 已經有：`portable-pty`（開終端機程序）、`notify`（監看檔案）、`tungstenite`（WebSocket），以及讀對話紀錄的 `transcript.rs`、`claude_sessions.rs`、`conversations.rs`、`chats.rs`、`activity.rs`。

### 要搬的區塊

| 區塊 | 約幾行 | 難度 | 主要檔案 |
| --- | --- | --- | --- |
| 終端機（開 Claude、收發輸入輸出、斷線重接） | 2,000 | 高 | `terminal/*` |
| 監看對話紀錄、解析、判斷 agent 狀態 | 3,500 | 中 | `fileWatcher.ts`、`transcriptParser.ts`、`agentRuntime.ts`、`subagentWatch.ts` |
| Claude 的 hook 與狀態列 | 2,500 | 高 | `providers/hook/claude/*`、`hookEventHandler.ts` |
| 處理畫面送來的指令 | 1,500 | 中 | `clientMessageHandler.ts`、`sessionRouter.ts` |
| HTTP／WebSocket 與登入驗證 | 900 | 低 | `httpServer.ts`、`wsAuth.ts`、`server.ts` |
| 設定、資料夾、對話清單、用量 | 1,800 | 低 | `configPersistence.ts`、`directories.ts`、`conversations.ts`、`usageLimits.ts` |
| 角色素材載入 | 1,400 | 低 | `assetLoader.ts`、`core/src/assets/*` |
| 啟動流程與其他 | 2,400 | 低 | `cli.ts` 等；搬到 Rust 後一部分不再需要 |

### 做法：新舊並存，一塊一塊切

訊息格式照 `core/src/messages.ts` 不變，前端不用跟著改。每一步工坊都還能用，卡住可以停在中間。

0. **Rust 接管連線**：Rust 開 HTTP／WebSocket，所有還沒搬的指令原封轉給 Node。這一步不改變任何行為，只是確認這條路走得通。
1. **終端機**：Rust 用 `portable-pty` 開 Claude，接管 `/terminal/<id>`。
2. **對話紀錄與狀態**：監看、解析、狀態判斷搬到 Rust，跟工坊已有的模組合併成一份。
3. **hook 與狀態列**：改成 Rust 小程式。
4. **其餘**：指令處理、設定與清單、素材載入。
5. **拿掉 Node**：刪掉內附的 Node、`build-runtime.py`、npm 安裝那段、`PIXEL_AGENTS_VERSION`／`PIXEL_AGENTS_PACKAGE`。

進度（2026-12-22）：0～4 已完成，Rust 後端用真的 Claude 在隔離開發版驗過（開 agent、終端機還原、hook、用量、接續對話、開普通終端機、關閉）。
第 5 步在分支上完成、等實機確認後合併（清單見 `docs/takeover-node-removal.md`）：
- [x] 內建 server 是唯一的後端；`PIXEL_AGENTS_BACKEND`、`gateway.rs`、`runtime.rs`、npm 安裝、`build-runtime.py` 都刪了。
- [x] 多開／quick-swap：埠上是工坊的 server（看 `/api/health`）就當客戶端連過去，別的程式佔埠才顯示錯誤。
- [x] plugin 的兩個 hook 改用 `pixel-agents-hook plugin …`，執行檔由工坊每次啟動放進 `<app_dir>/plugin/bin/`。
- [x] 打包一律帶 server-bundle（Windows 腳本、Mac CI、quick-swap）；前端從子模組建。
- [x] Mac：啟動時向 login shell 問一次 PATH（`src/login_path.rs`）。**還沒在 Mac 上跑過**。
- [ ] 實機確認（隔離開發版）後合併；之後量常駐成本（`scripts/perf-snapshot.ps1`）。

每搬一塊都要跟 Node 的結果比對：同樣的輸入，兩邊送給前端的訊息要一樣。

### 兩個難點

1. **終端機畫面還原**：Node 用一個看不見的終端機（`@xterm/headless` 加 serialize 外掛）記住每個 agent 的畫面，視窗重開或手機連進來時把畫面還原。Rust 要有對應的做法，還原得不對 Claude 的畫面會亂。這一塊要用真的 Claude 實測：長輸出、全螢幕畫面（選單、編輯中的輸入框）、視窗寬度改變、斷線重連。
2. **hook 是用 `node` 執行的**：Claude 設定檔裡寫的是 `node "<腳本路徑>"`。改成 Rust 小程式時要處理新舊交接：升級後舊的項目要換掉、不能留下指向不存在腳本的 hook、不能動到使用者自己加的 hook。狀態列（`claude-statusline.ts`）同理。

### 怎麼算完成

- 工坊執行時沒有 Node 程序，安裝檔裡沒有 Node。
- 讀對話紀錄、判斷 agent 狀態的程式只有一份。
- 手機連線、重開後接回對話、外部 agent 偵測、用量條，行為跟搬之前一樣。
- 常駐成本量過（`scripts/perf-snapshot.ps1`），記憶體比搬之前少。

### 風險

- 終端機與 hook 是每天在用的核心功能，一出錯影響最大。這兩塊搬完要先在開發版用過幾天，再換到正式版。
- 範圍是好幾個工作階段。中途停下來時，要讓「Rust 轉給 Node」這個並存狀態本身是穩定可用的。

---

## 兩個階段的先後

可以平行，但建議先做第一階段的第 1 步（前端建置接進工坊）和第二階段的第 0 步（Rust 接管連線）。這兩步都不改變行為，做完之後兩邊才能各自一塊一塊推進。

## 第三階段：壓低 WebView2 的常駐成本

2026-12-22 決定：留著 WebView2（換引擎不會省、主畫面改原生要重寫整個前端，而且 Rust 原生介面的中文輸入法支援不成熟），改成把它的成本壓下來。排在後端改寫之後做，才量得出乾淨的前後差。

1. **視窗在背景或最小化時，把 WebView2 的記憶體目標調成「低」**（`ICoreWebView2_19::put_MemoryUsageTargetLevel`），回到前景調回一般。先量主視窗在背景放 5 分鐘前後的記憶體，有效才留。
2. **主畫面看不到時整頁暫停**（`TrySuspend`）：內建瀏覽器的分頁已經這樣做（`browser.rs` 的 `suspend_idle_tabs`）。前提是第二階段做完：通知、LINE、工作列徽章不再靠頁面裡的計時器，頁面暫停才不會漏通知。
3. **盤點現在開了幾個 webview**，能共用的共用（每多一個約 +230 MB）。

進度（2026-12-22）：第 1 項已做（`src/webview_memory.rs`，離開前景 60 秒後調低、回到前景恢復）。隔離開發版、只有主視窗、背景放 4 分鐘：working set 約 505 MB → 178 MB，private 約 335 MB → 305 MB（working set 降的部分是還給系統、之後可再讀回的記憶體，不是真的釋放）。切回前景會不會頓（2026-12-23 量，隔離開發版、主視窗＋一個終端機）：背景 85 秒後記憶體約 530 MB → 280 MB，切回後 3 秒內一邊開關側欄與外觀面板，最長一格 34 ms、沒有超過 50 ms 的格、沒有長工作，跟沒降記憶體的對照組（背景 15 秒）一樣；量了兩次結果相同。

怎麼算完成：`scripts/perf-snapshot.ps1` 加一個「主視窗在背景 5 分鐘」的狀態，數字寫進 `scripts/perf-history.md`，比做之前少。

## 之後才考慮

- **React → Svelte**：兩個階段都做完之後再決定。辦公室的像素引擎跟框架無關，可以原封保留；其他元件要換可以一個一個換。目的會是好維護，不是效能。
