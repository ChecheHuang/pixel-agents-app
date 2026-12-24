//! 執行 [`Command`]：薄的一層，真正的判斷在 [`super::route`]（訊息 → 要做的事）與各區塊的函式。
//!
//! 每個命令都 `await` 到做完（包括寫進 channel 的回覆）才回來，http 區塊收完一則才處理下一則，
//! 所以同一條連線的訊息嚴格依序處理（見 [`super`] 的「順序保證」）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::assets::{self, BuildAssets};
use crate::core::adapter::{AdapterSetting, SettingsRead};
use crate::core::context::ServerContext;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::store::{Access, ClientChannel};
use crate::core::world::{RuntimeHandle, World, WorldStopped};
use crate::persistence::characters::{self, SaveProfiles, SaveProfilesOutcome};
use crate::persistence::conversations::{self, ListConversations, ResumeInput, SearchConversations};
use crate::persistence::directories::{self, DirectoryEdit, DirectoryMessage, DirectoryReply, ListDirectories};
use crate::persistence::projects::{record_directory_use, DirectoryUse};
use crate::persistence::suggestions::{self, CollectSuggestions};
use crate::persistence::{card_order, config, display_names, layout, palette, recent};
use crate::terminal::launcher::{self, LaunchAgent, LaunchOptions, ResumeTarget};
use crate::terminal::TerminalSessions;

use super::burst::{send_initial_state, Outgoing};
use super::diagnostics::build_agent_diagnostics;
use super::hooks_flow;
use super::projects;
use super::route::{self, Command, Refusal, SearchEcho, SettingChange, SettingFollowUp, WorldStep};
use super::views;
use super::ClientConnection;

pub(crate) async fn execute(ctx: &Arc<ServerContext>, connection: &ClientConnection, command: Command) -> Result<(), WorldStopped> {
    let channel = &connection.channel;
    match command {
        Command::Ignore => Ok(()),
        Command::WebviewReady => {
            send_initial_state(ctx, connection).await?;
            if connection.access == Access::Privileged {
                projects::greet(ctx, channel).await?;
            }
            Ok(())
        }
        Command::ChangeProjectRoots(edit) => projects::change_roots(ctx, channel, edit).await,
        Command::RescanProjects => {
            projects::rescan(ctx);
            Ok(())
        }
        Command::Refuse { message_type, reply } => refuse(ctx, channel, RefusedMessage { message_type, reply }).await,
        Command::OnWorld(step) => {
            run_world_step(&ctx.runtime, StepTarget { channel: channel.clone(), host_directory: ctx.host_directory.clone() }, step).await
        }
        // 資料夾不在了：PTY 會悄悄改在家目錄開，使用者以為在專案裡。擋下來並說明
        Command::Launch { directory_path: Some(path), .. } if !is_directory(&path).await => {
            let reason = format!("這個資料夾已經不在了：{path}");
            Outgoing::Message(ServerMessage::DirectoryRejected { path, reason }).send(channel);
            Ok(())
        }
        Command::Launch { directory_path, palette } => {
            let inputs = LaunchInputs::from_context(ctx, LaunchChoice { directory_path: directory_path.map(PathBuf::from), palette });
            ctx.runtime.call(move |world| launch_on_world(world, &inputs)).await.map(drop)
        }
        Command::Resume(message) => {
            let inputs = ResumeInputs::from_context(ctx, message);
            ctx.runtime.call(move |world| resume_on_world(world, &inputs)).await.map(drop)
        }
        Command::Close(id) => {
            let terminals = Arc::clone(&ctx.terminals);
            ctx.runtime.call(move |world| close_on_world(world, &terminals, id)).await.map(drop)
        }
        Command::Wake(id) => super::nap::wake(ctx, id).await,
        Command::SleepIdle { viewing, idle_ms } => {
            // 要查程序、讀對話紀錄，不要讓這條連線後面的訊息等它
            let ctx = Arc::clone(ctx);
            tokio::spawn(async move { super::nap::sleep_idle(&ctx, super::nap::SleepIdle { viewing, idle_ms }).await.ok() });
            Ok(())
        }
        Command::SetHooksEnabled { provider_id, enabled } => {
            hooks_flow::set_hooks_enabled(ctx, channel, hooks_flow::HooksToggle { provider_id, enabled }).await
        }
        Command::HooksConsent { provider_id, choice } => {
            hooks_flow::answer_consent(ctx, channel, hooks_flow::ConsentAnswer { provider_id, choice }).await
        }
        Command::SetUsageBridge { provider_id, enabled } => {
            hooks_flow::set_usage_bridge(ctx, channel, hooks_flow::HooksToggle { provider_id, enabled }).await
        }
        Command::AddAssetDirectory(path) => change_asset_directories(ctx, channel, AssetDirectoryEdit::Add(path)).await,
        Command::RemoveAssetDirectory(path) => change_asset_directories(ctx, channel, AssetDirectoryEdit::Remove(path)).await,
        Command::DirectorySuggestions => directory_suggestions(ctx, channel).await,
        Command::Conversations { limits } => list_conversations(ctx, channel, limits).await,
        Command::Search { message, echo } => search_conversations(ctx, channel, SearchRequest { message, echo }).await,
    }
}

async fn is_directory(path: &str) -> bool {
    tokio::fs::metadata(path).await.is_ok_and(|meta| meta.is_dir())
}

// ── 只需要 World 的工作 ─────────────────────────────────────

/// World 工作送回覆的對象與需要的外部資料。
#[derive(Debug, Clone)]
pub(crate) struct StepTarget {
    pub channel: ClientChannel,
    /// 主機資料夾（`ServerContext::host_directory`）：重送資料夾清單時要用。
    pub host_directory: PathBuf,
}

/// 送一則訊息給發訊者，或廣播給所有連線（含發訊者）。兩者都在 World 執行緒上寫進 channel，所以彼此的先後
/// 就是呼叫的先後（例如資料夾存檔：先廣播 directoriesLoaded，再回 directorySaved）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Delivery {
    ToSender(ServerMessage),
    Broadcast(ServerMessage),
}

fn deliver(world: &World, channel: &ClientChannel, delivery: Delivery) {
    match delivery {
        Delivery::ToSender(message) => Outgoing::Message(message).send(channel),
        Delivery::Broadcast(message) => world.store.broadcast(message),
    }
}

/// 資料夾存檔／刪除的回覆順序（`handleDirectoryClientMessage`）：成功時先廣播新清單（每個辦公室都換），
/// 再回覆發訊者（directorySaved 帶存好的那一筆）；被拒絕時只回覆發訊者。
pub(crate) fn directory_deliveries(reply: DirectoryReply) -> Vec<Delivery> {
    reply.broadcast.map(Delivery::Broadcast).into_iter().chain(reply.to_sender.map(Delivery::ToSender)).collect()
}

/// 在 World 上做完一個 [`WorldStep`]（等它做完才回來）。
pub(crate) async fn run_world_step(runtime: &RuntimeHandle, target: StepTarget, step: WorldStep) -> Result<(), WorldStopped> {
    runtime.call(move |world| apply_world_step(world, &target, step)).await
}

fn apply_world_step(world: &mut World, target: &StepTarget, step: WorldStep) {
    let channel = &target.channel;
    match step {
        WorldStep::Diagnostics => {
            // 點對點回覆（不是廣播）。
            let agents = build_agent_diagnostics(world.store.agents());
            Outgoing::Message(ServerMessage::AgentDiagnostics { agents }).send(channel);
        }
        WorldStep::Setting(change) => apply_setting(world, target, change),
        WorldStep::SaveLayout(layout_value) => {
            if let Err(error) = layout::write_layout_to_file(&world.paths, &layout_value) {
                eprintln!("[Pixel Agents] 存版面失敗：{error}");
            }
        }
        WorldStep::SaveProfiles { profiles, items, save_id } => {
            let save = SaveProfiles { profiles: &profiles, items: &items, save_id: &save_id };
            match characters::save_character_profiles(world, save) {
                // 被拒絕（內容無效或寫不進去）：只回給發訊者，帶目前存著的清單。
                SaveProfilesOutcome::Refused(answer) => Outgoing::Message(answer).send(channel),
                SaveProfilesOutcome::Saved { broadcast, shared_refs_changed } => {
                    world.store.broadcast(broadcast);
                    if shared_refs_changed {
                        // 資料夾預設角色與最近角色被重新編號：每個辦公室都要重拿。
                        world.store.broadcast(views::directories_loaded(world, &target.host_directory));
                        let recent = recent::recent_characters_message(world);
                        world.store.broadcast(recent);
                    }
                }
            }
        }
        WorldStep::SaveSeats(seats) => {
            let palette_count = palette::palette_count(world);
            let fills = route::seat_look_fills(route::SeatLooks { agents: world.store.agents(), seats: &seats, palette_count });
            for fill in fills {
                if let Some(agent) = world.store.get_mut(fill.id) {
                    agent.palette = fill.palette.or(agent.palette);
                    agent.repeat = fill.repeat.or(agent.repeat);
                }
            }
            if let Some(adapter) = world.store.adapter() {
                adapter.save_seats(&seats);
            }
            // 每個 session 記下外觀與座位，接續對話時穿回同一套。
            // 用這次存檔帶來的座位（TS 也是）：agent 身上的 seat_id 這時不一定更新了。序列化不會失敗（都是字串與數字）。
            if let Ok(seats) = serde_json::to_value(&seats) {
                conversations::record_conversation_looks_for_seats(conversations::RecordSeatLooks { paths: &world.paths, agents: world.store.agents(), seats: &seats, now: crate::http::now_ms() });
            }
        }
        WorldStep::SaveCardOrder(order) => {
            // 每個開著的辦公室（包括發訊者）都跟著換順序。
            if let Some(loaded) = card_order::save_card_order(world, &order) {
                world.store.broadcast(loaded);
            }
        }
        WorldStep::SaveAreaMappings(mappings) => {
            let mut updated = config::read_config(&world.paths);
            updated.area_mappings = config::parse_area_mappings(&mappings);
            if let Err(error) = config::write_config(&world.paths, &updated) {
                eprintln!("[Pixel Agents] 存區域對照失敗：{error}");
            }
        }
        WorldStep::SaveDirectory(message) => edit_directory(world, target, DirectoryEdit::Save(&message)),
        WorldStep::RemoveDirectory(message) => edit_directory(world, target, DirectoryEdit::Remove(&message)),
        WorldStep::AgentNames => Outgoing::Message(display_names::agent_names_message(world)).send(channel),
        // 改了才廣播（給每個辦公室與 MCP）；失敗只記 log，前端下一次 agentNames 會把樂觀顯示的名字改回來。
        WorldStep::RenameAgent { id, name, is_chosen } => {
            if let Err(error) = display_names::rename_agent(world, display_names::AgentRename { agent_id: id, name: &name, is_chosen }) {
                eprintln!("[Pixel Agents] 改 agent 名字失敗：{error}");
                Outgoing::Message(display_names::agent_names_message(world)).send(channel);
            }
        }
        WorldStep::ImportAgentNames(sessions) => {
            if let Err(error) = display_names::import_session_names(world, &sessions) {
                eprintln!("[Pixel Agents] 搬舊的 agent 名字失敗：{error}");
            }
        }
    }
}

fn apply_setting(world: &mut World, target: &StepTarget, change: SettingChange) {
    let adapter = world.store.adapter().cloned();
    if let Some(adapter) = &adapter {
        adapter.set_setting(change.key, change.value);
    }
    match (change.follow_up, adapter) {
        (SettingFollowUp::None, _) => {}
        (SettingFollowUp::WatchAllSessions(on), _) => world.transcript.settings.watch_all_sessions = on,
        // 讀回存好的值再廣播：寫入失敗時顯示的是事實，不是請求。
        (SettingFollowUp::BroadcastBypass, Some(adapter)) => world.store.broadcast(ServerMessage::BypassPermissionsUpdated {
            enabled: adapter.setting_bool(AdapterSetting::BypassPermissions, false),
        }),
        (SettingFollowUp::BroadcastDirectories, Some(_)) => {
            world.store.broadcast(views::directories_loaded(world, &target.host_directory));
        }
        // TS 這兩個沒有 adapter 就整個不做。
        (SettingFollowUp::BroadcastBypass | SettingFollowUp::BroadcastDirectories, None) => {}
    }
}

fn edit_directory(world: &mut World, target: &StepTarget, edit: DirectoryEdit<'_>) {
    let host_directories = views::shown_host_directories(world, &target.host_directory);
    let reply = directories::handle_directory_message(DirectoryMessage { paths: &world.paths, edit, host_directories: &host_directories });
    directory_deliveries(reply).into_iter().for_each(|delivery| deliver(world, &target.channel, delivery));
}

// ── 開、接續、關 agent（/ws 與程序內呼叫共用）──────────────────

/// 開 agent 要的東西（從 ServerContext 複製出來，才能送進 World 工作）。
pub(crate) struct LaunchInputs {
    pub terminals: Arc<TerminalSessions>,
    pub host_directory: PathBuf,
    pub choice: LaunchChoice,
}

/// 這次要在哪裡、穿哪個角色開。
pub(crate) struct LaunchChoice {
    pub directory_path: Option<PathBuf>,
    /// 名冊選的角色（未驗證，照 `rosterPick` 檢查）。
    pub palette: Value,
}

impl LaunchInputs {
    pub(crate) fn from_context(ctx: &ServerContext, choice: LaunchChoice) -> Self {
        Self { terminals: Arc::clone(&ctx.terminals), host_directory: ctx.host_directory.clone(), choice }
    }
}

/// 權限姿態是主機的設定，不是每次開 agent 帶的欄位：前端只說在哪裡開。
pub(crate) fn bypass_permissions(world: &World) -> bool {
    world.store.adapter().is_some_and(|a| a.setting_bool(AdapterSetting::BypassPermissions, false))
}

/// `launchAgent`：開一個 PTY 裡的 agent；名冊選的角色有人穿上了才移到名冊最前面（開失敗就不記）。
pub(crate) fn launch_on_world(world: &mut World, inputs: &LaunchInputs) -> Option<AgentId> {
    let palette_count = palette::palette_count(world);
    let picked = palette::roster_pick(palette::RosterPick { raw: &inputs.choice.palette, palette_count });
    let options = LaunchOptions {
        directory_path: inputs.choice.directory_path.clone(),
        bypass_permissions: bypass_permissions(world),
        palette: picked,
        resume: None,
        size: None,
    };
    let launched = launcher::launch_standalone_agent(
        world,
        LaunchAgent { terminals: &inputs.terminals, host_directory: &inputs.host_directory, options },
    )?;
    let picked_value = picked.map_or(Value::Null, Value::from);
    if let Some(recent) = recent::record_character_use(world, &picked_value) {
        world.store.broadcast(recent);
    }
    let path = inputs.choice.directory_path.as_deref().unwrap_or(&inputs.host_directory);
    note_directory_use(world, UsedDirectory { path, host_directory: &inputs.host_directory });
    Some(launched)
}

struct UsedDirectory<'a> {
    path: &'a Path,
    host_directory: &'a Path,
}

/// 記下「剛在這個資料夾開過 agent」並重送清單（依最近使用排序的畫面要跟著換）。寫不進去只影響排序，不擋開 agent。
fn note_directory_use(world: &World, used: UsedDirectory<'_>) {
    match record_directory_use(DirectoryUse { paths: &world.paths, path: &used.path.to_string_lossy(), now_ms: crate::http::now_ms() }) {
        Ok(()) => world.store.broadcast(views::directories_loaded(world, used.host_directory)),
        Err(error) => eprintln!("[Pixel Agents] 記最近使用的資料夾失敗：{error}"),
    }
}

pub(crate) struct ResumeInputs {
    pub terminals: Arc<TerminalSessions>,
    pub host_directory: PathBuf,
    /// `resumeConversation` 的整個訊息（sessionId、directoryPath）。
    pub message: Map<String, Value>,
}

impl ResumeInputs {
    pub(crate) fn from_context(ctx: &ServerContext, message: Map<String, Value>) -> Self {
        Self { terminals: Arc::clone(&ctx.terminals), host_directory: ctx.host_directory.clone(), message }
    }
}

/// `resumeConversation`：同一個 session id、同一份對話紀錄（從結尾讀），穿回當時的角色。
/// 已經在辦公室裡的 session 不再開一次；請求不合法（不是 UUID、找不到對話紀錄）就不做，並告訴畫面原因。
pub(crate) fn resume_on_world(world: &mut World, inputs: &ResumeInputs) -> Option<AgentId> {
    let session_id = inputs.message.get("sessionId").and_then(Value::as_str)?;
    if conversations::live_sessions(world.store.agents()).contains_key(session_id) {
        return None;
    }
    let provider = Arc::clone(&world.provider);
    let request = match conversations::resume_request(ResumeInput { paths: &world.paths, provider: &*provider, agents: world.store.agents(), message: &inputs.message }) {
        Ok(request) => request,
        Err(reason) => {
            launcher::report_not_launched(world, format!("接續不了對話：{reason}"));
            return None;
        }
    };
    let look = request.look;
    let directory_path = PathBuf::from(&request.directory_path);
    let options = LaunchOptions {
        directory_path: Some(directory_path.clone()),
        bypass_permissions: bypass_permissions(world),
        palette: look.as_ref().map(|look| look.palette),
        // 坐回上次的座位（辦公室記過它才有）。
        resume: Some(ResumeTarget { session_id: request.session_id, transcript: request.transcript, seat_id: look.and_then(|look| look.seat_id) }),
        size: None,
    };
    let resumed = launcher::launch_standalone_agent(
        world,
        LaunchAgent { terminals: &inputs.terminals, host_directory: &inputs.host_directory, options },
    )?;
    note_directory_use(world, UsedDirectory { path: &directory_path, host_directory: &inputs.host_directory });
    Some(resumed)
}

/// `closeAgent`：兩種 agent 都走這裡。我們開的 PTY 先結束（程序結束是非同步的），再移除 agent（廣播 agentClosed）；
/// 只是觀察到的外部 agent 沒有終端機，dispose 什麼都不做，移除時 dismiss 它的對話紀錄、免得掃描又把它認領回來。
/// 回傳有沒有這個 agent。
pub(crate) fn close_on_world(world: &mut World, terminals: &TerminalSessions, id: AgentId) -> bool {
    if !world.store.has(id) {
        return false;
    }
    terminals.dispose(id);
    crate::transcript::close_agent(world, id);
    true
}

// ── 會掃檔案的查詢（spawn_blocking）──────────────────────────

/// 先在 World 上讀「顯示中的主機資料夾」（要讀 adapter 的設定），掃描本身不在 World 上做。
/// 辦公室裡正在跑的 session：清單要標「進行中」、搜尋要帶它現在的外觀。只能在 World 上讀。
async fn live_conversations(ctx: &ServerContext) -> Result<std::collections::HashMap<String, conversations::LiveConversation>, WorldStopped> {
    ctx.runtime.call(|world| conversations::live_conversations(world.store.agents())).await
}

async fn shown_host_directories(ctx: &ServerContext) -> Result<Vec<directories::HostDirectoryEntry>, WorldStopped> {
    let host = ctx.host_directory.clone();
    ctx.runtime.call(move |world| views::shown_host_directories(world, &host)).await
}

/// 掃 `~/.claude/projects` 的工作放到阻塞執行緒池，回覆直接寫進 channel。
/// 執行緒池的工作被取消或 panic 時只記 log（回覆就不送了，跟 Node 例外時一樣）。
async fn blocking_reply(channel: &ClientChannel, label: &str, job: impl FnOnce() -> ServerMessage + Send + 'static) {
    match tokio::task::spawn_blocking(job).await {
        Ok(message) => Outgoing::Message(message).send(channel),
        Err(error) => eprintln!("[Pixel Agents] {label}失敗：{error}"),
    }
}

async fn directory_suggestions(ctx: &ServerContext, channel: &ClientChannel) -> Result<(), WorldStopped> {
    let hosts = shown_host_directories(ctx).await?;
    let paths = Arc::clone(&ctx.paths);
    let provider = Arc::clone(&ctx.provider);
    blocking_reply(channel, "找資料夾建議", move || {
        // 已經在清單裡的不建議（含主機資料夾）。
        let existing: Vec<String> = directories::list_directories(ListDirectories { paths: &paths, host_directories: &hosts })
            .into_iter()
            .map(|directory| directory.path)
            .collect();
        let suggested = suggestions::collect_directory_suggestions(CollectSuggestions { paths: &paths, provider: &*provider, existing: &existing });
        ServerMessage::DirectorySuggestions { paths: suggested }
    })
    .await;
    Ok(())
}

async fn list_conversations(ctx: &ServerContext, channel: &ClientChannel, limits: Value) -> Result<(), WorldStopped> {
    let hosts = shown_host_directories(ctx).await?;
    let live = live_conversations(ctx).await?;
    let paths = Arc::clone(&ctx.paths);
    let provider = Arc::clone(&ctx.provider);
    blocking_reply(channel, "列出對話", move || {
        let listed = directories::list_directories(ListDirectories { paths: &paths, host_directories: &hosts });
        let limits = conversations::conversation_limits_from(&limits);
        ServerMessage::ConversationsLoaded {
            directories: conversations::list_conversations(ListConversations { paths: &paths, provider: &*provider, directories: &listed, limits: &limits, live: &live }),
        }
    })
    .await;
    Ok(())
}

struct SearchRequest {
    message: Map<String, Value>,
    echo: SearchEcho,
}

async fn search_conversations(ctx: &ServerContext, channel: &ClientChannel, request: SearchRequest) -> Result<(), WorldStopped> {
    let Some(query) = conversations::conversation_query_from(&request.message) else { return Ok(()) };
    let hosts = shown_host_directories(ctx).await?;
    let live = live_conversations(ctx).await?;
    let paths = Arc::clone(&ctx.paths);
    let provider = Arc::clone(&ctx.provider);
    let echo = request.echo;
    blocking_reply(channel, "搜尋對話", move || {
        let listed = directories::list_directories(ListDirectories { paths: &paths, host_directories: &hosts });
        // 只搜要求的那個資料夾（有指定的話）。
        let scoped: Vec<_> = listed
            .into_iter()
            .filter(|directory| echo.directory_path.as_ref().is_none_or(|path| &directory.path == path))
            .collect();
        let found = conversations::search_conversations(SearchConversations { paths: &paths, provider: &*provider, directories: &scoped, query: &query, live: &live });
        search_results(echo, found)
    })
    .await;
    Ok(())
}

/// `conversationSearchResults`：原樣帶回請求，最多 `limit` 筆，`more`＝還有更多符合的。
/// persistence 區塊已經照 limit 找；這裡再截一次只是保險（兩邊的 limit 來自同一則訊息的同一個欄位）。
pub(crate) fn search_results(echo: SearchEcho, found: conversations::ConversationSearch) -> ServerMessage {
    let more = found.more || found.results.len() > echo.limit;
    let results = found.results.into_iter().take(echo.limit).collect();
    ServerMessage::ConversationSearchResults { query: echo.query, directory_path: echo.directory_path, limit: echo.limit, results, more }
}

// ── 外部素材資料夾 ─────────────────────────────────────────

enum AssetDirectoryEdit {
    Add(String),
    Remove(String),
}

/// 加（不重複）或移除一個外部素材資料夾，回覆新的清單，再重載角色、寵物、家具並送給發訊者
/// （TS 也是只送給發訊者；其他分頁下次連線時拿到）。
async fn change_asset_directories(ctx: &ServerContext, channel: &ClientChannel, edit: AssetDirectoryEdit) -> Result<(), WorldStopped> {
    let reply_to = channel.clone();
    let dirs = ctx
        .runtime
        .call(move |world| {
            let current = config::read_config(&world.paths);
            let dirs = edited_asset_directories(&current.external_asset_directories, &edit);
            if dirs != current.external_asset_directories {
                let updated = config::PixelAgentsConfig { external_asset_directories: dirs.clone(), ..current };
                if let Err(error) = config::write_config(&world.paths, &updated) {
                    eprintln!("[Pixel Agents] 存外部素材資料夾失敗：{error}");
                }
            }
            Outgoing::Message(ServerMessage::ExternalAssetDirectoriesUpdated { dirs: dirs.clone() }).send(&reply_to);
            dirs
        })
        .await?;
    reload_assets(ctx, channel, &dirs).await
}

/// 純計算：加的已經在就不重複加；移除就濾掉。TS 的 remove 一律重寫檔案，這裡沒變就不寫（結果相同）。
fn edited_asset_directories(current: &[String], edit: &AssetDirectoryEdit) -> Vec<String> {
    match edit {
        AssetDirectoryEdit::Add(path) if current.contains(path) => current.to_vec(),
        AssetDirectoryEdit::Add(path) => current.iter().cloned().chain(std::iter::once(path.clone())).collect(),
        AssetDirectoryEdit::Remove(path) => current.iter().filter(|dir| *dir != path).cloned().collect(),
    }
}

async fn reload_assets(ctx: &ServerContext, channel: &ClientChannel, dirs: &[String]) -> Result<(), WorldStopped> {
    let external_dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
    let current = ctx.assets.current();
    let reloaded = assets::reload_external(&current, BuildAssets { dist_root: &ctx.bundled_assets_dir, external_dirs: &external_dirs }).await;
    let count = reloaded.external_character_count;
    let messages = reloaded.reloadable_messages.clone();
    ctx.assets.replace(reloaded);
    let channel = channel.clone();
    ctx.runtime
        .call(move |world| {
            // 新 agent 能穿的角色上限跟著外部角色數改（之後的座位存檔也用它檢查範圍）。
            palette::set_external_character_count(world, count);
            messages.into_iter().for_each(|text| Outgoing::Prebuilt(text).send(&channel));
        })
        .await
}

// ── 唯讀連線 ───────────────────────────────────────────────

struct RefusedMessage {
    message_type: String,
    reply: Refusal,
}

/// 已經記過「拒絕了哪種訊息」的 type：唯讀連線一直送（座位、版面存檔）時，每種只記一行。只是 log 的去重，
/// 跟 TS 一樣是整個程序共用。
fn first_refusal_of(message_type: &str) -> bool {
    static REPORTED: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let reported = REPORTED.get_or_init(Default::default);
    // 鎖只包住一次 insert，不會在持鎖時 panic；真的中毒也只是 log 去重，沿用裡面的集合。
    let mut set = reported.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set.insert(message_type.to_owned())
}

async fn refuse(ctx: &ServerContext, channel: &ClientChannel, refused: RefusedMessage) -> Result<(), WorldStopped> {
    if first_refusal_of(&refused.message_type) {
        eprintln!(
            "[Pixel Agents] Ignoring {} from a read-only client. Changes need the tokened URL the CLI printed (at localhost or an --allowed-host name).",
            refused.message_type
        );
    }
    let reply_to = channel.clone();
    match refused.reply {
        Refusal::Silent => Ok(()),
        Refusal::HooksStatus { provider_id } => {
            let Some(provider) = provider_id.as_str().and_then(crate::hooks::provider_by_id) else { return Ok(()) };
            let installed = crate::hooks::install::are_hooks_installed(&ctx.paths).await;
            Outgoing::Message(ServerMessage::HooksStatus { provider_id: provider.id().to_owned(), installed }).send(channel);
            Ok(())
        }
        Refusal::SettingsSnapshot => reply_from_world(ctx, reply_to, |world| views::settings_loaded(world)).await,
        Refusal::AssetDirectories => {
            reply_from_world(ctx, reply_to, |world| ServerMessage::ExternalAssetDirectoriesUpdated {
                dirs: config::read_config(&world.paths).external_asset_directories,
            })
            .await
        }
        // 前端已經先換了順序：放回去。
        Refusal::CardOrder => reply_from_world(ctx, reply_to, |world| card_order::card_order_message(world)).await,
        Refusal::AreaMappings => {
            reply_from_world(ctx, reply_to, |world| ServerMessage::AreaMappingsLoaded { mappings: config::read_config(&world.paths).area_mappings })
                .await
        }
        Refusal::ProfilesAnswer { save_id } => {
            reply_from_world(ctx, reply_to, move |world| characters::refused_save_answer(world, &save_id)).await
        }
    }
}

async fn reply_from_world(
    ctx: &ServerContext,
    channel: ClientChannel,
    build: impl FnOnce(&mut World) -> ServerMessage + Send + 'static,
) -> Result<(), WorldStopped> {
    ctx.runtime.call(move |world| Outgoing::Message(build(world)).send(&channel)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::core::messages::{Conversation, Directory, DirectorySource, FoundConversation};

    fn found(n: u32) -> FoundConversation {
        FoundConversation {
            directory_path: "/p".into(),
            directory_name: "p".into(),
            conversation: Conversation {
                session_id: format!("s{n}"),
                title: "t".into(),
                updated_at: 0,
                palette: None,
                repeat: None,
                agent_id: None,
            },
        }
    }

    fn unbounded(results: Vec<crate::core::messages::FoundConversation>) -> conversations::ConversationSearch {
        conversations::ConversationSearch { results, more: false }
    }

    #[test]
    fn search_results_are_capped_at_the_limit_and_say_whether_more_matched() {
        let echo = |limit| SearchEcho { query: "q".into(), directory_path: None, limit };
        let ServerMessage::ConversationSearchResults { results, more, .. } = search_results(echo(2), unbounded((0..3).map(found).collect())) else {
            panic!("型別不對");
        };
        assert_eq!((results.len(), more), (2, true));
        let ServerMessage::ConversationSearchResults { results, more, .. } = search_results(echo(5), unbounded((0..3).map(found).collect())) else {
            panic!("型別不對");
        };
        assert_eq!((results.len(), more), (3, false));
    }

    #[test]
    fn an_empty_search_echoes_the_request_like_the_golden() {
        // ws-messages「searchConversations」：沒有對話時回 results: []、more: false，並帶回 query 與 limit。
        let message = search_results(SearchEcho { query: "hello".into(), directory_path: None, limit: 5 }, unbounded(Vec::new()));
        assert_eq!(
            serde_json::to_value(message).expect("可序列化"),
            json!({ "type": "conversationSearchResults", "query": "hello", "limit": 5, "results": [], "more": false })
        );
    }

    fn user_directory(name: &str) -> Directory {
        Directory { name: name.into(), path: format!("/{name}"), source: DirectorySource::User, characters: None, character_order: None, tags: Vec::new(), last_used: None }
    }

    #[test]
    fn a_saved_directory_is_broadcast_before_the_sender_is_answered() {
        // golden「saveDirectory 新增」：送出者先收到 directoriesLoaded，再收到 directorySaved。
        let listed = ServerMessage::DirectoriesLoaded { directories: vec![user_directory("proj")] };
        let saved = ServerMessage::DirectorySaved { directory: user_directory("proj") };
        let deliveries = directory_deliveries(DirectoryReply { to_sender: Some(saved.clone()), broadcast: Some(listed.clone()) });
        assert_eq!(deliveries, vec![Delivery::Broadcast(listed), Delivery::ToSender(saved)]);
    }

    #[test]
    fn a_rejected_directory_answers_only_the_sender() {
        let rejected = ServerMessage::DirectoryRejected { path: String::new(), reason: "Enter a directory path.".into() };
        let deliveries = directory_deliveries(DirectoryReply { to_sender: Some(rejected.clone()), broadcast: None });
        assert_eq!(deliveries, vec![Delivery::ToSender(rejected)]);
    }

    #[test]
    fn asset_directories_are_added_once_and_removed_by_path() {
        let current = vec!["/a".to_owned()];
        assert_eq!(edited_asset_directories(&current, &AssetDirectoryEdit::Add("/a".into())), vec!["/a"]);
        assert_eq!(edited_asset_directories(&current, &AssetDirectoryEdit::Add("/b".into())), vec!["/a", "/b"]);
        assert!(edited_asset_directories(&current, &AssetDirectoryEdit::Remove("/a".into())).is_empty());
    }

    #[test]
    fn refusals_are_logged_once_per_type() {
        assert!(first_refusal_of("testOnlyRefusalType"));
        assert!(!first_refusal_of("testOnlyRefusalType"));
    }
}
