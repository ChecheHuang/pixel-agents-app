//! 跨子模組的測試：順序保證（同一條連線依序處理、requestDiagnostics 是屏障）、設定的廣播對象、程序內呼叫的純計算部分。
//! 其他區塊在這個 worktree 裡還是 `todo!()`，所以只走不需要它們的路（設定、診斷、忽略、關掉不存在的 agent）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

use super::execute::{run_world_step, StepTarget};
use super::route::{route, Command};
use super::*;
use crate::core::adapter::{AdapterSetting, StateAdapter};
use crate::core::agent::test_support::agent;
use crate::core::agent::AgentState;
use crate::core::paths::AppPaths;
use crate::core::provider::test_support::FakeProvider;
use crate::core::schemas::{PersistedAgent, PersistedSeat};
use crate::core::store::AgentStateStore;
use crate::core::world::{RuntimeHandle, WorldDeps, WorldThread};

/// 會記住設定的記憶體 adapter（core 的 MemoryAdapter 不記設定）。
#[derive(Default)]
struct SettingsAdapter {
    settings: Mutex<HashMap<AdapterSetting, Value>>,
}

impl StateAdapter for SettingsAdapter {
    fn load_agents(&self) -> Vec<PersistedAgent> {
        Vec::new()
    }
    fn save_agents(&self, _agents: &[PersistedAgent]) {}
    fn load_seats(&self) -> IndexMap<String, PersistedSeat> {
        IndexMap::new()
    }
    fn save_seats(&self, _seats: &IndexMap<String, PersistedSeat>) {}
    fn load_card_order(&self) -> Vec<AgentId> {
        Vec::new()
    }
    fn save_card_order(&self, _order: &[AgentId]) {}
    fn get_setting(&self, key: AdapterSetting) -> Option<Value> {
        self.settings.lock().expect("測試鎖").get(&key).cloned()
    }
    fn set_setting(&self, key: AdapterSetting, value: Value) {
        self.settings.lock().expect("測試鎖").insert(key, value);
    }
}

struct Harness {
    thread: WorldThread,
    runtime: RuntimeHandle,
    _home: tempfile::TempDir,
}

impl Harness {
    fn start() -> Self {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let thread = WorldThread::spawn(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::new(AppPaths::new(home.path().to_path_buf())),
            adapter: Some(Arc::new(SettingsAdapter::default())),
        })
        .expect("開得了 World 執行緒");
        let runtime = thread.handle();
        Self { thread, runtime, _home: home }
    }

    /// 開一條連線（訂閱廣播），回傳送回覆用的 target 與收的那一端。
    async fn connect(&self, access: Access) -> (StepTarget, UnboundedReceiver<Arc<str>>) {
        let (channel, rx) = ClientChannel::new();
        let subscribed = channel.clone();
        self.runtime.call(move |world| world.store.bus().subscribe(subscribed, access)).await.expect("World 還在");
        (StepTarget { channel, host_directory: std::env::temp_dir() }, rx)
    }

    /// 模擬 http 區塊的連線迴圈：一則一則 route 再 await 處理完（只接受只需要 World 的訊息）。
    async fn send_all(&self, target: &StepTarget, messages: Vec<Value>) {
        for message in messages {
            match route(message.clone(), Access::Privileged) {
                Command::OnWorld(step) => run_world_step(&self.runtime, target.clone(), step).await.expect("World 還在"),
                Command::Ignore => {}
                other => panic!("測試只送只需要 World 的訊息，{message} 卻是 {other:?}"),
            }
        }
    }

    fn stop(self) {
        self.thread.stop(|_| {}).expect("停得了");
    }
}

fn drain(rx: &mut UnboundedReceiver<Arc<str>>) -> Vec<Value> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|text| serde_json::from_str(&text).expect("合法 JSON")).collect()
}

fn types(messages: &[Value]) -> Vec<&str> {
    messages.iter().map(|m| m["type"].as_str().unwrap_or("?")).collect()
}

#[tokio::test]
async fn messages_on_one_connection_take_effect_in_order_and_diagnostics_is_a_barrier() {
    let harness = Harness::start();
    let (sender, mut sender_rx) = harness.connect(Access::Privileged).await;
    harness
        .send_all(
            &sender,
            vec![
                json!({ "type": "setBypassPermissions", "enabled": true }),
                json!({ "type": "setSoundEnabled", "enabled": false }),
                json!({ "type": "focusAgent", "id": 1 }),
                json!({ "type": "setBypassPermissions", "enabled": false }),
                json!({ "type": "requestDiagnostics" }),
            ],
        )
        .await;
    // await 回來的那一刻，前面每一則的回覆都已經在 channel 裡、而且在診斷之前；之後沒有任何遲到的回覆。
    let received = drain(&mut sender_rx);
    assert_eq!(types(&received), ["bypassPermissionsUpdated", "bypassPermissionsUpdated", "agentDiagnostics"]);
    assert_eq!(received[0]["enabled"], json!(true));
    assert_eq!(received[1]["enabled"], json!(false));
    assert_eq!(received[2], json!({ "type": "agentDiagnostics", "agents": [] }));
    harness.stop();
}

#[tokio::test]
async fn diagnostics_answer_only_the_sender() {
    let harness = Harness::start();
    // 先加 agent 再連線：加入時的 agentCreated 廣播不在這個測試的範圍。
    harness
        .runtime
        .call(|world| world.store.insert(AgentState { project_dir: "/nowhere".into(), jsonl_file: "/nowhere/x.jsonl".into(), ..agent(4) }))
        .await
        .expect("World 還在");
    let (sender, mut sender_rx) = harness.connect(Access::Privileged).await;
    let (_observer, mut observer_rx) = harness.connect(Access::Privileged).await;
    harness.send_all(&sender, vec![json!({ "type": "requestDiagnostics" })]).await;
    let received = drain(&mut sender_rx);
    assert_eq!(types(&received), ["agentDiagnostics"]);
    assert_eq!(received[0]["agents"][0]["id"], json!(4));
    assert_eq!(received[0]["agents"][0]["jsonlExists"], json!(false));
    assert!(drain(&mut observer_rx).is_empty(), "診斷不是廣播");
    harness.stop();
}

#[tokio::test]
async fn plain_settings_are_stored_silently_like_the_golden() {
    // ws-messages：setSoundEnabled、setAlwaysShowLabels…… 兩個分頁都沒收到任何東西。
    let harness = Harness::start();
    let (sender, mut sender_rx) = harness.connect(Access::Privileged).await;
    let (_observer, mut observer_rx) = harness.connect(Access::Privileged).await;
    harness
        .send_all(
            &sender,
            vec![
                json!({ "type": "setSoundEnabled", "enabled": false }),
                json!({ "type": "setLastSeenVersion", "version": "1.2.3" }),
                json!({ "type": "setAlwaysShowLabels", "enabled": true }),
                json!({ "type": "setGhostHeadlessAgents", "enabled": true }),
                json!({ "type": "setHooksInfoShown" }),
                json!({ "type": "setShowAreas", "enabled": true }),
                json!({ "type": "setWatchAllSessions", "enabled": true }),
            ],
        )
        .await;
    assert!(drain(&mut sender_rx).is_empty());
    assert!(drain(&mut observer_rx).is_empty());
    let (watching, version, info_shown) = harness
        .runtime
        .call(|world| {
            let adapter = world.store.adapter().expect("有 adapter");
            (
                world.transcript.settings.watch_all_sessions,
                adapter.get_setting(AdapterSetting::LastSeenVersion),
                adapter.get_setting(AdapterSetting::HooksInfoShown),
            )
        })
        .await
        .expect("World 還在");
    // 掃描器的開關跟著改（TS 的 runtime.watchAllSessions.current）。
    assert!(watching);
    assert_eq!(version, Some(json!("1.2.3")));
    assert_eq!(info_shown, Some(json!(true)));
    harness.stop();
}

#[tokio::test]
async fn bypass_permissions_reaches_every_office_including_read_only_ones() {
    // ws-messages「setBypassPermissions true」：兩個分頁都收到；唯讀的辦公室也要知道（不是帳號資料）。
    let harness = Harness::start();
    let (sender, mut sender_rx) = harness.connect(Access::Privileged).await;
    let (_viewer, mut viewer_rx) = harness.connect(Access::ReadOnly).await;
    harness.send_all(&sender, vec![json!({ "type": "setBypassPermissions", "enabled": true })]).await;
    let expected = vec![json!({ "type": "bypassPermissionsUpdated", "enabled": true })];
    assert_eq!(drain(&mut sender_rx), expected);
    assert_eq!(drain(&mut viewer_rx), expected);
    harness.stop();
}

#[tokio::test]
async fn agent_names_are_answered_to_the_sender_and_renames_reach_every_office() {
    // 工坊專用的名字訊息（Node 版沒有）：requestAgentNames 只回發訊者；renameAgent 改了才廣播（含唯讀的辦公室），
    // 一樣的名字不再廣播；importAgentNames 只補沒有名字的 session；唯讀連線改不了名字。
    const SESSION: &str = "11111111-1111-4111-8111-111111111111";
    let harness = Harness::start();
    harness.runtime.call(|world| world.store.insert(AgentState { session_id: SESSION.into(), ..agent(4) })).await.expect("World 還在");
    let (sender, mut sender_rx) = harness.connect(Access::Privileged).await;
    let (_viewer, mut viewer_rx) = harness.connect(Access::ReadOnly).await;
    harness.send_all(&sender, vec![json!({ "type": "requestAgentNames" })]).await;
    assert_eq!(
        drain(&mut sender_rx),
        vec![json!({ "type": "agentNames", "agents": { "4": { "sessionId": SESSION, "chosen": false } }, "sessions": {} })]
    );
    assert!(drain(&mut viewer_rx).is_empty(), "查詢不是廣播");

    harness
        .send_all(
            &sender,
            vec![
                json!({ "type": "renameAgent", "id": 4, "name": "小明", "chosen": true }),
                json!({ "type": "renameAgent", "id": 4, "name": "小明" }),
                json!({ "type": "importAgentNames", "sessions": { SESSION: { "name": "舊的", "chosen": false } } }),
            ],
        )
        .await;
    let expected = vec![json!({
        "type": "agentNames",
        "agents": { "4": { "sessionId": SESSION, "name": "小明", "chosen": true } },
        "sessions": { SESSION: "小明" }
    })];
    assert_eq!(drain(&mut sender_rx), expected);
    assert_eq!(drain(&mut viewer_rx), expected);
    assert!(matches!(route(json!({ "type": "renameAgent", "id": 4, "name": "x" }), Access::ReadOnly), Command::Refuse { .. }));
    harness.stop();
}

#[test]
fn agent_snapshots_list_agents_in_order_with_terminal_ownership() {
    let mut store = AgentStateStore::new();
    let mut busy = AgentState { palette: Some(3), directory_name: Some("proj".into()), ..agent(2) };
    busy.active_tool_names.insert("toolu_1".into(), "Read".into());
    store.insert(busy);
    store.insert(AgentState { is_external: true, is_waiting: true, ..agent(7) });
    let snapshot = snapshot_agents(store.agents(), |id| id == 2);
    assert_eq!(snapshot.iter().map(|a| a.id).collect::<Vec<_>>(), vec![2, 7]);
    assert!(snapshot[0].has_terminal && !snapshot[1].has_terminal);
    assert_eq!(snapshot[0].active_tools, vec!["Read"]);
    assert_eq!(snapshot[0].directory_name.as_deref(), Some("proj"));
    assert!(snapshot[1].is_external && snapshot[1].is_waiting);
    let value = serde_json::to_value(&snapshot[1]).expect("可序列化");
    assert_eq!(value["sessionId"], json!("session-7"));
}

#[test]
fn in_process_directory_saves_build_the_same_message_as_the_ws_path() {
    let request = SaveDirectoryRequest { path: "/p".into(), name: None, previous_path: Some("/old".into()) };
    assert_eq!(Value::Object(request.to_message()), json!({ "path": "/p", "previousPath": "/old" }));
}
