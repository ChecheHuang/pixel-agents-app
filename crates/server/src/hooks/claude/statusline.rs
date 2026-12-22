//! 狀態列橋接的指令格式：`claude/statusLineBridge.ts`（純函式）。安裝流程在 [`super::super::install`]。
//!
//! Claude 的 `statusLine` 只放一個指令（不像 hooks 是清單），所以橋接不能放在使用者的狀態列旁邊，只能把它**包住**：
//! 使用者的指令以 base64url 夾在我們的指令裡。編碼而不是直接接在後面：Claude 用 shell 執行整串，接在後面的
//! `cmd | other` 會被那個 shell 解析，管線會吃掉我們的輸出；base64url 沒有 shell 特殊字元。原指令放在設定本身
//! （不是另一個檔案），移除時可以一字不差地還原。
//!
//! Rust 版指令：`"<exe>" statusline` 或 `"<exe>" statusline --wrap <base64url(使用者指令)>`；Node 版
//! `node "<...>/claude-statusline.js" [--wrap <...>]` 也要認得（遷移時解出被包住的指令）。
//! [`wrapped_status_line_command`] 的三種結果：Some(Some(指令))、Some(None)＝沒包東西、None＝不是我們寫的格式
//! （被手動改過，呼叫端不能動它）。base64url 要能來回轉換成同一字串才算數。

use std::path::Path;
use std::sync::OnceLock;

use base64::Engine;
use regex::Regex;
use serde_json::{json, Value};

use super::constants::{CLAUDE_STATUSLINE_SCRIPT_NAME, STATUSLINE_SUBCOMMAND};
use super::entries::{binary_suffixes, matched_suffix};
use crate::core::constants::HOOK_SCRIPTS_DIR;
use crate::hooks::delivery::STATUSLINE_WRAP_FLAG;

/// Node 版狀態列腳本的後綴。
fn node_statusline_suffix() -> String {
    format!("/{HOOK_SCRIPTS_DIR}/{CLAUDE_STATUSLINE_SCRIPT_NAME}")
}

fn wrap_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    // 常數樣式，編譯不會失敗。
    PATTERN.get_or_init(|| Regex::new(&format!(r"^{STATUSLINE_WRAP_FLAG}\s+([A-Za-z0-9_-]+)$")).expect("--wrap 的樣式"))
}

/// 指令的哪一種形式是我們的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OurForm {
    /// `node "<...>/claude-statusline.js" ...`
    Node,
    /// `"<...>/pixel-agents-hook(.exe)" statusline ...`
    Binary,
}

/// 我們的腳本／程式路徑之後的文字（去掉收尾引號、前後空白），以及是哪一種形式。
/// Rust 形式要求接著是 `statusline` 子指令（同一支程式的 `hook` 子指令不是狀態列）。
fn our_form_and_rest(command: &str) -> Option<(OurForm, String)> {
    let node_suffix = [node_statusline_suffix()];
    let binary = binary_suffixes();
    let (form, suffix) = matched_suffix(command, &node_suffix)
        .map(|s| (OurForm::Node, s))
        .or_else(|| matched_suffix(command, &binary).map(|s| (OurForm::Binary, s)))?;
    // 在 1:1 正規化（分隔符號、ASCII 大小寫）的副本裡找，位置在原字串裡一樣有效；第一個 token 以後綴結尾，
    // 所以後綴第一次出現的位置就是腳本路徑。
    let normalized = command.replace('\\', "/").to_ascii_lowercase();
    let end = normalized.find(suffix)? + suffix.len();
    let after = &command[end..];
    let rest = after.strip_prefix(['"', '\'']).unwrap_or(after).trim();
    match form {
        OurForm::Node => Some((form, rest.to_owned())),
        OurForm::Binary => {
            let tail = rest.strip_prefix(STATUSLINE_SUBCOMMAND)?;
            // 子指令必須是完整的 token（`statuslinex` 不算）。
            (tail.is_empty() || tail.starts_with(char::is_whitespace)).then(|| (form, tail.trim().to_owned()))
        }
    }
}

/// 是我們的狀態列指令（Node 或 Rust 形式）。
pub fn is_our_status_line_command(command: &str) -> bool {
    our_form_and_rest(command).is_some()
}

/// Node 版的狀態列指令（遷移時判斷「還沒換成 Rust」用）。
pub fn is_node_status_line_command(command: &str) -> bool {
    our_form_and_rest(command).is_some_and(|(form, _)| form == OurForm::Node)
}

/// `statusLine` 的值是執行我們程式的 command 設定。
pub fn is_our_status_line(value: &Value) -> bool {
    value.get("command").and_then(Value::as_str).is_some_and(is_our_status_line_command) && value.is_object()
}

/// Rust 形式的指令，`wrapped`（使用者自己的狀態列）有給就包住它。
pub fn make_status_line_command(binary: &Path, wrapped: Option<&str>) -> String {
    let base = format!("\"{}\" {STATUSLINE_SUBCOMMAND}", binary.display());
    match wrapped {
        None => base,
        Some(inner) => format!("{base} {STATUSLINE_WRAP_FLAG} {}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(inner)),
    }
}

/// 見模組說明。
pub fn wrapped_status_line_command(command: &str) -> Option<Option<String>> {
    let (_, rest) = our_form_and_rest(command)?;
    if rest.is_empty() {
        return Some(None);
    }
    let encoded = wrap_pattern().captures(&rest)?.get(1)?.as_str().to_owned();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&encoded).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    // 來回轉換不一樣＝不是我們編的。
    let round_trips = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&decoded) == encoded;
    (round_trips && !decoded.trim().is_empty()).then_some(Some(decoded))
}

/// 設定檔原本沒有狀態列時安裝寫入的值：只有我們的指令、不包東西、沒有其他欄位。是 [`is_bare_our_status_line`] 的比對基準。
pub fn make_bare_status_line(binary: &Path) -> Value {
    json!({ "type": "command", "command": make_status_line_command(binary, None) })
}

/// `statusLine` 是否正好是 [`make_bare_status_line`] 寫的（備份判斷把它當成我們自己的輸出）。
/// 以寫入者為準：`command` 以外的欄位都要是寫入者寫的值，寫入者寫的欄位都要在；`command` 只看身分規則且不能包東西。
pub fn is_bare_our_status_line(value: &Value) -> bool {
    let Some(fields) = value.as_object() else { return false };
    let Some(command) = fields.get("command").and_then(Value::as_str) else { return false };
    if wrapped_status_line_command(command) != Some(None) {
        return false;
    }
    let reference = make_bare_status_line(Path::new(""));
    let Some(reference) = reference.as_object() else { return false };
    fields.iter().all(|(key, field)| key == "command" || reference.get(key) == Some(field))
        && reference.keys().all(|key| fields.contains_key(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUR_NODE: &str = "node \"/home/u/.pixel-agents/hooks/claude-statusline.js\"";
    const OUR_RUST: &str = "\"C:\\Users\\u\\.pixel-agents\\hooks\\pixel-agents-hook.exe\" statusline";
    const USER_COMMAND: &str = "bash ~/.claude/statusline.sh | sed 's/a/\"b\"/' && echo $COLUMNS";

    fn wrap(base: &str, inner: &str) -> String {
        format!("{base} --wrap {}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(inner))
    }

    #[test]
    fn recognizes_node_and_rust_forms_but_not_the_hook_subcommand() {
        assert!(is_our_status_line_command(OUR_NODE));
        assert!(is_our_status_line_command(OUR_RUST));
        assert!(is_our_status_line_command("\"/home/u/.pixel-agents/hooks/pixel-agents-hook\" statusline"));
        assert!(!is_our_status_line_command("\"/home/u/.pixel-agents/hooks/pixel-agents-hook\" hook"));
        assert!(!is_our_status_line_command("\"/home/u/.pixel-agents/hooks/pixel-agents-hook\" statuslinex"));
        assert!(!is_our_status_line_command("node \"/home/u/evil.pixel-agents/hooks/claude-statusline.js\""));
        assert!(!is_our_status_line_command("bash ~/s.sh"));
        assert!(is_node_status_line_command(OUR_NODE));
        assert!(!is_node_status_line_command(OUR_RUST));
    }

    #[test]
    fn wrapped_command_round_trips_in_both_forms() {
        assert_eq!(wrapped_status_line_command(OUR_NODE), Some(None));
        assert_eq!(wrapped_status_line_command(OUR_RUST), Some(None));
        assert_eq!(wrapped_status_line_command(&wrap(OUR_NODE, USER_COMMAND)), Some(Some(USER_COMMAND.to_owned())));
        assert_eq!(wrapped_status_line_command(&wrap(OUR_RUST, USER_COMMAND)), Some(Some(USER_COMMAND.to_owned())));
        let made = make_status_line_command(Path::new("/h/.pixel-agents/hooks/pixel-agents-hook"), Some(USER_COMMAND));
        assert_eq!(wrapped_status_line_command(&made), Some(Some(USER_COMMAND.to_owned())));
    }

    #[test]
    fn hand_edits_are_not_ours_to_decode() {
        assert_eq!(wrapped_status_line_command(&format!("{OUR_NODE} --wrap not@base64!")), None);
        assert_eq!(wrapped_status_line_command(&format!("{OUR_NODE} --x")), None);
        assert_eq!(wrapped_status_line_command(&format!("{OUR_RUST} --wrap")), None);
        // 解得開但不是來回一致（結尾位元不是 0）
        assert_eq!(wrapped_status_line_command(&format!("{OUR_NODE} --wrap YR")), None);
        // 包的是空白
        assert_eq!(wrapped_status_line_command(&wrap(OUR_NODE, "   ")), None);
        assert_eq!(wrapped_status_line_command("bash ~/s.sh"), None);
    }

    // claudeSettingsOwnership.test.ts 的 isBareOurStatusLine
    #[test]
    fn bare_status_line_cases() {
        let bare = json!({ "type": "command", "command": OUR_NODE });
        let wrapped = wrap(OUR_NODE, "echo hi");
        let cases: Vec<(&str, Value, bool)> = vec![
            ("our bare command", bare.clone(), true),
            ("keys in another order", json!({ "command": OUR_NODE, "type": "command" }), true),
            ("cased path", json!({ "type": "command", "command": "node \"/home/u/.Pixel-Agents/Hooks/Claude-StatusLine.js\"" }), true),
            ("rust bare", json!({ "type": "command", "command": OUR_RUST }), true),
            ("an extra field", json!({ "type": "command", "command": OUR_NODE, "padding": 0 }), false),
            ("no type", json!({ "command": OUR_NODE }), false),
            ("another type", json!({ "type": "static", "command": OUR_NODE }), false),
            ("a wrapped command", json!({ "type": "command", "command": wrapped }), false),
            ("a hand-edited command", json!({ "type": "command", "command": format!("{OUR_NODE} --x") }), false),
            ("a foreign command", json!({ "type": "command", "command": "bash ~/s.sh" }), false),
            ("a non-string command", json!({ "type": "command", "command": 1 }), false),
            ("null", Value::Null, false),
            ("a string", json!(OUR_NODE), false),
            ("an array", json!([bare]), false),
        ];
        for (label, value, expected) in cases {
            assert_eq!(is_bare_our_status_line(&value), expected, "{label}");
        }
        assert!(is_bare_our_status_line(&make_bare_status_line(Path::new("/home/u/.pixel-agents/hooks/pixel-agents-hook"))));
        assert!(is_bare_our_status_line(&make_bare_status_line(Path::new("C:\\Users\\u\\.pixel-agents\\hooks\\pixel-agents-hook.exe"))));
    }
}
