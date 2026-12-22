//! 抽屜裡的「資料夾」清單：`directories.ts`＋`hostDirectory.ts`。
//! 主機資料夾是 server 啟動時的工作資料夾（工坊是家目錄，`ServerContext::host_directory`），使用者資料夾存在 config.json。

use std::path::Path;

use serde_json::{Map, Value};

use crate::core::messages::{Directory, ServerMessage};
use crate::core::paths::AppPaths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDirectoryEntry {
    pub name: String,
    pub path: String,
}

/// 資料夾名稱（最後一段，根目錄時用整個路徑）。
pub fn directory_name_for(path: &Path) -> String {
    let _ = path;
    todo!("persistence 區塊")
}

pub fn host_directory(path: &Path) -> HostDirectoryEntry {
    let _ = path;
    todo!("persistence 區塊")
}

/// `~` 展開成家目錄（TS 的 expandTilde 讀 os.homedir()；這裡明確傳入）。
#[derive(Debug, Clone, Copy)]
pub struct ExpandTilde<'a> {
    pub raw: &'a str,
    pub home: &'a Path,
}

pub fn expand_tilde(input: ExpandTilde<'_>) -> String {
    let _ = input;
    todo!("persistence 區塊")
}

/// 比對用的正規化（去掉結尾分隔符號、Windows 不分大小寫）。
pub fn normalize_directory_path(raw: &str) -> String {
    let _ = raw;
    todo!("persistence 區塊")
}

/// 主機資料夾＋使用者資料夾（同路徑以使用者的為準），照 TS 的順序。
#[derive(Debug, Clone, Copy)]
pub struct ListDirectories<'a> {
    pub paths: &'a AppPaths,
    /// 設定「顯示主機資料夾」關掉時是空的（client 區塊決定）。
    pub host_directories: &'a [HostDirectoryEntry],
}

pub fn list_directories(request: ListDirectories<'_>) -> Vec<Directory> {
    let _ = request;
    todo!("persistence 區塊")
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryAt<'a> {
    pub paths: &'a AppPaths,
    pub launch_path: &'a str,
    pub host_directories: &'a [HostDirectoryEntry],
}

/// 啟動位置對應的資料夾（取名字與預設角色用）。
pub fn directory_at(request: DirectoryAt<'_>) -> Option<Directory> {
    let _ = request;
    todo!("persistence 區塊")
}

/// `saveDirectory`／`removeDirectory` 訊息（整個物件，照 TS 驗證）。
#[derive(Debug, Clone, Copy)]
pub enum DirectoryEdit<'a> {
    Save(&'a Map<String, Value>),
    Remove(&'a Map<String, Value>),
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryMessage<'a> {
    pub paths: &'a AppPaths,
    pub edit: DirectoryEdit<'a>,
    pub host_directories: &'a [HostDirectoryEntry],
}

/// 回傳要送給發訊者的回覆（`directorySaved`／`directoryRejected`……）與要廣播的 `directoriesLoaded`（有變才有）。
#[derive(Debug, Clone, PartialEq)]
pub struct DirectoryReply {
    pub to_sender: Option<ServerMessage>,
    pub broadcast: Option<ServerMessage>,
}

pub fn handle_directory_message(message: DirectoryMessage<'_>) -> DirectoryReply {
    let _ = message;
    todo!("persistence 區塊")
}
