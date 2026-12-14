# quick-swap.ps1 啟動的背景程序：先開新版、再讓舊版關視窗，session 不中斷。
# 做法依 instances.rs 的多開機制：新開的小程式會連上 3100 已有的 pixel-agents server（agent 與終端機在 server 裡），
# 舊版若是 server 的擁有者，關視窗後會留在背景等其他小程式都關了才結束，server 不會跟著掛。
# 不要手動執行；結果寫在 $env:TEMP\pixel-agents-swap.log，換版失敗時看這裡。
param(
  [Parameter(Mandatory)][string]$Built,
  [Parameter(Mandatory)][string]$Target,
  [Parameter(Mandatory)][string]$InstancesDir,
  # 現在正在跑、要換掉的那個檔（發版時檔名帶版本號，跟 Target 不同）；沒給就是 Target 本身
  [string]$Retire
)
$ErrorActionPreference = 'Stop'
$log = Join-Path $env:TEMP 'pixel-agents-swap.log'
function Write-Log([string]$message) { Add-Content -Path $log -Value "$(Get-Date -Format s) $message" }

# 還活著的小程式登記（多開時別的小程式、開發版也在裡面，所以要拿開新版前的名單當基準，只算「新出現」的）
function Get-AliveInstanceIds {
  @(Get-ChildItem $InstancesDir -ErrorAction SilentlyContinue |
      ForEach-Object { [int]$_.Name } |
      Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
}

try {
  # 等呼叫它的腳本先把結果回報出去
  Start-Sleep -Seconds 2

  if (-not $Retire) { $Retire = $Target }
  $old = @(Get-Process | Where-Object { $_.Path -eq $Retire })
  $oldIds = @($old | ForEach-Object Id)

  # 上一輪換下來的舊檔，程序已經結束的就清掉
  # （發版時舊檔名的版本號跟新檔不同，所以只比「_」前面的名字）
  $stalePattern = "$((Split-Path $Target -Leaf).Split('_')[0])*.old-*.exe"
  Get-ChildItem (Split-Path $Target -Parent) -Filter $stalePattern -ErrorAction SilentlyContinue |
    ForEach-Object { Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue }

  # 執行中的 exe 不能覆蓋，但可以改名；改名後原本的路徑就空出來放新版（quick-swap 桌面的檔名與工作列釘選不變）
  foreach ($path in @($Retire, $Target) | Select-Object -Unique) {
    if (Test-Path $path) {
      $retired = "$([IO.Path]::ChangeExtension($path, $null).TrimEnd('.')).old-$(Get-Date -Format yyyyMMddHHmmss).exe"
      Move-Item $path $retired -Force
    }
  }
  Copy-Item $Built -Destination $Target -Force
  Write-Log "已換成新版：$Target（舊版 $($old.Count) 個程序）"

  if ($old.Count -eq 0) { return }

  $before = Get-AliveInstanceIds
  Start-Process explorer.exe -ArgumentList "`"$Target`""
  $isNewUp = { @(Get-AliveInstanceIds | Where-Object { $before -notcontains $_ }).Count -gt 0 }
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (& $isNewUp) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
  if (-not (& $isNewUp)) {
    # 新版沒起來就不要動舊版，使用者的 session 還在舊版裡
    Write-Log '新版 45 秒內沒有出現，舊版保持開著'
    return
  }

  # 讓舊版走自己的關視窗流程（不是 Kill）：它若擁有 server 會留在背景，不會把 session 帶走
  $old | ForEach-Object { [void]$_.CloseMainWindow() }
  Write-Log '新版已開，舊版已請它關視窗'
} catch {
  Write-Log "失敗：$_"
  throw
}
