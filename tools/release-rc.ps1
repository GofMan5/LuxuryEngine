# Assemble a versioned Windows x64 RC bundle without PDBs inside the user zip.
# ASCII-only for PowerShell 5.1 compatibility. Zero network use or publishing.
[CmdletBinding()]
param(
    [string]$Label = '0.1.0-rc1',
    [string]$OutputRoot
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($env:OS -ne 'Windows_NT') { throw 'release-rc.ps1 supports Windows x64 only (ADR-022).' }

$root = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$cargoToml = [IO.File]::ReadAllText((Join-Path $root 'Cargo.toml'))
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw 'Could not parse workspace version from Cargo.toml.'
}
$workspaceVersion = $matches[1]
$bundleName = "LuxuryEngine-$Label-windows-x64"
if (-not $OutputRoot) { $OutputRoot = Join-Path $root (Join-Path 'dist' $bundleName) }
$outputDir = [IO.Path]::GetFullPath($OutputRoot)
$stageDir = Join-Path $outputDir $bundleName
$userZip = "$stageDir.zip"
$symbolsDir = Join-Path $outputDir '_symbols_stage'
$symbolsZip = Join-Path $outputDir "$bundleName-symbols.zip"
$notesSource = Join-Path $root "docs/project/RELEASE_NOTES_$Label.md"
$notesDest = Join-Path $outputDir 'RELEASE_NOTES.md'
$buildManifestPath = Join-Path $outputDir 'build-manifest.json'
$sumsPath = Join-Path $outputDir 'SHA256SUMS.txt'
$lockfile = Join-Path $root 'Cargo.lock'

if (-not (Test-Path -LiteralPath $notesSource)) { throw "Missing release notes: $notesSource" }
if (Test-Path -LiteralPath $outputDir) {
    throw "Output directory already exists (refusing overwrite): $outputDir"
}

$null = New-Item -ItemType Directory -Path $outputDir

# 1. Produce clean user package (NO -IncludeSymbols => no .pdb inside user zip).
$packager = Join-Path $PSScriptRoot 'package-player.ps1'
$pkgResult = & $packager `
    -OutputDirectory $stageDir `
    -IncludeCollect `
    -IncludeWalk3D `
    -IncludeEditor `
    -IncludeServer `
    -IncludeNotices

# 2. Separate debug symbols into a dedicated archive.
$symTargets = @(
    @{ Src = (Join-Path $root 'target/release/luxury_player.pdb'); Name = 'luxury_player.pdb' },
    @{ Src = (Join-Path $root 'target/release/luxury_editor.pdb'); Name = 'luxury_editor.pdb' },
    @{ Src = (Join-Path $root 'target/release/luxury_server.pdb'); Name = 'luxury_server.pdb' }
)
$null = New-Item -ItemType Directory -Path (Join-Path $symbolsDir 'symbols')
$symbolEntries = @()
try {
    foreach ($s in $symTargets) {
        if (Test-Path -LiteralPath $s.Src) {
            $dst = Join-Path $symbolsDir (Join-Path 'symbols' $s.Name)
            Copy-Item -LiteralPath $s.Src -Destination $dst
            $item = Get-Item -LiteralPath $dst
            $hash = (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash.ToLowerInvariant()
            $symbolEntries += [ordered]@{ path = "symbols/$($s.Name)"; bytes = $item.Length; sha256 = $hash }
        }
    }
    if ($symbolEntries.Count -eq 0) { throw 'No PDB symbol files found in target/release.' }
    Compress-Archive -LiteralPath (Join-Path $symbolsDir 'symbols') -DestinationPath $symbolsZip
} finally {
    if (Test-Path -LiteralPath $symbolsDir) {
        Remove-Item -LiteralPath $symbolsDir -Recurse -Force
    }
}

# 3. Copy release notes beside the archives.
Copy-Item -LiteralPath $notesSource -Destination $notesDest

# 4. Collect toolchain, binary, and archive metadata.
$rustcVer = (& rustc --version | Select-Object -First 1).Trim()
$cargoVer = (& cargo --version | Select-Object -First 1).Trim()
$buildUtc = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
$lockHash = (Get-FileHash -LiteralPath $lockfile -Algorithm SHA256).Hash.ToLowerInvariant()
$sourceVcs = 'NO_GIT'
if (Test-Path -LiteralPath (Join-Path $root '.git')) {
    $gitExe = Get-Command git -ErrorAction SilentlyContinue
    if ($gitExe) {
        $rev = @(& $gitExe.Source -C $root rev-parse HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $rev.Count -gt 0 -and $rev[0]) {
            $sourceVcs = ([string]$rev[0]).Trim()
        }
    }
}

$binEntries = @()
foreach ($exe in @('luxury-player.exe', 'luxury-editor.exe', 'luxury-server.exe')) {
    $p = Join-Path $stageDir $exe
    $it = Get-Item -LiteralPath $p
    $h = (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLowerInvariant()
    $binEntries += [ordered]@{ name = $exe; bytes = $it.Length; sha256 = $h }
}

$archiveEntries = @()
foreach ($zf in @($userZip, $symbolsZip)) {
    $it = Get-Item -LiteralPath $zf
    $h = (Get-FileHash -LiteralPath $zf -Algorithm SHA256).Hash.ToLowerInvariant()
    $archiveEntries += [ordered]@{ name = $it.Name; bytes = $it.Length; sha256 = $h }
}

$utf8 = [Text.UTF8Encoding]::new($false)
$directExternalCount = 0
$totalExternalWinCount = 0
$metaRaw = & cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1
if ($LASTEXITCODE -ne 0) {
    throw "cargo metadata failed while computing dependency counts (exit $LASTEXITCODE)."
}
$meta = ($metaRaw -join "`n") | ConvertFrom-Json
$wsSet = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach ($id in $meta.workspace_members) { $null = $wsSet.Add([string]$id) }
$directSet = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach ($pkg in $meta.packages) {
    if (-not $wsSet.Contains([string]$pkg.id)) { $totalExternalWinCount++ }
}
foreach ($node in $meta.resolve.nodes) {
    if ($wsSet.Contains([string]$node.id)) {
        foreach ($depId in $node.dependencies) {
            if (-not $wsSet.Contains([string]$depId)) { $null = $directSet.Add([string]$depId) }
        }
    }
}
$directExternalCount = $directSet.Count

$buildManifest = [ordered]@{
    schema = 'luxury-rc-build-manifest-v1'
    label = $Label
    version = $workspaceVersion
    target = 'x86_64-pc-windows-msvc'
    profile = 'release'
    source_vcs = $sourceVcs
    build_utc = $buildUtc
    rustc_version = $rustcVer
    cargo_version = $cargoVer
    cargo_lock_sha256 = $lockHash
    symbols_separated = $true
    signed = $false
    direct_external_crates = $directExternalCount
    total_external_crates_win = $totalExternalWinCount
    binaries = $binEntries
    symbols = $symbolEntries
    archives = $archiveEntries
}
[IO.File]::WriteAllText($buildManifestPath, ($buildManifest | ConvertTo-Json -Depth 6), $utf8)

# 5. Write SHA256SUMS.txt (sha256sum-compatible format) for all published files.
$sumTargets = @($userZip, $symbolsZip, $buildManifestPath, $notesDest)
$sumLines = @()
foreach ($f in $sumTargets) {
    $it = Get-Item -LiteralPath $f
    $h = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant()
    $sumLines += "$h  $($it.Name)"
}
[IO.File]::WriteAllText($sumsPath, (($sumLines -join "`n") + "`n"), $utf8)

# Remove unpacked staging directory inside dist/ to keep dist compact (zip is the artifact).
if (Test-Path -LiteralPath $stageDir) {
    Remove-Item -LiteralPath $stageDir -Recurse -Force
}

[pscustomobject]@{
    OutputDirectory = $outputDir
    UserArchive = $userZip
    SymbolsArchive = $symbolsZip
    BuildManifest = $buildManifestPath
    Checksums = $sumsPath
    ReleaseNotes = $notesDest
    CargoLockSha256 = $lockHash
    UserArchiveBytes = (Get-Item -LiteralPath $userZip).Length
    SymbolsArchiveBytes = (Get-Item -LiteralPath $symbolsZip).Length
}
