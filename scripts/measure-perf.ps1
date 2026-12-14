# 量開發版（target\debug 的 pixel-agents-app，含它所有的 WebView2 子程序）在一段時間內的 CPU 與記憶體。
# 用法：pwsh -NoProfile -File scripts/measure-perf.ps1 [-Seconds 10] [-Json]
# 改了常駐的東西（輪詢、視窗、動畫）前後各量一次，把兩次的數字寫進回報。見 CLAUDE.md「量測」。
# -Json：輸出一行 JSON 給 perf-snapshot.ps1 讀；另外算「只有小黑工作室＋WebView2」的數字：
#   開發版開著時如果 3100 的 server 是它開的，node 與 agent 的程序也會算進整棵樹，只看 app 本身比較能跨次比較
param([int]$Seconds = 10, [switch]$Json)

$exe = (Resolve-Path (Join-Path $PSScriptRoot '..\target\debug\pixel-agents-app.exe')).Path
$root = Get-Process pixel-agents-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Select-Object -First 1
if (-not $root) { throw '開發版沒有在跑：先 cargo build 再開 target\debug\pixel-agents-app.exe' }

$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
function Get-Tree([int]$id) { $id; $all | Where-Object { $_.ParentProcessId -eq $id } | ForEach-Object { Get-Tree $_.ProcessId } }
$ids = @(Get-Tree $root.Id)
$appNames = @('pixel-agents-app', 'msedgewebview2')

$cpuOf = { param($id) (Get-Process -Id $id -ErrorAction SilentlyContinue)?.TotalProcessorTime.TotalMilliseconds }
$before = @{}
$ids | ForEach-Object { $ms = & $cpuOf $_; if ($null -ne $ms) { $before[$_] = $ms } }
Start-Sleep -Seconds $Seconds

$alive = $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } | Where-Object { $before.ContainsKey($_.Id) }
function Get-Usage($processes) {
  $cpuMs = ($processes | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds - $before[$_.Id] } | Measure-Object -Sum).Sum
  [pscustomobject]@{
    count  = @($processes).Count
    cores  = [math]::Round($cpuMs / ($Seconds * 1000), 2)
    memory = [math]::Round(($processes | Measure-Object -Property WorkingSet64 -Sum).Sum / 1MB)
  }
}
$total = Get-Usage $alive
$appOnly = Get-Usage ($alive | Where-Object { $appNames -contains $_.ProcessName })
$cores = [Environment]::ProcessorCount

if ($Json) {
  [ordered]@{ seconds = $Seconds; cpuCount = $cores; total = $total; app = $appOnly } | ConvertTo-Json -Compress
  return
}
'程序數 {0}｜CPU 平均 {1:N1}%（佔全部 {2} 核，約 {3:N2} 核）｜記憶體 {4:N0} MB' -f $ids.Count, ($total.cores / $cores * 100), $cores, $total.cores, $total.memory
'（只算小黑工作室＋WebView2：{0} 個程序｜約 {1:N2} 核｜{2:N0} MB）' -f $appOnly.count, $appOnly.cores, $appOnly.memory
