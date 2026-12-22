//! 用量條的資料：`usageLimits.ts`。最後一次的用量存在 `~/.pixel-agents/usage-limits.json`（重開後還看得到）。
//! `PRIVILEGED_BROADCAST_TYPES`（只給有權限的連線的訊息）已經在 `core::store` 處理，不在這裡。
//!
//! 檔案格式：`{ "<providerId>": { "fiveHour"?: { "usedPercentage", "resetsAt" }, "sevenDay"?: {…}, "updatedAt": <ms> } }`。
//! 跟 TS 的小差別：TS 重寫時只留解析得出來的項目；這裡別的提供者的項目原樣保留（不認得的欄位也留著）。

use std::sync::Arc;

use serde_json::{Map, Value};

use crate::core::constants::USAGE_UNCHANGED_REFRESH_MS;
use crate::core::messages::{ServerMessage, UsageWindow};
use crate::core::paths::AppPaths;
use crate::core::provider::{HookProvider, ReportedUsage};
use crate::core::world::World;

use super::json_file::{js_number, read_json_file, write_json_atomic};

#[derive(Clone, Copy)]
pub struct UsageReport<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    /// `POST /api/usage/:providerId` 的 body。
    pub raw: &'a serde_json::Value,
    /// 現在時間（毫秒），由呼叫端傳入。
    pub now: u64,
}

/// 一個提供者存著的用量（已驗證）。
#[derive(Debug, Clone, PartialEq)]
struct StoredUsage {
    five_hour: Option<UsageWindow>,
    seven_day: Option<UsageWindow>,
    updated_at: f64,
}

fn window_of(value: Option<&Value>) -> Option<UsageWindow> {
    let window = value?.as_object()?;
    let used = window.get("usedPercentage")?.as_f64().filter(|n| n.is_finite())?;
    let resets = window.get("resetsAt")?.as_f64().filter(|n| n.is_finite())?;
    // resetsAt 是 epoch 秒；負的或小數（手改的檔）照 JS 的數字意義截成整數，負的當 0。
    Some(UsageWindow { used_percentage: used, resets_at: resets.max(0.0) as u64 })
}

/// `parseStored` 的單一項目：沒有合法的 `updatedAt` 就整筆不算。
fn stored_usage(entry: &Value) -> Option<StoredUsage> {
    let entry = entry.as_object()?;
    let updated_at = entry.get("updatedAt")?.as_f64().filter(|n| n.is_finite())?;
    Some(StoredUsage { five_hour: window_of(entry.get("fiveHour")), seven_day: window_of(entry.get("sevenDay")), updated_at })
}

fn window_value(window: &UsageWindow) -> Value {
    let mut out = Map::new();
    out.insert("usedPercentage".into(), js_number(window.used_percentage));
    out.insert("resetsAt".into(), Value::from(window.resets_at));
    Value::Object(out)
}

fn stored_value(usage: &StoredUsage) -> Value {
    let mut out = Map::new();
    if let Some(window) = &usage.five_hour {
        out.insert("fiveHour".into(), window_value(window));
    }
    if let Some(window) = &usage.seven_day {
        out.insert("sevenDay".into(), window_value(window));
    }
    out.insert("updatedAt".into(), js_number(usage.updated_at));
    Value::Object(out)
}

/// 讀不到或壞掉：當作還不知道任何用量（TS 一樣不記 log）。
fn cached(world: &mut World) -> &mut Map<String, Value> {
    let paths = Arc::clone(&world.paths);
    world.persistence.usage.get_or_insert_with(|| match read_json_file(&paths.usage_limits_file()) {
        Ok(Some(Value::Object(map))) => map,
        _ => Map::new(),
    })
}

/// 這次回報之後的用量：缺的視窗沿用上次的（Claude Code 在視窗重置後就不報那個視窗）。純函式。
fn merged(request: (Option<&StoredUsage>, ReportedUsage, u64)) -> StoredUsage {
    let (previous, reported, now) = request;
    StoredUsage {
        five_hour: reported.five_hour.or_else(|| previous.and_then(|p| p.five_hour.clone())),
        seven_day: reported.seven_day.or_else(|| previous.and_then(|p| p.seven_day.clone())),
        updated_at: now as f64,
    }
}

/// 要不要告訴畫面：數字變了，或上次的消息舊到「N 分鐘前更新」會誤導。純函式。
fn should_report(previous: Option<&StoredUsage>, next: &StoredUsage) -> bool {
    let Some(previous) = previous else { return true };
    let moved = previous.five_hour != next.five_hour || previous.seven_day != next.seven_day;
    moved || next.updated_at - previous.updated_at >= USAGE_UNCHANGED_REFRESH_MS as f64
}

/// 已經驗證過的一次回報（`record_usage_report` 去掉提供者之後的部分，測試直接用）。
#[derive(Debug, Clone)]
pub struct RecordUsage<'a> {
    pub provider_id: &'a str,
    pub usage: ReportedUsage,
    pub now: u64,
}

/// 記錄一次回報；回傳是否要廣播。
pub fn record_usage(world: &mut World, report: RecordUsage<'_>) -> bool {
    let all = cached(world);
    let previous = all.get(report.provider_id).and_then(stored_usage);
    let next = merged((previous.as_ref(), report.usage, report.now));
    if !should_report(previous.as_ref(), &next) {
        return false;
    }
    all.insert(report.provider_id.to_owned(), stored_value(&next));
    let snapshot = Value::Object(all.clone());
    if let Err(error) = write_json_atomic(&world.paths.usage_limits_file(), &snapshot) {
        // 畫面照樣更新，只有重開才會遺失。
        eprintln!("[Pixel Agents] 存用量失敗：{error}");
    }
    true
}

/// 記錄一次回報；回傳要廣播的 `usageLimits`（數字沒變且距上次不到 `USAGE_UNCHANGED_REFRESH_MS` 就是 None）。
/// 寫檔失敗只記 log（畫面照樣更新，只有重開才會遺失）。在 World 執行緒上呼叫（快取在 PersistenceState）。
///
/// `report.paths` 沒用到：檔案位置以 `world.paths` 為準（兩者在正式環境是同一個）。
pub fn record_usage_report(world: &mut World, report: UsageReport<'_>) -> Option<ServerMessage> {
    let usage = report.provider.usage_report_parser()?.normalize_report(report.raw)?;
    let provider_id = report.provider.id();
    record_usage(world, RecordUsage { provider_id, usage, now: report.now }).then(|| usage_limits_message(world, provider_id))
}

pub fn usage_limits_message(world: &mut World, provider_id: &str) -> ServerMessage {
    let entry = cached(world).get(provider_id).and_then(stored_usage);
    ServerMessage::UsageLimits {
        provider_id: provider_id.to_owned(),
        five_hour: entry.as_ref().and_then(|e| e.five_hour.clone()),
        seven_day: entry.as_ref().and_then(|e| e.seven_day.clone()),
        updated_at: entry.map(|e| e.updated_at.max(0.0) as u64),
    }
}

#[derive(Clone, Copy)]
pub struct BridgeStatus<'a> {
    pub provider: &'a dyn HookProvider,
    pub installed: bool,
    pub error: Option<&'a str>,
}

pub fn usage_bridge_status_message(status: BridgeStatus<'_>) -> ServerMessage {
    ServerMessage::UsageBridgeStatus {
        provider_id: status.provider.id().to_owned(),
        provider_name: status.provider.display_name().to_owned(),
        installed: status.installed,
        disclosure: status.provider.usage_report_parser().map(|p| p.disclosure().to_owned()).unwrap_or_default(),
        error: status.error.filter(|e| !e.is_empty()).map(str::to_owned),
    }
}

/// 有權限的連線連上時要送的：每個有用量橋接的提供者，先送安裝狀態再送最後一次用量。
/// `installed` 由呼叫端先用 hooks 區塊的 `install::is_usage_bridge_installed` 讀好（那是 async 檔案讀取）。
#[derive(Clone, Copy)]
pub struct UsageSnapshot<'a> {
    pub provider: &'a dyn HookProvider,
    pub bridge_installed: bool,
}

pub fn usage_snapshot_messages(world: &mut World, snapshot: UsageSnapshot<'_>) -> Vec<ServerMessage> {
    if snapshot.provider.usage_report_parser().is_none() {
        return Vec::new();
    }
    vec![
        usage_bridge_status_message(BridgeStatus { provider: snapshot.provider, installed: snapshot.bridge_installed, error: None }),
        usage_limits_message(world, snapshot.provider.id()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::world::WorldDeps;
    use serde_json::json;

    fn world_in(home: &std::path::Path) -> World {
        World::for_test(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::new(AppPaths::new(home.to_path_buf())),
            adapter: None,
        })
    }

    fn window(used: f64, resets_at: u64) -> UsageWindow {
        UsageWindow { used_percentage: used, resets_at }
    }

    fn report(five_hour: Option<f64>, seven_day: Option<f64>) -> ReportedUsage {
        ReportedUsage {
            five_hour: five_hour.map(|used| window(used, 1_900_000_000)),
            seven_day: seven_day.map(|used| window(used, 1_900_500_000)),
        }
    }

    fn record(world: &mut World, request: (ReportedUsage, u64)) -> bool {
        let (usage, now) = request;
        record_usage(world, RecordUsage { provider_id: "claude", usage, now })
    }

    #[test]
    fn a_report_is_stored_in_the_node_format_and_survives_a_restart() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        assert!(record(&mut world, (report(Some(42.0), Some(18.5)), 1000)));
        let text = std::fs::read_to_string(world.paths.usage_limits_file()).expect("讀得到");
        assert_eq!(
            text,
            "{\n  \"claude\": {\n    \"fiveHour\": {\n      \"usedPercentage\": 42,\n      \"resetsAt\": 1900000000\n    },\n    \"sevenDay\": {\n      \"usedPercentage\": 18.5,\n      \"resetsAt\": 1900500000\n    },\n    \"updatedAt\": 1000\n  }\n}"
        );
        let mut restarted = world_in(home.path());
        assert_eq!(
            usage_limits_message(&mut restarted, "claude"),
            ServerMessage::UsageLimits {
                provider_id: "claude".into(),
                five_hour: Some(window(42.0, 1_900_000_000)),
                seven_day: Some(window(18.5, 1_900_500_000)),
                updated_at: Some(1000),
            }
        );
    }

    #[test]
    fn an_identical_report_is_dropped_until_the_last_word_is_old() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        record(&mut world, (report(Some(42.0), Some(18.0)), 1000));
        assert!(!record(&mut world, (report(Some(42.0), Some(18.0)), 2000)));
        assert!(matches!(usage_limits_message(&mut world, "claude"), ServerMessage::UsageLimits { updated_at: Some(1000), .. }));
        assert!(record(&mut world, (report(Some(42.0), Some(18.0)), 1000 + USAGE_UNCHANGED_REFRESH_MS)));
    }

    #[test]
    fn moved_numbers_pass_at_once_and_a_missing_window_keeps_its_value() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        record(&mut world, (report(Some(42.0), Some(18.0)), 1000));
        assert!(record(&mut world, (report(Some(43.0), Some(18.0)), 1001)));
        assert!(record(&mut world, (report(None, Some(20.0)), 2000)));
        let ServerMessage::UsageLimits { five_hour, seven_day, .. } = usage_limits_message(&mut world, "claude") else {
            panic!("訊息種類")
        };
        assert_eq!((five_hour.map(|w| w.used_percentage), seven_day.map(|w| w.used_percentage)), (Some(43.0), Some(20.0)));
    }

    #[test]
    fn a_corrupt_file_is_nothing_known_and_other_entries_are_kept() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        std::fs::create_dir_all(world.paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(world.paths.usage_limits_file(), "{ nope").expect("寫得進去");
        let empty = ServerMessage::UsageLimits { provider_id: "claude".into(), five_hour: None, seven_day: None, updated_at: None };
        assert_eq!(usage_limits_message(&mut world, "claude"), empty);

        let mut other = world_in(home.path());
        std::fs::write(other.paths.usage_limits_file(), r#"{"codex":{"updatedAt":5,"extra":true},"claude":{"updatedAt":"x"}}"#)
            .expect("寫得進去");
        assert_eq!(usage_limits_message(&mut other, "claude"), empty);
        record(&mut other, (report(Some(1.0), None), 10));
        let saved = read_json_file(&other.paths.usage_limits_file()).expect("讀得到").expect("有檔");
        assert_eq!(saved["codex"], json!({ "updatedAt": 5, "extra": true }));
    }

    #[test]
    fn the_snapshot_is_empty_for_a_provider_without_a_bridge() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        let provider = FakeProvider::default();
        assert!(usage_snapshot_messages(&mut world, UsageSnapshot { provider: &provider, bridge_installed: true }).is_empty());
        assert_eq!(
            usage_bridge_status_message(BridgeStatus { provider: &provider, installed: false, error: Some("boom") }),
            ServerMessage::UsageBridgeStatus {
                provider_id: "fake".into(),
                provider_name: "Fake".into(),
                installed: false,
                disclosure: String::new(),
                error: Some("boom".into()),
            }
        );
    }
}
