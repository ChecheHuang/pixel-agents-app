# README 示範影片的錄製腳本

介面改版後，用來重錄 `docs/media/demo-*.gif`。全部在 `C:\demo` 的假專案與隔離的家目錄裡跑，不碰自己的設定；**會用目前登入的 Claude 帳號跑幾段小任務**（`git` 那支幾乎不用）。
需要 ffmpeg、Python（Pillow、numpy）、Node 24。

1. `cargo build`，再跑 `node scripts/demo-video/setup.mjs`（建假專案）、`pwsh scripts/demo-video/start.ps1`（開示範工坊：埠 3199、除錯埠 9333；錄的時候視窗全透明、滑鼠穿透，不影響操作電腦）。
2. 只有 `browser` 要先自己開測試網頁（別支會自己開）：在 `C:\demo\shop\web` 跑 `python -m http.server 4173 --bind 127.0.0.1`。
3. `node scripts/demo-video/scene-office.mjs`（或 `characters`（辦公室互動與角色，不花 token）、`team`、`worktree`、`browser`、`phone`、`share`、`git`、`html`、`desktop`、`camera`、`images`）錄影。`share` 會真的開一條公開網址（只有假頁面），錄完自動關掉；`desktop` 會在畫面上開一個示範用的訂單視窗。`git` 錄之前要先重跑 `setup.mjs`。
4. `python -X utf8 scripts/demo-video/render.py office` 產出 `C:\demo\out` 裡的中英文 mp4、gif 與總覽圖；先看總覽圖再採用。

5. 總覽影片：各段都有成品之後跑 `python -X utf8 scripts/demo-video/overview.py`，產出 `C:\demo\out\overview.<zh|en>.mp4`。GitHub 的 README 只會播放「從網頁上傳」的影片（repo 裡的 mp4 點了會變下載）：在 repo 開新 issue、把 mp4 拖進留言框（免費帳號上限 10 MB），把產生的 `user-attachments` 網址單獨一行貼進兩份 README，issue 不用送出。

鏡頭、字幕、快轉記在 `C:\demo\raw\<名稱>.json`，只改這些不必重錄，重跑第 4 步就好。
錄完關掉示範工坊，`C:\demo` 可以整個刪掉。
