//! `~/.claude/settings.json` 的讀改寫：`claude/claudeSettingsFile.ts`。規則見 [`super::super`] 的遷移規則第 7 點。
//! 同步實作（由 [`super::super::install`] 放進 `spawn_blocking`）。JSON 要保留 key 順序（serde_json 的
//! `preserve_order` 已開），寫回時用 2 格縮排、結尾換行，跟 Node 版一樣，免得使用者的 diff 一片紅。

use serde_json::Value;

use crate::core::paths::AppPaths;

use super::super::install::InstallError;

/// 讀設定檔；不存在回空物件，讀不懂回 `InstallError::Unparseable`。
pub fn read_claude_settings(paths: &AppPaths) -> Result<Value, InstallError> {
    let _ = paths;
    todo!("hooks 區塊")
}

/// 讀 → `mutate`（回傳是否有改）→ 備份（需要時）→ 寫暫存檔 → 確認檔案沒被別人改過 → rename。回傳是否有寫。
pub fn mutate_claude_settings(
    paths: &AppPaths,
    mutate: &mut dyn FnMut(&mut Value) -> Result<bool, InstallError>,
) -> Result<bool, InstallError> {
    let _ = (paths, mutate);
    todo!("hooks 區塊")
}
