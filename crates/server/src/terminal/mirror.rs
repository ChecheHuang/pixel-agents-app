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
//! **建議：`alacritty_terminal::Term` 當鏡像＋自己移植 serialize addon 的輸出格式。** 主要理由是 reflow 與完整的模式
//! 追蹤；這兩個 vt100 都要自己補，補完的量比寫序列化還大。
//!
//! ## 字元寬度（最大的風險）
//!
//! 兩個候選都用 `unicode-width` 0.2.3（Unicode 16），前端 xterm.js 沒載 unicode11 addon，用的是 Unicode 6 的表。
//! 實測（2026-12-22，同一組字元分別丟進 `@xterm/headless` 5.5.0 的 `unicodeService.getStringCellWidth` 與 `unicode-width`）：
//! - Claude Code 介面用的符號（⏺ ✻ ⎿ ✶ · … ❯ ✔ ⚠、框線 │ ─ ╭、▶ ● ◯ █ ░）兩邊都是 1；中日韓文字兩邊都是 2。
//! - **emoji 不一樣**：😀（U+1F600）xterm.js 是 1、`unicode-width` 是 2。Claude 回覆或使用者輸入裡有 emoji 時，
//!   鏡像跟前端對同一列的排法會差一格，重連後那一列後半段會錯位。
//!
//! 兩個候選的寬度函式都寫死在 `Term::input` 裡、不能替換，所以只有三條路（需要決定）：
//! 1. **前端載入 `@xterm/addon-unicode11`**（建議）：xterm.js 改用 Unicode 11 的表，跟 `unicode-width` 只差 Unicode 12 以後
//!    新增的 emoji；也順便修好「即時畫面」本身的 emoji 錯位（Claude Code 用 string-width 算寬度，本來就當 emoji 是 2 格）。
//!    代價：要改 fork 的 webview-ui（加一個 addon，外觀上 emoji 會變成佔 2 格）。
//! 2. 前端不動，vendor 一份 `alacritty_terminal`，把 `input()` 的寬度改成移植自 xterm.js `UnicodeV6.ts` 的表（約 150 行範圍表）。
//!    跟前端完全一致，但要自己維護一個 fork。
//! 3. 接受差異：只影響含 emoji 的列，而且只在重連那一刻。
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

use super::sessions::TerminalSize;

/// 一個終端機的畫面鏡像。只在讀取執行緒（寫入）與 attach（序列化）時使用，由 [`super::sessions`] 加鎖保護。
pub struct ScreenMirror {
    _private: (),
}

impl ScreenMirror {
    /// 捲動緩衝 `TERMINAL_MIRROR_SCROLLBACK_LINES`（5000）列。
    pub fn new(size: TerminalSize) -> Self {
        let _ = size;
        todo!("terminal 區塊")
    }

    /// 吃進 PTY 的原始輸出（位元組；多位元組字元可以被切在兩次呼叫之間）。
    pub fn feed(&mut self, bytes: &[u8]) {
        let _ = bytes;
        todo!("terminal 區塊")
    }

    pub fn resize(&mut self, size: TerminalSize) {
        let _ = size;
        todo!("terminal 區塊")
    }

    /// 給全新、同大小的終端機重現目前畫面的字串（格式見模組說明，含滑鼠編碼）。
    pub fn serialize(&self) -> String {
        todo!("terminal 區塊")
    }
}
