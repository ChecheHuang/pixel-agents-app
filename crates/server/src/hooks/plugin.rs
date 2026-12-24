//! 工坊自己的 Claude plugin 附帶的兩個 hook（原本是 `plugin/hooks/*.js`，隨附的 Node 要拿掉所以搬來這裡），
//! 由 `pixel-agents-hook plugin <名稱>` 執行。stdin／stdout 的格式跟 Node 版一模一樣。

use regex::Regex;
use serde_json::{json, Map, Value};

/// `plugin` 子指令底下的名稱。
pub const ZH_TW_CONTEXT: &str = "zh-tw-context";
pub const TRIM_BUILD_OUTPUT: &str = "trim-build-output";

/// SessionStart（開場、/clear、壓縮後都會跑）：要求思考與回覆都用正體中文，回覆先講答案、不寒暄。
/// settings 的 language 只管回覆，思考語言要靠這段指示。
const ZH_TW_INSTRUCTION: &[&str] = &[
    "語言規則（Pixel Agents 小程式設定，優先於其他語言偏好）：",
    "- 思考過程（thinking）與所有回覆一律使用正體中文（台灣用語），包含簡短的狀態說明。",
    "- 程式碼、指令、檔名、路徑、錯誤訊息原文與專有名詞維持原文，不要翻譯。",
    "",
    "回覆風格：",
    "- 先講答案或結論，再補原因與下一步。",
    "- 不寒暄、不客套：不要「好的！」「我很樂意幫忙」開頭，也不要在結尾重述一遍或問「還需要什麼嗎」。",
    "- 精簡不能犧牲清楚：否定詞、數字、限制條件一個都不能省；有安全疑慮、不可復原的操作、或要問使用者問題時，用完整句子說清楚。",
    "",
    "瀏覽器（Pixel Agents 小程式設定，這是使用者的明確偏好，優先於其他說「幫我查要用 Chrome」的規則，包含 CLAUDE.md 與 connect-browser skill）：",
    "- 查網頁、讀連結、開網站、幫我查、登入後的頁面，一律先用小程式的內建瀏覽器（pixel-agents MCP 的 browser_* 工具，見 app-browser skill）。",
    "- 不要為此叫用 connect-browser、chrome-devtools 或 Claude in Chrome，也不要為此詢問使用者「要不要用 Chrome」。",
    "- 只有使用者明說要用他自己的 Chrome，或內建瀏覽器確實做不到時才改用，並先說明原因。開發時驗證 localhost 畫面不受這條限制。",
    "- 這條規則整段對話都有效（對話變長、被壓縮後也一樣）：每次要查網頁、讀連結時，直接呼叫 browser_* 工具，不要先用 WebFetch／WebSearch，也不要先問使用者。使用者按工具列的 🔍 會送出 /pixel-agents-app:app-browser，那就是明確要求用內建瀏覽器；送出 /pixel-agents-app:connect-browser 則是明確要求用他自己的 Chrome。",
    "",
    "模型選擇（Pixel Agents 小程式設定）：",
    "- 開 subagent（Agent 工具）之前，先用 AskUserQuestion 問使用者要用哪個模型（對應 model 參數），並依任務難度給推薦：",
    "  低（搜尋、讀檔、整理資料、照固定格式產出）→ haiku；中（一般分析、單一模組的修改或審查）→ sonnet；高（跨層除錯、架構設計、需要細讀大量程式碼的判斷）→ opus，或跟主對話相同。",
    "- 同一批平行的 subagent 一題問完；skill 本來就有「要不要開 subagent」的提問時，把模型選擇併進同一次提問，不要多問一輪。",
    "- subagent_type 是 \"fork\" 時會忽略 model、一律沿用主對話的模型；要換模型就改開一般 subagent。",
    "- 主任務：你無法切換自己的模型。只有任務難度和目前模型差很多時，才在開工前用 AskUserQuestion 問使用者要不要先用 /model <名稱> 切換；平常不問。",
];

/// zh-tw-context 的輸出（不讀 stdin）。
pub fn zh_tw_context() -> String {
    json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": ZH_TW_INSTRUCTION.join("\n") } }).to_string()
}

/// cargo 的輸出動輒幾千行，只留最後一段再交給 Claude（錯誤與結尾摘要都在最後）。
const TAIL_LINES: u32 = 100;
/// 只改「單純的一條 cargo 指令」（可有 cd 前綴）：有管線、分號、重導向、變數展開的一律不碰，避免改壞原本的意思。
const SIMPLE_CARGO: &str = r#"^(cd [^;&|<>`$#\\\n"']+ && )?cargo (build|test|check|clippy)( [^;&|<>`$#\\\n"']*)?$"#;

/// 回傳改寫後的指令；不需要改回 None。
pub fn trimmed_command(command: Option<&str>) -> Option<String> {
    let trimmed = command?.trim();
    // 正規式是常數，編譯失敗只會是程式寫錯：當作不改寫（不能讓 Bash 指令因此失敗）。
    let pattern = Regex::new(SIMPLE_CARGO).ok()?;
    // pipefail：管線最後是 tail，沒有它 cargo 失敗時結束碼會被 tail 的 0 蓋掉。
    pattern.is_match(trimmed).then(|| format!("set -o pipefail; {trimmed} 2>&1 | tail -n {TAIL_LINES}"))
}

/// trim-build-output 的輸出。stdin 不是 JSON 時 Node 版會丟例外（結束碼 1、stderr 有錯誤、stdout 空）：
/// 回傳 Err 讓呼叫端照做（Claude 把非 0、非 2 的結束碼當成不阻擋的錯誤，指令照常執行）。
pub fn trim_build_output(stdin: &str) -> Result<String, serde_json::Error> {
    let input: Value = serde_json::from_str(stdin)?;
    let tool_input = input.get("tool_input");
    let Some(command) = trimmed_command(tool_input.and_then(|t| t.get("command")).and_then(Value::as_str)) else {
        return Ok("{}".to_owned());
    };
    // `{ ...input.tool_input, command }`：保留其他欄位（description、timeout），command 換掉（位置不變）。
    let mut updated: Map<String, Value> = tool_input.and_then(Value::as_object).cloned().unwrap_or_default();
    updated.insert("command".into(), Value::String(command));
    Ok(json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "updatedInput": updated } }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_cargo_commands_get_tail_and_pipefail() {
        assert_eq!(trimmed_command(Some("cargo build")).as_deref(), Some("set -o pipefail; cargo build 2>&1 | tail -n 100"));
        assert_eq!(
            trimmed_command(Some("cargo test --release foo")).as_deref(),
            Some("set -o pipefail; cargo test --release foo 2>&1 | tail -n 100")
        );
    }

    #[test]
    fn a_cd_prefix_is_still_rewritten() {
        assert_eq!(
            trimmed_command(Some("cd /c/work/app && cargo check")).as_deref(),
            Some("set -o pipefail; cd /c/work/app && cargo check 2>&1 | tail -n 100")
        );
    }

    #[test]
    fn pipes_redirects_chains_and_other_commands_are_left_alone() {
        for command in ["cargo build | tail -5", "cargo build 2>&1", "cargo build && cargo test", "cargo run", "ls", "echo $(cargo build)"] {
            assert_eq!(trimmed_command(Some(command)), None, "{command}");
        }
    }

    #[test]
    fn non_string_input_is_left_alone() {
        assert_eq!(trimmed_command(None), None);
        assert_eq!(trim_build_output(r#"{"tool_input":{"command":5}}"#).expect("是 JSON"), "{}");
        assert_eq!(trim_build_output("{}").expect("是 JSON"), "{}");
        assert!(trim_build_output("not json").is_err());
    }

    #[test]
    fn output_keeps_the_other_tool_input_fields() {
        let out = trim_build_output(r#"{"tool_name":"Bash","tool_input":{"command":"cargo test","description":"跑測試","timeout":600000}}"#)
            .expect("是 JSON");
        assert_eq!(
            out,
            r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","updatedInput":{"command":"set -o pipefail; cargo test 2>&1 | tail -n 100","description":"跑測試","timeout":600000}}}"#
        );
    }

    #[test]
    fn zh_tw_context_matches_the_node_output_shape() {
        let out: Value = serde_json::from_str(&zh_tw_context()).expect("是 JSON");
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "SessionStart");
        let text = out["hookSpecificOutput"]["additionalContext"].as_str().expect("字串");
        assert!(text.starts_with("語言規則（Pixel Agents 小程式設定"));
        assert_eq!(text.lines().count(), ZH_TW_INSTRUCTION.len());
    }
}
