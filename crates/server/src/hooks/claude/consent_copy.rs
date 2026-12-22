//! 同意詢問的文字：`claude/consentCopy.ts`。原文照搬（前端直接顯示），不要改寫——那是使用者同意的內容。
//!
//! 兩段：HEADLINE 是 Intro 同意步驟的標題（不放任何揭露事實），DISCLOSURE 是內文（三段，以空行分隔，
//! 前端依空行切成段落）。事件數從 `CLAUDE_HOOK_EVENTS` 算，不寫死：清單一改，寫死的數字就變成謊話。

use super::constants::{CLAUDE_HOOK_EVENTS, SETTINGS_BACKUP_SUFFIX};

const SETTINGS_FILE: &str = "~/.claude/settings.json";

/// 為什麼問＋要寫什麼。
pub fn consent_fact_what() -> String {
    format!(
        "為了讓 agent 即時動起來，Pixel Agents 會在 {SETTINGS_FILE} 加上 {} 個 Claude Code 事件的 hooks。\
         原本的設定都會保留，並先備份一次，存成 settings.json{SETTINGS_BACKUP_SUFFIX}。",
        CLAUDE_HOOK_EVENTS.len()
    )
}

/// 哪些資料會移動、停在哪裡。
pub const CONSENT_FACT_DATA: &str = "Claude Code 會把這些事件（包含工具名稱與工具輸入）傳給這台電腦上的 Pixel Agents server。\
資料都留在本機：server 只監聽 127.0.0.1，除非你特地用 --host 啟動、開放到網路上。";

/// 怎麼復原。
pub const CONSENT_FACT_REVERSIBLE: &str = "隨時可以在「設定 → 即時偵測 agent 狀態」移除這些 hooks。";

/// 第一次詢問的標題。
pub const CONSENT_INSTALL_HEADLINE: &str = "還有一件事：hooks！";

/// 三段揭露事實，以空行分隔。
pub fn consent_disclosure() -> String {
    [consent_fact_what().as_str(), CONSENT_FACT_DATA, CONSENT_FACT_REVERSIBLE].join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // consentCopy.test.ts
    #[test]
    fn carries_every_disclosure_fact_in_the_shared_block() {
        let disclosure = consent_disclosure();
        let count = format!("{} 個 Claude Code 事件", CLAUDE_HOOK_EVENTS.len());
        for fact in ["~/.claude/settings.json", count.as_str(), "原本的設定都會保留", "工具名稱與工具輸入", "127.0.0.1", "設定 → 即時偵測 agent 狀態"] {
            assert!(disclosure.contains(fact), "缺少：{fact}");
        }
        assert!(disclosure.contains(&format!("settings.json{SETTINGS_BACKUP_SUFFIX}")));
    }

    #[test]
    fn asks_about_a_first_install_in_three_paragraphs() {
        let disclosure = consent_disclosure();
        assert!(disclosure.contains("加上"));
        assert!(!CONSENT_INSTALL_HEADLINE.contains("already installed"));
        assert_eq!(disclosure.split("\n\n").count(), 3);
    }

    #[test]
    fn text_matches_the_node_copy_byte_for_byte() {
        assert_eq!(
            consent_fact_what(),
            "為了讓 agent 即時動起來，Pixel Agents 會在 ~/.claude/settings.json 加上 12 個 Claude Code 事件的 hooks。原本的設定都會保留，並先備份一次，存成 settings.json.pixel-agents.backup。"
        );
        assert_eq!(
            CONSENT_FACT_DATA,
            "Claude Code 會把這些事件（包含工具名稱與工具輸入）傳給這台電腦上的 Pixel Agents server。資料都留在本機：server 只監聽 127.0.0.1，除非你特地用 --host 啟動、開放到網路上。"
        );
    }
}
