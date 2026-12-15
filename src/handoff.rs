//! agent 交接：把 A 終端機最後的輸出整理成一段話，交給 B 接手。
//! 小程式（卡片右鍵「交接給…」）與 Claude Desktop（MCP 的 handoff_agent）共用這一份，
//! 兩個入口送出去的內容長得一樣，也套同一個長度上限。

/// 交接時取 A 最後幾行輸出
pub const HANDOFF_LINES: usize = 80;
// 跟 MCP 送字的上限（terminal::MAX_INPUT_CHARS）一致，留一點給前後的說明文字
const MAX_OUTPUT_CHARS: usize = 3200;
const MAX_NOTE_CHARS: usize = 500;

pub struct Handoff<'a> {
    pub from_name: &'a str,
    pub from_id: u64,
    pub output: &'a str,
    pub note: &'a str,
}

/// 誰在對 agent 說話。接收端靠這個知道訊息是誰傳的、該回給誰
#[derive(Clone, Copy)]
pub enum Sender<'a> {
    Agent { name: &'a str, id: u64 },
    /// 呼叫者不是小程式裡的 agent（Claude Desktop 或其他地方的 Claude）
    Desktop,
}

impl Sender<'_> {
    pub fn label(&self) -> String {
        match self {
            // 沒取名的 agent 名字就是「agent N」，再加括號會重複
            Sender::Agent { name, id } if name.trim().is_empty() || name.trim().eq_ignore_ascii_case(&format!("agent {id}")) => format!("agent {id}"),
            Sender::Agent { name, id } => format!("「{name}」(agent {id})"),
            Sender::Desktop => "Claude Desktop".to_string(),
        }
    }
}

pub struct Message<'a> {
    pub sender: Sender<'a>,
    pub body: &'a str,
}

/// 跨 agent 送字都套這個信封：接收的 Claude 看得到來源，不會把別的 agent 的話誤認成使用者說的
pub fn envelope(Message { sender, body }: Message) -> String {
    format!("【來自：{}】\n{body}", sender.label())
}

/// 超過上限時保留最後面（最新的輸出比較重要）
fn tail_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let kept: String = text.chars().skip(count - max).collect();
    format!("…（前面省略）\n{kept}")
}

pub fn compose(Handoff { from_name, from_id, output, note }: Handoff) -> String {
    let note: String = note.trim().chars().take(MAX_NOTE_CHARS).collect();
    let task = if note.is_empty() { "請接手繼續做下去。".to_string() } else { note };
    format!(
        "【交接】以下是{}最後的成果，請讀完後接手：\n\n{}\n\n【交代】{task}",
        Sender::Agent { name: from_name, id: from_id }.label(),
        tail_chars(output.trim(), MAX_OUTPUT_CHARS)
    )
}

// 連結對話：每一輪把對方的回覆原樣轉過去，開頭說明這是連結對話，接收的 Claude 才知道不必再用 send_to_agent 回
#[allow(dead_code)] // 這個檔也編進 pixel-agents-mcp，連結對話只有小程式本身用
const RELAY_HINT: &str = "（連結對話：下面是對方這一輪的回覆。你這一輪的回覆也會自動轉給對方，不用再用 send_to_agent 回；沒有要再討論的就直說「結束」。）";

// 回覆只剩這句就是談完了，不再轉（RELAY_HINT 教接收的 Claude 這樣說）
const RELAY_END_WORD: &str = "結束";

/// 連結對話要轉出去的內容。回覆是空的、或只有「結束」（談完了）回 None。
/// 不拿「跟上次一樣」當重複：兩邊真的可能連著回同一句；重複通知由前端「先看到開始跑才算一輪」擋掉
#[allow(dead_code)] // 同上
pub fn relay_body(reply: &str) -> Option<String> {
    let reply = reply.trim();
    let is_end = reply.trim_matches(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || "。！，、".contains(c)) == RELAY_END_WORD;
    if reply.is_empty() || is_end {
        return None;
    }
    Some(format!("{RELAY_HINT}\n\n{}", tail_chars(reply, MAX_OUTPUT_CHARS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_skips_empty_and_end_replies_but_not_repeated_ones() {
        assert_eq!(relay_body("  "), None);
        assert_eq!(relay_body(" 結束。\n"), None);
        let body = relay_body("好了").unwrap();
        assert!(body.starts_with(RELAY_HINT));
        assert!(body.ends_with("\n\n好了"));
        assert_eq!(relay_body("好了"), Some(body));
        // 只是提到「結束」不算談完
        assert!(relay_body("我們不會結束這件事").is_some());
    }

    #[test]
    fn compose_keeps_the_latest_output_and_default_task() {
        let text = compose(Handoff { from_name: "前端", from_id: 3, output: "  完成登入頁  ", note: " " });
        assert!(text.contains("「前端」(agent 3)"));
        assert!(text.contains("\n完成登入頁\n"));
        assert!(text.ends_with("【交代】請接手繼續做下去。"));
        let long = "x".repeat(MAX_OUTPUT_CHARS) + "最新";
        let text = compose(Handoff { from_name: "A", from_id: 1, output: &long, note: "寫測試" });
        assert!(text.contains("…（前面省略）"));
        assert!(text.contains("最新"));
        assert!(text.ends_with("【交代】寫測試"));
    }

    #[test]
    fn envelope_names_the_sender() {
        let from_agent = envelope(Message { sender: Sender::Agent { name: "前端", id: 3 }, body: "幫我看 PR" });
        assert_eq!(from_agent, "【來自：「前端」(agent 3)】\n幫我看 PR");
        // 沒取名時不要寫成「agent 3」(agent 3)
        assert_eq!(Sender::Agent { name: "agent 3", id: 3 }.label(), "agent 3");
        assert_eq!(Sender::Agent { name: " ", id: 3 }.label(), "agent 3");
        let from_desktop = envelope(Message { sender: Sender::Desktop, body: "開始" });
        assert_eq!(from_desktop, "【來自：Claude Desktop】\n開始");
    }
}
