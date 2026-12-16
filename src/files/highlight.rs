//! 程式碼語法上色（syntect＋bat 用的擴充語法包 two-face，含 TypeScript、TOML 等）。
//! 回傳每一行切成的「有顏色的片段」，前端只管畫；顏色是主題的前景色，跟頁面的主題變數無關，
//! 所以深色、淺色與 Dracula 主題各用一套配色（見 `Palette`）。

use std::path::Path;
use std::sync::LazyLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, FontStyle, Theme};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

/// 最多上色幾行；再往下的行當純文字（上色是逐行解析，幾萬行會讓人等太久）
pub const MAX_HIGHLIGHT_LINES: usize = 4000;
/// 單行超過這麼多字元就不上色（壓縮過的 JS／JSON 一行幾十萬字，上色沒意義又很慢）
const MAX_HIGHLIGHT_LINE_CHARS: usize = 3000;

/// 片段的樣式位元：粗體、斜體、底線
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;

/// 一段同樣顏色的文字。color 是 #rrggbb；None＝用頁面預設的文字色（跟主題的預設前景色一樣時就不重複記）
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub text: String,
    pub color: Option<String>,
    pub bits: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Palette {
    Dark,
    Light,
    Dracula,
}

impl Palette {
    /// 前端送來的名稱（theme.js 的 codePalette）；認不得的當深色
    pub fn from_name(name: &str) -> Self {
        match name {
            "light" => Palette::Light,
            "dracula" => Palette::Dracula,
            _ => Palette::Dark,
        }
    }
}

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<EmbeddedLazyThemeSet> = LazyLock::new(two_face::theme::extra);

fn theme_of(palette: Palette) -> &'static Theme {
    THEMES.get(match palette {
        // 同一組作者設計的深色／淺色配色（One Half），兩邊風格一致
        Palette::Dark => EmbeddedThemeName::OneHalfDark,
        Palette::Light => EmbeddedThemeName::OneHalfLight,
        // 小黑工作室的 Dracula 主題（theme.js）：程式碼也用 Dracula 官方配色
        Palette::Dracula => EmbeddedThemeName::Dracula,
    })
}

/// 一行的片段送給前端的格式：[[文字, 顏色或 null, 樣式位元], …]（檢視與 diff 共用）
pub fn line_json(line: &[Token]) -> serde_json::Value {
    serde_json::Value::Array(line.iter().map(|token| serde_json::json!([token.text, token.color, token.bits])).collect())
}

fn color_hex(color: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// 依副檔名、整個檔名（Makefile、Dockerfile…）、檔案第一行（#!/usr/bin/env python）依序找語法
fn syntax_of<'a>(file_name: &str, first_line: &str) -> Option<&'a SyntaxReference> {
    let syntaxes: &'a SyntaxSet = &SYNTAXES;
    let extension = Path::new(file_name).extension().and_then(|ext| ext.to_str()).unwrap_or_default();
    syntaxes
        .find_syntax_by_extension(extension)
        .or_else(|| syntaxes.find_syntax_by_extension(file_name))
        .or_else(|| syntaxes.find_syntax_by_first_line(first_line))
}

/// 去掉行尾的換行字元
fn without_newline(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn plain_line(line: &str) -> Vec<Token> {
    vec![Token { text: without_newline(line).to_string(), color: None, bits: 0 }]
}

/// 相鄰、樣式相同的片段合成一個（上色結果常常切得很碎）
fn merge_tokens(tokens: Vec<Token>) -> Vec<Token> {
    tokens.into_iter().fold(Vec::new(), |mut merged: Vec<Token>, token| {
        match merged.last_mut() {
            Some(last) if last.color == token.color && last.bits == token.bits => last.text.push_str(&token.text),
            _ => merged.push(token),
        }
        merged
    })
}

/// 語法規則第一次用到才會編譯（TypeScript 這類大的要好幾百毫秒，開發版更久）；
/// 常用的語言先在背景編好，使用者第一次點開檔案時才不會等
pub fn warm_up() {
    for name in ["a.ts", "a.tsx", "a.js", "a.rs", "a.md", "a.json", "a.toml", "a.css", "a.html", "a.py"] {
        let _ = highlight("x
", name, Palette::Dark);
    }
}

/// 找不到語法時的語法名稱
pub const PLAIN_TEXT: &str = "純文字";

/// 回傳（語法名稱，每一行的片段）。找不到語法就是「純文字」，每行一個沒有顏色的片段
pub fn highlight(text: &str, file_name: &str, palette: Palette) -> (String, Vec<Vec<Token>>) {
    let first_line = text.lines().next().unwrap_or_default();
    let Some(syntax) = syntax_of(file_name, first_line) else {
        return without_colors(text, file_name);
    };
    (syntax.name.clone(), highlight_lines(syntax, text, palette))
}

/// 跟 highlight 同樣的行數與語法名稱，但不上色（每行一個沒有顏色的片段）：大檔案先顯示，顏色晚點再補
pub fn without_colors(text: &str, file_name: &str) -> (String, Vec<Vec<Token>>) {
    let first_line = text.lines().next().unwrap_or_default();
    let language = syntax_of(file_name, first_line).map_or_else(|| PLAIN_TEXT.to_string(), |syntax| syntax.name.clone());
    (language, LinesWithEndings::from(text).map(plain_line).collect())
}

/// 程式碼區塊（Markdown 的 ```rust、```js 這種）依語言標記上色，標記不分大小寫、可以是語言名或副檔名。
/// 認不得的語言回 None，呼叫端當純文字
pub fn highlight_token(text: &str, token: &str, palette: Palette) -> Option<Vec<Vec<Token>>> {
    let syntax = SYNTAXES.find_syntax_by_token(token)?;
    Some(highlight_lines(syntax, text, palette))
}

fn highlight_lines(syntax: &SyntaxReference, text: &str, palette: Palette) -> Vec<Vec<Token>> {
    let theme = theme_of(palette);
    let default_foreground = theme.settings.foreground;
    let mut highlighter = HighlightLines::new(syntax, theme);
    LinesWithEndings::from(text)
        .enumerate()
        .map(|(index, line)| {
            if index >= MAX_HIGHLIGHT_LINES || line.chars().count() > MAX_HIGHLIGHT_LINE_CHARS {
                return plain_line(line);
            }
            // 上色失敗（語法規則出錯）的那一行當純文字，不影響其他行
            let Ok(ranges) = highlighter.highlight_line(line, &SYNTAXES) else { return plain_line(line) };
            let tokens = ranges
                .into_iter()
                .map(|(style, piece)| {
                    let bits = (if style.font_style.contains(FontStyle::BOLD) { BOLD } else { 0 })
                        | (if style.font_style.contains(FontStyle::ITALIC) { ITALIC } else { 0 })
                        | (if style.font_style.contains(FontStyle::UNDERLINE) { UNDERLINE } else { 0 });
                    let is_default = Some(style.foreground) == default_foreground;
                    Token { text: without_newline(piece).to_string(), color: (!is_default).then(|| color_hex(style.foreground)), bits }
                })
                .filter(|token| !token.text.is_empty())
                .collect();
            merge_tokens(tokens)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colored_texts(line: &[Token]) -> Vec<&str> {
        line.iter().filter(|token| token.color.is_some()).map(|token| token.text.as_str()).collect()
    }

    #[test]
    fn without_colors_keeps_language_and_line_count() {
        let text = "fn main() {\n    println!(\"hi\");\n}\n";
        let (language, lines) = without_colors(text, "main.rs");
        assert_eq!(language, "Rust");
        assert_eq!(lines.len(), highlight(text, "main.rs", Palette::Dark).1.len());
        assert!(lines.iter().flatten().all(|token| token.color.is_none()));
    }

    #[test]
    fn rust_keywords_and_strings_get_colors() {
        let (language, lines) = highlight("fn main() {\n    println!(\"hi\");\n}\n", "main.rs", Palette::Dark);
        assert_eq!(language, "Rust");
        assert_eq!(lines.len(), 3);
        // fn 是關鍵字，要有顏色；每一行的文字接回去要跟原文一樣
        assert!(colored_texts(&lines[0]).contains(&"fn"));
        assert_eq!(lines[1].iter().map(|t| t.text.as_str()).collect::<String>(), "    println!(\"hi\");");
    }

    #[test]
    fn typescript_and_toml_are_supported() {
        assert_eq!(highlight("const a: number = 1;\n", "x.ts", Palette::Dark).0, "TypeScript");
        assert_eq!(highlight("const a = <div/>;\n", "x.tsx", Palette::Dark).0, "TypeScriptReact");
        assert_eq!(highlight("[package]\nname = \"x\"\n", "Cargo.toml", Palette::Dark).0, "TOML");
    }

    #[test]
    fn unknown_extension_is_plain_text() {
        let (language, lines) = highlight("hello\nworld\n", "notes.zzz", Palette::Dark);
        assert_eq!(language, "純文字");
        assert_eq!(lines, vec![plain_line("hello"), plain_line("world")]);
    }

    #[test]
    fn shebang_decides_the_language_when_there_is_no_extension() {
        assert_eq!(highlight("#!/usr/bin/env python\nprint(1)\n", "script", Palette::Dark).0, "Python");
    }

    #[test]
    fn dracula_palette_uses_dracula_colors() {
        let lines = highlight("fn a() {}\n", "a.rs", Palette::Dracula).1;
        // Dracula 規格裡 fn 這類宣告字是青色 #8be9fd、函式名是綠色 #50fa7b
        assert!(lines[0].iter().any(|token| token.text == "fn" && token.color.as_deref() == Some("#8be9fd")), "{lines:?}");
        assert!(lines[0].iter().any(|token| token.text == "a" && token.color.as_deref() == Some("#50fa7b")), "{lines:?}");
        assert_eq!(Palette::from_name("dracula"), Palette::Dracula);
        assert_eq!(Palette::from_name("whatever"), Palette::Dark);
    }

    #[test]
    fn dark_and_light_palettes_differ() {
        let dark = highlight("fn a() {}\n", "a.rs", Palette::Dark).1;
        let light = highlight("fn a() {}\n", "a.rs", Palette::Light).1;
        assert_ne!(dark, light);
    }

    #[test]
    fn very_long_lines_and_extra_lines_are_not_highlighted() {
        let long = format!("let s = \"{}\";\n", "x".repeat(MAX_HIGHLIGHT_LINE_CHARS + 10));
        let (_, lines) = highlight(&long, "a.rs", Palette::Dark);
        assert_eq!(lines[0].len(), 1);
        assert_eq!(lines[0][0].color, None);
        let many = "let a = 1;\n".repeat(MAX_HIGHLIGHT_LINES + 5);
        let (_, lines) = highlight(&many, "a.rs", Palette::Dark);
        assert_eq!(lines.len(), MAX_HIGHLIGHT_LINES + 5);
        assert_eq!(lines[MAX_HIGHLIGHT_LINES + 1], plain_line("let a = 1;"));
    }

    #[test]
    fn adjacent_tokens_with_same_style_merge() {
        let merged = merge_tokens(vec![
            Token { text: "a".into(), color: None, bits: 0 },
            Token { text: "b".into(), color: None, bits: 0 },
            Token { text: "c".into(), color: Some("#fff".into()), bits: 0 },
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].text, "ab");
    }
}
