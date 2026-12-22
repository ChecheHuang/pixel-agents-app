//! 「這個 hook 是不是我們的」與我們寫的項目長什麼樣：`claude/claudeHookEntries.ts`＋`claude/commandIdentity.ts`。
//! 規則見 [`super::super`] 的遷移規則第 4 點。全部是純函式。
//!
//! 身分判斷兩頭都要錨定（TS 的長篇說明濃縮）：
//! - 只看**第一個 token**（`node <腳本>` 取腳本）：路徑出現在後面是參數或註解，不是被執行的東西。
//! - 只認**絕對路徑**：相對路徑會依 Claude 當下的資料夾解析，指的幾乎一定是專案裡別人的檔案。
//! - 後綴必須**從分隔符號開始、到 token 結尾為止**：`claude-hook.js.backup`、`evil.pixel-agents/...` 都不是我們的。
//! - **不分大小寫**：macOS／Windows 的磁碟不分大小寫，換了大小寫的路徑就是同一個檔案、真的會執行。
//! - 不解析符號連結：別名指向我們的腳本時認不出來，最壞只是多執行一次；反過來解析路徑才會刪到別人的 hook。
//!
//! 跟 TS 的差別：轉小寫只轉 ASCII（後綴全是 ASCII；JS 的 toLowerCase 會把 Kelvin 符號 `K` 轉成 `k` 之類，
//! 只會多出誤判，不會少認我們自己寫的路徑）。

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::constants::{CLAUDE_HOOK_SCRIPT_NAME, HOOK_BINARY_NAMES, HOOK_SUBCOMMAND, LEGACY_HOOK_SCRIPT_NAME};
use crate::core::constants::HOOK_SCRIPTS_DIR;

/// 我們寫的 hook 項目的逾時秒數（照 Node 版）。
pub const HOOK_ENTRY_TIMEOUT_SECONDS: u64 = 5;

/// 結束一個路徑 token 的字元。我們的路徑要嘛是整個 token，要嘛在這些字元前結束。
const PATH_TERMINATORS: [char; 10] = [' ', '\t', '"', '\'', ';', '&', '|', '>', '<', ')'];

fn node_invocation() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    // 常數樣式，編譯不會失敗。
    PATTERN.get_or_init(|| Regex::new(r#"^"?(?:[^"]*[/\\])?node(?:\.exe)?"?\s+(.+)$"#).expect("node 呼叫的樣式"))
}

fn windows_absolute() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[a-zA-Z]:/").expect("磁碟代號的樣式"))
}

/// Node 版 hook 腳本的後綴（`/.pixel-agents/hooks/claude-hook.js`）。
pub fn node_hook_suffix() -> String {
    format!("/{HOOK_SCRIPTS_DIR}/{CLAUDE_HOOK_SCRIPT_NAME}")
}

/// Rust 版 hook 程式的後綴（兩個平台的檔名都認）。
pub fn binary_suffixes() -> Vec<String> {
    HOOK_BINARY_NAMES.iter().map(|name| format!("/{HOOK_SCRIPTS_DIR}/{name}")).collect()
}

/// 指令要執行的檔案（第一個 token；`node <腳本>` 取腳本），正規化成 `/` 分隔；不是絕對路徑回 None。
pub fn first_command_token(command: &str) -> Option<String> {
    let trimmed = command.trim();
    let raw = node_invocation().captures(trimmed).and_then(|c| c.get(1)).map_or(trimmed, |m| m.as_str());
    let token = read_token(raw.trim())?;
    let normalized = token.replace('\\', "/");
    let absolute = normalized.starts_with('/') || windows_absolute().is_match(&normalized);
    absolute.then_some(normalized)
}

/// 讀一個 shell token：引號字串，或到第一個結束字元為止。空的或引號沒關回 None。
fn read_token(raw: &str) -> Option<&str> {
    let quote = raw.chars().next()?;
    if quote == '"' || quote == '\'' {
        let rest = &raw[quote.len_utf8()..];
        let end = rest.find(quote)?;
        return (end > 0).then(|| &rest[..end]);
    }
    let end = raw.find(|c: char| PATH_TERMINATORS.contains(&c)).unwrap_or(raw.len());
    (end > 0).then(|| &raw[..end])
}

/// 指令執行的檔案以哪個後綴結尾（後綴要小寫、以 `/` 開頭）；比對不分大小寫。
pub fn matched_suffix<'a>(command: &str, suffixes: &'a [String]) -> Option<&'a str> {
    let token = first_command_token(command)?.to_ascii_lowercase();
    suffixes.iter().map(String::as_str).find(|suffix| token.ends_with(suffix))
}

/// 指令執行的檔案是否以其中一個後綴（小寫、以 `/` 開頭）結尾，不分大小寫。
pub fn command_runs_script(command: &str, suffixes: &[&str]) -> bool {
    let owned: Vec<String> = suffixes.iter().map(|s| (*s).to_owned()).collect();
    matched_suffix(command, &owned).is_some()
}

/// hook 指令是我們的（Node 版、舊名、Rust 版任一種）。
pub fn is_our_hook_command(command: &str) -> bool {
    let suffixes: Vec<String> =
        [node_hook_suffix(), format!("/{LEGACY_HOOK_SCRIPT_NAME}")].into_iter().chain(binary_suffixes()).collect();
    matched_suffix(command, &suffixes).is_some()
}

/// 一個 hook 物件是我們的。容忍垃圾元素（null、純量）：那些不可能是我們的，也不能讓掃描當掉。
pub fn is_our_hook(hook: &Value) -> bool {
    hook.get("command").and_then(Value::as_str).is_some_and(is_our_hook_command)
}

/// `"<exe>" hook`：Claude 經 shell（Windows 上通常是 Git Bash）執行，路徑一律加引號（家目錄可能有空白）。
pub fn make_hook_command(binary: &Path) -> String {
    format!("\"{}\" {HOOK_SUBCOMMAND}", binary.display())
}

/// 我們寫入每個事件的項目：`{ matcher: "", hooks: [{ type: "command", command: "\"<exe>\" hook", timeout: 5 }] }`。
pub fn make_hook_entry(binary: &Path) -> Value {
    json!({
        "matcher": "",
        "hooks": [{ "type": "command", "command": make_hook_command(binary), "timeout": HOOK_ENTRY_TIMEOUT_SECONDS }],
    })
}

/// `hooks` 的內容是否完全是我們的安裝器寫的（備份判斷）。以寫入者 [`make_hook_entry`] 為準逐欄比對，
/// 不另寫一份描述（另寫的會跟寫入者漂移，讓我們把自己剛寫的內容當成使用者的而備份）。
/// `command`（路徑隨家目錄與版本變）與 `timeout`（舊版本不同）不比。
pub fn hooks_hold_only_ours(hooks: &Value) -> bool {
    let Some(events) = hooks.as_object() else { return false };
    let reference = make_hook_entry(Path::new(""));
    let reference_fields = reference.as_object().cloned().unwrap_or_default();
    let reference_hook_fields = reference["hooks"][0].as_object().cloned().unwrap_or_default();
    // serde_json 的 Map（IndexMap）比較不看 key 順序，跟 isDeepStrictEqual 一樣。
    let matches_writer = |fields: &Map<String, Value>, key: &str, value: &Value| fields.get(key) == Some(value);
    events.values().all(|entries| {
        // 空的事件陣列不是我們的：安裝一定會填，移除會刪掉自己清空的 key。
        let Some(entries) = entries.as_array().filter(|e| !e.is_empty()) else { return false };
        entries.iter().all(|entry| {
            let Some(entry) = entry.as_object() else { return false };
            let fields_ok = entry.iter().filter(|(key, _)| *key != "hooks").all(|(k, v)| matches_writer(&reference_fields, k, v));
            let Some(hooks) = entry.get("hooks").and_then(Value::as_array).filter(|h| !h.is_empty()) else { return false };
            fields_ok
                && hooks.iter().all(|hook| {
                    is_our_hook(hook)
                        && hook.as_object().is_some_and(|fields| {
                            fields
                                .iter()
                                .filter(|(key, _)| *key != "command" && *key != "timeout")
                                .all(|(k, v)| matches_writer(&reference_hook_fields, k, v))
                        })
                })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUR_HOOK: &str = "node \"/home/u/.pixel-agents/hooks/claude-hook.js\"";

    // claudeHookInstaller.test.ts「hook command identity」的全部案例，外加 Rust 指令形式。
    #[test]
    fn hook_command_identity() {
        let cases: [(&str, &str, bool); 30] = [
            ("unix path", "node \"/home/me/.pixel-agents/hooks/claude-hook.js\"", true),
            ("windows path", "node \"C:\\Users\\x\\.pixel-agents\\hooks\\claude-hook.js\"", true),
            ("unquoted unix path", "node /home/me/.pixel-agents/hooks/claude-hook.js", true),
            ("bare absolute path", "/home/me/.pixel-agents/hooks/claude-hook.js", true),
            ("absolute node binary", "/usr/local/bin/node /home/me/.pixel-agents/hooks/claude-hook.js", true),
            ("windows node binary", "C:\\Program Files\\node.exe \"C:\\U\\x\\.pixel-agents\\hooks\\claude-hook.js\"", true),
            ("bare relative path", ".pixel-agents/hooks/claude-hook.js", false),
            ("dot-slash relative path", "./.pixel-agents/hooks/claude-hook.js", false),
            ("relative path via node", "node .pixel-agents/hooks/claude-hook.js", false),
            ("legacy script name", "node /home/me/.pixel-agents/pixel-agents-hook.js", true),
            ("foreign backup dir", "node /opt/.pixel-agents-backup/claude-hook.js", false),
            ("bare script name", "node claude-hook.js", false),
            ("other tool", "node /opt/other-tool/hook.js", false),
            ("suffixed .backup", "node /opt/.pixel-agents/hooks/claude-hook.js.backup", false),
            ("suffixed .disabled", "node /opt/.pixel-agents/hooks/claude-hook.js.disabled", false),
            ("no separator", "node /opt/evil.pixel-agents/hooks/claude-hook.js", false),
            ("legacy without separator", "node /opt/my-pixel-agents-hook.js", false),
            ("legacy with suffix", "node /opt/.pixel-agents/pixel-agents-hook.js.bak", false),
            ("inside a comment", "true # /opt/.pixel-agents/hooks/claude-hook.js", false),
            ("wrapper argument", "wrapper --note=\".pixel-agents/hooks/claude-hook.js\" /usr/bin/x", false),
            ("deeper path", "node /home/me/.pixel-agents/hooks/claude-hook.js/inner.js", false),
            ("differently cased", "node \"/home/X/.Pixel-Agents/Hooks/Claude-Hook.js\"", true),
            // Rust 版
            ("rust windows exe", "\"C:\\Users\\x\\.pixel-agents\\hooks\\pixel-agents-hook.exe\" hook", true),
            ("rust unix binary", "\"/home/me/.pixel-agents/hooks/pixel-agents-hook\" hook", true),
            ("rust unquoted", "/home/me/.pixel-agents/hooks/pixel-agents-hook hook", true),
            ("rust path with spaces", "\"C:\\Users\\Jo Smith\\.pixel-agents\\hooks\\pixel-agents-hook.exe\" hook", true),
            ("rust cased", "\"C:\\USERS\\X\\.PIXEL-AGENTS\\HOOKS\\PIXEL-AGENTS-HOOK.EXE\" hook", true),
            ("rust lookalike suffix", "\"/opt/.pixel-agents/hooks/pixel-agents-hook.exe.old\" hook", false),
            ("rust relative", "\".pixel-agents/hooks/pixel-agents-hook.exe\" hook", false),
            ("rust lookalike dir", "\"/opt/x.pixel-agents/hooks/pixel-agents-hook\" hook", false),
        ];
        for (label, command, expected) in cases {
            assert_eq!(is_our_hook_command(command), expected, "{label}: {command}");
        }
    }

    #[test]
    fn first_token_parsing() {
        assert_eq!(first_command_token("node \"/a/b.js\" x").as_deref(), Some("/a/b.js"));
        assert_eq!(first_command_token("\"C:\\x\\y.exe\" hook").as_deref(), Some("C:/x/y.exe"));
        assert_eq!(first_command_token("'/a b/c' z").as_deref(), Some("/a b/c"));
        assert_eq!(first_command_token("\"unterminated"), None);
        assert_eq!(first_command_token("\"\" x"), None);
        assert_eq!(first_command_token(""), None);
        assert_eq!(first_command_token("/a/b;rm -rf").as_deref(), Some("/a/b"));
    }

    #[test]
    fn the_entry_we_write_is_recognized_as_ours() {
        let entry = make_hook_entry(Path::new("C:\\Users\\u\\.pixel-agents\\hooks\\pixel-agents-hook.exe"));
        assert_eq!(entry["hooks"][0]["command"], "\"C:\\Users\\u\\.pixel-agents\\hooks\\pixel-agents-hook.exe\" hook");
        assert_eq!(entry["hooks"][0]["timeout"], 5);
        assert!(is_our_hook(&entry["hooks"][0]));
        assert!(hooks_hold_only_ours(&json!({ "Stop": [entry] })));
    }

    fn our_entry(hook: Value, entry: Value) -> Value {
        let mut hook_object = json!({ "type": "command", "command": OUR_HOOK, "timeout": 5 });
        hook.as_object().into_iter().flatten().for_each(|(k, v)| {
            hook_object[k] = v.clone();
        });
        let mut entry_object = json!({ "matcher": "", "hooks": [hook_object] });
        entry.as_object().into_iter().flatten().for_each(|(k, v)| {
            entry_object[k] = v.clone();
        });
        entry_object
    }

    // claudeSettingsOwnership.test.ts 的 hooks 部分
    #[test]
    fn hooks_hold_only_ours_cases() {
        let ours = || our_entry(json!({}), json!({}));
        let cases: Vec<(&str, Value, bool)> = vec![
            ("empty hooks object", json!({}), true),
            ("our entries", json!({ "Stop": [ours()], "PreToolUse": [ours()] }), true),
            ("another timeout", json!({ "Stop": [our_entry(json!({ "timeout": 30 }), json!({}))] }), true),
            ("no timeout", json!({ "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": OUR_HOOK }] }] }), true),
            ("two of ours", json!({ "Stop": [ours(), ours()] }), true),
            ("keys in another order", json!({ "Stop": [{ "hooks": [{ "timeout": 5, "command": OUR_HOOK, "type": "command" }], "matcher": "" }] }), true),
            ("hooks as an array", json!([]), false),
            ("hooks null", Value::Null, false),
            ("hooks a string", json!("x"), false),
            ("empty event array", json!({ "Stop": [] }), false),
            ("non-array event", json!({ "Stop": {} }), false),
            ("null entry", json!({ "Stop": [null] }), false),
            ("array entry", json!({ "Stop": [[]] }), false),
            ("non-empty matcher", json!({ "Stop": [our_entry(json!({}), json!({ "matcher": "Bash" }))] }), false),
            ("unknown entry field", json!({ "Stop": [our_entry(json!({}), json!({ "note": 1 }))] }), false),
            ("entry with no hooks", json!({ "Stop": [{ "matcher": "" }] }), false),
            ("entry with empty hooks", json!({ "Stop": [{ "matcher": "", "hooks": [] }] }), false),
            ("foreign command", json!({ "Stop": [our_entry(json!({ "command": "node /opt/x.js" }), json!({}))] }), false),
            (
                "foreign hook beside ours",
                json!({ "Stop": [{ "matcher": "", "hooks": [ours()["hooks"][0].clone(), { "type": "command", "command": "echo" }] }] }),
                false,
            ),
            ("non-command type", json!({ "Stop": [our_entry(json!({ "type": "prompt" }), json!({}))] }), false),
            ("unknown hook field", json!({ "Stop": [our_entry(json!({ "async": true }), json!({}))] }), false),
            ("null hook", json!({ "Stop": [{ "matcher": "", "hooks": [null] }] }), false),
        ];
        for (label, hooks, expected) in cases {
            assert_eq!(hooks_hold_only_ours(&hooks), expected, "{label}");
        }
    }
}
