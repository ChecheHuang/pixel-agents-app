//! 終端機的環境變數：`terminal/terminalEnv.ts`（`sessionMarkersUnset` 只給 VS Code 用，沒搬），
//! 加上工坊開 Node server 時對環境做的事（`src/main.rs` 的 `spawn_server`）：Rust server 住在工坊程序裡，
//! 那一層不存在了，改在這裡對每個 agent 的終端機做。

use std::collections::BTreeMap;

use crate::core::constants::{TERMINAL_DEFAULT_LANG, TERMINAL_TERM_NAME};
use crate::core::provider::HookProvider;

/// 沒有指定任何語系（LC_ALL、LC_CTYPE、LANG）時補一個 UTF-8 的 LANG（跟 Terminal.app、iTerm 一樣）；
/// 使用者自己選的語系（就算不是 UTF-8）不動。TERM 一律設成 xterm-256color。
pub fn terminal_env(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let has_locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|key| env.get(*key).is_some_and(|v| !v.is_empty()));
    let mut result = env.clone();
    if !has_locale {
        result.insert("LANG".into(), TERMINAL_DEFAULT_LANG.into());
    }
    result.insert("TERM".into(), TERMINAL_TERM_NAME.into());
    result
}

/// 工坊開 Node server 時拿掉的變數（`src/main.rs` 的 `INHERITED_TERMINAL_VARS`）：從 VS Code、Windows Terminal
/// 或某個 Claude session 裡開的工坊，不能把「不要顏色」「你在別的終端機／session 裡」傳給 agent。
const WORKSHOP_STRIPPED_VARS: [&str; 6] =
    ["NO_COLOR", "FORCE_COLOR", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"];

/// 工坊開 Node server 時加上、Node 的 agent 因此全部繼承到的變數（`spawn_server` 的 `.env(...)`）。
/// 從 Finder／檔案總管開啟時沒有 COLORTERM；內嵌的 xterm.js 支援全彩。AUTO_CONNECT_IDE 讓 Claude 自動連上
/// 工作資料夾相符的 IDE（工坊自己也扮演 IDE，見工坊的 ide.rs）。
const WORKSHOP_ADDED_VARS: [(&str, &str); 2] = [("COLORTERM", "truecolor"), ("CLAUDE_CODE_AUTO_CONNECT_IDE", "true")];

/// Windows 的環境變數名稱不分大小寫（`Path` 與 `PATH` 是同一個）。
fn same_var_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// 在環境表裡找一個變數（Windows 不分大小寫）。
pub fn env_value<'a>(env: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    env.iter().find(|(key, _)| same_var_name(key, name)).map(|(_, value)| value.as_str())
}

/// 蓋上一組變數：同名（Windows 不分大小寫）的舊值先拿掉，免得 `Path` 與 `PATH` 同時存在。
fn overlay(base: BTreeMap<String, String>, extra: &[(String, String)]) -> BTreeMap<String, String> {
    let mut result: BTreeMap<String, String> =
        base.into_iter().filter(|(key, _)| !extra.iter().any(|(name, _)| same_var_name(key, name))).collect();
    result.extend(extra.iter().cloned());
    result
}

#[derive(Clone, Copy)]
pub struct AgentEnv<'a> {
    pub provider: &'a dyn HookProvider,
    /// 這個程序自己的環境（呼叫端傳 `std::env::vars()` 收成的表；測試傳假的）。
    pub parent: &'a BTreeMap<String, String>,
    /// 提供者的啟動命令要的變數（`LaunchCommand::env`），蓋在最上面。
    pub launch: &'a [(String, String)],
}

/// 一個 agent 終端機的完整環境，順序跟 Node 版實際發生的一樣：
/// 工坊開 server 時拿掉／加上的變數 → 去掉提供者的 session 標記（`inheritedEnv`）→ 提供者要的變數 →
/// `terminalEnv`（TERM、沒有語系時補 UTF-8 的 LANG）。
pub fn agent_terminal_env(request: AgentEnv<'_>) -> BTreeMap<String, String> {
    let workshop_parent: BTreeMap<String, String> = request
        .parent
        .iter()
        .filter(|(key, _)| !WORKSHOP_STRIPPED_VARS.iter().any(|name| same_var_name(key, name)))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let added: Vec<(String, String)> =
        WORKSHOP_ADDED_VARS.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
    let workshop_parent = overlay(workshop_parent, &added);
    let inherited = inherited_env(InheritedEnv { provider: request.provider, parent: &workshop_parent });
    terminal_env(&overlay(inherited, request.launch))
}

#[derive(Clone, Copy)]
pub struct InheritedEnv<'a> {
    pub provider: &'a dyn HookProvider,
    /// 這個程序自己的環境（呼叫端傳 `std::env::vars()` 收成的表；測試傳假的）。
    pub parent: &'a BTreeMap<String, String>,
}

/// agent 終端機繼承的環境：去掉提供者的 session 標記。不去掉的話，從某個 Claude session 裡啟動的工坊，
/// 開出來的每個 agent 都會被當成那個 session 的子 session。
pub fn inherited_env(request: InheritedEnv<'_>) -> BTreeMap<String, String> {
    request
        .parent
        .iter()
        .filter(|(key, _)| !request.provider.is_inherited_session_env(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::provider::test_support::FakeProvider;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn adds_utf8_lang_only_without_a_locale() {
        let result = terminal_env(&env(&[("PATH", "/bin")]));
        assert_eq!(result.get("LANG").map(String::as_str), Some(TERMINAL_DEFAULT_LANG));
        assert_eq!(result.get("TERM").map(String::as_str), Some(TERMINAL_TERM_NAME));
        let chosen = terminal_env(&env(&[("LC_CTYPE", "C"), ("TERM", "dumb")]));
        assert_eq!(chosen.get("LANG"), None);
        assert_eq!(chosen.get("TERM").map(String::as_str), Some(TERMINAL_TERM_NAME));
    }

    #[test]
    fn empty_locale_counts_as_missing() {
        assert!(terminal_env(&env(&[("LANG", "")])).get("LANG").is_some_and(|v| v == TERMINAL_DEFAULT_LANG));
    }

    #[test]
    fn agent_env_strips_workshop_and_session_vars_and_adds_color() {
        let parent = env(&[
            ("PATH", "/bin"),
            ("NO_COLOR", "1"),
            ("TERM_PROGRAM", "vscode"),
            ("CLAUDECODE", "1"),
            ("COLORTERM", "24bit"),
            ("KEEP", "yes"),
        ]);
        let provider = FakeProvider::default();
        let launch = vec![("EXTRA".to_owned(), "1".to_owned()), ("TERM".to_owned(), "dumb".to_owned())];
        let result = agent_terminal_env(AgentEnv { provider: &provider, parent: &parent, launch: &launch });
        assert_eq!(
            result,
            env(&[
                ("CLAUDE_CODE_AUTO_CONNECT_IDE", "true"),
                ("COLORTERM", "truecolor"),
                ("EXTRA", "1"),
                ("KEEP", "yes"),
                ("LANG", TERMINAL_DEFAULT_LANG),
                ("PATH", "/bin"),
                ("TERM", TERMINAL_TERM_NAME),
            ])
        );
    }

    #[test]
    fn launch_vars_override_inherited_ones() {
        let parent = env(&[("LANG", "C"), ("A", "parent")]);
        let provider = FakeProvider::default();
        let launch = vec![("A".to_owned(), "launch".to_owned())];
        let result = agent_terminal_env(AgentEnv { provider: &provider, parent: &parent, launch: &launch });
        assert_eq!(result.get("A").map(String::as_str), Some("launch"));
        assert_eq!(result.get("LANG").map(String::as_str), Some("C"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_var_names_are_case_insensitive() {
        let parent = env(&[("Path", "C:\\bin"), ("No_Color", "1")]);
        let provider = FakeProvider::default();
        let launch = vec![("PATH".to_owned(), "C:\\other".to_owned())];
        let result = agent_terminal_env(AgentEnv { provider: &provider, parent: &parent, launch: &launch });
        assert_eq!(result.get("Path"), None);
        assert_eq!(env_value(&result, "path"), Some("C:\\other"));
        assert_eq!(env_value(&result, "NO_COLOR"), None);
    }

    #[test]
    fn inherited_env_keeps_everything_for_a_provider_without_markers() {
        let parent = env(&[("A", "1"), ("CLAUDECODE", "1")]);
        let provider = FakeProvider::default();
        assert_eq!(inherited_env(InheritedEnv { provider: &provider, parent: &parent }), parent);
    }
}
