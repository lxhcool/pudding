[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $PublishedDirectory,
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string] $Version
)

$ErrorActionPreference = 'Stop'
$published = (Resolve-Path -LiteralPath $PublishedDirectory).Path
$source = Join-Path $published 'Pudding.exe'
$local = [Environment]::GetFolderPath('LocalApplicationData')
$desktop = [Environment]::GetFolderPath('DesktopDirectory')
$shortcut = Join-Path $desktop 'Pudding.lnk'
$product = Join-Path $local 'Pudding'
$installed = Join-Path $product "app-rust-$Version"
$target = Join-Path $installed 'Pudding.exe'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'PuddingDock'

if ([Diagnostics.FileVersionInfo]::GetVersionInfo($source).ProductVersion -ne $Version) {
    throw 'The publish output does not match the requested version.'
}

if (-not ('PuddingDeploymentWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PuddingDeploymentWindow {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    public static uint VisibleOwner(string cls, string title) {
        IntPtr window = FindWindowW(cls, title);
        if (window == IntPtr.Zero || !IsWindowVisible(window)) return 0;
        uint process;
        GetWindowThreadProcessId(window, out process);
        return process;
    }
}
'@
}

$shell = New-Object -ComObject WScript.Shell
$priorTarget = if (Test-Path -LiteralPath $shortcut) { $shell.CreateShortcut($shortcut).TargetPath }
$startup = Get-ItemPropertyValue -LiteralPath $runKey -Name $runName -ErrorAction SilentlyContinue
$startupEnabled = $startup -is [string] -and $startup.Length -gt 0
$backup = Join-Path $product ('rollback-' + $Version + '-' + [guid]::NewGuid().ToString('N').Substring(0,8))
[void](New-Item -ItemType Directory -Path $installed -Force)
[void](New-Item -ItemType Directory -Path $backup -Force)
$backupLink = Join-Path $backup 'Pudding.lnk'
if (Test-Path -LiteralPath $shortcut) {
    Copy-Item -LiteralPath $shortcut -Destination $backupLink
}
[pscustomobject]@{ Target = $priorTarget; Startup = $startup } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $backup 'previous.json') -Encoding UTF8

function Start-PuddingCommand([string]$file, [string]$argument) {
    $info = [Diagnostics.ProcessStartInfo]::new($file, $argument)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.WorkingDirectory = Split-Path -Parent $file
    [Diagnostics.Process]::Start($info)
}

function Same-Executable([string]$first, [string]$second) {
    if (!$first -or !$second -or !(Test-Path -LiteralPath $first) -or !(Test-Path -LiteralPath $second)) {
        return $false
    }
    if ($first -eq $second) { return $true }
    return (Get-FileHash -LiteralPath $first).Hash -eq (Get-FileHash -LiteralPath $second).Hash
}

$oldProcesses = @()
if ($priorTarget) {
    $oldProcesses = @(Get-Process -Name 'Pudding' -ErrorAction SilentlyContinue |
        Where-Object { Same-Executable $_.Path $priorTarget })
}
if ($oldProcesses.Count) {
    $quit = Start-PuddingCommand $priorTarget '--quit'
    [void]$quit.WaitForExit(5000)
    $remaining = @($oldProcesses | Where-Object { !$_.WaitForExit(5000) })
    if ($remaining.Count) {
        $restore = Start-PuddingCommand $source '--restore-taskbar'
        [void]$restore.WaitForExit(3000)
        foreach ($process in $remaining) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        }
        Start-Sleep -Milliseconds 300
    }
}

$modified = $false
try {
    Copy-Item -LiteralPath $source -Destination $target -Force
    Copy-Item -LiteralPath (Join-Path $published 'dock-style.json') -Destination $installed -Force
    if (!(Same-Executable $source $target)) { throw 'The installed executable differs from the packaged file.' }

    $entry = $shell.CreateShortcut($shortcut)
    $entry.TargetPath = $target
    $entry.WorkingDirectory = $installed
    $entry.Arguments = ''
    $entry.IconLocation = "$target,0"
    $entry.Description = 'Pudding'
    $modified = $true
    $entry.Save()
    if ($startupEnabled) {
        Set-ItemProperty -LiteralPath $runKey -Name $runName -Value ('"' + $target + '" --background')
    }
    if (!(Same-Executable ($shell.CreateShortcut($shortcut).TargetPath) $target)) {
        throw 'The desktop shortcut did not save the installed target.'
    }

    $launch = [Diagnostics.ProcessStartInfo]::new($shortcut)
    $launch.UseShellExecute = $true
    [void][Diagnostics.Process]::Start($launch)
    $native = $null
    for ($attempt = 0; $attempt -lt 80; $attempt++) {
        $owner = [PuddingDeploymentWindow]::VisibleOwner('PuddingNativeDockPrototype', 'Pudding Dock')
        if ($owner -le 0) {
            $owner = [PuddingDeploymentWindow]::VisibleOwner('PuddingNativeMainWindow', 'Pudding')
        }
        if ($owner -gt 0) {
            $native = Get-Process -Id $owner -ErrorAction SilentlyContinue
            if ($native -and (Same-Executable $native.Path $target)) { break }
            $native = $null
        }
        Start-Sleep -Milliseconds 125
    }
    if (!$native) { throw 'The desktop shortcut did not launch the installed Rust Dock.' }
    $preferences = Join-Path $product 'preferences.json'
    $prefs = if (Test-Path -LiteralPath $preferences) {
        Get-Content -LiteralPath $preferences -Raw | ConvertFrom-Json
    }
    $dockExpected = $null -eq $prefs -or $prefs.DockEnabled -ne $false
    $dockVisible = [PuddingDeploymentWindow]::VisibleOwner($null, 'Pudding Dock') -eq $native.Id
    $deadline = [DateTime]::UtcNow.AddSeconds(4)
    while ($dockExpected -and !$dockVisible -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 150
        $dockVisible = [PuddingDeploymentWindow]::VisibleOwner('PuddingNativeDockPrototype', 'Pudding Dock') -eq $native.Id
    }
    if ($dockExpected -ne $dockVisible) { throw 'The installed Dock did not match the saved enabled state.' }
    [pscustomobject]@{
        ProductVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($target).ProductVersion
        Shortcut = $shortcut
        InstalledExecutable = $target
        DesktopLaunchVerified = $true
        DockVisible = $dockVisible
        StartupPreserved = (!$startupEnabled -or ((Get-ItemPropertyValue -LiteralPath $runKey -Name $runName) -eq ('"' + $target + '" --background')))
        PreviousVersionBackup = $backup
    }
} catch {
    if ($modified) {
        if (Test-Path -LiteralPath $target) {
            $quitNew = Start-PuddingCommand $target '--quit'
            [void]$quitNew.WaitForExit(5000)
        }
        if (Test-Path -LiteralPath $backupLink) {
            Copy-Item -LiteralPath $backupLink -Destination $shortcut -Force
        } elseif (Test-Path -LiteralPath $shortcut) {
            Remove-Item -LiteralPath $shortcut
        }
        if ($startupEnabled) { Set-ItemProperty -LiteralPath $runKey -Name $runName -Value $startup }
    }
    if ($oldProcesses.Count -and $priorTarget -and (Test-Path -LiteralPath $priorTarget)) {
        [void](Start-PuddingCommand $priorTarget '--background')
    }
    throw
}
