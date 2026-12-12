[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Destination)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$site = Join-Path $repo 'website'
$logs = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'releases.json') -Encoding UTF8 -Raw | ConvertFrom-Json
$latest = $logs[0]
$version = $latest.version
$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'Cargo.toml') -Raw
if ($version -notmatch '^\d+\.\d+\.\d+$' -or $manifest -notmatch ('(?m)^version\s*=\s*"' + [regex]::Escape($version) + '"\s*$')) {
    throw 'The first release note must match the Cargo package version.'
}
$archiveName = "Pudding-Rust-$version-win-x64.zip"
$archive = (Resolve-Path (Join-Path $repo "bin\$archiveName")).Path
$dir = [IO.Path]::GetFullPath($Destination)
if ([IO.Directory]::Exists($dir) -and [IO.Directory]::GetFileSystemEntries($dir).Length) {
    throw 'Choose an empty destination for the website.'
}
$downloads = Join-Path $dir 'downloads'
[void][IO.Directory]::CreateDirectory($downloads)
$utf8 = [Text.UTF8Encoding]::new($false)
foreach ($file in 'index.html','app.js') {
    $contents = [IO.File]::ReadAllText((Join-Path $site $file))
    $contents = $contents -replace '(?<=Pudding-Rust-)\d+\.\d+\.\d+(?=-win-x64.zip)', $version
    $contents = $contents -replace '(?<=v)\d+\.\d+\.\d+(?= Preview)', $version
    $contents = $contents -replace '(?<=\?v=)\d+\.\d+\.\d+', $version
    if ($file -eq 'index.html') {
        $rows = foreach ($log in $logs) {
            $open = if ($log.version -eq $version) { ' open' } else { '' }
            '<details class="faq-item"{0}><summary>v{1} · {2}</summary>' -f $open, [Net.WebUtility]::HtmlEncode($log.version), [Net.WebUtility]::HtmlEncode($log.date)
            for ($i=0; $i -lt $log.notes.Count; $i++) {
                '<p data-note-en="{0}">{1}</p>' -f [Net.WebUtility]::HtmlEncode($log.notes_en[$i]), [Net.WebUtility]::HtmlEncode($log.notes[$i])
            }
            '</details>'
        }
        $pattern = '(?s)(?<=<!-- release-notes:start -->).*?(?=<!-- release-notes:end -->)'
        $contents = [regex]::Replace($contents, $pattern, { param($match) [Environment]::NewLine + ($rows -join [Environment]::NewLine) + [Environment]::NewLine })
    }
    [IO.File]::WriteAllText((Join-Path $dir $file), $contents, $utf8)
}
Copy-Item -LiteralPath (Join-Path $site 'styles.css'), (Join-Path $site 'assets') -Destination $dir -Recurse
Copy-Item -LiteralPath $archive -Destination $downloads
$feed = [ordered]@{
    version = $version
    date = $latest.date
    notes = @($latest.notes)
    size_bytes = (Get-Item -LiteralPath $archive).Length
    sha256 = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    history = @(foreach ($log in ($logs | Select-Object -Skip 1)) {
        [ordered]@{ version = $log.version; date = $log.date; notes = @($log.notes) }
    })
}
[IO.File]::WriteAllText((Join-Path $downloads 'latest.json'), ($feed | ConvertTo-Json -Depth 4), $utf8)
Get-Item -LiteralPath $dir
