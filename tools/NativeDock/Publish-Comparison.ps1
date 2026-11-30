param(
    [string]$Cargo = 'cargo.exe',
    [string]$OutputDirectory = (Join-Path $PSScriptRoot '..\..\bin\native-dock-comparison')
)

$ErrorActionPreference = 'Stop'
$project = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$output = New-Item -ItemType Directory -Path $OutputDirectory -Force
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $output.FullName 'build' }
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'

& $Cargo build --release --locked --target-dir $target --manifest-path $manifest
if ($LASTEXITCODE -ne 0) { throw 'Rust Dock comparison build failed.' }

$package = New-Item -ItemType Directory -Path (Join-Path $output.FullName 'Pudding-Rust-Comparison') -Force
$native = Join-Path $target 'release\pudding-native-dock.exe'
Copy-Item -LiteralPath $native -Destination $package.FullName -Force
Copy-Item -LiteralPath (Join-Path $project 'dock-style.json') -Destination $package.FullName -Force

$launcher = @'
@echo off
start "" "%~dp0pudding-native-dock.exe" --appearance-preview --seconds 30
'@
Set-Content -LiteralPath (Join-Path $package.FullName 'Run-Comparison.cmd') -Value $launcher -Encoding ascii

$archive = Join-Path $output.FullName 'Pudding-Rust-Comparison.zip'
Compress-Archive -LiteralPath $package.FullName -DestinationPath $archive -Force
Get-Item -LiteralPath $archive
