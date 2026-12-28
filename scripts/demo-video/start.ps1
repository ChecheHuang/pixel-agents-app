param([switch]$Check)
# 開示範用的工坊：隔離的家目錄、自己的埠。登入只用目前有效的 access token（放環境變數，不寫檔、不含 refresh token）
$token = (Get-Content "$env:USERPROFILE\.claude\.credentials.json" -Raw | ConvertFrom-Json).claudeAiOauth.accessToken
foreach ($name in 'CLAUDECODE', 'CLAUDE_CODE_ENTRYPOINT', 'CLAUDE_CODE_SSE_PORT', 'CLAUDE_CODE_SESSION_ID') { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
$h = 'C:\demo\home'
foreach ($d in 'AppData\Local', 'AppData\Roaming') { New-Item -ItemType Directory -Force "$h\$d" | Out-Null }
$env:USERPROFILE = $h; $env:HOME = $h; $env:LOCALAPPDATA = "$h\AppData\Local"; $env:APPDATA = "$h\AppData\Roaming"
$env:CLAUDE_CODE_OAUTH_TOKEN = $token
$env:DISABLE_AUTOUPDATER = '1'
if ($Check) { Set-Location C:\demo\blog; claude -p 'Reply with exactly: ok' --model haiku; return }
$env:PIXEL_AGENTS_APP_PORT = '3199'
$env:PIXEL_AGENTS_CDP_PORT = '9333'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-device-scale-factor=1 --disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding'
$p = Start-Process (Resolve-Path "$PSScriptRoot\..\..\target\debug\pixel-agents-app.exe") -PassThru
"PID $($p.Id)"
