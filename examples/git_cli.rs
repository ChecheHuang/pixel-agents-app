//! 測試用：把 Git 面板的後端指令（src/git）包成命令列，讓測試頁（用 node 起的假頁面）能跑真的 Rust 邏輯。
//! 不會打進安裝檔（examples 只有明確指定才會編）。
//!
//! 用法：`git_cli <指令名> '<JSON 參數>'`，標準輸出是 `{ "result": … }` 或 `{ "error": "…" }`。
//! 備份資料夾用環境變數 PA_APP_DIR（沒設就用暫存資料夾）；不執行會打開外部程式或呼叫 Claude 的指令。

#![allow(dead_code)]

#[path = "../src/files/mod.rs"]
mod files;
#[path = "../src/git/mod.rs"]
mod git;

/// git/mod.rs 用 crate::platform::app_dir() 找備份資料夾；這裡給測試用的版本
mod platform {
    pub fn app_dir() -> Option<std::path::PathBuf> {
        Some(std::env::var_os("PA_APP_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("pa-git-cli")))
    }
}

/// files/office.rs 找轉檔快取的資料夾用
mod mcp_bridge {
    pub fn app_dir() -> Option<std::path::PathBuf> {
        crate::platform::app_dir()
    }
}
/// 「在資料夾中顯示」會打開外部程式，測試用命令列不執行
mod pages {
    pub fn reveal_in_folder(_page: &std::path::Path) -> Result<(), String> {
        Err("測試用命令列不開啟檔案總管".to_string())
    }
}

use serde_json::{json, Value};
use tauri::async_runtime::block_on;

fn text(args: &Value, key: &str) -> String {
    args[key].as_str().unwrap_or_default().to_string()
}
fn optional_text(args: &Value, key: &str) -> Option<String> {
    args[key].as_str().map(str::to_string)
}
fn number(args: &Value, key: &str) -> usize {
    args[key].as_u64().unwrap_or_default() as usize
}
// 程式碼配色（見 files::highlight::Palette）：沒給就看舊的 isLight，預設 dark
fn palette(args: &Value) -> String {
    args["palette"].as_str().map(str::to_string).unwrap_or_else(|| if args["isLight"].as_bool().unwrap_or(false) { "light" } else { "dark" }.to_string())
}
fn texts(args: &Value, key: &str) -> Vec<String> {
    args[key].as_array().map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn run(command: &str, args: &Value) -> Result<Value, String> {
    let dir = text(args, "dir");
    match command {
        "git_status" => block_on(git::git_status(dir, optional_text(args, "known"))),
        "git_diff" => block_on(git::git_diff(dir, text(args, "path"), text(args, "kind"), palette(args), optional_text(args, "known"))),
        "git_diff_fold" => block_on(git::git_diff_fold(dir, text(args, "path"), text(args, "kind"), palette(args), number(args, "id"))),
        "git_log" => {
            let lanes = serde_json::from_value(args["lanes"].clone()).ok();
            block_on(git::git_log(dir, number(args, "skip"), number(args, "limit"), lanes, optional_text(args, "known")))
        }
        "files_list" => block_on(files::files_list(dir, text(args, "path"))),
        "files_read" => block_on(files::files_read(dir, text(args, "path"), palette(args), optional_text(args, "known"))),
        "files_search" => block_on(files::files_search(dir, text(args, "query"))).map(|paths| json!(paths)),
        "git_commit_files" => block_on(git::git_commit_files(dir, text(args, "hash"))),
        "git_commit_diff" => block_on(git::git_commit_diff(dir, text(args, "hash"), text(args, "path"), palette(args), optional_text(args, "known"))),
        "git_commit_diff_fold" => block_on(git::git_commit_diff_fold(dir, text(args, "hash"), text(args, "path"), palette(args), number(args, "id"))),
        "git_commit_message" => block_on(git::git_commit_message(dir, text(args, "hash"))).map(Value::from),
        "git_stage" => block_on(git::git_stage(dir, texts(args, "paths"))).map(|_| Value::Null),
        "git_unstage" => block_on(git::git_unstage(dir, texts(args, "paths"))).map(|_| Value::Null),
        "git_commit" => block_on(git::git_commit(dir, text(args, "message"))).map(Value::from),
        "git_discard" => block_on(git::git_discard(dir, text(args, "path"), text(args, "kind"))),
        "git_restore_discarded" => block_on(git::git_restore_discarded(dir, text(args, "backup"))).map(|_| Value::Null),
        // 會開外部程式、呼叫 Claude、需要視窗的指令：測試頁不需要，直接當作成功
        "git_open_in_editor" | "git_generate_message" | "git_watch" => Ok(Value::Null),
        other => Err(format!("測試用命令列不認得這個指令：{other}")),
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Value = arguments.next().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_else(|| json!({}));
    let answer = match run(&command, &args) {
        Ok(result) => json!({ "result": result }),
        Err(error) => json!({ "error": error }),
    };
    println!("{answer}");
}
