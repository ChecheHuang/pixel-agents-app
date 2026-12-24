//! 「+ Agent」與「接續對話」：在 PTY 裡開 Claude 並放進辦公室。`terminal/standaloneAgentLauncher.ts` 的
//! `launchStandaloneAgent`、`admitTerminalAgent`、`startJsonlPoll`（`reattachTerminalAgents` 不搬，見 [`super`]）。
//!
//! 在 World 執行緒上執行（要建立 agent、分配 id、廣播）。流程（照 TS 的順序，廣播順序前端看得到）：
//! 1. 終端機不能用 → 記錯誤、回 None。
//! 2. session id：接續就用原本的，否則新的 UUID。`provider.build_launch_command`；`provider.session_dirs(cwd)` 取第一個
//!    當對話紀錄資料夾（接續時用它給的 transcript 路徑）。
//! 3. 取 id（`store.next_agent_id`，失敗時要退回）、找 cwd 對應的資料夾（persistence 區塊的
//!    `directories::directory_at`，主機資料夾是 [`crate::core::context::ServerContext::host_directory`]），
//!    建 AgentState（`is_external: false`、`directory_name` 是資料夾名稱，否則 cwd 的最後一段、`provider_id`、接續時的 `seat_id`）。
//!    接續時 `file_offset` 設成對話紀錄目前大小（不要重播歷史）。
//! 4. persistence 區塊的 `palette::assign_palette_if_needed`（帶 roster 選的角色與資料夾預設角色）。
//! 5. `TerminalSessions::create`（env：`terminal_env(inherited_env(...) + launch.env)`）；失敗就把 id 退回去、回 None。
//! 6. 放進辦公室：transcript 區塊的 `remember_transcript`（免得專案掃描把它當成 /clear 的新檔）、`store.insert`、
//!    hooks 區塊的 `register_session`、廣播 `terminalSessionOpened`。
//! 7. 程序結束時（`session.wait_exit()`，用 `world.scheduler.tokio_handle()` 開非同步工作等待，結束後 `exec` 回 World）：
//!    廣播 `terminalSessionClosed { agentId, exitCode }`；agent 還在的話 hooks `unregister_session`、transcript `close_agent`。
//!    不是我們關的、又一開就結束（`FAILED_START_LIMIT`），先廣播 `agentLaunchFailed` 說明原因。
//! 8. transcript 區塊的 `watch_transcript_when_present`（取代 TS 每秒檢查檔案是否出現的 `startJsonlPoll`）。
//! 9. 不是接續的話 transcript 區塊的 `clear_context_usage`（新 session 的 context 從 0 開始）；設定目前 agent、`store.persist()`。
//!
//! 依賴：transcript（b）、hooks（c）、persistence（e）的公開函式；terminal 自己的 [`super::sessions`]、[`super::env`]。
//!
//! 要用真的 Claude 驗證：開新 agent、在指定資料夾開、接續舊對話（畫面從對話結尾開始、角色坐回原位）、
//! `bypassPermissions` 設定有帶到指令列、Claude 結束後角色消失。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::core::agent::{AgentInit, AgentState};
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::provider::{self, LaunchRequest};
use crate::core::world::World;
use crate::hooks::{self, SessionAgent};
use crate::persistence::directories::{self, DirectoryAt};
use crate::persistence::palette::{self, AssignPalette, LaunchLook};
use crate::transcript;

use super::env::{agent_terminal_env, AgentEnv};
use super::sessions::{CreateTerminal, TerminalSession, TerminalSessions, TerminalSize};

/// 接續一個過去的 session：同一個 id、同一份對話紀錄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeTarget {
    pub session_id: String,
    pub transcript: PathBuf,
    /// 那個 agent 原本坐的位子（還空著就坐回去）。
    pub seat_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchOptions {
    /// 開在哪個資料夾；None＝主機資料夾。
    pub directory_path: Option<PathBuf>,
    /// 由呼叫端讀主機設定決定，不是辦公室裡每次選的。
    pub bypass_permissions: bool,
    /// 從角色名冊選的角色（palette 索引）；超出範圍或沒有就用資料夾預設，再不然隨機。
    pub palette: Option<u32>,
    pub resume: Option<ResumeTarget>,
    pub size: Option<TerminalSize>,
}

pub struct LaunchAgent<'a> {
    pub terminals: &'a Arc<TerminalSessions>,
    /// TS 的 `process.cwd()`（見 ServerContext::host_directory）。
    pub host_directory: &'a std::path::Path,
    pub options: LaunchOptions,
}

/// 對話紀錄放哪、agent 的 project_dir（純計算）：接續就用原本的檔案（CLI 放在 symlink 解開後的路徑下），
/// 否則是第一個 session 資料夾底下的 `<sessionId>.jsonl`。
pub struct TranscriptPlace {
    pub jsonl_file: PathBuf,
    pub project_dir: PathBuf,
}

pub struct PlaceTranscript<'a> {
    pub resume: Option<&'a ResumeTarget>,
    pub session_dirs: &'a [PathBuf],
    pub session_id: &'a str,
}

pub fn transcript_place(request: PlaceTranscript<'_>) -> Option<TranscriptPlace> {
    let jsonl_file = match request.resume {
        Some(resume) => resume.transcript.clone(),
        None => request.session_dirs.first()?.join(format!("{}.jsonl", request.session_id)),
    };
    let project_dir = jsonl_file.parent().map(Path::to_path_buf).unwrap_or_default();
    Some(TranscriptPlace { jsonl_file, project_dir })
}

/// 開起來後這麼快就自己結束，當作啟動失敗。正常的 Claude 結束後 claude-shim 會接著開 shell，角色留著；
/// 這麼快就整個結束的多半是找不到 claude 或執行不了。不看結束碼：0 也一樣是畫面閃一下就不見。
const FAILED_START_LIMIT: Duration = Duration::from_secs(5);
/// 說明裡最多帶終端機最後幾行。
const FAILED_START_OUTPUT_LINES: usize = 12;

/// 畫面文字的最後幾行，去掉空白行（純計算）。
fn last_lines(screen: &str) -> Vec<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
    lines[lines.len().saturating_sub(FAILED_START_OUTPUT_LINES)..].iter().map(|line| (*line).to_owned()).collect()
}

/// 沒有開起來：記 log，並告訴畫面原因。
pub fn report_not_launched(world: &World, reason: String) {
    eprintln!("[Pixel Agents] Terminal: cannot launch -- {reason}");
    world.store.broadcast(ServerMessage::AgentLaunchFailed { agent_id: None, reason, output: Vec::new() });
}

/// 這個程序自己的環境。不能轉成 UTF-8 的變數（Windows 上極少見）用 lossy 轉換，不要讓 `env::vars()` panic。
fn parent_env() -> BTreeMap<String, String> {
    std::env::vars_os()
        .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
        .collect()
}

/// 開一個 agent，回傳它的 id；終端機不能用或開不起來時回 None（原因記在 log，並廣播 agentLaunchFailed）。
pub fn launch_standalone_agent(world: &mut World, request: LaunchAgent<'_>) -> Option<AgentId> {
    let terminals = request.terminals;
    if let Some(reason) = terminals.unavailable_reason() {
        report_not_launched(world, reason);
        return None;
    }
    let options = request.options;
    let cwd = options.directory_path.clone().unwrap_or_else(|| request.host_directory.to_path_buf());
    let session_id =
        options.resume.as_ref().map_or_else(|| uuid::Uuid::new_v4().to_string(), |resume| resume.session_id.clone());
    let provider = Arc::clone(&world.provider);
    let launch = provider.build_launch_command(&LaunchRequest {
        session_id: &session_id,
        cwd: &cwd,
        options: provider::LaunchOptions {
            bypass_permissions: options.bypass_permissions,
            resume: options.resume.is_some(),
        },
    });
    let session_dirs = provider.session_dirs(&cwd);
    let Some(place) = transcript_place(PlaceTranscript {
        resume: options.resume.as_ref(),
        session_dirs: &session_dirs,
        session_id: &session_id,
    }) else {
        report_not_launched(world, "找不到放對話紀錄的資料夾".to_owned());
        return None;
    };

    let id = world.store.next_agent_id;
    world.store.next_agent_id += 1;

    // cwd 是某個資料夾的話：它的名字與預設角色
    let host_entry = directories::host_directory(request.host_directory);
    let directory = directories::directory_at(DirectoryAt {
        paths: &world.paths,
        launch_path: &cwd.to_string_lossy(),
        host_directories: std::slice::from_ref(&host_entry),
    });
    let jsonl_file = place.jsonl_file.to_string_lossy().into_owned();
    let base = AgentState::new(AgentInit {
        id,
        session_id: session_id.clone(),
        project_dir: place.project_dir.to_string_lossy().into_owned(),
        jsonl_file: jsonl_file.clone(),
        // 不是 external：這個 server 擁有這個程序（external 是從別人的終端機認領的，過期檢查與還原只處理那些）
        is_external: false,
    });
    let mut agent = AgentState {
        // 角色的來源標籤（也是區域對應的 key）：使用者取的資料夾名稱；不是資料夾就用 cwd 的最後一段
        directory_name: Some(
            directory.as_ref().map_or_else(|| directories::directory_name_for(&cwd), |found| found.name.clone()),
        ),
        launch_path: Some(cwd.to_string_lossy().into_owned()),
        provider_id: Some(provider.id().to_owned()),
        seat_id: options.resume.as_ref().and_then(|resume| resume.seat_id.clone()),
        ..base
    };
    if options.resume.is_some() {
        // 接續的歷史是過去的事：重播會讓已完成的工具又活過來。還沒有檔案就等它出現後從頭讀。
        if let Ok(metadata) = std::fs::metadata(&place.jsonl_file) {
            agent.file_offset = metadata.len();
        }
    }
    palette::assign_palette_if_needed(
        world,
        AssignPalette { agent: &mut agent, launch: LaunchLook { picked: options.palette, directory } },
    );

    let env = agent_terminal_env(AgentEnv { provider: provider.as_ref(), parent: &parent_env(), launch: &launch.env });
    let created = terminals.create(CreateTerminal {
        agent_id: id,
        command: launch.command.clone(),
        args: launch.args,
        cwd: cwd.clone(),
        env,
        size: options.size,
        is_waking: false,
    });
    let session = match created {
        Ok(session) => session,
        Err(error) => {
            // 開不起來就把 id 退回去，不要白白用掉一個
            world.store.next_agent_id -= 1;
            report_not_launched(world, error.to_string());
            return None;
        }
    };

    admit_terminal_agent(world, AdmitAgent { agent, session: Arc::clone(&session) });
    if options.resume.is_none() {
        // 新 session 的 context 從 0 開始；接續的從對話紀錄讀
        transcript::context_usage::clear_context_usage(world, id);
    }
    transcript::set_active_agent(world, id);
    world.store.persist();

    let pid = session.pid().map(|pid| format!(" (pid {pid})")).unwrap_or_default();
    let what = if options.resume.is_some() {
        format!("resumed session {session_id}")
    } else {
        format!("spawned {}", launch.command)
    };
    eprintln!("[Pixel Agents] Terminal: Agent {id} - {what}{pid} in {}", cwd.display());
    Some(id)
}

pub struct WakeAgent<'a> {
    pub terminals: &'a Arc<TerminalSessions>,
    pub agent_id: AgentId,
    pub bypass_permissions: bool,
}

/// 叫醒睡著的 agent（見 [`super::nap`]）：同一個 agent id，用 `--resume` 接續同一段對話。
/// 沒有在睡（別人先叫醒了、已經關掉）就什麼都不做。舊程序要先結束：呼叫端先等 `wait_nap_exit`。
pub fn wake_agent(world: &mut World, wake: WakeAgent<'_>) {
    let WakeAgent { terminals, agent_id, bypass_permissions } = wake;
    let Some(session_id) = world.store.get(agent_id).map(|agent| agent.session_id.clone()) else { return };
    let Some(nap) = terminals.take_nap(agent_id) else { return };
    let provider = Arc::clone(&world.provider);
    let launch = provider.build_launch_command(&LaunchRequest {
        session_id: &session_id,
        cwd: &nap.cwd,
        options: provider::LaunchOptions { bypass_permissions, resume: true },
    });
    let env = agent_terminal_env(AgentEnv { provider: provider.as_ref(), parent: &parent_env(), launch: &launch.env });
    let created = terminals.create(CreateTerminal {
        agent_id,
        command: launch.command,
        args: launch.args,
        cwd: nap.cwd.clone(),
        env,
        size: Some(nap.size),
        is_waking: true,
    });
    match created {
        Ok(session) => {
            watch_exit(world, WatchExit { agent_id, session_id, session });
            world.store.broadcast(ServerMessage::AgentAsleep { agent_id, asleep: false });
            eprintln!("[Pixel Agents] Terminal: Agent {agent_id} - 叫醒");
        }
        Err(error) => {
            terminals.restore_nap(agent_id, nap);
            eprintln!("[Pixel Agents] Terminal: Agent {agent_id} - 叫不醒：{error}");
        }
    }
}

struct AdmitAgent {
    agent: AgentState,
    session: Arc<TerminalSession>,
}

/// 放進辦公室：抽屜分頁、程序結束時移除、監看對話紀錄（TS 的 `admitTerminalAgent`）。
fn admit_terminal_agent(world: &mut World, admit: AdmitAgent) {
    let AdmitAgent { agent, session } = admit;
    let id = agent.id;
    let session_id = agent.session_id.clone();
    // 先登記預期的對話紀錄，免得專案掃描把它當成 /clear 產生的新檔
    transcript::remember_transcript(world, Path::new(&agent.jsonl_file));
    world.store.insert(agent);
    hooks::register_session(world, SessionAgent { session_id: session_id.clone(), agent_id: id });
    // 獨立的訊息（不是 agentCreated 的欄位），前端收到就開終端機分頁
    world.store.broadcast(ServerMessage::TerminalSessionOpened { agent_id: id });
    watch_exit(world, WatchExit { agent_id: id, session_id, session });
    transcript::watch_transcript_when_present(world, id);
}

struct WatchExit {
    agent_id: AgentId,
    session_id: String,
    session: Arc<TerminalSession>,
}

/// 程序結束時回到 World：廣播 terminalSessionClosed，agent 還在就關掉它（VS Code 版「終端機關了就清孤兒」的對應）。
fn watch_exit(world: &mut World, watch: WatchExit) {
    let Some(runtime) = world.scheduler.tokio_handle() else {
        // 只有測試用的手動時鐘沒有 tokio；真的 server 一定有
        eprintln!("[Pixel Agents] Terminal: Agent {} - 沒有 tokio 執行環境，不會偵測程序結束", watch.agent_id);
        return;
    };
    let handle = world.handle();
    runtime.spawn(async move {
        let WatchExit { agent_id, session_id, session } = watch;
        let exit = session.wait_exit().await;
        // 睡著的程序結束是預期的：agent 留在辦公室，終端機分頁也留著
        if session.is_napping() {
            return;
        }
        let failed_output =
            (!session.is_terminating() && session.age() < FAILED_START_LIMIT).then(|| last_lines(&session.screen_text()));
        let job = move |world: &mut World| {
            eprintln!("[Pixel Agents] Terminal: Agent {agent_id} - exited (code {})", exit.exit_code);
            // 結束碼一定在 i32 範圍（sessions 由 u32 轉成有號）；萬一不在就不帶
            let exit_code = i32::try_from(exit.exit_code).ok();
            // 排在關閉之前：等新 agent 出現的畫面先知道原因，不會一直等一個已經不在的 agent
            if let Some(output) = failed_output {
                let reason = format!("程式一啟動就結束了（結束代碼 {}）", exit.exit_code);
                eprintln!("[Pixel Agents] Terminal: Agent {agent_id} - {reason}：{}", output.join(" / "));
                world.store.broadcast(ServerMessage::AgentLaunchFailed { agent_id: Some(agent_id), reason, output });
            }
            world.store.broadcast(ServerMessage::TerminalSessionClosed { agent_id, exit_code });
            if world.store.has(agent_id) {
                hooks::unregister_session(world, &session_id);
                transcript::runtime::close_agent(world, agent_id);
            }
        };
        // World 已經停了（server 正在關）就沒有人要收這個通知
        let _ = handle.exec(job);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_output_is_the_last_non_blank_lines() {
        assert_eq!(last_lines("  a  \n\n   \nb\n\n"), ["  a", "b"]);
        assert!(last_lines("\n\n").is_empty());
        let many: Vec<String> = (0..FAILED_START_OUTPUT_LINES + 3).map(|line| line.to_string()).collect();
        assert_eq!(last_lines(&many.join("\n")), many[3..]);
    }

    #[test]
    fn new_session_transcript_goes_under_the_first_session_dir() {
        let dirs = [PathBuf::from("/p/a"), PathBuf::from("/p/b")];
        let place = transcript_place(PlaceTranscript { resume: None, session_dirs: &dirs, session_id: "sid" })
            .expect("有資料夾");
        assert_eq!(place.jsonl_file, PathBuf::from("/p/a").join("sid.jsonl"));
        assert_eq!(place.project_dir, PathBuf::from("/p/a"));
    }

    #[test]
    fn resumed_session_uses_its_own_transcript() {
        let resume = ResumeTarget { session_id: "sid".into(), transcript: PathBuf::from("/real/x/sid.jsonl"), seat_id: None };
        let place = transcript_place(PlaceTranscript { resume: Some(&resume), session_dirs: &[], session_id: "sid" })
            .expect("接續不需要 session 資料夾");
        assert_eq!(place.project_dir, PathBuf::from("/real/x"));
    }

    #[test]
    fn no_session_dirs_means_no_launch() {
        assert!(transcript_place(PlaceTranscript { resume: None, session_dirs: &[], session_id: "sid" }).is_none());
    }
}
