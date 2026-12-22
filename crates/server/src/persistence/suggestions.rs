//! 「新增資料夾」的建議清單：`directorySuggestions.ts`。從對話紀錄找出最近用過的工作資料夾。
//! 會掃 `~/.claude/projects`：只在 `spawn_blocking` 裡呼叫，照 TS 的上限只讀每個專案最新的幾個檔頭。

use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;

#[derive(Clone, Copy)]
pub struct CollectSuggestions<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    /// 已經在清單裡的資料夾（不重複建議）。
    pub existing: &'a [String],
}

pub fn collect_directory_suggestions(request: CollectSuggestions<'_>) -> Vec<String> {
    let _ = request;
    todo!("persistence 區塊")
}
