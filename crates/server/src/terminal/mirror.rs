//! 終端機畫面鏡像：取代 Node 的 `@xterm/headless` 5.5.0＋`@xterm/addon-serialize` 0.13.0（`ptySessionManager.ts`）。
//!
//! ## 為什麼一定要有鏡像
//!
//! 前端重新整理或斷線重連時，要拿到「現在的畫面」（含捲動緩衝、顏色、游標、alt screen 與各種模式）。
//! 只存原始位元組的環狀緩衝不行：它從串流中間開始，Claude Code 的全螢幕介面用相對游標移動，
//! 在空白的終端機上重播會疊成一團（Node 版踩過，見 `pixel-agents/docs/design/standalone-terminal.md`）。
//!
//! ## serialize addon 輸出什麼（新的實作要產生同樣的東西）
//!
//! 1. 一般緩衝：捲動緩衝＋畫面，逐列輸出文字與 SGR（只在屬性改變時輸出），換行用 `\r\n`；被自動換行接起來的列
//!    不輸出換行（靠寬度自動折行），寬字元後面那個寬度 0 的格子跳過；最後把游標移回原位。
//! 2. 若 alt screen 啟用：`ESC[?1049h ESC[H`，再輸出 alt screen 的內容與游標。
//! 3. 模式：`ESC[?1h`（application cursor keys）、`ESC[?66h`（application keypad）、`ESC[?2004h`（bracketed paste）、
//!    `ESC[4h`（insert）、`ESC[?6h`（origin）、`ESC[?45h`（reverse wraparound）、`ESC[?1004h`（focus 事件）、
//!    自動換行關閉時 `ESC[?7l`、滑鼠追蹤 `ESC[?9h`／`?1000h`／`?1002h`／`?1003h`。
//! 4. Node 版另外補上滑鼠「編碼」：`ESC[?1006h`（SGR）或 `ESC[?1016h`（SGR pixels）——serialize addon 不輸出它，
//!    少了它前端會用舊的 X10 格式回報滾輪，Claude Code 不認，重連後就捲不動（Node 版修過的 bug）。
//!
//! 前端是 xterm.js 5.5（`@xterm/xterm` ^5.5.0，只載入 fit addon，沒有 unicode11 addon），收到 replay frame 時
//! 用一個全新的終端機寫入 `data`（見 `webview-ui` 的終端機元件），所以上面每一段都要能在「同大小的全新終端機」上重現。
//!
//! ## 選項評估
//!
//! | | `alacritty_terminal` 0.25（建議） | `vt100` 0.18（lock 裡已有，MCP 在用） |
//! |---|---|---|
//! | resize 時重新折行（reflow） | 有（跟 xterm.js 一樣） | 沒有：縮放後重連，長行的折法跟前端不同 |
//! | 模式追蹤 | `TermMode`：APP_CURSOR、APP_KEYPAD、BRACKETED_PASTE、INSERT、ORIGIN、FOCUS_IN_OUT、LINE_WRAP、各種滑鼠模式與 SGR_MOUSE | 只有部分（沒有 focus、origin、insert） |
//! | 自動換行標記 | 有（`Flags::WRAPLINE`），序列化時才知道哪些列不能輸出換行 | 有 |
//! | 寬字元 | `Flags::WIDE_CHAR`／`WIDE_CHAR_SPACER` | 有 |
//! | 序列化 | 沒有，要自己寫（照上面的格式，約 300～500 行，主要是逐格走訪＋SGR 差異） | 有 `contents_formatted()`，但格式跟 serialize addon 不同、不含上述模式 |
//! | 代價 | 會一起編進它自己的 PTY／事件迴圈程式碼（不用，只用 `Term` 與 `vte` 解析器） | 小 |
//!
//! 其他看過的：`wezterm-term`（沒有在 crates.io 正式發布、依賴很重）、`termwiz`（同上）、自己寫解析器（不划算）。
//!
//! **決定：`alacritty_terminal::Term` 當鏡像＋自己移植 serialize addon 的輸出格式（[`super::serialize`]）。**
//! 主要理由是 reflow 與完整的模式追蹤；這兩個 vt100 都要自己補，補完的量比寫序列化還大。
//! 比對工具（`scripts/term-fidelity/`，同一份串流分別餵 Node 的 headless＋serialize 與這個鏡像、在全新的
//! xterm.js 上重播後逐格比較）證實：加上下面兩個補丁後，畫面與 Node 版逐格相同，另外修好 Node 版還原錯的
//! 游標隱藏與捲動區。
//!
//! ## 字元寬度（最大的風險）
//!
//! 兩個候選都用 `unicode-width` 0.2.3（Unicode 16），前端 xterm.js 沒載 unicode11 addon，用的是 Unicode 6 的表。
//! 實測（2026-12-22，同一組字元分別丟進 `@xterm/headless` 5.5.0 的 `unicodeService.getStringCellWidth` 與 `unicode-width`）：
//! - Claude Code 介面用的符號（⏺ ✻ ⎿ ✶ · … ❯ ✔ ⚠、框線 │ ─ ╭、▶ ● ◯ █ ░）兩邊都是 1；中日韓文字兩邊都是 2。
//! - **emoji 不一樣**：😀（U+1F600）xterm.js 是 1、`unicode-width` 是 2。Claude 回覆或使用者輸入裡有 emoji 時，
//!   鏡像跟前端對同一列的排法會差一格，重連後那一列後半段會錯位。
//!
//! 兩個候選的寬度函式都寫死在 `Term::input` 裡、不能替換，所以只有三條路：
//! 1. **前端載入 `@xterm/addon-unicode11`**（建議）：xterm.js 改用 Unicode 11 的表，跟 `unicode-width` 只差 Unicode 12 以後
//!    新增的 emoji；也順便修好「即時畫面」本身的 emoji 錯位（Claude Code 用 string-width 算寬度，本來就當 emoji 是 2 格）。
//!    代價：要改 fork 的 webview-ui（加一個 addon，外觀上 emoji 會變成佔 2 格）。
//! 2. 前端不動，vendor 一份 `alacritty_terminal`，把 `input()` 的寬度改成移植自 xterm.js `UnicodeV6.ts` 的表（約 150 行範圍表）。
//!    跟前端完全一致，但要自己維護一個 fork。
//! 3. 接受差異：只影響含 emoji 的列，而且只在重連那一刻。
//!
//! **決定：第 2 條**（前端不動）。vendor 的 crate 在 `crates/alacritty_terminal_xterm`（只有 src，補丁清單見它的
//! `PATCHES.md`）：`Config::xterm_compat` 打開時字寬用 xterm.js 的 Unicode 6 表，而且 `ESC[2J` 不把畫面推進捲動區
//! （xterm.js 不會，上游 alacritty 會，捲動區就多出幾列）。
//!
//! ## 同步輸出（`?2026`）
//!
//! xterm.js 5.5 不支援 `?2026`，位元組一到就畫。alacritty 的解析器預設會把同步區塊內的位元組扣住（最多 150 ms），
//! 在區塊中間拍快照就跟瀏覽器看到的不同，所以解析器用 [`NoSync`]：永遠不扣。
//!
//! ## 記憶體
//!
//! 捲動區滿 5000 列、80 欄時一個鏡像約 10 MB（alacritty 每格 24 bytes，xterm.js 是 12 bytes）。捲動區是一列一列
//! 長出來的，短的 session 只佔它用到的量。
//!
//! ## 要用真的 Claude session 驗證（建議做成黃金測試）
//!
//! 先錄：在隔離環境跑真的 Claude，把 PTY 的原始輸出（含時間點與 resize）存成檔案。再比：同一份串流分別餵給
//! Node 的 headless＋serialize 與 Rust 鏡像，把兩份序列化結果各寫進一個全新的 `@xterm/headless`，逐格比對
//! （字元、屬性、游標、模式）。至少涵蓋：
//! - 一般對話、長輸出（超過一個畫面、捲動緩衝被截斷到 5000 列）、工具執行中的 spinner。
//! - 允許詢問的選單、`/` 指令選單、Esc 中斷、全螢幕的 diff 檢視（alt screen 進出）。
//! - 中文輸入與輸出、emoji（看上面的決定）、很長的一行被折行。
//! - 執行中縮放視窗再重連、在 alt screen 裡縮放。
//! - 滑鼠滾輪在重連後仍有效（SGR 編碼有帶上）。

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Processor, Timeout};

use crate::core::constants::TERMINAL_MIRROR_SCROLLBACK_LINES;

use super::serialize::{
    self, flag, Attr, CellText, CellView, Color, CursorPos, Modes, MouseEncoding, MouseTracking, ScreenBuffer,
    ScrollRegion, Snapshot,
};
use super::sessions::TerminalSize;

/// 一個終端機的畫面鏡像。只在讀取執行緒（寫入）與 attach（序列化）時使用，由 [`super::sessions`] 加鎖保護。
pub struct ScreenMirror {
    term: Term<VoidListener>,
    parser: Processor<NoSync>,
}

/// 關掉 `?2026` 同步輸出的暫存（見模組說明）。
#[derive(Default)]
pub struct NoSync;

impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

/// alacritty 要的尺寸介面（`term::test::TermSize` 是給測試用的，不依賴它）。
struct MirrorSize(TerminalSize);

impl Dimensions for MirrorSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        usize::from(self.0.rows)
    }
    fn columns(&self) -> usize {
        usize::from(self.0.cols)
    }
}

impl ScreenMirror {
    /// 捲動緩衝 `TERMINAL_MIRROR_SCROLLBACK_LINES`（5000）列。
    pub fn new(size: TerminalSize) -> Self {
        let config =
            Config { scrolling_history: TERMINAL_MIRROR_SCROLLBACK_LINES, xterm_compat: true, ..Config::default() };
        Self { term: Term::new(config, &MirrorSize(size), VoidListener), parser: Processor::default() }
    }

    /// 吃進 PTY 的輸出（位元組；多位元組字元可以被切在兩次呼叫之間，解析器自己會接起來）。
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    pub fn resize(&mut self, size: TerminalSize) {
        self.term.resize(MirrorSize(size));
    }

    /// 目前畫面（不含捲動區）的純文字，一列一行。
    pub fn screen_text(&self) -> String {
        let grid = GridView::new(self.term.grid());
        (grid.history..grid.line_count())
            .map(|row| {
                (0..grid.cols())
                    .map(|col| match grid.cell(row, col).text {
                        CellText::Glyph { base, .. } => base.to_string(),
                        CellText::Null => String::new(),
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 給全新、同大小的終端機重現目前畫面的字串（格式見 [`super::serialize`]）。
    pub fn serialize(&self) -> String {
        let mode = *self.term.mode();
        let is_alt = mode.contains(TermMode::ALT_SCREEN);
        let (normal, alt) = if is_alt {
            (GridView::new(self.term.inactive_grid()), Some(GridView::new(self.term.grid())))
        } else {
            (GridView::new(self.term.grid()), None)
        };
        let rows = self.term.screen_lines();
        let region = self.term.scroll_region();
        let (top, end) = (usize::try_from(region.start.0).unwrap_or(0), usize::try_from(region.end.0).unwrap_or(rows));
        let scroll_region =
            (top != 0 || end != rows).then(|| ScrollRegion { top, bottom: end.saturating_sub(1) });
        serialize::serialize(&Snapshot {
            cols: self.term.columns(),
            rows,
            normal,
            alt,
            cur_attr: attr_of(&self.term.grid().cursor.template),
            modes: modes_of(mode),
            scroll_region,
        })
    }
}

fn modes_of(mode: TermMode) -> Modes {
    let mouse_tracking = if mode.contains(TermMode::MOUSE_MOTION) {
        MouseTracking::Any
    } else if mode.contains(TermMode::MOUSE_DRAG) {
        MouseTracking::Drag
    } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
        MouseTracking::Vt200
    } else {
        MouseTracking::None
    };
    Modes {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        app_keypad: mode.contains(TermMode::APP_KEYPAD),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        insert: mode.contains(TermMode::INSERT),
        origin: mode.contains(TermMode::ORIGIN),
        // alacritty 不支援 ?45（反向自動換行），Claude Code 也不用
        reverse_wraparound: false,
        send_focus: mode.contains(TermMode::FOCUS_IN_OUT),
        wraparound: mode.contains(TermMode::LINE_WRAP),
        mouse_tracking,
        mouse_encoding: if mode.contains(TermMode::SGR_MOUSE) { MouseEncoding::Sgr } else { MouseEncoding::Default },
        cursor_hidden: !mode.contains(TermMode::SHOW_CURSOR),
    }
}

/// 前 16 個具名顏色就是調色盤的 0～15；其他具名顏色（前景、背景、Dim*）只在渲染時出現，當預設色。
const NAMED_PALETTE_SIZE: usize = 16;

fn color_of(color: AnsiColor) -> Color {
    match color {
        AnsiColor::Named(named) => named_color(named),
        AnsiColor::Indexed(index) => Color::Palette(index),
        AnsiColor::Spec(rgb) => Color::Rgb((u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b)),
    }
}

fn named_color(named: NamedColor) -> Color {
    let index = named as usize;
    if index >= NAMED_PALETTE_SIZE {
        return Color::Default;
    }
    // index < 16，轉成 u8 一定成功
    u8::try_from(index).map_or(Color::Default, Color::Palette)
}

/// alacritty 屬性 → xterm.js 屬性位元。
const FLAG_MAP: [(Flags, u16); 6] = [
    (Flags::INVERSE, flag::INVERSE),
    (Flags::BOLD, flag::BOLD),
    (Flags::HIDDEN, flag::INVISIBLE),
    (Flags::ITALIC, flag::ITALIC),
    (Flags::DIM, flag::DIM),
    (Flags::STRIKEOUT, flag::STRIKE),
];

fn attr_of(cell: &Cell) -> Attr {
    let mapped = FLAG_MAP.iter().filter(|(from, _)| cell.flags.contains(*from)).fold(0, |acc, (_, to)| acc | to);
    // xterm.js 的怪癖：OSC 8 超連結的格子 isUnderline() 是真的（有擴充屬性、底線樣式預設不是 NONE），
    // 所以 Node 版重播後連結文字會變成「有底線的一般文字」。照做才會跟 Node 版一致。
    let underline = cell.flags.intersects(Flags::ALL_UNDERLINES) || cell.hyperlink().is_some();
    // alacritty 沒有 blink、overline：這兩個屬性在鏡像裡會遺失（Claude Code 不用）
    Attr { fg: color_of(cell.fg), bg: color_of(cell.bg), flags: mapped | if underline { flag::UNDERLINE } else { 0 } }
}

/// alacritty 的一個畫面（捲動區＋可見的列）給序列化讀。
struct GridView<'g> {
    grid: &'g Grid<Cell>,
    history: usize,
}

impl<'g> GridView<'g> {
    fn new(grid: &'g Grid<Cell>) -> Self {
        Self { grid, history: grid.history_size() }
    }

    /// 序列化的列號（0＝捲動區最上面）→ alacritty 的 Line（0＝畫面頂端，負的是捲動區）。
    fn line(&self, row: usize) -> Line {
        // 列數最多 5000＋1000，轉成 i32 不會溢位
        Line(row as i32 - self.history as i32)
    }
}

impl ScreenBuffer for GridView<'_> {
    fn line_count(&self) -> usize {
        self.history + self.grid.screen_lines()
    }

    fn cols(&self) -> usize {
        self.grid.columns()
    }

    fn is_wrapped(&self, row: usize) -> bool {
        // 列的「接續」標記在上一列的最後一格（WRAPLINE）
        row > 0 && self.grid[self.line(row - 1)][self.grid.last_column()].flags.contains(Flags::WRAPLINE)
    }

    fn cell(&self, row: usize, col: usize) -> CellView<'_> {
        let cell = &self.grid[self.line(row)][Column(col)];
        let attr = attr_of(cell);
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            return CellView { text: CellText::Null, width: 0, attr };
        }
        // 寬字放不下、被推到下一列時留下的佔位格：xterm 那裡是 null 格
        if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            return CellView::null(attr);
        }
        let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        // 其餘空白照實當成「寫入的空白」，行尾的空白由序列化統一轉成 null
        CellView { text: CellText::Glyph { base: cell.c, combining: cell.zerowidth().unwrap_or(&[]) }, width, attr }
    }

    fn cursor(&self) -> CursorPos {
        let cursor = &self.grid.cursor;
        // alacritty 用 input_needs_wrap 表示「停在行尾等換行」，xterm 用 x == cols
        let x = if cursor.input_needs_wrap { self.grid.columns() } else { cursor.point.column.0 };
        CursorPos { x, y: usize::try_from(cursor.point.line.0).unwrap_or(0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirror(cols: u16, rows: u16) -> ScreenMirror {
        ScreenMirror::new(TerminalSize { cols, rows })
    }

    #[test]
    fn plain_text_round_trips_with_cursor() {
        let mut term = mirror(10, 3);
        term.feed(b"hello\r\nworld");
        assert_eq!(term.serialize(), "hello\r\nworld");
    }

    #[test]
    fn screen_text_is_what_is_on_the_screen_now() {
        let mut screen = mirror(12, 2);
        screen.feed("捲走的\r\n❯ 1. 好\r\n  2. 不要".as_bytes());
        assert_eq!(screen.screen_text().lines().map(str::trim_end).collect::<Vec<_>>(), ["❯ 1. 好", "  2. 不要"]);
    }

    #[test]
    fn utf8_split_across_feeds_is_reassembled() {
        let mut term = mirror(10, 2);
        let bytes = "中文".as_bytes();
        term.feed(&bytes[..2]);
        term.feed(&bytes[2..]);
        assert_eq!(term.serialize(), "中文");
    }

    #[test]
    fn emoji_is_one_cell_like_xterm_js() {
        let mut term = mirror(10, 2);
        term.feed("😀x".as_bytes());
        // 跟 xterm.js 預設一樣佔 1 格：游標在第 2 欄之後，不需要任何游標移動
        assert_eq!(term.serialize(), "😀x");
    }

    #[test]
    fn erase_display_does_not_push_the_screen_into_scrollback() {
        let mut term = mirror(10, 3);
        term.feed(b"a\r\nb\x1b[2J\x1b[H");
        assert_eq!(term.term.grid().history_size(), 0);
    }

    #[test]
    fn modes_and_alt_screen_are_restored() {
        let mut term = mirror(10, 3);
        term.feed(b"main\x1b[?1049h\x1b[Halt\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l");
        let data = term.serialize();
        assert!(data.starts_with("main"), "{data:?}");
        assert!(data.contains("\x1b[?1049h\x1b[Halt"), "{data:?}");
        assert!(data.ends_with("\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l"), "{data:?}");
    }

    #[test]
    fn synchronized_output_is_not_held_back() {
        let mut term = mirror(10, 2);
        term.feed(b"\x1b[?2026hinside");
        assert_eq!(term.serialize(), "inside");
    }

    #[test]
    fn resize_reflows_like_xterm() {
        let mut term = mirror(10, 3);
        term.feed(b"0123456789abc");
        term.resize(TerminalSize { cols: 20, rows: 3 });
        assert_eq!(term.serialize(), "0123456789abc");
    }
}
