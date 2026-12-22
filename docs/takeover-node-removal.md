# 拿掉 Node：刪除清單

2026-12-22 寫。Rust 後端（`crates/server`）在隔離的開發版裡用真的 Claude 驗證通過之後，照這份刪。
決定是「Node 不留後路」（`docs/takeover-plan.md`），所以驗證通過就整批刪，包括暫時的切換開關；不要留著當備援。

驗證期間的狀態：`PIXEL_AGENTS_BACKEND=rust` 才走內建 server（`src/backend.rs`），沒設照舊跑 Node。

**2026-12-22 已照這份清單在分支上刪完**（進度見 `docs/takeover-plan.md` 第二階段第 5 步）。跟清單不同的地方：
- `read_token()` 留著：當客戶端時（多開、quick-swap）要讀開 server 的那個工坊寫的 token。`office_url()` 刪了。
- `backend.rs` 沒改名成 `server.rs`。
- 第 3 節「終端機的環境變數」維持改工坊自己的環境（`prepare_env_for_server`），還沒改成 `ServerOptions` 的參數。
- 第 4 節照建議做：`backend::probe_port` 用 `/api/health` 的內容分辨「工坊的 server」與「別的程式」；
  解開內嵌套件不再順手清舊版本（舊版工坊可能還開著 server、正從舊資料夾送網頁），改成自己開了 server 之後才清（`backend::remove_leftovers`，連以前 Node 版的 `server`、`server-installing`、`runtime` 資料夾一起）。
- 第 2 節的 plugin hook：執行檔放在 `<app_dir>/plugin/bin/`，理由寫在 `src/plugin_hook.rs` 開頭。

## 1. 刪掉的東西

### `src/main.rs`

| 符號 | 是什麼 | 備註 |
| --- | --- | --- |
| `mod gateway;`、`mod runtime;` | 見下面兩個檔案 | `mod bundled_archive;` 要留（內建 server 的套件也用它解壓縮） |
| `NODE_PORT_OFFSET`、`node_port()` | Node 實際聽的內部埠（3100＋10000） | |
| `STARTUP_TIMEOUT`、`PROBE_INTERVAL` | `wait_until_ready` 的輪詢 | `PROBE_TIMEOUT` 留著（`is_server_up` 用） |
| `OWNED_SERVER`、`struct OwnedServer` | Node 子程序與它的 Job | |
| `platform::node_tool_command`、`platform::bundled_node_command`、`platform::on_spawned` | 開 node／npx／npm 的指令 | Windows 的 `prepend_path` 若沒人用了一起刪 |
| unix 的 `LoginShellCommand`、`login_shell_command`、`shell_quote` | 經 login shell 開 node | 見第 3 節「Mac 的 PATH」，刪之前先決定內建 server 怎麼拿到使用者的 PATH |
| unix 的 `ProcessTreeGuard` 的 `pgid` 與 `Drop` | 結束時對 node 的程序群組送 SIGTERM | 內建 server 沒有 node 子程序，unix 的 guard 變成空殼；Windows 的 Job 留著（關閉逾時時收掉終端機子程序） |
| `is_node_up()` | 探 Node 的內部埠 | |
| `read_token()`、`office_url()` | 從 `~/.pixel-agents/standalone-token` 讀 token 組網址 | 內建 server 直接給 token（`backend::start` 的回傳值），改用 `office_url_for` |
| `PIXEL_AGENTS_VERSION`、`PIXEL_AGENTS_PACKAGE`、`pixel_agents_package()` | npm 套件版本與 Release 網址 | `.cargo/config.toml` 的 `PIXEL_AGENTS_VERSION` 改成前端自己的版本，並刪掉 `tests::embedded_server_reports_the_same_pixel_agents_version` |
| `SERVER_DIR`、`SERVER_STAGING_DIR`、`installed_server_cli()`、`local_fork_cli()`、`install_server_in_background()` | 背景 `npm install` 到 `%LOCALAPPDATA%\pixel-agents-app\server`、開發版跑子模組的 `cli.js` | 使用者電腦上的 `server`、`server-installing` 資料夾可以在啟動時順手刪一次 |
| `bundled_runtime()` | 解開內附的 Node | 使用者電腦上的 `runtime\` 資料夾同上 |
| `spawn_server()`、`wait_until_ready()`、`start_and_open()` | Node 的啟動與等待 | `open_with_embedded_server` 改名成啟動主流程 |
| `owns_server()`、`stop_owned_server()` | Node 的擁有者判斷與收尾 | `RunEvent` 裡改成只看 `backend::is_running`、只呼叫 `backend::shutdown` |
| `main()` 裡的 `match backend::selected()` 與 `if backend::selected() == Backend::Embedded` | 切換開關 | 一律走內建；`prepare_env_for_embedded_server()` 無條件呼叫（或換成 server 的明確參數，見第 3 節） |
| `tests::bundled_node_dir_comes_first_in_the_path_of_the_server` | Node 的 PATH 測試 | |

`INHERITED_TERMINAL_VARS`、`clear_stale_server_records`、`record_points_at_port`、`is_server_up` 留著（內建 server 也用）。

### `src/backend.rs`（暫時的切換）

- 刪：`BACKEND_ENV`、`EMBEDDED_VALUE`、`enum Backend`、`parse`、`selected`、`PortPlan::UseExisting` 與 `plan_port` 的 Node 分支、`PortCheck::backend`，以及對應的測試 `only_rust_selects_the_embedded_backend`。
- 留：檔案位置（`FileLayout`、`locate_files`、內嵌套件）、`start`、`is_running`、`shutdown`、`EmbeddedServer`。檔名可以改成 `server.rs`。
- `plan_port` 拒絕的訊息要改寫：拿掉 Node 之後「另一個工坊開著」就是唯一的情況，見第 4 節。

### 整個檔案

- `src/gateway.rs`：Rust server 自己聽對外的埠，不需要轉送。
- `src/runtime.rs`：內附 Node。解壓縮的部分已經搬到 `src/bundled_archive.rs`，不受影響。
- `scripts/build-runtime.py`：打包內附 Node 加 npm 套件。

### `build.rs`

- `RUNTIME_ZIP_ENV`、`configure_runtime_embedding()` 與 `main()` 裡的呼叫（`pa_runtime` cfg）。
- 留：`configure_server_bundle_embedding()`（`PA_SERVER_BUNDLE_ZIP`）、`configure_embedding()`（claude-shim、pixel-agents-mcp）。

### 建置與 CI

- `scripts/build-windows.sh`：第 2 步（`build-runtime.py`）與 `export PA_RUNTIME_ZIP`。前端改成直接建子模組（`pixel-agents/` 的 `npm ci && npm run package`，或之後只建 webview 的指令），不再靠 `build-runtime.py` 的 `npm pack` 順便建出 `pixel-agents/dist`；server-bundle 那一步從「沒有 dist 就略過」改成「沒有就失敗」。
- `.github/workflows/build-macos.yml`：刪「Build bundled runtime」那一步與 `PA_RUNTIME_ZIP`；改成 checkout 子模組（`submodules: true`）、建前端、`cargo build --release --target aarch64-apple-darwin -p pixel-agents-server --bin pixel-agents-hook`、`build-server-bundle.py`、設 `PA_SERVER_BUNDLE_ZIP`。（驗證期間沒接：Mac 版暫時沒有內建 server 的套件，設了 `PIXEL_AGENTS_BACKEND=rust` 會顯示找不到前端。）`actions/setup-node` 只剩建前端要用。
- `scripts/quick-swap.ps1`：現在不內嵌 server-bundle（也沒內嵌 Node runtime，靠使用者電腦上裝好的 `server\`）。拿掉 Node 後一定要補：先編 hook、跑 `build-server-bundle.py`、設 `PA_SERVER_BUNDLE_ZIP`，否則換上去的版本打不開。
- `CLAUDE.md`「fork 每次改動都要交付」那一段（`npm version` → `npm pack` → GitHub Release → 改 `PIXEL_AGENTS_VERSION`）整段作廢：前端直接從子模組建進工坊。「怎麼量這類改動」裡「先把 fork 的 .tgz 裝到那個 `LOCALAPPDATA\pixel-agents-app\server`」也刪。
- `scripts/measure-perf.ps1`、`scripts/perf-snapshot.ps1` 說明文字裡的「node server 子程序」改掉（不再有這個子程序）。
- `Cargo.toml`：`[package].description`（「把 npx pixel-agents 包成獨立視窗」）。

### 文件與注解

- `src/instances.rs`、`scripts/swap-desktop.ps1`、`src/main.rs` 的 `open_new_window` 說明裡的「pixel-agents server」「Node」字樣，照第 4 節的新行為改寫。
- `docs/takeover-plan.md` 第二階段第 5 步打勾。

## 2. 之後還需要 Node 的東西

拿掉內附的 Node 之後，下面這些要靠使用者自己裝的 Node。現在內附 Node 的資料夾會被放進 server 的 PATH（`platform::bundled_node_command`），所以工坊裡的 agent 一定找得到 `node`；拿掉後沒裝 Node 的使用者就找不到了。驗證期間（`PIXEL_AGENTS_BACKEND=rust`）已經是這個狀態：agent 用的是系統 PATH 上的 node。

| 誰 | 怎麼用 Node | 拿掉內附 Node 後 | 建議 |
| --- | --- | --- | --- |
| `plugin/skills/answer-me-with-html/scripts/am.mjs` | 技能說明叫 agent 跑 `node ".../am.mjs"` | 沒裝 Node 的使用者，這個技能會照 SKILL.md 的指示請使用者安裝 Node（不會壞掉，只是多一步） | 先接受；之後真的有人卡住再考慮改寫或內附單一 node |
| `plugin/hooks/hooks.json` 的 `zh-tw-context.js`、`trim-build-output.js` | Claude 每次送出提示／跑完工具時執行 `node "<plugin>/hooks/*.js"` | **沒裝 Node 的話每個事件都會報錯**（Claude 顯示 hook 失敗），中文化提示與輸出裁切失效 | 拿掉 Node 之前改成 Rust（可以併進 `pixel-agents-hook` 多一個子命令，或另一支小程式），這是唯一會直接壞的項目 |
| chrome-devtools MCP（`src/main.rs` 的 `PLUGIN_MCP_JSON`：`npx -y chrome-devtools-mcp@…`） | agent 的 MCP 由 npx 下載執行 | 沒裝 Node 時 agent 的 chrome-devtools 工具連不上；其他功能不受影響 | 維持現狀（它本來就是第三方的 Node 套件）；設定面板可以加一行提示 |
| `plugin/skills/connect-browser/SKILL.md` 的 `node -e` 探測 dev server | agent 照技能指示執行 | 沒 Node 時那一步失敗，agent 會改用別的方式 | 可以改成 `curl` |
| `pixel-agents/`（fork）建置 | `npm ci`、`vite build` | 只影響開發與打包的機器，不影響使用者 | 不用處理 |

## 3. 驗證期間的已知落差（刪 Node 時一起處理）

- **終端機的環境變數**：Rust server 開終端機時直接繼承工坊程序自己的環境（`crates/server/src/terminal/env.rs` 的 `inherited_env` 讀 `std::env::vars()`），沒有「另外給一組環境」的參數。所以內建模式在 `main()` 一開頭改自己的環境（`prepare_env_for_embedded_server`：PATH 前面加 claude-shim 的資料夾、拿掉 `NO_COLOR` 等、設 `TERM`／`COLORTERM`／`CLAUDE_CODE_AUTO_CONNECT_IDE`）。副作用是工坊自己開的其他程式也吃到這些值，例如 Git 面板「產生 commit 訊息」跑的 `claude` 會經過 claude-shim（多帶工坊的設定與 plugin）。比較乾淨的做法是在 `ServerOptions` 加一個「終端機額外環境」欄位、由 terminal 區塊套用，之後就不必改自己的環境。
- **Mac 的 PATH**：Node 路徑在 Mac 上經 login shell 啟動，所以從 Finder 開也拿得到使用者 shell 設定裡的 PATH（nvm、Homebrew 的 claude）。內建 server 直接用工坊程序的 PATH，從 Finder 開時找不到 claude。刪 login shell 那段之前，要讓內建 server 的終端機也經 login shell，或在啟動時向 login shell 問一次 PATH。
- **Mac 打包**：見上面 CI 那一項，Mac 版還沒有 server-bundle。

## 4. 多開與 quick-swap

現在（Node）怎麼運作：第一個工坊開 Node 子程序、自己用 `gateway.rs` 聽 3100 轉給它。第二個工坊（Ctrl+Shift+N、quick-swap 的新版）看到 3100 有人在聽，就**只當客戶端**連過去（`plan_port` 的 `UseExisting`）。開 server 的那個關視窗時若還有別的工坊開著，會留在背景（`RunEvent::ExitRequested` 裡的 `prevent_exit`），等別的都關了才結束，所以 server 從頭到尾都在第一個程序裡，沒有「交接」。

內建 server 的差別與目前的處理：

- server 的狀態（`RunningServer`、World、終端機）在開它的那個程序裡。第二個程序連 3100 一樣能用畫面、`/ws`、`/terminal`，但拿不到 server 的程序內介面（`pixel_agents_server::client::*`）。工坊現在還沒有用程序內介面，所以「當客戶端」技術上可行。
- 驗證期間 `PIXEL_AGENTS_BACKEND=rust` 遇到埠已經有人聽時**拒絕啟動並顯示原因**（`backend::plan_port`）。原因：在聽的可能是 Node 版，連過去會以為在測 Rust 後端。影響：
  - 內建模式下按 Ctrl+Shift+N（`open_new_window` 用同樣的環境再開一次自己）→ 新視窗顯示拒絕訊息。要多開就不要帶這個變數開第二個（它會照 Node 模式的規則當客戶端連過去，可以用）。
  - quick-swap：`swap-desktop.ps1` 經 explorer 開新版，不帶這個變數，所以新版照 Node 模式當客戶端連到舊版的內建 server，舊版留在背景，跟現在一樣不中斷。
  - 開 server 的程序留在背景的邏輯不變：`owns_server() || backend::is_running(app)`。
- 拿掉 Node 之後要決定：第二個程序要不要恢復「當客戶端」。建議恢復（多開與 quick-swap 都靠它），並把「工坊會在程序內呼叫 server」的功能都限制在開 server 的那個程序，或改成經 `/ws`。屆時 `plan_port` 的 `Refuse` 只留給「埠被不是工坊的程式佔走」（可以用 `/api/health` 的內容區分）。
- quick-swap 的限制（兩種後端都一樣）：server 一直是舊版的程式，直到所有工坊都關掉；換到新版的只有畫面與工坊本體。改了 server 的東西要全部關掉重開才會生效。
