[CmdletBinding()]
param([switch]$Test, [switch]$Offline, [switch]$UpdateLock)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$root = Join-Path $repo 'obj\NativeDock'
$env:CARGO_TARGET_DIR = Join-Path $root 'target'
if (Test-Path (Join-Path $root 'cargo\bin\cargo.exe')) {
    $env:RUSTUP_HOME=Join-Path $root 'rustup'
    $env:CARGO_HOME=Join-Path $root 'cargo'
    $work=New-Item -Path (Join-Path $root 'tmp') -ItemType Directory -Force
    $env:TEMP=$work.FullName
    $env:TMP=$work.FullName
    $mingw=Join-Path $env:RUSTUP_HOME 'toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained'
    $assembler=Join-Path $root 'binutils\ucrt64\bin'
    $env:Path=$assembler+';'+$mingw+';'+$env:Path
    $cargo = Join-Path $env:CARGO_HOME 'bin\cargo.exe'
} else {
    $cargo = (Get-Command cargo.exe -ErrorAction Stop).Source
}
[string[]]$arguments = if ($Test) { @('test') } else { @('build', '--release') }
if (!$UpdateLock) { $arguments += '--locked' }
if ($Offline) { $arguments += '--offline' }
& $cargo @arguments --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw "Cargo exited with code $LASTEXITCODE." }
