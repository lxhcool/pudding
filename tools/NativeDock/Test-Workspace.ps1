[CmdletBinding()]
param([string]$Binary,[switch]$Capture)
$ErrorActionPreference='Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
if (!$Binary) { $Binary=Join-Path $repo 'obj\NativeDock\target\release\pudding-native-dock.exe' }
$Binary=(Resolve-Path -LiteralPath $Binary).Path
$root=Join-Path $repo ('obj\NativeDock\workspace-test-'+[guid]::NewGuid().ToString('N').Substring(0,8))
[void][IO.Directory]::CreateDirectory($root)
$utf=[Text.UTF8Encoding]::new($false)
$env:PUDDING_ROOT=$root
$env:PUDDING_OUTPUTS='[["mock","Output 1"]]'
$script=[scriptblock]::Create([IO.File]::ReadAllText((Join-Path $PSScriptRoot 'src\workspace\dialog.ps1')))
foreach ($tool in 'output','shelf','clipboard'){
    $env:PUDDING_TOOL=$tool
    & $script -Check
}
if ($Capture) {Add-Type -AssemblyName System.Drawing}
$slots=foreach($m in 'Search','Load','Text','Clipboard','Shelf','Scene'){
    @{kind=$m;enabled=$true}
}
foreach ($page in 'flyout','dock','modules','tools','widgets','bar','calendar','search','mini') {
    $report = Join-Path $root "$page.json"
    $button = $page -ne "calendar"
    if ($page -eq "mini") {foreach($slot in $slots){$slot.enabled=$slot.kind -in "Clipboard","Shelf"}}
    if ($page -notin 'dock','flyout') {
        $prefs=@{Theme=$(if($page -eq 'tools'){2}else{1});HideWindowsTaskbar=$false;Workspace=@{slots=@($slots);text=1;button=$button}}
        [IO.File]::WriteAllText((Join-Path $root 'preferences.json'),($prefs | ConvertTo-Json -Depth 8),$utf)
    }
    $arguments='--appearance-preview --data-dir "{0}" --window {1} --seconds 2 --report "{2}"' -f $root,$page,$report
    if ($page -in "flyout","mini") { $arguments=$arguments.Replace("--window $page","--popup tools") }
    if ($page -in "calendar","search") { $arguments=$arguments.Replace("--window $page","--popup $page") }
    if ($page -eq "bar") {$arguments=$arguments.Replace("--window bar","")}
    $raw=Join-Path $root "$page.bmp"
    if ($Capture) { $arguments+=' --capture "'+$raw+'"' }
    $startInfo = [Diagnostics.ProcessStartInfo]::new($Binary,$arguments)
    $startInfo.UseShellExecute=$false
    $startInfo.CreateNoWindow=$true
    $startInfo.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden
    $preview=[Diagnostics.Process]::Start($startInfo)
    if (!$preview.WaitForExit(20000) -or $preview.ExitCode -ne 0) {throw "Preview $page failed. See $root"}
    if ($Capture) {
        $bitmap=[Drawing.Bitmap]::FromFile($raw)
        try { $bitmap.Save((Join-Path $root "$page.png"),[Drawing.Imaging.ImageFormat]::Png) } finally { $bitmap.Dispose() }
    }
    $state=[IO.File]::ReadAllText($report) | ConvertFrom-Json
    if ((!$state.window -and $page -notin "flyout","calendar","mini","bar","search") -or $state.taskbar_error -or $state.settings_error) {throw "Preview errors in $report"}
    if ($page -in "flyout","mini" -and !$state.tools_open) {throw "Missing tools flyout in $report"}
    if ($page -eq "calendar" -and !$state.calendar_tools_hit) {throw "Missing calendar shortcut in $report"}
    if ($page -eq "search" -and (!$state.start_panel.search_only -or !$state.start_panel.input_focused)) {throw "Search input not ready in $report"}
    $search=$page -ne "mini"
    if ($state.search_button_hit -ne $search -or $state.search_button_width -ne (32 * [int]$search)) { throw "Search button mismatch in $report" }
    if ($state.modules.Count -ne @($slots | Where-Object { $_.enabled -and $_.kind -ne "Search" }).Count -or $state.tools_button_hit -ne $button -or $state.tools_button_width -ne (34 * [int]$button)) { throw "Unexpected Dock width in $report" }
    if ($page -in 'modules','tools' -and $state.window.section -ne $page) {throw "Wrong settings page in $report"}
    Write-Output "$page OK"
}
Write-Output $root
