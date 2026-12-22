//! 終端機的環境變數：`terminal/terminalEnv.ts`（已完整搬完；`sessionMarkersUnset` 只給 VS Code 用，沒搬）。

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
    fn inherited_env_keeps_everything_for_a_provider_without_markers() {
        let parent = env(&[("A", "1"), ("CLAUDECODE", "1")]);
        let provider = FakeProvider::default();
        assert_eq!(inherited_env(InheritedEnv { provider: &provider, parent: &parent }), parent);
    }
}
