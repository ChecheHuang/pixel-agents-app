//! 對話標題（側欄的對話清單）：`claude/conversationTitle.ts`。
//!
//! Claude Code 隨著對話進行在紀錄裡追加標題紀錄，最新的靠近檔尾：`custom-title`（使用者的 /rename，優先）、
//! `ai-title`（自動產生）、`last-prompt`（太短還沒命名的 session 的後備）。對話紀錄可能有好幾 MB，所以只讀檔尾，
//! 沒找到 rename 時再讀檔頭（檔尾是一大段工具結果的 session，早期的標題在檔頭）。檔案中間的 rename 看不到（照 TS）。
//! 同步讀檔（persistence 區塊在 spawn_blocking 裡批次呼叫）。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use super::constants::{CONVERSATION_TITLE_MAX_CHARS, CONVERSATION_TITLE_SCAN_BYTES};
use super::truncate_utf16;

/// 一段 JSONL 裡每種標題最新的一個。
#[derive(Debug, Default, PartialEq, Eq)]
struct Titles {
    custom: Option<String>,
    ai: Option<String>,
    prompt: Option<String>,
}

/// 非空白的字串欄位。
fn text_field(record: &Value, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned)
}

/// 一段 JSONL 裡的標題（兩端被切斷的行解析失敗，直接略過）。
fn titles_in(chunk: &str) -> Titles {
    chunk
        .split('\n')
        .filter(|line| line.contains("title\"") || line.contains("\"last-prompt\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(Value::is_object)
        .fold(Titles::default(), |found, record| match record.get("type").and_then(Value::as_str) {
            Some("custom-title") => Titles { custom: text_field(&record, "customTitle").or(found.custom), ..found },
            Some("ai-title") => Titles { ai: text_field(&record, "aiTitle").or(found.ai), ..found },
            Some("last-prompt") => Titles { prompt: text_field(&record, "lastPrompt").or(found.prompt), ..found },
            _ => found,
        })
}

/// 單行、最多 `CONVERSATION_TITLE_MAX_CHARS` 個 UTF-16 單位（跟 JS 的 length 一樣）。
fn clip(title: &str) -> String {
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.encode_utf16().count() <= CONVERSATION_TITLE_MAX_CHARS {
        return line;
    }
    format!("{}…", truncate_utf16(&line, CONVERSATION_TITLE_MAX_CHARS - 1))
}

/// `[start, end)` 的內容（切到半個 UTF-8 字元的地方換成替代字元，跟 Buffer.toString 一樣）。
fn read_chunk(file: &mut File, start: u64, end: u64) -> std::io::Result<String> {
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(end - start).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_title(transcript: &Path) -> std::io::Result<Option<String>> {
    let mut file = File::open(transcript)?;
    let size = file.metadata()?.len();
    let late = titles_in(&read_chunk(&mut file, size.saturating_sub(CONVERSATION_TITLE_SCAN_BYTES), size)?);
    // 檔尾的 rename 是最新的，勝過檔頭的任何東西。
    let early = if late.custom.is_none() && size > CONVERSATION_TITLE_SCAN_BYTES {
        titles_in(&read_chunk(&mut file, 0, CONVERSATION_TITLE_SCAN_BYTES)?)
    } else {
        Titles::default()
    };
    let title = late.custom.or(early.custom).or(late.ai).or(early.ai).or(late.prompt).or(early.prompt);
    Ok(title.map(|t| clip(&t)))
}

/// 對話標題；沒有標題或讀不到檔案回 None（側欄只是少一個標題，不是錯誤）。
pub fn conversation_title(transcript: &Path) -> Option<String> {
    read_title(transcript).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn line(value: Value) -> String {
        format!("{value}\n")
    }

    fn transcript(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        let file = dir.join(name);
        std::fs::write(&file, body).expect("寫得了");
        file
    }

    fn scan_bytes() -> usize {
        usize::try_from(CONVERSATION_TITLE_SCAN_BYTES).expect("256 KiB 放得進 usize")
    }

    #[test]
    fn takes_the_newest_generated_title_and_a_rename_over_it() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let body = line(json!({ "type": "ai-title", "aiTitle": "First guess" }))
            + &line(json!({ "type": "user" }))
            + &line(json!({ "type": "ai-title", "aiTitle": "Fix the login bug" }));
        let file = transcript(dir.path(), "a.jsonl", &body);
        assert_eq!(conversation_title(&file).as_deref(), Some("Fix the login bug"));
        std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .and_then(|mut f| f.write_all(line(json!({ "type": "custom-title", "customTitle": "Login" })).as_bytes()))
            .expect("加得上");
        assert_eq!(conversation_title(&file).as_deref(), Some("Login"));
    }

    #[test]
    fn falls_back_to_the_last_prompt_and_finds_an_early_title_past_a_long_tail() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let short = transcript(dir.path(), "s.jsonl", &line(json!({ "type": "last-prompt", "lastPrompt": "hi\nthere" })));
        assert_eq!(conversation_title(&short).as_deref(), Some("hi there"));
        let body = line(json!({ "type": "ai-title", "aiTitle": "Early" })) + &line(json!({ "type": "user", "text": "x".repeat(scan_bytes() * 2) }));
        let long = transcript(dir.path(), "l.jsonl", &body);
        assert_eq!(conversation_title(&long).as_deref(), Some("Early"));
    }

    #[test]
    fn a_rename_in_the_tail_beats_one_in_the_head() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let filler = line(json!({ "type": "user", "text": "x".repeat(scan_bytes() * 2) }));
        let twice = line(json!({ "type": "custom-title", "customTitle": "Old name" }))
            + &filler
            + &line(json!({ "type": "custom-title", "customTitle": "New name" }));
        assert_eq!(conversation_title(&transcript(dir.path(), "t.jsonl", &twice)).as_deref(), Some("New name"));
        let early = line(json!({ "type": "custom-title", "customTitle": "Renamed" }))
            + &filler
            + &line(json!({ "type": "ai-title", "aiTitle": "Generated" }));
        assert_eq!(conversation_title(&transcript(dir.path(), "e.jsonl", &early)).as_deref(), Some("Renamed"));
    }

    #[test]
    fn none_for_an_unprompted_session_or_a_missing_file() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        assert_eq!(conversation_title(&transcript(dir.path(), "u.jsonl", &line(json!({ "type": "user" })))), None);
        assert_eq!(conversation_title(&dir.path().join("missing.jsonl")), None);
    }

    #[test]
    fn clips_long_titles_to_120_utf16_units() {
        assert_eq!(clip("  a \t b\n c "), "a b c");
        let long = "字".repeat(130);
        let clipped = clip(&long);
        assert_eq!(clipped.encode_utf16().count(), CONVERSATION_TITLE_MAX_CHARS);
        assert!(clipped.ends_with('…'));
        assert_eq!(clip(&"y".repeat(120)), "y".repeat(120));
    }
}
