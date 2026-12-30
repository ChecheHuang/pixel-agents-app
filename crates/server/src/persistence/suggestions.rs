//! 「新增資料夾」的建議清單：`directorySuggestions.ts`。從對話紀錄找出最近用過的工作資料夾。
//! 會掃 `~/.claude/projects`（可能好幾百 MB）：只在 `spawn_blocking` 裡呼叫，而且
//! - 每個專案資料夾只 stat 對話紀錄（不讀內容），最多讀 [`DIRECTORY_SUGGESTION_FILES_PER_SESSION_DIR`] 個檔的開頭
//!   [`DIRECTORY_SUGGESTION_HEAD_BYTES`] 位元組；
//! - 先讀最新的、跳過空檔（TS 照目錄順序讀，空檔也算一次）；
//! - 結果快取在程序裡：找到的 cwd 永遠有效（專案資料夾的名字就是 cwd 編出來的），找不到的記住「當時最新的修改時間與檔數」，
//!   沒有新的對話紀錄就不再重讀。

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use crate::core::constants::{
    DIRECTORY_SUGGESTION_FILES_PER_SESSION_DIR, DIRECTORY_SUGGESTION_HEAD_BYTES, DIRECTORY_SUGGESTION_LIMIT,
};
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;

use super::directories::{directory_key, resolve_path, DirectoryKey};

/// 對話紀錄的副檔名（TS 用提供者的 `sessionFilePattern` `*.jsonl`；Rust 的提供者介面沒有這個欄位）。
pub const TRANSCRIPT_SUFFIX: &str = ".jsonl";

#[derive(Clone, Copy)]
pub struct CollectSuggestions<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    /// 已經在清單裡的資料夾（不重複建議）。
    pub existing: &'a [String],
}

/// 一個專案資料夾讀出來的結果。
#[derive(Debug, Clone, PartialEq)]
enum Recovered {
    Found(String),
    /// 讀過、沒找到：記下當時的檔數與最新修改時間，有新檔或被寫過才重讀。
    Missing { files: usize, newest: Option<SystemTime> },
}

fn cache() -> &'static Mutex<HashMap<PathBuf, Recovered>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Recovered>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone)]
struct TranscriptStat {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

/// 用過、還不是資料夾的工作資料夾，最近用過的在前，最多 [`DIRECTORY_SUGGESTION_LIMIT`] 個。
/// 任何讀不到的情況都只是「沒有建議」。
pub fn collect_directory_suggestions(request: CollectSuggestions<'_>) -> Vec<String> {
    let home = request.paths.home();
    let key = |raw: &str| directory_key(DirectoryKey { raw, home });
    let known: std::collections::HashSet<String> = request.existing.iter().map(|path| key(path)).collect();
    // 以正規化路徑當 key（`/p` 與 `/p/` 是同一個）；值是要顯示的路徑與最近一次用的時間。
    let mut by_key: indexmap::IndexMap<String, (String, Option<SystemTime>)> = indexmap::IndexMap::new();
    let session_dirs = request.provider.all_session_roots().into_iter().flat_map(|root| subdirectories(&root));
    for session_dir in session_dirs {
        let Some((cwd, last_active)) = recover_working_directory(&session_dir) else { continue };
        let resolved = resolve_path(&cwd);
        let path_key = key(&resolved);
        if known.contains(&path_key) {
            continue;
        }
        if let Some(existing) = by_key.get_mut(&path_key) {
            // 改過名的資料夾會留下兩種寫法；建議的新舊以比較新的那個為準。
            existing.1 = existing.1.max(last_active);
            continue;
        }
        // 資料夾可能早就被刪掉或改名；建議它只會在存檔時被拒絕。
        if !Path::new(&resolved).is_dir() {
            continue;
        }
        by_key.insert(path_key, (resolved, last_active));
    }
    let mut entries: Vec<(String, Option<SystemTime>)> = by_key.into_values().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    entries.into_iter().take(DIRECTORY_SUGGESTION_LIMIT).map(|(path, _)| path).collect()
}

fn subdirectories(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

fn transcripts_in(dir: &Path) -> Vec<TranscriptStat> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(TRANSCRIPT_SUFFIX))
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            Some(TranscriptStat { path: entry.path(), size: meta.len(), modified: meta.modified().ok() })
        })
        .collect()
}

/// 這個專案資料夾的 cwd 與最近一次用的時間（所有對話紀錄裡最新的修改時間）。
fn recover_working_directory(session_dir: &Path) -> Option<(String, Option<SystemTime>)> {
    let transcripts = transcripts_in(session_dir);
    let newest = transcripts.iter().filter_map(|t| t.modified).max();
    let cached = cache().lock().ok().and_then(|cache| cache.get(session_dir).cloned());
    let recovered = match cached {
        Some(Recovered::Found(cwd)) => Recovered::Found(cwd),
        Some(missing @ Recovered::Missing { .. }) if missing == (Recovered::Missing { files: transcripts.len(), newest }) => missing,
        _ => {
            let fresh = read_cwd_from(transcripts.clone())
                .map_or(Recovered::Missing { files: transcripts.len(), newest }, Recovered::Found);
            if let Ok(mut cache) = cache().lock() {
                cache.insert(session_dir.to_path_buf(), fresh.clone());
            }
            fresh
        }
    };
    match recovered {
        Recovered::Found(cwd) => Some((cwd, newest)),
        Recovered::Missing { .. } => None,
    }
}

/// 最新的幾個非空對話紀錄，第一個讀得出 cwd 的為準。
fn read_cwd_from(mut transcripts: Vec<TranscriptStat>) -> Option<String> {
    transcripts.sort_by_key(|transcript| std::cmp::Reverse(transcript.modified));
    transcripts
        .iter()
        .filter(|t| t.size > 0)
        .take(DIRECTORY_SUGGESTION_FILES_PER_SESSION_DIR)
        .find_map(|t| read_working_directory(&t.path))
}

/// 讀檔頭，回傳第一個有 `cwd` 的紀錄的 cwd。
fn read_working_directory(transcript: &Path) -> Option<String> {
    let mut head = Vec::new();
    let file = std::fs::File::open(transcript).ok()?;
    file.take(DIRECTORY_SUGGESTION_HEAD_BYTES).read_to_end(&mut head).ok()?;
    cwd_from_head(HeadBytes { bytes: &head, is_truncated: head.len() as u64 == DIRECTORY_SUGGESTION_HEAD_BYTES })
}

/// 檔頭的內容；讀滿緩衝區時最後一行幾乎一定被切斷。
#[derive(Debug, Clone, Copy)]
struct HeadBytes<'a> {
    bytes: &'a [u8],
    is_truncated: bool,
}

/// 純函式：逐行解析，壞掉的行（對話紀錄是一邊寫一邊附加的，寫到一半很正常）跳過。
fn cwd_from_head(head: HeadBytes<'_>) -> Option<String> {
    let text = String::from_utf8_lossy(head.bytes);
    let lines: Vec<&str> = text.split('\n').collect();
    let complete = if head.is_truncated { &lines[..lines.len().saturating_sub(1)] } else { &lines[..] };
    complete
        .iter()
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find_map(|record| record.get("cwd").and_then(|cwd| cwd.as_str()).filter(|cwd| !cwd.is_empty()).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::test_provider::DiskProvider;
    use std::time::Duration;

    struct Fixture {
        home: tempfile::TempDir,
        paths: AppPaths,
        provider: DiskProvider,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let paths = AppPaths::new(home.path().to_path_buf());
        let root = home.path().join("projects");
        std::fs::create_dir_all(&root).expect("建得了資料夾");
        Fixture { provider: DiskProvider::with_roots(vec![root]), paths, home }
    }

    fn project(fx: &Fixture, name: &str) -> PathBuf {
        let dir = fx.home.path().join(name);
        std::fs::create_dir_all(&dir).expect("建得了資料夾");
        dir
    }

    /// 在 `session` 專案資料夾寫一個對話紀錄，修改時間設成 `age_secs` 秒前。
    fn transcript(fx: &Fixture, spec: (&str, &str, &str, u64)) {
        let (session, file, content, age_secs) = spec;
        let dir = fx.provider.roots[0].join(session);
        std::fs::create_dir_all(&dir).expect("建得了資料夾");
        let path = dir.join(file);
        std::fs::write(&path, content).expect("寫得進去");
        let modified = SystemTime::now() - Duration::from_secs(age_secs);
        std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(modified)).expect("設得了時間");
    }

    fn cwd_line(path: &Path) -> String {
        format!("{}\n", serde_json::json!({ "type": "user", "cwd": path.to_string_lossy() }))
    }

    fn collect(fx: &Fixture, existing: &[String]) -> Vec<String> {
        collect_directory_suggestions(CollectSuggestions { paths: &fx.paths, provider: &fx.provider, existing })
    }

    fn shown(path: &Path) -> String {
        resolve_path(&path.to_string_lossy())
    }

    #[test]
    fn suggests_worked_in_directories_newest_first_without_known_or_deleted_ones() {
        let fx = fixture();
        let (alpha, beta, known) = (project(&fx, "alpha"), project(&fx, "beta"), project(&fx, "known"));
        transcript(&fx, ("s-alpha", "a.jsonl", &cwd_line(&alpha), 300));
        transcript(&fx, ("s-beta", "b.jsonl", &cwd_line(&beta), 10));
        transcript(&fx, ("s-known", "k.jsonl", &cwd_line(&known), 5));
        transcript(&fx, ("s-gone", "g.jsonl", &cwd_line(&fx.home.path().join("gone")), 1));
        let suggestions = collect(&fx, &[format!("{}{}", known.display(), std::path::MAIN_SEPARATOR)]);
        assert_eq!(suggestions, vec![shown(&beta), shown(&alpha)]);
    }

    #[test]
    fn two_session_dirs_for_one_directory_are_one_suggestion_at_the_newest_time() {
        let fx = fixture();
        let (alpha, beta) = (project(&fx, "alpha"), project(&fx, "beta"));
        transcript(&fx, ("old-spelling", "a.jsonl", &cwd_line(&alpha), 500));
        transcript(&fx, ("s-beta", "b.jsonl", &cwd_line(&beta), 100));
        transcript(&fx, ("new-spelling", "a2.jsonl", &cwd_line(&alpha.join(".")), 5));
        assert_eq!(collect(&fx, &[]), vec![shown(&alpha), shown(&beta)]);
    }

    #[test]
    fn broken_and_empty_transcripts_are_skipped_and_a_later_cwd_is_found() {
        let fx = fixture();
        let alpha = project(&fx, "alpha");
        transcript(&fx, ("s", "empty.jsonl", "", 1));
        transcript(&fx, ("s", "half.jsonl", &format!("{{\"type\":\nnot json\n{{\"cwd\":\"\"}}\n{}", cwd_line(&alpha)), 50));
        transcript(&fx, ("s", "notes.txt", &cwd_line(&project(&fx, "other")), 0));
        assert_eq!(collect(&fx, &[]), vec![shown(&alpha)]);
    }

    #[test]
    fn a_session_dir_without_a_cwd_is_remembered_until_a_new_transcript_arrives() {
        let fx = fixture();
        let alpha = project(&fx, "alpha");
        transcript(&fx, ("s", "a.jsonl", "{\"type\":\"summary\"}\n", 100));
        assert!(collect(&fx, &[]).is_empty());
        let session_dir = fx.provider.roots[0].join("s");
        assert!(matches!(cache().lock().expect("鎖得到").get(&session_dir), Some(Recovered::Missing { files: 1, .. })));
        transcript(&fx, ("s", "b.jsonl", &cwd_line(&alpha), 1));
        assert_eq!(collect(&fx, &[]), vec![shown(&alpha)]);
        assert!(matches!(cache().lock().expect("鎖得到").get(&session_dir), Some(Recovered::Found(_))));
    }

    #[test]
    fn a_truncated_head_drops_its_cut_last_line() {
        let cut = HeadBytes { bytes: b"{\"x\":1}\n{\"cwd\":\"/a\"}", is_truncated: true };
        assert_eq!(cwd_from_head(cut), None);
        let whole = HeadBytes { is_truncated: false, ..cut };
        assert_eq!(cwd_from_head(whole), Some("/a".into()));
    }

    #[test]
    fn no_roots_no_suggestions() {
        let fx = Fixture { provider: DiskProvider::with_roots(vec![]), ..fixture() };
        assert!(collect(&fx, &[]).is_empty());
    }
}
