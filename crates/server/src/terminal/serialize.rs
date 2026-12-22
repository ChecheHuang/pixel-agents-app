//! 把終端機畫面序列化成「讓全新、同大小的 xterm.js 重現同一個畫面」的字串（純計算，不碰系統）。
//!
//! 逐行移植自 `@xterm/addon-serialize` 0.13.0 的 `StringSerializeHandler` 與 `SerializeAddon.serialize()`
//! （Node 版 `ptySessionManager.ts` 的 `replay()` 用它），再加上：
//! - Node 版自己補的滑鼠「編碼」（`mouseEncodingMode`：`ESC[?1006h`／`ESC[?1016h`）；
//! - Node 版沒還原、比對工具（`scripts/term-fidelity`）證實會錯的兩項：游標隱藏（`ESC[?25l`）與捲動區（DECSTBM）。
//!
//! 刻意保留原版的怪邏輯（BCE、強制換行接縫的 `-` 魔法、三元運算子的優先序），因為目標是輸出跟 Node 版一致；
//! 改這裡之前先跑 `scripts/term-fidelity` 的比對。
//!
//! 畫面的來源用 [`ScreenBuffer`] 抽象：正式環境是 alacritty 的格子（[`super::mirror`]），不必先整份複製成中間模型
//! （5000 列的捲動區複製一次要十幾 MB）；測試用簡單的陣列。

use std::fmt::Write as _;

/// 顏色：xterm 的 P16／P256 在畫面上沒差別，這裡合成一種 `Palette`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Palette(u8),
    /// 0xRRGGBB
    Rgb(u32),
}

/// 文字屬性的位元（對應 xterm.js 的 isBold()／isUnderline()…）。
pub mod flag {
    pub const INVERSE: u16 = 1 << 0;
    pub const BOLD: u16 = 1 << 1;
    pub const UNDERLINE: u16 = 1 << 2;
    pub const OVERLINE: u16 = 1 << 3;
    pub const BLINK: u16 = 1 << 4;
    pub const INVISIBLE: u16 = 1 << 5;
    pub const ITALIC: u16 = 1 << 6;
    pub const DIM: u16 = 1 << 7;
    pub const STRIKE: u16 = 1 << 8;
}

/// 空白格子上也看得到的屬性：有這些屬性的空白不能當成「沒寫過的格子」。
const VISIBLE_ON_SPACE: u16 = flag::INVERSE | flag::UNDERLINE | flag::STRIKE | flag::OVERLINE;

/// 屬性位元 → SGR 開／關參數（順序照 serialize addon 的 `_diffStyle`）。
const FLAG_SGR: [(u16, u32, u32); 9] = [
    (flag::INVERSE, 7, 27),
    (flag::BOLD, 1, 22),
    (flag::UNDERLINE, 4, 24),
    (flag::OVERLINE, 53, 55),
    (flag::BLINK, 5, 25),
    (flag::INVISIBLE, 8, 28),
    (flag::ITALIC, 3, 23),
    (flag::DIM, 2, 22),
    (flag::STRIKE, 9, 29),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Attr {
    pub fg: Color,
    pub bg: Color,
    pub flags: u16,
}

impl Attr {
    fn is_default(&self) -> bool {
        *self == Attr::default()
    }

    fn same_bg(&self, other: &Attr) -> bool {
        self.bg == other.bg
    }
}

/// 一格的內容。`Null` 是 xterm 的「沒寫過的格子」（序列化成游標移動，不是空白字元）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellText<'a> {
    Null,
    Glyph { base: char, combining: &'a [char] },
}

impl CellText<'_> {
    fn is_null(&self) -> bool {
        matches!(self, CellText::Null)
    }

    fn is_plain_space(&self) -> bool {
        matches!(self, CellText::Glyph { base: ' ', combining: [] })
    }
}

/// 一格。`width` 0＝寬字右半邊的佔位格（序列化時跳過）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellView<'a> {
    pub text: CellText<'a>,
    pub width: u8,
    pub attr: Attr,
}

impl CellView<'_> {
    pub const fn null(attr: Attr) -> Self {
        CellView { text: CellText::Null, width: 1, attr }
    }
}

/// 游標位置：`x` 可以等於欄數（xterm 的「停在行尾、等著換行」），`y` 以畫面頂端為 0。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CursorPos {
    pub x: usize,
    pub y: usize,
}

/// 一個畫面（捲動區＋可見的列，最後 `rows` 列是可見的）。
pub trait ScreenBuffer {
    fn line_count(&self) -> usize;
    fn cols(&self) -> usize;
    /// 這一列是上一列自動換行接過來的（xterm 的 `isWrapped`）。
    fn is_wrapped(&self, row: usize) -> bool;
    /// `row`、`col` 都在範圍內才會被呼叫。
    fn cell(&self, row: usize, col: usize) -> CellView<'_>;
    fn cursor(&self) -> CursorPos;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseTracking {
    #[default]
    None,
    X10,
    Vt200,
    Drag,
    Any,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    #[default]
    Default,
    Sgr,
    SgrPixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub insert: bool,
    pub origin: bool,
    pub reverse_wraparound: bool,
    pub send_focus: bool,
    pub wraparound: bool,
    pub mouse_tracking: MouseTracking,
    pub mouse_encoding: MouseEncoding,
    pub cursor_hidden: bool,
}

impl Default for Modes {
    /// 全新終端機的模式（自動換行預設開著）。
    fn default() -> Self {
        Self {
            app_cursor: false,
            app_keypad: false,
            bracketed_paste: false,
            insert: false,
            origin: false,
            reverse_wraparound: false,
            send_focus: false,
            wraparound: true,
            mouse_tracking: MouseTracking::None,
            mouse_encoding: MouseEncoding::Default,
            cursor_hidden: false,
        }
    }
}

/// 捲動區（含頭含尾，以畫面頂端為 0）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollRegion {
    pub top: usize,
    pub bottom: usize,
}

pub struct Snapshot<B> {
    pub cols: usize,
    pub rows: usize,
    pub normal: B,
    /// 替代畫面作用中才有。
    pub alt: Option<B>,
    /// 目前的畫筆（之後輸出的字會用的屬性）。
    pub cur_attr: Attr,
    pub modes: Modes,
    /// 作用中畫面的捲動區；None＝整個畫面。
    pub scroll_region: Option<ScrollRegion>,
}

/// 等同 Node 的 `serializeAddon.serialize() + mouseEncodingMode(mirror)`，再補游標隱藏與捲動區。
pub fn serialize<B: ScreenBuffer>(snapshot: &Snapshot<B>) -> String {
    let normal = Blanked::new(&snapshot.normal);
    let mut out = BufferSerializer::new(SerializerInput { buf: &normal, term_rows: snapshot.rows, cur_attr: snapshot.cur_attr })
        .serialize();
    if let Some(alt) = &snapshot.alt {
        let alt = Blanked::new(alt);
        out.push_str("\x1b[?1049h\x1b[H");
        out.push_str(
            &BufferSerializer::new(SerializerInput { buf: &alt, term_rows: snapshot.rows, cur_attr: snapshot.cur_attr })
                .serialize(),
        );
    }
    out.push_str(&serialize_modes(&snapshot.modes));
    out.push_str(match snapshot.modes.mouse_encoding {
        MouseEncoding::Default => "",
        MouseEncoding::Sgr => crate::core::constants::TERMINAL_MOUSE_ENCODING_SGR,
        MouseEncoding::SgrPixels => crate::core::constants::TERMINAL_MOUSE_ENCODING_SGR_PIXELS,
    });
    out.push_str(&serialize_extras(snapshot));
    out
}

/// 寫進 String 不會失敗（`fmt::Write for String` 永遠回 Ok），所以這裡不處理錯誤。
fn push_fmt(out: &mut String, args: std::fmt::Arguments<'_>) {
    let _ = out.write_fmt(args);
}

fn serialize_modes(modes: &Modes) -> String {
    let flags = [
        (modes.app_cursor, "\x1b[?1h"),
        (modes.app_keypad, "\x1b[?66h"),
        (modes.bracketed_paste, "\x1b[?2004h"),
        (modes.insert, "\x1b[4h"),
        (modes.origin, "\x1b[?6h"),
        (modes.reverse_wraparound, "\x1b[?45h"),
        (modes.send_focus, "\x1b[?1004h"),
        (!modes.wraparound, "\x1b[?7l"),
    ];
    let tracking = match modes.mouse_tracking {
        MouseTracking::None => "",
        MouseTracking::X10 => "\x1b[?9h",
        MouseTracking::Vt200 => "\x1b[?1000h",
        MouseTracking::Drag => "\x1b[?1002h",
        MouseTracking::Any => "\x1b[?1003h",
    };
    flags.iter().filter(|(on, _)| *on).map(|(_, seq)| *seq).chain([tracking]).collect()
}

/// Node 版沒還原、但 Claude Code 會用到的狀態（比對工具證實 Node 版在這兩項跟真正的畫面不同）。
fn serialize_extras<B: ScreenBuffer>(snapshot: &Snapshot<B>) -> String {
    let mut out = String::new();
    if let Some(region) = snapshot.scroll_region {
        // DECSTBM 會把游標送回原點，設完要把游標放回去（「停在行尾等換行」的狀態會遺失，影響極小）。
        let cursor = snapshot.alt.as_ref().unwrap_or(&snapshot.normal).cursor();
        push_fmt(&mut out, format_args!("\x1b[{};{}r", region.top + 1, region.bottom + 1));
        let row = if snapshot.modes.origin { cursor.y.saturating_sub(region.top) } else { cursor.y };
        let col = cursor.x.min(snapshot.cols.saturating_sub(1));
        push_fmt(&mut out, format_args!("\x1b[{};{}H", row + 1, col + 1));
    }
    if snapshot.modes.cursor_hidden {
        out.push_str("\x1b[?25l");
    }
    out
}

// ── 行尾空白 → null ──────────────────────────────────────────

/// alacritty 不分「被清掉的格子」與「寫入的空白」（xterm 分成 null cell 與 ' '）。兩者畫面一樣，但序列化不同：
/// null 會變成游標移動，空白會變成字元。差別出現在自動換行的接縫：下一列開頭若是 null，序列化會用 CUF 跳過，
/// 而 CUF 在「等著換行」的狀態不會換行，整列就錯位（比對時 git log 的中文長行會掉字）。所以只把「行尾、而且
/// 下一列不是接續列」的純空白轉成 null，其餘一律保留成空白字元。
struct Blanked<'b, B> {
    inner: &'b B,
    /// 每一列從哪一欄開始，純空白要當成 null。
    blank_from: Vec<usize>,
}

impl<'b, B: ScreenBuffer> Blanked<'b, B> {
    fn new(inner: &'b B) -> Self {
        let count = inner.line_count();
        let blank_from = (0..count)
            .map(|row| {
                let next_wrapped = row + 1 < count && inner.is_wrapped(row + 1);
                if next_wrapped {
                    return inner.cols();
                }
                // 從行尾往前，跳過 null 與寬字佔位格，遇到第一個「不能當 null 的格子」就停。
                (0..inner.cols())
                    .rev()
                    .find(|&col| {
                        let cell = inner.cell(row, col);
                        !cell.text.is_null() && !is_blank_space(&cell)
                    })
                    .map_or(0, |col| col + 1)
            })
            .collect();
        Self { inner, blank_from }
    }
}

fn is_blank_space(cell: &CellView<'_>) -> bool {
    cell.text.is_plain_space() && cell.attr.fg == Color::Default && cell.attr.flags & VISIBLE_ON_SPACE == 0
}

impl<B: ScreenBuffer> ScreenBuffer for Blanked<'_, B> {
    fn line_count(&self) -> usize {
        self.inner.line_count()
    }
    fn cols(&self) -> usize {
        self.inner.cols()
    }
    fn is_wrapped(&self, row: usize) -> bool {
        self.inner.is_wrapped(row)
    }
    fn cell(&self, row: usize, col: usize) -> CellView<'_> {
        let cell = self.inner.cell(row, col);
        if col >= self.blank_from[row] && is_blank_space(&cell) {
            return CellView { text: CellText::Null, ..cell };
        }
        cell
    }
    fn cursor(&self) -> CursorPos {
        self.inner.cursor()
    }
}

// ── SGR ──────────────────────────────────────────────────────

/// 一個 SGR 的參數（最多 5＋5＋9 個，不必配置記憶體）。
#[derive(Default)]
struct SgrParams {
    values: [u32; 24],
    len: usize,
}

impl SgrParams {
    fn push(&mut self, value: u32) {
        self.values[self.len] = value;
        self.len += 1;
    }

    fn extend(&mut self, values: &[u32]) {
        values.iter().for_each(|&value| self.push(value));
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn write_to(&self, out: &mut String) {
        out.push_str("\x1b[");
        self.values[..self.len].iter().enumerate().for_each(|(index, value)| {
            if index > 0 {
                out.push(';');
            }
            push_fmt(out, format_args!("{value}"));
        });
        out.push('m');
    }
}

/// 一種顏色的 SGR：`base` 是 30（前景）或 40（背景），`extended` 是 38 或 48，`bright` 是 90 或 100，`reset` 是 39 或 49。
struct ColorSgr {
    base: u32,
    extended: u32,
    bright: u32,
    reset: u32,
}

const FG_SGR: ColorSgr = ColorSgr { base: 30, extended: 38, bright: 90, reset: 39 };
const BG_SGR: ColorSgr = ColorSgr { base: 40, extended: 48, bright: 100, reset: 49 };
/// 前 16 色用 30～37／90～97，之後的用 38;5;n。
const BASIC_PALETTE_SIZE: u8 = 16;
const BRIGHT_BIT: u32 = 8;
const LOW_COLOR_MASK: u32 = 7;
const SGR_RGB: u32 = 2;
const SGR_PALETTE: u32 = 5;

fn push_color(params: &mut SgrParams, color: Color, kind: &ColorSgr) {
    match color {
        Color::Rgb(rgb) => params.extend(&[kind.extended, SGR_RGB, (rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff]),
        Color::Palette(index) if index >= BASIC_PALETTE_SIZE => params.extend(&[kind.extended, SGR_PALETTE, u32::from(index)]),
        Color::Palette(index) => {
            let index = u32::from(index);
            let start = if index & BRIGHT_BIT != 0 { kind.bright } else { kind.base };
            params.push(start + (index & LOW_COLOR_MASK));
        }
        Color::Default => params.push(kind.reset),
    }
}

/// 移植 `_diffStyle`：從 `old` 換到 `cell` 要送的 SGR 參數；不用換時是空的。
fn diff_style(cell: &Attr, old: &Attr) -> SgrParams {
    let mut params = SgrParams::default();
    let fg_changed = cell.fg != old.fg;
    let bg_changed = cell.bg != old.bg;
    let flags_changed = cell.flags != old.flags;
    if !(fg_changed || bg_changed || flags_changed) {
        return params;
    }
    if cell.is_default() {
        if !old.is_default() {
            params.push(0);
        }
        return params;
    }
    if fg_changed {
        push_color(&mut params, cell.fg, &FG_SGR);
    }
    if bg_changed {
        push_color(&mut params, cell.bg, &BG_SGR);
    }
    if flags_changed {
        FLAG_SGR.iter().filter(|(bit, _, _)| cell.flags & bit != old.flags & bit).for_each(|&(bit, on, off)| {
            params.push(if cell.flags & bit != 0 { on } else { off });
        });
    }
    params
}

// ── StringSerializeHandler ───────────────────────────────────

struct SerializerInput<'b, B> {
    buf: &'b B,
    term_rows: usize,
    cur_attr: Attr,
}

/// 移植 `StringSerializeHandler`（整個 buffer，從第 0 列到最後一列）。欄位名稱照原版，方便對照。
struct BufferSerializer<'b, B> {
    buf: &'b B,
    term_rows: usize,
    cur_attr: Attr,
    all_rows: Vec<String>,
    all_row_separators: Vec<String>,
    current_row: String,
    null_cell_count: usize,
    cursor_style: Attr,
    cursor_style_row: usize,
    cursor_style_col: usize,
    background_cell: Attr,
    first_row: usize,
    last_cursor_row: usize,
    last_cursor_col: usize,
    last_content_cursor_row: usize,
    last_content_cursor_col: usize,
}

impl<'b, B: ScreenBuffer> BufferSerializer<'b, B> {
    fn new(input: SerializerInput<'b, B>) -> Self {
        Self {
            buf: input.buf,
            term_rows: input.term_rows,
            cur_attr: input.cur_attr,
            all_rows: Vec::with_capacity(input.buf.line_count()),
            all_row_separators: Vec::with_capacity(input.buf.line_count()),
            current_row: String::new(),
            null_cell_count: 0,
            cursor_style: Attr::default(),
            cursor_style_row: 0,
            cursor_style_col: 0,
            background_cell: Attr::default(),
            first_row: 0,
            last_cursor_row: 0,
            last_cursor_col: 0,
            last_content_cursor_row: 0,
            last_content_cursor_col: 0,
        }
    }

    /// xterm 的 `line.getCell(col)`；超出範圍時當 null（JS 版讀到 undefined 而略過）。
    fn cell_or_null(&self, row: Option<usize>, col: Option<usize>) -> CellView<'b> {
        match (row, col) {
            (Some(row), Some(col)) if row < self.buf.line_count() && col < self.buf.cols() => self.buf.cell(row, col),
            _ => CellView::null(Attr::default()),
        }
    }

    fn serialize(mut self) -> String {
        let line_count = self.buf.line_count();
        if line_count == 0 {
            return String::new();
        }
        let end_row = line_count - 1;
        for row in 0..=end_row {
            for col in 0..self.buf.cols() {
                let cell = self.buf.cell(row, col);
                self.next_cell(cell, CellAt { row, col });
            }
            self.row_end(RowEnd { row, is_last_row: row == end_row });
        }
        self.serialize_string()
    }

    fn row_end(&mut self, end: RowEnd) {
        let row = end.row;
        if self.null_cell_count > 0 && !self.cursor_style.same_bg(&self.background_cell) {
            push_fmt(&mut self.current_row, format_args!("\x1b[{}X", self.null_cell_count));
        }
        let mut row_separator = String::new();
        if !end.is_last_row {
            if row - self.first_row >= self.term_rows {
                self.background_cell = self.cell_or_null(Some(self.cursor_style_row), Some(self.cursor_style_col)).attr;
            }
            let current_len = self.buf.cols();
            if !self.buf.is_wrapped(row + 1) {
                row_separator.push_str("\r\n");
                self.last_cursor_row = row + 1;
                self.last_cursor_col = 0;
            } else if !self.is_valid_wrap_seam(row) {
                // 原版的「強制換行」：寫 null_cell_count+1 個 '-' 逼終端機自動換行，再擦掉；
                // 前一列尾端的 null 要回頭補擦。
                row_separator.push_str(&"-".repeat(self.null_cell_count + 1));
                row_separator.push_str("\x1b[1D\x1b[1X");
                if self.null_cell_count > 0 {
                    row_separator.push_str("\x1b[A");
                    push_fmt(&mut row_separator, format_args!("\x1b[{}C", current_len - self.null_cell_count));
                    push_fmt(&mut row_separator, format_args!("\x1b[{}X", self.null_cell_count));
                    push_fmt(&mut row_separator, format_args!("\x1b[{}D", current_len - self.null_cell_count));
                    row_separator.push_str("\x1b[B");
                }
                self.last_content_cursor_row = row + 1;
                self.last_content_cursor_col = 0;
                self.last_cursor_row = row + 1;
                self.last_cursor_col = 0;
            }
        }
        self.all_rows.push(std::mem::take(&mut self.current_row));
        self.all_row_separators.push(row_separator);
        self.null_cell_count = 0;
    }

    /// 下一列是接續列時，能不能直接靠自動換行接上（不需要強制換行）。
    fn is_valid_wrap_seam(&self, row: usize) -> bool {
        let current_len = self.buf.cols();
        let this_last = self.cell_or_null(Some(row), current_len.checked_sub(1));
        let this_last_second = self.cell_or_null(Some(row), current_len.checked_sub(2));
        let next_first = self.cell_or_null(Some(row + 1), Some(0));
        let next_wide = next_first.width > 1;
        // 原版：`nextCell.getChars() && isNextRowFirstCharDoubleWidth ? nullCellCount <= 1 : nullCellCount <= 0`
        let room_ok =
            if !next_first.text.is_null() && next_wide { self.null_cell_count <= 1 } else { self.null_cell_count == 0 };
        if !room_ok {
            return false;
        }
        let has_content = |cell: &CellView<'_>| !cell.text.is_null() || cell.width == 0;
        let last_fits = has_content(&this_last) && this_last.attr.same_bg(&next_first.attr);
        let wide_fits = next_wide
            && has_content(&this_last_second)
            && this_last.attr.same_bg(&next_first.attr)
            && this_last_second.attr.same_bg(&next_first.attr);
        last_fits || wide_fits
    }

    fn flush_null_cells(&mut self) {
        if self.cursor_style.same_bg(&self.background_cell) {
            push_fmt(&mut self.current_row, format_args!("\x1b[{}C", self.null_cell_count));
        } else {
            push_fmt(&mut self.current_row, format_args!("\x1b[{}X", self.null_cell_count));
            push_fmt(&mut self.current_row, format_args!("\x1b[{}C", self.null_cell_count));
        }
        self.null_cell_count = 0;
    }

    fn next_cell(&mut self, cell: CellView<'_>, at: CellAt) {
        if cell.width == 0 {
            return;
        }
        let is_empty = cell.text.is_null();
        let sgr = diff_style(&cell.attr, &self.cursor_style);
        let style_changed = if is_empty { !self.cursor_style.same_bg(&cell.attr) } else { !sgr.is_empty() };
        if style_changed {
            if self.null_cell_count > 0 {
                if !self.cursor_style.same_bg(&self.background_cell) {
                    push_fmt(&mut self.current_row, format_args!("\x1b[{}X", self.null_cell_count));
                }
                push_fmt(&mut self.current_row, format_args!("\x1b[{}C", self.null_cell_count));
                self.null_cell_count = 0;
            }
            self.last_content_cursor_row = at.row;
            self.last_cursor_row = at.row;
            self.last_content_cursor_col = at.col;
            self.last_cursor_col = at.col;
            sgr.write_to(&mut self.current_row);
            self.cursor_style = cell.attr;
            self.cursor_style_row = at.row;
            self.cursor_style_col = at.col;
        }
        match cell.text {
            CellText::Null => self.null_cell_count += usize::from(cell.width),
            CellText::Glyph { base, combining } => {
                if self.null_cell_count > 0 {
                    self.flush_null_cells();
                }
                self.current_row.push(base);
                self.current_row.extend(combining.iter());
                self.last_content_cursor_row = at.row;
                self.last_cursor_row = at.row;
                self.last_content_cursor_col = at.col + usize::from(cell.width);
                self.last_cursor_col = at.col + usize::from(cell.width);
            }
        }
    }

    fn serialize_string(mut self) -> String {
        let line_count = self.buf.line_count();
        let row_end = if line_count - self.first_row <= self.term_rows {
            self.last_cursor_col = self.last_content_cursor_col;
            self.last_cursor_row = self.last_content_cursor_row;
            self.last_content_cursor_row + 1 - self.first_row
        } else {
            self.all_rows.len()
        };
        let mut content = String::with_capacity(self.all_rows.iter().map(String::len).sum::<usize>() + row_end * 2);
        (0..row_end).for_each(|index| {
            content.push_str(&self.all_rows[index]);
            if index + 1 < row_end {
                content.push_str(&self.all_row_separators[index]);
            }
        });
        let cursor = self.buf.cursor();
        let base_y = line_count.saturating_sub(self.term_rows);
        let dy = (base_y + cursor.y) as i64 - self.last_cursor_row as i64;
        let dx = cursor.x as i64 - self.last_cursor_col as i64;
        match dy.cmp(&0) {
            std::cmp::Ordering::Greater => push_fmt(&mut content, format_args!("\x1b[{dy}B")),
            std::cmp::Ordering::Less => push_fmt(&mut content, format_args!("\x1b[{}A", -dy)),
            std::cmp::Ordering::Equal => {}
        }
        match dx.cmp(&0) {
            std::cmp::Ordering::Greater => push_fmt(&mut content, format_args!("\x1b[{dx}C")),
            std::cmp::Ordering::Less => push_fmt(&mut content, format_args!("\x1b[{}D", -dx)),
            std::cmp::Ordering::Equal => {}
        }
        let sgr = diff_style(&self.cur_attr, &self.cursor_style);
        if !sgr.is_empty() {
            sgr.write_to(&mut content);
        }
        content
    }
}

#[derive(Clone, Copy)]
struct CellAt {
    row: usize,
    col: usize,
}

#[derive(Clone, Copy)]
struct RowEnd {
    row: usize,
    is_last_row: bool,
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// 測試用的畫面：每列一個字串（`.` 是 null 格），游標與換行標記手動給。
    pub struct TextBuffer {
        pub lines: Vec<Vec<(Option<char>, Attr)>>,
        pub wrapped: Vec<bool>,
        pub cols: usize,
        pub cursor: CursorPos,
    }

    impl TextBuffer {
        pub fn from_rows(rows: &[&str], cols: usize) -> Self {
            let lines = rows
                .iter()
                .map(|row| {
                    let chars: Vec<Option<char>> = row.chars().map(|c| (c != '.').then_some(c)).collect();
                    (0..cols).map(|col| (chars.get(col).copied().flatten(), Attr::default())).collect()
                })
                .collect();
            Self { lines, wrapped: vec![false; rows.len()], cols, cursor: CursorPos::default() }
        }
    }

    impl ScreenBuffer for TextBuffer {
        fn line_count(&self) -> usize {
            self.lines.len()
        }
        fn cols(&self) -> usize {
            self.cols
        }
        fn is_wrapped(&self, row: usize) -> bool {
            self.wrapped[row]
        }
        fn cell(&self, row: usize, col: usize) -> CellView<'_> {
            let (text, attr) = self.lines[row][col];
            match text {
                Some(base) => CellView { text: CellText::Glyph { base, combining: &[] }, width: 1, attr },
                None => CellView::null(attr),
            }
        }
        fn cursor(&self) -> CursorPos {
            self.cursor
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TextBuffer;
    use super::*;

    fn snapshot(buf: TextBuffer, rows: usize) -> Snapshot<TextBuffer> {
        Snapshot {
            cols: buf.cols,
            rows,
            normal: buf,
            alt: None,
            cur_attr: Attr::default(),
            modes: Modes::default(),
            scroll_region: None,
        }
    }

    #[test]
    fn plain_rows_are_joined_with_crlf_and_trailing_rows_dropped() {
        let mut buf = TextBuffer::from_rows(&["ab", "cd", "", ""], 4);
        buf.cursor = CursorPos { x: 2, y: 1 };
        assert_eq!(serialize(&snapshot(buf, 4)), "ab\r\ncd");
    }

    #[test]
    fn trailing_spaces_become_cursor_moves_only_at_line_end() {
        // 「a  b」中間的空白保留成字元；行尾的空白變成 null、不輸出；空的最後一列不輸出，改用游標移動到位
        let mut buf = TextBuffer::from_rows(&["a  b  ", ""], 6);
        buf.cursor = CursorPos { x: 0, y: 1 };
        assert_eq!(serialize(&snapshot(buf, 2)), "a  b\x1b[1B\x1b[4D");
    }

    #[test]
    fn colors_use_basic_bright_palette_and_rgb_forms() {
        let red = Attr { fg: Color::Palette(1), ..Attr::default() };
        let bright_bg = Attr { bg: Color::Palette(12), ..Attr::default() };
        let palette = Attr { fg: Color::Palette(200), ..Attr::default() };
        let rgb = Attr { fg: Color::Rgb(0x10_20_30), flags: flag::BOLD, ..Attr::default() };
        let mut params = String::new();
        [red, bright_bg, palette, rgb].iter().for_each(|attr| diff_style(attr, &Attr::default()).write_to(&mut params));
        assert_eq!(params, "\x1b[31m\x1b[104m\x1b[38;5;200m\x1b[38;2;16;32;48;1m");
        assert!(diff_style(&Attr::default(), &Attr::default()).is_empty());
        let mut reset = String::new();
        diff_style(&Attr::default(), &red).write_to(&mut reset);
        assert_eq!(reset, "\x1b[0m");
    }

    #[test]
    fn modes_mouse_encoding_and_extras_are_appended() {
        let mut snap = snapshot(TextBuffer::from_rows(&["x"], 3), 1);
        snap.modes = Modes {
            bracketed_paste: true,
            send_focus: true,
            mouse_tracking: MouseTracking::Vt200,
            mouse_encoding: MouseEncoding::Sgr,
            cursor_hidden: true,
            ..Modes::default()
        };
        snap.scroll_region = Some(ScrollRegion { top: 0, bottom: 0 });
        assert_eq!(serialize(&snap), "x\x1b[1D\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[1;1r\x1b[1;1H\x1b[?25l");
    }

    #[test]
    fn wrapped_rows_continue_without_a_line_break() {
        let mut buf = TextBuffer::from_rows(&["abc", "de"], 3);
        buf.wrapped = vec![false, true];
        buf.cursor = CursorPos { x: 2, y: 1 };
        assert_eq!(serialize(&snapshot(buf, 2)), "abcde");
    }

    #[test]
    fn a_wrapped_row_after_null_cells_is_forced_to_wrap() {
        // 上一列尾端是 null，靠自動換行接不起來：原版寫 '-' 逼它換行再擦掉
        let mut buf = TextBuffer::from_rows(&["ab.", "cd"], 3);
        buf.wrapped = vec![false, true];
        buf.cursor = CursorPos { x: 2, y: 1 };
        assert_eq!(serialize(&snapshot(buf, 2)), "ab--\x1b[1D\x1b[1X\x1b[A\x1b[2C\x1b[1X\x1b[2D\x1b[Bcd");
    }
}
