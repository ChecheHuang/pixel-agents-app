param([int]$Width = 1600, [int]$Height = 1000, [int]$X = 60, [int]$Y = 20, [byte]$Alpha = 1)
# 把示範工坊的視窗還原成固定大小，印出 hwnd 與內容區在視窗裡的位置（給 gfxcapture 裁掉標題列）
Add-Type -Namespace Demo -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int c);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out RECT r);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out RECT r);
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref POINT p);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr w);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr w, int i);
[DllImport("user32.dll")] public static extern int SetWindowLongW(IntPtr w, int i, int v);
[DllImport("user32.dll")] public static extern bool SetLayeredWindowAttributes(IntPtr w, uint key, byte alpha, uint flags);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr w, int a, out RECT r, int s);
public struct RECT { public int L, T, R, B; } public struct POINT { public int X, Y; }
'@
[void][Demo.Win]::SetProcessDPIAware()
$p = Get-Process pixel-agents-app | Where-Object { $_.MainWindowHandle -ne 0 -and $_.Path -like "*\target\debug\*" } | Select-Object -First 1
$h = $p.MainWindowHandle
[void][Demo.Win]::ShowWindow($h, 4)   # 還原，不搶焦點
# 最上層＋全透明＋滑鼠穿透：使用者看不到、點不到，但不會被別的視窗蓋住（蓋住的話 WebView2 會停止繪製）
[void][Demo.Win]::SetWindowLongW($h, -20, ([Demo.Win]::GetWindowLongW($h, -20) -bor 0x80000 -bor 0x20 -bor 0x8000000))
[void][Demo.Win]::SetLayeredWindowAttributes($h, 0, $Alpha, 2)
$SWP = 0x0010
[void][Demo.Win]::SetWindowPos($h, [IntPtr](-1), $X, $Y, $Width, $Height, $SWP)
Start-Sleep -Milliseconds 600
$c = New-Object Demo.Win+RECT; [void][Demo.Win]::GetClientRect($h, [ref]$c)
if ($c.R -ne 1600 -or $c.B -ne 1000) {
  # 有沒有外框會讓內容區差幾個像素：照差距補回來，內容區固定 1600x1000
  [void][Demo.Win]::SetWindowPos($h, [IntPtr](-1), $X, $Y, $Width + 1600 - $c.R, $Height + 1000 - $c.B, $SWP)
  Start-Sleep -Milliseconds 600
  [void][Demo.Win]::GetClientRect($h, [ref]$c)
}
$o = New-Object Demo.Win+POINT; [void][Demo.Win]::ClientToScreen($h, [ref]$o)
$f = New-Object Demo.Win+RECT; [void][Demo.Win]::DwmGetWindowAttribute($h, 9, [ref]$f, 16)
[ordered]@{ hwnd = [int64]$h; left = $o.X - $f.L; top = $o.Y - $f.T; right = $f.R - ($o.X + $c.R); bottom = $f.B - ($o.Y + $c.B); width = $c.R; height = $c.B; dpi = [Demo.Win]::GetDpiForWindow($h) } | ConvertTo-Json -Compress
