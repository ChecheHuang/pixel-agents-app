//! desktop_read：用「文字」讀一個視窗（元件名稱與位置、或 OCR 讀到的字與位置），不傳圖。
//! 給 agent 省 token：一張截圖要幾千 token，這份文字通常幾百；而且位置已經是 desktop_input 能直接用的座標。
//! 讀的當下會把座標對照記成「原尺寸、沒裁切」，之後 desktop_input 的 x、y 就照這份文字裡的座標。
//! 純計算（整理成文字、選讀法）跟碰系統的部分（desktop_uia、desktop_ocr）分開，前者有單元測試。

use serde_json::Value;

use crate::desktop_capture::{self, Frame, WindowInfo};
use crate::desktop_ocr::{self, Line, Rect};
use crate::desktop_uia::{self, UiElement};

/// 一次最多列幾行：視窗裡的元件可能上千個，全列出來比截圖還貴
const MAX_LINES: usize = 80;
/// 元件名稱太長的截短（長段文字內容通常只是文件本文）
const MAX_NAME_CHARS: usize = 40;
/// UI Automation 讀到的有名字的元件少於這個數，就當作這個程式不支援，改用 OCR
const MIN_UI_ELEMENTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Auto,
    Ui,
    Ocr,
}

fn parse_source(args: &Value) -> Result<Source, String> {
    match args.get("source").and_then(Value::as_str) {
        None | Some("auto") => Ok(Source::Auto),
        Some("ui") => Ok(Source::Ui),
        Some("ocr") => Ok(Source::Ocr),
        Some(other) => Err(format!("source 只能是 auto、ui、ocr，不是「{other}」")),
    }
}

fn clipped_name(name: &str) -> String {
    let squeezed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if squeezed.chars().count() > MAX_NAME_CHARS {
        format!("{}…", squeezed.chars().take(MAX_NAME_CHARS).collect::<String>())
    } else {
        squeezed
    }
}

/// 視窗內的像素座標：(中心, 大小)
type LocalBox = ((i32, i32), (i32, i32));

/// 元件的中心與大小，換算成視窗內的像素座標（純計算）；整個在畫面外的回 None
fn local_box(element: &UiElement, frame: &Frame) -> Option<LocalBox> {
    let (left, top, right, bottom) = element.rect;
    let (width, height) = (right - left, bottom - top);
    let center = (left - frame.origin.0 + width / 2, top - frame.origin.1 + height / 2);
    let is_inside = center.0 >= 0 && center.1 >= 0 && center.0 <= frame.width as i32 && center.1 <= frame.height as i32 && width > 0 && height > 0;
    is_inside.then_some((center, (width, height)))
}

/// UI Automation 的元件整理成文字：由上而下、由左而右，每個「類型｜名稱｜(中心 x,y)｜寬×高」一行（純計算）
fn format_ui(elements: &[UiElement], frame: &Frame, max_lines: usize) -> (String, usize) {
    let mut rows: Vec<(LocalBox, &UiElement)> = elements.iter().filter_map(|element| local_box(element, frame).map(|boxed| (boxed, element))).collect();
    rows.sort_by_key(|((center, _), element)| (center.1, center.0, element.name.clone()));
    rows.dedup_by(|a, b| a.0 == b.0 && a.1.name == b.1.name);
    let total = rows.len();
    let text = rows.iter().take(max_lines).map(|(((x, y), (width, height)), element)| format!("{}｜{}｜({x},{y})｜{width}×{height}", element.kind, clipped_name(&element.name))).collect::<Vec<_>>().join("\n");
    (text, total)
}

/// 一行 OCR 文字的範圍（所有詞的聯集）
fn line_box(line: &Line) -> Option<Rect> {
    desktop_ocr::line_box(line)
}

/// OCR 讀到的字整理成文字：每行「「文字」(中心 x,y)」（純計算）
fn format_ocr(lines: &[Line], max_lines: usize) -> (String, usize) {
    let rows: Vec<(String, (i32, i32))> = lines
        .iter()
        .filter_map(|line| {
            let text = line.iter().map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ");
            let (x, y) = line_box(line)?.center();
            (!text.trim().is_empty()).then(|| (clipped_name(&text), (x.round() as i32, y.round() as i32)))
        })
        .collect();
    let total = rows.len();
    (rows.iter().take(max_lines).map(|(text, (x, y))| format!("「{text}」({x},{y})")).collect::<Vec<_>>().join("\n"), total)
}

fn more_note(total: usize, shown: usize) -> String {
    if total > shown { format!("\n…還有 {} 行沒列（要看更多請縮小範圍：用 desktop_screenshot 的 region，或換 source）", total - shown) } else { String::new() }
}

/// 讀這個視窗：source 是 auto 時先用 UI Automation，讀不到幾個元件才改 OCR
pub(crate) fn summary(window: &WindowInfo, frame: &Frame, language: Option<&str>, max_lines: usize) -> String {
    read_with(window, frame, ReadOptions { source: Source::Auto, language, max_lines })
}

struct ReadOptions<'a> {
    source: Source,
    language: Option<&'a str>,
    max_lines: usize,
}

fn read_with(window: &WindowInfo, frame: &Frame, ReadOptions { source, language, max_lines }: ReadOptions) -> String {
    let header = format!("視窗「{}」{}×{}（(x,y) 是視窗內原尺寸像素的中心，desktop_input 直接用）", window.title, frame.width, frame.height);
    let ui = (source != Source::Ocr).then(|| desktop_uia::elements_of(window.handle));
    let ui_result = ui.as_ref().map(|result| result.as_ref().map(|elements| format_ui(elements, frame, max_lines)));
    let has_enough_ui = matches!(&ui_result, Some(Ok((_, total))) if *total >= MIN_UI_ELEMENTS);
    if source == Source::Ui || has_enough_ui {
        return match ui_result {
            Some(Ok((text, total))) => format!("{header}\n來源：UI Automation，{total} 個有名字的元件\n{text}{}", more_note(total, max_lines)),
            Some(Err(reason)) => format!("{header}\n讀不到元件：{reason}"),
            None => header,
        };
    }
    let ui_note = match &ui_result {
        Some(Ok((_, total))) => format!("UI Automation 只讀到 {total} 個有名字的元件，改用 OCR"),
        Some(Err(reason)) => format!("UI Automation 失敗（{reason}），改用 OCR"),
        None => "用 OCR".to_string(),
    };
    match desktop_ocr::recognize(frame, language) {
        Ok(lines) => {
            let (text, total) = format_ocr(&lines, max_lines);
            if total == 0 { format!("{header}\n來源：{ui_note}，但什麼字都沒讀到（點陣字、太小或對比低的字常會這樣；可以用 desktop_screenshot 看圖）") } else { format!("{header}\n來源：{ui_note}，{total} 行文字\n{text}{}", more_note(total, max_lines)) }
        }
        Err(reason) => format!("{header}\n{ui_note}，但 OCR 也失敗：{reason}"),
    }
}

/// desktop_read：window 或 title 指定一個視窗（讀整個桌面太雜，不支援）
pub fn run(args: &Value) -> Result<String, String> {
    let source = parse_source(args)?;
    let language = args.get("ocr_language").and_then(Value::as_str).filter(|tag| !tag.trim().is_empty());
    let window = desktop_capture::resolve_target(args)?.ok_or("desktop_read 要用 window（編號）或 title（標題片段）指定一個視窗")?;
    let target = Some(window.clone());
    let frame = desktop_capture::capture_frame(&target)?;
    desktop_capture::remember_native_shot(&frame, &target);
    Ok(read_with(&window, &frame, ReadOptions { source, language, max_lines: MAX_LINES }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_ocr::Word;

    fn frame() -> Frame {
        Frame { origin: (100, 200), width: 640, height: 460, bgra: Vec::new() }
    }

    fn element(kind: &str, name: &str, rect: (i32, i32, i32, i32)) -> UiElement {
        UiElement { kind: kind.to_string(), name: name.to_string(), rect }
    }

    #[test]
    fn ui_elements_are_listed_top_to_bottom_with_window_local_centers() {
        let elements = vec![element("按鈕", "导出镜像", (300, 260, 480, 310)), element("按鈕", "执行", (120, 260, 270, 310)), element("文字", "標題", (120, 215, 400, 245)), element("按鈕", "在視窗外", (5000, 5000, 5100, 5100))];
        let (text, total) = format_ui(&elements, &frame(), 10);
        assert_eq!(total, 3);
        assert_eq!(text, "文字｜標題｜(160,30)｜280×30\n按鈕｜执行｜(95,85)｜150×50\n按鈕｜导出镜像｜(290,85)｜180×50");
    }

    #[test]
    fn long_lists_are_cut_and_say_how_many_were_left_out() {
        let elements: Vec<UiElement> = (0..10).map(|n| element("項目", &format!("第{n}項"), (110, 210 + n * 20, 200, 225 + n * 20))).collect();
        let (text, total) = format_ui(&elements, &frame(), 4);
        assert_eq!((text.lines().count(), total), (4, 10));
        assert!(more_note(total, 4).contains("還有 6 行"));
        assert_eq!(more_note(3, 4), "");
    }

    #[test]
    fn long_names_are_shortened_and_spaces_squeezed() {
        assert_eq!(clipped_name("a   b\nc"), "a b c");
        assert!(clipped_name(&"字".repeat(100)).ends_with('…'));
        assert_eq!(clipped_name(&"字".repeat(100)).chars().count(), MAX_NAME_CHARS + 1);
    }

    #[test]
    fn ocr_lines_become_text_with_centers() {
        let word = |text: &str, x: f64| Word { text: text.to_string(), rect: Rect { x, y: 10.0, width: 20.0, height: 20.0 } };
        let lines = vec![vec![word("发现", 0.0), word("设备", 20.0)], vec![]];
        let (text, total) = format_ocr(&lines, 10);
        assert_eq!((text.as_str(), total), ("「发现 设备」(20,20)", 1));
    }

    #[test]
    fn source_defaults_to_auto() {
        assert_eq!(parse_source(&serde_json::json!({})), Ok(Source::Auto));
        assert_eq!(parse_source(&serde_json::json!({ "source": "ocr" })), Ok(Source::Ocr));
        assert!(parse_source(&serde_json::json!({ "source": "x" })).is_err());
    }
}
