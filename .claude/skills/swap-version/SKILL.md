---
name: swap-version
description: 工坊（pixel-agents-app）改完功能後，讓使用者在正式版開著、session 不中斷的情況下驗收並換成新版：先開「（開發版）」視窗給使用者驗收，確認後用 quick-swap 把桌面的正式版換成新版。使用時機：使用者說「我自己驗收」「開開發版給我看」「換版」「快速換版」「換成新版」「更新桌面版但不要關 session」「quick swap」。要正式發布（升版號、GitHub Release）用 release skill；要 Claude 自己驅動開發版驗收用 verify-dev-build skill。
---

# 驗收並換版（不中斷 session）

使用者平常開著正式版、同時開好幾個 session。工坊支援多開（`src/instances.rs`）：後開的會連上 3100 已有的 pixel-agents server，agent 與終端機都在 server 裡，所以**開新版再關舊版，session 不會斷**。

## A. 給使用者驗收（開發版）

1. `cargo test --bins`（有改純計算時），再 `cargo build`。改 JS 也要重編（`include_str!`）。
2. 開 `target\debug\pixel-agents-app.exe`：
   ```powershell
   $env:PIXEL_AGENTS_APP_PORT = '3100'; $env:PIXEL_AGENTS_DEV_BACKGROUND = '1'; Start-Process conhost.exe -ArgumentList '--headless', (Resolve-Path .\target\debug\pixel-agents-app.exe)
   ```
   開發版預設用 3199（自己開一個 server，不碰正式版）；這裡明確設成 3100，才會連進正式版的 server、看到同一批 session。
   開發版主視窗標題是「工坊（開發版）」，正式版是「工坊」，兩個同時開也分得出來。用 `(Get-Process -Id <pid>).MainWindowTitle` 確認標題。
3. 回報要請使用者在「（開發版）」視窗驗收的項目，**驗收完才 commit**（專案 CLAUDE.md 規定）。開發版留著讓使用者操作，不要自己關。
4. 使用者驗收完說可以關，再用 `Stop-Process -Id <pid>` 關掉自己開的那個（只關自己啟動的 pid，不要用名稱殺，會誤殺使用者開的）。

注意：
- 正式版開著時，開發版的除錯埠（`PIXEL_AGENTS_CDP_PORT`）不會生效（同一個 WebView2 資料夾，第一個開的才算數），連不上 9333。要用 CDP 自動驗收請改用 verify-dev-build skill（它會先確認沒有別的實例）。
- 開發版沒優化，吃的 CPU 比正式版多，驗收完就關。
- LINE 遙控、公開網址等「同一時間只能一個」的功能，不要在兩個版本同時開。

## B. 換成新版（quick-swap）

使用者驗收通過、想把桌面的正式版也換成新版時：

```powershell
pwsh.exe -NoProfile -File scripts/quick-swap.ps1
```

timeout 給 600000（編 release 要幾分鐘）。這支腳本：

1. 編輔助程式與主程式（`tauri build --no-bundle`，不做安裝版、不升版號、不 commit、不建 Release；工作區有沒 commit 的改動也可以）
2. 啟動脫離程序樹的背景程序 `scripts/swap-desktop.ps1`：桌面舊檔改名成 `.old-時間` → 新版放回**原檔名**（工作列釘選不掉）→ 開新版 → 等新版出現在 instances 登記後，才請舊版 `CloseMainWindow`（不是 Kill）。新版 45 秒內沒出現就不動舊版。

可以在工坊裡面的 Claude 跑，session 不會中斷；使用者的視窗會換成新的一個。最後一行 `RESULT {json}` 有 `built`、`target`。背景程序的結果在 `$env:TEMP\pixel-agents-swap.log`，**回報前讀這個檔確認「新版已開，舊版已請它關視窗」**，沒看到就是失敗，說明原因。

注意：
- 舊版若是 server 擁有者，關視窗後會留在背景（沒有視窗）等其他實例都關了才結束；公開網址（tunnels）會先關掉。這是正常的。
- 桌面檔名裡的版本號不會變，要到 release skill 才升版。
- 換版後桌面 `.old-*.exe` 若還被背景的舊程序佔著刪不掉，下次換版時會自動清。

## C. 回報

- 開發版 pid、標題確認結果；使用者要驗收哪幾項
- 換版時：build 是否成功、log 的結果、桌面檔路徑
- 提醒：只是換了桌面檔，**要正式發布仍要跑 release skill**
