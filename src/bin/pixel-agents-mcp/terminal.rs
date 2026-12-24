//! 連 pixel-agents server 的 /terminal/<agentId>：讀畫面、送字。
//! 連上後 server 先送 replay（它用 xterm headless 存的整個畫面＋捲動紀錄，序列化成控制碼），
//! 用 vt100 排版成純文字，比直接去掉 ANSI 準：Claude Code 的介面靠游標移動重畫，去掉控制碼會疊成一團。

use std::{num::NonZeroU16, thread, time::Duration};

use serde_json::{json, Value};

use crate::office::{self, Socket};

const READ_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
const SCROLLBACK_LINES: usize = 5000;
pub const MAX_INPUT_CHARS: usize = 4000;
/// 文字跟 Enter 同一包送出時，Claude Code 會當成貼上、把 Enter 變成換行；隔一下再按 Enter
const ENTER_DELAY: Duration = Duration::from_millis(150);
const BRACKETED_PASTE_START: &str = "\x1b[200~";
const BRACKETED_PASTE_END: &str = "\x1b[201~";
const ENTER: &str = "\r";

struct Replay {
    data: String,
    cols: u16,
    rows: u16,
}

fn dimension(value: Option<&Value>, fallback: u16) -> u16 {
    value
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .filter(|v| *v > 0)
        .unwrap_or(fallback)
}

fn open(agent_id: u64) -> Result<(Socket, Replay), String> {
    let mut socket = office::connect(&format!("/terminal/{agent_id}"), READ_TIMEOUT)?;
    let text = office::next_text(&mut socket).map_err(|e| {
        format!("讀不到 agent {agent_id} 的終端機（不是小程式開的，或已經結束）：{e}")
    })?;
    let message: Value = serde_json::from_str(&text).map_err(|e| format!("終端機訊息格式不對：{e}"))?;
    if message.get("type").and_then(Value::as_str) != Some("replay") {
        office::close(socket);
        return Err("終端機第一則訊息不是 replay，pixel-agents 版本可能不相容".into());
    }
    let replay = Replay {
        data: message.get("data").and_then(Value::as_str).unwrap_or_default().to_owned(),
        cols: dimension(message.get("cols"), DEFAULT_COLS),
        rows: dimension(message.get("rows"), DEFAULT_ROWS),
    };
    Ok((socket, replay))
}

fn parse(replay: &Replay) -> vt100::Parser {
    let rows = NonZeroU16::new(replay.rows).unwrap_or(NonZeroU16::MIN);
    let cols = NonZeroU16::new(replay.cols).unwrap_or(NonZeroU16::MIN);
    let mut parser = vt100::Parser::new(rows, cols, SCROLLBACK_LINES);
    parser.process(replay.data.as_bytes());
    parser
}

/// 捲動紀錄＋目前畫面，由舊到新。vt100 一次只看得到一個畫面高，往回捲一頁一頁收
fn all_lines(parser: &mut vt100::Parser) -> Vec<String> {
    let screen = parser.screen_mut();
    let (rows, cols) = screen.size();
    let rows = usize::from(rows.get());
    let width = cols.get();
    let pages = std::iter::successors(Some(screen.scrollback_len()), |offset| offset.checked_sub(rows).filter(|o| *o > 0))
        .collect::<Vec<_>>();
    let history: Vec<String> = pages
        .into_iter()
        .flat_map(|offset| {
            screen.set_scrollback(offset);
            screen.rows(0, width).take(offset.min(rows)).collect::<Vec<_>>()
        })
        .collect();
    screen.set_scrollback(0);
    history.into_iter().chain(screen.rows(0, width)).collect()
}

fn last_lines(lines: Vec<String>, max_lines: usize) -> Vec<String> {
    let trimmed: Vec<String> = lines.into_iter().map(|line| line.trim_end().to_owned()).collect();
    let end = trimmed.iter().rposition(|line| !line.is_empty()).map_or(0, |i| i + 1);
    let start = end.saturating_sub(max_lines);
    trimmed[start..end].to_vec()
}

pub fn read_output(agent_id: u64, max_lines: usize) -> Result<String, String> {
    let (socket, replay) = open(agent_id)?;
    office::close(socket);
    let mut parser = parse(&replay);
    let lines = last_lines(all_lines(&mut parser), max_lines);
    if lines.is_empty() {
        return Ok("（終端機目前沒有內容）".into());
    }
    Ok(lines.join("\n"))
}

// Claude Code 的選單（信任資料夾、權限、選項）最下面都有這行；狀態看不出來的選單（例如剛開時的「信任這個資料夾？」）靠畫面判斷
const MENU_FOOTER: &str = "Enter to confirm";
const MENU_CHECK_LINES: usize = 12;

/// 畫面最下面是不是一個選單：這時打字＋Enter 會選到選項（「信任資料夾」會選到「No, exit」直接把 agent 關掉）
pub fn shows_menu(agent_id: u64) -> bool {
    read_output(agent_id, MENU_CHECK_LINES).is_ok_and(|screen| screen.contains(MENU_FOOTER))
}

/// 只留可見文字、換行與 tab：擋掉 Esc、Ctrl 組合等控制碼，避免一段文字變成按鍵操作
pub fn sanitize_input(text: &str) -> Result<String, String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = normalized
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let cleaned = cleaned.trim_end_matches('\n').to_owned();
    if cleaned.trim().is_empty() {
        return Err("text 是空的".into());
    }
    if cleaned.chars().count() > MAX_INPUT_CHARS {
        return Err(format!("text 太長（上限 {MAX_INPUT_CHARS} 字）"));
    }
    Ok(cleaned)
}

/// 多行文字要用 bracketed paste 包起來，不然每個換行都會被當成 Enter 送出；
/// 終端機程式沒開 bracketed paste 時，就把換行改成空白
fn typed_body(text: &str, is_bracketed_paste: bool) -> String {
    if !text.contains('\n') {
        return text.to_owned();
    }
    if is_bracketed_paste {
        return format!("{BRACKETED_PASTE_START}{text}{BRACKETED_PASTE_END}");
    }
    text.replace('\n', " ")
}

fn send_input(socket: &mut Socket, data: &str) -> Result<(), String> {
    office::send_json(socket, &json!({ "type": "input", "data": data }))
}

/// 送單一按鍵（選單的數字、Esc），不按 Enter：Claude Code 的選單按數字就直接選
// 只有主程式的 LINE 遙控用到，pixel-agents-mcp 這支沒用
#[allow(dead_code)]
pub fn send_key(agent_id: u64, key: &str) -> Result<(), String> {
    let (mut socket, _) = open(agent_id)?;
    let result = send_input(&mut socket, key);
    office::close(socket);
    result
}

/// 跟著終端機輸出（手機的即時終端機）：server 送來的每則訊息（先 replay、之後 output／exit）原樣交給 on_frame；
/// idle 這麼久沒有輸出就用 None 呼叫一次，讓呼叫端確認對方還在。on_frame 回 false 就結束
// 只有主程式的手機連線用到，pixel-agents-mcp 這支沒用
#[allow(dead_code)]
pub fn follow(agent_id: u64, idle: Duration, mut on_frame: impl FnMut(Option<&str>) -> bool) -> Result<(), String> {
    use std::io::ErrorKind;
    use tungstenite::{Error, Message};
    let mut socket = office::connect(&format!("/terminal/{agent_id}"), idle)?;
    let result = loop {
        let frame = match socket.read() {
            Ok(Message::Text(text)) => Some(text),
            Ok(Message::Close(_)) => break Ok(()),
            Ok(_) => continue,
            // 讀取逾時只是這段時間沒有輸出，可以接著讀
            Err(Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => None,
            Err(error) => break Err(format!("終端機連線中斷：{error}")),
        };
        if !on_frame(frame.as_ref().map(|text| text.as_str())) {
            break Ok(());
        }
    };
    office::close(socket);
    result
}

/// Claude 結束後同一個終端機會變回一般的 shell：寫給 Claude 的話再送進去，會被當成指令執行。
const CLAUDE_ENDED: &str = "這個 Claude 已經結束，現在是一般終端機，送進去會被當成指令執行，所以沒有送出。在它的終端機打 claude 重新開始後再送";
const FOREGROUND_TIMEOUT: Duration = Duration::from_secs(2);

/// 問 server 現在收字的是不是一般 shell。沒回答（連到舊版的 server）就當作不是，跟以前一樣照送
fn is_shell_in_front(socket: &mut Socket) -> bool {
    let is_asked = office::send_json(socket, &json!({ "type": "foreground" })).is_ok();
    let _ = socket.get_mut().set_read_timeout(Some(FOREGROUND_TIMEOUT));
    let deadline = std::time::Instant::now() + FOREGROUND_TIMEOUT;
    // 終端機一直有輸出時，回答會夾在輸出中間
    let answer = std::iter::from_fn(|| (is_asked && std::time::Instant::now() < deadline).then(|| office::next_text(socket).ok()).flatten())
        .filter_map(|text| serde_json::from_str::<Value>(&text).ok())
        .find(|frame| frame["type"] == "foreground");
    let _ = socket.get_mut().set_read_timeout(Some(READ_TIMEOUT));
    answer.is_some_and(|frame| frame["isShell"] == true)
}

/// Claude 已經結束、終端機變回一般 shell 了嗎（頁面送字前先問）
// 只有主程式用到，pixel-agents-mcp 這支沒用
#[allow(dead_code)]
pub fn has_claude_ended(agent_id: u64) -> Result<bool, String> {
    let (mut socket, _) = open(agent_id)?;
    let is_ended = is_shell_in_front(&mut socket);
    office::close(socket);
    Ok(is_ended)
}

/// 送一段話給 Claude 並按 Enter；Claude 已經結束就不送。
pub fn send_to_claude(agent_id: u64, text: &str) -> Result<(), String> {
    let (mut socket, _) = open(agent_id)?;
    let is_ended = is_shell_in_front(&mut socket);
    office::close(socket);
    if is_ended {
        return Err(CLAUDE_ENDED.into());
    }
    send_text(agent_id, text)
}

/// 送字並按 Enter，不管收的是誰：只給「本來就是普通終端機」用，給 Claude 的用 [`send_to_claude`]。
pub fn send_text(agent_id: u64, text: &str) -> Result<(), String> {
    let (mut socket, replay) = open(agent_id)?;
    let is_bracketed_paste = parse(&replay).screen().bracketed_paste();
    let body = typed_body(text, is_bracketed_paste);
    let result = send_input(&mut socket, &body).and_then(|_| {
        thread::sleep(ENTER_DELAY);
        send_input(&mut socket, ENTER)
    });
    office::close(socket);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_cursor_redraws_as_text() {
        let replay = Replay { data: "hello\r\nwor\x1b[1;1HHELLO\x1b[2;4Hld".into(), cols: 20, rows: 4 };
        let lines = last_lines(all_lines(&mut parse(&replay)), 10);
        assert_eq!(lines, vec!["HELLO", "world"]);
    }

    #[test]
    fn keeps_scrollback_in_order() {
        let data = (1..=10).map(|i| format!("line{i}")).collect::<Vec<_>>().join("\r\n");
        let replay = Replay { data, cols: 20, rows: 3 };
        let lines = last_lines(all_lines(&mut parse(&replay)), 100);
        assert_eq!(lines, (1..=10).map(|i| format!("line{i}")).collect::<Vec<_>>());
        let tail = last_lines(all_lines(&mut parse(&replay)), 2);
        assert_eq!(tail, vec!["line9", "line10"]);
    }

    #[test]
    fn strips_control_characters() {
        assert_eq!(sanitize_input("hi\x1b[A\x03 there\r\n").unwrap(), "hi[A there");
        assert!(sanitize_input("\x1b\n").is_err());
    }

    #[test]
    fn wraps_multiline_in_bracketed_paste() {
        assert_eq!(typed_body("a\nb", true), "\x1b[200~a\nb\x1b[201~");
        assert_eq!(typed_body("a\nb", false), "a b");
        assert_eq!(typed_body("ab", true), "ab");
    }
}
