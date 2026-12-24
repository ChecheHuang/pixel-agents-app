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
[DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
delegate bool EnumProc(IntPtr w, IntPtr l);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr w, System.Text.StringBuilder s, int n);
// 主視窗：用視窗類別與標題認（藏出工作列後 MainWindowHandle 會指到別的小視窗；縮到最小時大小是 0，不能用大小認）
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr w, System.Text.StringBuilder s, int n);
public static IntPtr MainWindowOf(uint pid) {
  IntPtr found = IntPtr.Zero;
  EnumWindows((w, l) => {
    uint owner; GetWindowThreadProcessId(w, out owner);
    if (owner != pid) return true;
    var title = new System.Text.StringBuilder(200); GetWindowTextW(w, title, 200);
    var kind = new System.Text.StringBuilder(200); GetClassNameW(w, kind, 200);
    if (kind.ToString() == "Tauri Window" && title.ToString().Contains("（開發版）")) found = w;
    return found == IntPtr.Zero;
  }, IntPtr.Zero);
  return found;
}
public struct RECT { public int L, T, R, B; } public struct POINT { public int X, Y; }
'@
[void][Demo.Win]::SetProcessDPIAware()
# 只認這份專案自己的開發版：別的複本（git worktree）也可能同時開著
$exe = (Resolve-Path (Join-Path $PSScriptRoot '../../target/debug/pixel-agents-app.exe')).Path
$p = Get-Process pixel-agents-app -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
if (-not $p) { throw '示範工坊沒有開' }
$h = [Demo.Win]::MainWindowOf([uint32]$p.Id)
if ($h -eq [IntPtr]::Zero) { throw '找不到示範工坊的視窗' }
# 不出現在工作列與 Alt+Tab（TOOLWINDOW）：免得使用者順手關掉。樣式要在隱藏時改才會生效
if (([Demo.Win]::GetWindowLongW($h, -20) -band 0x80) -eq 0) {
[void][Demo.Win]::ShowWindow($h, 0)
[void][Demo.Win]::SetWindowLongW($h, -20, (([Demo.Win]::GetWindowLongW($h, -20) -band (-bnot 0x40000)) -bor 0x80))
}
[void][Demo.Win]::ShowWindow($h, 9)   # 還原，不搶焦點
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
