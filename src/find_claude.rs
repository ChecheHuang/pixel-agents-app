//! 找真正的 claude（不是工坊自己放在 PATH 最前面的轉接程式）。
//! claude-shim（要執行它）與主程式的診斷資訊（app_log.rs）共用，所以用 #[path] 引入。Mac 的轉接是腳本（main.rs），同樣的順序另寫一份。

use std::path::{Path, PathBuf};

const COMMAND_NAME: &str = "claude";
#[cfg(windows)]
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// 可執行檔的副檔名，依 PATHEXT 的順序；Windows 以外沒有副檔名。
#[cfg(windows)]
fn extensions() -> Vec<String> {
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| DEFAULT_PATHEXT.into());
    pathext.split(';').filter(|extension| !extension.is_empty()).map(str::to_ascii_lowercase).collect()
}

#[cfg(not(windows))]
fn extensions() -> Vec<String> {
    vec![String::new()]
}

/// Claude Code 原生安裝程式放執行檔的地方。它不一定在 PATH 上（安裝時沒加、或工坊在安裝前就開著）。
pub fn native_install_dir() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".local").join("bin"))
}

fn is_same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

struct Search<'a> {
    dirs: Vec<PathBuf>,
    extensions: &'a [String],
    /// 轉接程式自己的資料夾：跳過，不然會一直執行到自己。
    shim_dir: Option<&'a Path>,
}

/// 依資料夾順序找，同一個資料夾內依副檔名順序。
fn first_match(search: Search<'_>) -> Option<PathBuf> {
    search
        .dirs
        .into_iter()
        .filter(|dir| !search.shim_dir.is_some_and(|shim| is_same_dir(dir, shim)))
        .find_map(|dir| {
            search
                .extensions
                .iter()
                .map(|extension| dir.join(format!("{COMMAND_NAME}{extension}")))
                .find(|candidate| candidate.is_file())
        })
}

/// 先照 PATH 找，都沒有才看原生安裝的位置。
pub fn find_claude(shim_dir: Option<&Path>) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).chain(native_install_dir()).collect();
    first_match(Search { dirs, extensions: &extensions(), shim_dir })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_the_shim_and_prefers_earlier_dirs_then_earlier_extensions() {
        let root = std::env::temp_dir().join(format!("pa-find-claude-{}", std::process::id()));
        let dir = |name: &str| root.join(name);
        ["shim", "empty", "npm", "native"].iter().for_each(|name| std::fs::create_dir_all(dir(name)).unwrap());
        ["shim/claude.exe", "npm/claude.cmd", "npm/claude", "native/claude.exe"]
            .iter()
            .for_each(|file| std::fs::write(root.join(file), "").unwrap());
        let extensions = [".exe".to_owned(), ".cmd".to_owned()];
        let shim = dir("shim");
        let find = |names: &[&str]| {
            first_match(Search { dirs: names.iter().map(|name| dir(name)).collect(), extensions: &extensions, shim_dir: Some(&shim) })
        };
        assert_eq!(find(&["shim", "empty", "npm", "native"]), Some(dir("npm").join("claude.cmd")));
        assert_eq!(find(&["shim", "empty", "native"]), Some(dir("native").join("claude.exe")));
        assert_eq!(find(&["shim", "empty"]), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
