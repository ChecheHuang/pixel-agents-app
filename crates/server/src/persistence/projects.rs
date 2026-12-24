//! 資料夾面板的資料（工坊專用，Node 版沒有）：自動偵測 git repo、從清單藏起來的 repo、每個資料夾最後一次開 agent 的時間。
//!
//! 使用者的選擇（上層資料夾、藏起來的）存在 config.json 的額外欄位，經過 [`PixelAgentsConfig::raw`] 原樣保留；
//! 掃描結果是快取，另外存 `detected-projects.json`，列清單時只讀這個小檔。最近使用存 `directory-usage.json`：每次開 agent 都要寫，
//! 不跟使用者的設定放在一起。
//! 掃描會走訪資料夾，只能在 `spawn_blocking` 裡做（見 `client::projects`）。

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value};

use crate::core::paths::AppPaths;

use super::config::{read_config, write_config, PixelAgentsConfig};
use super::directories::{directory_key, validate_directory_path, DirectoryKey, ExpandTilde};
use super::json_file::{read_json_file, write_json_atomic};

const KEY_ROOTS: &str = "projectRoots";
const KEY_HIDDEN: &str = "hiddenProjects";
const DETECTED_FILE_NAME: &str = "detected-projects.json";
const USAGE_FILE_NAME: &str = "directory-usage.json";
/// 最近使用只留最新的這麼多筆：每段「新對話」、每個獨立分支都是一個新資料夾，不能一直長。
const MAX_USAGE_ENTRIES: usize = 200;

/// 上層資料夾往下最多找幾層（跟 VS Code 的 Project Manager 預設一樣）。
const MAX_DEPTH: usize = 4;
/// 設到很大的資料夾（例如整顆磁碟）時的上限，免得清單失控。
const MAX_PROJECTS: usize = 300;
/// 一次掃描最多看幾個資料夾；超過就用已經找到的（淺的先看，漏掉的是最深的）。
const MAX_VISITED_FOLDERS: usize = 20_000;
const IGNORED_FOLDERS: [&str; 7] = ["node_modules", "target", "dist", "out", "build", "vendor", "$RECYCLE.BIN"];

fn strings_of(value: &Value) -> Vec<String> {
    value.as_array().map(|list| list.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

// ── 上層資料夾 ──

pub fn project_roots(config: &PixelAgentsConfig) -> Vec<String> {
    config.raw.get(KEY_ROOTS).map(strings_of).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootEdit {
    Add(String),
    Remove(String),
}

/// 改上層資料夾清單並存檔；回傳新的清單，路徑不對或寫不進去時回傳給使用者看的原因。
pub fn edit_project_roots(paths: &AppPaths, edit: &RootEdit) -> Result<Vec<String>, String> {
    let home = paths.home();
    let mut config = read_config(paths);
    let key = |raw: &str| directory_key(DirectoryKey { raw, home });
    let (RootEdit::Add(target) | RootEdit::Remove(target)) = edit;
    let target_key = key(target);
    let others = project_roots(&config).into_iter().filter(|root| key(root) != target_key);
    let roots: Vec<String> = match edit {
        RootEdit::Remove(_) => others.collect(),
        RootEdit::Add(raw) => {
            let resolved = validate_directory_path(ExpandTilde { raw, home })?;
            others.chain(std::iter::once(resolved)).collect()
        }
    };
    config.raw.insert(KEY_ROOTS.into(), Value::from(roots.clone()));
    write_config(paths, &config).map_err(|error| format!("存不進設定檔：{error}"))?;
    Ok(roots)
}

// ── 掃描 ──

fn detected_file(paths: &AppPaths) -> PathBuf {
    paths.pixel_agents_dir().join(DETECTED_FILE_NAME)
}

/// 上次掃到的 repo（含藏起來的）。讀不到就當作沒有：下次掃描會重建。
fn cached_projects(paths: &AppPaths) -> Vec<String> {
    read_json_file(&detected_file(paths)).ok().flatten().map(|value| strings_of(&value)).unwrap_or_default()
}

fn hidden_keys(config: &PixelAgentsConfig) -> Vec<String> {
    config.raw.get(KEY_HIDDEN).map(strings_of).unwrap_or_default()
}

/// 清單要列的偵測結果：快取扣掉使用者移除過的。沒設上層資料夾就是空的。
pub fn detected_projects(paths: &AppPaths, config: &PixelAgentsConfig) -> Vec<String> {
    if project_roots(config).is_empty() {
        return Vec::new();
    }
    let hidden = hidden_keys(config);
    cached_projects(paths)
        .into_iter()
        .filter(|path| !hidden.contains(&directory_key(DirectoryKey { raw: path, home: paths.home() })))
        .collect()
}

/// 快取比 `max_age` 舊（或還沒有）：該重掃了。
pub fn is_scan_stale(paths: &AppPaths, max_age: Duration) -> bool {
    std::fs::metadata(detected_file(paths))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_none_or(|age| age > max_age)
}

/// 重掃所有上層資料夾並更新快取；回傳結果有沒有變。會走訪檔案系統，不能在 World 上呼叫。
pub fn rescan_projects(paths: &AppPaths) -> std::io::Result<bool> {
    let found = find_repositories(&project_roots(&read_config(paths)));
    let is_changed = found != cached_projects(paths);
    // 沒變也要寫：檔案的修改時間就是「上次掃描的時間」。
    write_json_atomic(&detected_file(paths), &Value::from(found))?;
    Ok(is_changed)
}

/// 一層一層往下找：碰到上限時留下的是比較上層的。找到 repo 就不再往它裡面找。
fn find_repositories(roots: &[String]) -> Vec<String> {
    let mut level: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
    let mut found: Vec<String> = Vec::new();
    let mut visited = 0;
    for depth in 0..=MAX_DEPTH {
        visited += level.len();
        let (repositories, folders): (Vec<PathBuf>, Vec<PathBuf>) = level.into_iter().partition(|path| is_repository(path));
        found.extend(repositories.iter().map(|path| path.to_string_lossy().into_owned()));
        if depth == MAX_DEPTH || found.len() >= MAX_PROJECTS || visited >= MAX_VISITED_FOLDERS {
            break;
        }
        level = folders.iter().flat_map(|folder| child_folders(folder)).take(MAX_VISITED_FOLDERS - visited).collect();
    }
    found.truncate(MAX_PROJECTS);
    found.sort();
    found.dedup();
    found
}

/// `.git` 是資料夾才算：git worktree 與 submodule 的 `.git` 是檔案，工坊開的獨立分支不該混進清單。
fn is_repository(path: &Path) -> bool {
    path.join(".git").is_dir()
}

/// 沒有權限讀的資料夾當作空的。`file_type` 不跟著符號連結走，不會繞圈。
fn child_folders(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && !IGNORED_FOLDERS.contains(&name.as_ref())
        })
        .map(|entry| entry.path())
        .collect()
}

// ── 藏起來的 repo ──

#[derive(Debug, Clone, Copy)]
pub struct HideProject<'a> {
    pub paths: &'a AppPaths,
    /// [`directory_key`] 的結果。
    pub key: &'a str,
}

/// 使用者把資料夾從清單移除：是偵測到的就記下來，不然下次掃描又會跑回來。只改 `config`，由呼叫端存檔。
pub fn hide_detected(config: &mut PixelAgentsConfig, request: HideProject<'_>) {
    let home = request.paths.home();
    let is_detected =
        detected_projects(request.paths, config).iter().any(|path| directory_key(DirectoryKey { raw: path, home }) == request.key);
    if !is_detected {
        return;
    }
    let hidden: Vec<String> = hidden_keys(config).into_iter().chain(std::iter::once(request.key.to_owned())).collect();
    config.raw.insert(KEY_HIDDEN.into(), Value::from(hidden));
}

/// 使用者又自己加回來：不再藏。只改 `config`，由呼叫端存檔。
pub fn unhide(config: &mut PixelAgentsConfig, key: &str) {
    let hidden = hidden_keys(config);
    if hidden.iter().any(|item| item == key) {
        let rest: Vec<String> = hidden.into_iter().filter(|item| item != key).collect();
        config.raw.insert(KEY_HIDDEN.into(), Value::from(rest));
    }
}

// ── 最近使用 ──

fn usage_file(paths: &AppPaths) -> PathBuf {
    paths.pixel_agents_dir().join(USAGE_FILE_NAME)
}

/// `directory_key` → 最後一次開 agent 的時間（毫秒）。讀不到只影響排序，當作沒有。
pub fn last_used(paths: &AppPaths) -> Map<String, Value> {
    match read_json_file(&usage_file(paths)) {
        Ok(Some(Value::Object(times))) => times,
        _ => Map::new(),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryUse<'a> {
    pub paths: &'a AppPaths,
    pub path: &'a str,
    pub now_ms: u64,
}

pub fn record_directory_use(usage: DirectoryUse<'_>) -> std::io::Result<()> {
    let mut times = last_used(usage.paths);
    times.insert(directory_key(DirectoryKey { raw: usage.path, home: usage.paths.home() }), Value::from(usage.now_ms));
    write_json_atomic(&usage_file(usage.paths), &Value::Object(newest(times)))
}

/// 只留最新的 [`MAX_USAGE_ENTRIES`] 筆（純計算）。
fn newest(times: Map<String, Value>) -> Map<String, Value> {
    let mut entries: Vec<(String, Value)> = times.into_iter().collect();
    entries.sort_by_key(|(_, at)| std::cmp::Reverse(at.as_u64()));
    entries.into_iter().take(MAX_USAGE_ENTRIES).collect()
}

#[cfg(test)]
mod tests {
    use super::super::config::test_support::temp_paths;
    use super::*;

    fn make_dirs(base: &Path, dirs: &[&str]) {
        dirs.iter().for_each(|dir| std::fs::create_dir_all(base.join(dir)).expect("建得了資料夾"));
    }

    fn names(paths: &[String]) -> Vec<String> {
        paths.iter().map(|path| Path::new(path).file_name().expect("有名稱").to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn finds_repositories_but_not_nested_ignored_or_too_deep_ones() {
        let (home, _paths) = temp_paths();
        make_dirs(
            home.path(),
            &["work/a/.git", "work/a/inner/.git", "work/group/b/.git", "work/node_modules/c/.git", "work/1/2/3/4/deep/.git", "work/worktree"],
        );
        std::fs::write(home.path().join("work/worktree/.git"), "gitdir: x").expect("寫得進去");
        let root = home.path().join("work").to_string_lossy().into_owned();
        assert_eq!(names(&find_repositories(&[root.clone(), root])), vec!["a", "b"]);
    }

    #[test]
    fn a_hidden_project_stays_hidden_until_it_is_added_back() {
        let (home, paths) = temp_paths();
        make_dirs(home.path(), &["work/a/.git", "work/b/.git"]);
        edit_project_roots(&paths, &RootEdit::Add("~/work".into())).expect("加得進去");
        assert!(rescan_projects(&paths).expect("掃得了"));
        assert!(!rescan_projects(&paths).expect("掃得了"), "沒變");
        assert!(!is_scan_stale(&paths, Duration::from_secs(60)));

        let mut config = read_config(&paths);
        let first = detected_projects(&paths, &config)[0].clone();
        let key = directory_key(DirectoryKey { raw: &first, home: paths.home() });
        hide_detected(&mut config, HideProject { paths: &paths, key: &key });
        assert_eq!(names(&detected_projects(&paths, &config)), vec!["b"]);
        unhide(&mut config, &key);
        assert_eq!(names(&detected_projects(&paths, &config)), vec!["a", "b"]);
    }

    #[test]
    fn roots_are_validated_deduped_and_removable() {
        let (home, paths) = temp_paths();
        make_dirs(home.path(), &["work"]);
        assert!(edit_project_roots(&paths, &RootEdit::Add("~/nope".into())).is_err());
        edit_project_roots(&paths, &RootEdit::Add("~/work".into())).expect("加得進去");
        assert_eq!(edit_project_roots(&paths, &RootEdit::Add("~/work/".into())).expect("加得進去").len(), 1);
        assert_eq!(project_roots(&read_config(&paths)).len(), 1);
        assert!(edit_project_roots(&paths, &RootEdit::Remove("~/work".into())).expect("拿得掉").is_empty());
    }

    #[test]
    fn only_the_newest_uses_are_kept() {
        let times: Map<String, Value> = (0..=MAX_USAGE_ENTRIES).map(|at| (at.to_string(), Value::from(at))).collect();
        let kept = newest(times);
        assert_eq!(kept.len(), MAX_USAGE_ENTRIES);
        assert!(!kept.contains_key("0"), "最舊的拿掉");
    }

    #[test]
    fn using_a_directory_is_remembered_under_one_key_however_it_is_spelled() {
        let (_home, paths) = temp_paths();
        record_directory_use(DirectoryUse { paths: &paths, path: "~/work", now_ms: 1 }).expect("寫得進去");
        record_directory_use(DirectoryUse { paths: &paths, path: "~/work/", now_ms: 2 }).expect("寫得進去");
        let times: Vec<Value> = last_used(&paths).values().cloned().collect();
        assert_eq!(times, vec![Value::from(2)]);
    }
}
