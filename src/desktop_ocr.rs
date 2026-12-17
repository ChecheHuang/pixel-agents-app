//! Windows 內建 OCR（desktop_watch 等文字出現、desktop_input 的 click_text 用文字找按鈕都靠它）。
//! 純計算（把字串縮成可比對的形狀、在一行字裡找位置、整理成說明）跟碰系統的部分（`engine`）分開，前者有單元測試。
//! 常駐成本為 0：只在被呼叫時辨識一張圖。

use crate::desktop_capture::Frame;

/// 畫面上的一塊矩形（像素，左上角為原點）
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn union(self, other: Rect) -> Rect {
        let (left, top) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = ((self.x + self.width).max(other.x + other.width), (self.y + self.height).max(other.y + other.height));
        Rect { x: left, y: top, width: right - left, height: bottom - top }
    }

    pub fn center(self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Word {
    pub text: String,
    pub rect: Rect,
}

/// OCR 辨識出的一行字，裡面是一個個「詞」（中文常常一個字一個詞）
pub(crate) type Line = Vec<Word>;

/// 一行字的範圍（所有詞的聯集）；空行回 None
pub(crate) fn line_box(line: &Line) -> Option<Rect> {
    line.iter().map(|word| word.rect).reduce(Rect::union)
}

/// OCR 結果整理成純文字：詞之間空白、行之間換行
pub(crate) fn text_of(lines: &[Line]) -> String {
    lines.iter().map(|line| line.iter().map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

/// 比對用的形狀：去掉空白、不分大小寫（OCR 常在字與字之間插空白）
fn squash(text: &str) -> Vec<char> {
    text.chars().filter(|ch| !ch.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// 逾時回報裡附上 OCR 最後讀到的文字，讓 agent 看得出是「沒讀到」還是「讀成別的字」（合併空白、截短）
pub(crate) fn read_note(read: &str, max_chars: usize) -> String {
    let squeezed = read.split_whitespace().collect::<Vec<_>>().join(" ");
    if squeezed.is_empty() {
        return "OCR 最後一次什麼字都沒讀到（點陣字、太小或對比低的字常會這樣）".to_string();
    }
    let shown: String = squeezed.chars().take(max_chars).collect();
    let more = if squeezed.chars().count() > max_chars { "…" } else { "" };
    format!("OCR 最後一次讀到的文字：{shown}{more}")
}

/// 一個詞裡第 start..end 個字（字元）對應的矩形：照字數等分寬度（詞比要找的字長時，只取那一段，點下去才準）
fn slice_of_word(word: &Word, range: (usize, usize)) -> Rect {
    let count = squash(&word.text).len().max(1) as f64;
    let (start, end) = (range.0 as f64, range.1 as f64);
    Rect { x: word.rect.x + word.rect.width * start / count, y: word.rect.y, width: word.rect.width * (end - start) / count, height: word.rect.height }
}

/// 在一行裡找 wanted 出現的每個位置（不重疊），回傳涵蓋那段字的矩形
fn locate_in_line(line: &Line, wanted: &[char]) -> Vec<Rect> {
    // 整行攤平成一串字元，並記下每個字元屬於第幾個詞、是那個詞的第幾個字
    let flat: Vec<(char, usize, usize)> = line.iter().enumerate().flat_map(|(word_at, word)| squash(&word.text).into_iter().enumerate().map(move |(char_at, ch)| (ch, word_at, char_at))).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + wanted.len() <= flat.len() {
        let is_match = flat[at..at + wanted.len()].iter().map(|(ch, _, _)| ch).eq(wanted.iter());
        if !is_match {
            at += 1;
            continue;
        }
        let covered = &flat[at..at + wanted.len()];
        // 每個被涵蓋的詞各取它被涵蓋的那一段，再合併
        let rect = covered
            .iter()
            .map(|(_, word_at, _)| *word_at)
            .fold(Vec::<usize>::new(), |mut words, word_at| {
                if words.last() != Some(&word_at) {
                    words.push(word_at);
                }
                words
            })
            .into_iter()
            .map(|word_at| {
                let chars_here: Vec<usize> = covered.iter().filter(|(_, owner, _)| *owner == word_at).map(|(_, _, char_at)| *char_at).collect();
                slice_of_word(&line[word_at], (*chars_here.first().unwrap_or(&0), chars_here.last().map_or(0, |last| last + 1)))
            })
            .reduce(Rect::union);
        found.extend(rect);
        at += wanted.len();
    }
    found
}

/// 畫面上所有出現 wanted 的位置（純計算）；空字串回空
pub(crate) fn locate(lines: &[Line], wanted: &str) -> Vec<Rect> {
    let wanted = squash(wanted);
    if wanted.is_empty() {
        return Vec::new();
    }
    lines.iter().flat_map(|line| locate_in_line(line, &wanted)).collect()
}

/// 辨識一張畫面。language 是 BCP-47 標籤（例如 zh-Hans-CN、zh-Hant-TW、en-US）；不給就用使用者設定的語言
pub(crate) fn recognize(frame: &Frame, language: Option<&str>) -> Result<Vec<Line>, String> {
    engine::recognize(frame, language)
}

/// 這台電腦裝了哪些 OCR 語言（逾時時告訴 agent，它才知道要不要換語言）
pub(crate) fn available_languages() -> Vec<String> {
    engine::available_languages()
}

#[cfg(windows)]
mod engine {
    use super::{Frame, Line, Rect, Word};
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    const NO_LANGUAGE: &str = "這台電腦沒有可用的 OCR 語言：到「設定 → 時間與語言 → 語言與區域」，替要辨識的語言（例如繁體中文、簡體中文）安裝「光學字元辨識」";

    fn engine_for(language: Option<&str>) -> Result<OcrEngine, String> {
        match language {
            None => OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| NO_LANGUAGE.to_string()),
            Some(tag) => {
                let not_installed = || {
                    let installed = available_languages();
                    format!("這台電腦沒有「{tag}」的 OCR 語言（已安裝：{}）。到「設定 → 時間與語言 → 語言與區域」安裝該語言的「光學字元辨識」", if installed.is_empty() { "無".to_string() } else { installed.join("、") })
                };
                let language = Language::CreateLanguage(&HSTRING::from(tag)).map_err(|_| format!("「{tag}」不是有效的語言標籤（例如 zh-Hans-CN、zh-Hant-TW、en-US）"))?;
                OcrEngine::TryCreateFromLanguage(&language).map_err(|_| not_installed())
            }
        }
    }

    pub fn available_languages() -> Vec<String> {
        OcrEngine::AvailableRecognizerLanguages()
            .map(|languages| languages.into_iter().filter_map(|language| language.LanguageTag().ok()).map(|tag| tag.to_string()).collect())
            .unwrap_or_default()
    }

    pub fn recognize(frame: &Frame, language: Option<&str>) -> Result<Vec<Line>, String> {
        let engine = engine_for(language)?;
        let max_side = OcrEngine::MaxImageDimension().map_err(|e| e.to_string())?;
        if frame.width.max(frame.height) > max_side {
            return Err(format!("畫面太大（{}×{}），OCR 最大 {max_side}；請改指定一個視窗", frame.width, frame.height));
        }
        let as_error = |e: windows::core::Error| format!("OCR 失敗：{e}");
        let writer = DataWriter::new().map_err(as_error)?;
        writer.WriteBytes(&frame.bgra).map_err(as_error)?;
        let buffer = writer.DetachBuffer().map_err(as_error)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, frame.width as i32, frame.height as i32).map_err(as_error)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(as_error)?.join().map_err(as_error)?;
        result
            .Lines()
            .map_err(as_error)?
            .into_iter()
            .map(|line| {
                line.Words()
                    .map_err(as_error)?
                    .into_iter()
                    .map(|word| {
                        let rect = word.BoundingRect().map_err(as_error)?;
                        Ok(Word { text: word.Text().map_err(as_error)?.to_string(), rect: Rect { x: f64::from(rect.X), y: f64::from(rect.Y), width: f64::from(rect.Width), height: f64::from(rect.Height) } })
                    })
                    .collect::<Result<Line, String>>()
            })
            .collect()
    }
}

#[cfg(not(windows))]
mod engine {
    use super::{Frame, Line};

    pub fn recognize(_frame: &Frame, _language: Option<&str>) -> Result<Vec<Line>, String> {
        Err("OCR 目前只支援 Windows".to_string())
    }

    pub fn available_languages() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, x: f64) -> Word {
        Word { text: text.to_string(), rect: Rect { x, y: 10.0, width: 10.0 * text.chars().count() as f64, height: 20.0 } }
    }

    #[test]
    fn a_label_split_into_single_character_words_is_found_as_one_box() {
        // 「执行」被讀成兩個詞，要合併成一塊
        let line = vec![word("发", 0.0), word("现", 10.0), word("执", 100.0), word("行", 110.0)];
        let found = locate(&[line], "执行");
        assert_eq!(found, vec![Rect { x: 100.0, y: 10.0, width: 20.0, height: 20.0 }]);
        assert_eq!(found[0].center(), (110.0, 20.0));
    }

    #[test]
    fn only_the_matching_part_of_a_longer_word_is_used() {
        // 一個詞「导出镜像」，只要點「镜像」：取後半段
        let line = vec![word("导出镜像", 0.0)];
        let found = locate(&[line], "镜像");
        assert_eq!(found, vec![Rect { x: 20.0, y: 10.0, width: 20.0, height: 20.0 }]);
    }

    #[test]
    fn matching_ignores_spaces_and_case_and_reports_every_place() {
        let lines = vec![vec![word("Run", 0.0), word("All", 40.0)], vec![word("run all", 0.0)]];
        assert_eq!(locate(&lines, "RUNALL").len(), 2);
        assert!(locate(&lines, "   ").is_empty());
        assert!(locate(&lines, "missing").is_empty());
    }

    #[test]
    fn read_note_shows_what_ocr_saw_or_that_it_saw_nothing() {
        assert_eq!(read_note("发现  一个\nMASKROM设备", 400), "OCR 最後一次讀到的文字：发现 一个 MASKROM设备");
        assert!(read_note("  \n ", 400).contains("什麼字都沒讀到"));
        assert!(read_note(&"字".repeat(405), 400).ends_with('…'));
    }

    #[test]
    fn text_is_joined_by_words_and_lines() {
        assert_eq!(text_of(&[vec![word("a", 0.0), word("b", 20.0)], vec![word("c", 0.0)]]), "a b\nc");
    }
}
