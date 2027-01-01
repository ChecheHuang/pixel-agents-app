---
name: connect-browser
description: 用使用者自己開著的 Chrome（登入狀態、擴充功能都在），依任務分兩條路：開發驗證用 chrome-devtools MCP（--autoConnect）接上、偵測 dev server；代辦類（操作使用者自己 Chrome 裡的 Gmail／Drive 等；一般「幫我查」網頁在工坊裡先用內建瀏覽器 app-browser，不走這個）改用工坊內建的 chrome_* 工具（pixel-agents MCP，連線與狀態由工坊負責），先徵求同意，要動 Google 服務時再鎖定一個 Google 帳號。本技能只負責「接上線」與守住帳號，不負責截圖策略或驗證內容。使用時機：任何要用 chrome-devtools 或 chrome_* 的任務，呼叫之前都先跑，包括 (1) 視覺驗證、UI 改動後確認、版面／配色／RWD 檢查 (2) 截圖、錄畫面 (3) 讀 console error、DOM 狀態、network request 來除錯 (4) 操作頁面（點擊、填表、切主題、改 localStorage）(5) 使用者說「幫我查」、查訂單／物流、操作 Gmail、Drive、Docs、Sheets、Calendar、YouTube。觸發關鍵詞：開瀏覽器、看畫面、截圖、視覺驗證、驗證畫面、確認版面、跑一下看看、瀏覽器、browser、screenshot、devtools、console、Chrome、幫我查、連瀏覽器、接 Chrome、確認 Google 帳號、用哪個 Google 帳號。
---

# Connect Browser

接上使用者**自己開著的 Chrome**，然後交棒。不要在這個技能裡做截圖比對或驗證判斷。這次對話已經跑過的步驟（同意、帳號鎖定）不要重跑，直接沿用。

兩組工具，依任務類型選一組，同一個任務只用其中一組：

- **代辦類 → 工坊的 `chrome_*` 工具**（pixel-agents MCP）：`chrome_list`、`chrome_open`、`chrome_read`、`chrome_click`、`chrome_type`、`chrome_screenshot`、`chrome_close_tab`。連線由工坊自己維持，不需要 Node，狀態在工具列的 Chrome 按鈕上看得到（綠點＝已連上、橘點＝可以連、灰點＝沒開遠端除錯）。元素編號的用法跟 `browser_*` 一樣。
- **開發驗證 → chrome-devtools MCP**（工具名稱含 `chrome-devtools`，例如 `list_pages`、`new_page`）：要讀 console、network、效能、模擬裝置時才需要它。由 Pixel Agents 小程式的 plugin 提供（`--autoConnect`）；使用者若另外自己裝了 chrome-devtools MCP，用哪一組都可以。

## 鐵則

- **只用使用者開著的瀏覽器**：連使用者正在跑的 Chrome（需 144 以上），沿用登入狀態。
- **不問用哪個瀏覽器**：不問「用哪個瀏覽器／另開還是附掛」，直接接。
- **不另開瀏覽器**：不啟動新的 Chrome、不叫使用者用 `--remote-debugging-port` 重開 Chrome。
- 接不上就停下來告訴使用者怎麼打開（見步驟 1），不要找替代方案自己開一個。
- **不替使用者登入、不輸入密碼、不切換／登出／新增 Google 帳號。**
- **只操作自己開的分頁**：不動使用者原本開著的分頁（`chrome_*` 本來就只碰自己開的）。

## 0. 判斷任務類型

| 類型 | 例子 | 用哪一組、要跑的步驟 |
|---|---|---|
| **開發驗證** | 看 dev 頁畫面、截圖、讀 console、操作 localhost 頁面 | chrome-devtools：1 → 2 → 4 → 5 → 6 |
| **代辦** | 使用者明說要用自己的 Chrome：查訂單／物流、讀寫 Gmail、Drive、Sheets 等（一般的「幫我查」先用內建瀏覽器，不在這裡） | `chrome_*`：0a → 1 →（動到 Google 服務才跑 3）→ 5 → 6 |

分不清時當作代辦處理（多一道同意比少一道安全）。

### 0a. 代辦類：詢問同意（每次對話一次）

**使用者按了工坊工具列的「我的 Chrome」按鈕（訊息裡會寫明）＝已經同意**：跳過這一節，直接從步驟 1 開始，這次對話也不再問。

1. 第一件事用 AskUserQuestion 問：「要用 Chrome（你本人登入的瀏覽器）操作嗎？」並說明要做什麼（例如「查訂單物流」）。選項：「同意，用 Chrome（推薦）」／「不要，改用網路搜尋」。
2. 權限設定已經放行 `chrome_*` 或 chrome-devtools 也**不能跳過**：放行只是免去逐個動作確認，不代表這次對話同意動瀏覽器。
3. 選「不要」：停止這個 skill，不呼叫任何 Chrome 工具，改用網路搜尋等其他方式完成。
4. 同意後，這次對話不再重問。

開發驗證不問這題，直接往下。

## 1. 接上

### 代辦（chrome_*）

呼叫 `chrome_list`：

- 回「已連上你的 Chrome」＝接上了。
- 回「Chrome 可以連線」：直接進下一步，第一次 `chrome_open` 時 Chrome 會跳出「允許遠端除錯連線」的提示，請使用者切到 Chrome 按「允許」（工具會等 60 秒）。回「等了 60 秒沒有按允許」就請他按完再重試一次。
- 回連不上、沒開遠端除錯：請使用者按工坊工具列的 **Chrome 按鈕**，會在他的 Chrome 開啟設定頁，把「Allow remote debugging」打開（Chrome 要 144 以上），再回來重試。

  **不要自己啟動瀏覽器。**

### 開發驗證（chrome-devtools）

用 ToolSearch 載入要用的 chrome-devtools 工具後呼叫 `list_pages`。

- 列出使用者的分頁＝接上了。
- 等很久才逾時：多半是 Chrome 跳出「允許偵錯連線」在等使用者按。先請使用者切到 Chrome 按「允許」，再試一次。
- 連線失敗（Chrome 沒開、或沒開遠端除錯）：請使用者
  1. 確認 Chrome 開著（版本 144 以上）。
  2. 在 Chrome 網址列開 `chrome://inspect/#remote-debugging`，開啟遠端除錯。
  3. 打 `/mcp` 重新連線。

  **不要自己啟動瀏覽器。**
- 只列出一個 `about:blank`：很可能接到的不是使用者的 Chrome，停下來告訴使用者。

## 2. 開發驗證：偵測 dev server（唯讀）

先讀專案設定（`vite.config.*` 的 `server.port`、`package.json` 的 dev script），再探測（Mac、Windows 都能跑）：

```bash
node -e "for (const p of [5173,5174,3000,8080]) fetch('http://localhost:'+p+'/',{signal:AbortSignal.timeout(3000)}).then(r=>console.log(p,'OK',r.status),()=>console.log(p,'DOWN'))"
```

有回應就抓 `<title>` 確認是哪個 app。`list_pages` 裡若已經有使用者開著的同一個 dev 頁面，也記下來。

都沒回應時依專案規則處理；專案沒規則就告訴使用者要起哪個再繼續。

確認路由模式：**HashRouter** 網址是 `http://host/#/path`，BrowserRouter 是 `http://host/path`。搞錯會拿到空白頁。

## 3. 代辦類：鎖定 Google 帳號（要動 Google 服務才跑）

### 背景：一個 Chrome，多個帳號

使用者可能同時開多個 Google 帳號，各自用不同的 Chrome 設定檔／視窗。因此：

- 每個設定檔都有自己的 `authuser=0`，**看網址判斷不出是哪個帳號**。
- `accounts.google.com/SignOutOptions` 只列出**開那一頁的設定檔**裡的帳號，不是全部。
- **判斷一個分頁是哪個帳號，唯一可靠的方法是讀右上角頭像**：`chrome_read`（mode 用 `elements`）清單裡會有 `button Google 帳戶： <名稱> (<email>)`。

Google 頁面的元素很多，`chrome_read` 一律用 `mode: "elements"` 並加 `selector` 縮小到頭像所在的區塊，不要把整頁回傳到對話裡。

### 偵測

1. 用 `chrome_open` 開 `https://accounts.google.com/SignOutOptions`，`chrome_read` 讀出帳號清單。
2. 再開一個要用的 Google 服務首頁，讀右上角帳號，確認這個分頁實際是哪個帳號。
3. 合併成一份帳號清單，標明每個 email 在哪裡看到。
4. 一個帳號都沒有就停下來，請使用者自己在 Chrome 登入。

### 選定

1. 用 AskUserQuestion 把每個 email 列成選項，說明寫出在哪裡看到它；只有一個帳號也要問。工作相關的任務把公司網域的帳號排第一並標（推薦）；私人代辦推薦最常出現的那個，並註明理由較簡潔。
2. 選好後回報：「這次對話只用 `<email>` 操作 Google」。這個 email **只記在這次對話裡**，不寫進任何檔案；下次對話重新偵測、重新選。

### 守住（整個對話都適用）

- **只在鎖定帳號的分頁裡操作**：在任何 Google 服務點擊、填表、送出、讀資料之前，先讀右上角帳號，跟選定的 email 不一樣就停下來。
- **開新頁要先驗證**：開了 Google 頁面後立刻讀右上角帳號；不是鎖定帳號就停下來，請使用者在正確的視窗處理。
- **第三方「以 Google 登入」**：跳出帳號選擇畫面時只能點選定的 email；清單裡沒有它就停下來。
- 送出郵件、付款、刪除這類不能復原的動作，先跟使用者確認再做。

## 4. 接上後確認真的通了（開發驗證）

取得頁面 title 或任一 DOM 內容，確認不是空白頁、404、錯誤頁。

## 5. 分頁使用規則（兩類都適用）

### 代辦（chrome_*）

- 整個任務只用**一個**分頁：第一次 `chrome_open` 會在使用者原本的 Chrome 視窗開一個背景分頁（不切過去、不搶使用者焦點），之後換網址一律 `chrome_open` 不帶 `new`，重複用它。
- 任務結束用 `chrome_close_tab` 關掉自己開的分頁，除非使用者要留著。
- 不要動使用者原本的分頁（工具也碰不到）。使用者說「可以操作我原本打開的分頁」也改不了這個限制，不要答應做得到。
- **點到會另開新分頁的連結（target=_blank，104 的職缺連結就是）**：`chrome_read` 的元素清單會在這類連結（另開新分頁或跳到別的網域）後面列出 `→ 網址`，要去那裡可以直接用 `chrome_open` 開，不必點。真的點到了，`chrome_click` 會把另開的新分頁納入自己的分頁，回覆裡列出分頁編號與網址（目前的分頁不變）：要讀就帶 `tab` 編號，用完用 `chrome_close_tab` 關掉。

### 開發驗證（chrome-devtools）

- 整個任務只用**一個**測試分頁：`new_page` 帶 `background: true`（不搶使用者焦點），之後換網址一律 `navigate_page` 重複用它；被關掉才重開。
- 操作一律帶該分頁的 `pageId`，**不要 `select_page` 搶焦點、不要動使用者其他分頁**。
- **不要 `resize_page`**：那是使用者的真實視窗。RWD 用 `emulate`，或先問使用者。
- 會寫入 localStorage／cookie 的測試：分頁開在 `isolatedContext`，或測前讀出原值、測完寫回。
- 任務結束關掉自己開的測試分頁，除非使用者要留著。

## 6. 交棒時明確回報

- 開發驗證：base URL 與路由模式（含 hash 前綴）、測試分頁的 `pageId`
- 代辦：鎖定的 Google 帳號（有跑步驟 3 時）、分頁編號
- 有沒有留下需要善後的副作用（改過的 storage、開著的分頁）

chrome-devtools 的工具速查與常見坑見 [references/chrome-devtools-mcp.md](references/chrome-devtools-mcp.md)。
