//! 對話紀錄的監看與掃描：`fileWatcher.ts`（1600 行；本區塊最大的一塊）。
//!
//! 內容（TS 的 export，名字對照）：`startFileWatching`／`readNewLines`（監看一個 agent 的檔案、讀新的行）、
//! `ensureProjectScan`（專案資料夾）、`startExternalSessionScanning`／`scanExternalDir`／`scanGlobalProjectDirs`
//! （外部 session 認領）、`scanForTeammateFiles`／`scanAllTeammateFiles`／`scanTeamConfigsForRemovals`
//! （Agent Teams）、`scanForBackgroundAgentFiles`（背景 agent 的 sidecar）、`adoptExternalSessionFromHook`、
//! `reassignAgentToFile`（/clear 換檔）、`initialReadOffset`、`endedSessionCheck`／`startEndedExternalAgentCheck`、
//! `startStaleExternalAgentCheck`、`isTrackedProjectDir`。TS 的 `setXxx` 依賴注入不需要（直接用 `world` 的欄位）。
//!
//! 監看：notify 監看對話紀錄所在的資料夾（同一個資料夾只監看一次，以引用數管理），事件在 notify 的執行緒上合併，
//! 再排一個工作回 World 讀新的行。沒有 notify 可用（測試用的 World、建立失敗、資料夾還不存在）的 agent 才退回
//! TS 的輪詢（`FILE_WATCHER_POLL_INTERVAL_MS`）。為什麼留哪些輪詢見 [`super`] 的模組說明。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use indexmap::IndexMap;
use notify::Watcher;

use crate::core::agent::{AgentInit, AgentState};
use crate::core::constants::{
    EXTERNAL_ACTIVE_THRESHOLD_MS, EXTERNAL_ENDED_CHECK_INTERVAL_MS, EXTERNAL_SCAN_INTERVAL_MS,
    EXTERNAL_STALE_CHECK_INTERVAL_MS, FILE_WATCHER_POLL_INTERVAL_MS, GLOBAL_SCAN_ACTIVE_MAX_AGE_MS,
    GLOBAL_SCAN_ACTIVE_MIN_SIZE, JSONL_POLL_INTERVAL_MS, PROJECT_SCAN_INTERVAL_MS,
};
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::path_key::{paths_match, to_path_key};
use crate::core::provider::{DiscoverTeammatesRequest, LiveSession, TeammateTranscript};
use crate::core::timers::{
    cancel_permission_timer, cancel_waiting_timer, clear_agent_activity, main_store, StoreLocator, TimerTarget,
};
use crate::core::world::{TimerId, World};

use super::context_usage::{clear_context_usage, seed_context_usage};
use super::dismissal::At;
use super::ended::{confirm_ended, is_session_running, EndedChecks, SessionQuery};
use super::parser::{process_transcript_line, TranscriptLine};
use super::spawns::{classify_spawn, spawn_tool_id_of_task, ClassifySpawn, SpawnClass};
use super::subagents::{self, WatchSubagent, SHADOW_ID_BASE};
use super::{links, runtime};

/// 一次最多讀這麼多位元組（TS 的 `MAX_READ_BYTES`）：巨大的對話紀錄不會一次卡住 World。剩下的排到下一個工作。
const MAX_READ_BYTES: u64 = 64 * 1024;
/// /clear 產生的對話紀錄在檔頭有這段（TS 只看前 8KB）。
const CLEAR_MARKER: &str = "/clear</command-name>";
const CLEAR_MARKER_HEAD_BYTES: u64 = 8192;
/// 等對話紀錄出現：每秒檢查一次（`JSONL_POLL_INTERVAL_MS`），第 10 次還沒有就警告一次（TS 的 `pollCount === 10`）。
const JSONL_MISSING_WARN_POLLS: u64 = 10;
/// 新檔的判斷窗：birthtime 在兩個外部掃描週期內（多留一次漏掉的掃描）就從頭讀（TS 的 `initialReadOffset`）。
const FRESH_FILE_WINDOW_MS: u64 = EXTERNAL_SCAN_INTERVAL_MS * 2;
const JSONL_EXTENSION: &str = ".jsonl";

// ── 監看登記 ──

#[derive(Default)]
pub(crate) struct Watches {
    /// 正在監看的對話紀錄（主 store 與影子 store 的 agent 都在這裡；id 不會重疊，影子從 1_000_000 起）。
    files: IndexMap<AgentId, WatchedFile>,
    /// 等對話紀錄出現的 agent（`watch_transcript_when_present`）。
    pending: IndexMap<AgentId, PendingFile>,
    notify: Option<NotifyState>,
    /// notify 建立失敗過就不再試（每個 agent 都退回輪詢）。
    notify_failed: bool,
    /// 已經排了「接著讀下一段」工作的 agent。每個 agent 同時只留一條讀取鏈：大量積壓還沒讀完時，
    /// 每次 notify 事件或輪詢都再開一條鏈的話，World 的佇列會跟著事件數一直變長，所有 `runtime.call`
    /// （`/ws` 的清單、診斷、開場）都要排在它們後面。
    queued_reads: HashSet<AgentId>,
}

struct WatchedFile {
    path: String,
    locate: StoreLocator,
    /// notify 監看的資料夾（path key）；None＝用輪詢。
    dir: Option<String>,
    poll: Option<TimerId>,
}

struct PendingFile {
    path: String,
    dir: Option<String>,
    poll: Option<TimerId>,
    warn: TimerId,
}

struct NotifyState {
    watcher: notify::RecommendedWatcher,
    /// 資料夾 path key → (路徑, 有幾個檔案在用)。
    dirs: HashMap<String, (PathBuf, usize)>,
}

/// notify 執行緒與 World 之間：累積變動的路徑，同一時間只排一個處理工作（寫入頻繁時合併成一批）。
#[derive(Default)]
struct Inbox {
    paths: Mutex<Vec<PathBuf>>,
    scheduled: AtomicBool,
}

/// 真的在跑的 World 才用 notify；測試用的 World（手動時鐘）用輪詢，讀檔時機才是決定性的。
fn notify_enabled(world: &World) -> bool {
    world.scheduler.tokio_handle().is_some()
}

fn create_notify(world: &World) -> notify::Result<NotifyState> {
    let handle = world.handle();
    let inbox = Arc::new(Inbox::default());
    let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| match result {
        Ok(event) if !matches!(event.kind, notify::EventKind::Access(_)) => {
            if let Ok(mut paths) = inbox.paths.lock() {
                paths.extend(event.paths);
            }
            if !inbox.scheduled.swap(true, Ordering::AcqRel) {
                let inbox = Arc::clone(&inbox);
                // World 停了就沒有要讀的了。
                let _ = handle.exec(move |world| {
                    inbox.scheduled.store(false, Ordering::Release);
                    let paths = inbox.paths.lock().map(|mut paths| std::mem::take(&mut *paths)).unwrap_or_default();
                    on_paths_changed(world, &paths);
                });
            }
        }
        Ok(_) => {}
        Err(error) => eprintln!("[Pixel Agents] Watcher: notify error: {error}"),
    })?;
    Ok(NotifyState { watcher, dirs: HashMap::new() })
}

/// 用 notify 監看這個檔案所在的資料夾；回傳資料夾的 path key。不能用（資料夾不存在、notify 壞了）回 None。
fn watch_dir_of(world: &mut World, file: &str) -> Option<String> {
    if !notify_enabled(world) {
        return None;
    }
    let dir = Path::new(file).parent().filter(|dir| dir.is_dir())?.to_path_buf();
    let key = to_path_key(&dir.to_string_lossy());
    if world.transcript.watches.notify.is_none() && !world.transcript.watches.notify_failed {
        match create_notify(world) {
            Ok(state) => world.transcript.watches.notify = Some(state),
            Err(error) => {
                eprintln!("[Pixel Agents] Watcher: notify unavailable, falling back to polling: {error}");
                world.transcript.watches.notify_failed = true;
            }
        }
    }
    let state = world.transcript.watches.notify.as_mut()?;
    if let Some((_, count)) = state.dirs.get_mut(&key) {
        *count += 1;
        return Some(key);
    }
    match state.watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
        Ok(()) => {
            state.dirs.insert(key.clone(), (dir, 1));
            Some(key)
        }
        Err(error) => {
            eprintln!("[Pixel Agents] Watcher: cannot watch {}, polling instead: {error}", dir.display());
            None
        }
    }
}

fn release_dir(world: &mut World, key: &str) {
    let Some(state) = world.transcript.watches.notify.as_mut() else { return };
    let Some((dir, count)) = state.dirs.get_mut(key) else { return };
    *count -= 1;
    if *count > 0 {
        return;
    }
    if let Err(error) = state.watcher.unwatch(dir) {
        // 資料夾被刪掉時 notify 自己已經停了，unwatch 會失敗；記一行就好。
        eprintln!("[Pixel Agents] Watcher: unwatch {} failed: {error}", dir.display());
    }
    state.dirs.remove(key);
}

/// notify 回報有變動：讀對應 agent 的新行，等待中的對話紀錄出現了就開始監看。
pub(crate) fn on_paths_changed(world: &mut World, paths: &[PathBuf]) {
    let changed: BTreeSet<String> = paths.iter().map(|p| to_path_key(&p.to_string_lossy())).collect();
    let matches = |file: &str| changed.contains(&to_path_key(file));
    let to_read: Vec<(AgentId, StoreLocator)> =
        world.transcript.watches.files.iter().filter(|(_, w)| matches(&w.path)).map(|(id, w)| (*id, w.locate)).collect();
    let appeared: Vec<AgentId> =
        world.transcript.watches.pending.iter().filter(|(_, p)| matches(&p.path)).map(|(id, _)| *id).collect();
    to_read.into_iter().for_each(|(agent_id, locate)| read_new_lines(world, ReadNewLines { agent_id, locate }));
    let appeared: Vec<AgentId> = appeared.into_iter().filter(|id| transcript_exists(world, *id)).collect();
    appeared.into_iter().for_each(|id| transcript_appeared(world, id));
}

fn transcript_exists(world: &World, id: AgentId) -> bool {
    world.transcript.watches.pending.get(&id).is_some_and(|p| Path::new(&p.path).exists())
}

#[derive(Clone, Copy)]
pub struct WatchTranscript<'a> {
    pub agent_id: AgentId,
    pub path: &'a Path,
    pub locate: StoreLocator,
}

/// 開始監看一個 agent 的對話紀錄（之後從 `file_offset` 讀起）。跟 TS 一樣不會立刻讀：要讀的呼叫端自己接著呼叫
/// [`read_new_lines`]。主 store 的 agent 先從檔尾補上 context 量表（認領、還原的 agent 從檔尾開始讀，不然要等
/// 下一輪才有量表）。
pub fn start_file_watching(world: &mut World, watch: WatchTranscript<'_>) {
    let agent_id = watch.agent_id;
    if agent_id < SHADOW_ID_BASE {
        seed_context_usage(world, agent_id);
    }
    stop_file_watching(world, agent_id);
    let path = watch.path.to_string_lossy().into_owned();
    let dir = watch_dir_of(world, &path);
    let locate = watch.locate;
    let poll = dir.is_none().then(|| {
        world.scheduler.every(FILE_WATCHER_POLL_INTERVAL_MS, move |world| {
            if !locate(world).0.has(agent_id) {
                stop_file_watching(world, agent_id);
                return;
            }
            read_new_lines(world, ReadNewLines { agent_id, locate });
        })
    });
    world.transcript.watches.files.insert(agent_id, WatchedFile { path, locate, dir, poll });
}

/// 停止監看（agent 被移除、換檔）。也取消「等對話紀錄出現」。
pub(crate) fn stop_file_watching(world: &mut World, agent_id: AgentId) {
    if let Some(watched) = world.transcript.watches.files.shift_remove(&agent_id) {
        if let Some(poll) = watched.poll {
            world.scheduler.cancel(poll);
        }
        if let Some(dir) = watched.dir {
            release_dir(world, &dir);
        }
    }
    stop_pending(world, agent_id);
}

fn stop_pending(world: &mut World, agent_id: AgentId) {
    let Some(pending) = world.transcript.watches.pending.shift_remove(&agent_id) else { return };
    if let Some(poll) = pending.poll {
        world.scheduler.cancel(poll);
    }
    world.scheduler.cancel(pending.warn);
    if let Some(dir) = pending.dir {
        release_dir(world, &dir);
    }
}

#[cfg(test)]
pub(crate) fn is_watched(world: &World, agent_id: AgentId) -> bool {
    world.transcript.watches.files.contains_key(&agent_id)
}

/// `startJsonlPoll`：等 launcher 開的 agent 的對話紀錄出現。已經在了就直接開始。
pub(crate) fn watch_when_present(world: &mut World, agent_id: AgentId) {
    let Some(path) = world.store.get(agent_id).map(|a| a.jsonl_file.clone()) else { return };
    stop_pending(world, agent_id);
    if Path::new(&path).exists() {
        transcript_found(world, agent_id, &path);
        return;
    }
    let dir = watch_dir_of(world, &path);
    // 資料夾還不存在（Claude 第一次寫入才建）或沒有 notify：照 TS 每秒看一次。
    let poll = dir.is_none().then(|| {
        world.scheduler.every(JSONL_POLL_INTERVAL_MS, move |world| {
            if !world.store.has(agent_id) {
                stop_pending(world, agent_id);
                return;
            }
            if transcript_exists(world, agent_id) {
                transcript_appeared(world, agent_id);
            }
        })
    });
    let warn_path = path.clone();
    let warn = world.scheduler.after(JSONL_POLL_INTERVAL_MS * JSONL_MISSING_WARN_POLLS, move |world| {
        if world.transcript.watches.pending.contains_key(&agent_id) {
            eprintln!(
                "[Pixel Agents] Terminal: Agent {agent_id} - JSONL not found after 10s. Expected: {warn_path}"
            );
        }
    });
    world.transcript.watches.pending.insert(agent_id, PendingFile { path, dir, poll, warn });
}

fn transcript_appeared(world: &mut World, agent_id: AgentId) {
    let Some(path) = world.transcript.watches.pending.get(&agent_id).map(|p| p.path.clone()) else { return };
    stop_pending(world, agent_id);
    // 等待期間 agent 可能已經被關掉。
    if !world.store.has(agent_id) {
        return;
    }
    transcript_found(world, agent_id, &path);
}

fn transcript_found(world: &mut World, agent_id: AgentId, path: &str) {
    eprintln!("[Pixel Agents] Terminal: Agent {agent_id} - found JSONL {}", file_name(path));
    start_file_watching(world, WatchTranscript { agent_id, path: Path::new(path), locate: main_store });
    // TS 在下一次 500ms 輪詢才讀；notify 不一定還會有事件，所以這裡直接讀一次。
    read_new_lines(world, ReadNewLines { agent_id, locate: main_store });
}

// ── 讀新的行 ──

#[derive(Clone, Copy)]
pub struct ReadNewLines {
    pub agent_id: AgentId,
    pub locate: StoreLocator,
}

/// 讀檔的純計算：把新讀到的位元組接在殘行後面，切出完整的行（解碼成 UTF-8），回傳（完整的行、新的殘行）。
pub(crate) fn split_lines(buffer: &[u8], chunk: &[u8]) -> (Vec<String>, Vec<u8>) {
    let joined: Vec<u8> = buffer.iter().chain(chunk).copied().collect();
    let mut pieces: Vec<&[u8]> = joined.split(|b| *b == b'\n').collect();
    let rest = pieces.pop().unwrap_or_default().to_vec();
    let lines = pieces.into_iter().map(|piece| String::from_utf8_lossy(piece).into_owned()).collect();
    (lines, rest)
}

struct Chunk {
    bytes: Vec<u8>,
    /// 讀完這段之後檔案還有沒讀到的。
    more: bool,
    /// 檔案比上次讀到的位置短（截斷或換檔）：從頭讀。
    restarted: bool,
}

fn read_chunk(path: &str, offset: u64) -> std::io::Result<Option<Chunk>> {
    let size = fs::metadata(path)?.len();
    let restarted = size < offset;
    let start = if restarted { 0 } else { offset };
    if size <= start {
        return Ok(None);
    }
    let length = (size - start).min(MAX_READ_BYTES);
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut bytes)?;
    Ok(Some(Chunk { more: start + (bytes.len() as u64) < size, bytes, restarted }))
}

/// 從 `file_offset` 讀新的位元組，湊成完整的行交給 `parser::process_transcript_line`。
/// 一次最多 `MAX_READ_BYTES`，還有剩就排一個工作接著讀。已經排了接著讀的工作時什麼都不做：
/// 那個工作從同一個 offset 讀到檔尾，這次的新資料不會漏。
pub fn read_new_lines(world: &mut World, read: ReadNewLines) {
    if world.transcript.watches.queued_reads.contains(&read.agent_id) {
        return;
    }
    read_chunk_now(world, read);
}

/// 排好的「接著讀」工作：先放掉這個 agent 的鏈，再讀下一段（還有剩會再排一個）。
fn continue_reading(world: &mut World, read: ReadNewLines) {
    world.transcript.watches.queued_reads.remove(&read.agent_id);
    read_chunk_now(world, read);
}

fn read_chunk_now(world: &mut World, read: ReadNewLines) {
    let ReadNewLines { agent_id, locate } = read;
    let Some((path, offset)) = locate(world).0.get(agent_id).map(|a| (a.jsonl_file.clone(), a.file_offset)) else { return };
    if path.is_empty() {
        return;
    }
    let chunk = match read_chunk(&path, offset) {
        Ok(Some(chunk)) => chunk,
        Ok(None) => return,
        // hook 先認領的 agent，對話紀錄可能還沒建立。
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            eprintln!("[Pixel Agents] Watcher: Agent {agent_id} - read error: {error}");
            return;
        }
    };
    let Some(lines) = take_lines(world, TakeLines { agent_id, locate, chunk: &chunk }) else { return };
    if lines.iter().any(|line| !line.trim().is_empty()) {
        data_arrived(world, TimerTarget { agent_id, locate });
    }
    lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .for_each(|line| process_transcript_line(world, TranscriptLine { agent_id, line, locate }));
    // World 停了就沒有要讀的了（exec 失敗時也不留記號：不會再有工作來清它）。
    if chunk.more && world.handle().exec(move |world| continue_reading(world, ReadNewLines { agent_id, locate })).is_ok() {
        world.transcript.watches.queued_reads.insert(agent_id);
    }
    if agent_id >= SHADOW_ID_BASE {
        subagents::flush(world);
    }
}

struct TakeLines<'a> {
    agent_id: AgentId,
    locate: StoreLocator,
    chunk: &'a Chunk,
}

/// 更新 offset 與殘行，回傳完整的行。
fn take_lines(world: &mut World, take: TakeLines<'_>) -> Option<Vec<String>> {
    let agent = (take.locate)(world).0.get_mut(take.agent_id)?;
    if take.chunk.restarted {
        eprintln!("[Pixel Agents] Watcher: Agent {} - transcript shrank, reading it from the start", take.agent_id);
        agent.file_offset = 0;
        agent.line_buffer.clear();
    }
    agent.file_offset += take.chunk.bytes.len() as u64;
    let (lines, rest) = split_lines(&agent.line_buffer, &take.chunk.bytes);
    agent.line_buffer = rest;
    Some(lines)
}

/// 有新資料＝agent 還在動：取消計時器。hook 開著時不清允許狀態（hook 明確說了在等允許，只有新的提示或
/// tool_result 能清）。
fn data_arrived(world: &mut World, target: TimerTarget) {
    cancel_waiting_timer(world, target);
    cancel_permission_timer(world, target);
    let (store, _) = (target.locate)(world);
    let (agents, bus) = store.parts_mut();
    let Some(agent) = agents.get_mut(target.agent_id) else { return };
    if agent.permission_sent && !agent.hook_delivered && agent.lead_agent_id.is_none() {
        agent.permission_sent = false;
        bus.broadcast(ServerMessage::AgentToolPermissionClear { id: target.agent_id });
    }
}

// ── 檔案小工具 ──

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// 檔名去掉 `.jsonl`（session id）。
pub(crate) fn session_id_of(path: &str) -> String {
    let name = file_name(path);
    name.strip_suffix(JSONL_EXTENSION).map(str::to_owned).unwrap_or(name)
}

fn millis(time: std::io::Result<std::time::SystemTime>) -> Option<u64> {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64)
}

pub(crate) fn mtime_ms(path: &str) -> Option<u64> {
    fs::metadata(path).ok().and_then(|m| millis(m.modified()))
}

/// 資料夾裡的 `.jsonl`（完整路徑，依名稱排序）；讀不到回 None。
fn jsonl_files_in(dir: &str) -> Option<Vec<String>> {
    jsonl_files_of_sessions(SessionFiles { dir, sessions: None })
}

struct SessionFiles<'a> {
    dir: &'a str,
    /// 只要這些 session 的對話紀錄（檔名去掉 `.jsonl`）；None＝全部。
    sessions: Option<&'a BTreeSet<String>>,
}

/// [`jsonl_files_in`] 加上「只要指定 session」的篩選：不要的檔案連路徑都不組（全域掃描每 3 秒會列過所有專案資料夾）。
fn jsonl_files_of_sessions(request: SessionFiles<'_>) -> Option<Vec<String>> {
    let mut files: Vec<String> = fs::read_dir(request.dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let session_id = name.strip_suffix(JSONL_EXTENSION)?;
            request
                .sessions
                .is_none_or(|sessions| sessions.contains(session_id))
                .then(|| Path::new(request.dir).join(name.as_ref()).to_string_lossy().into_owned())
        })
        .collect();
    files.sort();
    Some(files)
}

fn has_clear_marker(path: &str) -> std::io::Result<bool> {
    let mut head = Vec::new();
    File::open(path)?.take(CLEAR_MARKER_HEAD_BYTES).read_to_end(&mut head)?;
    Ok(String::from_utf8_lossy(&head).contains(CLEAR_MARKER))
}

fn is_tracked_by_agent(world: &World, file: &str) -> bool {
    world.store.agents().values().any(|agent| paths_match(&agent.jsonl_file, file))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileAge {
    /// 建立時間（ms）；檔案系統不記錄時是 None（當作很舊）。
    pub born_at: Option<u64>,
    pub size: u64,
    pub now: u64,
}

/// 新檔（建立時間在 `FRESH_FILE_WINDOW_MS` 內）從頭讀，舊檔（接續的 session、使用者早就開著的）從檔尾讀。
pub(crate) fn initial_offset_for(age: FileAge) -> u64 {
    let is_fresh = age.born_at.filter(|born| *born > 0).is_some_and(|born| age.now.saturating_sub(born) <= FRESH_FILE_WINDOW_MS);
    if is_fresh {
        0
    } else {
        age.size
    }
}

/// `initialReadOffset`：檔案還不存在就從頭讀。
pub(crate) fn initial_read_offset(world: &World, path: &str) -> u64 {
    let Ok(meta) = fs::metadata(path) else { return 0 };
    initial_offset_for(FileAge { born_at: millis(meta.created()), size: meta.len(), now: world.scheduler.now_ms() })
}

/// 專案資料夾是否有被追蹤（專案掃描登記過的資料夾，Windows 不分大小寫）。
pub fn is_tracked_project_dir(world: &World, dir: &Path) -> bool {
    let dir = dir.to_string_lossy();
    let tracked = &world.transcript.tracked_project_dirs;
    tracked.contains(dir.as_ref()) || tracked.iter().any(|t| paths_match(t, &dir))
}

/// Claude 專案資料夾名稱 → 可讀的資料夾名：去掉開頭的 `-`，取最後一段（`-home-me-app` → `app`）。
pub(crate) fn directory_name_from_project_dir(dir_name: &str) -> String {
    let last = dir_name.trim_start_matches('-').rsplit('-').next().unwrap_or("");
    if last.is_empty() {
        dir_name.to_owned()
    } else {
        last.to_owned()
    }
}

// ── 專案掃描（1s）──

/// `ensureProjectScan`：種下資料夾裡現有的對話紀錄（記下修改時間，之後變了＝被 --resume），登記資料夾，
/// 共用的 1 秒計時器只開一次。
pub(crate) fn ensure_project_scan(world: &mut World, project_dir: &str) {
    jsonl_files_in(project_dir).unwrap_or_default().iter().for_each(|file| {
        world.transcript.known_jsonl_files.insert(file);
        if let Some(mtime) = mtime_ms(file) {
            world.transcript.dismissal.seed_mtime(At { path: Path::new(file), now: mtime });
        }
    });
    world.transcript.tracked_project_dirs.insert(project_dir.to_owned());
    if world.transcript.scans.project.is_some() {
        return;
    }
    let timer = world.scheduler.every(PROJECT_SCAN_INTERVAL_MS, project_scan_tick);
    world.transcript.scans.project = Some(timer);
}

/// 隊友掃描在 hooks 開關兩種模式都跑（SubagentStart 會立刻掃，這是 hook 漏掉時的後備）；團隊設定是成員的權威來源。
/// TS 接著在 hooks 關閉時跑 `scanForNewJsonlFiles`，但那是 VS Code 的終端機認領，standalone 沒有終端機轉接器，不做。
fn project_scan_tick(world: &mut World) {
    scan_all_teammate_files(world);
    scan_team_configs_for_removals(world)
        .into_iter()
        .for_each(|teammate_id| runtime::remove_teammate(world, runtime::RemoveTeammate { teammate_id, source: "team-config" }));
}

// ── 隊友與背景 agent ──

/// 掃描已確認是 lead 的 agent 的隊友對話紀錄。沒有 teamName 的只看背景 agent（以 live spawn 的 tool id 把關），
/// 不然團隊功能關閉時會把一般子 agent 的檔案誤認成隊友。
pub(crate) fn scan_all_teammate_files(world: &mut World) {
    let leads: Vec<AgentId> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| a.lead_agent_id.is_none() && !a.session_id.is_empty() && !a.project_dir.is_empty())
        .map(|(id, _)| id)
        .collect();
    leads.into_iter().for_each(|lead_id| {
        scan_for_background_agent_files(world, lead_id);
        let Some(lead) = world.store.get(lead_id) else { return };
        if lead.team_name.as_deref().unwrap_or("").is_empty() {
            return;
        }
        let scan = TeammateScan { project_dir: lead.project_dir.clone(), session_id: lead.session_id.clone(), parent_id: lead_id };
        scan_for_teammate_files(world, &scan);
    });
}

/// lead 的 live spawn：背景 spawn（tool_result 之後還活著，直到完成通知）加上還開著的前景 spawn 工具。
fn live_spawn_tool_ids(world: &World, lead: &AgentState) -> BTreeSet<String> {
    let subagent_tools = world.provider.subagent_tool_names();
    lead.background_spawns
        .keys()
        .cloned()
        .chain(
            lead.active_tool_ids
                .iter()
                .filter(|id| lead.active_tool_names.get(*id).is_some_and(|name| subagent_tools.contains(name)))
                .cloned(),
        )
        .collect()
}

/// 對話紀錄跑在哪個 live spawn 底下：自己 spawn 的，或（用 SendMessage 喚回的 agent）以 task id 找到的那次呼叫。
fn live_spawn_tool_id_of(lead: &AgentState, live: &BTreeSet<String>, entry: &TeammateTranscript) -> Option<String> {
    if let Some(tool_use_id) = entry.tool_use_id.as_ref().filter(|id| !id.is_empty() && live.contains(*id)) {
        return Some(tool_use_id.clone());
    }
    entry
        .task_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .and_then(|task_id| spawn_tool_id_of_task(&lead.background_spawns, task_id))
        .map(str::to_owned)
}

pub(crate) struct TeammateScan {
    pub project_dir: String,
    pub session_id: String,
    pub parent_id: AgentId,
}

/// `scanForTeammateFiles`：每個隊友一個獨立的 agent。同一個 lead 底下同名的改指到新檔（Claude 重開隊友會換檔）。
pub(crate) fn scan_for_teammate_files(world: &mut World, scan: &TeammateScan) {
    let provider = world.provider.clone();
    let Some(team) = provider.team() else { return };
    let parent = world.store.get(scan.parent_id).cloned();
    let teammates = team.discover_teammates(&DiscoverTeammatesRequest {
        project_dir: Path::new(&scan.project_dir),
        lead_session_id: &scan.session_id,
        team_name: parent.as_ref().and_then(|p| p.team_name.as_deref()),
    });
    let parent_live = parent.as_ref().map(|p| live_spawn_tool_ids(world, p));
    teammates.into_iter().for_each(|teammate| {
        // live spawn 的 sidecar 歸背景 agent 的流程（依名字分類）；這裡接走會跟分類搶，多出一個假隊友。
        if let (Some(parent), Some(live)) = (&parent, &parent_live) {
            if live_spawn_tool_id_of(parent, live, &teammate).is_some() {
                return;
            }
        }
        let file = teammate.jsonl_path.to_string_lossy().into_owned();
        if world.transcript.known_teammate_files.contains(&file) {
            return;
        }
        if subagents::is_watching(world, &teammate.jsonl_path) || is_tracked_by_agent(world, &file) {
            return;
        }
        world.transcript.known_teammate_files.insert(&file);
        adopt_teammate(world, AdoptTeammate { scan, parent: parent.as_ref(), teammate: &teammate, file: &file });
    });
}

struct AdoptTeammate<'a> {
    scan: &'a TeammateScan,
    parent: Option<&'a AgentState>,
    teammate: &'a TeammateTranscript,
    file: &'a str,
}

fn adopt_teammate(world: &mut World, adopt: AdoptTeammate<'_>) {
    let AdoptTeammate { scan, parent, teammate, file } = adopt;
    let now = world.scheduler.now_ms();
    let own_session = teammate.session_id.clone().filter(|s| !s.is_empty());
    let existing = world
        .store
        .agents()
        .iter()
        .find(|(_, a)| a.lead_agent_id == Some(scan.parent_id) && a.agent_name.as_deref() == Some(teammate.teammate_name.as_str()))
        .map(|(id, _)| id);
    if let Some(existing_id) = existing {
        eprintln!(
            "[Pixel Agents] Teammate \"{}\" already exists (Agent {existing_id}), reassigning to {}",
            teammate.teammate_name,
            file_name(file)
        );
        stop_file_watching(world, existing_id);
        let register = world.store.get_mut(existing_id).and_then(|agent| {
            agent.jsonl_file = file.to_owned();
            agent.file_offset = 0;
            agent.line_buffer.clear();
            agent.last_data_at = now;
            agent.lines_processed = 0;
            agent.is_waiting = false;
            agent.usage_limit = None;
            agent.team_uses_tmux = parent.and_then(|p| p.team_uses_tmux);
            let changed = own_session.as_ref().filter(|own| **own != agent.session_id)?;
            agent.session_id = changed.clone();
            Some(changed.clone())
        });
        if let Some(session_id) = register {
            links::register_session(world, &session_id, existing_id);
        }
        start_file_watching(world, WatchTranscript { agent_id: existing_id, path: Path::new(file), locate: main_store });
        read_new_lines(world, ReadNewLines { agent_id: existing_id, locate: main_store });
        return;
    }

    let id = next_agent_id(world);
    // 從頭讀：隊友的對話紀錄通常很小，要完整的工具歷史。新式隊友有自己的 session id，inline 隊友跟 lead 共用。
    // hookDelivered 保持 false：隊友要靠對話紀錄追蹤工具；允許詢問由 lead 的 hook 轉來。
    let mut agent = AgentState {
        last_data_at: now,
        agent_name: Some(teammate.teammate_name.clone()),
        lead_agent_id: Some(scan.parent_id),
        team_name: parent.and_then(|p| p.team_name.clone()),
        team_uses_tmux: parent.and_then(|p| p.team_uses_tmux),
        ..AgentState::new(AgentInit {
            id,
            session_id: own_session.clone().unwrap_or_else(|| scan.session_id.clone()),
            project_dir: scan.project_dir.clone(),
            jsonl_file: file.to_owned(),
            is_external: true,
        })
    };
    copy_or_assign_look(world, CopyLook { agent: &mut agent, lead: parent });
    world.store.insert(agent);
    world.store.persist();
    eprintln!(
        "[Pixel Agents] Teammate detected: \"{}\" (Agent {id}) for parent Agent {} ({})",
        teammate.teammate_name,
        scan.parent_id,
        file_name(file)
    );
    // 有自己 session 的隊友登記路由；inline 隊友跟 lead 共用 session，登記會把 lead 擠掉。
    if let Some(session_id) = own_session {
        links::register_session(world, &session_id, id);
    }
    start_file_watching(world, WatchTranscript { agent_id: id, path: Path::new(file), locate: main_store });
    read_new_lines(world, ReadNewLines { agent_id: id, locate: main_store });
}

struct CopyLook<'a> {
    agent: &'a mut AgentState,
    lead: Option<&'a AgentState>,
}

/// 隊友穿 lead 的外觀（repeat 沒有就 0）；lead 沒有外觀才分配。
fn copy_or_assign_look(world: &mut World, copy: CopyLook<'_>) {
    match copy.lead.and_then(|lead| lead.palette.map(|palette| (palette, lead.repeat))) {
        Some((palette, repeat)) => {
            copy.agent.palette = Some(palette);
            copy.agent.repeat = Some(repeat.unwrap_or(0));
        }
        None => links::assign_palette(world, copy.agent),
    }
}

fn next_agent_id(world: &mut World) -> AgentId {
    let id = world.store.next_agent_id;
    world.store.next_agent_id += 1;
    id
}

/// `scanForBackgroundAgentFiles`：lead 的 live spawn 的 sidecar 依名字分類。有名字＝隊友（自己的角色，lead 變成
/// 衍生團隊的 LEAD，但不設 teamName，團隊設定的輪詢不會碰它）；沒名字＝子 agent（在影子 store 監看）。
pub(crate) fn scan_for_background_agent_files(world: &mut World, lead_id: AgentId) {
    let provider = world.provider.clone();
    let Some(team) = provider.team() else { return };
    let Some(lead) = world.store.get(lead_id).cloned() else { return };
    if lead.session_id.is_empty() || lead.project_dir.is_empty() {
        return;
    }
    let live = live_spawn_tool_ids(world, &lead);
    if live.is_empty() {
        return;
    }
    let entries = team.discover_teammates(&DiscoverTeammatesRequest {
        project_dir: Path::new(&lead.project_dir),
        lead_session_id: &lead.session_id,
        team_name: None,
    });
    entries.into_iter().for_each(|sidecar| {
        let Some(spawn_tool_id) = live_spawn_tool_id_of(&lead, &live, &sidecar) else { return };
        let file = sidecar.jsonl_path.to_string_lossy().into_owned();
        if subagents::is_watching(world, &sidecar.jsonl_path) || is_tracked_by_agent(world, &file) {
            return;
        }
        // 分類看的是 lead 現在的狀態（前一個 sidecar 可能剛把它標成 LEAD）。
        let Some(current_lead) = world.store.get(lead_id).cloned() else { return };
        let named = sidecar.name.as_deref().is_some_and(|n| !n.is_empty());
        match classify_spawn(ClassifySpawn { lead: &current_lead, spawn_tool_id: &spawn_tool_id, named }) {
            SpawnClass::Wait => {}
            SpawnClass::Subagent => subagents::watch_subagent(
                world,
                WatchSubagent { lead_id, jsonl_path: &sidecar.jsonl_path, tool_use_id: &spawn_tool_id },
            ),
            SpawnClass::Teammate => {
                adopt_background_teammate(world, BackgroundTeammate { lead: &current_lead, sidecar: &sidecar, spawn_tool_id: &spawn_tool_id })
            }
        }
    });
}

struct BackgroundTeammate<'a> {
    lead: &'a AgentState,
    sidecar: &'a TeammateTranscript,
    spawn_tool_id: &'a str,
}

fn adopt_background_teammate(world: &mut World, adopt: BackgroundTeammate<'_>) {
    let BackgroundTeammate { lead, sidecar, spawn_tool_id } = adopt;
    let lead_id = lead.id;
    let id = next_agent_id(world);
    let file = sidecar.jsonl_path.to_string_lossy().into_owned();
    // 同一個程序：跟 lead 共用 session（像 inline 隊友），絕不登記路由（會把 lead 擠掉）。
    let mut agent = AgentState {
        last_data_at: world.scheduler.now_ms(),
        agent_name: sidecar.name.clone(),
        lead_agent_id: Some(lead_id),
        spawn_tool_use_id: Some(spawn_tool_id.to_owned()),
        ..AgentState::new(AgentInit {
            id,
            session_id: lead.session_id.clone(),
            project_dir: lead.project_dir.clone(),
            jsonl_file: file.clone(),
            is_external: true,
        })
    };
    copy_or_assign_look(world, CopyLook { agent: &mut agent, lead: Some(lead) });
    let agent_name = agent.agent_name.clone().unwrap_or_default();
    world.store.insert(agent);
    // 衍生團隊：產生有名字的 agent 就讓產生者變成 LEAD（故意不設 teamName）。
    let (agents, bus) = world.store.parts_mut();
    if let Some(lead) = agents.get_mut(lead_id).filter(|lead| lead.is_team_lead != Some(true)) {
        lead.is_team_lead = Some(true);
        bus.broadcast(ServerMessage::AgentTeamInfo {
            id: lead_id,
            team_name: lead.team_name.clone(),
            agent_name: lead.agent_name.clone(),
            is_team_lead: Some(true),
            lead_agent_id: lead.lead_agent_id,
            team_uses_tmux: None,
        });
    }
    world.store.persist();
    eprintln!(
        "[Pixel Agents] Background teammate detected: \"{agent_name}\" (Agent {id}) for lead Agent {lead_id} ({})",
        file_name(&file)
    );
    // 暫時的子角色被這個真角色取代。
    world.store.broadcast(ServerMessage::SubagentClear { id: lead_id, parent_tool_id: spawn_tool_id.to_owned() });
    start_file_watching(world, WatchTranscript { agent_id: id, path: &sidecar.jsonl_path, locate: main_store });
    read_new_lines(world, ReadNewLines { agent_id: id, locate: main_store });
}

/// `scanTeamConfigsForRemovals`：團隊設定沒有列出的隊友（或團隊解散）要移除。tmux 隊友、沒有 teamName 的不看。
pub(crate) fn scan_team_configs_for_removals(world: &World) -> Vec<AgentId> {
    let Some(team) = world.provider.team() else { return Vec::new() };
    let by_team: IndexMap<String, Vec<(AgentId, Option<String>)>> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| a.lead_agent_id.is_some() && a.team_uses_tmux != Some(true))
        .filter_map(|(id, a)| a.team_name.clone().filter(|t| !t.is_empty()).map(|t| (t, (id, a.agent_name.clone()))))
        .fold(IndexMap::new(), |mut by_team, (team_name, member)| {
            by_team.entry(team_name).or_insert_with(Vec::new).push(member);
            by_team
        });
    by_team
        .into_iter()
        .flat_map(|(team_name, members)| {
            let names = team.team_members(&team_name);
            members.into_iter().filter_map(move |(id, agent_name)| match &names {
                None => Some(id),
                Some(names) => agent_name.filter(|n| !n.is_empty() && !names.contains(n)).map(|_| id),
            })
        })
        .collect()
}

// ── 外部 session ──

pub(crate) struct HookAdoption<'a> {
    pub session_id: &'a str,
    pub transcript_path: Option<&'a Path>,
    pub cwd: &'a Path,
}

/// `adoptExternalSessionFromHook`：hook 收到不認得的 session。有對話紀錄就監看它；沒有（只有 hook 的提供者）就建一個
/// 狀態全靠 hook 的 agent。
pub(crate) fn adopt_external_session_from_hook(world: &mut World, adoption: HookAdoption<'_>) {
    let now = world.scheduler.now_ms();
    let Some(transcript) = adoption.transcript_path else {
        adopt_hooks_only_session(world, &adoption);
        return;
    };
    let file = transcript.to_string_lossy().into_owned();
    if is_tracked_by_agent(world, &file) {
        return;
    }
    // 不看 known：hook 證明這是真的 session，啟動時種下的檔案之後也可能變成活的。
    let dismissal = &mut world.transcript.dismissal;
    if dismissal.is_dismissed(At { path: transcript, now }) || dismissal.is_permanently_dismissed(transcript) {
        return;
    }
    world.transcript.known_jsonl_files.insert(&file);
    let project_dir = transcript.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let directory_name = directory_name_from_project_dir(&file_name(&project_dir));
    let id = adopt_external_session(world, AdoptSession { jsonl_file: &file, project_dir: &project_dir, directory_name: Some(directory_name) });
    let Some(agent) = world.store.get_mut(id) else { return };
    eprintln!(
        "[Pixel Agents] Hook: Agent {id} - detected external session {}{}",
        file_name(&file),
        agent.directory_name.as_ref().map(|d| format!(" ({d})")).unwrap_or_default()
    );
    agent.session_id = adoption.session_id.to_owned();
    agent.hook_delivered = true;
    let session_id = agent.session_id.clone();
    links::register_session(world, &session_id, id);
}

fn adopt_hooks_only_session(world: &mut World, adoption: &HookAdoption<'_>) {
    let id = next_agent_id(world);
    let cwd = adoption.cwd.to_string_lossy().into_owned();
    let directory_name = adoption.cwd.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty());
    let mut agent = AgentState {
        hook_delivered: true,
        hooks_only: true,
        last_data_at: world.scheduler.now_ms(),
        directory_name: directory_name.clone(),
        ..AgentState::new(AgentInit {
            id,
            session_id: adoption.session_id.to_owned(),
            project_dir: cwd,
            jsonl_file: String::new(),
            is_external: true,
        })
    };
    links::assign_palette(world, &mut agent);
    world.store.insert(agent);
    world.store.persist();
    eprintln!(
        "[Pixel Agents] Hook: Agent {id} - detected hooks-only external session{}",
        directory_name.map(|d| format!(" ({d})")).unwrap_or_default()
    );
    links::register_session(world, adoption.session_id, id);
}

struct AdoptSession<'a> {
    jsonl_file: &'a str,
    project_dir: &'a str,
    directory_name: Option<String>,
}

/// `adoptExternalSession`：建 agent、分配外觀、存檔、開始監看並讀一次。回傳新 agent 的 id。
fn adopt_external_session(world: &mut World, adopt: AdoptSession<'_>) -> AgentId {
    let id = next_agent_id(world);
    let file_offset = initial_read_offset(world, adopt.jsonl_file);
    let mut agent = AgentState {
        file_offset,
        last_data_at: world.scheduler.now_ms(),
        directory_name: adopt.directory_name,
        ..AgentState::new(AgentInit {
            id,
            session_id: session_id_of(adopt.jsonl_file),
            project_dir: adopt.project_dir.to_owned(),
            jsonl_file: adopt.jsonl_file.to_owned(),
            is_external: true,
        })
    };
    links::assign_palette(world, &mut agent);
    world.store.insert(agent);
    world.store.persist();
    start_file_watching(world, WatchTranscript { agent_id: id, path: Path::new(adopt.jsonl_file), locate: main_store });
    read_new_lines(world, ReadNewLines { agent_id: id, locate: main_store });
    id
}

/// 外部 session 掃描（3s），hooks 開關兩種模式都跑：不是每個寫對話紀錄的程式都送 hook。
pub(crate) fn start_external_session_scanning(world: &mut World) {
    if world.transcript.scans.external.is_some() {
        return;
    }
    let timer = world.scheduler.every(EXTERNAL_SCAN_INTERVAL_MS, |world| {
        let dirs: Vec<String> = world.transcript.tracked_project_dirs.iter().cloned().collect();
        dirs.iter().for_each(|dir| scan_external_dir(world, dir));
        if world.transcript.settings.watch_all_sessions {
            scan_global_project_dirs(world);
        }
    });
    world.transcript.scans.external = Some(timer);
}

/// 「這個 session 還在跑嗎」：提供者沒有記錄（舊版 CLI）時回 None＝不檢查。同一次掃描只讀一次。
struct RunningCheck {
    running: Option<Option<BTreeSet<String>>>,
}

impl RunningCheck {
    fn new() -> Self {
        Self { running: None }
    }

    /// 還在跑的 session id；None＝提供者沒有記錄。
    fn sessions(&mut self, world: &World) -> Option<&BTreeSet<String>> {
        self.running
            .get_or_insert_with(|| world.provider.live_sessions().map(|live| live.into_iter().map(|s| s.session_id).collect()))
            .as_ref()
    }

    fn is_running(&mut self, world: &World, session_id: &str) -> bool {
        self.sessions(world).is_none_or(|running| running.contains(session_id))
    }
}

/// `scanExternalDir`：一個專案資料夾裡新的外部 session。
pub(crate) fn scan_external_dir(world: &mut World, project_dir: &str) {
    let Some(files) = jsonl_files_in(project_dir) else { return };
    let now = world.scheduler.now_ms();
    // 內部 agent 還在等自己的對話紀錄（可能做了 /resume）：這輪什麼都不認領，免得把它的檔案搶走。
    let has_orphaned_internal = world
        .store
        .agents()
        .values()
        .any(|a| !a.is_external && paths_match(&a.project_dir, project_dir) && fs::metadata(&a.jsonl_file).is_err());
    // SessionEnd(clear/resume) 之後、SessionStart 換檔之前：不要搶走替代的檔案。
    let has_pending_reassignment =
        world.store.agents().values().any(|a| a.pending_clear && paths_match(&a.project_dir, project_dir));
    if has_orphaned_internal || has_pending_reassignment {
        return;
    }
    let mut running = RunningCheck::new();
    files.iter().for_each(|file| {
        if should_adopt_external(world, ExternalCandidate { file, now, running: &mut running }) {
            world.transcript.known_jsonl_files.insert(file);
            eprintln!("[Pixel Agents] Watcher: detected external session {}", file_name(file));
            adopt_external_session(world, AdoptSession { jsonl_file: file, project_dir, directory_name: None });
        }
    });
}

struct ExternalCandidate<'a> {
    file: &'a str,
    now: u64,
    running: &'a mut RunningCheck,
}

fn should_adopt_external(world: &mut World, candidate: ExternalCandidate<'_>) -> bool {
    let ExternalCandidate { file, now, running } = candidate;
    let path = Path::new(file);
    // 啟動時就在的檔案：修改時間變了（--resume 或內部 agent 寫入）就不再追蹤它，之後照一般規則認領；這一輪不認領。
    if let Some(seeded) = world.transcript.dismissal.seeded_mtime(path) {
        if mtime_ms(file).is_some_and(|mtime| mtime > seeded) {
            world.transcript.dismissal.clear_seeded_mtime(path);
            world.transcript.known_jsonl_files.remove(file);
        }
        return false;
    }
    if world.transcript.known_jsonl_files.contains(file) || world.transcript.dismissal.is_permanently_dismissed(path) {
        return false;
    }
    if world.transcript.dismissal.is_dismissed(At { path, now }) || is_tracked_by_agent(world, file) {
        return false;
    }
    // hooks 開著時隊友的 session 歸團隊探索（hook 驅動的快速接上），lead 有被追蹤才略過；hooks 關閉時這個掃描是
    // tmux 隊友唯一的發現途徑。
    if world.transcript.settings.hooks_enabled && lead_tracked_for(world, path) {
        return false;
    }
    let Some(mtime) = mtime_ms(file) else { return false };
    if now.saturating_sub(mtime) > EXTERNAL_ACTIVE_THRESHOLD_MS {
        return false;
    }
    // /clear 的檔案等兩輪：第一輪先登記（給內部 agent 機會接走），第二輪還沒人接才認領。
    match has_clear_marker(file) {
        Err(_) => return false,
        Ok(true) if !world.transcript.dismissal.has_pending_clear(path) => {
            world.transcript.dismissal.register_pending_clear(At { path, now });
            return false;
        }
        Ok(true) => world.transcript.dismissal.clear_pending_clear(path),
        Ok(false) => {}
    }
    // 寫完就結束的 session 不認領；之後被接續時可以再認領。
    running.is_running(world, &session_id_of(file))
}

/// 這份對話紀錄是不是已追蹤的 lead 的隊友 session。
fn lead_tracked_for(world: &World, path: &Path) -> bool {
    let Some(meta) = world.provider.team().and_then(|team| team.team_metadata_for_session(path)) else { return false };
    if meta.team_name.is_empty() || meta.agent_name.as_deref().unwrap_or("").is_empty() {
        return false;
    }
    world.store.agents().values().any(|a| a.team_name.as_deref() == Some(meta.team_name.as_str()) && a.lead_agent_id.is_none())
}

/// 「看所有 session」：提供者的所有 session 根目錄裡活躍的 session（大於 3KB、10 分鐘內改過）。
///
/// 先問「哪些 session 還在跑」，只看它們的對話紀錄：不在跑的本來就不會被認領（下面最後一關），先篩掉就不必每 3 秒
/// stat 所有專案的每一份對話紀錄（幾百個專案、上萬個檔案時，那是閒置時最大的開銷）。沒有任何 session 在跑就整輪不做。
/// 提供者沒有記錄（舊版 CLI）時照舊全部看。
fn scan_global_project_dirs(world: &mut World) {
    let mut running = RunningCheck::new();
    let live = running.sessions(world).cloned();
    if live.as_ref().is_some_and(BTreeSet::is_empty) {
        return;
    }
    let roots = world.provider.all_session_roots();
    let project_dirs: Vec<String> = roots
        .iter()
        .filter_map(|root| fs::read_dir(root).ok())
        .flat_map(|entries| entries.flatten())
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect();
    let now = world.scheduler.now_ms();
    let untracked: Vec<String> =
        project_dirs.into_iter().filter(|dir| !is_tracked_project_dir(world, Path::new(dir))).collect();
    untracked.iter().for_each(|dir| {
        jsonl_files_of_sessions(SessionFiles { dir, sessions: live.as_ref() }).unwrap_or_default().iter().for_each(|file| {
            if world.transcript.known_jsonl_files.contains(file) || is_tracked_by_agent(world, file) {
                return;
            }
            let Ok(meta) = fs::metadata(file) else { return };
            let mtime = millis(meta.modified()).unwrap_or(0);
            if meta.len() < GLOBAL_SCAN_ACTIVE_MIN_SIZE || now.saturating_sub(mtime) > GLOBAL_SCAN_ACTIVE_MAX_AGE_MS {
                return;
            }
            if !running.is_running(world, &session_id_of(file)) {
                return;
            }
            let directory_name = directory_name_from_project_dir(&file_name(dir));
            world.transcript.known_jsonl_files.insert(file);
            eprintln!("[Pixel Agents] Watcher: detected global session {} ({directory_name})", file_name(file));
            adopt_external_session(world, AdoptSession { jsonl_file: file, project_dir: dir, directory_name: Some(directory_name) });
        });
    });
}

// ── 已結束與 stale 的外部 agent ──

/// 自己有 session 的外部 agent（隊友跑在 lead 的程序裡，沒有記錄可查）。
pub(crate) fn has_own_session(agent: &AgentState) -> bool {
    agent.is_external
        && agent.lead_agent_id.is_none()
        && !(agent.agent_name.is_some() && agent.is_team_lead != Some(true))
}

pub(crate) struct EndedQuery<'a> {
    pub live: &'a [LiveSession],
    /// 所有 agent（或存檔裡所有 agent）的 session id。
    pub claimed: &'a BTreeSet<String>,
    pub session_id: &'a str,
    pub project_dir: &'a str,
}

/// `endedSessionCheck` 的判斷本身。
pub(crate) fn is_session_ended(query: EndedQuery<'_>) -> bool {
    !is_session_running(SessionQuery {
        session_id: query.session_id,
        project_dir: Path::new(query.project_dir),
        live: query.live,
        claimed: query.claimed,
    })
}

/// ended 檢查（5s）：外部 agent 的 CLI 已結束（被殺掉的不會送 SessionEnd），連續兩次判定才移除。
pub(crate) fn ended_check_tick(world: &mut World) {
    let externals: Vec<(AgentId, String, String)> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| has_own_session(a))
        .map(|(id, a)| (id, a.session_id.clone(), a.project_dir.clone()))
        .collect();
    let live = if externals.is_empty() { None } else { world.provider.live_sessions() };
    let Some(live) = live else {
        world.transcript.ended_before.clear();
        return;
    };
    let claimed: BTreeSet<String> = world.store.agents().values().map(|a| a.session_id.clone()).collect();
    let ended: Vec<AgentId> = externals
        .iter()
        .filter(|(_, session_id, project_dir)| {
            is_session_ended(EndedQuery { live: &live, claimed: &claimed, session_id, project_dir })
        })
        .map(|(id, _, _)| *id)
        .collect();
    let confirmed = confirm_ended(EndedChecks { ended: &ended, ended_before: &world.transcript.ended_before });
    world.transcript.ended_before = ended.into_iter().collect();
    confirmed.into_iter().for_each(|id| {
        // session 被接續時可以再認領。
        if let Some(file) = world.store.get(id).map(|a| a.jsonl_file.clone()) {
            world.transcript.known_jsonl_files.remove(&file);
        }
        eprintln!("[Pixel Agents] Watcher: Agent {id} - its session ended, removing");
        runtime::remove_agent(world, id);
    });
}

/// stale 檢查（30s，hooks 開著時由 SessionEnd 負責）：對話紀錄被刪掉的外部 agent 移除。沒在動的留著（可能被接續）。
pub(crate) fn stale_check_tick(world: &mut World) {
    if world.transcript.settings.hooks_enabled {
        return;
    }
    let stale: Vec<(AgentId, String)> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| a.is_external && fs::metadata(&a.jsonl_file).is_err())
        .map(|(id, a)| (id, a.jsonl_file.clone()))
        .collect();
    stale.into_iter().for_each(|(id, file)| {
        world.transcript.known_jsonl_files.remove(&file);
        eprintln!("[Pixel Agents] Watcher: Agent {id} - removing stale external agent");
        runtime::remove_agent(world, id);
    });
}

pub(crate) fn start_checks(world: &mut World) {
    if world.transcript.scans.stale.is_some() {
        return;
    }
    let stale = world.scheduler.every(EXTERNAL_STALE_CHECK_INTERVAL_MS, stale_check_tick);
    let ended = world.scheduler.every(EXTERNAL_ENDED_CHECK_INTERVAL_MS, ended_check_tick);
    world.transcript.scans.stale = Some(stale);
    world.transcript.scans.ended = Some(ended);
}

// ── /clear 換檔 ──

/// `reassignAgentToFile`：agent 換到新的對話紀錄（/clear 或接續）。舊檔永久 dismiss，新檔是新的就從頭讀
/// （context 歸零），舊的（接續）從檔尾讀。
pub(crate) fn reassign_agent_to_file(world: &mut World, agent_id: AgentId, new_file: &str) {
    let Some(old_file) = world.store.get(agent_id).map(|a| a.jsonl_file.clone()) else { return };
    stop_file_watching(world, agent_id);
    let target = TimerTarget { agent_id, locate: main_store };
    cancel_waiting_timer(world, target);
    cancel_permission_timer(world, target);
    clear_agent_activity(world, target);
    world.transcript.dismissal.permanently_dismiss(Path::new(&old_file));
    let offset = initial_read_offset(world, new_file);
    if let Some(agent) = world.store.get_mut(agent_id) {
        // hookDelivered 保留：/clear 前 hook 有效，之後也有效。
        agent.session_id = session_id_of(new_file);
        agent.jsonl_file = new_file.to_owned();
        agent.file_offset = offset;
        agent.line_buffer.clear();
    }
    if offset == 0 {
        clear_context_usage(world, agent_id);
    }
    world.store.persist();
    start_file_watching(world, WatchTranscript { agent_id, path: Path::new(new_file), locate: main_store });
    read_new_lines(world, ReadNewLines { agent_id, locate: main_store });
}

/// 停掉所有監看（server 停止）：檔案監看、等待中的、notify 本身。
pub(crate) fn stop_all(world: &mut World) {
    let ids: Vec<AgentId> =
        world.transcript.watches.files.keys().chain(world.transcript.watches.pending.keys()).copied().collect();
    ids.into_iter().for_each(|id| stop_file_watching(world, id));
    world.transcript.watches.notify = None;
}

#[cfg(test)]
mod tests;
