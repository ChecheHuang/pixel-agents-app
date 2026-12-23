//! 電腦上有沒有 Node.js：HTML 回答頁面（am.mjs）與瀏覽器驗證工具（chrome-devtools MCP 用 npx 啟動）要用。
//! 工坊自己不需要 Node；沒有的話只提示一次並提供安裝，不擋其他功能。
//! 只在頁面載入與使用者按設定列時查，沒有常駐的檢查。

use std::path::{Path, PathBuf};

use serde::Serialize;

const NODE_DOWNLOAD_PAGE: &str = "https://nodejs.org/";
const WINGET_PACKAGE: &str = "OpenJS.NodeJS.LTS";

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NodeStatus {
    has_node: bool,
    has_npx: bool,
}

pub struct ProgramSearch<'a> {
    pub name: &'a str,
    /// PATH 的內容（已經拆成一個個資料夾）
    pub dirs: &'a [PathBuf],
    /// 可以直接執行的副檔名（含點；Windows 的 PATHEXT），空字串代表不加副檔名
    pub extensions: &'a [String],
}

/// 照 PATH 的順序找程式；`exists` 由呼叫端給（純計算，測試不必碰磁碟）
pub fn find_program(search: &ProgramSearch, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    search
        .dirs
        .iter()
        .flat_map(|dir| search.extensions.iter().map(move |extension| dir.join(format!("{}{extension}", search.name))))
        .find(|candidate| exists(candidate))
}

/// Windows 照 PATHEXT；其他系統不加副檔名
fn executable_extensions() -> Vec<String> {
    if !cfg!(windows) {
        return vec![String::new()];
    }
    let from_env = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    from_env.split(';').filter(|extension| !extension.is_empty()).map(str::to_lowercase).collect()
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default()
}

fn is_on_path(name: &str) -> bool {
    let dirs = path_dirs();
    let extensions = executable_extensions();
    find_program(&ProgramSearch { name, dirs: &dirs, extensions: &extensions }, |candidate| candidate.is_file()).is_some()
}

fn read_status() -> NodeStatus {
    NodeStatus { has_node: is_on_path("node"), has_npx: is_on_path("npx") }
}

/// 用的是工坊自己的 PATH（agent 的終端機繼承它），所以剛裝好要重開工坊才查得到
#[tauri::command]
pub async fn node_runtime_status() -> Result<NodeStatus, String> {
    tauri::async_runtime::spawn_blocking(read_status).await.map_err(|e| e.to_string())
}

/// Windows 有 winget 就開一個看得到的命令視窗跑安裝（要讓使用者看到進度與系統的權限確認）；
/// 其他情況開 Node.js 官網。回傳做了哪一種，畫面據此說明下一步
#[tauri::command]
pub async fn node_runtime_install() -> Result<&'static str, String> {
    tauri::async_runtime::spawn_blocking(start_install).await.map_err(|e| e.to_string())?
}

fn start_install() -> Result<&'static str, String> {
    if cfg!(windows) && is_on_path("winget") {
        let install = format!("winget install -e --id {WINGET_PACKAGE}");
        std::process::Command::new("cmd")
            .args(["/c", "start", "安裝 Node.js", "cmd", "/k", &install])
            .spawn()
            .map_err(|e| format!("開不了安裝視窗：{e}"))?;
        return Ok("winget");
    }
    crate::git::open_url(NODE_DOWNLOAD_PAGE)?;
    Ok("page")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search<'a>(dirs: &'a [PathBuf], extensions: &'a [String]) -> ProgramSearch<'a> {
        ProgramSearch { name: "node", dirs, extensions }
    }

    #[test]
    fn finds_the_first_match_in_path_order() {
        let dirs = [PathBuf::from("a"), PathBuf::from("b")];
        let extensions = [".exe".to_string(), ".cmd".to_string()];
        let found = find_program(&search(&dirs, &extensions), |candidate| candidate.starts_with("b"));
        assert_eq!(found, Some(PathBuf::from("b").join("node.exe")));
    }

    #[test]
    fn tries_every_extension_in_a_folder() {
        let dirs = [PathBuf::from("a")];
        let extensions = [".exe".to_string(), ".cmd".to_string()];
        let found = find_program(&search(&dirs, &extensions), |candidate| candidate.extension().is_some_and(|e| e == "cmd"));
        assert_eq!(found, Some(PathBuf::from("a").join("node.cmd")));
    }

    #[test]
    fn nothing_found_when_no_folder_has_it() {
        let dirs = [PathBuf::from("a")];
        let extensions = [String::new()];
        assert_eq!(find_program(&search(&dirs, &extensions), |_| false), None);
        assert_eq!(find_program(&search(&[], &extensions), |_| true), None);
    }
}
