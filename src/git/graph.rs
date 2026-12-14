//! Git Graph 的線排版（純計算，不啟動 git）：給一批 commit（新到舊、子在父前面），算出每一列要畫哪些線。
//!
//! 「lanes」是各條線接下來預期出現的 commit hash（None＝空線）。每排完一列就更新 lanes，
//! 分頁載入時把上一批留下的 lanes 帶進來，就能接著排。

/// 一個 commit 要畫的線
#[derive(Debug, Clone, PartialEq)]
pub struct LaidRow {
    /// 這個 commit 的圓點落在第幾條線
    pub index: usize,
    /// 圓點上方有沒有線接進來（有子 commit 指向它）
    pub has_above: bool,
    /// 其他也在等這個 commit 的線：畫斜線匯進來
    pub merges: Vec<usize>,
    /// 沒碰到這個 commit、整列直直穿過去的線
    pub passing: Vec<usize>,
    /// 往下連到父 commit 的線（終點所在的線）
    pub links: Vec<usize>,
    /// 這一列用到幾條線（決定圖譜欄要多寬）
    pub width: usize,
}

pub type Lanes = Vec<Option<String>>;

fn first_free(lanes: &[Option<String>]) -> usize {
    lanes.iter().position(Option::is_none).unwrap_or(lanes.len())
}

/// 排一個 commit，回傳這一列與下一列的 lanes。
/// 這個 commit 若已經在某條線上就落在那條線，否則（分支尖端）開新線；
/// 多條線都在等它就全部收進來；第一個父 commit 沿用同一條線，其餘父 commit 各開一條線或接到已存在的線
pub fn layout_commit(lanes: &[Option<String>], hash: &str, parents: &[String]) -> (LaidRow, Lanes) {
    let known = lanes.iter().position(|lane| lane.as_deref() == Some(hash));
    let index = known.unwrap_or_else(|| first_free(lanes));
    let mut after: Lanes = lanes.iter().map(|lane| if lane.as_deref() == Some(hash) { None } else { lane.clone() }).collect();
    if after.len() <= index {
        after.resize(index + 1, None);
    }
    let links: Vec<usize> = parents
        .iter()
        .enumerate()
        .map(|(order, parent)| {
            if let Some(existing) = after.iter().position(|lane| lane.as_deref() == Some(parent.as_str())) {
                return existing;
            }
            let lane = if order == 0 { index } else { first_free(&after) };
            if after.len() <= lane {
                after.resize(lane + 1, None);
            }
            after[lane] = Some(parent.clone());
            lane
        })
        .collect();
    while after.last().is_some_and(Option::is_none) {
        after.pop();
    }
    let merges = lanes
        .iter()
        .enumerate()
        .filter(|(lane, value)| value.as_deref() == Some(hash) && *lane != index)
        .map(|(lane, _)| lane)
        .collect();
    let passing = lanes
        .iter()
        .enumerate()
        .filter(|(lane, value)| value.as_deref().is_some_and(|other| other != hash) && after.get(*lane) == Some(value))
        .map(|(lane, _)| lane)
        .collect();
    let row = LaidRow {
        index,
        has_above: known.is_some(),
        merges,
        passing,
        links,
        width: lanes.len().max(after.len()).max(index + 1),
    };
    (row, after)
}

/// 一批 commit 排成圖；commits 是 (hash, 父 commit 們)
pub fn layout_graph(commits: &[(String, Vec<String>)], lanes: Lanes) -> (Vec<LaidRow>, Lanes) {
    commits.iter().fold((Vec::with_capacity(commits.len()), lanes), |(mut rows, lanes), (hash, parents)| {
        let (row, next) = layout_commit(&lanes, hash, parents);
        rows.push(row);
        (rows, next)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(hash: &str, parents: &[&str]) -> (String, Vec<String>) {
        (hash.to_string(), parents.iter().map(|p| p.to_string()).collect())
    }

    #[test]
    fn merge_commit_with_two_branches() {
        // M 合併 A、B；A、B 的父都是 R
        let commits = vec![commit("M", &["A", "B"]), commit("A", &["R"]), commit("B", &["R"]), commit("R", &[])];
        let (rows, lanes) = layout_graph(&commits, vec![]);
        assert_eq!(rows.iter().map(|row| row.index).collect::<Vec<_>>(), vec![0, 0, 1, 0]);
        assert_eq!(rows[0].links, vec![0, 1]);
        assert!(!rows[0].has_above);
        assert_eq!(rows[1].passing, vec![1]);
        assert_eq!(rows[2].links, vec![0]);
        assert!(lanes.is_empty());
    }

    #[test]
    fn two_tips_with_the_same_parent_share_the_parent_lane() {
        let commits = vec![commit("X", &["P"]), commit("Y", &["P"]), commit("P", &[])];
        let (rows, _) = layout_graph(&commits, vec![]);
        assert_eq!(rows[1].index, 1);
        assert_eq!(rows[1].links, vec![0]);
        assert!(rows[2].merges.is_empty());
    }

    #[test]
    fn lanes_waiting_for_the_same_commit_merge_into_it() {
        // 兩條線都在等 P：P 落在第一條，第二條斜線匯進來
        let lanes = vec![Some("P".to_string()), Some("P".to_string())];
        let (row, after) = layout_commit(&lanes, "P", &[]);
        assert_eq!((row.index, row.merges.clone(), row.has_above), (0, vec![1], true));
        assert!(after.is_empty());
    }

    #[test]
    fn paging_in_two_batches_equals_one_batch() {
        let commits: Vec<_> = (0..40)
            .map(|n| {
                let parents: Vec<String> = match n {
                    39 => vec![],
                    n if n % 7 == 3 => vec![format!("c{}", n + 1), format!("c{}", (n + 5).min(39))],
                    n => vec![format!("c{}", n + 1)],
                };
                (format!("c{n}"), parents)
            })
            .collect();
        let (all_rows, all_lanes) = layout_graph(&commits, vec![]);
        let (first_rows, middle) = layout_graph(&commits[..17], vec![]);
        let (second_rows, end) = layout_graph(&commits[17..], middle);
        assert_eq!([first_rows, second_rows].concat(), all_rows);
        assert_eq!(end, all_lanes);
    }

    #[test]
    fn width_covers_every_lane_in_use() {
        let commits = vec![commit("a", &["z"]), commit("b", &["z"]), commit("c", &["z"])];
        // a、b、c 都是分支尖端，z 同時被三條線等著 → 但連到同一條線，所以只佔 2 條
        let (rows, _) = layout_graph(&commits, vec![]);
        assert!(rows.iter().all(|row| row.width >= row.index + 1));
    }
}
