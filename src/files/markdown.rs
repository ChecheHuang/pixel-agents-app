//! Markdown → 安全的 HTML（給「檔案」分頁的預覽）。
//! 安全做法：Markdown 裡寫的原始 HTML（<script>、<img onerror=…>）一律當純文字跳脫，不會被當成標籤執行；
//! 連結只留 http／https／mailto 和頁內錨點（#…），其餘（javascript:、data:、file:）去掉連結只留文字；
//! 圖片不載入（相對路徑的圖片在頁面上本來就找不到），改成顯示替代文字。

use pulldown_cmark::{html::push_html, CowStr, Event, Options, Parser, Tag, TagEnd};

/// 連結網址能不能保留
pub(super) fn is_safe_url(url: &str) -> bool {
    let lowered = url.trim().to_ascii_lowercase();
    lowered.starts_with("http://") || lowered.starts_with("https://") || lowered.starts_with("mailto:") || lowered.starts_with('#')
}

/// 把 pulldown-cmark 的事件整理成安全的：原始 HTML 變文字、危險連結去掉、圖片換成替代文字
fn sanitize<'a>(events: impl Iterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    // 目前在不安全的連結裡面：結束標籤也要一起丟掉
    let mut dropped_links = 0usize;
    // 目前在圖片裡面：圖片的替代文字會以文字事件出現，原樣保留；開頭與結尾標籤丟掉
    let mut in_image = 0usize;
    events
        .filter_map(|event| match event {
            Event::Html(html) | Event::InlineHtml(html) => Some(Event::Text(html)),
            Event::Start(Tag::Link { dest_url, .. }) if !is_safe_url(&dest_url) => {
                dropped_links += 1;
                None
            }
            Event::End(TagEnd::Link) if dropped_links > 0 => {
                dropped_links -= 1;
                None
            }
            Event::Start(Tag::Image { .. }) => {
                in_image += 1;
                Some(Event::Text(CowStr::Borrowed("🖼 ")))
            }
            Event::End(TagEnd::Image) if in_image > 0 => {
                in_image -= 1;
                None
            }
            other => Some(other),
        })
        .collect()
}

pub fn to_safe_html(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let mut html = String::new();
    push_html(&mut html, sanitize(Parser::new_ext(markdown, options)).into_iter());
    html
}

#[cfg(test)]
mod tests {
    use super::to_safe_html;

    #[test]
    fn renders_basic_markdown() {
        let html = to_safe_html("# 標題\n\n**粗體**與 `code`\n\n- 一\n- 二\n");
        assert!(html.contains("<h1>標題</h1>"));
        assert!(html.contains("<strong>粗體</strong>"));
        assert!(html.contains("<code>code</code>"));
        assert!(html.contains("<li>一</li>"));
    }

    #[test]
    fn raw_html_is_escaped_not_executed() {
        let html = to_safe_html("<script>alert(1)</script>\n\n文字 <img src=x onerror=alert(1)> 結尾\n");
        assert!(!html.contains("<script"));
        assert!(!html.contains("<img"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn dangerous_links_lose_the_link_but_keep_the_text() {
        let html = to_safe_html("[點我](javascript:alert(1)) 與 [圖](data:text/html,x) 與 [好](https://example.com)\n");
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("data:text/html"));
        assert!(html.contains("點我"));
        assert!(html.contains("<a href=\"https://example.com\">好</a>"));
    }

    #[test]
    fn images_become_alt_text() {
        let html = to_safe_html("![替代文字](a.png)\n");
        assert!(!html.contains("<img"));
        assert!(html.contains("替代文字"));
    }

    #[test]
    fn tables_and_task_lists_work() {
        let html = to_safe_html("| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] 完成\n- [ ] 未完成\n");
        assert!(html.contains("<table>"));
        assert!(html.contains("checked"));
    }
}
