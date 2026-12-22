//! context 量表（每個角色頭上的 context 用量）：`contextUsage.ts`。
//!
//! 數字是「最新一輪」的快照（input＋cache_creation＋cache_read，不含 output，跟 Claude Code 狀態列一致），
//! 不是累加。CLI 自己回報的（用量橋接，[`apply_reported_context`]）優先，連視窗大小一起採用。
//! 照 TS 搬並把 `__tests__/contextUsage*.test.ts` 一起搬。

use std::io::{Read, Seek, SeekFrom};

use serde_json::Value;

use crate::core::agent::AgentState;
use crate::core::constants::{CONTEXT_SEED_TAIL_BYTES, CONTEXT_WINDOW_TIERS, DEFAULT_MAX_CONTEXT_TOKENS};
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::provider::{HookProvider, ReportedContext};
use crate::core::world::World;

const PERCENT: f64 = 100.0;

/// 一筆紀錄代表的 context 大小；0＝沒有消息（沒有 usage、合成的錯誤訊息全是 0、格式不對）。
pub fn extract_context_tokens(record: &Value) -> u64 {
    let Some(usage) = record.get("message").and_then(|m| m.get("usage")).filter(|u| u.is_object()) else { return 0 };
    let sum: f64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .map(|key| usage.get(*key).and_then(Value::as_f64).unwrap_or(0.0))
        .sum();
    if sum.is_finite() && sum > 0.0 {
        sum as u64
    } else {
        0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFit {
    pub observed: u64,
    pub current: u64,
}

/// 沒人說得出視窗大小時，觀察到的用量要放進哪一級（`CONTEXT_WINDOW_TIERS`）。只會變大。
pub fn widen_context_window(fit: WindowFit) -> u64 {
    let window = fit.current.max(DEFAULT_MAX_CONTEXT_TOKENS);
    if let Some(tier) = CONTEXT_WINDOW_TIERS.iter().find(|tier| **tier >= fit.observed) {
        return window.max(*tier);
    }
    let largest = CONTEXT_WINDOW_TIERS[CONTEXT_WINDOW_TIERS.len() - 1];
    window.max(fit.observed.div_ceil(largest) * largest)
}

fn usage_message(agent: &AgentState) -> ServerMessage {
    ServerMessage::AgentContextUsage {
        id: agent.id,
        context_tokens: agent.context_tokens,
        max_context_tokens: agent.max_context_tokens,
    }
}

/// `setContext` 的狀態那一半：設定量表並記下「已回報」，回傳要廣播的值。
fn set_context(agent: &mut AgentState, tokens: u64, max_tokens: u64) -> (u64, u64) {
    agent.context_tokens = tokens;
    agent.max_context_tokens = max_tokens;
    agent.context_reported = true;
    (tokens, max_tokens)
}

struct ApplyTokens<'a> {
    agent: &'a mut AgentState,
    tokens: u64,
    from_main_chain: bool,
    declared_window: Option<u64>,
}

fn apply_context_tokens(apply: ApplyTokens<'_>) -> (u64, u64) {
    let ApplyTokens { agent, tokens, from_main_chain, declared_window } = apply;
    if from_main_chain {
        agent.saw_main_chain_usage = true;
    }
    // 指名的模型勝過累積的估計：切換模型真的會改變視窗，提供者知道，我們只是從看到的用量猜。
    let current = agent.reported_context_window.or(declared_window).unwrap_or(agent.max_context_tokens);
    let window = widen_context_window(WindowFit { observed: tokens, current });
    set_context(agent, tokens, window)
}

/// http 區塊的 `/api/usage/:provider` 收到狀態列回報時呼叫：找到那個 session 的 agent 就套用並廣播
/// （數值沒變時不廣播），回傳是否有 agent 採用。
pub fn apply_reported_context(world: &mut World, report: &ReportedContext) -> bool {
    let (agents, bus) = world.store.parts_mut();
    let Some((_, agent)) = agents.iter_mut().find(|(_, agent)| agent.session_id == report.session_id) else {
        return false;
    };
    let tokens = (report.used_percentage / PERCENT * report.window_tokens as f64).round() as u64;
    agent.reported_context_window = Some(report.window_tokens);
    let unchanged =
        agent.context_reported && agent.context_tokens == tokens && agent.max_context_tokens == report.window_tokens;
    if !unchanged {
        set_context(agent, tokens, report.window_tokens);
        bus.broadcast(usage_message(agent));
    }
    true
}

/// 新 session（/clear 或剛開）：context 歸零（真的 0，前端顯示滿的量表），視窗大小不變。
pub fn clear_context_usage(world: &mut World, agent_id: AgentId) {
    let (agents, bus) = world.store.parts_mut();
    let Some(agent) = agents.get_mut(agent_id) else { return };
    agent.saw_main_chain_usage = false;
    let max = agent.max_context_tokens;
    set_context(agent, 0, max);
    bus.broadcast(usage_message(agent));
}

pub struct UpdateContext<'a> {
    pub agent: &'a mut AgentState,
    pub record: &'a Value,
    pub provider: &'a dyn HookProvider,
}

/// 把一筆剛讀到的紀錄併進量表。sidechain 紀錄屬於誰看位置：這份檔案出現過主線的一輪後，之後的 sidechain
/// 是別人的（不動量表）；隊友自己的對話紀錄從頭到尾都是 sidechain。
/// 回傳要廣播的新值；不動量表時回 None。跟 TS 一樣，值跟上次相同也會回傳（TS 每一輪都廣播）。
pub fn update_context_usage(update: UpdateContext<'_>) -> Option<(u64, u64)> {
    let UpdateContext { agent, record, provider } = update;
    let tokens = extract_context_tokens(record);
    if tokens == 0 {
        return None;
    }
    let is_sidechain = is_sidechain(record);
    if is_sidechain && agent.saw_main_chain_usage {
        return None;
    }
    let declared_window = window_for(record, provider);
    Some(apply_context_tokens(ApplyTokens { agent, tokens, from_main_chain: !is_sidechain, declared_window }))
}

fn is_sidechain(record: &Value) -> bool {
    record.get("isSidechain").and_then(Value::as_bool) == Some(true)
}

fn window_for(record: &Value, provider: &dyn HookProvider) -> Option<u64> {
    provider.context_window_for_model(record.get("message").and_then(|m| m.get("model")).and_then(Value::as_str))
}

/// 讀對話紀錄最後 `CONTEXT_SEED_TAIL_BYTES`；從檔案中間開始時丟掉第一段殘行。讀不到回 None。
fn read_tail(path: &str) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(CONTEXT_SEED_TAIL_BYTES);
    if size == start {
        return None;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity((size - start) as usize);
    file.take(size - start).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if start == 0 {
        return Some(text);
    }
    // 沒有換行時 TS 的 indexOf 回 -1，slice(0) 等於整段保留。
    Some(text.find('\n').map_or(text.clone(), |at| text[at + 1..].to_owned()))
}

/// 尾端裡最新的一輪：主線優先；沒有主線就用最新的 sidechain（隊友的對話紀錄只有 sidechain）。
/// 回傳（tokens、是否主線、提供者給的視窗）。
fn newest_usage(text: &str, provider: &dyn HookProvider) -> Option<(u64, bool, Option<u64>)> {
    let usages: Vec<(u64, bool, Option<u64>)> = text
        .split('\n')
        .rev()
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| {
            let tokens = extract_context_tokens(&record);
            (tokens > 0).then(|| (tokens, !is_sidechain(&record), window_for(&record, provider)))
        })
        .collect();
    usages.iter().find(|(_, main, _)| *main).or_else(|| usages.first()).copied()
}

/// 還原或認領時從對話紀錄尾端（`CONTEXT_SEED_TAIL_BYTES`）讀出目前的 context。會讀檔。
pub fn seed_context_usage(world: &mut World, agent_id: AgentId) {
    let provider = world.provider.clone();
    let (agents, bus) = world.store.parts_mut();
    let Some(agent) = agents.get_mut(agent_id) else { return };
    if agent.context_tokens > 0 || agent.jsonl_file.is_empty() {
        return;
    }
    // 讀不到（不存在、權限）就等下一輪的串流再補。
    let Some(text) = read_tail(&agent.jsonl_file) else { return };
    let Some((tokens, from_main_chain, declared_window)) = newest_usage(&text, provider.as_ref()) else { return };
    apply_context_tokens(ApplyTokens { agent, tokens, from_main_chain, declared_window });
    bus.broadcast(usage_message(agent));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::transcript::test_support::{world_with, Sent, WindowProvider};
    use serde_json::json;

    fn turn(tokens: [u64; 3], extra: Value) -> Value {
        let mut record = json!({
            "type": "assistant",
            "message": { "model": "claude-opus-4-1", "usage": {
                "input_tokens": tokens[0], "cache_creation_input_tokens": tokens[1],
                "cache_read_input_tokens": tokens[2], "output_tokens": 999 } }
        });
        if let (Value::Object(base), Value::Object(extra)) = (&mut record, extra) {
            base.extend(extra);
        }
        record
    }

    #[test]
    fn counts_cached_prompt_tokens_and_not_the_output() {
        assert_eq!(extract_context_tokens(&turn([3, 1_000, 40_000], json!({}))), 41_003);
    }

    #[test]
    fn reports_nothing_for_records_without_usage_or_all_zero_usage() {
        assert_eq!(extract_context_tokens(&json!({"type": "user"})), 0);
        assert_eq!(extract_context_tokens(&json!(null)), 0);
        assert_eq!(extract_context_tokens(&turn([0, 0, 0], json!({}))), 0);
    }

    #[test]
    fn window_widening() {
        let widen = |observed, current| widen_context_window(WindowFit { observed, current });
        assert_eq!(widen(10, 0), DEFAULT_MAX_CONTEXT_TOKENS);
        assert_eq!(widen(250_000, 200_000), 1_000_000);
        assert_eq!(widen(20_000, 1_000_000), 1_000_000);
        assert_eq!(widen(1_500_000, 200_000), 2_000_000);
    }

    #[test]
    fn snapshots_rather_than_accumulates() {
        let provider = WindowProvider::new(None);
        let mut a = agent(1);
        let first = update_context_usage(UpdateContext { agent: &mut a, record: &turn([0, 0, 90_000], json!({})), provider: &provider });
        assert_eq!(first, Some((90_000, DEFAULT_MAX_CONTEXT_TOKENS)));
        let after = update_context_usage(UpdateContext { agent: &mut a, record: &turn([0, 0, 20_000], json!({})), provider: &provider });
        assert_eq!(after, Some((20_000, DEFAULT_MAX_CONTEXT_TOKENS)));
        assert_eq!(update_context_usage(UpdateContext { agent: &mut a, record: &json!({"type": "user"}), provider: &provider }), None);
        assert_eq!(a.context_tokens, 20_000);
    }

    #[test]
    fn ignores_a_leads_sidechain_but_reads_a_teammates() {
        let provider = WindowProvider::new(None);
        let mut lead = agent(1);
        update_context_usage(UpdateContext { agent: &mut lead, record: &turn([0, 0, 50_000], json!({})), provider: &provider });
        let side = turn([0, 0, 7_000], json!({"isSidechain": true}));
        assert_eq!(update_context_usage(UpdateContext { agent: &mut lead, record: &side, provider: &provider }), None);
        let mut teammate = agent(2);
        assert_eq!(
            update_context_usage(UpdateContext { agent: &mut teammate, record: &side, provider: &provider }),
            Some((7_000, DEFAULT_MAX_CONTEXT_TOKENS))
        );
    }

    #[test]
    fn measures_against_the_providers_window_and_follows_it_down() {
        let mut a = agent(1);
        let big = WindowProvider::new(Some(1_000_000));
        assert_eq!(
            update_context_usage(UpdateContext { agent: &mut a, record: &turn([0, 0, 30_000], json!({})), provider: &big }),
            Some((30_000, 1_000_000))
        );
        let small = WindowProvider::new(Some(200_000));
        assert_eq!(
            update_context_usage(UpdateContext { agent: &mut a, record: &turn([0, 0, 30_000], json!({})), provider: &small }),
            Some((30_000, 200_000))
        );
        // 比宣告的視窗還大：寧可放大，不要顯示超過 100%
        assert_eq!(
            update_context_usage(UpdateContext { agent: &mut a, record: &turn([0, 0, 300_000], json!({})), provider: &small }),
            Some((300_000, 1_000_000))
        );
    }

    fn write_transcript(lines: &[Value]) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let path = dir.path().join("s.jsonl");
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, text).expect("寫檔");
        (dir, path.to_string_lossy().into_owned())
    }

    fn seeded(lines: &[Value]) -> (Option<(u64, u64)>, Vec<Value>) {
        let (_dir, path) = write_transcript(lines);
        let mut world = world_with(WindowProvider::new(None));
        let mut a = agent(1);
        a.jsonl_file = path;
        world.store.insert(a);
        let mut sent = Sent::on(&world.store);
        seed_context_usage(&mut world, 1);
        let agent = world.store.get(1).expect("agent");
        let state = agent.context_reported.then_some((agent.context_tokens, agent.max_context_tokens));
        (state, sent.take())
    }

    #[test]
    fn seeds_from_the_newest_main_chain_turn() {
        let (state, sent) = seeded(&[
            turn([0, 0, 10_000], json!({})),
            turn([0, 0, 30_000], json!({})),
            turn([0, 0, 5_000], json!({"isSidechain": true})),
            json!({"type": "user"}),
        ]);
        assert_eq!(state, Some((30_000, DEFAULT_MAX_CONTEXT_TOKENS)));
        assert_eq!(sent.len(), 1);
    }

    #[test]
    fn seeds_from_sidechain_records_for_a_teammate_transcript() {
        let (state, _) = seeded(&[turn([0, 0, 4_000], json!({"isSidechain": true})), turn([0, 0, 6_000], json!({"isSidechain": true}))]);
        assert_eq!(state, Some((6_000, DEFAULT_MAX_CONTEXT_TOKENS)));
    }

    #[test]
    fn stays_quiet_without_turns_or_file() {
        let (state, sent) = seeded(&[json!({"type": "user"})]);
        assert_eq!((state, sent.len()), (None, 0));
        let mut world = world_with(WindowProvider::new(None));
        let mut a = agent(1);
        a.jsonl_file = "/definitely/missing.jsonl".into();
        world.store.insert(a);
        let mut sent = Sent::on(&world.store);
        seed_context_usage(&mut world, 1);
        assert!(sent.take().is_empty());
    }

    #[test]
    fn reads_only_the_tail_skipping_the_record_it_landed_inside() {
        let filler = json!({"type": "assistant", "pad": "x".repeat(CONTEXT_SEED_TAIL_BYTES as usize)});
        let (state, _) = seeded(&[turn([0, 0, 1], json!({})), filler, turn([0, 0, 9], json!({"isSidechain": true}))]);
        assert_eq!(state, Some((9, DEFAULT_MAX_CONTEXT_TOKENS)));
    }

    #[test]
    fn leaves_an_agent_that_already_reported_untouched() {
        let (_dir, path) = write_transcript(&[turn([0, 0, 10_000], json!({}))]);
        let mut world = world_with(WindowProvider::new(None));
        let mut a = agent(1);
        a.jsonl_file = path;
        a.context_tokens = 5;
        world.store.insert(a);
        seed_context_usage(&mut world, 1);
        assert_eq!(world.store.get(1).map(|a| a.context_tokens), Some(5));
    }

    #[test]
    fn reported_context_wins_and_is_sent_only_when_it_changes() {
        let mut world = world_with(WindowProvider::new(None));
        world.store.insert(agent(1));
        let mut sent = Sent::on(&world.store);
        let report = ReportedContext { session_id: "session-1".into(), used_percentage: 12.5, window_tokens: 1_000_000 };
        assert!(apply_reported_context(&mut world, &report));
        let messages = sent.take();
        assert_eq!(messages, vec![json!({"type": "agentContextUsage", "id": 1, "contextTokens": 125_000, "maxContextTokens": 1_000_000})]);
        assert!(apply_reported_context(&mut world, &report));
        assert!(sent.take().is_empty());
        // 之後的對話紀錄估計沿用回報的視窗
        let provider = WindowProvider::new(Some(200_000));
        let a = world.store.get_mut(1).expect("agent");
        assert_eq!(
            update_context_usage(UpdateContext { agent: a, record: &turn([0, 0, 30_000], json!({})), provider: &provider }),
            Some((30_000, 1_000_000))
        );
        assert!(!apply_reported_context(&mut world, &ReportedContext { session_id: "nobody".into(), ..report }));
    }

    #[test]
    fn a_real_zero_is_sent_for_a_fresh_session() {
        let mut world = world_with(WindowProvider::new(None));
        let mut a = agent(1);
        a.context_tokens = 50;
        a.max_context_tokens = 1_000_000;
        a.saw_main_chain_usage = true;
        world.store.insert(a);
        let mut sent = Sent::on(&world.store);
        clear_context_usage(&mut world, 1);
        assert_eq!(
            sent.take(),
            vec![json!({"type": "agentContextUsage", "id": 1, "contextTokens": 0, "maxContextTokens": 1_000_000})]
        );
        let agent = world.store.get(1).expect("agent");
        assert!(agent.context_reported && !agent.saw_main_chain_usage);
    }
}
