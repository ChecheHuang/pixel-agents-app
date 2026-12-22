//! 家具與寵物的 manifest：`core/src/assets/manifestUtils.ts`（manifest 展開成家具清單、旋轉／狀態群組）與
//! `core/src/assets/types.ts`（型別）。純函式，照 TS 搬並寫測試。

use serde_json::Value;

use crate::core::messages::FurnitureAssetMessage;

/// 一個家具資料夾的 `manifest.json` → 家具項目（每個有自己的 PNG 檔名）。
pub fn flatten_furniture_manifest(manifest: &Value) -> Vec<FurnitureAssetMessage> {
    let _ = manifest;
    todo!("assets 區塊")
}
