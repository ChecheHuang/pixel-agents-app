# 工坊 ↔ pixel-agents Node server 合併地圖（給 Rust server 接手規劃用）

整份是唯讀分析，沒有改任何檔案。行號以 2026-12-22 讀到的工作樹為準。下面幾個檔案正被別的 worker 修改中，行號可能略有偏移：`src/agent-info.js`、`src/agent-status.js`、`src/shell-terminal.js`、`src/card-badges.js`、`src/layout.js`。

**最重要的三點：**
- **常駐成本最大的是頁面裡的幾個 `setInterval`。** 它們在視窗看不到時也照跑，持續把 Node 的狀態抄給 Rust，換成 server 事件後可以全部拿掉。
- **工坊自己也在當 `/ws` 的客戶端。** 每次呼叫都送 `webviewReady`，server 就回一次完整素材（數 MB），還會順手讀一次 `~/.claude/settings.json`。
- **sessionId 對應是重複最多、繞路最多的一塊。** Node 其實知道每個 agent 的 sessionId、jsonl 路徑和 cwd，只是沒有直接給出來。

---

## 1. 重複的邏輯

| 主題 | Node server 怎麼做 | 工坊 Rust 怎麼做 | 行為差在哪 | 之後以誰為準 |
|---|---|---|---|---|
| **找 session 的對話紀錄** | 每個 agent 在 `AgentState` 都有確切的 `jsonlFile`、`projectDir`（`server/src/agentPersistence.ts:23-35`）。目錄算法是 `normalizeProjectPath`，再加 realpath、Windows 不分大小寫的備援（`providers/hook/claude/claude.ts:89-120`）。`findTranscript(provider, dir, id)` 只看該資料夾（`conversations.ts:166-176`） | 有三份 `projects_dir()`：`transcript.rs:18`、`chats.rs:28`、`conversations.rs:6`。<br>`find_transcript` 會掃 `~/.claude/projects` 底下**每個**資料夾找 `<id>.jsonl`（`transcript.rs:52-61`）。<br>`lan.rs:79` 自己另外快取 sessionId→路徑 | 工坊不知道資料夾就整個掃；Node 知道確切路徑。工坊沒有 realpath 和大小寫備援 | **server**：agent 直接帶 `jsonl_file`。工坊只留「只有 sessionId、沒有 agent」時的備援，收成一份 |
| **解析 JSONL：標題** | 優先序 `custom-title` > `ai-title` > `last-prompt`，讀頭尾各一段（`providers/hook/claude/conversationTitle.ts`），依大小＋mtime 快取（`conversations.ts:248-255`） | `chats.rs:51-71`：`ai-title` > 第一句 human prompt，只讀前 400 行。<br>`activity.rs` 自己另有標題 | **兩套演算法結果會不同**（工坊沒看 `custom-title`，也沒看尾端） | **server** 的演算法；`chat_list` 改呼叫它 |
| **解析 JSONL：最後回覆** | 沒有對外提供 | `transcript::last_reply`（`transcript.rs:41-49`），交接、收件匣、MCP 都用 | 只有工坊有 | 搬進 server 的 transcript 模組，當共用 API |
| **解析 JSONL：工具步驟** | `formatToolStatus` 產生英文狀態字串（`claude.ts:31-60`），並發出 `agentToolStart/Done/Permission` | 提醒氣泡用 `pending_tool_detail`、`describe_tool_use`（`transcript.rs:127-173`）。<br>手機對話頁用 `lan.rs` 的 `tool_line`、`conversation_of`（`lan.rs:265-327`） | 三種描述格式；工坊依賴「還沒有 tool_result 的 tool_use」，Node 依賴 hook 加 JSONL 輪詢 | **server** 的工具狀態當唯一來源；氣泡和手機的「白話描述」做成 server 的純函式 |
| **解析 JSONL：token 用量** | `contextUsage.ts`：context 量表，來源是 statusline 或 transcript | `activity.rs` 依價格比例加權、7 天、有快取檔（`activity.rs:1-29`） | 目的不同：一個是單一 session 的 context %，一個是跨 session 的額度估算 | 兩者都留，但共用同一個「逐行挑 usage」的解析器 |
| **以前的對話清單** | `conversations.ts`：每個資料夾最新 5 段，附 look（`~/.pixel-agents/conversations.json`）和搜尋（`searchConversations`） | `chats.rs:74` 的 `chat_list` 只列工坊 chats 資料夾。<br>`conversations.rs:18` 的 `delete_conversation` 丟回收筒，然後靠 Node 下次重讀才消失（`conversations.rs:2`） | 工坊刪檔之後 Node 不知道，只能等它自己重讀 | **server**；刪除和搬移改成 server API，做完立刻廣播 `conversationsLoaded` |
| **agent ↔ sessionId ↔ 工作資料夾** | Node 內部都有。但對外只透過 `conversationsLoaded` 給 agentId↔sessionId，而且**只涵蓋「+」清單裡的資料夾**（`core/src/messages.ts:470-489`）。`existingAgents`/`agentCreated` 只給資料夾「名字」（`messages.ts:100-126`）。`agentDiagnostics` 其實有 `jsonlFile`/`projectDir`（`agentDiagnostics.ts:5-49`），但沒人用 | 頁面包 WebSocket 讀 `conversationsLoaded`（`agent-info.js:2-3, 56-91`）。<br>`page-view.js:494-512` 對不到就用 cwd 猜（`__paResolveSession`），再 `browser_sessions` 回報給 Rust（`browser.rs:2516-2531, 2557-2567`）。<br>`transcript.rs:84-112` 用資料夾名稱猜「最新的 jsonl」。<br>`worktree.js:2-3` 為了拿到 sessionId 硬把資料夾加進「+」清單。<br>`shell-terminal.js:137` 另外記 `launchedDirectories` | **四套猜測**，同名資料夾有兩個 agent 時就猜不出來 | **server**：agent 物件直接帶 `session_id`、`jsonl_file`、`cwd`、`directory_path` |
| **偵測外部 agent 與它結束了沒** | hook 的 SessionStart 遇到不認得的 session 就收編（`fileWatcher.ts:1023-1110`），另有 3 秒掃描（`fileWatcher.ts:1192-1240`）。<br>結束靠 SessionEnd（`hookEventHandler.ts:370-405`）；沒 hook 時 30 秒檢查一次 jsonl 被刪才拿掉（`fileWatcher.ts:1507-1540`） | `claude_sessions.rs` 讀 `~/.claude/sessions/<pid>.json` 並確認 pid 還活著（`:46-73`）。<br>`external-agents.js:68-99` 每 30 秒、連續兩次判定結束才 `closeAgent`。<br>`card-badges.js:32` 的 `external_hosts` 回 `isEnded`（`claude_sessions.rs:337-372`）。<br>頁面對「外部」的定義是「在辦公室但沒有終端機」（`agent-status.js:357-361`），跟 server 的 `isExternal` 不同 | Node 漏掉「程序被殺、SessionEnd 沒送」的情況；工坊用 pid 補。**「外部」定義不一致** | **server**：SessionEnd ＋ `~/.claude/sessions` pid 檢查都放進 server，結束就自己關 agent |
| **用量／額度** | statusline 包裝把 `rate_limits` POST 到 `/api/usage/claude`，存進 `~/.pixel-agents/usage-limits.json`（`usageLimits.ts:1-10`，`claudeUsageBridge.ts`） | 工坊只畫畫面（`usage-labels.js:104` 讀 `getState().usageLimits`），另有 `activity.rs` 的估算 | 沒有重複，只是畫面蓋了一層 | **server**（usage bridge 要搬，見第 5 節） |
| **資料夾清單與建議** | `directories.ts`、`config.json`、`directorySuggestions.ts`（從 transcript 讀 cwd） | `existing_directories`（`main.rs:482`）、`create_project_folder`／`create_chat_folder`（`main.rs:491-526`）、`pages_find_projects`（`pages.rs`）、`folder-name.js`、`chat-tools.js:277` 用 `removeDirectory` 同步 | 工坊透過送 ws 訊息來改清單 | **server** 擁有清單；工坊改成直接呼叫 |
| **讀寫 Claude 設定（hook、狀態列）** | 寫 `~/.claude/settings.json`，用 `node "<~/.pixel-agents/hooks/…>"`，有備份（`claudeSettingsFile.ts:33`，`claudeHookInstaller.ts`，`statusLineInstaller.ts`） | 不動使用者的設定，只產生 `claude-settings.json`（`--settings`），再加 `plugin/hooks/hooks.json`（`main.rs:166-228`）。**plugin 的 hook 也是用 `node` 跑**（`plugin/hooks/hooks.json`） | 不重疊，但兩邊都依賴 node | Node 的 hook 安裝搬到 server（計畫第 3 步）；工坊的 plugin 照舊 |
| **開 Claude 與 shell** | `standaloneAgentLauncher.ts:74-161`：`claude --session-id/--resume`，env 經過 `inheritedEnv`，去掉 Claude session 標記（`sessionEnv.ts`：`CLAUDECODE`、`CLAUDE_PID`、`CLAUDE_CODE_SESSION_*`…），`TERM=xterm-256color`，沒有 locale 時補 `LANG`（`terminalEnv.ts`） | 在 **Node 程序**上設 env：拿掉 `NO_COLOR`/`TERM_PROGRAM`/`CLAUDECODE`…（`main.rs:891-898, 1020-1022`），加 `TERM`、`COLORTERM`、`CLAUDE_CODE_AUTO_CONNECT_IDE`，cwd 設為 home，PATH 前面加 shim 和內附的 node（`main.rs:662-690, 1024-1033`）。<br>`claude-shim.exe` 是為了繞過 node-pty 的 PATHEXT bug，並補上 `--settings`/`--plugin-dir`/IDE port/shell-launch（`src/bin/claude-shim.rs:1-18`）。<br>「開終端機」靠 `shell-launch` 記號檔（`main.rs:529`、`shell-terminal.js:124-131`）。<br>worktree 在 `git/worktree.rs` 建好後走一般的 launch（`worktree.js:35-39`） | env 規則分成兩份、兩層 | **server 的 spawner**：一份 env 規則（兩邊名單聯集），直接決定 kind=claude/shell/browser，不用記號檔 |
| **終端機 I/O** | `PtySessionManager` 加 headless xterm 鏡像，送 replay/output/exit（`terminal/terminalRoutes.ts:60-161`） | 從 `/terminal/<id>` 收 replay，再用 `vt100` 重新解析一次來讀畫面、判斷選單、送字（`src/bin/pixel-agents-mcp/terminal.rs:36-61, 104-190`）。<br>手機即時終端機用 `follow`（`terminal.rs:155-174`，`lan.rs:584-604`）。<br>`shells.rs` 是工坊自己的 PTY（終端機面板裡的一般 shell，`shells.rs:1-3`） | 每讀一次畫面就重開一條 ws、重解析整個 replay | **server 的 PTY 管理器**直接提供 `screen_text`/`write`/`subscribe`。`shells.rs` 概念不同（不是 agent），可以共用 spawn 的程式碼，但不要合成同一個管理器 |

狀態判斷目前有三份：
- 頁面 `agent-status.js:249-256`，含「過期的權限泡泡不算」這條規則。
- MCP `office.rs:180-191`。
- fork UI 本身。

LINE 和通知走的是頁面那份，MCP 和交接走的是 `office.rs` 那份。搬的時候要選一份當準，否則行為會變。

---

## 2. 透過前端繞一圈的地方

### 2a. Rust → 主視窗 JS（`run_in_main`：`browser.rs:1686-1712`，eval 一段 async 函式再等 `browser_report` 回來）

| 呼叫端 | JS 端 | 要什麼 | 為什麼繞頁面 | Rust server 在同一個程序之後 |
|---|---|---|---|---|
| `lan.rs:494-497` | `__paLan.snapshot`（`lan.js:21-29`） | agent 清單、狀態、名字、資料夾、sessionId、有沒有終端機、context % | 狀態和名字只有頁面湊得齊（名字存在 localStorage） | **直接呼叫**（名字搬進 server 之後） |
| `lan.rs:628-631` | `__paLan.closeAgent` → `officeView().props.onCloseAgent`（`lan.js:41-46`） | 關 agent | Rust 沒有 `closeAgent` 的通道 | **直接呼叫** `server.close_agent` |
| `lan.rs:633-638` | `__paLan.launch` → `launchClaude`，輪詢 `terminalState` 再取名（`shell-terminal.js:139-157`） | 開 agent 並取名 | 要拿到新的 agentId 和名字 | **直接呼叫** `launch(dir, name) -> id` |
| `lan.rs:692` | `__paLan.folders` → `launchDirectories` | 「+」清單 | 清單在 UI 狀態裡 | **直接呼叫** |
| `lan.rs:722-746` | `__paPhoneCam.*` | 相機取景 | 影片在頁面裡 | 留著（UI） |
| `lan.rs:697` | `__paPhonePush.reload` | 重讀設定 | UI 更新 | 改成事件 |
| `desktop_ops.rs:145` | `__paDesktop.projects`（`desktop-ops.js:248`） | 「+」清單 | 同上 | **直接呼叫** |
| `desktop_ops.rs:173-178`、`line/mod.rs:189` | `__paDesktop.nameAgent`（`desktop-ops.js:250`） | 幫新 agent 取名 | 名字在 localStorage | **直接呼叫**（名字由 server 擁有） |
| `desktop_ops.rs:166-172` | `__paLinks.add`（`agent-handoff.js:156`） | 交接關係 | 只存在頁面記憶體 | 可以搬進 server，或保留在 UI |
| `desktop_ops.rs:57-73, 88-93, 117-130, 136-143, 214-219` | `__paDesktop.confirm/banner/preview/log`、`__paGallery.show` | 確認視窗、提示 | 本來就是 UI | 留著（UI） |
| `line/mod.rs:138-148, 259` | `__paLine.changed/inboxChanged` | 通知 UI 更新 | UI | 改成 emit 事件 |
| `browser.rs:2557-2567` | `__paResolveSession` | 用 cwd 猜 sessionId 對應哪個 agent | server 沒給 sessionId | **直接呼叫**（server 有 sessionId） |
| `notify.rs:29-46` | `__pixelAgentsApp.activateAgent` | 點通知後切到該 agent | UI 動作 | 留著（UI） |

### 2b. JS → Rust（頁面觀察到 Node 的狀態後轉交給 Rust），這是常駐成本最大的部分

| JS | 怎麼觸發 | 呼叫什麼 | 之後 |
|---|---|---|---|
| `mcp-bridge.js:38-83` | 再包一層 WebSocket，**每 2 秒一次 `setInterval`，視窗看不到也跑** | `sync_agent_names` → `agent-names.json`（`mcp_bridge.rs:23, 131`） | 名字由 server 擁有，整支刪掉 |
| `notify.js:84` | **每 1 秒一次 `setInterval`**，用 `waitingAgents()` 判斷 | `notify_agent` | server 狀態事件 → Rust 直接發通知 |
| `line.js:453` | **每 1 秒一次 `setInterval`** | `line_agent_waiting` | 同上 |
| `card-callout.js:434` | **每 300ms 一次 `setInterval`，視窗隱藏時也跑** | `attention_badge` | 工作列徽章的部分改成 server 事件；畫面部分留著 |
| `session-restore.js:88` | **每 3 秒一次 `setInterval`** | 寫 localStorage；接回前呼叫 `claude_live_sessions` | server 自己記上次開著哪些 session，並解決「重開後殘留的 ghost」這個根本原因（`session-restore.js:99-103`） |
| `phone-push.js`、`agent-link.js:48` | 收到 `agentStatus` 時 | `phone_push_send`、`agent_relay`、`agent_detail` | server 事件 → 直接呼叫 |
| `external-agents.js:160` | 每 30 秒（`__paEvery`） | `claude_live_sessions` → `closeAgent` | server 內部處理 |
| `card-badges.js:32` | 畫面變了才做，最多每 5 秒 | `external_hosts` | 徽章文字留著，`isEnded` 改由 server 給 |
| `page-view.js:509` | 狀態變了時 | `browser_sessions` | 不需要了 |

### 2c. MCP 二進位（`src/bin/pixel-agents-mcp/`）與主程式裡的同一份程式碼

`office.rs` 和 `terminal.rs` 用 `#[path]` **同時編進主程式**（`main.rs:39-45`），所以 `desktop_ops`（交接、轉送）、`line`、`lan` 等於**工坊在連自己的入口**。

- **連線方式**：`/ws?token=`。token 讀 `~/.pixel-agents/standalone-token`；連的埠**寫死 3100**（`office.rs:14, 26-59`）。
- **送出**：`webviewReady`、`requestConversations`、`requestDiagnostics`（把 `agentDiagnostics` 當成「回應收齊了」的標記，`office.rs:327-355`）、`launchAgent`（`office.rs:371`）。
- **讀取**：14 種訊息（`office.rs:94-109`）：`existingAgents`、`agentCreated`、`agentClosed`、`agentStatus`、`agentToolStart`、`agentToolDone`、`agentToolsClear`、`agentToolPermission`、`agentToolPermissionClear`、`terminalSessionOpened`、`terminalSessionClosed`、`conversationsLoaded`、`agentDiagnostics`、`officeAccess`。開新 agent 後會等 `terminalSessionOpened`（`office.rs:382-400`）。
- **`/terminal/<id>`**：讀 `replay`（必須是第一則）、`output`、`exit`；送 `{type:"input"}`（`terminal.rs:36-52, 137-190`）。**不送 resize。**
- **另一條路**：走工坊的控制埠 `browser-control.json`（`bin/pixel-agents-mcp/browser.rs:29-65`）。`projects`、`name_agent`、`link_agents`、`confirm`… 最後都落到 `desktop_ops::handle` → `run_in_main`（`browser.rs:2799`）。
- **之後**：MCP 是 Claude 開的另一個程序，沒辦法直接呼叫函式。建議 MCP **只走控制埠**，由控制埠在程序內直接呼叫 server API，拿掉它自己的 `/ws` 和 `/terminal` 客戶端與 token 依賴。主程式裡的 `office::open_session` 則全部換成直接呼叫。

---

## 3. 工坊從 Node server 用到的所有東西（定案清單）

### 3a. `/ws` 訊息，分三個使用者列

| 訊息 | 方向 | 工坊 JS | 工坊 Rust（主程式）／MCP | fork UI 自己 |
|---|---|---|---|---|
| `existingAgents` | S→C | `agent-info.js`、`mcp-bridge.js` | `office.rs` | 用 |
| `agentCreated` | S→C | `agent-info.js`、`mcp-bridge.js` | `office.rs` | 用 |
| `agentClosed` | S→C | `mcp-bridge.js` | `office.rs` | 用 |
| `agentStatus` | S→C | `agent-handoff.js`、`agent-link.js`、`card-callout.js`、`phone-push.js` | `office.rs` | 用 |
| `agentToolStart/Done/ToolsClear/ToolPermission/ToolPermissionClear` | S→C | 間接用（`getState().agentTools`，`agent-status.js`） | `office.rs` | 用 |
| `subagentToolStart/Done/Clear/ToolPermission` | S→C | 間接用（`character.isSubagent`） | — | 用 |
| `agentContextUsage` | S→C | 間接用（`contextTokens`，`agent-status.js` 的 `agentSummaries`） | — | 用 |
| `usageLimits` | S→C | 間接用（`usage-labels.js:104`） | — | 用 |
| `directoriesLoaded` | S→C | `agent-info.js`、`folder-picker.js`，以及 `getState().directories` | — | 用 |
| `directorySaved` / `directoryRejected` | S→C | `agent-info.js:150-158`、`file-drop.js`、`folder-picker.js` | — | 用 |
| `conversationsLoaded` | S→C | `agent-info.js` | `office.rs` | 用 |
| `terminalSessionOpened/Closed` | S→C | 間接用（`terminalAgentIds`） | `office.rs` | 用 |
| `agentDiagnostics` | S→C | — | `office.rs`（只當同步標記） | DebugView |
| `officeAccess` | S→C | — | `office.rs` | 用 |
| `webviewReady` | C→S | （UI 送） | `office.rs:331` | 用 |
| `requestConversations` | C→S | — | `office.rs:332` | 用 |
| `requestDiagnostics` | C→S | — | `office.rs:333` | DebugView |
| `launchAgent` | C→S | `actions.launch`（`shell-terminal.js:50`） | `office.rs:371` | 用 |
| `resumeConversation` | C→S | `actions.resume`（`chat-tools.js:60`） | — | 用 |
| `closeAgent` | C→S | `actions.closeAgent`（`external-agents.js:50`、`lan.js:42`） | — | 用 |
| `saveDirectory` | C→S | `agent-info.js:164`、`file-drop.js:342` | — | 用 |
| `removeDirectory` | C→S | `chat-tools.js:277`、`conversation-delete.js:139,182`、`folder-picker.js:161`、`worktree.js:68` | — | 用 |

工坊**完全沒用、只有 fork UI 用**的（要搬，但只為了 UI）：

- 伺服器送的：`providerCapabilities`、`agentTeamInfo`、`layoutLoaded`、`furnitureAssetsLoaded`、`characterProfilesLoaded`、`recentCharactersLoaded`、`characterSpritesLoaded`、`petSpritesLoaded`、`floor/wall/carpetTilesLoaded`、`settingsLoaded`、`bypassPermissionsUpdated`、`hooksStatus`、`hooksConsentRequest`、`usageBridgeStatus`、`areaMappingsLoaded`、`cardOrderLoaded`、`directorySuggestions`、`conversationSearchResults`、`terminalAvailability`、`externalAssetDirectoriesUpdated`。
- UI 送的：`focusAgent`、`saveAgentSeats`、`saveLayout`、`saveCharacterProfiles`、`set*`（全部）、`hooksConsentResponse`、`exportLayout`、`importLayout`、`exportFile`、`openSessionsFolder`、`add/removeExternalAssetDirectory`、`saveAreaMappings`、`saveCardOrder`、`requestDirectorySuggestions`、`searchConversations`。
- 每一個在 `pixel-agents/webview-ui/src` 都有使用端（例如 `App.tsx`、`SettingsModal.tsx`、`hooks/useExtensionMessages.ts`）。

### 3b. HTTP 與連線端點

| 端點 | 誰用 |
|---|---|
| `GET /`、靜態檔、SPA 的 index.html 備援（`httpServer.ts:103-112`） | **主視窗**（`office_url`，`main.rs:1082-1085`）。容易忘掉：前端的靜態檔目前是 Node 提供的 |
| `/ws`（`httpServer.ts:219-`） | 頁面、主程式、MCP |
| `/terminal/<id>`（`terminalRoutes.ts`） | 頁面、主程式（lan、line、交接）、MCP |
| `POST /api/hooks/:provider`、`POST /api/usage/:provider`（`core/src/constants.ts:11,14`） | Claude 那邊的 hook 和 statusline 腳本；工坊不直接用，但**一定要有** |
| `GET /api/health`（`httpServer.ts:143`） | **沒人用**：工坊用 TCP 探測（`main.rs:870-876`），只有 e2e 測試用到 |

### 3c. 檔案

| 檔案 | 工坊怎麼用 |
|---|---|
| `~/.pixel-agents/standalone-token` | **讀**：`main.rs:882-887`、`office.rs:26-38` |
| `~/.pixel-agents/server.json`、`servers/<pid>-<port>.json` | **刪過期的**：`main.rs:983-996`。Hook 腳本靠它找 server（`hooks/serverRegistry.ts`，用 pid 確認活著） |
| `config.json`、`layout.json`、`characters.json`、`wardrobe-items.json`、`conversations.json`、`usage-limits.json`、`standalone-state.json`、`hooks/` | 工坊**不讀不寫**，只有 server 用 |
| `~/.claude/settings.json` | Node 寫 hook 和 statusline；工坊不碰 |
| `~/.claude/projects/**` | 工坊讀：transcript、chats、activity、pages、lan；丟回收筒：conversations |
| `~/.claude/sessions/*.json` | 工坊讀：`claude_sessions.rs`、`ide.rs` |
| `~/.claude/ide/*.lock` | 工坊寫：`ide.rs` |
| `%LOCALAPPDATA%\pixel-agents-app\` 底下的 `runtime/`、`server/`、`server-installing/` | Node 專用（`main.rs:911-964`，`runtime.rs`） |
| 同上資料夾的 `agent-names.json`、`instances/`、`browser-control.json`、`bin/claude(.exe)`、`shell-launch`、`ide/`、`ide-bridge` | 都是為了繞過 Node 才存在的交換檔 |

### 3d. Node 有、但工坊和 fork UI 都沒用的（建議不搬）

- **`agentSelected`**：UI 會處理，但 standalone 的 server 從來不送（`server/src` 裡沒有送的地方）。
- **PTY host**：`--pty-host`、`ptyHost*.ts`、`remotePtySessions.ts`，只給開發用（`terminal/ptyHost.ts:1-12`）。
- **VS Code 內嵌模式**：`/ws` 的 Bearer 驗證分支（`httpServer.ts:226-230`）、`fileWatcher.ts` 裡的 `vscode` 型別。
- **對外開放相關**：`--host`、`--allowed-host`、`--rotate-token`、`--no-terminal`（`cli.ts:137-152`）、唯讀辦公室的權限分級。工坊永遠是有權限的連線。
- **cli 的「沿用別人開的 server」邏輯**。但 `servers/` 登記檔還是**要寫**，因為 hook 要用。
- **`/api/health`。**
- **`layout.json` 每 2 秒輪詢一次的外部變更監看**（`jsonFileWatcher.ts:101`，`constants.ts:200`），原本是給「其他 VS Code 視窗」用的，又是常駐成本。
- **「沒 hook」的備援模式**：每個 agent 500ms 輪詢、1 秒掃描、30 秒過期檢查（`fileWatcher.ts:1-23`）。hook 可靠的話可以縮減，但 3 秒的外部 session 掃描建議留著。
- **UI 有、工坊沒用到的設定**（等 UI 決定要不要藏）：`setShowHostDirectories`/`hostDirectory.ts`、`setWatchAllSessions`、外部素材資料夾、匯出／匯入格局、`exportFile`、`openSessionsFolder`、teams（`claudeTeamProvider.ts`）。

---

## 4. 程序與生命週期的耦合

| 現在的機制 | 位置 | Rust server 在程序內之後 |
|---|---|---|
| `start_and_open`：3100 有人聽就沿用，否則 `spawn_server` | `main.rs:1095-1113` | 第一個 instance 直接在程序內啟動 server |
| `gateway` 佔 3100，轉給 Node 的 13100 | `gateway.rs`，`main.rs:86-91, 1001` | 變成真正的 server 入口；`node_port` 的 +10000 偏移拿掉 |
| `clear_stale_server_records` | `main.rs:983-996` | 改成 server 自己寫和清 `servers/<自己 pid>-3100.json`（hook 要用） |
| `bundled_runtime`、`install_server_in_background`、npx 路徑、`installed_server_cli`、`local_fork_cli` | `main.rs:902-973`，`runtime.rs`，`scripts/build-runtime.py`，`build.rs:8-22` | 刪掉。但**前端靜態檔和 hook 腳本要換新的交付方式**（見第 5 節） |
| `platform::prepare` 建立 kill-on-close 的 Job，並把**工坊自己**也放進去 | `main.rs:599-616` | 還是要，但要改成在**開 PTY 時**建立，不能綁在開 server 上。現在非擁有者 instance 根本沒有 Job（`shells.rs` 開的 shell 也不在 Job 裡）。Unix 的 `killpg` 只處理 node 程序群組（`main.rs:699-714, 852-857`），PTY 的子程序要自己收 |
| `OWNED_SERVER`、`owns_server`、`wait_until_ready` | `main.rs:590, 1044-1067, 1115-1126` | 簡化成 `server: Option<Arc<Server>>` |
| 多開：`instances/`，擁有者關視窗後留在背景，每 2 秒輪詢別人關了沒 | `instances.rs`，`main.rs:1507-1534`，`OTHERS_POLL` `main.rs:1120` | **還是需要**：PTY 屬於第一個 instance，它要等所有 instance 都關了才能結束。比較好的做法：「開新視窗」改成同一個程序裡開新 window（`open_new_window` 目前是再執行一次 exe，`main.rs:1160-1166`），就不再有多程序共用；但 `run_in_main` 這類「唯一主視窗」的假設要跟著改 |
| `browser-control.json` 後開的贏，每 15 秒自我修復 | `browser.rs:2875-2890` | 單一程序之後就沒有這個競爭 |
| quick-swap：新版先開、連上舊版的 server，舊版關視窗後留在背景 | `scripts/quick-swap.ps1:1-5`，`swap-desktop.ps1` | **要重新設計**，見第 5 節 |

---

## 5. 計畫文件裡沒寫到的風險

1. **拿掉內附的 Node，會弄壞工坊自己的 plugin。** `plugin/hooks/hooks.json` 的 SessionStart 和 PreToolUse 跑的是 `node …zh-tw-context.js` 和 `node …trim-build-output.js`；answer-me-with-html 跑 `node am.mjs`（`plugin/skills/answer-me-with-html/SKILL.md:52-55`）。這些現在找得到 node，是因為內附 node 的資料夾被放進 agent 的 PATH（`main.rs:681-690, 815-822`）。用原生安裝檔裝 Claude、沒裝 Node 的機器，搬完就會壞。要嘛把這些 hook 也改成 Rust，要嘛保留一個 node。
2. **前端靜態檔目前是 Node 提供的**（fastify-static，`httpServer.ts:103-112`），而且 webview-ui 的 dist 包在 runtime.zip 裡。Rust server 要接手提供（含 SPA 備援），還要維持 `http://127.0.0.1:3100` 這個 origin，因為 capabilities 和 `is_app_navigation` 都綁在它上面（`main.rs:1072-1079`，`build.rs:50`）。
3. **多開和 quick-swap 會碰到版本錯位。** server 在程序內之後，它的版本等於「最早開的那個工坊 exe」。quick-swap 之後，新版的前端和新版的 Rust 連的是**舊版程序裡的 server**，而且新版程序的「直接呼叫」根本拿不到那個 server。第一次從 Node 版跨到 Rust 版時：新版看到 3100 已經被舊的 gateway 佔了，就不會自己開 server（`main.rs:1096`），之後所有直接呼叫都會失敗。要先決定：非擁有者 instance 走網路 API，或改成單一程序多視窗，或把 server 獨立成常駐程序。
4. **`office.rs` 寫死 3100**（`office.rs:14`）。開發版用 `PIXEL_AGENTS_APP_PORT=3199` 時，交接、LINE、手機連線**現在就會連到正式版的 server**（或因 token 不同而失敗）。這是現存的 bug，搬的時候要一起修。
5. **把 `webviewReady` 當 RPC 用很貴，而且有副作用。** 每次 MCP 呼叫、交接、LINE 查狀態都會觸發完整素材傳送、讀 `~/.claude/settings.json`，還可能送出 `hooksConsentRequest`（`clientMessageHandler.ts:576-700`）。另外，MCP 依賴「`requestDiagnostics` 的回覆一定排在 `webviewReady` 的同步回覆之後」這個順序（`office.rs:327-333`）。Rust 接手 `/ws` 的過渡期間，單一連線上的訊息順序一定要保持。
6. **env 衛生。** 工坊本身可能是從 Claude 裡啟動的（quick-swap 就是在工坊的 Claude 裡跑），所以工坊程序的 env 帶著 `CLAUDECODE` 這類值。現在是在 Node 子程序上清一次、Node 再清一次。搬進程序內之後，每個子程序（PTY、`shells.rs`、git…）都要用「兩份名單的聯集」逐一清掉。不要用 `set_var`，多執行緒下不安全。
7. **hook 找 server 的方式。** hook 讀 `servers/<pid>-<port>.json`，用 pid 確認活著（`serverRegistry.ts`）。程序內之後 pid 就是工坊自己，要確認：寫的時機、異常結束後的清理、跟 VS Code 版 pixel-agents 同時存在時 hook 會廣播給每個 server。
8. **「外部 agent」與狀態有兩三種定義**（見第 1 節最後）。合併時要明確選一份，並把頁面那條「過期權限泡泡」規則（`agent-status.js:252-255`）搬進 server，不然 LINE 和通知會誤報。
9. **重開後的 ghost。** Node 重開時會把工坊剛結束的 session 當成外部 agent 撿回來，`session-restore.js` 只能事後清掉（`:99-103`）。Rust server 有持久化的 agent 清單，可以從根本修掉。這也是驗證接回對話時的一個陷阱。
10. **agentId 每次重開 server 都會重新編號**（`agent-info.js:243-248`）。名字目前以 sessionId 為 key 存在 localStorage，但 `agent-names.json` 以 agentId 為 key（`mcp_bridge.rs:23`）。名字搬進 server 時要統一用 sessionId。
11. **claude-shim 還不能整個拿掉。** node-pty 的 PATHEXT bug 在 Rust spawner 可以自己解，所以空的 `claude` 記號檔（`main.rs:654-657`）可以拿掉；但 `--settings`/`--plugin-dir`/IDE port 這些，以及 Claude 結束後在 shell 裡再打 `claude`（`BASH_FUNC_claude`，`claude-shim.rs:191-197`），還是要靠 shim。
12. **終端機畫面還原**：MCP 已經在用 `vt100` 解析 replay（`terminal.rs:54-61`）。Rust server 可以考慮讓每個 PTY 常駐一份 `vt100` 鏡像，同時當 replay 來源和 `read_output` 的來源，但 serialize 的品質要用全螢幕 UI 實測過（計畫裡的第一個難點）。

---

## 優先清單：Rust server 上線後，把 X 換成直接呼叫（依省下的常駐成本與複雜度排序）

1. **狀態事件直接通知**：拿掉 `notify.js:84`（1 秒）、`line.js:453`（1 秒）、`card-callout.js:434`（300ms，隱藏時也跑）、`mcp-bridge.js:83`（2 秒）、`session-restore.js:88`（3 秒）這些 `setInterval`。改由 server 在狀態變化時直接呼叫 notify、LINE、phone_push、attention、agent_relay。這是最大的常駐成本，而且視窗看不到時也在跑。
2. **`office::open_session()` 改成 `server.agents()` 快照**：用在 `desktop_ops.rs:260-270`、`line/mod.rs:154,187`，MCP 則改走控制埠。省掉每次呼叫的數 MB 素材傳送和設定檔讀取。
3. **`terminal::read_output/shows_menu/send_text/send_key/follow` 改成直接呼叫 PTY 管理器**：不再每次開 `/terminal` ws、重新解析 replay。影響 lan、line、交接、MCP。
4. **lan 的 `snapshot/launch/closeAgent/folders` 和 desktop_ops 的 `projects/nameAgent` 改成直接呼叫**：拿掉 `run_in_main` 的資料查詢，只留 UI 對話框。
5. **sessionId、jsonl、cwd 直接取自 agent**：刪掉 `agent-info.js` 的對話清單攔截、`page-view.js` 的 `browser_sessions`/`__paResolveSession`、`transcript.rs` 的資料夾猜測、`worktree.js` 為了 sessionId 加進「+」清單的繞路、`launchedDirectories`。
6. **名字由 server 擁有**（以 sessionId 為 key，透過 `setDisplayNames` 推給 UI）：刪掉 `mcp-bridge.js`、`agent-names.json`、`__paDesktop.nameAgent`。
7. **外部 agent 的結束判斷搬進 server**（SessionEnd ＋ pid 檢查）：刪掉 `external-agents.js` 的 30 秒自動清理、`external_hosts` 的 `isEnded`、session-restore 的 ghost 清理。
8. **launch 改成 `launch(dir, kind, name) -> id`**：拿掉 `launchAgent` 加「等 `terminalSessionOpened`」、JS 輪詢 `terminalState`、`shell-launch` 記號檔（`arm_shell_launch`）。
9. **程序生命週期收斂**：刪掉 `spawn_server`、`OWNED_SERVER`、gateway 的轉送、`clear_stale_server_records`、`read_token`/`office_url` 的 token 檔、`runtime.rs`、`build-runtime.py`、npm/npx 那一段。先決條件是第 5 節的第 1、2、3 點有解。
10. **對話紀錄工具收成一份**：三份 `projects_dir`、兩份 `encode`、三套標題演算法合併；`chat_list`、`delete_conversation` 改用 server API，做完立刻廣播。
11. **`ide.rs` 的 shim 檔案交換**：server 知道 PTY 子程序的 pid，可以直接對應。省下的不多，排最後。

主要檔案（行號以 2026-12-22 工作樹為準）：
C:\work\alphacore\pixel-agents-app\src\main.rs
C:\work\alphacore\pixel-agents-app\src\gateway.rs
C:\work\alphacore\pixel-agents-app\src\instances.rs
C:\work\alphacore\pixel-agents-app\src\runtime.rs
C:\work\alphacore\pixel-agents-app\src\browser.rs
C:\work\alphacore\pixel-agents-app\src\desktop_ops.rs
C:\work\alphacore\pixel-agents-app\src\lan.rs
C:\work\alphacore\pixel-agents-app\src\line\mod.rs
C:\work\alphacore\pixel-agents-app\src\transcript.rs
C:\work\alphacore\pixel-agents-app\src\claude_sessions.rs
C:\work\alphacore\pixel-agents-app\src\chats.rs
C:\work\alphacore\pixel-agents-app\src\conversations.rs
C:\work\alphacore\pixel-agents-app\src\mcp_bridge.rs
C:\work\alphacore\pixel-agents-app\src\bin\pixel-agents-mcp\office.rs
C:\work\alphacore\pixel-agents-app\src\bin\pixel-agents-mcp\terminal.rs
C:\work\alphacore\pixel-agents-app\src\bin\pixel-agents-mcp\tools.rs
C:\work\alphacore\pixel-agents-app\src\bin\claude-shim.rs
C:\work\alphacore\pixel-agents-app\src\agent-info.js
C:\work\alphacore\pixel-agents-app\src\agent-status.js
C:\work\alphacore\pixel-agents-app\src\lan.js
C:\work\alphacore\pixel-agents-app\src\mcp-bridge.js
C:\work\alphacore\pixel-agents-app\src\notify.js
C:\work\alphacore\pixel-agents-app\src\line.js
C:\work\alphacore\pixel-agents-app\src\card-callout.js
C:\work\alphacore\pixel-agents-app\src\session-restore.js
C:\work\alphacore\pixel-agents-app\src\external-agents.js
C:\work\alphacore\pixel-agents-app\src\page-view.js
C:\work\alphacore\pixel-agents-app\src\shell-terminal.js
C:\work\alphacore\pixel-agents-app\plugin\hooks\hooks.json
C:\work\alphacore\pixel-agents-app\scripts\quick-swap.ps1
C:\work\alphacore\pixel-agents-app\pixel-agents\core\src\messages.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\server\src\httpServer.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\server\src\clientMessageHandler.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\server\src\fileWatcher.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\server\src\terminal\terminalRoutes.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\server\src\providers\hook\claude\hooks\serverRegistry.ts
