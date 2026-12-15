//! Markdown → 安全的 HTML（給「檔案」分頁的預覽）。
//! 安全做法：Markdown 裡寫的原始 HTML（<script>、<img onerror=…>）一律當純文字跳脫，不會被當成標籤執行；
//! 連結只留 http／https／mailto、頁內錨點（#…）和專案內的相對路徑（改寫成相對於專案根目錄），其餘（javascript:、data:、file:、專案外）去掉連結只留文字；
//! 圖片只載入專案內的相對路徑（讀成 data URL 內嵌），網址圖片不載入（避免打開文件就被對外追蹤），改成顯示替代文字。
//! 另外：標題加上 id（給目錄、頁內連結用）、程式碼區塊依語言上色。

use super::highlight::{self, Palette, Token};
use pulldown_cmark::{html::push_html, CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

/// 標題 id 的前綴：免得跟頁面上其他元素的 id（例如 root）撞名
const HEADING_ID_PREFIX: &str = "md-";

/// 連結網址能不能保留
pub(super) fn is_safe_url(url: &str) -> bool {
    let lowered = url.trim().to_ascii_lowercase();
    lowered.starts_with("http://") || lowered.starts_with("https://") || lowered.starts_with("mailto:") || lowered.starts_with('#')
}

/// 沒有網址協定的相對路徑。瀏覽器解析網址時會忽略 tab、換行，所以「java\tscript:」這種不能放行：
/// 控制字元、空白（一般空格除外）、第一段（／？＃ 之前）含冒號的都不算
fn is_relative_link(url: &str) -> bool {
    !url.is_empty()
        && !url.starts_with(['/', '\\'])
        && !url.chars().any(|c| c.is_control() || (c.is_whitespace() && c != ' '))
        && !url.split(['/', '?', '#']).next().unwrap_or_default().contains(':')
}

fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// Markdown 檔裡寫的相對路徑 → 相對於專案根目錄的路徑（用 / 分隔）。
/// 去掉 ?query 與 #fragment、解開 %20 之類的編碼、處理 . 與 ..；指到專案外、純錨點、有網址協定或磁碟代號（C:）的回 None
pub(super) fn project_path_of(markdown_path: &str, link: &str) -> Option<String> {
    let without_suffix = link.split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decoded(without_suffix)?;
    if decoded.is_empty() || decoded.starts_with('/') || decoded.contains(['\\', ':']) {
        return None;
    }
    let mut parts: Vec<&str> = markdown_path.split('/').collect();
    parts.pop();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            normal => parts.push(normal),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 標題文字 → id 用的片段：英數與中文等文字轉小寫，空白、- 、_ 變 -，其他標點丟掉（跟 GitHub 的做法接近）
fn slugify(text: &str) -> String {
    let slug: String = text
        .trim()
        .chars()
        .flat_map(|c| match c {
            c if c.is_alphanumeric() => c.to_lowercase().collect::<Vec<char>>(),
            ' ' | '-' | '_' => vec!['-'],
            _ => Vec::new(),
        })
        .collect();
    if slug.is_empty() { "section".to_string() } else { slug }
}

/// 一段事件裡的純文字（標題的 id、圖片的替代文字用）
fn plain_text(events: &[Event]) -> String {
    events
        .iter()
        .map(|event| match event {
            Event::Text(text) | Event::Code(text) => text.as_ref(),
            Event::SoftBreak | Event::HardBreak => " ",
            _ => "",
        })
        .collect()
}

fn token_html(token: &Token) -> String {
    let text = escape_html(&token.text);
    let styles: Vec<&str> = [
        (token.bits & highlight::BOLD != 0).then_some("font-weight:700"),
        (token.bits & highlight::ITALIC != 0).then_some("font-style:italic"),
        (token.bits & highlight::UNDERLINE != 0).then_some("text-decoration:underline"),
    ]
    .into_iter()
    .flatten()
    .collect();
    // 顏色是 highlight 依主題算出來的 #rrggbb，不是文件裡的字串
    let style = token.color.iter().map(|color| format!("color:{color}")).chain(styles.iter().map(|s| s.to_string())).collect::<Vec<_>>().join(";");
    if style.is_empty() { text } else { format!("<span style=\"{style}\">{text}</span>") }
}

/// ```rust 後面的語言標記：取第一個詞（```rust,no_run、```js {1,3} 都只留 rust、js）
fn language_token(info: &str) -> &str {
    info.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or_default()
}

/// 程式碼區塊 → 外面包一層 div（前端在上面放語言標籤與複製鈕）。認得的語言上色，認不得的當純文字
fn code_block_html(code: &str, info: &str, palette: Palette) -> String {
    let language = language_token(info);
    let highlighted = if language.is_empty() { None } else { highlight::highlight_token(code, language, palette) };
    let body = match highlighted {
        Some(lines) => lines.iter().map(|line| line.iter().map(token_html).collect::<String>()).collect::<Vec<_>>().join("\n"),
        None => escape_html(code.strip_suffix('\n').unwrap_or(code)),
    };
    let label = if language.is_empty() { String::new() } else { format!(" data-lang=\"{}\"", escape_html(language)) };
    format!("<div class=\"pa-md-code\"{label}><pre><code>{body}</code></pre></div>\n")
}

/// 轉換時要用的外部資訊。load_image 收「相對於專案根目錄的路徑」，回 data URL；讀不到（找不到、太大、不是圖片）回 None，
/// 這時圖片顯示成替代文字，不算錯誤
pub struct Rendering<'a> {
    pub palette: Palette,
    /// 這份 Markdown 檔相對於專案根目錄的路徑（相對連結、圖片從它所在的資料夾算起）
    pub markdown_path: &'a str,
    pub load_image: &'a mut dyn FnMut(&str) -> Option<String>,
}

struct Rewriter<'r, 'a> {
    rendering: &'r mut Rendering<'a>,
    /// 已經用過的標題 id 片段與次數：同名標題加 -1、-2
    used_slugs: HashMap<String, usize>,
}

impl Rewriter<'_, '_> {
    fn heading_id(&mut self, text: &str) -> String {
        let slug = slugify(text);
        let count = self.used_slugs.entry(slug.clone()).or_insert(0);
        let id = if *count == 0 { slug } else { format!("{slug}-{count}") };
        *count += 1;
        format!("{HEADING_ID_PREFIX}{id}")
    }

    fn rewrite<'e>(&mut self, events: Vec<Event<'e>>) -> Vec<Event<'e>> {
        let mut rewritten = Vec::with_capacity(events.len());
        let mut remaining = events.into_iter();
        while let Some(event) = remaining.next() {
            match event {
                Event::Start(Tag::Heading { level, classes, attrs, .. }) => {
                    let inner = take_inner(&mut remaining, |_| false, |event| matches!(event, Event::End(TagEnd::Heading(_))));
                    let id = self.heading_id(&plain_text(&inner));
                    rewritten.push(Event::Start(Tag::Heading { level, id: Some(CowStr::from(id)), classes, attrs }));
                    rewritten.extend(self.rewrite(inner));
                    rewritten.push(Event::End(TagEnd::Heading(level)));
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let inner = take_inner(&mut remaining, |_| false, |event| matches!(event, Event::End(TagEnd::CodeBlock)));
                    let info = match &kind {
                        CodeBlockKind::Fenced(info) => info.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    rewritten.push(Event::Html(CowStr::from(code_block_html(&plain_text(&inner), &info, self.rendering.palette))));
                }
                Event::Start(Tag::Image { dest_url, .. }) => {
                    let inner = take_inner(&mut remaining, |event| matches!(event, Event::Start(Tag::Image { .. })), |event| matches!(event, Event::End(TagEnd::Image)));
                    let loaded = project_path_of(self.rendering.markdown_path, &dest_url).and_then(|path| (self.rendering.load_image)(&path));
                    match loaded {
                        Some(data_url) => rewritten.push(Event::Html(CowStr::from(format!("<img src=\"{data_url}\" alt=\"{}\">", escape_html(&plain_text(&inner)))))),
                        None => {
                            rewritten.push(Event::Text(CowStr::Borrowed("🖼 ")));
                            rewritten.extend(inner);
                        }
                    }
                }
                other => rewritten.push(other),
            }
        }
        rewritten
    }
}

/// 取到對應的結尾事件為止的內容（結尾事件本身會吃掉、不放進結果）；opens 用來處理同種標籤巢狀（圖片的替代文字裡又有圖片）
fn take_inner<'e>(events: &mut impl Iterator<Item = Event<'e>>, opens: fn(&Event) -> bool, closes: fn(&Event) -> bool) -> Vec<Event<'e>> {
    let mut depth = 0usize;
    let mut inner = Vec::new();
    for event in events {
        if opens(&event) {
            depth += 1;
        } else if closes(&event) {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        inner.push(event);
    }
    inner
}

/// 整理 pulldown-cmark 的事件：原始 HTML 變文字、不能保留的連結去掉（只留文字）、相對連結改成相對於專案根目錄
fn sanitize<'e>(events: impl Iterator<Item = Event<'e>>, markdown_path: &str) -> Vec<Event<'e>> {
    // 目前在被去掉的連結裡面：結束標籤也要一起丟掉
    let mut dropped_links = 0usize;
    events
        .filter_map(|event| match event {
            Event::Html(html) | Event::InlineHtml(html) => Some(Event::Text(html)),
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                if is_safe_url(&dest_url) {
                    return Some(Event::Start(Tag::Link { link_type, dest_url, title, id }));
                }
                match is_relative_link(&dest_url).then(|| project_path_of(markdown_path, &dest_url)).flatten() {
                    Some(project_path) => Some(Event::Start(Tag::Link { link_type, dest_url: CowStr::from(project_path), title, id })),
                    None => {
                        dropped_links += 1;
                        None
                    }
                }
            }
            Event::End(TagEnd::Link) if dropped_links > 0 => {
                dropped_links -= 1;
                None
            }
            other => Some(other),
        })
        .collect()
}

pub fn to_safe_html(markdown: &str, mut rendering: Rendering) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let sanitized = sanitize(Parser::new_ext(markdown, options), rendering.markdown_path);
    let events = Rewriter { rendering: &mut rendering, used_slugs: HashMap::new() }.rewrite(sanitized);
    let mut html = String::new();
    push_html(&mut html, events.into_iter());
    html
}

#[cfg(test)]
mod tests {
    use super::{project_path_of, to_safe_html, Rendering};
    use crate::files::highlight::Palette;

    fn render_with(markdown: &str, load_image: &mut dyn FnMut(&str) -> Option<String>) -> String {
        to_safe_html(markdown, Rendering { palette: Palette::Dark, markdown_path: "docs/guide.md", load_image })
    }

    fn render(markdown: &str) -> String {
        render_with(markdown, &mut |_| None)
    }

    #[test]
    fn renders_basic_markdown() {
        let html = render("# 標題\n\n**粗體**與 `code`\n\n- 一\n- 二\n");
        assert!(html.contains("<h1 id=\"md-標題\">標題</h1>"));
        assert!(html.contains("<strong>粗體</strong>"));
        assert!(html.contains("<code>code</code>"));
        assert!(html.contains("<li>一</li>"));
    }

    #[test]
    fn raw_html_is_escaped_not_executed() {
        let html = render("<script>alert(1)</script>\n\n文字 <img src=x onerror=alert(1)> 結尾\n");
        assert!(!html.contains("<script"));
        assert!(!html.contains("<img"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn dangerous_links_lose_the_link_but_keep_the_text() {
        let html = render("[點我](javascript:alert(1)) 與 [圖](data:text/html,x) 與 [好](https://example.com)\n");
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("data:text/html"));
        assert!(html.contains("點我"));
        assert!(html.contains("<a href=\"https://example.com\">好</a>"));
    }

    #[test]
    fn relative_links_become_project_paths_and_unsafe_ones_are_dropped() {
        let html = render("[上層](../README.md) [同層](a.md#sec) [空格](<my%20file.md>) [跑出專案](../../etc/passwd) [磁碟](c:/x) [協定省略](//evil.com/x) [頁內](#top)\n");
        assert!(html.contains("<a href=\"README.md\">上層</a>"));
        assert!(html.contains("<a href=\"docs/a.md\">同層</a>"));
        assert!(html.contains("<a href=\"docs/my%20file.md\">空格</a>"));
        assert!(html.contains("<a href=\"#top\">頁內</a>"));
        for dropped in ["跑出專案", "磁碟", "協定省略"] {
            assert!(html.contains(dropped));
        }
        assert!(!html.contains("etc/passwd") && !html.contains("c:/x") && !html.contains("evil.com"));
    }

    #[test]
    fn project_path_of_normalizes_and_refuses_escapes() {
        assert_eq!(project_path_of("docs/guide.md", "img/a.png").as_deref(), Some("docs/img/a.png"));
        assert_eq!(project_path_of("guide.md", "./a/../b.png").as_deref(), Some("b.png"));
        assert_eq!(project_path_of("docs/guide.md", "a%20b.png?raw=1#x").as_deref(), Some("docs/a b.png"));
        assert_eq!(project_path_of("docs/guide.md", "../../a.png"), None);
        assert_eq!(project_path_of("guide.md", "#only-anchor"), None);
        assert_eq!(project_path_of("guide.md", "/abs.png"), None);
        assert_eq!(project_path_of("guide.md", "C:/x.png"), None);
        assert_eq!(project_path_of("guide.md", "a\\b.png"), None);
        assert_eq!(project_path_of("guide.md", "%zz.png"), None);
        assert_eq!(project_path_of("guide.md", "https://x/y.png"), None);
    }

    #[test]
    fn local_images_are_inlined_and_remote_or_escaping_ones_become_alt_text() {
        let mut asked: Vec<String> = Vec::new();
        let html = render_with(
            "![圖](img/a.png) ![遠端](https://x/y.png) ![外面](../../a.png) ![讀不到](missing.png)\n",
            &mut |path| {
                asked.push(path.to_string());
                (path == "docs/img/a.png").then(|| "data:image/png;base64,AAAA".to_string())
            },
        );
        assert!(html.contains("<img src=\"data:image/png;base64,AAAA\" alt=\"圖\">"));
        // 網址圖片與跑出專案的路徑根本不會問載入函式
        assert_eq!(asked, vec!["docs/img/a.png", "docs/missing.png"]);
        assert!(html.contains("🖼 遠端") && html.contains("🖼 外面") && html.contains("🖼 讀不到"));
        assert!(!html.contains("https://x/y.png"));
    }

    #[test]
    fn tables_and_task_lists_work() {
        let html = render("| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] 完成\n- [ ] 未完成\n");
        assert!(html.contains("<table>"));
        assert!(html.contains("checked"));
    }

    #[test]
    fn headings_get_unique_ids() {
        let html = render("# 標題 A\n\n## 標題 A\n\n### C++ & Rust!\n\n#### ！！！\n");
        assert!(html.contains("<h1 id=\"md-標題-a\">"));
        assert!(html.contains("<h2 id=\"md-標題-a-1\">"));
        assert!(html.contains("<h3 id=\"md-c--rust\">"));
        assert!(html.contains("<h4 id=\"md-section\">"));
    }

    #[test]
    fn fenced_code_is_highlighted_by_language() {
        let html = render("```rust\nfn main() {}\n```\n");
        assert!(html.contains("<div class=\"pa-md-code\" data-lang=\"rust\"><pre><code>"));
        assert!(html.contains("<span style=\"color:#"));
        assert!(html.contains("fn"));
    }

    #[test]
    fn unknown_or_missing_language_is_plain_escaped_text() {
        let unknown = render("```zzznotalanguage\n<b>x</b> & y\n```\n");
        assert!(unknown.contains("data-lang=\"zzznotalanguage\""));
        assert!(unknown.contains("&lt;b&gt;x&lt;/b&gt; &amp; y"));
        assert!(!unknown.contains("<span"));
        let plain = render("```\n<i>a</i>\n```\n\n    <u>indented</u>\n");
        assert!(plain.contains("<div class=\"pa-md-code\"><pre><code>&lt;i&gt;a&lt;/i&gt;"));
        assert!(plain.contains("&lt;u&gt;indented&lt;/u&gt;"));
        assert!(!plain.contains("<i>") && !plain.contains("<u>"));
    }

    #[test]
    fn code_language_label_cannot_break_out_of_the_attribute() {
        let html = render("```\"><script>alert(1)</script>\nx\n```\n");
        assert!(!html.contains("<script"));
    }
}
