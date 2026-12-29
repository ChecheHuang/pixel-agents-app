//! 從一次工具呼叫的輸入與結果裡找出圖片檔的路徑，讓工坊在 Claude 做出圖的時候提示使用者（`agentImages` 訊息）。
//!
//! 全部是純計算、不碰檔案：這裡只是「看起來像圖片路徑的字」，檔案在不在、是不是剛做出來的由工坊判斷
//! （`src/agent_images.rs` 的 `recent_images`）。所以寧可多列，不必猜得很準。

use serde_json::Value;

const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
/// 比這長的字串不看：工具結果裡可能直接帶整張圖的 base64。
const MAX_TEXT_BYTES: usize = 4096;
/// 一次工具呼叫最多回報這麼多張。
const MAX_PATHS: usize = 20;
const MAX_DEPTH: usize = 6;

/// 一次工具呼叫裡看得到的東西（hook 的 `tool_input`、`tool_response`、`cwd`）。
pub struct ToolCall<'a> {
    pub input: Option<&'a Value>,
    pub response: Option<&'a Value>,
    pub cwd: Option<&'a str>,
}

/// 這次工具呼叫提到的圖片檔（絕對路徑，照出現順序、不重複）。
pub fn image_paths_of(call: &ToolCall<'_>) -> Vec<String> {
    image_paths_on(call, cfg!(windows))
}

fn image_paths_on(call: &ToolCall<'_>, is_windows: bool) -> Vec<String> {
    let texts = [call.input, call.response].into_iter().flatten().flat_map(|value| texts_in(value, 0));
    let mut paths: Vec<String> = Vec::new();
    for path in texts.flat_map(candidates_in).filter_map(|candidate| absolute(&candidate, call.cwd, is_windows)) {
        if !paths.contains(&path) {
            paths.push(path);
        }
        if paths.len() == MAX_PATHS {
            break;
        }
    }
    paths
}

/// JSON 裡所有不太長的字串。
fn texts_in(value: &Value, depth: usize) -> Vec<&str> {
    if depth > MAX_DEPTH {
        return Vec::new();
    }
    match value {
        Value::String(text) if text.len() <= MAX_TEXT_BYTES => vec![text.as_str()],
        Value::Array(items) => items.iter().flat_map(|item| texts_in(item, depth + 1)).collect(),
        Value::Object(fields) => fields.values().flat_map(|field| texts_in(field, depth + 1)).collect(),
        _ => Vec::new(),
    }
}

/// 一段文字裡像圖片路徑的部分：整段本身（`file_path` 這類欄位，路徑可以有空白），加上拆開後的每一段（指令、說明文字）。
/// 整段只在它從根目錄或磁碟機寫起時才算：`shot a.png b.png` 這種指令不是一個檔名。
fn candidates_in(text: &str) -> Vec<String> {
    let starts_at_a_root = |line: &str| line.starts_with(['/', '\\']) || line.as_bytes().get(1) == Some(&b':');
    let whole = Some(text.trim()).filter(|line| !line.contains('\n') && starts_at_a_root(line) && is_image_path(line)).map(str::to_owned);
    let pieces = words_of(text).into_iter().filter_map(|word| image_part_of(&word));
    whole.into_iter().chain(pieces).collect()
}

/// 照空白拆開，引號裡的空白不拆（`-o "my shot.png"`）。
fn words_of(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => current.push(c),
            None if matches!(c, '"' | '\'' | '`') => quote = Some(c),
            None if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            None => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// 一個字裡的圖片路徑：去掉前後的標點（`(out.png).`）、`--output=out.png` 與 `>out.png` 的前半。
fn image_part_of(word: &str) -> Option<String> {
    let trimmed = word.trim_start_matches(['(', '[', '{', '<', '>']).trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '>', '。', '，']);
    let value = trimmed.rsplit_once('=').map_or(trimmed, |(_, value)| value);
    Some(value).filter(|path| is_image_path(path)).map(str::to_owned)
}

fn is_image_path(text: &str) -> bool {
    let Some((stem, extension)) = text.rsplit_once('.') else { return false };
    !stem.is_empty()
        && !stem.ends_with(['/', '\\'])
        && IMAGE_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known))
        // 網址不是這台電腦上的檔案；萬用字元（`ls *.png`）不是一個檔案
        && !text.contains("://")
        && !text.contains(['*', '?'])
}

/// 變成絕對路徑：相對路徑接在工作目錄後面（沒有工作目錄就放棄）；`~` 開頭的不處理（這裡不知道家目錄）。
/// Windows 上 Git Bash 的 `/c/Users/...` 換成 `C:/Users/...`。
fn absolute(path: &str, cwd: Option<&str>, is_windows: bool) -> Option<String> {
    if path.starts_with('~') {
        return None;
    }
    let bytes = path.as_bytes();
    let has_drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if is_windows {
        if has_drive || path.starts_with("\\\\") {
            return Some(path.to_owned());
        }
        if bytes.len() > 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'/' {
            return Some(format!("{}:{}", char::from(bytes[1]).to_ascii_uppercase(), &path[2..]));
        }
    } else if path.starts_with('/') {
        return Some(path.to_owned());
    }
    let cwd = cwd.filter(|cwd| !cwd.is_empty())?;
    // Windows 上 `/tmp/x.png` 這種不知道對到哪個資料夾
    if path.starts_with('/') {
        return None;
    }
    Some(format!("{}/{}", cwd.trim_end_matches(['/', '\\']), path.trim_start_matches("./")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn paths(input: Value, response: Value, cwd: Option<&str>, is_windows: bool) -> Vec<String> {
        image_paths_on(&ToolCall { input: Some(&input), response: Some(&response), cwd }, is_windows)
    }

    #[test]
    fn a_file_path_field_is_taken_whole_even_with_spaces() {
        let found = paths(json!({"file_path": "C:/work/my shots/after fix.png"}), Value::Null, None, true);
        assert_eq!(found, vec!["C:/work/my shots/after fix.png"]);
    }

    #[test]
    fn a_command_gives_each_image_it_names_resolved_against_the_working_folder() {
        let input = json!({"command": "python plot.py --output=charts/a.PNG && shot -o \"b c.jpg\" >log.txt"});
        let found = paths(input, Value::Null, Some("/home/me/proj/"), false);
        assert_eq!(found, vec!["/home/me/proj/charts/a.PNG", "/home/me/proj/b c.jpg"]);
    }

    #[test]
    fn a_path_in_the_tool_result_counts_and_repeats_are_dropped() {
        let input = json!({"filePath": "/tmp/shot.png"});
        let response = json!([{"type": "text", "text": "Saved screenshot to /tmp/shot.png."}, {"type": "text", "text": "也存了 (/tmp/other.webp)"}]);
        assert_eq!(paths(input, response, None, false), vec!["/tmp/shot.png", "/tmp/other.webp"]);
    }

    #[test]
    fn urls_globs_home_paths_and_other_files_are_not_images_here() {
        let input = json!({"command": "curl https://example.com/a.png; ls *.png ~/b.png notes.md .png dir/.png"});
        assert_eq!(paths(input, Value::Null, Some("/w"), false), Vec::<String>::new());
    }

    #[test]
    fn a_relative_path_without_a_working_folder_is_left_out() {
        assert_eq!(paths(json!({"command": "shot out.png"}), Value::Null, None, false), Vec::<String>::new());
    }

    #[test]
    fn git_bash_drive_paths_become_windows_paths() {
        let input = json!({"command": "shot /c/Users/me/a.png ./b.png /tmp/c.png"});
        assert_eq!(paths(input, Value::Null, Some("C:\\proj\\"), true), vec!["C:/Users/me/a.png", "C:\\proj/b.png"]);
    }

    #[test]
    fn long_strings_such_as_inline_image_data_are_skipped_and_the_count_is_capped() {
        let huge = format!("{}.png", "A".repeat(MAX_TEXT_BYTES));
        assert_eq!(paths(json!({"data": huge}), Value::Null, Some("/w"), false), Vec::<String>::new());
        let many: Vec<String> = (0..MAX_PATHS + 5).map(|n| format!("/w/{n}.png")).collect();
        assert_eq!(paths(json!({"files": many}), Value::Null, None, false).len(), MAX_PATHS);
    }
}
