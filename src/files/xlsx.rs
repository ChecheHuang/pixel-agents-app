//! Excel（.xlsx）→ 安全的 HTML 表格（給「檔案」分頁的預覽）。
//! 用 calamine 讀檔案裡存的「計算結果」：文字、數字、日期、布林、錯誤值；公式只顯示結果，不顯示公式。
//! 一次只轉一張工作表（切換工作表時再轉），而且每張最多 MAX_ROWS 列 × MAX_COLUMNS 欄：大表格轉成 HTML 很吃記憶體。
//! 支援合併儲存格（colspan／rowspan）、列號與欄名（A、B…）。不含顏色、框線、欄寬、圖表、圖片。
//! 安全：輸出的標籤全由這裡產生，儲存格內容一律跳脫。

use calamine::{Data, Dimensions, Range, Reader, SheetVisible, Xlsx};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

/// 每張工作表最多顯示幾列、幾欄（50 欄 × 1000 列約 5 萬格）
pub const MAX_ROWS: usize = 1000;
pub const MAX_COLUMNS: usize = 50;
/// 最多處理幾個合併區域（壞檔案可能寫幾十萬個）
const MAX_MERGES: usize = 5000;
/// 最多列出幾張工作表
const MAX_SHEETS: usize = 100;
/// 數字最多留幾位有效數字（跟 Excel 一樣 15 位，免得 0.1+0.2 顯示成 0.30000000000000004）
const SIGNIFICANT_DIGITS: usize = 15;
const SECONDS_PER_DAY: i64 = 86_400;

pub struct SheetView {
    pub html: String,
    /// 工作表實際有幾列、幾欄（不是只算顯示的）
    pub row_count: usize,
    pub column_count: usize,
    pub is_truncated: bool,
}

fn escape(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// 0 → A、25 → Z、26 → AA
fn column_name(index: usize) -> String {
    let mut name = String::new();
    let mut rest = index + 1;
    while rest > 0 {
        let remainder = (rest - 1) % 26;
        name.insert(0, char::from(b'A' + remainder as u8));
        rest = (rest - 1) / 26;
    }
    name
}

fn number_text(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    // 先四捨五入到 15 位有效數字再用最短的寫法印出
    let rounded = format!("{:.*e}", SIGNIFICANT_DIGITS - 1, value).parse::<f64>().unwrap_or(value);
    rounded.to_string()
}

fn duration_text(total_seconds: i64) -> String {
    let sign = if total_seconds < 0 { "-" } else { "" };
    let seconds = total_seconds.abs();
    let days = seconds / SECONDS_PER_DAY;
    let rest = seconds % SECONDS_PER_DAY;
    let clock = format!("{}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60);
    if days > 0 {
        format!("{sign}{days} 天 {clock}")
    } else {
        format!("{sign}{clock}")
    }
}

/// 儲存格要顯示的文字（還沒跳脫）
fn cell_text(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => text.clone(),
        Data::Int(value) => value.to_string(),
        Data::Float(value) => number_text(*value),
        Data::Bool(value) => if *value { "TRUE" } else { "FALSE" }.to_string(),
        Data::DateTime(value) if value.is_duration() => value.as_duration().map_or_else(|| value.to_string(), |duration| duration_text(duration.num_seconds())),
        // NaiveDateTime 的文字是「2024-01-02 03:04:05」（有毫秒時後面多 .123）：去掉毫秒；沒有時間的只留日期
        Data::DateTime(value) => value.as_datetime().map_or_else(|| value.to_string(), |moment| date_time_text(&moment.to_string())),
        Data::Error(error) => error.to_string(),
    }
}

fn date_time_text(moment: &str) -> String {
    let without_fraction = moment.split('.').next().unwrap_or(moment);
    without_fraction.strip_suffix(" 00:00:00").unwrap_or(without_fraction).to_string()
}

fn is_number(cell: &Data) -> bool {
    matches!(cell, Data::Int(_) | Data::Float(_))
}

/// 合併區域落在顯示範圍內的部分：左上角（要輸出的那格）帶跨幾列幾欄，其他格子不輸出
struct Merges {
    origins: HashMap<(u32, u32), (u32, u32)>,
    covered: HashSet<(u32, u32)>,
}

fn merges_in_window(merges: &[Dimensions], window: Dimensions) -> Merges {
    let mut result = Merges { origins: HashMap::new(), covered: HashSet::new() };
    for merge in merges.iter().take(MAX_MERGES) {
        let (top, left) = merge.start;
        let (bottom, right) = (merge.end.0.min(window.end.0), merge.end.1.min(window.end.1));
        // 左上角不在顯示範圍內的（起點在範圍外）不處理：沒有格子可以放內容
        if top < window.start.0 || left < window.start.1 || top > window.end.0 || left > window.end.1 {
            continue;
        }
        let (row_span, column_span) = (bottom - top + 1, right - left + 1);
        if row_span == 1 && column_span == 1 {
            continue;
        }
        result.origins.insert((top, left), (row_span, column_span));
        for row in top..=bottom {
            for column in left..=right {
                if (row, column) != (top, left) {
                    result.covered.insert((row, column));
                }
            }
        }
    }
    result
}

/// 一張工作表的資料與合併區域 → HTML 表格。純計算
pub fn render_range(range: &Range<Data>, merges: &[Dimensions]) -> SheetView {
    let (Some(start), Some(end)) = (range.start(), range.end()) else {
        return SheetView { html: String::new(), row_count: 0, column_count: 0, is_truncated: false };
    };
    let (row_count, column_count) = range.get_size();
    let shown_rows = row_count.min(MAX_ROWS);
    let shown_columns = column_count.min(MAX_COLUMNS);
    let window = Dimensions::new(start, (start.0 + shown_rows as u32 - 1, start.1 + shown_columns as u32 - 1));
    let merged = merges_in_window(merges, window);
    let header: String = (0..shown_columns).map(|offset| format!("<th>{}</th>", column_name(start.1 as usize + offset))).collect();
    let body: String = (0..shown_rows)
        .map(|row_offset| {
            let row = start.0 + row_offset as u32;
            let cells: String = (0..shown_columns)
                .filter_map(|column_offset| {
                    let column = start.1 + column_offset as u32;
                    if merged.covered.contains(&(row, column)) {
                        return None;
                    }
                    let cell = range.get_value((row, column)).unwrap_or(&Data::Empty);
                    let spans = merged.origins.get(&(row, column)).map(|(rows, columns)| {
                        let rowspan = if *rows > 1 { format!(" rowspan=\"{rows}\"") } else { String::new() };
                        let colspan = if *columns > 1 { format!(" colspan=\"{columns}\"") } else { String::new() };
                        format!("{colspan}{rowspan}")
                    });
                    let class = if is_number(cell) { " class=\"pa-num\"" } else { "" };
                    Some(format!("<td{class}{}>{}</td>", spans.unwrap_or_default(), escape(&cell_text(cell))))
                })
                .collect();
            format!("<tr><th>{}</th>{cells}</tr>", row + 1)
        })
        .collect();
    let _ = end;
    SheetView { html: format!("<table><thead><tr><th></th>{header}</tr></thead><tbody>{body}</tbody></table>"), row_count, column_count, is_truncated: row_count > shown_rows || column_count > shown_columns }
}

fn open(bytes: &[u8]) -> Result<Xlsx<Cursor<&[u8]>>, String> {
    calamine::open_workbook_from_rs(Cursor::new(bytes)).map_err(|error| format!("不是有效的 .xlsx（有密碼保護或舊版 .xls 請用 Excel 開啟）：{error}"))
}

/// 看得到的工作表名稱（隱藏的不列）；全部都隱藏就全列
fn visible_sheet_names(workbook: &Xlsx<Cursor<&[u8]>>) -> Vec<String> {
    let all = workbook.sheets_metadata();
    let visible: Vec<String> = all.iter().filter(|sheet| sheet.visible == SheetVisible::Visible).map(|sheet| sheet.name.clone()).collect();
    let names = if visible.is_empty() { all.iter().map(|sheet| sheet.name.clone()).collect() } else { visible };
    names.into_iter().take(MAX_SHEETS).collect()
}

pub fn sheet_names(bytes: &[u8]) -> Result<Vec<String>, String> {
    Ok(visible_sheet_names(&open(bytes)?))
}

/// 第 index 張（照 sheet_names 的順序）工作表
pub fn sheet_view(bytes: &[u8], index: usize) -> Result<SheetView, String> {
    let mut workbook = open(bytes)?;
    let name = visible_sheet_names(&workbook).get(index).cloned().ok_or_else(|| format!("沒有第 {} 張工作表", index + 1))?;
    let range = workbook.worksheet_range(&name).map_err(|error| format!("讀取工作表失敗：{error}"))?;
    // 讀不到合併區域只是少了合併的樣子，資料還是對的
    let merges = workbook.merge_cells_by_sheet_name(&name).unwrap_or_default();
    Ok(render_range(&range, &merges))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn range_of(cells: &[((u32, u32), Data)]) -> Range<Data> {
        let mut range = Range::new((0, 0), (cells.iter().map(|(at, _)| at.0).max().unwrap(), cells.iter().map(|(at, _)| at.1).max().unwrap()));
        cells.iter().for_each(|(at, value)| range.set_value(*at, value.clone()));
        range
    }

    #[test]
    fn names_columns_like_excel() {
        assert_eq!([0, 25, 26, 27, 51, 52, 701, 702].map(column_name), ["A", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
    }

    #[test]
    fn formats_values_and_escapes_text() {
        assert_eq!(cell_text(&Data::Float(0.1 + 0.2)), "0.3");
        assert_eq!(cell_text(&Data::Float(3.0)), "3");
        assert_eq!(cell_text(&Data::Float(1234567.891)), "1234567.891");
        assert_eq!(cell_text(&Data::Int(-5)), "-5");
        assert_eq!(cell_text(&Data::Bool(true)), "TRUE");
        assert_eq!(duration_text(3 * 3600 + 5 * 60 + 9), "3:05:09");
        assert_eq!(duration_text(-61), "-0:01:01");
        assert_eq!(date_time_text("2024-01-02 00:00:00"), "2024-01-02");
        assert_eq!(date_time_text("2024-01-02 03:04:05.500"), "2024-01-02 03:04:05");
        let view = render_range(&range_of(&[((0, 0), Data::String("<script>alert(1)</script>".into())), ((0, 1), Data::Float(2.5))]), &[]);
        assert!(view.html.contains("<td>&lt;script&gt;alert(1)&lt;/script&gt;</td>") && view.html.contains("<td class=\"pa-num\">2.5</td>"), "{}", view.html);
        assert!(!view.html.contains("<script"));
    }

    #[test]
    fn renders_headers_row_numbers_and_merged_cells() {
        let range = range_of(&[((0, 0), Data::String("標題".into())), ((1, 0), Data::Int(1)), ((1, 1), Data::Int(2)), ((1, 2), Data::Int(3))]);
        let merge = Dimensions::new((0, 0), (0, 2));
        let view = render_range(&range, &[merge]);
        assert!(view.html.contains("<th></th><th>A</th><th>B</th><th>C</th>"), "{}", view.html);
        assert!(view.html.contains("<tr><th>1</th><td colspan=\"3\">標題</td></tr>"), "{}", view.html);
        assert!(view.html.contains("<tr><th>2</th><td class=\"pa-num\">1</td>"), "{}", view.html);
        assert_eq!((view.row_count, view.column_count, view.is_truncated), (2, 3, false));
    }

    #[test]
    fn truncates_big_sheets_and_handles_empty_ones() {
        let range = range_of(&[((MAX_ROWS as u32 + 9, MAX_COLUMNS as u32 + 4), Data::Int(1))]);
        let view = render_range(&range, &[]);
        assert!(view.is_truncated);
        assert_eq!((view.row_count, view.column_count), (MAX_ROWS + 10, MAX_COLUMNS + 5));
        assert_eq!(view.html.matches("<tr>").count(), MAX_ROWS + 1);
        let empty = render_range(&Range::<Data>::empty(), &[]);
        assert!(empty.html.is_empty() && empty.row_count == 0);
    }

    fn build_xlsx() -> Vec<u8> {
        let parts: [(&str, &str); 5] = [
            ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/><Override PartName=\"/xl/worksheets/sheet2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>"),
            ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"),
            ("xl/workbook.xml", "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"資料\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"隱藏\" sheetId=\"2\" state=\"hidden\" r:id=\"rId2\"/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet2.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>姓名</t></is></c><c r=\"B1\" t=\"inlineStr\"><is><t>分數</t></is></c></row><row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>小明</t></is></c><c r=\"B2\"><v>95.5</v></c></row></sheetData><mergeCells count=\"1\"><mergeCell ref=\"C1:D1\"/></mergeCells></worksheet>"),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, content) in parts.iter().chain([("xl/worksheets/sheet2.xml", "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData/></worksheet>")].iter()) {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_a_real_workbook_and_hides_hidden_sheets() {
        let bytes = build_xlsx();
        assert_eq!(sheet_names(&bytes).unwrap(), vec!["資料"]);
        let view = sheet_view(&bytes, 0).unwrap();
        assert!(view.html.contains("<td>姓名</td><td>分數</td>") && view.html.contains("<td>小明</td><td class=\"pa-num\">95.5</td>"), "{}", view.html);
        assert!(sheet_view(&bytes, 1).is_err());
        assert!(sheet_names(b"not a zip").unwrap_err().contains("不是有效的 .xlsx"));
    }
}
