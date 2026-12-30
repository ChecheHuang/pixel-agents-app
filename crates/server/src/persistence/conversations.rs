//! 側欄的對話清單、搜尋與接續：`conversations.ts`。對話外觀（角色、重複次數、座位）存在
//! `~/.pixel-agents/conversations.json`（`AppPaths::conversations_file`），每個 session 一筆，留最新的
//! [`CONVERSATION_LOOKS_MAX`] 筆。清單與搜尋會掃對話紀錄：在 `spawn_blocking` 裡呼叫；標題用提供者的
//! `conversation_title`（hooks 區塊的 `claude::title`），以「大小＋修改時間」快取。
//!
//! 跟骨架的差別（這些函式目前只有這個區塊在用）：
//! - [`conversation_look`] 回傳 [`ConversationLook`]（含座位；接續時要坐回原位），不是 `AgentLook`。
//! - [`ResumeInput`] 多了 `agents`（TS 會拒絕已經在跑的 session），[`ResumeRequest`] 多了 `look`。
//! - [`ListConversations`] 多了 `live`（清單要標示進行中的與它現在的外觀，TS 的 `liveSessions`）。
//! - [`ConversationQuery`] 照 TS 是 `query`、`directory_path`、`limit`（骨架的 `request_id` 在協定裡不存在）；
//!   [`search_conversations`] 回傳結果與 `more`。
//!
//! 工坊要的新功能（還沒接到任何地方）：[`delete_conversation`] 把對話紀錄移到資源回收筒，回傳刪了什麼，
//! 呼叫端接著用 [`conversations_loaded_message`] 立刻廣播新的清單。
//! 2026-12-22 評估後**先不接**：清單是每條連線各自帶 `limits` 問的（「顯示更多」），server 廣播一份預設筆數的清單會把
//! 使用者展開的清單縮回去，所以工坊「刪除後先藏列」的做法暫時退不了場；只換掉刪檔本身（工坊 `conversations.rs` 的 Tauri 指令）
//! 沒有使用者看得到的差別。等前端原生化、能在刪除成功後用自己的 limits 重問清單時再接。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::agent::AgentState;
use crate::core::constants::{
    CONVERSATIONS_LIMIT_ENTRIES_MAX, CONVERSATIONS_LIMIT_MAX, CONVERSATIONS_PER_DIRECTORY, CONVERSATION_LOOKS_MAX,
    CONVERSATION_QUERY_MAX_CHARS, NEW_CONVERSATION_TITLE,
};
use crate::core::messages::{AgentId, Conversation, Directory, DirectoryConversations, FoundConversation, ServerMessage};
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;
use crate::core::store::Agents;

use super::config::js_index;
use super::json_file::{js_number, read_json_file, write_json_atomic};
use super::suggestions::TRANSCRIPT_SUFFIX;

// ── 存著的外觀（conversations.json）──

/// 一個 session 的 agent 最後穿的外觀與座位。
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationLook {
    pub palette: u32,
    pub repeat: u32,
    pub seat_id: Option<String>,
    /// 最後一次記錄的時間（毫秒），刪舊的用。
    pub at: f64,
}

type Looks = IndexMap<String, ConversationLook>;

/// palette、repeat 不是整數的項目略過；讀不到或壞掉就是空的（TS 一樣不記 log）。
fn read_looks(paths: &AppPaths) -> Looks {
    let Ok(Some(Value::Object(raw))) = read_json_file(&paths.conversations_file()) else { return Looks::new() };
    raw.iter()
        .filter_map(|(session_id, look)| {
            let look = look.as_object()?;
            let palette = js_index(look.get("palette")?)?;
            let repeat = js_index(look.get("repeat")?)?;
            let seat_id = look.get("seatId").and_then(Value::as_str).map(str::to_owned);
            let at = look.get("at").and_then(Value::as_f64).unwrap_or(0.0);
            Some((session_id.clone(), ConversationLook { palette, repeat, seat_id, at }))
        })
        .collect()
}

fn look_value(look: &ConversationLook) -> Value {
    let mut out = Map::new();
    out.insert("palette".into(), Value::from(look.palette));
    out.insert("repeat".into(), Value::from(look.repeat));
    if let Some(seat_id) = &look.seat_id {
        out.insert("seatId".into(), Value::from(seat_id.as_str()));
    }
    out.insert("at".into(), js_number(look.at));
    Value::Object(out)
}

/// 寫入失敗只記 log（外觀只是方便，丟了頂多接續時換一套）。
fn write_looks(paths: &AppPaths, looks: &Looks) {
    let value = Value::Object(looks.iter().map(|(id, look)| (id.clone(), look_value(look))).collect());
    if let Err(error) = write_json_atomic(&paths.conversations_file(), &value) {
        eprintln!("[Pixel Agents] 存對話外觀失敗：{error}");
    }
}

/// 角色重新編號時，存著的外觀跟著換；角色被刪掉的外觀忘掉。
pub fn remap_conversation_looks(paths: &AppPaths, remap: &dyn Fn(u32) -> Option<u32>) {
    let looks = read_looks(paths);
    let is_unchanged = looks.values().all(|look| remap(look.palette) == Some(look.palette));
    if is_unchanged {
        return;
    }
    let next: Looks = looks
        .into_iter()
        .filter_map(|(id, look)| remap(look.palette).map(|palette| (id, ConversationLook { palette, ..look })))
        .collect();
    write_looks(paths, &next);
}

/// 這個 session 的 agent 最後一次的外觀（辦公室看過它才有）。
pub fn conversation_look(paths: &AppPaths, session_id: &str) -> Option<ConversationLook> {
    read_looks(paths).shift_remove(session_id)
}

#[derive(Debug, Clone, Copy)]
pub struct CarryLook<'a> {
    pub paths: &'a AppPaths,
    pub from: &'a str,
    pub to: &'a str,
}

/// `/clear`：同一個 agent 換到新的 session，外觀與座位也記一份在新的底下。平常要等辦公室下次存座位才會記，
/// 在那之前關掉工坊，接回時就會換成另一個角色。用複製的：舊對話被接回來時本來就該穿回它最後那一套。
pub fn carry_conversation_look(carry: CarryLook<'_>) {
    let mut looks = read_looks(carry.paths);
    if looks.contains_key(carry.to) {
        return;
    }
    let Some(look) = looks.get(carry.from).cloned() else { return };
    looks.insert(carry.to.to_owned(), look);
    write_looks(carry.paths, &looks);
}

/// 刪除對話後忘掉它的外觀。
fn forget_conversation_look(paths: &AppPaths, session_id: &str) {
    let mut looks = read_looks(paths);
    if looks.shift_remove(session_id).is_some() {
        write_looks(paths, &looks);
    }
}

/// agent 自己跑一個 session，而不是跟 lead 共用：背景 spawn 的子 agent 與同一個程序裡的隊友帶著 lead 的 session id，
/// 不能蓋掉 lead 那一筆。有自己 session 的隊友（隱性團隊、tmux）算自己跑。
fn runs_own_session(agent: &AgentState, agents: &Agents) -> bool {
    if agent.spawn_tool_use_id.is_some() {
        return false;
    }
    let Some(lead_id) = agent.lead_agent_id else { return true };
    agents.get(lead_id).map(|lead| lead.session_id.as_str()) != Some(agent.session_id.as_str())
}

/// 一筆要記的外觀：哪個 agent、座位（None＝沿用上次記的）。
struct SeatedAgent<'a> {
    agent: &'a AgentState,
    seat_id: Option<String>,
}

#[derive(Clone, Copy)]
struct RecordEntries<'a, 'b> {
    paths: &'a AppPaths,
    agents: &'a Agents,
    entries: &'b [SeatedAgent<'a>],
    now: f64,
}

/// 有變才寫（辦公室很常存座位）；寫的時候只留最新的 [`CONVERSATION_LOOKS_MAX`] 筆。
fn record_entries(request: RecordEntries<'_, '_>) {
    let mut looks = read_looks(request.paths);
    let mut changed = false;
    for SeatedAgent { agent, seat_id } in request.entries {
        let Some(palette) = agent.palette else { continue };
        if agent.session_id.is_empty() || !runs_own_session(agent, request.agents) {
            continue;
        }
        let before = looks.get(&agent.session_id);
        let look = ConversationLook {
            palette,
            repeat: agent.repeat.unwrap_or(0),
            seat_id: seat_id.clone().or_else(|| before.and_then(|b| b.seat_id.clone())),
            at: request.now,
        };
        let is_same = before.is_some_and(|b| b.palette == look.palette && b.repeat == look.repeat && b.seat_id == look.seat_id);
        if is_same {
            continue;
        }
        looks.insert(agent.session_id.clone(), look);
        changed = true;
    }
    if !changed {
        return;
    }
    let mut kept: Vec<(String, ConversationLook)> = looks.into_iter().collect();
    // 穩定排序，跟 JS 的 Array.prototype.sort 一樣：同時間的保持原順序。
    kept.sort_by(|(_, a), (_, b)| b.at.total_cmp(&a.at));
    kept.truncate(CONVERSATION_LOOKS_MAX);
    write_looks(request.paths, &kept.into_iter().collect());
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
}

/// agent 關閉時記下它的外觀，接續時穿回同一套。
#[derive(Debug, Clone, Copy)]
pub struct RecordLooks<'a> {
    pub paths: &'a AppPaths,
    pub agents: &'a Agents,
}

/// 記下 `agents` 裡每個 agent 的外觀；座位用 agent 自己的 `seat_id`（沒有就沿用上次記的）。
pub fn record_conversation_looks(request: RecordLooks<'_>) {
    let entries: Vec<SeatedAgent<'_>> =
        request.agents.values().map(|agent| SeatedAgent { agent, seat_id: agent.seat_id.clone() }).collect();
    record_entries(RecordEntries { paths: request.paths, agents: request.agents, entries: &entries, now: now_ms() });
}

/// TS 的 `recordConversationLooks(store, seats)`：`seats` 是 `saveAgentSeats` 的內容（以 agent id 為 key，值裡的
/// `seatId` 是它坐的位子）。
#[derive(Debug, Clone, Copy)]
pub struct RecordSeatLooks<'a> {
    pub paths: &'a AppPaths,
    pub agents: &'a Agents,
    pub seats: &'a Value,
    pub now: u64,
}

pub fn record_conversation_looks_for_seats(request: RecordSeatLooks<'_>) {
    let Some(seats) = request.seats.as_object() else { return };
    let entries: Vec<SeatedAgent<'_>> = seats
        .iter()
        .filter_map(|(id, meta)| {
            let agent = id.parse::<AgentId>().ok().and_then(|id| request.agents.get(id))?;
            let seat_id = meta.get("seatId").and_then(Value::as_str).map(str::to_owned);
            Some(SeatedAgent { agent, seat_id })
        })
        .collect();
    record_entries(RecordEntries { paths: request.paths, agents: request.agents, entries: &entries, now: request.now as f64 });
}

// ── 進行中的 session ──

/// 辦公室裡跑著某個 session 的 agent 與它現在的外觀（TS 的 `LiveSession`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveConversation {
    pub agent_id: AgentId,
    pub palette: Option<u32>,
    pub repeat: Option<u32>,
}

/// 以 session id 為 key。子 agent 與同程序的隊友跟 lead 共用 session：算 lead 的。
pub fn live_conversations(agents: &Agents) -> HashMap<String, LiveConversation> {
    agents
        .iter()
        .filter(|(_, agent)| runs_own_session(agent, agents))
        .map(|(id, agent)| (agent.session_id.clone(), LiveConversation { agent_id: id, palette: agent.palette, repeat: agent.repeat }))
        .collect()
}

/// 已經有 agent 在跑的 session（清單上標示「進行中」、接續時直接切過去）。
pub fn live_sessions(agents: &Agents) -> HashMap<String, AgentId> {
    live_conversations(agents).into_iter().map(|(session_id, live)| (session_id, live.agent_id)).collect()
}

// ── 接續 ──

/// 可以接續的 session id：UUID，不會被 CLI 當成參數旗標。
pub fn is_session_id(raw: &str) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: Vec<&str> = raw.split('-').collect();
    parts.len() == GROUPS.len()
        && parts.iter().zip(GROUPS).all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// 這個資料夾裡某個 session 的對話紀錄（存在才算）。
#[derive(Clone, Copy)]
pub struct FindTranscript<'a> {
    pub provider: &'a dyn HookProvider,
    pub directory_path: &'a str,
    pub session_id: &'a str,
}

pub fn find_transcript(request: FindTranscript<'_>) -> Option<PathBuf> {
    request
        .provider
        .session_dirs(Path::new(request.directory_path))
        .into_iter()
        .map(|dir| dir.join(format!("{}{TRANSCRIPT_SUFFIX}", request.session_id)))
        .find(|file| file.exists())
}

/// 驗證過的接續請求。
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeRequest {
    pub session_id: String,
    pub directory_path: String,
    pub transcript: PathBuf,
    /// 它的 agent 最後一次的外觀（辦公室看過它才有）。
    pub look: Option<ConversationLook>,
}

#[derive(Clone, Copy)]
pub struct ResumeInput<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub agents: &'a Agents,
    pub message: &'a Map<String, Value>,
}

/// `resumeConversation` 訊息 → 請求；沒有東西可接續時回 Err（原因只給 log 用：TS 是不回覆、直接忽略）。
pub fn resume_request(input: ResumeInput<'_>) -> Result<ResumeRequest, String> {
    let session_id = input.message.get("sessionId").and_then(Value::as_str).filter(|id| is_session_id(id));
    let Some(session_id) = session_id else { return Err("sessionId 不是 UUID".into()) };
    let Some(directory_path) = input.message.get("directoryPath").and_then(Value::as_str) else {
        return Err("directoryPath 不是字串".into());
    };
    if input.agents.values().any(|agent| agent.session_id == session_id) {
        return Err(format!("session {session_id} 已經在辦公室裡"));
    }
    let transcript = find_transcript(FindTranscript { provider: input.provider, directory_path, session_id })
        .ok_or_else(|| format!("找不到 session {session_id} 的對話紀錄"))?;
    Ok(ResumeRequest {
        session_id: session_id.to_owned(),
        directory_path: directory_path.to_owned(),
        transcript,
        look: conversation_look(input.paths, session_id),
    })
}

// ── 標題快取 ──

#[derive(Debug, Clone, PartialEq)]
struct TranscriptFile {
    path: PathBuf,
    size: u64,
    mtime_ms: f64,
}

#[derive(Debug, Clone)]
struct CachedTitle {
    size: u64,
    mtime_ms: f64,
    title: Option<String>,
}

/// 讀過的標題，以對話紀錄路徑為 key，記著讀的當時的大小與修改時間：任何寫入都會改變它們，兩個都一樣才用。
/// 沒有標題的也記（不然每次列清單都要重讀所有沒標題的）。清單與搜尋從 `spawn_blocking` 的不同執行緒進來，所以用 Mutex。
fn title_cache() -> &'static Mutex<HashMap<PathBuf, CachedTitle>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTitle>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_title(provider: &dyn HookProvider, file: &TranscriptFile) -> Option<String> {
    let hit = title_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&file.path).filter(|hit| hit.size == file.size && hit.mtime_ms == file.mtime_ms).cloned());
    if let Some(hit) = hit {
        return hit.title;
    }
    // 讀標題時不拿著鎖：讀檔可能很慢，另一個清單不必等。
    let title = provider.conversation_title(&file.path);
    if let Ok(mut cache) = title_cache().lock() {
        cache.insert(file.path.clone(), CachedTitle { size: file.size, mtime_ms: file.mtime_ms, title: title.clone() });
    }
    title
}

/// 掃過的資料夾裡已經不在的對話紀錄，快取跟著丟掉。
/// 跟 TS 的差別：TS 丟掉「這次清單沒找到的全部」；這裡只丟掃過的資料夾裡的，搜尋單一資料夾時不會清掉別的資料夾的快取。
fn prune_title_cache(request: (&HashSet<PathBuf>, &HashSet<PathBuf>)) {
    let (scanned_dirs, found) = request;
    if let Ok(mut cache) = title_cache().lock() {
        cache.retain(|path, _| found.contains(path) || !path.parent().is_some_and(|dir| scanned_dirs.contains(dir)));
    }
}

fn forget_titles(paths: &[PathBuf]) {
    if let Ok(mut cache) = title_cache().lock() {
        paths.iter().for_each(|path| {
            cache.remove(path);
        });
    }
}

fn transcripts_in(dir: &Path) -> Vec<TranscriptFile> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(TRANSCRIPT_SUFFIX))
        .filter_map(|entry| {
            // 列出來到 stat 之間被刪掉的：當作沒有。
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0);
            Some(TranscriptFile { path: entry.path(), size: meta.len(), mtime_ms })
        })
        .collect()
}

/// 一個資料夾的所有對話紀錄，新的在前；同時回傳掃過的 session 資料夾。
fn directory_transcripts(provider: &dyn HookProvider, directory: &Directory) -> (Vec<TranscriptFile>, Vec<PathBuf>) {
    let dirs = provider.session_dirs(Path::new(&directory.path));
    let mut files: Vec<TranscriptFile> = dirs.iter().flat_map(|dir| transcripts_in(dir)).collect();
    files.sort_by(|a, b| b.mtime_ms.total_cmp(&a.mtime_ms));
    (files, dirs)
}

fn session_id_of(file: &TranscriptFile) -> String {
    let name = file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.strip_suffix(TRANSCRIPT_SUFFIX).unwrap_or(&name).to_owned()
}

#[derive(Clone, Copy)]
struct ConversationSources<'a> {
    provider: &'a dyn HookProvider,
    live: &'a HashMap<String, LiveConversation>,
    looks: &'a Looks,
}

/// 清單上的一筆；沒有標題的過去對話（從沒收到提示的 session）是 None，進行中的叫「New conversation」。
fn conversation_of(file: &TranscriptFile, sources: ConversationSources<'_>) -> Option<Conversation> {
    let session_id = session_id_of(file);
    let running = sources.live.get(&session_id);
    let title = cached_title(sources.provider, file).or_else(|| running.map(|_| NEW_CONVERSATION_TITLE.to_owned()))?;
    let (palette, repeat) = match running {
        Some(live) => (live.palette, live.repeat),
        None => sources.looks.get(&session_id).map_or((None, None), |look| (Some(look.palette), Some(look.repeat))),
    };
    Some(Conversation {
        session_id,
        title,
        // Node 的 mtimeMs 可能帶小數；協定是毫秒整數就夠（排序用的是上面的浮點數）。
        updated_at: file.mtime_ms.max(0.0) as u64,
        palette,
        repeat,
        agent_id: running.map(|live| live.agent_id),
    })
}

// ── 清單 ──

#[derive(Clone, Copy)]
pub struct ListConversations<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub directories: &'a [Directory],
    /// 每個資料夾要幾筆（`conversationLimitsFrom`）。
    pub limits: &'a HashMap<String, usize>,
    /// 辦公室裡在跑的 session（[`live_conversations`]）。
    pub live: &'a HashMap<String, LiveConversation>,
}

/// 每個資料夾最新的對話：進行中的（帶 agent id 與現在的外觀）與過去的，依最後寫入時間，最多 `limits` 指定的筆數
/// （預設 [`CONVERSATIONS_PER_DIRECTORY`]）；`more` 表示還有更舊的。
pub fn list_conversations(request: ListConversations<'_>) -> Vec<DirectoryConversations> {
    let looks = read_looks(request.paths);
    let sources = ConversationSources { provider: request.provider, live: request.live, looks: &looks };
    let mut found: HashSet<PathBuf> = HashSet::new();
    let mut scanned: HashSet<PathBuf> = HashSet::new();
    let listed = request
        .directories
        .iter()
        .map(|directory| {
            let limit = request.limits.get(&directory.path).copied().unwrap_or(CONVERSATIONS_PER_DIRECTORY);
            let (files, dirs) = directory_transcripts(request.provider, directory);
            scanned.extend(dirs);
            let mut conversations: Vec<Conversation> = Vec::new();
            let mut more = false;
            for file in &files {
                found.insert(file.path.clone());
                // 超過上限後，只讀到有一筆有標題（知道「還有更多」）為止。
                if conversations.len() >= limit {
                    more = more || conversation_of(file, sources).is_some();
                    continue;
                }
                conversations.extend(conversation_of(file, sources));
            }
            DirectoryConversations {
                name: directory.name.clone(),
                path: directory.path.clone(),
                conversations,
                more: more.then_some(true),
                missing: (!Path::new(&directory.path).is_dir()).then_some(true),
            }
        })
        .collect();
    prune_title_cache((&scanned, &found));
    listed
}

/// 要廣播的 `conversationsLoaded`（刪除對話之後立刻送，不必等下一次清單請求）。
pub fn conversations_loaded_message(request: ListConversations<'_>) -> ServerMessage {
    ServerMessage::ConversationsLoaded { directories: list_conversations(request) }
}

fn clamp_limit(count: f64) -> usize {
    count.clamp(1.0, CONVERSATIONS_LIMIT_MAX as f64) as usize
}

/// JS 的 `Number.isInteger`。
fn as_integer(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && n.fract() == 0.0)
}

/// 每個資料夾要列幾筆：`[{ directoryPath, count }]`，最多看前 [`CONVERSATIONS_LIMIT_ENTRIES_MAX`] 筆，數量夾在 1～2000。
pub fn conversation_limits_from(raw: &Value) -> HashMap<String, usize> {
    let Some(entries) = raw.as_array() else { return HashMap::new() };
    entries
        .iter()
        .take(CONVERSATIONS_LIMIT_ENTRIES_MAX)
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let path = entry.get("directoryPath")?.as_str()?;
            let count = as_integer(entry.get("count")?)?;
            Some((path.to_owned(), clamp_limit(count)))
        })
        .collect()
}

// ── 搜尋 ──

#[derive(Debug, Clone, PartialEq)]
pub struct ConversationQuery {
    pub query: String,
    /// 只找這個資料夾（None＝全部）。
    pub directory_path: Option<String>,
    pub limit: usize,
}

/// 照 UTF-16 長度截斷（JS 的 `slice`），不切開代理對。
fn truncate_utf16(text: &str, max_units: usize) -> String {
    text.chars()
        .scan(0usize, |used, c| {
            *used += c.len_utf16();
            (*used <= max_units).then_some(c)
        })
        .collect()
}

/// `searchConversations` 訊息，驗證過；形狀不對是 None。
pub fn conversation_query_from(message: &Map<String, Value>) -> Option<ConversationQuery> {
    let query = message.get("query")?.as_str()?;
    let limit = as_integer(message.get("limit")?)?;
    let directory_path = match message.get("directoryPath") {
        None => None,
        Some(Value::String(path)) => Some(path.clone()),
        Some(_) => return None,
    };
    Some(ConversationQuery { query: truncate_utf16(query, CONVERSATION_QUERY_MAX_CHARS), directory_path, limit: clamp_limit(limit) })
}

#[derive(Debug, Clone, Copy)]
pub struct TitleMatch<'a> {
    pub title: &'a str,
    pub query: &'a str,
}

/// 標題包含查詢的每一個字（不分大小寫）。
pub fn title_matches(request: TitleMatch<'_>) -> bool {
    let title = request.title.to_lowercase();
    request.query.to_lowercase().split_whitespace().all(|word| title.contains(word))
}

#[derive(Clone, Copy)]
pub struct SearchConversations<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub directories: &'a [Directory],
    pub query: &'a ConversationQuery,
    pub live: &'a HashMap<String, LiveConversation>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConversationSearch {
    pub results: Vec<FoundConversation>,
    /// 至少還有一筆符合。
    pub more: bool,
}

/// 標題符合的對話，跨所有資料夾或指定的那一個，新的在前，最多 `limit` 筆；同一個 session 在兩個資料夾只算一次。
pub fn search_conversations(request: SearchConversations<'_>) -> ConversationSearch {
    let looks = read_looks(request.paths);
    let sources = ConversationSources { provider: request.provider, live: request.live, looks: &looks };
    let query = request.query;
    let mut files: Vec<(TranscriptFile, &Directory)> = request
        .directories
        .iter()
        .filter(|directory| query.directory_path.as_ref().is_none_or(|path| *path == directory.path))
        .flat_map(|directory| directory_transcripts(request.provider, directory).0.into_iter().map(move |file| (file, directory)))
        .collect();
    files.sort_by(|a, b| b.0.mtime_ms.total_cmp(&a.0.mtime_ms));
    let mut results: Vec<FoundConversation> = Vec::new();
    let mut sessions: HashSet<String> = HashSet::new();
    for (file, directory) in &files {
        let Some(conversation) = conversation_of(file, sources) else { continue };
        if sessions.contains(&conversation.session_id) || !title_matches(TitleMatch { title: &conversation.title, query: &query.query }) {
            continue;
        }
        if results.len() == query.limit {
            return ConversationSearch { results, more: true };
        }
        sessions.insert(conversation.session_id.clone());
        results.push(FoundConversation {
            directory_path: directory.path.clone(),
            directory_name: directory.name.clone(),
            conversation,
        });
    }
    ConversationSearch { results, more: false }
}

// ── 刪除（工坊的「最近」清單右鍵刪除）──

/// 要丟掉的東西：`<session>.jsonl` 與同名的子 agent 資料夾。
#[derive(Clone, Copy)]
pub struct DeletionTargets<'a> {
    pub provider: &'a dyn HookProvider,
    pub session_id: &'a str,
    /// 對話所在的資料夾；沒有或那裡找不到時，找提供者所有的 session 資料夾（工坊原本就是掃整個 `~/.claude/projects`）。
    pub directory_path: Option<&'a str>,
}

pub fn deletion_targets(request: DeletionTargets<'_>) -> Vec<PathBuf> {
    let in_dirs = |dirs: Vec<PathBuf>| -> Vec<PathBuf> {
        dirs.iter()
            .flat_map(|dir| [dir.join(format!("{}{TRANSCRIPT_SUFFIX}", request.session_id)), dir.join(request.session_id)])
            .filter(|path| path.exists())
            .collect()
    };
    let near = request.directory_path.map(|path| in_dirs(request.provider.session_dirs(Path::new(path)))).unwrap_or_default();
    if !near.is_empty() {
        return near;
    }
    let all_dirs: Vec<PathBuf> = request
        .provider
        .all_session_roots()
        .iter()
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()))
        .collect();
    in_dirs(all_dirs)
}

/// 把檔案移到系統的資源回收筒（Windows 的資源回收筒、macOS 的垃圾桶），刪錯了還能還原。
pub fn move_to_trash(targets: &[PathBuf]) -> Result<(), String> {
    trash::delete_all(targets).map_err(|error| format!("移到資源回收筒失敗：{error}"))
}

pub type Discard<'a> = &'a dyn Fn(&[PathBuf]) -> Result<(), String>;

pub struct DeleteConversation<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub agents: &'a Agents,
    pub session_id: &'a str,
    pub directory_path: Option<&'a str>,
    /// 正式用 [`move_to_trash`]；測試換成直接刪或記錄。
    pub discard: Discard<'a>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeletedConversation {
    pub session_id: String,
    /// 丟掉的檔案與資料夾。
    pub removed: Vec<PathBuf>,
}

/// 刪除一個過去的對話：驗證 id、拒絕正在跑的、丟掉對話紀錄、忘掉它的外觀與標題快取。
/// 成功後呼叫端要廣播 [`conversations_loaded_message`]（清單立刻少一筆，不必等前端重問）。
/// 會碰檔案系統（可能掃整個 `~/.claude/projects`）：在 `spawn_blocking` 裡呼叫。
pub fn delete_conversation(request: DeleteConversation<'_>) -> Result<DeletedConversation, String> {
    if !is_session_id(request.session_id) {
        return Err(format!("對話 id 格式不對：{}", request.session_id));
    }
    if request.agents.values().any(|agent| agent.session_id == request.session_id) {
        return Err("這個對話還有 agent 在跑，先關掉它再刪".into());
    }
    let removed = deletion_targets(DeletionTargets {
        provider: request.provider,
        session_id: request.session_id,
        directory_path: request.directory_path,
    });
    if removed.is_empty() {
        return Err("找不到這個對話的紀錄檔".into());
    }
    (request.discard)(&removed)?;
    forget_conversation_look(request.paths, request.session_id);
    forget_titles(&removed);
    Ok(DeletedConversation { session_id: request.session_id.to_owned(), removed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::messages::DirectorySource;
    use crate::core::store::AgentStateStore;
    use crate::persistence::config::test_support::temp_paths;
    use crate::persistence::test_provider::DiskProvider;
    use serde_json::json;
    use std::time::{Duration, SystemTime};

    const S1: &str = "11111111-1111-4111-8111-111111111111";
    const S2: &str = "22222222-2222-4222-8222-222222222222";
    const S3: &str = "33333333-3333-4333-8333-333333333333";

    struct Fixture {
        _home: tempfile::TempDir,
        paths: AppPaths,
        provider: DiskProvider,
        work: Directory,
    }

    fn fixture() -> Fixture {
        let (home, paths) = temp_paths();
        let provider = DiskProvider::titled_by_first_line(vec![home.path().join("projects")]);
        let work_path = home.path().join("work");
        std::fs::create_dir_all(&work_path).expect("建得了資料夾");
        let work = directory("Work", &work_path);
        Fixture { _home: home, paths, provider, work }
    }

    fn directory(name: &str, path: &Path) -> Directory {
        Directory {
            tags: Vec::new(),
            last_used: None,
            name: name.into(),
            path: path.to_string_lossy().into_owned(),
            source: DirectorySource::User,
            characters: None,
            character_order: None,
        }
    }

    /// 在資料夾的 session 資料夾寫一個對話紀錄（第一行帶標題），修改時間是 `age_secs` 秒前。
    fn transcript(fx: &Fixture, spec: (&Directory, &str, Option<&str>, u64)) -> PathBuf {
        let (directory, session_id, title, age_secs) = spec;
        let dir = fx.provider.session_dirs(Path::new(&directory.path)).remove(0);
        std::fs::create_dir_all(&dir).expect("建得了資料夾");
        let path = dir.join(format!("{session_id}.jsonl"));
        let first = title.map_or_else(|| json!({ "type": "summary" }), |title| json!({ "title": title }));
        std::fs::write(&path, format!("{first}\n")).expect("寫得進去");
        let modified = SystemTime::now() - Duration::from_secs(age_secs);
        std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(modified)).expect("設得了時間");
        path
    }

    fn list(fx: &Fixture, request: (&[Directory], &HashMap<String, usize>, &HashMap<String, LiveConversation>)) -> Vec<DirectoryConversations> {
        let (directories, limits, live) = request;
        list_conversations(ListConversations { paths: &fx.paths, provider: &fx.provider, directories, limits, live })
    }

    fn titles(listed: &DirectoryConversations) -> Vec<&str> {
        listed.conversations.iter().map(|c| c.title.as_str()).collect()
    }

    fn store_with(agents: Vec<AgentState>) -> AgentStateStore {
        let mut store = AgentStateStore::new();
        agents.into_iter().for_each(|a| store.insert(a));
        store
    }

    fn running(id: AgentId, session_id: &str) -> AgentState {
        AgentState { session_id: session_id.into(), palette: Some(4), repeat: Some(1), ..agent(id) }
    }

    // ── 外觀 ──

    #[test]
    fn looks_are_recorded_per_session_and_only_rewritten_when_changed() {
        let (_home, paths) = temp_paths();
        let store = store_with(vec![running(1, S1), AgentState { palette: None, ..running(2, S2) }]);
        let seats = json!({ "1": { "seatId": "chair-3" }, "2": {}, "9": {} });
        record_conversation_looks_for_seats(RecordSeatLooks { paths: &paths, agents: store.agents(), seats: &seats, now: 1000 });
        let file = paths.conversations_file();
        assert_eq!(
            read_json_file(&file).expect("讀得到"),
            Some(json!({ S1: { "palette": 4, "repeat": 1, "seatId": "chair-3", "at": 1000 } }))
        );
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).expect("讀得到時間");
        std::thread::sleep(Duration::from_millis(30));
        let no_seat = json!({ "1": {} });
        record_conversation_looks_for_seats(RecordSeatLooks { paths: &paths, agents: store.agents(), seats: &no_seat, now: 2000 });
        assert_eq!(std::fs::metadata(&file).and_then(|m| m.modified()).expect("讀得到時間"), written);
        assert_eq!(conversation_look(&paths, S1).and_then(|l| l.seat_id), Some("chair-3".into()));
    }

    #[test]
    fn a_carried_look_is_copied_and_never_overwrites() {
        let (_home, paths) = temp_paths();
        let store = store_with(vec![running(1, S1), AgentState { palette: Some(2), ..running(2, S2) }]);
        record_conversation_looks(RecordLooks { paths: &paths, agents: store.agents() });
        carry_conversation_look(CarryLook { paths: &paths, from: S1, to: "cleared" });
        assert_eq!(conversation_look(&paths, "cleared").map(|l| l.palette), Some(4));
        assert_eq!(conversation_look(&paths, "cleared"), conversation_look(&paths, S1), "舊對話的外觀還在");
        carry_conversation_look(CarryLook { paths: &paths, from: S1, to: S2 });
        assert_eq!(conversation_look(&paths, S2).map(|l| l.palette), Some(2), "新 session 已經有外觀就不動");
        carry_conversation_look(CarryLook { paths: &paths, from: "unknown", to: "other" });
        assert_eq!(conversation_look(&paths, "other"), None);
    }

    #[test]
    fn children_and_inline_teammates_do_not_take_over_their_leads_entry() {
        let (_home, paths) = temp_paths();
        let lead = running(1, S1);
        let child = AgentState { palette: Some(0), spawn_tool_use_id: Some("t".into()), ..running(2, S1) };
        let inline = AgentState { palette: Some(1), lead_agent_id: Some(1), ..running(3, S1) };
        let own = AgentState { palette: Some(2), lead_agent_id: Some(1), ..running(4, S2) };
        let store = store_with(vec![lead, child, inline, own]);
        record_conversation_looks(RecordLooks { paths: &paths, agents: store.agents() });
        assert_eq!(conversation_look(&paths, S1).map(|l| l.palette), Some(4));
        assert_eq!(conversation_look(&paths, S2).map(|l| l.palette), Some(2));
        let live = live_sessions(store.agents());
        assert_eq!((live.get(S1), live.get(S2)), (Some(&1), Some(&4)));
    }

    #[test]
    fn only_the_newest_looks_are_kept() {
        let (_home, paths) = temp_paths();
        let old: Map<String, Value> =
            (0..CONVERSATION_LOOKS_MAX).map(|i| (format!("old-{i}"), json!({ "palette": 0, "repeat": 0, "at": i }))).collect();
        write_json_atomic(&paths.conversations_file(), &Value::Object(old)).expect("寫得進去");
        let store = store_with(vec![running(1, S1)]);
        record_conversation_looks_for_seats(RecordSeatLooks { paths: &paths, agents: store.agents(), seats: &json!({ "1": {} }), now: 1_000_000 });
        let looks = read_looks(&paths);
        assert_eq!(looks.len(), CONVERSATION_LOOKS_MAX);
        assert_eq!(looks.keys().next().map(String::as_str), Some(S1));
        assert!(!looks.contains_key("old-0"));
    }

    #[test]
    fn malformed_looks_are_skipped_and_remap_forgets_deleted_characters() {
        let (_home, paths) = temp_paths();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(
            paths.conversations_file(),
            r#"{"a":{"palette":1,"repeat":0,"at":5},"b":{"palette":1.5,"repeat":0},"c":null,"d":{"palette":2,"repeat":3}}"#,
        )
        .expect("寫得進去");
        assert_eq!(read_looks(&paths).keys().collect::<Vec<_>>(), vec!["a", "d"]);
        remap_conversation_looks(&paths, &|palette| (palette != 1).then_some(palette + 10));
        assert_eq!(read_json_file(&paths.conversations_file()).expect("讀得到"), Some(json!({ "d": { "palette": 12, "repeat": 3, "at": 0 } })));
    }

    // ── 清單 ──

    #[test]
    fn each_directory_lists_its_newest_titled_conversations_with_more() {
        let fx = fixture();
        for (i, session) in [S1, S2, S3].iter().enumerate() {
            transcript(&fx, (&fx.work, session, Some(&format!("t{i}")), 100 - i as u64 * 10));
        }
        transcript(&fx, (&fx.work, "44444444-4444-4444-8444-444444444444", None, 1));
        let limits = HashMap::from([(fx.work.path.clone(), 2)]);
        let listed = list(&fx, (std::slice::from_ref(&fx.work), &limits, &HashMap::new()));
        assert_eq!(titles(&listed[0]), vec!["t2", "t1"]);
        assert_eq!(listed[0].more, Some(true));
        let all = list(&fx, (std::slice::from_ref(&fx.work), &HashMap::new(), &HashMap::new()));
        assert_eq!((titles(&all[0]), all[0].more), (vec!["t2", "t1", "t0"], None));
    }

    #[test]
    fn running_sessions_show_their_agent_and_current_look_and_past_ones_their_saved_look() {
        let fx = fixture();
        transcript(&fx, (&fx.work, S1, None, 10));
        transcript(&fx, (&fx.work, S2, Some("past"), 20));
        let store = store_with(vec![AgentState { palette: Some(3), repeat: Some(2), ..running(1, S2) }]);
        record_conversation_looks(RecordLooks { paths: &fx.paths, agents: store.agents() });
        let running_store = store_with(vec![running(7, S1)]);
        let live = live_conversations(running_store.agents());
        let listed = list(&fx, (std::slice::from_ref(&fx.work), &HashMap::new(), &live));
        let conversations = &listed[0].conversations;
        assert_eq!((conversations[0].title.as_str(), conversations[0].agent_id, conversations[0].palette), (NEW_CONVERSATION_TITLE, Some(7), Some(4)));
        assert_eq!((conversations[1].title.as_str(), conversations[1].agent_id, conversations[1].palette, conversations[1].repeat), ("past", None, Some(3), Some(2)));
    }

    #[test]
    fn titles_are_read_once_until_the_transcript_changes() {
        let fx = fixture();
        let path = transcript(&fx, (&fx.work, S1, Some("first"), 50));
        let directories = [fx.work.clone()];
        list(&fx, (&directories, &HashMap::new(), &HashMap::new()));
        list(&fx, (&directories, &HashMap::new(), &HashMap::new()));
        assert_eq!(fx.provider.reads(), 1);
        std::fs::write(&path, "{\"title\":\"second, longer\"}\n").expect("寫得進去");
        let listed = list(&fx, (&directories, &HashMap::new(), &HashMap::new()));
        assert_eq!((titles(&listed[0]), fx.provider.reads()), (vec!["second, longer"], 2));
    }

    #[test]
    fn limits_are_read_within_bounds() {
        let limits = conversation_limits_from(&json!([
            { "directoryPath": "/a", "count": 0 },
            { "directoryPath": "/b", "count": 99999 },
            { "directoryPath": "/c", "count": 7.0 },
            { "directoryPath": "/d", "count": 7.5 },
            { "directoryPath": 3, "count": 7 },
            "junk"
        ]));
        assert_eq!(limits, HashMap::from([("/a".into(), 1), ("/b".into(), CONVERSATIONS_LIMIT_MAX), ("/c".into(), 7)]));
        assert!(conversation_limits_from(&json!({ "a": 1 })).is_empty());
    }

    // ── 搜尋 ──

    #[test]
    fn queries_are_checked_and_clamped() {
        let parse = |value: Value| conversation_query_from(value.as_object().expect("物件"));
        assert_eq!(parse(json!({ "query": "x", "limit": 0 })), Some(ConversationQuery { query: "x".into(), directory_path: None, limit: 1 }));
        assert_eq!(parse(json!({ "query": "x", "limit": 3, "directoryPath": "/p" })).and_then(|q| q.directory_path), Some("/p".into()));
        assert_eq!(parse(json!({ "query": "x", "limit": 3, "directoryPath": null })), None);
        assert_eq!(parse(json!({ "query": "x", "limit": 1.5 })), None);
        assert_eq!(parse(json!({ "limit": 1 })), None);
        let long = "😀".repeat(150);
        assert_eq!(parse(json!({ "query": long, "limit": 1 })).map(|q| q.query.chars().count()), Some(100));
    }

    #[test]
    fn titles_match_every_word_in_any_case() {
        assert!(title_matches(TitleMatch { title: "Fix the Login bug", query: "login  FIX" }));
        assert!(!title_matches(TitleMatch { title: "Fix the Login bug", query: "login crash" }));
        assert!(title_matches(TitleMatch { title: "anything", query: "  " }));
    }

    #[test]
    fn search_finds_matches_newest_first_once_per_session_with_more() {
        let fx = fixture();
        let other_path = fx.paths.home().join("other");
        std::fs::create_dir_all(&other_path).expect("建得了資料夾");
        let other = directory("Other", &other_path);
        transcript(&fx, (&fx.work, S1, Some("login bug"), 30));
        transcript(&fx, (&other, S2, Some("Login page"), 20));
        transcript(&fx, (&fx.work, S3, Some("unrelated"), 10));
        let directories = [fx.work.clone(), other.clone()];
        let search = |query: ConversationQuery| {
            search_conversations(SearchConversations { paths: &fx.paths, provider: &fx.provider, directories: &directories, query: &query, live: &HashMap::new() })
        };
        let found = search(ConversationQuery { query: "login".into(), directory_path: None, limit: 1 });
        assert_eq!(found.results.iter().map(|r| r.directory_name.as_str()).collect::<Vec<_>>(), vec!["Other"]);
        assert!(found.more);
        let all = search(ConversationQuery { query: "login".into(), directory_path: None, limit: 10 });
        assert_eq!((all.results.len(), all.more), (2, false));
        let only_work = search(ConversationQuery { query: "login".into(), directory_path: Some(fx.work.path.clone()), limit: 10 });
        assert_eq!(only_work.results.iter().map(|r| r.conversation.session_id.as_str()).collect::<Vec<_>>(), vec![S1]);
    }

    // ── 接續 ──

    #[test]
    fn resume_needs_a_uuid_a_directory_a_transcript_and_no_running_agent() {
        let fx = fixture();
        transcript(&fx, (&fx.work, S1, Some("t"), 5));
        let store = store_with(vec![]);
        let resume = |message: Value, agents: &Agents| {
            let message = message.as_object().cloned().expect("物件");
            resume_request(ResumeInput { paths: &fx.paths, provider: &fx.provider, agents, message: &message })
        };
        let ok = resume(json!({ "sessionId": S1, "directoryPath": fx.work.path }), store.agents()).expect("可以接續");
        assert_eq!((ok.session_id.as_str(), ok.transcript.exists(), ok.look), (S1, true, None));
        assert!(resume(json!({ "sessionId": "--help", "directoryPath": fx.work.path }), store.agents()).is_err());
        assert!(resume(json!({ "sessionId": S1 }), store.agents()).is_err());
        assert!(resume(json!({ "sessionId": S2, "directoryPath": fx.work.path }), store.agents()).is_err());
        let busy = store_with(vec![running(1, S1)]);
        assert!(resume(json!({ "sessionId": S1, "directoryPath": fx.work.path }), busy.agents()).is_err());
    }

    #[test]
    fn session_ids_are_strict_uuids() {
        assert!(is_session_id(S1));
        assert!(is_session_id(&S1.to_uppercase()));
        for bad in ["", "-x", "11111111-1111-4111-8111-11111111111", "11111111-1111-4111-8111-11111111111g", "../etc"] {
            assert!(!is_session_id(bad), "{bad}");
        }
    }

    // ── 刪除 ──

    #[test]
    fn delete_discards_the_transcript_and_its_folder_forgets_the_look_and_the_list_updates() {
        let fx = fixture();
        let path = transcript(&fx, (&fx.work, S1, Some("doomed"), 10));
        transcript(&fx, (&fx.work, S2, Some("kept"), 20));
        let sub = path.with_extension("");
        std::fs::create_dir_all(sub.join("subagents")).expect("建得了資料夾");
        let store = store_with(vec![AgentState { palette: Some(1), ..running(1, S1) }]);
        record_conversation_looks(RecordLooks { paths: &fx.paths, agents: store.agents() });
        let empty = store_with(vec![]);
        let discarded: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
        let discard = |targets: &[PathBuf]| -> Result<(), String> {
            for target in targets {
                let removed = if target.is_dir() { std::fs::remove_dir_all(target) } else { std::fs::remove_file(target) };
                removed.map_err(|e| e.to_string())?;
            }
            discarded.lock().map_err(|e| e.to_string())?.extend_from_slice(targets);
            Ok(())
        };
        let deleted = delete_conversation(DeleteConversation {
            paths: &fx.paths,
            provider: &fx.provider,
            agents: empty.agents(),
            session_id: S1,
            directory_path: Some(&fx.work.path),
            discard: &discard,
        })
        .expect("刪得掉");
        assert_eq!(deleted.removed, vec![path.clone(), sub.clone()]);
        assert_eq!(*discarded.lock().expect("鎖得到"), vec![path.clone(), sub]);
        assert_eq!(conversation_look(&fx.paths, S1), None);
        let message = conversations_loaded_message(ListConversations {
            paths: &fx.paths,
            provider: &fx.provider,
            directories: std::slice::from_ref(&fx.work),
            limits: &HashMap::new(),
            live: &HashMap::new(),
        });
        let ServerMessage::ConversationsLoaded { directories } = message else { panic!("訊息種類") };
        assert_eq!(titles(&directories[0]), vec!["kept"]);
    }

    #[test]
    fn delete_refuses_bad_ids_running_sessions_and_missing_transcripts_and_falls_back_to_every_project() {
        let fx = fixture();
        let elsewhere = directory("Moved", &fx.paths.home().join("moved"));
        let path = transcript(&fx, (&elsewhere, S1, Some("t"), 5));
        let never = |_: &[PathBuf]| -> Result<(), String> { Err("不該被呼叫".into()) };
        let empty = store_with(vec![]);
        let busy = store_with(vec![running(1, S1)]);
        let delete = |session_id: &str, agents: &Agents, discard: Discard<'_>| {
            delete_conversation(DeleteConversation {
                paths: &fx.paths,
                provider: &fx.provider,
                agents,
                session_id,
                directory_path: Some(&fx.work.path),
                discard,
            })
        };
        assert!(delete("../x", empty.agents(), &never).is_err_and(|e| e.contains("格式")));
        assert!(delete(S1, busy.agents(), &never).is_err_and(|e| e.contains("在跑")));
        assert!(delete(S2, empty.agents(), &never).is_err_and(|e| e.contains("找不到")));
        // 資料夾裡沒有，就到所有專案資料夾找（工坊原本的做法）。
        let keep = |_: &[PathBuf]| -> Result<(), String> { Ok(()) };
        assert_eq!(delete(S1, empty.agents(), &keep).map(|d| d.removed), Ok(vec![path]));
        let failing = |_: &[PathBuf]| -> Result<(), String> { Err("回收筒滿了".into()) };
        assert_eq!(delete(S1, empty.agents(), &failing), Err("回收筒滿了".into()));
    }

    #[test]
    #[ignore = "會真的把暫存檔移到系統的資源回收筒；手動跑：cargo test -p pixel-agents-server move_to_trash -- --ignored"]
    fn move_to_trash_moves_a_real_file() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let file = dir.path().join("pixel-agents-trash-test.jsonl");
        std::fs::write(&file, "{}").expect("寫得進去");
        move_to_trash(std::slice::from_ref(&file)).expect("移得進回收筒");
        assert!(!file.exists());
    }
}
