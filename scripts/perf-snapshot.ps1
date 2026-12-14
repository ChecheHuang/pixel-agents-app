# 發布前量一次常駐成本，記進 scripts/perf-history.md，跟上一次比（release skill 會跑）。
# 用法：pwsh -NoProfile -File scripts/perf-snapshot.ps1   （先 cargo build；開發版不能正在跑）
# 做法：開開發版（帶除錯埠）→ 等畫面好、穩定 → 量「只有主視窗」→ 打開工作區首頁再量 → 關掉開發版。
# 比的是「只算小黑工作室＋WebView2」的數字（見 measure-perf.ps1 -Json），CPU 或記憶體比上一次多超過 15% 就在結果裡提醒。
# 最後一行印 RESULT {json}：rows（這次各狀態的數字）、warnings（變重的項目）、history（紀錄檔路徑）
param([int]$Seconds = 10)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\pixel-agents-app.exe'
$history = Join-Path $PSScriptRoot 'perf-history.md'
$cdp = Join-Path $root '.claude\skills\verify-dev-build\scripts\cdp.js'
$cdpPort = 9333
$readyTimeoutSec = 90
$settleSec = 20
$workspaceSettleSec = 10
$warnRatio = 1.15

if (-not (Test-Path $exe)) { throw '找不到開發版：先 cargo build' }
if (Get-Process pixel-agents-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw '開發版正在跑，先關掉再量（量的時候要從乾淨狀態開）' }

$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$cdpPort"
$process = Start-Process $exe -PassThru
try {
  $deadline = (Get-Date).AddSeconds($readyTimeoutSec)
  do {
    Start-Sleep -Seconds 2
    $pages = try { Invoke-RestMethod "http://127.0.0.1:$cdpPort/json" -TimeoutSec 2 } catch { @() }
  } until (($pages | Where-Object url -like '*127.0.0.1:3100*') -or (Get-Date) -gt $deadline)
  if (-not ($pages | Where-Object url -like '*127.0.0.1:3100*')) { throw '開發版的畫面沒有出來' }
  Start-Sleep -Seconds $settleSec

  $measure = { pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-perf.ps1') -Seconds $Seconds -Json | ConvertFrom-Json }
  $mainOnly = & $measure
  node $cdp eval "document.getElementById('pa-workspace-home-button')?.click() ?? 'no-button'" | Out-Null
  Start-Sleep -Seconds $workspaceSettleSec
  $withWorkspace = & $measure
} finally {
  Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
}

$commit = (git -C $root rev-parse --short HEAD).Trim()
$version = (Get-Content (Join-Path $root 'tauri.conf.json') -Raw | ConvertFrom-Json).version
$date = Get-Date -Format 'yyyy-MM-dd'
$rows = @(
  [pscustomobject]@{ state = '主視窗'; data = $mainOnly },
  [pscustomobject]@{ state = '主視窗＋工作區首頁'; data = $withWorkspace }
)

# 上一次同一個狀態的數字（表格最後一筆）
$header = @(
  '# 常駐成本紀錄',
  '',
  '每次發布前由 `scripts/perf-snapshot.ps1` 量開發版（debug build）10 秒，沒有開任何 agent。',
  '「app」只算小黑工作室與 WebView2；「全部」含它開的 node server 等子程序（server 已經由別的實例開著時不含）。',
  '',
  '| 日期 | 量的版本 | commit | 狀態 | app 程序數 | app CPU（核） | app 記憶體（MB） | 全部記憶體（MB） |',
  '| --- | --- | --- | --- | --- | --- | --- | --- |'
)
$existing = if (Test-Path $history) { Get-Content $history -Encoding utf8 } else { $header }
function Get-Previous([string]$state) {
  $line = $existing | Where-Object { $_ -match "^\| [0-9-]+ \|.*\| $([regex]::Escape($state)) \|" } | Select-Object -Last 1
  if (-not $line) { return $null }
  $cells = $line.Trim('|').Split('|') | ForEach-Object { $_.Trim() }
  [pscustomobject]@{ cores = [double]$cells[5]; memory = [double]$cells[6] }
}

$warnings = @($rows | ForEach-Object {
    $previous = Get-Previous $_.state
    if (-not $previous) { return }
    $now = $_.data.app
    if ($previous.memory -gt 0 -and $now.memory -gt $previous.memory * $warnRatio) { "$($_.state) 記憶體 $($previous.memory) → $($now.memory) MB" }
    if ($previous.cores -gt 0 -and $now.cores -gt $previous.cores * $warnRatio) { "$($_.state) CPU $($previous.cores) → $($now.cores) 核" }
  })

$lines = $rows | ForEach-Object { "| $date | $version | $commit | $($_.state) | $($_.data.app.count) | $($_.data.app.cores) | $($_.data.app.memory) | $($_.data.total.memory) |" }
# UTF-8 無 BOM、LF 換行（專案慣例）
$utf8 = [System.Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText($history, ((@($existing) + $lines) -join "`n") + "`n", $utf8)

$result = [ordered]@{
  rows     = @($rows | ForEach-Object { [ordered]@{ state = $_.state; app = $_.data.app; total = $_.data.total } })
  warnings = $warnings
  history  = $history
}
"RESULT $($result | ConvertTo-Json -Compress -Depth 5)"
