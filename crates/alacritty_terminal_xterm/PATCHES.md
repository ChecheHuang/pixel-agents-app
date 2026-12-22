# alacritty_terminal 0.26.0（工坊補丁版）

來源：crates.io 的 `alacritty_terminal` 0.26.0（<https://github.com/alacritty/alacritty>，Apache-2.0，授權見 `LICENSE-APACHE`）。
只複製 `src/`；上游的 `tests/`（約 46 MB 的錄製檔）沒有帶進來，所以 `Cargo.toml` 拿掉了 `[[test]] ref`。

用途：pixel-agents server（`crates/server` 的 `terminal::mirror`）的終端機畫面鏡像。前端是 xterm.js 5.5，
鏡像要跟它排出一模一樣的格子，重新連線時還原的畫面才會對（比對工具見 `scripts/term-fidelity/`）。

## 補丁（搜尋 `[工坊補丁]`）

都由新的 `term::Config::xterm_compat` 控制（預設 false＝上游行為，上游的單元測試照樣成立）：

1. **字寬**：`Term::input` 改用 `src/xterm_compat.rs` 的 `wcwidth`（照抄 xterm.js 預設的 `UnicodeV6` 表：emoji 1 格），
   不用 `unicode-width`（Unicode 15+，emoji 2 格）。
2. **`ESC[2J`（ED 2）不把畫面推進捲動區**：xterm.js 只清畫面；上游在主畫面會先把內容捲進歷史。

另外加了兩個唯讀存取函式（不改行為）：`Term::inactive_grid()`（在替代畫面時讀主畫面）、`Term::scroll_region()`。

升級上游版本時：重新複製 `src/`，再把上面四處補回去，並重跑 `scripts/term-fidelity` 的比對。
