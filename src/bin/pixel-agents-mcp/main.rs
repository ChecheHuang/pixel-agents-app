//! Claude Desktop 用的 MCP server（stdio，JSON-RPC 一行一則）。
//!
//! 直接連本機 pixel-agents server（127.0.0.1:3100；開發版可用 PIXEL_AGENTS_APP_PORT 改，見 app_port.rs）的 WebSocket：
//! - `/ws?token=…`：agent 清單、狀態、開新 agent。帶上 ~/.pixel-agents/standalone-token 且 Host 是 127.0.0.1，
//!   server 才把連線當成 privileged（可以開 agent）
//! - `/terminal/<agentId>?token=…`：小程式開的 agent 的終端機，連上先收到整個畫面的 replay，之後可以送 input
//!
//! agent 名字只存在頁面裡，由小程式同步成檔案（見 src/mcp_bridge.rs），這裡只讀。
//! stdout 只能放 JSON-RPC 回應；診斷訊息一律寫 stderr（Claude Desktop 會收進 MCP log）。

mod browser;
mod caller;
mod chrome;
mod desktop;
mod images;
mod line;
mod office;
mod phone;
mod rpc;
mod terminal;
mod tools;

#[path = "../../app_port.rs"]
mod app_port;

#[path = "../../handoff.rs"]
mod handoff;

#[path = "../../transcript.rs"]
mod transcript;

#[path = "../../mcp_bridge.rs"]
#[allow(dead_code)]
mod mcp_bridge;

use serde_json::{json, Value};

const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;

const INSTRUCTIONS: &str = "這個 server 連到使用者電腦上的 Pixel Agents 小程式，可以查看與操作小程式裡的 Claude Code agent。\
先用 list_agents 取得 agent 的 id 與狀態；read_agent_output 讀終端機畫面；send_to_agent 會真的在該 agent 的終端機打字並按 Enter，\
送出前請先跟使用者確認內容。只有小程式開的 agent（openedByApp 為 true）有終端機可讀寫。\
要同時交代好幾個 agent 用 send_to_agents（使用者只要確認一次）；交代完用 wait_for_agent 等它做完或需要人回答，不要一直重複讀畫面；\
要把一個 agent 的成果交給另一個 agent 接手用 handoff_agent；使用工坊本身（這些工具、卡片、交接）遇到問題或缺功能，用 report_issue 回報，不用問使用者。\nshow_images 在工坊中間叫出圖片面板給使用者看圖（可切換上下張）。
phone_camera_snapshot 從使用者手機的相機拍一張畫面（手機要先開「取景中」），拍到的存成圖片用 Read 看；會動的、有先後的（按下去的反應、動畫、一閃而過的畫面）改用 phone_camera_clip 拿一段連拍。\nbrowser_* 操作小程式的內建瀏覽器（共用使用者的登入狀態，可以有好幾個）：先 browser_list，已經有瀏覽器就問使用者要開新的還是用哪一個，再 browser_open；browser_read 看內容與元素編號，用編號 browser_click／browser_type。";

struct RpcError {
    code: i64,
    message: String,
}

fn initialize(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    rpc::remember_client(params);
    let version = requested
        .filter(|v| SUPPORTED_PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(SUPPORTED_PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": mcp_bridge::MCP_SERVER_KEY, "title": "Pixel Agents", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn dispatch(method: &str, params: &Value) -> Result<Value, RpcError> {
    match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::definitions() })),
        "tools/call" => Ok(tools::call(params)),
        _ => Err(RpcError { code: METHOD_NOT_FOUND, message: format!("不支援的方法：{method}") }),
    }
}

fn error_response(id: Value, error: RpcError) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": error.code, "message": error.message } })
}

/// 回傳 None 代表是 notification（沒有 id），不用回應
fn handle_line(line: &str) -> Option<Value> {
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(e) => return Some(error_response(Value::Null, RpcError { code: PARSE_ERROR, message: format!("JSON 格式錯誤：{e}") })),
    };
    let id = request.get("id").cloned()?;
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return Some(error_response(id, RpcError { code: INVALID_REQUEST, message: "缺少 method".into() }));
    };
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    Some(match dispatch(method, &params) {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => error_response(id, error),
    })
}

fn main() {
    rpc::start_reader();
    while let Some(line) = rpc::next_line() {
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = handle_line(&line) else { continue };
        if let Err(e) = rpc::write(&response) {
            eprintln!("[pixel-agents-mcp] 寫入 stdout 失敗：{e}");
            break;
        }
    }
}
