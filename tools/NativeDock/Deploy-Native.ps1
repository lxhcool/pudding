[CmdletBinding()]
param(
    [ValidatePattern('^(\d+\.\d+\.\d+)?$')]
    [string] $Version = '',
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$buildScript = Join-Path $PSScriptRoot 'Build.ps1'
$binary = Join-Path $repo 'obj\NativeDock\target\release\pudding-native-dock.exe'
$publishScript = Join-Path $PSScriptRoot 'Publish-Native.ps1'
$installScript = Join-Path $PSScriptRoot 'Install-Native.ps1'

if (-not $Version) {
    $package = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'Cargo.toml') -Raw
    if ($package -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Invalid package version.' }
    $packageVersion = [Version]$Matches[1]
    $maxVersion = $packageVersion
    $publishRoot = Join-Path $repo 'bin\publish'
    if (Test-Path -LiteralPath $publishRoot) {
        Get-ChildItem -LiteralPath $publishRoot -Directory -Filter 'Pudding-Rust-*' -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.Name -match '^Pudding-Rust-(\d+\.\d+\.\d+)$') {
                $candidate = [Version]$Matches[1]
                if ($candidate -gt $maxVersion) { $maxVersion = $candidate }
            }
        }
    }
    $Version = if ($SkipBuild) { $packageVersion.ToString() } else { "{0}.{1}.{2}" -f $maxVersion.Major, $maxVersion.Minor, ($maxVersion.Build + 1) }
}

Write-Host "=== Deploying Pudding Rust $Version ===" -ForegroundColor Cyan

if (-not $SkipBuild) {
    $cargoToml = Join-Path $PSScriptRoot 'Cargo.toml'
    $tomlText = Get-Content -LiteralPath $cargoToml -Raw
    $updatedToml = [regex]::Replace($tomlText, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"", 1)
    if ($updatedToml -ne $tomlText) {
        Set-Content -LiteralPath $cargoToml -Value $updatedToml -NoNewline -Encoding UTF8
    }
    Write-Host "[1/3] Building release binary..." -ForegroundColor Yellow
    & powershell -NoProfile -ExecutionPolicy Bypass -File $buildScript -UpdateLock
    if ($LASTEXITCODE -ne 0) { throw "Build.ps1 failed with exit code $LASTEXITCODE." }
}

Write-Host "[2/3] Packaging Pudding-Rust-$Version..." -ForegroundColor Yellow
& powershell -NoProfile -ExecutionPolicy Bypass -File $publishScript -Binary $binary -Version $Version
if ($LASTEXITCODE -ne 0) { throw "Publish-Native.ps1 failed with exit code $LASTEXITCODE." }

$publishedDir = Join-Path $repo "bin\publish\Pudding-Rust-$Version"
Write-Host "[3/3] Installing to Desktop shortcut..." -ForegroundColor Yellow
& powershell -NoProfile -ExecutionPolicy Bypass -File $installScript -PublishedDirectory $publishedDir -Version $Version
if ($LASTEXITCODE -ne 0) { throw "Install-Native.ps1 failed with exit code $LASTEXITCODE." }

Write-Host "=== Pudding Rust $Version deployed successfully ===" -ForegroundColor Green
