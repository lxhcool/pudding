[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $UserSid,
    [Parameter(Mandatory)] [int] $SessionId,
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string] $Version
)

$ErrorActionPreference = 'Stop'
$published = $PSScriptRoot
trap {
    $_.ToString() | Set-Content -LiteralPath (Join-Path $PSScriptRoot 'error.txt') -Encoding UTF8
    exit 1
}
if ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -ne $UserSid -or
    [Diagnostics.Process]::GetCurrentProcess().SessionId -ne $SessionId) {
    throw 'The installer did not start in the requesting desktop user session.'
}
$source = Join-Path $published 'Pudding.exe'
$local = [Environment]::GetFolderPath('LocalApplicationData')
$desktop = [Environment]::GetFolderPath('DesktopDirectory')
$shortcut = Join-Path $desktop 'Pudding.lnk'
$product = Join-Path $local 'Pudding'
$installed = Join-Path $product "app-rust-$Version"
$target = Join-Path $installed 'Pudding.exe'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'PuddingDock'
$startupCommand = '"' + $target + '" --background'

if ([Diagnostics.FileVersionInfo]::GetVersionInfo($source).ProductVersion -ne $Version) {
    throw 'The publish output does not match the requested version.'
}

function Update-StartLayoutSnapshot {
    $temporaryLayout = Join-Path $product ('layout-' + [guid]::NewGuid().ToString('N') + '.json')
    try {
        Export-StartLayout -LiteralPath $temporaryLayout -ErrorAction Stop
        $export = Get-Content -LiteralPath $temporaryLayout -Raw | ConvertFrom-Json
        if ($export.PSObject.Properties.Name -contains 'pinnedList') {
            $layout = Join-Path $product 'windows-start-layout.json'
            if (Test-Path -LiteralPath $layout) {
                [IO.File]::Replace($temporaryLayout, $layout, [NullString]::Value)
            } else {
                [IO.File]::Move($temporaryLayout, $layout)
            }
        }
    } catch {
        Write-Verbose "Windows Start layout export was unavailable: $($_.Exception.Message)"
    } finally {
        if (Test-Path -LiteralPath $temporaryLayout) { Remove-Item -LiteralPath $temporaryLayout }
    }
}

if (-not ('PuddingDeploymentWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class PuddingDeploymentWindow {
    private delegate bool WindowVisitor(IntPtr window, IntPtr state);
    [DllImport("user32.dll")] private static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern IntPtr GetPropW(IntPtr window, string name);
    public static bool HiddenForForegroundApp(IntPtr window) {
        return GetPropW(window, "Pudding.HiddenForForegroundApp") != IntPtr.Zero;
    }
    [DllImport("user32.dll")] private static extern bool PostMessage(IntPtr window, uint message, UIntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] private static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr wparam, IntPtr lparam, uint flags, uint timeout, out UIntPtr result);
    public static IntPtr[] Find(string title, bool visibleOnly) {
        var matches = new List<IntPtr>();
        var text = new StringBuilder(128);
        EnumWindows(delegate(IntPtr window, IntPtr state) {
            if (visibleOnly && !IsWindowVisible(window)) return true;
            GetClassName(window, text, text.Capacity);
            if (text.ToString() != "PuddingNativeDockPrototype") return true;
            GetWindowText(window, text, text.Capacity);
            if (text.ToString() == title) matches.Add(window);
            return true;
        }, IntPtr.Zero);
        return matches.ToArray();
    }
    public static uint Owner(IntPtr window) {
        uint process;
        GetWindowThreadProcessId(window, out process);
        return process;
    }
    public static bool Ready(IntPtr window, uint process) {
        UIntPtr result;
        return Owner(window) == process && SendMessageTimeout(window, 0, UIntPtr.Zero, IntPtr.Zero, 2, 250, out result) != IntPtr.Zero;
    }
    public static bool Close(IntPtr window, uint process) {
        return Owner(window) == process && PostMessage(window, 0x10, UIntPtr.Zero, IntPtr.Zero);
    }
}
'@
}

[void][IO.Directory]::CreateDirectory($product)
# This worker exits after a single install. Keep exclusive ownership of the
# entry points until it either verifies the new runtime or restores the old one.
$installLock = [IO.File]::Open((Join-Path $product 'install.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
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

function Get-PuddingRuntime {
    foreach ($window in [PuddingDeploymentWindow]::Find('Pudding Rust Runtime', $false)) {
        $owner = [PuddingDeploymentWindow]::Owner($window)
        if (!$owner) { continue }
        $process = Get-Process -Id $owner -ErrorAction SilentlyContinue
        if ($process) { [pscustomobject]@{ Window = $window; Process = $process } }
    }
}

function Stop-PuddingRuntime($runtime) {
    $process = $runtime.Process
    foreach ($window in [PuddingDeploymentWindow]::Find('Pudding Dock', $false)) {
        if ([PuddingDeploymentWindow]::Close($window, $process.Id)) { break }
    }
    if (!$process.WaitForExit(8000)) {
        throw "Pudding did not exit after a close request (PID $($process.Id), $($process.Path))."
    }
}

$installPattern = '^' + [regex]::Escape($product) + '\\app-rust-\d+\.\d+\.\d+\\Pudding\.exe$'
$runtimes = @(Get-PuddingRuntime)
foreach ($previous in $runtimes) {
    $previousPath = $previous.Process.Path
    if (!$previousPath -or ($previousPath -ne $priorTarget -and $previousPath -notmatch $installPattern)) {
        throw "A different Pudding instance owns the runtime (PID $($previous.Process.Id), $previousPath)."
    }
    Stop-PuddingRuntime $previous
}
foreach ($leftover in @(Get-Process -Name Pudding -ErrorAction SilentlyContinue)) {
    $leftoverPath = $null
    try { $leftoverPath = $leftover.Path } catch {}
    if ($leftoverPath -and ($leftoverPath -eq $priorTarget -or $leftoverPath -match $installPattern)) {
        Stop-Process -Id $leftover.Id -Force -ErrorAction SilentlyContinue
        [void]$leftover.WaitForExit(3000)
    }
}

$dockExpected = $true
$preferences = Join-Path $product 'preferences.json'
if (Test-Path -LiteralPath $preferences) {
    try {
        $prefs = Get-Content -LiteralPath $preferences -Raw | ConvertFrom-Json
        if ($prefs.DockEnabled -is [bool]) { $dockExpected = $prefs.DockEnabled }
    } catch {
        Write-Verbose 'Could not read the saved Dock enabled state. Using the application default.'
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
        Set-ItemProperty -LiteralPath $runKey -Name $runName -Value $startupCommand
    }
    if ($shell.CreateShortcut($shortcut).TargetPath -ne $target) {
        throw 'The desktop shortcut did not save the installed target.'
    }

    $launch = [Diagnostics.ProcessStartInfo]::new($shortcut)
    $launch.UseShellExecute = $true
    $launcher = [Diagnostics.Process]::Start($launch)
    $native = $null
    $dockVisible = $false
    $dockReady = $false
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $native = Get-PuddingRuntime | Where-Object { $_.Process.Path -eq $target -and
            [PuddingDeploymentWindow]::Ready($_.Window, $_.Process.Id) } | Select-Object -First 1
        if ($native) {
            $dockVisible = $null -ne ([PuddingDeploymentWindow]::Find('Pudding Dock', $true) |
                Where-Object { [PuddingDeploymentWindow]::Owner($_) -eq $native.Process.Id } | Select-Object -First 1)
            $dockReady = $dockExpected -eq $dockVisible
            if ($dockExpected -and !$dockVisible) {
                $dockReady = $null -ne ([PuddingDeploymentWindow]::Find('Pudding Dock', $false) |
                    Where-Object { [PuddingDeploymentWindow]::Owner($_) -eq $native.Process.Id -and
                        [PuddingDeploymentWindow]::HiddenForForegroundApp($_) } | Select-Object -First 1)
            }
            if ($dockReady) { break }
        } elseif ($launcher -and $launcher.HasExited -and $launcher.ExitCode -ne 0) {
            throw "The desktop shortcut process exited with code $($launcher.ExitCode)."
        }
        Start-Sleep -Milliseconds 125
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$native) {
        $active = Get-PuddingRuntime | Select-Object -First 1
        if ($active -and $active.Process.Path -ne $target) {
            throw "The shortcut reached a different running Pudding: $($active.Process.Path)."
        }
        throw "The desktop shortcut did not start a responsive Pudding runtime at $target."
    }
    if (!$dockReady) { throw 'The installed Dock did not match the saved enabled state.' }
    $savedStartup = Get-ItemPropertyValue -LiteralPath $runKey -Name $runName -ErrorAction SilentlyContinue
    if (($startupEnabled -and $savedStartup -ne $startupCommand) -or
        (!$startupEnabled -and $savedStartup -ne $startup)) {
        throw 'The Windows sign-in entry did not match the expected startup setting.'
    }
    Update-StartLayoutSnapshot
    [pscustomobject]@{
        ProductVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($target).ProductVersion
        Shortcut = $shortcut
        InstalledExecutable = $target
        DesktopLaunchVerified = $true
        DockVisible = $dockVisible
        StartupPreserved = $true
        PreviousVersionBackup = $backup
    } | Export-Clixml -LiteralPath (Join-Path $PSScriptRoot 'result.xml')
} catch {
    if ($modified) {
        $newRuntime = Get-PuddingRuntime | Where-Object { $_.Process.Path -eq $target } | Select-Object -First 1
        if ($newRuntime) {
            try { Stop-PuddingRuntime $newRuntime } catch { Write-Warning $_ }
        }
        if (Test-Path -LiteralPath $backupLink) {
            Copy-Item -LiteralPath $backupLink -Destination $shortcut -Force
        } elseif (Test-Path -LiteralPath $shortcut) {
            Remove-Item -LiteralPath $shortcut
        }
        if ($startupEnabled) { Set-ItemProperty -LiteralPath $runKey -Name $runName -Value $startup }
    }
    if ($previousPath -and (Test-Path -LiteralPath $previousPath) -and !(Get-PuddingRuntime)) {
        [void](Start-PuddingCommand $previousPath '--background')
    }
    throw
}
