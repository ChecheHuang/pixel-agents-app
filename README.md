# 工坊

[English](README.en.md) | **繁體中文**

把 Claude Code agent 變成像素辦公室裡的小人的桌面 App（Tauri 2 + Rust）。
點一下小人就進入它的終端機；另外有 Git 與檔案檢視、agent 能透過 MCP 操作的內建瀏覽器、普通終端機、外觀主題等。

![四個 agent 同時工作，其中一個發問，點一下就進去回答，它接著繼續做](docs/media/demo-office.zh.gif)

**▶ 總覽影片（不到兩分鐘）**

https://github.com/user-attachments/assets/38d6b40a-35b4-4ef4-aa83-b6d488e61ebc

以開源的 [pixel-agents](https://github.com/pixel-agents-hq/pixel-agents)（MIT）為基礎：畫面在 `frontend/`，server 改用 Rust 重寫（`crates/server`），執行時不需要 Node.js。

支援 macOS（Apple Silicon，M1 以後）與 Windows 10／11（64 位元）。

macOS 版目前沒有這些功能（對應的按鈕與 agent 工具在 macOS 上不會出現）：電腦操作（`desktop_*`：桌面截圖、滑鼠鍵盤、OCR）、內建瀏覽器的錄影、內建瀏覽器的進階操控（console 與網路紀錄、滑鼠移入、按鍵、拖曳、對話框、上傳檔案、裝置模擬）、把別的終端機裡的 Claude 視窗叫到前面、天氣的自動定位（要自己選城市）。

## 安裝

打開 Claude Code（Claude Desktop 的 Code 分頁，或終端機的 `claude`），貼上這句話，它會自己下載最新版並帶你裝好：

```
請讀 https://raw.githubusercontent.com/ChecheHuang/pixel-agents-app/main/INSTALL.html ，照裡面「給 Claude 的指示」幫我安裝工坊
```

也可以自己到 [Releases](https://github.com/ChecheHuang/pixel-agents-app/releases) 下載；詳細步驟見 [`INSTALL.html`](INSTALL.html)。

## 重點功能

### 所有 agent 都在一間像素辦公室

辦公室裡每個小人是一個 Claude agent，點小人或頭像卡片就進入它的終端機。卡片顯示名字與狀態，agent 做完了、在問問題或等權限時，旁邊會跳出對話框提醒你。

辦公室是活的：小人會舉手（等你回答）、抱頭（出事了）、碎念、伸懶腰、湊在一起裝忙或偷看同事，節日會佈置，下班可以關燈；每一項都能開關，設定裡按「▶ 看一下」先看效果。看終端機或檔案時，角色卡的小人照樣有表情，右上角的「⧉ 子母畫面」可以把它開成永遠在最上層的小視窗（Mac 上也是獨立視窗；開不出來時退回工坊角落的小框）；agent 做完會在裡面掛著大勾和綠色名牌，等你回來點開。

### 小人可以換成你喜歡的樣子

角色名單裡自己捏、請 Claude 畫，或把本機圖片轉成像素小人（圖片轉換不花 token）。開 agent 時在「＋」選單挑誰出場，隨時右鍵「換造型」，也能讓某個資料夾固定用同一個角色、全員隨機換裝、把角色匯出給別人。

![按一下叫小人應援、喝咖啡、集合，等你的小人舉手，右鍵換成喜歡的造型](docs/media/demo-characters.zh.gif)

### agent 之間互相交接、互相問

一個做完，按「🤝 交給…」把成果和你的一句話送給下一個。它們也能自己去問別的 agent，送出前會先讓你確認。

![後端的 Claude 做完，成果交給前端的 Claude；它們也會自己互相問](docs/media/demo-team.zh.gif)

### 各改各的分支，不會互相蓋掉

同一個專案開好幾個 agent，每個在自己的分支（git worktree）上改，做完按一下合併。有衝突會還原並列出檔案，不會自動亂解。

![兩個 Claude 改同一個檔案，各在自己的分支，最後合併回主分支](docs/media/demo-worktree.zh.gif)

### agent 能操作的瀏覽器

分頁依 agent 分組、帶著你的登入狀態，可以放獨立視窗或右欄。agent 透過 MCP 在背景操作，不打斷你；你也能框一塊畫面或點一個元素，連同說明送給 agent。需要你自己 Chrome 裡的登入或擴充功能時，按 🔍 選「用我的 Chrome」。

![Claude 在內建瀏覽器裡自己測登入表單](docs/media/demo-browser.zh.gif)

### 離開座位，用手機接手

同一個 Wi-Fi 下掃 QR code，手機就看得到所有 agent；點進去就能對話；有人在問問題或等權限時，選項就在畫面最下面。

![在手機上按同意，電腦上的 agent 繼續做](docs/media/demo-phone.zh.gif)

### 把 Claude 做的頁面變成網址

分享給別人，對方打開就能看、直接留言；留言送回來，按一下交給 Claude 修改。關掉分享，網址就失效。

![分享頁面，對方留言，Claude 照著改](docs/media/demo-share.zh.gif)

### 更多示範

<details>
<summary><b>檔案與 Git，像 VS Code</b></summary>

用「檔案」「Git」兩顆按鈕開關面板（再點一次收起）：唯讀檔案樹、語法上色、Markdown／HTML／圖片／Word／Excel 預覽；變更清單、並排 diff、提交、分支圖。「🛡 資安檢查」請 Claude 檢查這次的改動。

![一個資料夾兩個 repo：看 diff、提交，並各自打開 Git Graph](docs/media/demo-git.zh.gif)

</details>

<details>
<summary><b>用 HTML 回答，在頁面上圈起來留言</b></summary>

Claude 產生的互動頁面開在終端機旁邊。在頁面上選一塊區域、一列表格或一段文字，加上打字或語音的備註，直接送回給 agent。

![在 Claude 做的頁面上對表格留言，頁面跟著更新](docs/media/demo-html.zh.gif)

</details>

<details>
<summary><b>操作電腦上的其他程式</b></summary>

沒有網頁、沒有 API 的舊程式也能請 Claude 操作。每一步都先倒數，隨時可以按「拒絕」。

![Claude 幫忙在訂單程式裡填單並儲存](docs/media/demo-desktop.zh.gif)

</details>

<details>
<summary><b>手機當鏡頭，Claude 看得到</b></summary>

把手機對著草圖、裝置或螢幕，Claude 就能看著做事（影片裡的鏡頭畫面是示意）。

![照著紙上的草圖做成網頁](docs/media/demo-camera.zh.gif)

</details>

<details>
<summary><b>圖片直接跳出來對照</b></summary>

截圖、產出的圖直接在工坊中間打開，前後對照、放大細看，不用去翻檔案。Claude 一做出圖，右上角就跳一張縮圖（不擋終端機），點了放大；一批圖底下有一排縮圖可以直接點，Esc 隨時關掉。

![Claude 改完外觀，直接顯示前後兩張截圖](docs/media/demo-images.zh.gif)

</details>

## 完整功能

**終端機與 agent**
- 辦公室裡每個小人對應一個 agent，單擊小人或頭像卡片就進入它的終端機；卡片下方直接顯示名字。
- 開 agent 時用資料夾名稱自動取名，重複就加編號（`終端機 2`）。
- 「＋」選單的「⌨ 終端機」開普通終端機（Windows 是 Git Bash，沒有才用 PowerShell），不跑 Claude，可以打 git、npm。
- 終端機背景可以換成內建的風景照或自己的圖片，並加天氣動畫（雨、雪、櫻花、螢火蟲…）。

  <img src="docs/media/terminal-background.jpg" alt="終端機疊在富士山背景上，有櫻花瓣飄落的天氣特效" width="560">

  <img src="docs/media/appearance.png" alt="外觀選單：配色主題與風景背景" width="240">

**檔案與 Git（像 VS Code）**
- 終端機上方工具列有「📁 檔案」「⎇ Git」兩顆切換鈕，亮著的那顆再點一次就收起、回到只看 Claude。
- 檔案／Git 模式：左邊全高側欄（頁籤「檔案｜頁面｜技能｜變更」；「變更」裡每個 git repo 各一段，各有自己的提交框與 Git Graph），右上是檢視，終端機縮到右下照常使用；兩條分隔線都能拖曳，大小會記住。
- 檔案：唯讀檔案樹（git 忽略的項目變灰、顯示變更狀態）、語法上色、Markdown 與 HTML 預設顯示成排好版的樣子並即時更新、圖片預覽、依檔名搜尋；Word（.docx）與 Excel（.xlsx）直接預覽（Excel 每張表前 1000 列 × 50 欄、公式只顯示結果）；檔案樹會自己更新、右鍵可刪除（移到資源回收筒）。
- Git：變更清單（暫存／取消暫存／捨棄／復原捨棄）、並排 diff（折疊沒改的行；點行號逐行留言，攢好一次貼給 Claude；選取的內容 Claude 也看得到）、提交（可請 Claude 產生提交訊息）、分支圖與 commit 詳細。
- 資安檢查：「變更」每個 repo 的「🛡 資安檢查」（指令面板也有）請正在看的 Claude 檢查這次的改動、找 XSS，或做整個專案健檢（可能一兩個小時，會先確認）。只檢查不改檔案，報告寫在那個 repo 的 `.security-reports/`，git 會忽略它，不會被 commit。
- 檔案樹、變更清單、圖譜的檔案都能用滑鼠拉到終端機上放開，貼上路徑（Claude agent 貼 `@相對路徑`，普通終端機貼相對路徑，按住 Alt 放開改貼絕對路徑）。
- 檔案／Git 模式下按 <kbd>Ctrl</kbd>+<kbd>`</kbd> 隱藏或顯示終端機。

<details>
<summary><b>其他（39 項，點開看）</b></summary>

- 內建瀏覽器：agent 能透過 MCP 操作它；網址列的「✂ 框選」「▢ 元素」可以框出一塊畫面或點一個 DOM 元素（選擇器、文字、屬性、HTML 片段），連同你的話從網頁下方的對話列送給選定的 Claude agent；⛶ 可以放大佔滿中間。
- 內建瀏覽器像 Chrome 有分頁（「＋」開新分頁、各自「✕」關閉；網頁的新視窗也開成分頁）。agent 預設在背景操作、不打斷你；省 token：元素編號穩定、操作完只回「變化」，另有 `browser_find`／`browser_extract`／`browser_wait`／`browser_do`（批次）。
- 頭像卡片右上角徽章（📄 有頁面沒在看、🌐 瀏覽器使用中）。
- 內建 BMAD 7.2.1 的角色技能（MIT，授權全文在 `plugin/bmad/LICENSE-BMAD.txt`），啟動時裝到使用者層級，每個專案都能用。
- 在 Claude session 的終端機右下角按「🎭」，直接在目前的對話叫 BMAD 角色出來討論，或開圓桌討論；瀏覽器對話列沒有選 Claude 時，送出會新開一個 session 並把瀏覽器變成它專屬的。
- Claude Desktop 連線：設定面板顯示連線狀態；Desktop 要對 agent 送字或開新 agent 時，工坊會先跳確認視窗。
- Windows 上剪貼簿只有圖片時，Ctrl+V 直接貼成 Claude 的圖片附件；自己畫的輸入框旁邊都有「🎤」語音輸入。
- 省資源：閒置的瀏覽器分頁自動暫停、視窗看不到時停止輪詢、設定面板有「省電模式」。
- 「💬 新對話」：不用選資料夾直接跟 Claude 聊；右鍵列出以前的對話，可以「搬到專案」在專案裡接著聊。
- 檔案／Git 模式下的終端機面板：像 VS Code 一樣多開 shell 分頁、左右分割；純 Claude 模式也能開。面板可透出背景。
- 公開網址（Cloudflare 快速通道，免帳號）：頁面面板「🔗 分享」把 HTML 頁面給別人看、對方可以留言並把頁面上的作答一起送回；也能轉送本機連接埠。
- 辦公室裡點一下人物選取、點地板或方向鍵讓他走動（按住方向鍵連續走），再點一下或按 Enter 進終端機；外部 agent 標示「🔒 外部」。
- Git 面板：↓ Pull、↑ Push，Graph 右鍵 checkout 分支、遠端分支或 commit。
- 內建瀏覽器可以下載檔案（存到「下載」資料夾，Claude 會拿到檔案路徑）。
- 內建瀏覽器錄影（Windows）：網址列旁「⏺」或 F9，倒數 3、2、1 後開始錄，再按一次停止，存成 MP4 到「下載」；Claude 也能自己錄，點擊處會畫紅圈。
- 外部 agent 頭像右鍵：從辦公室拿掉，或一鍵清掉 Claude 已經關掉的殘留。
- HTML 頁面風格：設定面板「上傳 HTML 模板…」選一個 HTML 檔，目前顯示的 Claude 會照它的配色、字型做成專屬主題並設成預設。
- 拖資料夾進視窗（終端機以外的地方）：自動加進「+」的資料夾清單並在那裡啟動一個 Claude；拖到終端機上則照舊貼上路徑。
- 頭像卡片旁的 RPG 對話框：agent 做完了（點進去看過就消失）、在問問題或等權限（回答或關掉就消失）時提示你，點對話框直接切過去。
- 終端機右下角「❓」：請 Claude 用內建的 ask-me skill 把不確定的地方拿出來問你（可以先寫要討論什麼）；終端機裡按右鍵直接貼上剪貼簿的文字。
- 語音輸入：終端機右下角「🎤」按一下開始／停止，或按住快捷鍵說話、放開結束（預設右 Alt，設定面板可改成其他右側修飾鍵或 F 鍵），說的話（zh-TW）貼進目前終端機的輸入框，不自動送出。
- 「🎨 外觀」：14 套配色主題（含淡色）與背景；頂端列可整條收起。
- 右鍵刪除「最近」清單裡的對話、系統通知、整頁縮放、介面繁體中文化。
- **用 HTML 回答**：內建 [answer-me-with-html](https://github.com/QingYunA/answer-me-with-html)（MIT，釘在 v0.6.4）。Claude 產生的互動頁面自動在終端機右邊開成分頁（左右並排，每個 agent 各自一排分頁，路徑也可以直接點）；頁面在隔離的沙箱裡執行，其「下載」「複製成圖片」「列印」由外層代為處理。跟 Claude 說話不走 skill 的「複製回覆」：頁面上框選一塊畫面（截圖）、點一個面板／節點／表格列、或反白文字，選到的東西連同打字或語音的內容，由面板底下的對話列直接送進 agent 的終端機。
- 設定面板可把 MCP server 安裝到 Claude Desktop，讓 Claude Desktop 也能查看各 agent 的狀態、讀終端機內容。
- **指令面板**（<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>，Mac 是 <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>）：所有功能入口集中在一個可以搜尋的清單（打「錄影」「分享」「交接」、agent 名字、資料夾名稱），現在不能用的也會列出來並說明要先做什麼；裡面有「快捷鍵一覽」。

  <img src="docs/media/command-palette.png" alt="指令面板：所有功能集中在一個可搜尋的清單" width="480">

- 設定面板最上面可以搜尋設定；工具列按鈕可以拖曳排序、個別隱藏；整份設定可以匯出／匯入。
- 終端機上方「📂 開資料夾」用檔案總管打開這個 agent 的資料夾；資料夾右鍵可以不開 agent 就瀏覽檔案，「＋」也能直接選電腦裡任何資料夾。
- Git 面板可以解合併衝突；Git Graph 上方能篩分支、搜尋 commit、Fetch、換 repo。
- 「以前的對話」與頁面清單都能搜尋、釘選、批次清理；終端機工具列可以壓縮對話（/compact）。
- LINE 遙控與手機推播（ntfy／LINE）：不在電腦前也收得到通知、回得了話。
- 重開工坊可以勾選接回上次的對話；有新版會提示並一鍵更新；出問題時可「複製診斷資訊」。
- 省額度模式：新開的 agent 用 Sonnet 與中等 effort。
- agent 被方案的用量上限擋下來時，小人和卡片會標「等額度重置 15:45」，不會跟做完了搞混；重置後 Claude Code 會自己接續。
- 收件匣（右上角「☰」）多了「全部 agent」分頁：每個 agent 的狀態、維持多久、context 用量、最後一則回覆，點一下切過去。
- **開在獨立分支（git worktree）**：按左邊的「＋」，資料夾右邊有「獨立分支」（資料夾面板右鍵、指令面板也有），新 agent 在 `<repo>/.claude/worktrees/<名字>`、分支 `agent/<名字>` 上改，不會跟其他 agent 互相蓋掉。做完在頭像卡片右鍵「合併回原分支」（有衝突就還原並列出衝突檔案，不自動解）或「丟棄這個分支」。專案根目錄放一個 `.worktreeinclude`（寫法跟 `.gitignore` 一樣），列在裡面、被 git 忽略的檔案（例如 `.env`）會一起複製到新分支的資料夾；也可以填一行準備指令（例如 `npm ci`），開 Claude 之前先跑完，只記在這台電腦。

  <img src="docs/media/worktree.png" alt="指令面板中「在資料夾開 Claude（獨立分支 worktree）」" width="480">

- **手機連線（同一個 Wi‑Fi）**：設定或指令面板打開後掃 QR Code，手機上先看到 agent 清單（在等你的排最前面），點進去就是對話：打字按 Enter 或 ➤ 直接送出；按 🎤 說話，說完自動送出（要切到 https，第一次要接受憑證警告；按 ✕ 取消）；📎 附圖片或影片（單檔 200 MB 內，存在電腦上一天後自動清掉，路徑接在訊息後面交給 agent）。它在問問題或等核准時，選項直接出現在最下面。工具步驟收成一行，點開看細節。右上「⋯」可以切到即時終端機（有 Esc、Enter、方向鍵、Tab、⇧Tab、Ctrl+C）、請它問你不確定的地方、關掉 agent；「＋ 開新」在「+」清單的資料夾開新 agent。有 agent 開始等你時手機震動、嗶一聲（頁面開著時）。第一支掃描的手機會被綁定，別台裝置拿到同一個 QR Code 也連不上，換手機就關掉再打開。預設關、每次打開換新的連線碼、只接受區網連線；區網走 http 不加密，只在信任的 Wi‑Fi 開。
- **手機即時取景**：手機連線頁按右上角 📷 →「開啟取景」（切到 https，第一次要接受憑證警告、允許相機；Android 與 iPhone 都可以，取景中能切換前後鏡頭，也能按「📸 截圖」加備註後直接傳給某個 agent），電腦主視窗右下角的小窗（可拖曳）即時顯示手機相機；Claude 用 `phone_camera_snapshot` 向工坊要畫面。畫面用 WebRTC 在區網內直連，沒有經過任何第三方；手機沒開「取景中」時 Claude 拿不到畫面。取景中工坊會留著最近 30 秒（只在記憶體，停止就丟掉），Claude 用 `phone_camera_clip` 把剛剛或接下來幾秒排成一張標好秒數的連拍拼圖，按下去的反應、一閃而過的畫面也看得到；你也能在手機上按「⏺ 錄一段」，把拼圖直接傳給某個 agent。
- **電腦操作（右上角 🖥 總開關）**：agent 可以用 `desktop_*` 工具列出視窗、截圖、讀螢幕上的文字、點擊與打字。除了截圖，每個動作都會先在右上角跳出倒數提醒，倒數內可以按「拒絕」；總開關關掉就全部被擋下。

  <img src="docs/media/computer-use.png" alt="電腦操作面板：總開關、倒數說明與交辦輸入框" width="320">

</details>

## 運作方式

App 啟動後在自己的程序裡跑 pixel-agents 的 server（Rust 改寫，在 `crates/server`；執行時不需要 Node.js），主視窗載入它的網頁（從 `frontend/` 建出來）；額外功能用 **初始化腳本（init script）** 疊在那個頁面上。

```
src/main.rs            視窗、選單、指令註冊、初始化腳本的載入順序
src/*.js               疊在頁面上的功能（每個檔案一個主題，開頭註解說明做法）
src/git/, src/files/   Git 與檔案的 Rust 後端（status、diff、graph、監看、語法上色、Markdown）
src/pages.rs           Claude 產生的 HTML 頁面（列出、讀取、另存新檔）
src/page-view.js, page-links.js  終端機右邊的「頁面」分頁面板、終端機裡的頁面路徑連結與掃描
src/browser.rs         內建瀏覽器（在主視窗裡疊一個子 webview）
src/bin/claude-shim.rs 轉接程式：讓「+」能啟動 shell 或 Claude（見檔頭說明）
src/bin/pixel-agents-mcp/  給 Claude Desktop／agent 用的 MCP server
plugin/                每個 agent 啟動時帶上的 Claude Code plugin（hooks 與 skills）
capabilities/, permissions/  頁面能呼叫哪些 Tauri 指令（新增指令要同步 build.rs 與這裡）
```

幾個設計取向：

- 重的運算放 Rust（git 解析、diff 並排與折疊、圖譜 lane 配置、語法上色），前端只負責顯示。
- 前端以純函式（calculation）為主，副作用集中在最外層。
- Git 只做唯讀查詢與固定的幾個寫入動作；呼叫 git 時用 `GIT_OPTIONAL_LOCKS=0`，不干擾使用者自己的 git。
- 路徑一律在 Rust 端驗證（不允許跳出工作資料夾）。

## 開發

需求：Rust（stable）、Node.js 20+（只用來建 `frontend/` 的前端：`npm ci && npm run build`，開發版直接讀 `frontend/dist`）。hook 程式要先編一次：`cargo build -p pixel-agents-server --bin pixel-agents-hook`。打包發布版另需 Python 3（`scripts/build-server-bundle.py`）。

```bash
cargo build            # 編譯
cargo test             # 單元測試與真實 repo 的 git 測試（約 75 個）
cargo run              # 開發版（Windows 建議先關掉舊的 pixel-agents-app.exe，否則連結會失敗）
```

用遠端除錯埠檢查畫面（Windows，WebView2）：

```powershell
$env:PIXEL_AGENTS_CDP_PORT = '9223'   # 只有開發版認
.\target\debug\pixel-agents-app.exe
# 之後用 CDP 連 http://127.0.0.1:9223/json 的 page，即可執行 JS、截圖、送滑鼠與鍵盤事件
```

`examples/git_cli.rs` 是把 Git／檔案後端包成命令列的測試工具，供瀏覽器端的互動測試使用。

## 打包

- **Windows**：`bash scripts/build-windows.sh`，產出安裝版（NSIS）與免安裝版（單一 exe，輔助程式內嵌）到 `dist-windows/`。
- **macOS**：GitHub Actions（`.github/workflows/build-macos.yml`）在 macOS runner 上產出 dmg（ad-hoc 簽章，沒有 Apple 開發者憑證）。

版本號在 `tauri.conf.json` 與 `Cargo.toml`。

## 授權與注意事項

- answer-me-with-html 為 MIT 授權（plugin/skills/answer-me-with-html/LICENSE，字型 Bangers 為 OFL）。
- humanizer 為 MIT 授權（https://github.com/blader/humanizer，plugin/skills/humanizer/LICENSE）。
- deslop 為 Apache-2.0 授權（https://github.com/getsentry/skills，plugin/skills/deslop/LICENSE），原檔未修改。
- security-audit 為 MIT 授權（https://github.com/cloudflare/security-audit-skill，plugin/skills/security-audit/LICENSE），釘在 commit `ff8913c`。只帶 diff review 與 unit review 會用到的檔案；`SKILL.md` 加了 `disable-model-invocation: true` 與一段「少了哪些」的說明。
- xss-audit 為 MIT 授權（https://github.com/songjianyang/xss-audit，plugin/skills/xss-audit/LICENSE），釘在 commit `1cd6fc2`；`SKILL.md` 只加了 `disable-model-invocation: true`。
- 頁面框選截圖使用 html-to-image（MIT，https://github.com/bubkoo/html-to-image），放在 src/vendor/（授權全文見 src/vendor/html-to-image.LICENSE）。
- BMAD 角色技能為 MIT 授權（plugin/bmad/LICENSE-BMAD.txt）。
- `frontend/` 的辦公室畫面源自 pixel-agents（https://github.com/pixel-agents-hq/pixel-agents，MIT；見 `frontend/LICENSE` 與 `frontend/README.md`）。
- 風景背景照片來自 Unsplash（[授權](https://unsplash.com/license)，免費使用、不需標示作者）。
- 本專案程式碼為 MIT 授權（見 [LICENSE](LICENSE)）；上面列的第三方元件依各自的授權。
