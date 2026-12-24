//! agent 清單與廣播：`server/src/agentStateStore.ts`。
//!
//! 跟 TS 的差別與原因：
//! - TS 的 store 是 EventEmitter，任何模組都能 `on('broadcast')`。這裡只有兩種收聽者：
//!   1. WebSocket 連線（[`ClientChannel`]）：訂閱後收到 agentCreated／agentClosed（新增、刪除 agent 時）與每一則廣播。
//!   2. 影子 store 的「待送匣」（[`AgentStateStore::new_shadow`]）：子 agent 監看（subagentWatch.ts）用一個不顯示的
//!      store 解析子 agent 的對話紀錄，再把它的廣播翻譯到主 store。TS 在 emit 當下同步翻譯；這裡先放進待送匣，
//!      呼叫端處理完一行就 `drain_outbox()` 翻譯，順序相同。
//! - 借用規則：改 agent 的同時常常要廣播。`parts_mut()` 一次拿到 `&mut Agents` 與 `&Broadcaster`，
//!   不必先放開 agent 再廣播。新增、刪除 agent 一定要經過 store（才會發出 agentCreated／agentClosed）。
//! - 送給同一條連線的「廣播」與「直接回覆」走同一個 channel（同一個 [`ClientChannel`]），所以兩者的先後順序跟
//!   Node 在同一條 socket 上 send 的順序一致。
//! - `PIXEL_AGENTS_DEBUG_LOG`：設了就把每則廣播附加寫進那個檔案（e2e 測試除錯用），沒設零成本。

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use indexmap::IndexMap;
use tokio::sync::mpsc;

use super::adapter::StateAdapter;
use super::agent::{agent_created_message, to_persisted_agent, AgentState};
use super::messages::{AgentId, ServerMessage};
use super::schemas::PersistedAgent;

const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";

/// 一條 WebSocket 連線的送出端。內容是已序列化的 JSON 文字，同一則廣播只序列化一次、分給所有連線。
#[derive(Debug, Clone)]
pub struct ClientChannel {
    tx: mpsc::UnboundedSender<Arc<str>>,
}

impl ClientChannel {
    /// 建立一條連線的 channel；收的那一端交給 WebSocket 的送出工作。
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Arc<str>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    /// 送一則訊息給這條連線。連線已關閉時回 false（Node 的 safeSend 在 readyState 不是 OPEN 時也是默默不送）。
    pub fn send(&self, message: &ServerMessage) -> bool {
        self.send_text(Arc::from(message.to_json()))
    }

    pub fn send_text(&self, text: Arc<str>) -> bool {
        self.tx.send(text).is_ok()
    }

    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriberId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// 帶對 token 的連線：收得到所有廣播。
    Privileged,
    /// 唯讀：收不到操作者帳號用量（ServerMessage::is_privileged_only）。
    ReadOnly,
}

#[derive(Debug)]
struct Subscriber {
    id: SubscriberId,
    channel: ClientChannel,
    access: Access,
}

/// 把訊息送給所有訂閱的連線（與影子 store 的待送匣）。
///
/// 用 RefCell：World 只在自己的執行緒上跑，廣播要能在借著 `&mut Agents` 的同時呼叫（見模組說明）。
#[derive(Debug, Default)]
pub struct Broadcaster {
    subscribers: RefCell<Vec<Subscriber>>,
    next_id: RefCell<u64>,
    /// 影子 store 才有。
    outbox: Option<RefCell<Vec<ServerMessage>>>,
    debug_log: Option<PathBuf>,
}

impl Broadcaster {
    fn new(outbox: bool) -> Self {
        Self {
            subscribers: RefCell::new(Vec::new()),
            next_id: RefCell::new(0),
            outbox: outbox.then(|| RefCell::new(Vec::new())),
            debug_log: std::env::var_os(DEBUG_LOG_ENV).map(PathBuf::from),
        }
    }

    /// 廣播（TS 的 `store.broadcast`）：送給每條連線（唯讀連線略過帳號用量），影子 store 則放進待送匣。
    pub fn broadcast(&self, message: ServerMessage) {
        self.write_debug_log(&message);
        if !self.subscribers.borrow().is_empty() {
            self.fan_out(&message);
        }
        if let Some(outbox) = &self.outbox {
            outbox.borrow_mut().push(message);
        }
    }

    /// agentAdded／agentRemoved 事件：只送連線，不進待送匣、不寫除錯紀錄（TS 這兩個是另外的事件，不是 broadcast）。
    fn emit_lifecycle(&self, message: &ServerMessage) {
        if self.subscribers.borrow().is_empty() {
            return;
        }
        self.fan_out(message);
    }

    fn fan_out(&self, message: &ServerMessage) {
        let text: Arc<str> = Arc::from(message.to_json());
        // 唯讀連線：帳號用量這類不送；有的訊息要拿掉一部分（大多數時候沒有唯讀連線，不必先算）
        let has_viewers = self.subscribers.borrow().iter().any(|subscriber| subscriber.access == Access::ReadOnly);
        let viewer_text = match message.read_only_version().filter(|_| has_viewers) {
            Some(version) => Arc::from(version.to_json()),
            None => Arc::clone(&text),
        };
        let privileged_only = message.is_privileged_only();
        // 送失敗代表那條連線已經關了：順手移除，免得之後每則廣播都再試一次。
        self.subscribers.borrow_mut().retain(|subscriber| match subscriber.access {
            Access::ReadOnly => privileged_only || subscriber.channel.send_text(Arc::clone(&viewer_text)),
            Access::Privileged => subscriber.channel.send_text(Arc::clone(&text)),
        });
    }

    pub fn subscribe(&self, channel: ClientChannel, access: Access) -> SubscriberId {
        let id = {
            let mut next = self.next_id.borrow_mut();
            *next += 1;
            SubscriberId(*next)
        };
        self.subscribers.borrow_mut().push(Subscriber { id, channel, access });
        id
    }

    pub fn unsubscribe(&self, id: SubscriberId) {
        self.subscribers.borrow_mut().retain(|subscriber| subscriber.id != id);
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers.borrow().len()
    }

    /// 取出影子 store 待送匣裡的廣播（依廣播順序）。一般 store 永遠是空的。
    pub fn drain_outbox(&self) -> Vec<ServerMessage> {
        self.outbox.as_ref().map(|outbox| outbox.take()).unwrap_or_default()
    }

    fn write_debug_log(&self, message: &ServerMessage) {
        let Some(path) = &self.debug_log else { return };
        // 除錯紀錄寫不進去不能影響 server（TS 也是吞掉），但至少在 stderr 留一行。
        let line = debug_log_line(message);
        let written = OpenOptions::new().create(true).append(true).open(path).and_then(|mut file| file.write_all(line.as_bytes()));
        if let Err(error) = written {
            eprintln!("[Pixel Agents] 寫除錯紀錄 {} 失敗：{error}", path.display());
        }
    }
}

/// 除錯紀錄的一行：`<時間> BCAST <type> id=.. toolName=.. status=.. parentToolId=.. toolId=..`。
fn debug_log_line(message: &ServerMessage) -> String {
    let value = serde_json::to_value(message).unwrap_or_default();
    let extras: Vec<String> = ["id", "toolName", "status", "parentToolId", "toolId"]
        .iter()
        .filter_map(|key| value.get(*key).map(|v| format!("{key}={}", v.as_str().map_or_else(|| v.to_string(), str::to_owned))))
        .collect();
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("{millis} BCAST {} {}\n", message.type_name(), extras.join(" "))
}

/// agent 清單本身：可以讀、可以就地修改，但不能新增或刪除（那要經過 store 才會發事件）。
/// 依加入順序走訪（跟 JS 的 Map 一樣）。
#[derive(Debug, Default)]
pub struct Agents {
    map: IndexMap<AgentId, AgentState>,
}

impl Agents {
    pub fn get(&self, id: AgentId) -> Option<&AgentState> {
        self.map.get(&id)
    }

    pub fn get_mut(&mut self, id: AgentId) -> Option<&mut AgentState> {
        self.map.get_mut(&id)
    }

    pub fn contains(&self, id: AgentId) -> bool {
        self.map.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// 目前所有 id（複製一份，方便邊走訪邊刪除）。
    pub fn ids(&self) -> Vec<AgentId> {
        self.map.keys().copied().collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (AgentId, &AgentState)> {
        self.map.iter().map(|(id, agent)| (*id, agent))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (AgentId, &mut AgentState)> {
        self.map.iter_mut().map(|(id, agent)| (*id, agent))
    }

    pub fn values(&self) -> impl Iterator<Item = &AgentState> {
        self.map.values()
    }
}

/// agent 狀態的唯一擁有者。
pub struct AgentStateStore {
    agents: Agents,
    bus: Broadcaster,
    /// 下一個新 agent 的 id（TS 的 `nextAgentId.current`）。
    pub next_agent_id: AgentId,
    adapter: Option<Arc<dyn StateAdapter>>,
}

impl Default for AgentStateStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentStateStore {
    pub fn new() -> Self {
        Self { agents: Agents::default(), bus: Broadcaster::new(false), next_agent_id: 1, adapter: None }
    }

    /// 影子 store：廣播進待送匣（見模組說明），id 從 `first_id` 開始。
    pub fn new_shadow(first_id: AgentId) -> Self {
        Self { agents: Agents::default(), bus: Broadcaster::new(true), next_agent_id: first_id, adapter: None }
    }

    // ── 儲存介面 ──

    pub fn set_adapter(&mut self, adapter: Arc<dyn StateAdapter>) {
        self.adapter = Some(adapter);
    }

    pub fn adapter(&self) -> Option<&Arc<dyn StateAdapter>> {
        self.adapter.as_ref()
    }

    // ── 讀 ──

    pub fn agents(&self) -> &Agents {
        &self.agents
    }

    pub fn get(&self, id: AgentId) -> Option<&AgentState> {
        self.agents.get(id)
    }

    pub fn get_mut(&mut self, id: AgentId) -> Option<&mut AgentState> {
        self.agents.get_mut(id)
    }

    pub fn has(&self, id: AgentId) -> bool {
        self.agents.contains(id)
    }

    pub fn len(&self) -> usize {
        self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// 同時拿到可改的 agent 清單與廣播器（改了就廣播的常見寫法）。
    pub fn parts_mut(&mut self) -> (&mut Agents, &Broadcaster) {
        (&mut self.agents, &self.bus)
    }

    pub fn bus(&self) -> &Broadcaster {
        &self.bus
    }

    // ── 寫（會發事件）──

    /// TS 的 `set`：新的 id 會發 agentCreated；同一個 id 覆寫不發（但照樣取代內容，位置不變）。
    pub fn insert(&mut self, agent: AgentState) {
        let id = agent.id;
        let is_new = !self.agents.map.contains_key(&id);
        let message = is_new.then(|| agent_created_message(&agent));
        self.agents.map.insert(id, agent);
        if let Some(message) = message {
            self.bus.emit_lifecycle(&message);
        }
    }

    /// TS 的 `delete`：存在才發 agentClosed。回傳被刪掉的 agent。
    pub fn remove(&mut self, id: AgentId) -> Option<AgentState> {
        let removed = self.agents.map.shift_remove(&id)?;
        self.bus.emit_lifecycle(&ServerMessage::AgentClosed { id });
        Some(removed)
    }

    /// TS 的 `clear`：不發任何事件（跟 TS 一樣，只有測試用到）。
    pub fn clear(&mut self) {
        self.agents.map.clear();
    }

    pub fn broadcast(&self, message: ServerMessage) {
        self.bus.broadcast(message);
    }

    // ── 存檔 ──

    /// 把所有 agent 存到儲存介面（同步寫檔；只能在 World 執行緒或 spawn_blocking 裡呼叫）。沒有儲存介面就什麼都不做。
    pub fn persist(&self) {
        let Some(adapter) = &self.adapter else { return };
        let persisted: Vec<PersistedAgent> = self.agents.values().filter_map(to_persisted_agent).collect();
        adapter.save_agents(&persisted);
    }

    pub fn load_persisted_agents(&self) -> Vec<PersistedAgent> {
        self.adapter.as_ref().map(|adapter| adapter.load_agents()).unwrap_or_default()
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Mutex;

    use indexmap::IndexMap;
    use serde_json::Value;

    use super::*;
    use crate::core::adapter::AdapterSetting;
    use crate::core::schemas::PersistedSeat;

    /// 測試用的記憶體儲存介面。
    #[derive(Default)]
    pub struct MemoryAdapter {
        pub agents: Mutex<Vec<PersistedAgent>>,
        pub saves: Mutex<usize>,
    }

    impl StateAdapter for MemoryAdapter {
        fn load_agents(&self) -> Vec<PersistedAgent> {
            self.agents.lock().expect("測試鎖").clone()
        }
        fn save_agents(&self, agents: &[PersistedAgent]) {
            *self.agents.lock().expect("測試鎖") = agents.to_vec();
            *self.saves.lock().expect("測試鎖") += 1;
        }
        fn load_seats(&self) -> IndexMap<String, PersistedSeat> {
            IndexMap::new()
        }
        fn save_seats(&self, _seats: &IndexMap<String, PersistedSeat>) {}
        fn load_card_order(&self) -> Vec<AgentId> {
            Vec::new()
        }
        fn save_card_order(&self, _order: &[AgentId]) {}
        fn get_setting(&self, _key: AdapterSetting) -> Option<Value> {
            None
        }
        fn set_setting(&self, _key: AdapterSetting, _value: Value) {}
    }

    /// 測試用：訂閱一條連線，回傳收到的 JSON 解析結果。
    pub fn subscribe(store: &AgentStateStore, access: Access) -> mpsc::UnboundedReceiver<Arc<str>> {
        let (channel, rx) = ClientChannel::new();
        store.bus().subscribe(channel, access);
        rx
    }

    pub fn received(rx: &mut mpsc::UnboundedReceiver<Arc<str>>) -> Vec<Value> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .map(|text| serde_json::from_str(&text).expect("合法 JSON"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{received, subscribe, MemoryAdapter};
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::messages::UsageWindow;
    use serde_json::json;

    #[test]
    fn insert_get_has_remove_and_len() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        store.insert(agent(2));
        assert!(store.has(1) && store.has(2));
        assert_eq!(store.len(), 2);
        assert_eq!(store.get(1).map(|a| a.session_id.as_str()), Some("session-1"));
        assert!(store.remove(1).is_some());
        assert!(!store.has(1));
        assert_eq!(store.len(), 1);
        store.clear();
        assert!(store.is_empty());
    }

    #[test]
    fn iteration_follows_insertion_order_even_after_removal() {
        let mut store = AgentStateStore::new();
        for id in [5, 1, 9, 3] {
            store.insert(agent(id));
        }
        store.remove(1);
        assert_eq!(store.agents().ids(), vec![5, 9, 3]);
        let sessions: Vec<&str> = store.agents().values().map(|a| a.session_id.as_str()).collect();
        assert_eq!(sessions, vec!["session-5", "session-9", "session-3"]);
    }

    #[test]
    fn agent_created_fires_only_for_new_ids() {
        let mut store = AgentStateStore::new();
        let mut rx = subscribe(&store, Access::Privileged);
        store.insert(agent(1));
        store.insert(AgentState { palette: Some(3), ..agent(1) });
        let messages = received(&mut rx);
        assert_eq!(messages, vec![json!({ "type": "agentCreated", "id": 1 })]);
        assert_eq!(store.get(1).and_then(|a| a.palette), Some(3));
    }

    #[test]
    fn agent_closed_fires_only_for_existing_ids() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        let mut rx = subscribe(&store, Access::Privileged);
        assert!(store.remove(2).is_none());
        assert!(store.remove(1).is_some());
        assert_eq!(received(&mut rx), vec![json!({ "type": "agentClosed", "id": 1 })]);
    }

    #[test]
    fn unsubscribe_stops_delivery_and_every_subscriber_gets_each_message() {
        let store = AgentStateStore::new();
        let (first, mut first_rx) = ClientChannel::new();
        let (second, mut second_rx) = ClientChannel::new();
        let first_id = store.bus().subscribe(first, Access::Privileged);
        store.bus().subscribe(second, Access::Privileged);
        store.broadcast(ServerMessage::AgentToolsClear { id: 1 });
        store.bus().unsubscribe(first_id);
        store.broadcast(ServerMessage::AgentToolsClear { id: 2 });
        assert_eq!(received(&mut first_rx).len(), 1);
        assert_eq!(received(&mut second_rx).len(), 2);
    }

    #[test]
    fn closed_connections_are_pruned_on_the_next_broadcast() {
        let store = AgentStateStore::new();
        let rx = subscribe(&store, Access::Privileged);
        drop(rx);
        assert_eq!(store.bus().subscriber_count(), 1);
        store.broadcast(ServerMessage::AgentToolsClear { id: 1 });
        assert_eq!(store.bus().subscriber_count(), 0);
    }

    #[test]
    fn read_only_connections_never_receive_account_usage() {
        let store = AgentStateStore::new();
        let mut read_only = subscribe(&store, Access::ReadOnly);
        let mut privileged = subscribe(&store, Access::Privileged);
        store.broadcast(ServerMessage::UsageLimits {
            provider_id: "claude".into(),
            five_hour: Some(UsageWindow { used_percentage: 10.0, resets_at: 1 }),
            seven_day: None,
            updated_at: None,
        });
        store.broadcast(ServerMessage::AgentToolsClear { id: 1 });
        assert_eq!(received(&mut read_only), vec![json!({ "type": "agentToolsClear", "id": 1 })]);
        assert_eq!(received(&mut privileged).len(), 2);
    }

    #[test]
    fn shadow_store_queues_broadcasts_but_not_lifecycle_events() {
        let mut shadow = AgentStateStore::new_shadow(1_000_000);
        assert_eq!(shadow.next_agent_id, 1_000_000);
        shadow.insert(agent(1_000_000));
        shadow.broadcast(ServerMessage::AgentToolsClear { id: 1_000_000 });
        shadow.broadcast(ServerMessage::AgentToolPermission { id: 1_000_000 });
        assert_eq!(
            shadow.bus().drain_outbox(),
            vec![ServerMessage::AgentToolsClear { id: 1_000_000 }, ServerMessage::AgentToolPermission { id: 1_000_000 }]
        );
        assert!(shadow.bus().drain_outbox().is_empty());
        assert!(AgentStateStore::new().bus().drain_outbox().is_empty());
    }

    #[test]
    fn parts_mut_allows_mutating_while_broadcasting() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        let mut rx = subscribe(&store, Access::Privileged);
        let (agents, bus) = store.parts_mut();
        if let Some(a) = agents.get_mut(1) {
            a.is_waiting = true;
            bus.broadcast(ServerMessage::AgentToolsClear { id: a.id });
        }
        assert!(store.get(1).is_some_and(|a| a.is_waiting));
        assert_eq!(received(&mut rx).len(), 1);
    }

    #[test]
    fn persist_saves_every_agent_but_spawn_children() {
        let mut store = AgentStateStore::new();
        let adapter = Arc::new(MemoryAdapter::default());
        store.set_adapter(adapter.clone());
        store.insert(agent(1));
        store.insert(AgentState { spawn_tool_use_id: Some("toolu".into()), lead_agent_id: Some(1), ..agent(2) });
        store.persist();
        let saved = adapter.agents.lock().expect("測試鎖").clone();
        assert_eq!(saved.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(store.load_persisted_agents().len(), 1);
    }

    #[test]
    fn persist_and_load_without_adapter_are_no_ops() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        store.persist();
        assert!(store.load_persisted_agents().is_empty());
        assert!(store.adapter().is_none());
    }

    #[test]
    fn debug_log_line_names_the_type_and_ids() {
        let line = debug_log_line(&ServerMessage::AgentToolDone { id: 4, tool_id: "t".into() });
        assert!(line.contains("BCAST agentToolDone id=4 toolId=t"), "{line}");
    }
}
