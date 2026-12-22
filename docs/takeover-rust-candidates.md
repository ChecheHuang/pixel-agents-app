# 接管 pixel-agents：哪些可以搬到 Rust（評估）

2026-12-22 的唯讀評估，接在 `docs/takeover-plan.md`（分階段計畫）與 `docs/takeover-inventory.md`（Node server ↔ 工坊的合併地圖）後面。那兩份已經講清楚的事（`/ws` 訊息清單、`run_in_main` 繞路、程序生命週期），這裡只引用、不重做。

**前提**：畫面（DOM、canvas、xterm.js）留在 WebView2；狀態、計時器、檔案／網路／程序、解析、決策、持久化都算候選。
**行數**：以 2026-12-22 讀到的工作樹為準。`agent-status.js`、`agent-info.js`、`external-agents.js`、`card-badges.js`、`usage-labels.js`、`main.rs` 正被別的 worker 修改（評估期間 `external-agents.js` 就從 165 行變成 98 行），數字會漂移。
**(a)／(b)／(c) 的行數都是估計**：依檔頭說明、函式清單、`invoke`／`localStorage`／計時器的位置抽查得出，沒有逐行標記。誤差抓 ±30%。

---

## 一頁摘要

### 注入腳本（`src/*.js`，不含 `*.test.js`）：67 支，22,463 行

主視窗注入 64 支（`main.rs` 的 `include_str!`）。另外 3 支跑在別的地方：`browser-links.js`、`browser-pick.js` 注入內建瀏覽器的分頁，`share-widget.js` 給分享頁的訪客。

| 類別 | 估計行數 | 比例 |
| --- | --- | --- |
| (a) 一定留在網頁層：畫面、DOM、事件接線、CSS | 約 17,000 | 76% |
| (b) 可以放進 Rust：狀態機、輪詢／計時器、資料整理、localStorage 持久化、只是在頁面和 Rust 之間轉手的呼叫 | 約 2,600 | 12% |
| (c) 只為了「蓋層」架構或 Node server 而存在，前端原生化、server 換成 Rust 後直接消失 | 約 2,800 | 12% |

**結論：注入腳本裡真正能搬進 Rust 的只有一成多。** 重的計算早就在 Rust 了：git（21 個指令）、檔案預覽與語法上色、LINE、通道、交接組字、天氣、用量估算。剩下的 (b) 雖然行數少，常駐成本和「頁面暫停就漏通知」的問題卻幾乎都在這裡，見下面前 10 名。

### fork 前端（`pixel-agents/webview-ui/src`，不含測試）：約 36,300 行

| 類別 | 估計行數 | 說明 |
| --- | --- | --- |
| (a) 畫面與「每格畫面、每次按鍵」都會跑的邏輯 | 約 34,700 | 元件、辦公室引擎（模擬＋繪製）、格局編輯器、角色編輯、音樂、終端機的輸入與選取、手機手勢 |
| (b) 不畫畫面、server 已有資料的推導 | 約 1,300 | `useExtensionMessages` 的工具／子代理狀態推導、`existingAgents` 對帳、家具目錄建構、格局序列化與遷移、名字、用量、對話清單整理 |
| (c) 蓋層或 VS Code 模式專用 | 約 300 | `extensionApi.ts`（230 行，給注入腳本的接口）、`transport/postMessageTransport.ts`（VS Code 模式） |

### 不在 server 裡、但執行時要 Node 的東西

1. **pixel-agents server 安裝進 `~/.claude/settings.json` 的 hook 與狀態列**：`node "<~/.pixel-agents/hooks/claude-hook.js>"`（`pixel-agents/server/src/providers/hook/claude/claudeHookEntries.ts:101-104`）。每個 hook 事件、每次狀態列重畫都會開一個 node。已規劃改成 Rust 的 `pixel-agents-hook`（`crates/server/Cargo.toml:10-13`）。
2. **工坊 plugin 的兩個 hook**：`plugin/hooks/hooks.json` 的 SessionStart 跑 `node zh-tw-context.js`，PreToolUse（Bash）跑 `node trim-build-output.js`。**每一次 Bash 工具呼叫都會開一個 node。**
3. **answer-me-with-html 的 CLI** `plugin/skills/answer-me-with-html/scripts/am.mjs`：第三方打包檔，16,537 行、1.28 MB，需要 Node 20 以上（`SKILL.md:52-55`）。
4. **connect-browser skill**：用 `node -e` 探測 dev server 的埠（`plugin/skills/connect-browser/SKILL.md:56`）。另外 plugin 的 chrome-devtools MCP 是 `npx -y chrome-devtools-mcp@1.16.0`（`src/main.rs:424-426`）。內附的 runtime 只有 `node.exe`、沒有 npm／npx（`scripts/build-runtime.py:10`），所以這一項本來就靠使用者自己裝的 Node，拿掉內附 Node 也不會變。

第 1～3 項現在能動，是因為內附 node 的資料夾被放在 agent 的 PATH 最前面（`src/main.rs:681-690`、`src/runtime.rs:52`）。拿掉內附 Node 之後，沒自己裝 Node 的機器這三項都會壞。

---

## 1. 每支注入腳本

欄位：行數、做什麼、(a)/(b)/(c) 估計、判定。依「(b) 搬到 Rust 的行數」由多到少排，同分的照 (c) 多到少。判定的說法：
- **留在 UI**：(a) 為主
- **大多搬 Rust**：(b) 為主
- **消失**：(c) 為主，原生化後不需要
- **混合**：寫出搬什麼

| 檔案 | 行數 | 做什麼 | (a) | (b) | (c) | 判定 |
| --- | ---: | --- | ---: | ---: | ---: | --- |
| `agent-status.js` | 516 | 頭上的「?」「!」泡泡、名字儲存與改名框、`waitingAgents`／`agentSummaries` | 266 | 140 | 110 | 混合：搬「等你」的判斷（`statusOf`，`:249-256`，含「過期權限泡泡不算」）與名字儲存（`:142-165`）；找 overlay 和 fiber 的部分消失 |
| `git.js` | 2486 | Git 面板（變更、diff、圖譜、提交） | 2216 | 120 | 150 | 留在 UI：區塊大小、收合、repo 選擇的持久化（`:44, :141, :198, :2269`）改進 prefs；掛在 pixel-agents 工具列與終端機容器上的部分消失 |
| `git-calc.js` | 185 | 變更清單分組、分支徽章、時間文字（純計算） | 65 | 120 | 0 | 可以併進 `git_status` 的回傳，**但效益很低**，見第 6 節「不建議搬」 |
| `card-callout.js` | 448 | 卡片旁的 RPG 對話框、工作列徽章 | 288 | 120 | 40 | 混合：「做完／等你」狀態機與 `attention_badge`（`:431` 的 300ms `setInterval`，隱藏時也跑）搬 Rust；對話框留下 |
| `terminal-bg.js` | 714 | 終端機背景圖、外觀面板 | 544 | 110 | 60 | 混合：每個 agent 的設定、**上傳圖片以 dataURL 存在 localStorage**（`:13, :448`）改存 Rust 的檔案 |
| `settings-backup.js` | 143 | 整份設定匯出／匯入 | 33 | 110 | 0 | 大多搬 Rust：設定都歸 Rust 管之後，匯出／匯入直接在 Rust 做，連金鑰以外的 Rust 設定一起 |
| `page-view.js` | 993 | HTML 頁面面板、對話列、標註 | 813 | 100 | 80 | 混合：偵測新頁面要掃 xterm 緩衝區（`:136-170`），加上 15 秒輪詢（`:194`），改成 Rust 掃 PTY 輸出或 `pages.rs` 監看發事件；`reportSessions`／`guessedSessions`（`:494-524`）消失 |
| `weather-live.js` | 120 | 即時天氣：定位、每 30 分鐘查一次、快取 | 20 | 100 | 0 | 大多搬 Rust：排程與快取放進 `weather.rs`，變了才發事件 |
| `inbox.js` | 564 | 收件匣五個分頁 | 454 | 90 | 20 | 留在 UI：等待清單和時長的推導改吃 server 狀態；`:558` 每秒重畫一次，改成事件觸發 |
| `voice-input.js` | 588 | 語音輸入、工具列按鈕、按住說話鍵 | 438 | 90 | 60 | 留在 UI（`SpeechRecognition` 只有網頁有）；快捷鍵、工具列隱藏與順序（`:15, :64, :85`）改進 prefs |
| `shell-terminal.js` | 562 | 「>_」開一般 shell、資料夾別名 | 330 | 90 | 142 | 混合：`arm_shell_launch` 記號檔繞路（`:1-6`）消失，改成 `launch(dir, kind=shell, name)`；舊別名的遷移（`:182-216`）做完就刪 |
| `phone-push.js` | 287 | 推到手機（LINE、ntfy）、設定視窗 | 197 | 90 | 0 | 混合：「做完一輪」的判斷與合併送出（FLUSH_MS）搬 Rust；設定視窗留下 |
| `session-restore.js` | 156 | 重開後接回上次的對話 | 50 | 90 | 16 | 大多搬 Rust：`:88` 每 3 秒的 `setInterval`（隱藏時也跑）消失，改由 server 記住開著哪些 session，順便從根本修掉 ghost；勾選清單留下 |
| `line.js` | 457 | LINE 遙控的設定視窗、監看 LINE agent | 377 | 80 | 0 | 混合：`:453` 每秒一次的 `setInterval` 監看搬到 server 的狀態事件；設定視窗留下 |
| `browser.js` | 415 | 內建瀏覽器的主畫面端 | 285 | 80 | 50 | 混合：`refreshGroups`、`syncOwners` 輪詢（`:398-399`）改成 `browser.rs` 推事件；擺法與寬度存 prefs；縮 `#root` 的蓋層手法消失 |
| `share-panel.js` | 697 | 公開網址的介面 | 607 | 80 | 10 | 留在 UI：`:692` 每 5 秒的 `pollTunnels` 是 `setInterval`（隱藏時也跑），改成 `tunnels.rs` 狀態變了才發事件 |
| `agent-link.js` | 117 | 兩個 agent 連結對話、自動轉送 | 47 | 70 | 0 | 大多搬 Rust：連結狀態、輪數上限與轉送（`:30-60`）適合放在 server 的狀態事件旁；目前連結只存在頁面記憶體，頁面暫停就停了 |
| `lan.js` | 206 | 手機連線視窗、snapshot／launch／closeAgent | 136 | 70 | 0 | 混合：給 Rust 查的四個資料入口直接呼叫 server（盤點文件 2a）；配對時每 2 秒查一次（`:115`）改成事件 |
| `update-check.js` | 108 | 自動檢查新版 | 48 | 60 | 0 | 大多搬 Rust：排程與「同一版只提示一次」放進 `update_check.rs`，有新版才發事件 |
| `worktree.js` | 120 | 開在獨立分支的 agent | 30 | 60 | 30 | 大多搬 Rust：「建 worktree → 加進 + 清單 → 開 Claude」整串變成一個指令；「加進清單才拿得到 sessionId」的繞路消失 |
| `file-drop.js` | 467 | 拖檔到終端機、貼截圖、拖資料夾 | 367 | 60 | 40 | 留在 UI：「存資料夾後等 `directorySaved`」改成直接呼叫 |
| `settings-integration.js` | 833 | 設定面板加的各列 | 623 | 60 | 150 | 混合：用 MutationObserver 找 React 面板、複製樣式的部分消失（變成 `SettingsModal` 的正常列）；讀寫 Rust 開關只是轉手 |
| `notify.js` | 95 | 等你回答時發系統通知 | 25 | 55 | 15 | 大多搬 Rust：`:84` 每秒的 `scan` 由 server 狀態變化直接呼叫 `notify.rs` |
| `chat-tools.js` | 396 | 「💬 新對話」的清單與搬移 | 280 | 50 | 66 | 混合：每 3 分鐘把對話資料夾登記進清單（`:391`）改由 server 處理；從「+」選單藏列的部分消失 |
| `browser-select.js` | 114 | 瀏覽器「送給 Claude」組訊息、挑對象 | 50 | 50 | 14 | 混合：訊息組成可以進 Rust（跟 `handoff` 同一類），貼進 xterm 留下 |
| `agent-info.js` | 309 | 包一層 WebSocket 拿 sessionId、資料夾對應、fiber 工具 | 39 | 40 | 230 | 消失：server 直接給 `session_id`／`jsonl_file`／`cwd`（盤點文件優先清單第 5 項） |
| `git-files.js` | 1092 | 檔案總管與檢視 | 1012 | 40 | 40 | 留在 UI |
| `shell-panel.js` | 462 | 檔案／Git 模式下的 shell 分頁 | 402 | 40 | 20 | 留在 UI；跟 Claude 的 xterm 借類別的繞路，原生化後直接 import |
| `card-badges.js` | 137 | 卡片右上的 📄、🌐、🔒 徽章 | 67 | 30 | 40 | 混合：`external_hosts` 的節流查詢改由 server 在 agent 上帶欄位 |
| `desktop-ops.js` | 265 | Claude Desktop 指揮時的確認、預覽 | 215 | 30 | 20 | 留在 UI：`projects`／`nameAgent` 這兩個查資料的入口改直接呼叫 |
| `window-title.js` | 50 | 視窗標題顯示目前的 agent | 20 | 30 | 0 | 混合：`:49` 每 500ms 檢查一次，改成切換 agent 或改名時才設 |
| `skills-panel.js` | 238 | 技能清單 | 210 | 28 | 0 | 留在 UI；「最近用過」可以進 `skills.rs` |
| `folder-picker.js` | 264 | 「瀏覽…」與資料夾右鍵 | 120 | 24 | 120 | 消失：變成 `DirectoryModal` 的正常按鈕 |
| `pets.js` | 173 | 辦公室小怪獸 | 150 | 23 | 0 | 留在 UI；哪隻跟哪個 agent 存成 agent 的屬性（以 sessionId 為 key） |
| `command-palette.js` | 420 | 指令面板 | 340 | 20 | 60 | 留在 UI：每打一個字都要篩選，不要過 IPC；「按畫面上那顆按鈕」的做法在原生前端改成直接呼叫 |
| `agent-handoff.js` | 412 | 傳訊息框、交接 | 352 | 20 | 40 | 留在 UI（組字早就在 Rust 了） |
| `conversation-delete.js` | 293 | 對話清單右鍵刪除、改名 | 133 | 20 | 140 | 消失：刪除後 server 立刻廣播，「先在畫面上藏起來」的手法不需要；選單變成清單元件的正常功能 |
| `desktop-panel.js` | 192 | 電腦操作總開關與指令框 | 172 | 20 | 0 | 留在 UI |
| `page-zoom.js` | 75 | 整頁縮放 | 55 | 20 | 0 | 留在 UI；比例已經另外交給 Rust（`set_page_zoom`），localStorage 那份重複了 |
| `phone-camera.js` | 200 | 手機即時取景（WebRTC） | 185 | 15 | 0 | 留在 UI（影像只能在網頁裡收） |
| `folder-name.js` | 74 | 從「+」開 agent 時自動用資料夾名取名 | 0 | 14 | 60 | 消失：`launch(dir, name)` 直接帶名字 |
| `ticker.js` | 213 | `__paEvery`、`__paOnUiChange`、`__paOnDomChange`、省電與 60fps 開關 | 20 | 45 | 148 | 消失：給注入腳本用的排程機制，原生化後由 React 的狀態驅動；三個開關進 prefs |
| `dock-drag.js` | 150 | 把檔案列拖到終端機 | 140 | 10 | 0 | 留在 UI |
| `git-dock.js` | 144 | 改 pixel-agents 終端機容器的 margin，騰出停靠區 | 34 | 10 | 100 | 消失：原生版直接排版 |
| `usage-labels.js` | 128 | 用量條改成 /usage 的樣子 | 60 | 8 | 60 | 消失：直接改 `usage/UsageBars.tsx` |
| `zh-tw.js` | 763 | 用對照表把畫面上的英文換成中文 | 680 | 0 | 83 | 消失：對照表裡的字搬進元件（還是 UI 文字，不進 Rust）；掃 DOM 換字的機制刪掉 |
| `terminal.js` | 266 | 終端機字級、吉祥物換頭像、關右鍵 | 116 | 0 | 150 | 消失：改 `TerminalPane` 的設定 |
| `layout.js` | 98 | 終端機開著時改成全寬 | 0 | 0 | 98 | 消失 |
| `mcp-bridge.js` | 84 | 每 2 秒把名字寫給 MCP | 0 | 0 | 84 | 消失：名字由 server 擁有後整支刪掉 |
| `space-pan.js` | 106 | 空白鍵＋左鍵平移辦公室 | 30 | 0 | 76 | 消失：在 `OfficeCanvas` 直接支援 |
| `page-links.js` | 192 | 終端機裡的頁面路徑、網址可以點 | 152 | 0 | 40 | 留在 UI；`__paEvery` 掃 `.xterm` 改成建立終端機時就註冊 |
| `agent-control.js` | 275 | 點選人物、方向鍵走路 | 235 | 0 | 40 | 留在 UI（每次按鍵、每格畫面都會跑） |
| `external-agents.js` | 98 | 外部 agent 右鍵選單 | 60 | 0 | 38 | 留在 UI；fiber 後備（`rootProps`）刪掉 |
| `theme.js` | 196 | 全域配色 | 166 | 0 | 30 | 留在 UI；`paintTerminals` 輪詢改成建立終端機時套用 |
| `terminal-scroll.js` | 78 | 捲到最下面的按鈕 | 60 | 0 | 18 | 留在 UI |
| `annotator.js` | 508 | 截圖標註 | 508 | 0 | 0 | 留在 UI |
| `git-style.js` | 505 | Git 面板 CSS | 505 | 0 | 0 | 留在 UI |
| `page-bridge.js` | 426 | 頁面 iframe 裡的橋接 | 426 | 0 | 0 | 留在 UI（跑在沙箱 iframe 裡） |
| `terminal-weather.js` | 393 | 天氣動畫 | 393 | 0 | 0 | 留在 UI |
| `share-widget.js` | 355 | 訪客頁的留言小工具 | 355 | 0 | 0 | 留在 UI（跑在訪客的瀏覽器） |
| `image-gallery.js` | 340 | 圖片面板 | 340 | 0 | 0 | 留在 UI |
| `ui-kit.js` | 306 | 共用彈窗、按鈕 | 306 | 0 | 0 | 留在 UI（原生化後換成元件） |
| `browser-pick.js` | 131 | 瀏覽器分頁裡的選取輔助 | 131 | 0 | 0 | 留在 UI（跑在外部網頁裡） |
| `voice-field.js` | 108 | 輸入框旁的麥克風 | 108 | 0 | 0 | 留在 UI |
| `git-menu.js` | 94 | Git 右鍵選單 | 94 | 0 | 0 | 留在 UI |
| `scrollbar.js` | 38 | 捲軸樣式 | 38 | 0 | 0 | 留在 UI |
| `browser-links.js` | 25 | 分頁裡 Ctrl＋點開新分頁 | 25 | 0 | 0 | 留在 UI（跑在外部網頁裡） |
| **合計** | **22,463** | | **17,043** | **2,632** | **2,788** | |

### 補充：一定要搬出頁面的計時器（第三階段「整頁暫停」的前提）

計畫第三階段第 2 步要在看不到時暫停整頁（`TrySuspend`）。下面這些用的是 `setInterval`，**正是因為視窗看不到時也要跑**；不先搬走，頁面一暫停就會漏通知或漏記錄：

| 位置 | 間隔 | 搬到哪 |
| --- | --- | --- |
| `card-callout.js:431` | 300ms | server 狀態事件 → `attention` 徽章 |
| `notify.js:84` | 1 秒 | server 狀態事件 → `notify.rs` |
| `line.js:453` | 1 秒 | server 狀態事件 → `line/` |
| `mcp-bridge.js:83` | 2 秒 | 刪掉（名字由 server 擁有） |
| `session-restore.js:88` | 3 秒 | server 自己記錄 |
| `share-panel.js:692` | 5 秒 | `tunnels.rs` 狀態變了才發事件（這一個不必在背景跑，用 `setInterval` 只是寫法問題） |

`lan.js:115` 和 `line.js:420` 只在對話框開著時跑，不影響暫停。

---

## 2. fork 前端：哪些不畫畫面的邏輯可以交給 Rust

### 界線在哪

**以「多久變一次」決定，不是以「是不是邏輯」。**

- **每格畫面、每次按鍵、每次滑鼠移動都會變的，留在 JS。** IPC 一趟（序列化 → WebView2 訊息 → Rust → 回來）在 Windows 上通常是毫秒等級；一格畫面只有 16～33ms，在這種頻率過 IPC 只會更慢、更卡。屬於這一類的：
  - 角色走路與找路（`office/layout/tileMap.ts:38` 的 `findPath`）、`officeState.ts`（1,322 行）的模擬
  - 格局編輯器的拖放與復原（`hooks/useEditorActions.ts`、`office/editor/*`）
  - 終端機的輸入、選取、觸控手勢（`terminal/*`）
  - 指令面板的即時篩選
- **跟著 agent 事件變（一秒最多幾次），而且頁面以外也有人要用（通知、LINE、MCP、手機），或要持久保存的，放 Rust。** 前端只收結果。
- **資料是 server 給的、前端只負責再推導一次的，在 server 推導好再送**，前提是推導結果不只畫面要用。只有畫面要用的推導（例如把工具清單變成泡泡），留在前端比較省事。

### 具體候選（約 1,300 行，估計）

| 位置 | 現在做什麼 | 建議 |
| --- | --- | --- |
| `hooks/useExtensionMessages.ts:510-622`（`agentToolStart`／`Done`／`ToolsClear`）、`:623-635`（`agentStatus`） | 從工具事件推出「每個 agent 現在有哪些工具、在不在等權限、要不要生子代理人物」 | **「在不在等你」這個判斷要搬到 server**：它跟注入腳本的 `agent-status.js:249-256`、MCP 的 `office.rs:180-191` 是同一件事的三份實作（盤點文件第 1 節最後）。server 送出 `waitingKind: question \| permission \| null`，前端、通知、LINE 都讀它。工具清單的累積、子代理人物的建立規則跟辦公室的畫面綁在一起，留在前端 |
| `office/engine/existingAgents.ts:54-111` | 重連後對帳「畫面上有、server 沒有」的 agent | server 有持久化的 agent 清單後，送完整快照就好，這段可以大幅縮短 |
| `office/layout/furnitureCatalog.ts:71`（`buildDynamicCatalog`） | 從素材清單建家具目錄 | 素材在 Rust 載入時一起算好送出（只在啟動或素材變了時跑一次） |
| `office/layout/layoutSerializer.ts:281-334`（序列化、反序列化、`migrateLayoutColors`） | 格局 JSON 的讀寫與舊格式遷移 | 遷移和驗證放在 Rust 讀 `layout.json` 的那一刻（「生成時驗證」）；`layoutToTileMap`、`getBlockedTiles` 這類每次編輯都要算的留在前端 |
| `displayNames.ts` | 卡片、終端機、人物腳下要顯示的名字 | 名字的來源與以 sessionId 為 key 的儲存搬到 server（盤點文件優先清單第 6 項）；排版用的 `cardLabel` 這類小函式留在前端 |
| `usage/usageStore.ts:28-78` | 收 `usageLimits`、記序號 | 不用搬，已經是 server 送來的資料；直接畫就好 |
| `conversations/recent.ts`、`useConversations.ts` | 最近對話的整理 | server 已經有排好序的清單，前端只要分頁 |
| `characters/profiles.ts:185-231`（設定檔名、解析）、`characters/history.ts` | 角色設定的檔案格式 | 讀寫檔案這一段在 Rust；編輯中的像素操作（`paintPixel`）留在前端 |

**不要搬的**：`office/colorize.ts`（依顏色快取的像素轉換，`:13`）只在換顏色時算一次。搬到 Rust 的話，結果要用像素陣列過 IPC 送回來，比在前端算還貴。

### 素材的傳送格式（順帶一提）

Node 把 PNG 解碼成「每個像素一個 hex 字串」的 `string[][]`（`pixel-agents/core/src/assets/loader.ts:5, 31-62`），再用 JSON 送。盤點文件說的「每次 `webviewReady` 回數 MB」就是這個。

Rust 照搬這個格式最安全（計畫規定訊息格式不變，`takeover-plan.md:101`）。等 Node 拆掉之後，可以考慮下面兩種做法之一，傳輸量會差一個數量級以上：
- 改送 PNG 原檔，前端用 `createImageBitmap` 解碼
- 建置時就先算好

這件事跟「搬到 Rust」無關，而是格式本身就浪費，所以排在最後、單獨做。

### Rust → WASM 跑辦公室引擎：不建議

- **繪製**：`gameLoop.ts:17-40` 每格呼叫一次 `render`。sprite 先快取成畫布（`office/sprites/spriteCache.ts`），每格只是幾十次 `drawImage`／`fillRect`（`renderer.ts`、`characters/renderer.ts` 共約 20 處繪製呼叫）。WASM 沒辦法直接碰 Canvas 2D：每一次 `drawImage` 都要經過 `web-sys` 的 JS 黏合層，**呼叫次數不變，還多了一層邊界成本**。真正的成本在 GPU 合成和 WebView2 的繪製管線，換語言動不到。
- **模擬**：幾個到幾十個角色、在小格子上 BFS 找路，JS 的 JIT 本來就夠快。WASM 省下的時間在量測誤差以內。
- **已經做掉的大頭**：畫布寬度是 0 時不畫（`gameLoop.ts:32-37`）、`ticker.js` 把 rAF 壓在 30／15 fps。計畫裡也記錄過「終端機改 GPU 繪製反而更慢」（`takeover-plan.md:23`）。
- **代價**：多一套建置工具鏈（wasm-pack、wasm-bindgen），除錯變難，引擎跟 React 狀態之間的資料要來回複製。
- **結論**：量不出可以感覺到的差距，不做。要壓辦公室的成本，就繼續「看不到就不畫、沒變就不畫」（例如所有角色都靜止時停掉迴圈）。

### 傳輸改成 Tauri IPC？不建議

server 在同一個程序之後，主視窗理論上可以不走 `/ws`、改用 Tauri 的 `invoke`／事件。但 MCP（`office.rs`）、hook 的 POST、手機都還需要網路入口（盤點文件 2c、3b），`/ws` 一定會留著。前端也跟著改走 IPC，等於維護兩套傳輸，省下的只有本機 loopback 的一點開銷。維持 WebSocket。

---

## 3. 其他執行時的非 Rust 程式

| 項目 | 現在 | 可以改成 Rust 嗎 | 代價 | Node 拿掉、沒有移植時會怎樣 |
| --- | --- | --- | --- | --- |
| Claude hook（`claude-hook.ts` 77 行＋`serverRegistry.ts` 157 行） | server 安裝成 `node "<路徑>"`，每個 hook 事件跑一次 | **可以，已規劃**：`pixel-agents-hook`（`crates/server/Cargo.toml:10-13`） | 主要難在設定檔的新舊交接（計畫「兩個難點」第 2 點），程式本身不大 | 每個事件都報 hook 錯誤，agent 狀態只剩 JSONL 輪詢的後備 |
| 狀態列包裝（`claude-statusline.ts` 123 行） | 同上，每次狀態列重畫跑一次 | **可以**：同一支 `pixel-agents-hook` 的子指令 | 要原樣執行使用者自己的狀態列（`--wrap` 之後 base64url 解碼），stdin、env、結束碼都要照傳 | 狀態列不見（連使用者自己的也一起），用量條不再更新 |
| `plugin/hooks/zh-tw-context.js`（31 行，SessionStart） | `node` 輸出一段固定的指示 | **可以**：當 `pixel-agents-hook` 或 `claude-shim` 的子指令，約 30 行 | 很小。要同時改 `plugin/hooks/hooks.json` 和 `main.rs` 寫出 plugin 的那一段 | 每次開 session 報 hook 錯誤，繁中與回覆風格的指示沒了 |
| `plugin/hooks/trim-build-output.js`（35 行＋測試 23 行，PreToolUse Bash） | **每次 Bash 工具呼叫都開一個 node** | **可以，建議做**：同上當子指令，正規表示式照搬（`crates/server` 已經有 `regex`，`Cargo.toml:41`），測試一起搬 | 約 60 行。效益是每次 Bash 呼叫少一次 node 啟動（通常是幾十毫秒） | 每次 Bash 呼叫都報 hook 錯誤，cargo 輸出不再裁短 |
| `answer-me-with-html/scripts/am.mjs`（1.28 MB，第三方打包） | `node am.mjs render/patch/video…`；用到 `node:child_process`、`http`、`vm`、`crypto`、`fs` | **不建議**：上游的產物（檔頭寫 generated by `scripts/build.mjs`），含數學排版（temml）、影片、本機 server。改寫等於自己維護一份分支 | — | 這個 skill 整個不能用；工坊的頁面面板（`pages.rs:8, 27` 依賴它的 `recordProject`）也就沒有新頁面 |
| `connect-browser` 的 `node -e` 探埠（`SKILL.md:56`） | agent 照 skill 執行 | 改 skill 的文字就好（用 `curl`，或交給 chrome-devtools MCP），不需要 Rust | 很小 | 只有這一步失敗，agent 通常會自己換方法 |
| chrome-devtools MCP（`main.rs:424-426`，`npx`） | 本來就靠使用者的 npm | 不搬（Google 的 npm 套件） | — | 不受影響（內附的 runtime 沒有 npx） |
| `files/office.rs:77` 的 PowerShell | 呼叫已安裝的 Office（COM）把 pptx、xlsx 轉成 PDF | 不搬：PowerShell 是 Windows 內建，COM 自動化改用 `windows` crate 寫沒有好處 | — | 不受影響 |
| `dev_quick_swap`（`main.rs:1181`，pwsh） | 只有開發版用 | 不搬 | — | 不受影響 |

**am.mjs 的建議做法**：比照 ffmpeg（`recording.rs:30-33, 204-246`）和 devtunnel（`devtunnels.rs:112-113`）：
1. 先找使用者 PATH 上的 `node`。
2. 找不到，就在第一次用到這個 skill 時，經使用者同意，用 `verified_download` 下載**釘版本＋SHA-256** 的 Node 到 app 資料夾。
3. 只把那個資料夾加進 agent 的 PATH。

這樣安裝檔不含 Node（達成計畫的完成條件），skill 也不會無聲壞掉。代價：
- 第一次用要下載約 30 MB
- `SKILL.md:52` 寫「找不到 node 時…」的那段要配合改

---

## 4. 建置與發布工具：搬完之後哪些不需要

不建議把開發者腳本改寫成 Rust，沒有具體好處。只列搬完之後會變成多餘的：

| 檔案 | 搬完之後 |
| --- | --- |
| `scripts/build-runtime.py` | **整支刪掉**（只負責打包內附的 Node 和 pixel-agents，`:2-10`） |
| `scripts/build-windows.sh` | 刪掉 runtime 那一階段（`:5, :26, :30` 的 `PA_RUNTIME_ZIP`）；`:18` 用 node 讀 `tauri.conf.json` 可以留著，因為前端用 vite 建置本來就要 Node（**Node 仍是開發與建置的依賴，只是不再出現在使用者的電腦上**） |
| `.github/workflows/build-macos.yml` | 刪掉 `build-runtime.py` 那一步（`:31-33`）；`setup-node`（`:20-22`）留著給前端建置用 |
| `build.rs` 的 `PA_RUNTIME_ZIP` 內嵌 | 刪掉（盤點文件第 4 節） |
| `scripts/server-conformance/` | 「對 Node 錄 golden」那一半變成多餘；golden 檔和 `run.mjs` 可以留著，當 Rust server 的黑箱回歸測試（它只用 Node 內建模組，`README.md` 的需求一節） |
| `scripts/term-fidelity/`（`bench-node.mjs`、`xterm-lib.mjs`…） | 終端機鏡像選定、驗證完之後就是一次性工具，可以刪，或只留結果 |
| `scripts/quick-swap.ps1`、`swap-desktop.ps1`、`release-windows.ps1:89` | **不是多餘，是要重新設計**：前提「新版連上同一個 Node server」不存在了（盤點文件第 5 節第 3 點） |
| `scripts/perf-snapshot.ps1:49`、`measure-perf.ps1:5` | 說明文字提到 node server 的地方要改；量測本身照用 |

---

## 5. 頁面裡存的狀態（localStorage）

### 為什麼要搬

- **localStorage 以 origin 為單位，port 也算在內。** 開發版用 3199、正式版用 3100，兩邊本來就各存一份；哪天 port 或主機名稱變了，所有設定就靜靜地全沒了。
- **Rust、MCP、LINE、手機讀不到。** 所以才有每 2 秒把名字寫成檔案的 `mcp-bridge.js`，和 `run_in_main` 跑回頁面查名字（`desktop_ops.rs:173-178`）。
- **容量有上限**（每個 origin 約 5～10 MB），而終端機背景把上傳的圖片以 dataURL 存在裡面（`terminal-bg.js:25, :448`）。`settings-backup.js:28-30` 也因為這樣要分段做 base64。
- **頁面暫停或重新整理的時機會影響寫入**（例如 `session-restore.js` 要「等一下確認工坊還活著才寫」，`:8` 起的說明）。
- `settings-backup.js` 已經能匯出（`:9-13` 依前綴挑 key），但 Rust 那邊的設定要一項一項列（`:45-52`），而且分成兩個來源。

### 每一個 key

「去處」一欄：
- **Rust 專屬**：搬進 server 或對應的 Rust 模組，前端只讀
- **prefs**：搬進一份 Rust 擁有的偏好設定檔
- **留在頁面**：只影響這次畫面的暫時狀態

| key | 寫在哪 | 存什麼 | 去處 |
| --- | --- | --- | --- |
| `pixel-agents-app:agent-names` | `agent-status.js:14`（`mcp-bridge.js:10` 也讀） | agent 名字，key 是 `session:<id>` 或這一輪的暫時 key | **Rust 專屬**（server 擁有、以 sessionId 為 key；盤點文件第 5 節第 10 點） |
| `pixel-agents-app:agent-names-chosen` | `agent-status.js:152` | 使用者自己挑過的名字 | **Rust 專屬**（同上） |
| `pixel-agents-app:open-sessions` | `session-restore.js:36` | 上次開著哪些對話、正在看哪一個 | **Rust 專屬**（server 記錄） |
| `pixel-agents-app:pets` | `pets.js:10` | 哪隻小怪獸跟哪個 agent | **Rust 專屬**（agent 屬性，sessionId 為 key） |
| `pixel-agents-app:terminal-bg` | `terminal-bg.js:10` | 每個 agent 的背景、遮罩、天氣設定 | **Rust 專屬**（同上，sessionId 為 key） |
| `pixel-agents-app:terminal-bg-image:<id>` | `terminal-bg.js:13, :448` | 使用者上傳的圖片（dataURL，可能好幾 MB） | **Rust 存成檔案**，前端用網址讀，不再塞 localStorage |
| `pixel-agents-app:terminal-bg-custom` | `terminal-bg.js:12, :112-115` | 舊格式的圖片（遷移用） | 遷移完刪掉 |
| `pixel-agents-app:live-weather-city`、`live-weather-cache` | `weather-live.js:12, :14` | 選的城市、上次的天氣 | **Rust 專屬**（`weather.rs`；快取本來就不匯出，`settings-backup.js:11`） |
| `pixel-agents-app:update-notified` | `update-check.js:15` | 已經提示過的版本 | **Rust 專屬**（`update_check.rs`） |
| `pa-tunnel-provider` | `share-panel.js:333` | 上次用 Cloudflare 還是 Dev Tunnels | **Rust 專屬**（`tunnels.rs`） |
| `pixel-agents-app:attention-badge`、`attention-bubble` | `card-callout.js:114` | 工作列徽章、右下泡泡開不開 | **Rust 專屬**（徽章的決定搬到 Rust 後，開關也要在那邊） |
| `pixel-agents-app:page-zoom` | `page-zoom.js:6`、`browser.js:34` | 整頁縮放比例 | **Rust 專屬**（已經有 `set_page_zoom`，localStorage 是重複的一份） |
| `pixel-agents-app:browser-placement`、`browser-dock-width` | `browser.js:22-23` | 瀏覽器用獨立視窗還是右欄、右欄寬度 | **Rust 專屬**（`browser.rs` 已經有 `browser_placement_state`） |
| `pixel-agents-app:power-save` | `ticker.js:115` | 省電模式 | prefs（第三階段 Rust 也要看得到） |
| `pixel-agents-app:smooth-60fps` | `ticker.js:142` | 60 fps 開關 | prefs |
| `pixel-agents-app:dock-background` | `ticker.js:87` | 停靠區要不要透出背景 | prefs |
| `pixel-agents-app:voice-hold-key` | `voice-input.js:15` | 按住說話鍵 | prefs |
| `pixel-agents-app:toolbar-hidden`、`toolbar-order` | `voice-input.js:64, :85` | 工具列按鈕的顯示與順序 | prefs |
| `pixel-agents-app:handoff-attach` | `agent-handoff.js:19` | 傳訊息時預設附不附上回覆 | prefs |
| `pixel-agents-app:command-usage` | `command-palette.js:55` | 每個指令用了幾次 | prefs |
| `pixel-agents-app:skills-recent` | `skills-panel.js:14` | 最近用過的 skill | prefs（或 `skills.rs`） |
| `pixel-agents-app:git-sizes`、`git-collapsed-groups`、`side-collapsed` | `git.js:44, :141, :2269` | Git 面板的區塊大小、收合 | prefs |
| `pixel-agents-app:git-repo-choice` | `git.js:198` | 每個資料夾選了哪個 repo | prefs（以路徑為 key，跟著資料夾走） |
| `pixel-agents-app:dock-height` | `git-dock.js:15` | 檢視與終端機的分隔高度 | prefs |
| `pixel-agents-app:topbar-collapsed` | `terminal-bg.js:34` | 終端機工具列收起 | prefs |
| `pa-chats-collapsed` | `chat-tools.js:309` | 對話清單收合 | prefs |
| `pixel-agents-app:settings-tab` | `settings-integration.js:445` | 設定面板上次開的分頁 | 留在頁面（也可以進 prefs，無所謂） |
| `pa-folder-aliases` | `shell-terminal.js:182` | 舊版的資料夾別名（只剩遷移） | 遷移完刪掉 |
| `pixel-agents.conversationExpandedDirectories` | fork `constants.ts:773` | 對話清單展開了哪些資料夾 | prefs |
| `pixel-agents.conversationSidebarShut` | fork `constants.ts:775` | 對話側欄關閉 | prefs |
| `pixel-agents.radio` | fork `constants.ts:849` | 收音機音量與曲風 | prefs |
| （sessionStorage）`pixel-agents-app:run` | `agent-info.js:267` | 這一輪的 id，給暫時 key 用 | **消失**（名字改用 sessionId 之後不需要暫時 key） |

`settings-backup.js:11` 的略過清單裡有 `pixel-agents-app:workspace`、`pixel-agents-app:settings-collapsed`，但現在沒有任何腳本寫這兩個 key（舊名字），搬的時候順手清掉。

### 建議的做法

1. **一份 Rust 擁有的 `prefs.json`**：key-value，寫入用暫存檔＋改名（atomic write），變了就廣播給所有視窗。
2. **啟動時同步帶進頁面**：比照主題的 `window.__PA_THEME`（`theme.js` 檔頭），在 `initialization_script` 裡塞一份初始值。這樣頁面讀取仍然是同步的，不會先閃預設值；寫入走 `invoke`，連續變動（拖分隔線）做 debounce。
3. **跟 agent 有關的（名字、小怪獸、背景）不放 prefs**，放 server 的 agent 資料，以 sessionId 為 key。
4. **圖片存成檔案**，前端用網址讀。
5. **整份設定匯出改由 Rust 做**：prefs、Rust 各模組的開關、資料夾名稱一次匯出，前端只剩「選檔案」和「顯示結果」。
6. **第一次啟動做一次遷移**：讀頁面的 localStorage → 寫進 Rust → 標記已遷移。開發版（3199）和正式版的 localStorage 本來就分開，兩邊各自遷移。

---

## 6. 建議的順序（對齊計畫的階段）

### 跟著第二階段（Rust server）一起做

| 計畫步驟 | 一起做的事 |
| --- | --- |
| 第 1 步：終端機 | 新頁面偵測從「掃 xterm 緩衝區＋15 秒輪詢」（`page-view.js:136-216`）改成 server 掃 PTY 輸出（或 `pages.rs` 監看）發事件。`launch` 帶 `kind=shell`，`arm_shell_launch` 記號檔（`shell-terminal.js`）退場 |
| 第 2 步：對話紀錄與狀態 | ① **「在等你」的判斷收成 server 的一份**（含 `agent-status.js:252-255` 的過期泡泡規則）。② **通知、LINE、手機推播、工作列徽章、連結對話改成 server 狀態事件的訂閱者**：拿掉 `notify.js:84`、`line.js:453`、`card-callout.js:431`；`phone-push.js`、`agent-link.js` 的判斷進 Rust。③ **名字、小怪獸、背景設定改由 server 擁有，以 sessionId 為 key**：拿掉 `mcp-bridge.js`、`agent-info.js` 的暫時 key。④ 開著的 session 由 server 記錄（`session-restore.js:88`）。⑤ 外部 agent 已結束由 server 判斷（`card-badges.js` 的 `isEnded`） |
| 第 3 步：hook 與狀態列 | `pixel-agents-hook` 同時接手 plugin 的 `zh-tw-context`、`trim-build-output` 兩個子指令，一次改完 `hooks.json` 和 `~/.claude/settings.json` 的交接 |
| 第 4 步：其餘 | `launch(dir, kind, name) -> id`：`worktree.js`、`folder-name.js`、`lan.js` 的 launch 一起改。刪除對話後立刻廣播（`conversation-delete.js` 藏列的手法退場）。資料夾清單直接呼叫（`file-drop.js`、`chat-tools.js:391`） |
| 第 5 步：拿掉 Node | am.mjs 改成「需要時才下載釘版本的 Node」；改 connect-browser skill 的 `node -e`；刪 `build-runtime.py` 等（第 4 節） |

### 跟著第一階段（前端原生化）一起做

(c) 類的檔案在搬進前端原始碼時直接刪掉，不要原樣搬：
- `agent-info.js`、`mcp-bridge.js`（要等第二階段第 2 步）
- `layout.js`、`git-dock.js`、`space-pan.js`、`folder-picker.js`、`usage-labels.js`、`zh-tw.js`（對照表的字搬進元件）、`terminal.js`
- `ticker.js` 的排程機制
- fork 的 `extensionApi.ts`

計畫第一階段第 4 步「收尾」原本就有這些。

### 獨立做（隨時可以做，但要在第三階段「整頁暫停」之前做完）

1. **prefs 存放區＋遷移＋Rust 版的整份設定匯出**（第 5 節）；終端機背景圖改存檔案。
2. **Rust 自己有的狀態，改成推事件**：
   - `share-panel.js:692`（通道）
   - `browser.js:398-399`（分頁群組）
   - `lan.js:115`（配對）
   - `window-title.js:49`
3. **排程搬進 Rust**：`weather-live.js`（30 分鐘）、`update-check.js`（24 小時）。

### 建議**不要**搬到 Rust 的

| 項目 | 原因 |
| --- | --- |
| 辦公室引擎改成 Rust→WASM（`office/engine`） | 繪製是對快取畫布做 `drawImage`，WASM 呼叫 Canvas 要經過 JS 黏合層，呼叫次數不變；模擬量很小。量不出差距，還多一套工具鏈（第 2 節） |
| 辦公室模擬、找路、格局編輯器、角色像素編輯 | 每格畫面或每次輸入都會跑，過 IPC 只會更慢 |
| xterm.js 與終端機的輸入、選取、觸控 | 每次按鍵都會跑；計畫已經決定終端機留在網頁 |
| 指令面板的即時篩選、`git-calc.js` 的清單整理 | 每打一個字或每次重畫就跑；資料本來就在頁面裡，搬過去多一趟 IPC，好處只是「邏輯在 Rust」。`git-calc.js` 頂多併進 `git_status` 的回傳，效益很低，不排 |
| 語音辨識（`voice-input.js`）、手機取景（WebRTC，`phone-camera.js`）、截圖標註（`annotator.js`） | 用的是只有網頁才有的 API（`SpeechRecognition`、`RTCPeerConnection`、canvas） |
| `page-bridge.js`、`share-widget.js`、`browser-pick.js`、`browser-links.js` | 跑在別的 origin（沙箱 iframe、訪客的瀏覽器、外部網頁），只能是 JS |
| 繁中對照表的字 | 是 UI 文字，應該進元件，不是進 Rust |
| `office/colorize.ts` | 換色時才算一次而且有快取；搬過去要用像素陣列過 IPC 送回來，更貴 |
| 音樂（`music/*`） | WebAudio，只能在網頁 |
| 主視窗的傳輸改成 Tauri IPC | `/ws` 一定要留給 MCP、hook、手機；維護兩套傳輸沒有對應的好處 |
| `am.mjs` | 第三方 1.28 MB 打包檔，用到大量 Node API；改寫等於自己維護一份分支。改成需要時才下載 Node |
| chrome-devtools MCP | Google 的 npm 套件，本來就靠使用者自己的 npx |
| `files/office.rs` 的 PowerShell＋COM 轉檔 | 用的是 Windows 內建與已安裝的 Office，改寫沒有好處 |
| `scripts/*.ps1`、`*.py`、`server-conformance`、`term-fidelity` | 開發者工具，改寫成 Rust 沒有具體好處；搬完後該刪的刪（第 4 節） |

---

主要相關檔案：
C:\work\alphacore\pixel-agents-app\docs\takeover-plan.md
C:\work\alphacore\pixel-agents-app\docs\takeover-inventory.md
C:\work\alphacore\pixel-agents-app\src\agent-status.js
C:\work\alphacore\pixel-agents-app\src\card-callout.js
C:\work\alphacore\pixel-agents-app\src\notify.js
C:\work\alphacore\pixel-agents-app\src\line.js
C:\work\alphacore\pixel-agents-app\src\session-restore.js
C:\work\alphacore\pixel-agents-app\src\mcp-bridge.js
C:\work\alphacore\pixel-agents-app\src\agent-info.js
C:\work\alphacore\pixel-agents-app\src\page-view.js
C:\work\alphacore\pixel-agents-app\src\terminal-bg.js
C:\work\alphacore\pixel-agents-app\src\settings-backup.js
C:\work\alphacore\pixel-agents-app\plugin\hooks\hooks.json
C:\work\alphacore\pixel-agents-app\plugin\skills\answer-me-with-html\SKILL.md
C:\work\alphacore\pixel-agents-app\crates\server\Cargo.toml
C:\work\alphacore\pixel-agents-app\pixel-agents\webview-ui\src\hooks\useExtensionMessages.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\webview-ui\src\office\engine\gameLoop.ts
C:\work\alphacore\pixel-agents-app\pixel-agents\core\src\assets\loader.ts
