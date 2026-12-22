//! 整個素材流程的測試：跟 Node 版的輸出逐位元組比對（sha256），以及外部資料夾的重載。
//!
//! - `fixture_messages_match_node_byte_for_byte`：`tests/fixtures/assets`（小素材＋各種壞檔）對 `node-reference.json`。
//! - `real_dist_matches_node`（`#[ignore]`）：完整的真素材。要指定 dist 的位置：
//!   `PIXEL_AGENTS_ASSETS_DIR=<pixel-agents>/dist cargo test -p pixel-agents-server real_dist -- --ignored --nocapture`，
//!   對 `node-reference-dist.json` 比對，並印出載入時間與訊息大小。

use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("assets")
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn reference(name: &str) -> Value {
    let text = std::fs::read_to_string(fixture_root().join(name)).expect("參考檔要存在");
    serde_json::from_str(&text).expect("參考檔是 JSON")
}

/// 每則訊息的 type、sha256、JS 字串長度（UTF-16 單位，跟 Node 的 `.length` 一樣）。
fn digest_messages(messages: &[Arc<str>]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| {
            let parsed: Value = serde_json::from_str(m).expect("訊息是 JSON");
            serde_json::json!({ "type": parsed["type"], "sha256": sha256(m), "chars": m.encode_utf16().count() })
        })
        .collect()
}

fn layout_digest(layout: Option<&Value>) -> Value {
    layout.map_or(Value::Null, |l| {
        let text = serde_json::to_string(l).expect("版面可以序列化");
        serde_json::json!({ "sha256": sha256(&text), "chars": text.encode_utf16().count() })
    })
}

fn fixture_dirs() -> Vec<PathBuf> {
    let root = fixture_root();
    // 跟產生參考值時同樣的外部資料夾清單（第二個不存在）
    vec![root.join("external"), root.join("does-not-exist")]
}

#[tokio::test]
async fn fixture_messages_match_node_byte_for_byte() {
    let root = fixture_root();
    let dirs = fixture_dirs();
    let cache = build_asset_cache(BuildAssets { dist_root: &root.join("bundled"), external_dirs: &dirs }).await;
    let expected = reference("node-reference.json");
    assert_eq!(Value::Array(digest_messages(&cache.webview_messages)), expected["messages"]);
    assert_eq!(layout_digest(cache.default_layout.as_ref()), expected["defaultLayout"]);
    // char_0（128 寬）與 char_2（112 寬補坐姿格）；Char_1 壞檔、char_10 太小都略過
    assert_eq!(cache.external_character_count, 2);
    let kinds: Vec<String> = cache.reloadable_messages.iter().map(|m| serde_json::from_str::<Value>(m).unwrap()["type"].to_string()).collect();
    assert_eq!(kinds, ["\"characterSpritesLoaded\"", "\"petSpritesLoaded\"", "\"furnitureAssetsLoaded\""]);
}

#[tokio::test]
async fn reload_matches_a_fresh_build_and_reuses_unchanged_dirs() {
    let root = fixture_root();
    let bundled = root.join("bundled");
    let dirs = fixture_dirs();
    let empty = build_asset_cache(BuildAssets { dist_root: &bundled, external_dirs: &[] }).await;
    assert_eq!(empty.external_character_count, 0);
    assert!(empty.webview_messages[0].contains("\"characters\":[]"));

    let added = reload_external(&empty, BuildAssets { dist_root: &bundled, external_dirs: &dirs }).await;
    let fresh = build_asset_cache(BuildAssets { dist_root: &bundled, external_dirs: &dirs }).await;
    assert_eq!(added.webview_messages, fresh.webview_messages);
    assert_eq!(added.reloadable_messages, fresh.reloadable_messages);
    assert_eq!(added.external_character_count, 2);
    // 地板／牆／地毯的訊息沿用同一個指標，沒有重做
    assert!(Arc::ptr_eq(&added.sources.tile_messages[0], &empty.sources.tile_messages[0]));
    assert!(Arc::ptr_eq(&added.sources.bundled, &empty.sources.bundled));

    // 同一份清單再重載：外部資料夾沿用，不重讀
    let again = reload_external(&added, BuildAssets { dist_root: &bundled, external_dirs: &dirs }).await;
    assert!(Arc::ptr_eq(&again.sources.external[0].1, &added.sources.external[0].1));
    assert_eq!(again.webview_messages, added.webview_messages);

    // 移除後回到只有內建素材
    let removed = reload_external(&again, BuildAssets { dist_root: &bundled, external_dirs: &[] }).await;
    assert_eq!(removed.webview_messages, empty.webview_messages);
    assert_eq!(removed.external_character_count, 0);
}

#[tokio::test]
async fn missing_dist_still_sends_an_empty_character_list() {
    let temp = tempfile::tempdir().unwrap();
    let cache = build_asset_cache(BuildAssets { dist_root: temp.path(), external_dirs: &[] }).await;
    assert_eq!(cache.webview_messages.len(), 1);
    assert_eq!(&*cache.webview_messages[0], r#"{"type":"characterSpritesLoaded","characters":[]}"#);
    assert!(cache.default_layout.is_none());
}

#[test]
fn store_swaps_the_whole_cache() {
    let store = AssetStore::new(AssetCache { external_character_count: 1, ..AssetCache::default() });
    let before = store.current();
    store.replace(AssetCache { external_character_count: 2, ..AssetCache::default() });
    assert_eq!(before.external_character_count, 1);
    assert_eq!(store.current().external_character_count, 2);
}

#[test]
fn sprite_keys_follow_js_object_order() {
    let sprites: indexmap::IndexMap<String, Box<str>> =
        [("B", "1"), ("42", "2"), ("A", "3"), ("7", "4")].into_iter().map(|(k, v)| (k.to_owned(), v.into())).collect();
    assert_eq!(sprites_object(&sprites), r#"{"7":4,"42":2,"B":1,"A":3}"#);
}

#[tokio::test]
#[ignore = "要真的素材資料夾：PIXEL_AGENTS_ASSETS_DIR=<pixel-agents>/dist"]
async fn real_dist_matches_node() {
    let Some(dist) = std::env::var_os("PIXEL_AGENTS_ASSETS_DIR").map(PathBuf::from) else {
        panic!("請設定 PIXEL_AGENTS_ASSETS_DIR");
    };
    let started = std::time::Instant::now();
    let cache = build_asset_cache(BuildAssets { dist_root: &dist, external_dirs: &[] }).await;
    let elapsed = started.elapsed();
    let total: usize = cache.webview_messages.iter().map(|m| m.len()).sum();
    println!("真素材：載入 {} ms，{} 則訊息共 {total} bytes", elapsed.as_millis(), cache.webview_messages.len());
    let expected = reference("node-reference-dist.json");
    assert_eq!(Value::Array(digest_messages(&cache.webview_messages)), expected["messages"]);
    assert_eq!(layout_digest(cache.default_layout.as_ref()), expected["defaultLayout"]);
}
