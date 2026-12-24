//! 終端機畫面上的選單（核准權限、AskUserQuestion、核准計畫）：看得出選項才算有選單。
//!
//! Claude 沒有「使用者回答了」的 hook：核准後要等工具跑完才有 PostToolUse，拒絕則完全沒有。所以使用者對正在等核准的
//! agent 按了鍵之後，看畫面上的選單還在不在，不在了就清掉「等核准」（[`clear_answered_permission`]）。只有這時候才看，不輪詢。

use std::sync::Arc;
use std::time::Duration;

use crate::core::context::ServerContext;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::world::World;

use super::TerminalSession;

/// 純框線的行至少這麼長才當成分隔線（短的可能是內容，例如 Markdown 的 `─`）。
const DIVIDER_MIN_CHARS: usize = 8;
/// 選單最下面的操作說明。游標停在沒有編號的項目（Submit、Chat about this）時靠它認。
const FOOTERS: [&str; 3] = ["Esc to cancel", "Enter to confirm", "Enter to select"];
const CURSORS: [char; 3] = ['❯', '›', '>'];

/// 按鍵後多久看一次畫面（Claude 重畫要一點時間）。
const CHECK_INTERVAL_MS: u64 = 300;
/// 最後一次按鍵後看多久；還在就是使用者只是在移動游標。
const CHECK_WINDOW_MS: u64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuOption {
    pub digit: u8,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    /// 選單的內容（問題、要核准的指令、選項），不含框線。
    pub text: String,
    pub options: Vec<MenuOption>,
}

/// 整行都是框線（────、╌╌╌、▔▔▔）。
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.chars().all(|c| ('\u{2500}'..='\u{259f}').contains(&c))
}

/// 對話框最上面的實線；中間的虛線（╌╌╌）只是分段。
fn is_divider(line: &str) -> bool {
    is_rule(line) && !line.contains('╌') && line.trim().chars().count() >= DIVIDER_MIN_CHARS
}

/// 「❯ 1. Yes」「  2. No」→ 選項與游標是不是在它上面。
fn option_of(line: &str) -> Option<(MenuOption, bool)> {
    let line = line.trim();
    let unmarked = line.trim_start_matches(CURSORS);
    let rest = unmarked.trim_start();
    let digit = rest.chars().next()?.to_digit(10).filter(|digit| *digit > 0)?;
    let label = rest[1..].strip_prefix(['.', ')'])?;
    if !label.starts_with(char::is_whitespace) {
        return None;
    }
    Some((MenuOption { digit: digit as u8, label: label.trim().to_owned() }, unmarked.len() != line.len()))
}

/// 畫面最下面的選單。內容（計畫、指令）裡也可能有編號清單，所以從最後一個「1.」開始，依序往下接。
pub fn menu_of(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let first = lines.iter().rposition(|line| option_of(line).is_some_and(|(option, _)| option.digit == 1))?;
    let found = lines.iter().enumerate().skip(first).filter_map(|(at, line)| option_of(line).map(|found| (at, found))).fold(
        Vec::<(usize, (MenuOption, bool))>::new(),
        |mut found, next| {
            if usize::from(next.1 .0.digit) == found.len() + 1 {
                found.push(next);
            }
            found
        },
    );
    let last = found.last().map(|(at, _)| *at)?;
    let after = &lines[last + 1..];
    let has_footer = after.iter().any(|line| FOOTERS.iter().any(|footer| line.contains(footer)));
    // 使用者自己打的「1. … 2. …」在對話裡也是 ❯ 開頭，但它下面還有輸入列（❯）；選單開著時沒有輸入列
    let has_input_box = after.iter().any(|line| line.trim_start().starts_with('❯'));
    let has_cursor = found.iter().any(|(_, (_, is_selected))| *is_selected);
    if !has_footer && (!has_cursor || has_input_box) {
        return None;
    }
    let start = lines[..first].iter().rposition(|line| is_divider(line)).map_or(0, |at| at + 1);
    let text = lines[start..].iter().filter(|line| !is_rule(line)).copied().collect::<Vec<_>>().join("\n");
    Some(Menu { text, options: found.into_iter().map(|(_, (option, _))| option).collect() })
}

fn is_permission_pending(world: &World, agent_id: AgentId) -> bool {
    world.store.get(agent_id).is_some_and(|agent| agent.permission_sent)
}

fn clear_permission(world: &mut World, agent_id: AgentId) {
    let Some(agent) = world.store.get_mut(agent_id).filter(|agent| agent.permission_sent) else { return };
    agent.permission_sent = false;
    world.store.broadcast(ServerMessage::AgentToolPermissionClear { id: agent_id });
}

/// 使用者按鍵之後呼叫。沒有在等核准就立刻結束；同一個終端機同時只有一個在看（之後的按鍵會延長它）。
pub async fn clear_answered_permission(context: Arc<ServerContext>, session: Arc<TerminalSession>) {
    let Some(_watch) = session.begin_menu_watch() else { return };
    let agent_id = session.agent_id();
    loop {
        if !matches!(context.runtime.call(move |world| is_permission_pending(world, agent_id)).await, Ok(true)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(CHECK_INTERVAL_MS)).await;
        if menu_of(&session.screen_text()).is_none() {
            // World 停了＝正在關閉，沒有人要看狀態了
            let _ = context.runtime.exec(move |world| clear_permission(world, agent_id));
            return;
        }
        if session.idle_ms() > CHECK_WINDOW_MS {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::{test_support::agent, AgentState};
    use crate::core::store::test_support::{received, subscribe};
    use crate::core::store::Access;
    use crate::core::world::test_support::test_world;
    use serde_json::json;

    // 不用行尾反斜線接行：它會吃掉下一行開頭的空白
    const PERMISSION: &str = concat!(
        "● 我來刪掉它\n",
        "────────────────\n",
        " Bash command\n",
        "╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n",
        "   rm -rf dist\n",
        "╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n",
        " Do you want to proceed?\n",
        " ❯ 1. Yes\n",
        "   2. No\n",
        "\n",
        " Esc to cancel · Tab to amend",
    );

    fn labels(screen: &str) -> Vec<String> {
        menu_of(screen).map(|menu| menu.options.into_iter().map(|o| format!("{}:{}", o.digit, o.label)).collect()).unwrap_or_default()
    }

    #[test]
    fn permission_menu_keeps_the_command_and_options_without_rules() {
        let menu = menu_of(PERMISSION).expect("有選單");
        assert_eq!(menu.text, " Bash command\n   rm -rf dist\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to amend");
        assert_eq!(labels(PERMISSION), ["1:Yes", "2:No"]);
    }

    #[test]
    fn a_divider_between_options_does_not_cut_the_question_off() {
        let screen = "舊對話\n──────────\n ☐ 顏色\n\n要哪個？\n\n❯ 1. 紅\n     亮的\n  2. 藍\n  3. Type something.\n──────────\n  4. Chat about this\n\nEnter to select · Esc to cancel";
        assert_eq!(labels(screen), ["1:紅", "2:藍", "3:Type something.", "4:Chat about this"]);
        assert!(menu_of(screen).expect("有選單").text.starts_with(" ☐ 顏色"));
    }

    #[test]
    fn numbered_lists_in_the_content_are_not_options() {
        let screen = "計畫：\n1. 改 A\n2. 改 B\n3. 測試\n\n❯ 1. Yes\n  2. No";
        assert_eq!(labels(screen), ["1:Yes", "2:No"]);
    }

    #[test]
    fn cursor_on_an_unnumbered_item_is_still_a_menu() {
        let screen = "  1. [x] A\n  2. [ ] B\n❯ Submit\n\nEnter to select · Esc to cancel";
        assert_eq!(labels(screen), ["1:[x] A", "2:[ ] B"]);
    }

    #[test]
    fn an_answered_or_plain_screen_has_no_menu() {
        assert_eq!(menu_of("● Bash(rm -rf dist)\n  ⎿  Running…\n\n──────────\n❯ \n──────────\n  ? for shortcuts"), None);
        assert_eq!(menu_of("● 步驟：\n1. 先建置\n2. 再測試\n──────────\n❯ \n──────────"), None);
        assert_eq!(menu_of("❯ 1. 先建置\n  2. 再測試\n\n● 好\n──────────\n❯ \n──────────"), None);
        assert_eq!(menu_of(""), None);
    }

    #[test]
    fn clearing_tells_the_office_once() {
        let mut world = test_world();
        world.store.insert(AgentState { permission_sent: true, ..agent(1) });
        let mut rx = subscribe(&world.store, Access::Privileged);
        assert!(is_permission_pending(&world, 1));
        clear_permission(&mut world, 1);
        clear_permission(&mut world, 1);
        assert!(!is_permission_pending(&world, 1));
        assert_eq!(received(&mut rx), vec![json!({ "type": "agentToolPermissionClear", "id": 1 })]);
    }
}
