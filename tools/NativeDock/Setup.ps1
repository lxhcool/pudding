[CmdletBinding(SupportsShouldProcess)]
param()
$ErrorActionPreference = 'Stop'
$source = Join-Path $PSScriptRoot 'Pudding.exe'
$version = [Diagnostics.FileVersionInfo]::GetVersionInfo($source).ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid Pudding build.' }
$root = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Pudding'
$installed = Join-Path $root "app-rust-$version"
$uninstaller = Join-Path $root 'Uninstall-Pudding.ps1'
if (!$PSCmdlet.ShouldProcess($installed, 'Install Pudding for this user and create a Desktop shortcut')) { return }
& (Join-Path $PSScriptRoot 'Install-NativeDesktop.ps1') -UserSid ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value) -SessionId ([Diagnostics.Process]::GetCurrentProcess().SessionId) -Version $version
if (!(Test-Path -LiteralPath (Join-Path $installed 'Pudding.exe'))) { throw 'Installation failed.' }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Uninstall-Pudding.ps1') -Destination $uninstaller -Force
$settings = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pudding'
[void](New-Item -Path $settings -Force)
$ps = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
$props = @{
    DisplayName='Pudding'
    DisplayVersion=$version
    InstallLocation=$installed
    DisplayIcon=(Join-Path $installed 'Pudding.exe')
    UninstallString=('"{0}" -NoProfile -ExecutionPolicy Bypass -File "{1}"' -f $ps,$uninstaller)
}
foreach ($p in $props.GetEnumerator()) {Set-ItemProperty -LiteralPath $settings -Name $p.Key -Value $p.Value}
