//! `git status` 輸出的解析（純計算，不啟動 git）。
//! 新版 git 用 `--porcelain=v2 --branch --show-stash` 一次拿到分支、領先落後、stash 筆數與變更（一個程序）；
//! 舊版 git（沒有 --show-stash）退回 v1 格式，分支與 stash 另外查。

/// 一個有變更的檔案：index／worktree 是 git status 的兩個狀態字元（M 修改、A 新增、D 刪除、R 改名、? 未追蹤…，沒變更是空白）
#[derive(Debug, PartialEq)]
pub struct StatusEntry {
    pub index: char,
    pub worktree: char,
    pub path: String,
}

/// v2 輸出整理後的結果
#[derive(Debug, Default, PartialEq)]
pub struct StatusSummary {
    /// 分支名；分離 HEAD 是「HEAD」；還沒有任何 commit 是 None（由呼叫端決定怎麼顯示）
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<usize>,
    pub behind: Option<usize>,
    pub stashes: usize,
    pub changes: Vec<StatusEntry>,
}

/// v2 的狀態字元用「.」表示沒變，統一成空白（跟 v1 一致）
fn state_char(raw: char) -> char {
    if raw == '.' {
        ' '
    } else {
        raw
    }
}

/// 解析 v1：`git status --porcelain=v1 -z`。每筆是「XY 路徑」以 NUL 分隔；
/// 改名／複製（R、C）後面多跟一筆舊路徑，要跳過
pub fn parse_v1(output: &str) -> Vec<StatusEntry> {
    let mut parts = output.split('\0').filter(|part| !part.is_empty());
    std::iter::from_fn(|| {
        let entry = parts.next()?;
        let mut chars = entry.chars();
        let (index, worktree) = (chars.next()?, chars.next()?);
        let path = entry.get(3..)?.to_string();
        if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
            parts.next();
        }
        Some(StatusEntry { index, worktree, path })
    })
    .collect()
}

/// 解析 v2：`git status --porcelain=v2 --branch --show-stash -z`
///
/// - `# branch.oid`、`# branch.head`、`# branch.upstream`、`# branch.ab +A -B`、`# stash N`：標頭
/// - `1 XY …八個欄位… 路徑`：一般變更；`2 XY …九個欄位… 路徑` 後面多一筆舊路徑（改名／複製）
/// - `u XY …十個欄位… 路徑`：衝突；`? 路徑`：未追蹤；`! 路徑`：被忽略（不顯示）
pub fn parse_v2(output: &str) -> StatusSummary {
    let mut summary = StatusSummary::default();
    let mut is_initial = false;
    let mut parts = output.split('\0').filter(|part| !part.is_empty());
    while let Some(line) = parts.next() {
        if let Some(header) = line.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => is_initial = value == "(initial)",
                "branch.head" => summary.branch = Some(if value == "(detached)" { "HEAD".to_string() } else { value.to_string() }),
                "branch.upstream" => summary.upstream = Some(value.to_string()),
                "branch.ab" => {
                    let mut numbers = value.split(' ').map(|part| part.trim_start_matches(['+', '-']).parse::<usize>().ok());
                    summary.ahead = numbers.next().flatten();
                    summary.behind = numbers.next().flatten();
                }
                "stash" => summary.stashes = value.parse().unwrap_or(0),
                _ => {}
            }
            continue;
        }
        let kind = line.chars().next();
        // 各種項目路徑前面的欄位數（以空白分隔）
        let (fields, is_rename) = match kind {
            Some('1') => (9, false),
            Some('2') => (10, true),
            Some('u') => (11, false),
            Some('?') => {
                summary.changes.push(StatusEntry { index: '?', worktree: '?', path: line[2..].to_string() });
                continue;
            }
            _ => continue,
        };
        let pieces: Vec<&str> = line.splitn(fields, ' ').collect();
        let (Some(xy), Some(path)) = (pieces.get(1), pieces.get(fields - 1)) else { continue };
        let mut states = xy.chars();
        let (index, worktree) = (state_char(states.next().unwrap_or('.')), state_char(states.next().unwrap_or('.')));
        summary.changes.push(StatusEntry { index, worktree, path: (*path).to_string() });
        if is_rename {
            // 改名／複製後面跟著舊路徑，不需要
            parts.next();
        }
    }
    // 還沒有任何 commit：分支名沒有意義，交給呼叫端顯示成「還沒有 commit」
    if is_initial {
        summary.branch = None;
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::{parse_v1, parse_v2, StatusEntry, StatusSummary};

    fn entry(index: char, worktree: char, path: &str) -> StatusEntry {
        StatusEntry { index, worktree, path: path.to_string() }
    }

    #[test]
    fn v1_parses_modified_untracked_and_chinese_paths() {
        let output = " M src/main.rs\0?? 說明.md\0A  new.txt\0";
        assert_eq!(parse_v1(output), vec![entry(' ', 'M', "src/main.rs"), entry('?', '?', "說明.md"), entry('A', ' ', "new.txt")]);
    }

    #[test]
    fn v1_rename_skips_the_old_path_entry() {
        assert_eq!(parse_v1("R  new.rs\0old.rs\0 M other.rs\0"), vec![entry('R', ' ', "new.rs"), entry(' ', 'M', "other.rs")]);
    }

    #[test]
    fn v1_empty_output_means_no_changes() {
        assert!(parse_v1("").is_empty());
    }

    #[test]
    fn v2_reads_branch_upstream_ahead_behind_and_stash() {
        let output = "# branch.oid 1234abcd\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0# stash 3\0";
        assert_eq!(
            parse_v2(output),
            StatusSummary {
                branch: Some("main".into()),
                upstream: Some("origin/main".into()),
                ahead: Some(2),
                behind: Some(1),
                stashes: 3,
                changes: vec![],
            }
        );
    }

    #[test]
    fn v2_reads_all_entry_kinds_and_paths_with_spaces() {
        let output = concat!(
            "# branch.oid abc\0# branch.head dev\0",
            "1 .M N... 100644 100644 100644 aaaa bbbb src/a b.rs\0",
            "1 A. N... 000000 100644 100644 0000 cccc 說明.md\0",
            "2 R. N... 100644 100644 100644 dddd eeee R100 new name.rs\0old name.rs\0",
            "u UU N... 100644 100644 100644 100644 ffff gggg hhhh conflict.rs\0",
            "? untracked file.txt\0",
            "! ignored.log\0",
        );
        let summary = parse_v2(output);
        assert_eq!(
            summary.changes,
            vec![
                entry(' ', 'M', "src/a b.rs"),
                entry('A', ' ', "說明.md"),
                entry('R', ' ', "new name.rs"),
                entry('U', 'U', "conflict.rs"),
                entry('?', '?', "untracked file.txt"),
            ]
        );
        assert_eq!(summary.branch.as_deref(), Some("dev"));
    }

    #[test]
    fn v2_detached_head_and_initial_repo() {
        assert_eq!(parse_v2("# branch.oid abc\0# branch.head (detached)\0").branch.as_deref(), Some("HEAD"));
        assert_eq!(parse_v2("# branch.oid (initial)\0# branch.head main\0").branch, None);
    }

    #[test]
    fn v2_without_upstream_has_no_ahead_behind() {
        let summary = parse_v2("# branch.oid abc\0# branch.head main\0");
        assert_eq!((summary.upstream, summary.ahead, summary.behind, summary.stashes), (None, None, None, 0));
    }
}
