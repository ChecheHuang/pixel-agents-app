# server 回歸測試（server-conformance）

工坊的後端（`crates/server`，Rust）從外面看的行為，寫成一組可以重跑的情境：每個情境的結果跟錄好的 golden（`golden/*.json`）逐項比對，有差異就失敗。

只從外面測（黑箱）：HTTP、`/ws`、`/terminal/<id>`、hook／狀態列的 POST，以及隔離家目錄裡留下的檔案。不讀 server 的內部狀態，所以 server 裡面怎麼重構都不必改這裡；改到看得見的行為才會跳出來。

來歷：這套工具原本是把 server 從 Node 搬到 Rust 時的「行為一樣」定義，golden 錄自 Node 版（`1.6.0-workshop.3`）。Node 版已經刪掉，golden 在 2026-12-24 改以 Rust 版為準重錄；重錄時每一項跟 Node 版不同的地方都對過依據，列在最後的「跟 Node 版不一樣的地方」。

## 怎麼跑

```powershell
# 在 repo 根目錄。第一次，或改了 crates/server 之後：先編再比對
node scripts/server-conformance/run.mjs --build

# 已經編好：直接比對（約 3 分鐘；有任何差異就 exit 1）
node scripts/server-conformance/run.mjs
```

`--build` 做的事，也可以自己做（「準備」）：

```powershell
cargo build -p pixel-agents-server --bins     # pixel-agents-server 與 pixel-agents-hook，兩支都要
cd frontend; npm ci; npm run build            # 產出 frontend/dist（webview/ 與 assets/）
```

`--build` 只在 `frontend/dist` 還沒有的時候建前端；改了前端的素材（`frontend/webview-ui/public/assets`）要自己重建。

其他用法：

```powershell
# 只跑幾個情境、保留暫存資料夾（看 server 的 log 與家目錄）
node scripts/server-conformance/run.mjs --only terminal,agent-hooks --keep

# 測別的執行檔（例如 release 建置）
node scripts/server-conformance/run.mjs --server '["C:/path/pixel-agents-server.exe", "--port", "{port}"]'
```

| 參數／環境變數 | 說明 |
| --- | --- |
| `compare`（預設）／`record` | 比對，或重錄（覆寫 golden） |
| `--build` | 先 `cargo build -p pixel-agents-server --bins`；沒有 `frontend/dist` 時也建前端 |
| `--server "<命令>"`、`CONFORMANCE_SERVER_CMD` | 待測 server 的命令，預設是 `target/debug/pixel-agents-server`（有設 `CARGO_TARGET_DIR` 就用它）。可以是 JSON 陣列，也可以是一般的命令列字串（可加引號）；`{port}` 換成 harness 挑的埠、`{dist}` 換成前端資料夾。命令裡沒有 `--dist-root` 時會自動補上 `--dist-root {dist}` |
| `--dist <資料夾>`、`CONFORMANCE_DIST_ROOT` | 建好的前端，預設 `frontend/dist` |
| `--only a,b` | 只跑這些情境 |
| `--golden-dir <資料夾>` | golden 放哪裡，預設 `./golden` |
| `--keep` | 跑完不刪暫存資料夾（失敗時一律保留） |

exit code：0 全部通過；1 有情境失敗或比對有差異；2 參數錯誤，或缺執行檔／前端（訊息會寫缺哪個）。

需求：Node 22 以上，不用另外裝套件（只用 Node 內建模組）。Windows 上假的 `claude` 是把 `%ComSpec%`（cmd.exe）複製成 `claude.exe`，放在 PATH 最前面；其他平台會改寫一支 sh 腳本，但 golden 是在 Windows 上錄的。

### 一定要給前端資料夾

server 的網頁、內建素材（角色、家具、地板…）與預設版面都從 `--dist-root` 讀；沒給的話它找執行檔旁邊的 `dist/`，cargo 的輸出資料夾裡沒有這個。少了它不是報錯，而是：靜態檔全部 404、開場訊息少了五則素材、`layoutLoaded` 是 `null`、加外部素材資料夾後等不到 `furnitureAssetsLoaded`（沒有內建家具就不送那一則，`ws-messages` 會逾時）。所以 harness 會自己補 `--dist-root`，並在開跑前檢查資料夾在不在。

### 待測 server 要符合的啟動約定

- 接受 `--port <n>` 與 `--dist-root <資料夾>`，只聽 127.0.0.1。
- 工作資料夾（cwd）是隔離的家目錄，跟工坊啟動 server 時一樣。
- 從 `USERPROFILE`／`HOME` 找家目錄，從 `PATH` 找 `claude`。
- hook 程式（`pixel-agents-hook`）跟 server 執行檔放在同一個資料夾。
- 啟動流程全部做完後，在 stdout 印一行含 `server running at` 的字。harness 等到 `/api/health` 回 200、`~/.pixel-agents/standalone-token` 寫出來、而且看到這一行，才算啟動完成（最多 60 秒）。只等前兩樣不夠：server 一開始聽埠就會回 health，登記檔、hook 的同步、對話紀錄的掃描是之後才做的，重開 server 的步驟會讀到還沒寫完的檔案（偶發差異）。

## 比對失敗的時候

1. 先看是不是環境：執行檔是不是舊的（`--build`）、前端有沒有建。
2. 用 `--only <情境> --keep` 重跑，看差異是不是每次都在。機器很忙時靜默時間可能不夠（見「時間與穩定度」）。
3. 差異是刻意改的行為：`node scripts/server-conformance/run.mjs record --only <情境>`，再用 `git diff scripts/server-conformance/golden` 確認只變了預期的地方，跟程式一起 commit。
4. 不是刻意的就是 bug：修 server，不要重錄 golden 蓋過去。

`crates/server` 有幾個單元測試直接讀這裡的 golden（`client/route.rs`、`client/burst.rs`、`persistence/characters.rs`、`persistence/state_adapter.rs`）：重錄之後要跑一次 `cargo test -p pixel-agents-server`。改情境時留意它們依賴的東西：`ws-auth` 的 `readOnlyRefusals` 剛好 26 筆、`ws-messages` 每一步的 `label`、`ws-initial-burst` 開場訊息的型別順序。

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
| `ws-messages` | 工坊與前端會送的設定、資料夾、區域、卡片順序、座位、版面、角色設定、外部素材資料夾、對話清單與搜尋、診斷：寄件者與另一個分頁各收到什麼；寫進哪些檔案；重連與重啟後是否還原 |
| `hooks-installer` | 同意安裝 hook → `.claude/settings.json` 的內容（使用者自己的 hook 保留，我們的 12 個事件接在後面）、備份檔、`config.json`；關掉再打開 hook；未知 provider；狀態列橋接（Usage Bars）在使用者已有狀態列時拒絕、沒有時才裝；重連與重啟不再問；全部關掉後 settings.json 跟原本一模一樣；「以後再說」與「不要」的流程；settings.json 是壞 JSON 時拒絕安裝、不動檔案 |
| `agent-transcript` | 沒有 hook，只靠對話紀錄檔：掃描發現新的 `.jsonl` 並建立外部 agent、工具開始／結束、7 秒推測在等權限、讀檔工具不推測、Task 子 agent 與 `agent_progress`、`turn_duration` 收尾、純文字回覆 5 秒後閒置、從 usage 算 context；狀態列橋接 POST 的 context 與方案用量（唯讀分頁收不到用量、同樣內容不重送）與 `usage-limits.json`；診斷；新分頁補送狀態；關掉後不會被掃描收回；重開 server 後外部 agent 從存檔還原 |
| `agent-hooks` | 照 Claude 的 hook 程式 POST：SessionStart 先暫存 → UserPromptSubmit 不處理 → PreToolUse 確認並建立 agent → PermissionRequest → PostToolUse → Task（紀錄）＋ SubagentStart／SubagentStop → Stop → Notification（idle_prompt、permission_prompt、其他）→ `/clear`（SessionEnd clear ＋ SessionStart clear 換 session、agent 沿用）→ SessionEnd exit；短命 session 不建立；「監看工坊外的 session」關掉時別的資料夾的 session 不建立、開著（預設）會建立；clear 之後等不到 SessionStart 時，2 秒寬限後移除 |
| `terminal` | 從辦公室開 agent（指定資料夾＋角色、不指定資料夾＋略過權限、resumeConversation）：假 claude 的命令列參數、工作資料夾、`TERM`／`COLORTERM`／`LANG`；`/terminal` 的驗證（沒有 token、錯的 token、Origin 不同源、Host 不對、agent 不存在、id 不是數字）；第一則一定是 replay（80×24）；輸入輸出；改大小後斷線重連，replay 是新的大小、含之前的輸出，之後接續即時輸出；兩條連線同時看；不合格式的 frame 被忽略；新分頁補送 `terminalSessionOpened`；shell 自己 `exit 3` 與 closeAgent 時，終端機與辦公室各收到什麼 |
| `directory-panel` | 工坊的資料夾面板。`addProjectRoot`／`removeProjectRoot`／`rescanProjects`：掃出哪些 repo（往下 4 層、略過 `node_modules` 與點開頭的資料夾、`.git` 是檔案的不算、repo 裡的 repo 不算）、不存在／空的／是檔案的路徑被拒絕、同一個資料夾換寫法不重複加、掃完沒變不廣播；`saveDirectory` 帶 tags（整理、上限 10 個、空陣列清掉）與不帶（沿用）；移除偵測到的 repo 後重掃不會跑回來、自己加回來就不再藏；在不存在的資料夾 `launchAgent` 回 `directoryRejected`；開 agent 後清單有 `lastUsed`、`agentCreated`／`existingAgents` 帶路徑。每一步同時記唯讀連線收到的：清單不含偵測到的與 `lastUsed`、agent 的訊息不含路徑、收不到 `projectRootsLoaded`；唯讀連線送這些訊息一律沒有回覆、不改檔案、不觸發掃描。最後是 `config.json`、`detected-projects.json`、`directory-usage.json` 的內容與重開後的狀態 |

## golden 的格式與正規化

每個情境一個 JSON：`{ scenario, description, result }`。下面這些值每次都不一樣，記錄前會換成固定的佔位字：

| 原值 | 換成 |
| --- | --- |
| 隔離家目錄的路徑（反斜線、斜線、`~/.claude/projects` 的資料夾名寫法） | `<HOME>`、`<HOME2>`…、`<HOME_SLUG>` |
| token | `<TOKEN>` |
| 埠、pid、uptime | `<PORT>`、`<PID>`、`<UPTIME>` |
| 時間（`startedAt`、`updatedAt`、`lastDataAt`…）、看起來像毫秒時間戳的數字（`lastUsed`…） | `<TIME>`、`<epoch-ms>` |
| server 自己產生的 UUID | 依第一次出現的順序編成 `<uuid-1>`、`<uuid-2>`…（測試寫死的 session id 保留原樣） |
| hook 工具 id（`hook-<時間>`、`hook-sub-<type>-<時間>`） | `hook-<t1>`、`hook-sub-<type>-<t2>`… |
| 角色外觀 `palette`／`repeat`（外部 agent 是隨機挑的） | `<palette>`、`<repeat>` |
| 版本字串 `extensionVersion` | `<version>` |
| 診斷裡對話紀錄的 `fileSize`／`fileOffset`（紀錄每一行都有家目錄的路徑，位元組數跟著這台機器暫存資料夾的長短變） | 跟磁碟上的檔案一樣大時記 `<磁碟上的檔案大小>`、讀到檔尾時記 `<檔尾>`；對不上才留數字 |
| 大型素材（精靈圖、家具目錄、版面…） | `{ $sha256, $chars }`：只比雜湊 |
| 終端機輸出 | 不存原文（cmd 的橫幅跟 Windows 版本有關），只存「有沒有出現預期的結果」、frame 的種類順序與 replay 的大小 |

素材的雜湊來自 `frontend/dist/assets`：改了內建素材或預設版面，`ws-initial-burst`、`ws-messages` 的雜湊會跟著變，這是預期的，重錄就好。

## 時間與穩定度

能等事件就等事件。每一步都是「做一個動作 → 等到預期的訊息 → 再等 800 ms 沒有新訊息（`QUIET_MS`）」。同一條連線上，server 依序處理訊息，而且 `requestDiagnostics` 是同步回覆的，所以送它、等到 `agentDiagnostics`，就代表前面的訊息都處理完了（工坊的 MCP 也是這樣用）。唯讀連線送 `requestDiagnostics` 不會有回覆，改送一則一定會被拒絕、而且拒絕時原樣帶回 `saveId` 的 `saveCharacterProfiles`（`readOnlyBarrier`），道理一樣。

server 本身有計時器或背景工作的地方，情境會等到它做完，所以錄到的是「做完後」的狀態：

| server 的計時（`crates/server/src/core/constants.rs`） | 值 | 測試等多久 |
| --- | --- | --- |
| 外部 session 掃描 | 每 3 秒；只收 2 分鐘內改過的檔案 | 最多 10 秒 |
| 沒有 hook 時推測在等權限 | 7 秒 | 最多 12 秒 |
| 純文字回覆後閒置 | 5 秒 | 最多 10 秒 |
| 工具結束（`agentToolDone`）延遲 | 300 ms | 靜默 800 ms 內 |
| SessionEnd(clear／resume) 等新 SessionStart 的寬限 | 2 秒 | 最多 6 秒 |
| 同樣的用量回報不重送 | 60 秒內 | 兩次回報間隔遠小於 60 秒 |
| `characters.json` 的監看 | 檔案變動通知 | 角色設定步驟後多等 3 秒 |
| 專案掃描（`rescanProjects`、改上層資料夾之後） | 背景執行，掃完重寫 `detected-projects.json`，有變才廣播 | 等那個檔的修改時間變了，再等靜默；最多 15 秒 |

`agent-hooks` 寫的對話紀錄會把修改時間往前調 10 分鐘，讓 agent 一定是被 hook 建立，不會被 3 秒的掃描搶先收走。

debug 建置的 server 每次啟動要 3～4 秒（讀素材），整套會啟動十幾次，跑完約 3 分鐘；機器同時在編譯時啟動會拖到十幾秒、整套 5～7 分鐘，但等待都以事件為準（每一則預期的訊息最多等 30 秒），慢不會造成差異。會受影響的只有「確認沒有後續訊息」的靜默 800 ms（計時器類的訊息、掃完沒變不廣播）：遇到偶發差異，先用 `--only <情境>` 重跑確認。

## 驗證 harness 本身

```bash
node scripts/server-conformance/run.mjs record --golden-dir /tmp/g2
diff -r scripts/server-conformance/golden /tmp/g2        # 應該沒有輸出
```

## 已知缺口（需要真的 Claude session，或不在這裡測）

- **真正的 Claude CLI**：假 claude 是 cmd.exe，所以沒有驗證 Claude 自己寫對話紀錄的時機與內容，也沒有驗證工坊用 `--session-id` 開的 agent 被紀錄檔接上的過程。對話紀錄都是照 server 的解析器（`crates/server/src/transcript/parser.rs`）手寫的。
- **hook 程式本身**（`~/.pixel-agents/hooks/pixel-agents-hook.exe`）：只驗證它有被複製過去，以及 settings.json 怎麼指向它，沒有真的執行它；POST 的內容是照 Claude 的 hook 輸入格式組出來的。它自己的測試在 `crates/server/tests/hook_program.rs`。
- **狀態列橋接**同上；`/api/usage` 的內容是照 Claude 狀態列的 JSON 組出來的。
- **從 Node 版升級**（settings.json 裡舊的 `node ".../claude-hook.js"` 換成新指令）：規則在 `crates/server/src/hooks/mod.rs`，這裡沒有情境。
- **團隊（teammates）**、`TeammateIdle`／`TaskCompleted` 事件、背景工具（`run_in_background`）、Codex 等其他 provider：工坊目前不依賴，沒有涵蓋。
- **「監看工坊外的 session」開著時，靠掃描（沒有 hook）收編別的資料夾的外部 agent**：只測了 hook 那條路。
- **agent 睡覺／叫醒**（`sleepIdleAgents`、`wakeAgent`）、**agent 名字**（`requestAgentNames`、`renameAgent`、`importAgentNames`）：沒有涵蓋。
- **專案掃描的上限**（300 個 repo、2 萬個資料夾）、快取超過 10 分鐘時開畫面自動重掃：沒有涵蓋。
- **`exportLayout`／`importLayout`／`exportFile`／`openSessionsFolder`／`focusAgent`**：server 不處理，只確認它們不回任何訊息。
- **效能、記憶體、長時間執行**、大量終端機輸出的流量控制：不在這裡測（見 `scripts/perf-snapshot.ps1`）。
- **多個 server 同時跑**：範圍外。
- **非 Windows 平台**：harness 能在其他平台跑，但 golden 是 Windows 上錄的（路徑分隔、cmd 的行為、結束碼），在其他平台會有差異。

## 跟 Node 版不一樣的地方

2026-12-24 把 golden 從 Node 版換成 Rust 版時，兩邊的差異只有下面這些，每一項都是刻意的改變：

| 差異 | 出現在 | 依據 |
| --- | --- | --- |
| `alwaysShowLabels`、`showAreas`、`showHostDirectories`、`watchAllSessions` 預設是開的（Node 版預設關）。連帶：資料夾清單與對話清單第一筆是主機資料夾 `home`；別的資料夾的 session 送 hook 事件會建立 agent | 幾乎每個情境的 `settingsLoaded`、`config.json`；`ws-initial-burst`、`terminal`、`agent-transcript` 的清單；`agent-hooks` | commit `e42e0c0`；`crates/server/src/core/adapter.rs` 的 `is_on_by_default` |
| hook 與狀態列的指令從 `node "<…>/claude-hook.js"` 換成 `"<…>\pixel-agents-hook.exe" hook`／`statusline`；`~/.pixel-agents/hooks/` 裡放的是 `pixel-agents-hook.exe`，不再有兩支 `.js` | `hooks-installer` | commit `acdcfbe`；`crates/server/src/hooks/mod.rs` 的「Hook 從 Node 腳本換成 Rust 程式：遷移規則」 |
| 啟動 claude 的命令列是 PATH＋PATHEXT 解析後的完整路徑（`<…>\claude.exe --session-id …`），Node 版是 `claude …` | `terminal` 的 `commandLine` | commit `ee9f7d0`；`crates/server/src/terminal/mod.rs` 模組說明第 3 點、`terminal/process.rs` 的 `resolve_windows_command` |
| 資料夾被拒絕的原因改成中文（「找不到這個資料夾：…」「要填資料夾的路徑。」） | `ws-messages` | `crates/server/src/persistence/directories.rs` 的 `validate_directory_path` |
| 開場最後多一則 `projectRootsLoaded`（只給有權限的連線） | `ws-initial-burst`、`agent-transcript` | `crates/server/src/client/execute.rs` 的 `Command::WebviewReady`、`client/projects.rs` 的 `greet` |
| `agentCreated` 多了 `directoryPath`、`existingAgents` 多了 `directoryPaths`（唯讀連線沒有） | `terminal` | `crates/server/src/core/messages.rs` 的 `read_only_version`；`client/views.rs` 的 `existing_agents` |
| 開 agent、接續對話之後多廣播一次 `directoriesLoaded`，用過的資料夾帶 `lastUsed` | `terminal` | `crates/server/src/client/execute.rs` 的 `note_directory_use` |
