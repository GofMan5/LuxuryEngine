# Round-trip only a trusted dev archive produced by package-player.ps1.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$ArchivePath,
    [Parameter(Mandatory = $true)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedLockSha256,
    [switch]$RequireCollect,
    [switch]$NativeCollect,
    [switch]$RequireWalk3D,
    [switch]$NativeWalk3D,
    [ValidateSet('auto', 'dx12', 'vulkan')][string]$Backend = 'auto'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$windows = $PSVersionTable.PSEdition -eq 'Desktop' -or $IsWindows
if (-not $windows -and -not $IsLinux) { throw 'Archive smoke supports Windows and Linux only.' }
$archive = Get-Item -LiteralPath $ArchivePath -Force
if ($archive -isnot [IO.FileInfo] -or ($archive.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Expected a regular, trusted dev archive.'
}
$suffix = if ($windows) { '.zip' } else { '.tar.gz' }
if (-not $archive.Name.EndsWith($suffix, [StringComparison]::OrdinalIgnoreCase)) { throw "Expected $suffix archive." }
$archiveHash = (Get-FileHash -LiteralPath $archive.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$extract = Join-Path ([IO.Path]::GetTempPath()) ('luxury-archive-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $extract
if ($windows) {
    Expand-Archive -LiteralPath $archive.FullName -DestinationPath $extract
} else {
    & tar --force-local -xzf $archive.FullName -C $extract
    if ($LASTEXITCODE -ne 0) { throw "Archive extraction failed: $LASTEXITCODE" }
}
$top = @(Get-ChildItem -LiteralPath $extract -Force)
$expectedName = $archive.Name.Substring(0, $archive.Name.Length - $suffix.Length)
if ($top.Count -ne 1 -or -not $top[0].PSIsContainer -or $top[0].Name -cne $expectedName) {
    throw 'Expected one top-level directory matching the archive basename.'
}
$directory = $top[0].FullName
$verify = Join-Path $PSScriptRoot 'test-package.ps1'
$result = & $verify -PackageDirectory $directory -Headless -RequireCollect:$RequireCollect -RequireWalk3D:$RequireWalk3D -ExpectedLockSha256 $ExpectedLockSha256
$expectedHeadless = 1 + $(if ($RequireCollect) { 1 } else { 0 }) + $(if ($RequireWalk3D) { 1 } else { 0 })
if ($NativeCollect -or $NativeWalk3D) {
    if ($NativeCollect -and -not $RequireCollect) { throw '-NativeCollect requires -RequireCollect.' }
    if ($NativeWalk3D -and -not $RequireWalk3D) { throw '-NativeWalk3D requires -RequireWalk3D.' }
    $native = & $verify -PackageDirectory $directory -Backend $Backend -RequireCollect:$RequireCollect -NativeCollect:$NativeCollect -RequireWalk3D:$RequireWalk3D -NativeWalk3D:$NativeWalk3D
    $expectedNative = 4 + $(if ($NativeCollect) { 1 } else { 0 }) + $(if ($NativeWalk3D) { 1 } else { 0 })
    if ($native.PassedCases -ne $expectedNative) { throw "Expected $expectedNative native verification cases." }
    $result = $native
    $expectedCases = $expectedNative
} else {
    $expectedCases = $expectedHeadless
}
if ($result.PassedCases -ne $expectedCases) { throw "Expected $expectedCases relocated CLI cases." }
if (-not $windows) {
    $dependencies = & ldd (Join-Path $directory 'luxury-player')
    if ($LASTEXITCODE -ne 0 -or $dependencies -match 'not found') { throw 'Missing or unreadable Linux shared libraries.' }
}

function Expect-PackageRefusal([string]$Diagnostic) {
    try {
        $null = & $verify -PackageDirectory $directory -Headless -RequireCollect:$RequireCollect -RequireWalk3D:$RequireWalk3D -ExpectedLockSha256 $ExpectedLockSha256
    } catch {
        if (-not $_.Exception.Message.StartsWith($Diagnostic, [StringComparison]::Ordinal)) { throw }
        Write-Host "PASS: archive refused: $Diagnostic"
        return
    }
    throw "Expected archive refusal: $Diagnostic"
}
$asset = Join-Path $directory 'assets/clear-color.txt'
$original = [IO.File]::ReadAllBytes($asset)
if ($original.Length -eq 0) { throw 'Presentation asset is empty.' }
$modified = [byte[]]$original.Clone()
$modified[0] = $modified[0] -bxor 1
try {
    [IO.File]::WriteAllBytes($asset, $modified)
    Expect-PackageRefusal 'Hash mismatch: assets/clear-color.txt'
} finally {
    [IO.File]::WriteAllBytes($asset, $original)
}
if ($RequireCollect) {
    # Own the exact unpacked fixture, not the archive or a project in the checkout.
    $relative = 'samples/collect-project/checker.png'
    $texture = Join-Path $directory $relative
    $expectedTexture = [IO.Path]::GetFullPath($texture)
    $held = Join-Path $extract 'held-checker.png'
    if ((Get-Item -LiteralPath $texture -Force).FullName -cne $expectedTexture -or
        (Test-Path -LiteralPath $held)) { throw 'Unexpected Collect fixture path.' }
    Move-Item -LiteralPath $expectedTexture -Destination $held
    try {
        Expect-PackageRefusal "Missing package file: $relative"
    } finally {
        Move-Item -LiteralPath $held -Destination $expectedTexture
    }
}
if ($RequireWalk3D) {
    $relative = 'samples/gltf-walk-project/assets/walk.gltf'
    $mesh = Join-Path $directory $relative
    $expectedMesh = [IO.Path]::GetFullPath($mesh)
    $held = Join-Path $extract 'held-walk.gltf'
    if ((Get-Item -LiteralPath $mesh -Force).FullName -cne $expectedMesh -or
        (Test-Path -LiteralPath $held)) { throw 'Unexpected Walk3D fixture path.' }
    Move-Item -LiteralPath $expectedMesh -Destination $held
    try {
        Expect-PackageRefusal "Missing package file: $relative"
    } finally {
        Move-Item -LiteralPath $held -Destination $expectedMesh
    }
}
if (-not $windows) {
    $binary = Join-Path $directory 'luxury-player'
    $mode = & stat -c '%a' -- $binary
    if ($LASTEXITCODE -ne 0 -or $mode -cnotmatch '^[0-7]{3,4}$') { throw 'Could not read the packaged mode.' }
    & chmod a-x -- $binary
    if ($LASTEXITCODE -ne 0) { throw 'Could not create non-executable fixture.' }
    try {
        Expect-PackageRefusal 'Unpacked player is not executable:'
    } finally {
        & chmod $mode -- $binary
        if ($LASTEXITCODE -ne 0) { throw 'Could not restore the packaged mode.' }
    }
}
$extractedBytes = (Get-ChildItem -LiteralPath $extract -Recurse -File | Measure-Object -Property Length -Sum).Sum
Write-Host "Archive: $($archive.Name), $($archive.Length) bytes, sha256=$archiveHash; extracted bytes=$extractedBytes"
[pscustomobject]@{
    ArchiveSha256 = $archiveHash
    ExtractedDirectory = $directory
    TestDirectory = $result.TestDirectory
    PassedCases = $result.PassedCases
}
