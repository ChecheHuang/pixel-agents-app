//! `core::adapter::StateAdapter` 的檔案實作：`fileStateAdapter.ts`。
//! agent 清單、座位、卡片順序寫 `~/.pixel-agents/standalone-state.json`（`AppPaths::state_file`），
//! 使用者設定寫 config.json 的 `standalone` 命名空間（key 與預設值照 `configPersistence.ts` 的 ADAPTER_SETTING_KEYS）。
//! 只在 World 執行緒上呼叫（store.persist 每次 agent 變動都會寫）；寫入失敗要記 log，不能讓 agent 狀態更新失敗。
//!
//! state 檔的形狀：`{ agents: [...], seats: { "<agentId>": { palette?, repeat?, seatId? } }, cardOrder: [...] }`。
//! 每次存其中一項都是「讀整份 → 換掉那一項 → 寫回」（TS 的 patchState），另外兩項原樣留著；不認得的頂層欄位也留著。

use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::adapter::{AdapterSetting, StateAdapter};
use crate::core::messages::AgentId;
use crate::core::paths::AppPaths;
use crate::core::schemas::{PersistedAgent, PersistedSeat};

use super::card_order::parse_card_order;
use super::config::{normalized_setting, parse_area_mappings, read_config, write_config, NAMESPACE_STANDALONE};
use super::json_file::{read_json_file, write_json_atomic};

const KEY_AGENTS: &str = "agents";
const KEY_SEATS: &str = "seats";
const KEY_CARD_ORDER: &str = "cardOrder";

pub struct FileStateAdapter {
    paths: Arc<AppPaths>,
}

impl FileStateAdapter {
    pub fn new(paths: Arc<AppPaths>) -> Self {
        Self { paths }
    }

    /// 讀整份 state 檔（物件）；不存在或壞掉是空物件（壞掉要記 log，跟 TS 一樣）。
    fn read_state(&self) -> Map<String, Value> {
        match read_json_file(&self.paths.state_file()) {
            Ok(Some(Value::Object(map))) => map,
            Ok(Some(_)) | Ok(None) => Map::new(),
            Err(error) => {
                eprintln!("[Pixel Agents] 讀 agent 狀態檔失敗：{error}");
                Map::new()
            }
        }
    }

    /// 換掉其中一項再寫回；三項一定都在（照 TS 的形狀），不認得的頂層欄位接在後面。
    fn patch_state(&self, key: &str, value: Value) {
        let mut current = self.read_state();
        current.insert(key.to_owned(), value);
        let state = state_value(&current);
        if let Err(error) = write_json_atomic(&self.paths.state_file(), &state) {
            eprintln!("[Pixel Agents] 寫 agent 狀態檔失敗：{error}");
        }
    }
}

/// 寫出的形狀（純函式）：agents、seats、cardOrder 一定有（缺的補空值、cardOrder 正規化），其餘原樣保留。
fn state_value(raw: &Map<String, Value>) -> Value {
    let agents = raw.get(KEY_AGENTS).filter(|v| v.is_array()).cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let seats = raw.get(KEY_SEATS).filter(|v| v.is_object()).cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let order = parse_card_order(raw.get(KEY_CARD_ORDER).unwrap_or(&Value::Null)).unwrap_or_default();
    let known = [(KEY_AGENTS, agents), (KEY_SEATS, seats), (KEY_CARD_ORDER, Value::from(order))];
    let unknown = raw.iter().filter(|(key, _)| ![KEY_AGENTS, KEY_SEATS, KEY_CARD_ORDER].contains(&key.as_str()));
    Value::Object(
        known.into_iter().map(|(k, v)| (k.to_owned(), v)).chain(unknown.map(|(k, v)| (k.clone(), v.clone()))).collect(),
    )
}

impl StateAdapter for FileStateAdapter {
    fn load_agents(&self) -> Vec<PersistedAgent> {
        let state = self.read_state();
        let Some(list) = state.get(KEY_AGENTS).and_then(Value::as_array) else { return Vec::new() };
        // TS 原樣相信檔案內容；這裡逐筆解析，壞掉的那筆記 log 跳過，其他照樣還原。
        list.iter()
            .filter_map(|entry| match serde_json::from_value::<PersistedAgent>(entry.clone()) {
                Ok(agent) => Some(agent),
                Err(error) => {
                    eprintln!("[Pixel Agents] 略過壞掉的 agent 紀錄：{error}");
                    None
                }
            })
            .collect()
    }

    fn save_agents(&self, agents: &[PersistedAgent]) {
        match serde_json::to_value(agents) {
            Ok(value) => self.patch_state(KEY_AGENTS, value),
            Err(error) => eprintln!("[Pixel Agents] agent 紀錄無法序列化：{error}"),
        }
    }

    fn load_seats(&self) -> IndexMap<String, PersistedSeat> {
        let state = self.read_state();
        let Some(seats) = state.get(KEY_SEATS).and_then(Value::as_object) else { return IndexMap::new() };
        seats
            .iter()
            .filter_map(|(id, seat)| serde_json::from_value::<PersistedSeat>(seat.clone()).ok().map(|seat| (id.clone(), seat)))
            .collect()
    }

    fn save_seats(&self, seats: &IndexMap<String, PersistedSeat>) {
        match serde_json::to_value(seats) {
            Ok(value) => self.patch_state(KEY_SEATS, value),
            Err(error) => eprintln!("[Pixel Agents] 座位無法序列化：{error}"),
        }
    }

    fn load_card_order(&self) -> Vec<AgentId> {
        parse_card_order(self.read_state().get(KEY_CARD_ORDER).unwrap_or(&Value::Null)).unwrap_or_default()
    }

    fn save_card_order(&self, order: &[AgentId]) {
        self.patch_state(KEY_CARD_ORDER, Value::from(order.to_vec()));
    }

    /// 一定有值（設定檔沒寫時是預設值，跟 TS 的 readConfig 正規化後一樣）。
    fn get_setting(&self, key: AdapterSetting) -> Option<Value> {
        let config = read_config(&self.paths);
        let namespace = config.raw.get(NAMESPACE_STANDALONE).and_then(Value::as_object);
        Some(normalized_setting(key, namespace.and_then(|ns| ns.get(key.key()))))
    }

    fn set_setting(&self, key: AdapterSetting, value: Value) {
        let mut config = read_config(&self.paths);
        if key == AdapterSetting::AreaMappings {
            config.area_mappings = parse_area_mappings(&value);
        }
        let namespace = config.raw.entry(NAMESPACE_STANDALONE).or_insert_with(|| Value::Object(Map::new()));
        if !namespace.is_object() {
            *namespace = Value::Object(Map::new());
        }
        if let Some(ns) = namespace.as_object_mut() {
            ns.insert(key.key().to_owned(), value);
        }
        if let Err(error) = write_config(&self.paths, &config) {
            eprintln!("[Pixel Agents] 寫 config.json 失敗：{error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::test_support::{raw_config, temp_paths, write_raw_config};
    use super::*;
    use crate::core::adapter::SettingsRead;
    use serde_json::json;

    fn adapter() -> (tempfile::TempDir, Arc<AppPaths>, FileStateAdapter) {
        let (home, paths) = temp_paths();
        let paths = Arc::new(paths);
        let adapter = FileStateAdapter::new(Arc::clone(&paths));
        (home, paths, adapter)
    }

    fn agent(id: AgentId) -> PersistedAgent {
        PersistedAgent {
            id,
            session_id: Some(format!("s{id}")),
            jsonl_file: format!("/p/s{id}.jsonl"),
            project_dir: "/p".into(),
            ..PersistedAgent::default()
        }
    }

    #[test]
    fn settings_default_when_the_config_is_missing() {
        let (_home, paths, adapter) = adapter();
        assert!(adapter.setting_bool(AdapterSetting::SoundEnabled, false));
        assert!(adapter.setting_bool(AdapterSetting::WatchAllSessions, false));
        assert!(!adapter.setting_bool(AdapterSetting::BypassPermissions, true));
        assert_eq!(adapter.setting_string(AdapterSetting::LastSeenVersion, "x"), "");
        assert_eq!(adapter.get_setting(AdapterSetting::AreaMappings), Some(json!({})));
        assert!(!paths.config_file().exists());
    }

    #[test]
    fn settings_round_trip_under_the_standalone_namespace() {
        let (_home, paths, adapter) = adapter();
        adapter.set_setting(AdapterSetting::SoundEnabled, json!(false));
        adapter.set_setting(AdapterSetting::LastSeenVersion, json!("1.3"));
        adapter.set_setting(AdapterSetting::BypassPermissions, json!(true));
        adapter.set_setting(AdapterSetting::AreaMappings, json!({ "P": ["a"] }));
        assert!(!adapter.setting_bool(AdapterSetting::SoundEnabled, true));
        assert_eq!(adapter.setting_string(AdapterSetting::LastSeenVersion, ""), "1.3");
        assert!(adapter.setting_bool(AdapterSetting::BypassPermissions, false));
        let raw = raw_config(&paths);
        assert_eq!(raw["standalone"]["soundEnabled"], false);
        assert_eq!(raw["standalone"]["areaMappings"], json!({ "P": ["a"] }));
        assert_eq!(raw["vscode"]["soundEnabled"], true);
        assert!(raw["standalone"].get("pixel-agents.soundEnabled").is_none());
    }

    #[test]
    fn the_vscode_namespace_is_untouched_by_standalone_writes() {
        let (_home, paths, adapter) = adapter();
        write_raw_config(&paths, &json!({ "vscode": { "watchAllSessions": true } }));
        adapter.set_setting(AdapterSetting::WatchAllSessions, json!(false));
        let raw = raw_config(&paths);
        assert_eq!(raw["vscode"]["watchAllSessions"], true);
        assert_eq!(raw["standalone"]["watchAllSessions"], false);
    }

    #[test]
    fn state_is_empty_without_a_file() {
        let (_home, _paths, adapter) = adapter();
        assert!(adapter.load_agents().is_empty());
        assert!(adapter.load_seats().is_empty());
        assert!(adapter.load_card_order().is_empty());
    }

    #[test]
    fn agents_round_trip_to_the_standalone_state_file() {
        let (_home, paths, adapter) = adapter();
        let agents = vec![agent(1), agent(2)];
        adapter.save_agents(&agents);
        assert_eq!(adapter.load_agents(), agents);
        assert!(paths.state_file().ends_with(".pixel-agents/standalone-state.json"));
        assert!(paths.state_file().exists());
    }

    #[test]
    fn saving_one_part_keeps_the_others_and_unknown_keys() {
        let (_home, paths, adapter) = adapter();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(paths.state_file(), r#"{"extra":{"k":1},"cardOrder":[3,3,-1,"x",2]}"#).expect("寫得進去");
        adapter.save_seats(&IndexMap::from([("1".to_owned(), PersistedSeat { palette: Some(3), ..PersistedSeat::default() })]));
        adapter.save_agents(&[agent(1)]);
        assert_eq!(adapter.load_seats().get("1").and_then(|s| s.palette), Some(3));
        assert_eq!(adapter.load_agents().len(), 1);
        assert_eq!(adapter.load_card_order(), vec![3, 2]);
        let raw = read_json_file(&paths.state_file()).expect("讀得到").expect("存在");
        let keys: Vec<&str> = raw.as_object().expect("物件").keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["agents", "seats", "cardOrder", "extra"]);
    }

    #[test]
    fn a_broken_agent_entry_is_skipped_not_fatal() {
        let (_home, paths, adapter) = adapter();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(
            paths.state_file(),
            r#"{"agents":[{"id":1,"jsonlFile":"/a.jsonl","projectDir":"/"},{"id":"bad"}],"seats":[],"cardOrder":{}}"#,
        )
        .expect("寫得進去");
        assert_eq!(adapter.load_agents().iter().map(|a| a.id).collect::<Vec<_>>(), vec![1]);
        assert!(adapter.load_seats().is_empty());
        assert!(adapter.load_card_order().is_empty());
    }

    #[test]
    fn seats_are_written_with_js_key_order() {
        let (_home, paths, adapter) = adapter();
        let seats = IndexMap::from([
            ("10".to_owned(), PersistedSeat { seat_id: Some("b".into()), ..PersistedSeat::default() }),
            ("2".to_owned(), PersistedSeat { seat_id: Some("a".into()), ..PersistedSeat::default() }),
        ]);
        adapter.save_seats(&seats);
        let text = std::fs::read_to_string(paths.state_file()).expect("讀得到");
        assert!(text.find("\"2\"") < text.find("\"10\""), "{text}");
    }

    /// 對照 Node 版寫的檔（`scripts/server-conformance/golden/ws-messages.json` 的 `filesAfterSteps`）：
    /// 同樣的設定與資料夾，寫出來的 config.json 要一字不差（含 key 順序）。
    #[test]
    fn config_written_from_scratch_matches_the_node_golden() {
        let golden_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/server-conformance/golden/ws-messages.json");
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(golden_file).expect("讀得到 golden")).expect("golden 是 JSON");
        let expected_text = serde_json::to_string(&with_current_defaults(&golden["result"]["filesAfterSteps"]["config.json"], &["vscode"]))
            .expect("轉得成文字");

        let (home, paths) = temp_paths();
        let paths = Arc::new(paths);
        let adapter = FileStateAdapter::new(Arc::clone(&paths));
        adapter.set_setting(AdapterSetting::SoundEnabled, json!(false));
        adapter.set_setting(AdapterSetting::LastSeenVersion, json!("1.2.3"));
        adapter.set_setting(AdapterSetting::AlwaysShowLabels, json!(true));
        adapter.set_setting(AdapterSetting::GhostHeadlessAgents, json!(true));
        adapter.set_setting(AdapterSetting::HooksInfoShown, json!(true));
        adapter.set_setting(AdapterSetting::ShowAreas, json!(true));
        adapter.set_setting(AdapterSetting::AreaMappings, json!({ "Project X": ["area-1"] }));
        adapter.set_setting(AdapterSetting::BypassPermissions, json!(true));
        // golden 是 Node 時代的：這兩個當時預設關，現在預設開，明確關掉才對得上
        adapter.set_setting(AdapterSetting::WatchAllSessions, json!(false));
        adapter.set_setting(AdapterSetting::ShowHostDirectories, json!(false));
        let project = home.path().join("work").join("proj");
        std::fs::create_dir_all(&project).expect("建得了資料夾");
        let message = json!({ "name": "Project X", "path": project.to_string_lossy(), "characters": [2, 0] });
        let message = message.as_object().cloned().expect("物件");
        super::super::directories::handle_directory_message(super::super::directories::DirectoryMessage {
            paths: &paths,
            edit: super::super::directories::DirectoryEdit::Save(&message),
            host_directories: &[],
        });

        let home_text = serde_json::to_string(&home.path().to_string_lossy()).expect("轉得成文字");
        let actual_text = serde_json::to_string(&raw_config(&paths)).expect("轉得成文字").replace(home_text.trim_matches('"'), "<HOME>");
        let expected_text = if cfg!(windows) { expected_text } else { expected_text.replace("\\\\", "/") };
        assert_eq!(actual_text, expected_text);
    }

    /// golden 是 Node 時代錄的，當時顯示類的設定預設關；沒設定過的命名空間換成現在的預設值再比。
    fn with_current_defaults(golden: &Value, namespaces: &[&str]) -> Value {
        const NOW_ON: [AdapterSetting; 4] =
            [AdapterSetting::AlwaysShowLabels, AdapterSetting::WatchAllSessions, AdapterSetting::ShowAreas, AdapterSetting::ShowHostDirectories];
        namespaces.iter().fold(golden.clone(), |mut value, namespace| {
            NOW_ON.iter().for_each(|setting| value[*namespace][setting.key()] = json!(true));
            value
        })
    }

    /// `hooks-installer.json` 的第一步：空設定、同意並開啟 hook 之後的 config.json。
    #[test]
    fn consent_on_an_empty_config_matches_the_node_golden() {
        let golden_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/server-conformance/golden/hooks-installer.json");
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(golden_file).expect("讀得到 golden")).expect("golden 是 JSON");
        let expected = &with_current_defaults(
            &golden["result"]["withUserSettings"]["flow"][0]["files"]["pixelAgents"]["config.json"],
            &["vscode", "standalone"],
        );
        let (_home, paths) = temp_paths();
        let key = super::super::config::ProviderKey { paths: &paths, provider_id: "claude" };
        super::super::config::grant_hooks_consent(key).expect("寫得進去");
        super::super::config::enable_hooks_preference(key).expect("寫得進去");
        assert_eq!(serde_json::to_string(&raw_config(&paths)).expect("轉得成文字"), serde_json::to_string(expected).expect("轉得成文字"));
    }
}
