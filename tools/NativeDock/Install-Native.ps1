[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $PublishedDirectory,
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string] $Version
)

$ErrorActionPreference = 'Stop'
$published = (Resolve-Path -LiteralPath $PublishedDirectory).Path

# Packaged callers can see private copies of both LocalAppData and HKCU\Run.
# Stage outside AppData and let a local Windows process perform the whole
# install, including launching the shortcut and checking the sign-in entry.
$profileDirectory = [Environment]::GetFolderPath('UserProfile')
$stage = Join-Path $profileDirectory ('.pudding-install-' + [guid]::NewGuid().ToString('N'))
$worker = $null
[void](New-Item -ItemType Directory -Path $stage)
try {
    $installer = 'Install-NativeDesktop.ps1'
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $installer) -Destination $stage
    foreach ($file in 'Pudding.exe', 'dock-style.json') {
        Copy-Item -LiteralPath (Join-Path $published $file) -Destination $stage
    }

    $powershell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $sessionId = [Diagnostics.Process]::GetCurrentProcess().SessionId
    $command = '"{0}" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "{1}" -UserSid {2} -SessionId {3} -Version {4}' -f
        $powershell, (Join-Path $stage $installer), $sid, $sessionId, $Version
    $startupInfo = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0 }
    $created = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
        CommandLine = $command
        CurrentDirectory = $stage
        ProcessStartupInformation = $startupInfo
    }
    if ($created.ReturnValue -ne 0) { throw "Windows could not start the desktop installer (code $($created.ReturnValue))." }
    $worker = Get-Process -Id $created.ProcessId -ErrorAction SilentlyContinue
    if ($worker) { $worker.WaitForExit() }

    $errorFile = Join-Path $stage 'error.txt'
    if (Test-Path -LiteralPath $errorFile) { throw (Get-Content -LiteralPath $errorFile -Raw) }
    $result = Join-Path $stage 'result.xml'
    if (!(Test-Path -LiteralPath $result)) { throw 'The desktop installer exited without confirming the installation.' }
    Import-Clixml -LiteralPath $result
} finally {
    if (!$worker -or $worker.HasExited) {
        foreach ($file in 'Install-NativeDesktop.ps1', 'Pudding.exe', 'dock-style.json', 'error.txt', 'result.xml') {
            $path = Join-Path $stage $file
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
        }
        [IO.Directory]::Delete($stage)
    }
    if ($worker) { $worker.Dispose() }
}
