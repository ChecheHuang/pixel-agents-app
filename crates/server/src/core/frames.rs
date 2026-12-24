//! 終端機資料通道（`/terminal/<id>`）的訊框：`core/src/terminalFrames.ts`。
//!
//! 這條是原始位元組流，刻意不在 AsyncAPI 合約裡（見 pixel-agents/docs/design/standalone-terminal.md）。
//! 兩個方向都是任何人都能連的 WebSocket，所以解析時什麼都不信任：形狀不對一律回 None，不丟錯。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// server → client。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TerminalServerFrame {
    /// 每次接上的第一個訊框：鏡像畫面的序列化快照，加上它排版時的 PTY 尺寸。
    /// 前端先 reset、改成 cols×rows，再寫入 data 重現畫面。
    Replay { data: String, cols: u32, rows: u32 },
    Output { data: String },
    Exit {
        exit_code: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<i64>,
    },
    /// 回答 [`TerminalClientFrame::Foreground`]：只送給問的那條連線。
    Foreground { is_shell: bool },
}

/// client → server。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalClientFrame {
    Input { data: String },
    Resize { cols: u32, rows: u32 },
    /// 現在收字的是 Claude 還是一般終端機（Claude 結束後留下的）？要代替使用者送字＋Enter 之前先問，
    /// 不然寫給 Claude 的話會被 shell 當成指令執行。
    Foreground,
}

pub fn encode_server_frame(frame: &TerminalServerFrame) -> String {
    // 只有字串與整數，序列化不會失敗；失敗代表型別定義壞了。
    serde_json::to_string(frame).expect("終端機訊框一定能序列化")
}

/// 前端送來的訊框；不認得或欄位型別不對就是 None（呼叫端直接忽略，不回錯）。
pub fn parse_client_frame(raw: &str) -> Option<TerminalClientFrame> {
    let frame = parse_object(raw)?;
    match frame.get("type")?.as_str()? {
        "input" => Some(TerminalClientFrame::Input { data: frame.get("data")?.as_str()?.to_owned() }),
        "resize" => Some(TerminalClientFrame::Resize {
            cols: positive_int(frame.get("cols")?)?,
            rows: positive_int(frame.get("rows")?)?,
        }),
        "foreground" => Some(TerminalClientFrame::Foreground),
        _ => None,
    }
}

/// server 送的訊框（給測試與 pixel-agents-mcp 這類客戶端用）。
pub fn parse_server_frame(raw: &str) -> Option<TerminalServerFrame> {
    let frame = parse_object(raw)?;
    match frame.get("type")?.as_str()? {
        "output" => Some(TerminalServerFrame::Output { data: frame.get("data")?.as_str()?.to_owned() }),
        "replay" => Some(TerminalServerFrame::Replay {
            data: frame.get("data")?.as_str()?.to_owned(),
            cols: positive_int(frame.get("cols")?)?,
            rows: positive_int(frame.get("rows")?)?,
        }),
        "exit" => Some(TerminalServerFrame::Exit {
            exit_code: whole_number(frame.get("exitCode")?)?,
            signal: frame.get("signal").and_then(whole_number),
        }),
        "foreground" => Some(TerminalServerFrame::Foreground { is_shell: frame.get("isShell")?.as_bool()? }),
        _ => None,
    }
}

fn parse_object(raw: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(raw).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// JS 的 `Number.isInteger(v) && v > 0`：`3.0` 也算整數（serde_json 會把它讀成浮點數）。
fn positive_int(value: &Value) -> Option<u32> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number > 0.0 && number <= f64::from(u32::MAX)).then_some(number as u32)
}

/// exit 的 exitCode／signal 在 TS 只檢查 `typeof === 'number'`；這裡收整數（行程結束碼本來就是整數）。
fn whole_number(value: &Value) -> Option<i64> {
    let number = value.as_f64()?;
    (number.fract() == 0.0).then_some(number as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_and_answers_who_is_in_front() {
        assert_eq!(parse_client_frame(r#"{"type":"foreground"}"#), Some(TerminalClientFrame::Foreground));
        let answer = TerminalServerFrame::Foreground { is_shell: true };
        assert_eq!(encode_server_frame(&answer), r#"{"type":"foreground","isShell":true}"#);
        assert_eq!(parse_server_frame(r#"{"type":"foreground","isShell":true}"#), Some(answer));
    }

    #[test]
    fn encodes_output_and_exit_frames() {
        assert_eq!(
            encode_server_frame(&TerminalServerFrame::Output { data: "hi".into() }),
            r#"{"type":"output","data":"hi"}"#
        );
        assert_eq!(
            encode_server_frame(&TerminalServerFrame::Exit { exit_code: 0, signal: None }),
            r#"{"type":"exit","exitCode":0}"#
        );
        assert_eq!(
            encode_server_frame(&TerminalServerFrame::Exit { exit_code: 1, signal: Some(9) }),
            r#"{"type":"exit","exitCode":1,"signal":9}"#
        );
    }

    #[test]
    fn round_trips_control_characters_and_multibyte_output() {
        let data = "\x1b[31m紅字\x1b[0m\r\n😀\u{0}";
        let encoded = encode_server_frame(&TerminalServerFrame::Output { data: data.into() });
        assert_eq!(parse_server_frame(&encoded), Some(TerminalServerFrame::Output { data: data.into() }));
    }

    #[test]
    fn parses_valid_input_and_resize_frames() {
        assert_eq!(
            parse_client_frame(r#"{"type":"input","data":"ls\r"}"#),
            Some(TerminalClientFrame::Input { data: "ls\r".into() })
        );
        assert_eq!(
            parse_client_frame(r#"{"type":"resize","cols":120,"rows":40}"#),
            Some(TerminalClientFrame::Resize { cols: 120, rows: 40 })
        );
    }

    #[test]
    fn rejects_malformed_unknown_and_wrongly_typed_frames() {
        for raw in [
            "not json",
            "null",
            "[]",
            "3",
            r#"{"type":"input"}"#,
            r#"{"type":"input","data":5}"#,
            r#"{"type":"resize","cols":0,"rows":40}"#,
            r#"{"type":"resize","cols":-1,"rows":40}"#,
            r#"{"type":"resize","cols":1.5,"rows":40}"#,
            r#"{"type":"resize","cols":"80","rows":40}"#,
            r#"{"type":"nope"}"#,
        ] {
            assert_eq!(parse_client_frame(raw), None, "{raw}");
        }
    }

    #[test]
    fn parses_replay_output_and_exit_frames() {
        assert_eq!(
            parse_server_frame(r#"{"type":"replay","data":"x","cols":80,"rows":24}"#),
            Some(TerminalServerFrame::Replay { data: "x".into(), cols: 80, rows: 24 })
        );
        assert_eq!(
            parse_server_frame(r#"{"type":"exit","exitCode":0}"#),
            Some(TerminalServerFrame::Exit { exit_code: 0, signal: None })
        );
    }

    #[test]
    fn rejects_malformed_server_frames() {
        for raw in [
            r#"{"type":"replay","data":"x","cols":0,"rows":24}"#,
            r#"{"type":"replay","cols":80,"rows":24}"#,
            r#"{"type":"exit"}"#,
            r#"{"type":"exit","exitCode":"0"}"#,
        ] {
            assert_eq!(parse_server_frame(raw), None, "{raw}");
        }
    }
}
