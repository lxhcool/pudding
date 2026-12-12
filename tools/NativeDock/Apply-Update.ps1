[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Target,
    [Parameter(Mandatory)] [int] $RunningPid,
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string] $Version,
    [Parameter(Mandatory)] [ValidatePattern('^[a-fA-F0-9]{64}$')] [string] $ExpectedHash
)

$ErrorActionPreference = 'Stop'
$targetPath = [IO.Path]::GetFullPath($Target)
$dir = [IO.Path]::GetDirectoryName($targetPath)
$archive = Join-Path $PSScriptRoot 'package.zip'
$style = Join-Path $dir 'dock-style.json'
$prefix = Join-Path $dir ('.pudding-update-' + [Guid]::NewGuid().ToString('N'))
$nextExe = $prefix + '.exe'
$nextStyle = $prefix + '.json'
$oldExe = $prefix + '.old.exe'
$oldStyle = $prefix + '.old.json'
$lock = $null
$closed = $false
$styleChanged = $false
$replaced = $false
$committed = $false
$reason = 'install'

function Launch([string] $arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($targetPath, $arguments)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.WorkingDirectory = $dir
    [Diagnostics.Process]::Start($info)
}

try {
    $running = Get-Process -Id $RunningPid
    if ($running.Path -ne $targetPath -or $running.SessionId -ne [Diagnostics.Process]::GetCurrentProcess().SessionId) {
        throw 'The original runtime changed.'
    }
    if ([Version]$Version -le [Version][Diagnostics.FileVersionInfo]::GetVersionInfo($targetPath).ProductVersion) {
        throw 'The installed version already matches or exceeds the update.'
    }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $ExpectedHash) {
        $reason = 'hash'
        throw 'Archive digest mismatch.'
    }
    # Stage on the destination volume before asking the running app to close.
    $reason = 'writable'
    $lock = [IO.FileStream]::new((Join-Path $dir '.pudding-update.lock'), [IO.FileMode]::OpenOrCreate,
        [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 4096, [IO.FileOptions]::DeleteOnClose)
    $reason = 'install'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        foreach ($name in 'Pudding.exe', 'dock-style.json') {
            $items = @($zip.Entries | Where-Object FullName -CEQ $name)
            if ($items.Count -ne 1 -or $items[0].Length -le 0 -or $items[0].Length -gt 64MB) {
                throw "Invalid package entry: $name"
            }
            $path = if ($name -eq 'Pudding.exe') { $nextExe } else { $nextStyle }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($items[0], $path)
        }
    } finally { $zip.Dispose() }
    if ([Diagnostics.FileVersionInfo]::GetVersionInfo($nextExe).ProductVersion -ne $Version) {
        throw 'The downloaded executable has a different version.'
    }
    $null = Get-Content -LiteralPath $nextStyle -Raw -Encoding UTF8 | ConvertFrom-Json
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class PuddingUpdateWindow {
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32")] static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint msg, UIntPtr w, IntPtr l, uint flags, uint ms, out UIntPtr res);
    public static bool Ready(int pid) {
        var h = FindWindowW("PuddingNativeDockPrototype", "Pudding Rust Runtime");
        int owner; UIntPtr result;
        return h != IntPtr.Zero && GetWindowThreadProcessId(h, out owner) != 0 && owner == pid
            && SendMessageTimeoutW(h, 0, UIntPtr.Zero, IntPtr.Zero, 2, 250, out result) != IntPtr.Zero;
    }
}
'@
    if ($running.HasExited -or ![PuddingUpdateWindow]::Ready($RunningPid)) { throw 'Runtime changed before install.' }
    $quit = Launch '--quit'
    if (!$running.WaitForExit(10000)) { throw 'The running application did not exit.' }
    $closed = $true
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    do {
        try {
            [IO.File]::Replace($nextExe, $targetPath, $oldExe)
            $replaced = $true
        } catch [IO.IOException] {
            if ([DateTime]::UtcNow -ge $deadline) { throw }
            Start-Sleep -Milliseconds 125
        }
    } until ($replaced)
    if ([IO.File]::Exists($style)) { [IO.File]::Replace($nextStyle, $style, $oldStyle) }
    else { [IO.File]::Move($nextStyle, $style) }
    $styleChanged = $true
    $new = Launch '--native-app --window updates'
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        if ($new.HasExited) { throw 'New version exited before startup completed.' }
        if ([PuddingUpdateWindow]::Ready($new.Id)) { $committed = $true; break }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$committed) { throw 'New version did not start.' }
} catch {
    if ($closed) {
        if ($new -and !$new.HasExited) {
            $stop = Launch '--quit'
            if (!$new.WaitForExit(5000)) { throw 'Could not close failed update for rollback.' }
        }
        if ($styleChanged) {
            if ([IO.File]::Exists($oldStyle)) { [IO.File]::Copy($oldStyle, $style, $true) }
            else { [IO.File]::Delete($style) }
        }
        if ($replaced) { [IO.File]::Copy($oldExe, $targetPath, $true) }
        $null = Launch '--native-app'
        Add-Type -AssemblyName System.Windows.Forms
        [void][Windows.Forms.MessageBox]::Show('Update failed. The previous version has been restored.', 'Pudding')
    }
    [Console]::WriteLine($reason)
    exit 1
} finally {
    if ($lock) { $lock.Dispose() }
    foreach ($file in @($nextExe, $nextStyle)) { [IO.File]::Delete($file) }
    if ($committed) {
        [IO.File]::Delete($oldStyle)
        [IO.File]::Delete($oldExe)
    }
    # Only the private staging folder created by the updater belongs to this helper.
    if ((Split-Path $PSScriptRoot -Leaf) -match '^Pudding-update-[a-fA-F0-9]+$') {
        [IO.File]::Delete($archive)
        [IO.File]::Delete($PSCommandPath)
        if (![IO.Directory]::GetFileSystemEntries($PSScriptRoot).Length) { [IO.Directory]::Delete($PSScriptRoot) }
    }
}
