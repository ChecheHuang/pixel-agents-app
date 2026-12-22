//! 路徑當 key 用時的正規形式：`server/src/pathKey.ts`。
//!
//! 同一份對話紀錄在 Windows 上會被拼成兩種寫法（hook 給的是 Claude 自己的 cwd，掃描器是從資料夾組出來的，
//! 磁碟代號大小寫可能不同）。Windows 視為同一個檔案，但字串比對不會；以前因此讓關掉的檔案被重新認領、
//! 一個 session 長出兩個 agent。所有「這兩個路徑是不是同一個」的判斷都要經過這裡。

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Node 的 `path.resolve`（轉絕對路徑、收掉 `.` 與 `..`、去掉結尾分隔符號），Windows 上再轉小寫。
pub fn to_path_key(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    // 取不到目前目錄（極少見）時退回原字串：TS 的 path.resolve 在這種情況也只能拿到原樣。
    let absolute = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    let resolved = lexically_normalized(&absolute).to_string_lossy().into_owned();
    if cfg!(windows) {
        resolved.to_lowercase()
    } else {
        resolved
    }
}

/// 兩個路徑是否指向同一個檔案或資料夾（Windows 不分大小寫）。
pub fn paths_match(left: &str, right: &str) -> bool {
    to_path_key(left) == to_path_key(right)
}

/// 只看字面收掉 `.` 與 `..`（不碰檔案系統、不解析符號連結，跟 Node 一樣）。`..` 不會越過根目錄。
fn lexically_normalized(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut out, component| {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // 已經在根目錄時 pop 會失敗，正好就是「不越過根目錄」
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
        out
    })
}

/// 用正規形式存的路徑集合（TS 的 PathSet）。只能問「有沒有」，不能把原本的寫法取回來。
#[derive(Debug, Default, Clone)]
pub struct PathSet {
    keys: HashSet<String>,
}

impl PathSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// 回傳是否為新加入的。
    pub fn insert(&mut self, path: &str) -> bool {
        self.keys.insert(to_path_key(path))
    }

    pub fn contains(&self, path: &str) -> bool {
        self.keys.contains(&to_path_key(path))
    }

    /// 回傳原本是否存在。
    pub fn remove(&mut self, path: &str) -> bool {
        self.keys.remove(&to_path_key(path))
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_dots_and_trailing_separators() {
        let base = std::env::current_dir().expect("有目前目錄");
        let expected = to_path_key(&base.join("a").join("c").to_string_lossy());
        assert_eq!(to_path_key(&base.join("a/b/../c/.").to_string_lossy()), expected);
        assert_eq!(to_path_key(&format!("{}/", base.join("a/c").to_string_lossy())), expected);
    }

    #[test]
    fn relative_paths_resolve_against_the_current_directory() {
        let base = std::env::current_dir().expect("有目前目錄");
        assert_eq!(to_path_key("x/y"), to_path_key(&base.join("x").join("y").to_string_lossy()));
    }

    #[test]
    fn empty_path_stays_empty() {
        assert_eq!(to_path_key(""), "");
    }

    #[cfg(windows)]
    #[test]
    fn windows_ignores_case_and_separator_style() {
        assert!(paths_match(r"C:\Users\me\.claude\projects\C--x\a.jsonl", "c:/users/ME/.claude/projects/c--x/a.jsonl"));
    }

    #[cfg(unix)]
    #[test]
    fn unix_is_case_sensitive() {
        assert!(!paths_match("/tmp/A", "/tmp/a"));
        assert!(paths_match("/tmp/a/../b", "/tmp/b"));
    }

    #[test]
    fn path_set_matches_any_spelling() {
        let base = std::env::current_dir().expect("有目前目錄");
        let mut set = PathSet::new();
        assert!(set.insert(&base.join("p/s.jsonl").to_string_lossy()));
        assert!(!set.insert(&base.join("p/./s.jsonl").to_string_lossy()));
        assert!(set.contains(&base.join("p/x/../s.jsonl").to_string_lossy()));
        assert!(set.remove(&base.join("p/s.jsonl").to_string_lossy()));
        assert!(set.is_empty());
    }
}
