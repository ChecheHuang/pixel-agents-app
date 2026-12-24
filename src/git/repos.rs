//! 找出一個資料夾底下的 git repo（Git 面板「變更」側欄每個 repo 一段）：agent 的資料夾常常是一個「放了好幾個專案」的資料夾，
//! 本身不是 repo、或本身是 repo 但裡面還有別的 repo。只往下找 SCAN_DEPTH 層，略過相依套件、建置輸出與隱藏資料夾。

use std::path::{Path, PathBuf};

/// 往下找幾層（1 = 只看直接的子資料夾）
const SCAN_DEPTH: usize = 2;
/// 最多列這麼多個，免得選單太長、一次開太多 git
const MAX_REPOS: usize = 40;
/// 不會放使用者專案、而且通常很大的資料夾
const SKIPPED_DIRS: [&str; 8] = ["node_modules", "target", "dist", "build", "out", "vendor", "venv", "__pycache__"];

fn is_skipped(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

/// 這一層的子資料夾（略過不看的、捷徑），依名稱排好
fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| !is_skipped(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .collect();
    children.sort();
    children
}

fn walk(dir: &Path, depth_left: usize, found: &mut Vec<PathBuf>) {
    for child in child_dirs(dir) {
        if found.len() >= MAX_REPOS {
            return;
        }
        // worktree、submodule 的 .git 是檔案，一樣算
        if child.join(".git").exists() {
            found.push(child.clone());
        }
        if depth_left > 1 {
            walk(&child, depth_left - 1, found);
        }
    }
}

/// dir 底下（不含 dir 自己）的 repo 資料夾，依路徑排序
pub fn find_nested(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(dir, SCAN_DEPTH, &mut found);
    found
}

/// 選單上顯示的名字：相對於 dir 的路徑（用 /）
pub fn display_name(dir: &Path, repo: &Path) -> String {
    repo.strip_prefix(dir).unwrap_or(repo).components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_repos_two_levels_down_and_skips_dependencies() {
        let base = std::env::temp_dir().join(format!("pa-repos-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let make = |path: &str| std::fs::create_dir_all(base.join(path)).unwrap();
        make("b-app/.git");
        make("a-app/.git");
        make("group/inner/.git");
        make("group/inner/too/deep/.git");
        make("node_modules/pkg/.git");
        make(".hidden/x/.git");
        make("plain/docs");
        // worktree／submodule：.git 是檔案
        make("linked");
        std::fs::write(base.join("linked/.git"), "gitdir: elsewhere").unwrap();

        let found = find_nested(&base);
        let names: Vec<String> = found.iter().map(|repo| display_name(&base, repo)).collect();
        assert_eq!(names, ["a-app", "b-app", "group/inner", "linked"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_folder_has_no_repos() {
        assert!(find_nested(Path::new("Z:/definitely/not/here")).is_empty());
    }
}
