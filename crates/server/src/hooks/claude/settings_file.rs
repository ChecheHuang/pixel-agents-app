//! `~/.claude/settings.json` 的讀改寫：`claude/claudeSettingsFile.ts`。規則見 [`super::super`] 的遷移規則第 7 點。
//! 同步實作（由 [`super::super::install`] 放進 `spawn_blocking`）。
//!
//! 寫回的格式跟 Node 的 `JSON.stringify(settings, null, 2)` 一樣：2 格縮排、key 保持原順序（serde_json 開了
//! `preserve_order`）、**結尾沒有換行**（Node 就沒有；多一個換行會讓使用者的 diff 每次都多一行）。
//!
//! 跟 TS 的差別（都是更保守的方向）：
//! - JSON 裡有 JS 收但 serde 不收的東西（落單的 UTF-16 surrogate、超出範圍的數字）時當作讀不懂、拒絕改寫；
//!   Node 會讀進來再寫成別的東西。
//! - 浮點數 `1.0` 會寫回 `1.0`（Node 寫 `1`）；大整數不會失真（Node 會）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::constants::{
    SETTINGS_BACKUP_SUFFIX, SETTINGS_MUTATE_ATTEMPTS, SETTINGS_MUTATE_RETRY_DELAY_MS,
    SETTINGS_TMP_SUFFIX,
};
use super::entries::hooks_hold_only_ours;
use super::statusline::is_bare_our_status_line;
use crate::core::paths::AppPaths;

use super::super::install::InstallError;

/// 設定檔的原文；不存在回 None。其他讀取錯誤照樣回傳。
fn read_raw(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 不存在＝空設定；讀不懂一律拒絕（絕不能當成空的：之後的寫入會把使用者的權限規則全部抹掉）。
fn parse_settings(raw: Option<&str>) -> Result<Value, InstallError> {
    match raw {
        None => Ok(Value::Object(serde_json::Map::new())),
        Some(text) => serde_json::from_str(text).map_err(|_| InstallError::Unparseable),
    }
}

/// 讀設定檔；不存在回空物件，讀不懂回 `InstallError::Unparseable`。
pub fn read_claude_settings(paths: &AppPaths) -> Result<Value, InstallError> {
    let raw = read_raw(&paths.claude_settings_file())?;
    parse_settings(raw.as_deref())
}

/// 讀 → `mutate`（回傳是否有改）→ 備份（需要時）→ 寫暫存檔 → 確認檔案沒被別人改過 → rename。回傳是否有寫。
///
/// 會重試（最多 `SETTINGS_MUTATE_ATTEMPTS` 次）的只有兩種：讀到寫一半的檔案（看起來像壞掉）、讀與寫之間檔案被改了。
/// 其他錯誤（權限、磁碟滿、備份失敗、`mutate` 自己拒絕）第一次就回傳：重試權限錯誤只是延後同一個失敗。
pub fn mutate_claude_settings(
    paths: &AppPaths,
    mutate: &mut dyn FnMut(&mut Value) -> Result<bool, InstallError>,
) -> Result<bool, InstallError> {
    let settings_path = paths.claude_settings_file();
    let mut last_error = InstallError::Unparseable;
    for index in 0..SETTINGS_MUTATE_ATTEMPTS {
        if index > 0 {
            std::thread::sleep(Duration::from_millis(SETTINGS_MUTATE_RETRY_DELAY_MS));
        }
        // 讀取或解析失敗都重試（跟 TS 一樣：可能讀到 Claude 寫到一半的檔案）。
        let parsed = read_raw(&settings_path)
            .map_err(InstallError::from)
            .and_then(|raw| parse_settings(raw.as_deref()).map(|settings| (raw, settings)));
        let (raw, mut settings) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                last_error = error;
                continue;
            }
        };
        if !mutate(&mut settings)? {
            return Ok(false);
        }
        match write_settings(WriteSettings { settings_path: &settings_path, settings: &settings, expected_raw: raw.as_deref() }) {
            Ok(()) => return Ok(true),
            Err(InstallError::ConcurrentWrite) => last_error = InstallError::ConcurrentWrite,
            Err(error) => return Err(error),
        }
    }
    Err(last_error)
}

struct WriteSettings<'a> {
    settings_path: &'a Path,
    settings: &'a Value,
    /// `mutate` 所依據的原文（None＝當時檔案不存在）。rename 前重讀比對，不一樣就是被別人改了。
    expected_raw: Option<&'a str>,
}

fn tmp_path_of(settings_path: &Path) -> PathBuf {
    with_suffix(settings_path, SETTINGS_TMP_SUFFIX)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 寫暫存檔再 rename。任何失敗都先盡力刪掉暫存檔再回傳錯誤（不記 log 吞掉：呼叫端沒聽到錯誤就會以為裝好了）。
fn write_settings(request: WriteSettings<'_>) -> Result<(), InstallError> {
    let settings_path = request.settings_path;
    let tmp_path = tmp_path_of(settings_path);
    // 上次當掉留下的暫存檔：先清掉，免得 rename 寫進舊內容。
    remove_if_present(&tmp_path);
    if let Some(dir) = settings_path.parent() {
        create_private_dir(dir)?;
    }
    // 備份保存的是「使用者在 Pixel Agents 之前的檔案」；要被取代的內容完全是我們寫的就沒有東西可保存。
    // 判斷用 expected_raw（要被取代的內容），不是已經被 mutate 改過的物件。expected_raw 是 None 時照樣呼叫：
    // 現在檔案若存在，就是別人剛寫的，備份不花什麼（後面的比對也會讓這次寫入作廢）。
    let replacing_only_ours = request
        .expected_raw
        .map(|raw| parse_settings(Some(raw)).is_ok_and(|parsed| settings_hold_only_our_output(&parsed)))
        .unwrap_or(false);
    if !replacing_only_ours {
        backup_once(settings_path)?;
    }
    let mode = existing_mode(settings_path)?;
    let contents = pretty_json(request.settings);
    let written = write_tmp(WriteTmp { tmp_path: &tmp_path, contents: &contents, mode }).and_then(|()| {
        let current = read_raw(settings_path)?;
        if current.as_deref() != request.expected_raw {
            return Err(InstallError::ConcurrentWrite);
        }
        fs::rename(&tmp_path, settings_path)?;
        Ok(())
    });
    if written.is_err() {
        remove_if_present(&tmp_path);
    }
    written
}

/// 跟 `JSON.stringify(value, null, 2)` 相同的格式。
pub fn pretty_json(value: &Value) -> String {
    // Value 一定能序列化（key 都是字串、數字都是有限值）。
    serde_json::to_string_pretty(value).expect("serde_json::Value 一定能序列化")
}

struct WriteTmp<'a> {
    tmp_path: &'a Path,
    contents: &'a str,
    /// 目標權限（unix）；None＝平台沒有權限位元。
    mode: Option<u32>,
}

/// 暫存檔一開始就用嚴格權限建立（裡面是使用者的完整設定，不能有一瞬間是所有人可讀），再 chmod 成目標權限。
fn write_tmp(request: WriteTmp<'_>) -> Result<(), InstallError> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(super::constants::SETTINGS_FRESH_FILE_MODE);
    }
    let mut file = options.open(request.tmp_path)?;
    file.write_all(request.contents.as_bytes())?;
    file.sync_all()?;
    drop(file);
    set_mode(request.tmp_path, request.mode)?;
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: Option<u32>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    mode.map_or(Ok(()), |mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: Option<u32>) -> io::Result<()> {
    Ok(())
}

/// 既有檔案的權限（保留使用者刻意設的 0600）；新檔用 `SETTINGS_FRESH_FILE_MODE`。Windows 沒有權限位元回 None。
#[cfg(unix)]
fn existing_mode(path: &Path) -> io::Result<Option<u32>> {
    use std::os::unix::fs::PermissionsExt;
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta.permissions().mode() & 0o777)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Some(super::constants::SETTINGS_FRESH_FILE_MODE)),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn existing_mode(_path: &Path) -> io::Result<Option<u32>> {
    Ok(None)
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// 刪不掉的暫存檔不能蓋掉我們正要回報的真正錯誤，所以這裡只盡力而為。
fn remove_if_present(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != io::ErrorKind::NotFound {
            eprintln!("[Pixel Agents] 刪不掉暫存檔 {}：{error}", path.display());
        }
    }
}

/// 第一次修改前把設定檔複製一份，之後永遠不覆寫。「只在不存在時建立」用 create_new 一步做完（沒有先查再寫的空隙）。
/// 任何失敗都回錯：沒有備份就不能寫。名字已經被佔用時，要確認那是一個（跟隨符號連結後的）一般檔案，
/// 資料夾、斷掉的符號連結都不算備份。
fn backup_once(settings_path: &Path) -> Result<(), InstallError> {
    let source = match File::open(settings_path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let backup_path = with_suffix(settings_path, SETTINGS_BACKUP_SUFFIX);
    let created = OpenOptions::new().write(true).create_new(true).open(&backup_path);
    let mut backup = match created {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists || backup_path.symlink_metadata().is_ok() => {
            // Windows 上資料夾佔著名字時回的是 PermissionDenied 而不是 AlreadyExists，所以也看名字是否存在。
            let is_regular_file = fs::metadata(&backup_path).is_ok_and(|meta| meta.is_file());
            return if is_regular_file { Ok(()) } else { Err(InstallError::UnusableBackup(backup_path)) };
        }
        Err(error) => return Err(error.into()),
    };
    let copied = io::copy(&mut &source, &mut backup).and_then(|_| backup.sync_all());
    if let Err(error) = copied {
        drop(backup);
        // 寫一半的備份比沒有更糟（下次會以為已經備份過）。
        remove_if_present(&backup_path);
        return Err(error.into());
    }
    // 備份裡是使用者的權限規則，權限跟原檔一樣（不然 0600 的設定被複製成 0644 的備份）。
    #[cfg(unix)]
    {
        let mode = source.metadata()?.permissions();
        fs::set_permissions(&backup_path, mode)?;
    }
    eprintln!("[Pixel Agents] Backed up Claude settings to {}", backup_path.display());
    Ok(())
}

/// 設定裡是否沒有任何備份值得保存的東西：每個頂層 key 都是我們的寫入者擁有的（`hooks`、`statusLine`），
/// 而且值正好是寫入者寫的形狀。我們在全新的家目錄建立設定檔時就長這樣，這時備份會把我們自己的輸出
/// 當成「使用者的原始檔」。`{}` 與 `{"hooks":{}}` 也算（我們移除後留下的樣子）。頂層不是物件一律不算。
pub fn settings_hold_only_our_output(settings: &Value) -> bool {
    let Some(object) = settings.as_object() else { return false };
    object.iter().all(|(key, value)| match key.as_str() {
        "hooks" => hooks_hold_only_ours(value),
        "statusLine" => is_bare_our_status_line(value),
        _ => false,
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub fn temp_home() -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().expect("建得了暫存資料夾");
        let paths = AppPaths::new(dir.path().to_path_buf());
        fs::create_dir_all(paths.claude_dir()).expect("建得了 .claude");
        (dir, paths)
    }

    pub fn write_raw(paths: &AppPaths, raw: &str) {
        fs::write(paths.claude_settings_file(), raw).expect("寫得進設定檔");
    }

    pub fn read_raw_settings(paths: &AppPaths) -> String {
        fs::read_to_string(paths.claude_settings_file()).expect("讀得到設定檔")
    }

    pub fn read_json(paths: &AppPaths) -> Value {
        serde_json::from_str(&read_raw_settings(paths)).expect("設定檔是 JSON")
    }

    pub fn backup_path(paths: &AppPaths) -> PathBuf {
        with_suffix(&paths.claude_settings_file(), SETTINGS_BACKUP_SUFFIX)
    }

    pub fn tmp_path(paths: &AppPaths) -> PathBuf {
        tmp_path_of(&paths.claude_settings_file())
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use serde_json::json;

    fn set_model(settings: &mut Value) -> Result<bool, InstallError> {
        settings["model"] = json!("opus");
        Ok(true)
    }

    #[test]
    fn missing_file_reads_as_empty_and_garbage_is_refused() {
        let (_dir, paths) = temp_home();
        assert_eq!(read_claude_settings(&paths).expect("沒有檔案不是錯誤"), json!({}));
        write_raw(&paths, "{ not json");
        assert!(matches!(read_claude_settings(&paths), Err(InstallError::Unparseable)));
        // BOM 開頭的檔案 JSON.parse 也不收：拒絕，不改寫
        write_raw(&paths, "\u{feff}{}");
        assert!(matches!(mutate_claude_settings(&paths, &mut set_model), Err(InstallError::Unparseable)));
        assert_eq!(read_raw_settings(&paths), "\u{feff}{}");
    }

    #[test]
    fn writes_node_formatting_and_keeps_key_order() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, r#"{"z":1,"a":{"y":[1,2],"b":{}},"e":[]}"#);
        assert!(mutate_claude_settings(&paths, &mut set_model).expect("寫得進去"));
        assert_eq!(read_raw_settings(&paths), "{\n  \"z\": 1,\n  \"a\": {\n    \"y\": [\n      1,\n      2\n    ],\n    \"b\": {}\n  },\n  \"e\": [],\n  \"model\": \"opus\"\n}");
    }

    #[test]
    fn unchanged_mutation_writes_nothing() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, "{\"a\":1}");
        assert!(!mutate_claude_settings(&paths, &mut |_| Ok(false)).expect("沒事"));
        assert_eq!(read_raw_settings(&paths), "{\"a\":1}");
        assert!(!backup_path(&paths).exists());
    }

    #[test]
    fn backs_up_once_and_never_refreshes_the_backup() {
        let (_dir, paths) = temp_home();
        let original = r#"{"permissions":{"allow":["Bash(ls:*)"]}}"#;
        write_raw(&paths, original);
        mutate_claude_settings(&paths, &mut set_model).expect("寫得進去");
        assert_eq!(fs::read_to_string(backup_path(&paths)).expect("有備份"), original);
        mutate_claude_settings(&paths, &mut |s| {
            s["other"] = json!(1);
            Ok(true)
        })
        .expect("寫得進去");
        assert_eq!(fs::read_to_string(backup_path(&paths)).expect("有備份"), original);
    }

    #[test]
    fn no_backup_when_there_was_no_file() {
        let (_dir, paths) = temp_home();
        mutate_claude_settings(&paths, &mut set_model).expect("寫得進去");
        assert!(!backup_path(&paths).exists());
    }

    #[test]
    fn tolerates_an_existing_backup_without_overwriting_it() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, r#"{"model":"sonnet"}"#);
        fs::write(backup_path(&paths), "older backup contents").expect("寫得進去");
        mutate_claude_settings(&paths, &mut set_model).expect("寫得進去");
        assert_eq!(fs::read_to_string(backup_path(&paths)).expect("有備份"), "older backup contents");
    }

    #[test]
    fn refuses_when_the_backup_name_is_a_directory() {
        let (_dir, paths) = temp_home();
        let original = r#"{"model":"sonnet"}"#;
        write_raw(&paths, original);
        fs::create_dir_all(backup_path(&paths)).expect("建得了資料夾");
        let result = mutate_claude_settings(&paths, &mut set_model);
        assert!(matches!(result, Err(InstallError::UnusableBackup(_))), "{result:?}");
        assert!(result.err().is_some_and(|e| e.to_string().contains("not a regular file")));
        assert_eq!(read_raw_settings(&paths), original);
        assert!(!tmp_path(&paths).exists());
    }

    #[test]
    fn removes_a_stale_tmp_file() {
        let (_dir, paths) = temp_home();
        fs::write(tmp_path(&paths), "{\"stale\":true}").expect("寫得進去");
        mutate_claude_settings(&paths, &mut set_model).expect("寫得進去");
        assert!(!tmp_path(&paths).exists());
        assert_eq!(read_json(&paths), json!({ "model": "opus" }));
    }

    #[test]
    fn a_write_landing_mid_cycle_is_redone_on_fresh_content() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, r#"{"model":"sonnet"}"#);
        let mut fired = false;
        let settings_path = paths.claude_settings_file();
        mutate_claude_settings(&paths, &mut |settings| {
            if !fired {
                fired = true;
                // 另一個程序在我們讀完之後寫入
                fs::write(&settings_path, r#"{"model":"sonnet","permissions":{"allow":["Bash(ls:*)"]}}"#).expect("寫得進去");
            }
            settings["hooks"] = json!({});
            Ok(true)
        })
        .expect("重試後寫得進去");
        assert!(fired);
        assert_eq!(read_json(&paths), json!({ "model": "sonnet", "permissions": { "allow": ["Bash(ls:*)"] }, "hooks": {} }));
        assert!(!tmp_path(&paths).exists());
    }

    #[test]
    fn a_file_that_keeps_changing_gives_up_with_concurrent_write() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, "{}");
        let settings_path = paths.claude_settings_file();
        let mut counter = 0;
        let result = mutate_claude_settings(&paths, &mut |settings| {
            counter += 1;
            fs::write(&settings_path, format!("{{\"n\":{counter}}}")).expect("寫得進去");
            settings["x"] = json!(1);
            Ok(true)
        });
        assert!(matches!(result, Err(InstallError::ConcurrentWrite)));
        assert_eq!(counter, SETTINGS_MUTATE_ATTEMPTS);
    }

    #[test]
    fn a_mutation_refusal_is_returned_immediately() {
        let (_dir, paths) = temp_home();
        write_raw(&paths, "{}");
        let mut calls = 0;
        let result = mutate_claude_settings(&paths, &mut |_| {
            calls += 1;
            Err(InstallError::HooksNotObject)
        });
        assert!(matches!(result, Err(InstallError::HooksNotObject)));
        assert_eq!(calls, 1);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_existing_mode_and_creates_fresh_files_private() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths) = temp_home();
        mutate_claude_settings(&paths, &mut set_model).expect("寫得進去");
        let mode = |p: &Path| fs::metadata(p).expect("有檔案").permissions().mode() & 0o777;
        assert_eq!(mode(&paths.claude_settings_file()), 0o600);
        fs::set_permissions(paths.claude_settings_file(), fs::Permissions::from_mode(0o640)).expect("chmod");
        mutate_claude_settings(&paths, &mut |s| {
            s["x"] = json!(1);
            Ok(true)
        })
        .expect("寫得進去");
        assert_eq!(mode(&paths.claude_settings_file()), 0o640);
        assert_eq!(mode(&backup_path(&paths)), 0o640);
    }

    // claudeSettingsOwnership.test.ts 的 settingsHoldOnlyOurOutput（hooks 細節在 entries 的測試）
    #[test]
    fn settings_hold_only_our_output_cases() {
        let our_hook = json!({ "matcher": "", "hooks": [{ "type": "command", "command": "node \"/home/u/.pixel-agents/hooks/claude-hook.js\"", "timeout": 5 }] });
        let bare = json!({ "type": "command", "command": "node \"/home/u/.pixel-agents/hooks/claude-statusline.js\"" });
        let cases: Vec<(&str, Value, bool)> = vec![
            ("an empty file", json!({}), true),
            ("an empty hooks object", json!({ "hooks": {} }), true),
            ("our entries", json!({ "hooks": { "Stop": [our_hook.clone()] } }), true),
            ("our bare status line alone", json!({ "statusLine": bare.clone() }), true),
            ("both", json!({ "hooks": { "Stop": [our_hook.clone()] }, "statusLine": bare.clone() }), true),
            ("a top-level array", json!([]), false),
            ("a top-level number", json!(5), false),
            ("a top-level null", Value::Null, false),
            ("a null status line", json!({ "statusLine": null }), false),
            ("another top-level key", json!({ "hooks": { "Stop": [our_hook] }, "model": "opus" }), false),
            ("hooks as an array", json!({ "hooks": [] }), false),
        ];
        for (label, settings, expected) in cases {
            assert_eq!(settings_hold_only_our_output(&settings), expected, "{label}");
        }
    }
}
