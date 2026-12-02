param([string]$OutputName = ('iron-gallery-windows-' + (Get-Date -Format 'yyyyMMdd-HHmmss')))
$ErrorActionPreference = 'Stop'
$packageRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$distRoot = [IO.Path]::GetFullPath((Join-Path $packageRoot 'target/dist'))
if ($OutputName -notmatch '^[a-zA-Z0-9_-]+$') { throw 'OutputName must be a single safe directory name.' }
$destination = [IO.Path]::GetFullPath((Join-Path $distRoot $OutputName))
if (-not $destination.StartsWith($distRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unexpected distribution path.' }
if (Test-Path -LiteralPath $destination) { throw 'Distribution already exists; refusing to overwrite.' }
Push-Location $packageRoot
try {
    & cargo build --offline --release -p iron-gallery
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    $metadataText = & cargo metadata --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Dependency metadata failed.' }
    $metadata = ($metadataText -join "`n") | ConvertFrom-Json
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $packageRoot 'target/release/iron-gallery.exe') -Destination $destination
    foreach ($name in @('LICENSE','LICENSE-MIT','LICENSE-APACHE','NOTICE.md')) {
        Copy-Item -LiteralPath (Join-Path $packageRoot $name) -Destination $destination
    }
    $notice = [Collections.Generic.List[string]]::new()
    $notice.Add('# Resolved dependency license inventory')
    $notice.Add('Includes resolved target/optional dependencies; this is not an exact list of linked objects. Source license texts are preserved when present in each resolved package.')
    foreach ($dependency in ($metadata.packages | Sort-Object name,version)) {
        $notice.Add(('- {0} {1}: {2}' -f $dependency.name,$dependency.version,$dependency.license))
        $source = Split-Path -Parent $dependency.manifest_path
        $licenses = @(Get-ChildItem -LiteralPath $source -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)([.-].*)?$' })
        if ($dependency.license_file) {
            $explicit = [IO.Path]::GetFullPath((Join-Path $source $dependency.license_file))
            if (Test-Path -LiteralPath $explicit -PathType Leaf) { $licenses += Get-Item -LiteralPath $explicit }
        }
        if ($licenses.Count -gt 0) {
            $licenseTarget = Join-Path $destination ('licenses/' + $dependency.name + '-' + $dependency.version)
            New-Item -ItemType Directory -Path $licenseTarget -Force | Out-Null
            foreach ($file in ($licenses | Sort-Object FullName -Unique)) { Copy-Item -LiteralPath $file.FullName -Destination $licenseTarget }
        }
    }
    $symbolTarget = Join-Path $destination 'licenses/material-symbols'
    New-Item -ItemType Directory -Path $symbolTarget -Force | Out-Null
    foreach ($name in @('LICENSE','provenance.json')) { Copy-Item -LiteralPath (Join-Path $packageRoot ('crates/md3-icons/assets/material-symbols/' + $name)) -Destination $symbolTarget }
    $notice | Set-Content -LiteralPath (Join-Path $destination 'THIRD_PARTY_NOTICES.md') -Encoding utf8
    Copy-Item -LiteralPath (Join-Path $packageRoot 'crates/iron-engine-ui/README.md') -Destination (Join-Path $destination 'LIBRARY_API.md')
    # ZIP timestamps are representable only in 1980..2107. Some registry license
    # sources use older dates. Normalize metadata on package copies only.
    $zipMinimumDate = [datetime]::new(1980, 1, 1)
    $zipMaximumDate = [datetime]::new(2107, 12, 31, 23, 59, 58)
    Get-ChildItem -LiteralPath $destination -File -Recurse | ForEach-Object {
        if ($_.LastWriteTime -lt $zipMinimumDate) { $_.LastWriteTime = $zipMinimumDate }
        elseif ($_.LastWriteTime -gt $zipMaximumDate) { $_.LastWriteTime = $zipMaximumDate }
    }
    $checksums = Get-ChildItem -LiteralPath $destination -File -Recurse | ForEach-Object {
        # .NET Framework (Windows PowerShell 5.1) has no Path.GetRelativePath.
        # These files belong to the freshly created, checked package directory.
        $packagePrefix = $destination + [IO.Path]::DirectorySeparatorChar
        if (-not $_.FullName.StartsWith($packagePrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'File escaped the package directory.' }
        [PSCustomObject]@{ Path = $_.FullName.Substring($packagePrefix.Length); SHA256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
    }
    $checksums | Export-Csv -LiteralPath (Join-Path $destination 'SHA256SUMS.csv') -NoTypeInformation -Encoding utf8
    Compress-Archive -LiteralPath $destination -DestinationPath ($destination + '.zip') -ErrorAction Stop
    Write-Output ($destination + '.zip')
} finally { Pop-Location }
