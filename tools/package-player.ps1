# Development artifact only. No upload, cleanup, or dependency downloads.
[CmdletBinding()]
param(
    [string]$OutputDirectory,
    [switch]$IncludeSymbols,
    [switch]$IncludeCollect,
    [switch]$IncludeWalk3D,
    [switch]$IncludeEditor,
    [switch]$IncludeServer,
    [switch]$IncludeNotices
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($PSVersionTable.PSEdition -eq 'Desktop' -or $IsWindows) {
    $platform = 'windows'
    $binaryName = 'luxury-player.exe'
    $editorBinaryName = 'luxury-editor.exe'
    $serverBinaryName = 'luxury-server.exe'
    $archiveExtension = '.zip'
} elseif ($IsLinux) {
    if ($IncludeSymbols) { throw 'IncludeSymbols is supported only on Windows.' }
    $platform = 'linux'
    $binaryName = 'luxury-player'
    $editorBinaryName = 'luxury-editor'
    $serverBinaryName = 'luxury-server'
    $archiveExtension = '.tar.gz'
    $tar = (Get-Command tar -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    $chmod = (Get-Command chmod -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
} else {
    throw 'This development packager supports Windows and Linux only.'
}
$root = Split-Path -Parent $PSScriptRoot

function Assert-Unlinked([string]$Path) {
    $current = [IO.Path]::GetFullPath($Path)
    while ($current) {
        if (Test-Path -LiteralPath $current) {
            if ((Get-Item -LiteralPath $current -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Refusing reparse point: $current"
            }
        }
        $current = Split-Path -Parent $current
    }
}

if (-not $OutputDirectory) { $OutputDirectory = Join-Path $root ('dist/dev-' + [guid]::NewGuid().ToString('N')) }
$provider = $null
$drive = $null
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory, [ref]$provider, [ref]$drive)
if ($provider.Name -ne 'FileSystem') { throw 'OutputDirectory must be a filesystem path.' }
$destination = [IO.Path]::GetFullPath($destination)
if ($platform -eq 'linux') {
    $destination = $destination.TrimEnd('/')
    if (-not $destination) { throw 'Package directory must not be the filesystem root.' }
    $packageParent = [IO.Path]::GetDirectoryName($destination)
    $packageName = [IO.Path]::GetFileName($destination)
    $archive = $destination + $archiveExtension
} else {
    $archive = $destination.TrimEnd('\', '/') + $archiveExtension
}
foreach ($path in @($root, $destination, $archive)) { Assert-Unlinked $path }
if ((Test-Path -LiteralPath $destination) -or (Test-Path -LiteralPath $archive)) {
    throw 'Package directory and adjacent archive must both be absent; overwrite is forbidden.'
}

# Only the caller/build owner runs this script; the wrapper owns all Cargo policy.
& (Join-Path $PSScriptRoot 'build.ps1') -Action build -Package luxury-player -Profile release | Out-Host
if ($IncludeEditor) {
    & (Join-Path $PSScriptRoot 'build.ps1') -Action build -Package luxury-editor -Profile release | Out-Host
}
if ($IncludeServer) {
    & (Join-Path $PSScriptRoot 'build.ps1') -Action build -Package luxury-server -Profile release | Out-Host
}
$binary = Join-Path $root "target/release/$binaryName"
$editorBinary = Join-Path $root "target/release/$editorBinaryName"
$serverBinary = Join-Path $root "target/release/$serverBinaryName"
$asset = Join-Path $root 'target/release/assets/clear-color.txt'
$lockfile = Join-Path $root 'Cargo.lock'
$sources = @($binary, $asset)
if ($IncludeEditor) { $sources += $editorBinary }
if ($IncludeServer) { $sources += $serverBinary }
if ($IncludeSymbols) { $sources += Join-Path $root 'target/release/luxury_player.pdb' }
if ($IncludeSymbols -and $IncludeServer) { $sources += Join-Path $root 'target/release/luxury_server.pdb' }
$collectFiles = @('samples/collect-project/luxury.project.json', 'samples/collect-project/main.scene.json', 'samples/collect-project/checker.png')
if ($IncludeCollect) { $sources += @($collectFiles | ForEach-Object { Join-Path $root $_ }) }
$walk3dFiles = @(
    'samples/gltf-walk-project/luxury.project.json',
    'samples/gltf-walk-project/main.scene.json',
    'samples/gltf-walk-project/assets/triangle.gltf',
    'samples/gltf-walk-project/assets/triangle.bin',
    'samples/gltf-walk-project/assets/walk.gltf',
    'samples/gltf-walk-project/assets/walk.bin',
    'samples/gltf-walk-project/assets/color.png'
)
if ($IncludeWalk3D) { $sources += @($walk3dFiles | ForEach-Object { Join-Path $root $_ }) }
$noticesSource = Join-Path $root 'docs/architecture/THIRD_PARTY_NOTICES.md'
if ($IncludeNotices) { $sources += $noticesSource }
[long]$sourceBytes = 0
foreach ($path in @($sources) + @($lockfile)) {
    Assert-Unlinked $path
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer) { throw "Expected regular file: $path" }
    $sourceBytes += $item.Length
}
if ($sourceBytes -gt 512MB) { throw 'Dev package source files exceed 512 MiB; nothing packaged.' }
if ((Get-Item -LiteralPath $asset).Length -gt 256) { throw 'Presentation asset exceeds 256 bytes.' }
# Recheck after the build: another process must not have created this destination.
Assert-Unlinked $destination
if ((Test-Path -LiteralPath $destination) -or (Test-Path -LiteralPath $archive)) { throw 'Package destination appeared during build.' }
$null = New-Item -ItemType Directory -Path $destination
$null = New-Item -ItemType Directory -Path (Join-Path $destination 'assets')
$packagedBinary = Join-Path $destination $binaryName
Copy-Item -LiteralPath $binary -Destination $packagedBinary
if ($platform -eq 'linux') {
    # Set a portable executable mode on the package copy only, never on the Cargo output.
    & $chmod '0755' -- $packagedBinary
    if ($LASTEXITCODE -ne 0) { throw "chmod failed with exit code $LASTEXITCODE." }
}
if ($IncludeEditor) {
    $packagedEditor = Join-Path $destination $editorBinaryName
    Copy-Item -LiteralPath $editorBinary -Destination $packagedEditor
    if ($platform -eq 'linux') {
        & $chmod '0755' -- $packagedEditor
        if ($LASTEXITCODE -ne 0) { throw "chmod failed with exit code $LASTEXITCODE." }
    }
}
if ($IncludeServer) {
    $packagedServer = Join-Path $destination $serverBinaryName
    Copy-Item -LiteralPath $serverBinary -Destination $packagedServer
    if ($platform -eq 'linux') {
        & $chmod '0755' -- $packagedServer
        if ($LASTEXITCODE -ne 0) { throw "chmod failed with exit code $LASTEXITCODE." }
    }
}
Copy-Item -LiteralPath $asset -Destination (Join-Path $destination 'assets/clear-color.txt')
$files = @($binaryName, 'assets/clear-color.txt', 'README.txt')
if ($IncludeEditor) { $files += $editorBinaryName }
if ($IncludeServer) { $files += $serverBinaryName }
if ($IncludeSymbols) {
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'symbols')
    Copy-Item -LiteralPath (Join-Path $root 'target/release/luxury_player.pdb') -Destination (Join-Path $destination 'symbols/luxury_player.pdb')
    $files += 'symbols/luxury_player.pdb'
    if ($IncludeServer) {
        Copy-Item -LiteralPath (Join-Path $root 'target/release/luxury_server.pdb') -Destination (Join-Path $destination 'symbols/luxury_server.pdb')
        $files += 'symbols/luxury_server.pdb'
    }
}
$sampleNotes = @()
if ($IncludeCollect) {
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'samples') -Force
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'samples/collect-project')
    foreach ($relative in $collectFiles) {
        Copy-Item -LiteralPath (Join-Path $root $relative) -Destination (Join-Path $destination $relative)
    }
    $files += $collectFiles
    $sampleNotes += 'From the package directory: run with --project samples/collect-project to play Collect (2D).'
}
if ($IncludeWalk3D) {
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'samples') -Force
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'samples/gltf-walk-project')
    $null = New-Item -ItemType Directory -Path (Join-Path $destination 'samples/gltf-walk-project/assets')
    foreach ($relative in $walk3dFiles) {
        Copy-Item -LiteralPath (Join-Path $root $relative) -Destination (Join-Path $destination $relative)
    }
    $files += $walk3dFiles
    $sampleNotes += 'From the package directory: run with --project samples/gltf-walk-project to play Walk3D (3D).'
}
if ($IncludeNotices) {
    Copy-Item -LiteralPath $noticesSource -Destination (Join-Path $destination 'THIRD_PARTY_NOTICES.md')
    $files += 'THIRD_PARTY_NOTICES.md'
}
$sampleNote = if ($sampleNotes.Count -gt 0) { $sampleNotes -join ' ' } else { 'No sample project is included.' }
$utf8 = [Text.UTF8Encoding]::new($false)
if ($platform -eq 'windows') {
    $platformLabel = 'Windows'
    $launch = $binaryName
    $driver = 'DX12 or Vulkan'
    $symbols = 'Optional symbols are separate under symbols/.'
} else {
    $platformLabel = 'Linux'
    $launch = "./$binaryName"
    $driver = 'Vulkan'
    $symbols = 'Separate symbol files are not included.'
}
[IO.File]::WriteAllText((Join-Path $destination 'README.txt'), @"
LuxuryEngine M1 DEVELOPMENT PACKAGE - $platformLabel only.
DEV ONLY. NO LICENSE GRANT. Not a public release or redistribution permission.
Run $launch, or $launch --smoke for the bounded GPU smoke.
Keep assets/clear-color.txt beside the executable; content is never loaded from CWD.
Requires a working $driver driver for windowed play.
$sampleNote
$symbols No automatic installation or network use.
manifest.json records integrity hashes, not a publisher signature or authenticity proof.
"@, $utf8)
$entries = @($files | ForEach-Object {
    $path = Join-Path $destination $_
    [pscustomobject]@{ path = $_; bytes = (Get-Item -LiteralPath $path).Length; sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() }
})
$manifest = [ordered]@{
    schema = 'luxury-dev-package-v1'
    platform = $platform
    profile = 'release'
    cargo_lock_sha256 = (Get-FileHash -LiteralPath $lockfile -Algorithm SHA256).Hash.ToLowerInvariant()
    files = $entries
}
$manifestPath = Join-Path $destination 'manifest.json'
[IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 5), $utf8)
if (Test-Path -LiteralPath $archive) { throw 'Archive destination appeared; refusing overwrite.' }
# Both archives unwrap to a single top-level package folder.
if ($platform -eq 'windows') {
    Compress-Archive -LiteralPath $destination -DestinationPath $archive
} else {
    # Tar records the staged executable mode and uses the exact directory basename as the root.
    & $tar --force-local -czf $archive -C $packageParent -- $packageName
    if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE." }
}
[pscustomobject]@{ PackageDirectory = $destination; ArchivePath = $archive; ManifestPath = $manifestPath }
