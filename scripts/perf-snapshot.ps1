param([int]$Seconds = 10)
if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'Run with pwsh (PowerShell 7), not powershell.exe' }
# 上面兩行只用英文、而且要在最前面：Windows PowerShell 5.1 會把這個 UTF-8 檔讀錯、漏掉幾行，
# 下面「換成隔離的家目錄」那幾行一旦被漏掉，開發版就會開在真正的家目錄上。
#
# 發布前量一次常駐成本，記進 scripts/perf-history.md，跟上一次比（release skill 會跑）。
# 用法：pwsh -NoProfile -File scripts/perf-snapshot.ps1   （先 cargo build；開發版不能正在跑）
# 量三個狀態：
#   主視窗            開開發版（帶除錯埠）→ 等畫面好、穩定 → 量。沒有開任何 agent。
#   背景              接著把視窗縮到最小、等它降記憶體（webview_memory.rs，離開前景 60 秒後）→ 量。
#   終端機持續輸出    另外用隔離的家目錄再開一次，開一個普通終端機每 30 毫秒印一列 → 量。
#                     最貴的情境是 agent 一直輸出，只量閒置看不到；隔離是因為要開終端機，不能動到使用者真正的 session 紀錄。
# （以前還量「主視窗＋工作區首頁」，首頁工作區 2026-12-16 拿掉了。）
# 每個狀態量 $samples 次取中位數（單次會差到上百 MB）：主視窗、終端機持續輸出每次都重開，背景在同一次裡連量（降記憶體要等近兩分鐘）。
# 比的是「只算工坊＋WebView2」的數字（見 measure-perf.ps1 -Json），CPU 或記憶體比上一次多超過 15% 就在結果裡提醒；
# 記憶體另外跟固定的基準比：每版只多一點時，只跟上一次比永遠不會提醒。
# 兩種都只跟「同一台電腦」的紀錄比：發布的人不只一個，不同電腦差一百多 MB，混著比會誤報、也會漏掉真的變重。
# 最後一行印 RESULT {json}：rows（這次各狀態的數字）、warnings（變重的項目）、skipped（沒量到的狀態與原因）、uncompared（這台電腦第一次量、沒有東西可以比的狀態）、history（紀錄檔路徑）

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\pixel-agents-app.exe'
$history = Join-Path $PSScriptRoot 'perf-history.md'
$cdpEval = Join-Path $root '.claude\skills\verify-dev-build\scripts\cdp.js'
$cdpPort = 9333
$readyTimeoutSec = 90
$settleSec = 20
$warnRatio = 1.15
$samples = 3
# 記憶體的固定基準：這台電腦從這一天（含）起的第一筆。確定要接受新的用量時才改日期，並在 commit 說明原因。
# 2026-12-31 在同一台電腦交替量過，0.10.36 不比之前的基準 0.10.16 重，所以從這天重新起算
$baselineSince = '2026-12-31'
# 電腦代號：紀錄會公開在 repo，所以不寫電腦名稱
$machine = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes([Environment]::MachineName))).Substring(0, 4).ToLower()
# webview_memory.rs 的 BACKGROUND_DELAY 是 60 秒，之後記憶體還要一段時間才降完（實測 75 秒 379 MB、100 秒 165 MB）
$backgroundWaitSec = 110
$minimizeCommand = 6
# 視窗被別的視窗蓋住時 WebView2 會當成看不到、不重畫：量「持續輸出」要畫面一直在畫，所以關掉這個判斷
$alwaysVisibleArgs = '--disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling'
$isolatedHome = Join-Path $env:TEMP 'pixel-agents-perf-home'

if (-not (Test-Path $exe)) { throw '找不到開發版：先 cargo build' }
if (Get-Process pixel-agents-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw '開發版正在跑，先關掉再量（量的時候要從乾淨狀態開）' }

Add-Type -Namespace PerfSnapshot -Name Native -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);'

function Start-DevBuild([string]$browserArgs) {
  # 除錯埠要由工坊自己帶（src/dev_cdp.rs）：新版 WebView2 不認環境變數帶的 --remote-debugging-port
  $env:PIXEL_AGENTS_CDP_PORT = "$cdpPort"
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $browserArgs
  $process = Start-Process $exe -PassThru
  $deadline = (Get-Date).AddSeconds($readyTimeoutSec)
  do {
    Start-Sleep -Seconds 2
    $pages = try { Invoke-RestMethod "http://127.0.0.1:$cdpPort/json" -TimeoutSec 2 } catch { @() }
  } until (($pages | Where-Object url -like '*127.0.0.1:3199*') -or (Get-Date) -gt $deadline)
  if (-not ($pages | Where-Object url -like '*127.0.0.1:3199*')) {
    Stop-DevBuild $process
    throw '開發版的畫面沒有出來'
  }
  Start-Sleep -Seconds $settleSec
  $process
}
function Stop-DevBuild($process) {
  # /T：連它開的終端機、WebView2 一起關，下一次開才不會撞埠
  taskkill /PID $process.Id /T /F 2>$null | Out-Null
  Start-Sleep -Seconds 3
}
# 寫明 .exe：只寫 pwsh 可能先找到別的軟體放在 PATH 上的 pwsh.ps1（Warp 有一支）
function Measure-DevBuild { pwsh.exe -NoProfile -File (Join-Path $PSScriptRoot 'measure-perf.ps1') -Seconds $Seconds -Json | ConvertFrom-Json }

function Get-Median([double[]]$values) { ($values | Sort-Object)[[math]::Floor($values.Count / 2)] }
# 幾次量測合成一次：每個數字各取中位數
function Merge-Samples($data) {
  $merge = { param($part) [pscustomobject]@{
      count  = Get-Median @($data | ForEach-Object { $_.$part.count })
      cores  = Get-Median @($data | ForEach-Object { $_.$part.cores })
      memory = Get-Median @($data | ForEach-Object { $_.$part.memory })
    } }
  [pscustomobject]@{ app = & $merge 'app'; total = & $merge 'total' }
}

$rows = @()
$skipped = @()

$mainSamples = @()
1..($samples - 1) | ForEach-Object {
  $process = Start-DevBuild ''
  try { $mainSamples += Measure-DevBuild } finally { Stop-DevBuild $process }
}
$process = Start-DevBuild ''
try {
  $mainSamples += Measure-DevBuild
  $rows += [pscustomobject]@{ state = '主視窗'; data = Merge-Samples $mainSamples }
  $window = (Get-Process -Id $process.Id).MainWindowHandle
  if ($window -eq [IntPtr]::Zero) { $skipped += '背景：找不到開發版的視窗' }
  else {
    [PerfSnapshot.Native]::ShowWindow($window, $minimizeCommand) | Out-Null
    Start-Sleep -Seconds $backgroundWaitSec
    $rows += [pscustomobject]@{ state = '背景'; data = Merge-Samples @(1..$samples | ForEach-Object { Measure-DevBuild }) }
  }
} finally {
  Stop-DevBuild $process
}

# 隔離的家目錄：開發版的設定、WebView2 資料、Claude 的 hook 設定都寫在這裡面，不碰使用者的
$isolated = [ordered]@{
  USERPROFILE  = $isolatedHome
  HOME         = $isolatedHome
  LOCALAPPDATA = Join-Path $isolatedHome 'AppData\Local'
  APPDATA      = Join-Path $isolatedHome 'AppData\Roaming'
}
$streamFolder = Join-Path $isolatedHome 'perf'
@($isolated.LOCALAPPDATA, $isolated.APPDATA, $streamFolder) | ForEach-Object { New-Item -ItemType Directory -Force $_ | Out-Null }
$original = @{}
$isolated.Keys | ForEach-Object { $original[$_] = [Environment]::GetEnvironmentVariable($_) }
try {
  $isolated.Keys | ForEach-Object { [Environment]::SetEnvironmentVariable($_, $isolated[$_]) }
  $streamSamples = @()
  $streamProblem = $null
  foreach ($sample in 1..$samples) {
    $process = Start-DevBuild $alwaysVisibleArgs
    try {
      $script = (Get-Content (Join-Path $PSScriptRoot 'perf-stream.js') -Raw -Encoding utf8).Replace('__DIR__', $streamFolder.Replace('\', '/'))
      $stream = try { node $cdpEval eval $script | ConvertFrom-Json } catch { [pscustomobject]@{ error = "$_" } }
      $streamProblem = if ($stream.error) { $stream.error }
      elseif (-not $stream.isStreaming) { '終端機沒有在輸出（要有 node）' }
      elseif ($stream.visibility -ne 'visible') { '頁面看不到，畫面沒有在重畫' }
      if ($streamProblem) { break }
      $streamSamples += Measure-DevBuild
    } finally {
      Stop-DevBuild $process
    }
  }
  if ($streamProblem) { $skipped += "終端機持續輸出：$streamProblem（量到 $($streamSamples.Count) 次）" }
  if ($streamSamples) { $rows += [pscustomobject]@{ state = '終端機持續輸出'; data = Merge-Samples $streamSamples } }
} finally {
  $original.Keys | ForEach-Object { [Environment]::SetEnvironmentVariable($_, $original[$_]) }
}

$commit = (git -C $root rev-parse --short HEAD).Trim()
$version = (Get-Content (Join-Path $root 'tauri.conf.json') -Raw | ConvertFrom-Json).version
$date = Get-Date -Format 'yyyy-MM-dd'

# 上一次同一個狀態的數字（表格最後一筆）
$header = @(
  '# 常駐成本紀錄',
  '',
  '每次發布前由 `scripts/perf-snapshot.ps1` 量開發版（debug build）10 秒。',
  '「主視窗」沒有開任何 agent；「背景」是把視窗縮到最小、降記憶體之後；「終端機持續輸出」是在隔離的家目錄開一個終端機每 30 毫秒印一列（2026-12-23 起）。',
  '「app」只算工坊與 WebView2；「全部」含它開的終端機與 agent 等子程序（server 由別的實例開著時不含）。',
  '「電腦」是電腦名稱雜湊的前 4 碼：不同電腦的記憶體差一百多 MB，只跟同一台比。',
  '',
  '| 日期 | 量的版本 | commit | 狀態 | app 程序數 | app CPU（核） | app 記憶體（MB） | 全部記憶體（MB） | 電腦 |',
  '| --- | --- | --- | --- | --- | --- | --- | --- | --- |'
)
$existing = if (Test-Path $history) { Get-Content $history -Encoding utf8 } else { $header }
# 這台電腦、這個狀態從某一天（含）起的紀錄，舊的在前
function Get-Recorded([string]$state, [string]$since) {
  $existing | Where-Object { $_ -match '^\| \d{4}-' } | ForEach-Object {
    $cells = $_.Trim('|').Split('|') | ForEach-Object { $_.Trim() }
    [pscustomobject]@{ date = $cells[0]; version = $cells[1]; state = $cells[3]; cores = [double]$cells[5]; memory = [double]$cells[6]; machine = $cells[8] }
  } | Where-Object { $_.machine -eq $machine -and $_.state -eq $state -and $_.date -ge $since }
}

$warnings = @($rows | ForEach-Object {
    $now = $_.data.app
    $baseline = Get-Recorded -state $_.state -since $baselineSince | Select-Object -First 1
    if ($baseline -and $now.memory -gt $baseline.memory * $warnRatio) { "$($_.state) 記憶體比基準 $($baseline.version) 多：$($baseline.memory) → $($now.memory) MB" }
    $previous = Get-Recorded -state $_.state | Select-Object -Last 1
    if (-not $previous) { return }
    if ($previous.memory -gt 0 -and $now.memory -gt $previous.memory * $warnRatio) { "$($_.state) 記憶體 $($previous.memory) → $($now.memory) MB" }
    if ($previous.cores -gt 0 -and $now.cores -gt $previous.cores * $warnRatio) { "$($_.state) CPU $($previous.cores) → $($now.cores) 核" }
  })

$uncompared = @($rows | Where-Object { -not (Get-Recorded -state $_.state) } | ForEach-Object state)

$lines = $rows | ForEach-Object { "| $date | $version | $commit | $($_.state) | $($_.data.app.count) | $($_.data.app.cores) | $($_.data.app.memory) | $($_.data.total.memory) | $machine |" }
# UTF-8 無 BOM、LF 換行（專案慣例）
$utf8 = [System.Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText($history, ((@($existing) + $lines) -join "`n") + "`n", $utf8)

$result = [ordered]@{
  rows     = @($rows | ForEach-Object { [ordered]@{ state = $_.state; app = $_.data.app; total = $_.data.total } })
  warnings = $warnings
  skipped  = $skipped
  uncompared = $uncompared
  history  = $history
}
"RESULT $($result | ConvertTo-Json -Compress -Depth 5)"
