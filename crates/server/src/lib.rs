//! pixel-agents 的 Node server（`pixel-agents/server/src`＋`pixel-agents/core/src`）的 Rust 版。
//!
//! 前端（`pixel-agents/webview-ui`）不改：`/ws` 的 JSON 訊息、`/terminal/<id>` 的訊框、HTTP 路由、驗證規則、
//! `~/.pixel-agents/` 底下的檔案格式全部跟 Node 版相同。只搬工坊用到的 standalone 模式（`cli.ts`，`embedded: false`）。
//!
//! # 區塊與分工
//!
//! [`core`] 已經完整搬完並有測試（**worker 不要改**，缺什麼寫在回報裡）。其他七個區塊各自一個模組樹，
//! 每個區塊的 worker 只改自己的資料夾；區塊之間只呼叫對方模組裡**已宣告的 pub 介面**（目前是 `todo!()`），
//! 介面要改的話在回報裡提出，不要直接改別人的檔案。每個區塊的模組說明有：取代哪些 TS、給誰用的介面、實作注意、
//! 要用真的 Claude session 驗證的事。
//!
//! | 區塊 | 模組 | 依賴 |
//! |---|---|---|
//! | (a) 終端機 | [`terminal`] | core、transcript、hooks、persistence |
//! | (b) 對話紀錄與 agent 生命週期 | [`transcript`] | core、hooks（只用 `register_session`）、persistence（palette） |
//! | (c) Claude hook、狀態列、hook 程式 | [`hooks`]＋`src/bin/pixel_agents_hook.rs` | core、transcript、persistence（config） |
//! | (d) 前端訊息 | [`client`] | 全部 |
//! | (e) 設定檔與清單 | [`persistence`] | core、hooks（對話標題） |
//! | (f) 素材 | [`assets`] | core |
//! | (g) HTTP／WebSocket 組裝與啟動 | [`http`] | 全部 |
//!
//! 執行模型（所有可變狀態在 [`core::world::World`] 的單一執行緒上、計時器、廣播）見 [`core::world`] 的說明。
//!
//! # 每個 TS 檔的去處（行數是 2026-12-22 的 `wc -l`）
//!
//! ## core/src（`pixel-agents/core/src/`）
//!
//! - `adapter.ts` 34 → [`core::adapter`]
//! - `constants.ts` 41 → [`core::constants`]
//! - `messages.ts` 716 → [`core::messages`]
//! - `schemas.ts` 160 → [`core::schemas`]
//! - `provider.ts` 241、`teamProvider.ts` 143、`normalizeProjectPath.ts` 11 → [`core::provider`]
//! - `terminalFrames.ts` 79 → [`core::frames`]
//! - `isRecord.ts` 3 → 不搬，因為 Rust 用 `Value::as_object` 就是同一件事
//! - `directoryCharacters.ts` 54 → [`persistence::config`]
//! - `characterProfiles.ts` 314、`defaultCharacterProfiles.ts` 110、`wardrobeItems.ts` 70、`localId.ts` 9 → [`persistence::characters`]
//! - `paletteUtils.ts` 111 → [`persistence::palette`]
//! - `assets/pngDecoder.ts` 276、`assets/characterSheet.ts` 50、`assets/colorUtils.ts` 13、`assets/seatedFrame.ts` 101、
//!   `assets/constants.ts` 38 → [`assets::png`]
//! - `assets/manifestUtils.ts` 173、`assets/types.ts` 58 → [`assets::manifest`]
//! - `assets/build.ts` 139、`assets/loader.ts` 74 → 不搬，因為只有 webview-ui 的 vite 建置用（產生 dist 裡的素材索引），
//!   server 執行時不會呼叫
//! - `terminalAdapter.ts` 16 → 不搬，因為只服務 VS Code 的終端機認領（工坊不用 VS Code 模式）
//! - `transport.ts` 37 → 不搬，因為只有前端用（瀏覽器端的連線抽象）
//! - `index.ts` 27 → 不搬，因為只是重新匯出
//!
//! ## server/src（`pixel-agents/server/src/`）
//!
//! core：
//! - `types.ts` 105、`agentState.ts` 40、`agentMessages.ts` 23 → [`core::agent`]
//! - `agentPersistence.ts` 86 → 存檔一半在 [`core::agent`]，還原一半（`restoredAgentInit`）在 [`transcript::runtime`]
//! - `agentStateStore.ts` 166 → [`core::store`]
//! - `agentActivityResend.ts` 94 → [`core::resend`]
//! - `constants.ts` 243 → [`core::constants`]
//! - `timerManager.ts` 162 → [`core::timers`]
//! - `teamUtils.ts` 58 → [`core::team`]
//! - `pathKey.ts` 50 → [`core::path_key`]
//! - `wsAuth.ts` 205 → [`core::auth`]
//! - `serverToken.ts` 68 → [`core::token`]
//! - `serverConfig.ts` 96 → [`core::registry`]
//!
//! (a) terminal：
//! - `terminal/terminalSessions.ts` 149、`terminal/ptySessionManager.ts` 347、`terminal/ptyModule.ts` 152 → [`terminal::sessions`]＋[`terminal::mirror`]
//! - `terminal/terminalEnv.ts` 47 → [`terminal::env`]（已搬完）
//! - `terminal/terminalRoutes.ts` 161 → [`terminal::routes`]（握手判斷已搬完）
//! - `terminal/standaloneAgentLauncher.ts` 326 → [`terminal::launcher`]
//! - `terminal/ptyHost.ts` 208、`terminal/ptyHostMain.ts` 42、`terminal/ptyHostProtocol.ts` 109、`terminal/remotePtySessions.ts` 381
//!   → 不搬，因為工坊不用：只服務開發用的 `--pty-host`（server 重開時 agent 不中斷）
//!
//! (b) transcript：
//! - `agentRuntime.ts` 640 → [`transcript::runtime`]（＋[`transcript`] 本身）
//! - `fileWatcher.ts` 1684 → [`transcript::watcher`]
//! - `transcriptParser.ts` 731 → [`transcript::parser`]
//! - `subagentWatch.ts` 215 → [`transcript::subagents`]
//! - `backgroundSpawns.ts` 180 → [`transcript::spawns`]
//! - `dismissalTracker.ts` 107 → [`transcript::dismissal`]
//! - `endedSessions.ts` 51 → [`transcript::ended`]（已搬完）
//! - `contextUsage.ts` 238 → [`transcript::context_usage`]
//!
//! (c) hooks：
//! - `hookEventHandler.ts` 797 → [`hooks::handler`]（＋[`hooks`] 本身的入口）
//! - `sessionRouter.ts` 120 → [`hooks::router`]
//! - `providers/index.ts` 29 → [`hooks::provider_by_id`]
//! - `providers/hook/consentGate.ts` 81、`providers/hook/consentExecutor.ts` 162 → [`hooks::consent`]
//! - `providers/hook/claude/claude.ts` 355 → [`hooks::claude`]
//! - `providers/hook/claude/claudeTeamProvider.ts` 363 → [`hooks::claude::team`]
//! - `providers/hook/claude/claudeUsageBridge.ts` 94 → [`hooks::claude::usage`]＋[`hooks::install`]
//! - `providers/hook/claude/claudeHookEntries.ts` 172、`providers/hook/claude/commandIdentity.ts` 59 → [`hooks::claude::entries`]
//! - `providers/hook/claude/claudeSettingsFile.ts` 303 → [`hooks::claude::settings_file`]
//! - `providers/hook/claude/claudeHookInstaller.ts` 262、`providers/hook/claude/statusLineInstaller.ts` 152、
//!   `providers/hook/claude/bundledScripts.ts` 44 → [`hooks::install`]
//! - `providers/hook/claude/statusLineBridge.ts` 110 → [`hooks::claude::statusline`]
//! - `providers/hook/claude/conversationTitle.ts` 89 → [`hooks::claude::title`]
//! - `providers/hook/claude/liveSessions.ts` 63 → [`hooks::claude::live_sessions`]
//! - `providers/hook/claude/sessionEnv.ts` 33 → [`hooks::claude::session_env`]
//! - `providers/hook/claude/constants.ts` 102 → [`hooks::claude::constants`]
//! - `providers/hook/claude/consentCopy.ts` 63 → [`hooks::claude::consent_copy`]
//! - `providers/hook/claude/hooks/claude-hook.ts` 77、`providers/hook/claude/hooks/claude-statusline.ts` 123 →
//!   [`hooks::delivery`]＋`src/bin/pixel_agents_hook.rs`（Node 腳本換成 Rust 程式，遷移規則見 [`hooks`]）
//! - `providers/hook/claude/hooks/serverRegistry.ts` 157 → 讀登記檔在 [`core::registry`]，POST 在 [`hooks::delivery`]
//!
//! (d) client：
//! - `clientMessageHandler.ts` 863 → [`client`]（`AssetCache` 型別移到 [`assets`]）
//! - `agentDiagnostics.ts` 57 → [`client::diagnostics`]
//!
//! (e) persistence：
//! - `configPersistence.ts` 396 → [`persistence::config`]
//! - `fileStateAdapter.ts` 150 → [`persistence::state_adapter`]
//! - `directories.ts` 295、`hostDirectory.ts` 25 → [`persistence::directories`]
//! - `directorySuggestions.ts` 201 → [`persistence::suggestions`]
//! - `conversations.ts` 433 → [`persistence::conversations`]
//! - `usageLimits.ts` 183 → [`persistence::usage_limits`]（`PRIVILEGED_BROADCAST_TYPES` 在 [`core::store`]）
//! - `characterProfilesStore.ts` 97、`characterProfilesPersistence.ts` 183 → [`persistence::characters`]
//! - `characterRemap.ts` 110 → [`persistence::remap`]
//! - `paletteAssigner.ts` 72 → [`persistence::palette`]
//! - `cardOrder.ts` 35 → [`persistence::card_order`]
//! - `recentCharacters.ts` 34 → [`persistence::recent`]
//! - `layoutPersistence.ts` 91 → [`persistence::layout`]
//! - `jsonFileWatcher.ts` 128 → [`persistence::json_file`]（輪詢改成 notify）
//!
//! (f) assets：
//! - `assetLoader.ts` 801 → [`assets::loader`]（`send*ToWebview` 是 VS Code 專用，不搬）
//! - `assetReload.ts` 96 → [`assets`]（`build_asset_cache`、`reload_external`）
//!
//! (g) http：
//! - `httpServer.ts` 346 → [`http::api`]＋[`http::ws`]
//! - `server.ts` 340 → [`http`]（登記檔讀寫在 [`core::registry`]）
//! - `cli.ts` 549 → [`http::start`]
//!
//! # 不搬的功能（工坊不用）
//!
//! - **VS Code／embedded 模式**：`pixel-agents/adapters/vscode` 整個、`embedded: true` 才走得到的分支、
//!   `assetLoader.ts` 的 `send*ToWebview`、`terminalAdapter.ts`、`RuntimeLifecycleCallbacks`、config.json 的 `vscode`
//!   命名空間（讀寫時原樣保留，不解讀）、VS Code 專用的 client 訊息（`openClaude`、`exportLayout`、`importLayout`、
//!   `exportFile`、`openSessionsFolder`：照 Node standalone 收到後不做事）。
//! - **對外開放的選項**：`--host`（只綁 127.0.0.1）、`--allowed-host`、`--rotate-token`、`--no-terminal`、`--pty-host`。
//!   但**保留**「沒帶 token 的連線是唯讀」與 Host 標頭的 loopback 檢查：前端依 `officeAccess` 決定能不能操作，
//!   而且 Host 檢查是擋 DNS rebinding 的（網頁把自己的網域解析到 127.0.0.1 來連我們）。
//! - **多 server 共用**（`cli.ts` 偵測到已經有 server 在跑就重用它、`sameStandaloneAccess`）：工坊每次都自己開一個。
//!   登記檔（`~/.pixel-agents/server.json` 與 `servers/<pid>.json`）照寫，因為 hook 程式靠它找到 server 與 token。
//! - **pty-host 相關**：見 [`terminal`]。
//!
//! # 建置
//!
//! `cargo build -p pixel-agents-server`、`cargo test -p pixel-agents-server`。工坊（根目錄的 package）目前**不依賴**這個 crate。

// 骨架階段：各區塊的介面還沒有呼叫端、函式本體是 todo!()，會有大量「沒用到」的警告。
// 只壓這兩種，而且只壓在還沒實作的區塊模組上（core 不壓，core 的警告要修）；worker 填完自己的區塊後拿掉對應的 allow。
pub mod core;

#[allow(dead_code, unused_variables)]
pub mod assets;
#[allow(dead_code, unused_variables)]
pub mod client;
#[allow(dead_code, unused_variables)]
pub mod hooks;
#[allow(dead_code, unused_variables)]
pub mod http;
#[allow(dead_code, unused_variables)]
pub mod persistence;
#[allow(dead_code, unused_variables)]
pub mod terminal;
#[allow(dead_code, unused_variables)]
pub mod transcript;
