//! 合併衝突：進行到一半的操作（merge、rebase、cherry-pick、revert）與檔案裡的衝突區塊。
//! - 純計算：認出是哪一種操作、把檔案切成「一般內容／衝突區塊」、把某個區塊換成選定的那一邊
//! - 指令：讀衝突檔、解一個區塊、整個檔案選一邊、繼續、中止
//!
//! 工坊沒有文字編輯器：三顆按鈕解不了的（要手動混寫）交給 agent 或外部編輯器

use super::{is_safe_relative_path, repo_root, run_git, run_git_ok, signature_of};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 衝突檔超過這個大小就不在工坊裡解（整個檔案要送到頁面上畫）
const MAX_CONFLICT_BYTES: usize = 1_000_000;

/// 進行到一半的操作
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    /// 給頁面的名字，也是 git 的子指令
    fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

/// 從 .git 裡有哪些標記認出操作；exists 回答「.git 底下有沒有這個項目」（純計算）。
/// rebase 排第一：它重放 commit 的途中也會留下 CHERRY_PICK_HEAD
pub fn operation_of(exists: impl Fn(&str) -> bool) -> Option<Operation> {
    [
        (Operation::Rebase, &["rebase-merge", "rebase-apply"][..]),
        (Operation::Merge, &["MERGE_HEAD"][..]),
        (Operation::CherryPick, &["CHERRY_PICK_HEAD"][..]),
        (Operation::Revert, &["REVERT_HEAD"][..]),
    ]
    .into_iter()
    .find(|(_, marks)| marks.iter().any(|mark| exists(mark)))
    .map(|(operation, _)| operation)
}

/// git 準備好的提交訊息（MERGE_MSG）：拿掉 # 開頭的說明行（純計算）
pub fn clean_message(text: &str) -> String {
    text.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// 檔案的一段：一般內容，或一個衝突區塊。文字都保留原本的換行（CRLF 也是）；line 是這一段在檔案裡的第幾行（從 1 起算）
#[derive(Debug, PartialEq)]
pub enum Segment {
    Plain { text: String, line: usize },
    Conflict(Conflict),
}

/// 一個衝突區塊。raw 是含標記的原文（別的區塊被解掉時，這一塊要原樣寫回去）；base 只有 diff3 格式才有
#[derive(Debug, Default, PartialEq)]
pub struct Conflict {
    pub raw: String,
    pub ours: String,
    pub base: Option<String>,
    pub theirs: String,
    pub ours_label: String,
    pub theirs_label: String,
    pub line: usize,
}

/// 衝突區塊要留哪一邊
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Ours,
    Theirs,
    Both,
}

impl Choice {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ours" => Some(Self::Ours),
            "theirs" => Some(Self::Theirs),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// 標記行後面的說明（「<<<<<<< HEAD」的 HEAD）；不是這種標記就是 None
fn marker_label<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let rest = line.trim_end_matches(['\r', '\n']).strip_prefix(marker)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
}

/// 正在讀的衝突區塊讀到哪一部分
#[derive(PartialEq)]
enum Part {
    Ours,
    Base,
    Theirs,
}

/// 把檔案切成一段一段（純計算）。沒收尾的區塊（只有開頭標記）當成一般內容
pub fn parse(text: &str) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut plain = String::new();
    let mut plain_line = 1;
    let mut open: Option<(Conflict, Part)> = None;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let number = index + 1;
        let Some((mut conflict, part)) = open.take() else {
            match marker_label(line, "<<<<<<<") {
                Some(label) => {
                    if !plain.is_empty() {
                        segments.push(Segment::Plain { text: std::mem::take(&mut plain), line: plain_line });
                    }
                    open = Some((Conflict { raw: line.to_string(), ours_label: label.to_string(), line: number, ..Default::default() }, Part::Ours));
                }
                None => {
                    if plain.is_empty() {
                        plain_line = number;
                    }
                    plain.push_str(line);
                }
            }
            continue;
        };
        conflict.raw.push_str(line);
        let is_separator = marker_label(line, "=======").is_some_and(str::is_empty);
        open = match part {
            Part::Ours if marker_label(line, "|||||||").is_some() => {
                conflict.base = Some(String::new());
                Some((conflict, Part::Base))
            }
            Part::Ours | Part::Base if is_separator => Some((conflict, Part::Theirs)),
            Part::Theirs if marker_label(line, ">>>>>>>").is_some() => {
                conflict.theirs_label = marker_label(line, ">>>>>>>").unwrap_or_default().to_string();
                segments.push(Segment::Conflict(conflict));
                None
            }
            Part::Ours => {
                conflict.ours.push_str(line);
                Some((conflict, part))
            }
            Part::Base => {
                conflict.base.get_or_insert_with(String::new).push_str(line);
                Some((conflict, part))
            }
            Part::Theirs => {
                conflict.theirs.push_str(line);
                Some((conflict, part))
            }
        };
    }
    if let Some((unfinished, _)) = open {
        // 接回前面那段一般內容，不要因為一個沒收尾的標記把它切成兩段
        match segments.pop() {
            Some(Segment::Plain { text, line }) => {
                plain = text + &unfinished.raw;
                plain_line = line;
            }
            other => {
                segments.extend(other);
                plain = unfinished.raw;
                plain_line = unfinished.line;
            }
        }
    }
    if !plain.is_empty() {
        segments.push(Segment::Plain { text: plain, line: plain_line });
    }
    segments
}

/// 檔案裡還有幾個衝突區塊（純計算）
pub fn conflict_count(segments: &[Segment]) -> usize {
    segments.iter().filter(|segment| matches!(segment, Segment::Conflict(_))).count()
}

/// 把第 index 個衝突區塊（從 0 起算）換成選定的那一邊，其他照原樣；沒有這個區塊回 None（純計算）
pub fn resolve(text: &str, index: usize, choice: Choice) -> Option<String> {
    let segments = parse(text);
    if index >= conflict_count(&segments) {
        return None;
    }
    let mut seen = 0;
    let pieces: Vec<String> = segments
        .into_iter()
        .map(|segment| match segment {
            Segment::Plain { text, .. } => text,
            Segment::Conflict(conflict) => {
                let is_target = seen == index;
                seen += 1;
                match (is_target, choice) {
                    (false, _) => conflict.raw,
                    (true, Choice::Ours) => conflict.ours,
                    (true, Choice::Theirs) => conflict.theirs,
                    (true, Choice::Both) => conflict.ours + &conflict.theirs,
                }
            }
        })
        .collect();
    Some(pieces.concat())
}

// ---- 碰檔案與 git 的部分 ----

/// 這個工作區的 git 資料夾：一般是 .git；worktree／submodule 的 .git 是一個寫著「gitdir: 路徑」的檔案
fn git_dir_of(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let pointer = std::fs::read_to_string(&dot_git).ok()?;
    Some(root.join(pointer.trim().strip_prefix("gitdir:")?.trim()))
}

fn operation_in(root: &Path) -> Option<(Operation, PathBuf)> {
    let git_dir = git_dir_of(root)?;
    let operation = operation_of(|name| git_dir.join(name).exists())?;
    Some((operation, git_dir))
}

/// 給 git_status 的「進行到一半的操作」：{ kind, message }，沒有就是 null。只看幾個檔案在不在，不啟動 git
pub(super) fn operation_json(root: &Path) -> Value {
    let Some((operation, git_dir)) = operation_in(root) else {
        return Value::Null;
    };
    // rebase 沿用原本每個 commit 的訊息，不必使用者填
    let message = (operation != Operation::Rebase).then(|| std::fs::read_to_string(git_dir.join("MERGE_MSG")).ok()).flatten().map(|text| clean_message(&text));
    json!({ "kind": operation.command(), "message": message })
}

fn has_unmerged(root: &Path) -> Result<bool, String> {
    Ok(!run_git_ok(root, &["ls-files", "--unmerged"])?.trim().is_empty())
}

fn checked(path: &str) -> Result<(), String> {
    if is_safe_relative_path(path) {
        return Ok(());
    }
    Err(format!("路徑不合法：{path}"))
}

fn segment_json(segment: &Segment) -> Value {
    match segment {
        Segment::Plain { text, line } => json!({ "text": text, "line": line }),
        Segment::Conflict(conflict) => json!({
            "ours": conflict.ours,
            "base": conflict.base,
            "theirs": conflict.theirs,
            "oursLabel": conflict.ours_label,
            "theirsLabel": conflict.theirs_label,
            "line": conflict.line,
        }),
    }
}

/// 衝突中的檔案：{ kind: "conflict", segments: [{ text, line } | { ours, base, theirs, oursLabel, theirsLabel, line }], signature }。
/// 檔案不在工作區（一邊刪掉了）是 { kind: "conflict", isMissing: true }；簽章跟 known 一樣就只回 { unchanged: true }
#[tauri::command]
pub async fn git_conflict_view(dir: String, path: String, known: Option<String>) -> Result<Value, String> {
    checked(&path)?;
    let file = repo_root(&dir)?.join(&path);
    if !file.exists() {
        let signature = signature_of("missing");
        return Ok(super::answer_with_signature(json!({ "kind": "conflict", "isMissing": true, "segments": [] }), signature, known.as_deref()));
    }
    let text = read_text(&file)?;
    let signature = signature_of(&text);
    if known.as_deref() == Some(signature.as_str()) {
        return Ok(json!({ "unchanged": true }));
    }
    let segments: Vec<Value> = parse(&text).iter().map(segment_json).collect();
    Ok(json!({ "kind": "conflict", "isMissing": false, "segments": segments, "signature": signature }))
}

fn read_text(file: &Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("讀不到檔案：{e}"))?;
    if bytes.len() > MAX_CONFLICT_BYTES {
        return Err(format!("檔案超過 {} KB，請交給 agent 或在編輯器裡解", MAX_CONFLICT_BYTES / 1000));
    }
    String::from_utf8(bytes).map_err(|_| "這個檔案不是 UTF-8 文字，請交給 agent 或在編輯器裡解".to_string())
}

/// 解掉一個衝突區塊（index 從 0 起算，choice：ours／theirs／both）。signature 是頁面看到的那一版：
/// 檔案之後被改過（agent 也在解）就不寫，免得解錯區塊。檔案裡沒有衝突了就順手暫存（＝標記為已解決）。回傳 { remaining }
#[tauri::command]
pub async fn git_conflict_resolve(dir: String, path: String, index: usize, choice: String, signature: String) -> Result<Value, String> {
    checked(&path)?;
    let choice = Choice::from_name(&choice).ok_or_else(|| format!("不認得的選擇：{choice}"))?;
    let root = repo_root(&dir)?;
    let file = root.join(&path);
    let text = read_text(&file)?;
    if signature_of(&text) != signature {
        return Err("檔案剛剛被改過了，畫面已經更新，請再選一次".to_string());
    }
    let resolved = resolve(&text, index, choice).ok_or("找不到這個衝突區塊")?;
    std::fs::write(&file, &resolved).map_err(|e| format!("寫不進檔案：{e}"))?;
    let remaining = conflict_count(&parse(&resolved));
    if remaining == 0 {
        run_git_ok(&root, &["add", "--", &path])?;
    }
    Ok(json!({ "remaining": remaining }))
}

/// 整個檔案選一邊（side：ours＝目前的、theirs＝來源的）並暫存。那一邊沒有這個檔案（對方刪掉了）就是把它刪掉。
/// side 是 restart 時把檔案還原成剛衝突的樣子（選錯邊、想重來）：已經解好暫存的也還原得回來
#[tauri::command]
pub async fn git_conflict_take(dir: String, path: String, side: String) -> Result<(), String> {
    checked(&path)?;
    let flag = match side.as_str() {
        "ours" => "--ours",
        "theirs" => "--theirs",
        "restart" => "--merge",
        other => return Err(format!("不認得的選擇：{other}")),
    };
    let root = repo_root(&dir)?;
    if flag == "--merge" {
        return restart(&root, &path);
    }
    if run_git(&root, &["checkout", flag, "--", &path])?.code == Some(0) {
        return run_git_ok(&root, &["add", "--", &path]).map(|_| ());
    }
    run_git_ok(&root, &["rm", "-q", "--", &path]).map(|_| ())
}

/// 把檔案還原成剛衝突的樣子。兩邊都有內容的用 `checkout --merge` 重建衝突標記；
/// 一邊刪掉的沒有兩個版本可以合，改成只還原「未解決」的狀態，再把還在的那一邊的內容放回工作區
fn restart(root: &Path, path: &str) -> Result<(), String> {
    if run_git(root, &["checkout", "--merge", "--", path])?.code == Some(0) {
        return Ok(());
    }
    run_git_ok(root, &["update-index", "--unresolve", "--", path])?;
    if !has_unmerged_path(root, path)? {
        return Err("這個檔案已經沒有衝突紀錄可以還原".to_string());
    }
    let _ = ["--theirs", "--ours"].iter().any(|side| run_git(root, &["checkout", side, "--", path]).is_ok_and(|output| output.code == Some(0)));
    Ok(())
}

fn has_unmerged_path(root: &Path, path: &str) -> Result<bool, String> {
    Ok(!run_git_ok(root, &["ls-files", "--unmerged", "--", path])?.trim().is_empty())
}

/// git 的輸出：標準輸出與標準錯誤合在一起（這些指令兩邊都會印原因）
fn output_text(output: &super::GitOutput) -> String {
    [String::from_utf8_lossy(&output.stdout).trim().to_string(), output.stderr.clone()].join("\n").trim().to_string()
}

/// 衝突都解完後繼續：merge、cherry-pick、revert 用 message 提交（cherry-pick／revert 後面還排著別的 commit 就接著做）；
/// rebase 沿用原本的訊息接著重放。後面的 commit 又有衝突不算失敗，回說明讓使用者繼續解
#[tauri::command]
pub async fn git_operation_continue(dir: String, message: String) -> Result<String, String> {
    let root = repo_root(&dir)?;
    let (operation, git_dir) = operation_in(&root).ok_or("現在沒有進行到一半的合併")?;
    if has_unmerged(&root)? {
        return Err("還有衝突沒解完".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        // 不開編輯器問訊息（沒有終端機可以打）：沿用 git 準備好的
        let resume = |root: &Path| run_git(root, &["-c", "core.editor=true", operation.command(), "--continue"]);
        let output = if operation == Operation::Rebase {
            resume(&root)?
        } else {
            if message.trim().is_empty() {
                return Err("提交訊息不能是空的".to_string());
            }
            let committed = run_git(&root, &["commit", "-m", &message])?;
            if committed.code == Some(0) && git_dir.join("sequencer").exists() {
                resume(&root)?
            } else {
                committed
            }
        };
        if output.code == Some(0) {
            return Ok("已完成".to_string());
        }
        if has_unmerged(&root).unwrap_or(false) {
            return Ok("下一個 commit 也有衝突，解完再按繼續".to_string());
        }
        Err(output_text(&output))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 中止進行到一半的操作，回到開始之前的樣子
#[tauri::command]
pub async fn git_operation_abort(dir: String) -> Result<(), String> {
    let root = repo_root(&dir)?;
    let (operation, _) = operation_in(&root).ok_or("現在沒有進行到一半的合併")?;
    let output = run_git(&root, &[operation.command(), "--abort"])?;
    if output.code == Some(0) {
        return Ok(());
    }
    Err(output_text(&output))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_CONFLICTS: &str = "top\n<<<<<<< HEAD\nmine 1\n=======\ntheirs 1\n>>>>>>> feature/x\nmiddle\n<<<<<<< HEAD\nmine 2\n=======\n>>>>>>> feature/x\nbottom\n";

    #[test]
    fn rebase_wins_over_the_cherry_pick_mark_it_leaves() {
        assert_eq!(operation_of(|name| name == "MERGE_HEAD"), Some(Operation::Merge));
        assert_eq!(operation_of(|name| name == "rebase-apply"), Some(Operation::Rebase));
        assert_eq!(operation_of(|name| matches!(name, "rebase-merge" | "CHERRY_PICK_HEAD")), Some(Operation::Rebase));
        assert_eq!(operation_of(|name| name == "CHERRY_PICK_HEAD"), Some(Operation::CherryPick));
        assert_eq!(operation_of(|name| name == "REVERT_HEAD"), Some(Operation::Revert));
        assert_eq!(operation_of(|_| false), None);
    }

    #[test]
    fn message_drops_comment_lines() {
        assert_eq!(clean_message("Merge branch 'x' into y\n\n# Conflicts:\n#\ta.txt\n"), "Merge branch 'x' into y");
    }

    #[test]
    fn splits_plain_text_and_conflicts_with_labels_and_line_numbers() {
        let segments = parse(TWO_CONFLICTS);
        assert_eq!(conflict_count(&segments), 2);
        assert_eq!(segments[0], Segment::Plain { text: "top\n".into(), line: 1 });
        let Segment::Conflict(first) = &segments[1] else { panic!("第二段應該是衝突") };
        assert_eq!((first.ours.as_str(), first.theirs.as_str(), first.line), ("mine 1\n", "theirs 1\n", 2));
        assert_eq!((first.ours_label.as_str(), first.theirs_label.as_str(), &first.base), ("HEAD", "feature/x", &None));
        assert_eq!(segments[2], Segment::Plain { text: "middle\n".into(), line: 7 });
        let Segment::Conflict(second) = &segments[3] else { panic!("第四段應該是衝突") };
        assert_eq!((second.ours.as_str(), second.theirs.as_str(), second.line), ("mine 2\n", "", 8));
        assert_eq!(segments[4], Segment::Plain { text: "bottom\n".into(), line: 12 });
    }

    #[test]
    fn diff3_base_is_kept_apart_and_separator_lookalikes_stay_in_the_text() {
        let text = "<<<<<<< HEAD\na\n||||||| base\n=======x\no\n=======\nb\n>>>>>>> other\n";
        let segments = parse(text);
        let Segment::Conflict(conflict) = &segments[0] else { panic!("應該是衝突") };
        assert_eq!((conflict.ours.as_str(), conflict.base.as_deref(), conflict.theirs.as_str()), ("a\n", Some("=======x\no\n"), "b\n"));
    }

    #[test]
    fn resolving_one_block_leaves_the_others_untouched() {
        let ours = resolve(TWO_CONFLICTS, 0, Choice::Ours).unwrap();
        assert_eq!(ours, "top\nmine 1\nmiddle\n<<<<<<< HEAD\nmine 2\n=======\n>>>>>>> feature/x\nbottom\n");
        assert_eq!(resolve(&ours, 0, Choice::Theirs).unwrap(), "top\nmine 1\nmiddle\nbottom\n");
        assert_eq!(resolve(TWO_CONFLICTS, 0, Choice::Both).unwrap().lines().take(3).collect::<Vec<_>>(), ["top", "mine 1", "theirs 1"]);
        assert_eq!(resolve(TWO_CONFLICTS, 2, Choice::Ours), None);
    }

    #[test]
    fn crlf_endings_survive_and_unfinished_blocks_are_plain_text() {
        let text = "a\r\n<<<<<<< HEAD\r\nx\r\n=======\r\ny\r\n>>>>>>> b\r\nz\r\n";
        assert_eq!(resolve(text, 0, Choice::Theirs).unwrap(), "a\r\ny\r\nz\r\n");
        let unfinished = "a\n<<<<<<< HEAD\nx\n";
        assert_eq!(parse(unfinished), vec![Segment::Plain { text: unfinished.into(), line: 1 }]);
    }

    #[test]
    fn merge_conflict_is_resolved_and_continued_in_a_real_repo() {
        let Some(root) = repo_with_conflict() else { return };
        assert_eq!(operation_in(&root).map(|(operation, _)| operation), Some(Operation::Merge));
        assert!(has_unmerged(&root).unwrap());
        let file = root.join("a.txt");
        let resolved = resolve(&std::fs::read_to_string(&file).unwrap(), 0, Choice::Both).unwrap();
        std::fs::write(&file, resolved).unwrap();
        run_git_ok(&root, &["add", "--", "a.txt"]).unwrap();
        assert!(!has_unmerged(&root).unwrap());
        assert!(run_git(&root, &["commit", "-m", "merged"]).unwrap().code == Some(0));
        assert_eq!(operation_in(&root).map(|(operation, _)| operation), None);
        assert_eq!(std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n"), "main\nside\n");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn restart_brings_back_the_conflict_after_it_was_resolved() {
        let Some(root) = repo_with_conflict() else { return };
        run_git_ok(&root, &["checkout", "--ours", "--", "a.txt"]).unwrap();
        run_git_ok(&root, &["add", "--", "a.txt"]).unwrap();
        assert!(!has_unmerged(&root).unwrap());
        restart(&root, "a.txt").unwrap();
        assert!(has_unmerged(&root).unwrap());
        assert_eq!(conflict_count(&parse(&std::fs::read_to_string(root.join("a.txt")).unwrap())), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    /// 一個合併到一半、a.txt 有衝突的 repo；機器上沒有 git 就回 None（測試略過）
    fn repo_with_conflict() -> Option<PathBuf> {
        let root = std::env::temp_dir().join(format!("pa-conflict-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).ok()?;
        let git = |args: &[&str]| run_git(&root, args).ok().filter(|output| output.code == Some(0));
        git(&["init", "-q", "-b", "main"])?;
        git(&["config", "user.email", "test@example.com"])?;
        git(&["config", "user.name", "test"])?;
        let commit = |text: &str, message: &str| {
            std::fs::write(root.join("a.txt"), text).ok()?;
            git(&["add", "a.txt"])?;
            git(&["commit", "-q", "-m", message])
        };
        commit("base\n", "base")?;
        git(&["checkout", "-q", "-b", "side"])?;
        commit("side\n", "side")?;
        git(&["checkout", "-q", "main"])?;
        commit("main\n", "main")?;
        // 有衝突時 merge 的結束碼不是 0：這裡就是要它衝突
        run_git(&root, &["merge", "side"]).ok()?;
        Some(root)
    }
}
