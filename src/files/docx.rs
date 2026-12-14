//! Word（.docx）→ 安全的 HTML（給「檔案」分頁的預覽）。
//! .docx 是 zip，裡面放 XML：只讀 word/document.xml、樣式（判斷標題）、編號（判斷項目符號或數字）、關聯檔（圖片與連結）。
//! 支援：標題、段落（對齊）、粗體／斜體／底線／刪除線／上下標、項目清單（含巢狀與接續編號）、表格（合併儲存格）、內嵌圖片、超連結。
//! 不支援（直接略過）：頁首頁尾、註解、追蹤修訂的刪除內容、文字方塊、公式、顏色與字型。
//!
//! 安全：輸出的標籤全由這裡產生（白名單），文件裡的文字一律跳脫；連結只留 http／https／mailto；
//! 外部圖片不載入；圖片只收 png／jpeg／gif／bmp／webp（svg 不收）；zip 內每個部分、圖片總量都有上限，擋掉解壓縮炸彈。

use super::markdown::is_safe_url;
use base64::Engine;
use roxmltree::{Document, Node};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use zip::{result::ZipError, ZipArchive};

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// zip 裡每個 XML 檔解壓後最多多大
const MAX_PART_BYTES: u64 = 20_000_000;
/// 單張圖片最多多大（跟「檔案」分頁看圖片的上限一致）
const MAX_IMAGE_BYTES: u64 = 8_000_000;
/// 一份文件所有圖片加起來最多多大（base64 後會再大三分之一，要傳進頁面）
const MAX_TOTAL_IMAGE_BYTES: u64 = 24_000_000;
/// 表格裡再放表格最多幾層
const MAX_TABLE_DEPTH: usize = 6;
/// 清單最多幾層
const MAX_LIST_DEPTH: usize = 6;
/// 儲存格橫跨欄數的上限（壞檔案可能寫幾十億）
const MAX_COLUMN_SPAN: usize = 1000;
/// Word 的圖片尺寸單位 EMU：9525 EMU＝1 像素
const EMU_PER_PIXEL: i64 = 9525;
const HEADING_MAX_LEVEL: u8 = 6;

/// 關聯檔裡的一筆：圖片或連結的目標
struct Relationship {
    target: String,
    is_external: bool,
}

/// 編號定義：numId → abstractNumId，以及 (abstractNumId, 層級) → 格式（bullet、decimal…）
#[derive(Default)]
struct Numbering {
    abstract_of: HashMap<String, String>,
    formats: HashMap<(String, usize), String>,
}

impl Numbering {
    /// 這個編號在這一層是不是數字（不是項目符號）；查不到就當項目符號
    fn is_ordered(&self, num_id: &str, level: usize) -> bool {
        let Some(abstract_id) = self.abstract_of.get(num_id) else { return false };
        self.formats.get(&(abstract_id.clone(), level)).is_some_and(|format| !matches!(format.as_str(), "bullet" | "none"))
    }
}

enum ParagraphKind {
    Heading(u8),
    ListItem { is_ordered: bool, level: usize, num_id: String },
    Plain,
}

#[derive(PartialEq, Clone, Copy)]
enum Merge {
    None,
    /// 垂直合併的第一格
    Start,
    /// 被上面合併進去的格子（不輸出）
    Continue,
}

struct TableCell {
    column: usize,
    span: usize,
    merge: Merge,
    is_header: bool,
    html: String,
}

/// 一串區塊（段落、清單、表格）的輸出：清單要跨段落接起來，所以要記得目前開著哪幾層
#[derive(Default)]
struct BlockWriter {
    html: String,
    /// 目前開著的清單，由外而內；true＝數字清單。每一層都有一個還沒關的 <li>
    open_lists: Vec<bool>,
    is_last_blank: bool,
}

impl BlockWriter {
    fn push_block(&mut self, html: &str) {
        self.html.push_str(html);
        self.is_last_blank = false;
    }

    /// 空段落是 Word 用來留白的；連續的空段落只留一個，免得空出一大片
    fn push_blank(&mut self) {
        if !self.is_last_blank {
            self.html.push_str("<p><br></p>");
        }
        self.is_last_blank = true;
    }

    fn open_list(&mut self, is_ordered: bool, start: u32) {
        let tag = if is_ordered { "ol" } else { "ul" };
        if is_ordered && start > 1 {
            self.html.push_str(&format!("<{tag} start=\"{start}\"><li>"));
        } else {
            self.html.push_str(&format!("<{tag}><li>"));
        }
        self.open_lists.push(is_ordered);
    }

    fn close_top_list(&mut self) {
        let Some(is_ordered) = self.open_lists.pop() else { return };
        self.html.push_str(if is_ordered { "</li></ol>" } else { "</li></ul>" });
    }

    fn close_lists(&mut self) {
        while !self.open_lists.is_empty() {
            self.close_top_list();
        }
    }

    /// 加一個清單項目：number 是它在這一層的第幾項（接續編號用）
    fn push_list_item(&mut self, item: ListItem) {
        let depth = item.level + 1;
        while self.open_lists.len() > depth {
            self.close_top_list();
        }
        if self.open_lists.len() == depth {
            if self.open_lists.last() == Some(&item.is_ordered) {
                self.html.push_str("</li><li>");
            } else {
                // 同一層但數字／符號換了：另開一個清單
                self.close_top_list();
                self.open_list(item.is_ordered, item.number);
            }
        } else {
            while self.open_lists.len() < depth {
                let is_target_level = self.open_lists.len() + 1 == depth;
                self.open_list(item.is_ordered, if is_target_level { item.number } else { 1 });
            }
        }
        self.html.push_str(item.content);
        self.is_last_blank = false;
    }

    fn finish(mut self) -> String {
        self.close_lists();
        self.html
    }
}

struct ListItem<'a> {
    is_ordered: bool,
    level: usize,
    number: u32,
    content: &'a str,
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

fn is_w(node: Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name && node.tag_name().namespace() == Some(W_NS)
}

fn w_attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((W_NS, name))
}

fn child_w<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| is_w(*child, name))
}

/// <w:b/>、<w:b w:val="1"/> 是開；<w:b w:val="0"/> 是關
fn is_toggle_on(node: Node) -> bool {
    !matches!(w_attr(node, "val"), Some("0" | "false" | "off" | "none"))
}

fn wrap(tag: &str, is_enabled: bool, inner: String) -> String {
    if is_enabled && !inner.is_empty() {
        format!("<{tag}>{inner}</{tag}>")
    } else {
        inner
    }
}

fn alignment_style(paragraph_properties: Option<Node>) -> &'static str {
    let value = paragraph_properties.and_then(|properties| child_w(properties, "jc")).and_then(|node| w_attr(node, "val"));
    match value {
        Some("center") => " style=\"text-align:center\"",
        Some("right" | "end") => " style=\"text-align:right\"",
        Some("both" | "distribute") => " style=\"text-align:justify\"",
        _ => "",
    }
}

/// 樣式名稱（小寫）或大綱層級 → 標題層級；不是標題回 None
fn heading_level(style_name: &str, paragraph_properties: Option<Node>) -> Option<u8> {
    if style_name == "title" {
        return Some(1);
    }
    let from_style = style_name.strip_prefix("heading").and_then(|rest| rest.trim().parse::<u8>().ok()).filter(|level| *level >= 1);
    let from_outline = || {
        let outline = paragraph_properties.and_then(|properties| child_w(properties, "outlineLvl")).and_then(|node| w_attr(node, "val"))?;
        outline.parse::<u8>().ok().filter(|level| *level < HEADING_MAX_LEVEL).map(|level| level + 1)
    };
    from_style.map(|level| level.min(HEADING_MAX_LEVEL)).or_else(from_outline)
}

fn image_mime(path: &str) -> Option<&'static str> {
    let extension = path.rsplit('.').next()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// 關聯檔裡的目標路徑（相對於 word/）→ zip 裡的完整路徑，並處理 ./ 與 ../
fn part_path(target: &str) -> String {
    let joined = match target.strip_prefix('/') {
        Some(absolute) => absolute.to_string(),
        None => format!("word/{target}"),
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

fn read_part<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Option<String>, String> {
    let file = match archive.by_name(name) {
        Ok(file) => file,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(format!("讀取 {name} 失敗：{error}")),
    };
    let mut bytes = Vec::new();
    // 檔頭宣告的大小可以造假：實際讀多少就擋多少
    file.take(MAX_PART_BYTES + 1).read_to_end(&mut bytes).map_err(|error| format!("讀取 {name} 失敗：{error}"))?;
    if bytes.len() as u64 > MAX_PART_BYTES {
        return Err(format!("{name} 解壓後太大，不預覽"));
    }
    Ok(Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()))
}

fn parse_relationships(xml: &str) -> HashMap<String, Relationship> {
    // 關聯檔壞掉只會讓圖片與連結消失，文字還是能看：當作沒有
    let Ok(document) = Document::parse(xml) else { return HashMap::new() };
    document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        .filter_map(|node| {
            let id = node.attribute("Id")?;
            let target = node.attribute("Target")?;
            Some((id.to_string(), Relationship { target: target.to_string(), is_external: node.attribute("TargetMode") == Some("External") }))
        })
        .collect()
}

/// styleId → 樣式名稱（小寫）。Word 內建樣式的名稱不分語系都是英文（heading 1、title…）
fn parse_style_names(xml: &str) -> HashMap<String, String> {
    // 樣式檔壞掉只會讓標題變成一般段落
    let Ok(document) = Document::parse(xml) else { return HashMap::new() };
    document
        .root_element()
        .children()
        .filter(|node| is_w(*node, "style"))
        .filter_map(|style| {
            let id = w_attr(style, "styleId")?;
            let name = child_w(style, "name").and_then(|node| w_attr(node, "val"))?;
            Some((id.to_string(), name.to_lowercase()))
        })
        .collect()
}

fn parse_numbering(xml: &str) -> Numbering {
    // 編號檔壞掉只會讓清單變成項目符號
    let Ok(document) = Document::parse(xml) else { return Numbering::default() };
    let mut numbering = Numbering::default();
    for node in document.root_element().children() {
        if is_w(node, "abstractNum") {
            let Some(abstract_id) = w_attr(node, "abstractNumId") else { continue };
            for level in node.children().filter(|child| is_w(*child, "lvl")) {
                let index = w_attr(level, "ilvl").and_then(|value| value.parse::<usize>().ok());
                let format = child_w(level, "numFmt").and_then(|format| w_attr(format, "val"));
                if let (Some(index), Some(format)) = (index, format) {
                    numbering.formats.insert((abstract_id.to_string(), index), format.to_string());
                }
            }
        } else if is_w(node, "num") {
            let abstract_id = child_w(node, "abstractNumId").and_then(|child| w_attr(child, "val"));
            if let (Some(num_id), Some(abstract_id)) = (w_attr(node, "numId"), abstract_id) {
                numbering.abstract_of.insert(num_id.to_string(), abstract_id.to_string());
            }
        }
    }
    numbering
}

struct Converter<'a> {
    archive: RefCell<ZipArchive<Cursor<&'a [u8]>>>,
    relationships: HashMap<String, Relationship>,
    style_names: HashMap<String, String>,
    numbering: Numbering,
    image_bytes_left: Cell<u64>,
    /// (numId, 層級) → 目前數到第幾項：被標題等打斷的數字清單要接續，不是重頭編
    counters: RefCell<HashMap<(String, usize), u32>>,
}

impl Converter<'_> {
    fn blocks(&self, parent: Node, depth: usize) -> String {
        let mut writer = BlockWriter::default();
        self.write_blocks(parent, depth, &mut writer);
        writer.finish()
    }

    fn write_blocks(&self, parent: Node, depth: usize, writer: &mut BlockWriter) {
        for child in parent.children().filter(|child| child.is_element()) {
            if is_w(child, "p") {
                self.write_paragraph(child, writer);
            } else if is_w(child, "tbl") {
                writer.close_lists();
                // 表格套太深的當作壞檔案，略過
                if depth < MAX_TABLE_DEPTH {
                    writer.push_block(&self.table(child, depth));
                }
            } else if is_w(child, "sdt") {
                // 內容控制項（目錄、欄位）：只看裡面的內容
                if let Some(content) = child_w(child, "sdtContent") {
                    self.write_blocks(content, depth, writer);
                }
            }
        }
    }

    fn classify(&self, paragraph: Node) -> ParagraphKind {
        let properties = child_w(paragraph, "pPr");
        let style_id = properties.and_then(|node| child_w(node, "pStyle")).and_then(|node| w_attr(node, "val")).unwrap_or_default();
        let style_name = self.style_names.get(style_id).cloned().unwrap_or_else(|| style_id.to_lowercase());
        if let Some(level) = heading_level(&style_name, properties) {
            return ParagraphKind::Heading(level);
        }
        if let Some(numbering) = properties.and_then(|node| child_w(node, "numPr")) {
            let num_id = child_w(numbering, "numId").and_then(|node| w_attr(node, "val")).unwrap_or("0");
            // numId 0＝明確取消這段的編號
            if num_id == "0" {
                return ParagraphKind::Plain;
            }
            let level = child_w(numbering, "ilvl").and_then(|node| w_attr(node, "val")).and_then(|value| value.parse::<usize>().ok()).unwrap_or(0).min(MAX_LIST_DEPTH - 1);
            return ParagraphKind::ListItem { is_ordered: self.numbering.is_ordered(num_id, level), level, num_id: num_id.to_string() };
        }
        // 套「清單項目符號／清單編號」樣式、編號寫在樣式裡的段落
        if style_name.starts_with("list bullet") {
            return ParagraphKind::ListItem { is_ordered: false, level: 0, num_id: "style:bullet".to_string() };
        }
        if style_name.starts_with("list number") {
            return ParagraphKind::ListItem { is_ordered: true, level: 0, num_id: "style:number".to_string() };
        }
        ParagraphKind::Plain
    }

    /// 這個編號在這一層的下一項是第幾項；上層推進了，下層從頭數
    fn next_number(&self, num_id: &str, level: usize) -> u32 {
        let mut counters = self.counters.borrow_mut();
        counters.retain(|(id, counted_level), _| id != num_id || *counted_level <= level);
        let count = counters.entry((num_id.to_string(), level)).or_insert(0);
        *count += 1;
        *count
    }

    fn write_paragraph(&self, paragraph: Node, writer: &mut BlockWriter) {
        let inline = self.inline(paragraph);
        let is_blank = inline.trim().is_empty();
        let align = alignment_style(child_w(paragraph, "pPr"));
        match self.classify(paragraph) {
            ParagraphKind::Heading(level) => {
                writer.close_lists();
                if !is_blank {
                    writer.push_block(&format!("<h{level}{align}>{inline}</h{level}>"));
                }
            }
            ParagraphKind::ListItem { is_ordered, level, num_id } => {
                let number = self.next_number(&num_id, level);
                writer.push_list_item(ListItem { is_ordered, level, number, content: &inline });
            }
            ParagraphKind::Plain => {
                writer.close_lists();
                if is_blank {
                    writer.push_blank();
                } else {
                    writer.push_block(&format!("<p{align}>{inline}</p>"));
                }
            }
        }
    }

    /// 段落（或連結等）裡面的文字、圖片
    fn inline(&self, parent: Node) -> String {
        parent
            .children()
            .filter(|child| child.is_element() && child.tag_name().namespace() == Some(W_NS))
            .map(|child| match child.tag_name().name() {
                "r" => self.run(child),
                "hyperlink" => self.hyperlink(child),
                // 修訂的新增內容、欄位、智慧標籤：照一般內容；修訂的刪除（del）不顯示，所以不列在這裡
                "ins" | "fldSimple" | "smartTag" | "customXml" => self.inline(child),
                "sdt" => child_w(child, "sdtContent").map(|content| self.inline(content)).unwrap_or_default(),
                _ => String::new(),
            })
            .collect()
    }

    fn hyperlink(&self, link: Node) -> String {
        let inner = self.inline(link);
        let href = link
            .attribute((R_NS, "id"))
            .and_then(|id| self.relationships.get(id))
            .filter(|relationship| relationship.is_external)
            .map(|relationship| relationship.target.as_str())
            .filter(|target| is_safe_url(target));
        match href {
            Some(target) => format!("<a href=\"{}\" rel=\"noreferrer\">{inner}</a>", escape(target)),
            None => inner,
        }
    }

    fn run(&self, run: Node) -> String {
        let properties = child_w(run, "rPr");
        let flag = |name: &str| properties.and_then(|node| child_w(node, name)).is_some_and(is_toggle_on);
        if properties.and_then(|node| child_w(node, "vanish")).is_some() {
            return String::new();
        }
        let vertical = properties.and_then(|node| child_w(node, "vertAlign")).and_then(|node| w_attr(node, "val"));
        let body: String = run
            .children()
            .filter(|child| child.is_element() && child.tag_name().namespace() == Some(W_NS))
            .map(|child| match child.tag_name().name() {
                "t" => escape(child.text().unwrap_or_default()),
                "tab" => "\t".to_string(),
                "br" if w_attr(child, "type") == Some("page") => String::new(),
                "br" | "cr" => "<br>".to_string(),
                "noBreakHyphen" => "\u{2011}".to_string(),
                "drawing" | "pict" => self.image(child),
                _ => String::new(),
            })
            .collect();
        let formatted = wrap("strong", flag("b"), body);
        let formatted = wrap("em", flag("i"), formatted);
        let formatted = wrap("u", flag("u"), formatted);
        let formatted = wrap("s", flag("strike") || flag("dstrike"), formatted);
        let formatted = wrap("sup", vertical == Some("superscript"), formatted);
        wrap("sub", vertical == Some("subscript"), formatted)
    }

    /// 圖片：內嵌的轉成 data URI；其他（外部連結、不支援的格式、太大）換成說明文字
    fn image(&self, drawing: Node) -> String {
        let find = |name: &str| drawing.descendants().find(|node| node.is_element() && node.tag_name().name() == name);
        let relationship_id = find("blip").and_then(|node| node.attribute((R_NS, "embed"))).or_else(|| find("imagedata").and_then(|node| node.attribute((R_NS, "id"))));
        // 沒有圖片的繪圖（圖案、文字方塊）略過
        let Some(relationship_id) = relationship_id else { return String::new() };
        let alt = find("docPr").and_then(|node| node.attribute("descr")).unwrap_or_default();
        let width = find("extent").and_then(|node| node.attribute("cx")).and_then(|value| value.parse::<i64>().ok()).map(|emu| emu / EMU_PER_PIXEL).filter(|pixels| *pixels > 0);
        match self.load_image(relationship_id) {
            Ok((mime, data)) => {
                let width_attribute = width.map(|pixels| format!(" width=\"{pixels}\"")).unwrap_or_default();
                format!("<img alt=\"{}\" src=\"data:{mime};base64,{data}\"{width_attribute}>", escape(alt))
            }
            Err(reason) => format!("<span class=\"pa-docx-missing\">🖼 {}（{reason}）</span>", escape(if alt.is_empty() { "圖片" } else { alt })),
        }
    }

    fn load_image(&self, relationship_id: &str) -> Result<(&'static str, String), &'static str> {
        let relationship = self.relationships.get(relationship_id).ok_or("找不到圖片")?;
        if relationship.is_external {
            return Err("外部圖片不載入");
        }
        let path = part_path(&relationship.target);
        let mime = image_mime(&path).ok_or("不支援的圖片格式")?;
        let mut archive = self.archive.borrow_mut();
        let file = archive.by_name(&path).map_err(|_| "找不到圖片")?;
        if file.size() > MAX_IMAGE_BYTES {
            return Err("圖片太大");
        }
        let mut bytes = Vec::new();
        file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "圖片讀取失敗")?;
        let size = bytes.len() as u64;
        if size > MAX_IMAGE_BYTES {
            return Err("圖片太大");
        }
        if size > self.image_bytes_left.get() {
            return Err("圖片總量太大，不顯示");
        }
        self.image_bytes_left.set(self.image_bytes_left.get() - size);
        Ok((mime, base64::engine::general_purpose::STANDARD.encode(bytes)))
    }

    fn table(&self, table: Node, depth: usize) -> String {
        let rows: Vec<Vec<TableCell>> = table.children().filter(|child| is_w(*child, "tr")).map(|row| self.row(row, depth)).collect();
        let body: String = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let cells: String = row
                    .iter()
                    .filter(|cell| cell.merge != Merge::Continue)
                    .map(|cell| {
                        let tag = if cell.is_header { "th" } else { "td" };
                        let colspan = if cell.span > 1 { format!(" colspan=\"{}\"", cell.span) } else { String::new() };
                        // 往下數有幾列在同一欄接著「被合併」：連續的才算
                        let merged_below = rows[index + 1..].iter().take_while(|next| next.iter().any(|other| other.column == cell.column && other.merge == Merge::Continue)).count();
                        let rowspan = if cell.merge == Merge::Start && merged_below > 0 { format!(" rowspan=\"{}\"", merged_below + 1) } else { String::new() };
                        format!("<{tag}{colspan}{rowspan}>{}</{tag}>", cell.html)
                    })
                    .collect();
                format!("<tr>{cells}</tr>")
            })
            .collect();
        format!("<table><tbody>{body}</tbody></table>")
    }

    fn row(&self, row: Node, depth: usize) -> Vec<TableCell> {
        let properties = child_w(row, "trPr");
        let is_header = properties.is_some_and(|node| child_w(node, "tblHeader").is_some());
        let mut column = properties.and_then(|node| child_w(node, "gridBefore")).and_then(|node| w_attr(node, "val")).and_then(|value| value.parse::<usize>().ok()).unwrap_or(0).min(MAX_COLUMN_SPAN);
        row.children()
            .filter(|child| is_w(*child, "tc"))
            .map(|cell| {
                let cell_properties = child_w(cell, "tcPr");
                let span = cell_properties.and_then(|node| child_w(node, "gridSpan")).and_then(|node| w_attr(node, "val")).and_then(|value| value.parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLUMN_SPAN);
                let merge = match cell_properties.and_then(|node| child_w(node, "vMerge")) {
                    None => Merge::None,
                    Some(node) if w_attr(node, "val") == Some("restart") => Merge::Start,
                    Some(_) => Merge::Continue,
                };
                let html = if merge == Merge::Continue { String::new() } else { self.blocks(cell, depth + 1) };
                let converted = TableCell { column, span, merge, is_header, html };
                column += span;
                converted
            })
            .collect()
    }
}

/// .docx 的位元組 → 清理過、可以直接放進頁面的 HTML。壞檔案、加密檔、舊版 .doc 回錯誤說明
pub fn to_safe_html(bytes: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("不是有效的 .docx（有密碼保護或舊版 .doc 請用 Word 開啟）：{error}"))?;
    let document_xml = read_part(&mut archive, "word/document.xml")?.ok_or("找不到 word/document.xml，這可能不是 Word 文件")?;
    let relationships = read_part(&mut archive, "word/_rels/document.xml.rels")?.map(|xml| parse_relationships(&xml)).unwrap_or_default();
    let style_names = read_part(&mut archive, "word/styles.xml")?.map(|xml| parse_style_names(&xml)).unwrap_or_default();
    let numbering = read_part(&mut archive, "word/numbering.xml")?.map(|xml| parse_numbering(&xml)).unwrap_or_default();
    // roxmltree 預設不收 DTD，所以沒有 XML 實體展開炸彈
    let document = Document::parse(&document_xml).map_err(|error| format!("文件內容解析失敗：{error}"))?;
    let body = child_w(document.root_element(), "body").ok_or("文件沒有內容")?;
    let converter = Converter { archive: RefCell::new(archive), relationships, style_names, numbering, image_bytes_left: Cell::new(MAX_TOTAL_IMAGE_BYTES), counters: RefCell::new(HashMap::new()) };
    Ok(converter.blocks(body, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    const PNG: [u8; 4] = [0x89, b'P', b'N', b'G'];

    fn document(body: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{body}</w:body></w:document>"
        )
    }

    fn build_docx(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in parts {
            writer.start_file(*name, SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn convert(body: &str) -> String {
        to_safe_html(&build_docx(&[("word/document.xml", document(body).as_bytes())])).unwrap()
    }

    fn paragraph(text: &str) -> String {
        format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
    }

    #[test]
    fn converts_headings_formatting_and_escapes_text() {
        let styles = format!("<w:styles xmlns:w=\"{W_NS}\"><w:style w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/></w:style></w:styles>");
        let body = format!(
            "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>標題</w:t></w:r></w:p>\
             <w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/><w:i w:val=\"0\"/></w:rPr><w:t>粗體</w:t></w:r><w:r><w:t>&lt;script&gt;x&lt;/script&gt;</w:t></w:r></w:p>"
        );
        let html = to_safe_html(&build_docx(&[("word/document.xml", document(&body).as_bytes()), ("word/styles.xml", styles.as_bytes())])).unwrap();
        assert!(html.contains("<h1>標題</h1>"));
        assert!(html.contains("<p style=\"text-align:center\"><strong>粗體</strong>&lt;script&gt;x&lt;/script&gt;</p>"), "{html}");
        assert!(!html.contains("<em>") && !html.contains("<script"));
    }

    #[test]
    fn nests_lists_and_continues_numbering_after_an_interruption() {
        let numbering = format!(
            "<w:numbering xmlns:w=\"{W_NS}\"><w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"decimal\"/></w:lvl><w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"bullet\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
        );
        let item = |level: u32, text: &str| format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>");
        let body = format!("{}{}{}{}{}", item(0, "甲"), item(1, "子"), item(0, "乙"), paragraph("中斷"), item(0, "丙"));
        let html = to_safe_html(&build_docx(&[("word/document.xml", document(&body).as_bytes()), ("word/numbering.xml", numbering.as_bytes())])).unwrap();
        assert_eq!(html, "<ol><li>甲<ul><li>子</li></ul></li><li>乙</li></ol><p>中斷</p><ol start=\"3\"><li>丙</li></ol>");
    }

    #[test]
    fn merges_table_cells() {
        let cell = |properties: &str, text: &str| format!("<w:tc><w:tcPr>{properties}</w:tcPr>{}</w:tc>", paragraph(text));
        let body = format!(
            "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("<w:vMerge w:val=\"restart\"/>", "A"),
            cell("<w:gridSpan w:val=\"2\"/>", "B"),
            cell("<w:vMerge/>", ""),
            cell("", "C"),
        );
        let html = convert(&body);
        assert!(html.contains("<td rowspan=\"2\"><p>A</p></td>") && html.contains("<td colspan=\"2\"><p>B</p></td>"), "{html}");
        // 被合併的那格不輸出，所以第二列只有 C 一格
        assert!(html.contains("<tr><td><p>C</p></td></tr>"), "{html}");
    }

    #[test]
    fn embeds_images_keeps_safe_links_and_replaces_the_rest() {
        let relationships = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Target=\"media/a.png\"/><Relationship Id=\"rId2\" Target=\"media/b.emf\"/>\
             <Relationship Id=\"rId3\" Target=\"https://example.com/\" TargetMode=\"External\"/>\
             <Relationship Id=\"rId4\" Target=\"javascript:alert(1)\" TargetMode=\"External\"/></Relationships>"
        );
        let drawing = |id: &str| format!("<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"952500\" cy=\"952500\"/><wp:docPr id=\"1\" name=\"x\" descr=\"貓\"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed=\"{id}\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>");
        let link = |id: &str, text: &str| format!("<w:p><w:hyperlink r:id=\"{id}\"><w:r><w:t>{text}</w:t></w:r></w:hyperlink></w:p>");
        let body = format!("{}{}{}{}", drawing("rId1"), drawing("rId2"), link("rId3", "好"), link("rId4", "壞"));
        let html = to_safe_html(&build_docx(&[("word/document.xml", document(&body).as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/a.png", &PNG), ("word/media/b.emf", b"x")])).unwrap();
        assert!(html.contains("<img alt=\"貓\" src=\"data:image/png;base64,iVBORw==\" width=\"100\">"), "{html}");
        assert!(html.contains("不支援的圖片格式"), "{html}");
        assert!(html.contains("<a href=\"https://example.com/\" rel=\"noreferrer\">好</a>"));
        assert!(html.contains("<p>壞</p>") && !html.contains("javascript"), "{html}");
    }

    #[test]
    fn skips_oversized_images_and_rejects_bad_files() {
        let relationships = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Target=\"media/big.png\"/></Relationships>";
        let big = vec![0u8; MAX_IMAGE_BYTES as usize + 1];
        let body = "<w:p><w:r><w:drawing><a:blip r:embed=\"rId1\"/></w:drawing></w:r></w:p>";
        let html = to_safe_html(&build_docx(&[("word/document.xml", document(body).as_bytes()), ("word/_rels/document.xml.rels", relationships.as_bytes()), ("word/media/big.png", &big)])).unwrap();
        assert!(html.contains("圖片太大") && !html.contains("<img"), "{html}");

        assert!(to_safe_html(b"not a zip").is_err());
        assert!(to_safe_html(&build_docx(&[("readme.txt", b"x")])).unwrap_err().contains("word/document.xml"));
    }

    #[test]
    fn collapses_blank_paragraphs_and_hides_deleted_text() {
        let body = format!("{}<w:p/><w:p/>{}<w:p><w:del><w:r><w:delText>刪掉</w:delText></w:r></w:del><w:r><w:t>留下</w:t></w:r></w:p>", paragraph("一"), paragraph("二"));
        assert_eq!(convert(&body), "<p>一</p><p><br></p><p>二</p><p>留下</p>");
    }

    #[test]
    fn resolves_part_paths() {
        assert_eq!(part_path("media/a.png"), "word/media/a.png");
        assert_eq!(part_path("../customXml/a.png"), "customXml/a.png");
        assert_eq!(part_path("/word/media/a.png"), "word/media/a.png");
    }
}
