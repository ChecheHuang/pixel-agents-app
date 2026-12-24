//! watcher 的測試：增量讀取、輪詢的退路、外部 session 掃描（`fileWatcherDismissal.test.ts`、
//! `initialReadOffset.test.ts`、`endedSessions.test.ts` 的掃描部分）。時間一律走 World 的手動時鐘；
//! 檔案的修改時間用 `File::set_modified` 對齊手動時鐘。

use std::fs::OpenOptions;
use std::io::Write;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::core::agent::test_support::agent;
use crate::core::constants::DISMISSED_COOLDOWN_MS;
use crate::core::provider::TeamMetadata;
use crate::transcript::links::LinkCall;
use crate::transcript::test_support::{test_world_with, Sent, TestProvider};

struct Fixture {
    world: World,
    provider: Arc<crate::transcript::test_support::TestProvider>,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new(provider: TestProvider) -> Self {
        let mut tw = test_world_with(provider);
        // 測試手動放的 agent 用小號碼；認領出來的從 10 開始，不會撞號。
        tw.world.store.next_agent_id = 10;
        Self { world: tw.world, provider: tw.provider, dir: tempfile::tempdir().expect("暫存資料夾") }
    }

    fn project(&self) -> String {
        self.dir.path().to_string_lossy().into_owned()
    }

    /// 寫一份對話紀錄，修改時間設成手動時鐘的 `now - age_ms`。
    fn transcript(&self, name: &str, text: &str, age_ms: u64) -> String {
        let path = self.dir.path().join(name);
        fs::write(&path, text).expect("寫檔");
        self.set_age(&path.to_string_lossy(), age_ms);
        path.to_string_lossy().into_owned()
    }

    fn set_age(&self, path: &str, age_ms: u64) {
        let at = UNIX_EPOCH + Duration::from_millis(self.world.scheduler.now_ms() - age_ms);
        File::options().write(true).open(path).and_then(|f| f.set_modified(at)).expect("設定修改時間");
    }

    fn scan(&mut self) {
        let project = self.project();
        scan_external_dir(&mut self.world, &project);
    }

    fn adopted(&self) -> Vec<String> {
        self.world.store.agents().values().map(|a| file_name(&a.jsonl_file)).collect()
    }
}

fn line(value: serde_json::Value) -> String {
    format!("{value}\n")
}

fn append(path: &str, text: &str) {
    OpenOptions::new().append(true).open(path).and_then(|mut f| f.write_all(text.as_bytes())).expect("附加");
}

fn watched_agent(world: &mut World, path: &str) {
    world.store.insert(AgentState { jsonl_file: path.to_owned(), ..agent(1) });
}

// ── 讀檔 ──

#[test]
fn split_lines_keeps_the_partial_last_line_and_multibyte_characters_whole() {
    let text = "第一行\n第二".as_bytes();
    // 在「二」的中間切開
    let (first, rest) = split_lines(&[], &text[..text.len() - 1]);
    assert_eq!(first, vec!["第一行"]);
    let (second, rest) = split_lines(&rest, &[text[text.len() - 1], b'\n']);
    assert_eq!(second, vec!["第二"]);
    assert!(rest.is_empty());
}

#[test]
fn reads_incrementally_and_waits_for_the_rest_of_a_partial_line() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let first = line(json!({"type": "mystery-1"}));
    let path = fx.transcript("s.jsonl", &format!("{first}{{\"type\":\"myst"), 0);
    watched_agent(&mut fx.world, &path);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    let a = fx.world.store.get(1).unwrap();
    assert_eq!(a.lines_processed, 1);
    assert_eq!(a.line_buffer, b"{\"type\":\"myst");

    append(&path, "ery-2\"}\n");
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    let a = fx.world.store.get(1).unwrap();
    assert_eq!(a.lines_processed, 2);
    assert!(a.seen_unknown_record_types.contains("mystery-2"));
    assert!(a.line_buffer.is_empty());
    assert_eq!(a.file_offset, fs::metadata(&path).unwrap().len());

    // 沒有新資料就什麼都不做
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 2);
}

#[test]
fn a_shrunk_transcript_is_read_again_from_the_start() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("s.jsonl", &line(json!({"type": "a", "pad": "x".repeat(200)})), 0);
    watched_agent(&mut fx.world, &path);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    fs::write(&path, line(json!({"type": "b"}))).unwrap();
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    let a = fx.world.store.get(1).unwrap();
    assert!(a.seen_unknown_record_types.contains("b"));
    assert_eq!(a.file_offset, fs::metadata(&path).unwrap().len());
}

#[test]
fn a_large_backlog_is_read_in_chunks_through_queued_jobs() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let record = line(json!({"type": "file-history-snapshot", "pad": "x".repeat(1000)}));
    let lines = 200; // 約 200KB，超過 MAX_READ_BYTES
    let path = fx.transcript("s.jsonl", &record.repeat(lines), 0);
    watched_agent(&mut fx.world, &path);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert!(fx.world.store.get(1).unwrap().lines_processed < lines as u64);
    fx.world.run_queued_jobs();
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, lines as u64);
}

#[test]
fn new_data_during_a_backlog_does_not_start_another_read_chain() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let record = line(json!({"type": "file-history-snapshot", "pad": "x".repeat(1000)}));
    let lines = 1000; // 約 1MB：要排十幾個工作才讀得完
    let path = fx.transcript("s.jsonl", &record.repeat(lines), 0);
    watched_agent(&mut fx.world, &path);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    // 還沒讀完時，notify 事件（或輪詢）又來了好幾次：只能留一條讀取鏈，World 的佇列不能跟著事件數變長。
    for _ in 0..5 {
        append(&path, &record);
        read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    }
    assert_eq!(fx.world.queued_jobs(), 1);
    fx.world.run_queued_jobs();
    // 那條鏈把事件期間追加的也讀完了；讀完之後新的事件照常讀。
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, (lines + 5) as u64);
    append(&path, &record);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, (lines + 6) as u64);
    assert_eq!(fx.world.queued_jobs(), 0);
}

#[test]
fn a_missing_transcript_is_quietly_skipped() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.dir.path().join("later.jsonl").to_string_lossy().into_owned();
    watched_agent(&mut fx.world, &path);
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 0);
}

#[test]
fn new_data_withdraws_a_guessed_permission_wait() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("s.jsonl", "", 0);
    watched_agent(&mut fx.world, &path);
    fx.world.store.get_mut(1).unwrap().permission_sent = true;
    let mut sent = Sent::on(&fx.world.store);
    append(&path, &line(json!({"type": "file-history-snapshot"})));
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert_eq!(sent.take(), vec![json!({"type": "agentToolPermissionClear", "id": 1})]);
    assert!(!fx.world.store.get(1).unwrap().permission_sent);

    // hook 說的允許等待不會被對話紀錄清掉
    fx.world.store.get_mut(1).unwrap().permission_sent = true;
    fx.world.store.get_mut(1).unwrap().hook_delivered = true;
    append(&path, &line(json!({"type": "file-history-snapshot"})));
    read_new_lines(&mut fx.world, ReadNewLines { agent_id: 1, locate: main_store });
    assert!(sent.take().is_empty());
}

#[test]
fn without_notify_the_watch_falls_back_to_polling() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("s.jsonl", "", 0);
    watched_agent(&mut fx.world, &path);
    start_file_watching(&mut fx.world, WatchTranscript { agent_id: 1, path: Path::new(&path), locate: main_store });
    assert!(is_watched(&fx.world, 1));
    append(&path, &line(json!({"type": "x"})));
    fx.world.advance_time(FILE_WATCHER_POLL_INTERVAL_MS - 1);
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 0);
    fx.world.advance_time(1);
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 1);

    stop_file_watching(&mut fx.world, 1);
    append(&path, &line(json!({"type": "y"})));
    fx.world.advance_time(FILE_WATCHER_POLL_INTERVAL_MS * 4);
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 1);
}

#[test]
fn waits_for_a_launched_agents_transcript_to_appear() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.dir.path().join("new.jsonl").to_string_lossy().into_owned();
    watched_agent(&mut fx.world, &path);
    watch_when_present(&mut fx.world, 1);
    fx.world.advance_time(JSONL_POLL_INTERVAL_MS * 3);
    assert!(!is_watched(&fx.world, 1));
    fs::write(&path, line(json!({"type": "x"}))).unwrap();
    fx.world.advance_time(JSONL_POLL_INTERVAL_MS);
    assert!(is_watched(&fx.world, 1));
    assert_eq!(fx.world.store.get(1).unwrap().lines_processed, 1);
    assert!(fx.world.transcript.watches.pending.is_empty());
}

#[test]
fn stops_waiting_when_the_agent_is_closed() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.dir.path().join("new.jsonl").to_string_lossy().into_owned();
    watched_agent(&mut fx.world, &path);
    watch_when_present(&mut fx.world, 1);
    fx.world.store.remove(1);
    fx.world.advance_time(JSONL_POLL_INTERVAL_MS);
    assert!(fx.world.transcript.watches.pending.is_empty());
}

// ── 純計算 ──

#[test]
fn initial_offset_reads_fresh_files_from_the_start_and_older_ones_from_the_end() {
    let now = 1_000_000;
    let fresh = FileAge { born_at: Some(now - FRESH_FILE_WINDOW_MS), size: 500, now };
    assert_eq!(initial_offset_for(fresh), 0);
    assert_eq!(initial_offset_for(FileAge { born_at: Some(now - FRESH_FILE_WINDOW_MS - 1), ..fresh }), 500);
    assert_eq!(initial_offset_for(FileAge { born_at: None, ..fresh }), 500);
    let fx = Fixture::new(TestProvider::new(None));
    assert_eq!(initial_read_offset(&fx.world, &fx.dir.path().join("none.jsonl").to_string_lossy()), 0);
}

#[test]
fn directory_names_come_from_the_last_dash_segment() {
    assert_eq!(directory_name_from_project_dir("-home-me-app"), "app");
    assert_eq!(directory_name_from_project_dir("C--work-pixel"), "pixel");
    assert_eq!(directory_name_from_project_dir("plain"), "plain");
    assert_eq!(directory_name_from_project_dir("trailing-"), "trailing-");
}

#[test]
fn tracked_project_dirs_match_regardless_of_spelling() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let project = fx.project();
    ensure_project_scan(&mut fx.world, &project);
    assert!(is_tracked_project_dir(&fx.world, Path::new(&project)));
    assert!(!is_tracked_project_dir(&fx.world, Path::new("/elsewhere")));
    #[cfg(windows)]
    assert!(is_tracked_project_dir(&fx.world, Path::new(&project.to_uppercase())));
}

// ── 外部 session 掃描（fileWatcherDismissal.test.ts）──

const ACTIVE_RECORD: &str = "{\"type\":\"user\"}\n";

#[test]
fn adopts_a_recently_modified_unknown_session_reading_from_its_end() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 1000);
    fx.scan();
    assert_eq!(fx.adopted(), vec!["abc.jsonl"]);
    let a = fx.world.store.agents().values().next().unwrap();
    assert!(a.is_external);
    assert_eq!(a.session_id, "abc");
    assert_eq!((a.palette, a.repeat), (Some(0), Some(0)));
    assert!(fx.world.transcript.known_jsonl_files.contains(&path));
    assert!(fx.provider.team.is_none());
    // 再掃一次不會重複認領
    fx.scan();
    assert_eq!(fx.world.store.len(), 1);
}

#[test]
fn leaves_sessions_quiet_for_more_than_two_minutes() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.transcript("old.jsonl", ACTIVE_RECORD, EXTERNAL_ACTIVE_THRESHOLD_MS + 1);
    fx.scan();
    assert!(fx.adopted().is_empty());
}

#[test]
fn a_user_close_blocks_adoption_until_the_cooldown_expires() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 0);
    let sibling = fx.transcript("sib.jsonl", ACTIVE_RECORD, 0);
    let now = fx.world.scheduler.now_ms();
    fx.world.transcript.dismissal.dismiss(At { path: Path::new(&path), now });
    fx.scan();
    assert_eq!(fx.adopted(), vec!["sib.jsonl"], "旁邊的檔案照樣認領");
    let _ = sibling;

    fx.world.advance_time(DISMISSED_COOLDOWN_MS);
    fx.set_age(&path, 0);
    fx.scan();
    assert_eq!(fx.adopted(), vec!["sib.jsonl", "abc.jsonl"]);
}

#[test]
fn a_permanently_dismissed_file_is_never_adopted() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 0);
    fx.world.transcript.dismissal.permanently_dismiss(Path::new(&path));
    fx.scan();
    fx.world.advance_time(DISMISSED_COOLDOWN_MS * 2);
    fx.set_age(&path, 0);
    fx.scan();
    assert!(fx.adopted().is_empty());
}

#[test]
fn a_seeded_file_whose_mtime_changes_is_released_but_not_adopted_on_that_tick() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 1000);
    let project = fx.project();
    ensure_project_scan(&mut fx.world, &project);
    fx.scan();
    assert!(fx.adopted().is_empty(), "啟動時就在的檔案不認領");
    assert!(fx.world.transcript.known_jsonl_files.contains(&path));

    fx.set_age(&path, 0);
    fx.scan();
    assert!(fx.adopted().is_empty(), "修改時間變了的那一輪不認領");
    assert!(!fx.world.transcript.known_jsonl_files.contains(&path));
    assert_eq!(fx.world.transcript.dismissal.seeded_mtime(Path::new(&path)), None);

    fx.scan();
    assert_eq!(fx.adopted(), vec!["abc.jsonl"]);
}

#[test]
fn a_clear_transcript_waits_one_extra_tick() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let clear = line(json!({"type": "user", "message": {"content": "<command-name>/clear</command-name>"}}));
    let path = fx.transcript("clear.jsonl", &clear, 0);
    fx.scan();
    assert!(fx.adopted().is_empty());
    assert!(fx.world.transcript.dismissal.has_pending_clear(Path::new(&path)));
    fx.scan();
    assert_eq!(fx.adopted(), vec!["clear.jsonl"]);
    assert!(!fx.world.transcript.dismissal.has_pending_clear(Path::new(&path)));
}

#[test]
fn nothing_is_adopted_while_an_agent_awaits_reassignment_or_its_own_transcript() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.transcript("new.jsonl", ACTIVE_RECORD, 0);
    let project = fx.project();
    fx.world.store.insert(AgentState { pending_clear: true, project_dir: project.clone(), is_external: true, ..agent(5) });
    fx.scan();
    assert_eq!(fx.world.store.len(), 1);

    fx.world.store.remove(5);
    let missing = fx.dir.path().join("resumed-elsewhere.jsonl").to_string_lossy().into_owned();
    fx.world.store.insert(AgentState { project_dir: project, jsonl_file: missing, ..agent(6) });
    fx.scan();
    assert_eq!(fx.world.store.len(), 1);
}

#[test]
fn a_case_varied_spelling_of_a_known_transcript_is_still_known() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 0);
    let spelled = if cfg!(windows) { path.to_uppercase() } else { path.clone() };
    fx.world.transcript.known_jsonl_files.insert(&spelled);
    fx.scan();
    assert!(fx.adopted().is_empty());
}

// ── 已結束的 session（endedSessions.test.ts）──

fn live(ids: &[&str]) -> Option<Vec<LiveSession>> {
    Some(ids.iter().map(|id| LiveSession { session_id: (*id).into(), project_dir_name: "elsewhere".into() }).collect())
}

#[test]
fn does_not_adopt_a_transcript_whose_session_already_ended() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.transcript("dead.jsonl", ACTIVE_RECORD, 0);
    fx.transcript("alive.jsonl", ACTIVE_RECORD, 0);
    *fx.provider.live.lock().unwrap() = live(&["alive"]);
    fx.scan();
    assert_eq!(fx.adopted(), vec!["alive.jsonl"]);
    // 被接續後可以認領
    *fx.provider.live.lock().unwrap() = live(&["alive", "dead"]);
    fx.scan();
    assert_eq!(fx.adopted(), vec!["alive.jsonl", "dead.jsonl"]);
}

// ── 全域掃描（「看所有 session」）──

/// 根目錄底下一個沒被追蹤的專案資料夾，裡面每個名字一份夠大、剛寫過的對話紀錄。
fn global_fixture(names: &[&str]) -> Fixture {
    let fx = Fixture::new(TestProvider::new(None));
    let project = fx.dir.path().join("-work-app");
    fs::create_dir(&project).expect("建資料夾");
    let body = "x".repeat(GLOBAL_SCAN_ACTIVE_MIN_SIZE as usize);
    names.iter().for_each(|name| {
        fx.transcript(&format!("-work-app/{name}"), &body, 0);
    });
    *fx.provider.roots.lock().unwrap() = vec![fx.dir.path().to_path_buf()];
    fx
}

#[test]
fn global_scan_adopts_only_transcripts_of_running_sessions() {
    let mut fx = global_fixture(&["alive.jsonl", "dead.jsonl", "notes.txt"]);
    *fx.provider.live.lock().unwrap() = live(&["alive", "elsewhere"]);
    scan_global_project_dirs(&mut fx.world);
    assert_eq!(fx.adopted(), vec!["alive.jsonl"]);
    assert_eq!(fx.world.store.get(10).and_then(|a| a.directory_name.clone()).as_deref(), Some("app"));
    // 沒被認領的不算看過：之後開始跑了還能認領
    *fx.provider.live.lock().unwrap() = live(&["alive", "dead"]);
    scan_global_project_dirs(&mut fx.world);
    assert_eq!(fx.adopted(), vec!["alive.jsonl", "dead.jsonl"]);
}

#[test]
fn global_scan_adopts_nothing_when_no_session_is_running() {
    let mut fx = global_fixture(&["a.jsonl", "b.jsonl"]);
    *fx.provider.live.lock().unwrap() = live(&[]);
    scan_global_project_dirs(&mut fx.world);
    assert!(fx.adopted().is_empty());
}

#[test]
fn global_scan_looks_at_every_transcript_when_the_provider_keeps_no_record() {
    let mut fx = global_fixture(&["b.jsonl", "a.jsonl"]);
    let small = fx.transcript("-work-app/small.jsonl", "{}
", 0);
    let old = fx.transcript("-work-app/old.jsonl", &"x".repeat(GLOBAL_SCAN_ACTIVE_MIN_SIZE as usize), GLOBAL_SCAN_ACTIVE_MAX_AGE_MS + 1);
    scan_global_project_dirs(&mut fx.world);
    assert_eq!(fx.adopted(), vec!["a.jsonl", "b.jsonl"]);
    assert!(!is_tracked_by_agent(&fx.world, &small) && !is_tracked_by_agent(&fx.world, &old));
}

#[test]
fn session_file_listing_keeps_only_the_requested_sessions_in_name_order() {
    let fx = global_fixture(&["b.jsonl", "a.jsonl", "c.jsonl", "a.txt"]);
    let dir = fx.dir.path().join("-work-app").to_string_lossy().into_owned();
    let names = |files: Option<Vec<String>>| files.map(|files| files.iter().map(|f| file_name(f)).collect::<Vec<_>>());
    assert_eq!(names(jsonl_files_in(&dir)), Some(vec!["a.jsonl".to_owned(), "b.jsonl".to_owned(), "c.jsonl".to_owned()]));
    let wanted: BTreeSet<String> = ["c".to_owned(), "a".to_owned(), "missing".to_owned()].into_iter().collect();
    let listed = jsonl_files_of_sessions(SessionFiles { dir: &dir, sessions: Some(&wanted) });
    assert_eq!(names(listed), Some(vec!["a.jsonl".to_owned(), "c.jsonl".to_owned()]));
    assert_eq!(jsonl_files_in(&format!("{dir}-missing")), None);
}

#[test]
fn removes_an_external_agent_after_two_checks_find_its_session_ended() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("s1.jsonl", ACTIVE_RECORD, 0);
    fx.world.store.insert(AgentState { is_external: true, session_id: "s1".into(), jsonl_file: path.clone(), ..agent(1) });
    // 隊友沒有自己的程序可查，不移除
    fx.world.store.insert(AgentState { is_external: true, lead_agent_id: Some(1), session_id: "s1".into(), ..agent(2) });
    fx.world.store.insert(AgentState { is_external: true, agent_name: Some("tm".into()), session_id: "tm".into(), ..agent(3) });
    fx.world.transcript.known_jsonl_files.insert(&path);
    *fx.provider.live.lock().unwrap() = live(&[]);
    start_checks(&mut fx.world);

    fx.world.advance_time(EXTERNAL_ENDED_CHECK_INTERVAL_MS);
    assert!(fx.world.store.has(1), "一次不算數");
    fx.world.advance_time(EXTERNAL_ENDED_CHECK_INTERVAL_MS);
    assert!(!fx.world.store.has(1));
    assert!(fx.world.store.has(2) && fx.world.store.has(3));
    assert!(!fx.world.transcript.known_jsonl_files.contains(&path), "之後被接續時可以再認領");
}

#[test]
fn a_session_seen_running_between_checks_starts_over() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(AgentState { is_external: true, session_id: "s1".into(), ..agent(1) });
    *fx.provider.live.lock().unwrap() = live(&[]);
    ended_check_tick(&mut fx.world);
    *fx.provider.live.lock().unwrap() = live(&["s1"]);
    ended_check_tick(&mut fx.world);
    *fx.provider.live.lock().unwrap() = live(&[]);
    ended_check_tick(&mut fx.world);
    assert!(fx.world.store.has(1));
    ended_check_tick(&mut fx.world);
    assert!(!fx.world.store.has(1));
}

#[test]
fn removes_nothing_when_the_provider_keeps_no_record_of_running_sessions() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(AgentState { is_external: true, session_id: "s1".into(), ..agent(1) });
    *fx.provider.live.lock().unwrap() = None;
    (0..4).for_each(|_| ended_check_tick(&mut fx.world));
    assert!(fx.world.store.has(1));
}

#[test]
fn stale_check_removes_externals_whose_transcript_is_gone_only_with_hooks_off() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let gone = fx.dir.path().join("gone.jsonl").to_string_lossy().into_owned();
    fx.world.store.insert(AgentState { is_external: true, jsonl_file: gone, ..agent(1) });
    stale_check_tick(&mut fx.world);
    assert!(fx.world.store.has(1), "hook 開著時由 SessionEnd 負責");
    fx.world.transcript.settings.hooks_enabled = false;
    stale_check_tick(&mut fx.world);
    assert!(!fx.world.store.has(1));
}

// ── 團隊 session 歸屬 ──

fn team_fixture() -> (Fixture, String) {
    let fx = Fixture::new(TestProvider::with_team());
    let path = fx.transcript("tm.jsonl", ACTIVE_RECORD, 0);
    let team = fx.provider.team.as_ref().unwrap();
    team.session_meta
        .lock()
        .unwrap()
        .insert(to_path_key(&path), TeamMetadata { team_name: "t".into(), agent_name: Some("helper".into()) });
    (fx, path)
}

#[test]
fn leaves_a_tracked_leads_teammate_session_to_team_discovery() {
    let (mut fx, _) = team_fixture();
    fx.world.store.insert(AgentState { team_name: Some("t".into()), ..agent(1) });
    fx.scan();
    assert_eq!(fx.world.store.len(), 1);
}

#[test]
fn still_adopts_a_teammate_session_with_hooks_off_or_an_untracked_lead() {
    let (mut fx, _) = team_fixture();
    fx.world.transcript.settings.hooks_enabled = false;
    fx.world.store.insert(AgentState { team_name: Some("t".into()), ..agent(1) });
    fx.scan();
    assert_eq!(fx.world.store.len(), 2);

    let (mut fx, _) = team_fixture();
    fx.scan();
    assert_eq!(fx.adopted(), vec!["tm.jsonl"]);
}

#[test]
fn team_config_removes_teammates_no_longer_listed_or_whose_team_is_gone() {
    let fx = Fixture::new(TestProvider::with_team());
    let mut world = fx.world;
    let team = fx.provider.team.as_ref().unwrap();
    team.members.lock().unwrap().insert("t".into(), ["kept".to_owned()].into_iter().collect());
    let teammate = |id, team: &str, name: &str| AgentState {
        lead_agent_id: Some(1),
        team_name: Some(team.into()),
        agent_name: Some(name.into()),
        ..agent(id)
    };
    world.store.insert(agent(1));
    world.store.insert(teammate(2, "t", "kept"));
    world.store.insert(teammate(3, "t", "left"));
    world.store.insert(teammate(4, "gone", "x"));
    world.store.insert(AgentState { team_uses_tmux: Some(true), ..teammate(5, "gone", "tmux") });
    assert_eq!(scan_team_configs_for_removals(&world), vec![3, 4]);
}

// ── hook 認領與換檔 ──

#[test]
fn hook_adoption_watches_the_transcript_and_routes_the_session() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 0);
    let cwd = fx.dir.path().to_path_buf();
    adopt_external_session_from_hook(
        &mut fx.world,
        HookAdoption { session_id: "abc-session", transcript_path: Some(Path::new(&path)), cwd: &cwd },
    );
    let a = fx.world.store.agents().values().next().unwrap();
    assert!(a.hook_delivered && a.is_external && !a.hooks_only);
    assert_eq!(a.session_id, "abc-session");
    assert!(a.directory_name.is_some());
    assert_eq!(
        fx.world.transcript.link_calls,
        vec![LinkCall::Register { session_id: "abc-session".into(), agent_id: a.id }]
    );
    // 已經在追蹤就不再認領
    adopt_external_session_from_hook(
        &mut fx.world,
        HookAdoption { session_id: "abc-session", transcript_path: Some(Path::new(&path)), cwd: &cwd },
    );
    assert_eq!(fx.world.store.len(), 1);
}

#[test]
fn hook_adoption_without_a_transcript_creates_a_hooks_only_agent() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let cwd = fx.dir.path().join("my-app");
    adopt_external_session_from_hook(&mut fx.world, HookAdoption { session_id: "s", transcript_path: None, cwd: &cwd });
    let a = fx.world.store.agents().values().next().unwrap();
    assert!(a.hooks_only && a.hook_delivered && a.jsonl_file.is_empty());
    assert_eq!(a.directory_name.as_deref(), Some("my-app"));
}

#[test]
fn hook_adoption_respects_dismissals() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.transcript("abc.jsonl", ACTIVE_RECORD, 0);
    fx.world.transcript.dismissal.permanently_dismiss(Path::new(&path));
    let cwd = fx.dir.path().to_path_buf();
    adopt_external_session_from_hook(&mut fx.world, HookAdoption { session_id: "x", transcript_path: Some(Path::new(&path)), cwd: &cwd });
    assert!(fx.world.store.is_empty());
}

#[test]
fn reassigning_moves_the_agent_and_retires_the_old_transcript() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let old = fx.transcript("old.jsonl", ACTIVE_RECORD, 0);
    let new = fx.transcript("new.jsonl", &line(json!({"type": "x"})), 0);
    fx.world.store.insert(AgentState { jsonl_file: old.clone(), hook_delivered: true, ..agent(1) });
    reassign_agent_to_file(&mut fx.world, 1, &new);
    let a = fx.world.store.get(1).unwrap();
    assert_eq!((a.session_id.as_str(), a.jsonl_file.as_str()), ("new", new.as_str()));
    assert!(a.hook_delivered);
    assert!(fx.world.transcript.dismissal.is_permanently_dismissed(Path::new(&old)));
    assert!(is_watched(&fx.world, 1));
    // 新檔在測試裡的建立時間比手動時鐘晚，算「新的」：從頭讀
    assert_eq!(a.lines_processed, 1);
}
