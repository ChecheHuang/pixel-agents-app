//! stdin／stdout 的 JSON-RPC 通道。stdin 由背景執行緒讀進佇列，這樣工具執行到一半也能反過來問 client
//! （MCP 的 elicitation：請 Claude Desktop 在對話裡跳確認表單），等回應時有逾時，不會被不畫表單的 client 卡死。

use std::{
    collections::VecDeque,
    io::{self, BufRead, Write},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use serde_json::{json, Value};

/// client 在 initialize 宣告支援 elicitation 才會用
static CLIENT_ELICITS: AtomicBool = AtomicBool::new(false);
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
static LINES: OnceLock<Mutex<Receiver<String>>> = OnceLock::new();
// 等 elicitation 回應時讀到的其他訊息，主迴圈之後照順序處理
static BACKLOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// 確認表單等多久；社群回報有 client 宣告支援卻不畫表單，逾時就退回小黑工作室的確認
const ELICIT_TIMEOUT: Duration = Duration::from_secs(60);

pub fn start_reader() {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let _ = LINES.set(Mutex::new(receiver));
}

/// 下一則訊息；stdin 關掉回 None
pub fn next_line() -> Option<String> {
    if let Some(line) = BACKLOG.lock().ok()?.pop_front() {
        return Some(line);
    }
    LINES.get()?.lock().ok()?.recv().ok()
}

pub fn write(message: &Value) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{message}")?;
    stdout.flush()
}

pub fn remember_client(params: &Value) {
    let elicits = params.pointer("/capabilities/elicitation").is_some();
    CLIENT_ELICITS.store(elicits, Ordering::Relaxed);
}

pub fn client_elicits() -> bool {
    CLIENT_ELICITS.load(Ordering::Relaxed)
}

#[derive(Debug, PartialEq)]
pub enum Answer {
    Allow,
    Deny,
}

/// elicitation 的回應 → 允許／拒絕；格式不對或是錯誤回 Err（呼叫端退回小黑工作室確認）
fn answer_of(response: &Value) -> Result<Answer, String> {
    if let Some(error) = response.get("error") {
        return Err(format!("client 不支援確認表單：{error}"));
    }
    let result = response.get("result").ok_or("確認表單的回應格式不對")?;
    let is_accepted = result.get("action").and_then(Value::as_str) == Some("accept");
    let is_checked = result.pointer("/content/allow").and_then(Value::as_bool) == Some(true);
    Ok(if is_accepted && is_checked { Answer::Allow } else { Answer::Deny })
}

/// 在 Claude Desktop 的對話裡跳確認表單（要勾「允許」並送出才算同意）
pub fn elicit(message: &str) -> Result<Answer, String> {
    let id = format!("pa-confirm-{}", NEXT_REQUEST.fetch_add(1, Ordering::Relaxed));
    let request = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "elicitation/create",
        "params": {
            "message": message,
            "requestedSchema": {
                "type": "object",
                "properties": { "allow": { "type": "boolean", "title": "允許", "description": "勾選並送出才會執行", "default": false } },
                "required": ["allow"]
            }
        }
    });
    write(&request).map_err(|e| e.to_string())?;
    let receiver = LINES.get().ok_or("通道還沒開")?.lock().map_err(|_| "通道壞了")?;
    let deadline = Instant::now() + ELICIT_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = match receiver.recv_timeout(left) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Err("Claude Desktop 沒有顯示確認表單（逾時）".into()),
            Err(RecvTimeoutError::Disconnected) => return Err("Claude Desktop 已斷線".into()),
        };
        let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if message.get("id").and_then(Value::as_str) == Some(id.as_str()) && message.get("method").is_none() {
            return answer_of(&message);
        }
        if let Ok(mut backlog) = BACKLOG.lock() {
            backlog.push_back(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_accepted_and_checked_form_allows() {
        let accept = |allow: bool| json!({ "result": { "action": "accept", "content": { "allow": allow } } });
        assert_eq!(answer_of(&accept(true)), Ok(Answer::Allow));
        assert_eq!(answer_of(&accept(false)), Ok(Answer::Deny));
        assert_eq!(answer_of(&json!({ "result": { "action": "decline" } })), Ok(Answer::Deny));
        assert_eq!(answer_of(&json!({ "result": { "action": "cancel" } })), Ok(Answer::Deny));
        assert!(answer_of(&json!({ "error": { "code": -32601, "message": "Method not found" } })).is_err());
    }
}
