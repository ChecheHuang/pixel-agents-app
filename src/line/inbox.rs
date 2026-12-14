//! LINE 收件匣：開了「先收件匣」時，LINE 傳來的文字先存在這裡，等使用者在小黑工作室選好要派給誰才送出去。
//!
//! 純計算的部分（加、移除、上限）跟讀寫檔分開，前者可以單元測試。存檔是為了小黑工作室重開後訊息還在。

use serde_json::{json, Value};
use std::path::PathBuf;

const INBOX_FILE: &str = "line-inbox.json";
/// 最多留幾則；滿了丟最舊的，免得沒人處理時檔案一直長大
pub const MAX_ITEMS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub text: String,
    pub received_at_ms: u64,
}

pub struct NewItem<'a> {
    pub text: &'a str,
    pub received_at_ms: u64,
}

/// 加一則到最後面；編號用現有最大的加一（移除後不會跟舊的撞號），超過上限丟最舊的
pub fn add(items: &[Item], NewItem { text, received_at_ms }: NewItem) -> Vec<Item> {
    let id = items.iter().map(|item| item.id).max().map_or(1, |max| max + 1);
    let kept_from = (items.len() + 1).saturating_sub(MAX_ITEMS);
    items.iter().skip(kept_from).cloned().chain(std::iter::once(Item { id, text: text.to_owned(), received_at_ms })).collect()
}

pub fn remove(items: &[Item], id: u64) -> Vec<Item> {
    items.iter().filter(|item| item.id != id).cloned().collect()
}

pub fn to_json(items: &[Item]) -> Value {
    Value::Array(items.iter().map(|Item { id, text, received_at_ms }| json!({ "id": id, "text": text, "receivedAt": received_at_ms })).collect())
}

fn from_json(value: &Value) -> Vec<Item> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    Some(Item {
                        id: entry.get("id")?.as_u64()?,
                        text: entry.get("text")?.as_str()?.to_owned(),
                        received_at_ms: entry.get("receivedAt").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn path() -> Option<PathBuf> {
    Some(crate::mcp_bridge::app_dir()?.join(INBOX_FILE))
}

pub fn read() -> Vec<Item> {
    path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|value| from_json(&value))
        .unwrap_or_default()
}

pub fn write(items: &[Item]) -> Result<(), String> {
    let path = path().ok_or("找不到小程式資料夾")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建不了小程式資料夾：{e}"))?;
    }
    // 先寫暫存檔再改名，寫到一半當機也不會留下壞掉的檔
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&to_json(items)).map_err(|e| e.to_string())?;
    std::fs::write(&temp, text).map_err(|e| format!("存不了 LINE 收件匣：{e}"))?;
    std::fs::rename(&temp, &path).map_err(|e| format!("存不了 LINE 收件匣：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64) -> Item {
        Item { id, text: format!("訊息 {id}"), received_at_ms: id }
    }

    #[test]
    fn first_item_gets_id_one() {
        let next = add(&[], NewItem { text: "嗨", received_at_ms: 5 });
        assert_eq!(next, vec![Item { id: 1, text: "嗨".into(), received_at_ms: 5 }]);
    }

    #[test]
    fn new_id_is_above_the_largest_even_after_removals() {
        let next = add(&[item(2), item(7)], NewItem { text: "新", received_at_ms: 9 });
        assert_eq!(next.last().map(|item| item.id), Some(8));
    }

    #[test]
    fn oldest_is_dropped_when_full() {
        let full: Vec<Item> = (1..=MAX_ITEMS as u64).map(item).collect();
        let next = add(&full, NewItem { text: "新", received_at_ms: 0 });
        assert_eq!(next.len(), MAX_ITEMS);
        assert_eq!(next.first().map(|item| item.id), Some(2));
        assert_eq!(next.last().map(|item| item.id), Some(MAX_ITEMS as u64 + 1));
    }

    #[test]
    fn remove_drops_only_that_id() {
        let items = vec![item(1), item(2)];
        assert_eq!(remove(&items, 1), vec![item(2)]);
        assert_eq!(remove(&items, 3), items);
    }

    #[test]
    fn survives_a_json_round_trip_and_skips_broken_entries() {
        let items = vec![item(1), item(2)];
        assert_eq!(from_json(&to_json(&items)), items);
        assert_eq!(from_json(&json!([{ "id": 1, "text": "好" }, { "text": "沒編號" }, 5])).len(), 1);
    }
}
