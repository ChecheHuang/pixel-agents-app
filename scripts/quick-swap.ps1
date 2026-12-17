# 快速換版：把目前的程式碼編成免安裝版，換掉桌面的免安裝版並重開。
# 跟 release-windows.ps1 的差別：不升版號、不 commit、不編安裝版、不建 GitHub Release，工作區有沒 commit 的改動也沒關係。
# 可以在工坊裡面的 Claude 跑，session 不會中斷：編譯完後，換檔、開新版、請舊版關視窗交給脫離這個程序樹的背景程序
# （swap-desktop.ps1）。新版先開並連上同一個 pixel-agents server，舊版才關視窗，所以 agent 與終端機都留著。
#
# 用法：pwsh.exe -NoProfile -File scripts/quick-swap.ps1
# 最後一行印出 RESULT {json}
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$productName = '工坊'
# 改名前的名字：桌面上的免安裝版可能還是這個名字，沿用它（換版不改檔名，工作列釘選才不會掉）
$legacyNames = @('小黑工作室')
$releaseDir = Join-Path $root 'target\release'
$embedDir = Join-Path $root 'target\embed'

# 輔助程式要先編好內嵌（見 build.rs），跟 build-windows.sh 的前兩步一樣，只是不打 NSIS
cargo build --release --bin claude-shim --bin pixel-agents-mcp
if ($LASTEXITCODE) { throw '編輔助程式失敗' }
New-Item -ItemType Directory -Force $embedDir | Out-Null
Copy-Item (Join-Path $releaseDir 'claude-shim.exe'), (Join-Path $releaseDir 'pixel-agents-mcp.exe') -Destination $embedDir -Force

$env:PA_EMBED_DIR = $embedDir
npx --yes @tauri-apps/cli@2 build --no-bundle
if ($LASTEXITCODE) { throw '編主程式失敗' }

$built = Join-Path $releaseDir 'pixel-agents-app.exe'
if (-not (Test-Path $built)) { throw "找不到編譯結果：$built" }

# 沿用桌面現有的檔名（工作列釘選靠捷徑路徑記住，改名會掉）；桌面沒有才用目前版本號命名
$desktop = [Environment]::GetFolderPath('Desktop')
$existing = @(@($productName) + $legacyNames | ForEach-Object { Get-ChildItem $desktop -Filter "${_}_*_x64-portable.exe" }) | Select-Object -First 1
$version = (Get-Content (Join-Path $root 'tauri.conf.json') -Raw | ConvertFrom-Json).version
$target = if ($existing) { $existing.FullName } else { Join-Path $desktop "${productName}_${version}_x64-portable.exe" }

# 用 WMI 建立程序：它不屬於這個終端機的程序樹，工坊被關掉時不會跟著被收掉
$helper = Join-Path $PSScriptRoot 'swap-desktop.ps1'
$instancesDir = Join-Path $env:LOCALAPPDATA 'pixel-agents-app\instances'
$command = "`"$([Environment]::ProcessPath)`" -NoProfile -WindowStyle Hidden -File `"$helper`" -Built `"$built`" -Target `"$target`" -InstancesDir `"$instancesDir`""
$started = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $command; CurrentDirectory = $root }
if ($started.ReturnValue -ne 0) { throw "背景換檔程序啟動失敗（代碼 $($started.ReturnValue)）" }

$result = [ordered]@{ built = $built; target = $target; helperPid = $started.ProcessId }
"RESULT $($result | ConvertTo-Json -Compress)"
