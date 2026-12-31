---
name: release
description: 重新打包並發布工坊（Windows 免安裝版）：升版號並 commit、打包、自動關掉電腦上正在跑的工坊、換掉桌面的免安裝版（原本有開就重開新版）、push 並建立 GitHub Release 附上安裝檔。使用時機：使用者說「重新包」「打包」「發布」「發新版」「包一版」「更新桌面版」「release」。
---

# 發布工坊

完整流程：本機部分交給 `scripts/release-windows.ps1`，發布用 `gh release create` 建 GitHub Release。

## 0. 開始前

- 工作區要乾淨。有沒 commit 的改動就先問使用者要不要一起 commit；不要自己決定把它們發出去。
- 版本號預設把最後一段加一（0.9.0 → 0.9.1）。新功能多、想升中間那段時，使用者會指定，用 `-Version x.y.z`（例如 0.10.0）。
- **會關掉正在跑的工坊**（免安裝版和安裝版都算）。裡面開著的 Claude session 會一起結束，之後可以從「以前的對話」接回來。使用者要求這個 skill 就等於同意關閉，不必再問；但回報時要寫出關掉了什麼。
- 這個 Claude 如果是在工坊裡面跑的，腳本會拒絕執行（關掉它會連自己一起關掉）。這時請使用者在 VS Code 等外面的終端機開 Claude 再跑。
- **使用者要求這個 skill 就等於同意 push 到 main 並建立 Release**（Release 要有 tag 和 commit 在 GitHub 上）。
- **開工前用一次 AskUserQuestion 問一題**（Windows 免安裝版與安裝版一定會放，不用問）：「Release 要不要也放 Mac 版？」選項「否（預設）」排第一。選「是」要多等 GitHub Actions 打包約 6～8 分鐘（見第 1b 步）。

## 0.5 量常駐成本（每次都做）

功能一直加，常駐的 CPU 與記憶體也會跟著漲，發布前量一次留紀錄：

```powershell
cargo build
pwsh.exe -NoProfile -File scripts/perf-snapshot.ps1
```

約 8 分鐘，超過前景指令的上限，用背景執行等它結束。腳本自己開開發版量三個狀態，各量三次（每次 10 秒）取中位數：「主視窗」（沒有 agent）、「背景」（縮到最小、降記憶體之後）、「終端機持續輸出」（另開一個隔離的家目錄，開一個終端機一直印字；不碰使用者的設定），結果附加到 `scripts/perf-history.md`（下一步的版本 commit 會一起帶上）。開發版正在跑會拒絕，先關掉（只關 `target\debug` 的，不要動正式版）。

最後一行 `RESULT {json}`：`skipped` 有東西代表那個狀態沒量到（寫出原因，不擋發布）；`warnings` 有東西代表比上一次、或記憶體比固定的基準（腳本的 `$baselineSince`）多超過 15%，都只跟同一台電腦的紀錄比；`uncompared` 有東西代表這台電腦第一次量那個狀態、沒有比較過，回報時講明。有 `warnings` 時，回報時要寫出來，並用 `git log <上一個版本 commit>..HEAD --oneline` 找可能的原因（新的輪詢、視窗、動畫）。量不起來（例如畫面沒出來）就回報原因，不擋發布。

## 1. 本機：升版號、打包、換桌面

```powershell
pwsh.exe -NoProfile -File scripts/release-windows.ps1          # 或加 -Version 1.0.0
```

timeout 給 600000（打包要幾分鐘）。腳本依序：

1. 確認工作區乾淨（`scripts/perf-history.md` 例外）→ 升 `tauri.conf.json`、`Cargo.toml`、`Cargo.lock` 的版本號，連同效能紀錄 commit `chore: 版本 X`
2. `bash scripts/build-windows.sh` 打包（免安裝版＋安裝版到 `dist-windows/`）
3. 關掉正在跑的工坊（開發版 `target\debug` 不算）
4. 刪掉桌面舊的 `工坊_*_x64-portable.exe`，放新的
5. 工作列上指向舊版免安裝版的釘選捷徑，目標改成桌面的新版（釘選位置不變，舊版釘選就沒了）。Windows 11 沒有正式的「用程式釘選」方法，工作列上沒有釘選時不會自己新增
6. 原本有開免安裝版就用 explorer 重開新版

最後一行是 `RESULT {json}`：`previous`、`version`、`portable`、`setup`、`desktop`、`closed`、`relaunched`、`pinned`（改過的釘選捷徑）。失敗時照錯誤訊息處理，不要重跑整支（版本號可能已經 commit 了，先看 `git log -1`）。

## 1b. Mac 版（使用者選「是」才做）

`.github/workflows/build-macos.yml` 在 push 到 main 時打包 dmg（約 6～8 分鐘），Windows 上打包不出來。

1. `git push`，再用 `gh run list --workflow build-macos.yml -L 1` 找到 HEAD 那次的 run id（`headSha` 要等於 `git rev-parse HEAD`）
2. `gh run watch <id> --exit-status` 等它完成（失敗就回報，不放 Mac 版，其他照做）
3. `gh run download <id> -n pixel-agents-macos-arm64 -D dist-windows`，確認檔名是 `工坊_<版本>_aarch64.dmg`

## 2. 建立 GitHub Release

1. `git push`（1b 推過就不用），然後等 `test` 過了才建 Release：`gh run list --workflow test.yml -L 1 --json databaseId,headSha` 找到 HEAD 那次（`headSha` 要等於 `git rev-parse HEAD`），`gh run watch <id> --exit-status` 等它完成（含 Mac，約 5～8 分鐘）。**紅了就停下來**，用 `gh run view <id> --log-failed` 查出哪個測試壞了告訴使用者，由使用者決定修了重發還是照發。`cargo test --bins` 停在第一個失敗的執行檔，修掉一個可能還有下一個，修完要再看一次結果。
2. GitHub 會把檔名裡的中文拿掉（`工坊_0.3.0_x64-setup.exe` 會變成 `_0.3.0_x64-setup.exe`），先複製成英文檔名再上傳：`Gongfang_<版本>_x64-setup.exe`、`Gongfang_<版本>_x64-portable.exe`、`Gongfang_<版本>_aarch64.dmg`（放在 `dist-windows/`）。檔名結尾不能改：`INSTALL.html` 靠 `*_x64-setup.exe`、`*_x64-portable.exe`、`*aarch64.dmg` 找檔案。
3. 幫免安裝版簽章，有放 Mac 版時 dmg 也要簽（一鍵更新要靠它，沒附的話使用者的工坊會說「這個版本沒有附簽章」）：

   ```powershell
   node scripts/sign-update.mjs dist-windows/Gongfang_<版本>_x64-portable.exe <版本>
   node scripts/sign-update.mjs dist-windows/Gongfang_<版本>_aarch64.dmg <版本>
   ```

   各產生一個 `.sig`。這一版沒放 Mac 版的話，Mac 使用者按更新會看到「沒有可以自動更新的檔案」。私鑰在 `%USERPROFILE%\.gongfang\update-signing-key.pem`（不進 repo；GitHub Secrets 的 `GONGFANG_UPDATE_KEY` 有同一份）。找不到私鑰就停下來問使用者，**不要重新產生**：換了金鑰，已經發出去的版本就收不到更新。
4. 建 Release，tag 用 `v<版本>`，指向剛才的版本 commit：

   ```powershell
   gh release create v<版本> <英文檔名的 setup> <英文檔名的 portable> <portable 的 .sig> [dmg 與它的 .sig] --target main --title "工坊 <版本>" --generate-notes --latest
   ```

   `--generate-notes` 會依上一個 tag 自動列出這次的 commit。
5. `gh release view v<版本> --json assets -q '.assets[] | "\(.name) \(.size)"'` 確認每個檔案都在、大小跟本機一致。
6. 舊版 Release 留著不刪（使用者需要時可以回去下載舊版）。

## 3. 回報

- 新版本號、這次發布包含的 commit（`git log <上一個版本 commit>..HEAD --oneline`）
- 常駐成本：這次的 app 記憶體與 CPU（兩個狀態），跟上一次比；`warnings` 有東西就特別標出來
- 關掉了哪些工坊、有沒有重開
- 工作列釘選：`pinned` 有值就說已改指新版；空的就說工作列上沒有釘選，請使用者對桌面的新檔按右鍵「釘選到工作列」一次，之後發布會自動更新
- Release 網址（`gh release view v<版本> --json url -q .url`）與上傳的檔案
- 最後列出完整路徑：桌面的新檔、`dist-windows` 的新檔
