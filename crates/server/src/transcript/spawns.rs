//! 背景 agent（`run_in_background` 的 Agent／Task）的純計算：`backgroundSpawns.ts`。
//! 資料型別（[`BackgroundSpawn`]、[`BackgroundSpawns`]）與存檔形式（`persist_background_spawns`）在 `core::agent`。
//! 全部是純函式（`still_running_spawns` 例外：它讀對話紀錄），照 TS 搬並把 `__tests__/backgroundSpawns*.test.ts` 一起搬。

use std::collections::BTreeSet;
use std::path::Path;

use indexmap::IndexSet;
use serde_json::Value;

use crate::core::agent::{AgentState, BackgroundSpawn, BackgroundSpawns};
use crate::core::constants::{PAUSED_SPAWN_END_MS, PAUSED_SPAWN_WRITE_SLACK_MS};
use crate::core::provider::{SpawnNotice, TeamProvider};
use crate::core::schemas::PersistedAgent;

/// CLI 叫 `task_id` 的那個還活著的背景 agent，跑在哪個 tool id 底下。
pub fn spawn_tool_id_of_task<'a>(spawns: &'a BackgroundSpawns, task_id: &str) -> Option<&'a str> {
    spawns.iter().find(|(_, spawn)| spawn.task_id.as_deref() == Some(task_id)).map(|(tool_id, _)| tool_id.as_str())
}

#[derive(Debug, Clone, Copy)]
pub struct LaunchSpawn<'a> {
    pub tool_id: &'a str,
    pub task_id: Option<&'a str>,
}

/// 記下一個啟動的背景 agent。結果指名的 task 已經活著時什麼都不做、回 false。
pub fn launch_spawn(spawns: &mut BackgroundSpawns, launch: LaunchSpawn<'_>) -> bool {
    // TS 的 `if (taskId && ...)`：空字串的 task id 當作沒有
    let task_id = launch.task_id.filter(|id| !id.is_empty());
    if task_id.is_some_and(|id| spawn_tool_id_of_task(spawns, id).is_some()) {
        return false;
    }
    spawns.insert(launch.tool_id.to_owned(), BackgroundSpawn { task_id: task_id.map(str::to_owned), paused_at: None });
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnClass {
    /// 還沒確定（未來的隊友，spawn 結果還沒回來）。
    Wait,
    /// 沒名字：影子 store 監看的子 agent。
    Subagent,
    /// 有名字：自己的角色。
    Teammate,
}

#[derive(Clone, Copy)]
pub struct ClassifySpawn<'a> {
    pub lead: &'a AgentState,
    pub spawn_tool_id: &'a str,
    pub named: bool,
}

/// sidecar 出現時怎麼處理這個 spawn（名字是子 agent 與隊友唯一的分別）。
pub fn classify_spawn(request: ClassifySpawn<'_>) -> SpawnClass {
    let launched = request.lead.background_spawns.contains_key(request.spawn_tool_id);
    // 有名字的 spawn 呼叫是未來的隊友，但它的 sidecar 可能比「Async agent launched」結果先出現；
    // 這時決定會把它當成回合內的工作、永遠當子 agent 監看。等結果到了會重新掃描。
    if !launched && request.lead.teammate_spawn_tool_ids.contains(request.spawn_tool_id) {
        return SpawnClass::Wait;
    }
    // 前景 spawn（工具一直開著）寫一樣的 sidecar，不管名字都是回合內的工作；只有啟動過又有名字的才是隊友。
    if request.named && launched {
        SpawnClass::Teammate
    } else {
        SpawnClass::Subagent
    }
}

/// 從存檔重建（含 v1.5.x 以前只存 tool id 清單的 `backgroundAgentToolIds`）。
pub fn restore_background_spawns(persisted: &PersistedAgent) -> BackgroundSpawns {
    let legacy = persisted.background_agent_tool_ids.iter().flatten().map(|tool_id| (tool_id.clone(), BackgroundSpawn::default()));
    let current = persisted
        .background_spawns
        .iter()
        .flatten()
        .map(|spawn| (spawn.tool_id.clone(), BackgroundSpawn { task_id: spawn.task_id.clone(), paused_at: None }));
    legacy.chain(current).collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletionNotices {
    pub ended: BTreeSet<String>,
    /// 只是暫停（interim 通知）；同時被宣告結束的不算暫停。
    pub paused: BTreeSet<String>,
}

/// 完成通知指名了哪些還活著的 spawn（以 tool id 或 task id），分成結束與暫停。
/// 回傳的集合依「在 spawns 裡的順序」走訪才跟 TS 的 Set 插入順序一樣：呼叫端用 [`in_spawn_order`]。
pub fn read_completion_notices(spawns: &BackgroundSpawns, notices: &[SpawnNotice]) -> CompletionNotices {
    let named_by = |notice: &SpawnNotice| -> Vec<String> {
        let by_tool = notice.tool_ids.iter().filter(|tool_id| spawns.contains_key(*tool_id)).cloned();
        let by_task = notice.task_ids.iter().filter_map(|task_id| spawn_tool_id_of_task(spawns, task_id).map(str::to_owned));
        by_tool.chain(by_task).collect()
    };
    let (ended, paused) = notices.iter().fold((BTreeSet::new(), BTreeSet::new()), |(mut ended, mut paused), notice| {
        let target: &mut BTreeSet<String> = if notice.interim { &mut paused } else { &mut ended };
        target.extend(named_by(notice));
        (ended, paused)
    });
    let paused = paused.difference(&ended).cloned().collect();
    CompletionNotices { ended, paused }
}

/// 通知點名的 tool id，依第一次被點名的順序（TS 的 Set 插入順序：決定 subagentClear 等廣播的先後）。
pub fn notice_order(spawns: &BackgroundSpawns, notices: &[SpawnNotice], names: &BTreeSet<String>) -> Vec<String> {
    let order: IndexSet<String> = notices
        .iter()
        .flat_map(|notice| {
            let by_tool = notice.tool_ids.iter().filter(|tool_id| spawns.contains_key(*tool_id)).cloned();
            let by_task = notice.task_ids.iter().filter_map(|task_id| spawn_tool_id_of_task(spawns, task_id).map(str::to_owned));
            by_tool.chain(by_task).collect::<Vec<_>>()
        })
        .filter(|tool_id| names.contains(tool_id))
        .collect();
    order.into_iter().collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PausedSpawnFate {
    Resumed,
    Paused,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PausedSpawn {
    pub paused_at: u64,
    /// 它自己的對話紀錄最後寫入時間；沒有對話紀錄就是 None（當作安靜）。
    pub transcript_written_at: Option<u64>,
    pub now: u64,
}

/// 暫停的 spawn：之後有寫入（超過 `PAUSED_SPAWN_WRITE_SLACK_MS`）＝恢復；安靜超過 `PAUSED_SPAWN_END_MS`＝結束。
pub fn paused_spawn_fate(spawn: PausedSpawn) -> PausedSpawnFate {
    if spawn.transcript_written_at.is_some_and(|written| written > spawn.paused_at + PAUSED_SPAWN_WRITE_SLACK_MS) {
        return PausedSpawnFate::Resumed;
    }
    if spawn.now.saturating_sub(spawn.paused_at) >= PAUSED_SPAWN_END_MS {
        PausedSpawnFate::Ended
    } else {
        PausedSpawnFate::Paused
    }
}

#[derive(Clone, Copy)]
pub struct StillRunning<'a> {
    pub spawns: &'a BackgroundSpawns,
    pub transcript: &'a Path,
    pub team: Option<&'a dyn TeamProvider>,
    /// 通知沒有寫入時間時用的「現在」（`world.scheduler.now_ms()`）。
    pub now: u64,
}

/// 存檔裡的 spawn 哪些還活著：對話紀錄裡（在它啟動之後）沒有完成通知的。讀不到對話紀錄就全部保留。
pub fn still_running_spawns(request: StillRunning<'_>) -> BackgroundSpawns {
    let StillRunning { spawns, transcript, team, now } = request;
    let Some(team) = team else { return spawns.clone() };
    if spawns.is_empty() {
        return spawns.clone();
    }
    // 對話紀錄可能好幾 MB；讀不到（不存在、權限）就保留全部，跟 TS 一樣。
    let Ok(bytes) = std::fs::read(transcript) else { return spawns.clone() };
    let text = String::from_utf8_lossy(&bytes);
    still_running_in(StillRunningIn { spawns, text: &text, team, now })
}

struct StillRunningIn<'a> {
    spawns: &'a BackgroundSpawns,
    text: &'a str,
    team: &'a dyn TeamProvider,
    now: u64,
}

/// 純計算的那一半：一行一行看，只解析提到某個 spawn id 的行（其他的不必解析）。
fn still_running_in(request: StillRunningIn<'_>) -> BackgroundSpawns {
    let StillRunningIn { spawns, text, team, now } = request;
    let ids: Vec<&str> = spawns
        .iter()
        .flat_map(|(tool_id, spawn)| std::iter::once(tool_id.as_str()).chain(spawn.task_id.as_deref()))
        .collect();
    let (live, launched) = text
        .split('\n')
        .filter(|line| ids.iter().any(|id| line.contains(id)))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| match value {
            Value::Object(record) => Some(record),
            _ => None,
        })
        .fold((BackgroundSpawns::new(), IndexSet::<String>::new()), |(mut live, mut launched), record| {
            if let Some(read) = team.read_spawn_notices(&record) {
                let CompletionNotices { ended, paused } = read_completion_notices(&live, &read.notices);
                ended.iter().for_each(|tool_id| {
                    live.shift_remove(tool_id);
                });
                let paused_at = read.at.unwrap_or(now);
                paused.iter().for_each(|tool_id| {
                    if let Some(spawn) = live.get_mut(tool_id) {
                        spawn.paused_at = Some(paused_at);
                    }
                });
                return (live, launched);
            }
            team.tool_result_ids(&record).into_iter().for_each(|tool_id| {
                if let Some(spawn) = spawns.get(&tool_id) {
                    if launched.insert(tool_id.clone()) {
                        live.insert(tool_id, BackgroundSpawn { task_id: spawn.task_id.clone(), paused_at: None });
                    }
                }
            });
            (live, launched)
        });
    // 啟動不在這份紀錄裡的 spawn：這裡沒有東西能結束它，原樣保留。
    spawns.iter().filter(|(tool_id, _)| !launched.contains(*tool_id)).fold(live, |mut live, (tool_id, spawn)| {
        live.insert(tool_id.clone(), spawn.clone());
        live
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::schemas::PersistedSpawn;
    use crate::transcript::test_support::{finished_notice, interim_notice, launch_line, FakeTeam};

    fn spawns(entries: &[(&str, Option<&str>)]) -> BackgroundSpawns {
        entries
            .iter()
            .map(|(tool, task)| ((*tool).to_owned(), BackgroundSpawn { task_id: task.map(str::to_owned), paused_at: None }))
            .collect()
    }

    fn still_running(lines: &[String], live: &BackgroundSpawns) -> BackgroundSpawns {
        let text = lines.join("\n") + "\n";
        still_running_in(StillRunningIn { spawns: live, text: &text, team: &FakeTeam::default(), now: 5 })
    }

    #[test]
    fn drops_a_spawn_whose_completion_is_in_the_transcript() {
        let live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        let lines = [launch_line("toolu_a", "task-a"), launch_line("toolu_b", "task-b"), finished_notice(&["toolu_a"], &["task-a"])];
        assert_eq!(still_running(&lines, &live).keys().collect::<Vec<_>>(), vec!["toolu_b"]);
    }

    #[test]
    fn a_crash_notice_naming_only_the_task_id_ends_it() {
        let live = spawns(&[("toolu_a", Some("task-a"))]);
        let lines = [launch_line("toolu_a", "task-a"), finished_notice(&[], &["task-a"])];
        assert!(still_running(&lines, &live).is_empty());
    }

    #[test]
    fn a_notice_from_before_the_launch_is_not_its_end() {
        let live = spawns(&[("toolu_revive", Some("task-a"))]);
        let lines = [
            launch_line("toolu_first", "task-a"),
            finished_notice(&["toolu_first"], &["task-a"]),
            launch_line("toolu_revive", "task-a"),
        ];
        assert_eq!(still_running(&lines, &live).keys().collect::<Vec<_>>(), vec!["toolu_revive"]);
    }

    #[test]
    fn keeps_an_interim_spawn_paused_and_drops_one_that_then_finished() {
        let live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        let lines = [
            launch_line("toolu_a", "task-a"),
            launch_line("toolu_b", "task-b"),
            interim_notice(&["toolu_a"], &["task-a"], Some(77)),
            interim_notice(&[], &["task-b"], None),
            finished_notice(&[], &["task-b"]),
        ];
        let result = still_running(&lines, &live);
        assert_eq!(result.keys().collect::<Vec<_>>(), vec!["toolu_a"]);
        assert_eq!(result["toolu_a"].paused_at, Some(77));
    }

    #[test]
    fn unlaunched_spawns_come_back_as_they_were_saved() {
        let mut live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        live["toolu_b"].paused_at = Some(1);
        let lines = [launch_line("toolu_a", "task-a"), interim_notice(&["toolu_a"], &[], None)];
        let result = still_running(&lines, &live);
        // 通知沒有時間就用「現在」
        assert_eq!(result["toolu_a"].paused_at, Some(5));
        assert_eq!(result["toolu_b"].paused_at, Some(1));
    }

    #[test]
    fn keeps_every_spawn_when_unreadable_or_without_a_team() {
        let live = spawns(&[("toolu_a", Some("task-a"))]);
        let team = FakeTeam::default();
        let missing = StillRunning { spawns: &live, transcript: Path::new("/definitely/missing.jsonl"), team: Some(&team), now: 0 };
        assert_eq!(still_running_spawns(missing), live);
        assert_eq!(still_running_spawns(StillRunning { team: None, ..missing }), live);
    }

    fn notices(list: &[(bool, &[&str], &[&str])]) -> Vec<SpawnNotice> {
        list.iter()
            .map(|(interim, tools, tasks)| SpawnNotice {
                tool_ids: tools.iter().map(|s| (*s).to_owned()).collect(),
                task_ids: tasks.iter().map(|s| (*s).to_owned()).collect(),
                interim: *interim,
            })
            .collect()
    }

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn interim_notices_pause_and_finished_ones_end() {
        let live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        let read = read_completion_notices(&live, &notices(&[(true, &["toolu_a"], &["task-a"])]));
        assert_eq!(read, CompletionNotices { ended: names(&[]), paused: names(&["toolu_a"]) });
        let read = read_completion_notices(&live, &notices(&[(false, &[], &["task-a"])]));
        assert_eq!(read.ended, names(&["toolu_a"]));
        let crash = read_completion_notices(&live, &notices(&[(false, &[], &["task-a", "task-b"])]));
        assert_eq!(crash.ended, names(&["toolu_a", "toolu_b"]));
    }

    #[test]
    fn an_interim_notice_spares_only_its_own_agent_and_ending_wins_over_pausing() {
        let live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        let read = read_completion_notices(&live, &notices(&[(true, &[], &["task-a"]), (false, &[], &["task-b"])]));
        assert_eq!(read, CompletionNotices { ended: names(&["toolu_b"]), paused: names(&["toolu_a"]) });
        let both = read_completion_notices(&live, &notices(&[(true, &[], &["task-a"]), (false, &[], &["task-a"])]));
        assert_eq!(both, CompletionNotices { ended: names(&["toolu_a"]), paused: names(&[]) });
    }

    #[test]
    fn notice_order_follows_first_mention() {
        let live = spawns(&[("toolu_a", Some("task-a")), ("toolu_b", Some("task-b"))]);
        let list = notices(&[(false, &[], &["task-b", "task-a"])]);
        assert_eq!(notice_order(&live, &list, &names(&["toolu_a", "toolu_b"])), vec!["toolu_b", "toolu_a"]);
    }

    #[test]
    fn paused_spawn_fates() {
        let paused_at = 1_000_000;
        let fate = |written: Option<u64>, now: u64| paused_spawn_fate(PausedSpawn { paused_at, transcript_written_at: written, now });
        assert_eq!(fate(Some(paused_at - 100), paused_at + PAUSED_SPAWN_END_MS - 1), PausedSpawnFate::Paused);
        assert_eq!(fate(Some(paused_at - 100), paused_at + PAUSED_SPAWN_END_MS), PausedSpawnFate::Ended);
        assert_eq!(fate(Some(paused_at + 1000), paused_at + 14 * 3_600_000), PausedSpawnFate::Ended);
        assert_eq!(fate(None, paused_at + PAUSED_SPAWN_END_MS), PausedSpawnFate::Ended);
        assert_eq!(fate(Some(paused_at + 60_000), paused_at + 14 * 3_600_000), PausedSpawnFate::Resumed);
    }

    #[test]
    fn launch_records_and_refuses_a_live_task() {
        let mut live = BackgroundSpawns::new();
        assert!(launch_spawn(&mut live, LaunchSpawn { tool_id: "toolu_a", task_id: Some("task-a") }));
        assert!(launch_spawn(&mut live, LaunchSpawn { tool_id: "toolu_b", task_id: None }));
        assert_eq!(live, spawns(&[("toolu_a", Some("task-a")), ("toolu_b", None)]));
        assert!(!launch_spawn(&mut live, LaunchSpawn { tool_id: "toolu_msg", task_id: Some("task-a") }));
        assert_eq!(live.len(), 2);
        assert_eq!(spawn_tool_id_of_task(&live, "task-a"), Some("toolu_a"));
    }

    #[test]
    fn classification() {
        let lead = |launched: &[&str], named_calls: &[&str]| {
            let mut a = agent(1);
            a.background_spawns = launched.iter().map(|id| ((*id).to_owned(), BackgroundSpawn::default())).collect();
            a.teammate_spawn_tool_ids = named_calls.iter().map(|id| (*id).to_owned()).collect();
            a
        };
        let classify = |lead: &AgentState, named| classify_spawn(ClassifySpawn { lead, spawn_tool_id: "t", named });
        assert_eq!(classify(&lead(&["t"], &[]), true), SpawnClass::Teammate);
        assert_eq!(classify(&lead(&["t"], &[]), false), SpawnClass::Subagent);
        assert_eq!(classify(&lead(&[], &[]), true), SpawnClass::Subagent);
        assert_eq!(classify(&lead(&[], &[]), false), SpawnClass::Subagent);
        assert_eq!(classify(&lead(&[], &["t"]), true), SpawnClass::Wait);
        assert_eq!(classify(&lead(&["t"], &["t"]), true), SpawnClass::Teammate);
    }

    #[test]
    fn restores_current_and_legacy_lists() {
        let persisted = PersistedAgent {
            background_agent_tool_ids: Some(vec!["old".into()]),
            background_spawns: Some(vec![PersistedSpawn { tool_id: "new".into(), task_id: Some("task".into()) }]),
            ..PersistedAgent::default()
        };
        assert_eq!(restore_background_spawns(&persisted), spawns(&[("old", None), ("new", Some("task"))]));
    }
}
