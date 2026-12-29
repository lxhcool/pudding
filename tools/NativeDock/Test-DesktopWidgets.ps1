[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Binary)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Binary).Path
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$root = Join-Path $repo ('obj\NativeDock\desktop-widgets-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$preferences = Join-Path $root 'preferences.json'

function Test-WidgetPreview([string] $Case, [int] $Count) {
    $report = Join-Path $root "$Case.json"
    $arguments = '--appearance-preview --data-dir "{0}" --seconds 2 --report "{1}"' -f $root, $report
    $start = [Diagnostics.ProcessStartInfo]::new($exe, $arguments)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $process = [Diagnostics.Process]::Start($start)
    if (!$process.WaitForExit(20000) -or $process.ExitCode -ne 0) {
        throw "Preview failed. See $report"
    }
    $state = [IO.File]::ReadAllText($report) | ConvertFrom-Json
    $widgets = $state.desktop_widgets
    if (!$widgets -or $state.settings_error -or $widgets.enabled -ne $Count -or
        $widgets.visible -ne $Count -or $widgets.above_desktop -ne $Count) {
        throw "Unexpected desktop widgets in $Case. See $report"
    }
    [pscustomobject]@{ Case = $Case; Visible = $widgets.visible; AboveDesktop = $widgets.above_desktop }
}

Test-WidgetPreview 'clean' 0
$cards = foreach ($index in 0..21) { @{ Enabled = $index -in 10,11 } }
$config = @{
    HideWindowsTaskbar = $false
    DesktopClock = @{ Enabled = $true }
    Workspace = @{
        cards = @($cards)
        arrangement = @{
            custom = $true
            corners = [object[]]::new(23)
            places = [object[]]::new(23)
            density = 1
        }
    }
}
[IO.File]::WriteAllText($preferences, ($config | ConvertTo-Json -Depth 8))
Test-WidgetPreview 'clock-todo-note' 3
Test-WidgetPreview 'restart' 3
$config.DesktopClock.Enabled = $false
$config.Workspace.cards[10].Enabled = $false
[IO.File]::WriteAllText($preferences, ($config | ConvertTo-Json -Depth 8))
Test-WidgetPreview 'note-only' 1
