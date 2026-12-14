//! 把 unified diff 整理成「左舊右新」並排的列，並把沒改的行折疊起來（純計算，不啟動 git）。
//! 前端只負責畫：大檔案的整份 diff 不用再傳進頁面、在 JS 裡一行行解析，折疊起來的隱藏行點開才來要。

use serde_json::{json, Value};

/// 改動前後各留幾行沒改的 context；其餘收成「N 條隱藏行」
pub const CONTEXT_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Context,
    Add,
    Del,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Context => "context",
            Kind::Add => "add",
            Kind::Del => "del",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Side {
    pub no: usize,
    pub text: String,
    pub kind: Kind,
}

/// 並排的一列；沒有對應內容的那一側是 None
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub left: Option<Side>,
    pub right: Option<Side>,
    /// 是不是「一段改動的第一列」：前端的「上一處／下一處變更」要跳到這裡
    pub is_change_start: bool,
}

impl Row {
    fn is_context(&self) -> bool {
        self.left.as_ref().is_some_and(|side| side.kind == Kind::Context)
    }
}

/// 折疊後的一項：直接顯示的列，或收起來的一段（id 是這段第一列在全部列中的位置，重讀後同一處還認得出來）
#[derive(Debug, PartialEq)]
pub enum Item {
    Shown(usize),
    Fold { id: usize, len: usize },
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    // @@ -舊起始[,行數] +新起始[,行數] @@
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(' ')?;
    let new = rest.strip_prefix('+')?.split_once(' ')?.0;
    let start = |range: &str| range.split(',').next()?.parse::<usize>().ok();
    Some((start(old)?, start(new)?))
}

/// 一段連續的刪除與新增一一對齊成並排的列，多出來的那側留空
fn pair_changes(dels: Vec<Side>, adds: Vec<Side>) -> Vec<Row> {
    let count = dels.len().max(adds.len());
    let mut dels = dels.into_iter();
    let mut adds = adds.into_iter();
    (0..count).map(|_| Row { left: dels.next(), right: adds.next(), is_change_start: false }).collect()
}

/// 解析 unified diff。沒有 `@@`（二進位檔、只改權限）回空
pub fn parse_side_by_side(text: &str) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let (mut dels, mut adds): (Vec<Side>, Vec<Side>) = (Vec::new(), Vec::new());
    let (mut old_no, mut new_no) = (0usize, 0usize);
    let mut in_hunk = false;
    let flush = |rows: &mut Vec<Row>, dels: &mut Vec<Side>, adds: &mut Vec<Side>| {
        rows.extend(pair_changes(std::mem::take(dels), std::mem::take(adds)));
    };
    for line in text.lines() {
        if let Some((old, new)) = parse_hunk_header(line) {
            flush(&mut rows, &mut dels, &mut adds);
            (old_no, new_no, in_hunk) = (old, new, true);
        } else if !in_hunk {
            continue;
        } else if let Some(deleted) = line.strip_prefix('-') {
            dels.push(Side { no: old_no, text: deleted.to_string(), kind: Kind::Del });
            old_no += 1;
        } else if let Some(added) = line.strip_prefix('+') {
            adds.push(Side { no: new_no, text: added.to_string(), kind: Kind::Add });
            new_no += 1;
        } else if let Some(context) = line.strip_prefix(' ') {
            flush(&mut rows, &mut dels, &mut adds);
            rows.push(Row {
                left: Some(Side { no: old_no, text: context.to_string(), kind: Kind::Context }),
                right: Some(Side { no: new_no, text: context.to_string(), kind: Kind::Context }),
                is_change_start: false,
            });
            old_no += 1;
            new_no += 1;
        }
        // 其餘（「\ No newline at end of file」）不顯示
    }
    flush(&mut rows, &mut dels, &mut adds);
    mark_change_starts(&mut rows);
    rows
}

fn mark_change_starts(rows: &mut [Row]) {
    let mut previous_is_change = false;
    for row in rows.iter_mut() {
        let is_change = !row.is_context();
        row.is_change_start = is_change && !previous_is_change;
        previous_is_change = is_change;
    }
}

/// 新增、刪除各幾行
pub fn diff_stats(rows: &[Row]) -> (usize, usize) {
    let added = rows.iter().filter(|row| row.right.as_ref().is_some_and(|side| side.kind == Kind::Add)).count();
    let removed = rows.iter().filter(|row| row.left.as_ref().is_some_and(|side| side.kind == Kind::Del)).count();
    (added, removed)
}

/// 把連續沒改的列收成一段：開頭那段只留靠近改動的那端、結尾那段只留靠近改動的那端，中間的兩端都留；
/// 隱藏不到 2 行就不收（收起來的按鈕比內容還佔位）
pub fn fold_rows(rows: &[Row], context: usize) -> Vec<Item> {
    // 先切成「連續沒改」與「有改」的區段：(起點, 長度, 是不是沒改)
    let mut segments: Vec<(usize, usize, bool)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let is_context = row.is_context();
        match segments.last_mut() {
            Some((_, len, kind)) if *kind == is_context => *len += 1,
            _ => segments.push((index, 1, is_context)),
        }
    }
    let last = segments.len().saturating_sub(1);
    segments
        .iter()
        .enumerate()
        .flat_map(|(position, &(start, len, is_context))| {
            if !is_context {
                return (start..start + len).map(Item::Shown).collect::<Vec<_>>();
            }
            let head = if position == 0 { 0 } else { context };
            let tail = if position == last { 0 } else { context };
            let hidden = len.saturating_sub(head + tail);
            if hidden < 2 {
                return (start..start + len).map(Item::Shown).collect();
            }
            (start..start + head)
                .map(Item::Shown)
                .chain(std::iter::once(Item::Fold { id: start + head, len: hidden }))
                .chain((start + len - tail..start + len).map(Item::Shown))
                .collect()
        })
        .collect()
}

/// 收起來的那一段（id 對得上才有）要展開時回傳的列
pub fn fold_range(rows: &[Row], context: usize, id: usize) -> Option<&[Row]> {
    fold_rows(rows, context).into_iter().find_map(|item| match item {
        Item::Fold { id: fold_id, len } if fold_id == id => rows.get(id..id + len),
        _ => None,
    })
}

fn side_json(side: &Option<Side>) -> Value {
    side.as_ref().map_or(Value::Null, |side| json!({ "no": side.no, "text": side.text, "kind": side.kind.name() }))
}

pub fn row_json(row: &Row) -> Value {
    json!({ "left": side_json(&row.left), "right": side_json(&row.right), "isChangeStart": row.is_change_start })
}

/// 回給前端畫的內容：
/// - `{ kind: "empty" }`：沒有差異；`{ kind: "raw", text }`：沒有 @@（二進位檔、只改權限），顯示 git 的原文
/// - `{ kind: "rows", items, added, removed, note? }`：items 是 `{ row }` 或 `{ fold: { id, len } }`；
///   note 是 diff 被截斷時結尾的那行說明
pub fn view_json(diff: &str) -> Value {
    if diff.trim().is_empty() {
        return json!({ "kind": "empty" });
    }
    let rows = parse_side_by_side(diff);
    if rows.is_empty() {
        return json!({ "kind": "raw", "text": diff });
    }
    let (added, removed) = diff_stats(&rows);
    let items: Vec<Value> = fold_rows(&rows, CONTEXT_LINES)
        .into_iter()
        .map(|item| match item {
            Item::Shown(index) => json!({ "row": row_json(&rows[index]) }),
            Item::Fold { id, len } => json!({ "fold": { "id": id, "len": len } }),
        })
        .collect();
    // git/mod.rs 截斷過長的 diff 時會在最後一行加「… 內容太長」
    let note = diff.trim_end().lines().last().filter(|line| line.starts_with("… "));
    json!({ "kind": "rows", "items": items, "added": added, "removed": removed, "note": note })
}

/// 展開某一段隱藏行：回傳那一段的列
pub fn fold_json(diff: &str, id: usize) -> Value {
    let rows = parse_side_by_side(diff);
    json!(fold_range(&rows, CONTEXT_LINES, id).map(|slice| slice.iter().map(row_json).collect::<Vec<_>>()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,7 +1,8 @@\n a\n-b\n+B\n+B2\n c\n d\n-e\n f\n";

    #[test]
    fn pairs_changes_and_counts_stats() {
        let rows = parse_side_by_side(SAMPLE);
        assert_eq!(rows.len(), 7);
        assert_eq!(diff_stats(&rows), (2, 2));
        // 第二列：b 對 B；第三列：只有右邊的 B2
        assert_eq!(rows[1].left.as_ref().unwrap().text, "b");
        assert_eq!(rows[1].right.as_ref().unwrap().text, "B");
        assert!(rows[2].left.is_none());
        assert_eq!(rows[2].right.as_ref().unwrap().no, 3);
        // 行號：舊檔 c 是第 3 行、新檔 c 是第 4 行
        assert_eq!((rows[3].left.as_ref().unwrap().no, rows[3].right.as_ref().unwrap().no), (3, 4));
    }

    #[test]
    fn marks_the_first_row_of_each_change_block() {
        let starts: Vec<bool> = parse_side_by_side(SAMPLE).iter().map(|row| row.is_change_start).collect();
        assert_eq!(starts, vec![false, true, false, false, false, true, false]);
    }

    #[test]
    fn no_hunk_means_no_rows() {
        assert!(parse_side_by_side("Binary files a/x and b/x differ\n").is_empty());
        assert!(parse_side_by_side("").is_empty());
    }

    fn numbered_diff(total: usize, changed: &[usize]) -> String {
        let mut text = format!("@@ -1,{total} +1,{total} @@\n");
        (1..=total).for_each(|n| {
            if changed.contains(&n) {
                text.push_str(&format!("-line {n}\n+LINE {n}\n"));
            } else {
                text.push_str(&format!(" line {n}\n"));
            }
        });
        text
    }

    #[test]
    fn folds_long_unchanged_stretches_but_keeps_context() {
        // 40 行，第 5 行與第 30 行有改：和前端舊版（JS）的結果一致
        let rows = parse_side_by_side(&numbered_diff(40, &[5, 30]));
        let folds: Vec<(usize, usize)> = fold_rows(&rows, CONTEXT_LINES).iter().filter_map(|item| match item {
            Item::Fold { id, len } => Some((*id, *len)),
            _ => None,
        }).collect();
        // 開頭只有 4 行沒改（第 1～4 行），留靠近改動的 3 行，隱藏 1 行 → 不收；中間 24 行收；結尾 10 行留 3 行、隱藏 7 行
        assert_eq!(folds, vec![(8, 18), (33, 7)]);
    }

    #[test]
    fn fold_range_returns_exactly_the_hidden_rows() {
        let rows = parse_side_by_side(&numbered_diff(40, &[5, 30]));
        let hidden = fold_range(&rows, CONTEXT_LINES, 8).unwrap();
        assert_eq!(hidden.len(), 18);
        assert_eq!(hidden[0].left.as_ref().unwrap().text, "line 9");
        assert!(fold_range(&rows, CONTEXT_LINES, 999).is_none());
    }

    #[test]
    fn view_json_covers_empty_raw_and_rows() {
        assert_eq!(view_json("  \n")["kind"], "empty");
        assert_eq!(view_json("Binary files differ\n")["kind"], "raw");
        let view = view_json(SAMPLE);
        assert_eq!((view["kind"].clone(), view["added"].clone(), view["removed"].clone()), ("rows".into(), 2.into(), 2.into()));
        assert!(view["note"].is_null());
        let truncated = format!("{SAMPLE}\n… 內容太長，只顯示前 1000 KB");
        assert_eq!(view_json(&truncated)["note"], "… 內容太長，只顯示前 1000 KB");
    }

    #[test]
    fn short_diffs_are_not_folded() {
        let rows = parse_side_by_side(SAMPLE);
        assert!(fold_rows(&rows, CONTEXT_LINES).iter().all(|item| matches!(item, Item::Shown(_))));
    }
}
