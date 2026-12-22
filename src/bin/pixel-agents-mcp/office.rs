//! 連 pixel-agents server 的 /ws：拿 agent 清單與狀態、開新 agent。
//! 每次工具呼叫都重新連一次再斷開，不常駐：MCP 呼叫頻率低，這樣不必處理斷線重連，狀態也一定是最新的。

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{SocketAddr, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tungstenite::{protocol::WebSocketConfig, Message, WebSocket};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(15);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
// 辦公室素材（家具圖、角色圖）會在 webviewReady 後一次送來，可能好幾 MB
const MAX_MESSAGE_BYTES: usize = 256 << 20;

/// 頁面上「?」的判斷（agent-status.js）也是這兩個工具狀態
const QUESTION_TOOL_STATUSES: [&str; 2] = ["等你回答", "使用 ExitPlanMode"];

pub type Socket = WebSocket<TcpStream>;

fn read_token() -> Result<String, String> {
    let home = std::env::home_dir().ok_or("找不到家目錄")?;
    let path = home.join(".pixel-agents").join("standalone-token");
    let token = std::fs::read_to_string(&path)
        .map_err(|e| format!("讀不到 pixel-agents 的 token（{}）：{e}。請先開啟 Pixel Agents 小程式", path.display()))?;
    let token = token.trim().to_owned();
    // token 會放進網址，只接受不必編碼的字元
    let is_safe = !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !is_safe {
        return Err("pixel-agents 的 token 格式不認得".into());
    }
    Ok(token)
}

fn server_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], crate::app_port::port()))
}

/// 只連 127.0.0.1；不帶 Origin、Host 是 127.0.0.1，server 才會給 privileged 權限
pub fn connect(path: &str, read_timeout: Duration) -> Result<Socket, String> {
    let token = read_token()?;
    let port = crate::app_port::port();
    let stream = TcpStream::connect_timeout(&server_addr(), CONNECT_TIMEOUT)
        .map_err(|e| format!("連不上 pixel-agents server（127.0.0.1:{port}）：{e}。請先開啟 Pixel Agents 小程式"))?;
    stream
        .set_read_timeout(Some(read_timeout))
        .map_err(|e| format!("設定逾時失敗：{e}"))?;
    let url = format!("ws://127.0.0.1:{port}{path}?token={token}");
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (socket, _) = tungstenite::client::client_with_config(url.as_str(), stream, Some(config))
        .map_err(|e| format!("跟 pixel-agents server 握手失敗：{e}"))?;
    Ok(socket)
}

/// 讀下一則文字訊息；server 關閉連線時把原因帶出來
pub fn next_text(socket: &mut Socket) -> Result<String, String> {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => return Ok(text.as_str().to_owned()),
            Ok(Message::Close(frame)) => {
                let reason = frame.map(|f| f.reason.as_str().to_owned()).unwrap_or_default();
                return Err(format!("pixel-agents server 關閉了連線（{reason}）"));
            }
            Ok(_) => continue,
            Err(e) => return Err(format!("讀取 pixel-agents server 訊息失敗：{e}")),
        }
    }
}

pub fn send_json(socket: &mut Socket, message: &Value) -> Result<(), String> {
    socket
        .send(Message::text(message.to_string()))
        .map_err(|e| format!("送訊息給 pixel-agents server 失敗：{e}"))
}

/// 關閉後最多再等 server 多久把連線收掉
const CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

pub fn close(mut socket: Socket) {
    let _ = socket.close(None);
    let _ = socket.flush();
    // 等 server 回 Close 再放手：這邊還有沒讀的資料（例如終端機的輸出）就直接關 TCP，系統會送 reset，
    // server 那邊還沒讀到的訊息（剛送出的 Enter）會被整個丟掉。讀到連線關閉、出錯或逾時為止
    let _ = socket.get_ref().set_read_timeout(Some(CLOSE_DRAIN_TIMEOUT));
    let deadline = Instant::now() + CLOSE_DRAIN_TIMEOUT;
    while Instant::now() < deadline && socket.read().is_ok() {}
}

/// 訊息都是 `{"type":"…",…}` 開頭；先切出 type，不相干的大訊息（素材圖）就不必整包解析
fn message_type(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("{\"type\":\"")?;
    Some(&rest[..rest.find('"')?])
}

const RELEVANT_TYPES: [&str; 15] = [
    "existingAgents",
    "agentCreated",
    "agentClosed",
    "agentStatus",
    "agentToolStart",
    "agentToolDone",
    "agentToolsClear",
    "agentToolPermission",
    "agentToolPermissionClear",
    "terminalSessionOpened",
    "terminalSessionClosed",
    "conversationsLoaded",
    "agentDiagnostics",
    "officeAccess",
    "agentNames",
];

fn parse_relevant(text: &str) -> Option<Value> {
    let kind = message_type(text);
    if kind.is_some_and(|kind| !RELEVANT_TYPES.contains(&kind)) {
        return None;
    }
    serde_json::from_str(text).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Question,
    Permission,
    Working,
    Idle,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Question => "在等你回答",
            Status::Permission => "在等權限",
            Status::Working => "工作中",
            Status::Idle => "閒置",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Status::Question => "question",
            Status::Permission => "permission",
            Status::Working => "working",
            Status::Idle => "idle",
        }
    }
}

#[derive(Clone, Default)]
struct Tool {
    status: String,
    is_permission_active: bool,
}

#[derive(Clone, Default)]
pub struct Agent {
    pub id: u64,
    pub directory_name: Option<String>,
    pub directory_path: Option<String>,
    pub title: Option<String>,
    /// 用它找對話紀錄（見 transcript.rs）。server 的 agentNames 每個 agent 都有；對話清單（conversationsLoaded）也會給
    pub session_id: Option<String>,
    /// 名字（server 的 agentNames；使用者在工坊取的或自動取的）。沒取名是 None
    pub name: Option<String>,
    pub is_external: bool,
    pub has_terminal: bool,
    is_active: bool,
    is_permission_wait: bool,
    tools: BTreeMap<String, Tool>,
}

impl Agent {
    fn new(id: u64) -> Self {
        Agent { id, ..Agent::default() }
    }

    /// 只有 id 的空 agent（其他模組的測試要造假資料用，欄位是私有的）
    #[cfg(test)]
    pub fn with_id(id: u64) -> Self {
        Agent { id, ..Agent::default() }
    }

    /// 跟頁面的 statusOf 一樣：問問題時也會有權限通知，「在等你回答」優先
    pub fn status(&self) -> Status {
        if self.tools.values().any(|t| QUESTION_TOOL_STATUSES.contains(&t.status.as_str())) {
            return Status::Question;
        }
        if self.is_permission_wait || self.tools.values().any(|t| t.is_permission_active) {
            return Status::Permission;
        }
        if self.is_active {
            return Status::Working;
        }
        Status::Idle
    }
}

#[derive(Default)]
pub struct Office {
    pub agents: BTreeMap<u64, Agent>,
    pub is_privileged: bool,
}

fn id_field(message: &Value, key: &str) -> Option<u64> {
    message.get(key)?.as_u64()
}

fn str_field(message: &Value, key: &str) -> Option<String> {
    Some(message.get(key)?.as_str()?.to_owned())
}

impl Office {
    fn update_agent(mut self, id: u64, update: impl FnOnce(&mut Agent)) -> Self {
        update(self.agents.entry(id).or_insert_with(|| Agent::new(id)));
        self
    }

    /// 只更新已知的 agent；agent 關閉後才到的訊息不要把它加回來
    fn update_known(mut self, id: u64, update: impl FnOnce(&mut Agent)) -> Self {
        if let Some(agent) = self.agents.get_mut(&id) {
            update(agent);
        }
        self
    }

    fn apply_existing(self, message: &Value) -> Self {
        let ids: Vec<u64> = message
            .get("agents")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let names = message.get("directoryNames");
        let externals = message.get("externalAgents");
        ids.into_iter().fold(self, |office, id| {
            let key = id.to_string();
            office.update_agent(id, |agent| {
                agent.directory_name = names.and_then(|n| n.get(&key)).and_then(Value::as_str).map(str::to_owned);
                agent.is_external = externals.and_then(|e| e.get(&key)).and_then(Value::as_bool).unwrap_or(false);
            })
        })
    }

    /// server 的名字與 session：只更新已知的 agent（名字訊息比 agent 清單晚到也一樣）
    fn apply_names(self, message: &Value) -> Self {
        let Some(entries) = message.get("agents").and_then(Value::as_object) else { return self };
        entries.iter().fold(self, |office, (key, entry)| {
            let Ok(id) = key.parse::<u64>() else { return office };
            let name = str_field(entry, "name").filter(|name| !name.is_empty());
            let session_id = str_field(entry, "sessionId");
            office.update_known(id, |agent| {
                agent.name = name;
                agent.session_id = agent.session_id.take().or(session_id);
            })
        })
    }

    fn apply_conversations(self, message: &Value) -> Self {
        let directories = message.get("directories").and_then(Value::as_array).cloned().unwrap_or_default();
        directories.iter().fold(self, |office, directory| {
            let path = str_field(directory, "path");
            let conversations = directory.get("conversations").and_then(Value::as_array).cloned().unwrap_or_default();
            conversations.iter().fold(office, |office, conversation| {
                let Some(id) = id_field(conversation, "agentId") else { return office };
                let title = str_field(conversation, "title");
                let session_id = str_field(conversation, "sessionId");
                let path = path.clone();
                office.update_known(id, |agent| {
                    agent.title = title;
                    agent.session_id = session_id;
                    agent.directory_path = path;
                })
            })
        })
    }

    pub fn apply(mut self, message: &Value) -> Self {
        let kind = message.get("type").and_then(Value::as_str).unwrap_or_default();
        let id = id_field(message, "id");
        match (kind, id) {
            ("existingAgents", _) => self.apply_existing(message),
            ("conversationsLoaded", _) => self.apply_conversations(message),
            ("agentNames", _) => self.apply_names(message),
            ("officeAccess", _) => {
                self.is_privileged = message.get("readOnly").and_then(Value::as_bool) == Some(false);
                self
            }
            ("terminalSessionOpened", _) => match id_field(message, "agentId") {
                Some(id) => self.update_known(id, |a| a.has_terminal = true),
                None => self,
            },
            ("terminalSessionClosed", _) => match id_field(message, "agentId") {
                Some(id) => self.update_known(id, |a| a.has_terminal = false),
                None => self,
            },
            ("agentCreated", Some(id)) => {
                let directory_name = str_field(message, "directoryName");
                let is_external = message.get("isExternal").and_then(Value::as_bool).unwrap_or(false);
                self.update_agent(id, |a| {
                    a.directory_name = directory_name;
                    a.is_external = is_external;
                })
            }
            ("agentClosed", Some(id)) => {
                self.agents.remove(&id);
                self
            }
            ("agentStatus", Some(id)) => {
                let is_active = message.get("status").and_then(Value::as_str) == Some("active");
                self.update_known(id, |a| a.is_active = is_active)
            }
            ("agentToolStart", Some(id)) => {
                let Some(tool_id) = str_field(message, "toolId") else { return self };
                let tool = Tool {
                    status: str_field(message, "status").unwrap_or_default(),
                    is_permission_active: message.get("permissionActive").and_then(Value::as_bool).unwrap_or(false),
                };
                self.update_known(id, |a| {
                    a.tools.insert(tool_id, tool);
                })
            }
            ("agentToolDone", Some(id)) => {
                let Some(tool_id) = str_field(message, "toolId") else { return self };
                self.update_known(id, |a| {
                    a.tools.remove(&tool_id);
                })
            }
            ("agentToolsClear", Some(id)) => self.update_known(id, |a| {
                a.tools.clear();
                a.is_permission_wait = false;
            }),
            ("agentToolPermission", Some(id)) => self.update_known(id, |a| a.is_permission_wait = true),
            ("agentToolPermissionClear", Some(id)) => self.update_known(id, |a| {
                a.is_permission_wait = false;
                a.tools.values_mut().for_each(|t| t.is_permission_active = false);
            }),
            _ => self,
        }
    }
}

pub struct Session {
    socket: Socket,
    pub office: Office,
}

/// 照頁面的流程送 webviewReady 拿到目前狀態，再要對話清單與名字。server 依序處理訊息，
/// 所以緊接著送的 requestDiagnostics 一回來，代表前面幾則的回應都收齊了
pub fn open_session() -> Result<Session, String> {
    let mut socket = connect("/ws", SNAPSHOT_TIMEOUT)?;
    send_json(&mut socket, &json!({ "type": "webviewReady" }))?;
    send_json(&mut socket, &json!({ "type": "requestConversations" }))?;
    send_json(&mut socket, &json!({ "type": "requestAgentNames" }))?;
    send_json(&mut socket, &json!({ "type": "requestDiagnostics" }))?;
    let deadline = Instant::now() + SNAPSHOT_TIMEOUT;
    let mut office = Office::default();
    loop {
        if Instant::now() > deadline {
            close(socket);
            return Err("等 pixel-agents server 回應逾時".into());
        }
        let text = match next_text(&mut socket) {
            Ok(text) => text,
            Err(e) => {
                close(socket);
                return Err(e);
            }
        };
        let Some(message) = parse_relevant(&text) else { continue };
        let is_done = message.get("type").and_then(Value::as_str) == Some("agentDiagnostics");
        office = office.apply(&message);
        if is_done {
            return Ok(Session { socket, office });
        }
    }
}

impl Session {
    pub fn finish(self) -> Office {
        close(self.socket);
        self.office
    }

    /// 等同在頁面按「+」選資料夾；回傳新 agent 的 id
    pub fn launch(mut self, directory: &Path) -> Result<u64, String> {
        if !self.office.is_privileged {
            close(self.socket);
            return Err("pixel-agents server 把這條連線當成唯讀，不能開 agent".into());
        }
        let directory = directory.to_str().ok_or("資料夾路徑含有無法處理的字元")?;
        let known: BTreeSet<u64> = self.office.agents.keys().copied().collect();
        let sent = send_json(&mut self.socket, &json!({ "type": "launchAgent", "directoryPath": directory }));
        if let Err(e) = sent {
            close(self.socket);
            return Err(e);
        }
        let result = wait_for_new_terminal(&mut self.socket, &known);
        close(self.socket);
        result
    }
}

fn wait_for_new_terminal(socket: &mut Socket, known: &BTreeSet<u64>) -> Result<u64, String> {
    let deadline = Instant::now() + LAUNCH_TIMEOUT;
    while Instant::now() < deadline {
        let text = next_text(socket)?;
        if message_type(&text) != Some("terminalSessionOpened") {
            continue;
        }
        let Some(id) = serde_json::from_str::<Value>(&text).ok().and_then(|m| id_field(&m, "agentId")) else {
            continue;
        };
        if !known.contains(&id) {
            return Ok(id);
        }
    }
    Err(format!(
        "等了 {} 秒還沒看到新的 agent。可能是 Claude Code 啟動失敗，請到小程式畫面確認",
        LAUNCH_TIMEOUT.as_secs()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(messages: &[Value]) -> Office {
        messages.iter().fold(Office::default(), |office, m| office.apply(m))
    }

    #[test]
    fn question_beats_permission() {
        let office = fold(&[
            json!({ "type": "existingAgents", "agents": [1], "directoryNames": { "1": "app" } }),
            json!({ "type": "agentToolStart", "id": 1, "toolId": "t", "status": "等你回答" }),
            json!({ "type": "agentToolPermission", "id": 1 }),
        ]);
        assert!(office.agents[&1].status() == Status::Question);
        assert_eq!(office.agents[&1].directory_name.as_deref(), Some("app"));
    }

    #[test]
    fn tracks_terminal_and_closing() {
        let office = fold(&[
            json!({ "type": "existingAgents", "agents": [1, 2] }),
            json!({ "type": "terminalSessionOpened", "agentId": 2 }),
            json!({ "type": "agentStatus", "id": 2, "status": "active" }),
            json!({ "type": "agentClosed", "id": 1 }),
            json!({ "type": "agentStatus", "id": 1, "status": "active" }),
        ]);
        assert!(!office.agents.contains_key(&1));
        assert!(office.agents[&2].has_terminal);
        assert!(office.agents[&2].status() == Status::Working);
    }

    #[test]
    fn names_and_sessions_come_from_the_server() {
        let office = fold(&[
            json!({ "type": "existingAgents", "agents": [1, 2] }),
            json!({ "type": "conversationsLoaded", "directories": [{ "path": "/a", "conversations": [{ "agentId": 1, "sessionId": "from-list" }] }] }),
            json!({ "type": "agentNames", "agents": {
                "1": { "sessionId": "from-server", "name": "小明", "chosen": true },
                "2": { "sessionId": "s2", "chosen": false },
                "3": { "sessionId": "s3", "name": "還不認得" }
            }, "sessions": {} }),
        ]);
        assert_eq!(office.agents[&1].name.as_deref(), Some("小明"));
        assert_eq!(office.agents[&1].session_id.as_deref(), Some("from-list"), "對話清單給過的不換");
        assert_eq!(office.agents[&2].name, None);
        assert_eq!(office.agents[&2].session_id.as_deref(), Some("s2"));
        assert!(!office.agents.contains_key(&3));
        assert!(parse_relevant(&json!({ "type": "agentNames", "agents": {} }).to_string()).is_some());
    }

    #[test]
    fn reads_message_type_prefix() {
        assert_eq!(message_type(r#"{"type":"agentStatus","id":1}"#), Some("agentStatus"));
        assert_eq!(message_type(r#"{"id":1}"#), None);
    }
}
