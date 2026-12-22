# 終端機鏡像的逼真度測試

server 替每個終端機留一份畫面鏡像（`crates/server/src/terminal/mirror.rs`），前端重新整理或斷線重連時，
就把這份鏡像序列化後送過去。這裡用來檢查「重連後看到的畫面」跟「一直開著的畫面」是否一模一樣。

比對方式：同一份串流分別產生三種畫面，再逐格比對字、寬度、顏色、屬性、換行標記、游標與模式。

- **truth**：把串流直接餵給 `@xterm/headless`，也就是前端實際看到的畫面。
- **node**：照 Node server 的做法，用 headless 加上 `@xterm/addon-serialize` 序列化，再重播到一個新的終端機。
- **rust**：用 Rust 鏡像的快照（`examples/term_snapshot`）重播到一個新的終端機。

## 執行

```powershell
cargo build --release -p pixel-agents-server --example term_snapshot
# 若 pixel-agents/ 子模組沒有 node_modules（例如在 git worktree 裡），指到有裝套件的那份
$env:PIXEL_AGENTS_DIR = 'C:\work\alphacore\pixel-agents-app\pixel-agents'
node scripts/term-fidelity/harness/compare.mjs [串流名稱篩選]
```

結果會寫到 `results/`（已列入 gitignore）。只要「rust↔truth」的差異超過 `expected.json` 允許的範圍，就以 exit 1 結束。

## 串流

- `streams/r*`：真實程式的輸出（`harness/capture-real.mjs`，會用 node-pty 跑 cmd、git、pwsh 與 `claude --version/--help`）。
- `streams/s*`：合成的高風險情境（`harness/gen-synthetic.mjs`）。

格式：`{ name, cols, rows, events: [{t:'d', b64} | {t:'r', cols, rows}] }`（比對只看順序，不看時間）。

## 錄一個真的 Claude session

開發版啟動前設定 `PIXEL_AGENTS_TERMINAL_RECORD_DIR=<資料夾>`。之後每個終端機的 PTY 輸出與 resize，都會錄成
`agent-<id>-<毫秒>.json`，格式跟上面相同；把檔案放進 `streams/` 就能直接比對。這個開關預設關閉，關閉時不做任何事。
工坊當掉時錄到一半的檔案會缺少結尾，兩邊的讀取程式都會自動補上。錄下來的內容就是終端機畫面，可能含有對話內容與路徑，
**不要 commit 私人的錄製檔**。
