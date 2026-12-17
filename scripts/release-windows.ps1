# 發布工坊（Windows）的本機部分：升版號並 commit → 打包 → 工作列釘選改指新版 → 背景程序先開新版、再讓舊版關視窗（session 不中斷）。
# 建立 GitHub Release（上傳安裝檔）由 .claude/skills/release/SKILL.md 用 gh release create 做。
#
# 用法：pwsh.exe -File scripts/release-windows.ps1 [-Version 1.2.3]
#   沒給 -Version 就把最後一段加一（0.9.0 → 0.9.1）；功能多的大改版自己指定，例如 -Version 0.10.0
# 最後一行印出 RESULT {json}，給 skill 讀
param([string]$Version)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# 跟 tauri.conf.json 的 productName 一致；正在跑的程式用路徑裡的這個名字認（開發版 target\debug 不算）
$productName = '工坊'
# 改名前的名字：桌面上舊的免安裝版、工作列釘選可能還是這個名字，第一次用新名字發布時一樣要換掉
$legacyNames = @('小黑工作室')
$desktopPatterns = @(@($productName) + $legacyNames | ForEach-Object { "${_}_*_x64-portable.exe" })

function Get-NextVersion([string]$current) {
  $parts = $current.Split('.')
  "$($parts[0]).$($parts[1]).$([int]$parts[2] + 1)"
}

# 效能紀錄（perf-snapshot.ps1 剛寫進去的）跟版本號一起 commit，其他改動要先 commit
$perfHistory = 'scripts/perf-history.md'
if (git status --porcelain | Where-Object { $_.Substring(3) -ne $perfHistory }) {
  throw '工作區有沒 commit 的改動，先 commit 再發布'
}

$conf = Get-Content tauri.conf.json -Raw | ConvertFrom-Json
$current = $conf.version
$next = if ($Version) { $Version } else { Get-NextVersion $current }
if ($next -notmatch '^\d+\.\d+\.\d+$') { throw "版本號格式不對：$next" }
if ($next -eq $current) { throw "版本號沒變：$current" }

# 升版號：三個檔案只換版本那一處，其他不動（直接改文字，保留 LF 換行與 UTF-8 無 BOM）
$utf8 = [System.Text.UTF8Encoding]::new($false)
function Update-Once([string]$file, [string]$pattern, [string]$replacement) {
  $path = Join-Path $root $file
  $text = [IO.File]::ReadAllText($path, $utf8)
  $regex = [regex]::new($pattern, 'Multiline')
  if ($regex.Matches($text).Count -ne 1) { throw "$file 找不到唯一的版本號位置" }
  [IO.File]::WriteAllText($path, $regex.Replace($text, $replacement, 1), $utf8)
}
$escaped = [regex]::Escape($current)
Update-Once tauri.conf.json "`"version`": `"$escaped`"" "`"version`": `"$next`""
Update-Once Cargo.toml "^version = `"$escaped`"" "version = `"$next`""
Update-Once Cargo.lock "(?<=^name = `"pixel-agents-app`"\n)version = `"$escaped`"" "version = `"$next`""
git add Cargo.lock Cargo.toml tauri.conf.json
if (Test-Path $perfHistory) { git add $perfHistory }
git commit -q -m "chore: 版本 $next" -m 'Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>'
if ($LASTEXITCODE) { throw 'commit 版本號失敗' }

# PATH 上的 bash 可能是 Windows 內建的 WSL bash（裡面沒有 cargo），所以直接用 Git 附的 bash
$gitBash = Join-Path (Split-Path (Split-Path (Get-Command git).Source -Parent) -Parent) 'bin\bash.exe'
& $(if (Test-Path $gitBash) { $gitBash } else { 'bash' }) scripts/build-windows.sh
if ($LASTEXITCODE) { throw '打包失敗' }
$portable = Join-Path $root "dist-windows\${productName}_${next}_x64-portable.exe"
$setup = Join-Path $root "dist-windows\${productName}_${next}_x64-setup.exe"
if (-not (Test-Path $portable)) { throw "找不到打包結果：$portable" }

# 桌面：舊的免安裝版交給背景程序換掉（見下方），這裡先決定新檔放哪、舊檔是哪個
$desktop = [Environment]::GetFolderPath('Desktop')
$oldDesktopFiles = @($desktopPatterns | ForEach-Object { Get-ChildItem $desktop -Filter $_ })
$desktopCopy = Join-Path $desktop (Split-Path $portable -Leaf)

# 工作列釘選：把指向舊版免安裝版的釘選捷徑改指到新版（釘選位置不變，舊版的釘選也就沒了）。
# Windows 11 沒有正式的「用程式釘選」方法，所以第一次要使用者自己對桌面的檔案按右鍵「釘選到工作列」；
# 只改捷徑的目標，不改檔名（工作列是用捷徑的路徑記住釘選的，改名會掉）
function Update-PinnedShortcuts([string]$folder, [string[]]$patterns, [string]$target) {
  if (-not (Test-Path $folder)) { return @() }
  $shell = New-Object -ComObject WScript.Shell
  @(Get-ChildItem $folder -Filter *.lnk | ForEach-Object {
      $link = $shell.CreateShortcut($_.FullName)
      # 有些釘選（例如 Microsoft Store 的程式）沒有目標路徑，跳過
      $leaf = if ($link.TargetPath) { Split-Path $link.TargetPath -Leaf } else { '' }
      if ($leaf -and @($patterns | Where-Object { $leaf -like $_ }).Count -gt 0) {
        $link.TargetPath = $target
        $link.WorkingDirectory = Split-Path $target -Parent
        $link.IconLocation = "$target,0"
        $link.Save()
        $_.FullName
      }
    })
}
$taskbarPins = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
$pinned = Update-PinnedShortcuts $taskbarPins $desktopPatterns $desktopCopy

# 換桌面的檔：背景程序（swap-desktop.ps1）先開新版、新版連上同一個 pixel-agents server 後，才請舊版關視窗，session 不會中斷，
# 所以在工坊裡面的 Claude 也能跑。用 WMI 建立，才不會被舊版關掉時一起收掉。原本沒開就只換檔，不會自己開
$retire = if ($oldDesktopFiles) { $oldDesktopFiles[0].FullName } else { $desktopCopy }
$instancesDir = Join-Path $env:LOCALAPPDATA 'pixel-agents-app\instances'
$helper = Join-Path $PSScriptRoot 'swap-desktop.ps1'
$command = "`"$([Environment]::ProcessPath)`" -NoProfile -WindowStyle Hidden -File `"$helper`" -Built `"$portable`" -Target `"$desktopCopy`" -InstancesDir `"$instancesDir`" -Retire `"$retire`""
$started = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $command; CurrentDirectory = $root }
if ($started.ReturnValue -ne 0) { throw "背景換檔程序啟動失敗（代碼 $($started.ReturnValue)）" }

$result = [ordered]@{
  previous   = $current
  version    = $next
  portable   = $portable
  setup      = $setup
  desktop    = $desktopCopy
  swapLog    = (Join-Path $env:TEMP 'pixel-agents-swap.log')
  pinned     = @($pinned)
}
"RESULT $($result | ConvertTo-Json -Compress)"
