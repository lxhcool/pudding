[CmdletBinding(SupportsShouldProcess)]
param()
$ErrorActionPreference = 'Stop'
$root = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Pudding'
$settings = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pudding'
$dir = Get-ItemPropertyValue -LiteralPath $settings -Name InstallLocation -ErrorAction SilentlyContinue
if (!$dir) { Write-Output 'No registered Pudding installation.'; return }
$dir = [IO.Path]::GetFullPath($dir)
if ((Split-Path -Parent $dir) -ne $root -or (Split-Path -Leaf $dir) -notmatch '^app-rust-\d+\.\d+\.\d+$') { throw 'Unexpected install directory.' }
foreach ($item in @($root,$dir)) {
    if ((Test-Path -LiteralPath $item) -and ((Get-Item -LiteralPath $item -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Cannot uninstall through a redirected folder.'
    }
}
$exe = Join-Path $dir 'Pudding.exe'
if (!$PSCmdlet.ShouldProcess($dir,'Uninstall Pudding and retain personal data')) {return}
$lock = [IO.File]::Open((Join-Path $root 'install.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
try {
    $running = @(Get-Process -Name Pudding -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -and $_.SessionId -eq [Diagnostics.Process]::GetCurrentProcess().SessionId })
    if ($running) {
        $request = Start-Process -FilePath $exe -ArgumentList '--quit' -PassThru -WindowStyle Hidden
        if (!$request.WaitForExit(10000)) {throw 'Pudding did not respond.'}
        foreach ($p in $running) { if (!$p.WaitForExit(12000)) {throw 'Please close Pudding and try again.'} }
    }
    $shortcut = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Pudding.lnk'
    if ((Test-Path -LiteralPath $shortcut) -and (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath -eq $exe) {
        Remove-Item -LiteralPath $shortcut
    }
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    if ((Get-ItemPropertyValue -LiteralPath $run -Name PuddingDock -ErrorAction SilentlyContinue) -eq ('"'+$exe+'" --background')) {
        Remove-ItemProperty -LiteralPath $run -Name PuddingDock
    }
    foreach ($file in @($exe,(Join-Path $dir 'dock-style.json'))) {
        if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
    }
    if ([IO.Directory]::Exists($dir) -and ![IO.Directory]::GetFileSystemEntries($dir).Length) { [IO.Directory]::Delete($dir) }
    Remove-Item -LiteralPath $settings
    $self = Join-Path $root 'Uninstall-Pudding.ps1'
    if ($PSCommandPath -eq $self) {Remove-Item -LiteralPath $self}
} finally { $lock.Dispose() }
