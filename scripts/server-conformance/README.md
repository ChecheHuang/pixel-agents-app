# server 一致性測試（server-conformance）

pixel-agents 的 server 要從 Node 改寫成 Rust，而且 Rust 版驗證通過後 Node 版就刪掉、沒有退路。
這個資料夾是「行為一樣」的可執行定義：同一組情境，先對 Node 版錄成 golden（`golden/*.json`），之後對 Rust 版跑一樣的情境，逐項比對。

只從外面測（黑箱）：HTTP、`/ws`、`/terminal/<id>`、hook／狀態列的 POST，以及隔離家目錄裡留下的檔案。不讀 server 的內部狀態。

範圍只包含工坊用得到的部分。VS Code／內嵌模式、`--host` 開給別台機器、`--allowed-host`、「沿用已經在跑的 server」的登記邏輯都不在範圍內。

## 需求

- Node 22，不用另外裝套件（只用 Node 內建模組）。
- Windows：假的 `claude` 是把 `%ComSpec%`（cmd.exe）複製成 `claude.exe`，放在 PATH 最前面。其他平台會改寫一支 sh 腳本，但 golden 是在 Windows 上錄的。

## 怎麼跑

```powershell
cd scripts/server-conformance

# 錄 golden（預設跑 Node 版，見下面「預設的 Node 版」）
node run.mjs record

# 對另一個 server 比對：有任何差異就 exit 1
node run.mjs compare --server '["C:/work/.../pixel-agents-server.exe", "--port", "{port}"]'
node run.mjs compare --server 'cargo run -q -p pixel-agents-server -- --port {port}'

# 只跑幾個情境、保留暫存資料夾（看 server log 與家目錄）
node run.mjs compare --only terminal,agent-hooks --keep
```

| 參數／環境變數 | 說明 |
| --- | --- |
| `record` / `compare` | 錄製（覆寫 golden）或比對 |
| `--server "<命令>"`、`CONFORMANCE_SERVER_CMD` | 待測 server 的命令。可以是 JSON 陣列，也可以是一般的命令列字串（可加引號）；`{port}` 會換成 harness 挑的埠，開頭是 `node` 時改用目前這支 Node |
| `CONFORMANCE_NODE_CLI` | 沒給 `--server` 時，Node 版 `cli.js` 的位置 |
| `--only a,b` | 只跑這些情境 |
| `--golden-dir <資料夾>` | golden 放哪裡，預設 `./golden` |
| `--keep` | 跑完不刪暫存資料夾（失敗時一律保留） |

exit code：0 全部通過；1 有情境失敗或比對有差異；2 參數錯誤。

### 預設的 Node 版

沒指定時用開發機上一份穩定的建置（`1.6.0-workshop.3`），不用子模組的工作目錄（別人正在改）：

```
%LOCALAPPDATA%\Temp\claude\s\547591422858\scratchpad\devhome\AppData\Local\pixel-agents-app\server\node_modules\pixel-agents\dist\cli.js
```

這個資料夾是暫存的，被清掉就用 `CONFORMANCE_NODE_CLI` 指到另一份 `npm pack` 出來的 `dist/cli.js`。

### 待測 server 要符合的啟動約定

- 接受 `--port <n>`，只聽 127.0.0.1。
- 工作資料夾（cwd）是隔離的家目錄，跟工坊啟動 server 時一樣。
- 從 `USERPROFILE`／`HOME` 找家目錄，從 `PATH` 找 `claude`。
- harness 等到 `/api/health` 回 200，而且 `~/.pixel-agents/standalone-token` 已經寫出來，才算啟動完成（最多 60 秒）。

## 隔離

- 每個情境有自己的暫存家目錄（`%TEMP%\pa-conformance-*\<情境>\home`）。`USERPROFILE`、`HOME`、`HOMEDRIVE`／`HOMEPATH`、`APPDATA`、`LOCALAPPDATA`、`TEMP`／`TMP` 全部指到裡面。不會碰真正的 `~/.claude`、`~/.pixel-agents`。
- 從父程序繼承的環境變數裡，`CLAUDE*`、`ANTHROPIC*`、`PIXEL_AGENTS*`、`VSCODE*`、`TERM_PROGRAM*`、`WEBVIEW2*` 一律拿掉，`LANG`／`LC_ALL`／`LC_CTYPE` 也拿掉。
- 埠由 harness 自己挑空的，避開 3100、13100、3199、13199、9333。
- 只結束自己開的程序（`taskkill /PID <自己開的 pid> /T /F`）。

## 情境

| 情境 | 涵蓋 |
| --- | --- |
| `http` | `/api/health`；靜態檔：`/`、`/index.html`、index 引用的 JS／CSS、預設版面 JSON、favicon、SPA 路由回退、不存在的檔案、帶 `?token=`、跨來源的 Origin（記 content-type、cache-control、CORS、vary、有沒有 etag／last-modified）；8 種路徑穿越，確認不會洩漏家目錄裡的檔案；`POST /api/hooks/:provider` 與 `/api/usage/:provider` 的驗證（沒有／錯的／對的 token、provider 名稱格式、壞 JSON、超過 64 KB、沒有 session_id、GET） |
| `startup-files` | 啟動後 `~/.pixel-agents` 的檔案（token 格式、`server.json`、`servers/<pid>-<port>.json` 的欄位）；使用者原本的 `~/.claude/settings.json` 沒被動；重啟後 token 沿用、登記只剩目前這個 server |
| `ws-auth` | `/ws` 握手：token 在 query、Origin 必須跟 Host 同源（或沒有 Origin）、`Origin: null`、Host 是 127.0.0.1／localhost／[::1]／別的名字／區網 IP；拒絕時的關閉碼與原因；唯讀連線送 26 種會改東西的訊息時，各回什麼（或不回），檔案都沒變；壞 JSON、沒有 type、未知 type、server 不處理的訊息 |
| `ws-initial-burst` | 連上並送 `webviewReady` 後的第一批訊息（順序與內容；圖片資料只記雜湊）；第二個分頁拿到一樣的；唯讀分頁少了哪些 |
| `ws-messages` | 工坊與 fork 前端會送的設定、資料夾、區域、卡片順序、座位、版面、角色設定、外部素材資料夾、對話清單與搜尋、診斷：寄件者與另一個分頁各收到什麼；寫進哪些檔案；重連與重啟後是否還原 |
| `hooks-installer` | 同意安裝 hook → `.claude/settings.json` 的內容（使用者自己的 hook 保留，我們的 12 個事件接在後面）、備份檔、`config.json`；關掉再打開 hook；未知 provider；狀態列橋接（Usage Bars）在使用者已有狀態列時拒絕、沒有時才裝；重連與重啟不再問；全部關掉後 settings.json 跟原本一模一樣；「以後再說」與「不要」的流程；settings.json 是壞 JSON 時拒絕安裝、不動檔案 |
| `agent-transcript` | 沒有 hook，只靠對話紀錄檔：掃描發現新的 `.jsonl` 並建立外部 agent、工具開始／結束、7 秒推測在等權限、讀檔工具不推測、Task 子 agent 與 `agent_progress`、`turn_duration` 收尾、純文字回覆 5 秒後閒置、從 usage 算 context；狀態列橋接 POST 的 context 與方案用量（唯讀分頁收不到用量、同樣內容不重送）與 `usage-limits.json`；診斷；新分頁補送狀態；關掉後不會被掃描收回；重開 server 後外部 agent 從存檔還原 |
| `agent-hooks` | 照 Claude 的 hook 腳本 POST：SessionStart 先暫存 → UserPromptSubmit 不處理 → PreToolUse 確認並建立 agent → PermissionRequest → PostToolUse → Task（紀錄）＋ SubagentStart／SubagentStop → Stop → Notification（idle_prompt、permission_prompt、其他）→ `/clear`（SessionEnd clear ＋ SessionStart clear 換 session、agent 沿用）→ SessionEnd exit；短命 session、不在監看範圍的資料夾都不建立；clear 之後等不到 SessionStart 時，2 秒寬限後移除 |
| `terminal` | 從辦公室開 agent（指定資料夾＋角色、不指定資料夾＋略過權限、resumeConversation）：假 claude 的命令列參數、工作資料夾、`TERM`／`COLORTERM`／`LANG`；`/terminal` 的驗證（沒有 token、錯的 token、Origin 不同源、Host 不對、agent 不存在、id 不是數字）；第一則一定是 replay（80×24）；輸入輸出；改大小後斷線重連，replay 是新的大小、含之前的輸出，之後接續即時輸出；兩條連線同時看；不合格式的 frame 被忽略；新分頁補送 `terminalSessionOpened`；shell 自己 `exit 3` 與 closeAgent 時，終端機與辦公室各收到什麼 |

## golden 的格式與正規化

每個情境一個 JSON：`{ scenario, description, result }`。下面這些值每次都不一樣，記錄前會換成固定的佔位字：

| 原值 | 換成 |
| --- | --- |
| 隔離家目錄的路徑（反斜線、斜線、`~/.claude/projects` 的資料夾名寫法） | `<HOME>`、`<HOME2>`…、`<HOME_SLUG>` |
| token | `<TOKEN>` |
| 埠、pid、uptime | `<PORT>`、`<PID>`、`<UPTIME>` |
| 時間（`startedAt`、`updatedAt`、`lastDataAt`…）、看起來像毫秒時間戳的數字 | `<TIME>`、`<epoch-ms>` |
| server 自己產生的 UUID | 依第一次出現的順序編成 `<uuid-1>`、`<uuid-2>`…（測試寫死的 session id 保留原樣） |
| hook 工具 id（`hook-<時間>`、`hook-sub-<type>-<時間>`） | `hook-<t1>`、`hook-sub-<type>-<t2>`… |
| 角色外觀 `palette`／`repeat`（外部 agent 是隨機挑的） | `<palette>`、`<repeat>` |
| 版本字串 `extensionVersion` | `<version>` |
| 大型素材（精靈圖、家具目錄、版面…） | `{ $sha256, $chars }`：只比雜湊 |
| 終端機輸出 | 不存原文（cmd 的橫幅跟 Windows 版本有關），只存「有沒有出現預期的結果」、frame 的種類順序與 replay 的大小 |

## 時間與穩定度

能等事件就等事件。每一步都是「做一個動作 → 等到預期的訊息 → 再等 800 ms 沒有新訊息（`QUIET_MS`）」。同一條連線上，server 依序處理訊息，而且 `requestDiagnostics` 是同步回覆的，所以送它、等到 `agentDiagnostics`，就代表前面的訊息都處理完了（工坊的 MCP 也是這樣用）。

server 本身有計時器的地方，情境會等到計時器觸發，所以錄到的是「觸發後」的狀態：

| server 的計時 | Node 版的值 | 測試等多久 |
| --- | --- | --- |
| 外部 session 掃描 | 每 3 秒；只收 2 分鐘內改過的檔案 | 最多 10 秒 |
| 沒有 hook 時推測在等權限 | 7 秒 | 最多 12 秒 |
| 純文字回覆後閒置 | 5 秒 | 最多 10 秒 |
| 工具結束（`agentToolDone`）延遲 | 300 ms | 靜默 800 ms 內 |
| SessionEnd(clear／resume) 等新 SessionStart 的寬限 | 2 秒 | 最多 6 秒 |
| 同樣的用量回報不重送 | 60 秒內 | 兩次回報間隔遠小於 60 秒 |
| `characters.json` 的監看輪詢 | 2 秒 | 角色設定步驟後多等 3 秒 |

`agent-hooks` 寫的對話紀錄會把修改時間往前調 10 分鐘，讓 agent 一定是被 hook 建立，不會被 3 秒的掃描搶先收走。Rust 版的掃描門檻如果不同，這裡會出現差異，而這正是要抓的差異。

同一台機器連錄兩次，所有 golden 逐位元組相同（見下一節）。機器很忙時，靜默 800 ms 可能不夠；遇到偶發差異，先用 `--only <情境>` 重跑確認。

## 驗證 harness 本身

```bash
node run.mjs record --golden-dir /tmp/g2
diff -r golden /tmp/g2        # 應該沒有輸出
```

## 已知缺口（需要真的 Claude session，或不在這裡測）

- **真正的 Claude CLI**：假 claude 是 cmd.exe，所以沒有驗證 Claude 自己寫對話紀錄的時機與內容，也沒有驗證工坊用 `--session-id` 開的 agent 被紀錄檔接上的過程。對話紀錄都是照 server 的解析器手寫的，格式以 `transcriptParser.ts` 為準。
- **hook 腳本本身**（`~/.pixel-agents/hooks/claude-hook.js`）：只驗證它有被複製過去，以及 settings.json 怎麼指向它，沒有真的執行它；POST 的內容是照腳本原始碼組出來的。
- **狀態列腳本**（`claude-statusline.js`）同上；`/api/usage` 的內容是照腳本組出來的。
- **團隊（teammates）**、`TeammateIdle`／`TaskCompleted` 事件、背景工具（`run_in_background`）、Codex 等其他 provider：工坊目前不依賴，沒有涵蓋。
- **Watch All Sessions 打開時**收編其他專案資料夾的外部 agent：只測了關著的情況（不收編）。
- **`exportLayout`／`importLayout`／`exportFile`／`openSessionsFolder`／`focusAgent`**：Node 版 server 不處理，只確認它們不回任何訊息。
- **效能、記憶體、長時間執行**、大量終端機輸出的流量控制：不在這裡測。
- **多個 server 同時跑、沿用已經在跑的 server**：範圍外。
- **非 Windows 平台**：harness 能在其他平台跑，但 golden 是 Windows 上錄的（路徑分隔、cmd 的行為、結束碼），在其他平台會有差異。
