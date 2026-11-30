param([string]$Dotnet = 'dotnet.exe')

$ErrorActionPreference = 'Stop'
if ($Dotnet -eq 'dotnet.exe' -and -not (Get-Command $Dotnet -ErrorAction SilentlyContinue)) {
    $Dotnet = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Pudding/dotnet/dotnet.exe'
}

$projectPath = Join-Path $PSScriptRoot 'Pudding.csproj'
$project = [xml](Get-Content -LiteralPath $projectPath -Raw)
$version = [string]($project.Project.PropertyGroup.Version)
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw 'Pudding.csproj must specify the preview version.'
}

$localPudding = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Pudding'
$releaseDirectory = Join-Path $localPudding 'app'
$stagingDirectory = Join-Path $localPudding 'app-staging'
if (Test-Path -LiteralPath $stagingDirectory) {
    Remove-Item -LiteralPath $stagingDirectory -Recurse -Force
}

& $Dotnet publish $projectPath -c Release -r win-x64 --self-contained -p:PuddingPreview=true -o $stagingDirectory
if ($LASTEXITCODE -ne 0) {
    throw 'Pudding publish failed.'
}

$stagedExe = Get-Item -LiteralPath (Join-Path $stagingDirectory 'Pudding.exe')
if ($stagedExe.VersionInfo.ProductVersion -ne $version) {
    throw "Expected Pudding $version, found $($stagedExe.VersionInfo.ProductVersion)."
}

$wasRunning = @(Get-Process -Name Pudding -ErrorAction SilentlyContinue).Count -gt 0
if ($wasRunning) {
    try { Start-Process -FilePath $stagedExe.FullName -ArgumentList '--quit' -Wait -WindowStyle Hidden -ErrorAction SilentlyContinue } catch {}
    Start-Sleep -Milliseconds 300
    Get-Process -Name Pudding -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 200
}

if (Test-Path -LiteralPath $releaseDirectory) {
    Remove-Item -LiteralPath $releaseDirectory -Recurse -Force
}
Move-Item -LiteralPath $stagingDirectory -Destination $releaseDirectory
$exe = Get-Item -LiteralPath (Join-Path $releaseDirectory 'Pudding.exe')

$desktop = [Environment]::GetFolderPath('DesktopDirectory')
$shortcutPath = Join-Path $desktop 'Pudding.lnk'
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $exe.FullName
$shortcut.WorkingDirectory = $exe.DirectoryName
$iconLocation = "$($exe.FullName),0"
$shortcut.IconLocation = $iconLocation
$shortcut.Save()

$savedShortcut = $shell.CreateShortcut($shortcutPath)
if ($savedShortcut.TargetPath -ne $exe.FullName -or $savedShortcut.WorkingDirectory -ne $exe.DirectoryName -or
    $savedShortcut.IconLocation -ne $iconLocation) {
    throw 'The desktop shortcut did not resolve to the new Pudding release.'
}

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$startup = [Microsoft.Win32.Registry]::GetValue('HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run', 'PuddingDock', $null)
if ($startup -match '^"([^"]+)" --background$') {
    $previous = $Matches[1]
    if ([IO.Path]::GetFileName($previous) -eq 'Pudding.exe') {
        Set-ItemProperty -LiteralPath $runKey -Name PuddingDock -Value ('"{0}" --background' -f $exe.FullName)
    }
}

$notifyRoot = 'HKCU:\Control Panel\NotifyIconSettings'
if (Test-Path -LiteralPath $notifyRoot) {
    Get-ChildItem -LiteralPath $notifyRoot -ErrorAction SilentlyContinue | ForEach-Object {
        $prop = Get-ItemProperty -LiteralPath $_.PSPath -ErrorAction SilentlyContinue
        $execPath = [string]$prop.ExecutablePath
        if ($execPath -and ([IO.Path]::GetFileName($execPath) -ieq 'Pudding.exe') -and ($execPath -ine $exe.FullName)) {
            Remove-Item -LiteralPath $_.PSPath -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$oldReleases = Join-Path $localPudding 'releases'
if (Test-Path -LiteralPath $oldReleases) {
    Remove-Item -LiteralPath $oldReleases -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Output "Pudding $version published and desktop shortcut verified."
