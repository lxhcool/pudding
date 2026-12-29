[CmdletBinding()]
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Binary).Path
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$root = Join-Path $repo ('obj\NativeDock\restore-test-' + [guid]::NewGuid().ToString('N').Substring(0,8))
[void][IO.Directory]::CreateDirectory($root)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RestoreProbe {
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left,Top,Right,Bottom;}
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd,out Rect rect);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent,IntPtr current,string cls,string title);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint process);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd,uint msg,IntPtr wParam,IntPtr lParam);
    public static IntPtr SearchEdit(int pid) {
        IntPtr host = IntPtr.Zero;
        while ((host=FindWindowEx(IntPtr.Zero,host,"Pudding.Start.InputHost",null))!=IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(host,out owner);
            if (owner==pid) return FindWindowEx(host,IntPtr.Zero,"Edit",null);
        }
        return IntPtr.Zero;
    }
    public static IntPtr Preview(int pid) {
        IntPtr hwnd = IntPtr.Zero;
        while((hwnd=FindWindowEx(IntPtr.Zero,hwnd,"PuddingNativeDockPrototype","Pudding Rust Dock Comparison"))!=IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(hwnd,out owner);
            if(owner==pid) return hwnd;
        }
        return IntPtr.Zero;
    }
}
'@
function Wait-RestoreCondition([scriptblock]$Condition, [int]$Timeout) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        [Windows.Forms.Application]::DoEvents()
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 15
    } while ($timer.ElapsedMilliseconds -lt $Timeout)
    return $false
}
$oldDpi = [RestoreProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
$form = [Windows.Forms.Form]::new()
try {
    $form.Text = 'Pudding restore test'
    $form.Width = 280
    $form.Height = 110
    $form.ShowInTaskbar = $true
    $form.WindowState = 'Minimized'
    $form.Show()
    if (!(Wait-RestoreCondition {[RestoreProbe]::IsIconic($form.Handle)} 1000)) { throw 'Test window did not minimize' }
    # Only match our existing test window. A failed restore must not launch a second copy.
    $hostApp = Get-Process -Id $PID
    $others = Get-Process -Name $hostApp.ProcessName | Where-Object { $_.Id -ne $PID -and $_.MainWindowHandle -ne 0 -and $_.Path -eq $hostApp.Path }
    if ($others) { throw "More than one visible window shares the test executable." }
    $pin = @{Id='restore-test';Name=$form.Text;ImagePath=$hostApp.Path;LaunchItem=(Join-Path $root 'no-launch.exe')}
    $utf = [Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllText((Join-Path $root 'pins.json'),(ConvertTo-Json -InputObject @($pin)),$utf)
    # The fixture clicks the optional Search button and counts its width before the first pin.
    $slots = foreach ($kind in 'Search','Load','Text','Clipboard','Shelf','Scene') {
        @{kind=$kind; enabled=$true}
    }
    $prefs = @{HideWindowsTaskbar=$false; ShowWallpaperEngine=$false; Workspace=@{slots=@($slots)}}
    [IO.File]::WriteAllText((Join-Path $root 'preferences.json'),($prefs | ConvertTo-Json -Depth 6),$utf)
    $report = Join-Path $root 'restore.json'
    $argsLine = '--appearance-preview --seconds 6 --data-dir "{0}" --report "{1}"' -f $root,$report
    $startInfo = [Diagnostics.ProcessStartInfo]::new($exe,$argsLine)
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $preview = [Diagnostics.Process]::Start($startInfo)
    if (!(Wait-RestoreCondition { [RestoreProbe]::Preview($preview.Id) -ne [IntPtr]::Zero } 4000)) { throw 'No preview surface' }
    $hwnd = [RestoreProbe]::Preview($preview.Id)
    [void](Wait-RestoreCondition {$false} 700)
    $rect = [RestoreProbe+Rect]::new()
    if (![RestoreProbe]::GetWindowRect($hwnd,[ref]$rect)) { throw 'No surface bounds' }
    # The first pin follows Start, the search button and Settings. Send the click to this fixture only.
    $scale = ($rect.Bottom - $rect.Top) / 132.0
    $point = ([int](99*$scale) -shl 16) -bor [int](158*$scale)
    if (![RestoreProbe]::IsIconic($form.Handle)) { throw 'Window was restored before the click' }
    if (![RestoreProbe]::PostMessage($hwnd,0x201,[IntPtr]1,[IntPtr]$point) -or
        ![RestoreProbe]::PostMessage($hwnd,0x202,[IntPtr]::Zero,[IntPtr]$point)) { throw 'Click delivery failed' }
    $restored = Wait-RestoreCondition { ![RestoreProbe]::IsIconic($form.Handle) } 1800
    $activated = Wait-RestoreCondition { [RestoreProbe]::GetForegroundWindow() -eq $form.Handle } 600
    # Click the separate search control and type into this preview's own edit box only.
    $searchPoint = ([int](99*$scale) -shl 16) -bor [int](73*$scale)
    if (![RestoreProbe]::PostMessage($hwnd,0x201,[IntPtr]1,[IntPtr]$searchPoint) -or
        ![RestoreProbe]::PostMessage($hwnd,0x202,[IntPtr]::Zero,[IntPtr]$searchPoint)) {
        throw 'Search click delivery failed'
    }
    if (!(Wait-RestoreCondition { [RestoreProbe]::SearchEdit($preview.Id) -ne [IntPtr]::Zero } 1600)) {
        throw 'Search button did not open a search field'
    }
    $edit = [RestoreProbe]::SearchEdit($preview.Id)
    foreach ($key in 'calc'.ToCharArray()) {
        if (![RestoreProbe]::PostMessage($edit,0x102,[IntPtr][int]$key,[IntPtr]1)) {throw 'Search input failed'}
    }
    if (!(Wait-RestoreCondition { $preview.HasExited } 10000)) {throw "Preview did not exit"}
    $result = [IO.File]::ReadAllText($report) | ConvertFrom-Json
    if ($result.tiles[1] -ne $form.Text) { throw 'Unexpected test pin layout' }
    $panel = $result.start_panel
    $calculator = [string]([char]0x8ba1) + [char]0x7b97 + [char]0x5668
    if (!$panel.search_only -or !$panel.input_focused -or $panel.results.name -notcontains $calculator) {
        throw "Search for calc did not return Calculator. See $report"
    }
    Write-Output 'Dock search click, focus, and calc result OK'
    Write-Output "Restored=$restored Foreground=$activated PreviewExit=$($preview.ExitCode)"
    if (!$restored -or !$activated -or $preview.ExitCode -ne 0) {throw 'Window activation failed'}
} finally {
    $form.Dispose()
    [void][RestoreProbe]::SetThreadDpiAwarenessContext($oldDpi)
}
